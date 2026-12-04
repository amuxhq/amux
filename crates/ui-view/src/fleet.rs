//! The fleet: home's sections, each family placed by how the person filed
//! its head, else by its loudest member, and ordered by since-when, every
//! row with its second line; cards; and the family header a chat shows.

use std::collections::{HashMap, HashSet};

#[cfg(feature = "schema")]
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
pub use ui_state::ExitCause;
use ui_state::{
    Activity, ActivityKind, AgentKey, Attention, FleetState, ItemBody, ItemClass, SessionState,
};
use wire::{Agent, Filing, HostEntry, Kind, Lifecycle, RouteKind, Said, Wants, trusted};

use crate::repository::Repository;
use crate::rows::RowKind;
use crate::status::{SettleCuts, settle_cuts};
use crate::subagents::GroupState;
use crate::text::{within, without_direction_controls};

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct FleetCard {
    pub agent: AgentKey,
    /// What a person reads it as: its title, else its name.
    pub name: String,
    /// The name it is addressed and renamed by.
    pub handle: String,
    pub kind: Kind,
    /// Its provider's id: "claude", "codex", or an ACP agent's.
    pub provider: String,
    /// What people call its provider: the name its host gives it, else its
    /// id ("Claude", "OpenCode", the name a person gave their own agent).
    pub provider_name: String,
    pub attention: Attention,
    /// What its row says about it, the one state every client draws.
    pub state: RowState,
    /// How it ended, once it has.
    pub exit_cause: Option<ExitCause>,
    /// The branch of the folder the agent started in, as of its last turn
    /// end; None on a detached head or outside a repository.
    pub branch: Option<String>,
    pub cwd: String,
    /// The repository it works in, by its remote, else its folder.
    pub repository: Option<Repository>,
    pub phase_since_ms: i64,
    pub host: String,
    pub host_reach: Reach,
    /// Children in the fleet, and how loud the family is.
    pub children: u32,
    pub family_attention: Attention,
    /// The whole family below and including this agent: what a folded
    /// family stands for when a client counts its fleet.
    pub members: u32,
    /// Live agents below this one on every host its host knows of, as its
    /// row reports them: what a stop or delete would cut. It counts children
    /// on hosts this client cannot see, which `members` leaves out.
    pub descendants: u32,
    /// Jobs its provider runs in the background, as its row reports them.
    pub background_jobs: u32,
    /// This client's close of it is held: its host could not be reached,
    /// and the close goes when the host is back. Cancel takes it back.
    pub close_held: bool,
    /// How the person filed it, apart from its lifecycle.
    pub filing: Filing,
    /// It has no parent, so it may be pinned.
    pub top_level: bool,
    /// A subagent its parent's provider runs: it goes with its parent and
    /// has no folder, terminal, settings or composer of its own, so it is
    /// never offered a resume, a delete, a pin or a terminal of its own.
    /// It is listed under its parent as any child is, by its title.
    pub native: bool,
}

/// Everything a fleet row can say about its agent, in one closed set, so
/// no client recombines the agent's attention, how it ended, how it was
/// filed, whether this build reads its kind and whether its host can be
/// reached. Each client words and marks it; only `NeedsYou` asks for the
/// person.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum RowState {
    /// Stopped, and cannot go on without the person.
    NeedsYou,
    Working,
    Starting,
    Idle,
    /// Its host is seen only by the relay, which the account's free plan
    /// does not carry to: the row is what this machine last held.
    HostAway,
    /// Its host cannot be reached from here, for any reason: the row is
    /// what this machine last held.
    HostOffline,
    /// A kind this build has no chat for.
    Unsupported,
    /// Its process ended, and how.
    Exited(ExitCause),
    /// The person settled it and it did not fail: done with, and resumed
    /// by a message. That its process is not running follows from it.
    Settled,
}

/// An agent's row state, read in one order. Being unreadable comes first:
/// it is a fact about this build, and outranks anything the agent does,
/// none of which can be acted on from here. How an agent ended comes next,
/// as its second line has it: an exited agent is history, whatever its
/// host is doing now. A host out of reach comes next, above needing the
/// person: what an agent last asked on a host nobody can reach cannot be
/// answered. Then what the agent is doing.
fn row_state(fleet: &FleetState, local_host: &[u8], agent: &Agent) -> RowState {
    if agent.kind() == Kind::Unspecified {
        return RowState::Unsupported;
    }
    let live = match ui_state::attention(agent) {
        Attention::Exited => {
            return match ui_state::exit_cause(fleet.host(&agent.host_id), agent) {
                cause @ ExitCause::Failed(_) => RowState::Exited(cause),
                _ if agent.filing() == Filing::Closed => RowState::Settled,
                cause => RowState::Exited(cause),
            };
        }
        Attention::NeedsYou => RowState::NeedsYou,
        Attention::Working => RowState::Working,
        Attention::Starting => RowState::Starting,
        Attention::Idle => RowState::Idle,
    };
    match reach(fleet, local_host, &agent.host_id) {
        Reach::Online(_) => live,
        Reach::Away => RowState::HostAway,
        Reach::Offline(_) => RowState::HostOffline,
    }
}

