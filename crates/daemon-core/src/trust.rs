//! The hosts this profile trusts: each paired host's pinned key, its name,
//! how it was last reached and what it last said of itself.
//!
//! The core holds the trust store and is its only writer. The store's
//! `trusted_hosts` table holds it; the core keeps a copy it serves and
//! publishes to the shell's handshakes. A change commits in the step that
//! makes it, before the copy changes, so a change the store refused never
//! shows. Every trust write commits under WAL `synchronous=NORMAL` like the
//! store's other rows (surviving process crashes; sudden whole-machine power
//! loss before the next WAL checkpoint may roll back a recent pairing or
//! unpairing, documented in `docs/JOURNAL_AND_STORE.md`). A change asked for
//! while the store's WAL is being moved into its main file waits, with any
//! behind it, until the move is done.
//!
//! A host's key is never replaced: trusting a paired host under another
//! key is refused, and the person unpairs the old host first.

use std::collections::{BTreeMap, VecDeque};

pub use core_ring::trust::{
    PUBKEY_LEN, PairingUpdate, Reachability, Role, Starter, TrustChange, TrustEntry, TrustError,
    TrustStore, validate_pubkey,
};
use serde::{Deserialize, Serialize};
use store::{Sqlite, TrustedHost};
use uuid::Uuid;

use crate::Daemon;
use crate::ids::{CallId, HostId, PairingId};
use crate::io::{Output, ShellWork};
use crate::payload::{CallError, Response, Status};
use crate::serve::answered;

/// The paired hosts the profile store holds. A row that does not read
/// (which only a hand-edited store could hold) is left out and logged,
/// so one bad row never stops the profile.
pub fn load(store: &Sqlite) -> TrustStore {
    let rows = store.trusted_hosts().unwrap_or_else(|error| {
        tracing::error!(%error, "cannot read the paired hosts");
        Vec::new()
    });
    let entries: BTreeMap<Uuid, TrustEntry> = rows
        .into_iter()
        .filter_map(|row| match entry_from_row(&row) {
            Ok(entry) => Some(entry),
            Err(error) => {
                tracing::error!(%error, "a paired host's row does not read; leaving it out");
                None
            }
        })
        .collect();
    TrustStore::from_entries(entries)
}

/// The store's row for `host_id`, or `None` when it is not paired.
fn store_row(trust: &TrustStore, host_id: Uuid) -> Option<TrustedHost> {
    trust
        .entry(host_id)
        .map(|entry| entry_to_row(entry, host_id))
}

/// Writes `trust` into `store`, for tests and checkers that start a core
/// with hosts already paired.
#[doc(hidden)]
pub fn write_for_test(trust: &TrustStore, store: &mut Sqlite) {
    for (host, entry) in trust.entries() {
        let row = entry_to_row(entry, host);
        store
            .put_trusted_host(&row)
            .expect("the store takes the paired host");
    }
}

/// A paired host's cached address list. The addresses are learned again
/// from discovery, the relay and the host itself, while the pairing (its key)
/// cannot be, so entries that do not read (e.g. a newer build's address
/// source on rollback) are skipped individually rather than failing or
/// discarding the rest of the list.
fn cached_addresses<T: serde::de::DeserializeOwned>(host: Uuid, which: &str, text: &str) -> Vec<T> {
    let entries = match serde_json::from_str::<Vec<serde_json::Value>>(text) {
        Ok(entries) => entries,
        Err(error) => {
            tracing::warn!(%host, which, %error, "a paired host's cached addresses do not read; starting them afresh");
            return Vec::new();
        }
    };
    let mut kept = Vec::with_capacity(entries.len());
    let mut skipped = 0usize;
    for entry in entries {
        match serde_json::from_value::<T>(entry) {
            Ok(address) => kept.push(address),
            Err(_) => skipped += 1,
        }
    }
    if skipped > 0 {
        tracing::warn!(%host, which, skipped, "skipped unread cached addresses for a paired host");
    }
    kept
}

fn entry_to_row(entry: &TrustEntry, host_id: Uuid) -> TrustedHost {
    TrustedHost {
        host_id: host_id.as_bytes().to_vec(),
        pubkey: entry.pubkey.clone(),
        name: entry.name.clone(),
        on_account: entry.on_account,
        signed_in: entry.signed_in,
        platform: entry.platform as i32,
        ssh: entry.ssh.clone(),
        direct: serde_json::to_string(&entry.direct).expect("addresses serialize"),
        listed: serde_json::to_string(&entry.listed).expect("addresses serialize"),
        push_key: entry.push_key.clone(),
        paired_at_ms: entry.paired_at_ms,
        last_seen_ms: entry.last_seen_ms,
        introduced_by: entry.introduced_by.map(|host| host.0.to_vec()),
        seen: entry.seen,
        role: match entry.role {
            Role::Peer => 0,
            Role::Sandbox { .. } => 1,
            Role::Controller => 2,
        },
        started_for: match entry.role {
            Role::Sandbox { started_for } => {
                started_for.map(|starter| [starter.host.0, starter.agent].concat())
            }
            Role::Peer | Role::Controller => None,
        },
    }
}

