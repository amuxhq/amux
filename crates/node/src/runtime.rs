//! One profile runtime: a complete amux with its own host id, store and
//! agents. This module is its agent registry's shell: spawn, resume, stop,
//! delete and rename read what they need of the world here and are decided
//! by the profile's core, and the agents' processes are kept here for the
//! driver, as is the startup sweep that finds them on disk.
//!
//! The runtime keeps one [`AgentHandle`] per agent whose process is live
//! (or whose directory is locked by one): the directory, the control
//! connection, and the tools socket the agent's MCP server dials. Nothing
//! here is persisted; after a restart the sweep finds them again from the
//! agent directories and the store's rows, and reports what it found to
//! the core.
//!
//! Each handle has one watcher task. It dials `ctl.sock`, reads the Hello,
//! ingests on every Nudge, and when the connection ends works out whether
//! the process is gone (its lock is free) or the connection merely
//! dropped (it redials). A process that is gone is reported to the core,
//! which ingests its journal's remainder and records its exit, and then
//! lets the handle go.

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use agent_dir::Clock;
use agent_dir::local_socket::{self, Closer, LocalListener, LocalStream};
use daemon_core::Refusal;
pub use daemon_core::ingest::{INGEST_BATCH, KEPT_SEGMENTS};
use daemon_core::payload::{CallError, ClientRequest, Response, Status};
use os::process::ProcessRef;
use store::{AgentKey, AgentRow, Sqlite, StoreError};
use tokio::io::{ReadHalf, WriteHalf};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use uuid::Uuid;
use wire::create_agent_request::ContinueFrom;
use wire::{
    Agent, AgentHello, AgentRef, AgentSpec, Bootstrap, CtlFrame, DumpPart, ErrorCode, Kind,
    SendInputResponse, ctl_frame,
};

use crate::driver::{Ask, Delivered};
use crate::install::{AGENTS, private_dir};
use crate::outbox::PushSender;
use crate::profiles::ProfileId;
use crate::retention::Retention;
use crate::spec;

pub type AgentId = Uuid;

/// How long between looks at a directory whose process is starting,
/// stopping or not answering: short, because a start and a resume wait on
/// it, and each look is one lock attempt and one dial.
const PROBE_INTERVAL: Duration = Duration::from_millis(20);
/// How long the sweep waits for a locked directory's process to answer
/// before leaving it to its watcher.
const LOOK_PATIENCE: Duration = Duration::from_secs(2);
/// How long a connected agent has to send its Hello.
const HELLO_PATIENCE: Duration = Duration::from_secs(5);
/// How long a clean shutdown lets the dumps the core asked for go on
/// before it abandons them, leaving their bundles unfinished. A dump waits
/// on agents and paired hosts for their parts, ten seconds each, and on a
/// loaded machine a shutdown would otherwise wait out every one of them.
pub const DUMPS_FINISH_WITHIN: Duration = Duration::from_secs(5);
/// How long a clean shutdown waits for the agent processes it has just
/// started to say Hello. One starts in well under a second, but a
/// system that checks a program on its first launch can take several.
const STARTS_WITHIN: Duration = Duration::from_secs(10);
/// Live events a subscriber's queue holds unread. A batch's records are
/// answered in one burst at memory speed by the step that commits it, so a
/// reader's slack is counted in batches: a subscriber that has read
/// everything when a batch lands is closed with Lagged only after four
/// whole batches (a second or so of a busy agent) arrive without it
/// reading any, which absorbs a late wakeup by design rather than by luck.
/// A queue of one batch would close a caught-up reader whenever a short
/// batch followed a full one before its task was scheduled.
pub const FANOUT_CAPACITY: usize = 4 * INGEST_BATCH;

/// What the daemon starts agents with; read at every spawn and resume, so
/// a change affects the next incarnation and never a running agent.
#[derive(Clone, Debug)]
pub struct Launch {
    /// A person's remembered model and effort per agent; what is unset is
    /// the provider's own to decide.
    pub new_agent: settings::NewAgentSettings,
    /// The canonical install path: `amux agent <dir>` runs from it, and the
    /// agent's hooks and tool server run from it too.
    pub install_path: PathBuf,
    /// The programs Claude's and Codex's agents run as: by default the
    /// ones `wire::agents` names, found on the PATH.
    pub claude_command: String,
    pub codex_command: String,
    /// The ACP agent programs this host knows: the built-ins and a person's
    /// own, merged. Which of them it offers is decided as each is needed, by
    /// whether its command is found then. None by default: whoever starts
    /// the daemon names them, so a test never meets the agents installed
    /// on the machine it runs on.
    pub agents: Vec<crate::agents::AgentProgram>,
    /// Environment additions for every provider child.
    pub provider_env: HashMap<String, String>,
    pub agent: settings::AgentSettings,
    /// What the profile's core reads: its deadlines, retry waits and the
    /// tail size, compared and handed to it before each input.
    pub core: daemon_core::Settings,
    /// How long one write on an agent's control connection may take,
    /// waiting for the connection included. Past it the agent is taken to
    /// have stopped reading, and the connection is closed.
    pub ctl_write_ms: i64,
    /// How far a subscription may fall behind its agent's broadcast before
    /// it is closed with Lagged. Read when a runtime opens.
    pub fanout_capacity: usize,
    /// The same for inventory subscriptions.
    pub inventory_capacity: usize,
    /// The bytes this profile's own rows may hold before retention removes
    /// exited agents and trims live ones.
    pub own_budget_bytes: u64,
    /// About how much one trimming round takes from the largest live agent.
    pub retention_chunk_bytes: u64,
    /// How often the retention sweep runs.
    pub retention_interval_ms: i64,
    /// The bytes rows replicated from other hosts may hold.
    pub replica_budget_bytes: u64,
    /// The bytes replica blob files may hold.
    pub replica_blob_budget_bytes: u64,
    /// The folders the host offers new agents first, as its person chose
    /// them (`repositories`).
    pub repositories: Vec<PathBuf>,
    /// How old the host's copy of what a provider offers may grow before
    /// it is asked again.
    pub catalogue_max_age_ms: i64,
    /// How often a copy's provider version is read to see whether it
    /// changed, and how soon a copy that says signed out is asked again.
    pub catalogue_recheck_ms: i64,
    /// Whether Claude and Codex are asked what they offer as the runtime
    /// starts, in the background, so a person opening a new agent finds
    /// the copy there. The daemon does; off by default, so a runtime that
    /// runs no provider (the phone's) and a test never start one unasked.
    pub ask_providers_at_start: bool,
    /// How long one step of the profile's core may take before it is
    /// reported with a dump.
    pub step_budget: daemon_core::StepBudget,
    /// How long one step of an agent's core may take before it asks for a
    /// dump, in microseconds; 0 leaves the agent its own budget.
    pub agent_step_budget_micros: u64,
    /// How long after a dump the profile's core asked for another of the
    /// same kind is held back, and counted in the next; and how often a
    /// check that broke is counted in usage, a step over budget included.
    pub dump_interval_ms: u64,
    /// The same for a dump of a step over its budget, by the kind of input
    /// the step took.
    pub over_budget_dump_interval_ms: u64,
    /// Where the profile's core is stepped by its caller; none gives it a
    /// thread of its own.
    pub cores: Option<crate::Cores>,
    /// The experiments this daemon runs: those switched on when it started.
    /// A change to the switch takes effect at the next start, so nothing
    /// changes this while the daemon runs.
    pub experiments: settings::experiments::Enabled,
    /// The suspension experiment's settings, read while it is off too;
    /// used only while it is on.
    pub suspension: settings::experiments::suspension::Suspension,
    /// wt's home for the workspaces experiment's wt trees; none for wt's own
    /// default, `$WT_HOME` or else `~/.wt`. Read when a profile opens.
    pub wt_home: Option<PathBuf>,
    /// How long a terminal's command must have run for its end, with nobody
    /// watching, to be pushed to the person's phones.
    pub terminal_push_after_ms: u64,
}

/// The bytes of stored rows a profile keeps for the agents this host runs;
/// an agent's directory and blobs go with its row. Basis: a generous multiple
/// of the largest transcripts seen so far, pending measurement against
/// typical sizes.
pub const OWN_BUDGET_BYTES: u64 = 2048 << 20;
/// The bytes of rows replicated from other hosts a runtime keeps. Basis: the
/// bound the old client cache had.
pub const REPLICA_BUDGET_BYTES: u64 = 256 << 20;
/// The bytes of blobs fetched from other hosts a runtime keeps, evicted
/// least recently read first. Basis: twice the row budget, since images
/// dominate what is fetched; to be measured.
pub const REPLICA_BLOB_BUDGET_BYTES: u64 = 512 << 20;

impl Default for Launch {
    fn default() -> Self {
        Self {
            new_agent: settings::NewAgentSettings::default(),
            install_path: std::env::current_exe().unwrap_or_else(|_| PathBuf::from("amux")),
            claude_command: wire::agents::claude().command.to_owned(),
            codex_command: wire::agents::codex().command.to_owned(),
            agents: Vec::new(),
            provider_env: HashMap::new(),
            agent: settings::AgentSettings::default(),
            core: daemon_core::Settings::default(),
            ctl_write_ms: 5_000,
            fanout_capacity: FANOUT_CAPACITY,
            inventory_capacity: 1024,
            own_budget_bytes: OWN_BUDGET_BYTES,
            // A few MiB: a small overrun costs a small trim.
            retention_chunk_bytes: 4 << 20,
            retention_interval_ms: 10 * 60_000,
            replica_budget_bytes: REPLICA_BUDGET_BYTES,
            replica_blob_budget_bytes: REPLICA_BLOB_BUDGET_BYTES,
            repositories: Vec::new(),
            catalogue_max_age_ms: 30 * 60_000,
            catalogue_recheck_ms: 60_000,
            ask_providers_at_start: false,
            step_budget: daemon_core::StepBudget::DAEMON,
            agent_step_budget_micros: 0,
            dump_interval_ms: core_ring::DumpLimit::INTERVAL_MS,
            over_budget_dump_interval_ms: core_ring::DumpLimit::OVER_BUDGET_DAILY_MS,
            cores: None,
            experiments: settings::experiments::Enabled::none(),
            suspension: Default::default(),
            wt_home: None,
            terminal_push_after_ms: crate::terminals::PUSH_AFTER_MS,
        }
    }
}

impl Launch {
    /// The program an agent of `kind` runs as, for Claude and Codex; empty
    /// for an ACP agent, whose program its id names among
    /// [`Self::agents`], and for no kind, which runs none.
    pub fn own_command(&self, kind: Kind) -> &str {
        match kind {
            Kind::Claude => &self.claude_command,
            Kind::Codex => &self.codex_command,
            Kind::Acp | Kind::Unspecified => "",
        }
    }
}

/// The profile's core has stopped, and its store with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("the profile is no longer running")]
pub struct Stopped;

impl From<Stopped> for RegistryError {
    fn from(stopped: Stopped) -> Self {
        RegistryError::Core(stopped.to_string())
    }
}

