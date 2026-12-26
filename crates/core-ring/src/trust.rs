//! The hosts a profile trusts: each paired host's pinned key, its name,
//! how it was last reached and what it last said of itself.
//!
//! Pure in-memory types shared between `daemon-core` (which persists them to
//! SQLite) and `link-layer` (which verifies handshakes against them), so
//! `link-layer` compiles independently of `daemon-core` and `store`.

use std::collections::BTreeMap;
use std::net::SocketAddr;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::shared::{HostId, PeerAddress};

/// The length of an ML-DSA-65 public key, the only key a host pins.
pub const PUBKEY_LEN: usize = 1952;

/// How a pairing reached the host: through the account's relay, over SSH,
/// or at addresses.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Reachability {
    Cloud,
    /// SSH authenticated the two, and each told the other where it answers.
    /// The links that follow ask nobody anything, so a machine that took a
    /// typed password is out of SSH's reach from then on, and the addresses
    /// are the way to it.
    Ssh {
        /// Where SSH reached the host, on the side that ran it.
        target: Option<String>,
        addrs: Vec<SocketAddr>,
    },
    Direct {
        addrs: Vec<SocketAddr>,
    },
}

/// What a trusted host is to this one, which decides what each may ask of
/// the other.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Role {
    /// Another computer or phone of the person's: each does what the other
    /// asks.
    #[default]
    Peer,
    /// A sandbox this device controls. An agent with the run of its machine
    /// lives there, so nothing it asks is done, but for what it reports to
    /// the agent it was started for.
    Sandbox {
        /// The agent that asked for the sandbox, when one did. Kept from
        /// when it was started: the sandbox could name any.
        started_for: Option<Starter>,
    },
    /// A device that controls this host, which is a sandbox.
    Controller,
}

/// An agent on one of the person's devices that a sandbox was started for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Starter {
    pub host: HostId,
    pub agent: [u8; 16],
}

impl Starter {
    pub fn new(host: Uuid, agent: Uuid) -> Self {
        Self {
            host: HostId(host.into_bytes()),
            agent: agent.into_bytes(),
        }
    }
}

/// What the profile knows of one paired host.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TrustEntry {
    pub pubkey: Vec<u8>,
    pub name: String,
    /// The account's relay reaches the host: it paired through the relay,
    /// or the relay has claimed it since. A launch's first flight then goes
    /// through the relay too, before the relay has said anything.
    pub on_account: bool,
    /// The addresses the host last answered at directly, dialled at launch
    /// beside what discovery finds. Only these reach a host paired by
    /// address across a network discovery cannot see.
    pub direct: Vec<SocketAddr>,
    /// The SSH destination the host is reached at, where it paired that
    /// way: the one way of reaching it the host cannot tell this one
    /// itself. `amux internal ssh-link` there joins the profile whose id is the host's.
    pub ssh: Option<String>,
    pub signed_in: Option<bool>,
    /// The operating system the peer announced, last it said one.
    pub platform: wire::Platform,
    /// Every address the peer last listed for itself, with where each came
    /// from. The address it last answered at is its `Direct` reachability.
    pub listed: Vec<PeerAddress>,
    /// The public key notifications to it are sealed to, when it wants them.
    /// Kept here because a phone closes its links as it sleeps, which is
    /// when a push is due, and because forgetting the host then forgets this.
    pub push_key: Option<Vec<u8>>,
    /// When it was paired; 0 when nobody kept it.
    pub paired_at_ms: i64,
    /// When a link of its own was last up; none until the first since it
    /// was paired, which is how a host that has not learned of the pairing
    /// yet is told from one that ended it.
    pub last_seen_ms: Option<i64>,
    /// The host that introduced it, when one did.
    pub introduced_by: Option<HostId>,
    /// A person has looked at the device list since it was introduced.
    pub seen: bool,
    pub role: Role,
}

/// The paired hosts by id.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TrustStore {
    entries: BTreeMap<Uuid, TrustEntry>,
}

/// What a pairing did to the store.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PairingUpdate {
    Inserted,
    Updated,
}

/// Why a store or a change of it is refused.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TrustError {
    /// A pinned key is not an ML-DSA-65 public key.
    BadPubkey { actual: usize },
    /// Another host is paired under this key.
    DuplicatePubkey(Uuid),
    /// The host is paired, as `name`, under another key.
    PairedUnderAnotherKey { host: Uuid, name: String },
    /// The host is not paired.
    NotTrusted(Uuid),
    /// The store refused the change, in its words.
    Write(String),
}