fn entry_from_row(row: &TrustedHost) -> Result<(Uuid, TrustEntry), String> {
    let host = Uuid::from_slice(&row.host_id).map_err(|error| error.to_string())?;
    validate_pubkey(&row.pubkey).map_err(|error| error.to_string())?;
    let entry = TrustEntry {
        pubkey: row.pubkey.clone(),
        name: row.name.clone(),
        on_account: row.on_account,
        direct: cached_addresses(host, "direct", &row.direct),
        ssh: row.ssh.clone(),
        signed_in: row.signed_in,
        platform: wire::Platform::try_from(row.platform).unwrap_or_default(),
        listed: cached_addresses(host, "listed", &row.listed),
        push_key: row.push_key.clone(),
        paired_at_ms: row.paired_at_ms,
        last_seen_ms: row.last_seen_ms,
        introduced_by: row.introduced_by.as_deref().and_then(HostId::from_slice),
        seen: row.seen,
        // A number this build does not know is read as no role at all, so
        // the row is left out rather than trusted for more than it was given.
        role: match row.role {
            0 => Role::Peer,
            1 => Role::Sandbox {
                started_for: row
                    .started_for
                    .as_deref()
                    .and_then(|starter| starter.split_at_checked(16))
                    .and_then(|(host, agent)| {
                        Some(Starter {
                            host: HostId::from_slice(host)?,
                            agent: agent.try_into().ok()?,
                        })
                    }),
            },
            2 => Role::Controller,
            other => return Err(format!("unknown role {other}")),
        },
    };
    Ok((host, entry))
}

/// What a change did, once the store holds it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TrustChanged {
    /// A pairing's commit, and what it did to the store.
    Paired(PairingUpdate),
    /// The host is forgotten; its entry was this.
    Removed(Box<TrustEntry>),
    /// A remembered fact or address.
    Remembered,
    /// Nothing needed writing.
    Unchanged,
}

/// Who waits for a change.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) enum Waiter {
    Call(CallId),
    Pairing(PairingId),
    /// An SSH pairing's call, for `host`.
    Ssh {
        call: CallId,
        host: HostId,
        over: crate::pairing::OverSsh,
    },
    /// A paired host's call, which introduced `host`.
    Introduced {
        call: CallId,
        host: HostId,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
struct Queued {
    change: TrustChange,
    waiter: Option<Waiter>,
}

/// The paired hosts as the store holds them, and the changes waiting to
/// be made. The paired hosts are the store's, so a checkpoint leaves them
/// out and a restored core reads them from the store it was taken beside.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Trust {
    #[serde(skip)]
    store: TrustStore,
    queue: VecDeque<Queued>,
}

impl Trust {
    /// The trust `store` holds, nothing being changed.
    pub(crate) fn load(store: &Sqlite) -> Trust {
        Trust {
            store: load(store),
            ..Trust::default()
        }
    }

    /// A checkpoint's trust, its paired hosts read again from `store`.
    pub(crate) fn restored(mut self, store: &Sqlite) -> Trust {
        self.store.replace_entries(load(store));
        self
    }

    pub fn store(&self) -> &TrustStore {
        &self.store
    }
}

impl Daemon {
    /// The core is starting: its paired hosts are what the store holds.
    pub(crate) fn trust_started(&mut self, out: &mut Vec<Output>) {
        self.remember_addresses();
        self.trust_published(None, out);
    }

    /// Puts `store` in the profile store and serves it, for tests and
    /// checkers that start a core with hosts already paired; the next
    /// [`Input::Started`](crate::Input::Started) publishes it.
    #[doc(hidden)]
    pub fn trust_for_test(&mut self, store: TrustStore) {
        write_for_test(&store, &mut self.store);
        // Written beneath the core, as a store that already held them: no
        // step of its committed them.
        self.changes = self.store.changes();
        self.trust.store = store;
    }

    /// The trust store the core serves.
    pub fn trust(&self) -> &TrustStore {
        &self.trust.store
    }

    /// A change asked for by a call, answered once the store holds it.
    pub(crate) fn change_trust_call(
        &mut self,
        call: CallId,
        change: TrustChange,
        out: &mut Vec<Output>,
    ) {
        self.change_trust(change, Some(Waiter::Call(call)), out);
    }

