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
//! The other profiles this machine runs are never candidates: the one
//! person has them all already.
//!
//! An entry is fresh, the dot every client draws, until a person looks at
//! the list: a candidate found nearby or on the account, or a paired host
//! another one introduced. The store keeps which were looked at and which
//! are ignored; an ignored host stays listed, so it can be restored
//! whether or not it is around.
//!
//! A step that moves anything an entry is made of recomputes the set as it
//! ends and tells every inventory stream what changed, so an opening and
//! the deltas after it describe one sequence.

use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::sync::Arc;

use prost::Message as _;
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use wire::host_entry::Standing;
use wire::{HostEntry, HostRemoved, RouteKind, inventory_event, trusted};

use crate::catalogue::Said;
use crate::ids::{CallId, HostId};
use crate::io::{Output, ShellWork};
use crate::payload::{CallError, CarrierKind, Status};
use crate::presence::{Presence, Route};
use crate::serve::inventory;
use crate::trust::{Role, TrustChange};
use crate::{Daemon, codec};

/// How many unpaired hosts nearby are still a home: with more, only the
/// account's raise the dot, since the rest are an office's strangers.
const NEARBY_MOST: usize = 3;

/// A machine discovery found in this profile's scope.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Candidate {
    pub host: HostId,
    pub name: String,
    pub addrs: Vec<String>,
    /// The operating system it says it runs.
    pub platform: wire::Platform,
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

/// What a trusted server said of itself as a place for sandboxes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct AsServer(#[serde(with = "codec::message")] wire::SandboxServer);

/// What a trusted host said of its `gh`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct ItsGitHub(#[serde(with = "codec::message")] wire::GitHubOnHost);

/// What commands in a trusted host's terminals wait to be allowed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Waiting(#[serde(with = "codec::messages")] Vec<wire::ApprovalRequest>);

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct HostSet {
    /// This host's entry as the driver describes it.
    #[serde(with = "codec::optional")]
    own: Option<HostEntry>,
    candidates: Vec<Candidate>,
    /// The other profiles this machine runs, by their host ids.
    own_profiles: BTreeSet<HostId>,
    /// Whether each device is the person's own, of those they said it of.
    #[serde(default)]
    said_yours: BTreeMap<HostId, bool>,
    /// Whether the account pays for what the relay carries between its
    /// hosts, as the relay last said; None before it has.
    pays: Option<bool>,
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
    #[serde(default)]
    sandbox_servers: BTreeMap<HostId, AsServer>,
    #[serde(default)]
    github: BTreeMap<HostId, ItsGitHub>,
    #[serde(default)]
    approvals: BTreeMap<HostId, Waiting>,
    /// The set as last published, by host id.
    #[serde(with = "codec::messages")]
    published: Vec<HostEntry>,
}

/// Whether a paired device is the person's own; None where they are to be
/// asked. A phone or a computer on the same amux account is theirs. A server
/// on it is too, but an agent there may be running for others, so they are
/// asked once, as they are of any device off the account.
pub fn is_yours(said: Option<bool>, on_account: bool, platform: wire::Platform) -> Option<bool> {
    let known = on_account && platform != wire::Platform::Linux;
    said.or_else(|| known.then_some(true))
}

impl HostSet {
    /// The set as last published: what an inventory opening lists.
    pub fn published(&self) -> &[HostEntry] {
        &self.published
    }

    /// What this host itself runs on.
    pub(crate) fn own_platform(&self) -> wire::Platform {
        self.own
            .as_ref()
            .map(HostEntry::platform)
            .unwrap_or_default()
    }