impl std::fmt::Display for TrustError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TrustError::BadPubkey { actual } => write!(
                f,
                "invalid TrustEntry.pubkey length: expected {PUBKEY_LEN}, got {actual}"
            ),
            TrustError::DuplicatePubkey(host) => {
                write!(f, "public key is already trusted for host {host}")
            }
            TrustError::PairedUnderAnotherKey { host, name } => {
                write!(f, "host {host} ({name}) is paired under another key")
            }
            TrustError::NotTrusted(host) => write!(f, "peer {host} is not trusted"),
            TrustError::Write(error) => write!(f, "cannot save the trust store: {error}"),
        }
    }
}

impl std::error::Error for TrustError {}

pub fn validate_pubkey(pubkey: &[u8]) -> Result<(), TrustError> {
    if pubkey.len() == PUBKEY_LEN {
        Ok(())
    } else {
        Err(TrustError::BadPubkey {
            actual: pubkey.len(),
        })
    }
}

impl TrustStore {
    pub fn from_entries(entries: BTreeMap<Uuid, TrustEntry>) -> TrustStore {
        TrustStore { entries }
    }

    pub fn replace_entries(&mut self, other: TrustStore) {
        self.entries = other.entries;
    }

    /// A store trusting each of `hosts` under a key made from its id, for
    /// tests and checkers that need trust and no pairing.
    pub fn of_hosts(hosts: impl IntoIterator<Item = HostId>) -> TrustStore {
        let entries = hosts
            .into_iter()
            .map(|host| {
                let pubkey = host.0.repeat(PUBKEY_LEN / host.0.len());
                (
                    Uuid::from_bytes(host.0),
                    // Connected before, so its refusal means it unpaired.
                    TrustEntry {
                        last_seen_ms: Some(0),
                        ..TrustEntry::paired(pubkey, Uuid::from_bytes(host.0).to_string(), None)
                    },
                )
            })
            .collect();
        TrustStore { entries }
    }

    pub fn entry(&self, host_id: Uuid) -> Option<&TrustEntry> {
        self.entries.get(&host_id)
    }