/// Home's sections, computed once for every client. Empty sections are
/// left out.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct FleetView {
    pub sections: Vec<FleetSection>,
    /// Agents across the whole fleet that need the person, and that are
    /// working or starting: counted by agent, not by family, whatever is
    /// folded or filtered out of the sections. An agent whose host is out
    /// of reach is not counted: its row is only as it last said. Nor is a
    /// settled one, which is put away, and while it exits reads as starting.
    pub need_you: u32,
    pub working: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct FleetSection {
    pub kind: SectionKind,
    /// How many families the section holds, folded or not.
    pub families: u32,
    /// Whether the section starts folded: closed agents are done with,
    /// rarely opened.
    pub folded_by_default: bool,
    /// Each family's head, with the members of expanded families under it.
    pub rows: Vec<FleetRow>,
}

/// Where a family sits: pinned or closed by how the person filed its head,
/// else by its loudest member. Live holds the starting, working and idle,
/// and those that ended without being closed: they read as ordinary
/// agents, which a message resumes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum SectionKind {
    /// Kept at the top in the order pinned, newest pin first, whatever
    /// their members are doing.
    Pinned,
    NeedsYou,
    Live,
    /// Done with, newest closed first.
    Closed,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct FleetRow {
    pub card: FleetCard,
    /// Zero for a family's head.
    pub depth: u32,
    pub expanded: bool,
    pub second_line: SecondLine,
    /// On a folded family's head that does not itself need the person: the
    /// member that does, which the row speaks for.
    pub loud: Option<LoudMember>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct LoudMember {
    pub agent: AgentKey,
    pub name: String,
    pub second_line: SecondLine,
}

/// What a row says under its name, by the agent's state. What the agent is
/// working on is a fact for agents finding each other, not for this line.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum SecondLine {
    /// What it wants of the person: what it asks, or what stops it. The
    /// same words a push says.
    Said(Said),
    /// Working: the step it is running, as the chat's activity line has it.
    Step(ActivityLine),
    /// Idle: the first line of what it last said.
    LastSaid(String),
    Exited(ExitCause),
    /// The agent's host no longer trusts this machine: it will not come
    /// back on its own, only by pairing again. The agent is only as it last
    /// said.
    HostRevoked,
    /// Starting, or nothing known yet.
    Blank,
}

/// The activity line, with the subject of the step it names when the step
/// is a held row: the command, the file, the query.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct ActivityLine {
    pub activity: Activity,
    pub step: Option<String>,
    /// While the agent waits on its subagents: how those its chat opened
    /// that are still at work or waiting on the person stand, by their
    /// fleet rows, as the chat's activity line reads them
    /// (`ChatAgents::live`). Only the fleet knows of a subagent's ask, so
    /// the fleet's view fills it, not the session; while one of them waits
    /// on the person each client says this, in the group row's words,
    /// rather than that they all work.
    pub subagents: Option<GroupState>,
}

/// What one agent's session knows for its row. Read from the session alone,
/// so a client never holds the fleet and a session at once; [`fleet_view`]
/// picks from it by the state the inventory row says.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SessionLine {
    pub said: Option<Said>,
    pub step: Option<ActivityLine>,
    pub last_said: Option<String>,
    /// While it waits on its subagents, the agents its held rows open, once
    /// each: what [`fleet_view`] reads the step's `subagents` from.
    pub opens: Vec<Vec<u8>>,
}

pub fn session_line(state: &SessionState) -> SessionLine {
    let step = activity(state).map(|activity| ActivityLine {
        step: step_subject(state, &activity),
        activity,
        subagents: None,
    });
    let waits_on_subagents = step
        .as_ref()
        .is_some_and(|line| matches!(line.activity.kind, ActivityKind::Subagents { .. }));
    SessionLine {
        said: said(state),
        opens: if waits_on_subagents {
            crate::subagents::opened_agents(state)
        } else {
            Vec::new()
        },
        step,
        last_said: last_said(state),
    }
}

