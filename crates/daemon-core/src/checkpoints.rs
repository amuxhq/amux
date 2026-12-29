//! Checkpoints: when the core takes one, and the journal it lets go of once
//! one is on the drive.
//!
//! A checkpoint is the core's state serialized at one step, paired with
//! the store's main file. Taking one begins with a passive WAL checkpoint,
//! a job on a connection of its own, since moving the WAL into the main
//! file can take tens of milliseconds and nothing slow runs inside a step.
//! From the step that starts it until its end, every input that may write
//! the store waits in the core, in the order it came, so the main file
//! then holds exactly what was committed before the hold; reads,
//! subscriptions, presence, routing and peers' reads step on. The core is
//! serialized at the step that hears the copy is done, with what waits
//! still waiting, and handed to the driver, whose input ring starts a
//! segment at it; the driver then feeds one input back, and that step
//! lets what waited through, so the segment records it. With SQLite's own
//! checkpoints off, every commit after that stays in the WAL until the next
//! checkpoint, so the main file and the state are the daemon as of one
//! step. Store commits are not synced one by one, but the WAL move syncs
//! the main file, so a journal segment may go once a checkpoint has put a
//! cursor past it.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::{Deserialize, Serialize};
use store::{AgentKey, StoreError};

use crate::Daemon;
use crate::ids::{AgentId, CallId, JobId, TimerId};
use crate::io::{Input, Job, Output};
use crate::payload::{CallError, ClientRequest, JobResult, Status};

/// Maximum held inputs drained in one step once a WAL checkpoint completes,
/// bounding per-step latency under `StepBudget::DAEMON`.
pub(crate) const MAX_RELEASE_PER_STEP: usize = 32;

/// What the core remembers about its checkpoints.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Checkpoints {
    /// The checkpoint timer is armed: something was committed since the
    /// last checkpoint was taken.
    armed: bool,
    /// A security-sensitive write (such as unpairing) committed while a
    /// checkpoint was already under way, so a follow-up checkpoint must start
    /// as soon as the current one lands.
    urgent: bool,
    /// The checkpoint being taken.
    taking: Option<Taking>,
    /// Each agent's cursor as of the newest checkpoint on the drive: the
    /// store's main file holds at least this much of its journal, so the
    /// segments below it may go.
    durable: BTreeMap<AgentId, u64>,
    /// Agents committed since their cursors were last taken into a
    /// checkpoint.
    committed: BTreeSet<AgentId>,
    /// The cursors the checkpoint just serialized put on the drive, taken
    /// as durable at the driver's [`Input::Checkpointed`].
    landing: Option<BTreeMap<AgentId, u64>>,
    /// The host is about to be put to sleep, and may lose its memory there:
    /// store writes wait until it is roused, so that a record saying the
    /// run ended cleanly stays true.
    resting: bool,
    /// Inputs that may write the store, stepped while the WAL was being
    /// moved into the main file or the host rested, in the order they came.
    held: VecDeque<Input>,
    /// O(log N) dedup index for idempotent `Nudge` inputs currently in `held`.
    #[serde(skip)]
    held_nudges: BTreeSet<AgentId>,
    /// O(log N) dedup index for idempotent `Timer` inputs currently in `held`.
    #[serde(skip)]
    held_timers: BTreeSet<TimerId>,
    /// O(log N) dedup index for `ClientCall` inputs currently in `held`.
    #[serde(skip)]
    held_calls: BTreeSet<CallId>,
}

/// A checkpoint in flight: the WAL job under way, during which store
/// writes wait, and the cursors the checkpoint puts on the drive.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Taking {
    job: JobId,
    cursors: BTreeMap<AgentId, u64>,
}

impl Checkpoints {
    pub(crate) fn jobs(&self, out: &mut Vec<JobId>) {
        out.extend(self.taking.as_ref().map(|taking| taking.job));
        for input in &self.held {
            if let Input::JobDone { job, .. } = input {
                out.push(*job);
            }
        }
    }

