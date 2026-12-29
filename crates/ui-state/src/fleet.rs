//! The fleet: hosts and agent rows from the inventory stream, and the
//! families their parent edges form.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use wire::{Agent, ChangeTotals, HostEntry, InventoryEvent, inventory_event, trusted};

pub use crate::model::{AgentKey, Attention, ExitCause, HostId};
use crate::session::Connection;

/// What a delete removes with the agent when its workspace goes too, as the
/// agent's host answered: a client says so before confirming, and sends the
/// delete with consent to discard the uncommitted changes it named.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct WorkspaceGoes {
    /// Its uncommitted changes, when it has any.
    #[uniffi(default = None)]
    pub uncommitted: Option<ChangeTotals>,
    /// The workspace's branch; none on a detached head.
    #[uniffi(default = None)]
    pub branch: Option<String>,
    /// The commits on the branch that no other branch, tag or remote holds:
    /// the branch keeps them, and with none it goes with the workspace.
    /// None when the host could not count them.
    #[uniffi(default = None)]
    pub branch_commits: Option<u32>,
    /// The ignored files its host copied into it that the checkout they came
    /// from has otherwise. No other change says that they go.
    #[uniffi(default = [])]
    pub changed_copies: Vec<String>,
}

/// What a delete's confirmation says about the agent's workspace, and so
/// what confirming it agrees to. Only the agent's host knows whether its
/// workspace goes, which other agents work there, and what it holds now,
/// so the confirmation asks it and says it is checking until it answers.
/// A confirmation whose answer is that the workspace stays holds no
/// warning at all.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum DeleteWarning {
    /// Asking the agent's host what the delete takes with it.
    Checking,
    /// The host answered: the workspace goes, with this.
    Goes(WorkspaceGoes),
    /// The host could not be asked: a worktree that goes with the agent
    /// still stays on disk while it has uncommitted changes, since the
    /// delete carries no consent to lose them.
    Unknown,
}

impl DeleteWarning {
    /// Whether confirming agrees to lose uncommitted changes: only when the
    /// warning names them.
    pub fn discards(&self) -> bool {
        matches!(self, DeleteWarning::Goes(goes) if goes.uncommitted.is_some())
    }

    /// The warning once the host answered what deleting the agent takes
    /// with it, or failed to: none when the workspace stays, or when the
    /// host runs no workspaces and so removes none.
    pub fn previewed<E>(
        preview: Result<Option<&wire::PreviewDeleteResponse>, E>,
    ) -> Option<DeleteWarning> {
        let Ok(preview) = preview else {
            return Some(DeleteWarning::Unknown);
        };
        let preview = preview?;
        preview.removes_workspace.then(|| {
            DeleteWarning::Goes(WorkspaceGoes {
                uncommitted: preview.uncommitted.filter(|totals| totals.files > 0),
                branch: preview.branch.clone(),
                branch_commits: preview.branch.as_ref().and(preview.own_commits),
                changed_copies: preview.changed_copies.clone(),
            })
        })
    }
}

/// The key naming an agent's row.
/// What a person reads the agent as: its title when it has one, else its
/// name. Addressing an agent, or renaming it, still takes the name.
pub fn shown_name(agent: &Agent) -> &str {
    agent.title().unwrap_or(&agent.name)
}

pub fn agent_key(agent: &Agent) -> AgentKey {
    AgentKey {
        host: agent.host_id.clone(),
        agent: agent.agent_id.clone(),
    }
}

/// The key of an agent's parent, if it has one.
pub fn parent_key(agent: &Agent) -> Option<AgentKey> {
    agent.parent.as_ref().map(|parent| AgentKey {
        host: parent.host_id.clone(),
        agent: parent.agent_id.clone(),
    })
}

/// The oldest of what the agent asked its person to allow that takes a key.
/// It does not wait for it, and may have ended meanwhile.
pub fn key_wanted(agent: &Agent) -> Option<&wire::ApprovalRequest> {
    let asked = agent.approvals.as_ref()?.waiting.first();
    asked.filter(|_| agent.filing() != wire::Filing::Closed)
}

