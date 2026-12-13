//! The fleet: home's sections, each family placed by how the person filed
//! its head, else by its loudest member, and ordered by since-when, every
//! row with its second line; cards; and the family header a chat shows.

use std::collections::{BTreeSet, HashMap, HashSet};

use serde::{Deserialize, Serialize};
pub use ui_state::ExitCause;
use ui_state::{
    Activity, ActivityKind, AgentKey, Attention, FleetState, ItemBody, ItemClass, SessionState,
};
use wire::{Agent, Filing, HostEntry, Kind, Lifecycle, RouteKind, Said, Wants, trusted};

use crate::repository::Repository;
use crate::rows::RowKind;
use crate::status::{SettleCuts, settle_cuts};
use crate::text::{within, without_direction_controls};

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
    /// The place, and its device after it when the agents listed beside it
    /// span more than one device: "amux · build-box". What its card's first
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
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
#[derive(Clone, Debug, Default, PartialEq, Serialize, uniffi::Record)]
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

#[derive(Clone, Debug, PartialEq, Serialize, uniffi::Record)]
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
/// else by its loudest member. Live holds the starting, working and idle,
/// and those that ended without being closed: they read as ordinary
/// agents, which a message resumes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, uniffi::Enum)]
pub enum SectionKind {
    /// Kept at the top in the order pinned, newest pin first, whatever
    /// their members are doing.
    Pinned,
    NeedsYou,
    Live,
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
            let (words, code) = match crate::rows::kind_of(state, held).0 {
                RowKind::Command { description, .. } | RowKind::Background { description, .. }
                    if !description.trim().is_empty() =>
                {
                    (description, false)
                }
                // Its subagents, running or done, are its own business.
                RowKind::Subagent { .. } | RowKind::Child { .. } => return None,
                _ => (
                    within(&state.agent().folder, &crate::rows::subject_of(held)),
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

/// `names_devices`: the agents listed beside this one span more than one
/// device, so its place names its device too.
fn card(fleet: &FleetState, local_host: &[u8], agent: &Agent, names_devices: bool) -> FleetCard {
    let at = ui_state::agent_key(agent);
    let attention = ui_state::attention(agent);
    let repository = Repository::of_checkout(
        agent.git().and_then(|git| git.checkout.as_deref()),
        &agent.folder,
    );
    let host = fleet
        .host(&agent.host_id)
        .map(|host| host.name().to_owned())
        .unwrap_or_default();
    let place = place(repository.as_ref(), &agent.folder, &host);
    let device = device_name(&host);
    let place_and_device = if names_devices && !device.is_empty() && place != device {
        format!("{place} · {device}")
    } else {
        place.clone()
    };
    FleetCard {
        place,
        place_and_device,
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
        device_name(host).to_owned()
    } else {
        folder.to_owned()
    }
}

/// A device's name without the ".local" a Mac adds to it on its own
/// network: every Mac has it, so it tells devices apart not at all and
/// costs a quarter of the line.
fn device_name(host: &str) -> &str {
    const SUFFIX: &str = ".local";
    match host.len().checked_sub(SUFFIX.len()) {
        Some(at)
            if at > 0 && host.is_char_boundary(at) && host[at..].eq_ignore_ascii_case(SUFFIX) =>
        {
            &host[..at]
        }
        _ => host,
    }
}

/// Whether agents on `hosts` span more than one device, so each place
/// names its device; with one device it goes without saying.
fn spans_devices<'a>(hosts: impl IntoIterator<Item = &'a [u8]>) -> bool {
    hosts.into_iter().collect::<BTreeSet<_>>().len() > 1
}

/// Which agents home lists: those whose row says the words, narrowed to
/// one state or one host. The default lists every agent.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct FleetFilter {
    /// Matched without regard to case against what a row says.
    pub words: String,
    #[uniffi(default = None)]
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
        Some(agent.folder.as_str()),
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
/// member not closed, newest since-when first. Only heads are listed. A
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
    // The rows listed span more than one device, so each names its device
    // after its place; with one device it goes without saying.
    let names_devices = spans_devices(families.iter().map(|family| family.2.host_id.as_slice()));
    let sections: Vec<FleetSection> = [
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
        need_you: counted(&[Attention::NeedsYou]),
        working: counted(&[Attention::Working, Attention::Starting]),
        sections,
    }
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, uniffi::Enum)]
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
        Reach::Online(RouteKind::Local) => HostGroup::Local,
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

/// Whether the whole fleet, unfiltered, spans more than one device: what a
/// card read on its own (a chat's, a family's) names its device by.
fn whole_fleet_names_devices(fleet: &FleetState) -> bool {
    spans_devices(fleet.roots().map(|root| root.host_id.as_slice()))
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct FamilyHeader {
    #[uniffi(default = None)]
    pub parent: Option<FleetCard>,
    /// The agents it started: those waiting on the person first, those that
    /// are over last, and otherwise in the fleet's order.
    pub children: Vec<FamilyChild>,
    pub attention: Attention,
    pub need_you: u32,
}

/// An agent another one started, as its parent's overview lists it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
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