    pub(crate) fn canonical(&self, ids: &crate::fingerprint::Ids) -> Checkpoints {
        let mut checkpoints = self.clone();
        if let Some(taking) = checkpoints.taking.as_mut() {
            taking.job = ids.jobs.get(taking.job);
        }
        for input in &mut checkpoints.held {
            match input {
                Input::JobDone { job, .. } => *job = ids.jobs.get(*job),
                Input::PeerAnswer { call, .. } => *call = ids.calls.get(*call),
                _ => {}
            }
        }
        checkpoints
    }

    /// The cursor below which the agent's journal may be reclaimed: its
    /// cursor at the newest checkpoint on the drive.
    pub fn durable_cursor(&self, agent: AgentId) -> Option<u64> {
        self.durable.get(&agent).copied()
    }

    /// Whether a checkpoint is being taken: its WAL job runs, or its
    /// serialized state waits for the driver's word.
    pub fn taking(&self) -> bool {
        self.taking.is_some() || self.landing.is_some()
    }

    /// Whether store writes wait: the WAL is being moved into the main
    /// file, or the host rests.
    pub fn holding(&self) -> bool {
        self.taking.is_some() || self.resting
    }

    /// Inputs waiting for the WAL checkpoint to end.
    pub fn held(&self) -> usize {
        self.held.len()
    }

    /// Rebuilds the in-memory O(log N) dedup sets from `held` after restoring a
    /// checkpoint.
    pub(crate) fn rebuild_dedup(&mut self) {
        self.held_nudges.clear();
        self.held_timers.clear();
        self.held_calls.clear();
        for input in &self.held {
            match input {
                Input::Nudge { agent } => {
                    self.held_nudges.insert(*agent);
                }
                Input::Timer { id } => {
                    self.held_timers.insert(*id);
                }
                Input::ClientCall { call, .. } => {
                    self.held_calls.insert(*call);
                }
                _ => {}
            }
        }
    }

    /// Keeps `input` for after the WAL checkpoint (or behind an already-queued
    /// backlog so writes preserve FIFO order), if it may write the store;
    /// gives it back otherwise. Idempotent signals (`Nudge`, `Timer`, and
    /// duplicate `ClientCall` ids) already waiting are deduplicated in
    /// O(log N) without scanning or deep-comparing queued payloads.
    pub(crate) fn hold(&mut self, input: Input) -> Option<Input> {
        let should_hold = match &self.taking {
            Some(Taking { job, .. }) => writes(&input, Some(*job)),
            None => (self.resting || !self.held.is_empty()) && writes(&input, None),
        };
        if should_hold {
            let inserted = match &input {
                Input::Nudge { agent } => self.held_nudges.insert(*agent),
                Input::Timer { id } => self.held_timers.insert(*id),
                Input::ClientCall { call, .. } => self.held_calls.insert(*call),
                _ => true,
            };
            if !inserted {
                return None;
            }
            self.held.push_back(input);
            None
        } else {
            Some(input)
        }
    }

    fn pop_held(&mut self) -> Option<Input> {
        let input = self.held.pop_front()?;
        match &input {
            Input::Nudge { agent } => {
                self.held_nudges.remove(agent);
            }
            Input::Timer { id } => {
                self.held_timers.remove(id);
            }
            Input::ClientCall { call, .. } => {
                self.held_calls.remove(call);
            }
            _ => {}
        }
        Some(input)
    }
}