/// How loudly the row asks for the person.
pub fn attention(agent: &Agent) -> Attention {
    if key_wanted(agent).is_some() {
        return Attention::NeedsYou;
    }
    if agent.lifecycle() == wire::Lifecycle::Exited {
        return Attention::Exited;
    }
    match agent.phase() {
        wire::Phase::Starting => Attention::Starting,
        // A phase from a newer build reads as the quietest one.
        wire::Phase::Idle | wire::Phase::Unspecified => Attention::Idle,
        wire::Phase::Working => Attention::Working,
        wire::Phase::NeedsYou => Attention::NeedsYou,
    }
}

/// How an agent ended, from the cause its host recorded: finished for a
/// one-shot agent that ended after its turn; ended for a stop, and for a
/// cause unknown or not given, since unknown is not failure; anything else
/// failed, in words that stand alone ("Claude exited: exit code 1"), since
/// nobody asked for it to end and "stopped" would say they had.
pub fn exit_cause(host: Option<&HostEntry>, agent: &Agent) -> ExitCause {
    let cause = agent.exit_cause() as i32;
    if wire::ExitCause::failed(cause) {
        ExitCause::Failed(exit_words(
            &provider_name(host, agent),
            &agent.exit.clone().unwrap_or_default(),
        ))
    } else if cause == wire::ExitCause::Finished as i32 {
        ExitCause::Finished
    } else {
        ExitCause::Ended
    }
}

/// A cause as a phrase that stands alone, then its own words when it has
/// any: a provider that exited is named as a finished turn names it
/// ("Claude exited: exit code 1"), its exit status worded here from the
/// end's typed fields. A cause this build does not know shows only its own
/// words: unknown is not failure.
pub fn exit_words(provider: &str, end: &wire::IncarnationEnd) -> String {
    use wire::ExitCause;
    let exited;
    let words = match ExitCause::try_from(end.cause) {
        Ok(ExitCause::Unspecified) | Err(_) => "",
        Ok(ExitCause::Finished) => "finished",
        Ok(ExitCause::Stopped) => "stopped",
        Ok(ExitCause::Killed) => "killed",
        Ok(ExitCause::Quit) => "quit",
        Ok(ExitCause::ProviderExited) => {
            exited = format!("{provider} exited");
            &exited
        }
        // Both read as the person sees them: the agent ended while no
        // daemon was there, whether it drained or was found dead.
        Ok(ExitCause::DaemonLost | ExitCause::EndedWhileAway) => "ended while amux was stopped",
        Ok(ExitCause::Orphaned) => "ended while waiting for you",
        Ok(ExitCause::CouldNotStart) => "could not start",
        Ok(ExitCause::DirectoryFailed) => "its directory failed",
        Ok(ExitCause::EndedUnexpectedly) => "ended unexpectedly",
        Ok(ExitCause::Suspended) => "suspended",
    };
    match end.words() {
        Some(detail) if words.is_empty() => detail,
        Some(detail) => format!("{words}: {detail}"),
        None => words.to_owned(),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum FleetMsg {
    Event(Box<InventoryEvent>),
    Connection(Connection),
    /// This client's close of the agent never left: its host could not be
    /// reached. It is held, and goes when the host is back. `listing` is
    /// [`FleetState::listings`] as the close's call left: a listing finished
    /// since then is word that the host is back.
    HoldClose {
        agent: AgentKey,
        listing: u64,
    },
    /// The person cancelled a held close, or it went.
    DropClose(AgentKey),
    /// The chat the person has in front of them: on screen, in the window
    /// or app they are using. None while they look at anything else.
    Front(Option<AgentKey>),
    /// This client is starting the agent: its row as it was asked for,
    /// listed until the inventory lists it.
    StandIn(Box<Agent>),
    /// The agent's host made it: its stand-in is no longer kept through a
    /// relisting that does not name it, which says it is gone already.
    StandInMade(AgentKey),
    /// The agent's host did not make it: its stand-in goes.
    DropStandIn(AgentKey),
    /// Every setup agents in sandboxes propose that nobody has answered.
    SetUps(BTreeMap<AgentKey, SetUpProposed>),
    /// Why the agents in a sandbox cannot start, by sandbox.
    Stopped(BTreeMap<Vec<u8>, Stopped>),
    /// The person's own computer a sandbox runs on, by sandbox.
    RunOn(BTreeMap<Vec<u8>, Vec<u8>>),
}

/// Why the agents in a sandbox cannot start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stopped {
    pub by: StoppedBy,
    /// In a few words. Where there is a time, it goes after them.
    pub words: String,
    pub starts_from_ms: Option<i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoppedBy {
    /// Something that passes by itself.
    Waiting,
    /// Something only the person can put right.
    ThePerson,
    /// The sandbox is no more.
    Gone,
}

/// How an agent in a sandbox proposes its repository is set up, while its
/// person has not answered. The agent works on meanwhile, so its row says
/// nothing of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetUpProposed {
    /// As its person calls it: `shop`.
    pub repository: String,
    /// It changes the setup there is.
    pub changes: bool,
}

/// Parent edges, derived from the agent rows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Families {
    children: BTreeMap<AgentKey, BTreeSet<AgentKey>>,
}

