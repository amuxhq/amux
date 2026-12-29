//! Replica sources: how the core keeps its replicas of other hosts' agents
//! current.
//!
//! Every trusted host with a route has one follower. It holds the host's
//! FollowAgents call: at the stream's CaughtUp it records the host's
//! generation, writes the rows the host lists and drops the ones it no
//! longer lists, and only then marks the host ready. That is what
//! "reachable" means for a source.
//!
//! Every replica agent of a ready host may have one source: one
//! FollowSession call to the origin. The agents the store remembers of a host get theirs
//! as the host's inventory is subscribed, in the same step, so a launch
//! reconciles in one round trip to each host rather than two; the
//! inventory's CaughtUp confirms them, and drops any for an agent the host
//! no longer lists. A source asks for a tail of K, and with a block also
//! says its cursor and the origin generation the cursor was taken under;
//! the origin answers what changed since when that weighs no more than a
//! tail may and the generation is the one it runs, and a Reset and a fresh
//! tail otherwise. Every stream opens with the origin's generation, which
//! the block takes at its Reset, so a rewound origin (an unclean reboot
//! mints the same orders and revisions again for different content) resets
//! each of its replicas on that replica's own stream, forgetting every row
//! of the old generation. A source holds a catch-up until the origin's
//! CaughtUp and then absorbs it in one step, so the block is never left
//! half-replaced by a stream that died midway; the cursor moves to the
//! revision CaughtUp carries, then per live record. Records are absorbed
//! before they are answered to anyone. A stream that ends is Detached to
//! local subscribers and opened again after the cursor with backoff while
//! the host stays reachable. A source for an exited agent closes once its
//! catch-up has landed.
//!
//! Which agents get a source is the [`SourcePolicy`], read by one sweep
//! after every inventory catch-up and change and once when the policy
//! changes; a client's Subscribe opens one for any agent the policy
//! skipped. Under `OnDemand` the sweep keeps exactly the agents a client is
//! subscribed to.
//!
//! A follower or source is opened, and opened again after its backoff, only
//! by a timer, so it is always opened by a step that holds the store, never
//! by one that reports a link.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use store::{Absorb, AgentKey, AgentRow, Entry, Marker, Record, StoreError, TurnEntry};
use wire::{
    Agent, AgentRemoved, FollowSessionRequest, Item, ListEntriesResponse, ListItemsResponse,
    ListMessagesResponse, SessionEvent, inventory_event, session_event,
};

use crate::ids::{AgentId, CallId, HostId, TimerId};
use crate::io::{Output, ParentSays, ShellWork, SourcePolicy};
use crate::payload::{Answer, CallError, PeerFailure, PeerReply, PeerRequest, Response, Status};
use crate::peers::{Asked, Page, Waiting};
use crate::presence::Route;
use crate::serve::{Key, answered, event, inventory};
use crate::trust::Role;
use crate::{Daemon, codec};

/// Each replica this profile holds and the stream that feeds it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Sources {
    policy: SourcePolicy,
    /// The hosts this profile trusts, as the shell last said.
    trusted: BTreeSet<HostId>,
    /// Whether the shell has said which hosts it trusts yet.
    told_trust: bool,
    /// One per trusted host.
    followers: BTreeMap<HostId, Follower>,
    /// Hosts whose inventory has caught up on the current stream, by the
    /// session that stream is. A session ends with its stream.
    ready: BTreeMap<HostId, u64>,
    /// Hosts whose inventory is subscribed but has not caught up, by the
    /// session it will confirm: the sources opened with it are current
    /// from the start, so one that is lost waits out its backoff like any
    /// other rather than ending.
    following: BTreeMap<HostId, u64>,
    last_session: u64,
    /// Open sources, each under the host session it belongs to.
    open: BTreeMap<Key, Source>,
    /// Exited agents whose catch-up has landed: nothing more will come, so
    /// no source opens for them until their host lists them live again.
    settled: BTreeSet<Key>,
    /// Exited agents whose source was opened again to settle them.
    settling: BTreeSet<Key>,
}

/// One trusted host's inventory, followed while the host has a route.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Follower {
    /// The wait before the next stream once one is lost; none until one
    /// is, and none again once the host has no route.
    backoff: Option<Backoff>,
    state: Following,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
enum Following {
    /// No route reaches the host: followed once one does.
    #[default]
    Idle,
    /// To be followed when its timer fires, which is now.
    Due,
    /// A stream on `route` was lost: followed again after the backoff, or
    /// at once if the host's route is no longer that one. A host that goes
    /// away and comes back, or comes back on a new link before the loss is
    /// read, is followed as soon as that is seen.
    Waiting {
        route: Option<Route>,
    },
    Streaming(Box<Inventory>),
}

/// An inventory call in flight, and what it has listed before its
/// CaughtUp.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Inventory {
    call: CallId,
    session: u64,
    /// The route calls to the host took as the stream was opened.
    route: Option<Route>,
    caught_up: bool,
    /// A stream before this one, which lagged, had caught up.
    caught_up_before: bool,
    generation: Option<u64>,
    listed: BTreeMap<Vec<u8>, Listed>,
    /// This host's own agents whose parent lives on the host, as they were
    /// when the listing was asked for: only they are judged by it.
    children: BTreeSet<Key>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Listed(#[serde(with = "codec::message")] Agent);

/// One replica agent's source.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Source {
    session: u64,
    backoff: Option<Backoff>,
    feeding: Feeding,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
enum Feeding {
    Streaming {
        call: CallId,
        /// The origin's, from the stream's Opening.
        generation: Option<u64>,
        /// The origin's replay so far, until the CaughtUp that ends it;
        /// None from then on, when each record is absorbed as it comes.
        catch_up: Option<CatchUp>,
    },
    /// Lost: opened again when its backoff timer fires.
    Waiting,
}

/// The origin's replay, held until the CaughtUp that ends it: a tail
/// replaces the block, so it is absorbed whole or not at all.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct CatchUp {
    /// The origin sent a Reset, or this was a tail request: what arrives
    /// replaces the block.
    reset: bool,
    #[serde(with = "codec::messages")]
    events: Vec<SessionEvent>,
}

/// Doubling backoff between reconnects, from the first wait to the
/// ceiling; reset once a stream has caught up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Backoff {
    next_ms: u64,
}

impl Sources {
    /// Whether the shell has said which hosts this profile trusts.
    pub(crate) fn knows_trust(&self) -> bool {
        self.told_trust
    }

    /// The hosts this profile trusts, as last said.
    pub(crate) fn trusted(&self) -> impl Iterator<Item = HostId> + '_ {
        self.trusted.iter().copied()
    }

    /// Whether this profile trusts `host`, as last said.
    pub(crate) fn trusts(&self, host: HostId) -> bool {
        self.trusted.contains(&host)
    }

    /// Whether `session` is the one `host`'s agents are sourced under now,
    /// caught up or still following.
    fn is_current(&self, host: HostId, session: u64) -> bool {
        self.ready.get(&host) == Some(&session) || self.following.get(&host) == Some(&session)
    }

    /// The replica agents with a source open now.
    pub fn open(&self) -> impl Iterator<Item = AgentKey> + '_ {
        self.open.keys().map(Key::agent_key)
    }

    /// Whether `host`'s inventory has caught up on a live stream, so its
    /// agents may have sources.
    pub fn ready(&self, host: HostId) -> bool {
        self.ready.contains_key(&host)
    }

    /// The session a page of `agent`'s history is asked of `host` under:
    /// the host's once its inventory has caught up, or the agent's own
    /// source's once that has. A source opens with the inventory and may
    /// catch up first, and its copy then reads as current, so what lies
    /// below it must be reachable too. Before either, the copy may be of a
    /// generation the origin has left, which a page must not join.
    fn page_session(&self, host: HostId, agent: &AgentKey) -> Option<u64> {
        self.ready.get(&host).copied().or_else(|| {
            let source = self.open.get(&Key::from(agent))?;
            matches!(source.feeding, Feeding::Streaming { catch_up: None, .. })
                .then_some(source.session)
        })
    }

    pub fn policy(&self) -> SourcePolicy {
        self.policy
    }

    /// Every inventory session the sources name.
    pub(crate) fn sessions(&self, out: &mut Vec<u64>) {
        out.extend(self.ready.values().chain(self.following.values()).copied());
        out.extend(self.open.values().map(|source| source.session));
        out.extend(
            self.followers
                .values()
                .filter_map(|follower| match &follower.state {
                    Following::Streaming(inventory) => Some(inventory.session),
                    _ => None,
                }),
        );
    }

    /// The sources with their calls and sessions under canonical ids, and
    /// no backoff or count of sessions begun.
    pub(crate) fn canonical(&self, ids: &crate::fingerprint::Ids) -> Sources {
        let mut sources = self.clone();
        sources.last_session = 0;
        for session in sources
            .ready
            .values_mut()
            .chain(sources.following.values_mut())
        {
            *session = ids.sessions.get(*session);
        }
        for source in sources.open.values_mut() {
            source.session = ids.sessions.get(source.session);
            source.backoff = None;
            if let Feeding::Streaming { call, .. } = &mut source.feeding {
                *call = ids.calls.get(*call);
            }
        }
        for follower in sources.followers.values_mut() {
            follower.backoff = None;
            if let Following::Streaming(inventory) = &mut follower.state {
                inventory.call = ids.calls.get(inventory.call);
                inventory.session = ids.sessions.get(inventory.session);
            }
        }
        sources
    }

    /// How the replica agent's source stands now, without the call it
    /// streams on or the length of its backoff.
    pub fn standing(&self, agent: &AgentKey) -> Standing {
        let key = Key::from(agent);
        let Some(source) = self.open.get(&key) else {
            return Standing::Closed {
                settled: self.settled.contains(&key),
            };
        };
        match &source.feeding {
            Feeding::Streaming {
                generation,
                catch_up,
                ..
            } => Standing::Streaming {
                generation: *generation,
                holding: catch_up
                    .as_ref()
                    .map(|held| (held.reset, held.events.len())),
            },
            Feeding::Waiting => Standing::Waiting,
        }
    }
}

/// How one replica agent's source stands: everything its next steps depend
/// on but the numbering of its calls and the length of its waits, so a
/// checker can tell two states apart by what they will go on to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Standing {
    /// No source is open; settled once the agent's exit has landed, when
    /// none opens again until its host lists it live.
    Closed { settled: bool },
    /// A stream is open: the origin's generation from its Opening, and
    /// the replay it holds until the origin's CaughtUp (whether it
    /// replaces the block, and how many events); none once it has caught
    /// up.
    Streaming {
        generation: Option<u64>,
        holding: Option<(bool, usize)>,
    },
    /// The stream was lost: it opens again when its backoff timer fires.
    Waiting,
}

impl Daemon {
    /// The replicas' sources, for reading.
    pub fn sources(&self) -> &Sources {
        &self.sources
    }

    fn is_own_host(&self, host: &[u8]) -> bool {
        host == self.store.own_host()
    }

    fn arm_now(&self, id: TimerId, out: &mut Vec<Output>) {
        out.push(Output::ArmTimer {
            id,
            at_ms: self.timers.now_ms,
        });
    }

    /// The wait `backoff` gives now, created at the settings' first wait.
    fn wait(&self, backoff: &mut Option<Backoff>, caught_up: bool) -> u64 {
        let first = self.settings.source_backoff_ms.max(1);
        let max = self.settings.source_backoff_max_ms.max(first);
        let backoff = backoff.get_or_insert(Backoff { next_ms: first });
        if caught_up {
            backoff.next_ms = first;
        }
        let wait = backoff.next_ms.min(max);
        backoff.next_ms = (wait * 2).min(max);
        wait
    }

    /// The route calls to `host` take now.
    fn route_now(&self, host: HostId) -> Option<Route> {
        self.presence.view(host).route()
    }

    fn reachable(&self, host: HostId) -> bool {
        !self.routing.links.routes_to(host).is_empty()
    }

    fn hang_up(&mut self, call: CallId, out: &mut Vec<Output>) {
        self.pending.peers.waiting.remove(&call);
        out.push(Output::HangUp { call });
    }

    // --- trust and policy ------------------------------------------------------

    /// The hosts this profile trusts now. A host no longer trusted is
    /// followed no more and its replicas go; this host's own agents whose
    /// parent lives there carry on, and the reports they owe it go with
    /// the outbox's next pass.
    /// The paired hosts as the trust store holds them now: followed anew
    /// only when they moved, or the first time trust is known.
    pub(crate) fn trusted_if_moved(&mut self, hosts: Vec<HostId>, out: &mut Vec<Output>) {
        let own = self.store.own_host().to_vec();
        let moved = hosts
            .iter()
            .filter(|host| host.0 != *own)
            .copied()
            .collect::<BTreeSet<_>>()
            != self.sources.trusted;
        if moved || !self.sources.told_trust {
            self.trusted(hosts, out);
        }
    }

    pub(crate) fn trusted(&mut self, hosts: Vec<HostId>, out: &mut Vec<Output>) {
        let own = self.store.own_host().to_vec();
        let trusted: BTreeSet<HostId> = hosts.into_iter().filter(|host| host.0 != *own).collect();
        let gone: Vec<HostId> = self.sources.trusted.difference(&trusted).copied().collect();
        let added: Vec<HostId> = trusted.difference(&self.sources.trusted).copied().collect();
        self.sources.trusted = trusted.clone();
        self.sources.told_trust = true;
        // A host paired now, or one known before trust was, is dialled.
        for host in added {
            self.reach_host(host, out);
        }
        for host in gone {
            self.stop_reaching(host, out);
            self.unfollow(host, out);
        }
        // Told before its agents go, so that nobody takes one of them for
        // deleted: what was written to it is still theirs.
        self.publish_host_set(out);
        if let Err(error) = self.drop_untrusted(out) {
            tracing::warn!(%error, "dropping an untrusted host's replicas failed");
        }
        for host in trusted {
            self.follow_if_reachable(host, out);
        }
    }

    fn drop_untrusted(&mut self, out: &mut Vec<Output>) -> Result<(), StoreError> {
        let untrusted: Vec<AgentKey> = self
            .store
            .agents()?
            .into_iter()
            .map(|row| row.agent)
            .filter(|key| {
                !self.is_own_host(&key.host)
                    && HostId::from_slice(&key.host).is_none_or(|host| !self.is_paired(host))
            })
            .collect();
        for key in &untrusted {
            self.drop_replica(key, false, out)?;
        }
        // The outbox drops what is owed to agents there.
        self.deliveries_due();
        Ok(())
    }

    /// Sets which replica agents keep a source open, and sweeps once.
    pub(crate) fn set_policy(&mut self, policy: SourcePolicy, out: &mut Vec<Output>) {
        if self.sources.policy != policy {
            self.sources.policy = policy;
            self.sweep_sources(out);
        }
    }

    // --- followers -------------------------------------------------------------

    /// After each step, for every host whose routes or presence it moved:
    /// a trusted host a route reaches again is followed, and one whose
    /// route changed while it waited out a backoff is followed at once.
    pub(crate) fn follow_touched(&mut self, out: &mut Vec<Output>) {
        for host in self.touched.hosts.clone() {
            self.follow_if_reachable(host, out);
        }
    }

    /// A device that controls this sandbox may take its agents' reports again
    /// once a route reaches it: no follower says so, as one does of a host
    /// that is followed.
    pub(crate) fn owe_touched(&mut self) {
        let back = |host: &HostId| {
            !self.sources.trusts(*host) && self.reachable(*host) && self.is_paired(*host)
        };
        if self.touched.hosts.iter().any(back) {
            self.deliveries_due();
        }
    }

    /// Whether `host` is paired with this one, followed or not: a sandbox
    /// follows none of the devices that control it, and owes them reports.
    pub(crate) fn is_paired(&self, host: HostId) -> bool {
        self.sources.trusts(host)
            || self.trust().role(uuid::Uuid::from_bytes(host.0)) == Some(Role::Controller)
    }

    fn follow_if_reachable(&mut self, host: HostId, out: &mut Vec<Output>) {
        if !self.sources.trusted.contains(&host) {
            return;
        }
        let reachable = self.reachable(host);
        let route = self.route_now(host);
        let follower = self.sources.followers.entry(host).or_default();
        match &follower.state {
            Following::Idle if reachable => follower.state = Following::Due,
            Following::Waiting { route: followed } if *followed != route => {
                if reachable {
                    follower.state = Following::Due;
                } else {
                    follower.state = Following::Idle;
                    follower.backoff = None;
                    out.push(Output::CancelTimer {
                        id: TimerId::Follow(host),
                    });
                    return;
                }
            }
            _ => return,
        }
        self.arm_now(TimerId::Follow(host), out);
    }

    /// The host's follow timer fired: its inventory is subscribed, if it is
    /// still trusted and a route reaches it.
    pub(crate) fn follow_due(&mut self, host: HostId, out: &mut Vec<Output>) {
        if !self.sources.trusted.contains(&host) {
            return;
        }
        let reachable = self.reachable(host);
        let follower = self.sources.followers.entry(host).or_default();
        match follower.state {
            Following::Due | Following::Waiting { .. } if !reachable => {
                follower.state = Following::Idle;
                follower.backoff = None;
            }
            Following::Due | Following::Waiting { .. } => {
                let route = self.route_now(host);
                self.begin_following(host, None, false, route, out);
            }
            Following::Idle | Following::Streaming(_) => {}
        }
    }

