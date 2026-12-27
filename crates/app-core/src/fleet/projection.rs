//! The fleet: home's sections, each family placed by how the person filed
//! its head, else by what its members are doing, and ordered by since-when, every
//! row with its second line; cards; and the family header a chat shows.

use std::collections::{BTreeSet, HashMap};

use serde::{Deserialize, Serialize};
use ui_format::text::{within, without_direction_controls};
pub use ui_state::ExitCause;
use ui_state::{
    Activity, ActivityKind, AgentKey, Attention, FleetState, ItemBody, ItemClass, SessionState,
    Stopped, StoppedBy,
};
use wire::{Agent, Filing, HostEntry, Kind, Lifecycle, RouteKind, Said, Wants, trusted};

use crate::feed::rows::RowKind;
use crate::fleet::repository::Repository;
use crate::fleet::status::{SettleCuts, settle_cuts};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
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
    #[uniffi(default = None)]
    pub exit_cause: Option<ExitCause>,
    /// The branch of the folder the agent started in, as of its last turn
    /// end; None on a detached head or outside a repository.
    #[uniffi(default = None)]
    pub branch: Option<String>,
    pub folder: String,
    /// The repository it works in, by its remote, else its folder.
    #[uniffi(default = None)]
    pub repository: Option<Repository>,
    pub phase_since_ms: i64,
    pub host: String,
    pub host_reach: Reach,
    /// Where it works, as a person knows it: its repository's name, else
    /// its folder's, else its device's. "amux".
    pub place: String,
    /// The place, and its device after it when the fleet spans more than
    /// one device and the list is not of one picked: "amux · build-box". What its card's first
    /// line and its chat's header say.
    pub place_and_device: String,
    /// How loud the family is.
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
    /// It stopped with something the person has not seen: a finished turn no
    /// client has shown them. Such a row reads bright, as one that needs the
    /// person does, and every other row quiet. Only of an agent at rest: one
    /// at work is not news until it stops, and what one out of reach last
    /// did is as old as the reach.
    pub unseen: bool,
    /// The same, with nothing of its left running: no background job, and no
    /// agent it started at work, so it will not go on by itself. Its row
    /// carries the mark of something done.
    pub done: bool,
    /// This client's close of it is held: its host could not be reached,
    /// and the close goes when the host is back. Cancel takes it back.
    pub close_held: bool,
    /// Words wait in its message box that were never sent. Said in the list
    /// alone, and not of one whose chat is open, where they are read.
    pub draft: bool,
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum RowState {
    /// Stopped, and cannot go on without the person.
    NeedsYou,
    Working,
    Starting,
    /// It cannot start yet, for something that passes by itself: its sandbox
    /// waits for its provider, for another to sleep, or for a server.
    Waiting,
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
///
/// One whose sandbox cannot start is as that has it, however it last stood:
/// what it did there before is no news to who waits for it to go on.
fn row_state(fleet: &FleetState, local_host: &[u8], agent: &Agent) -> RowState {
    if agent.kind() == Kind::Unspecified {
        return RowState::Unsupported;
    }
    let attention = ui_state::attention(agent);
    match stopped(fleet, agent).map(|it| (it.by, &it.words)) {
        Some((StoppedBy::ThePerson, _)) => return RowState::NeedsYou,
        Some((StoppedBy::Gone, words)) => {
            return RowState::Exited(ExitCause::Failed(words.clone()));
        }
        Some((StoppedBy::Waiting, _)) if !asks(fleet, agent) => return RowState::Waiting,
        Some((StoppedBy::Waiting, _)) | None => {}
    }
    let live = match attention {
        Attention::Exited => {
            return match ui_state::exit_cause(fleet.host(&agent.host_id), agent) {
                _ if asks_to_set_up(fleet, agent) => RowState::NeedsYou,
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
    if asks_to_set_up(fleet, agent) {
        return RowState::NeedsYou;
    }
    match reach(fleet, local_host, &agent.host_id) {
        Reach::Online(_) => live,
        Reach::Away => RowState::HostAway,
        Reach::Offline(_) => RowState::HostOffline,
    }
}

/// What stops the agent, where its sandbox cannot start. One that is settled
/// is put away, and wants nothing.
fn stopped<'a>(fleet: &'a FleetState, agent: &Agent) -> Option<&'a Stopped> {
    (fleet.stopped(&agent.host_id)).filter(|_| agent.filing() != Filing::Closed)
}

/// Whether the agent itself waits for an answer.
fn asks(fleet: &FleetState, agent: &Agent) -> bool {
    asks_to_set_up(fleet, agent) || ui_state::attention(agent) == Attention::NeedsYou
}

/// Whether the agent proposes a setup nobody has answered. It is answered
/// whatever its sandbox is doing.
fn asks_to_set_up(fleet: &FleetState, agent: &Agent) -> bool {
    agent.filing() != Filing::Closed && fleet.set_up_proposed(&ui_state::agent_key(agent)).is_some()
}

/// Home's sections, computed once for every client. Empty sections are
/// left out.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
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
pub struct FleetSection {
    pub kind: SectionKind,
    /// How many families the section holds, folded or not.
    pub families: u32,
    /// Whether the section starts folded: closed agents are done with,
    /// rarely opened.
    pub folded_by_default: bool,
    /// Each family's head. Its members are not listed: a list is of the
    /// agents the person started, and a member is its parent's business,
    /// which the parent's chat shows.
    pub rows: Vec<FleetRow>,
}

/// Where a family sits: pinned or closed by how the person filed its head,
/// else by a member that needs the person, else by whether the head is at
/// work. Live holds the idle and those that ended without being closed:
/// they read as ordinary agents, which a message resumes. So does one that
/// waits on agents it started, which is not at work itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, uniffi::Enum)]
pub enum SectionKind {
    /// Kept at the top in the order pinned, newest pin first, whatever
    /// their members are doing.
    Pinned,
    NeedsYou,
    Live,
    /// Working or starting, which is not news until it stops: after the
    /// rest, each a line of its own where a client has the room to say less.
    Working,
    /// Done with, newest closed first.
    Closed,
}

#[derive(Clone, Debug, PartialEq, Serialize, uniffi::Record)]
pub struct FleetRow {
    pub card: FleetCard,
    /// The agent's own words under its name, by its state; for a head
    /// speaking for a member, the member's question.
    pub second_line: SecondLine,
    /// A member of the family, not the head, waits on the person: the
    /// card's state is `NeedsYou` and the second line says what the member
    /// asks, without naming the member, which the list does not show. Only
    /// for wording, such as what a screen reader says of the row.
    #[uniffi(default = false)]
    pub member_asks: bool,
}

/// What a row says under its name, by the agent's state: always the
/// agent's own words, never where it works or what runs beside it. What
/// the agent is working on is a fact for agents finding each other, not
/// for this line.
#[derive(Clone, Debug, PartialEq, Serialize, uniffi::Enum)]
pub enum SecondLine {
    /// What it wants of the person: what it asks, or what stops it. The
    /// same words a push says.
    Said(Said),
    /// Working, and the newest thing it did is newer than the last thing
    /// it said: that step, named as its row in the chat names it.
    Step(LastStep),
    /// The first line of what it last said: idle, or working with nothing
    /// done since it spoke. What it is thinking, and how it is getting on
    /// (compacting, retrying, waiting on its subagents), is its chat's to
    /// show, not the list's.
    LastSaid(String),
    Exited(ExitCause),
    /// The agent's host no longer trusts this machine: it will not come
    /// back on its own, only by pairing again. The agent is only as it last
    /// said.
    HostRevoked,
    /// Why its sandbox cannot start: "Starts when atlas is ready".
    /// [`stopped_words`] puts the time after the words where there is one.
    Stopped {
        words: String,
        starts_from_ms: Option<i64>,
    },
    /// Starting, or nothing said yet: the line is left out.
    Blank,
}

/// A step the agent took, as its row in the chat names it: what the agent
/// said a command is for, else the command, the file or the query, which
/// are drawn as code.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct LastStep {
    pub words: String,
    pub code: bool,
}

/// Why a sandbox cannot start, as its row says it. `clock` writes a time as
/// the person does.
pub fn stopped_words(
    words: &str,
    starts_from_ms: Option<i64>,
    clock: impl FnOnce(i64) -> String,
) -> String {
    match starts_from_ms {
        Some(at) => format!("{words} {}", clock(at)),
        None => words.to_owned(),
    }
}

/// What one agent's session knows for its row. Read from the session alone,
/// so a client never holds the fleet and a session at once; [`fleet_view`]
/// picks from it by the state the inventory row says.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SessionLine {
    pub said: Option<Said>,
    pub step: Option<LastStep>,
    pub last_said: Option<String>,
}