/// What `agent` can do, as far as its host says: what the host says an
/// agent of its provider started there now can do, else nothing
/// beyond what every agent can. A running agent's own snapshot says it
/// better ([`crate::SessionState::capabilities`]); this is for a row with no
/// chat open.
pub fn offered_capabilities(host: Option<&HostEntry>, agent: &Agent) -> wire::AgentCapabilities {
    host.and_then(|host| host.provider(&agent.provider))
        .and_then(|offered| offered.capabilities)
        .unwrap_or_default()
}

/// What people call `agent`'s provider: the name its host's descriptor
/// gives it ("Claude", "OpenCode", the name a person gave their own agent),
/// else its id, the only name a host that does not list it leaves.
pub fn provider_name(host: Option<&HostEntry>, agent: &Agent) -> String {
    let id = agent.provider.as_str();
    host.and_then(|host| host.provider(id))
        .map_or_else(|| wire::agents::name_or_id(id), wire::ProviderOnHost::name)
        .to_owned()
}

impl Families {
    pub fn children(&self, parent: &AgentKey) -> impl DoubleEndedIterator<Item = &AgentKey> {
        self.children.get(parent).into_iter().flatten()
    }
}

/// The fleet. No I/O; rebuilt from the inventory stream on every open.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FleetState {
    hosts: BTreeMap<HostId, HostEntry>,
    agents: BTreeMap<AgentKey, Agent>,
    families: Families,
    caught_up: bool,
    connection: Connection,
    /// Rows re-listed since the stream reopened; the rest are dropped at the
    /// next CaughtUp.
    relisted: Option<(BTreeSet<HostId>, BTreeSet<AgentKey>)>,
    /// Closes this client holds because the agent's host could not be
    /// reached: each goes again once the host is next listed online.
    held_closes: BTreeSet<AgentKey>,
    /// Listings finished: every CaughtUp, the first included.
    listings: u64,
    /// The links to each host this client has read come up: see
    /// [`FleetState::links`]. Kept for a host no longer listed, so a count
    /// never goes back.
    links: BTreeMap<HostId, u64>,
    /// Held closes whose host is back, for the driver to send again.
    released_closes: Vec<AgentKey>,
    /// Rows of agents this client is starting, drawn from what it asked
    /// for until the inventory lists them: the new agent's row is in the
    /// list from the press, and its listing changes the row's values, not
    /// what is listed. Each says whether its host made the agent: until
    /// then a relisting that does not name it keeps it.
    stand_ins: BTreeMap<AgentKey, bool>,
    /// The chat the person has in front of them.
    front: Option<AgentKey>,
    /// The newest finished turn the person has seen here of each agent
    /// whose host still lists it unseen: the row reads seen at once, and
    /// stays so while the host is out of reach.
    seen: BTreeMap<AgentKey, u64>,
    /// Of those, the ones for the driver to tell the agent's host.
    untold_seen: BTreeSet<AgentKey>,
    set_ups: BTreeMap<AgentKey, SetUpProposed>,
    stopped: BTreeMap<Vec<u8>, Stopped>,
    run_on: BTreeMap<Vec<u8>, Vec<u8>>,
}