#[derive(Debug, thiserror::Error)]
pub enum RegistryError {
    #[error("no agent {0}")]
    NotFound(AgentId),
    #[error("an agent with id {0} exists")]
    AlreadyExists(AgentId),
    #[error("agent {0} is live; stop it before resuming it")]
    Live(AgentId),
    /// A wake met an agent that is not suspended.
    #[error("agent {0} is not suspended")]
    NotSuspended(AgentId),
    /// A wake met an agent the daemon is ending.
    #[error("agent {0} is being stopped")]
    Ending(AgentId),
    #[error("an agent id is 16 bytes, not {0}")]
    BadId(usize),
    #[error("a new agent names its provider")]
    NoProvider,
    #[error("the working directory {0} is not a directory on this host")]
    BadFolder(String),
    #[error(
        "starting an agent on {0} needs a folder there: pass cwd as a path on {0}, \
         asking the person which one if you do not know one"
    )]
    NoFarFolder(String),
    #[error("{}", name_words(*.0))]
    BadName(wire::AgentNameProblem),
    /// A name that would be a device's as a file name on Windows (`con`,
    /// `nul`, `com1`…), refused on every host so a name one host takes
    /// works on every other, as the folder of a worktree there.
    #[error(
        "{0:?} cannot name an agent: Windows reads it as a device's name (CON, PRN, AUX, NUL, \
         COM0-9, LPT0-9), so no folder there can be called it"
    )]
    ReservedName(String),
    #[error("another agent on this host is already named {0}; names are unique on a host")]
    NameTaken(String),
    #[error("agent {0} has a parent; only an agent with no parent is pinned")]
    HasParent(AgentId),
    #[error("starting in a new worktree: {0}")]
    Worktree(#[from] git_facts::WorktreeError),
    #[error("{}", attachments::UNREADABLE)]
    UnreadableAttachment,
    /// An ACP agent no built-in and no `[agents.<id>]` entry names.
    #[error(
        "this device knows no agent {0:?}; an agent of your own is added to the config \
         under [agents.{0}]"
    )]
    UnknownAgent(String),
    /// An ACP agent whose command is not found where it is looked for.
    #[error(
        "{name} is not installed on this device: amux runs {command:?} and it is not on \
         the PATH amux starts agents with"
    )]
    AgentNotInstalled { name: String, command: String },
    /// The agent's conversation cannot be reopened by a new process of its
    /// program, so the agent ended for good with its last process.
    #[error("agent {0} cannot reopen its conversation, so it ended for good with its process")]
    Unresumable(AgentId),
    /// The host runs no agents at all, as a phone does; it names itself.
    #[error("{0} runs no agents; start the agent on a host that runs them")]
    RunsNoAgents(String),
    /// A create whose parent this host already sees as exited or deleted:
    /// the child would only be stopped again by the family rule.
    #[error("agent {0} has ended and starts no more agents")]
    ParentEnded(AgentId),
    #[error("agent {0} did not start within the start deadline")]
    StartTimeout(AgentId),
    #[error("agent {0} did not stop within the stop deadline")]
    StopTimeout(AgentId),
    #[error("agent {0}'s previous process still holds its directory")]
    StillLocked(AgentId),
    #[error("agent {0} has no spec to resume from")]
    NoSpec(AgentId),
    #[error("the store: {0}")]
    Store(#[from] StoreError),
    #[error("the agent directory: {0}")]
    Io(#[from] io::Error),
    #[error("ingesting the journal: {0}")]
    Ingest(String),
    /// Refused as the driver said it, such as a worktree that could not be
    /// made.
    #[error("{}", .0.message)]
    Refused(wire::Error),
    #[error("the profile's core: {0}")]
    Core(String),
    /// The agent is a provider subagent, which cannot do this; the words
    /// say why.
    #[error("{0}")]
    Subagent(String),
    /// What an agent asked for a subagent that the subagent's provider or
    /// host cannot give; the words say which.
    #[error("{0}")]
    Delegation(String),
    /// An ACP agent started on a model its session does not take, which
    /// it would drop for its own default; the words list what it takes.
    #[error("{0}")]
    UnknownModel(String),
    /// What an agent asked for a subagent that it may not give: more
    /// authority than its own, or a setting that is the person's to choose.
    #[error("{0}")]
    NotYours(String),
    /// What only an agent starting a subagent may ask, asked by a person;
    /// the words say what instead.
    #[error("{0}")]
    ForAgents(&'static str),
    /// A chat from outside amux that cannot be continued, or a provider
    /// argument amux sets itself; the words say why and what instead.
    #[error("{0}")]
    Continue(String),
}

/// What [`ProfileRuntime::ingest`] committed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ingested {
    /// Journal frames committed while it waited.
    pub frames: u64,
}

/// Why `name`, given to an agent, is refused: the rule every client
/// checks, then the device names no file on Windows can have, which the
/// daemon refuses on every OS.
fn name_refusal(name: &str) -> Result<(), RegistryError> {
    if let Some(problem) = wire::agent_name_problem(name) {
        return Err(RegistryError::BadName(problem));
    }
    if os::fs::reserved_name(name) {
        return Err(RegistryError::ReservedName(name.to_owned()));
    }
    Ok(())
}

/// A refused name, as the daemon's error says it.
fn name_words(problem: wire::AgentNameProblem) -> String {
    match problem {
        wire::AgentNameProblem::Empty => "an agent's name cannot be empty".to_owned(),
        wire::AgentNameProblem::TooLong => {
            format!("an agent's name is at most {} characters", wire::AGENT_NAME_MOST)
        }
        wire::AgentNameProblem::Characters => {
            "an agent's name is lowercase letters, digits and hyphens, starting with a letter or digit"
                .to_owned()
        }
    }
}

impl RegistryError {
    pub fn to_wire(&self) -> wire::Error {
        let code = match self {
            Self::NotFound(_) | Self::NoSpec(_) => ErrorCode::NotFound,
            Self::AlreadyExists(_) | Self::NameTaken(_) => ErrorCode::AlreadyExists,
            Self::Live(_) | Self::NotSuspended(_) | Self::Ending(_) | Self::StillLocked(_) => {
                ErrorCode::FailedPrecondition
            }
            Self::BadId(_)
            | Self::NoProvider
            | Self::BadFolder(_)
            | Self::NoFarFolder(_)
            | Self::BadName(_)
            | Self::ReservedName(_)
            | Self::ForAgents(_)
            | Self::Continue(_)
            | Self::UnknownModel(_) => ErrorCode::InvalidArgument,
            Self::RunsNoAgents(_)
            | Self::UnknownAgent(_)
            | Self::AgentNotInstalled { .. }
            | Self::Unresumable(_)
            | Self::ParentEnded(_)
            | Self::HasParent(_)
            | Self::Subagent(_)
            | Self::Delegation(_)
            | Self::UnreadableAttachment => ErrorCode::FailedPrecondition,
            Self::StartTimeout(_) | Self::StopTimeout(_) => ErrorCode::Aborted,
            Self::Worktree(error) => match error {
                git_facts::WorktreeError::BranchExists(_)
                | git_facts::WorktreeError::DestinationExists(_) => ErrorCode::AlreadyExists,
                git_facts::WorktreeError::NotARepository(_)
                | git_facts::WorktreeError::NoBranch(_)
                | git_facts::WorktreeError::BadBranchName(_) => ErrorCode::FailedPrecondition,
                git_facts::WorktreeError::Git(_) => ErrorCode::Internal,
            },
            Self::NotYours(_) => ErrorCode::PermissionDenied,
            Self::Store(_) | Self::Io(_) | Self::Ingest(_) | Self::Core(_) => ErrorCode::Internal,
            Self::Refused(error) => return error.clone(),
        };
        crate::grpc::wire_error(code, self.to_string())
    }
}

/// What the sweep found, each agent listed once.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SweepReport {
    /// Locked directories whose process answered with a Hello.
    pub live: Vec<AgentId>,
    /// Locked directories whose process did not answer yet; their watcher
    /// keeps trying.
    pub unanswered: Vec<AgentId>,
    /// Rows the sweep found with no process: marked exited once their
    /// journal remainder is ingested.
    pub exited: Vec<AgentId>,
    /// Directories with no row: what a delete left when it stopped between
    /// removing the rows and the directory. Removed.
    pub removed: Vec<AgentId>,
}

/// The read-only half of the sweep, done before activation.
pub struct Looked {
    agents: Vec<(AgentId, Look)>,
    orphans: Vec<AgentId>,
}

enum Look {
    Live(Box<Connected>),
    Unanswered,
    Exited,
    NoDirectory,
}

struct Connected {
    reader: ReadHalf<LocalStream>,
    writer: WriteHalf<LocalStream>,
    /// Closes the whole connection, the reader's half too.
    closer: Closer,
    hello: AgentHello,
    /// The agent process, as the socket names its server: whoever started
    /// it. Pinned while the connection proves which process it is, so its
    /// pid can't be reused under a later kill. None for an agent served
    /// from inside this process, which no kill may end.
    peer: Option<ProcessRef>,
}

/// The daemon's end of an agent's control connection: the write half the
/// core's frames go out on, and what closes the connection outright.
struct Ctl {
    writer: WriteHalf<LocalStream>,
    closer: Closer,
    /// Which connection this is, so a write that overran on it never takes
    /// a later one out of its slot.
    number: u64,
}

/// The number the next control connection takes.
static CONNECTIONS: AtomicU64 = AtomicU64::new(0);

pub struct ProfileRuntime {
    profile: ProfileId,
    /// The installation's generation, carried on this host's entry.
    generation: u64,
    dir: PathBuf,
    clock: Arc<dyn Clock>,
    launch: Mutex<Launch>,
    /// The profile's core thread, which owns the store.
    driver: crate::driver::Driver,
    /// Counts the store's writes, own commits and absorbed replica rows
    /// alike, so a waiter wakes on the write it is waiting for instead of
    /// polling: a message waiting for its acceptance item, a test fencing
    /// a host to an order.
    pub(crate) commits: watch::Sender<u64>,
    /// How many of the jobs a restart waits for are under way: a
    /// workspace being planned, made, started, stopped or removed (a hook
    /// among them), a worktree being made, a resumed agent's spec being
    /// built, an agent's directory being waited on or removed. Cut off by a
    /// restart, a create would end its agent as could not start.
    pub(crate) busy: watch::Sender<usize>,
    /// Journal frames committed since start: what ingest has done, so its
    /// cost per frame can be measured from outside.
    ingested_frames: AtomicU64,
    /// Provider subagent parts ingest skipped: an interpreter wrote a part
    /// naming no subagent of the agent whose journal held it.
    skipped_subagent_parts: AtomicU64,
    pub(crate) push: Arc<dyn PushSender>,
    /// What this host's own entry says of notifications.
    pub(crate) push_key: std::sync::Mutex<Option<Vec<u8>>>,
    /// Held while this host's own entry is read and reported to the core
    /// ([`ProfileRuntime::tell_own_host`]).
    pub(crate) telling_own_host: Mutex<()>,
    /// The outbox drains and the retention sweep.
    pub(crate) background: Mutex<Vec<JoinHandle<()>>>,
    /// The dumps the core asked for that are still being written; none
    /// once the profile stops waiting for them, so no dump starts after. A
    /// crash aborts them, as it does every other task of the run; a
    /// shutdown lets them finish for [`DUMPS_FINISH_WITHIN`].
    pub(crate) core_dumps: Mutex<Option<Vec<JoinHandle<()>>>>,
    /// The dumps this host's agents asked for that were written, by kind:
    /// twenty agents meeting one broken invariant are one bundle in each
    /// interval.
    pub(crate) agent_dumps: Mutex<core_ring::DumpLimit>,
    agents: Mutex<HashMap<AgentId, Arc<AgentHandle>>>,
    pub(crate) retention: watch::Sender<Retention>,
    pub(crate) reports: PathBuf,
    pub(crate) daemon_log: Option<PathBuf>,
    pub(crate) supervisor_log: Option<PathBuf>,
    pub(crate) auto_reports: crate::reports::AutoReports,
    /// The workspaces agents run in: the backends that make, hold, start,
    /// stop and remove them, and the worktrees made without the
    /// workspaces experiment.
    workspaces: Arc<crate::workspaces::Workspaces>,
    pub(crate) me: Weak<ProfileRuntime>,
    /// The network edge, once the profile is in service.
    edge: std::sync::OnceLock<Arc<crate::edge::Edge>>,
    /// The terminals of this host's workspaces, from the first call that
    /// needs them (the terminals experiment's).
    terminals: std::sync::OnceLock<Arc<crate::terminals::Terminals>>,
    /// What the shell keeps of replication; the core keeps the rest.
    pub(crate) replicas: Mutex<crate::replicas::Replicas>,
    /// Replica blob files by last read, indexed at the first sweep.
    pub(crate) replica_blobs: Mutex<Option<store::BlobLru>>,
    /// The host set as the core last published it on the inventory,
    /// watched by what derives from it (onboarding's paired phone).
    pub(crate) hosts: watch::Sender<Vec<wire::HostEntry>>,
    analytics: analytics::Analytics,
    /// Turns ended since the last check-in.
    turns: crate::telemetry::Turns,
    /// What each provider offers on this host.
    offers: crate::offers::Offers,
    /// The installation's onboarding state, which this profile's agents
    /// move.
    onboarding: Arc<crate::onboarding::Onboarding>,
    /// Where a person's model and effort picks are kept.
    remember_pick: spec::PickKeeper,
    /// The person's home and the repository list, as the installation keeps
    /// them.
    pins: crate::repositories::Pins,
    /// Where this host offers to start an agent, as its own entry says.
    folders: crate::repositories::Offered,
}

/// A write waiting for its verdict: its number, and where the verdict
/// goes, or none once no verdict will be reported for the write.
type Waiting = (u64, oneshot::Sender<Option<SendInputResponse>>);

pub(crate) struct AgentHandle {
    dir: PathBuf,
    /// The control connection, while one is open.
    ctl: tokio::sync::Mutex<Option<Ctl>>,
    /// The frames the core asked to write, in its order.
    writes: mpsc::UnboundedSender<CtlFrame>,
    /// Inputs waiting for their verdict on the current connection, by
    /// input id, with the number of the write that waits; dropped when the
    /// connection ends.
    replies: Mutex<HashMap<Vec<u8>, Waiting>>,
    /// The number the next write waiting for a verdict takes.
    next_write: std::sync::atomic::AtomicU64,
    /// Inputs written to the process and not yet answered.
    pub(crate) handed: std::sync::atomic::AtomicUsize,
    /// Dumps waiting for the agent's part, by dump id; dropped when the
    /// connection ends.
    dumps: Mutex<HashMap<Vec<u8>, oneshot::Sender<DumpPart>>>,
    pub(crate) hello: watch::Sender<Option<AgentHello>>,
    /// The process, pinned, once this daemon started it.
    spawned: Mutex<Option<ProcessRef>>,
    /// The process on the other end of the control socket, pinned at the
    /// dial: known for an agent an earlier daemon started too.
    peer: Mutex<Option<ProcessRef>>,
    /// Whether the process this daemon starts is still starting or
    /// running. A new process has not taken its lock yet, so a free lock
    /// says nothing about it until it has exited.
    running: watch::Sender<bool>,
    /// Why the process could not be started, when it could not.
    failure: Mutex<Option<String>>,
    /// Whether a watcher dials the process.
    watching: AtomicBool,
    /// Set once the core recorded the process's exit.
    pub(crate) exited: watch::Sender<bool>,
    tasks: Mutex<Vec<JoinHandle<()>>>,
}