    pub fn entries(&self) -> impl Iterator<Item = (Uuid, &TrustEntry)> + '_ {
        self.entries
            .iter()
            .map(|(host_id, entry)| (*host_id, entry))
    }

    /// What a paired host is called, told apart from the others and from
    /// this device, which is `own_name` on `own`, as its clients call it:
    /// see [`wire::told_apart`].
    pub fn device_name(&self, host: Uuid, own_name: &str, own: wire::Platform) -> Option<String> {
        let entry = self.entry(host)?;
        let others = self.entries().filter(|(other, _)| *other != host);
        let others = others.map(|(_, other)| (other.name.as_str(), other.platform));
        Some(wire::told_apart(
            &entry.name,
            entry.platform,
            host.as_bytes(),
            others.chain([(own_name, own)]),
        ))
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The paired hosts.
    pub fn paired_hosts(&self) -> Vec<HostId> {
        self.entries
            .keys()
            .map(|host| HostId(*host.as_bytes()))
            .collect()
    }

    #[doc(hidden)]
    pub fn insert_for_test(&mut self, host_id: Uuid, entry: TrustEntry) {
        self.entries.insert(host_id, entry);
    }

    pub fn host_id_for_pubkey(&self, pubkey: &[u8]) -> Option<Uuid> {
        self.entries
            .iter()
            .find_map(|(host_id, entry)| (entry.pubkey == pubkey).then_some(*host_id))
    }

    pub fn pubkey_for_host(&self, host_id: Uuid) -> Option<&[u8]> {
        self.entries
            .get(&host_id)
            .map(|entry| entry.pubkey.as_slice())
    }

    /// Trusts `host_id` under `pubkey`, or keeps what pairing it again
    /// under the key it has says. A host paired under another key is
    /// refused: a key is never replaced.
    pub fn upsert_paired_peer(
        &mut self,
        host_id: Uuid,
        pubkey: Vec<u8>,
        name: String,
        reachability: impl Into<Option<Reachability>>,
    ) -> Result<PairingUpdate, TrustError> {
        let reachability = reachability.into();
        validate_pubkey(&pubkey)?;
        if let Some(existing_host_id) = self.other_host_for_pubkey(host_id, &pubkey) {
            return Err(TrustError::DuplicatePubkey(existing_host_id));
        }
        match self.entries.get_mut(&host_id) {
            Some(entry) if entry.pubkey == pubkey => {
                entry.name = name;
                if let Some(reachability) = reachability {
                    entry.reached(reachability);
                }
                Ok(PairingUpdate::Updated)
            }
            Some(entry) => Err(TrustError::PairedUnderAnotherKey {
                host: host_id,
                name: entry.name.clone(),
            }),
            None => {
                self.entries
                    .insert(host_id, TrustEntry::paired(pubkey, name, reachability));
                Ok(PairingUpdate::Inserted)
            }
        }
    }

    /// What `host_id` is to this host, once trusted.
    pub fn role(&self, host_id: Uuid) -> Option<Role> {
        self.entries.get(&host_id).map(|entry| entry.role)
    }

    pub fn assign_role(&mut self, host_id: Uuid, role: Role) {
        if let Some(entry) = self.entries.get_mut(&host_id) {
            entry.role = role;
        }
    }

    pub fn remove(&mut self, host_id: Uuid) -> Option<TrustEntry> {
        self.entries.remove(&host_id)
    }

    pub fn replace_direct_addrs(&mut self, host_id: Uuid, addrs: Vec<SocketAddr>) -> bool {
        let Some(entry) = self.entries.get_mut(&host_id) else {
            return false;
        };
        if entry.direct == addrs {
            return false;
        }
        entry.direct = addrs;
        true
    }

    /// Replaces what `host_id` listed for itself; false when it is not
    /// trusted or listed the same.
    pub fn replace_listed(&mut self, host_id: Uuid, listed: Vec<PeerAddress>) -> bool {
        let Some(entry) = self.entries.get_mut(&host_id) else {
            return false;
        };
        if entry.listed == listed {
            return false;
        }
        entry.listed = listed;
        true
    }

    /// Keeps that `host_id` can be reached through the relay; false when it
    /// is not trusted or already could.
    pub fn remember_on_the_account(&mut self, host_id: Uuid) -> bool {
        let Some(entry) = self.entries.get_mut(&host_id) else {
            return false;
        };
        !std::mem::replace(&mut entry.on_account, true)
    }

    pub fn remember_signed_in(&mut self, host_id: Uuid, signed_in: Option<bool>) -> bool {
        let Some(entry) = self.entries.get_mut(&host_id) else {
            return false;
        };
        if entry.signed_in == signed_in {
            return false;
        }
        entry.signed_in = signed_in;
        true
    }

    /// Keeps the operating system a peer announced, so an offline peer
    /// still says what it is. A peer that announces none leaves the last.
    pub fn remember_platform(&mut self, host_id: Uuid, platform: wire::Platform) -> bool {
        let Some(entry) = self.entries.get_mut(&host_id) else {
            return false;
        };
        if platform == wire::Platform::Unspecified || entry.platform == platform {
            return false;
        }
        entry.platform = platform;
        true
    }

    /// Keeps whether a peer wants notifications, and the key to seal them to.
    pub fn remember_push_key(&mut self, host_id: Uuid, push_key: Option<Vec<u8>>) -> bool {
        let Some(entry) = self.entries.get_mut(&host_id) else {
            return false;
        };
        if entry.push_key == push_key {
            return false;
        }
        entry.push_key = push_key;
        true
    }

    /// `host_id` was paired at `now_ms`, again or for the first time: the
    /// two have not connected since.
    pub fn paired_at(&mut self, host_id: Uuid, now_ms: i64) {
        if let Some(entry) = self.entries.get_mut(&host_id) {
            entry.paired_at_ms = now_ms;
            entry.last_seen_ms = None;
        }
    }

    /// A link of `host_id`'s own is up, or was until now.
    pub fn saw(&mut self, host_id: Uuid, now_ms: i64) -> bool {
        let Some(entry) = self.entries.get_mut(&host_id) else {
            return false;
        };
        entry.last_seen_ms.replace(now_ms) != Some(now_ms)
    }

    /// `host_id` was just paired: on the word of `by`, and so news to this
    /// device's person until they look at the list, or by the person here.
    pub fn introduced(&mut self, host_id: Uuid, by: Option<HostId>) {
        if let Some(entry) = self.entries.get_mut(&host_id) {
            entry.introduced_by = by;
            entry.seen = by.is_none();
        }
    }

    /// Whether `host_id` goes when the paired host `by` says to forget it:
    /// one the person unpaired there at `unpaired_at_ms`, unless it was
    /// paired here since, or, with no time, one paired on its word alone.
    pub fn forgets(&self, host_id: Uuid, by: HostId, unpaired_at_ms: Option<i64>) -> bool {
        self.entries
            .get(&host_id)
            .is_some_and(|entry| match unpaired_at_ms {
                Some(at_ms) => entry.paired_at_ms <= at_ms,
                None => entry.introduced_by == Some(by),
            })
    }

    /// A person looked at the device list; false when it held no host they
    /// had not seen.
    pub fn look(&mut self, host_id: Uuid) -> bool {
        self.entries
            .get_mut(&host_id)
            .is_some_and(|entry| !std::mem::replace(&mut entry.seen, true))
    }

    fn other_host_for_pubkey(&self, host_id: Uuid, pubkey: &[u8]) -> Option<Uuid> {
        self.entries.iter().find_map(|(candidate_host_id, entry)| {
            (*candidate_host_id != host_id && entry.pubkey == pubkey).then_some(*candidate_host_id)
        })
    }
}