impl FleetState {
    pub fn new() -> FleetState {
        FleetState::default()
    }

    pub fn caught_up(&self) -> bool {
        self.caught_up
    }

    /// Why the agents of this host cannot start, if they are in a sandbox
    /// and it is wanted.
    pub fn stopped(&self, host: &[u8]) -> Option<&Stopped> {
        self.stopped.get(host)
    }

    /// The setup the agent proposes, while its person has not answered.
    pub fn set_up_proposed(&self, agent: &AgentKey) -> Option<&SetUpProposed> {
        self.set_ups.get(agent)
    }

    pub fn connection(&self) -> Connection {
        self.connection
    }

    pub fn hosts(&self) -> impl Iterator<Item = &HostEntry> {
        self.hosts.values()
    }

    /// The device the profile is on.
    pub fn here(&self) -> Option<&HostEntry> {
        let is_here = |host: &&HostEntry| matches!(host.reach(), Some(trusted::Reach::Here(_)));
        self.hosts.values().find(is_here)
    }

    pub fn host(&self, host: &[u8]) -> Option<&HostEntry> {
        self.hosts.get(host)
    }

    /// What `host` is called, told apart from any other of its name: see
    /// [`wire::told_apart`]. A paired device is told apart from the other
    /// paired ones only, so a stranger's on the same network does not
    /// change what the person's own is called. A sandbox is called what its
    /// provider is, as every other there: its agents' titles tell them apart.
    pub fn device_name(&self, host: &HostEntry) -> String {
        if host.is_sandbox() {
            let on = self.run_on.get(host.host_id());
            let here = self.here().filter(|here| {
                let on = on.map(Vec::as_slice);
                on == Some(here.host_id())
            });
            let this = here.and_then(|here| here.platform().this());
            return this.map_or(host.name(), |this| this.name).to_owned();
        }
        let others = self.hosts().filter(|other| {
            other.host_id() != host.host_id()
                && !other.is_sandbox()
                && (host.trusted().is_none() || other.trusted().is_some())
        });
        wire::told_apart(
            host.name(),
            host.platform(),
            host.host_id(),
            others.map(|other| (other.name(), other.platform())),
        )
    }

    pub fn agents(&self) -> impl Iterator<Item = &Agent> {
        self.agents.values()
    }

    pub fn agent(&self, agent: &AgentKey) -> Option<&Agent> {
        self.agents.get(agent)
    }

    /// An agent's row as the inventory listed it: none for a stand-in.
    pub fn listed(&self, agent: &AgentKey) -> Option<&Agent> {
        self.agents
            .get(agent)
            .filter(|_| !self.stand_ins.contains_key(agent))
    }

    /// An agent by id alone, on whichever host holds it.
    pub fn find(&self, agent_id: &[u8]) -> Option<&Agent> {
        self.agents
            .values()
            .find(|agent| agent.agent_id == agent_id)
    }

    pub fn families(&self) -> &Families {
        &self.families
    }

    /// Whether this client holds a close of the agent until its host is back.
    pub fn close_held(&self, agent: &AgentKey) -> bool {
        self.held_closes.contains(agent)
    }

    /// How many listings of the inventory have finished, the first
    /// included; a close's call notes it as it leaves.
    pub fn listings(&self) -> u64 {
        self.listings
    }

    /// How many links to `host` this client has read come up: one more
    /// each time it reads the host online when it last read it otherwise,
    /// or not at all. Two listings that both read a host online read the
    /// same link when this is the same in both, however many listings in
    /// between were never looked at.
    pub fn links(&self, host: &[u8]) -> u64 {
        self.links.get(host).copied().unwrap_or(0)
    }

    fn host_online(&self, host: &[u8]) -> bool {
        self.hosts
            .get(host)
            .is_some_and(|host| host.online().is_some())
    }

    /// The held closes whose host is back since this was last asked: each is
    /// no longer held, and the driver sends it again.
    pub fn take_released_closes(&mut self) -> Vec<AgentKey> {
        std::mem::take(&mut self.released_closes)
    }