impl AgentHandle {
    /// A handle on `dir`'s process, writing the core's frames in order, at
    /// most `patience` each. `starting` when this daemon is starting the
    /// process.
    fn new(dir: PathBuf, starting: bool, patience: Duration) -> Arc<Self> {
        let (writes, mut frames) = mpsc::unbounded_channel::<CtlFrame>();
        let handle = Arc::new(Self {
            dir,
            ctl: tokio::sync::Mutex::new(None),
            writes,
            replies: Mutex::new(HashMap::new()),
            next_write: std::sync::atomic::AtomicU64::new(0),
            dumps: Mutex::new(HashMap::new()),
            hello: watch::Sender::new(None),
            handed: std::sync::atomic::AtomicUsize::new(0),
            spawned: Mutex::new(None),
            peer: Mutex::new(None),
            running: watch::Sender::new(starting),
            failure: Mutex::new(None),
            watching: AtomicBool::new(false),
            exited: watch::Sender::new(false),
            tasks: Mutex::new(Vec::new()),
        });
        let writer = Arc::downgrade(&handle);
        let task = tokio::spawn(async move {
            while let Some(frame) = frames.recv().await {
                let Some(handle) = writer.upgrade() else {
                    return;
                };
                // A frame that cannot be written is dropped: the core's
                // deadlines cover what it waited for.
                let _ = handle.write_ctl(&frame, patience).await;
            }
        });
        handle.tasks.lock().unwrap().push(task);
        handle
    }

    fn abort(&self) {
        for task in self.tasks.lock().unwrap().drain(..) {
            task.abort();
        }
    }

    /// Waits for the verdict on `input_id`, in place of any write of it
    /// still waiting, which is told it will get none: the number of this
    /// write.
    pub(crate) fn expect_reply(
        &self,
        input_id: Vec<u8>,
        reply: oneshot::Sender<Option<SendInputResponse>>,
    ) -> u64 {
        let write = self.next_write.fetch_add(1, Ordering::SeqCst);
        let replaced = self
            .replies
            .lock()
            .unwrap()
            .insert(input_id, (write, reply));
        if let Some((_, replaced)) = replaced {
            let _ = replaced.send(None);
        }
        write
    }

    /// Tells the write waiting for the verdict on `input_id` that it will
    /// get none.
    fn give_up_reply(&self, input_id: &[u8]) {
        let waiting = self.replies.lock().unwrap().remove(input_id);
        if let Some((_, waiting)) = waiting {
            let _ = waiting.send(None);
        }
    }

    /// Stops waiting for the verdict on `write`, unless a later write of
    /// the same input took its place.
    pub(crate) fn forget_reply(&self, input_id: &[u8], write: u64) {
        let mut replies = self.replies.lock().unwrap();
        if replies
            .get(input_id)
            .is_some_and(|(waiting, _)| *waiting == write)
        {
            replies.remove(input_id);
        }
    }

    pub(crate) fn expect_dump(&self, dump_id: Vec<u8>, part: oneshot::Sender<DumpPart>) {
        self.dumps.lock().unwrap().insert(dump_id, part);
    }

    pub(crate) fn forget_dump(&self, dump_id: &[u8]) {
        self.dumps.lock().unwrap().remove(dump_id);
    }

    /// Writes one frame on the control connection, waiting for the
    /// connection and the write together at most `patience`, so an agent
    /// that stopped reading never holds a caller. A write that overruns may
    /// have sent part of its frame and the agent is not reading anyway: the
    /// connection is closed outright, both halves, so the watcher's read
    /// ends and it dials the agent again, and an agent that reads again
    /// sees the daemon go away and takes the next connection. (Shutting
    /// down the write half alone would leave the read half holding the
    /// connection open, and on Windows a pipe's shutdown is nothing at all.)
    pub(crate) async fn write_ctl(&self, frame: &CtlFrame, patience: Duration) -> Sent {
        let mut written_on = None;
        let written = tokio::time::timeout(patience, async {
            match self.ctl.lock().await.as_mut() {
                None => Sent::NoConnection,
                Some(ctl) => {
                    written_on = Some((ctl.number, ctl.closer.clone()));
                    match agent_dir::write_frame(&mut ctl.writer, frame).await {
                        Ok(()) => Sent::Written,
                        Err(_) => Sent::Failed,
                    }
                }
            }
        })
        .await;
        match written {
            Ok(sent) => sent,
            Err(_) => {
                // The connection the write overran on is closed. One that
                // was still waiting for the connection leaves it to the
                // writer ahead of it, which overran too.
                if let Some((number, closer)) = written_on {
                    closer.close();
                    if let Ok(mut ctl) = self.ctl.try_lock()
                        && ctl.as_ref().is_some_and(|ctl| ctl.number == number)
                    {
                        ctl.take();
                    }
                }
                Sent::Failed
            }
        }
    }
}

/// What a write on an agent's control connection came to.
pub(crate) enum Sent {
    Written,
    /// No connection is open now.
    NoConnection,
    /// The write failed or overran; the frame may or may not have arrived.
    Failed,
}

impl Drop for ProfileRuntime {
    fn drop(&mut self) {
        for handle in self.agents.get_mut().unwrap().values() {
            handle.abort();
        }
        for task in self.background.get_mut().unwrap().drain(..) {
            task.abort();
        }
    }
}

/// What a profile runtime is made of.
pub struct Profile {
    pub profile: ProfileId,
    /// The installation's generation as of this run.
    pub generation: u64,
    /// The machine has booted since the daemon before this one started.
    pub rebooted: bool,
    /// The profile's directory.
    pub dir: PathBuf,
    /// The profile's store, open.
    pub store: Sqlite,
    pub launch: Launch,
    pub clock: Arc<dyn Clock>,
    pub push: Arc<dyn PushSender>,
    /// Where dumps are written: the installation's reports directory.
    pub reports: PathBuf,
    /// The daemon's own log, which a dump includes.
    pub daemon_log: Option<PathBuf>,
    /// Its supervisor's log, which a dump includes too, when it has one.
    pub supervisor_log: Option<PathBuf>,
    /// Where the profile records product analytics.
    pub analytics: analytics::Analytics,
    /// Whether the dumps a check asks for are sent to the account service.
    pub auto_reports: crate::reports::AutoReports,
    /// The workspaces agents run in, and what makes the worktree an agent
    /// asked to start in a new one starts in.
    pub(crate) workspaces: Arc<crate::workspaces::Workspaces>,
    /// The installation's onboarding state.
    pub(crate) onboarding: Arc<crate::onboarding::Onboarding>,
    /// Where a person's model and effort picks are kept.
    pub(crate) remember_pick: spec::PickKeeper,
    /// The person's home and the repository list.
    pub(crate) pins: crate::repositories::Pins,
}

impl ProfileRuntime {
    /// A runtime over an opened profile, its core thread started over the
    /// profile's store.
    pub fn open(profile: Profile) -> Arc<Self> {
        let Profile {
            profile,
            generation,
            rebooted,
            dir,
            store,
            launch,
            clock,
            push,
            reports,
            daemon_log,
            supervisor_log,
            analytics,
            auto_reports,
            workspaces,
            onboarding,
            remember_pick,
            pins,
        } = profile;
        let offers = crate::offers::Offers::load(&dir, &launch);
        let suspension = launch.experiments.is_on(&settings::experiments::SUSPENSION);
        let options = daemon_core::StartOptions {
            generation,
            agents: dir.join(AGENTS),
            replicas: dir.join(crate::install::REPLICAS),
            budget: launch.step_budget,
            workspaces: launch.experiments.is_on(&settings::experiments::WORKSPACES),
            suspension,
            reviews: launch.experiments.is_on(&settings::experiments::REVIEWS),
            rebooted,
        };
        let mut core = None;
        let runtime = Arc::new_cyclic(|me| Self {
            profile,
            generation,
            clock,
            driver: {
                let (driver, thread) = crate::driver::Driver::new(
                    me.clone(),
                    store,
                    dir.clone(),
                    options,
                    (launch.dump_interval_ms, launch.over_budget_dump_interval_ms),
                    launch.cores.clone(),
                );
                core = Some(thread);
                driver
            },
            commits: watch::Sender::new(0),
            busy: watch::Sender::new(0),
            ingested_frames: AtomicU64::new(0),
            skipped_subagent_parts: AtomicU64::new(0),
            push,
            push_key: std::sync::Mutex::new(None),
            telling_own_host: Mutex::new(()),
            background: Mutex::new(Vec::new()),
            core_dumps: Mutex::new(Some(Vec::new())),
            agent_dumps: Mutex::new(core_ring::DumpLimit::default()),
            launch: Mutex::new(launch),
            agents: Mutex::new(HashMap::new()),
            retention: watch::Sender::new(Retention::default()),
            reports,
            daemon_log,
            supervisor_log,
            auto_reports,
            workspaces,
            me: me.clone(),
            edge: std::sync::OnceLock::new(),
            terminals: std::sync::OnceLock::new(),
            replicas: Mutex::new(crate::replicas::Replicas::default()),
            replica_blobs: Mutex::new(None),
            hosts: watch::Sender::new(Vec::new()),
            offers,
            dir,
            analytics,
            turns: crate::telemetry::Turns::default(),
            onboarding,
            remember_pick,
            pins,
            folders: crate::repositories::Offered::default(),
        });
        core.expect("built with the runtime").start(&runtime.driver);
        runtime.tell_own_host();
        runtime.refresh_folders();
        runtime.refresh_folders_now_and_then();
        runtime.refresh_agents();
        runtime
    }

    /// Starts the profile's network edge: its identity and trust, and the
    /// listeners and links the options ask for. Once per runtime.
    pub async fn start_edge(
        self: &Arc<Self>,
        options: &crate::edge::EdgeOptions,
    ) -> Result<Arc<crate::edge::Edge>, crate::edge::EdgeError> {
        if let Some(edge) = self.edge.get() {
            return Ok(edge.clone());
        }
        let edge = crate::edge::Edge::start(self, options).await?;
        let started = self.edge.get_or_init(|| edge.clone());
        if Arc::ptr_eq(started, &edge) {
            edge.begin(options).await;
        }
        self.tell_own_host();
        Ok(started.clone())
    }

    /// The profile's network edge, once started.
    pub fn edge(&self) -> Option<Arc<crate::edge::Edge>> {
        self.edge.get().cloned()
    }

    /// Tells the core the daemon is on its way out: under the suspension
    /// experiment it records no more exits, and the next start's sweep
    /// decides each agent that ends meanwhile.
    pub async fn stopping(&self) {
        self.driver().feed(daemon_core::Input::Stopping).await;
    }

    /// Closes the edge's links with `reason` and stops serving the network.
    pub async fn stop_edge(&self, reason: wire::LinkCloseReason) {
        self.stop_replication();
        if let Some(edge) = self.edge.get() {
            edge.stop(reason).await;
        }
    }

    pub fn profile(&self) -> ProfileId {
        self.profile
    }

    /// Where this profile records product analytics.
    pub(crate) fn onboarding(&self) -> &crate::onboarding::Onboarding {
        &self.onboarding
    }

    /// The person's home, where Claude Code's and Codex's history is read.
    pub(crate) fn home(&self) -> Option<&Path> {
        self.pins.home()
    }

    pub fn analytics(&self) -> &analytics::Analytics {
        &self.analytics
    }

    pub(crate) fn take_turns(&self) -> analytics::Counts<analytics::Kind> {
        self.turns.take()
    }

    /// The profile's host id, the one its peers know it by: its own id.
    pub fn host(&self) -> Uuid {
        self.profile
    }

    /// The installation's generation as of this run's start.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Wakes on every item write to the store: an own commit or a replica
    /// absorb, catch-up or live. Markers, agent rows, deliveries,
    /// notifications and the retention sweeps do not wake it. A waiter
    /// reads the store after each change; the count itself only orders
    /// them.
    pub fn committed(&self) -> watch::Receiver<u64> {
        self.commits.subscribe()
    }

    /// Notes one write to the store for [`ProfileRuntime::committed`].
    pub(crate) fn wrote(&self) {
        self.commits.send_modify(|writes| *writes += 1);
    }

    /// How many journal frames ingest has committed since this runtime
    /// started.
    pub fn ingested_frames(&self) -> u64 {
        self.ingested_frames.load(Ordering::Acquire)
    }

    /// How many provider subagent parts ingest skipped since this runtime
    /// started, for parts naming no subagent of the agent that wrote them.
    pub fn skipped_subagent_parts(&self) -> u64 {
        self.skipped_subagent_parts.load(Ordering::Relaxed)
    }

    /// The profile's core, from the shell's side.
    /// Whether this daemon runs the workspaces experiment: switched on as
    /// it started.
    pub(crate) fn workspaces_on(&self) -> bool {
        self.launch()
            .experiments
            .is_on(&settings::experiments::WORKSPACES)
    }

    /// The backends of the workspaces agents run in.
    pub(crate) fn workspaces(&self) -> &Arc<crate::workspaces::Workspaces> {
        &self.workspaces
    }

    pub(crate) fn driver(&self) -> &crate::driver::Driver {
        &self.driver
    }

