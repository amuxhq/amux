//! The host catalogue: what each host a link or a neighbor's claim makes
//! present said of itself in its handshake, which neighbors claim it, and
//! the hosts that said they no longer trust this one.
//!
//! The routes these hosts make are [`crate::links`]'s and how they read is
//! [`crate::presence`]'s; the catalogue keeps what a client is told of a
//! host beside that: its version and what it runs.
//!
//! A host said it no longer trusts this one by closing a link saying so or
//! by refusing this host's certificate on a channel. The mark comes off
//! when the host takes this host again — a link to it comes up, or a
//! channel begun after the mark has its certificate taken — or when a
//! change of this profile's trust in it commits; then a trusted host is
//! tried again at once, rather than after a backoff grown on refusals.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::Daemon;
use crate::ids::{ChannelId, HostId, LinkId};
use crate::io::Output;
use crate::payload::CarrierKind;
use crate::trust::TrustChange;

/// What a host said of itself in a handshake or a neighbor's claim.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Said {
    pub name: String,
    pub version: String,
    pub cloud_relay: bool,
    pub sandbox: bool,
    pub platform: wire::Platform,
    pub signed_in: Option<bool>,
}

impl Said {
    pub fn from_wire(host: &wire::Host) -> Self {
        let capabilities = host.capabilities.unwrap_or_default();
        Self {
            name: host.name.clone(),
            version: host.version.clone(),
            cloud_relay: capabilities.cloud_relay,
            sandbox: capabilities.sandbox,
            platform: host.platform(),
            signed_in: host.account_signed_in,
        }
    }