/// What the agent's notice says, its path as the chat's ask card shows it.
fn said(state: &SessionState) -> Option<Said> {
    let mut said = Said::of(state.agent_state().notice.clone()?)?;
    if let Said::Ask {
        wants: Wants::Change { path, .. },
        ..
    } = &mut said
    {
        *path = within(&state.agent().cwd, path);
    }
    Some(said)
}

/// The activity line, for the chat and the agent's row alike. While
/// nothing more specific is under way, a step still running in this turn
/// is what the agent is doing: Codex writes reasoning and notes while a
/// command runs, and the newest item alone would say only "Working".
pub(crate) fn activity(state: &SessionState) -> Option<Activity> {
    let activity = state.activity()?;
    if !matches!(
        activity.kind,
        ActivityKind::Working | ActivityKind::Background { .. }
    ) {
        return Some(activity);
    }
    let running = state
        .transcript()
        .iter()
        .rev()
        .take_while(|held| {
            !matches!(
                held.class,
                ItemClass::Prompt
                    | ItemClass::Steer
                    | ItemClass::AgentMessage
                    | ItemClass::Boundary
            )
        })
        .find(|held| {
            matches!(&held.class, ItemClass::Tool(tool)
                if tool.in_flight && !tool.subagent && !tool.hidden)
        });
    Some(match running {
        Some(held) => Activity {
            kind: ActivityKind::Running {
                key: held.item.key.clone(),
            },
            since_ms: held.item.at_ms,
            turn_since_ms: activity.turn_since_ms,
        },
        None => activity,
    })
}

/// The subject of the step a running activity names: its row's. A command the
/// agent described is named by what it said it is for, as its row reads;
/// a path in the agent's folder is named from it, as on the step's row.
fn step_subject(state: &SessionState, activity: &Activity) -> Option<String> {
    let ActivityKind::Running { key } = &activity.kind else {
        return None;
    };
    let subject = match state.transcript().get(key) {
        Some(held) => match crate::rows::kind_of(state, held).0 {
            RowKind::Command { description, .. } | RowKind::Background { description, .. }
                if !description.trim().is_empty() =>
            {
                description
                    .trim()
                    .lines()
                    .next()
                    .unwrap_or_default()
                    .to_owned()
            }
            _ => within(&state.agent().cwd, &crate::rows::subject_of(held)),
        },
        None => String::new(),
    };
    (!subject.is_empty()).then_some(subject)
}

/// The first line of the newest message the agent wrote to the person, as
/// the words the chat draws it with: its markdown read, not shown.
fn last_said(state: &SessionState) -> Option<String> {
    use wire::acp_item::Kind as Acp;
    use wire::claude_item::Kind as Claude;
    use wire::codex_item::Kind as Codex;
    state
        .transcript()
        .iter()
        .rev()
        .filter(|held| {
            matches!(
                held.body,
                ItemBody::Claude(Claude::Message(_))
                    | ItemBody::Codex(Codex::Message(_))
                    | ItemBody::Acp(Acp::Message(_))
            )
        })
        .find_map(|held| preview::said_line(&held.item.text, &held.item.attachments))
}

/// The row's second line: the state comes from the inventory row, so it
/// agrees with the section; the words come from the agent's session. How an
/// agent ended comes before its host's reach: an exited agent's row is
/// history, whatever its host is doing now. A host out of reach changes
/// nothing here: the row says what this machine last held of the agent,
/// and each client marks the host's reach from `FleetCard::host_reach`.
/// Spelling it out put the same words on every row of that host in place
/// of what they said. A host that no longer trusts this machine is the
/// exception, since only pairing again brings it back.
fn second_line(
    fleet: &FleetState,
    local_host: &[u8],
    agent: &Agent,
    line: Option<&SessionLine>,
) -> SecondLine {
    let attention = ui_state::attention(agent);
    // A stopped agent keeps no stream, so its row says what its record
    // last said: a failure first, then its last words, and how it ended
    // only when it said nothing.
    let recorded = || {
        agent
            .last_said()
            .map(str::to_owned)
            .filter(|said| !said.is_empty())
    };
    if attention == Attention::Exited {
        return match ui_state::exit_cause(fleet.host(&agent.host_id), agent) {
            cause @ ExitCause::Failed(_) => SecondLine::Exited(cause),
            cause => recorded().map_or(SecondLine::Exited(cause), SecondLine::LastSaid),
        };
    }
    if reach(fleet, local_host, &agent.host_id) == Reach::Offline(Offline::Revoked) {
        return SecondLine::HostRevoked;
    }
    // An idle agent whose stream has not opened yet, as on a launch, says
    // what its record holds rather than nothing until the stream comes.
    let Some(line) = line else {
        return match attention {
            Attention::Idle => recorded().map_or(SecondLine::Blank, SecondLine::LastSaid),
            _ => SecondLine::Blank,
        };
    };
    let said = match attention {
        Attention::NeedsYou => line.said.clone().map(SecondLine::Said),
        Attention::Working => line.step.clone().map(|mut step| {
            if matches!(step.activity.kind, ActivityKind::Subagents { .. }) {
                step.subagents = Some(crate::subagents::live_state(
                    fleet,
                    line.opens.iter().map(Vec::as_slice),
                ));
            }
            SecondLine::Step(step)
        }),
        Attention::Idle => line.said.clone().map(SecondLine::Said).or_else(|| {
            line.last_said
                .clone()
                .or_else(recorded)
                .map(SecondLine::LastSaid)
        }),
        Attention::Starting | Attention::Exited => None,
    };
    said.unwrap_or(SecondLine::Blank)
}

