//! The registry and the family rule.
//!
//! This host's agents are created, resumed, stopped, killed, deleted and
//! renamed here, one operation at a time per agent, and each of them
//! follows what its parent's row says: a parent that exited stops its live
//! children here, and one gone for good deletes them. The processes
//! themselves are the driver's: it spawns what [`Output::SpawnAgent`]
//! names, dials what [`Output::DialAgent`] names, writes what
//! [`Output::WriteControl`] carries, and reports each connection's Hello,
//! each Nudge and each process's end as inputs. What the start's sweep
//! finds is reported the same way.
//!
//! An operation runs to its end whether or not its caller still waits: a
//! delete whose client went away still deletes, and a child following its
//! parent has no caller at all.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;

use prost::Message as _;
use serde::{Deserialize, Serialize};
use store::{AgentKey, AgentRow, Delivery, Notification, StoreError};
use wire::{
    Agent, AgentRemoved, AgentSpec, CtlFrame, ExitCause, Lifecycle, ctl_frame, inventory_event,
};

use crate::ids::{AgentId, CallId, JobId, TimerId};
use crate::io::{Job, Output, ParentSays, ShellWork};
use crate::payload::{CallError, JobResult, Response, Status};
use crate::serve::{inventory, to_wire};
use crate::{Daemon, codec};

/// How long an agent past its stop deadline has to act on a kill asked of
/// it over its control socket before its process is killed from outside.
pub const KILL_ASK_PATIENCE_MS: u64 = 2_000;
/// How long a stop waits after killing the process group before it gives up
/// on seeing the process end.
pub const KILL_PATIENCE_MS: u64 = 5_000;
/// Under the suspension experiment, how long an agent whose process ended
/// without its journal saying why waits before its exit is recorded. At a
/// shutdown the system signals agents and the daemon in no promised order,
/// and an exit recorded and published in between would have paired hosts
/// stop the agent's children; a daemon about to be signalled records
/// nothing within this.
pub const CAUSELESS_GRACE_MS: u64 = 3_000;
/// What an agent resumed after the machine restarted under its turn is
/// told first.
pub const CONTINUE_AFTER_RESTART: &str =
    "The machine restarted while you were working; carry on where you left off.";

/// What the registry remembers: the processes this run knows of, the
/// operation under way on each agent, and the children waiting to follow
/// their parents until the start's sweep is done.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FamilyState {
    /// This host's agents with a process this run started, adopted or
    /// waits on, by id.
    processes: BTreeMap<AgentId, Process>,
    /// Each agent's operation under way and those queued behind it.
    lanes: BTreeMap<AgentId, Lane>,
    /// Whether the start's sweep has reported every agent it found. Until
    /// it has, a child does not follow its parent: a stop then would find
    /// no process to end.
    swept: bool,
    /// Children waiting for the sweep to follow their parents.
    held: Vec<(AgentId, ParentSays)>,
    /// The daemon has been asked to stop, under the suspension experiment:
    /// it records no more exits.
    stopping: bool,
}

impl FamilyState {
    /// The jobs the operations under way wait on.
    pub(crate) fn jobs(&self, out: &mut Vec<JobId>) {
        out.extend(
            self.lanes
                .values()
                .filter_map(|lane| lane.current.as_ref()?.doing.job()),
        );
    }

    /// The registry with the jobs it waits on under canonical ids.
    pub(crate) fn canonical(&self, ids: &crate::fingerprint::Ids) -> FamilyState {
        let mut families = self.clone();
        for lane in families.lanes.values_mut() {
            if let Some(operation) = lane.current.as_mut() {
                match &mut operation.doing {
                    Doing::Worktree { job, .. }
                    | Doing::Planning { job, .. }
                    | Doing::AwaitUnlock { job, .. }
                    | Doing::AwaitSpec { job, .. }
                    | Doing::Removing { job }
                    | Doing::Ending {
                        phase: Phase::Killing { job: Some(job) },
                        ..
                    } => *job = ids.jobs.get(*job),
                    Doing::Starting
                    | Doing::Making { .. }
                    | Doing::AwaitLaunch { .. }
                    | Doing::AwaitExit { .. }
                    | Doing::Ending { .. }
                    | Doing::StoppingSubagent { .. } => {}
                }
            }
        }
        families
    }