    /// Resolves once the profile's core is gone and its store closed,
    /// which can be after the last handle on the runtime is let go: a
    /// handle let go on the core thread mid-step closes the store when the
    /// step ends, and a store closing checkpoints its WAL into its file.
    pub fn closed(&self) -> impl Future<Output = ()> + Send + 'static {
        self.driver.closed()
    }

    /// Reads the store on the core thread, between steps: one point in the
    /// order of the core's writes.
    pub async fn read_store<T: Send + 'static>(
        &self,
        read: impl FnOnce(&Sqlite) -> T + Send + 'static,
    ) -> Result<T, Stopped> {
        self.driver.read(read).await.ok_or(Stopped)
    }

    /// Reads rows on the core thread, as [`ProfileRuntime::read_store`]
    /// does; once the core has stopped the store reads as closed.
    pub(crate) async fn read_rows<T: Send + 'static>(
        &self,
        read: impl FnOnce(&Sqlite) -> Result<T, StoreError> + Send + 'static,
    ) -> Result<T, StoreError> {
        self.read_store(read)
            .await
            .unwrap_or(Err(StoreError::Closed))
    }

    /// Replaces what the next spawn or resume starts with.
    pub fn set_launch(&self, launch: Launch) {
        *self.launch.lock().unwrap() = launch;
    }

    pub fn launch(&self) -> Launch {
        self.launch.lock().unwrap().clone()
    }

    /// The settings the profile's core reads, without the rest of
    /// [`Launch`].
    pub(crate) fn core_settings(&self) -> daemon_core::Settings {
        self.launch.lock().unwrap().core
    }

    /// The profile's directory.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub(crate) fn offers(&self) -> &crate::offers::Offers {
        &self.offers
    }

    /// This profile's terminals: their folders swept, and the running ones
    /// dialled, on the first call.
    pub(crate) fn terminals(&self) -> Arc<crate::terminals::Terminals> {
        self.terminals
            .get_or_init(|| {
                let (finished, heard) = tokio::sync::mpsc::unbounded_channel();
                tokio::spawn(crate::terminals::push_finished(self.me.clone(), heard));
                crate::terminals::Terminals::start(
                    &self.dir,
                    self.launch().install_path.clone(),
                    Duration::from_millis(self.launch().terminal_push_after_ms),
                    finished,
                )
            })
            .clone()
    }

    /// This profile's terminals, if anything has needed them yet.
    pub(crate) fn terminals_started(&self) -> Option<Arc<crate::terminals::Terminals>> {
        self.terminals.get().cloned()
    }

    pub fn agent_dir(&self, id: AgentId) -> PathBuf {
        self.dir.join(AGENTS).join(id.to_string())
    }

    pub(crate) fn me(&self) -> Weak<Self> {
        self.me.clone()
    }

    pub(crate) fn clock(&self) -> &Arc<dyn Clock> {
        &self.clock
    }

    pub(crate) fn clock_now(&self) -> i64 {
        self.clock.now_ms()
    }

    pub(crate) fn handle(&self, id: AgentId) -> Option<Arc<AgentHandle>> {
        self.agents.lock().unwrap().get(&id).cloned()
    }

    pub(crate) fn key(&self, id: AgentId) -> AgentKey {
        AgentKey::new(self.host().as_bytes().to_vec(), id.as_bytes().to_vec())
    }

    /// The inventory row for an agent.
    pub async fn agent(&self, id: AgentId) -> Result<Agent, RegistryError> {
        let key = self.key(id);
        let row = self
            .read_rows(move |store| store.agent(&key))
            .await?
            .ok_or(RegistryError::NotFound(id))?;
        Ok(to_wire(&row))
    }

    /// Own agents whose process this runtime is connected to or waiting on.
    pub fn live(&self) -> Vec<AgentId> {
        self.agents.lock().unwrap().keys().copied().collect()
    }

    /// The Hello of an agent's current connection, once it has one.
    pub fn hello(&self, id: AgentId) -> Option<AgentHello> {
        let handle = self.agents.lock().unwrap().get(&id).cloned()?;
        handle.hello.borrow().clone()
    }

    /// Marks a live agent as leaving: it refused an input as exiting, so a
    /// resume waits for its lock instead of refusing it as live.
    pub fn mark_exiting(&self, id: AgentId) {
        self.driver().post(daemon_core::Input::Exiting {
            agent: core_agent(id),
        });
    }

    /// Hands a registry call to the core and waits for its answer: the
    /// agent's row, or nothing, as a delete answers.
    async fn registry(
        &self,
        id: AgentId,
        request: ClientRequest,
    ) -> Result<Option<Agent>, RegistryError> {
        let mut answers = self.driver().call(Ask::Ready(request), 1).await;
        let answered = match answers.next().await {
            Some(Delivered::Answer(Response::Agent(agent))) => Some(*agent),
            Some(Delivered::Answer(other)) => {
                return Err(RegistryError::Core(format!(
                    "a registry call was answered with {other:?}"
                )));
            }
            Some(Delivered::End(Status::Ok)) => return Ok(None),
            Some(Delivered::End(Status::Failed(error))) => return Err(registry_error(id, error)),
            None => {
                return Err(RegistryError::Core(
                    "the profile is no longer running".into(),
                ));
            }
        };
        // Its end follows its answer at once; taken, so letting the call go
        // tells the core nothing.
        let _ = answers.next().await;
        Ok(answered)
    }

    /// Tells the core that `caller` is calling on one of this host's
    /// agents, `id`, before the node passes on what it asks (a message,
    /// input or a resume): when the caller is the agent's parent, the
    /// agent's row records the incarnation the caller's host stated, which
    /// the agent's reports are for. A person states nothing.
    pub(crate) async fn heard_from(
        &self,
        id: AgentId,
        caller: &crate::api::Caller,
    ) -> Result<(), RegistryError> {
        let crate::api::Caller::Agent {
            agent, incarnation, ..
        } = caller
        else {
            return Ok(());
        };
        let request = ClientRequest::HeardFromCaller {
            agent: core_agent(id),
            caller: (
                daemon_core::HostId(agent.host.into_bytes()),
                core_agent(agent.agent),
            ),
            incarnation: *incarnation,
        };
        self.registry(id, request).await.map(|_| ())
    }

    /// A registry call answered with the agent's row.
    async fn registry_row(
        &self,
        id: AgentId,
        request: ClientRequest,
    ) -> Result<Agent, RegistryError> {
        self.registry(id, request)
            .await?
            .ok_or_else(|| RegistryError::Core("a registry call was answered with no row".into()))
    }

    // --- spawn and resume ------------------------------------------------

    /// Creates an agent on this host for `caller`: its row, its directory
    /// and `spec.1`, its tools socket, and its process. The parent is the
    /// calling agent, unless it asks for an agent with none, and a person's
    /// agent has none, so no request can name another. One of this host's
    /// agents that names no folder starts its child where it works itself; an agent of another host has no folder
    /// here to start from, so it must name one. A host that runs no agents
    /// refuses every create, and the kind is this host's own word, from the
    /// provider. A create for an agent that has already exited, or is
    /// gone, is refused by the family rule as the row is written. Returns
    /// once the process has sent its Hello, or has already exited.
    pub(crate) async fn create(
        &self,
        request: wire::CreateAgentRequest,
        caller: &crate::api::Caller,
    ) -> Result<Agent, RegistryError> {
        self.make(request, caller, None).await
    }

    /// [`Self::create`], and the chats setup brings in (`waiting`): such an
    /// agent shows its chat so far and starts no process until written to.
    async fn make(
        &self,
        request: wire::CreateAgentRequest,
        caller: &crate::api::Caller,
        waiting: Option<daemon_core::Waiting>,
    ) -> Result<Agent, RegistryError> {
        use crate::api::Caller;
        let id = match request.agent_id.len() {
            0 => Uuid::new_v4(),
            16 => Uuid::from_slice(&request.agent_id).expect("sixteen bytes"),
            n => return Err(RegistryError::BadId(n)),
        };
        let by = match caller {
            Caller::Person { .. } => None,
            Caller::Agent { agent, .. } => Some(*agent),
        };
        let works_here = match by {
            None => None,
            Some(agent) if agent.host == self.host() => Some(agent.agent),
            Some(_) => {
                if request.folder.is_empty() {
                    let here = self
                        .edge()
                        .map_or_else(|| format!("host {}", self.host()), |edge| edge.host_name());
                    return Err(RegistryError::NoFarFolder(here));
                }
                None
            }
        };
        // What an agent may not name is refused as its own, before whether
        // this host runs what it named.
        if matches!(caller, Caller::Agent { .. }) {
            crate::delegation::only_picks(&request)?;
        }
        let kind = self.provider_kind(&request.provider)?;
        let mut request = request;
        // An ACP agent's model as its session names it, a person's start
        // and an agent's alike.
        self.name_acp_model(kind, &mut request).await?;
        // What an agent asked for the agent it starts, settled against its own
        // row and this host's offers ([`crate::delegation`]).
        let delegated = match caller {
            Caller::Agent {
                agent,
                provider,
                permission,
                ..
            } => {
                let parent = crate::delegation::Parent {
                    provider,
                    permission: permission.as_deref(),
                };
                Some(self.delegate(&mut request, *agent, parent).await?)
            }
            Caller::Person { .. } => {
                person_picks(&request)?;
                None
            }
        };
        if let Some(reserved) =
            wire::agents::reserved_provider_arg(&request.provider, &request.args)
        {
            return Err(RegistryError::Continue(reserved.words()));
        }
        if !request.args.is_empty() && kind == Kind::Acp {
            return Err(RegistryError::ForAgents(
                "an ACP agent takes no arguments here: its command and arguments are in the \
                 host's config, under [agents.<id>]",
            ));
        }
        let provider = request.provider.clone();
        let asked = request.settings().clone();
        // The model and effort an agent picks for one it starts are never
        // kept as the person's.
        let picked = match delegated {
            Some(_) => None,
            None => spec::picked_at_creation(
                kind,
                &provider,
                &asked,
                request.remember_model,
                request.remember_effort,
            ),
        };
        // The host's copy of what the provider offers, which says which
        // efforts a remembered model takes.
        let offered = self.offers().offered(&provider);
        let filled = spec::with_remembered(
            &provider,
            &asked,
            &request.args,
            &self.launch().new_agent,
            offered.as_ref(),
        );
        let resolved = spec::resolve(kind, &provider, &filled, &request.args);
        let bootstrap = request
            .initial_prompt
            .map(|prompt| spec::prompt_bootstrap(prompt, caller.sender()))
            .transpose()?;
        let mut folder = request.folder;
        if folder.is_empty()
            && let Some(caller) = works_here
        {
            // One of this host's agents starting another here starts it
            // where it works itself.
            folder = self
                .agent(caller)
                .await
                .map(|parent| parent.folder)
                .unwrap_or_default();
        }
        let folder = this_hosts_folder(&folder, std::env::home_dir().as_deref())?;
        let continued = match request.continue_from.take() {
            Some(chat) => Some(self.continued(&provider, &folder, chat).await?),
            None => None,
        };
        let (parent, started_by) = match by {
            Some(agent) if request.top_level => (None, Some(agent)),
            parent => (parent, None),
        };
        // The calling agent is the parent: the incarnation its host stated
        // is the one the child first hears from.
        let parent_incarnation = match parent {
            Some(_) => caller.incarnation().unwrap_or(0),
            None => 0,
        };
        let named = |agent: crate::api::CallingAgent| AgentRef {
            host_id: agent.host.as_bytes().to_vec(),
            agent_id: agent.agent.as_bytes().to_vec(),
        };
        let parent = parent.map(named);

        let given = request.name.filter(|name| !name.is_empty());
        let given_name = given.is_some();
        if let Some(name) = given.as_deref() {
            name_refusal(name)?;
        }
        let workspaces = self.workspaces_on();
        // A new workspace's name, given or not, is no branch the repository
        // has, with the workspaces experiment; the plan checks the rest.
        let branches = match given {
            Some(_) if !(workspaces && request.new_workspace) => Default::default(),
            _ => crate::names::branch_names(Path::new(&folder)).await,
        };
        // The workspace an agent in an existing folder joins.
        let workspace = if workspaces && !request.new_workspace {
            let backends = self.workspaces.clone();
            let folder = folder.clone();
            tokio::task::spawn_blocking(move || backends.resolve(&folder))
                .await
                .ok()
        } else {
            None
        };

        let launch = self.launch();
        let spec = spec::build(
            &launch,
            spec::Incarnation {
                agent_id: id.as_bytes(),
                kind,
                folder: &folder,
                name: "",
                parent,
                resolved: &resolved,
                created_at_ms: 0,
                incarnation: 1,
                bootstrap,
                base_branch: None,
                fork: delegated
                    .as_ref()
                    .and_then(|(_, fork)| fork.clone())
                    .or(continued),
            },
        )?;
        let recent = crate::plain_paths::canonical(Path::new(&folder))
            .ok()
            .and_then(|path| path.to_str().map(str::to_owned));
        let mut spec = spec;
        spec.checkout = {
            let folder = PathBuf::from(&folder);
            tokio::task::spawn_blocking(move || git_facts::checkout(&folder))
                .await
                .ok()
                .flatten()
                .map(crate::repositories::to_wire)
        };
        let create = daemon_core::Create {
            agent: core_agent(id),
            folder,
            given,
            branches: branches.into_iter().collect(),
            new_workspace: request.new_workspace,
            workspace,
            recent,
            spec,
            parent_incarnation,
            started_by: started_by.map(named),
            waiting,
        };
        // A waiting agent starts no process, so nothing writes its spec but
        // this: kept for the first resume to carry on from, with what the
        // core decides filled in as the core fills it for a process.
        let mut kept = create.waiting.as_ref().map(|_| create.spec.clone());
        let mut created = self
            .registry_row(id, ClientRequest::CreateAgent(Box::new(create)))
            .await?;
        if let Some(spec) = kept.as_mut() {
            spec.name.clone_from(&created.name);
            spec.name_given = given_name;
            spec.folder.clone_from(&created.folder);
            spec.incarnation = 1;
            spec.created_at_ms = created.created_at_ms;
            let dir = self.agent_dir(id);
            private_dir(&dir)?;
            spec::write(&dir, spec)?;
            self.write_history(id, &dir).await;
        }
        if let Some(picked) = picked {
            self.remember_pick(picked).await;
        }
        // The provider has not said how it runs yet, so the answer says
        // what the start resolved to; the row takes the provider's own
        // word from its first snapshot.
        if let Some((fitted, _)) = delegated
            && created.status().settings.is_none()
        {
            let mut settings = fitted.settings;
            settings.model = filled.model.clone().or(settings.model);
            settings.effort = filled.effort.clone().or(settings.effort);
            created.status_mut().settings = Some(settings);
        }
        Ok(created)
    }

    /// Keeps a person's model or effort as what this host's later agents
    /// of that kind start with. Failing to keep it costs nothing but the
    /// memory, so it is only logged.
    pub(crate) async fn remember_pick(&self, picked: spec::Picked) {
        let remember = self.remember_pick.clone();
        let kept = tokio::task::spawn_blocking(move || remember.keep(picked)).await;
        if let Err(error) = kept {
            tracing::warn!(%error, "keeping a new agent default");
        }
    }

    /// Where this host offers to start an agent, as its own entry says.
    pub(crate) fn folders(&self) -> Vec<wire::Folder> {
        self.folders.get()
    }

    /// Works out again where this host offers to start an agent, off the
    /// async workers, and tells the core its own entry when that moved.
    pub(crate) fn refresh_folders(self: &Arc<Self>) {
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            return;
        };
        // Numbered as it is asked for, after whatever change asked for it,
        // so the latest-numbered refresh reads the latest settings.
        let number = self.folders.ask();
        let runtime = Arc::downgrade(self);
        handle.spawn(async move {
            let Some(held) = runtime.upgrade() else {
                return;
            };
            let pinned = held.launch().repositories;
            let home = held.pins.home().map(Path::to_owned);
            let workspaces = held.workspaces().clone();
            let recent = held
                .driver()
                .read(|store| store.recent_directories())
                .await
                .and_then(|read| {
                    read.inspect_err(
                        |error| tracing::warn!(%error, "cannot read the recent directories"),
                    )
                    .ok()
                })
                .unwrap_or_default();
            drop(held);
            let Ok(folders) = tokio::task::spawn_blocking(move || {
                let history = home
                    .map(|home| crate::suggestions::suggest(&home, std::time::SystemTime::now()))
                    .unwrap_or_default();
                crate::repositories::folders(&pinned, &recent, history, |path| {
                    workspaces.made_by_amux(path)
                })
            })
            .await
            else {
                return;
            };
            let Some(runtime) = runtime.upgrade() else {
                return;
            };
            if runtime.folders.found(number, folders) {
                runtime.tell_own_host();
            }
        });
    }

    /// Looks again every few minutes, for where Claude Code and Codex ran
    /// outside amux and for folders that went, while the runtime lives.
    fn refresh_folders_now_and_then(self: &Arc<Self>) {
        const EVERY: std::time::Duration = std::time::Duration::from_secs(10 * 60);
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let runtime = Arc::downgrade(self);
        handle.spawn(async move {
            let mut ticks = tokio::time::interval_at(tokio::time::Instant::now() + EVERY, EVERY);
            loop {
                ticks.tick().await;
                let Some(runtime) = runtime.upgrade() else {
                    return;
                };
                runtime.refresh_folders();
            }
        });
    }

    /// Pins a folder among this host's repositories, or unpins it; the
    /// installation applies the list to every profile, whose entries then
    /// say it.
    pub async fn pin_folder(
        &self,
        path: &str,
        pinned: bool,
    ) -> Result<(), crate::host_settings::SettingsError> {
        let pins = self.pins.clone();
        let path = path.to_owned();
        tokio::task::spawn_blocking(move || pins.pin(&path, pinned))
            .await
            .map_err(|error| crate::host_settings::SettingsError::Invalid(error.to_string()))?
    }

    /// Takes a folder off the recent ones this host offers, until an agent
    /// starts there again; the host's entry then says so.
    pub async fn remove_folder(&self, path: String) {
        let request = ClientRequest::RemoveFolder { path };
        let mut answers = self.driver().call(Ask::Ready(request), 1).await;
        let _ = answers.next().await;
    }

    /// Gives a waiting agent's chat the turns it had outside amux, by
    /// running `amux internal history` on its directory: only the agent
    /// side reads a provider's conversations. The copy is whole without
    /// them, so a failure is logged and the agent still waits.
    async fn write_history(&self, id: AgentId, dir: &Path) {
        let launch = self.launch();
        let helper = tokio::process::Command::new(&launch.install_path)
            .args(["internal", "history"])
            .arg(dir)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true)
            .output();
        let deadline = std::time::Duration::from_millis(launch.core.start_deadline_ms);
        let failed = match tokio::time::timeout(deadline, helper).await {
            Ok(Ok(output)) if output.status.success() => None,
            Ok(Ok(output)) => Some(String::from_utf8_lossy(&output.stderr).trim().to_owned()),
            Ok(Err(error)) => Some(error.to_string()),
            Err(_) => Some(format!(
                "took longer than {}ms",
                launch.core.start_deadline_ms
            )),
        };
        if let Some(error) = failed {
            tracing::warn!(agent = %id, error, "reading a continued chat's history");
        }
        if let Err(error) = self.ingest(id).await {
            tracing::warn!(agent = %id, %error, "filing a continued chat's history");
        }
    }

    /// Counts the recent chats started outside amux, by repository, in the
    /// background: setup's "Bring in 7 recent chats".
    pub(crate) fn look_for_recent_chats(self: &Arc<Self>) {
        let Some(home) = self.home().map(Path::to_owned) else {
            return;
        };
        let runtime = Arc::downgrade(self);
        tokio::task::spawn_blocking(move || {
            let chats = crate::outside::recent(&home, std::time::SystemTime::now());
            let counts = crate::outside::by_repository(&chats);
            if let Some(runtime) = runtime.upgrade() {
                runtime.onboarding.found(runtime.profile, counts);
            }
        });
    }

    /// Brings in the most recent chats started outside amux in the
    /// repositories the person kept, each as a stopped agent that continues
    /// a copy once written to. Run once, when setup's Repositories step is
    /// confirmed with the box ticked; one that fails is logged and skipped.
    pub(crate) async fn bring_in_recent_chats(self: Arc<Self>) {
        let Some(home) = self.home().map(Path::to_owned) else {
            return;
        };
        let kept = self.launch().repositories;
        let chats = tokio::task::spawn_blocking(move || {
            let kept: HashSet<PathBuf> = kept
                .iter()
                .filter_map(|folder| crate::plain_paths::canonical(folder).ok())
                .collect();
            crate::outside::recent(&home, std::time::SystemTime::now())
                .into_iter()
                .filter(|chat| kept.contains(&chat.repository()))
                .take(crate::outside::IMPORT_LIMIT)
                .map(|chat| (crate::outside::title(&home, &chat), chat))
                .collect::<Vec<_>>()
        })
        .await
        .unwrap_or_default();
        let person = crate::api::Caller::person_here(analytics::Client::Other);
        for (title, chat) in chats {
            let since = chat.last_active.duration_since(std::time::UNIX_EPOCH);
            let waiting = daemon_core::Waiting {
                since_ms: since
                    .ok()
                    .and_then(|since| i64::try_from(since.as_millis()).ok())
                    .unwrap_or_else(|| self.clock_now()),
                title: Some(title).filter(|title| !title.is_empty()),
            };
            let session = chat.session;
            let request = wire::CreateAgentRequest {
                provider: chat.provider.to_owned(),
                folder: chat.folder.to_string_lossy().into_owned(),
                continue_from: Some(ContinueFrom::Session(session.clone())),
                ..Default::default()
            };
            if let Err(error) = self.make(request, &person, Some(waiting)).await {
                tracing::warn!(%error, session, "bringing in a recent chat");
            }
        }
    }

    /// The conversation a person's continued agent copies. Claude and Codex
    /// fork any chat; an ACP agent only when it offers `session/fork`, which
    /// its process says as it starts, so one that cannot refuses it there.
    async fn continued(
        &self,
        provider: &str,
        folder: &str,
        chat: ContinueFrom,
    ) -> Result<wire::ForkFrom, RegistryError> {
        let session = match chat {
            ContinueFrom::Session(session) if session.trim().is_empty() => {
                return Err(RegistryError::Continue(
                    "continuing a chat names its session".to_owned(),
                ));
            }
            ContinueFrom::Session(session) => session,
            ContinueFrom::NewestSession(_) => {
                let home = self.home().map(Path::to_owned);
                let (of, within) = (provider.to_owned(), PathBuf::from(folder));
                tokio::task::spawn_blocking(move || crate::outside::newest_in(&home?, &of, &within))
                    .await
                    .ok()
                    .flatten()
                    .ok_or_else(|| {
                        RegistryError::Continue(format!(
                            "no {} chat from outside amux to continue in {folder}",
                            wire::agents::name_or_id(provider)
                        ))
                    })?
            }
        };
        Ok(wire::ForkFrom {
            session,
            folder: folder.to_owned(),
            outside: true,
        })
    }

    /// An agent's unsent draft, as this machine's clients last saved it.
    pub async fn draft(&self, agent_id: &[u8]) -> wire::Draft {
        let request = ClientRequest::GetDraft {
            agent_id: agent_id.to_vec(),
        };
        let mut answers = self.driver().call(Ask::Ready(request), 1).await;
        match answers.next().await {
            Some(Delivered::Answer(Response::Draft(draft))) => draft,
            _ => wire::Draft::default(),
        }
    }

    /// Keeps an agent's unsent draft for this machine's clients; an empty
    /// one forgets it.
    pub async fn update_draft(&self, agent_id: &[u8], draft: &wire::Draft) {
        let request = ClientRequest::UpdateDraft {
            agent_id: agent_id.to_vec(),
            draft: draft.clone(),
        };
        let mut answers = self.driver().call(Ask::Ready(request), 1).await;
        let _ = answers.next().await;
    }

    /// Whether this host runs agents at all: a phone does not.
    pub(crate) fn runs_agents(&self) -> bool {
        self.edge().is_none_or(|edge| edge.runs_agents())
    }

    /// The kind a new agent of `provider` runs as on this host: Claude
    /// as Claude, Codex as Codex, and an ACP agent the config names as ACP.
    /// Refused, in words naming this host, by a host that runs no agents,
    /// and for a provider this host does not know.
    fn provider_kind(&self, provider: &str) -> Result<Kind, RegistryError> {
        if let Some(edge) = self.edge()
            && !edge.runs_agents()
        {
            return Err(RegistryError::RunsNoAgents(edge.host_name()));
        }
        if let Some(own) = wire::agents::own_provider(provider) {
            return Ok(own.kind);
        }
        match provider {
            "" => Err(RegistryError::NoProvider),
            agent
                if self
                    .launch()
                    .agents
                    .iter()
                    .any(|program| program.id == agent) =>
            {
                Ok(Kind::Acp)
            }
            agent => Err(RegistryError::UnknownAgent(agent.to_owned())),
        }
    }

    /// Starts an exited agent's next incarnation, its queue seeded by
    /// `bootstrap` when one is given: the core waits for a dying process to
    /// release the directory, and `spec.<n+1>` is written from the current
    /// configuration and the settings the agent last ran with.
    pub async fn resume(
        &self,
        id: AgentId,
        bootstrap: Option<Bootstrap>,
    ) -> Result<Agent, RegistryError> {
        // An agent the store does not hold is the core's to refuse; the
        // core asks for the next spec once the previous process has ended.
        let resume = daemon_core::Resume {
            agent: core_agent(id),
            bootstrap,
            if_suspended: false,
        };
        self.registry_row(id, ClientRequest::ResumeAgent(Box::new(resume)))
            .await
    }

    /// Resumes a suspended agent as [`Self::resume`] does, with nothing to
    /// seed its queue: the input that woke it is handed to the new process
    /// once it is connected. The core decides it is still suspended once
    /// any process it waits out is gone; one that is not is refused as
    /// [`RegistryError::NotSuspended`], or [`RegistryError::Live`] when it
    /// is running.
    pub async fn wake(&self, id: AgentId) -> Result<Agent, RegistryError> {
        let resume = daemon_core::Resume {
            agent: core_agent(id),
            bootstrap: None,
            if_suspended: true,
        };
        self.registry_row(id, ClientRequest::ResumeAgent(Box::new(resume)))
            .await
    }

    /// The agent's next spec, from its newest: the current configuration,
    /// the settings its newest `snapshot` says it last ran with, and
    /// `bootstrap` to seed its queue. None when it has no spec.
    pub(crate) fn next_spec(
        &self,
        id: AgentId,
        bootstrap: Option<Bootstrap>,
        snapshot: Option<&wire::Snapshot>,
    ) -> Result<Option<AgentSpec>, RegistryError> {
        let previous = match spec::newest(&self.agent_dir(id)) {
            Ok(previous) => previous,
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error.into()),
        };
        let Some(previous) = previous else {
            return Ok(None);
        };
        if !reopens(snapshot) {
            return Err(RegistryError::Unresumable(id));
        }
        let latest = last_settings(snapshot, previous.kind());
        let resolved = spec::carry(&previous, &latest);
        spec::build(
            &self.launch(),
            spec::Incarnation {
                agent_id: id.as_bytes(),
                kind: previous.kind(),
                folder: &previous.folder,
                name: "",
                parent: previous.parent.clone(),
                resolved: &resolved,
                created_at_ms: 0,
                incarnation: previous.incarnation + 1,
                bootstrap,
                base_branch: previous.base_branch.clone(),
                // A later incarnation reopens the agent's own conversation;
                // one that waited for its first message, and so never had
                // one, makes the copy it was made to continue.
                fork: match snapshot.and_then(|snapshot| snapshot.conversation.as_deref()) {
                    Some(conversation) if !conversation.is_empty() => None,
                    _ => previous.fork.clone(),
                },
            },
        )
        .map(Some)
    }

    /// Starts the process the core asked for: the handle at once, so the
    /// core's next outputs find it, and the spec, tools socket and process
    /// on a task of their own. A process that cannot be started leaves its
    /// handle unlocked and not running, which its watcher reports as gone.
    pub(crate) fn spawn_process(
        &self,
        dir: PathBuf,
        spec: AgentSpec,
        workspace: Option<daemon_core::workspaces::Key>,
    ) {
        let Ok(id) = Uuid::from_slice(&spec.agent_id) else {
            return;
        };
        let handle = AgentHandle::new(dir.clone(), true, ms(self.launch().ctl_write_ms));
        if let Some(previous) = self.agents.lock().unwrap().insert(id, handle.clone()) {
            previous.abort();
        }
        let runtime = self.me.clone();
        let starting = handle.clone();
        let task = tokio::spawn(async move {
            let Some(me) = runtime.upgrade() else {
                return;
            };
            if let Err(error) = me.start_process(id, &dir, spec, workspace, &starting).await {
                *starting.failure.lock().unwrap() = Some(error.to_string());
                starting.running.send_replace(false);
            }
        });
        handle.tasks.lock().unwrap().push(task);
    }

    /// Writes the spec, binds the tools socket and spawns `amux agent
    /// <dir>`. An agent in a wt tree runs in the
    /// tree's environment, joined to its provider's; one that does not load
    /// is left out, so the agent that would fix it still runs, and its
    /// workspace shows why.
    async fn start_process(
        &self,
        id: AgentId,
        dir: &Path,
        mut spec: AgentSpec,
        workspace: Option<daemon_core::workspaces::Key>,
        handle: &Arc<AgentHandle>,
    ) -> io::Result<()> {
        if let Some(workspace) = workspace
            && workspace.kind == daemon_core::workspaces::Kind::Wt
        {
            let backends = self.workspaces.clone();
            let environment = tokio::task::spawn_blocking(move || backends.environment(&workspace))
                .await
                .unwrap_or_else(|error| Err(error.to_string()));
            let problem = match environment {
                Ok(environment) => {
                    if let Some(environment) = environment {
                        environment.apply(&mut spec.provider_env);
                    }
                    None
                }
                Err(error) => {
                    tracing::warn!(agent = %id, %error, "an agent's workspace environment did not load");
                    Some(format!("its environment did not load: {error}"))
                }
            };
            self.driver()
                .post(daemon_core::Input::WorkspaceEnvironment {
                    agent: core_agent(id),
                    problem,
                });
        }
        private_dir(dir)?;
        spec::write(dir, &spec)?;
        let tools = self.bind_tools(id, dir)?;
        handle.tasks.lock().unwrap().push(tools);
        let child = spawn_agent(&self.launch().install_path, dir)?;
        match child.pin() {
            Ok(process) => *handle.spawned.lock().unwrap() = Some(process),
            // Known later from the socket, or from the lock, if at all.
            Err(error) => tracing::warn!(agent = %id, %error, "pinning a started agent process"),
        }
        let running = handle.running.clone();
        handle.tasks.lock().unwrap().push(tokio::spawn(async move {
            reap(child).await;
            running.send_replace(false);
        }));
        Ok(())
    }

    /// Dials the agent's process, if no watcher does already.
    pub(crate) fn dial_agent(&self, id: AgentId) {
        let Some(handle) = self.handle(id) else {
            return;
        };
        self.watch(id, handle, None);
    }

    /// Writes a frame the core asked for on the agent's control connection,
    /// in order with the ones before it.
    pub(crate) fn write_control(&self, id: AgentId, frame: CtlFrame) {
        if let Some(handle) = self.handle(id) {
            let _ = handle.writes.send(frame);
        }
    }

    /// Writes a message the core handed to the agent, and reports the
    /// interpreter's verdict on it to the core, or that the connection
    /// ended before one came. The message is in hand until then, or until
    /// the core gives up on its verdict (its reply patience runs on the
    /// policy clock) or writes it again, when the later write waits afresh.
    pub(crate) fn write_message(
        &self,
        id: AgentId,
        frame: CtlFrame,
        inputs: crate::driver::WeakFeed,
    ) {
        let agent = core_agent(id);
        let input_id = input_id_of(&frame);
        let report = move |verdict| {
            let input_id = input_id.clone();
            let inputs = inputs.clone();
            async move {
                if let Some(inputs) = inputs.upgrade() {
                    let verdict = daemon_core::Input::Verdict {
                        agent,
                        input_id,
                        verdict,
                    };
                    let _ = inputs.send(crate::driver::Fed::Input(verdict)).await;
                }
            }
        };
        let Some(handle) = self.handle(id) else {
            tokio::spawn(report(None));
            return;
        };
        let (tx, rx) = oneshot::channel();
        handle.expect_reply(input_id_of(&frame), tx);
        let _ = handle.writes.send(frame);
        handle.handed.fetch_add(1, Ordering::SeqCst);
        tokio::spawn(async move {
            let waited = rx.await;
            handle.handed.fetch_sub(1, Ordering::SeqCst);
            match waited {
                Ok(Some(verdict)) => report(Some(verdict)).await,
                // The core gave up on this write, or a later write of the
                // message waits in its place and is answered on its own.
                Ok(None) => {}
                Err(_) => report(None).await,
            }
        });
    }

    /// The core gave up on the verdict for the message it wrote under
    /// `input_id`: its write stops waiting and reports nothing.
    pub(crate) fn forget_verdict(&self, id: AgentId, input_id: &[u8]) {
        if let Some(handle) = self.handle(id) {
            handle.give_up_reply(input_id);
        }
    }

    /// The core recorded the agent's exit: its handle goes, and with it the
    /// tools socket, and whoever waits on it is told.
    pub(crate) fn forget_agent(&self, id: AgentId) {
        let Some(handle) = self.agents.lock().unwrap().remove(&id) else {
            return;
        };
        handle.abort();
        // Its connection's watcher is gone with its tasks: writes still
        // waiting for a verdict learn here that none will come.
        handle.replies.lock().unwrap().clear();
        let _ = std::fs::remove_file(handle.dir.join(agent_dir::TOOLS_SOCK));
        handle.exited.send_replace(true);
    }

    /// Makes the worktree a create asked for, as the core's job.
    pub(crate) async fn make_worktree(
        &self,
        repo: &Path,
        name: &str,
    ) -> daemon_core::payload::JobResult {
        use daemon_core::payload::JobResult;
        match self.workspaces.worktrees().make_for(repo, name).await {
            Ok(made) => JobResult::Worktree {
                path: made.path.to_string_lossy().into_owned(),
                base_branch: made.base_branch,
            },
            Err(error) => JobResult::Refused(RegistryError::Worktree(error).to_wire()),
        }
    }

    /// Kills the agent's process, as the core's job.
    pub(crate) async fn kill_process(&self, id: AgentId) -> bool {
        match self.handle(id) {
            Some(handle) => kill(&handle).await,
            None => false,
        }
    }

    /// The handle for an agent an earlier daemon started, serving its
    /// tools socket again: the agent's MCP server dials it for every fleet
    /// tool, and the earlier daemon's listener went with that daemon. An
    /// agent whose socket cannot be bound keeps running without its fleet
    /// tools, as it did before, and says so in the log.
    fn adopted_handle(&self, id: AgentId) -> Arc<AgentHandle> {
        let dir = self.agent_dir(id);
        let handle = AgentHandle::new(dir.clone(), false, ms(self.launch().ctl_write_ms));
        match self.bind_tools(id, &dir) {
            Ok(tools) => handle.tasks.lock().unwrap().push(tools),
            Err(error) => {
                tracing::warn!(agent = %id, %error, "serving an adopted agent's tools failed");
            }
        }
        handle
    }

    /// Serves the agent's tools socket, `<dir>/tools.sock`, for its MCP
    /// server: the services an agent's entry serves, with the router that
    /// carries a call addressed to another host. The socket is its caller's
    /// identity: whatever arrives on it is from `id`.
    fn bind_tools(&self, id: AgentId, dir: &Path) -> io::Result<JoinHandle<()>> {
        let listener = LocalListener::bind(&dir.join(agent_dir::TOOLS_SOCK))?;
        Ok(crate::grpc::serve_client(
            listener,
            self.me.clone(),
            crate::api::Entry::Tools(id),
            None,
        ))
    }

    // --- file, delete, rename --------------------------------------------

    /// Files an agent as the person asked. Closing a live agent stops its
    /// process now: the running turn is cancelled the provider's own way
    /// and the agent exits, resumable; a stop that overruns the stop
    /// deadline kills. Its children, on this host or another, are closed
    /// with it by the family rule once their host sees its row.
    pub async fn file(
        &self,
        id: AgentId,
        filing: daemon_core::Filing,
    ) -> Result<Agent, RegistryError> {
        let agent = core_agent(id);
        self.registry_row(id, ClientRequest::SetFiling { agent, filing })
            .await
    }

    /// The person has seen the agent's finished turns up to `turn`.
    pub async fn mark_seen(&self, id: AgentId, turn: u64) -> Result<(), RegistryError> {
        let agent = core_agent(id);
        self.registry(id, ClientRequest::MarkSeen { agent, turn })
            .await
            .map(drop)
    }

    /// Kills a live agent's process group at once, writing nothing more,
    /// as the stop deadline does. For tearing a runtime down: no client
    /// call reaches it.
    pub async fn kill_agent(&self, id: AgentId) -> Result<Agent, RegistryError> {
        let agent = core_agent(id);
        self.registry_row(id, ClientRequest::KillAgent { agent })
            .await
    }

    /// Deletes an agent: stops its process if live, then removes its rows
    /// and its directory. Its children, on this host or another, follow by
    /// the family rule once their host sees it gone. A delete whose caller
    /// goes away still finishes. A workspace it removes keeps its changes:
    /// one with uncommitted work stays on disk, no longer amux's.
    pub async fn delete(&self, id: AgentId) -> Result<(), RegistryError> {
        self.delete_discarding(id, false).await
    }

    /// [`ProfileRuntime::delete`], where `discard` says whether the person
    /// agreed to lose the uncommitted changes of a workspace it removes.
    pub async fn delete_discarding(&self, id: AgentId, discard: bool) -> Result<(), RegistryError> {
        let agent = core_agent(id);
        self.registry(id, ClientRequest::DeleteAgent { agent, discard })
            .await
            .map(drop)
    }

    /// Renames an agent. The row takes the name now and the next
    /// incarnation's spec when it is resumed; a spec already written keeps
    /// the name it was spawned with. A live Codex agent is told, so its
    /// thread takes the name.
    pub async fn rename(&self, id: AgentId, name: &str) -> Result<Agent, RegistryError> {
        name_refusal(name)?;
        let agent = core_agent(id);
        let name = name.to_owned();
        self.registry_row(id, ClientRequest::RenameAgent { agent, name })
            .await
    }

    // --- the sweep ---------------------------------------------------------

    /// The read-only half of the sweep: try the lock of every agent
    /// directory, dial the live ones and read their Hello. Writes nothing.
    pub async fn look(&self) -> Result<Looked, RegistryError> {
        let rows: HashMap<AgentId, AgentRow> = self
            .read_rows(|store| store.agents())
            .await?
            .into_iter()
            .filter(|row| row.agent.host == self.host().as_bytes())
            // A provider subagent has no directory or process to look
            // for: it ends with its host, and the core settles it once
            // the sweep is done.
            .filter(|row| row.native.is_none())
            .filter_map(|row| Some((Uuid::from_slice(&row.agent.agent).ok()?, row)))
            .collect();
        let mut dirs = HashSet::new();
        let agents_dir = self.dir.join(AGENTS);
        match std::fs::read_dir(&agents_dir) {
            Ok(entries) => {
                for entry in entries {
                    let entry = entry?;
                    if let Some(id) = entry
                        .file_name()
                        .to_str()
                        .and_then(|name| Uuid::parse_str(name).ok())
                        && entry.file_type()?.is_dir()
                    {
                        dirs.insert(id);
                    }
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }

        let mut agents = Vec::new();
        for &id in rows.keys() {
            if !dirs.contains(&id) {
                agents.push((id, Look::NoDirectory));
                continue;
            }
            let dir = self.agent_dir(id);
            let look = match look_once(&dir, LOOK_PATIENCE).await {
                Probe::Connected(connected) => Look::Live(connected),
                Probe::Unlocked => Look::Exited,
                Probe::Waiting => Look::Unanswered,
            };
            agents.push((id, look));
        }
        let orphans = dirs
            .into_iter()
            .filter(|id| !rows.contains_key(id))
            .collect();
        Ok(Looked { agents, orphans })
    }

    /// The writing half of the sweep, after activation: adopts the live
    /// agents and ingests from their stored cursors, has the core mark the
    /// rest exited once their journal remainder is ingested, and removes
    /// directories no row lists.
    pub async fn finish_sweep(&self, looked: Looked) -> Result<SweepReport, RegistryError> {
        let mut report = SweepReport::default();
        for (id, look) in looked.agents {
            let agent = core_agent(id);
            match look {
                Look::Live(connected) => {
                    let handle = self.adopted_handle(id);
                    self.agents.lock().unwrap().insert(id, handle.clone());
                    let reader = self.adopt(id, &handle, *connected).await;
                    self.watch(id, handle, Some(reader));
                    report.live.push(id);
                }
                Look::Unanswered => {
                    // Its journal is read now rather than at its Hello, so
                    // every journal has been read once before messages and
                    // deliveries run.
                    self.ingest(id).await?;
                    let handle = self.adopted_handle(id);
                    self.agents.lock().unwrap().insert(id, handle);
                    self.driver()
                        .feed(daemon_core::Input::Adopted { agent })
                        .await;
                    report.unanswered.push(id);
                }
                Look::Exited => {
                    // Unless its journal said why, it ended while no daemon
                    // was there to see. The core marks it once its journal
                    // is read to the end, which the ingest waits for.
                    let ended = daemon_core::Ended::Away;
                    self.driver()
                        .feed(daemon_core::Input::ControlClosed { agent, ended })
                        .await;
                    self.ingest(id).await?;
                    report.exited.push(id);
                }
                Look::NoDirectory => {
                    let ended = daemon_core::Ended::NoDirectory;
                    self.driver()
                        .feed(daemon_core::Input::ControlClosed { agent, ended })
                        .await;
                    // There is no journal to read; the ingest waits for the
                    // core to have marked it.
                    let _ = self.ingest(id).await;
                    report.exited.push(id);
                }
            }
        }
        for id in looked.orphans {
            if remove_orphan(self.agent_dir(id)).await {
                report.removed.push(id);
            }
        }
        for list in [
            &mut report.live,
            &mut report.unanswered,
            &mut report.exited,
            &mut report.removed,
        ] {
            list.sort();
        }
        self.driver().feed(daemon_core::Input::Swept).await;
        Ok(report)
    }

    /// Starts the background work, once the daemon has gone live (a build
    /// that only prepared starts no provider): the retention sweep now and
    /// then on its interval, the analytics check-ins, asking Claude and Codex
    /// what they offer, and reading what their accounts have left.
    pub fn start_background(&self) {
        let retention = self.start_retention();
        self.background.lock().unwrap().push(retention);
        if self.analytics.is_on() {
            let check_ins = self.start_check_ins();
            self.background.lock().unwrap().push(check_ins);
        }
        self.refresh_own_at_start();
        if self.launch().ask_providers_at_start {
            let reading = self.start_reading_limits();
            self.background.lock().unwrap().push(reading);
        }
    }

    /// Records the profile's check-in once a day while it runs.
    fn start_check_ins(&self) -> JoinHandle<()> {
        let runtime = self.me.clone();
        let clock = self.clock.clone();
        let mut due = crate::telemetry::next_check_in(
            crate::telemetry::last_check_in(&self.dir),
            clock.now_ms(),
        );
        tokio::spawn(async move {
            loop {
                clock.sleep_until(due).await;
                let Some(me) = runtime.upgrade() else { return };
                let check_in = me.check_in().await;
                me.analytics.record(analytics::Event::CheckedIn(check_in));
                let now = clock.now_ms();
                crate::telemetry::mark_checked_in(&me.dir, now);
                due = now + crate::telemetry::CHECK_IN_EVERY_MS;
            }
        })
    }

    /// Stops every task of this run without waiting, as a crash would:
    /// background work, agent watchers, sources and the edge. The agents
    /// keep running.
    pub fn abort_all(&self) {
        for task in self.background.lock().unwrap().drain(..) {
            task.abort();
        }
        for task in self.core_dumps.lock().unwrap().take().into_iter().flatten() {
            task.abort();
        }
        for handle in self.agents.lock().unwrap().values() {
            for task in handle.tasks.lock().unwrap().drain(..) {
                task.abort();
            }
        }
        self.stop_replication();
        if let Some(edge) = self.edge.get() {
            edge.abort();
        }
    }

    /// Lets the dumps the core asked for finish within
    /// [`DUMPS_FINISH_WITHIN`], aborts the rest, and starts no more; returns
    /// once none is left, so none holds the runtime past a shutdown.
    pub async fn finish_dumps(&self) {
        let tasks = self.core_dumps.lock().unwrap().take().unwrap_or_default();
        let deadline = tokio::time::Instant::now() + DUMPS_FINISH_WITHIN;
        for mut task in tasks {
            if tokio::time::timeout_at(deadline, &mut task).await.is_err() {
                task.abort();
                let _ = task.await;
            }
        }
    }

    /// Stops the background work.
    pub async fn stop_background(&self) {
        let tasks: Vec<_> = self.background.lock().unwrap().drain(..).collect();
        for task in tasks {
            task.abort();
            let _ = task.await;
        }
    }

    /// Waits for each process this daemon started to say Hello, or to end.
    /// The next daemon finds its agents by the locks they hold: one that
    /// took its lock only after that look would be recorded as ended while
    /// it runs. Its lock is not probed here, since a probe could take it
    /// just as the process does; a process that says Hello holds it.
    pub async fn finish_starts(&self) {
        let handles: Vec<_> = self.agents.lock().unwrap().values().cloned().collect();
        let started = async {
            for handle in &handles {
                let (mut hello, mut running) =
                    (handle.hello.subscribe(), handle.running.subscribe());
                tokio::select! {
                    _ = hello.wait_for(Option::is_some) => {}
                    _ = running.wait_for(|running| !running) => {}
                }
            }
        };
        if tokio::time::timeout(STARTS_WITHIN, started).await.is_err() {
            tracing::warn!("stopping while an agent's process is still starting");
        }
    }

    /// Stops every watcher and closes every control connection, so nothing
    /// writes the store any more. The agents keep running.
    pub async fn stop_watching(&self) {
        let handles: Vec<_> = self
            .agents
            .lock()
            .unwrap()
            .drain()
            .map(|(_, h)| h)
            .collect();
        for handle in handles {
            let tasks: Vec<_> = handle.tasks.lock().unwrap().drain(..).collect();
            for task in tasks {
                task.abort();
                let _ = task.await;
            }
            if let Some(ctl) = handle.ctl.lock().await.take() {
                ctl.closer.close();
            }
        }
    }

    // --- ingest --------------------------------------------------------------

    /// Asks the core to read the agent's journal from its row's cursor to
    /// the end, and waits until it has: a batch at a time, each committed
    /// in one transaction and then told to its subscribers. Segments that
    /// lie wholly below the cursor of the core's
    /// last checkpoint on the drive are deleted, but for the newest few.
    pub async fn ingest(&self, id: AgentId) -> Result<Ingested, RegistryError> {
        match self.driver().ingest(id).await {
            Ok(frames) => Ok(Ingested { frames }),
            Err(why) => Err(RegistryError::Ingest(why)),
        }
    }

    /// Takes a checkpoint of the profile's core now, at a passive WAL
    /// checkpoint of its store, and waits for it to be on the drive: the
    /// journal below every cursor it holds may then go. Joins a checkpoint
    /// already being taken.
    pub async fn checkpoint(&self) -> Result<(), String> {
        self.driver().checkpoint().await
    }

    /// Counts what one ingest step committed.
    pub(crate) fn ingested(self: &Arc<Self>, report: &daemon_core::Ingested) {
        if report.frames == 0 {
            return;
        }
        // An ACP agent met a sign-in, or found it gone, or a conversation
        // with it published a catalogue the host's copy was not made from:
        // the host's entry says so now, not at the next ask of what the
        // agent offers. The copy is made again from what the conversations
        // showed, which asks the agent nothing while the copy holds.
        let signed_in = report.acp_sign_in.as_ref().filter(|(provider, state)| {
            self.offers().signed_in(provider) != Some(*state != wire::SignInState::SignedOut)
        });
        let published = report
            .acp_catalogue
            .as_ref()
            .filter(|(provider, hash)| self.offers().learned_other_than(provider, hash));
        if let Some(provider) = signed_in
            .map(|(provider, _)| provider)
            .or(published.map(|(provider, _)| provider))
            && let Ok(handle) = tokio::runtime::Handle::try_current()
        {
            let runtime = Arc::downgrade(self);
            let provider = provider.clone();
            handle.spawn(async move {
                if let Some(runtime) = runtime.upgrade()
                    && let Err(error) = runtime.agent_catalogue(&provider).await
                {
                    tracing::debug!(provider, %error, "republishing what an agent offers");
                }
            });
        }
        // A person's pick the agent's program took: kept off the core's
        // thread, as a pick made at creation is.
        if let Some(taken) = &report.picked
            && let Ok(kind) = Kind::try_from(report.kind)
            && let Some(picked) = spec::Picked::taken(kind, &report.provider, taken)
            && let Ok(handle) = tokio::runtime::Handle::try_current()
        {
            let remember = self.remember_pick.clone();
            handle.spawn_blocking(move || remember.keep(picked));
        }
        self.wrote();
        self.skipped_subagent_parts
            .fetch_add(u64::from(report.skipped), Ordering::Relaxed);
        if report.turn_ends > 0
            && self.analytics.is_on()
            && let Some(kind) = crate::telemetry::kind_coded(report.kind, &report.provider)
        {
            self.turns.add(kind, report.turn_ends);
        }
        // Counted last: a frame counted has had all of the above done.
        self.ingested_frames
            .fetch_add(u64::from(report.frames), Ordering::Release);
        if report.turn_ends > 0
            && let Err(error) = self.onboarding.turn_finished(self.profile)
        {
            tracing::warn!(%error, "recording that an agent finished a turn");
        }
    }

    // --- the watcher ---------------------------------------------------------

    /// Takes a connection as the agent's current one: records its Hello,
    /// keeps its write half for the core's frames and inputs, tells the
    /// core, and ingests what the journal holds beyond the stored cursor.
    /// Returns the read half.
    async fn adopt(
        &self,
        id: AgentId,
        handle: &AgentHandle,
        connected: Connected,
    ) -> ReadHalf<LocalStream> {
        let Connected {
            reader,
            writer,
            closer,
            hello,
            peer,
        } = connected;
        *handle.peer.lock().unwrap() = peer;
        *handle.ctl.lock().await = Some(Ctl {
            writer,
            closer,
            number: CONNECTIONS.fetch_add(1, Ordering::Relaxed),
        });
        handle.hello.send_replace(Some(hello));
        self.driver()
            .feed(daemon_core::Input::AgentHello {
                agent: core_agent(id),
            })
            .await;
        if let Err(error) = self.ingest(id).await {
            tracing::warn!(agent = %id, %error, "ingest failed");
        }
        reader
    }

    /// Runs the agent's watcher, unless one runs already: from `reader` if
    /// a connection is already adopted, else from the first successful
    /// dial. Once the process is gone, the core hears of it.
    fn watch(&self, id: AgentId, handle: Arc<AgentHandle>, reader: Option<ReadHalf<LocalStream>>) {
        if handle.watching.swap(true, Ordering::SeqCst) {
            return;
        }
        let runtime = self.me.clone();
        let watched = handle.clone();
        let task = tokio::spawn(async move {
            let mut adopted = reader;
            loop {
                let mut reader = match adopted.take() {
                    Some(reader) => reader,
                    None => {
                        let Some(connected) = connect(&watched.dir, &watched.running).await else {
                            break;
                        };
                        let Some(me) = runtime.upgrade() else { return };
                        me.adopt(id, &watched, connected).await
                    }
                };
                loop {
                    match agent_dir::read_frame(&mut reader).await {
                        Ok(Some(CtlFrame {
                            of: Some(ctl_frame::Of::Nudge(_)),
                        })) => {
                            let Some(me) = runtime.upgrade() else { return };
                            if let Err(error) = me.ingest(id).await {
                                tracing::warn!(agent = %id, %error, "ingest failed");
                            }
                        }
                        Ok(Some(CtlFrame {
                            of: Some(ctl_frame::Of::Reply(reply)),
                        })) => {
                            let waiting = watched.replies.lock().unwrap().remove(&reply.id);
                            if let (Some((_, waiting)), Some(verdict)) = (waiting, reply.verdict) {
                                let _ = waiting.send(Some(verdict));
                            }
                        }
                        Ok(Some(CtlFrame {
                            of: Some(ctl_frame::Of::DumpAsked(asked)),
                        })) => {
                            let Some(me) = runtime.upgrade() else { return };
                            me.agent_asked(id, asked);
                        }
                        Ok(Some(CtlFrame {
                            of: Some(ctl_frame::Of::Dump(part)),
                        })) => {
                            let waiting = watched.dumps.lock().unwrap().remove(&part.dump_id);
                            if let Some(waiting) = waiting {
                                let _ = waiting.send(part);
                            }
                        }
                        Ok(Some(_)) => {}
                        Ok(None) | Err(_) => break,
                    }
                }
                // Inputs and dumps sent on this connection get no answer
                // now: their senders learn the answer was lost.
                watched.replies.lock().unwrap().clear();
                watched.dumps.lock().unwrap().clear();
                if let Some(ctl) = watched.ctl.lock().await.take() {
                    ctl.closer.close();
                }
            }
            let ended = match watched.failure.lock().unwrap().take() {
                Some(words) => daemon_core::Ended::CouldNotStart(words),
                None => daemon_core::Ended::Exited,
            };
            if let Some(me) = runtime.upgrade() {
                me.driver()
                    .feed(daemon_core::Input::ControlClosed {
                        agent: core_agent(id),
                        ended,
                    })
                    .await;
            }
        });
        handle.tasks.lock().unwrap().push(task);
    }

    // --- waiting on processes ----------------------------------------------

    /// Waits until no process holds the directory's lock, at most
    /// `deadline_ms` on the profile's clock.
    pub(crate) async fn wait_unlocked(&self, dir: &Path, deadline_ms: i64) -> Result<(), ()> {
        let deadline = self.clock.sleep_until(self.clock.now_ms() + deadline_ms);
        tokio::pin!(deadline);
        loop {
            if !locked(dir) {
                return Ok(());
            }
            tokio::select! {
                () = tokio::time::sleep(PROBE_INTERVAL) => {}
                () = &mut deadline => return Err(()),
            }
        }
    }
}

/// Kills the agent's process: the one this daemon started, or the one that
/// answered its control socket, each pinned so a pid reused since is never
/// reached; else whoever holds its directory's lock, named by the pid the
/// lock carries and confirmed by its agent socket. What the agent started
/// goes with it: its family is tied to it (the job on Windows, the tethers
/// on Unix). Returns whether it could.
async fn kill(handle: &AgentHandle) -> bool {
    let pinned = [&handle.spawned, &handle.peer]
        .into_iter()
        .find_map(|slot| slot.lock().unwrap().as_ref().map(end));
    if let Some(ended) = pinned {
        return ended;
    }
    let dir = handle.dir.clone();
    match tokio::task::spawn_blocking(move || agent_dir::lock_holder(&dir)).await {
        Ok(Ok(agent_dir::Holder::Process(process))) => end(&process),
        // An agent served from inside this process has no process of its
        // own to end, and ending the holder would end the daemon instead.
        Ok(Ok(agent_dir::Holder::ThisProcess)) => false,
        Ok(Ok(agent_dir::Holder::Free | agent_dir::Holder::Unconfirmed)) => false,
        Ok(Err(error)) => {
            tracing::warn!(dir = %handle.dir.display(), %error, "finding an agent's process to kill");
            false
        }
        Err(_) => false,
    }
}

/// Ends a pinned agent process at once. True once it is gone, or was.
fn end(process: &ProcessRef) -> bool {
    match process.kill() {
        Ok(()) => true,
        Err(error) => {
            tracing::warn!(pid = process.pid(), %error, "killing an agent process");
            false
        }
    }
}

/// Removes a directory no row lists. One that something still holds (a
/// shell working in it, a log open without delete sharing, as
/// `Get-Content -Wait` holds it on Windows) is left for the next sweep
/// with a warning: a sweep never fails a start. Returns whether it is gone.
async fn remove_orphan(dir: PathBuf) -> bool {
    agent_dir::local_socket::forget_short_addresses(&dir);
    let removing = dir.clone();
    let removed = tokio::task::spawn_blocking(move || {
        os::fs::remove_patiently(&removing, os::fs::SHARING_PATIENCE)
    })
    .await
    .unwrap_or_else(|error| Err(io::Error::other(error)));
    match removed {
        Ok(os::fs::Removed::Gone) => true,
        Ok(os::fs::Removed::Later) => {
            tracing::warn!(
                dir = %dir.display(),
                "an orphaned agent directory is still in use; the next sweep removes it"
            );
            false
        }
        Err(error) => {
            tracing::warn!(
                dir = %dir.display(),
                %error,
                "an orphaned agent directory could not be removed; the next sweep tries again"
            );
            false
        }
    }
}

pub use agent_dir::locked;

enum Probe {
    Connected(Box<Connected>),
    Unlocked,
    Waiting,
}

/// Looks at a directory until its process answers or its lock is free, or
/// `patience` runs out.
async fn look_once(dir: &Path, patience: Duration) -> Probe {
    let deadline = tokio::time::Instant::now() + patience;
    loop {
        if !locked(dir) {
            return Probe::Unlocked;
        }
        if let Some(connected) = dial(dir).await {
            return Probe::Connected(Box::new(connected));
        }
        if tokio::time::Instant::now() >= deadline {
            return Probe::Waiting;
        }
        tokio::time::sleep(PROBE_INTERVAL).await;
    }
}

/// Dials the directory's process until it answers with a Hello, or returns
/// None once its lock is free: the process is gone.
async fn connect(dir: &Path, running: &watch::Sender<bool>) -> Option<Connected> {
    let mut wait = PROBE_INTERVAL;
    let mut exits = running.subscribe();
    loop {
        if !*exits.borrow_and_update() && !locked(dir) {
            return None;
        }
        if let Some(connected) = dial(dir).await {
            return Some(connected);
        }
        tokio::select! {
            () = tokio::time::sleep(wait) => {}
            // The process ended: look again at once.
            _ = exits.changed() => {}
        }
        wait = (wait * 2).min(Duration::from_secs(1));
    }
}

async fn dial(dir: &Path) -> Option<Connected> {
    let (stream, peer) = local_socket::connect_to_process(&dir.join(agent_dir::CTL_SOCK))
        .await
        .ok()?;
    // Pinned while the connection is open, so the pid is the process that
    // answered and not one that took the pid since.
    let peer = peer
        .filter(|&pid| pid != std::process::id())
        .and_then(|pid| ProcessRef::open(pid).ok());
    let closer = stream.closer();
    let (mut reader, writer) = tokio::io::split(stream);
    let hello = tokio::time::timeout(HELLO_PATIENCE, agent_dir::read_frame(&mut reader))
        .await
        .ok()?
        .ok()??;
    match hello.of {
        Some(ctl_frame::Of::Hello(hello)) => Some(Connected {
            reader,
            writer,
            closer,
            hello,
            peer,
        }),
        _ => None,
    }
}

/// Starts `amux agent <dir>` detached from the daemon, in its folder: its
/// own process group (on Windows its own console, with no window), so the
/// daemon's terminal and death do not reach it, and no pipe to the daemon,
/// which would break when the daemon goes.
fn spawn_agent(install_path: &Path, dir: &Path) -> io::Result<os::process::AsyncBackground> {
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(AGENT_LOG))?;
    let mut command = tokio::process::Command::new(install_path);
    os::process::background(&mut command, os::process::Detach::Group, dir);
    command
        .args(["internal", "agent"])
        .arg(dir)
        .kill_on_drop(false);
    let given = os::process::Given {
        stderr: os::process::Stream::File(log),
        ..os::process::Given::default()
    };
    let spawned = os::process::spawn_background(&mut command, given)?;
    if spawned.breakaway_refused {
        tracing::warn!(
            dir = %dir.display(),
            "the job the daemon runs in forbids leaving it: the agent ends when that job does"
        );
    }
    Ok(spawned.child)
}