/// Whether stepping `input` may write the store, as far as a checkpoint's
/// hold goes: everything but the clock, the checkpoint's own timer and its
/// WAL job's end (`copying`), reads and subscriptions, presence and
/// routing, and peers' reads. Writes to files beside the store (trust,
/// drafts, blobs) count as writes, so the core the checkpoint serializes
/// has asked for none of them since its main file was cut.
fn writes(input: &Input, copying: Option<JobId>) -> bool {
    match input {
        Input::JobDone { job, .. } => copying != Some(*job),
        Input::ClientCall { request, .. } => !matches!(
            request,
            ClientRequest::SubscribeSession { .. }
                | ClientRequest::ListEntries(_)
                | ClientRequest::ListItems(_)
                | ClientRequest::ListMessages(_)
                | ClientRequest::GetItem(_)
                | ClientRequest::SubscribeInventory
                | ClientRequest::GetBlob(_)
                | ClientRequest::Rest
                | ClientRequest::Rouse
        ),
        Input::Tick { .. }
        | Input::Timer {
            id:
                TimerId::Checkpoint
                | TimerId::ReleaseHeld
                | TimerId::Refresh(_)
                | TimerId::Attempt(_)
                | TimerId::Retry(_),
        }
        | Input::AnswerLagged { .. }
        | Input::LinkUp { .. }
        | Input::LinkDown { .. }
        | Input::LinkCarried { .. }
        | Input::LinkControl { .. }
        | Input::Credential { .. }
        | Input::WantChannel { .. }
        | Input::ChannelClosed { .. }
        | Input::ChannelAnswered { .. }
        | Input::Plan { .. }
        | Input::Candidates { .. }
        | Input::OwnProfiles { .. }
        | Input::SaidYours { .. }
        | Input::Dialling(_)
        | Input::Line(_)
        | Input::NetworkChanged
        | Input::Listening(_)
        | Input::Wanted { .. }
        | Input::Entropy(_)
        | Input::Configure(_)
        | Input::Generation(_)
        // A paired daemon asks this host to read: its follows and its
        // pages. A device it introduces is stored as a trust change, which
        // waits by itself, and a report it hands over reaches the core as a
        // message.
        | Input::PeerCall { .. }
        | Input::Checkpointed => false,
        _ => true,
    }
}

impl Daemon {
    /// Starts a checkpoint immediately, or queues an immediate follow-up when
    /// one is already under way (e.g. rotating its ring) so security-sensitive
    /// revocations do not wait for the normal periodic interval.
    pub(crate) fn take_checkpoint_soon(&mut self, out: &mut Vec<Output>) {
        if self.checkpoints.taking() {
            self.checkpoints.urgent = true;
            return;
        }
        self.take_checkpoint(out);
    }

    /// Takes a checkpoint: asks for the WAL to be moved into the store's
    /// main file, holding store writes until it is. One being taken
    /// already makes this one due an interval on.
    pub(crate) fn take_checkpoint(&mut self, out: &mut Vec<Output>) {
        if std::mem::take(&mut self.checkpoints.armed) {
            out.push(Output::CancelTimer {
                id: TimerId::Checkpoint,
            });
        }
        if self.checkpoints.taking() {
            self.arm_checkpoint(out);
            return;
        }
        // Nothing commits until the copy is done, so these cursors are the
        // ones the main file will hold.
        let mut cursors = BTreeMap::new();
        for agent in std::mem::take(&mut self.checkpoints.committed) {
            let key = AgentKey::new(self.store.own_host(), agent.0);
            match self.store.cursor(&key) {
                Ok(cursor) => {
                    cursors.insert(agent, cursor);
                }
                Err(error) => {
                    // Its journal waits for a later checkpoint.
                    tracing::warn!(%error, ?agent, "reading a cursor to checkpoint failed");
                    self.checkpoints.committed.insert(agent);
                }
            }
        }
        let job = self.pending.mint();
        self.checkpoints.taking = Some(Taking { job, cursors });
        self.touched.hold_began = true;
        out.push(Output::Job {
            id: job,
            op: Job::CheckpointWal,
        });
    }

    /// Stops this host's store writes for a machine about to sleep, unless
    /// an agent is at work or a write is already waiting: whoever asks then
    /// finds the host busy after all.
    pub(crate) fn rest(&mut self, call: CallId, out: &mut Vec<Output>) -> Result<(), CallError> {
        if self.at_work()? || !self.checkpoints.held.is_empty() {
            return Err(CallError::Busy);
        }
        self.checkpoints.resting = true;
        out.push(Output::EndCall {
            call,
            status: Status::Ok,
        });
        Ok(())
    }

    /// Lets the store be written again. What waited goes in this step.
    pub(crate) fn rouse(&mut self, call: CallId, out: &mut Vec<Output>) {
        self.checkpoints.resting = false;
        out.push(Output::EndCall {
            call,
            status: Status::Ok,
        });
    }