    /// Something that kept the host from taking this host's calls is gone:
    /// every backoff on it is cut short.
    pub(crate) fn sources_try_again(&mut self, host: HostId, out: &mut Vec<Output>) {
        if let Some(follower) = self.sources.followers.get_mut(&host)
            && matches!(follower.state, Following::Waiting { .. })
        {
            follower.backoff = None;
            follower.state = Following::Due;
            self.arm_now(TimerId::Follow(host), out);
        }
        let waiting: Vec<Key> = self
            .sources
            .open
            .iter()
            .filter(|(key, source)| {
                key.host == host.0 && matches!(source.feeding, Feeding::Waiting)
            })
            .map(|(key, _)| key.clone())
            .collect();
        for key in waiting {
            if let Some(source) = self.sources.open.get_mut(&key) {
                source.backoff = None;
            }
            if let Some(agent) = AgentId::from_slice(&key.agent) {
                self.arm_now(TimerId::Source(host, agent), out);
            }
        }
    }

    /// Begins a host's inventory session: the number its sources are keyed
    /// by until its stream ends. Under the `Listed` policy this also opens
    /// a source for every live agent the store remembers of the host, so
    /// their calls leave with the inventory's; the session is confirmed when
    /// the inventory catches up, and an agent it no longer lists is dropped
    /// then, source and all. An exited one waits for the listing, which says
    /// whether its copy is short of anything. `resume` is the session of a stream that
    /// lagged: its sources stay current across the fresh listing.
    ///
    /// Also notes this host's own agents whose parent lives on `host`, as
    /// they are now: the host's listing is asked for after them, so it can
    /// judge their parents (see [`Daemon::inventory_caught_up`]).
    fn begin_following(
        &mut self,
        host: HostId,
        resume: Option<u64>,
        caught_up_before: bool,
        route: Option<Route>,
        out: &mut Vec<Output>,
    ) {
        let rows = self.store.agents().unwrap_or_default();
        let own = self.store.own_host().to_vec();
        let children = rows
            .iter()
            .filter(|row| {
                row.agent.host == own
                    && row
                        .parent
                        .as_ref()
                        .is_some_and(|parent| parent.host == host.0)
            })
            .map(|row| Key::from(&row.agent))
            .collect();
        let session = resume.unwrap_or_else(|| {
            self.sources.last_session += 1;
            self.sources.last_session
        });
        self.sources.following.insert(host, session);
        if self.sources.policy == SourcePolicy::Listed {
            for row in &rows {
                if self.followed_at_once(row, host) {
                    self.open_source_in(&row.agent, host, session, out);
                }
            }
        }
        let call = self.pending.peers.mint();
        self.pending
            .peers
            .waiting
            .insert(call, Waiting::Inventory { host });
        out.push(Output::Call {
            host,
            call,
            request: PeerRequest::FollowAgents,
        });
        let follower = self.sources.followers.entry(host).or_default();
        follower.state = Following::Streaming(Box::new(Inventory {
            call,
            session,
            route,
            caught_up: false,
            caught_up_before,
            generation: None,
            listed: BTreeMap::new(),
            children,
        }));
    }

    /// Whether `row` is an agent of `host`'s that a source opens for with the
    /// host's inventory, before its listing is in.
    fn followed_at_once(&self, row: &AgentRow, host: HostId) -> bool {
        row.agent.host == host.0
            && row.lifecycle != wire::Lifecycle::Exited as i32
            && !self.sources.open.contains_key(&Key::from(&row.agent))
    }

    /// The host is followed no more: its trust ended.
    fn unfollow(&mut self, host: HostId, out: &mut Vec<Output>) {
        if let Some(follower) = self.sources.followers.remove(&host) {
            if let Following::Streaming(inventory) = follower.state {
                self.hang_up(inventory.call, out);
            }
            out.push(Output::CancelTimer {
                id: TimerId::Follow(host),
            });
        }
        self.host_lost(host, out);
    }

    /// One event of a host's inventory, or its end.
    pub(crate) fn inventory_answered(
        &mut self,
        host: HostId,
        made: CallId,
        answer: Answer,
        out: &mut Vec<Output>,
    ) {
        let Some(Following::Streaming(inventory)) = self
            .sources
            .followers
            .get_mut(&host)
            .map(|follower| &mut follower.state)
        else {
            return;
        };
        if inventory.call != made {
            return;
        }
        let caught_up = inventory.caught_up;
        let event = match answer {
            Answer::Inventory(event) => event,
            Answer::Reply(_) | Answer::Session(_) | Answer::Ended | Answer::Failed(_) => {
                let caught_up = caught_up || inventory.caught_up_before;
                return self.inventory_lost(host, caught_up, out);
            }
        };
        let changed = match event.of {
            Some(inventory_event::Of::Host(entry)) => {
                // A generation changes only across a restart, which ends
                // the stream.
                if !caught_up {
                    inventory.generation = Some(entry.generation);
                }
                self.providers_said(host, entry.providers);
                self.folders_said(host, entry.folders);
                self.sandbox_server_said(host, entry.sandbox_server);
                self.github_said(host, entry.github);
                self.approvals_said(host, entry.approvals);
                self.experiments_said(host, entry.experimental);
                self.push_key_said(host, entry.push_key, out);
                return;
            }
            Some(inventory_event::Of::Agent(agent)) if !caught_up => {
                let Some(agent) = self.listed_by(host, agent) else {
                    return;
                };
                let Some(inventory) = self.inventory_of(host) else {
                    return;
                };
                inventory
                    .listed
                    .insert(agent.agent_id.clone(), Listed(agent));
                return;
            }
            Some(inventory_event::Of::AgentRemoved(removed)) if !caught_up => {
                inventory.listed.remove(&removed.agent_id);
                return;
            }
            Some(inventory_event::Of::CaughtUp(_)) if !caught_up => {
                inventory.caught_up = true;
                let session = inventory.session;
                let generation = inventory.generation;
                let listed = std::mem::take(&mut inventory.listed)
                    .into_values()
                    .map(|listed| listed.0)
                    .collect();
                let children = std::mem::take(&mut inventory.children);
                tracing::debug!(host = %crate::hex(&host.0), "the host's inventory caught up");
                if let Err(error) =
                    self.inventory_caught_up(host, session, generation, listed, &children, out)
                {
                    tracing::warn!(%error, "reconciling the host's inventory failed");
                    let caught_up_before = self.caught_up_before(host);
                    self.hang_up(made, out);
                    return self.inventory_lost(host, caught_up_before, out);
                }
                Ok(())
            }
            Some(inventory_event::Of::Agent(agent)) => {
                let generation = inventory.generation;
                match self.listed_by(host, agent) {
                    Some(agent) => self
                        .heard_from(host, generation)
                        .and_then(|()| self.replica_changed(&agent, out)),
                    None => Ok(()),
                }
            }
            Some(inventory_event::Of::AgentRemoved(removed)) => {
                self.replica_removed(&AgentKey::new(host.0, removed.agent_id), out)
            }
            // What it missed is in the fresh listing, which reconciles the
            // rows at its CaughtUp: the host is still there, and its
            // sources are not disturbed meanwhile.
            Some(inventory_event::Of::Lagged(_)) => {
                tracing::debug!(host = %crate::hex(&host.0), "the host's inventory lagged");
                let session = inventory.session;
                let route = inventory.route;
                let caught_up_before = caught_up || inventory.caught_up_before;
                self.hang_up(made, out);
                self.begin_following(host, Some(session), caught_up_before, route, out);
                return;
            }
            Some(inventory_event::Of::CaughtUp(_) | inventory_event::Of::HostRemoved(_)) | None => {
                return;
            }
        };
        if let Err(error) = changed {
            tracing::warn!(%error, "applying an inventory change failed");
            self.hang_up(made, out);
            return self.inventory_lost(host, true, out);
        }
        self.sweep_sources(out);
    }

    fn inventory_of(&mut self, host: HostId) -> Option<&mut Inventory> {
        match &mut self.sources.followers.get_mut(&host)?.state {
            Following::Streaming(inventory) => Some(inventory),
            _ => None,
        }
    }

    /// An agent `host` lists, as this host takes it. Whose it is comes from
    /// the connection, whatever the row says. A sandbox's rows are written
    /// by a machine an agent has the run of, so of what one says of others
    /// only the parent it was started for is taken, and an id another
    /// host's agent has is not: it would be found in that agent's place.
    fn listed_by(&self, host: HostId, mut agent: Agent) -> Option<Agent> {
        agent.host_id = host.0.to_vec();
        let Some(Role::Sandbox { started_for }) = self.trust().role(uuid::Uuid::from_bytes(host.0))
        else {
            return Some(agent);
        };
        let held = self.store.agent_by_id(&agent.agent_id).ok().flatten();
        if held.is_some_and(|held| held.agent.host != host.0) {
            tracing::warn!(host = %crate::hex(&host.0), "a sandbox listed another host's agent as its own");
            return None;
        }
        let may_name = |named: &wire::AgentRef| {
            named.host_id == host.0
                || started_for.is_some_and(|starter| {
                    named.host_id == starter.host.0 && named.agent_id == starter.agent
                })
        };
        agent.parent = agent.parent.filter(may_name);
        agent.started_by = agent.started_by.filter(may_name);
        Some(agent)
    }

    fn caught_up_before(&self, host: HostId) -> bool {
        match self
            .sources
            .followers
            .get(&host)
            .map(|follower| &follower.state)
        {
            Some(Following::Streaming(inventory)) => inventory.caught_up_before,
            _ => false,
        }
    }

    /// The host's inventory stream is gone: its session ends, and it is
    /// followed again after a backoff, reset if the stream had caught up.
    fn inventory_lost(&mut self, host: HostId, caught_up: bool, out: &mut Vec<Output>) {
        let Some(follower) = self.sources.followers.get(&host) else {
            return;
        };
        let route = match &follower.state {
            Following::Streaming(inventory) => {
                self.pending.peers.waiting.remove(&inventory.call);
                inventory.route
            }
            _ => None,
        };
        self.host_lost(host, out);
        let mut backoff = self.sources.followers.get(&host).and_then(|f| f.backoff);
        let wait = self.wait(&mut backoff, caught_up);
        if let Some(follower) = self.sources.followers.get_mut(&host) {
            follower.backoff = backoff;
            follower.state = Following::Waiting { route };
        }
        out.push(Output::ArmTimer {
            id: TimerId::Follow(host),
            at_ms: self.timers.now_ms.saturating_add(wait),
        });
        // A link restored quickly is up by the time the end is read.
        self.follow_if_reachable(host, out);
    }

    /// The host's session ended: no source of it absorbs anything more,
    /// and every chat on its agents is told the rows may be stale.
    fn host_lost(&mut self, host: HostId, out: &mut Vec<Output>) {
        self.sources.ready.remove(&host);
        self.sources.following.remove(&host);
        let keys: Vec<Key> = self
            .sources
            .open
            .keys()
            .filter(|key| key.host == host.0)
            .cloned()
            .collect();
        for key in keys {
            self.close_source(&key, out);
        }
        // The host's entry says whether its rows are current.
        self.touched.host_set = true;
        let Ok(rows) = self.store.agents() else {
            return;
        };
        for row in rows.iter().filter(|row| row.agent.host == host.0) {
            self.detach(&row.agent, out);
        }
    }

    /// Tells an agent's subscribers the rows may be stale, once.
    fn detach(&mut self, key: &AgentKey, out: &mut Vec<Output>) {
        if self.store.markers().get(key) == Some(&Marker::Detached) {
            return;
        }
        self.store.set_marker(key, Some(Marker::Detached));
        let detached = event(session_event::Of::Detached(wire::Detached {}));
        self.publish_session(key, Arc::new(detached), out);
    }

    /// The host's inventory reached CaughtUp: record its generation, write
    /// what it lists and drop what it no longer does, then mark the host
    /// ready.
    ///
    /// The listing is the host's whole fleet, so it also settles the family
    /// rule for this host's own agents whose parent lives there, whatever
    /// happened while the hosts were apart: a parent listed as exited stops
    /// every live child here, however lately it was made, since an exited
    /// row is definitive. A host never heard from that lists no agent at all
    /// is a sandbox still making its first: the chat awaited of it is kept,
    /// and the host stays unheard until it lists one. A parent missing from
    /// the listing deletes only
    /// `children`, the agents that existed before the listing was asked
    /// for: a child made since may belong to a parent made so lately the
    /// listing predates it, and the live stream speaks for that parent. A
    /// child made under a deleted parent before this host caught up is left
    /// to finish its work and exit.
    fn inventory_caught_up(
        &mut self,
        host: HostId,
        session: u64,
        generation: Option<u64>,
        listed: Vec<Agent>,
        children: &BTreeSet<Key>,
        out: &mut Vec<Output>,
    ) -> Result<(), StoreError> {
        self.touched.judging = Some(host);
        let listed_keys: BTreeSet<&[u8]> = listed
            .iter()
            .map(|agent| agent.agent_id.as_slice())
            .collect();
        let mut unlisted: Vec<AgentKey> = self
            .store
            .agents()?
            .into_iter()
            .map(|row| row.agent)
            .filter(|key| key.host == host.0 && !listed_keys.contains(key.agent.as_slice()))
            .collect();
        if listed.is_empty()
            && !unlisted.is_empty()
            && self.store.host_generation(&host.0)?.is_none()
        {
            unlisted.clear();
        } else {
            self.heard_from(host, generation)?;
        }
        for key in &unlisted {
            self.drop_replica(key, true, out)?;
            // A parent held here and listed no more is gone for good, so
            // every child here follows, however recently it was made.
            self.parent_changed(key, ParentSays::Deleted, out)?;
        }
        // Which parents this host already held as closed, so a close that
        // came while the link was down is followed and one already followed
        // is not again: a child the person filed open under a closed
        // parent stays so through every reconnect.
        let settled = wire::Filing::Closed as i32;
        let mut newly_closed = Vec::new();
        for agent in &listed {
            let key = AgentKey::new(agent.host_id.clone(), agent.agent_id.clone());
            let was_closed = self
                .store
                .agent(&key)?
                .as_ref()
                .is_some_and(AgentRow::is_closed);
            if agent.filing == settled && !was_closed {
                newly_closed.push(key.clone());
            }
            self.put_replica_row(agent, out)?;
            if agent.lifecycle == wire::Lifecycle::Exited as i32 {
                self.settle_if_whole(&key, agent.ended_at_revision, generation, out)?;
            }
        }
        for child in children {
            let child = child.agent_key();
            let Some(row) = self.store.agent(&child)? else {
                continue;
            };
            let Some(parent) = row.parent.as_ref() else {
                continue;
            };
            let Some(id) = AgentId::from_slice(&child.agent) else {
                continue;
            };
            if parent.host == host.0
                && !unlisted.contains(parent)
                && !listed.iter().any(|agent| agent.agent_id == parent.agent)
            {
                self.follow(id, ParentSays::Deleted, out);
            }
        }
        for key in &newly_closed {
            self.parent_changed(key, ParentSays::Closed, out)?;
        }
        let exited = wire::Lifecycle::Exited as i32;
        for agent in &listed {
            let key = AgentKey::new(agent.host_id.clone(), agent.agent_id.clone());
            if agent.lifecycle == exited {
                self.parent_changed(&key, ParentSays::Exited, out)?;
            }
        }
        self.sources.following.remove(&host);
        self.sources.ready.insert(host, session);
        // The host's entry says whether its rows are current.
        self.touched.host_set = true;
        // Deliveries to a parent on that host may have waited for it, and
        // what it is to be told.
        self.deliveries_due();
        self.introductions_due();
        Ok(())
    }

    /// Keeps the generation `host` said it is in.
    fn heard_from(&mut self, host: HostId, generation: Option<u64>) -> Result<(), StoreError> {
        let Some(generation) = generation else {
            return Ok(());
        };
        if self.store.host_generation(&host.0)? == Some(generation) {
            return Ok(());
        }
        // The replicas are not this stream's to reset: each source
        // resumes after its cursor naming the generation it was taken
        // under, and the origin answers the old one with a fresh tail.
        // An exited agent's source had settled and would not look
        // again; the sweep opens it again for that reset.
        tracing::info!(host = %crate::hex(&host.0), generation, "the host is in a new generation");
        self.store.record_host_generation(&host.0, generation)?;
        self.sources.settled.retain(|key| key.host != host.0);
        self.sources.settling.retain(|key| key.host != host.0);
        self.touched.host_set = true;
        Ok(())
    }

    /// Settles an exited agent whose copy already runs to `end`, where its
    /// host lists its conversation as ending under `generation`: no source
    /// opens for it, and its subscribers hear the rows are current. Most of a
    /// fleet is agents long done with, and asking after each took most of
    /// what a launch with nothing new sent and read.
    fn settle_if_whole(
        &mut self,
        key: &AgentKey,
        end: u64,
        generation: Option<u64>,
        out: &mut Vec<Output>,
    ) -> Result<(), StoreError> {
        let held = Key::from(key);
        let whole = self.store.agent(key)?.is_some_and(|row| {
            row.complete_from_order.is_some()
                && row.source_cursor == end
                && generation == Some(row.source_generation)
        });
        if whole && !self.sources.open.contains_key(&held) {
            self.sources.settled.insert(held);
            self.store.set_marker(key, Some(Marker::CaughtUp));
            let caught_up = session_event::Of::CaughtUp(wire::CaughtUp { revision: end });
            self.publish_session(key, Arc::new(event(caught_up)), out);
        }
        Ok(())
    }