    /// The agents with a process this run knows of.
    pub fn processes(&self) -> impl Iterator<Item = AgentId> + '_ {
        self.processes.keys().copied()
    }

    /// Whether the start's sweep has reported every agent it found.
    pub(crate) fn swept(&self) -> bool {
        self.swept
    }

    /// Whether the agent's process is known to be gone.
    pub(crate) fn ended(&self, agent: AgentId) -> bool {
        self.processes
            .get(&agent)
            .is_some_and(|process| process.ended.is_some())
    }

    /// Whether the agent's process is still to start in a workspace being
    /// made or claimed, or has started and not yet said Hello: a message
    /// for it waits in its lane until it takes input.
    pub(crate) fn launching(&self, agent: AgentId) -> bool {
        self.lanes
            .get(&agent)
            .and_then(|lane| lane.current.as_ref())
            .is_some_and(|operation| {
                matches!(
                    operation.doing,
                    Doing::Making { .. } | Doing::AwaitLaunch { .. } | Doing::Starting
                )
            })
    }

    /// Whether the agent's process has a connection that said Hello.
    pub(crate) fn connected(&self, agent: AgentId) -> bool {
        self.processes
            .get(&agent)
            .is_some_and(|process| process.hello && process.ended.is_none())
    }

    /// The agents whose process has a connection that said Hello, in id
    /// order.
    pub(crate) fn connected_agents(&self) -> Vec<AgentId> {
        self.processes
            .keys()
            .copied()
            .filter(|agent| self.connected(*agent))
            .collect()
    }
}

/// One agent's process, as the registry knows it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Process {
    /// Its current connection said Hello.
    hello: bool,
    /// The stop the daemon asked for: a kill names the exit's cause, since
    /// a killed process writes nothing more.
    stopping: Option<Stopping>,
    /// It refused an input as exiting: it is on its way out.
    leaving: bool,
    /// Its live direct children with their incarnations, as last told.
    told: Vec<(Vec<u8>, u32)>,
    /// It is gone, and how the driver knows; its exit is recorded once its
    /// journal has been read to the end.
    ended: Option<Ended>,
    /// It ended without its journal saying why, under the suspension
    /// experiment: false while the grace runs, true once it is up.
    grace: Option<bool>,
}

/// What a gone process leaves its row as.
enum Gone {
    /// Live, with no process: it suspended, or the machine restarted
    /// under it while it was idle.
    Suspended,
    /// Suspended, then resumed at once: the machine restarted under its
    /// turn.
    Continued,
    /// Exited as stopped: the person closed it and it was on its way out
    /// when its process went.
    Stopped,
    /// Exited, with the daemon's own cause should its journal give none,
    /// unless it already says exited when `if_live`.
    Exited {
        fallback: wire::IncarnationEnd,
        if_live: bool,
    },
}

/// How the daemon is ending an agent's process.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Stopping {
    /// The turn cancelled the provider's own way, then the agent exits.
    Stop,
    /// The process group ended at once; nothing more is written.
    Kill,
}

/// How the driver knows an agent's process is gone.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Ended {
    /// The process this run watched ended: its lock is free.
    Exited,
    /// The process could not be started, in the driver's words.
    CouldNotStart(String),
    /// The start's sweep found its directory unlocked: it ended while no
    /// daemon was there to see.
    Away,
    /// The start's sweep found no directory for it.
    NoDirectory,
}

/// A create, with what the profile's shell read of the world for it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Create {
    pub agent: AgentId,
    /// The working directory, a directory on this host; with
    /// `new_workspace`, the folder of the repository the workspace is made
    /// from.
    pub folder: String,
    /// The name asked for, checked to be one an agent may have.
    pub given: Option<String>,
    /// What the agent's name must not be: the repository's branches. Read
    /// for an unnamed agent, and with `new_workspace` for a named one too.
    pub branches: BTreeSet<String>,
    /// Start in a new workspace of the repository at `folder`, named by the
    /// agent's name: a worktree, or with the workspaces experiment a wt tree
    /// where wt is configured.
    pub new_workspace: bool,
    /// With the workspaces experiment and no new workspace, the workspace
    /// `folder` is in, as the shell resolved it.
    pub workspace: Option<crate::workspaces::Resolved>,
    /// `folder` as the file system resolves it, kept among the profile's
    /// recent directories once the agent is made; `None` when it does not
    /// resolve.
    pub recent: Option<String>,
    /// What the incarnation starts with but for what the registry decides:
    /// its name, working directory, creation time, number and base branch.
    /// Its parent, when it has one, is the new agent's.
    #[serde(with = "codec::message")]
    pub spec: AgentSpec,
    /// With a parent, the parent's incarnation making the create, as the
    /// parent's own host stated it: the first the child hears from, and
    /// what an exited copy of the parent's row is judged against. 0 with no
    /// parent.
    pub parent_incarnation: u32,
    /// The agent that asked for this one, when it is not its parent.
    #[serde(default, with = "codec::optional")]
    pub started_by: Option<wire::AgentRef>,
    /// Made to wait, stopped and with no process, until something is
    /// written to it: a chat brought in from outside amux, whose copy is
    /// made by the first process. Never with a new workspace.
    #[serde(default)]
    pub waiting: Option<Waiting>,
}