    /// Whether the agent finished a turn the person has not seen, here or
    /// anywhere else.
    pub fn unseen(&self, agent: &Agent) -> bool {
        let seen = self.seen.get(&agent_key(agent)).copied().unwrap_or(0);
        agent.unseen_turn > seen
    }

    /// The turns seen here since this was last asked, and those whose host
    /// is back without having heard: for the driver to tell each agent's
    /// host. One told twice changes nothing.
    pub fn take_untold_seen(&mut self) -> Vec<(AgentKey, u64)> {
        std::mem::take(&mut self.untold_seen)
            .into_iter()
            .filter_map(|agent| {
                let turn = *self.seen.get(&agent)?;
                Some((agent, turn))
            })
            .collect()
    }

    /// Takes what the agent in front of the person finished as seen.
    fn see(&mut self, changed: &mut BTreeSet<AgentKey>) {
        let Some(at) = self.front.clone() else {
            return;
        };
        let Some(agent) = self.agents.get(&at).filter(|agent| self.unseen(agent)) else {
            return;
        };
        self.seen.insert(at.clone(), agent.unseen_turn);
        self.untold_seen.insert(at.clone());
        changed.insert(at);
    }

    /// The agent's parent, when the fleet holds it.
    pub fn parent(&self, agent: &AgentKey) -> Option<&Agent> {
        let parent = parent_key(self.agents.get(agent)?)?;
        self.agents.get(&parent)
    }

    /// The top of the agent's family: the furthest ancestor the fleet holds.
    pub fn root(&self, agent: &AgentKey) -> AgentKey {
        let mut at = agent.clone();
        let mut seen = BTreeSet::new();
        while let Some(parent) = self.agents.get(&at).and_then(parent_key) {
            if !self.agents.contains_key(&parent) || !seen.insert(at.clone()) {
                break;
            }
            at = parent;
        }
        at
    }

    /// Agents that head a family: no parent, or a parent the fleet does not
    /// hold.
    pub fn roots(&self) -> impl Iterator<Item = &Agent> {
        self.agents.values().filter(|agent| {
            parent_key(agent).is_none_or(|parent| !self.agents.contains_key(&parent))
        })
    }

    /// The agent and every descendant, depth first.
    pub fn family(&self, agent: &AgentKey) -> Vec<&Agent> {
        let mut out = Vec::new();
        let mut stack = vec![agent.clone()];
        let mut seen = BTreeSet::new();
        while let Some(at) = stack.pop() {
            if !seen.insert(at.clone()) {
                continue;
            }
            if let Some(agent) = self.agents.get(&at) {
                out.push(agent);
            }
            stack.extend(self.families.children(&at).rev().cloned());
        }
        out
    }

    /// The agent's children as a fleet lists them. A closed child is done
    /// with: its parent stopped it, or the person closed it. It is kept
    /// only so its parent can start it again, until retention reclaims it,
    /// so no client lists it under its family or counts it there.
    pub fn listed_children(&self, parent: &AgentKey) -> impl DoubleEndedIterator<Item = &AgentKey> {
        self.families.children(parent).filter(|child| {
            self.agents
                .get(*child)
                .is_none_or(|child| child.filing() != wire::Filing::Closed)
        })
    }

    /// The agent and every descendant a fleet lists, depth first: its
    /// family without the closed children, and what is under them.
    pub fn listed_family(&self, agent: &AgentKey) -> Vec<&Agent> {
        let mut out = Vec::new();
        let mut stack = vec![agent.clone()];
        let mut seen = BTreeSet::new();
        while let Some(at) = stack.pop() {
            if !seen.insert(at.clone()) {
                continue;
            }
            if let Some(agent) = self.agents.get(&at) {
                out.push(agent);
            }
            stack.extend(self.listed_children(&at).rev().cloned());
        }
        out
    }

    /// How loudly the agent's family asks for the person: its loudest
    /// member, the agent included.
    pub fn family_attention(&self, agent: &AgentKey) -> Option<Attention> {
        self.family(agent).into_iter().map(attention).max()
    }

