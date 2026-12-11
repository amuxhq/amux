//! The one host set the inventory carries: this host, every host the
//! profile trusts with its presence and the generation this store last
//! recorded for it, and as candidates the machines nobody has paired that
//! discovery has found in this profile's scope or a neighbor announces.
//!
//! A trusted host is in every snapshot whatever its presence; only
//! untrusting it removes it, so no reconnect can make a client forget an
//! agent because its host went quiet. A trusted host that said it no
//! longer trusts this one reads offline, whatever route still reaches it:
//! the relay keeps saying it is online, which pairing again needs and a
//! client must not read as a working host. Candidates come and go with
//! discovery and with the neighbors announcing them: the relay announces
//! every host of the account, a paired host the others it is paired with.
//!
//! A step that moves anything an entry is made of recomputes the set as it
//! ends and tells every inventory stream what changed, so an opening and
//! the deltas after it describe one sequence.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::Arc;

use prost::Message as _;
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use wire::host_entry::Standing;
use wire::{HostEntry, HostRemoved, RouteKind, inventory_event, trusted};

use crate::catalogue::Said;
use crate::ids::HostId;
use crate::io::{Output, ShellWork};
use crate::payload::CarrierKind;
use crate::presence::{Presence, Route};
use crate::serve::inventory;
use crate::{Daemon, codec};

/// A machine discovery found in this profile's scope.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Candidate {
    pub host: HostId,
    pub name: String,
    pub addrs: Vec<String>,
    /// Its advertisement says a pairing window is open on it.
    pub pairing_open: bool,
}

/// What the providers on a trusted host offer, as its own entry said.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Providers(#[serde(with = "codec::messages")] Vec<wire::ProviderOnHost>);

/// Where a trusted host offers to start an agent, as its own entry said.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Folders(#[serde(with = "codec::messages")] Vec<wire::Folder>);

/// What a trusted host's experiments said on its own entry, as it said it:
/// every entry, whether or not this build implements its version, since a
/// client of this host may.
type Experimental = wire::experimental::Map;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct HostSet {
    /// This host's entry as the driver describes it.
    #[serde(with = "codec::optional")]
    own: Option<HostEntry>,
    candidates: Vec<Candidate>,
    /// Why the last dial to each host failed, until a route to it comes up.
    dial_errors: BTreeMap<HostId, String>,
    providers: BTreeMap<HostId, Providers>,
    /// Where each trusted host offers to start an agent, as its own entry
    /// said.
    folders: BTreeMap<HostId, Folders>,
    /// This host's provider accounts.
    pub(crate) accounts: crate::usage::Accounts,
    /// What each trusted host's experiments said on its own entry.
    #[serde(default)]
    experimental: BTreeMap<HostId, Experimental>,
    /// The set as last published, by host id.
    #[serde(with = "codec::messages")]
    published: Vec<HostEntry>,
}

impl HostSet {
    /// The set as last published: what an inventory opening lists.
    pub fn published(&self) -> &[HostEntry] {
        &self.published
    }

    /// Every host discovery holds now.
    pub(crate) fn found_hosts(&self) -> impl Iterator<Item = HostId> + '_ {
        self.candidates.iter().map(|candidate| candidate.host)
    }

    /// The addresses discovery holds `host` at, newest first.
    pub(crate) fn found_at(&self, host: HostId) -> Vec<SocketAddr> {
        self.candidates
            .iter()
            .filter(|candidate| candidate.host == host)
            .flat_map(|candidate| &candidate.addrs)
            .filter_map(|addr| addr.parse().ok())
            .collect()
    }
}

impl Daemon {
    /// The host set as last published.
    pub fn host_set(&self) -> &[HostEntry] {
        self.host_set.published()
    }

    pub(crate) fn own_host_said(&mut self, entry: HostEntry) {
        self.host_set.own = Some(entry);
        self.touched.host_set = true;
    }