pub fn session_line(state: &SessionState) -> SessionLine {
    SessionLine {
        said: said(state),
        step: last_step(state),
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
        *path = within(&state.agent().folder, path);
    }
    Some(said)
}

/// The chat's activity line. While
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

/// The newest step the agent took since it last said anything in this
/// turn, if it took one. A step stays named after it ends, so the line
/// holds still while the agent thinks between steps. Hidden steps are not
/// shown anywhere.
fn last_step(state: &SessionState) -> Option<LastStep> {
    state
        .transcript()
        .iter()
        .rev()
        .take_while(|held| {
            !matches!(
                held.class,
                ItemClass::Prompt
                    | ItemClass::Steer
                    | ItemClass::Prose { .. }
                    | ItemClass::AgentMessage
                    | ItemClass::Boundary
            )
        })
        .filter(|held| matches!(&held.class, ItemClass::Tool(tool) if !tool.hidden))
        .find_map(|held| {
            let (words, code) = match crate::feed::rows::kind_of(state, held).0 {
                RowKind::Command { description, .. } | RowKind::Background { description, .. }
                    if !description.trim().is_empty() =>
                {
                    (description, false)
                }
                RowKind::Asked { keys, .. } => (format!("Asked {keys}"), false),
                // Its subagents, running or done, are its own business.
                RowKind::Subagent { .. } | RowKind::Child { .. } => return None,
                _ => (
                    within(&state.agent().folder, &crate::feed::rows::subject_of(held)),
                    true,
                ),
            };
            let words = words.trim().lines().next().unwrap_or_default().to_owned();
            (!words.is_empty()).then_some(LastStep { words, code })
        })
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
        .find_map(|held| ui_format::said_line(&held.item.text, &held.item.attachments))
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
    // What stops it is said first, and what keeps its sandbox from starting
    // before that: no answer reaches it until the person has seen to it.
    if let Some(it) = stopped(fleet, agent)
        && (it.by != StoppedBy::Waiting || !asks(fleet, agent))
    {
        return SecondLine::Stopped {
            words: it.words.clone(),
            starts_from_ms: it.starts_from_ms,
        };
    }
    let stopped = agent.lifecycle() == Lifecycle::Live && agent.phase() == wire::Phase::NeedsYou;
    if !stopped && let Some(request) = ui_state::key_wanted(agent) {
        return SecondLine::Said(Said::key_wanted(request));
    }
    if attention != Attention::NeedsYou
        && agent.filing() != Filing::Closed
        && let Some(proposed) = fleet.set_up_proposed(&ui_state::agent_key(agent))
    {
        return SecondLine::Said(Said::SetUpProposed {
            repository: proposed.repository.clone(),
            changes: proposed.changes,
        });
    }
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
        // Waiting on its subagents, it is as it last said: what they do is
        // its chat's to show, not the list's.
        Attention::Working => line.step.clone().map(SecondLine::Step).or_else(|| {
            line.last_said
                .clone()
                .or_else(recorded)
                .map(SecondLine::LastSaid)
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
/// works nor waits on the person from here. One whose sandbox cannot start
/// is not at work either, so its row has the room to say why. The header's
/// counts and the sections both read this, so they agree.
fn placed(fleet: &FleetState, local_host: &[u8], agent: &Agent) -> Attention {
    match stopped(fleet, agent).map(|it| it.by) {
        Some(StoppedBy::ThePerson) => return Attention::NeedsYou,
        Some(StoppedBy::Gone) => return Attention::Idle,
        Some(StoppedBy::Waiting) if !asks(fleet, agent) => return Attention::Idle,
        Some(StoppedBy::Waiting) | None => {}
    }
    if asks_to_set_up(fleet, agent) {
        return Attention::NeedsYou;
    }
    let attention = ui_state::attention(agent);
    if attention > Attention::Idle && !reach(fleet, local_host, &agent.host_id).online() {
        Attention::Idle
    } else {
        attention
    }
}

/// Whether the agent left something running that will start it again when it
/// is over: a background job, or an agent it started that is at work.
fn left_running(fleet: &FleetState, agent: &Agent) -> bool {
    let at = ui_state::agent_key(agent);
    agent.status().background_jobs > 0
        || fleet.listed_family(&at).into_iter().any(|member| {
            ui_state::agent_key(member) != at
                && matches!(
                    ui_state::attention(member),
                    Attention::Working | Attention::Starting
                )
        })
}

/// `names_devices`: the fleet spans more than one device, so the agent's
/// place names its device too.
fn card(fleet: &FleetState, local_host: &[u8], agent: &Agent, names_devices: bool) -> FleetCard {
    let at = ui_state::agent_key(agent);
    let attention = ui_state::attention(agent);
    let repository = Repository::of_checkout(
        agent.git().and_then(|git| git.checkout.as_deref()),
        &agent.folder,
    );
    let host = fleet
        .host(&agent.host_id)
        .map(|host| fleet.device_name(host))
        .unwrap_or_default();
    let place = place(repository.as_ref(), &agent.folder, &host);
    let device = wire::bare_device_name(&host);
    let sandbox = (fleet.host(&agent.host_id)).is_some_and(HostEntry::is_sandbox);
    let place_and_device = if (names_devices || sandbox) && !device.is_empty() && place != device {
        format!("{place} · {device}")
    } else {
        place.clone()
    };
    let state = row_state(fleet, local_host, agent);
    let unseen = matches!(state, RowState::Idle | RowState::Exited(_)) && fleet.unseen(agent);
    FleetCard {
        place,
        place_and_device,
        name: without_direction_controls(ui_state::shown_name(agent)),
        handle: without_direction_controls(&agent.name),
        kind: agent.kind(),
        provider: agent.provider.clone(),
        provider_name: ui_state::provider_name(fleet.host(&agent.host_id), agent),
        attention,
        done: unseen
            && !agent.unseen_failed
            && !matches!(state, RowState::Exited(ExitCause::Failed(_)))
            && !left_running(fleet, agent),
        unseen,
        state,
        exit_cause: (attention == Attention::Exited)
            .then(|| ui_state::exit_cause(fleet.host(&agent.host_id), agent)),
        branch: agent.git().and_then(|git| git.branch.clone()),
        folder: agent.folder.clone(),
        repository,
        phase_since_ms: agent.status().phase_since_ms,
        host,
        host_reach: reach(fleet, local_host, &agent.host_id),
        family_attention: fleet.family_attention(&at).unwrap_or(Attention::Exited),
        members: fleet.listed_family(&at).len() as u32,
        descendants: agent.descendants,
        background_jobs: agent.status().background_jobs,
        close_held: fleet.close_held(&at),
        draft: false,
        filing: match agent.filing() {
            Filing::Unspecified => Filing::Open,
            filing => filing,
        },
        top_level: agent.parent.is_none(),
        native: agent.native.is_some(),
        agent: at,
    }
}

/// Where an agent works, as a person knows it: its repository's name, else
/// its folder's own name, else its device's, for an agent with no folder
/// (a subagent, which works in its parent's) or one at a filesystem root.
fn place(repository: Option<&Repository>, folder: &str, host: &str) -> String {
    if let Some(repository) = repository.filter(|repository| !repository.name.is_empty()) {
        return repository.name.clone();
    }
    let folder = folder
        .trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default();
    if folder.is_empty() {
        wire::bare_device_name(host).to_owned()
    } else {
        folder.to_owned()
    }
}

/// Which agents home lists: those whose row says the words, narrowed to
/// one state or one host. The default lists every agent.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FleetFilter {
    /// Matched without regard to case against what a row says.
    pub words: String,
    pub only: Option<FleetOnly>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum FleetOnly {
    NeedsYou,
    /// Working or starting.
    Working,
    Host {
        host: wire::ByteKey,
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
    let host = fleet
        .host(&agent.host_id)
        .map(|host| fleet.device_name(host));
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
        Some(agent.folder.as_str()),
        host.as_deref(),
        cause.as_deref(),
        Some(ui_state::provider_name(fleet.host(&agent.host_id), agent).as_str()),
    ]
    .into_iter()
    .flatten()
    .any(|field| field.to_lowercase().contains(needle))
}

/// Home: every family whose head the person pinned or closed in that
/// section, newest filing first; every other by what its members not closed
/// are doing, newest since-when first. Only heads are listed. A
/// family stays when `keep` holds for any member, so a filter finds a
/// member's words too.
/// `lines` holds what each session knows; an agent without one says only
/// what its inventory row does.
///
/// Since-when moves only when an agent's state does, so streaming never
/// reorders rows.
pub fn fleet_view(
    fleet: &FleetState,
    local_host: &[u8],
    lines: &HashMap<AgentKey, SessionLine>,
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
            // Ordered by when the members that place it there last changed.
            let asking = members
                .iter()
                .filter(|member| member.filing() != Filing::Closed)
                .filter(|member| placed(fleet, local_host, member) == Attention::NeedsYou)
                .map(|member| member.status().phase_since_ms)
                .max();
            if let Some(since) = asking {
                return Some((SectionKind::NeedsYou, since, root));
            }
            let section = match placed(fleet, local_host, root) {
                Attention::Working | Attention::Starting => SectionKind::Working,
                _ => SectionKind::Live,
            };
            Some((section, root.status().phase_since_ms, root))
        })
        .collect();
    families.sort_by(|a, b| {
        b.1.cmp(&a.1)
            .then_with(|| ui_state::agent_key(a.2).cmp(&ui_state::agent_key(b.2)))
    });
    // With one device it goes without saying. That the rows `keep` leaves
    // happen to be on one does not say which.
    let names_devices = whole_fleet_names_devices(fleet);
    let sections: Vec<FleetSection> = [
        SectionKind::Pinned,
        SectionKind::NeedsYou,
        SectionKind::Live,
        SectionKind::Working,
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
        let rows = heads
            .iter()
            .map(|head| row(fleet, local_host, lines, head, names_devices))
            .collect();
        Some(FleetSection {
            kind,
            families: heads.len() as u32,
            folded_by_default: kind == SectionKind::Closed,
            rows,
        })
    })
    .collect();
    FleetView {
        need_you: need_you(fleet, local_host),
        working: counted(
            fleet,
            local_host,
            &[Attention::Working, Attention::Starting],
        ),
        sections,
    }
}