    /// Whether an agent of this host is in a turn, or about to be. One that
    /// waits for an answer does nothing until it gets one, and an answer
    /// waits like any write.
    fn at_work(&self) -> Result<bool, StoreError> {
        let own = self.store.own_host();
        Ok(self.store.agents()?.iter().any(|row| {
            row.agent.host == own
                && row.lifecycle == wire::Lifecycle::Live as i32
                && ![wire::Phase::Idle as i32, wire::Phase::NeedsYou as i32]
                    .contains(&row.status.phase)
        }))
    }

    /// Whether `job` is the checkpoint's job under way.
    pub(crate) fn is_checkpoint(&self, job: JobId) -> bool {
        self.checkpoints
            .taking
            .as_ref()
            .is_some_and(|taking| taking.job == job)
    }

    /// The checkpoint's WAL job ended. The WAL in the main file, the core
    /// is serialized as of this step and handed to the driver; failed, the
    /// next is tried an interval on.
    pub(crate) fn checkpoint_done(&mut self, result: JobResult, out: &mut Vec<Output>) {
        let Some(Taking { cursors, .. }) = self.checkpoints.taking.take() else {
            return;
        };
        match result {
            JobResult::Done => {
                // Every commit so far is in the main file now.
                self.changes = self.store.changes();
                // Serialized once the step has decided everything it will,
                // so the checkpoint is the core after this step, what
                // waits still waiting and these cursors still landing: the
                // inputs after it, the driver's Checkpointed first, replay
                // onto it.
                self.checkpoints.landing = Some(cursors);
                self.touched.serialized = true;
                let state = self.checkpoint();
                out.push(Output::Checkpoint { state });
            }
            result => {
                tracing::warn!(?result, "a checkpoint failed; the next is an interval on");
                self.checkpoints.urgent = false;
                self.checkpoints.committed.extend(cursors.into_keys());
                self.arm_checkpoint(out);
            }
        }
    }

    /// The driver's ring starts again at the checkpoint just serialized:
    /// the WAL job synced the main file, so the cursors it took are on the
    /// drive and the journal below them goes.
    pub(crate) fn checkpointed(&mut self, out: &mut Vec<Output>) {
        let Some(cursors) = self.checkpoints.landing.take() else {
            return;
        };
        for (agent, cursor) in cursors {
            self.checkpoints.durable.insert(agent, cursor);
            self.reclaim(agent, cursor, out);
        }
        if std::mem::take(&mut self.checkpoints.urgent) {
            self.take_checkpoint(out);
        }
    }

    /// Steps up to [`MAX_RELEASE_PER_STEP`] inputs (accumulated in `drained`
    /// across the step) that waited for a WAL checkpoint, in the order they
    /// came, unless one is under way; one of them may start the next. When
    /// `arm_more` is true and held inputs still remain, arms an immediate
    /// [`TimerId::ReleaseHeld`] so the backlog drains across bounded steps.
    /// Then starts the trust changes queued behind it: an input it does not
    /// hold, such as a link's control frame, may have queued one.
    pub(crate) fn release_held(
        &mut self,
        drained: &mut usize,
        arm_more: bool,
        out: &mut Vec<Output>,
    ) {
        while *drained < MAX_RELEASE_PER_STEP
            && !self.checkpoints.holding()
            && let Some(input) = self.checkpoints.pop_held()
        {
            self.dispatch(input, out);
            *drained += 1;
        }
        if arm_more && !self.checkpoints.holding() && !self.checkpoints.held.is_empty() {
            out.push(Output::ArmTimer {
                id: TimerId::ReleaseHeld,
                at_ms: self.timers.now_ms,
            });
        }
        self.next_trust_change(out);
    }

    /// Notes a commit of the agent's journal, whose cursor the next
    /// checkpoint takes.
    pub(crate) fn committed(&mut self, agent: AgentId) {
        self.checkpoints.committed.insert(agent);
    }

    /// Any commit the step made, of whatever row, makes the next checkpoint
    /// due an interval on, if it is not already: with SQLite's own
    /// checkpoints off, only a checkpoint moves the WAL into the main file.
    /// A commit while the WAL is being moved, but in the step that began
    /// moving it, is one the checkpoint does not account for.
    pub(crate) fn arm_on_commit(&mut self, out: &mut Vec<Output>) {
        let changes = self.store.changes();
        if changes != self.changes {
            if self.checkpoints.holding() && !self.touched.hold_began {
                self.touched.committed_while_held = true;
            }
            self.changes = changes;
            self.arm_checkpoint(out);
        }
    }