/// What a waiting agent's row shows before it first runs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Waiting {
    /// When the chat it continues was last active, which orders the agent
    /// among the others in place of the moment it was made.
    pub since_ms: i64,
    /// The chat's title, shown until the provider gives its own.
    pub title: Option<String>,
}

/// A resume, with what seeds its next incarnation's queue. Its spec is
/// built once the previous process has ended, so it carries the settings
/// that process's last snapshot recorded.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Resume {
    pub agent: AgentId,
    #[serde(with = "codec::optional")]
    pub bootstrap: Option<wire::Bootstrap>,
    /// A wake: it goes ahead only for an agent still suspended once its
    /// turn comes and any process it waited out is gone, else it is
    /// refused as [`Refusal::NotSuspended`]. A person's input to an agent
    /// with no process asks this, so an agent stopped in the meantime is
    /// not started again by something typed to it before the stop showed.
    pub if_suspended: bool,
}

/// Why the registry refused or could not finish an operation.
#[derive(Clone, Debug, PartialEq)]
pub enum Refusal {
    /// No agent with that id.
    NotFound,
    /// An agent with that id exists.
    AlreadyExists,
    /// The agent is live; it is stopped before it is resumed.
    Live,
    /// A wake met an agent that is not suspended: exited, or started by
    /// something else first.
    NotSuspended,
    /// A wake met an agent the daemon is ending: a stop, close or delete
    /// under way or waiting its turn, or the daemon on its way out. It is
    /// answered at once rather than after the stop's deadline.
    Ending,
    /// Another agent on this host has the name.
    NameTaken(String),
    /// Only an agent with no parent is pinned.
    HasParent,
    /// The parent has ended and starts no more agents.
    ParentEnded(AgentId),
    StartTimeout,
    StopTimeout,
    /// The previous process still holds the agent's directory.
    StillLocked,
    /// The agent has no spec to resume from.
    NoSpec,
    /// The process could not be started, in the driver's words.
    CouldNotStart(String),
    /// The worktree could not be made, as the driver said it.
    Worktree(wire::Error),
    /// The agent's directory could not be removed, in the driver's words.
    Directory(String),
    /// The store failed, in its own words.
    Store(String),
    /// The agent is a provider subagent, which cannot do this, in words
    /// saying why: it has no process or directory of its own and goes with
    /// the agent that runs it.
    Subagent(String),
    /// The driver refused to build the next spec, in its own words to the
    /// caller: the agent's program is no longer configured or installed,
    /// or its conversation cannot be reopened.
    Spec(wire::Error),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Lane {
    current: Option<Operation>,
    queued: VecDeque<Queued>,
}

/// An operation waiting its turn on an agent.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Queued {
    call: Caller,
    op: Op,
}

/// Who waits for an operation's outcome.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Caller {
    /// A client's call.
    Client(CallId),
    /// Nobody: a child following its parent.
    Family,
    /// Nobody any more: a create in a new workspace answered its caller
    /// once its row was written.
    Answered,
    /// The agent's message lane: a parent's message resumes it.
    Lane,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) enum Op {
    Create(Box<Create>),
    Resume(Box<Resume>),
    Stop,
    Kill,
    /// `discard`: the delete agreed to lose the uncommitted changes of the
    /// workspace it removes.
    Delete {
        discard: bool,
    },
    File(Filing),
}

/// How the person files an agent, apart from its lifecycle: the wire's
/// `Filing` without its unspecified value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Filing {
    Open,
    /// Kept at the top of the fleet; only an agent with no parent.
    Pinned,
    /// Done with: stopped when live, and its children closed with it.
    Closed,
}

impl Filing {
    /// The wire's filing, or nothing for one a client left unspecified.
    pub fn from_wire(filing: wire::Filing) -> Option<Self> {
        match filing {
            wire::Filing::Unspecified => None,
            wire::Filing::Open => Some(Self::Open),
            wire::Filing::Pinned => Some(Self::Pinned),
            wire::Filing::Closed => Some(Self::Closed),
        }
    }

    fn to_wire(self) -> wire::Filing {
        match self {
            Self::Open => wire::Filing::Open,
            Self::Pinned => wire::Filing::Pinned,
            Self::Closed => wire::Filing::Closed,
        }
    }
}