    /// Every machine discovery holds now: the host set lists those not
    /// paired, and a paired one found at an address it was not before has
    /// a new path.
    pub(crate) fn candidates_found(&mut self, found: Vec<Candidate>, out: &mut Vec<Output>) {
        let before: BTreeMap<HostId, Vec<SocketAddr>> = self
            .host_set
            .found_hosts()
            .map(|host| (host, self.host_set.found_at(host)))
            .collect();
        self.host_set.candidates = found;
        self.touched.host_set = true;
        self.reach_found(&before, out);
    }

    pub(crate) fn dial_error(&mut self, host: HostId, error: Option<String>) {
        let before = match &error {
            Some(error) => self.host_set.dial_errors.insert(host, error.clone()),
            None => self.host_set.dial_errors.remove(&host),
        };
        if before != error {
            self.touched.host_set = true;
        }
    }

    /// Why the last dial to `host` failed, until a route to it comes up.
    pub fn last_dial_error(&self, host: HostId) -> Option<&str> {
        self.host_set.dial_errors.get(&host).map(String::as_str)
    }

    /// What a trusted host's own entry said its providers offer. Kept, so a
    /// client that starts while the host is away still shows its accounts.
    pub(crate) fn providers_said(&mut self, host: HostId, providers: Vec<wire::ProviderOnHost>) {
        let providers = Providers(providers);
        if self.host_set.providers.get(&host) != Some(&providers) {
            let kept = HostEntry {
                providers: providers.0.clone(),
                ..HostEntry::default()
            };
            if let Err(error) = self
                .store
                .put_host_providers(&host.0, &kept.encode_to_vec())
            {
                tracing::warn!(%error, "keeping what a host's providers offer failed");
            }
            self.host_set.providers.insert(host, providers);
            self.touched.host_set = true;
        }
    }

    /// What each trusted host's providers last offered, as an earlier run
    /// kept it; what a host has said in this one stands.
    pub(crate) fn load_providers(&mut self) {
        let kept = self.store.host_providers().unwrap_or_else(|error| {
            tracing::warn!(%error, "reading what the hosts' providers offer failed");
            Default::default()
        });
        for (host, entry) in kept {
            if let Some(host) = HostId::from_slice(&host)
                && let Ok(entry) = HostEntry::decode(entry.as_slice())
            {
                self.host_set
                    .providers
                    .entry(host)
                    .or_insert(Providers(entry.providers));
                self.touched.host_set = true;
            }
        }
    }

    /// Where a trusted host's own entry said it offers to start an agent.
    pub(crate) fn folders_said(&mut self, host: HostId, folders: Vec<wire::Folder>) {
        let folders = Folders(folders);
        if self.host_set.folders.get(&host) != Some(&folders) {
            self.host_set.folders.insert(host, folders);
            self.touched.host_set = true;
        }
    }

    /// What a trusted host's experiments said on its own entry.
    pub(crate) fn experiments_said(&mut self, host: HostId, said: Experimental) {
        if self.host_set.experimental.get(&host) != Some(&said) {
            self.host_set.experimental.insert(host, said);
            self.touched.host_set = true;
        }
    }

    /// Recomputes the set, when the step moved anything it is made of, and
    /// tells every inventory stream what changed.
    pub(crate) fn publish_host_set(&mut self, out: &mut Vec<Output>) {
        if !std::mem::take(&mut self.touched.host_set) {
            return;
        }
        let fresh = self.compute_host_set();
        let held: BTreeMap<&[u8], &HostEntry> = self
            .host_set
            .published
            .iter()
            .map(|entry| (entry.host_id(), entry))
            .collect();
        let mut changed = false;
        for entry in fresh.values() {
            if held.get(entry.host_id()) != Some(&entry) {
                changed = true;
                self.publish_inventory(
                    Arc::new(inventory(inventory_event::Of::Host(entry.clone()))),
                    out,
                );
            }
        }
        for host in held.keys().filter(|host| !fresh.contains_key(**host)) {
            changed = true;
            self.publish_inventory(
                Arc::new(inventory(inventory_event::Of::HostRemoved(HostRemoved {
                    host_id: host.to_vec(),
                }))),
                out,
            );
        }
        if changed {
            self.host_set.published = fresh.into_values().collect();
            out.push(Output::Shell(ShellWork::Hosts {
                entries: self.host_set.published.clone(),
            }));
        }
    }