    /// The agent's cursor went back to `end`: a checkpoint never vouches
    /// for more of its journal than is now there.
    pub(crate) fn rewound(&mut self, agent: AgentId, end: u64) {
        if let Some(cursor) = self.checkpoints.durable.get_mut(&agent) {
            *cursor = (*cursor).min(end);
        }
    }

    fn arm_checkpoint(&mut self, out: &mut Vec<Output>) {
        if self.checkpoints.armed {
            return;
        }
        self.checkpoints.armed = true;
        out.push(Output::ArmTimer {
            id: TimerId::Checkpoint,
            at_ms: self.timers.now_ms + self.settings.checkpoint_interval_ms,
        });
    }

    /// Asks the driver to delete the agent's journal segments that lie wholly
    /// below `below`, a cursor on the drive, keeping the newest
    /// [`KEPT_SEGMENTS`](crate::ingest::KEPT_SEGMENTS) of them for dumps.
    fn reclaim(&mut self, agent: AgentId, below: u64, out: &mut Vec<Output>) {
        self.touched.reclaimed.push((agent, below));
        out.push(Output::ReclaimJournal { agent, below });
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use store::Sqlite;

    use super::*;
    use crate::payload::ClientRequest;
    use crate::{CallId, Create, Input, StartOptions};

    const OWN: [u8; 16] = *b"own-host-0000000";

    fn create(agent: AgentId) -> Input {
        Input::ClientCall {
            call: CallId(u64::from(agent.0[0])),
            request: ClientRequest::CreateAgent(Box::new(Create {
                parent_incarnation: 0,
                started_by: None,
                agent,
                folder: "/src".into(),
                given: None,
                branches: BTreeSet::new(),
                new_worktree: None,
                workspace: None,
                recent: None,
                spec: wire::AgentSpec {
                    agent_id: agent.0.to_vec(),
                    kind: wire::Kind::Codex as i32,
                    ..wire::AgentSpec::default()
                },
            })),
        }
    }

    fn step(daemon: &mut Daemon, input: Input) -> Vec<Output> {
        let mut out = Vec::new();
        crate::ingest::step_with_journals(daemon, input, &mut out);
        out
    }

    /// A host at rest commits nothing, whatever arrives, and does it all
    /// once roused. With an agent at work it does not rest.
    #[test]
    fn a_host_at_rest_writes_nothing_until_it_is_roused() {
        let mut daemon = Daemon::new(
            Sqlite::open_in_memory(OWN).unwrap(),
            StartOptions {
                generation: 1,
                budget: crate::StepBudget::UNLIMITED,
                ..StartOptions::default()
            },
        );
        let ask = |call, request| Input::ClientCall {
            call: CallId(call),
            request,
        };
        let ended = |out: &[Output]| {
            out.iter().find_map(|output| match output {
                Output::EndCall { status, .. } => Some(status.clone()),
                _ => None,
            })
        };
        let rested = step(&mut daemon, ask(100, ClientRequest::Rest));
        assert_eq!(ended(&rested), Some(Status::Ok));
        let before = daemon.store.changes();
        step(&mut daemon, create(AgentId([1; 16])));
        step(&mut daemon, Input::Swept);
        assert_eq!(daemon.store.changes(), before);

        let roused = step(&mut daemon, ask(101, ClientRequest::Rouse));
        assert!(daemon.store.changes() > before, "{roused:?}");
        let starting = step(&mut daemon, ask(102, ClientRequest::Rest));
        assert_eq!(ended(&starting), Some(Status::Failed(CallError::Busy)));
    }

    fn armed(out: &[Output]) -> bool {
        out.iter().any(|output| {
            matches!(
                output,
                Output::ArmTimer {
                    id: TimerId::Checkpoint,
                    ..
                }
            )
        })
    }

    /// A row the registry writes, not an ingest, makes a checkpoint due.
    #[test]
    fn any_commit_makes_the_next_checkpoint_due() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let mut daemon = Daemon::new(
            Sqlite::open_in_memory(OWN).expect("a store opens"),
            StartOptions {
                agents: dir.path().to_path_buf(),
                budget: crate::StepBudget::UNLIMITED,
                ..StartOptions::default()
            },
        );
        step(&mut daemon, Input::Swept);
        let made = step(&mut daemon, create(AgentId([1; 16])));
        assert!(
            made.iter()
                .any(|output| matches!(output, Output::SpawnAgent { .. }))
        );
        assert!(armed(&made), "{made:?}");
        let quiet = step(
            &mut daemon,
            Input::Tick {
                now_ms: 5,
                link_ms: 5,
            },
        );
        assert!(!armed(&quiet), "a step that wrote nothing arms nothing");
    }