/// An agent's attention as home places and counts it: one whose host is
/// out of reach is only as it last said, as its row says, so it neither
/// works nor waits on the person from here. The header's counts and the
/// sections both read this, so they agree.
fn placed(fleet: &FleetState, local_host: &[u8], agent: &Agent) -> Attention {
    let attention = ui_state::attention(agent);
    if attention > Attention::Idle && !reach(fleet, local_host, &agent.host_id).online() {
        Attention::Idle
    } else {
        attention
    }
}

fn section_of(attention: Attention) -> SectionKind {
    match attention {
        Attention::NeedsYou => SectionKind::NeedsYou,
        Attention::Exited | Attention::Idle | Attention::Starting | Attention::Working => {
            SectionKind::Live
        }
    }
}

fn card(fleet: &FleetState, local_host: &[u8], agent: &Agent) -> FleetCard {
    let at = ui_state::agent_key(agent);
    let attention = ui_state::attention(agent);
    FleetCard {
        name: without_direction_controls(ui_state::shown_name(agent)),
        handle: without_direction_controls(&agent.name),
        kind: agent.kind(),
        provider: agent.provider.clone(),
        provider_name: ui_state::provider_name(fleet.host(&agent.host_id), agent),
        attention,
        state: row_state(fleet, local_host, agent),
        exit_cause: (attention == Attention::Exited)
            .then(|| ui_state::exit_cause(fleet.host(&agent.host_id), agent)),
        branch: agent.git().and_then(|git| git.branch.clone()),
        cwd: agent.cwd.clone(),
        repository: Repository::of_checkout(
            agent.git().and_then(|git| git.checkout.as_deref()),
            &agent.cwd,
        ),
        phase_since_ms: agent.status().phase_since_ms,
        host: fleet
            .host(&agent.host_id)
            .map(|host| host.name().to_owned())
            .unwrap_or_default(),
        host_reach: reach(fleet, local_host, &agent.host_id),
        children: fleet.listed_children(&at).count() as u32,
        family_attention: fleet.family_attention(&at).unwrap_or(Attention::Exited),
        members: fleet.listed_family(&at).len() as u32,
        descendants: agent.descendants,
        background_jobs: agent.status().background_jobs,
        close_held: fleet.close_held(&at),
        filing: match agent.filing() {
            Filing::Unspecified => Filing::Open,
            filing => filing,
        },
        top_level: agent.parent.is_none(),
        native: agent.native.is_some(),
        agent: at,
    }
}

/// Which agents home lists: those whose row says the words, narrowed to
/// one state or one host. The default lists every agent.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct FleetFilter {
    /// Matched without regard to case against what a row says.
    pub words: String,
    pub only: Option<FleetOnly>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum FleetOnly {
    NeedsYou,
    /// Working or starting.
    Working,
    Host {
        host: Vec<u8>,
    },
}

impl FleetFilter {
    /// Whether `agent` is one this filter lists. A family stays when any of
    /// its members is, so a filter finds folded members too.
    pub fn keeps(&self, fleet: &FleetState, local_host: &[u8], agent: &Agent) -> bool {
        let needle = self.words.trim().to_lowercase();
        let said = needle.is_empty() || matches(fleet, agent, &needle);
        let placed = || placed(fleet, local_host, agent);
        let narrowed = match &self.only {
            None => true,
            Some(FleetOnly::NeedsYou) => placed() == Attention::NeedsYou,
            Some(FleetOnly::Working) => {
                matches!(placed(), Attention::Working | Attention::Starting)
            }
            Some(FleetOnly::Host { host }) => agent.host_id == *host,
        };
        said && narrowed
    }
}