    /// Queues `change` behind any waiting, and starts what may start.
    pub(crate) fn change_trust(
        &mut self,
        change: TrustChange,
        waiter: Option<Waiter>,
        out: &mut Vec<Output>,
    ) {
        self.trust.queue.push_back(Queued { change, waiter });
        self.next_trust_change(out);
    }

    /// Makes the changes waiting, in order, until they must wait for the
    /// WAL to finish moving into the main file (no commit may land while
    /// it moves, nor in the step that serialized the core beside it).
    pub(crate) fn next_trust_change(&mut self, out: &mut Vec<Output>) {
        while !self.checkpoints.holding()
            && !self.touched.serialized
            && let Some(queued) = self.trust.queue.pop_front()
        {
            self.start_trust_change(queued, out);
        }
    }

    fn start_trust_change(&mut self, queued: Queued, out: &mut Vec<Output>) {
        if let TrustChange::Linked { host, at_ms } = queued.change {
            return self.linked_at(host, at_ms);
        }
        let mut staged = self.trust.store.clone();
        let changed = match &queued.change {
            TrustChange::Pair {
                host,
                pubkey,
                name,
                platform,
                reachability,
                introduced_by,
            } => {
                let paired = staged.upsert_paired_peer(
                    *host,
                    pubkey.clone(),
                    name.clone(),
                    reachability.clone(),
                );
                staged.paired_at(*host, self.timers.now_ms as i64);
                staged.remember_platform(*host, *platform);
                staged.introduced(*host, *introduced_by);
                // A host the relay claimed before this profile trusted it,
                // as one on the account is from sign-in, is not claimed
                // again when the pairing lands: the relay reaching it is
                // kept now, or the next launch's first flight leaves the
                // relay out.
                if paired.is_ok() && self.relay_claims(HostId(*host.as_bytes())) {
                    staged.remember_on_the_account(*host);
                }
                paired.map(TrustChanged::Paired)
            }
            TrustChange::Assign {
                host,
                pubkey,
                name,
                platform,
                push_key,
                role,
            } => {
                let assigned = staged.upsert_paired_peer(*host, pubkey.clone(), name.clone(), None);
                staged.remember_platform(*host, *platform);
                staged.remember_push_key(*host, push_key.clone());
                staged.assign_role(*host, *role);
                match assigned {
                    // Told again after every wake, and nothing to do then.
                    Ok(PairingUpdate::Updated)
                        if staged.entry(*host) == self.trust.store.entry(*host) =>
                    {
                        Ok(TrustChanged::Unchanged)
                    }
                    Ok(update) => {
                        if update == PairingUpdate::Inserted {
                            staged.paired_at(*host, self.timers.now_ms as i64);
                        }
                        Ok(TrustChanged::Paired(update))
                    }
                    Err(error) => Err(error),
                }
            }
            TrustChange::Remove { host, .. } => staged
                .remove(*host)
                .map(|entry| TrustChanged::Removed(Box::new(entry)))
                .ok_or(TrustError::NotTrusted(*host)),
            TrustChange::Forget {
                host,
                by,
                unpaired_at_ms,
            } => Ok(match staged.forgets(*host, *by, *unpaired_at_ms) {
                true => staged
                    .remove(*host)
                    .map_or(TrustChanged::Unchanged, |entry| {
                        TrustChanged::Removed(Box::new(entry))
                    }),
                false => TrustChanged::Unchanged,
            }),
            TrustChange::DirectAddrs { host, addrs } => {
                Ok(if staged.replace_direct_addrs(*host, addrs.clone()) {
                    TrustChanged::Remembered
                } else {
                    TrustChanged::Unchanged
                })
            }
            TrustChange::Listed { host, listed } => {
                Ok(if staged.replace_listed(*host, listed.clone()) {
                    TrustChanged::Remembered
                } else {
                    TrustChanged::Unchanged
                })
            }
            TrustChange::Remember {
                host,
                signed_in,
                platform,
            } => {
                let signed_in = staged.remember_signed_in(*host, *signed_in);
                let platform = staged.remember_platform(*host, *platform);
                Ok(if signed_in || platform {
                    TrustChanged::Remembered
                } else {
                    TrustChanged::Unchanged
                })
            }
            TrustChange::PushKey { host, push_key } => {
                Ok(if staged.remember_push_key(*host, push_key.clone()) {
                    TrustChanged::Remembered
                } else {
                    TrustChanged::Unchanged
                })
            }
            TrustChange::OnTheAccount { host } => Ok(if staged.remember_on_the_account(*host) {
                TrustChanged::Remembered
            } else {
                TrustChanged::Unchanged
            }),
            TrustChange::Looked { host } => Ok(if staged.look(*host) {
                TrustChanged::Remembered
            } else {
                TrustChanged::Unchanged
            }),
            TrustChange::Linked { .. } => unreachable!("kept apart, above"),
        };
        let changed = match changed {
            Ok(TrustChanged::Unchanged) => {
                self.trust_change_ended(queued.waiter, Ok(TrustChanged::Unchanged), out);
                return;
            }
            Ok(changed) => changed,
            Err(error) => {
                self.trust_change_ended(queued.waiter, Err(error), out);
                return;
            }
        };
        self.commit_trust(queued, staged, changed, out);
    }