    /// A row the host's live stream says changed: written, and when it says
    /// the agent has just been closed or has just exited, its children here
    /// follow. Only a change counts, not a row that already said so, so a
    /// child its person resumed under an exited or closed parent is not
    /// stopped or closed again by every later change to the parent's row
    /// (a recount, a rename).
    fn replica_changed(&mut self, agent: &Agent, out: &mut Vec<Output>) -> Result<(), StoreError> {
        let key = AgentKey::new(agent.host_id.clone(), agent.agent_id.clone());
        let exited = wire::Lifecycle::Exited as i32;
        let held = self.store.agent(&key)?;
        let was_exited = held
            .as_ref()
            .is_some_and(|was| was.lifecycle == exited && was.incarnation == agent.incarnation);
        let was_closed = held.as_ref().is_some_and(AgentRow::is_closed);
        self.put_replica_row(agent, out)?;
        if agent.filing == wire::Filing::Closed as i32 && !was_closed {
            self.parent_changed(&key, ParentSays::Closed, out)?;
        }
        if agent.lifecycle == exited && !was_exited {
            self.parent_changed(&key, ParentSays::Exited, out)?;
        }
        Ok(())
    }

    /// An agent the host's live stream says is gone for good, deleted or
    /// removed by its retention: its row goes, and its children here
    /// follow, whether or not this host ever held its row.
    fn replica_removed(&mut self, key: &AgentKey, out: &mut Vec<Output>) -> Result<(), StoreError> {
        if self.store.agent(key)?.is_some() {
            self.drop_replica(key, true, out)?;
        }
        self.parent_changed(key, ParentSays::Deleted, out)
    }

    /// Keeps a chat of a sandbox this host has never heard from, or in a
    /// sandbox the agent that started it, whose host tells it nothing. Said
    /// again, it changes what the person calls the chat and how they filed
    /// it, and not what it is taken to be at. Its `first` message is held as
    /// of no generation, so whatever the sandbox says replaces it.
    pub(crate) fn await_chat(
        &mut self,
        call: CallId,
        agent: &Agent,
        first: Option<wire::Item>,
        filed: bool,
        out: &mut Vec<Output>,
    ) -> Result<(), StoreError> {
        let host = HostId::from_slice(&agent.host_id).filter(|host| self.is_paired(*host));
        if host.is_some() && self.store.host_generation(&agent.host_id)?.is_none() {
            let said = from_wire(agent);
            match self.store.agent_by_id(&agent.agent_id)? {
                None => {
                    self.put_replica(&said, out)?;
                    if let Some(first) = first {
                        self.opens_with(&said, first, out)?;
                    }
                }
                Some(held) if held.agent == said.agent => {
                    let row = AgentRow {
                        name: said.name,
                        title: said.title,
                        filing: said.filing,
                        ..held.clone()
                    };
                    if row != held {
                        self.put_replica(&row, out)?;
                    }
                }
                Some(_) => {}
            }
        }
        if filed
            && let Some(held) = self.store.agent_by_id(&agent.agent_id)?
            && held.agent.host == agent.host_id
            && held.filing != agent.filing
        {
            let filed = Agent {
                filing: agent.filing,
                ..crate::serve::to_wire(&held)
            };
            self.replica_changed(&filed, out)?;
        }
        out.push(Output::EndCall {
            call,
            status: Status::Ok,
        });
        Ok(())
    }

    fn opens_with(
        &mut self,
        row: &AgentRow,
        first: wire::Item,
        out: &mut Vec<Output>,
    ) -> Result<(), StoreError> {
        let snapshot = wire::Snapshot {
            kind: row.kind,
            status: Some(Box::new(wire::AgentStatus {
                title: row.title.clone(),
                ..row.status.clone()
            })),
            ..wire::Snapshot::default()
        };
        let says = CatchUp {
            reset: true,
            events: vec![
                event(session_event::Of::Snapshot(snapshot)),
                event(session_event::Of::Item(first)),
            ],
        };
        self.land_entries(&row.agent, row, says, 0, out)
    }

    pub(crate) fn put_replica_row(
        &mut self,
        agent: &Agent,
        out: &mut Vec<Output>,
    ) -> Result<(), StoreError> {
        self.put_replica(&from_wire(agent), out)
    }

    fn put_replica(&mut self, row: &AgentRow, out: &mut Vec<Output>) -> Result<(), StoreError> {
        if row.lifecycle != wire::Lifecycle::Exited as i32 {
            let key = Key::from(&row.agent);
            self.sources.settled.remove(&key);
            self.sources.settling.remove(&key);
        }
        self.store.put_agent(row)?;
        self.publish_row(&row.agent, out)?;
        self.recount_from(row.parent.clone(), out)
    }

    fn drop_replica(
        &mut self,
        key: &AgentKey,
        gone_for_good: bool,
        out: &mut Vec<Output>,
    ) -> Result<(), StoreError> {
        let held = Key::from(key);
        self.close_source(&held, out);
        self.sources.settled.remove(&held);
        self.sources.settling.remove(&held);
        let parent = self.store.agent(key)?.and_then(|row| row.parent);
        self.store.delete_agent(key)?;
        // An agent its host no longer lists is gone for good, deleted or
        // removed by retention there, and its draft goes too; one whose
        // host is untrusted is not.
        if gone_for_good {
            self.forget_draft(&key.agent);
        }
        out.push(Output::Shell(ShellWork::ReplicaDropped {
            agent: key.clone(),
        }));
        let removed = AgentRemoved {
            host_id: key.host.clone(),
            agent_id: key.agent.clone(),
        };
        let removed = inventory(inventory_event::Of::AgentRemoved(removed));
        self.agent_removed(key, Arc::new(removed), out);
        self.recount_from(parent, out)
    }

    // --- the sweep ---------------------------------------------------------------

    /// Opens a source for every replica agent the policy wants and none is
    /// open for, and settles the ones for exited agents. Under `OnDemand`
    /// the policy wants only agents a client is subscribed to: the sweep
    /// closes every other source, so a profile switched to it keeps nothing
    /// current but what is being watched, and opens one for a watched agent
    /// whose host was not ready when the client subscribed.
    pub(crate) fn sweep_sources(&mut self, out: &mut Vec<Output>) {
        let Ok(rows) = self.store.agents() else {
            return;
        };
        let mut unwatched = Vec::new();
        if self.sources.policy == SourcePolicy::OnDemand {
            let idle: Vec<Key> = self
                .sources
                .open
                .keys()
                .filter(|key| !self.sources.settling.contains(*key) && !self.answers.watched(key))
                .cloned()
                .collect();
            for key in idle {
                self.close_source(&key, out);
                unwatched.push(key);
            }
        }
        let mut settle = Vec::new();
        let own = self.store.own_host().to_vec();
        for row in rows.iter().filter(|row| row.agent.host != own) {
            let key = Key::from(&row.agent);
            let exited = row.lifecycle == wire::Lifecycle::Exited as i32;
            let caught_up = self.store.markers().get(&row.agent) == Some(&Marker::CaughtUp);
            if self.sources.open.contains_key(&key) {
                if exited && caught_up && !self.sources.settling.contains(&key) {
                    settle.push(row.agent.clone());
                }
                continue;
            }
            let wanted = self.sources.policy == SourcePolicy::Listed || self.answers.watched(&key);
            if wanted && !self.sources.settled.contains(&key) {
                self.open_source(&row.agent, out);
            }
        }
        // A live source's marker reads CaughtUp throughout, which says
        // nothing of the records written up to the exit: the origin
        // publishes them before the Exited row, but on another stream, so
        // they may still be on their way. The source starts again after its
        // cursor; the origin has committed them by now, and the catch-up
        // that brings them settles the agent.
        for agent in settle {
            let key = Key::from(&agent);
            self.close_source(&key, out);
            self.open_source(&agent, out);
            self.sources.settling.insert(key);
        }
        for key in unwatched {
            self.detach(&key.agent_key(), out);
        }
    }

    /// For a client's Subscribe on a replica: opens its source if none is
    /// and its host is ready, and says whether one follows it now.
    pub(crate) fn follow_replica(&mut self, agent: &AgentKey, out: &mut Vec<Output>) -> bool {
        let key = Key::from(agent);
        if !self.sources.open.contains_key(&key) && !self.sources.settled.contains(&key) {
            self.open_source(agent, out);
        }
        self.sources.open.contains_key(&key)
    }

    fn open_source(&mut self, agent: &AgentKey, out: &mut Vec<Output>) {
        let Some(host) = HostId::from_slice(&agent.host) else {
            return;
        };
        let Some(&session) = self.sources.ready.get(&host) else {
            return;
        };
        self.open_source_in(agent, host, session, out);
    }

    fn open_source_in(
        &mut self,
        agent: &AgentKey,
        host: HostId,
        session: u64,
        out: &mut Vec<Output>,
    ) {
        let Some((call, tail)) = self.source_call(agent, host, out) else {
            return;
        };
        self.sources.open.insert(
            Key::from(agent),
            Source {
                session,
                backoff: None,
                feeding: streaming(call, tail),
            },
        );
        out.push(Output::Shell(ShellWork::Sourcing {
            agent: agent.clone(),
            open: true,
        }));
    }

    /// Makes the FollowSession call that feeds `agent`'s replica. None when
    /// the replica's row is gone. Says whether it named no cursor, so that
    /// what comes is a tail into an empty block.
    fn source_call(
        &mut self,
        agent: &AgentKey,
        host: HostId,
        out: &mut Vec<Output>,
    ) -> Option<(CallId, bool)> {
        let row = self.store.agent(agent).ok().flatten()?;
        let request = self.follow_request(&row);
        let tail = request.cursor.is_none();
        let call = self.pending.peers.mint();
        self.pending.peers.waiting.insert(
            call,
            Waiting::Source {
                agent: Key::from(agent),
            },
        );
        out.push(Output::Call {
            host,
            call,
            request: PeerRequest::FollowSession(request),
        });
        Some((call, tail))
    }

    /// The FollowSession that feeds `row`'s replica: the tail it would
    /// take afresh, K entries, and the cursor of the block it holds, when
    /// it holds one. The origin decides which it gets.
    fn follow_request(&self, row: &AgentRow) -> FollowSessionRequest {
        FollowSessionRequest {
            agent_id: row.agent.agent.clone(),
            tail: self.settings.tail_entries,
            cursor: row.complete_from_order.map(|_| wire::Cursor {
                revision: row.source_cursor,
                generation: row.source_generation,
            }),
        }
    }

    /// The calls this host makes of each trusted host as it begins
    /// following it, as they stand now: the host's inventory and, under the
    /// `Listed` policy, a FollowSession from its cursor for every live agent of
    /// the host's the store holds and no source feeds yet. A launch sends them
    /// with the host's link before it is up, so the calls the core makes
    /// once it is up find their answers already arriving.
    pub fn first_flight(&self) -> Vec<(HostId, Vec<PeerRequest>)> {
        let rows = self.store.agents().unwrap_or_default();
        self.sources
            .trusted
            .iter()
            .map(|host| {
                let mut calls = vec![PeerRequest::FollowAgents];
                if self.sources.policy == SourcePolicy::Listed {
                    for row in rows.iter().filter(|row| self.followed_at_once(row, *host)) {
                        calls.push(PeerRequest::FollowSession(self.follow_request(row)));
                    }
                }
                (*host, calls)
            })
            .collect()
    }

    /// Lets the agent's source go, whatever it was doing.
    fn close_source(&mut self, key: &Key, out: &mut Vec<Output>) {
        let Some(source) = self.sources.open.remove(key) else {
            return;
        };
        match source.feeding {
            Feeding::Streaming { call, .. } => self.hang_up(call, out),
            Feeding::Waiting => {
                if let (Some(host), Some(agent)) = (
                    HostId::from_slice(&key.host),
                    AgentId::from_slice(&key.agent),
                ) {
                    out.push(Output::CancelTimer {
                        id: TimerId::Source(host, agent),
                    });
                }
            }
        }
        out.push(Output::Shell(ShellWork::Sourcing {
            agent: key.agent_key(),
            open: false,
        }));
    }

    /// The source is done: it settled the agent, or the agent's row or
    /// its host's session is gone.
    fn source_ended(&mut self, key: &Key, settled: bool, out: &mut Vec<Output>) {
        self.close_source(key, out);
        self.sources.settling.remove(key);
        if settled {
            self.sources.settled.insert(key.clone());
        }
    }

    /// The source's stream is gone. While its host's session lasts, the
    /// agent's subscribers hear the rows may be stale and it is opened
    /// again after its backoff, reset if the stream had caught up.
    fn source_lost(&mut self, key: &Key, caught_up: bool, out: &mut Vec<Output>) {
        let Some(source) = self.sources.open.get(key) else {
            return;
        };
        let session = source.session;
        if let Feeding::Streaming { call, .. } = source.feeding {
            self.hang_up(call, out);
        }
        let (Some(host), Some(agent)) = (
            HostId::from_slice(&key.host),
            AgentId::from_slice(&key.agent),
        ) else {
            return self.source_ended(key, false, out);
        };
        if !self.sources.is_current(host, session) {
            return self.source_ended(key, false, out);
        }
        self.detach(&key.agent_key(), out);
        let mut backoff = self.sources.open.get(key).and_then(|source| source.backoff);
        let wait = self.wait(&mut backoff, caught_up);
        if let Some(source) = self.sources.open.get_mut(key) {
            source.backoff = backoff;
            source.feeding = Feeding::Waiting;
        }
        out.push(Output::ArmTimer {
            id: TimerId::Source(host, agent),
            at_ms: self.timers.now_ms.saturating_add(wait),
        });
    }

    /// The source's backoff is waited out: it is opened again after its
    /// cursor, while its host's session lasts and its row is held.
    pub(crate) fn source_due(&mut self, host: HostId, agent: AgentId, out: &mut Vec<Output>) {
        let key = Key::from_ids(host.0, agent.0);
        let Some(source) = self.sources.open.get(&key) else {
            return;
        };
        if !matches!(source.feeding, Feeding::Waiting) {
            return;
        }
        if !self.sources.is_current(host, source.session) {
            return self.source_ended(&key, false, out);
        }
        match self.source_call(&key.agent_key(), host, out) {
            Some((call, tail)) => {
                if let Some(source) = self.sources.open.get_mut(&key) {
                    source.feeding = streaming(call, tail);
                }
            }
            None => self.source_ended(&key, false, out),
        }
    }

    /// One event of a source's stream, or its end.
    pub(crate) fn source_answered(
        &mut self,
        key: &Key,
        made: CallId,
        answer: Answer,
        out: &mut Vec<Output>,
    ) {
        let Some(source) = self.sources.open.get_mut(key) else {
            return;
        };
        let session = source.session;
        let Feeding::Streaming {
            call,
            generation,
            catch_up,
        } = &mut source.feeding
        else {
            return;
        };
        if *call != made {
            return;
        }
        let was_caught_up = catch_up.is_none();
        let event = match answer {
            Answer::Session(event) => event,
            // The origin does not hold the agent.
            Answer::Failed(PeerFailure::Refused(error))
                if error.code == wire::ErrorCode::NotFound as i32 =>
            {
                return self.source_ended(key, false, out);
            }
            Answer::Reply(_) | Answer::Inventory(_) | Answer::Ended | Answer::Failed(_) => {
                return self.source_lost(key, was_caught_up, out);
            }
        };
        let record = match event.of {
            Some(session_event::Of::Opening(opening)) => {
                *generation = Some(opening.generation);
                return;
            }
            Some(session_event::Of::Reset(_)) => {
                *catch_up = Some(CatchUp {
                    reset: true,
                    events: Vec::new(),
                });
                return;
            }
            Some(session_event::Of::CaughtUp(marker)) => {
                let Some(generation) = *generation else {
                    tracing::warn!("the origin's stream caught up without an Opening");
                    return self.source_lost(key, was_caught_up, out);
                };
                // An origin says it once a stream, where its replay ends.
                let Some(held) = catch_up.take() else {
                    return;
                };
                let agent = key.agent_key();
                let landed =
                    self.land_catch_up(&agent, session, held, (marker.revision, generation), out);
                match landed {
                    Ok(Some(true)) => self.source_ended(key, true, out),
                    Ok(Some(false)) => {}
                    Ok(None) => self.source_ended(key, false, out),
                    Err(error) => {
                        tracing::warn!(%error, "absorbing a catch-up failed");
                        self.source_lost(key, was_caught_up, out);
                    }
                }
                return;
            }
            Some(
                of @ (session_event::Of::Snapshot(_)
                | session_event::Of::Marks(_)
                | session_event::Of::Item(_)
                | session_event::Of::Append(_)
                | session_event::Of::Turn(wire::TurnEntry { turn: Some(_), .. })),
            ) => of,
            // The origin closes the stream after Lagged; it is lost.
            Some(session_event::Of::Lagged(_)) => {
                return self.source_lost(key, was_caught_up, out);
            }
            // An origin follows its own agents; it never detaches them,
            // and every turn event names its turn.
            Some(session_event::Of::Detached(_) | session_event::Of::Turn(_)) | None => return,
        };
        if let Some(held) = catch_up.as_mut() {
            held.events.push(event_of(record));
            return;
        }
        match self.land_live(&key.agent_key(), session, source_event(record), out) {
            Ok(true) => {}
            Ok(false) => self.source_ended(key, false, out),
            Err(error) => {
                tracing::warn!(%error, "absorbing a live record failed");
                self.source_lost(key, was_caught_up, out);
            }
        }
    }

    // --- absorbing -------------------------------------------------------------