/// Whether a lowercase `needle` is in what the agent's row says: its name,
/// branch, folder, host, how it ended and which agent it is.
pub fn matches(fleet: &FleetState, agent: &Agent, needle: &str) -> bool {
    let host = fleet.host(&agent.host_id).map(|host| host.name());
    let branch = agent.git().and_then(|git| git.branch.as_deref());
    // The cause as the row words it, so the filter finds what it shows.
    // Only an exited row shows one: a live row can briefly hold the cause
    // its journal ended with, until the daemon marks it exited.
    let cause = (agent.lifecycle() == Lifecycle::Exited).then(|| {
        ui_state::exit_words(
            &ui_state::provider_name(fleet.host(&agent.host_id), agent),
            &agent.exit.clone().unwrap_or_default(),
        )
    });
    [
        Some(agent.name.as_str()),
        agent.title(),
        branch,
        Some(agent.cwd.as_str()),
        host,
        cause.as_deref(),
        Some(ui_state::provider_name(fleet.host(&agent.host_id), agent).as_str()),
    ]
    .into_iter()
    .flatten()
    .any(|field| field.to_lowercase().contains(needle))
}

/// Home: every family whose head the person pinned or closed in that
/// section, newest filing first; every other in the section of its loudest
/// member not closed, newest since-when first; with the members of
/// expanded families (by root agent id in `expand`) under their parents,
/// newest first. A family stays when
/// `keep` holds for any member, so a filter finds folded members too.
/// `lines` holds what each session knows; an agent without one says only
/// what its inventory row does.
///
/// Since-when moves only when an agent's state does, so streaming never
/// reorders rows.
pub fn fleet_view(
    fleet: &FleetState,
    local_host: &[u8],
    lines: &HashMap<AgentKey, SessionLine>,
    expand: &HashSet<Vec<u8>>,
    keep: &dyn Fn(&Agent) -> bool,
) -> FleetView {
    let mut families: Vec<(SectionKind, i64, &Agent)> = fleet
        .roots()
        .filter_map(|root| {
            let members = fleet.listed_family(&ui_state::agent_key(root));
            if !members.iter().any(|member| keep(member)) {
                return None;
            }
            match root.filing() {
                Filing::Pinned => return Some((SectionKind::Pinned, root.filed_at_ms, root)),
                Filing::Closed => return Some((SectionKind::Closed, root.filed_at_ms, root)),
                Filing::Open | Filing::Unspecified => {}
            }
            let section = section_of(
                members
                    .iter()
                    .filter(|member| member.filing() != Filing::Closed)
                    .map(|member| placed(fleet, local_host, member))
                    .max()?,
            );
            // Ordered by when the members that place it there last changed.
            let since = members
                .iter()
                .filter(|member| member.filing() != Filing::Closed)
                .filter(|member| section_of(placed(fleet, local_host, member)) == section)
                .map(|member| member.status().phase_since_ms)
                .max()?;
            Some((section, since, root))
        })
        .collect();
    families.sort_by(|a, b| {
        b.1.cmp(&a.1)
            .then_with(|| ui_state::agent_key(a.2).cmp(&ui_state::agent_key(b.2)))
    });
    let sections = [
        SectionKind::Pinned,
        SectionKind::NeedsYou,
        SectionKind::Live,
        SectionKind::Closed,
    ]
    .into_iter()
    .filter_map(|kind| {
        let heads: Vec<&Agent> = families
            .iter()
            .filter(|family| family.0 == kind)
            .map(|family| family.2)
            .collect();
        if heads.is_empty() {
            return None;
        }
        let mut rows = Vec::new();
        for head in &heads {
            push(fleet, local_host, lines, head, 0, expand, &mut rows);
        }
        Some(FleetSection {
            kind,
            families: heads.len() as u32,
            folded_by_default: kind == SectionKind::Closed,
            rows,
        })
    })
    .collect();
    // An agent whose host is out of reach is only as it last said, as its
    // row says: it is not counted as working or needing the person. Nor is
    // a settled one, put away: one settled a moment ago is still on its
    // way out, its provider stopped and its row reading as starting until
    // its host records it exited.
    let counted = |wanted: &[Attention]| {
        fleet
            .agents()
            .filter(|agent| agent.filing() != Filing::Closed)
            .filter(|agent| wanted.contains(&placed(fleet, local_host, agent)))
            .count() as u32
    };
    FleetView {
        sections,
        need_you: counted(&[Attention::NeedsYou]),
        working: counted(&[Attention::Working, Attention::Starting]),
    }
}