    /// Applies one message and returns the agents whose card or family
    /// attention may differ.
    pub fn update(&mut self, msg: FleetMsg) -> Vec<AgentKey> {
        let mut changed = BTreeSet::new();
        match msg {
            // The call failed for want of the host, so the host counts as
            // away from then on whatever its row reads: this client's own
            // daemon restarting fails the call while the host still reads
            // online, and the reopened stream may only ever say online.
            // A listing finished since the call left already said it is
            // back, and the close goes at once.
            FleetMsg::HoldClose { agent, listing } => {
                if listing != self.listings && self.caught_up && self.host_online(&agent.host) {
                    self.released_closes.push(agent.clone());
                } else {
                    self.held_closes.insert(agent.clone());
                }
                changed.insert(agent);
            }
            FleetMsg::SetUps(set_ups) => {
                changed.extend(self.set_ups.keys().chain(set_ups.keys()).cloned());
                self.set_ups = set_ups;
            }
            FleetMsg::Stopped(stopped) => {
                let differs = |host: &[u8]| self.stopped.get(host) != stopped.get(host);
                let agents = self.agents.keys();
                changed.extend(agents.filter(|at| differs(at.host.as_ref())).cloned());
                self.stopped = stopped;
            }
            FleetMsg::RunOn(run_on) => {
                let differs = |host: &[u8]| self.run_on.get(host) != run_on.get(host);
                let agents = self.agents.keys();
                changed.extend(agents.filter(|at| differs(at.host.as_ref())).cloned());
                self.run_on = run_on;
            }
            FleetMsg::DropClose(agent) => {
                if self.held_closes.remove(&agent) {
                    changed.insert(agent);
                }
            }
            FleetMsg::Front(front) => self.front = front,
            FleetMsg::StandIn(agent) => {
                let at = agent_key(&agent);
                if !self.agents.contains_key(&at) {
                    self.put(at.clone(), Some(*agent), &mut changed);
                    self.stand_ins.insert(at, false);
                }
            }
            FleetMsg::StandInMade(agent) => {
                if let Some(made) = self.stand_ins.get_mut(&agent) {
                    *made = true;
                }
            }
            FleetMsg::DropStandIn(agent) => {
                if self.stand_ins.remove(&agent).is_some() {
                    self.put(agent, None, &mut changed);
                }
            }
            FleetMsg::Connection(connection) => {
                self.connection = connection;
                if connection == Connection::Reconnecting {
                    self.caught_up = false;
                    self.relisted = Some(Default::default());
                }
            }
            FleetMsg::Event(event) => {
                let Some(event) = event.of else {
                    return Vec::new();
                };
                match event {
                    inventory_event::Of::Host(host) => {
                        if let Some((hosts, _)) = &mut self.relisted {
                            hosts.insert(host.host_id().to_vec());
                        }
                        for agent in self
                            .agents
                            .keys()
                            .filter(|agent| agent.host == host.host_id())
                        {
                            changed.insert(agent.clone());
                        }
                        let online = host.online().is_some();
                        let host_id = host.host_id().to_vec();
                        if online && !self.host_online(&host_id) {
                            *self.links.entry(host_id.clone()).or_default() += 1;
                        }
                        self.hosts.insert(host.host_id().to_vec(), host);
                        if online {
                            self.release_held(|agent| agent.host == host_id, &mut changed);
                        }
                    }
                    inventory_event::Of::HostRemoved(removed) => {
                        self.hosts.remove(&removed.host_id);
                        for agent in self
                            .agents
                            .keys()
                            .filter(|agent| agent.host == removed.host_id)
                        {
                            changed.insert(agent.clone());
                        }
                    }
                    inventory_event::Of::Agent(agent) => {
                        let at = agent_key(&agent);
                        if let Some((_, agents)) = &mut self.relisted {
                            agents.insert(at.clone());
                        }
                        self.stand_ins.remove(&at);
                        self.put(at, Some(agent), &mut changed);
                    }
                    inventory_event::Of::AgentRemoved(removed) => {
                        let at = AgentKey {
                            host: removed.host_id,
                            agent: removed.agent_id,
                        };
                        self.stand_ins.remove(&at);
                        self.put(at, None, &mut changed);
                    }
                    inventory_event::Of::Lagged(_) => {
                        // The stream closes and a fresh listing follows at
                        // once; what it no longer names goes at its CaughtUp.
                        self.caught_up = false;
                        self.relisted = Some(Default::default());
                    }
                    inventory_event::Of::CaughtUp(_) => {
                        self.caught_up = true;
                        self.listings += 1;
                        if let Some((hosts, agents)) = self.relisted.take() {
                            self.hosts.retain(|host, _| hosts.contains(host));
                            let gone: Vec<AgentKey> = self
                                .agents
                                .keys()
                                .filter(|agent| {
                                    !agents.contains(agent)
                                        && self.stand_ins.get(agent) != Some(&false)
                                })
                                .cloned()
                                .collect();
                            for at in gone {
                                self.stand_ins.remove(&at);
                                self.put(at, None, &mut changed);
                            }
                        }
                        // A close held after this listing's host row went by
                        // goes once the listing ends.
                        let online: BTreeSet<HostId> = self
                            .hosts
                            .keys()
                            .filter(|host| self.host_online(host))
                            .cloned()
                            .collect();
                        self.release_held(|agent| online.contains(&agent.host), &mut changed);
                    }
                }
            }
        }
        self.see(&mut changed);
        changed.into_iter().collect()
    }