    /// Absorbs a whole catch-up and the CaughtUp that ends it, then answers
    /// what the subscribers need. A Reset begins the block under
    /// `generation`, the origin's from the stream's Opening; `revision`
    /// becomes the cursor. Returns whether the agent has exited, or None
    /// when the source's session or the agent's row is gone.
    fn land_catch_up(
        &mut self,
        key: &AgentKey,
        session: u64,
        catch_up: CatchUp,
        (revision, generation): (u64, u64),
        out: &mut Vec<Output>,
    ) -> Result<Option<bool>, StoreError> {
        let Some(host) = HostId::from_slice(&key.host) else {
            return Ok(None);
        };
        if !self.sources.is_current(host, session) {
            return Ok(None);
        }
        let Some(row) = self.store.agent(key)? else {
            return Ok(None);
        };
        self.land_entries(key, &row, catch_up, generation, out)?;
        self.caught_up_at(key, revision, out)
    }

    /// The origin's replay is complete through `revision`: the cursor moves
    /// there and the subscribers hear so. Returns whether the agent has
    /// exited, or None when its row is gone.
    fn caught_up_at(
        &mut self,
        key: &AgentKey,
        revision: u64,
        out: &mut Vec<Output>,
    ) -> Result<Option<bool>, StoreError> {
        self.store.absorb(key, Absorb::CaughtUp(revision))?;
        out.push(Output::Shell(ShellWork::Wrote));
        let caught_up = session_event::Of::CaughtUp(wire::CaughtUp { revision });
        self.publish_session(key, Arc::new(event(caught_up)), out);
        let row = self.store.agent(key)?;
        self.publish_row(key, out)?;
        Ok(row.map(|row| row.lifecycle == wire::Lifecycle::Exited as i32))
    }

    /// Absorbs a catch-up's entries and records. A tail is entries: loose items and the running turn's, the running
    /// turn's record, and each finished turn with the items it draws, whose
    /// first order may be the block's floor. A delta is the outline records
    /// revised since, a turn that ended since as its entry; the snapshot and
    /// any appends come as records beside them.
    fn land_entries(
        &mut self,
        key: &AgentKey,
        row: &AgentRow,
        catch_up: CatchUp,
        generation: u64,
        out: &mut Vec<Output>,
    ) -> Result<(), StoreError> {
        let mut entries = Vec::new();
        let mut records = Vec::new();
        let mut marks = None;
        for of in catch_up.events.into_iter().filter_map(|event| event.of) {
            match of {
                session_event::Of::Item(item) => entries.push(Entry::Item(item)),
                session_event::Of::Turn(entry) => {
                    entries.extend(TurnEntry::from_wire(entry).map(Entry::Turn));
                }
                session_event::Of::Marks(said) => marks = Some(said.orders),
                other => records.push(source_event(other).0),
            }
        }
        let publish = |daemon: &mut Daemon, out: &mut Vec<Output>, of| {
            daemon.publish_session(key, Arc::new(event(of)), out);
        };
        if catch_up.reset {
            let mut tail = Vec::new();
            let mut turns = Vec::new();
            for entry in &entries {
                match entry.clone() {
                    Entry::Item(item) => tail.push(item),
                    Entry::Turn(entry) => turns.push(entry),
                }
            }
            let (snapshot, appends) = fold_records(records, row);
            self.store.absorb(
                key,
                Absorb::Reset {
                    tail,
                    turns,
                    snapshot,
                    generation,
                    marks,
                },
            )?;
            self.pending.peers.block_replaced(&Key::from(key));
            if !appends.is_empty() {
                self.store.absorb(
                    key,
                    Absorb::Delta {
                        events: appends,
                        shown: Vec::new(),
                        live: false,
                    },
                )?;
            }
            publish(
                self,
                out,
                session_event::Of::Reset(wire::Reset { generation }),
            );
            if let Some(snapshot) = self.store.agent(key)?.and_then(|held| held.snapshot) {
                publish(self, out, session_event::Of::Snapshot(snapshot));
            }
            if let Some(orders) = self.store.marks(key)? {
                publish(self, out, session_event::Of::Marks(wire::Marks { orders }));
            }
            // The tail as the store now holds it, a turn with the items it
            // draws.
            for entry in entries {
                let of = match entry {
                    Entry::Item(item) => match self.store.get(key, &item.key)? {
                        Some(stored) => session_event::Of::Item(stored),
                        None => continue,
                    },
                    Entry::Turn(entry) => match self.store.turn(key, entry.turn.id)? {
                        Some(stored) => self.turn_event(key, stored)?,
                        None => continue,
                    },
                };
                publish(self, out, of);
            }
            return Ok(());
        }
        let known = self.store.marks(key)?;
        let mut stored = self
            .store
            .absorb(key, Absorb::Outline { entries, marks })?
            .stored;
        if !records.is_empty() {
            let absorbed = self.store.absorb(
                key,
                Absorb::Delta {
                    events: records,
                    shown: Vec::new(),
                    live: false,
                },
            )?;
            stored.extend(absorbed.stored);
        }
        if let Some(orders) = self.store.marks(key)?
            && known.as_ref() != Some(&orders)
        {
            publish(self, out, session_event::Of::Marks(wire::Marks { orders }));
        }
        for record in stored {
            let of = self.record_event(key, record)?;
            publish(self, out, of);
        }
        Ok(())
    }

    /// Absorbs one live record and answers it if it changed a row. False
    /// when the source's session or the agent's row is gone.
    fn land_live(
        &mut self,
        key: &AgentKey,
        session: u64,
        (record, shown): (Record, Vec<Item>),
        out: &mut Vec<Output>,
    ) -> Result<bool, StoreError> {
        let current = HostId::from_slice(&key.host)
            .is_some_and(|host| self.sources.is_current(host, session));
        if !current || self.store.agent(key)?.is_none() {
            return Ok(false);
        }
        let absorbed = self.store.absorb(
            key,
            Absorb::Delta {
                events: vec![record],
                shown,
                live: true,
            },
        )?;
        out.push(Output::Shell(ShellWork::Wrote));
        for record in absorbed.stored {
            let of = self.record_event(key, record)?;
            self.publish_session(key, Arc::new(event(of)), out);
        }
        // A snapshot that leaves the row's status as it was tells the
        // inventory nothing.
        if absorbed.listed {
            self.publish_row(key, out)?;
        }
        Ok(true)
    }

    // --- pages below the block -----------------------------------------------------

    /// Asks a replica's origin, for a client's page, for what `asked`
    /// names, up to `limit`, while [`Sources::page_session`] has a session
    /// to ask under. When the origin cannot be asked what was asked comes
    /// back, to be answered with what is held.
    pub(crate) fn ask_page(
        &mut self,
        call: CallId,
        agent: &AgentKey,
        asked: Asked,
        limit: u32,
        out: &mut Vec<Output>,
    ) -> Result<(), Asked> {
        let Some(host) = HostId::from_slice(&agent.host) else {
            return Err(asked);
        };
        let Some(session) = self.sources.page_session(host, agent) else {
            return Err(asked);
        };
        let agent_id = agent.agent.clone();
        let request = match &asked {
            Asked::Entries { before_order, .. } => {
                PeerRequest::ListEntries(wire::ListEntriesRequest {
                    agent_id,
                    before_order: *before_order,
                    page_size: limit,
                })
            }
            Asked::TurnItems {
                turn,
                after_order,
                page_size,
                ..
            } => PeerRequest::ListItems(wire::ListItemsRequest {
                agent_id,
                turn: *turn,
                after_order: *after_order,
                page_size: *page_size,
            }),
            Asked::Messages { orders, .. } => {
                PeerRequest::ListMessages(wire::ListMessagesRequest {
                    agent_id,
                    orders: orders.clone(),
                })
            }
        };
        let page = Page {
            call,
            agent: Key::from(agent),
            session,
            asked,
            replaced: false,
        };
        let made = self.pending.peers.mint();
        self.pending
            .peers
            .waiting
            .insert(made, Waiting::Page(Box::new(page)));
        out.push(Output::Call {
            host,
            call: made,
            request,
        });
        Ok(())
    }

    /// The origin's page, or why there is none: absorbed where it joins the
    /// block (a turn's items kept with the turn, when the turn was held
    /// finished as they were asked for), and answered after what was held.
    pub(crate) fn page_answered(&mut self, page: Page, answer: Answer, out: &mut Vec<Output>) {
        // The origin was reached and holds no record of the turn: its
        // retention let it go. Not the same as an origin out of reach,
        // which asking again later may find.
        let no_turn = match (&page.asked, &answer) {
            (Asked::TurnItems { turn, .. }, Answer::Failed(PeerFailure::Refused(error)))
                if error.code == wire::ErrorCode::NotFound as i32 =>
            {
                Some(*turn)
            }
            _ => None,
        };
        let reply = match answer {
            Answer::Reply(reply) => Some(*reply),
            _ => None,
        };
        let agent = page.agent.agent_key();
        // An answer from a session that has since ended describes a
        // generation this store may already have dropped.
        let current = HostId::from_slice(&agent.host)
            .is_some_and(|host| self.sources.is_current(host, page.session));
        let keep = current && !page.replaced && self.store.agent(&agent).ok().flatten().is_some();
        let (absorb, older) = match (&page.asked, reply) {
            (Asked::Entries { before_order, .. }, Some(PeerReply::Entries(older))) => (
                before_order.map(|before_order| Absorb::Entries {
                    before_order,
                    entries: older
                        .entries
                        .iter()
                        .cloned()
                        .filter_map(Entry::from_wire)
                        .collect(),
                    exhausted: older.exhausted,
                }),
                Some(Older::Entries(older)),
            ),
            (Asked::TurnItems { finished, .. }, Some(PeerReply::Fetched(older))) => (
                finished.then(|| Absorb::TurnItems {
                    items: older.items.clone(),
                }),
                Some(Older::Items(older)),
            ),
            (Asked::Messages { .. }, Some(PeerReply::Messages(older))) => {
                (None, Some(Older::Messages(older)))
            }
            _ => (None, None),
        };
        if let (true, Some(absorb)) = (keep, absorb) {
            let page_of = match &absorb {
                Absorb::Entries {
                    before_order,
                    entries,
                    ..
                } => Some((*before_order, entries.iter().map(Entry::order).collect())),
                _ => None,
            };
            match self.store.absorb(&agent, absorb) {
                // A page that no longer meets the block (another page
                // from the same floor got there first, or a reset moved
                // it) is refused and only answered. A turn's items join no
                // block: they are kept with their turn.
                Ok(absorbed) if !absorbed.joined && page_of.is_some() => {}
                Ok(_) => {
                    if let Some((before_order, orders)) = page_of {
                        let orders: Vec<u64> = orders;
                        let boundary = self
                            .store
                            .agent(&agent)
                            .ok()
                            .flatten()
                            .and_then(|row| row.complete_from_order);
                        self.touched.paged.push(crate::PageJoined {
                            agent: agent.clone(),
                            before_order,
                            lowest: orders.iter().copied().min(),
                            highest: orders.iter().copied().max(),
                            boundary,
                        });
                    }
                    out.push(Output::Shell(ShellWork::Wrote));
                }
                Err(error) => {
                    tracing::warn!(%error, "absorbing a page from the origin failed");
                }
            }
        }
        // A call cancelled while its origin was asked wants no answer.
        if !self.release_call(page.call) {
            return;
        }
        if let Some(turn) = no_turn {
            out.push(Output::EndCall {
                call: page.call,
                status: Status::Failed(CallError::NoTurn(turn)),
            });
            return;
        }
        answer_page(page.call, page.asked, older, out);
    }
}

/// An origin's page, as it came back.
pub(crate) enum Older {
    Items(ListItemsResponse),
    Entries(ListEntriesResponse),
    Messages(ListMessagesResponse),
}

/// Answers a client's page with what was held and the origin's page below
/// it. An origin that could not be asked is an error when nothing was held,
/// and otherwise what is held is served and the next page down asks again.
/// A turn's page has nothing held: a copy that asks holds the turn as its
/// outline, which is never answered as if it were the turn.
pub(crate) fn answer_page(call: CallId, asked: Asked, older: Option<Older>, out: &mut Vec<Output>) {
    let unreachable = |out: &mut Vec<Output>| {
        out.push(Output::EndCall {
            call,
            status: Status::Failed(CallError::OriginUnreachable),
        });
    };
    let response = match (asked, older) {
        (Asked::Entries { held, .. }, older) => match older {
            Some(Older::Entries(older)) => {
                let mut entries = held;
                entries.extend(older.entries);
                Response::Entries(ListEntriesResponse {
                    entries,
                    exhausted: older.exhausted,
                })
            }
            _ if held.is_empty() => return unreachable(out),
            _ => Response::Entries(ListEntriesResponse {
                entries: held,
                exhausted: false,
            }),
        },
        (Asked::Messages { held, .. }, Some(Older::Messages(older))) => {
            let mut messages = held;
            messages.extend(older.messages);
            messages.sort_by_key(|message| message.order);
            Response::Messages(ListMessagesResponse { messages })
        }
        (Asked::Messages { held, .. }, _) if held.is_empty() => return unreachable(out),
        (Asked::Messages { held, .. }, _) => {
            Response::Messages(ListMessagesResponse { messages: held })
        }
        (Asked::TurnItems { .. }, Some(Older::Items(older))) => Response::Fetched(older),
        (Asked::TurnItems { .. }, _) => return unreachable(out),
    };
    answered(call, response, out);
}

fn streaming(call: CallId, tail: bool) -> Feeding {
    Feeding::Streaming {
        call,
        generation: None,
        catch_up: Some(CatchUp {
            reset: tail,
            events: Vec::new(),
        }),
    }
}

/// A replacing catch-up's records as the store absorbs them beside its
/// entries: the newest snapshot, and the appends and turn records, kept in
/// order for a delta.
fn fold_records(records: Vec<Record>, row: &AgentRow) -> (wire::Snapshot, Vec<Record>) {
    let mut snapshot: Option<wire::Snapshot> = None;
    let mut rest = Vec::new();
    for record in records {
        match record {
            Record::Snapshot(next) => {
                if snapshot
                    .as_ref()
                    .is_none_or(|held| held.revision < next.revision)
                {
                    snapshot = Some(next);
                }
            }
            other => rest.push(other),
        }
    }
    let snapshot = snapshot.unwrap_or_else(|| wire::Snapshot {
        kind: row.kind,
        status: Some(Box::new(wire::AgentStatus {
            phase: wire::Phase::Starting as i32,
            ..wire::AgentStatus::default()
        })),
        ..wire::Snapshot::default()
    });
    (snapshot, rest)
}

/// A record as a catch-up holds it until its CaughtUp.
fn event_of(of: session_event::Of) -> SessionEvent {
    event(of)
}

/// A record of a source's stream as the store absorbs it, and the items a
/// folded turn draws that an ended turn's event carries: kept, they let a
/// copy that joined the turn after its opener fold it with its prompt.
/// Only records are held or landed.
fn source_event(of: session_event::Of) -> (Record, Vec<Item>) {
    match of {
        session_event::Of::Item(item) => (Record::Item(item), Vec::new()),
        session_event::Of::Append(append) => (Record::Append(append), Vec::new()),
        session_event::Of::Snapshot(snapshot) => (Record::Snapshot(snapshot), Vec::new()),
        session_event::Of::Turn(wire::TurnEntry {
            turn: Some(turn),
            shown,
        }) => (Record::Turn(turn), shown),
        other => unreachable!("only records are held: {other:?}"),
    }
}

/// The replica row an inventory row describes.
pub fn from_wire(agent: &Agent) -> AgentRow {
    let mut row = AgentRow::new(
        AgentKey::new(agent.host_id.clone(), agent.agent_id.clone()),
        agent.kind,
        agent.folder.clone(),
    );
    row.name = agent.name.clone();
    row.parent = agent
        .parent
        .as_ref()
        .map(|parent| AgentKey::new(parent.host_id.clone(), parent.agent_id.clone()));
    row.lifecycle = agent.lifecycle;
    row.set_exit(&agent.exit.clone().unwrap_or_default());
    let mut status = agent.status().clone();
    row.title = status.title.take();
    row.status = status;
    row.created_at_ms = agent.created_at_ms;
    row.incarnation = agent.incarnation;
    row.descendants = agent.descendants;
    row.filing = agent.filing;
    row.filed_at_ms = agent.filed_at_ms;
    row.parent_incarnation = agent.parent_incarnation;
    row.unseen_turn = agent.unseen_turn;
    row.unseen_failed = agent.unseen_failed;
    row.started_by = agent
        .started_by
        .as_ref()
        .map(|agent| AgentKey::new(agent.host_id.clone(), agent.agent_id.clone()));
    row.native = agent.native.clone();
    row.provider = agent.provider.clone();
    // What the origin says under each experiment, whole and undecoded,
    // whatever this host runs: a client of this host, the phone's above
    // all, shows them though this host can switch none of them on.
    row.experimental = agent.experimental.clone();
    row.review = agent.review.clone();
    row.approvals = agent.approvals.clone();
    row
}

#[cfg(test)]
mod tests {
    use store::Sqlite;
    use wire::{CaughtUp, HostEntry, InventoryEvent, Opening};

    use super::*;
    use crate::payload::{CarrierKind, ClientRequest};
    use crate::{Input, LinkId, StartOptions};

    /// Whether `host`'s entry in the host set a step published says its
    /// rows are current.
    fn listed_current(out: &[Output], host: [u8; 16]) -> Option<bool> {
        out.iter().find_map(|output| match output {
            Output::Shell(ShellWork::Hosts { entries }) => entries
                .iter()
                .find(|entry| entry.host_id() == host)
                .map(wire::HostEntry::current),
            _ => None,
        })
    }

    const OWN: [u8; 16] = *b"own-host-0000000";
    const PEER: [u8; 16] = *b"far-host-0000000";
    const THEIRS: [u8; 16] = *b"agent-1111111111";
    /// The client's Subscribe on the replica.
    const WATCHING: CallId = CallId(50);