fn push(
    fleet: &FleetState,
    local_host: &[u8],
    lines: &HashMap<AgentKey, SessionLine>,
    agent: &Agent,
    depth: u32,
    expand: &HashSet<Vec<u8>>,
    rows: &mut Vec<FleetRow>,
) {
    let card_ = card(fleet, local_host, agent);
    let mut children: Vec<&Agent> = fleet
        .listed_children(&card_.agent)
        .filter_map(|child| fleet.agent(child))
        .collect();
    children.sort_by(|a, b| {
        b.status()
            .phase_since_ms
            .cmp(&a.status().phase_since_ms)
            .then_with(|| ui_state::agent_key(a).cmp(&ui_state::agent_key(b)))
    });
    let expanded = !children.is_empty() && expand.contains(&card_.agent.agent);
    // Whether the head needs the person is judged as its row shows it: a
    // head whose host is out of reach is only as it last said, so its old
    // ask must not keep the row from speaking for a member that asks now.
    let head_asks = placed(fleet, local_host, agent) == Attention::NeedsYou;
    let loud = (!children.is_empty() && !expanded && !head_asks)
        .then(|| {
            fleet
                .listed_family(&card_.agent)
                .into_iter()
                .filter(|member| placed(fleet, local_host, member) == Attention::NeedsYou)
                .max_by(|a, b| {
                    a.status()
                        .phase_since_ms
                        .cmp(&b.status().phase_since_ms)
                        .then_with(|| ui_state::agent_key(b).cmp(&ui_state::agent_key(a)))
                })
                .map(|member| {
                    let key = ui_state::agent_key(member);
                    LoudMember {
                        name: without_direction_controls(ui_state::shown_name(member)),
                        second_line: second_line(fleet, local_host, member, lines.get(&key)),
                        agent: key,
                    }
                })
        })
        .flatten();
    rows.push(FleetRow {
        second_line: second_line(fleet, local_host, agent, lines.get(&card_.agent)),
        card: card_,
        depth,
        expanded,
        loud,
    });
    if expanded {
        for child in children {
            push(fleet, local_host, lines, child, depth + 1, expand, rows);
        }
    }
}

/// How this machine reaches a host now: one answer every client words, for
/// the host itself and for every agent on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum Reach {
    /// A channel to it opened, over this route; this machine's own host
    /// has none.
    Online(RouteKind),
    /// Seen, and only the relay reaches it, which carries no connection
    /// between hosts on the account's free plan: upgrading reaches it.
    Away,
    /// Out of reach, for a reason this machine can name or for none.
    Offline(Offline),
}

impl Reach {
    pub fn online(self) -> bool {
        matches!(self, Reach::Online(_))
    }
}

/// Why a host is offline from here. A powered-off host and a signed-out
/// machine look the same from here, so the cause is only ever a fact about
/// this machine, never a claim about the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum Offline {
    /// No channel to it opens, or nothing reaches it at all.
    Plain,
    /// This machine is signed out of its account, so the relay carries
    /// nothing for it; a host only the relay reaches is offline until it
    /// signs in again.
    SignedOut,
    /// The host said it no longer trusts this machine, as it closed its
    /// link or refused a stream; only pairing again brings it back.
    Revoked,
}

/// Whether this machine is signed out of the account its profile is bound
/// to. A profile that was never bound is not signed out.
fn signed_out(fleet: &FleetState, local_host: &[u8]) -> bool {
    fleet
        .host(local_host)
        .is_some_and(|entry| entry.account_signed_in() == Some(false))
}

/// How this machine reaches `host`. Its own host is always online. What the
/// host itself said comes first: a host that no longer trusts this machine
/// is offline for that reason. A candidate is one pairing reaches, found
/// nearby or announced by a neighbor, so it reads online with no route yet.
/// A host this machine knows nothing about is offline.
pub fn reach(fleet: &FleetState, local_host: &[u8], host: &[u8]) -> Reach {
    let entry = fleet.host(host);
    if host == local_host {
        return Reach::Online(entry.and_then(HostEntry::online).unwrap_or_default());
    }
    match entry.and_then(HostEntry::reach) {
        Some(trusted::Reach::Here(_)) => Reach::Online(RouteKind::Unspecified),
        Some(trusted::Reach::Online(_)) => {
            Reach::Online(entry.and_then(HostEntry::online).unwrap_or_default())
        }
        Some(trusted::Reach::Away(_)) => Reach::Away,
        None if entry.is_some_and(|entry| entry.candidate().is_some()) => {
            Reach::Online(RouteKind::Unspecified)
        }
        Some(trusted::Reach::Offline(offline)) if offline.revoked => {
            Reach::Offline(Offline::Revoked)
        }
        _ if signed_out(fleet, local_host) => Reach::Offline(Offline::SignedOut),
        _ => Reach::Offline(Offline::Plain),
    }
}