/// How many agents need the person, as [`FleetView::need_you`] counts them.
pub fn need_you(fleet: &FleetState, local_host: &[u8]) -> u32 {
    counted(fleet, local_host, &[Attention::NeedsYou])
}

/// An agent whose host is out of reach is only as it last said, as its row
/// says: it is not counted as working or needing the person. Nor is a
/// settled one, put away: one settled a moment ago is still on its way out,
/// its provider stopped and its row reading as starting until its host
/// records it exited.
fn counted(fleet: &FleetState, local_host: &[u8], wanted: &[Attention]) -> u32 {
    fleet
        .agents()
        .filter(|agent| agent.filing() != Filing::Closed)
        .filter(|agent| wanted.contains(&placed(fleet, local_host, agent)))
        .count() as u32
}

/// A family's head as home lists it. A head that does not itself need the
/// person speaks for the newest member that does, so the person is never
/// kept waiting by an agent the list does not show.
fn row(
    fleet: &FleetState,
    local_host: &[u8],
    lines: &HashMap<AgentKey, SessionLine>,
    agent: &Agent,
    names_devices: bool,
) -> FleetRow {
    let mut card_ = card(fleet, local_host, agent, names_devices);
    // Whether the head needs the person is judged as its row shows it: a
    // head whose host is out of reach is only as it last said, so its old
    // ask must not keep the row from speaking for a member that asks now.
    let head_asks = placed(fleet, local_host, agent) == Attention::NeedsYou;
    let member = (!head_asks)
        .then(|| {
            fleet
                .listed_family(&card_.agent)
                .into_iter()
                .filter(|member| ui_state::agent_key(member) != card_.agent)
                .filter(|member| placed(fleet, local_host, member) == Attention::NeedsYou)
                .max_by(|a, b| {
                    a.status()
                        .phase_since_ms
                        .cmp(&b.status().phase_since_ms)
                        .then_with(|| ui_state::agent_key(b).cmp(&ui_state::agent_key(a)))
                })
        })
        .flatten();
    let second_line = match member {
        Some(member) => second_line(
            fleet,
            local_host,
            member,
            lines.get(&ui_state::agent_key(member)),
        ),
        None => second_line(fleet, local_host, agent, lines.get(&card_.agent)),
    };
    // The row needs the person whatever its head is doing: the member that
    // asks is reachable (it was placed as needing the person), and every
    // client reads the card's state alone.
    if member.is_some() {
        card_.state = RowState::NeedsYou;
    }
    FleetRow {
        card: card_,
        second_line,
        member_asks: member.is_some(),
    }
}