    fn daemon() -> Daemon {
        Daemon::new(
            Sqlite::open_in_memory(OWN).expect("a store opens"),
            StartOptions {
                generation: 1,
                budget: crate::StepBudget::UNLIMITED,
                ..StartOptions::default()
            },
        )
    }

    fn step(daemon: &mut Daemon, input: Input) -> Vec<Output> {
        let mut out = Vec::new();
        daemon.step(input, &mut out);
        out
    }

    fn key() -> AgentKey {
        AgentKey::new(PEER, THEIRS)
    }

    fn listed(lifecycle: wire::Lifecycle) -> Agent {
        Agent {
            host_id: PEER.to_vec(),
            agent_id: THEIRS.to_vec(),
            kind: wire::Kind::Codex as i32,
            folder: "/src".into(),
            lifecycle: lifecycle as i32,
            incarnation: 1,
            ..Agent::default()
        }
    }

    /// A host that runs no experiment keeps and serves a peer's
    /// `experimental` entries exactly as the peer sent them, under versions
    /// it runs, does not run or has never heard of, and replaces them whole
    /// when the peer's row changes: a client of it, the phone's above all,
    /// sees what the row says though this host can switch none of it on.
    #[test]
    fn a_peers_experiment_entries_ride_on_its_replica_rows_whatever_this_host_runs() {
        let mut daemon = daemon();
        let inventory = following(&mut daemon);
        let mut with_entries = Agent {
            name: "coder".into(),
            ..listed(wire::Lifecycle::Live)
        };
        with_entries
            .experimental
            .insert("sample/1".into(), b"payload".to_vec());
        with_entries
            .experimental
            .insert("teleport/3".into(), vec![0xff]);
        for of in [
            inventory_event::Of::Agent(with_entries.clone()),
            inventory_event::Of::CaughtUp(CaughtUp::default()),
        ] {
            step(&mut daemon, inventory_event(inventory, of));
        }
        let held = daemon
            .store
            .agent(&key())
            .unwrap()
            .expect("the replica row");
        assert_eq!(held.experimental, with_entries.experimental);
        let served = crate::serve::to_wire(&held);
        assert_eq!(served.experimental, with_entries.experimental);
        assert_eq!(served.name, "coder");

        // The peer's next row says only the entry it does not know.
        let mut changed = with_entries.clone();
        changed.experimental.remove("sample/1");
        step(
            &mut daemon,
            inventory_event(inventory, inventory_event::Of::Agent(changed.clone())),
        );
        let held = daemon
            .store
            .agent(&key())
            .unwrap()
            .expect("the replica row");
        assert_eq!(held.experimental, changed.experimental);
    }

    /// A sandbox's rows are written by a machine an agent has the run of.
    /// Its row for another host's agent does not take that agent's place,
    /// nor does its removal take it away, and it hangs its agents only on
    /// the parent it was started for.
    #[test]
    fn a_sandbox_speaks_only_for_its_own_agents() {
        const MINE: [u8; 16] = *b"agent-mine-00000";
        const PARENT: [u8; 16] = *b"agent-parent-000";
        let mut daemon = daemon();
        let inventory = following(&mut daemon);
        let mut store = daemon.trust().clone();
        store.assign_role(
            uuid::Uuid::from_bytes(PEER),
            Role::Sandbox {
                started_for: Some(crate::trust::Starter {
                    host: HostId(OWN),
                    agent: PARENT,
                }),
            },
        );
        daemon.trust_for_test(store);
        let mine = AgentKey::new(OWN, MINE);
        let mut row = AgentRow::new(mine.clone(), 1, "/src");
        row.name = "mine".into();
        daemon.store.put_agent(&row).unwrap();
        daemon.changes = daemon.store.changes();

        let named = |host: [u8; 16], agent: [u8; 16]| {
            Some(wire::AgentRef {
                host_id: host.to_vec(),
                agent_id: agent.to_vec(),
            })
        };
        let row = |agent: [u8; 16], parent| Agent {
            // Another host's, which the row has no say in.
            host_id: OWN.to_vec(),
            agent_id: agent.to_vec(),
            parent,
            ..listed(wire::Lifecycle::Live)
        };
        let removed = |agent: [u8; 16]| {
            inventory_event::Of::AgentRemoved(wire::AgentRemoved {
                host_id: OWN.to_vec(),
                agent_id: agent.to_vec(),
            })
        };
        let parent_of = |daemon: &Daemon, agent: [u8; 16]| {
            let row = daemon.store.agent(&AgentKey::new(PEER, agent)).unwrap();
            row.expect("the sandbox's own agent is held under its host")
                .parent
                .map(|parent| parent.agent)
        };
        for of in [
            inventory_event::Of::Agent(row(THEIRS, named(OWN, PARENT))),
            inventory_event::Of::Agent(row(MINE, None)),
            inventory_event::Of::CaughtUp(CaughtUp::default()),
        ] {
            step(&mut daemon, inventory_event(inventory, of));
        }
        assert_eq!(parent_of(&daemon, THEIRS), Some(PARENT.to_vec()));
        for of in [
            inventory_event::Of::Agent(row(THEIRS, named(OWN, MINE))),
            inventory_event::Of::Agent(row(MINE, None)),
            removed(MINE),
        ] {
            step(&mut daemon, inventory_event(inventory, of));
        }
        assert_eq!(parent_of(&daemon, THEIRS), None, "a parent it may not name");
        assert_eq!(
            daemon.store.agent(&AgentKey::new(PEER, MINE)).unwrap(),
            None,
            "it holds no agent under another host's agent's id"
        );
        let kept = daemon.store.agent(&mine).unwrap().expect("still here");
        assert_eq!(kept.name, "mine");
    }

    /// The chat is listed from the start, by the name its person last gave it
    /// and as what this device takes it to be at, and once the sandbox lists it
    /// itself nothing others say of it changes that.
    #[test]
    fn a_sandboxs_chat_is_listed_before_the_sandbox_is_there() {
        let mut daemon = daemon();
        let await_chat = |daemon: &mut Daemon, call, name: &str, phase: wire::Phase| {
            let agent = Agent {
                name: name.into(),
                status: Some(Box::new(wire::AgentStatus {
                    phase: phase as i32,
                    ..wire::AgentStatus::default()
                })),
                ..listed(wire::Lifecycle::Live)
            };
            let request = ClientRequest::AwaitChat {
                chat: Box::new(agent),
                first: Some(Box::new(item("prompt", 1, 1))),
                filed: false,
            };
            let out = step(
                daemon,
                Input::ClientCall {
                    call: CallId(call),
                    request,
                },
            );
            assert!(out.iter().any(|output| matches!(
                output,
                Output::EndCall {
                    status: Status::Ok,
                    ..
                }
            )));
            let row = daemon.store.agent(&key()).unwrap();
            row.map(|row| (row.name, row.status.phase()))
        };
        use wire::Phase::{Idle, Starting, Unspecified};
        assert_eq!(
            await_chat(&mut daemon, 900, "early", Starting),
            None,
            "of no host known"
        );
        let inventory = following(&mut daemon);
        for (call, name, phase) in [(901, "waiting", Starting), (902, "renamed", Idle)] {
            assert_eq!(
                await_chat(&mut daemon, call, name, phase),
                Some((name.to_owned(), Starting))
            );
        }
        let first = daemon.store.get(&key(), "prompt").unwrap();
        assert!(first.is_some(), "it opens with the message it is sent");
        let own = Agent {
            name: "its own".into(),
            ..listed(wire::Lifecycle::Live)
        };
        let host = wire::HostEntry {
            generation: 1,
            ..wire::HostEntry::default()
        };
        for of in [
            inventory_event::Of::Host(host),
            inventory_event::Of::Agent(own),
            inventory_event::Of::CaughtUp(CaughtUp::default()),
        ] {
            step(&mut daemon, inventory_event(inventory, of));
        }
        assert_eq!(
            await_chat(&mut daemon, 903, "late", Idle),
            Some(("its own".to_owned(), Unspecified))
        );
        // Its person is done with it while it can't be started to hear so.
        let filed = ClientRequest::AwaitChat {
            chat: Box::new(Agent {
                name: "late".into(),
                filing: wire::Filing::Closed as i32,
                ..listed(wire::Lifecycle::Live)
            }),
            first: None,
            filed: true,
        };
        let (call, request) = (CallId(904), filed);
        step(&mut daemon, Input::ClientCall { call, request });
        let row = daemon.store.agent(&key()).unwrap().unwrap();
        assert!(row.is_closed());
        assert_eq!(row.name, "its own");
    }

    /// A sandbox may be linked to before it has made the agent it is for. Its
    /// chat stays, with whoever reads it, however often the sandbox lists
    /// nothing, and once it has listed the agent a listing without it is the
    /// end of the chat.
    #[test]
    fn a_sandboxs_chat_outlasts_a_listing_from_before_its_agent_was_made() {
        let mut daemon = daemon();
        let mut inventory = following(&mut daemon);
        let chat = ClientRequest::AwaitChat {
            chat: Box::new(listed(wire::Lifecycle::Live)),
            first: None,
            filed: false,
        };
        let reads = ClientRequest::SubscribeSession {
            agent_id: THEIRS.to_vec(),
            tail: 10,
        };
        for (call, request) in [(CallId(900), chat), (WATCHING, reads)] {
            step(&mut daemon, Input::ClientCall { call, request });
        }
        let entry = || {
            inventory_event::Of::Host(wire::HostEntry {
                generation: 1,
                ..wire::HostEntry::default()
            })
        };
        let caught_up = || inventory_event::Of::CaughtUp(CaughtUp::default());
        let own = || inventory_event::Of::Agent(listed(wire::Lifecycle::Live));
        // Each listing of the sandbox's, then what its stream says after it,
        // and whether the chat is there still.
        for (listing, then, kept) in [
            (vec![entry(), caught_up()], None, true),
            (vec![entry(), caught_up()], Some(own()), true),
            (vec![entry(), caught_up()], None, false),
        ] {
            let mut out = Vec::new();
            for of in listing.into_iter().chain(then) {
                out.extend(step(&mut daemon, inventory_event(inventory, of)));
            }
            assert_eq!(daemon.store.agent(&key()).unwrap().is_some(), kept);
            let ended = out
                .iter()
                .any(|output| matches!(output, Output::EndCall { call: WATCHING, .. }));
            assert_eq!(ended, !kept, "{out:?}");
            if kept {
                let lagged = inventory_event::Of::Lagged(wire::Lagged::default());
                let again = step(&mut daemon, inventory_event(inventory, lagged));
                inventory = calls(&again)
                    .iter()
                    .find(|(_, request)| matches!(request, PeerRequest::FollowAgents))
                    .expect("it asks for the listing afresh")
                    .0;
            }
        }
    }

    /// The calls the step made of `PEER`.
    fn calls(out: &[Output]) -> Vec<(CallId, PeerRequest)> {
        out.iter()
            .filter_map(|output| match output {
                Output::Call {
                    host,
                    call,
                    request,
                } if *host == HostId(PEER) => Some((*call, request.clone())),
                _ => None,
            })
            .collect()
    }

    fn inventory_event(call: CallId, of: inventory_event::Of) -> Input {
        Input::PeerAnswer {
            call,
            answer: Answer::Inventory(InventoryEvent { of: Some(of) }),
        }
    }

    fn session(call: CallId, of: session_event::Of) -> Input {
        Input::PeerAnswer {
            call,
            answer: Answer::Session(event(of)),
        }
    }

    /// An item as the origin sends it; one keyed `p…` a person sent.
    fn item(key: &str, order: u64, revision: u64) -> Item {
        Item {
            key: key.into(),
            from_person: key.starts_with('p'),
            text: format!("row {order}"),
            order,
            revision,
            ..Item::default()
        }
    }

    /// What the client's stream on the replica was answered.
    fn answered_to_watching(out: &[Output]) -> Vec<session_event::Of> {
        out.iter()
            .filter_map(|output| match output {
                Output::Answer {
                    call: WATCHING,
                    response: Response::Session(event),
                } => event.of.clone(),
                _ => None,
            })
            .collect()
    }

    /// A daemon that trusts `PEER`, linked to it, following its inventory:
    /// the inventory call it made.
    fn following(daemon: &mut Daemon) -> CallId {
        assert_eq!(
            {
                daemon.trust_for_test(crate::trust::TrustStore::of_hosts(vec![HostId(PEER)]));
                step(daemon, Input::Started)
            }
            .iter()
            .filter(|output| matches!(output, Output::ArmTimer { .. }))
            .count(),
            0,
            "nothing is followed before a route reaches it"
        );
        let up = step(
            daemon,
            Input::LinkUp {
                link: LinkId(1),
                peer: HostId(PEER),
                kind: CarrierKind::Direct,
                lan: false,
                resumed: None,
            },
        );
        assert!(
            up.contains(&Output::ArmTimer {
                id: TimerId::Follow(HostId(PEER)),
                at_ms: 0,
            }),
            "a route reaching a trusted host follows it at once, by a timer: {up:?}"
        );
        assert_eq!(
            calls(&up),
            Vec::new(),
            "a step that reports a link makes no call: it holds no store"
        );
        let due = step(
            daemon,
            Input::Timer {
                id: TimerId::Follow(HostId(PEER)),
            },
        );
        match calls(&due).as_slice() {
            [(call, PeerRequest::FollowAgents)] => *call,
            other => panic!("the timer subscribes to the inventory: {other:?}"),
        }
    }

    /// Following, listed the replica agent and caught up: the source call.
    fn sourced(daemon: &mut Daemon) -> (CallId, CallId) {
        let inventory = following(daemon);
        let host = HostEntry {
            host: Some(wire::Host {
                host_id: PEER.to_vec(),
                ..Default::default()
            }),
            generation: 3,
            ..Default::default()
        };
        step(
            daemon,
            inventory_event(inventory, inventory_event::Of::Host(host)),
        );
        let agent = listed(wire::Lifecycle::Live);
        let quiet = step(
            daemon,
            inventory_event(inventory, inventory_event::Of::Agent(agent)),
        );
        assert!(
            daemon.store.agent(&key()).unwrap().is_none(),
            "a listing is written only at its CaughtUp: {quiet:?}"
        );
        let caught_up = step(
            daemon,
            inventory_event(
                inventory,
                inventory_event::Of::CaughtUp(CaughtUp::default()),
            ),
        );
        assert_eq!(listed_current(&caught_up, PEER), Some(true));
        assert!(daemon.sources().ready(HostId(PEER)));
        assert_eq!(daemon.store.host_generation(&PEER).unwrap(), Some(3));
        let source = match calls(&caught_up).as_slice() {
            [(call, PeerRequest::FollowSession(request))] => {
                assert_eq!(request.agent_id, THEIRS.to_vec());
                assert_eq!(
                    (request.tail, request.cursor),
                    (daemon.settings.tail_entries, None),
                    "with no block it names no cursor and asks for a tail of K"
                );
                *call
            }
            other => panic!("the sweep opens the listed agent's source: {other:?}"),
        };
        assert!(caught_up.contains(&Output::Shell(ShellWork::Sourcing {
            agent: key(),
            open: true,
        })));
        (inventory, source)
    }

    fn far_child(new_worktree: bool) -> ClientRequest {
        ClientRequest::CreateAgent(Box::new(crate::Create {
            parent_incarnation: 1,
            started_by: None,
            agent: FAR_CHILD,
            folder: "/src".into(),
            given: Some("child".into()),
            branches: BTreeSet::new(),
            new_worktree: new_worktree.then_some(crate::workspaces::StartFrom::Checkout),
            workspace: None,
            recent: None,
            spec: wire::AgentSpec {
                agent_id: FAR_CHILD.0.to_vec(),
                kind: wire::Kind::Codex as i32,
                parent: Some(wire::AgentRef {
                    host_id: PEER.to_vec(),
                    agent_id: THEIRS.to_vec(),
                }),
                ..wire::AgentSpec::default()
            },
        }))
    }

    const FAR_CHILD: crate::AgentId = crate::AgentId(*b"child-0000000000");

    /// A create in a new worktree writes its row only when the worktree is
    /// made; the far parent is judged again then, so a parent whose row
    /// said it exited meanwhile refuses it.
    #[test]
    fn a_worktree_create_under_a_far_parent_is_judged_again_when_its_row_is_written() {
        let mut daemon = daemon();
        step(&mut daemon, Input::Swept);
        let (inventory, _) = sourced(&mut daemon);
        let asked = step(
            &mut daemon,
            Input::ClientCall {
                call: CallId(1),
                request: far_child(true),
            },
        );
        let job = asked
            .iter()
            .find_map(|output| match output {
                Output::Job {
                    id,
                    op: crate::Job::Workspace(crate::workspaces::WorkspaceJob::Plan { .. }),
                } => Some(*id),
                _ => None,
            })
            .unwrap_or_else(|| panic!("the workspace plan is asked for first: {asked:?}"));
        step(
            &mut daemon,
            inventory_event(
                inventory,
                inventory_event::Of::Agent(listed(wire::Lifecycle::Exited)),
            ),
        );
        let made = step(
            &mut daemon,
            Input::JobDone {
                job,
                result: crate::payload::JobResult::Workspace(
                    crate::workspaces::WorkspaceDone::Planned(Ok(crate::workspaces::Planned {
                        workspace: crate::workspaces::Key {
                            kind: crate::workspaces::Kind::Git,
                            id: "/src/.worktrees/child".into(),
                        },
                        plan: crate::workspaces::Plan {
                            repository: "/src".into(),
                            name: "child".into(),
                            branch: "child".into(),
                            from: crate::workspaces::StartFrom::Checkout,
                        },
                        base_branch: Some("main".into()),
                    })),
                ),
            },
        );
        let refused = made.iter().find_map(|output| match output {
            Output::EndCall {
                call: CallId(1),
                status: crate::payload::Status::Failed(crate::payload::CallError::Registry(refusal)),
            } => Some(refusal.clone()),
            _ => None,
        });
        assert_eq!(
            refused,
            Some(crate::Refusal::ParentEnded(crate::AgentId(THEIRS))),
            "{made:?}"
        );
        assert!(
            daemon
                .store
                .agent(&AgentKey::new(OWN, FAR_CHILD.0))
                .unwrap()
                .is_none(),
            "no row is written"
        );
    }