/// How a device list says this machine reaches a host, in the words every
/// client uses for a route (Local, Direct, ssh, Relayed), and where it lists
/// the host: nearest first, in the order declared here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum HostGroup {
    /// This machine itself.
    ThisDevice,
    /// Nothing in between, on a network both are on. A host nobody paired
    /// that discovery found on this network reads the same.
    Local,
    /// Nothing in between, across networks.
    Direct,
    /// Through `ssh`, as the host was paired.
    Ssh,
    /// Through amux's relay. A host nobody paired that only the relay or a
    /// paired host announces is listed here too: pairing it goes through
    /// them.
    Relayed,
    /// Online over a route this build cannot name.
    Online,
    /// Out of reach only because this device is still dialling it: a phone
    /// drops every link while it is put away and dials them all again when
    /// it comes back. Listed among the relayed hosts, by name, since the
    /// relay reaches it wherever it is, so the list does not reorder the
    /// moment it answers that way.
    Connecting,
    /// Seen only by the relay, which the account's free plan does not carry
    /// to.
    Away,
    /// Out of reach, for whatever reason (`reach` says which).
    Offline,
}

/// Where a device list places `host`, from how this machine reaches it.
///
/// `dialling` is the hosts this device is still dialling and has not yet
/// heard fail: only the client knows that, since it depends on when the app
/// last came to the foreground. A trusted host in it that is otherwise out
/// of reach for no known reason, with no failed dial on record, reads
/// [`HostGroup::Connecting`]. A client that keeps its links whatever it
/// shows passes an empty set.
pub fn host_group(
    fleet: &FleetState,
    local_host: &[u8],
    dialling: &HashSet<Vec<u8>>,
    host: &[u8],
) -> HostGroup {
    if host == local_host {
        return HostGroup::ThisDevice;
    }
    let entry = fleet.host(host);
    if let Some(candidate) = entry.and_then(HostEntry::candidate) {
        return if candidate.nearby() {
            HostGroup::Local
        } else {
            HostGroup::Relayed
        };
    }
    match reach(fleet, local_host, host) {
        Reach::Online(RouteKind::Direct) if entry.is_some_and(HostEntry::same_network) => {
            HostGroup::Local
        }
        Reach::Online(RouteKind::Direct) => HostGroup::Direct,
        Reach::Online(RouteKind::Ssh) => HostGroup::Ssh,
        Reach::Online(RouteKind::Relay) => HostGroup::Relayed,
        Reach::Online(RouteKind::Unspecified) => HostGroup::Online,
        Reach::Away => HostGroup::Away,
        Reach::Offline(Offline::Plain)
            if dialling.contains(host)
                && entry
                    .and_then(HostEntry::offline)
                    .is_none_or(|offline| offline.last_dial_error.is_none()) =>
        {
            HostGroup::Connecting
        }
        Reach::Offline(_) => HostGroup::Offline,
    }
}

/// Every host this machine knows, in the order every device list draws
/// them: this machine, then the hosts it trusts, then those nobody paired;
/// within each, nearest route first (reachable, a host still being dialled
/// among the relayed ones, then away, then offline), then by name without
/// regard to case. `dialling` is as [`host_group`] reads it.
pub fn devices<'a>(
    fleet: &'a FleetState,
    local_host: &[u8],
    dialling: &HashSet<Vec<u8>>,
) -> Vec<&'a HostEntry> {
    let mut hosts: Vec<(bool, HostGroup, String, &HostEntry)> = fleet
        .hosts()
        .map(|entry| {
            (
                entry.trusted().is_none(),
                match host_group(fleet, local_host, dialling, entry.host_id()) {
                    HostGroup::Connecting => HostGroup::Relayed,
                    group => group,
                },
                entry.name().to_lowercase(),
                entry,
            )
        })
        .collect();
    hosts.sort_by(|a, b| {
        (a.0, a.1, &a.2)
            .cmp(&(b.0, b.1, &b.2))
            .then_with(|| a.3.host_id().cmp(b.3.host_id()))
    });
    hosts.into_iter().map(|(_, _, _, entry)| entry).collect()
}