/// How this machine reaches a host now: one answer every client words, for
/// the host itself and for every agent on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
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
        // A call to a sandbox wakes it, so asleep it reads as it does awake.
        Some(trusted::Reach::Here(_) | trusted::Reach::Asleep(_)) => {
            Reach::Online(RouteKind::Unspecified)
        }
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

/// What settling an agent costs, for the confirm a client shows first:
/// the work it cuts short, and whether a message resumes the agent after.
/// Every client words it; [`SettleWarning::asks`] is when to ask at all.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct SettleWarning {
    /// The turn under way, which settling ends: working, or holding an
    /// ask open, which settling leaves unanswered.
    #[uniffi(default = None)]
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
    #[uniffi(default = None)]
    pub cuts_summary: Option<SettleCuts>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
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

/// Whether the whole fleet, unfiltered, spans more than one device: what
/// every card names its device by. A sandbox is none, and its own agents
/// say what it runs on whatever the rest do.
fn whole_fleet_names_devices(fleet: &FleetState) -> bool {
    let hosts = fleet.roots().map(|root| root.host_id.as_slice());
    let hosts = hosts.filter(|id| !fleet.host(id).is_some_and(HostEntry::is_sandbox));
    hosts.collect::<BTreeSet<_>>().len() > 1
}