    /// Commits the host the change is about as `staged` holds it, then
    /// serves `staged`; a commit the store refuses ends the change with
    /// nothing changed.
    fn commit_trust(
        &mut self,
        queued: Queued,
        staged: TrustStore,
        changed: TrustChanged,
        out: &mut Vec<Output>,
    ) {
        let host = queued.change.host();
        let written = match store_row(&staged, host) {
            Some(row) => self.store.put_trusted_host(&row),
            None => self.store.remove_trusted_host(host.as_bytes()),
        };
        if let Err(error) = written {
            let error = error.to_string();
            tracing::warn!(%error, %host, "cannot save the trust store");
            self.trust_change_ended(queued.waiter, Err(TrustError::Write(error)), out);
            return;
        }
        self.trust.store = staged;
        self.trust_published(Some((host, changed.clone())), out);
        let id = HostId(*host.as_bytes());
        if let TrustChanged::Paired(_) | TrustChanged::Removed(_) = &changed {
            self.trust_committed(id, out);
        }
        if let TrustChanged::Removed(entry) = &changed {
            let others_too = matches!(
                queued.change,
                TrustChange::Remove {
                    others_too: true,
                    ..
                }
            );
            self.unpaired(id, entry.platform, others_too);
        }
        // Unpairing is a rare security-sensitive revocation: kick off an
        // immediate off-thread WAL checkpoint (or queue an immediate follow-up
        // if one is already landing) so a sudden power cut cannot resurrect a
        // revoked peer from the uncheckpointed WAL window.
        if matches!(changed, TrustChanged::Removed(_)) {
            self.take_checkpoint_soon(out);
        }
        // Where the host may be reached is the trust store's in part: an
        // address it answered at, an SSH destination, the account.
        self.tell_paths(id, out);
        self.reconsider(id, out);
        self.trust_change_ended(queued.waiter, Ok(changed), out);
    }

    /// The shell's handshakes read trust from the store as published, and
    /// the replicas follow the paired hosts.
    fn trust_published(&mut self, changed: Option<(Uuid, TrustChanged)>, out: &mut Vec<Output>) {
        self.touched.host_set = true;
        out.push(Output::Shell(ShellWork::Trust {
            store: Box::new(self.trust.store.clone()),
            changed: changed.map(|(host, changed)| (HostId(*host.as_bytes()), changed)),
        }));
        // A sandbox answers the devices that control it and follows none of
        // them: they would refuse it.
        let followed = self
            .trust
            .store
            .entries()
            .filter(|(_, entry)| entry.role != Role::Controller)
            .map(|(host, _)| HostId(*host.as_bytes()))
            .collect();
        self.trusted_if_moved(followed, out);
    }

    /// A link of a paired host's own came up, or its last went down.
    /// Written apart from the other facts of it: each of those publishes
    /// every paired host to the handshakes and looks at its paths again,
    /// and this moves each time a phone is put away.
    fn linked_at(&mut self, host: Uuid, at_ms: i64) {
        if !self.trust.store.saw(host, at_ms) {
            return;
        }
        if let Err(error) = self.store.set_last_seen(host.as_bytes(), at_ms) {
            tracing::warn!(%error, %host, "cannot keep when a host was last seen");
        }
        self.touched.host_set = true;
    }

    fn trust_change_ended(
        &mut self,
        waiter: Option<Waiter>,
        result: Result<TrustChanged, TrustError>,
        out: &mut Vec<Output>,
    ) {
        match waiter {
            None => {
                if let Err(error) = result {
                    tracing::warn!(%error, "a trust change was refused");
                }
            }
            Some(Waiter::Call(call)) => match result {
                Ok(changed) => answered(call, Response::Trust(changed), out),
                Err(error) => out.push(Output::EndCall {
                    call,
                    status: Status::Failed(CallError::Trust(error)),
                }),
            },
            Some(Waiter::Pairing(session)) => {
                self.pairing_committed(session, result, out);
                self.publish_pairing(out);
            }
            Some(Waiter::Ssh { call, host, over }) => {
                self.ssh_committed(call, host, &over, result, out)
            }
            Some(Waiter::Introduced { call, host }) => {
                self.introduction_committed(call, host, result, out)
            }
        }
    }
}

#[cfg(test)]
mod tests;