    /// Hands what waited for a host, of the agents `which` picks, to the
    /// driver to send again: the held closes, each agent's row marked changed
    /// as it no longer reads held, and what the person saw meanwhile.
    fn release_held(
        &mut self,
        which: impl Fn(&AgentKey) -> bool,
        changed: &mut BTreeSet<AgentKey>,
    ) {
        let back: Vec<AgentKey> = self
            .held_closes
            .iter()
            .filter(|agent| which(agent))
            .cloned()
            .collect();
        for agent in back {
            self.held_closes.remove(&agent);
            changed.insert(agent.clone());
            self.released_closes.push(agent);
        }
        // What was seen while the host was away it has not heard.
        let unheard = self.seen.keys().filter(|agent| which(agent)).cloned();
        self.untold_seen.extend(unheard);
    }

    /// Replaces or removes one row, keeping the parent edges, and marks the
    /// row and every ancestor whose family attention may move.
    fn put(&mut self, at: AgentKey, agent: Option<Agent>, changed: &mut BTreeSet<AgentKey>) {
        let old_parent = self.agents.get(&at).and_then(parent_key);
        if let Some(parent) = &old_parent {
            self.mark_ancestors(parent, changed);
            if let Some(children) = self.families.children.get_mut(parent) {
                children.remove(&at);
                if children.is_empty() {
                    self.families.children.remove(parent);
                }
            }
        }
        changed.insert(at.clone());
        // A held close of an agent already closed, or gone, has nothing
        // left to do.
        if agent
            .as_ref()
            .is_none_or(|agent| agent.filing() == wire::Filing::Closed)
        {
            self.held_closes.remove(&at);
        }
        // The host heard, or the agent is gone.
        if agent.as_ref().is_none_or(|agent| agent.unseen_turn == 0) {
            self.seen.remove(&at);
        }
        match agent {
            Some(agent) => {
                let parent = parent_key(&agent);
                self.agents.insert(at.clone(), agent);
                if let Some(parent) = parent {
                    self.families
                        .children
                        .entry(parent.clone())
                        .or_default()
                        .insert(at.clone());
                    self.mark_ancestors(&parent, changed);
                }
            }
            None => {
                self.agents.remove(&at);
                // Children keep their edge: they head their own family until
                // the parent returns.
                for child in self.families.children(&at) {
                    changed.insert(child.clone());
                }
            }
        }
    }

    fn mark_ancestors(&self, from: &AgentKey, changed: &mut BTreeSet<AgentKey>) {
        let mut at = Some(from.clone());
        while let Some(agent) = at {
            if !changed.insert(agent.clone()) {
                break;
            }
            at = self.agents.get(&agent).and_then(parent_key);
        }
    }
}