    fn compute_host_set(&self) -> BTreeMap<Vec<u8>, HostEntry> {
        let own_host = self.store.own_host().to_vec();
        let mut fresh = BTreeMap::new();
        for (uuid, trusted) in self.trust.store().entries() {
            let host = HostId(*uuid.as_bytes());
            if host.0.as_slice() == own_host {
                continue;
            }
            let said = self.routing.catalogue.said(host);
            fresh.insert(
                host.0.to_vec(),
                HostEntry {
                    host: Some(wire::Host {
                        host_id: host.0.to_vec(),
                        name: trusted.name.clone(),
                        version: said.map(|said| said.version.clone()).unwrap_or_default(),
                        capabilities: said.map(Said::capabilities),
                        platform: trusted.platform as i32,
                        account_signed_in: trusted.signed_in,
                    }),
                    generation: self
                        .store
                        .host_generation(&host.0)
                        .ok()
                        .flatten()
                        .unwrap_or_default(),
                    providers: self
                        .host_set
                        .providers
                        .get(&host)
                        .map(|providers| providers.0.clone())
                        .unwrap_or_default(),
                    standing: Some(Standing::Trusted(wire::Trusted {
                        reach: Some(self.reads(host)),
                        current: self.sources.ready(host),
                    })),
                    push_key: None,
                    folders: self
                        .host_set
                        .folders
                        .get(&host)
                        .map(|folders| folders.0.clone())
                        .unwrap_or_default(),
                    experimental: self
                        .host_set
                        .experimental
                        .get(&host)
                        .cloned()
                        .unwrap_or_default(),
                },
            );
        }
        for (id, entry) in self.candidate_entries(&own_host) {
            fresh.entry(id).or_insert(entry);
        }
        // This host is always trusted, here and current to itself.
        let mut own = self.host_set.own.clone().unwrap_or_default();
        own.host.get_or_insert_with(wire::Host::default).host_id = own_host.clone();
        own.generation = self.options.generation;
        for offered in &mut own.providers {
            offered.accounts = self.host_set.accounts.of(&offered.provider);
        }
        own.standing = Some(Standing::Trusted(wire::Trusted {
            reach: Some(trusted::Reach::Here(wire::Here {})),
            current: true,
        }));
        fresh.insert(own_host, own);
        fresh
    }