    /// The WAL job a step asked for, if it asked for one.
    fn wal_job(out: &[Output]) -> Option<JobId> {
        out.iter().find_map(|output| match output {
            Output::Job {
                id,
                op: Job::CheckpointWal,
            } => Some(*id),
            _ => None,
        })
    }

    /// The state a step handed the driver, if it serialized the core.
    fn serialized(out: &[Output]) -> Option<&[u8]> {
        out.iter().find_map(|output| match output {
            Output::Checkpoint { state } => Some(state.as_slice()),
            _ => None,
        })
    }

    fn spawned(out: &[Output]) -> bool {
        out.iter()
            .any(|output| matches!(output, Output::SpawnAgent { .. }))
    }

    /// A write that arrives while the WAL job runs waits out the job, so
    /// the main file holds exactly what was committed before it, and lands
    /// in the step after the one that serialized the core; the checkpoint
    /// restored over that main file steps it the same way.
    #[test]
    fn a_write_during_the_wal_job_waits_for_its_end_and_lands_after_it() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let path = dir.path().join("store.sqlite");
        let store = Sqlite::open(&path, OWN).expect("a store opens");
        store
            .leave_checkpoints_to_owner()
            .expect("checkpoints are ours");
        let mut daemon = Daemon::new(
            store,
            StartOptions {
                agents: dir.path().join("agents"),
                budget: crate::StepBudget::UNLIMITED,
                ..StartOptions::default()
            },
        );
        step(&mut daemon, Input::Swept);
        let (before, during) = (AgentId([1; 16]), AgentId([2; 16]));
        step(&mut daemon, create(before));
        let started = step(
            &mut daemon,
            Input::Timer {
                id: TimerId::Checkpoint,
            },
        );
        let wal = wal_job(&started).expect("the timer starts the WAL job");
        assert!(daemon.checkpoints().holding());

        let held = step(&mut daemon, create(during));
        assert!(!spawned(&held), "the create waits: {held:?}");
        assert_eq!(daemon.checkpoints().held(), 1);
        let held_again = step(&mut daemon, create(during));
        assert!(!spawned(&held_again));
        assert_eq!(daemon.checkpoints().held(), 1, "the same news waits once");
        let read = step(
            &mut daemon,
            Input::ClientCall {
                call: CallId(9),
                request: ClientRequest::SubscribeSession {
                    agent_id: before.0.to_vec(),
                    tail: 8,
                },
            },
        );
        assert!(
            read.iter().any(|output| matches!(
                output,
                Output::Answer {
                    call: CallId(9),
                    ..
                }
            )),
            "a read steps on: {read:?}"
        );

        // The job, on a connection of its own.
        Sqlite::checkpoint_wal(&path).expect("the WAL moves");
        let done = step(
            &mut daemon,
            Input::JobDone {
                job: wal,
                result: JobResult::Done,
            },
        );
        let Some(state) = serialized(&done) else {
            panic!("the WAL in the main file, the core is serialized: {done:?}");
        };
        let state = state.to_vec();
        assert!(!daemon.checkpoints().holding());
        assert!(
            daemon.checkpoints().taking(),
            "its cursors are still landing"
        );
        assert!(!spawned(&done), "what waited waits for the next step");