    #[test]
    fn a_catch_up_is_absorbed_whole_at_its_caught_up_and_only_then_answered() {
        let mut daemon = daemon();
        let (_, source) = sourced(&mut daemon);
        let opened = step(
            &mut daemon,
            Input::ClientCall {
                call: WATCHING,
                request: ClientRequest::SubscribeSession {
                    agent_id: THEIRS.to_vec(),
                    tail: 10,
                },
            },
        );
        assert!(
            !answered_to_watching(&opened)
                .iter()
                .any(|of| matches!(of, session_event::Of::Detached(_))),
            "a followed replica is not served as detached: {opened:?}"
        );
        assert!(
            matches!(
                answered_to_watching(&opened).first(),
                Some(session_event::Of::Opening(Opening { generation: 0 }))
            ),
            "a replica no source caught up yet opens under no generation: {opened:?}"
        );

        step(
            &mut daemon,
            session(
                source,
                session_event::Of::Opening(Opening { generation: 3 }),
            ),
        );
        let held = step(
            &mut daemon,
            session(source, session_event::Of::Item(item("a", 5, 1))),
        );
        assert_eq!(answered_to_watching(&held), Vec::new());
        assert!(daemon.store.get(&key(), "a").unwrap().is_none());

        let landed = step(
            &mut daemon,
            session(
                source,
                session_event::Of::CaughtUp(CaughtUp { revision: 1 }),
            ),
        );
        assert!(daemon.store.get(&key(), "a").unwrap().is_some());
        let told = answered_to_watching(&landed);
        assert!(
            matches!(
                told.as_slice(),
                [
                    session_event::Of::Reset(wire::Reset { generation: 3 }),
                    session_event::Of::Snapshot(_),
                    session_event::Of::Item(_),
                    session_event::Of::CaughtUp(CaughtUp { revision: 1 }),
                ]
            ),
            "a tail replaces the block under the origin's generation, then reads as the store \
             holds it: {told:?}"
        );
        assert!(landed.contains(&Output::Shell(ShellWork::Wrote)));
        let row = daemon.store.agent(&key()).unwrap().unwrap();
        assert_eq!((row.source_cursor, row.source_generation), (1, 3));

        // A live record after the catch-up is absorbed and answered at once.
        let live = step(
            &mut daemon,
            session(source, session_event::Of::Item(item("b", 6, 2))),
        );
        assert!(matches!(
            answered_to_watching(&live).as_slice(),
            [session_event::Of::Item(Item { revision: 2, .. })]
        ));
    }

    /// A copy whose tail began after a turn's opener never held the
    /// prompt; the turn's ending event carries it, the copy keeps it below
    /// its block, and its readers fold the turn with it.
    #[test]
    fn a_copy_that_joined_mid_turn_keeps_the_opener_its_end_event_carries() {
        let mut daemon = daemon();
        let (_, source) = sourced(&mut daemon);
        step(
            &mut daemon,
            Input::ClientCall {
                call: WATCHING,
                request: ClientRequest::SubscribeSession {
                    agent_id: THEIRS.to_vec(),
                    tail: 10,
                },
            },
        );
        step(
            &mut daemon,
            session(
                source,
                session_event::Of::Opening(Opening { generation: 3 }),
            ),
        );
        let work = Item {
            turn: 1,
            ..item("work", 6, 2)
        };
        step(&mut daemon, session(source, session_event::Of::Item(work)));
        step(
            &mut daemon,
            session(
                source,
                session_event::Of::CaughtUp(CaughtUp { revision: 2 }),
            ),
        );
        let ended = wire::Turn {
            id: 1,
            revision: 3,
            first_order: 5,
            last_order: 6,
            started_at_ms: 1,
            ended_at_ms: Some(2),
            outcome: wire::TurnOutcome::Completed as i32,
            opened_by: vec!["prompt".into()],
            ..Default::default()
        };
        let prompt = Item {
            turn: 1,
            ..item("prompt", 5, 1)
        };
        let live = step(
            &mut daemon,
            session(
                source,
                session_event::Of::Turn(wire::TurnEntry {
                    turn: Some(ended),
                    shown: vec![prompt.clone()],
                }),
            ),
        );
        assert_eq!(daemon.store.get(&key(), "prompt").unwrap(), Some(prompt));
        assert_eq!(daemon.store.turn_whole(&key(), 1).unwrap(), Some(true));
        let row = daemon.store.agent(&key()).unwrap().unwrap();
        assert_eq!(row.complete_from_order, Some(6), "the block did not move");
        let told = answered_to_watching(&live);
        let [session_event::Of::Turn(entry)] = told.as_slice() else {
            panic!("the turn is told once: {told:?}");
        };
        let shown: Vec<&str> = entry.shown.iter().map(|item| item.key.as_str()).collect();
        assert_eq!(shown, ["prompt"]);
    }

    #[test]
    fn a_copy_takes_its_sources_turn_records_and_tells_its_readers_with_the_shown_items() {
        let mut daemon = daemon();
        let (_, source) = sourced(&mut daemon);
        step(
            &mut daemon,
            Input::ClientCall {
                call: WATCHING,
                request: ClientRequest::SubscribeSession {
                    agent_id: THEIRS.to_vec(),
                    tail: 10,
                },
            },
        );
        step(
            &mut daemon,
            session(
                source,
                session_event::Of::Opening(Opening { generation: 3 }),
            ),
        );
        let prompt = Item {
            turn: 1,
            ..item("prompt", 5, 1)
        };
        step(
            &mut daemon,
            session(source, session_event::Of::Item(prompt)),
        );
        step(
            &mut daemon,
            session(
                source,
                session_event::Of::CaughtUp(CaughtUp { revision: 1 }),
            ),
        );

        // The origin's newest revision is its turn's end record: the copy
        // stores it, its cursor passes it, and its readers hear of it as the
        // origin's do, with the items a folded turn draws.
        let ended = wire::Turn {
            id: 1,
            revision: 2,
            first_order: 5,
            last_order: 5,
            started_at_ms: 1,
            ended_at_ms: Some(2),
            outcome: wire::TurnOutcome::Completed as i32,
            opened_by: vec!["prompt".into()],
            ..Default::default()
        };
        let live = step(
            &mut daemon,
            session(
                source,
                session_event::Of::Turn(wire::TurnEntry {
                    turn: Some(ended.clone()),
                    shown: Vec::new(),
                }),
            ),
        );
        assert_eq!(daemon.store.turn(&key(), 1).unwrap(), Some(ended.clone()));
        assert_eq!(daemon.store.turn_whole(&key(), 1).unwrap(), Some(true));
        assert_eq!(daemon.store.cursor(&key()).unwrap(), 2);
        let told = answered_to_watching(&live);
        let [session_event::Of::Turn(entry)] = told.as_slice() else {
            panic!("the turn is told once: {told:?}");
        };
        assert_eq!(entry.turn.as_ref(), Some(&ended));
        let shown: Vec<&str> = entry.shown.iter().map(|item| item.key.as_str()).collect();
        assert_eq!(shown, ["prompt"]);
    }

    /// A finished turn's record as its origin sends it.
    fn finished(
        id: u64,
        revision: u64,
        orders: (u64, u64),
        opened_by: &str,
        answer: &str,
    ) -> wire::Turn {
        wire::Turn {
            id,
            revision,
            first_order: orders.0,
            last_order: orders.1,
            started_at_ms: 1,
            ended_at_ms: Some(2),
            outcome: wire::TurnOutcome::Completed as i32,
            opened_by: vec![opened_by.into()],
            answer: vec![answer.into()],
            ..Default::default()
        }
    }

    fn of_turn(item: Item, turn: u64) -> Item {
        Item { turn, ..item }
    }

    /// Each event a stream was told, short: an item by its key, a turn by
    /// its id and the keys it draws, or `open` while it runs.
    fn shapes(told: &[session_event::Of]) -> Vec<String> {
        told.iter()
            .map(|of| match of {
                session_event::Of::Item(item) => item.key.clone(),
                session_event::Of::Turn(entry) => {
                    let turn = entry.turn.as_ref().expect("a turn event carries its turn");
                    let shown: Vec<&str> =
                        entry.shown.iter().map(|item| item.key.as_str()).collect();
                    match turn.ended_at_ms {
                        None if shown.is_empty() => format!("turn {} open", turn.id),
                        None => format!("turn {} open [{}]", turn.id, shown.join(" ")),
                        Some(_) => format!("turn {} [{}]", turn.id, shown.join(" ")),
                    }
                }
                session_event::Of::Reset(_) => "reset".into(),
                session_event::Of::Snapshot(_) => "snapshot".into(),
                session_event::Of::Marks(marks) => format!("marks {:?}", marks.orders),
                session_event::Of::CaughtUp(caught_up) => {
                    format!("caught_up r{}", caught_up.revision)
                }
                other => format!("{other:?}"),
            })
            .collect()
    }

    /// A copy told to follow by entries, its source caught up on a loose
    /// row, turn 1 (prompt, work, answer), turn 2 (prompt, two works,
    /// answer) and the running turn 3, watched by an item-mode client: what
    /// the catch-up's landing told.
    fn outline_copy(daemon: &mut Daemon) -> (CallId, Vec<Output>) {
        let (inventory, source) = sourced(daemon);
        step(
            daemon,
            Input::ClientCall {
                call: WATCHING,
                request: ClientRequest::SubscribeSession {
                    agent_id: THEIRS.to_vec(),
                    tail: 10,
                },
            },
        );
        let entry = |turn, shown| {
            session_event::Of::Turn(wire::TurnEntry {
                turn: Some(turn),
                shown,
            })
        };
        let running = wire::Turn {
            id: 3,
            revision: 12,
            first_order: 9,
            last_order: 9,
            started_at_ms: 3,
            ..Default::default()
        };
        for of in [
            session_event::Of::Opening(Opening { generation: 3 }),
            session_event::Of::Item(item("hello", 1, 1)),
            entry(
                finished(1, 5, (2, 4), "p1", "a1"),
                vec![of_turn(item("p1", 2, 2), 1), of_turn(item("a1", 4, 4), 1)],
            ),
            entry(
                finished(2, 10, (5, 8), "p2", "a2"),
                vec![of_turn(item("p2", 5, 6), 2), of_turn(item("a2", 8, 9), 2)],
            ),
            entry(running, Vec::new()),
            session_event::Of::Item(of_turn(item("p3", 9, 13), 3)),
        ] {
            step(daemon, session(source, of));
        }
        let landed = step(
            daemon,
            session(
                source,
                session_event::Of::CaughtUp(CaughtUp { revision: 13 }),
            ),
        );
        (inventory, landed)
    }

    /// A copy told to follow by entries asks its source so, for a tail of
    /// entries; it keeps finished turns as their outline below the running
    /// turn's items, and its item-mode readers see the turns as it holds
    /// them.
    #[test]
    fn a_copy_follows_by_entries_when_told_to() {
        let mut daemon = daemon();
        let (_, landed) = outline_copy(&mut daemon);
        assert_eq!(
            shapes(&answered_to_watching(&landed)),
            [
                "reset",
                "snapshot",
                "hello",
                "turn 1 [p1 a1]",
                "turn 2 [p2 a2]",
                "turn 3 open",
                "p3",
                "caught_up r13",
            ]
        );
        assert_eq!(daemon.store.turn_whole(&key(), 1).unwrap(), Some(false));
        assert_eq!(daemon.store.turn_whole(&key(), 2).unwrap(), Some(false));
        assert!(daemon.store.get(&key(), "w2").unwrap().is_none());
        let row = daemon.store.agent(&key()).unwrap().unwrap();
        assert_eq!(
            row.complete_from_order,
            Some(1),
            "the outline is contiguous"
        );
        assert_eq!(row.source_cursor, 13);
    }

    /// A copy following an origin whose opening came mid-way through a long
    /// running turn: finished turn 1 (orders 1-3), then turn 2's prompt at
    /// order 4 with its record, and its newest items w276..w299 at orders
    /// 281-304. Its earlier work, orders 5-280, is at the origin.
    fn opened_mid_turn(daemon: &mut Daemon) -> CallId {
        let (inventory, source) = sourced(daemon);
        let running = wire::Turn {
            id: 2,
            revision: 400,
            first_order: 4,
            last_order: 304,
            started_at_ms: 3,
            opened_by: vec!["p2".into()],
            ..Default::default()
        };
        let mut opening = vec![
            session_event::Of::Opening(Opening { generation: 3 }),
            session_event::Of::Turn(wire::TurnEntry {
                turn: Some(finished(1, 5, (1, 3), "p1", "a1")),
                shown: vec![of_turn(item("p1", 1, 1), 1), of_turn(item("a1", 3, 3), 1)],
            }),
            session_event::Of::Turn(wire::TurnEntry {
                turn: Some(running),
                shown: vec![of_turn(item("p2", 4, 6), 2)],
            }),
        ];
        for n in 276..300 {
            opening.push(session_event::Of::Item(of_turn(
                item(&format!("w{n}"), n + 5, n + 100),
                2,
            )));
        }
        opening.push(session_event::Of::CaughtUp(CaughtUp { revision: 400 }));
        for of in opening {
            step(daemon, session(source, of));
        }
        inventory
    }

    /// A copy that opens on a turn already running holds it as its origin's
    /// opening carries it: the prompt with the record, the newest items,
    /// its earlier work at the origin. Its own readers open on it the
    /// same, page older to finished turns only, and expanding the earlier
    /// work asks the origin for the turn from its top.
    #[test]
    fn a_copy_opening_mid_turn_holds_and_serves_the_running_turn_as_one_entry() {
        let mut daemon = daemon();
        opened_mid_turn(&mut daemon);
        assert_eq!(daemon.store.turn_whole(&key(), 2).unwrap(), Some(false));
        assert!(daemon.store.get(&key(), "w275").unwrap().is_none());

        let newest: Vec<String> = (276..300).map(|n| format!("w{n}")).collect();
        let opened = step(
            &mut daemon,
            Input::ClientCall {
                call: WATCHING,
                request: ClientRequest::SubscribeSession {
                    agent_id: THEIRS.to_vec(),
                    tail: 24,
                },
            },
        );
        let told = shapes(&answered_to_watching(&opened));
        assert_eq!(
            told[1..4],
            ["snapshot", "turn 1 [p1 a1]", "turn 2 open [p2]"]
        );
        assert_eq!(told[4..28], newest[..]);
        assert_eq!(told.len(), 29, "then its marker: {told:?}");

        // Paging older from the opening reads the finished turn; what the
        // copy holds is all of it, the origin asked only below.
        let paged = step(
            &mut daemon,
            Input::ClientCall {
                call: CallId(60),
                request: ClientRequest::ListEntries(wire::ListEntriesRequest {
                    agent_id: THEIRS.to_vec(),
                    before_order: Some(281),
                    page_size: 24,
                }),
            },
        );
        let below = match calls(&paged).as_slice() {
            [(below, PeerRequest::ListEntries(request))] => {
                assert_eq!(request.before_order, Some(1));
                *below
            }
            other => panic!("the origin is asked below the block: {other:?}"),
        };
        let answered = step(
            &mut daemon,
            Input::PeerAnswer {
                call: below,
                answer: Answer::Reply(Box::new(PeerReply::Entries(wire::ListEntriesResponse {
                    entries: Vec::new(),
                    exhausted: true,
                }))),
            },
        );
        let page = answered
            .iter()
            .find_map(|output| match output {
                Output::Answer {
                    call: CallId(60),
                    response: Response::Entries(page),
                } => Some(page.clone()),
                _ => None,
            })
            .expect("the client is answered");
        let turns: Vec<u64> = page
            .entries
            .iter()
            .map(|entry| match &entry.of {
                Some(wire::entry::Of::Turn(entry)) => entry.turn.as_ref().unwrap().id,
                other => panic!("only finished turns are older: {other:?}"),
            })
            .collect();
        assert_eq!(turns, [1]);

        // Its earlier work is the origin's to read, from the turn's top.
        let expanded = step(
            &mut daemon,
            Input::ClientCall {
                call: CallId(61),
                request: ClientRequest::ListItems(wire::ListItemsRequest {
                    agent_id: THEIRS.to_vec(),
                    turn: 2,
                    page_size: 200,
                    ..wire::ListItemsRequest::default()
                }),
            },
        );
        match calls(&expanded).as_slice() {
            [(_, PeerRequest::ListItems(request))] => {
                assert_eq!((request.turn, request.after_order), (2, 0));
            }
            other => panic!("the origin is asked for the turn: {other:?}"),
        }
    }