pub use agent_dir::AGENT_LOG;

/// Waits on a child this daemon started, so it never lingers as a zombie.
async fn reap(mut child: os::process::AsyncBackground) {
    let _ = child.wait().await;
}

/// The inventory row for an agents row.
pub use daemon_core::serve::to_wire;

/// The core's name for one of this host's agents.
pub(crate) fn core_agent(id: AgentId) -> daemon_core::AgentId {
    daemon_core::AgentId(*id.as_bytes())
}

/// Why the core refused a registry call on `id`, as the registry says it.
fn registry_error(id: AgentId, error: CallError) -> RegistryError {
    let CallError::Registry(refusal) = error else {
        return RegistryError::Core(format!("{error:?}"));
    };
    match refusal {
        Refusal::NotFound => RegistryError::NotFound(id),
        Refusal::AlreadyExists => RegistryError::AlreadyExists(id),
        Refusal::Live => RegistryError::Live(id),
        Refusal::NotSuspended => RegistryError::NotSuspended(id),
        Refusal::Ending => RegistryError::Ending(id),
        Refusal::NameTaken(name) => RegistryError::NameTaken(name),
        Refusal::HasParent => RegistryError::HasParent(id),
        Refusal::ParentEnded(parent) => RegistryError::ParentEnded(Uuid::from_bytes(parent.0)),
        Refusal::StartTimeout => RegistryError::StartTimeout(id),
        Refusal::StopTimeout => RegistryError::StopTimeout(id),
        Refusal::StillLocked => RegistryError::StillLocked(id),
        Refusal::NoSpec => RegistryError::NoSpec(id),
        Refusal::CouldNotStart(words) | Refusal::Directory(words) => {
            RegistryError::Io(io::Error::other(words))
        }
        Refusal::Worktree(error) => RegistryError::Refused(error),
        Refusal::Store(words) => RegistryError::Core(words),
        Refusal::Subagent(words) => RegistryError::Subagent(words),
        Refusal::Spec(error) => RegistryError::Refused(error),
    }
}