    pub fn capabilities(&self) -> wire::HostCapabilities {
        wire::HostCapabilities {
            cloud_relay: self.cloud_relay,
            sandbox: self.sandbox,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Direct {
    said: Said,
    links: BTreeSet<LinkId>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Claimed {
    said: Said,
    /// The neighbors claiming it, in claim order.
    relays: Vec<HostId>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Catalogue {
    directs: BTreeMap<HostId, Direct>,
    claims: BTreeMap<HostId, Claimed>,
    /// The hosts that said they no longer trust this one, each with the
    /// count of notes at which it said so.
    revoked: BTreeMap<HostId, u64>,
    notes: u64,
}

impl Catalogue {
    /// What `host` said of itself while a link or a claim holds it.
    pub fn said(&self, host: HostId) -> Option<&Said> {
        self.directs
            .get(&host)
            .map(|direct| &direct.said)
            .or_else(|| self.claims.get(&host).map(|claimed| &claimed.said))
    }

    /// The neighbors claiming `host`, in claim order.
    pub fn relays_to(&self, host: HostId) -> Vec<HostId> {
        self.claims
            .get(&host)
            .map(|claimed| claimed.relays.clone())
            .unwrap_or_default()
    }

    /// Every host a neighbor claims, with what it said of itself and the
    /// neighbors claiming it, in claim order.
    pub fn claimed(&self) -> impl Iterator<Item = (HostId, &Said, &[HostId])> {
        self.claims
            .iter()
            .map(|(host, claimed)| (*host, &claimed.said, claimed.relays.as_slice()))
    }

    /// Whether `host` said it no longer trusts this one, and has not taken
    /// it back.
    pub fn revoked(&self, host: HostId) -> bool {
        self.revoked.contains_key(&host)
    }

    /// Where the notes stand: a channel begun now is told apart from one
    /// begun before a later note.
    pub(crate) fn mark(&self) -> u64 {
        self.notes
    }

    pub(crate) fn note_revoked(&mut self, host: HostId) {
        self.notes += 1;
        self.revoked.insert(host, self.notes);
    }

    /// Takes the mark off; true when there was one.
    pub(crate) fn clear_revoked(&mut self, host: HostId) -> bool {
        self.revoked.remove(&host).is_some()
    }

    /// `host` took this host's certificate on a channel begun at `begun`:
    /// the mark comes off unless it was noted since. A channel begun before
    /// may carry the host's answer from while it still trusted this one,
    /// read after its refusal arrived on another path.
    pub(crate) fn clear_answered(&mut self, host: HostId, begun: u64) -> bool {
        let before = self.revoked.get(&host).is_some_and(|&at| at <= begun);
        if before {
            self.revoked.remove(&host);
        }
        before
    }

    /// Holds what `host` said over `link`.
    fn direct_up(&mut self, host: HostId, said: Said, link: LinkId) {
        let direct = self.directs.entry(host).or_insert_with(|| Direct {
            said: said.clone(),
            links: BTreeSet::new(),
        });
        direct.said = said;
        direct.links.insert(link);
    }

    /// Holds that `relay` claims `host`.
    fn claim_up(&mut self, relay: HostId, host: HostId, said: Said) {
        let claimed = self.claims.entry(host).or_insert_with(|| Claimed {
            said: said.clone(),
            relays: Vec::new(),
        });
        claimed.said = said;
        if !claimed.relays.contains(&relay) {
            claimed.relays.push(relay);
        }
    }

    fn claim_down(&mut self, relay: HostId, host: HostId) {
        let Some(claimed) = self.claims.get_mut(&host) else {
            return;
        };
        claimed.relays.retain(|known| *known != relay);
        if claimed.relays.is_empty() {
            self.claims.remove(&host);
        }
    }

    fn direct_down(&mut self, host: HostId, link: LinkId) {
        let Some(direct) = self.directs.get_mut(&host) else {
            return;
        };
        direct.links.remove(&link);
        if direct.links.is_empty() {
            self.directs.remove(&host);
        }
    }

    /// Every claim `relay` made: its last link went.
    fn relay_gone(&mut self, relay: HostId) {
        let claimed: Vec<HostId> = self
            .claims
            .iter()
            .filter(|(_, claimed)| claimed.relays.contains(&relay))
            .map(|(host, _)| *host)
            .collect();
        for host in claimed {
            self.claim_down(relay, host);
        }
    }
}

impl Daemon {
    /// What a link's handshake or a neighbor frame says of the hosts it
    /// makes present: the link's peer, said by itself, and the hosts it
    /// claims, said by it.
    pub(crate) fn catalogue_frame(
        &mut self,
        link: LinkId,
        peer: HostId,
        body: &wire::link_message::Body,
        out: &mut Vec<Output>,
    ) {
        use wire::HelloAck;
        use wire::link_message::Body;

        let own = HostId::from_slice(self.store.own_host());
        let other = |host: HostId| Some(host) != own && host != peer;
        let (said, claimed): (Option<&wire::Host>, Vec<&wire::Host>) = match body {
            Body::Hello(hello) => (hello.host.as_ref(), hello.neighbors.iter().collect()),
            Body::HelloAck(HelloAck {
                accepted: Some(accepted),
            }) => (accepted.host.as_ref(), accepted.neighbors.iter().collect()),
            Body::NeighborUp(up) => (None, up.host.iter().collect()),
            Body::NeighborDown(down) => {
                if let Some(host) = HostId::from_slice(&down.host_id) {
                    self.routing.catalogue.claim_down(peer, host);
                    self.touched.host_set = true;
                }
                return;
            }
            _ => return,
        };
        if let Some(said) = said.filter(|said| said.host_id == peer.0) {
            self.remember_said(peer, said, out);
            let said = Said::from_wire(said);
            self.routing.catalogue.direct_up(peer, said, link);
            if self.routing.catalogue.clear_revoked(peer) {
                self.revocation_cleared(peer, out);
            }
        }
        let relayed = self
            .routing
            .links
            .link(link)
            .is_some_and(|up| up.kind == CarrierKind::Relay);
        for host in claimed {
            let Some(id) = HostId::from_slice(&host.host_id).filter(|id| other(*id)) else {
                continue;
            };
            self.remember_said(id, host, out);
            if relayed {
                self.remember_on_the_account(id, out);
            }
            self.routing
                .catalogue
                .claim_up(peer, id, Said::from_wire(host));
        }
        self.touched.host_set = true;
    }

    /// The link went: its peer's entry loses it, and a peer no link of
    /// which is left claims nothing any more.
    pub(crate) fn catalogue_link_down(&mut self, link: LinkId, peer: HostId) {
        self.routing.catalogue.direct_down(peer, link);
        if !self.routing.links.links().any(|(_, up)| up.peer == peer) {
            self.routing.catalogue.relay_gone(peer);
        }
        self.touched.host_set = true;
    }

    /// Whether a relay this profile is linked to claims `host`.
    pub(crate) fn relay_claims(&self, host: HostId) -> bool {
        self.routing
            .catalogue
            .relays_to(host)
            .into_iter()
            .any(|relay| self.routing.links.is_relay(relay))
    }

    /// Keeps that the relay claimed a trusted host, so the next launch's
    /// first flight sends through the relay too, however the host paired.
    fn remember_on_the_account(&mut self, host: HostId, out: &mut Vec<Output>) {
        let uuid = Uuid::from_bytes(host.0);
        let known = self
            .trust
            .store()
            .entry(uuid)
            .is_none_or(|entry| entry.on_account);
        if !known {
            self.change_trust(TrustChange::OnTheAccount { host: uuid }, None, out);
        }
    }

    /// Keeps what a trusted host said of itself, when it moved.
    fn remember_said(&mut self, host: HostId, said: &wire::Host, out: &mut Vec<Output>) {
        let uuid = Uuid::from_bytes(host.0);
        let moved = self.trust.store().entry(uuid).is_some_and(|entry| {
            entry.signed_in != said.account_signed_in
                || (said.platform() != wire::Platform::Unspecified
                    && entry.platform != said.platform())
        });
        if moved {
            self.change_trust(
                TrustChange::Remember {
                    host: uuid,
                    signed_in: said.account_signed_in,
                    platform: said.platform(),
                },
                None,
                out,
            );
        }
    }

    /// What a trusted host's own entry said of notifications. Only its own
    /// entry on the stream its handshake proved says this; a key in a suite
    /// this build can't seal to reads as wanting none.
    pub(crate) fn push_key_said(
        &mut self,
        host: HostId,
        key: Option<wire::PushKey>,
        out: &mut Vec<Output>,
    ) {
        let uuid = Uuid::from_bytes(host.0);
        let push_key = key
            .filter(|key| key.suite() == wire::PushSuite::HpkeX25519Chacha20)
            .map(|key| key.public_key);
        let moved = self
            .trust
            .store()
            .entry(uuid)
            .is_some_and(|entry| entry.push_key != push_key);
        if moved {
            self.change_trust(
                TrustChange::PushKey {
                    host: uuid,
                    push_key,
                },
                None,
                out,
            );
        }
    }

    /// The driver found that `host` does not trust this one. It means that
    /// it no longer does only where the two have linked since this host
    /// stored its key: before that it may not have heard of the pairing yet,
    /// and is tried again as any host that could not be reached. Says
    /// whether it was taken as the end of the pairing.
    pub(crate) fn peer_revoked(&mut self, host: HostId) -> bool {
        let linked = self
            .trust()
            .entry(Uuid::from_bytes(host.0))
            .is_some_and(|entry| entry.last_seen_ms.is_some());
        if linked {
            self.routing.catalogue.note_revoked(host);
            self.touched.host_set = true;
        }
        linked
    }

    /// The far host took this host's certificate on `channel`.
    pub(crate) fn channel_answered(&mut self, channel: ChannelId, out: &mut Vec<Output>) {
        let Some((peer, begun)) = self
            .routing
            .links
            .channel(channel)
            .map(|channel| (channel.peer, channel.begun))
        else {
            return;
        };
        if self.routing.catalogue.clear_answered(peer, begun) {
            self.revocation_cleared(peer, out);
        }
    }

    /// A change of this profile's trust in `host` committed: whatever the
    /// host said of trusting this one is out of date.
    pub(crate) fn trust_committed(&mut self, host: HostId, out: &mut Vec<Output>) {
        if self.routing.catalogue.clear_revoked(host) {
            self.revocation_cleared(host, out);
        }
    }

    /// The mark came off: a trusted host is dialled and its sources open
    /// again at once.
    fn revocation_cleared(&mut self, host: HostId, out: &mut Vec<Output>) {
        self.touched.host_set = true;
        if self.sources.trusts(host) {
            self.reconsider(host, out);
            self.sources_try_again(host, out);
        }
    }
}

#[cfg(test)]
mod tests;
