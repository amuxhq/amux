//! Introductions: pairing one device brings this person's others along, and
//! unpairing one can have the others forget it too.
//!
//! Pairing with a new device, the person may have said to pair it with
//! others of theirs. For each of those two rows go to the store, one to tell
//! the other about the new device and one to tell the new device about the
//! other, and each is told once a link to whom it tells is up. A row is
//! known by who is told and who it is about, so a newer word replaces an
//! older one. What is told is read from the trust store as it goes out.
//!
//! The two end up paired both ways or not at all. A row told stays until its
//! other half is told too: if that half is refused, or one of the two is
//! unpaired here first, the host that stored a key on this host's word is
//! told to forget it, and one that was paired already is left alone. The one
//! half that cannot be taken back is what a host stored before it was
//! unpaired here: nothing is left to tell it over.
//!
//! What a host is told may reach it days later, so a forgetting says when
//! the person unpaired the device, and a pairing made there since stays.
//!
//! A host told takes the word as given, since a paired host can already run
//! anything on it. It refuses a device its person ignored, another profile
//! of its own machine, and a phone for a phone, since neither could dial the
//! other.

use uuid::Uuid;
use wire::introduce_response::Outcome;
use wire::{IntroduceResponse, PairingIdentity};

use crate::Daemon;
use crate::ids::{CallId, HostId, TimerId};
use crate::io::{Output, ShellWork};
use crate::pairing::{self, Method, PairOthers, PairingEvent, Role};
use crate::payload::{Answer, CallError, PeerReply, PeerRequest, Response};
use crate::peers::Waiting;
use crate::serve::answered;
use crate::trust::{self, TrustChange, TrustChanged, TrustError, Waiter};

/// What a paired host is told of another.
#[derive(Clone, Debug, PartialEq)]
struct Row {
    told: HostId,
    about: HostId,
    forget: bool,
    stored: Option<bool>,
    /// When the person unpaired it; none when what is to be forgotten is an
    /// introduction that came to nothing.
    unpaired_at_ms: Option<i64>,
}

impl Row {
    fn read(row: store::Introduction) -> Option<Row> {
        Some(Row {
            told: HostId::from_slice(&row.told)?,
            about: HostId::from_slice(&row.about)?,
            forget: row.forget,
            stored: row.stored,
            unpaired_at_ms: row.unpaired_at_ms,
        })
    }

    fn pair(told: HostId, about: HostId) -> Row {
        Row {
            told,
            about,
            forget: false,
            stored: None,
            unpaired_at_ms: None,
        }
    }

    fn forget(told: HostId, about: HostId) -> Row {
        Row {
            forget: true,
            ..Row::pair(told, about)
        }
    }
}

impl Daemon {
    /// The paired hosts a device of `platform` may be introduced to, by
    /// name.
    pub(crate) fn others(&self, host: Option<HostId>, platform: wire::Platform) -> Vec<HostId> {
        let mut others: Vec<(String, HostId)> = self
            .trust()
            .entries()
            .map(|(other, entry)| (HostId(*other.as_bytes()), entry))
            .filter(|(other, entry)| {
                entry.role == trust::Role::Peer
                    && Some(*other) != host
                    && !(platform.is_phone() && entry.platform.is_phone())
            })
            .map(|(other, entry)| (entry.name.to_lowercase(), other))
            .collect();
        others.sort_unstable();
        others.into_iter().map(|(_, other)| other).collect()
    }

    /// What a person about to pair is offered: their other devices, and
    /// whether to bring them along unless they say not to. A computer that
    /// is not on this profile's account may be somebody else's, or from
    /// work, so for one of those they have to say so.
    pub(crate) fn offered(&self, peer: Option<&PairingIdentity>, others: &[HostId]) -> PairOthers {
        let names = others
            .iter()
            .filter_map(|other| self.paired_name(*other))
            .collect();
        let stranger = peer.is_some_and(|peer| {
            !peer.platform().is_phone()
                && HostId::from_slice(&peer.host_id).is_none_or(|host| !self.relay_claims(host))
        });
        PairOthers {
            names,
            on: !(stranger && self.signed_in()),
        }
    }