pub(crate) fn ms(ms: i64) -> Duration {
    Duration::from_millis(ms.max(0) as u64)
}

/// Whether an agent's next process may start, as its newest `snapshot`
/// says. One with no snapshot or no conversation yet has nothing to lose
/// and starts its first. One with a conversation starts only when its
/// capabilities say a new process reopens it, so a fresh conversation is
/// never started in place of the old one.
fn reopens(snapshot: Option<&wire::Snapshot>) -> bool {
    let Some(snapshot) = snapshot else {
        return true;
    };
    snapshot.conversation.as_deref().is_none_or(str::is_empty)
        || snapshot
            .capabilities
            .as_ref()
            .is_some_and(|capabilities| capabilities.resumable)
}

/// Refuses what only an agent starting a subagent asks: a person has no
/// conversation to fork.
fn person_picks(request: &wire::CreateAgentRequest) -> Result<(), RegistryError> {
    if request.fork {
        return Err(RegistryError::ForAgents(
            "fork copies the calling agent's conversation, and a person's create has none; \
             leave fork unset",
        ));
    }
    Ok(())
}

/// The model, permission, mode and effort an agent last ran with, as its
/// newest snapshot says them; nothing for a setting it never said. An ACP
/// agent's permission and mode default from the agent's own settings and
/// are never carried over.
fn last_settings(snapshot: Option<&wire::Snapshot>, kind: Kind) -> wire::AgentSettings {
    let mut settings = snapshot
        .map(|snapshot| snapshot.settings().clone())
        .unwrap_or_default();
    if kind == Kind::Acp {
        settings.permission = None;
        settings.mode = None;
    }
    settings
}