/// What settling an agent costs, for the confirm a client shows first:
/// the work it cuts short, and whether a message resumes the agent after.
/// Every client words it; [`SettleWarning::asks`] is when to ask at all.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct SettleWarning {
    /// The turn under way, which settling ends: working, or holding an
    /// ask open, which settling leaves unanswered.
    pub turn: Option<SettleTurn>,
    pub background_jobs: u32,
    /// Its live descendants: those its host counts, or those this fleet
    /// sees when it sees more.
    pub subagents: u32,
    /// A message resumes it once settled: its program reopens the
    /// conversation in a later process. When not, settling ends the
    /// conversation for good. A provider subagent takes no messages and
    /// goes with its parent, so it is never said to lose anything.
    pub resumable: bool,
    /// A subagent its parent's provider runs.
    pub provider_subagent: bool,
    /// Structured combination of live work settling cuts short (zero fragment
    /// glue in clients).
    pub cuts_summary: Option<SettleCuts>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum SettleTurn {
    Working,
    NeedsYou,
}

impl SettleWarning {
    /// Whether settling cuts work short.
    pub fn cuts(&self) -> bool {
        self.turn.is_some() || self.background_jobs > 0 || self.subagents > 0
    }

    /// Whether to ask before settling: when it cuts work short, or ends a
    /// conversation nothing can resume. Otherwise settling is undone by a
    /// message, so it goes at once.
    pub fn asks(&self) -> bool {
        self.cuts() || self.ends_for_good()
    }

    /// Settling ends the conversation for good: nothing resumes it.
    pub fn ends_for_good(&self) -> bool {
        !self.resumable && !self.provider_subagent
    }
}

/// What settling `agent` would cost, or None for an agent this fleet does
/// not hold. Whether it resumes is what its host says its program can do.
pub fn settle_warning(fleet: &FleetState, agent: &AgentKey) -> Option<SettleWarning> {
    let entry = fleet.agent(agent)?;
    let turn = match entry.phase() {
        wire::Phase::Working => Some(SettleTurn::Working),
        wire::Phase::NeedsYou => Some(SettleTurn::NeedsYou),
        _ => None,
    };
    let seen = live_descendants(fleet, agent);
    let background_jobs = entry.status().background_jobs;
    let subagents = entry.descendants.max(seen);
    Some(SettleWarning {
        turn,
        background_jobs,
        subagents,
        resumable: ui_state::offered_capabilities(fleet.host(&entry.host_id), entry).resumable,
        provider_subagent: entry.native.is_some(),
        cuts_summary: settle_cuts(turn, background_jobs, subagents),
    })
}

/// The live agents under `agent` in this fleet, at any depth.
fn live_descendants(fleet: &FleetState, agent: &AgentKey) -> u32 {
    let mut count = 0;
    let mut under: Vec<&AgentKey> = fleet.families().children(agent).collect();
    while let Some(child) = under.pop() {
        if fleet
            .agent(child)
            .is_some_and(|child| child.lifecycle() == Lifecycle::Live)
        {
            count += 1;
        }
        under.extend(fleet.families().children(child));
    }
    count
}

pub fn fleet_card(fleet: &FleetState, local_host: &[u8], agent_id: &[u8]) -> Option<FleetCard> {
    fleet
        .find(agent_id)
        .map(|agent| card(fleet, local_host, agent))
}

/// A chat's family: its parent, its children, how loud the whole family
/// is, and how many of the family other than the chat's own agent need the
/// person, the parent's side and grandchildren included.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct FamilyHeader {
    pub parent: Option<FleetCard>,
    pub children: Vec<FleetCard>,
    pub attention: Attention,
    pub need_you: u32,
}

/// None for an agent with no parent and no children.
pub fn family_header(
    fleet: &FleetState,
    local_host: &[u8],
    agent_id: &[u8],
) -> Option<FamilyHeader> {
    let agent = fleet.find(agent_id)?;
    let at = ui_state::agent_key(agent);
    let parent = fleet
        .parent(&at)
        .map(|parent| card(fleet, local_host, parent));
    let children: Vec<FleetCard> = fleet
        .listed_children(&at)
        .filter_map(|child| fleet.agent(child))
        .map(|child| card(fleet, local_host, child))
        .collect();
    if parent.is_none() && children.is_empty() {
        return None;
    }
    let root = fleet.root(&at);
    Some(FamilyHeader {
        parent,
        children,
        attention: fleet.family_attention(&root).unwrap_or(Attention::Exited),
        need_you: fleet
            .listed_family(&root)
            .into_iter()
            .filter(|member| {
                ui_state::agent_key(member) != at
                    && ui_state::attention(member) == Attention::NeedsYou
            })
            .count() as u32,
    })
}