    /// `host` was just paired, and is to be paired with `others` too.
    pub(crate) fn introduce(&mut self, host: HostId, others: &[HostId]) {
        for other in others {
            if self.trust().entry(Uuid::from_bytes(other.0)).is_some() {
                self.put_introduction(&Row::pair(*other, host));
                self.put_introduction(&Row::pair(host, *other));
            }
        }
    }

    /// `host`, which was `platform`, is unpaired here: nothing of it is
    /// introduced any more, and with `others_too` the others are to forget
    /// it as well.
    pub(crate) fn unpaired(&mut self, host: HostId, platform: wire::Platform, others_too: bool) {
        for row in self.introductions() {
            if row.told == host {
                self.remove_introduction(&row);
            } else if row.about == host && !row.forget {
                self.take_back(&row);
            }
        }
        if others_too {
            for other in self.others(Some(host), platform) {
                self.put_introduction(&Row {
                    unpaired_at_ms: Some(self.timers.now_ms as i64),
                    ..Row::forget(other, host)
                });
            }
        }
        self.introductions_due();
    }

    /// The other half of `row` will not be told, so `row` is undone.
    fn take_back(&mut self, row: &Row) {
        if row.stored == Some(true) {
            self.put_introduction(&Row::forget(row.told, row.about));
        } else {
            self.remove_introduction(row);
        }
    }

    /// Something changed that may let a host be told: it is once the step is
    /// over.
    pub(crate) fn introductions_due(&mut self) {
        self.touched.introductions_due = true;
    }

    /// Tells every host in reach what it has still to be told.
    pub(crate) fn settle_introductions(&mut self, out: &mut Vec<Output>) {
        if !std::mem::take(&mut self.touched.introductions_due) {
            return;
        }
        for row in self.introductions() {
            let Row { told, about, .. } = row;
            let telling =
                self.pending.peers.waiting.values().any(
                    |waiting| matches!(waiting, Waiting::Introduction { told: to, about: of, .. } if (*to, *of) == (told, about)),
                );
            if row.stored.is_some() || telling || !self.sources.ready(told) {
                continue;
            }
            let request = if row.forget {
                PeerRequest::UnpairPeer {
                    host: about,
                    unpaired_at_ms: row.unpaired_at_ms,
                }
            } else {
                let Some(entry) = self.trust().entry(Uuid::from_bytes(about.0)) else {
                    continue;
                };
                PeerRequest::Introduce(PairingIdentity {
                    host_id: about.0.to_vec(),
                    pubkey: entry.pubkey.clone(),
                    name: entry.name.clone(),
                    platform: entry.platform as i32,
                })
            };
            let made = self.pending.peers.mint();
            self.pending.peers.waiting.insert(
                made,
                Waiting::Introduction {
                    told,
                    about,
                    forget: row.forget,
                },
            );
            out.push(Output::Call {
                host: told,
                call: made,
                request,
            });
        }
    }

    /// What a host answered to what it was told. A call with no answer is
    /// made again: a host told twice answers the same.
    pub(crate) fn introduction_answered(
        &mut self,
        told: HostId,
        about: HostId,
        forget: bool,
        answer: Answer,
        out: &mut Vec<Output>,
    ) {
        let outcome = match answer {
            Answer::Reply(reply) => match *reply {
                PeerReply::Introduced(outcome) => Some(outcome),
                _ => None,
            },
            other => {
                tracing::debug!(?other, %forget, "a host was not told of another; it is told again");
                out.push(Output::ArmTimer {
                    id: TimerId::Deliveries,
                    at_ms: self
                        .timers
                        .now_ms
                        .saturating_add(self.settings.delivery_retry_ms),
                });
                return;
            }
        };
        // A newer word may have been waiting for this answer.
        self.introductions_due();
        let half = |told: HostId, about: HostId, rows: &[Row]| {
            rows.iter()
                .find(|row| (row.told, row.about) == (told, about))
                .cloned()
        };
        let rows = self.introductions();
        let row = half(told, about, &rows);
        if forget {
            if let Some(row) = row.filter(|row| row.forget) {
                self.remove_introduction(&row);
            }
            return;
        }
        let stored = match outcome {
            Some(Outcome::Stored) => Some(true),
            Some(Outcome::AlreadyPaired) => Some(false),
            _ => None,
        };
        let Some(row) = row else {
            // Taken back while it was being told.
            if stored == Some(true) {
                self.put_introduction(&Row::forget(told, about));
            }
            return;
        };
        if row.forget {
            return;
        }
        let other = half(about, told, &rows).filter(|other| !other.forget);
        match (stored, other) {
            (None, other) => {
                self.remove_introduction(&row);
                if let Some(other) = other {
                    self.take_back(&other);
                }
            }
            (Some(_), Some(other)) if other.stored.is_none() => {
                self.put_introduction(&Row { stored, ..row });
            }
            (Some(_), other) => {
                self.remove_introduction(&row);
                if let Some(other) = other {
                    self.remove_introduction(&other);
                }
            }
        }
    }