/// One agent's card, as its chat reads it. Its place names its device when
/// the whole fleet spans devices, whatever home's filter lists.
pub fn fleet_card(fleet: &FleetState, local_host: &[u8], agent_id: &[u8]) -> Option<FleetCard> {
    fleet
        .find(agent_id)
        .map(|agent| card(fleet, local_host, agent, whole_fleet_names_devices(fleet)))
}

/// A chat's family: its parent, its children, how loud the whole family
/// is, and how many of the family other than the chat's own agent need the
/// person, the parent's side and grandchildren included.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FamilyHeader {
    pub parent: Option<FleetCard>,
    /// The agents it started: those waiting on the person first, those that
    /// are over last, and otherwise in the fleet's order.
    pub children: Vec<FamilyChild>,
    pub attention: Attention,
    pub need_you: u32,
}

/// An agent another one started, as its parent's overview lists it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FamilyChild {
    pub card: FleetCard,
    pub standing: ChildStanding,
}

/// How an agent stands to the one that started it: by its whole family, so
/// a child whose own child waits on the person is waiting too. All but
/// `Over` are worth a row of their own; those that are over are one line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum ChildStanding {
    Waiting,
    Running,
    /// It failed, and stays until the person settles it.
    Failed,
    /// It was going when its host was last reached.
    Away,
    /// It finished, was stopped, or sits idle: there is nothing to wait for.
    Over,
}