/// The operation under way on an agent, and whoever waits for its answer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Operation {
    call: Caller,
    doing: Doing,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) enum Doing {
    /// A create waits for its worktree, with the name it chose.
    Worktree {
        job: JobId,
        create: Box<Create>,
        name: String,
    },
    /// A create in a new workspace waits for its plan, with the name it
    /// chose and those found taken before it.
    Planning {
        job: JobId,
        create: Box<Create>,
        name: String,
        taken: BTreeSet<String>,
    },
    /// A create's row is written and its caller answered; it waits for its
    /// workspace to be made and claimed before its process starts.
    Making {
        create: Box<Create>,
        name: String,
        planned: Box<crate::workspaces::Planned>,
    },
    /// A process waits for its workspace's claim before it starts.
    AwaitLaunch {
        #[serde(with = "codec::boxed")]
        spec: Box<AgentSpec>,
    },
    /// The process was started: waiting for its Hello or its end.
    Starting,
    /// A resume waits for the process on its way out to end.
    AwaitExit { resume: Box<Resume> },
    /// A resume waits for the directory's lock to be free.
    AwaitUnlock { job: JobId, resume: Box<Resume> },
    /// A resume waits for its next spec to be built.
    AwaitSpec { job: JobId, resume: Box<Resume> },
    /// A stop or a kill is ending the process.
    Ending { phase: Phase, then: Then },
    /// A delete removed the rows; the directory goes.
    Removing { job: JobId },
    /// A close asked a provider subagent's host to stop it, and waits for
    /// its end; the filing it had is restored should the stop deadline
    /// pass first.
    StoppingSubagent { filing: i32, filed_at_ms: i64 },
}

impl Doing {
    /// The job the operation waits on, if it waits on one.
    fn job(&self) -> Option<JobId> {
        match self {
            Doing::Worktree { job, .. }
            | Doing::Planning { job, .. }
            | Doing::AwaitUnlock { job, .. }
            | Doing::AwaitSpec { job, .. }
            | Doing::Removing { job }
            | Doing::Ending {
                phase: Phase::Killing { job: Some(job) },
                ..
            } => Some(*job),
            Doing::Starting
            | Doing::Making { .. }
            | Doing::AwaitLaunch { .. }
            | Doing::AwaitExit { .. }
            | Doing::Ending { .. }
            | Doing::StoppingSubagent { .. } => None,
        }
    }
}

/// How far ending a process has gone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Phase {
    /// The stop was asked; the stop deadline is armed.
    Asked,
    /// The kill was asked of the agent; its patience is armed.
    KillAsked,
    /// The process group is being killed from outside, and then its end
    /// waited for.
    Killing { job: Option<JobId> },
}

/// What an ended process leads to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Then {
    /// The caller hears the agent's row.
    Answer,
    /// The agent's rows and directory go; `discard` as the delete said.
    Delete { discard: bool },
}

/// What an operation came to, for its caller.
pub(crate) type Outcome = Result<Option<Agent>, Refusal>;

/// How beginning an operation went: it waits on something, or it is
/// already over.
pub(crate) enum Began {
    Waiting(Doing),
    Finished(Box<Outcome>),
}

impl From<StoreError> for Refusal {
    fn from(error: StoreError) -> Self {
        Refusal::Store(error.to_string())
    }
}

impl Daemon {
    /// The registry, for reading.
    pub fn families(&self) -> &FamilyState {
        &self.families
    }

    pub(crate) fn own_key(&self, agent: AgentId) -> AgentKey {
        AgentKey::new(self.store.own_host(), agent.0)
    }

    /// The agent's directory, where the driver keeps its specs, sockets and
    /// journal.
    pub fn agent_dir(&self, agent: AgentId) -> PathBuf {
        crate::ingest::agent_dir(&self.options.agents, agent)
    }

    pub(crate) fn arm_after(&self, id: TimerId, after_ms: u64, out: &mut Vec<Output>) {
        out.push(Output::ArmTimer {
            id,
            at_ms: self.timers.now_ms.saturating_add(after_ms),
        });
    }
}

mod create;
mod driver;
mod ops;
mod rules;
#[cfg(test)]
mod tests;