    /// A copy that joined a long running turn by its tail holds its prompt
    /// and newest items, the earlier work between them at the origin. A
    /// read of the earlier work never answers from the sparse rows: every
    /// page asks the origin, whose answers are not kept while the turn
    /// runs (they may be older than what the stream has said since), and
    /// with the origin away the read fails rather than skipping to the
    /// newest items.
    #[test]
    fn a_running_turn_a_copy_joined_by_its_tail_is_read_through_its_gap() {
        let read = |daemon: &mut Daemon, call: u64, after_order: u64| {
            step(
                daemon,
                Input::ClientCall {
                    call: CallId(call),
                    request: ClientRequest::ListItems(wire::ListItemsRequest {
                        agent_id: THEIRS.to_vec(),
                        turn: 2,
                        after_order,
                        page_size: 200,
                    }),
                },
            )
        };
        let asked = |out: &[Output]| match calls(out).as_slice() {
            [(page, PeerRequest::ListItems(request))] => (*page, request.after_order),
            other => panic!("the origin is asked: {other:?}"),
        };
        let work = |orders: std::ops::RangeInclusive<u64>| -> Vec<Item> {
            orders
                .map(|order| of_turn(item(&format!("e{order}"), order, order + 1000), 2))
                .collect()
        };
        let answer = |daemon: &mut Daemon, page, items| {
            step(
                daemon,
                Input::PeerAnswer {
                    call: page,
                    answer: Answer::Reply(Box::new(PeerReply::Fetched(wire::ListItemsResponse {
                        items,
                        done: false,
                    }))),
                },
            )
        };

        let mut daemon = daemon();
        opened_mid_turn(&mut daemon);
        let (page, after) = asked(&read(&mut daemon, 60, 4));
        assert_eq!(after, 4, "from the prompt");
        let out = answer(&mut daemon, page, work(5..=104));
        let page = out
            .iter()
            .find_map(|output| match output {
                Output::Answer {
                    call: CallId(60),
                    response: Response::Fetched(page),
                } => Some(page.clone()),
                _ => None,
            })
            .expect("the reader is answered with the origin's page");
        let orders: Vec<u64> = page.items.iter().map(|item| item.order).collect();
        assert_eq!(orders, (5..=104).collect::<Vec<_>>());
        assert!(daemon.store.get(&key(), "e5").unwrap().is_none());
        assert_eq!(daemon.store.turn_whole(&key(), 2).unwrap(), Some(false));
        // The next page is the origin's too, and so is one that starts
        // among the newest items the copy does hold.
        let (page, after) = asked(&read(&mut daemon, 61, 104));
        assert_eq!(after, 104);
        answer(&mut daemon, page, work(105..=280));
        assert_eq!(daemon.store.turn_whole(&key(), 2).unwrap(), Some(false));
        let (_, after) = asked(&read(&mut daemon, 62, 280));
        assert_eq!(after, 280);

        // With the origin out of reach, the gap fails to read.
        let mut away = self::daemon();
        let inventory = opened_mid_turn(&mut away);
        step(
            &mut away,
            Input::PeerAnswer {
                call: inventory,
                answer: Answer::Ended,
            },
        );
        assert_eq!(
            read(&mut away, 63, 4),
            vec![Output::EndCall {
                call: CallId(63),
                status: Status::Failed(CallError::OriginUnreachable),
            }]
        );
    }

    /// Opening a turn a copy holds as its outline asks the origin for the
    /// turn's items once; what comes back is kept with the turn, which is
    /// whole from then on and opened from the copy's own store.
    #[test]
    fn list_items_of_a_turn_on_a_copy_asks_the_owner_once_and_then_answers_locally() {
        let mut daemon = daemon();
        outline_copy(&mut daemon);
        let list = ClientRequest::ListItems(wire::ListItemsRequest {
            agent_id: THEIRS.to_vec(),
            turn: 1,
            page_size: 50,
            ..wire::ListItemsRequest::default()
        });
        let asked = step(
            &mut daemon,
            Input::ClientCall {
                call: CallId(60),
                request: list.clone(),
            },
        );
        let page = match calls(&asked).as_slice() {
            [(page, PeerRequest::ListItems(request))] => {
                assert_eq!((request.turn, request.after_order), (1, 0));
                *page
            }
            other => panic!("the origin is asked for the turn: {other:?}"),
        };
        let work = of_turn(item("w1", 3, 3), 1);
        let items = vec![
            of_turn(item("p1", 2, 2), 1),
            work.clone(),
            of_turn(item("a1", 4, 4), 1),
        ];
        let answered = step(
            &mut daemon,
            Input::PeerAnswer {
                call: page,
                answer: Answer::Reply(Box::new(PeerReply::Fetched(wire::ListItemsResponse {
                    items: items.clone(),
                    done: true,
                }))),
            },
        );
        let fetched = |out: &[Output], call| {
            out.iter().find_map(|output| match output {
                Output::Answer {
                    call: answered,
                    response: Response::Fetched(page),
                } if *answered == call => Some(page.clone()),
                _ => None,
            })
        };
        let first = fetched(&answered, CallId(60)).expect("the client is answered");
        assert_eq!((first.items.clone(), first.done), (items.clone(), true));
        assert!(answered.contains(&Output::Shell(ShellWork::Wrote)));
        assert_eq!(daemon.store.get(&key(), "w1").unwrap(), Some(work));
        assert_eq!(daemon.store.turn_whole(&key(), 1).unwrap(), Some(true));

        let again = step(
            &mut daemon,
            Input::ClientCall {
                call: CallId(61),
                request: list,
            },
        );
        assert_eq!(
            calls(&again),
            Vec::new(),
            "a whole turn is not asked for again"
        );
        let second = fetched(&again, CallId(61)).expect("answered from the store");
        assert_eq!((second.items, second.done), (items, true));
    }

    /// A page of a turn asked for while the copy held it running may be
    /// older than what the stream said since: text added to an item the
    /// copy does not hold is not kept, so the page's copy of that item
    /// would stay short of it for good. The page is answered and not kept,
    /// and the turn, once ended, is asked for again rather than counted
    /// whole over it.
    #[test]
    fn a_page_of_a_turn_asked_for_while_it_ran_is_answered_and_not_kept() {
        let mut daemon = daemon();
        let (_, source) = sourced(&mut daemon);
        let running = wire::Turn {
            id: 3,
            revision: 12,
            first_order: 9,
            started_at_ms: 3,
            ..Default::default()
        };
        // The tail carries the running turn's newest item alone: its
        // earlier work is the origin's.
        for of in [
            session_event::Of::Opening(Opening { generation: 3 }),
            session_event::Of::Turn(wire::TurnEntry {
                turn: Some(running),
                shown: Vec::new(),
            }),
            session_event::Of::Item(of_turn(item("n3", 11, 13), 3)),
            session_event::Of::CaughtUp(CaughtUp { revision: 13 }),
        ] {
            step(&mut daemon, session(source, of));
        }
        let list = ClientRequest::ListItems(wire::ListItemsRequest {
            agent_id: THEIRS.to_vec(),
            turn: 3,
            page_size: 50,
            ..wire::ListItemsRequest::default()
        });
        let asked = step(
            &mut daemon,
            Input::ClientCall {
                call: CallId(60),
                request: list.clone(),
            },
        );
        let page = match calls(&asked).as_slice() {
            [(page, PeerRequest::ListItems(_))] => *page,
            other => panic!("the origin is asked for the turn: {other:?}"),
        };
        // The origin read the page, then its work went on: the stream's
        // word of that overtakes the page.
        step(
            &mut daemon,
            session(
                source,
                session_event::Of::Append(wire::Append {
                    key: "w3".into(),
                    base_revision: 10,
                    revision: 14,
                    text: " and more".into(),
                }),
            ),
        );
        let items = vec![
            of_turn(item("p3", 9, 9), 3),
            of_turn(item("w3", 10, 10), 3),
            of_turn(item("n3", 11, 13), 3),
        ];
        let answered = step(
            &mut daemon,
            Input::PeerAnswer {
                call: page,
                answer: Answer::Reply(Box::new(PeerReply::Fetched(wire::ListItemsResponse {
                    items: items.clone(),
                    done: true,
                }))),
            },
        );
        assert!(
            answered.iter().any(|output| matches!(
                output,
                Output::Answer {
                    call: CallId(60),
                    response: Response::Fetched(page),
                } if page.items == items
            )),
            "the reader is answered: {answered:?}"
        );
        step(
            &mut daemon,
            session(
                source,
                session_event::Of::Turn(wire::TurnEntry {
                    turn: Some(finished(3, 15, (9, 11), "p3", "n3")),
                    shown: vec![of_turn(item("p3", 9, 9), 3), of_turn(item("n3", 11, 13), 3)],
                }),
            ),
        );
        assert_eq!(daemon.store.get(&key(), "w3").unwrap(), None);
        assert_eq!(daemon.store.turn_whole(&key(), 3).unwrap(), Some(false));
        let again = step(
            &mut daemon,
            Input::ClientCall {
                call: CallId(61),
                request: list,
            },
        );
        assert!(
            matches!(calls(&again).as_slice(), [(_, PeerRequest::ListItems(_))]),
            "the ended turn is asked of the origin: {again:?}"
        );
    }

    /// An origin that answers it holds no such turn (its retention let the
    /// turn go) is not an origin out of reach: the reader is told the turn
    /// is gone, which asking again would not change.
    #[test]
    fn list_items_of_a_turn_the_owner_no_longer_keeps_says_the_turn_is_gone() {
        let mut daemon = daemon();
        outline_copy(&mut daemon);
        let asked = step(
            &mut daemon,
            Input::ClientCall {
                call: CallId(60),
                request: ClientRequest::ListItems(wire::ListItemsRequest {
                    agent_id: THEIRS.to_vec(),
                    turn: 1,
                    page_size: 50,
                    ..wire::ListItemsRequest::default()
                }),
            },
        );
        let page = match calls(&asked).as_slice() {
            [(page, PeerRequest::ListItems(_))] => *page,
            other => panic!("the origin is asked for the turn: {other:?}"),
        };
        let answered = step(
            &mut daemon,
            Input::PeerAnswer {
                call: page,
                answer: Answer::Failed(PeerFailure::Refused(wire::Error {
                    code: wire::ErrorCode::NotFound as i32,
                    ..wire::Error::default()
                })),
            },
        );
        assert_eq!(
            answered,
            vec![Output::EndCall {
                call: CallId(60),
                status: Status::Failed(CallError::NoTurn(1)),
            }]
        );
    }

    /// A host's link comes back and the agent's source catches up before
    /// the host's listing does: the copy is current, so a turn opened from
    /// it is asked of the origin. Until the source catches up it is not.
    #[test]
    fn list_items_is_asked_of_the_owner_once_the_copy_caught_up_before_the_listing() {
        let mut daemon = daemon();
        let (inventory, _) = outline_copy(&mut daemon);
        step(
            &mut daemon,
            Input::PeerAnswer {
                call: inventory,
                answer: Answer::Ended,
            },
        );
        let followed = step(
            &mut daemon,
            Input::Timer {
                id: TimerId::Follow(HostId(PEER)),
            },
        );
        let source = calls(&followed)
            .into_iter()
            .find_map(|(call, request)| {
                matches!(request, PeerRequest::FollowSession(_)).then_some(call)
            })
            .expect("the remembered agent's source opens with the listing");
        let read = |daemon: &mut Daemon, call| {
            step(
                daemon,
                Input::ClientCall {
                    call: CallId(call),
                    request: ClientRequest::ListItems(wire::ListItemsRequest {
                        agent_id: THEIRS.to_vec(),
                        turn: 2,
                        page_size: 50,
                        ..wire::ListItemsRequest::default()
                    }),
                },
            )
        };
        step(
            &mut daemon,
            session(
                source,
                session_event::Of::Opening(Opening { generation: 3 }),
            ),
        );
        assert_eq!(
            read(&mut daemon, 60),
            vec![Output::EndCall {
                call: CallId(60),
                status: Status::Failed(CallError::OriginUnreachable),
            }]
        );
        step(
            &mut daemon,
            session(
                source,
                session_event::Of::CaughtUp(CaughtUp { revision: 13 }),
            ),
        );
        assert!(!daemon.sources().ready(HostId(PEER)));
        let out = read(&mut daemon, 61);
        assert!(
            matches!(
                calls(&out).as_slice(),
                [(_, PeerRequest::ListItems(request))] if request.turn == 2
            ),
            "the origin is asked: {out:?}"
        );
    }

    fn marks(orders: &[u64]) -> session_event::Of {
        session_event::Of::Marks(wire::Marks {
            orders: orders.to_vec(),
        })
    }

    fn watch(daemon: &mut Daemon) -> Vec<String> {
        let opened = step(
            daemon,
            Input::ClientCall {
                call: WATCHING,
                request: ClientRequest::SubscribeSession {
                    agent_id: THEIRS.to_vec(),
                    tail: 10,
                },
            },
        );
        shapes(&answered_to_watching(&opened))
    }

    /// The source's call once the copy follows its host again.
    fn followed_again(daemon: &mut Daemon) -> CallId {
        let followed = step(
            daemon,
            Input::Timer {
                id: TimerId::Follow(HostId(PEER)),
            },
        );
        calls(&followed)
            .into_iter()
            .find_map(|(call, request)| {
                matches!(request, PeerRequest::FollowSession(_)).then_some(call)
            })
            .expect("the remembered agent's source opens with the listing")
    }

    /// A copy holds a few rows of a long chat, and still says where every
    /// message of the person's in it is: before the first row of an
    /// opening and of a catch-up that replaced what its readers hold, again
    /// when one that replaced nothing finds them moved, and with the host
    /// away.
    #[test]
    fn a_copys_readers_know_where_the_messages_are_before_any_row() {
        let mut daemon = daemon();
        let (inventory, source) = sourced(&mut daemon);
        assert!(
            !watch(&mut daemon)
                .iter()
                .any(|told| told.starts_with("marks")),
            "a copy not told yet says nothing, not that there are none"
        );
        let catch_up = |daemon: &mut Daemon, source, events: Vec<session_event::Of>, revision| {
            for of in events {
                let held = step(daemon, session(source, of));
                assert_eq!(answered_to_watching(&held), Vec::new());
            }
            let marker = session_event::Of::CaughtUp(CaughtUp { revision });
            let landed = step(daemon, session(source, marker));
            shapes(&answered_to_watching(&landed))
        };
        let opening = || session_event::Of::Opening(Opening { generation: 3 });
        let first = vec![
            opening(),
            marks(&[2, 30, 41]),
            session_event::Of::Item(item("p41", 41, 1)),
            session_event::Of::Item(item("w", 42, 2)),
        ];
        assert_eq!(
            catch_up(&mut daemon, source, first, 2),
            [
                "reset",
                "snapshot",
                "marks [2, 30, 41]",
                "p41",
                "w",
                "caught_up r2"
            ]
        );
        let live = step(
            &mut daemon,
            session(source, session_event::Of::Item(item("p43", 43, 3))),
        );
        assert_eq!(shapes(&answered_to_watching(&live)), ["p43"]);

        let away = |daemon: &mut Daemon, inventory| {
            step(
                daemon,
                Input::PeerAnswer {
                    call: inventory,
                    answer: Answer::Ended,
                },
            );
        };
        away(&mut daemon, inventory);
        assert_eq!(
            watch(&mut daemon)[1..],
            [
                "snapshot",
                "marks [2, 30, 41, 43]",
                "p41",
                "w",
                "p43",
                "Detached(Detached)"
            ]
        );

        // Back, with a row since and the oldest message trimmed there.
        let source = followed_again(&mut daemon);
        let delta = vec![
            opening(),
            marks(&[30, 41, 43]),
            session_event::Of::Item(item("a", 44, 4)),
        ];
        assert_eq!(
            catch_up(&mut daemon, source, delta, 4),
            ["marks [30, 41, 43]", "a", "caught_up r4"]
        );
    }

    /// A copy answers previews of the messages it holds itself, asks the
    /// origin for the others, and with the origin away answers with those
    /// it has: an error only when it has none.
    #[test]
    fn previews_come_from_the_copy_and_the_rest_from_the_origin() {
        let mut daemon = daemon();
        let (inventory, _) = outline_copy(&mut daemon);
        let ask = |daemon: &mut Daemon, call, orders: &[u64]| {
            step(
                daemon,
                Input::ClientCall {
                    call: CallId(call),
                    request: ClientRequest::ListMessages(wire::ListMessagesRequest {
                        agent_id: THEIRS.to_vec(),
                        orders: orders.to_vec(),
                    }),
                },
            )
        };
        let answer = |out: &[Output], to| -> Vec<(u64, String, String)> {
            out.iter()
                .find_map(|output| match output {
                    Output::Answer {
                        call,
                        response: Response::Messages(answer),
                    } if *call == CallId(to) => Some(&answer.messages),
                    _ => None,
                })
                .expect("the client is answered")
                .iter()
                .map(|one| (one.order, one.text.clone(), one.answer.clone()))
                .collect()
        };
        let held = |order: u64, text: &str, answer: &str| (order, text.into(), answer.into());

        let out = ask(&mut daemon, 60, &[5, 2, 9]);
        assert_eq!(
            answer(&out, 60),
            [
                held(2, "row 2", "row 4"),
                held(5, "row 5", "row 8"),
                held(9, "row 9", "")
            ],
            "all held: {out:?}"
        );

        let out = ask(&mut daemon, 61, &[5, 1, 3]);
        let made = match calls(&out).as_slice() {
            [(made, PeerRequest::ListMessages(request))] => {
                assert_eq!(request.orders, [1, 3], "only those it does not hold");
                *made
            }
            other => panic!("the origin is asked: {other:?}"),
        };
        let theirs = wire::MessagePreview {
            order: 3,
            text: "theirs".into(),
            ..Default::default()
        };
        let reply = PeerReply::Messages(ListMessagesResponse {
            messages: vec![theirs],
        });
        let out = step(
            &mut daemon,
            Input::PeerAnswer {
                call: made,
                answer: Answer::Reply(Box::new(reply)),
            },
        );
        assert_eq!(
            answer(&out, 61),
            [held(3, "theirs", ""), held(5, "row 5", "row 8")]
        );

        step(
            &mut daemon,
            Input::PeerAnswer {
                call: inventory,
                answer: Answer::Ended,
            },
        );
        let out = ask(&mut daemon, 62, &[1, 2]);
        assert_eq!(answer(&out, 62), [held(2, "row 2", "row 4")]);
        assert_eq!(
            ask(&mut daemon, 63, &[1]),
            vec![Output::EndCall {
                call: CallId(63),
                status: Status::Failed(CallError::OriginUnreachable),
            }]
        );
    }