    /// Whether `host` is another profile this machine runs.
    pub(crate) fn is_own_profile(&self, host: HostId) -> bool {
        self.own_profiles.contains(&host)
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

    /// The other profiles this machine runs now.
    pub(crate) fn own_profiles(&mut self, hosts: Vec<HostId>) {
        self.host_set.own_profiles = hosts.into_iter().collect();
        self.touched.host_set = true;
    }

    /// Everything the person said of whose their devices are.
    pub(crate) fn said_yours(&mut self, said: BTreeMap<HostId, bool>) {
        self.host_set.said_yours = said;
        self.touched.host_set = true;
    }

    /// Keeps whether the account pays, and says whether that changed.
    pub(crate) fn account_pays(&mut self, pays: bool) -> bool {
        let changed = self.host_set.pays.replace(pays) != Some(pays);
        self.touched.host_set |= changed;
        changed
    }

    /// Whether the account is known not to pay, so that the relay forwards
    /// nothing between its hosts.
    pub(crate) fn is_on_a_free_plan(&self) -> bool {
        self.host_set.pays == Some(false)
    }

    /// Ignores a host on the list that is not paired, or stops ignoring it.
    pub(crate) fn set_ignored(
        &mut self,
        call: CallId,
        host: HostId,
        ignored: bool,
        out: &mut Vec<Output>,
    ) -> Result<(), CallError> {
        let listed = self
            .host_set
            .published
            .iter()
            .find(|entry| entry.host_id() == host.0 && entry.candidate().is_some())
            .map(|entry| (entry.name().to_owned(), entry.platform()));
        if let Some((name, platform)) = listed {
            self.know(host, name, platform, ignored)?;
        }
        out.push(Output::EndCall {
            call,
            status: Status::Ok,
        });
        Ok(())
    }

    /// What a paired host is called.
    pub(crate) fn paired_name(&self, host: HostId) -> Option<String> {
        let own = self.host_set.own.as_ref();
        self.trust().device_name(
            Uuid::from_bytes(host.0),
            own.map_or("", HostEntry::name),
            self.host_set.own_platform(),
        )
    }

    /// What a host that is or was paired is called.
    fn name_of(&self, host: HostId) -> String {
        self.paired_name(host).unwrap_or_else(|| {
            self.known_devices()
                .remove(host.0.as_slice())
                .map(|device| device.name)
                .unwrap_or_default()
        })
    }

    /// Whether this profile is signed in to an account.
    pub(crate) fn signed_in(&self) -> bool {
        self.host_set
            .own
            .as_ref()
            .and_then(|own| own.host.as_ref())
            .and_then(|host| host.account_signed_in)
            .unwrap_or_default()
    }

    /// Whether the person ignores `host`.
    pub(crate) fn ignores(&self, host: HostId) -> bool {
        self.known_devices()
            .get(host.0.as_slice())
            .is_some_and(|device| device.ignored)
    }

    /// Keeps that a host not paired is ignored, or is no news.
    pub(crate) fn know(
        &mut self,
        host: HostId,
        name: String,
        platform: wire::Platform,
        ignored: bool,
    ) -> Result<(), CallError> {
        self.store.put_known_device(&store::KnownDevice {
            host_id: host.0.to_vec(),
            name,
            platform: platform as i32,
            ignored,
        })?;
        self.touched.host_set = true;
        Ok(())
    }

    /// The person looked at the list: nothing on it is fresh any more.
    pub(crate) fn devices_seen(
        &mut self,
        call: CallId,
        out: &mut Vec<Output>,
    ) -> Result<(), CallError> {
        let fresh: Vec<HostEntry> = self
            .host_set
            .published
            .iter()
            .filter(|entry| entry.fresh)
            .cloned()
            .collect();
        for entry in fresh {
            let Some(host) = HostId::from_slice(entry.host_id()) else {
                continue;
            };
            if entry.trusted().is_some() {
                let host = Uuid::from_bytes(host.0);
                self.change_trust(TrustChange::Looked { host }, None, out);
            } else {
                self.know(host, entry.name().to_owned(), entry.platform(), false)?;
            }
        }
        out.push(Output::EndCall {
            call,
            status: Status::Ok,
        });
        Ok(())
    }

    /// The hosts not paired that the store still knows something of.
    fn known_devices(&self) -> BTreeMap<Vec<u8>, store::KnownDevice> {
        let known = self.store.known_devices().unwrap_or_else(|error| {
            tracing::warn!(%error, "reading the devices not paired failed");
            Vec::new()
        });
        known
            .into_iter()
            .map(|device| (device.host_id.clone(), device))
            .collect()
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

    /// What a trusted host said of itself as a place for sandboxes.
    pub(crate) fn sandbox_server_said(&mut self, host: HostId, said: Option<wire::SandboxServer>) {
        let said = said.map(AsServer);
        let before = match said.clone() {
            Some(said) => self.host_set.sandbox_servers.insert(host, said),
            None => self.host_set.sandbox_servers.remove(&host),
        };
        if before != said {
            self.touched.host_set = true;
        }
    }

    /// What a trusted host said of GitHub's program there.
    pub(crate) fn github_said(&mut self, host: HostId, said: Option<wire::GitHubOnHost>) {
        let said = said.map(ItsGitHub);
        let before = match said.clone() {
            Some(said) => self.host_set.github.insert(host, said),
            None => self.host_set.github.remove(&host),
        };
        if before != said {
            self.touched.host_set = true;
        }
    }

    /// What a trusted host said waits to be allowed in its terminals.
    pub(crate) fn approvals_said(&mut self, host: HostId, said: Vec<wire::ApprovalRequest>) {
        let said = (!said.is_empty()).then_some(Waiting(said));
        let before = match said.clone() {
            Some(said) => self.host_set.approvals.insert(host, said),
            None => self.host_set.approvals.remove(&host),
        };
        if before != said {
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
                        paired_at_ms: trusted.paired_at_ms,
                        last_seen_ms: trusted.last_seen_ms,
                        introduced_by: trusted
                            .introduced_by
                            .map(|by| self.name_of(by))
                            .unwrap_or_default(),
                        sandbox: matches!(trusted.role, Role::Sandbox { .. }),
                        controls: trusted.role == Role::Controller,
                        yours: match trusted.role {
                            Role::Peer => is_yours(
                                self.host_set.said_yours.get(&host).copied(),
                                trusted.on_account,
                                trusted.platform,
                            ),
                            _ => None,
                        },
                    })),
                    push_key: None,
                    fresh: !trusted.seen && !matches!(trusted.role, Role::Sandbox { .. }),
                    folders: self
                        .host_set
                        .folders
                        .get(&host)
                        .map(|folders| folders.0.clone())
                        .unwrap_or_default(),
                    sandbox_server: self
                        .host_set
                        .sandbox_servers
                        .get(&host)
                        .map(|said| said.0.clone()),
                    github: self.host_set.github.get(&host).map(|said| said.0.clone()),
                    approvals: self
                        .host_set
                        .approvals
                        .get(&host)
                        .map(|said| said.0.clone())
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
            yours: Some(true),
            ..wire::Trusted::default()
        }));
        fresh.insert(own_host, own);
        fresh
    }

    /// Every host this profile does not trust that discovery finds or a
    /// neighbor announces, by id. A cloud relay a neighbor names is not one,
    /// and nor is a phone, which nothing can dial: nothing pairs with a
    /// relay, and a phone always does the asking. Nor is a sandbox, which
    /// was given the devices that control it when it was made, nor another
    /// profile of this machine.
    fn candidate_entries(&self, own_host: &[u8]) -> BTreeMap<Vec<u8>, HostEntry> {
        let untrusted = |host: HostId| {
            host.0.as_slice() != own_host
                && !self.host_set.own_profiles.contains(&host)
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
                    platform: candidate.platform as i32,
                    ..wire::Host::default()
                }),
                standing: Some(Standing::Candidate(wire::Candidate {
                    addrs: candidate.addrs.clone(),
                    ..wire::Candidate::default()
                })),
                ..HostEntry::default()
            });
        }
        for (host, said, relays) in self.routing.catalogue.claimed() {
            if !untrusted(host) || said.cloud_relay || said.sandbox || said.platform.is_phone() {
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
        self.mark_candidates(&mut found, untrusted);
        found
    }

    /// Says which candidates are ignored, which are fresh and which need
    /// Pro, and lists the ignored ones that are not around.
    fn mark_candidates(
        &self,
        found: &mut BTreeMap<Vec<u8>, HostEntry>,
        untrusted: impl Fn(HostId) -> bool,
    ) {
        let nearby = found
            .values()
            .filter_map(HostEntry::candidate)
            .filter(|candidate| candidate.nearby())
            .count();
        let known = self.known_devices();
        for (id, entry) in found.iter_mut() {
            let candidate = entry.candidate().expect("only candidates are found");
            let on_the_account = candidate
                .announced_by
                .iter()
                .any(wire::Host::is_cloud_relay);
            let close = candidate.nearby() && nearby <= NEARBY_MOST;
            let fresh = !known.contains_key(id) && (on_the_account || close);
            let needs_pro = self.is_on_a_free_plan() && candidate.relay_only();
            entry.fresh = fresh;
            if let Some(Standing::Candidate(candidate)) = &mut entry.standing {
                candidate.needs_pro = needs_pro;
            }
        }
        for (id, device) in known.into_iter().filter(|(_, device)| device.ignored) {
            if !HostId::from_slice(&id).is_some_and(&untrusted) {
                continue;
            }
            let entry = found.entry(id.clone()).or_insert_with(|| HostEntry {
                host: Some(wire::Host {
                    host_id: id,
                    name: device.name,
                    platform: device.platform,
                    ..wire::Host::default()
                }),
                standing: Some(Standing::Candidate(wire::Candidate::default())),
                ..HostEntry::default()
            });
            if let Some(Standing::Candidate(candidate)) = &mut entry.standing {
                candidate.ignored = true;
            }
        }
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
                ..wire::HostCapabilities::default()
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
                    // A stream into the link socket: an SSH session's, or
                    // the line between a sandbox and the computer it runs
                    // on, which the socket cannot tell from one.
                    CarrierKind::Ssh if self.shares_a_computer(host) => RouteKind::Local,
                    CarrierKind::Ssh => RouteKind::Ssh,
                    CarrierKind::Relay | CarrierKind::Forwarded => RouteKind::Relay,
                },
                None => RouteKind::Unspecified,
            },
            None => RouteKind::Unspecified,
        }
    }

    /// Whether `host` is a sandbox, or the computer this sandbox runs on.
    fn shares_a_computer(&self, host: HostId) -> bool {
        let role = self.trust().role(Uuid::from_bytes(host.0));
        matches!(role, Some(Role::Sandbox { .. })) || self.is_over_line(host)
    }

    /// How `host` reads, as every client is told: online over the kind of
    /// route its calls take while a link of its own is up, away while the
    /// relay refuses to forward to it for the account's plan, and offline
    /// otherwise, with why the last dial failed.
    /// A host that said it no longer trusts this one reads offline as
    /// revoked, whatever route still reaches it. A sandbox is asleep instead
    /// of offline.
    pub fn reads(&self, host: HostId) -> trusted::Reach {
        let role = self.trust().role(Uuid::from_bytes(host.0));
        let revoked = self.routing.catalogue.revoked(host);
        let via = self.route_kind(host);
        match self.presence.view(host).presence {
            Presence::Online if !revoked && via != RouteKind::Unspecified => {
                trusted::Reach::Online(wire::Online::via(via))
            }
            Presence::Away if !revoked && via != RouteKind::Unspecified => {
                trusted::Reach::Away(wire::Away {})
            }
            _ if matches!(role, Some(Role::Sandbox { .. })) => {
                trusted::Reach::Asleep(wire::Asleep {})
            }
            _ => trusted::Reach::Offline(wire::Offline {
                last_dial_error: self.host_set.dial_errors.get(&host).cloned(),
                revoked,
            }),
        }
    }
}

#[cfg(test)]
mod tests;