    fn introductions(&self) -> Vec<Row> {
        let rows = self.store.introductions().unwrap_or_else(|error| {
            tracing::warn!(%error, "reading what the paired hosts are to be told failed");
            Vec::new()
        });
        rows.into_iter().filter_map(Row::read).collect()
    }

    fn put_introduction(&mut self, row: &Row) {
        let written = self.store.put_introduction(&store::Introduction {
            told: row.told.0.to_vec(),
            about: row.about.0.to_vec(),
            forget: row.forget,
            stored: row.stored,
            unpaired_at_ms: row.unpaired_at_ms,
        });
        if let Err(error) = written {
            tracing::warn!(%error, "keeping what a paired host is to be told failed");
        }
        self.introductions_due();
    }

    fn remove_introduction(&mut self, row: &Row) {
        if let Err(error) = self.store.remove_introduction(&row.told.0, &row.about.0) {
            tracing::warn!(%error, "dropping what a paired host was to be told failed");
        }
    }

    // --- being told -----------------------------------------------------------

    /// `by`, a paired host, says its person had this host paired with
    /// `device` too.
    pub(crate) fn introduced(
        &mut self,
        call: CallId,
        by: HostId,
        device: PairingIdentity,
        out: &mut Vec<Output>,
    ) {
        let outcome = |outcome: Outcome, out: &mut Vec<Output>| {
            answered(call, introduced(outcome), out);
        };
        let Ok(host) = pairing::validate_identity(&device) else {
            return outcome(Outcome::Refused, out);
        };
        let held = self.trust().entry(Uuid::from_bytes(host.0));
        if let Some(held) = held {
            return outcome(
                match held.pubkey == device.pubkey {
                    false => Outcome::Refused,
                    true if held.introduced_by == Some(by) => Outcome::Stored,
                    true => Outcome::AlreadyPaired,
                },
                out,
            );
        }
        if host.0 == self.store.own_host()
            || self.host_set.is_own_profile(host)
            || (device.platform().is_phone() && self.host_set.own_platform().is_phone())
            || self.ignores(host)
        {
            return outcome(Outcome::Refused, out);
        }
        self.change_trust(
            TrustChange::Pair {
                host: Uuid::from_bytes(host.0),
                platform: device.platform(),
                pubkey: device.pubkey,
                name: device.name,
                reachability: None,
                introduced_by: Some(by),
            },
            Some(Waiter::Introduced { call, host }),
            out,
        );
    }

    /// The key of `host` is on the drive, or was refused.
    pub(crate) fn introduction_committed(
        &mut self,
        call: CallId,
        host: HostId,
        result: Result<TrustChanged, TrustError>,
        out: &mut Vec<Output>,
    ) {
        match result {
            Ok(_) => {
                out.push(Output::Shell(ShellWork::Pairing(PairingEvent {
                    role: Role::Asked,
                    method: Method::Introduction,
                    outcome: pairing::Outcome::Succeeded { host },
                })));
                answered(call, introduced(Outcome::Stored), out);
            }
            // The drive would not take it: told again, it may.
            Err(error @ TrustError::Write(_)) => out.push(Output::EndCall {
                call,
                status: crate::payload::Status::Failed(CallError::Trust(error)),
            }),
            Err(_) => answered(call, introduced(Outcome::Refused), out),
        }
    }
}

fn introduced(outcome: Outcome) -> Response {
    Response::Introduced(IntroduceResponse {
        outcome: outcome as i32,
    })
}

#[cfg(test)]
mod tests;