        // The main file alone, as the checkpoint is paired with it.
        let copy = dir.path().join("copy.sqlite");
        std::fs::copy(&path, &copy).expect("the main file copies");
        let main = Sqlite::open(&copy, OWN).expect("the main file opens");
        let held = |store: &Sqlite, agent: AgentId| {
            store
                .agent(&AgentKey::new(OWN, agent.0))
                .expect("a row reads")
                .is_some()
        };
        assert!(held(&main, before), "committed before the WAL job");
        assert!(!held(&main, during), "it waited");
        assert!(!held(daemon.store(), during), "nor committed yet");

        // The checkpoint restored over that main file is the core as of
        // the step that serialized it, and the inputs after it replay onto
        // it: the driver's Checkpointed comes first and lets what waited
        // through.
        let mut restored =
            Daemon::restore(&state, main, dir.path().join("agents")).expect("it restores");
        assert_eq!(restored.checkpoint(), daemon.checkpoint());
        assert!(spawned(&step(&mut daemon, Input::Checkpointed)), "it lands");
        assert!(spawned(&step(&mut restored, Input::Checkpointed)));
        assert!(held(daemon.store(), during));
        assert!(held(restored.store(), during));
        assert_eq!(restored.checkpoint(), daemon.checkpoint());
        assert!(!daemon.checkpoints().taking());
    }

    /// A WAL job that could not move the whole WAL lets go of what waited
    /// at once, and the next checkpoint is tried an interval on.
    #[test]
    fn a_busy_wal_job_lets_go_of_what_waited_and_is_tried_again_later() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let mut daemon = Daemon::new(
            Sqlite::open_in_memory(OWN).expect("a store opens"),
            StartOptions {
                agents: dir.path().to_path_buf(),
                budget: crate::StepBudget::UNLIMITED,
                ..StartOptions::default()
            },
        );
        step(&mut daemon, Input::Swept);
        let started = step(
            &mut daemon,
            Input::Timer {
                id: TimerId::Checkpoint,
            },
        );
        let wal = wal_job(&started).expect("the timer starts the WAL job");
        assert!(!spawned(&step(&mut daemon, create(AgentId([1; 16])))));
        let busy = step(
            &mut daemon,
            Input::JobDone {
                job: wal,
                result: JobResult::Failed("the WAL was busy".into()),
            },
        );
        assert!(spawned(&busy), "what waited lands at once: {busy:?}");
        assert!(armed(&busy), "the next is an interval on: {busy:?}");
        assert_eq!(serialized(&busy), None, "nothing is serialized");
        assert!(!daemon.checkpoints().taking());
        assert_eq!(daemon.checkpoints().held(), 0);
    }

    #[test]
    fn held_backlog_drains_in_bounded_steps() {
        let dir = tempfile::tempdir().unwrap();
        let store = Sqlite::open_in_memory(OWN.to_vec()).unwrap();
        let mut daemon = Daemon::new(
            store,
            StartOptions {
                agents: dir.path().to_path_buf(),
                budget: crate::StepBudget::UNLIMITED,
                ..StartOptions::default()
            },
        );
        step(&mut daemon, Input::Swept);
        let started = step(
            &mut daemon,
            Input::Timer {
                id: TimerId::Checkpoint,
            },
        );
        let wal = wal_job(&started).expect("WAL job");
        let total = MAX_RELEASE_PER_STEP * 2 + 5;
        for i in 0..total {
            let mut id = [0u8; 16];
            id[..8].copy_from_slice(&(i as u64 + 1).to_le_bytes());
            assert!(!spawned(&step(&mut daemon, create(AgentId(id)))));
        }
        assert_eq!(daemon.checkpoints().held(), total);
        let done = step(
            &mut daemon,
            Input::JobDone {
                job: wal,
                result: JobResult::Done,
            },
        );
        assert!(serialized(&done).is_some());
        let first = step(&mut daemon, Input::Checkpointed);
        assert_eq!(daemon.checkpoints().held(), total - MAX_RELEASE_PER_STEP);
        assert!(first.iter().any(|output| matches!(
            output,
            Output::ArmTimer {
                id: TimerId::ReleaseHeld,
                ..
            }
        )));
        while daemon.checkpoints().held() > 0 {
            step(
                &mut daemon,
                Input::Timer {
                    id: TimerId::ReleaseHeld,
                },
            );
        }
        assert_eq!(daemon.checkpoints().held(), 0);
    }
}