    /// Every host this profile does not trust that discovery finds or a
    /// neighbor announces, by id. A cloud relay a neighbor names is not one,
    /// and nor is a phone: nothing pairs with a relay, and a phone shows no
    /// pairing code, so it only ever joins a pairing another host offers.
    fn candidate_entries(&self, own_host: &[u8]) -> BTreeMap<Vec<u8>, HostEntry> {
        let untrusted = |host: HostId| {
            host.0.as_slice() != own_host
                && self.trust.store().entry(Uuid::from_bytes(host.0)).is_none()
        };
        let mut found = BTreeMap::new();
        for candidate in &self.host_set.candidates {
            if !untrusted(candidate.host) {
                continue;
            }
            found.entry(candidate.host.0.to_vec()).or_insert(HostEntry {
                host: Some(wire::Host {
                    host_id: candidate.host.0.to_vec(),
                    name: candidate.name.clone(),
                    ..wire::Host::default()
                }),
                standing: Some(Standing::Candidate(wire::Candidate {
                    addrs: candidate.addrs.clone(),
                    pairing_open: candidate.pairing_open,
                    ..wire::Candidate::default()
                })),
                ..HostEntry::default()
            });
        }
        for (host, said, relays) in self.routing.catalogue.claimed() {
            if !untrusted(host) || said.cloud_relay || said.platform.is_phone() {
                continue;
            }
            let mut announced_by: Vec<wire::Host> =
                relays.iter().map(|relay| self.announcer(*relay)).collect();
            // Nearest route first, as calls take them: a paired host
            // forwards on any plan, the cloud relay only on a paid one.
            announced_by.sort_by_key(wire::Host::is_cloud_relay);
            let entry = found.entry(host.0.to_vec()).or_insert_with(|| HostEntry {
                standing: Some(Standing::Candidate(wire::Candidate::default())),
                ..HostEntry::default()
            });
            // What the host said of itself in its announcement is fuller
            // than what discovery's advertisement carries.
            let name = entry
                .host
                .as_ref()
                .map(|host| host.name.clone())
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| said.name.clone());
            entry.host = Some(wire::Host {
                host_id: host.0.to_vec(),
                name,
                version: said.version.clone(),
                capabilities: Some(said.capabilities()),
                platform: said.platform as i32,
                account_signed_in: said.signed_in,
            });
            if let Some(Standing::Candidate(candidate)) = &mut entry.standing {
                candidate.announced_by = announced_by;
            }
        }
        found
    }

    /// A neighbor announcing a candidate, as a client is told of it: a
    /// paired host by the name its trust entry keeps. Whether it is the
    /// cloud relay comes from how this host admitted the link, never from
    /// what the neighbor said, since that decides whether the plan matters.
    fn announcer(&self, relay: HostId) -> wire::Host {
        let said = self.routing.catalogue.said(relay);
        let name = self
            .trust
            .store()
            .entry(Uuid::from_bytes(relay.0))
            .map(|trusted| trusted.name.clone())
            .or_else(|| said.map(|said| said.name.clone()))
            .unwrap_or_default();
        wire::Host {
            host_id: relay.0.to_vec(),
            name,
            version: said.map(|said| said.version.clone()).unwrap_or_default(),
            capabilities: Some(wire::HostCapabilities {
                cloud_relay: self.routing.links.is_relay(relay),
            }),
            platform: said.map_or(wire::Platform::Unspecified, |said| said.platform) as i32,
            account_signed_in: said.and_then(|said| said.signed_in),
        }
    }

    /// The kind of route calls to `host` take now, however it reads:
    /// local when the direct link they take is carried on a network both
    /// hosts are on, unspecified while none lists it.
    pub fn route_kind(&self, host: HostId) -> RouteKind {
        match self.presence.view(host).route() {
            Some(Route::Via(_)) => RouteKind::Relay,
            Some(Route::Direct(link)) => match self.routing.links.link(link) {
                Some(up) => match up.kind {
                    CarrierKind::Direct if up.lan => RouteKind::Local,
                    CarrierKind::Direct => RouteKind::Direct,
                    CarrierKind::Ssh => RouteKind::Ssh,
                    CarrierKind::Relay | CarrierKind::Forwarded => RouteKind::Relay,
                },
                None => RouteKind::Unspecified,
            },
            None => RouteKind::Unspecified,
        }
    }

    /// How `host` reads, as every client is told: online over the kind of
    /// route its calls take while a link of its own is up, away while the
    /// relay refuses to forward to it for the account's plan, and offline
    /// otherwise, with why the last dial failed.
    /// A host that said it no longer trusts this one reads offline as
    /// revoked, whatever route still reaches it.
    pub fn reads(&self, host: HostId) -> trusted::Reach {
        let revoked = self.routing.catalogue.revoked(host);
        let via = self.route_kind(host);
        match self.presence.view(host).presence {
            Presence::Online if !revoked && via != RouteKind::Unspecified => {
                trusted::Reach::Online(wire::Online::via(via))
            }
            Presence::Away if !revoked && via != RouteKind::Unspecified => {
                trusted::Reach::Away(wire::Away {})
            }
            _ => trusted::Reach::Offline(wire::Offline {
                last_dial_error: self.host_set.dial_errors.get(&host).cloned(),
                revoked,
            }),
        }
    }
}