/// The folder `typed` names on this host. Clients send a folder as the person
/// typed it, because only the host knows its own home: `~` is the home, and a
/// path that does not start at the root starts there too, as in a new shell
/// (the daemon's own working directory means nothing to the person). The
/// answer is canonical, so one folder has one spelling wherever the fleet
/// shows or compares it.
fn this_hosts_folder(typed: &str, home: Option<&Path>) -> Result<String, RegistryError> {
    let refused = |path: &Path| RegistryError::BadFolder(path.display().to_string());
    if typed.is_empty() {
        return Err(RegistryError::BadFolder(String::new()));
    }
    let homed = match typed.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with(std::path::is_separator) => {
            home.map(|home| home.join(rest.trim_start_matches(std::path::is_separator)))
        }
        _ if Path::new(typed).is_absolute() => Some(PathBuf::from(typed)),
        _ => home.map(|home| home.join(typed)),
    };
    let Some(path) = homed else {
        return Err(refused(Path::new(typed)));
    };
    match path.canonicalize() {
        Ok(folder) if folder.is_dir() => crate::plain_paths::plain(folder)
            .into_os_string()
            .into_string()
            .map_err(|_| refused(&path)),
        _ => Err(refused(&path)),
    }
}

/// The id a frame's verdict comes back under: a message's envelope id.
fn input_id_of(frame: &CtlFrame) -> Vec<u8> {
    match &frame.of {
        Some(ctl_frame::Of::AgentMessage(envelope)) => envelope.id.clone(),
        Some(ctl_frame::Of::Input(input)) => input.input_id.clone(),
        Some(ctl_frame::Of::ChildInput(child)) => child.input_id.clone(),
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_folder_is_read_from_the_hosts_home_and_kept_canonical() {
        let temp = tempfile::tempdir().unwrap();
        let home = crate::plain_paths::canonical(temp.path()).unwrap();
        std::fs::create_dir_all(home.join("src/amux")).unwrap();
        let folder = |typed: &str| this_hosts_folder(typed, Some(&home));
        let amux = home
            .join("src")
            .join("amux")
            .into_os_string()
            .into_string()
            .unwrap();
        let home_text = home.to_str().unwrap().to_owned();

        assert_eq!(folder("~").unwrap(), home_text);
        assert_eq!(folder("~/").unwrap(), home_text);
        assert_eq!(folder("~/src/amux").unwrap(), amux);
        assert_eq!(
            folder("src/amux").unwrap(),
            amux,
            "relative is from the home"
        );
        assert_eq!(
            folder("src/amux/").unwrap(),
            amux,
            "one spelling per folder"
        );
        assert_eq!(folder("~/src/../src/amux").unwrap(), amux);
        assert_eq!(
            folder(&format!("{amux}{}", std::path::MAIN_SEPARATOR)).unwrap(),
            amux
        );

        // `~name` is somebody's home in a shell; here it is just a name.
        std::fs::create_dir(home.join("~work")).unwrap();
        assert_eq!(
            folder("~work").unwrap(),
            home.join("~work").into_os_string().into_string().unwrap()
        );

        let missing = folder("~/nowhere").unwrap_err();
        assert!(
            matches!(&missing, RegistryError::BadFolder(path) if *path == home.join("nowhere").display().to_string()),
            "the refusal names the folder that was looked for: {missing}"
        );
        std::fs::write(home.join("file"), "").unwrap();
        assert!(matches!(folder("file"), Err(RegistryError::BadFolder(_))));
        assert!(matches!(folder(""), Err(RegistryError::BadFolder(_))));
        assert!(
            !folder("~").unwrap().starts_with(r"\\?\"),
            "a drive path is never verbatim"
        );
        assert!(matches!(
            this_hosts_folder("~/src", None),
            Err(RegistryError::BadFolder(_))
        ));
    }
}