/// What an agent the machine restarted under in its turn is resumed with:
/// a prompt saying so, marked a continuation for the interpreter to draw as
/// one rather than as a person's message.
fn continue_after_restart(row: &AgentRow) -> wire::Bootstrap {
    let mut submission = wire::PromptSubmission {
        input_id: continued_input_id(&row.agent.agent, row.incarnation + 1),
        prompt: Some(wire::PromptInput {
            text: CONTINUE_AFTER_RESTART.to_owned(),
            ..Default::default()
        }),
        ..Default::default()
    };
    // Only the suspension experiment continues an agent after a restart.
    wire::experimental::CONTINUATION.put(
        &mut submission.experimental,
        &wire::experimental::SuspensionContinuation {},
    );
    wire::Bootstrap {
        of: Some(wire::bootstrap::Of::Prompt(submission)),
        ..Default::default()
    }
}

/// The input id of the continuation that begins `incarnation` of `agent`:
/// sixteen bytes, as every input id is, unique to the incarnation, so a
/// retried resume is the same input.
fn continued_input_id(agent: &[u8], incarnation: u32) -> Vec<u8> {
    let mut id = b"continue".to_vec();
    id.extend(incarnation.to_be_bytes());
    id.extend(agent.iter().copied().chain(std::iter::repeat(0)).take(4));
    id
}

/// A Stop frame: a kill ends the provider's group at once.
fn stop(kill: bool) -> CtlFrame {
    CtlFrame {
        of: Some(ctl_frame::Of::Stop(wire::Stop { kill })),
    }
}

/// What a `Children` frame says.
fn children_frame(children: &[(Vec<u8>, u32)]) -> CtlFrame {
    CtlFrame {
        of: Some(ctl_frame::Of::Children(wire::Children {
            children: children
                .iter()
                .map(|(agent_id, incarnation)| wire::LiveChild {
                    agent_id: agent_id.clone(),
                    incarnation: *incarnation,
                })
                .collect(),
        })),
    }
}

/// A create's first spec, with what the registry decided for it.
fn first_spec(
    create: Box<Create>,
    name: String,
    folder: String,
    base_branch: Option<String>,
) -> AgentSpec {
    let checkout = checkout_of(&create, &folder);
    let mut spec = create.spec;
    spec.name_given = create.given.is_some();
    spec.name = name;
    spec.folder = folder;
    spec.incarnation = 1;
    spec.base_branch = base_branch;
    spec.checkout = checkout;
    spec
}

/// The working tree a new agent's `folder` is in, as its host read it for
/// the create: the folder's own, or for a new workspace made at `folder`
/// the repository's it was made from, which names the same repository.
fn checkout_of(create: &Create, folder: &str) -> Option<wire::Checkout> {
    let checkout = create.spec.checkout.clone()?;
    if !create.new_workspace {
        return Some(checkout);
    }
    Some(wire::Checkout {
        root: folder.to_owned(),
        main: Some(checkout.main.unwrap_or(checkout.root)),
        remote: checkout.remote,
    })
}

/// Whether a new process of the agent's program can carry its conversation
/// on, as its newest snapshot's capabilities say. One whose program cannot
/// reopen it, or that has not said it can, ends with its process, so it is
/// never suspended, continued or resumed in a way that would start a fresh
/// conversation as the old one.
pub fn reopens(row: &AgentRow) -> bool {
    row.snapshot
        .as_ref()
        .and_then(|snapshot| snapshot.capabilities.as_ref())
        .is_some_and(|capabilities| capabilities.resumable)
}

/// Whether the end a row's journal gave is one a machine shutting down can
/// give before the daemon sees the process go: none at all, or the
/// provider's own end by a signal, killed by it or exiting with its status
/// (see [`wire::IncarnationEnd::signalled_from_outside`]). amux's stops and
/// kills end with causes of their own, so a signalled provider was ended
/// from outside. A
/// clean exit counts too, whatever the phase: no person quits a provider
/// amux runs headless, and a provider can exit cleanly when the machine
/// signals it, as Codex does on SIGTERM mid-turn. The grace only defers any of these,
/// and the next start takes them for a shutdown only if the machine
/// restarted, recording them as they are otherwise.
/// An end that is only its cause. A row whose cause the daemon replaces
/// takes the whole of it, so no exit code or signal of the provider's end
/// it replaces is left to be read as this one's: those belong to
/// `PROVIDER_EXITED` alone.
fn ended_as(cause: ExitCause) -> wire::IncarnationEnd {
    wire::IncarnationEnd {
        cause: cause as i32,
        ..Default::default()
    }
}

fn shutdown_like(row: &AgentRow) -> bool {
    match ExitCause::try_from(row.exit_cause) {
        Ok(ExitCause::Unspecified | ExitCause::Quit) => true,
        Ok(ExitCause::ProviderExited) => row.exit().signalled_from_outside(),
        _ => false,
    }
}