impl TrustEntry {
    /// A host just paired, reached as `reachability`.
    pub fn paired(pubkey: Vec<u8>, name: String, reachability: Option<Reachability>) -> TrustEntry {
        let mut entry = TrustEntry {
            pubkey,
            name,
            on_account: false,
            direct: Vec::new(),
            ssh: None,
            signed_in: None,
            platform: wire::Platform::Unspecified,
            listed: Vec::new(),
            push_key: None,
            paired_at_ms: 0,
            last_seen_ms: None,
            introduced_by: None,
            seen: true,
            role: Role::Peer,
        };
        if let Some(reachability) = reachability {
            entry.reached(reachability);
        }
        entry
    }

    /// Keeps how a pairing reached the host, beside what was kept before:
    /// addresses join the direct ones, and an SSH target replaces the last.
    pub fn reached(&mut self, reachability: Reachability) {
        let addrs = match reachability {
            Reachability::Cloud => {
                self.on_account = true;
                return;
            }
            Reachability::Ssh { target, addrs } => {
                self.ssh = target.or(self.ssh.take());
                addrs
            }
            Reachability::Direct { addrs } => addrs,
        };
        for addr in addrs {
            if !self.direct.contains(&addr) {
                self.direct.push(addr);
            }
        }
    }
}

/// A change of the trust store, as someone asks for it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TrustChange {
    /// Trust `host` under `pubkey`, reached as `reachability`: a finished
    /// pairing's commit, or the word of a paired host that introduced it.
    Pair {
        host: Uuid,
        pubkey: Vec<u8>,
        name: String,
        platform: wire::Platform,
        reachability: Option<Reachability>,
        introduced_by: Option<HostId>,
    },
    /// Trust `host` under `pubkey` in a role no pairing gives: a sandbox
    /// this device controls, or a device that controls this sandbox.
    Assign {
        host: Uuid,
        pubkey: Vec<u8>,
        name: String,
        platform: wire::Platform,
        push_key: Option<Vec<u8>>,
        role: Role,
    },
    /// Forget `host`, and with `others_too` have the other paired hosts
    /// forget it as well.
    Remove { host: Uuid, others_too: bool },
    /// Forget `host` as the paired host `by` says to, when
    /// [`TrustStore::forgets`] has it so.
    Forget {
        host: Uuid,
        by: HostId,
        unpaired_at_ms: Option<i64>,
    },
    /// `host` answered at `addrs`: they replace the direct addresses kept.
    DirectAddrs { host: Uuid, addrs: Vec<SocketAddr> },
    /// `host` listed itself at `listed`, which replaces what it listed
    /// before.
    Listed {
        host: Uuid,
        listed: Vec<PeerAddress>,
    },
    /// Keep the key a host's own entry said to seal its notifications to,
    /// or that it wants none.
    PushKey {
        host: Uuid,
        push_key: Option<Vec<u8>>,
    },
    /// What `host` last said of itself.
    Remember {
        host: Uuid,
        signed_in: Option<bool>,
        platform: wire::Platform,
    },
    /// The relay said `host` is on this profile's account, so a launch
    /// may reach it through the relay.
    OnTheAccount { host: Uuid },
    /// A person has seen `host` on the device list since it was introduced.
    Looked { host: Uuid },
    /// A link of `host`'s own came up, or its last went down, at `at_ms`.
    Linked { host: Uuid, at_ms: i64 },
}

impl TrustChange {
    pub fn host(&self) -> Uuid {
        match self {
            TrustChange::Pair { host, .. }
            | TrustChange::Assign { host, .. }
            | TrustChange::Remove { host, .. }
            | TrustChange::Forget { host, .. }
            | TrustChange::DirectAddrs { host, .. }
            | TrustChange::Listed { host, .. }
            | TrustChange::Remember { host, .. }
            | TrustChange::PushKey { host, .. }
            | TrustChange::Looked { host }
            | TrustChange::Linked { host, .. }
            | TrustChange::OnTheAccount { host } => *host,
        }
    }
}