impl ChildStanding {
    fn of(card: &FleetCard) -> Self {
        let going = match card.family_attention {
            Attention::NeedsYou => Self::Waiting,
            Attention::Working | Attention::Starting => Self::Running,
            Attention::Idle | Attention::Exited => Self::Over,
        };
        match &card.state {
            RowState::NeedsYou => Self::Waiting,
            RowState::Exited(ExitCause::Failed(_)) if going != Self::Waiting => Self::Failed,
            RowState::Unsupported => Self::Over,
            RowState::HostAway | RowState::HostOffline if going != Self::Over => Self::Away,
            _ => going,
        }
    }

    /// Waiting first and over last; the rest keep the fleet's order.
    fn rank(self) -> u8 {
        match self {
            Self::Waiting => 0,
            Self::Running | Self::Failed | Self::Away => 1,
            Self::Over => 2,
        }
    }
}

/// None for an agent with no parent and no children.
pub fn family_header(
    fleet: &FleetState,
    local_host: &[u8],
    agent_id: &[u8],
) -> Option<FamilyHeader> {
    let agent = fleet.find(agent_id)?;
    let at = ui_state::agent_key(agent);
    let names_devices = whole_fleet_names_devices(fleet);
    let parent = fleet
        .parent(&at)
        .map(|parent| card(fleet, local_host, parent, names_devices));
    let mut children: Vec<FamilyChild> = fleet
        .listed_children(&at)
        .filter_map(|child| fleet.agent(child))
        .map(|child| {
            let card = card(fleet, local_host, child, names_devices);
            FamilyChild {
                standing: ChildStanding::of(&card),
                card,
            }
        })
        .collect();
    children.sort_by_key(|child| child.standing.rank());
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