    /// With its origin out of reach a copy cannot open a turn it holds as
    /// its outline, and says so rather than answering with the outline.
    #[test]
    fn list_items_of_an_outline_turn_with_the_owner_away_is_host_unreachable() {
        let mut daemon = daemon();
        let (inventory, _) = outline_copy(&mut daemon);
        step(
            &mut daemon,
            Input::PeerAnswer {
                call: inventory,
                answer: Answer::Ended,
            },
        );
        assert!(!daemon.sources().ready(HostId(PEER)));
        let out = step(
            &mut daemon,
            Input::ClientCall {
                call: CallId(60),
                request: ClientRequest::ListItems(wire::ListItemsRequest {
                    agent_id: THEIRS.to_vec(),
                    turn: 2,
                    page_size: 50,
                    ..wire::ListItemsRequest::default()
                }),
            },
        );
        assert_eq!(
            out,
            vec![Output::EndCall {
                call: CallId(60),
                status: Status::Failed(CallError::OriginUnreachable),
            }]
        );
        let running = step(
            &mut daemon,
            Input::ClientCall {
                call: CallId(61),
                request: ClientRequest::ListItems(wire::ListItemsRequest {
                    agent_id: THEIRS.to_vec(),
                    turn: 3,
                    page_size: 50,
                    ..wire::ListItemsRequest::default()
                }),
            },
        );
        assert!(
            running.iter().any(|output| matches!(
                output,
                Output::Answer { call: CallId(61), response: Response::Fetched(page) }
                    if page.items.iter().map(|item| item.key.as_str()).eq(["p3"])
            )),
            "the running turn is held whole and answered: {running:?}"
        );
    }

    #[test]
    fn a_lost_inventory_ends_the_session_and_backs_off_unless_the_route_moves() {
        let mut daemon = daemon();
        let (inventory, source) = sourced(&mut daemon);
        step(
            &mut daemon,
            Input::ClientCall {
                call: WATCHING,
                request: ClientRequest::SubscribeSession {
                    agent_id: THEIRS.to_vec(),
                    tail: 10,
                },
            },
        );
        let lost = step(
            &mut daemon,
            Input::PeerAnswer {
                call: inventory,
                answer: Answer::Ended,
            },
        );
        assert!(lost.contains(&Output::HangUp { call: source }));
        assert_eq!(listed_current(&lost, PEER), Some(false));
        assert!(matches!(
            answered_to_watching(&lost).as_slice(),
            [session_event::Of::Detached(_)]
        ));
        assert!(
            lost.contains(&Output::ArmTimer {
                id: TimerId::Follow(HostId(PEER)),
                at_ms: 1_000,
            }),
            "followed again after the first backoff: {lost:?}"
        );
        assert!(!daemon.sources().ready(HostId(PEER)));
        assert_eq!(daemon.sources().open().count(), 0);

        // An answer of the session that ended is not absorbed.
        step(
            &mut daemon,
            session(source, session_event::Of::Item(item("late", 9, 9))),
        );
        assert!(daemon.store.get(&key(), "late").unwrap().is_none());

        // The host comes back on a new link: followed at once.
        step(
            &mut daemon,
            Input::LinkDown {
                link: LinkId(1),
                reason: wire::LinkCloseReason::Unspecified,
            },
        );
        let back = step(
            &mut daemon,
            Input::LinkUp {
                link: LinkId(2),
                peer: HostId(PEER),
                kind: CarrierKind::Direct,
                lan: false,
                resumed: None,
            },
        );
        assert!(
            back.contains(&Output::ArmTimer {
                id: TimerId::Follow(HostId(PEER)),
                at_ms: 0,
            }),
            "{back:?}"
        );
    }

    /// Two Fetches asked from one floor: the first page lowers the block,
    /// so the store refuses the second, which is only answered.
    #[test]
    fn a_second_page_from_the_same_floor_is_refused_and_asks_for_no_dump() {
        let mut daemon = daemon();
        let (_, source) = sourced(&mut daemon);
        for of in [
            session_event::Of::Opening(Opening { generation: 3 }),
            session_event::Of::Item(item("e", 5, 4)),
            session_event::Of::CaughtUp(CaughtUp { revision: 4 }),
        ] {
            step(&mut daemon, session(source, of));
        }
        let mut ask = |call| {
            let asked = step(
                &mut daemon,
                Input::ClientCall {
                    call,
                    request: ClientRequest::ListEntries(wire::ListEntriesRequest {
                        agent_id: THEIRS.to_vec(),
                        before_order: None,
                        page_size: 10,
                    }),
                },
            );
            match calls(&asked).as_slice() {
                [(page, PeerRequest::ListEntries(request))] => {
                    assert_eq!(request.before_order, Some(5));
                    *page
                }
                other => panic!("the origin is asked below the block: {other:?}"),
            }
        };
        let (first, second) = (ask(CallId(60)), ask(CallId(61)));
        let mut answer = |page, items: Vec<Item>| {
            let entries = items
                .into_iter()
                .map(|item| wire::Entry {
                    of: Some(wire::entry::Of::Item(item)),
                })
                .collect();
            step(
                &mut daemon,
                Input::PeerAnswer {
                    call: page,
                    answer: Answer::Reply(Box::new(PeerReply::Entries(
                        wire::ListEntriesResponse {
                            entries,
                            exhausted: false,
                        },
                    ))),
                },
            )
        };
        let joined = answer(first, vec![item("c", 3, 2)]);
        assert!(
            joined.contains(&Output::Shell(ShellWork::Wrote)),
            "{joined:?}"
        );
        let refused = answer(second, vec![item("d", 4, 3)]);
        assert!(
            !refused
                .iter()
                .any(|output| matches!(output, Output::Dump { .. } | Output::Shell(_))),
            "a refused page writes nothing and breaks nothing: {refused:?}"
        );
        assert!(
            refused.contains(&Output::EndCall {
                call: CallId(61),
                status: Status::Ok,
            }),
            "the client is still answered: {refused:?}"
        );
        assert!(daemon.store.get(&key(), "d").unwrap().is_none());
        assert_eq!(
            daemon
                .store
                .agent(&key())
                .unwrap()
                .unwrap()
                .complete_from_order,
            Some(3)
        );
    }

    #[test]
    fn a_first_flight_carries_the_calls_following_the_host_makes() {
        let mut daemon = daemon();
        daemon
            .store
            .put_agent(&from_wire(&listed(wire::Lifecycle::Live)))
            .unwrap();
        {
            daemon.trust_for_test(crate::trust::TrustStore::of_hosts(vec![HostId(PEER)]));
            step(&mut daemon, Input::Started)
        };
        let flight = daemon.first_flight();
        step(
            &mut daemon,
            Input::LinkUp {
                link: LinkId(1),
                peer: HostId(PEER),
                kind: CarrierKind::Direct,
                lan: false,
                resumed: None,
            },
        );
        let due = step(
            &mut daemon,
            Input::Timer {
                id: TimerId::Follow(HostId(PEER)),
            },
        );
        let mut followed: Vec<PeerRequest> = calls(&due)
            .into_iter()
            .map(|(_, request)| request)
            .collect();
        let mut flown = match flight.as_slice() {
            [(HostId(PEER), requests)] => requests.clone(),
            other => panic!("one flight, to the trusted host: {other:?}"),
        };
        let order = |request: &PeerRequest| format!("{request:?}");
        followed.sort_by_key(order);
        flown.sort_by_key(order);
        assert_eq!(flown, followed);
        assert_eq!(
            flown.len(),
            2,
            "the inventory and the remembered agent: {flown:?}"
        );
        // Early data may reach the host more than once, so only the two
        // follows, which read and change nothing, ever go in a flight.
        assert!(
            flown.iter().all(|request| matches!(
                request,
                PeerRequest::FollowAgents | PeerRequest::FollowSession(_)
            )),
            "{flown:?}"
        );
        assert_eq!(
            daemon.first_flight(),
            vec![(HostId(PEER), vec![PeerRequest::FollowAgents])],
            "an agent a source feeds is not asked for again"
        );
    }

    /// A launch holding all of an exited agent's conversation asks its host
    /// nothing about it, and serves it as current once the listing says it
    /// ends where the copy does. One short of its end, or taken under
    /// another generation, is asked for then.
    #[test]
    fn an_exited_agent_held_whole_is_not_asked_after() {
        let exited = Agent {
            ended_at_revision: 9,
            ..listed(wire::Lifecycle::Exited)
        };
        for (held_to, generation, asked) in [(9, 3, false), (8, 3, true), (9, 2, true)] {
            let mut daemon = daemon();
            daemon.store.put_agent(&from_wire(&exited)).unwrap();
            for absorbed in [
                Absorb::Reset {
                    tail: Vec::new(),
                    turns: Vec::new(),
                    snapshot: wire::Snapshot::default(),
                    generation,
                    marks: None,
                },
                Absorb::CaughtUp(held_to),
            ] {
                daemon.store.absorb(&key(), absorbed).unwrap();
            }
            // Which rows are current is not kept across processes.
            daemon.store.set_marker(&key(), None);
            let inventory = following(&mut daemon);
            let host = HostEntry {
                generation: 3,
                ..HostEntry::default()
            };
            let mut out = Vec::new();
            for of in [
                inventory_event::Of::Host(host),
                inventory_event::Of::Agent(exited.clone()),
                inventory_event::Of::CaughtUp(CaughtUp::default()),
            ] {
                out.extend(step(&mut daemon, inventory_event(inventory, of)));
            }
            let what = format!("held to {held_to} under generation {generation}");
            assert_eq!(!calls(&out).is_empty(), asked, "{what}");
            assert_eq!(
                daemon.store.markers().get(&key()) == Some(&Marker::CaughtUp),
                !asked,
                "{what}"
            );
        }
    }

    #[test]
    fn a_page_that_joined_off_the_boundary_is_named() {
        let joined = |lowest, highest, boundary| crate::PageJoined {
            agent: key(),
            before_order: 5,
            lowest,
            highest,
            boundary,
        };
        let judge = |page| {
            let mut daemon = Daemon::new(
                Sqlite::open_in_memory(OWN).expect("a store opens"),
                StartOptions {
                    budget: crate::StepBudget::UNLIMITED,
                    ..StartOptions::default()
                },
            );
            daemon.touched.paged.push(page);
            daemon.check_step_invariants().err().map(|v| v.invariant)
        };
        assert_eq!(judge(joined(Some(3), Some(4), Some(3))), None);
        assert_eq!(judge(joined(None, None, Some(5))), None, "an empty page");
        for (page, why) in [
            (
                joined(Some(3), Some(4), Some(4)),
                "the block does not begin at the page",
            ),
            (
                joined(Some(3), Some(5), Some(3)),
                "an item at the order it was below",
            ),
            (joined(None, None, Some(7)), "an empty page moved the block"),
        ] {
            assert_eq!(judge(page), Some(crate::PAGE_OFF_THE_BOUNDARY), "{why}");
        }
    }

    /// A close the link missed is followed when the host's listing
    /// catches up; one this host already held is not followed again, so a
    /// child the person filed open under a closed parent stays open
    /// through a reconnect.
    #[test]
    fn a_catch_up_follows_only_a_close_this_host_had_not_seen() {
        const CHILD: [u8; 16] = *b"child-0000000000";
        let mut daemon = daemon();
        let mut parent = listed(wire::Lifecycle::Exited);
        parent.filing = wire::Filing::Closed as i32;
        let mut child = AgentRow::new(AgentKey::new(OWN, CHILD), wire::Kind::Codex as i32, "/src");
        child.parent = Some(key());
        child.lifecycle = wire::Lifecycle::Exited as i32;
        daemon.store.put_agent(&child).unwrap();
        let filing = |daemon: &Daemon| {
            daemon
                .store
                .agent(&AgentKey::new(OWN, CHILD))
                .unwrap()
                .unwrap()
                .filing
        };

        // Held closed already, as the live stream said: nothing to follow.
        daemon.store.put_agent(&from_wire(&parent)).unwrap();
        let mut out = Vec::new();
        daemon
            .inventory_caught_up(
                HostId(PEER),
                1,
                None,
                vec![parent.clone()],
                &BTreeSet::new(),
                &mut out,
            )
            .unwrap();
        daemon.step(Input::Swept, &mut out);
        assert_eq!(filing(&daemon), wire::Filing::Open as i32, "{out:?}");

        // Closed while the link was down: the child is closed with it.
        let mut held = from_wire(&parent);
        held.filing = wire::Filing::Open as i32;
        daemon.store.put_agent(&held).unwrap();
        let mut out = Vec::new();
        daemon
            .inventory_caught_up(
                HostId(PEER),
                2,
                None,
                vec![parent],
                &BTreeSet::new(),
                &mut out,
            )
            .unwrap();
        daemon.step(Input::Swept, &mut out);
        assert_eq!(filing(&daemon), wire::Filing::Closed as i32, "{out:?}");
    }

    /// A kind this daemon has no name for is a number it carries: the
    /// replica row keeps it from the origin's inventory row to the one this
    /// daemon lists, and the items and snapshot a reset lands keep theirs.
    #[test]
    fn unknown_kind_survives_replication() {
        const UNKNOWN: i32 = 99;
        let mut store = Sqlite::open_in_memory(*b"here-0000000000x").unwrap();
        let origin = Agent {
            host_id: b"there".to_vec(),
            agent_id: b"agent".to_vec(),
            kind: UNKNOWN,
            folder: "/elsewhere".to_owned(),
            ..Agent::default()
        };
        let row = from_wire(&origin);
        assert_eq!(row.kind, UNKNOWN);
        store.put_agent(&row).unwrap();
        let key = row.agent.clone();
        let item = Item {
            key: "said".to_owned(),
            kind: UNKNOWN,
            text: "from a newer daemon".to_owned(),
            order: 1,
            revision: 1,
            ..Item::default()
        };
        let tail = vec![item];
        let (snapshot, _) = fold_records(Vec::new(), &row);
        assert_eq!(
            snapshot.kind, UNKNOWN,
            "the default snapshot takes the row's kind"
        );
        store
            .absorb(
                &key,
                Absorb::Reset {
                    tail,
                    turns: Vec::new(),
                    snapshot,
                    generation: 1,
                    marks: None,
                },
            )
            .unwrap();

        let listed = crate::serve::to_wire(&store.agent(&key).unwrap().unwrap());
        assert_eq!(
            listed.kind, UNKNOWN,
            "listed with its kind, not unspecified"
        );
        assert_eq!(store.get(&key, "said").unwrap().unwrap().kind, UNKNOWN);
    }

    /// An exit cause this daemon has no name for is a number it carries,
    /// with the origin's own words beside it: stored, read back after the
    /// store is opened again, and listed with the value the origin gave.
    #[test]
    fn unknown_exit_cause_survives_replication() {
        const UNKNOWN: i32 = 99;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.db");
        let origin = Agent {
            host_id: b"there".to_vec(),
            agent_id: b"agent".to_vec(),
            kind: wire::Kind::Codex as i32,
            folder: "/elsewhere".to_owned(),
            lifecycle: wire::Lifecycle::Exited as i32,
            exit: Some(wire::IncarnationEnd {
                cause: UNKNOWN,
                detail: Some("a newer daemon's words".to_owned()),
                ..Default::default()
            }),
            ..Agent::default()
        };
        let row = from_wire(&origin);
        let key = row.agent.clone();
        {
            let mut store = Sqlite::open(&path, b"here".to_vec()).unwrap();
            store.put_agent(&row).unwrap();
            // The origin lists it again: the held row takes the same values.
            store.put_agent(&from_wire(&origin)).unwrap();
        }
        let store = Sqlite::open(&path, b"here".to_vec()).unwrap();
        let listed = crate::serve::to_wire(&store.agent(&key).unwrap().unwrap());
        assert_eq!(
            listed
                .exit
                .as_ref()
                .map(|exit| (exit.cause, exit.detail.as_deref())),
            Some((UNKNOWN, Some("a newer daemon's words"))),
            "listed with its cause, not unspecified"
        );
    }

    /// A replica row keeps what marks a provider subagent, so every host
    /// that follows the agent draws it as one.
    #[test]
    fn an_inventory_row_carries_a_provider_subagents_mark_both_ways() {
        let mut row = AgentRow::new(
            AgentKey::new(b"origin".to_vec(), b"subagent".to_vec()),
            wire::Kind::Codex,
            "/",
        );
        row.native = Some(wire::NativeChild {
            provider_child_id: "019a-thread".into(),
        });
        let listed = crate::serve::to_wire(&row);
        assert_eq!(listed.native, row.native);
        assert_eq!(from_wire(&listed).native, row.native);
        row.native = None;
        assert_eq!(from_wire(&crate::serve::to_wire(&row)).native, None);
    }
}
