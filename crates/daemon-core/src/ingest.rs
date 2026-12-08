//! Ingest: an agent's journal read into the store, a bounded batch per
//! step, and each record answered to its subscribers after the commit that
//! made it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use store::{AgentKey, CommitClock, Marker, Record};
use wire::{CaughtUp, session_event};

use crate::Daemon;
use crate::ids::{AgentId, TimerId};
use crate::io::{IngestEnd, Ingested, Input, JournalRead, Output};
use crate::serve::event;

/// The most journal frames one step commits. A step delays every other
/// input for its duration: at the measured ingest cost of about 23 µs a
/// frame, a full batch takes about 6 ms, which is the most a subscribe, an
/// input or a spawn waits behind a draining agent. Larger batches commit a
/// backlog slightly faster per frame and hold everything else off for
/// longer; smaller ones pay a transaction per fewer frames.
pub const INGEST_BATCH: usize = 256;
/// Fully ingested journal segments kept below the cursor, for dumps.
pub const KEPT_SEGMENTS: usize = 2;
/// Where an agent's directory keeps its journal.
const JOURNAL: &str = "journal";

/// What ingest remembers between steps.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Journals {
    /// Agents that said Hello since ingest last read their journal to its
    /// end: the next time it does, CaughtUp is answered, once per Hello.
    caught_up_due: BTreeSet<AgentId>,
    /// Agents whose next batch waits on an armed timer.
    more: BTreeSet<AgentId>,
    /// Agents whose journal has been read at least once since start/restore,
    /// so subsequent empty reads skip scanning `journal::end` unless the
    /// reader reports a truncated/torn tail. Not checkpoint state.
    #[serde(skip)]
    seen_before: BTreeSet<AgentId>,
    /// Monotonic generation counter for [`Output::ReadJournal`] requests.
    next_read_id: u64,
    /// Agents with an off-thread `Output::ReadJournal` currently in flight,
    /// mapped to its generation id so stale completions after a drop/resume
    /// cycle are ignored.
    in_flight: BTreeMap<AgentId, u64>,
    /// Agents nudged again while an off-thread `ReadJournal` was in flight.
    again: BTreeSet<AgentId>,
}

impl Journals {
    pub(crate) fn canonical(&self) -> Journals {
        let mut journals = self.clone();
        journals.next_read_id = 0;
        for read_id in journals.in_flight.values_mut() {
            *read_id = 0;
        }
        journals
    }
}

#[derive(Debug)]
enum IngestError {
    Store(store::StoreError),
    Journal(String),
    /// A round the committed items close could not be written, so neither
    /// were they.
    Review(String),
}

impl From<store::StoreError> for IngestError {
    fn from(error: store::StoreError) -> Self {
        IngestError::Store(error)
    }
}

impl std::fmt::Display for IngestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            IngestError::Store(error) => write!(f, "the store: {error}"),
            IngestError::Journal(error) => write!(f, "the journal: {error}"),
            IngestError::Review(error) => write!(f, "closing a review's round: {error}"),
        }
    }
}

impl Daemon {
    /// The agent's process said Hello: CaughtUp is due once its journal is
    /// next read to its end.
    pub(crate) fn hello(&mut self, agent: AgentId) {
        self.journals.caught_up_due.insert(agent);
    }

    /// Drops ingest bookkeeping for `agent` and tells the driver to close
    /// any cached open journal reader for it. If a journal read (or follow-up
    /// batch timer) was in flight, cancels it and emits a failed
    /// [`Output::Ingested`] so callers waiting on `Driver::ingest` do not hang
    /// when the stale read completion is later discarded.
    pub(crate) fn drop_journal_agent(&mut self, agent: AgentId, out: &mut Vec<Output>) {
        self.journals.seen_before.remove(&agent);
        let was_in_flight = self.journals.in_flight.remove(&agent).is_some();
        let had_more = self.journals.more.remove(&agent);
        self.journals.again.remove(&agent);
        if had_more {
            out.push(Output::CancelTimer {
                id: TimerId::Ingest(agent),
            });
        }
        out.push(Output::CloseJournalReader { agent });
        if was_in_flight || had_more {
            out.push(Output::Ingested {
                agent,
                report: Ingested {
                    frames: 0,
                    turn_ends: 0,
                    kind: 0,
                    provider: String::new(),
                    picked: None,
                    acp_sign_in: None,
                    acp_catalogue: None,
                    end: IngestEnd::Failed("the agent's journal was closed".to_owned()),
                    seen: 0,
                    skipped: 0,
                },
            });
        }
    }

    /// Requests one bounded off-thread read of `agent`'s journal from its
    /// row's cursor; the driver performs the disk I/O off the core thread and
    /// feeds back [`Input::JournalFrames`]. Coalesces redundant nudges while
    /// a read is already in flight.
    pub(crate) fn ingest(&mut self, agent: AgentId, out: &mut Vec<Output>) {
        if self.journals.in_flight.contains_key(&agent) {
            self.journals.again.insert(agent);
            return;
        }
        let key = AgentKey::new(self.store.own_host(), agent.0);
        let cursor = match self.store.cursor(&key) {
            Ok(cursor) => cursor,
            Err(error) => {
                let report = Ingested {
                    frames: 0,
                    turn_ends: 0,
                    kind: 0,
                    provider: String::new(),
                    picked: None,
                    acp_sign_in: None,
                    acp_catalogue: None,
                    end: IngestEnd::Failed(IngestError::Store(error).to_string()),
                    seen: 0,
                    skipped: 0,
                };
                if self.journals.more.remove(&agent) {
                    out.push(Output::CancelTimer {
                        id: TimerId::Ingest(agent),
                    });
                }
                self.journal_read(agent, out);
                out.push(Output::Ingested { agent, report });
                return;
            }
        };
        let check_rewind = !self.journals.seen_before.contains(&agent);
        self.journals.next_read_id += 1;
        let read_id = self.journals.next_read_id;
        self.journals.in_flight.insert(agent, read_id);
        out.push(Output::ReadJournal {
            agent,
            read_id,
            cursor,
            check_rewind,
        });
    }

    /// The timer armed for the agent's next batch fired.
    pub(crate) fn ingest_again(&mut self, agent: AgentId, out: &mut Vec<Output>) {
        self.journals.more.remove(&agent);
        self.ingest(agent, out);
    }

    /// Commits one off-thread journal read (`Input::JournalFrames`) in a
    /// single SQLite transaction and publishes the committed records to
    /// subscribers.
    pub(crate) fn journal_frames(
        &mut self,
        agent: AgentId,
        read_id: u64,
        read: JournalRead,
        out: &mut Vec<Output>,
    ) {
        if self.journals.in_flight.get(&agent).copied() != Some(read_id) {
            // Stale read completing after `drop_journal_agent` (and possibly a
            // subsequent resume/nudge): drop it without disturbing any fresh
            // in-flight read or touching the store.
            return;
        }
        self.journals.in_flight.remove(&agent);
        let seen = read.seen;
        let mut report = self
            .commit_journal_read(agent, read, out)
            .unwrap_or_else(|error| Ingested {
                frames: 0,
                turn_ends: 0,
                kind: 0,
                provider: String::new(),
                picked: None,
                acp_sign_in: None,
                acp_catalogue: None,
                end: IngestEnd::Failed(error.to_string()),
                seen,
                skipped: 0,
            });
        let batched_more = report.end == IngestEnd::More;
        if batched_more {
            self.journals.more.insert(agent);
            out.push(Output::ArmTimer {
                id: TimerId::Ingest(agent),
                at_ms: self.timers.now_ms,
            });
        } else if self.journals.more.remove(&agent) {
            out.push(Output::CancelTimer {
                id: TimerId::Ingest(agent),
            });
        }
        let failed = matches!(report.end, IngestEnd::Failed(_));
        let reread_now = !batched_more && !failed && self.journals.again.remove(&agent);
        if reread_now {
            // Another nudge (e.g. ControlClosed) arrived while this read was
            // in flight: keep waiters and exit finalization waiting until the
            // follow-up read drains any final journal frames.
            report.end = IngestEnd::More;
            out.push(Output::Ingested { agent, report });
            self.ingest(agent, out);
        } else {
            if failed {
                self.journals.again.remove(&agent);
            }
            if !batched_more {
                self.journal_read(agent, out);
            }
            out.push(Output::Ingested { agent, report });
        }
    }

    fn commit_journal_read(
        &mut self,
        agent: AgentId,
        read: JournalRead,
        out: &mut Vec<Output>,
    ) -> Result<Ingested, IngestError> {
        let key = AgentKey::new(self.store.own_host(), agent.0);
        if let Some(error) = read.error {
            return Err(IngestError::Journal(error));
        }
        self.journals.seen_before.insert(agent);
        let current_cursor = self.store.cursor(&key)?;
        if let Some(end) = read.rewind_to
            && end < current_cursor
        {
            tracing::warn!(
                ?agent,
                cursor = current_cursor,
                end,
                "the journal ends below the cursor; rewinding"
            );
            self.store.rewind_cursor(&key, end)?;
            self.rewound(agent, end);
        } else if read.cursor != current_cursor {
            // Another step moved the cursor while the off-thread read was in
            // flight; schedule a fresh read from the current cursor.
            self.journals.again.insert(agent);
            return Ok(Ingested {
                frames: 0,
                turn_ends: 0,
                kind: 0,
                provider: String::new(),
                picked: None,
                acp_sign_in: None,
                acp_catalogue: None,
                end: IngestEnd::Read,
                seen: read.seen,
                skipped: 0,
            });
        }
        // A torn frame in the newest segment is a write still under way:
        // the journal has not ended yet, and its Nudge will come.
        let at_end = !read.more && !read.torn_incomplete;
        let mut report = Ingested {
            frames: read.frames.len() as u32,
            turn_ends: 0,
            kind: 0,
            provider: String::new(),
            picked: None,
            acp_sign_in: None,
            acp_catalogue: None,
            end: if read.more {
                IngestEnd::More
            } else {
                IngestEnd::Read
            },
            seen: read.seen,
            skipped: 0,
        };
        if !read.frames.is_empty() {
            // The rows of the provider subagents the batch starts come
            // first, as a spawn's row does: each exists before its first
            // item, and a subscriber hears of it before anything in it.
            let made = self.make_subagents(&key, &read.frames, out)?;
            let clock = CommitClock {
                now_ms: self.timers.now_ms as i64,
                notify_delay_ms: self.settings.notify_delay_ms,
            };
            // The rounds the prompts and messages the agent took send close
            // in the commit that takes them.
            let reviews = self.options.reviews;
            let (committed, reviewed) =
                self.store
                    .commit_reviewed(
                        &key,
                        &read.frames,
                        clock,
                        |committed, writer| match reviews {
                            true => {
                                crate::reviews::rounds_delivered(writer, committed, clock.now_ms)
                                    .map_err(IngestError::Review)
                            }
                            false => Ok(false),
                        },
                    )?;
            self.committed(agent);
            report.turn_ends = read
                .frames
                .iter()
                .filter(|(_, step)| step.report.is_some())
                .count() as u32;
            report.picked = read
                .frames
                .iter()
                .filter_map(|(_, step)| step.picked.clone())
                .reduce(|mut held, newer| {
                    held.model = newer.model.or(held.model);
                    held.effort = newer.effort.or(held.effort);
                    held
                });
            if let Some(snapshot) = read
                .frames
                .iter()
                .rev()
                .find_map(|(_, step)| step.snapshot.as_ref())
                .filter(|snapshot| snapshot.kind == wire::Kind::Acp as i32)
                && let Some(row) = self.store.agent(&key)?
            {
                let agent = row.provider;
                let state = snapshot.sign_in.as_ref().map(wire::SignIn::state);
                report.acp_sign_in = state
                    .filter(|state| *state != wire::SignInState::Unspecified)
                    .map(|state| (agent.clone(), state));
                report.acp_catalogue = snapshot.catalogue.clone().map(|hash| (agent, hash));
            }
            if (report.turn_ends > 0 || report.picked.is_some())
                && let Some(row) = self.store.agent(&key)?
            {
                report.kind = row.kind;
                report.provider = row.provider;
            }
            if report.turn_ends > 0 {
                // A turn end may have written an outbox row.
                self.deliveries_due();
                // It may have committed or reverted what other agents in
                // its checkout count as their changes.
                self.turn_ended_beside(agent, out);
                self.review_turn_ended(agent, out);
            }
            // Only now, with the transaction committed: a subscriber never
            // sees a revision the store could not serve it.
            let mut envelope = false;
            let mut agents = vec![(key.clone(), committed.records)];
            agents.extend(committed.subagents);
            for (owner, records) in agents {
                for record in records {
                    envelope |= matches!(record, Record::Snapshot(_));
                    let of = self.record_event(&owner, record)?;
                    self.publish_session(&owner, Arc::new(event(of)), out);
                }
                // Phase, working_on, since-when and git ride the inventory
                // row. Most snapshots change none of what it repeats (a
                // context meter moving, a job listed), and those tell the
                // inventory nothing.
                if committed.listed.contains(&owner) {
                    self.publish_row(&owner, out)?;
                }
            }
            if envelope {
                self.drain_notifications(out);
            }
            if !committed.skipped.is_empty() {
                // An interpreter wrote a part for an agent it does not run:
                // nothing of it is filed, and the count says it happened.
                tracing::warn!(
                    agent = %crate::hex(&agent.0),
                    parts = committed.skipped.len(),
                    first = %crate::hex(&committed.skipped[0]),
                    "skipped subagent parts naming no subagent of this agent"
                );
                report.skipped = committed.skipped.len() as u32;
                for named in committed.skipped {
                    if self.store.agent_by_id(&named)?.is_some() {
                        self.touched.foreign_parts.push((key.clone(), named));
                    }
                }
            }
            // After the items: a subscriber hears of the prompt before its
            // round closing on the row.
            if reviewed == Some(true)
                && let Err(error) = self.publish_row(&key, out)
            {
                tracing::warn!(%error, "publishing an agent's review failed");
            }
            self.touched.after_end.extend(committed.after_end);
            self.touched
                .turn_violations
                .extend(committed.turn_violations);
            self.subagents_committed(&key, &made, committed.changes, out)?;
            // A message waiting for its acceptance is answered after the
            // subscribers were told of what the batch committed.
            let accepted: Vec<Vec<u8>> = read
                .frames
                .iter()
                .flat_map(|(_, step)| step.accepted.iter().cloned())
                .collect();
            self.lane_committed(agent, &accepted, out);
        }
        if at_end
            && !self.journals.again.contains(&agent)
            && self.journals.caught_up_due.remove(&agent)
        {
            self.announce_caught_up(&key, out)?;
            // A subagent has no Hello of its own: its host's journal read
            // to the end is everything it has said too.
            self.subagents_caught_up(&key, out)?;
        }
        Ok(report)
    }

    /// A turn record with the items it draws above its work, each in full:
    /// a finished turn's openers, steers and answer, so a reader that
    /// joined while it ran folds it with no fetch; the running turn's
    /// openers and steers, as a tail carries it to a reader who holds none
    /// of it.
    pub(crate) fn turn_event(
        &self,
        owner: &AgentKey,
        turn: wire::Turn,
    ) -> Result<session_event::Of, store::StoreError> {
        let keys = store::TurnEntry::shown_keys(&turn);
        let shown = self.store.items_by_keys(owner, &keys)?;
        Ok(session_event::Of::Turn(wire::TurnEntry {
            turn: Some(turn),
            shown,
        }))
    }

    /// A committed or absorbed record as the agent's streams carry it. A
    /// turn that has ended carries the items its fold draws; one still
    /// running carries none, since a stream that hears its record hears
    /// each of its items as an item of its own, after it.
    pub(crate) fn record_event(
        &self,
        owner: &AgentKey,
        record: Record,
    ) -> Result<session_event::Of, store::StoreError> {
        Ok(match record {
            Record::Item(item) => session_event::Of::Item(item),
            Record::Append(append) => session_event::Of::Append(append),
            Record::Snapshot(snapshot) => session_event::Of::Snapshot(snapshot),
            Record::Turn(turn) if turn.ended_at_ms.is_none() => {
                session_event::Of::Turn(wire::TurnEntry {
                    turn: Some(turn),
                    shown: Vec::new(),
                })
            }
            Record::Turn(turn) => self.turn_event(owner, turn)?,
        })
    }

    /// Tells each turn's agent's streams of the turn, as a commit tells
    /// them of the records it made.
    pub(crate) fn publish_turns(
        &mut self,
        turns: Vec<(AgentKey, wire::Turn)>,
        out: &mut Vec<Output>,
    ) -> Result<(), store::StoreError> {
        for (owner, turn) in turns {
            let of = self.turn_event(&owner, turn)?;
            self.publish_session(&owner, Arc::new(event(of)), out);
        }
        Ok(())
    }

    /// Sets the agent's CaughtUp marker and answers it to the agent's
    /// streams: a stream opened since reads it with its cut.
    pub(crate) fn announce_caught_up(
        &mut self,
        key: &AgentKey,
        out: &mut Vec<Output>,
    ) -> Result<(), store::StoreError> {
        let Some(row) = self.store.agent(key)? else {
            return Ok(());
        };
        self.store.set_marker(key, Some(Marker::CaughtUp));
        let caught_up = session_event::Of::CaughtUp(CaughtUp {
            revision: row.next_revision.saturating_sub(1),
        });
        self.publish_session(key, Arc::new(event(caught_up)), out);
        Ok(())
    }

    /// Resets `seen_before` for `agent` when its journal files are relaid on
    /// disk (e.g. replay).
    pub fn journal_relaid(&mut self, agent: AgentId) {
        self.journals.seen_before.remove(&agent);
    }

    /// The agent's journal, where the driver reads it.
    pub fn journal_dir(&self, agent: AgentId) -> PathBuf {
        journal_dir(&self.options.agents, agent)
    }
}

/// Reads up to [`INGEST_BATCH`] frames from `dir` using a reusable
/// [`journal::Reader`], checking `journal::end(dir)` for power-loss tail
/// truncation when `check_rewind` is true or the read ended short/torn.
/// Executed off the core thread by drivers.
pub fn read_journal_with_reader(
    reader: &mut journal::Reader,
    dir: &Path,
    cursor: u64,
    check_rewind: bool,
) -> JournalRead {
    reader.seek(cursor);
    let mut batch = match reader.read_up_to(INGEST_BATCH) {
        Ok(batch) => batch,
        Err(error) => {
            return JournalRead {
                cursor,
                error: Some(error.to_string()),
                ..JournalRead::default()
            };
        }
    };
    let mut seen = batch.seen;
    let mut rewind_to = None;
    if batch.frames.is_empty() && (check_rewind || batch.seen < cursor || batch.torn.is_some()) {
        match journal::end(dir) {
            Ok(end) if end < cursor => {
                rewind_to = Some(end);
                reader.seek(end);
                match reader.read_up_to(INGEST_BATCH) {
                    Ok(rewound) => {
                        seen = seen.max(end).max(rewound.seen);
                        batch = rewound;
                    }
                    Err(error) => {
                        return JournalRead {
                            cursor,
                            rewind_to,
                            seen: seen.max(end),
                            error: Some(error.to_string()),
                            ..JournalRead::default()
                        };
                    }
                }
            }
            Ok(_) => {}
            Err(error) => {
                return JournalRead {
                    cursor,
                    seen,
                    error: Some(error.to_string()),
                    ..JournalRead::default()
                };
            }
        }
    }
    let torn_incomplete = matches!(batch.torn, Some(journal::Torn { skipped: false, .. }));
    JournalRead {
        cursor,
        rewind_to,
        frames: batch.frames,
        more: batch.more,
        torn_incomplete,
        seen,
        error: None,
    }
}

/// Reads one batch from `agent`'s journal under `agents` using a fresh reader.
pub fn read_journal(agents: &Path, agent: AgentId, cursor: u64, check_rewind: bool) -> JournalRead {
    let dir = journal_dir(agents, agent);
    let mut reader = journal::Reader::new(&dir, cursor);
    read_journal_with_reader(&mut reader, &dir, cursor, check_rewind)
}

/// Deletes `agent`'s journal segments wholly below `below`, keeping the newest
/// [`KEPT_SEGMENTS`] for dumps. Executed off the core thread by drivers.
pub fn reclaim_journal(agents: &Path, agent: AgentId, below: u64) {
    let dir = journal_dir(agents, agent);
    let starts = match journal::reclaimable(&dir, below, KEPT_SEGMENTS) {
        Ok(starts) => starts,
        Err(error) => {
            tracing::warn!(%error, "listing journal segments failed");
            return;
        }
    };
    for start in starts {
        if let Err(error) = std::fs::remove_file(journal::segment_path(&dir, start)) {
            tracing::warn!(%error, start, "deleting an ingested journal segment failed");
        }
    }
}

/// Steps `daemon` with `input` and synchronously fulfills any
/// [`Output::ReadJournal`] / [`Output::ReclaimJournal`] outputs against
/// `daemon.options.agents`, for tests and synchronous model checkers.
pub fn step_with_journals(daemon: &mut Daemon, input: Input, out: &mut Vec<Output>) {
    let mut start = out.len();
    daemon.step(input, out);
    loop {
        let pending: Vec<Output> = out[start..]
            .iter()
            .filter(|output| {
                matches!(
                    output,
                    Output::ReadJournal { .. } | Output::ReclaimJournal { .. }
                )
            })
            .cloned()
            .collect();
        if pending.is_empty() {
            break;
        }
        start = out.len();
        for output in pending {
            match output {
                Output::ReadJournal {
                    agent,
                    read_id,
                    cursor,
                    check_rewind,
                } => {
                    let read = read_journal(&daemon.options.agents, agent, cursor, check_rewind);
                    daemon.step(
                        Input::JournalFrames {
                            agent,
                            read_id,
                            read: Box::new(read),
                        },
                        out,
                    );
                }
                Output::ReclaimJournal { agent, below } => {
                    reclaim_journal(&daemon.options.agents, agent, below);
                }
                _ => {}
            }
        }
    }
}

/// An agent's journal under `agents`: in the agent's directory.
pub fn journal_dir(agents: &Path, agent: AgentId) -> PathBuf {
    agent_dir(agents, agent).join(JOURNAL)
}

/// An agent's directory under `agents`, named by its id in the hyphenated
/// form.
pub fn agent_dir(agents: &Path, agent: AgentId) -> PathBuf {
    let mut name = String::with_capacity(36);
    for (at, byte) in agent.0.iter().enumerate() {
        if matches!(at, 4 | 6 | 8 | 10) {
            name.push('-');
        }
        name.push_str(&format!("{byte:02x}"));
    }
    agents.join(name)
}

#[cfg(test)]
mod tests {
    use store::{AgentRow, Sqlite};
    use wire::{Item, Step};

    use super::*;
    use crate::payload::{ClientRequest, Response};
    use crate::{CallId, Input, StartOptions};

    const OWN: [u8; 16] = *b"own-host-0000000";
    const AGENT: AgentId = AgentId(*b"agent-0000000000");

    struct Rig {
        daemon: Daemon,
        journal: journal::synthetic::SyntheticWriter,
        _dir: tempfile::TempDir,
    }

    fn rig() -> Rig {
        rig_with(1 << 30)
    }

    fn rig_with(segment_bytes: u64) -> Rig {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let mut store = Sqlite::open_in_memory(OWN).expect("a store opens");
        let row = AgentRow::new(AgentKey::new(OWN, AGENT.0), wire::Kind::Codex, "/src");
        store.put_agent(&row).expect("the store takes its agent");
        let daemon = Daemon::new(
            store,
            StartOptions {
                generation: 1,
                agents: dir.path().to_path_buf(),
                budget: crate::StepBudget::UNLIMITED,
                ..StartOptions::default()
            },
        );
        let journal =
            journal::synthetic::SyntheticWriter::open(daemon.journal_dir(AGENT), segment_bytes)
                .expect("the journal opens");
        Rig {
            daemon,
            journal,
            _dir: dir,
        }
    }

    fn item(n: usize) -> Step {
        Step {
            items: vec![Item {
                key: format!("k{n:03}"),
                text: "x".into(),
                at_ms: 1_000,
                ..Item::default()
            }],
            ..Step::default()
        }
    }

    fn step(daemon: &mut Daemon, input: Input) -> Vec<Output> {
        let mut out = Vec::new();
        super::step_with_journals(daemon, input, &mut out);
        out
    }

    /// The live answers to `call`, as the keys or markers they carry.
    fn answered(out: &[Output], to: CallId) -> Vec<String> {
        out.iter()
            .filter_map(|output| match output {
                Output::Answer {
                    call,
                    response: Response::Session(event),
                } if *call == to => Some(match &event.of {
                    Some(session_event::Of::Item(item)) => item.key.clone(),
                    Some(session_event::Of::CaughtUp(c)) => format!("caught_up r{}", c.revision),
                    Some(session_event::Of::Turn(entry)) => {
                        let turn = entry.turn.as_ref().expect("a turn event carries its turn");
                        let shown: Vec<&str> =
                            entry.shown.iter().map(|item| item.key.as_str()).collect();
                        match turn.ended_at_ms {
                            None if shown.is_empty() => format!("turn {} open", turn.id),
                            None => format!("turn {} open [{}]", turn.id, shown.join(" ")),
                            Some(_) => {
                                format!(
                                    "turn {} {} [{}]",
                                    turn.id,
                                    wire::TurnOutcome::try_from(turn.outcome)
                                        .unwrap_or_default()
                                        .as_str_name(),
                                    shown.join(" ")
                                )
                            }
                        }
                    }
                    other => format!("{other:?}"),
                }),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_backlog_is_read_a_batch_a_step_answered_after_its_commit_and_caught_up_once_per_hello() {
        let mut rig = rig();
        for n in 0..INGEST_BATCH + 10 {
            rig.journal
                .append(&item(n))
                .expect("the journal takes a step");
        }
        let subscribe = ClientRequest::SubscribeSession {
            agent_id: AGENT.0.to_vec(),
            tail: 10,
        };
        let call = CallId(1);
        step(
            &mut rig.daemon,
            Input::ClientCall {
                call,
                request: subscribe,
            },
        );
        step(&mut rig.daemon, Input::AgentHello { agent: AGENT });

        let first = step(&mut rig.daemon, Input::Nudge { agent: AGENT });
        let keys = answered(&first, call);
        assert_eq!(keys.len(), INGEST_BATCH, "one batch, each record once");
        assert_eq!(keys.first().map(String::as_str), Some("k000"));
        let key = AgentKey::new(OWN, AGENT.0);
        for answered in &keys {
            assert!(
                rig.daemon.store.get(&key, answered).unwrap().is_some(),
                "{answered} is answered only once the store holds it"
            );
        }
        assert!(first.contains(&Output::ArmTimer {
            id: TimerId::Ingest(AGENT),
            at_ms: 0,
        }));
        // The batch stops at its limit, but the read saw the whole journal.
        let end = journal::end(&rig.daemon.journal_dir(AGENT)).unwrap();
        assert!(first.contains(&Output::Ingested {
            agent: AGENT,
            report: Ingested {
                frames: INGEST_BATCH as u32,
                turn_ends: 0,
                kind: 0,
                provider: String::new(),
                picked: None,
                acp_sign_in: None,
                acp_catalogue: None,
                end: IngestEnd::More,
                seen: end,
                skipped: 0,
            },
        }));

        let rest = step(
            &mut rig.daemon,
            Input::Timer {
                id: TimerId::Ingest(AGENT),
            },
        );
        let mut tail: Vec<String> = (INGEST_BATCH..INGEST_BATCH + 10)
            .map(|n| format!("k{n:03}"))
            .collect();
        tail.push(format!("caught_up r{}", INGEST_BATCH + 10));
        assert_eq!(answered(&rest, call), tail, "the rest, then CaughtUp");
        assert!(
            rest.iter()
                .all(|output| !matches!(output, Output::ArmTimer { .. }))
        );

        rig.journal
            .append(&item(999))
            .expect("the journal takes a step");
        let again = step(&mut rig.daemon, Input::Nudge { agent: AGENT });
        assert_eq!(
            answered(&again, call),
            vec!["k999"],
            "CaughtUp is answered once per Hello"
        );
    }

    /// The inventory hears of a snapshot only when it changes what the row
    /// repeats. Most do not: the context meter moving is a snapshot of its
    /// own to every chat, and nothing to a fleet list.
    #[test]
    fn a_snapshot_that_leaves_the_row_as_it_was_tells_the_inventory_nothing() {
        let mut rig = rig();
        let call = CallId(1);
        step(
            &mut rig.daemon,
            Input::ClientCall {
                call,
                request: ClientRequest::SubscribeInventory,
            },
        );
        let snapshot = |phase: wire::Phase, used_tokens: u64| Step {
            snapshot: Some(wire::Snapshot {
                kind: wire::Kind::Codex as i32,
                status: Some(Box::new(wire::AgentStatus {
                    phase: phase as i32,
                    phase_since_ms: 1_000,
                    ..wire::AgentStatus::default()
                })),
                context: Some(wire::ContextMeter {
                    known: true,
                    used_tokens,
                    window_tokens: None,
                }),
                ..wire::Snapshot::default()
            }),
            ..Step::default()
        };
        let rows = |rig: &mut Rig, step_of: Step| -> Vec<i32> {
            rig.journal
                .append(&step_of)
                .expect("the journal takes a step");
            step(&mut rig.daemon, Input::Nudge { agent: AGENT })
                .iter()
                .filter_map(|output| match output {
                    Output::Answer {
                        call: to,
                        response: Response::Inventory(event),
                    } if *to == call => match &event.of {
                        Some(wire::inventory_event::Of::Agent(agent)) => {
                            Some(agent.status.as_ref().map_or(0, |status| status.phase))
                        }
                        _ => None,
                    },
                    _ => None,
                })
                .collect()
        };
        let working = wire::Phase::Working as i32;
        assert_eq!(
            rows(&mut rig, snapshot(wire::Phase::Working, 100)),
            [working]
        );
        assert_eq!(
            rows(&mut rig, snapshot(wire::Phase::Working, 200)),
            [] as [i32; 0],
            "only the meter moved"
        );
        assert_eq!(
            rows(&mut rig, snapshot(wire::Phase::Idle, 200)),
            [wire::Phase::Idle as i32]
        );
    }

    /// The step that ends an incarnation as suspended is committed while
    /// its process is still connected, and the row then reads suspended to
    /// every client. A person's input typed on that row asks for a wake,
    /// which must wait for the process to go and then start the next
    /// incarnation with the input first. Refused as live, it was handed to
    /// the closing process instead, which exits without answering it.
    #[test]
    fn a_wake_after_the_suspension_is_committed_waits_for_the_exit() {
        let mut rig = rig();
        let key = AgentKey::new(OWN, AGENT.0);
        let mut row = rig.daemon.store.agent(&key).unwrap().unwrap();
        row.incarnation = 1;
        rig.daemon.store.put_agent(&row).unwrap();
        step(&mut rig.daemon, Input::Swept);
        step(&mut rig.daemon, Input::AgentHello { agent: AGENT });
        rig.journal
            .append(&Step {
                incarnation_end: Some(wire::IncarnationEnd {
                    cause: wire::ExitCause::Suspended as i32,
                    detail: None,
                    ..Default::default()
                }),
                ..Step::default()
            })
            .expect("the journal takes a step");
        step(&mut rig.daemon, Input::Nudge { agent: AGENT });
        let row = rig.daemon.store.agent(&key).unwrap().unwrap();
        assert_eq!(row.exit_cause, wire::ExitCause::Suspended as i32);

        let call = CallId(1);
        let wake = crate::families::Resume {
            agent: AGENT,
            bootstrap: Some(wire::Bootstrap {
                of: Some(wire::bootstrap::Of::Prompt(wire::PromptSubmission {
                    experimental: Default::default(),
                    input_id: b"typed".to_vec(),
                    prompt: Some(wire::PromptInput {
                        text: "carry on".into(),
                        attachments: Vec::new(),
                    }),
                })),
            }),
            if_suspended: true,
        };
        let out = step(
            &mut rig.daemon,
            Input::ClientCall {
                call,
                request: ClientRequest::ResumeAgent(Box::new(wake)),
            },
        );
        assert!(
            !out.iter().any(
                |output| matches!(output, Output::EndCall { call: ended, .. } if *ended == call)
            ),
            "the wake waits for the exit rather than finding the agent live: {out:?}"
        );

        let gone = step(
            &mut rig.daemon,
            Input::ControlClosed {
                agent: AGENT,
                ended: crate::Ended::Exited,
            },
        );
        let unlock = gone.iter().find_map(|output| match output {
            Output::Job {
                id,
                op: crate::Job::AwaitUnlocked { agent, .. },
            } if *agent == AGENT => Some(*id),
            _ => None,
        });
        let unlock = unlock.unwrap_or_else(|| panic!("the wake goes on once it is gone: {gone:?}"));
        let unlocked = step(
            &mut rig.daemon,
            Input::JobDone {
                job: unlock,
                result: crate::payload::JobResult::Done,
            },
        );
        let asked = unlocked.iter().find_map(|output| match output {
            Output::Job {
                op: crate::Job::NextSpec { bootstrap, .. },
                ..
            } => Some(bootstrap.clone()),
            _ => None,
        });
        assert!(
            matches!(
                asked.flatten().and_then(|bootstrap| bootstrap.of),
                Some(wire::bootstrap::Of::Prompt(prompt)) if prompt.input_id == b"typed"
            ),
            "the next incarnation starts with the input: {unlocked:?}"
        );
    }

    #[test]
    fn a_turn_end_runs_a_drain_pass_once_the_sweep_is_done() {
        let mut rig = rig();
        let mut ended = item(0);
        ended.report = Some(wire::TurnReport::default());
        rig.journal
            .append(&ended)
            .expect("the journal takes a step");
        let drained = |out: &[Output]| {
            out.iter()
                .filter_map(|output| match output {
                    Output::Drained { pass, .. } => Some(*pass),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let out = step(&mut rig.daemon, Input::Nudge { agent: AGENT });
        assert_eq!(
            drained(&out),
            Vec::<u64>::new(),
            "nothing drains before the sweep"
        );
        assert_eq!(drained(&step(&mut rig.daemon, Input::Swept)), vec![1]);

        let mut again = item(1);
        again.report = Some(wire::TurnReport::default());
        rig.journal
            .append(&again)
            .expect("the journal takes a step");
        let out = step(&mut rig.daemon, Input::Nudge { agent: AGENT });
        assert_eq!(drained(&out), vec![2]);
    }

    #[test]
    fn a_failed_commit_answers_nothing_and_says_why() {
        let mut rig = rig();
        rig.journal
            .append(&item(0))
            .expect("the journal takes a step");
        let call = CallId(1);
        step(
            &mut rig.daemon,
            Input::ClientCall {
                call,
                request: ClientRequest::SubscribeSession {
                    agent_id: AGENT.0.to_vec(),
                    tail: 10,
                },
            },
        );
        rig.daemon
            .store
            .connection()
            .execute_batch(
                "CREATE TEMP TRIGGER cut BEFORE INSERT ON agents \
                 BEGIN SELECT RAISE(ABORT, 'cut'); END;",
            )
            .expect("the trigger installs");
        let out = step(&mut rig.daemon, Input::Nudge { agent: AGENT });
        assert!(answered(&out, call).is_empty());
        // The rolled-back statements still count as writes, so the step
        // may also make a checkpoint due.
        assert!(
            out.iter().any(|output| matches!(
                output,
                Output::Ingested {
                    report: Ingested {
                        end: IngestEnd::Failed(_),
                        ..
                    },
                    ..
                }
            )),
            "{out:?}"
        );
    }

    /// The dumps a step asked for.
    fn dumps_in(out: &[Output]) -> Vec<&crate::DumpReason> {
        out.iter()
            .filter_map(|output| match output {
                Output::Dump { reason } => Some(reason),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn an_answer_ahead_of_the_store_breaks_an_invariant_and_asks_for_a_dump_naming_it() {
        let mut rig = rig();
        let call = CallId(1);
        subscribed(&mut rig.daemon, call);
        let ahead = wire::SessionEvent {
            of: Some(session_event::Of::Item(Item {
                key: "k000".into(),
                revision: 7,
                ..Item::default()
            })),
        };
        // The shell hands over an event of this host's agent that its
        // store never committed.
        let out = step(
            &mut rig.daemon,
            Input::ShellSession {
                agent: AgentKey::new(OWN, AGENT.0),
                event: Arc::new(ahead),
            },
        );
        let dumps = dumps_in(&out);
        let [crate::DumpReason::Violation(violation)] = dumps[..] else {
            panic!("one dump for the violation: {dumps:?}");
        };
        println!("dump: {}", dumps[0]);
        assert_eq!(violation.invariant, crate::ANSWERED_UNCOMMITTED);
        assert!(
            violation.detail.contains("revision 7") && violation.detail.contains("through 0"),
            "{violation}"
        );

        // Committed, the same revisions break nothing.
        for n in 0..7 {
            rig.journal
                .append(&item(n))
                .expect("the journal takes a step");
        }
        let out = step(&mut rig.daemon, Input::Nudge { agent: AGENT });
        assert_eq!(answered(&out, call).len(), 7);
        assert_eq!(dumps_in(&out), Vec::<&crate::DumpReason>::new());
    }

    /// Whether a step handed the driver the serialized core.
    fn serialized(out: &[Output]) -> bool {
        out.iter()
            .any(|output| matches!(output, Output::Checkpoint { .. }))
    }

    /// The checkpoint's WAL job a step asked for.
    fn wal_job(out: &[Output]) -> Option<crate::JobId> {
        out.iter().find_map(|output| match output {
            Output::Job {
                id,
                op: crate::Job::CheckpointWal,
            } => Some(*id),
            _ => None,
        })
    }

    fn subscribed(daemon: &mut Daemon, call: CallId) {
        step(
            daemon,
            Input::ClientCall {
                call,
                request: ClientRequest::SubscribeSession {
                    agent_id: AGENT.0.to_vec(),
                    tail: 10,
                },
            },
        );
    }

    #[test]
    fn an_ingest_waits_out_the_wal_job_and_lands_at_the_drivers_word() {
        let mut rig = rig();
        let call = CallId(1);
        subscribed(&mut rig.daemon, call);
        rig.journal
            .append(&item(0))
            .expect("the journal takes a step");
        let first = step(&mut rig.daemon, Input::Nudge { agent: AGENT });
        assert_eq!(answered(&first, call), vec!["k000"]);
        let interval = crate::Settings::default().checkpoint_interval_ms;
        assert!(
            first.contains(&Output::ArmTimer {
                id: TimerId::Checkpoint,
                at_ms: interval,
            }),
            "a commit makes the next checkpoint due an interval on"
        );

        let started = step(
            &mut rig.daemon,
            Input::Timer {
                id: TimerId::Checkpoint,
            },
        );
        let wal = wal_job(&started).expect("the timer starts the WAL job");
        assert!(rig.daemon.checkpoints().holding());

        // While the WAL moves into the main file, the nudge waits.
        rig.journal
            .append(&item(1))
            .expect("the journal takes a step");
        let held = step(&mut rig.daemon, Input::Nudge { agent: AGENT });
        assert_eq!(answered(&held, call), Vec::<String>::new());
        assert_eq!(rig.daemon.checkpoints().held(), 1);
        let copied = step(
            &mut rig.daemon,
            Input::JobDone {
                job: wal,
                result: crate::payload::JobResult::Done,
            },
        );
        assert!(serialized(&copied), "the WAL job's end serializes the core");
        assert_eq!(answered(&copied, call), Vec::<String>::new());
        assert!(
            rig.daemon.checkpoints().taking(),
            "until the driver says its ring starts at that state"
        );

        // It lands at the driver's word, the next step, and the commit
        // makes the next checkpoint due; commits go ahead from there.
        let landed = step(&mut rig.daemon, Input::Checkpointed);
        assert_eq!(answered(&landed, call), vec!["k001"]);
        assert!(!rig.daemon.checkpoints().taking());
        assert!(
            landed.contains(&Output::ArmTimer {
                id: TimerId::Checkpoint,
                at_ms: interval,
            }),
            "the commit makes the next checkpoint due: {landed:?}"
        );
        rig.journal
            .append(&item(2))
            .expect("the journal takes a step");
        let during = step(&mut rig.daemon, Input::Nudge { agent: AGENT });
        assert_eq!(answered(&during, call), vec!["k002"]);
        assert_eq!(dumps_in(&during), Vec::<&crate::DumpReason>::new());
    }

    fn stamped(key: &str, turn: u64, at_ms: i64) -> Item {
        Item {
            key: key.into(),
            text: format!("text of {key}"),
            at_ms,
            turn,
            ..Item::default()
        }
    }

    fn opened(id: u64, at_ms: i64) -> wire::Turn {
        wire::Turn {
            id,
            started_at_ms: at_ms,
            ..wire::Turn::default()
        }
    }

    fn ended(id: u64, at_ms: i64, opened_by: &[&str], answer: &[&str]) -> wire::Turn {
        wire::Turn {
            ended_at_ms: Some(at_ms),
            outcome: wire::TurnOutcome::Completed as i32,
            opened_by: opened_by.iter().map(|key| (*key).into()).collect(),
            answer: answer.iter().map(|key| (*key).into()).collect(),
            ..opened(id, 1_000)
        }
    }

    /// Each record reaches the agent's streams in the order the commit made
    /// it: a turn's open before its first item, its end after its last with
    /// the items a folded turn draws, and the next turn's open after that
    /// end and before anything of it.
    #[test]
    fn turn_records_fan_out_as_turn_events_in_commit_order() {
        let mut rig = rig();
        let call = CallId(1);
        subscribed(&mut rig.daemon, call);
        step(&mut rig.daemon, Input::AgentHello { agent: AGENT });
        for frame in [
            Step {
                items: vec![stamped("p1", 1, 1_000)],
                turns: vec![opened(1, 1_000)],
                ..Step::default()
            },
            Step {
                items: vec![
                    stamped("work", 1, 1_100),
                    stamped("a1", 1, 1_200),
                    stamped("p2", 2, 1_300),
                ],
                turns: vec![ended(1, 1_200, &["p1"], &["a1"]), opened(2, 1_300)],
                ..Step::default()
            },
        ] {
            rig.journal
                .append(&frame)
                .expect("the journal takes a step");
        }
        let out = step(&mut rig.daemon, Input::Nudge { agent: AGENT });
        assert_eq!(
            answered(&out, call),
            [
                "turn 1 open",
                "p1",
                "work",
                "a1",
                "turn 1 TURN_OUTCOME_COMPLETED [p1 a1]",
                "turn 2 open",
                "p2",
                "caught_up r7",
            ]
        );
        assert_eq!(dumps_in(&out), Vec::<&crate::DumpReason>::new());
    }

    /// A process killed in a turn never lets its interpreter say the
    /// provider exited: the daemon, marking the agent ended with its own
    /// cause, ends the turn in the same write and tells its streams.
    #[test]
    fn a_killed_incarnations_open_turn_ends_exited() {
        let mut rig = rig();
        let call = CallId(1);
        subscribed(&mut rig.daemon, call);
        step(&mut rig.daemon, Input::AgentHello { agent: AGENT });
        rig.journal
            .append(&Step {
                items: vec![stamped("p1", 1, 1_000), stamped("run", 1, 4_000)],
                turns: vec![opened(1, 1_000)],
                ..Step::default()
            })
            .expect("the journal takes a step");
        step(&mut rig.daemon, Input::Nudge { agent: AGENT });

        let out = step(
            &mut rig.daemon,
            Input::ControlClosed {
                agent: AGENT,
                ended: crate::Ended::Exited,
            },
        );
        assert_eq!(answered(&out, call), ["turn 1 TURN_OUTCOME_EXITED []"]);
        let key = AgentKey::new(OWN, AGENT.0);
        let row = rig.daemon.store.agent(&key).unwrap().unwrap();
        assert_eq!(
            (row.lifecycle, row.exit_cause),
            (
                wire::Lifecycle::Exited as i32,
                wire::ExitCause::EndedUnexpectedly as i32
            )
        );
        let turn = rig.daemon.store.turn(&key, 1).unwrap().unwrap();
        assert_eq!(turn.outcome, wire::TurnOutcome::Exited as i32);
        assert_eq!(turn.ended_at_ms, Some(4_000), "ended at its newest item");
        assert_eq!(
            turn.revision,
            row.next_revision - 1,
            "the end takes the agent's next revision"
        );
        assert_eq!(dumps_in(&out), Vec::<&crate::DumpReason>::new());
    }

    /// A process killed while its agent streams leaves rows half written:
    /// the daemon ends the turn as it finds the process gone. Resumed, the
    /// next incarnation first closes what the last one left (agent-core's
    /// start replays the provider's exit before it reincarnates): it says
    /// the turn's end again and finalizes the streaming reply and the open
    /// ask, beside a loose boundary row. The turn was announced finished, so
    /// none of that changes it, and none of it is an interpreter's bug.
    #[test]
    fn a_resumed_incarnations_recovery_leaves_the_turn_the_kill_ended() {
        let mut rig = rig();
        let call = CallId(1);
        subscribed(&mut rig.daemon, call);
        step(&mut rig.daemon, Input::AgentHello { agent: AGENT });
        let prompt = Item {
            input_id: b"first".to_vec(),
            ..stamped("p1", 1, 1_000)
        };
        rig.journal
            .append(&Step {
                items: vec![prompt, stamped("ask", 1, 2_000), stamped("reply", 1, 3_000)],
                appends: vec![wire::Append {
                    key: "reply".into(),
                    text: " and the".into(),
                    ..wire::Append::default()
                }],
                // The running record names its prompt, as the interpreter
                // writes it.
                turns: vec![wire::Turn {
                    opened_by: vec!["p1".into()],
                    ..opened(1, 1_000)
                }],
                ..Step::default()
            })
            .expect("the journal takes a step");
        step(&mut rig.daemon, Input::Nudge { agent: AGENT });
        let out = step(
            &mut rig.daemon,
            Input::ControlClosed {
                agent: AGENT,
                ended: crate::Ended::Exited,
            },
        );
        assert_eq!(answered(&out, call), ["turn 1 TURN_OUTCOME_EXITED [p1]"]);
        let key = AgentKey::new(OWN, AGENT.0);
        let killed = rig.daemon.store.turn(&key, 1).unwrap().unwrap();
        let reply = rig.daemon.store.get(&key, "reply").unwrap().unwrap();

        // Resumed: the row is live in its next incarnation.
        let mut row = rig.daemon.store.agent(&key).unwrap().unwrap();
        row.lifecycle = wire::Lifecycle::Live as i32;
        row.incarnation += 1;
        rig.daemon.store.put_agent(&row).unwrap();
        step(&mut rig.daemon, Input::AgentHello { agent: AGENT });
        let mut finished = stamped("reply", 1, 3_500);
        finished.text = "text of reply and the rest".into();
        let mut dismissed = stamped("ask", 1, 3_500);
        dismissed.text = "dismissed".into();
        rig.journal
            .append(&Step {
                items: vec![dismissed, finished, stamped("boundary", 0, 3_500)],
                appends: vec![wire::Append {
                    key: "reply".into(),
                    text: " rest".into(),
                    ..wire::Append::default()
                }],
                turns: vec![wire::Turn {
                    outcome: wire::TurnOutcome::Exited as i32,
                    ..ended(1, 3_500, &["p1"], &[])
                }],
                ..Step::default()
            })
            .expect("the journal takes the recovery step");
        rig.journal
            .append(&Step {
                items: vec![stamped("p2", 2, 4_000)],
                turns: vec![opened(2, 4_000)],
                ..Step::default()
            })
            .expect("the journal takes the resume");
        let out = step(&mut rig.daemon, Input::Nudge { agent: AGENT });

        assert_eq!(dumps_in(&out), Vec::<&crate::DumpReason>::new());
        assert!(
            !answered(&out, call)
                .iter()
                .any(|told| told == "reply" || told == "ask" || told.starts_with("turn 1")),
            "nothing of the ended turn is told again: {:?}",
            answered(&out, call)
        );
        assert_eq!(rig.daemon.store.turn(&key, 1).unwrap().unwrap(), killed);
        assert_eq!(rig.daemon.store.get(&key, "reply").unwrap().unwrap(), reply);
        let boundary = rig.daemon.store.get(&key, "boundary").unwrap().unwrap();
        assert_eq!(boundary.turn, 0, "the boundary row is loose");
        assert_eq!(rig.daemon.store.get(&key, "p2").unwrap().unwrap().turn, 2);
    }

    /// An item stamped with a turn that has ended is filed loose, and the
    /// interpreter that wrote it is reported with a dump.
    #[test]
    fn an_item_after_its_turns_end_asks_for_a_dump_naming_it() {
        let mut rig = rig();
        rig.journal
            .append(&Step {
                items: vec![stamped("p1", 1, 1_000)],
                turns: vec![ended(1, 1_000, &["p1"], &[])],
                ..Step::default()
            })
            .expect("the journal takes a step");
        let out = step(&mut rig.daemon, Input::Nudge { agent: AGENT });
        assert_eq!(dumps_in(&out), Vec::<&crate::DumpReason>::new());
        rig.journal
            .append(&Step {
                items: vec![stamped("late", 1, 2_000)],
                ..Step::default()
            })
            .expect("the journal takes a step");
        let out = step(&mut rig.daemon, Input::Nudge { agent: AGENT });
        let dumps = dumps_in(&out);
        let [crate::DumpReason::Violation(violation)] = dumps[..] else {
            panic!("one dump for the violation: {dumps:?}");
        };
        assert_eq!(violation.invariant, crate::NEW_ITEM_IN_ENDED_TURN);
        assert!(violation.detail.contains("late"), "{violation}");
    }

    /// A client's stream opened by `tail` entries.
    fn subscribed_by(daemon: &mut Daemon, call: CallId, tail: u32) -> Vec<Output> {
        step(
            daemon,
            Input::ClientCall {
                call,
                request: ClientRequest::SubscribeSession {
                    agent_id: AGENT.0.to_vec(),
                    tail,
                },
            },
        )
    }

    /// What `answered` says, the opening's frame named rather than spelled.
    fn told(out: &[Output], to: CallId) -> Vec<String> {
        answered(out, to)
            .into_iter()
            .map(|told| match told {
                told if told.starts_with("Some(Opening(") => "opening".into(),
                told if told.starts_with("Some(Snapshot(") => "snapshot".into(),
                told => told,
            })
            .collect()
    }

    /// Commits each frame, in order, as one ingest.
    fn ingested(rig: &mut Rig, frames: Vec<Step>) -> Vec<Output> {
        step(&mut rig.daemon, Input::AgentHello { agent: AGENT });
        for frame in frames {
            rig.journal
                .append(&frame)
                .expect("the journal takes a step");
        }
        step(&mut rig.daemon, Input::Nudge { agent: AGENT })
    }

    /// A loose row, two finished turns and a running one, with a snapshot.
    fn three_turns() -> Vec<Step> {
        vec![
            Step {
                items: vec![stamped("hello", 0, 900)],
                snapshot: Some(wire::Snapshot {
                    kind: wire::Kind::Codex as i32,
                    body: vec![7],
                    ..wire::Snapshot::default()
                }),
                ..Step::default()
            },
            Step {
                items: vec![stamped("p1", 1, 1_000), stamped("w1", 1, 1_100)],
                turns: vec![opened(1, 1_000)],
                ..Step::default()
            },
            Step {
                items: vec![stamped("a1", 1, 1_200)],
                turns: vec![ended(1, 1_200, &["p1"], &["a1"])],
                ..Step::default()
            },
            Step {
                items: vec![stamped("p2", 2, 1_300), stamped("a2", 2, 1_400)],
                turns: vec![opened(2, 1_300)],
                ..Step::default()
            },
            Step {
                turns: vec![wire::Turn {
                    started_at_ms: 1_300,
                    ..ended(2, 1_400, &["p2"], &["a2"])
                }],
                ..Step::default()
            },
            Step {
                items: vec![stamped("p3", 3, 1_500), stamped("w3", 3, 1_600)],
                turns: vec![opened(3, 1_500)],
                ..Step::default()
            },
        ]
    }

    /// An opening is the snapshot, then the newest entries oldest
    /// first: a finished turn as one event with the items it draws, a loose
    /// row as itself, and the running turn as one entry, its record before
    /// its newest items.
    #[test]
    fn an_opening_is_the_snapshot_then_the_newest_entries() {
        let mut rig = rig();
        let out = ingested(&mut rig, three_turns());
        assert_eq!(dumps_in(&out), Vec::<&crate::DumpReason>::new());
        let opened = subscribed_by(&mut rig.daemon, CallId(1), 2);
        assert_eq!(
            told(&opened, CallId(1)),
            [
                "opening",
                "snapshot",
                "turn 2 TURN_OUTCOME_COMPLETED [p2 a2]",
                "turn 3 open",
                "p3",
                "w3",
                "caught_up r14",
            ]
        );
        let whole = subscribed_by(&mut rig.daemon, CallId(2), 48);
        assert_eq!(
            told(&whole, CallId(2)),
            [
                "opening",
                "snapshot",
                "hello",
                "turn 1 TURN_OUTCOME_COMPLETED [p1 a1]",
                "turn 2 TURN_OUTCOME_COMPLETED [p2 a2]",
                "turn 3 open",
                "p3",
                "w3",
                "caught_up r14",
            ]
        );
    }

    /// A chat opened mid-way through a long running turn gets it as one
    /// entry: its record with the prompt that opened it, then its newest
    /// items and nothing older of it. Paging older from there reads the
    /// finished turns before it, never its earlier work.
    #[test]
    fn an_opening_mid_way_through_a_long_turn_carries_its_prompt_and_newest_items() {
        let mut rig = rig();
        let mut frames = vec![
            Step {
                items: vec![stamped("p1", 1, 1_000), stamped("a1", 1, 1_100)],
                turns: vec![ended(1, 1_100, &["p1"], &["a1"])],
                ..Step::default()
            },
            Step {
                items: vec![stamped("p2", 2, 2_000)],
                turns: vec![wire::Turn {
                    opened_by: vec!["p2".into()],
                    ..opened(2, 2_000)
                }],
                ..Step::default()
            },
        ];
        for batch in 0..10 {
            frames.push(Step {
                items: (0..30)
                    .map(|n| stamped(&format!("w{}", batch * 30 + n), 2, 2_001))
                    .collect(),
                ..Step::default()
            });
        }
        let out = ingested(&mut rig, frames);
        assert_eq!(dumps_in(&out), Vec::<&crate::DumpReason>::new());

        let opened = told(&subscribed_by(&mut rig.daemon, CallId(1), 24), CallId(1));
        let newest: Vec<String> = (276..300).map(|n| format!("w{n}")).collect();
        assert_eq!(
            opened[..4],
            [
                "opening",
                "snapshot",
                "turn 1 TURN_OUTCOME_COMPLETED [p1 a1]",
                "turn 2 open [p2]"
            ]
        );
        assert_eq!(opened[4..opened.len() - 1], newest[..]);
        assert_eq!(opened.len(), 5 + wire::RUNNING_TURN_TAIL as usize);

        // Older than anything it holds: the finished turn, and nothing of
        // the running one's earlier work.
        let page = |daemon: &mut Daemon, call, before_order| {
            let out = step(
                daemon,
                Input::ClientCall {
                    call,
                    request: ClientRequest::ListEntries(wire::ListEntriesRequest {
                        agent_id: AGENT.0.to_vec(),
                        before_order,
                        page_size: 24,
                    }),
                },
            );
            out.into_iter()
                .find_map(|output| match output {
                    Output::Answer {
                        response: Response::Entries(page),
                        ..
                    } => Some(page),
                    _ => None,
                })
                .expect("the page is answered")
        };
        let below_the_prompt = page(&mut rig.daemon, CallId(2), Some(3));
        let below_the_newest = page(&mut rig.daemon, CallId(3), Some(279));
        for older in [below_the_prompt, below_the_newest] {
            let kinds: Vec<String> = older
                .entries
                .iter()
                .map(|entry| match &entry.of {
                    Some(wire::entry::Of::Turn(entry)) => {
                        format!("turn {}", entry.turn.as_ref().unwrap().id)
                    }
                    Some(wire::entry::Of::Item(item)) => item.key.clone(),
                    None => "nothing".into(),
                })
                .collect();
            assert_eq!(kinds, ["turn 1"]);
            assert!(older.exhausted);
        }
    }

    /// A stream hears each turn open and end as the
    /// commit makes them, and the running turn's items as they land.
    #[test]
    fn a_turn_event_announces_each_turn_open_and_end() {
        let mut rig = rig();
        subscribed_by(&mut rig.daemon, CallId(1), 48);
        let out = ingested(&mut rig, three_turns());
        let told = told(&out, CallId(1));
        let turns: Vec<&str> = told
            .iter()
            .map(String::as_str)
            .filter(|told| told.starts_with("turn "))
            .collect();
        assert_eq!(
            turns,
            [
                "turn 1 open",
                "turn 1 TURN_OUTCOME_COMPLETED [p1 a1]",
                "turn 2 open",
                "turn 2 TURN_OUTCOME_COMPLETED [p2 a2]",
                "turn 3 open",
            ],
            "{told:?}"
        );
        assert!(told.contains(&"w3".to_owned()), "{told:?}");
    }

    /// A turn's ending event carries in full the items its fold draws (its
    /// openers, steers and answer), and none of its work.
    #[test]
    fn the_ending_turn_event_carries_its_shown_items() {
        let mut rig = rig();
        subscribed_by(&mut rig.daemon, CallId(1), 48);
        let out = ingested(
            &mut rig,
            vec![
                Step {
                    items: vec![stamped("p1", 1, 1_000), stamped("w1", 1, 1_100)],
                    turns: vec![opened(1, 1_000)],
                    ..Step::default()
                },
                Step {
                    items: vec![stamped("s1", 1, 1_150), stamped("a1", 1, 1_200)],
                    turns: vec![wire::Turn {
                        steers: vec!["s1".into()],
                        ..ended(1, 1_200, &["p1"], &["a1"])
                    }],
                    ..Step::default()
                },
            ],
        );
        let key = AgentKey::new(OWN, AGENT.0);
        let entry = out
            .iter()
            .find_map(|output| match output {
                Output::Answer {
                    call: CallId(1),
                    response: Response::Session(event),
                } => match &event.of {
                    Some(session_event::Of::Turn(entry))
                        if entry.turn.as_ref().is_some_and(|t| t.ended_at_ms.is_some()) =>
                    {
                        Some(entry.clone())
                    }
                    _ => None,
                },
                _ => None,
            })
            .unwrap_or_else(|| panic!("the turn's end is told: {out:?}"));
        let stored: Vec<Item> = ["p1", "s1", "a1"]
            .iter()
            .map(|key_of| rig.daemon.store.get(&key, key_of).unwrap().unwrap())
            .collect();
        assert_eq!(entry.shown, stored);
    }

    /// If `ControlClosed` arrives while an older journal read (that missed the
    /// agent's final frame) is in flight, the stale EOF completion must kick
    /// off the queued reread before finalizing the exit so the final frame is
    /// committed.
    #[test]
    fn control_closed_during_in_flight_read_drains_final_frame_before_exit() {
        let mut rig = rig();
        // Start an off-thread read before the final frame is written.
        let mut out = Vec::new();
        rig.daemon.step(Input::Nudge { agent: AGENT }, &mut out);
        let first_read_id = out
            .iter()
            .find_map(|o| match o {
                Output::ReadJournal { agent, read_id, .. } if *agent == AGENT => Some(*read_id),
                _ => None,
            })
            .expect("nudge starts ReadJournal");
        // Agent writes its final item and closes control while the stale read
        // is still in flight.
        rig.journal.append(&item(99)).unwrap();
        out.clear();
        rig.daemon.step(
            Input::ControlClosed {
                agent: AGENT,
                ended: crate::families::Ended::Exited,
            },
            &mut out,
        );
        // Now the stale read returns EOF (0 frames, cursor 0).
        out.clear();
        rig.daemon.step(
            Input::JournalFrames {
                agent: AGENT,
                read_id: first_read_id,
                read: Box::new(JournalRead {
                    cursor: 0,
                    rewind_to: None,
                    frames: Vec::new(),
                    more: false,
                    torn_incomplete: false,
                    seen: 0,
                    error: None,
                }),
            },
            &mut out,
        );
        let second_read_id = out
            .iter()
            .find_map(|o| match o {
                Output::ReadJournal { agent, read_id, .. } if *agent == AGENT => Some(*read_id),
                _ => None,
            })
            .expect("stale EOF must trigger the queued reread");
        assert!(
            out.iter().any(|o| matches!(
                o,
                Output::Ingested { agent, report }
                    if *agent == AGENT && report.end == IngestEnd::More
            )),
            "waiters must stay pending until the reread finishes: {out:?}"
        );
        // Fulfill the follow-up read: the final item is committed!
        let reread = read_journal(&rig.daemon.options.agents, AGENT, 0, false);
        assert_eq!(reread.frames.len(), 1);
        out.clear();
        rig.daemon.step(
            Input::JournalFrames {
                agent: AGENT,
                read_id: second_read_id,
                read: Box::new(reread),
            },
            &mut out,
        );
        let key = AgentKey::new(OWN, AGENT.0);
        let kept = rig.daemon.store.get(&key, "k099").unwrap();
        assert!(kept.is_some(), "final item committed before exit");
    }

    #[test]
    fn stale_journal_frames_after_drop_and_resume_do_not_clobber_fresh_read() {
        let mut rig = rig();
        let mut out = Vec::new();
        rig.daemon.step(Input::Nudge { agent: AGENT }, &mut out);
        let stale_read_id = out
            .iter()
            .find_map(|o| match o {
                Output::ReadJournal { agent, read_id, .. } if *agent == AGENT => Some(*read_id),
                _ => None,
            })
            .expect("first nudge starts ReadJournal");

        // Agent is dropped while the first read is still in flight: closes the
        // reader and resolves any pending ingest waiters immediately.
        out.clear();
        rig.daemon.drop_journal_agent(AGENT, &mut out);
        assert!(
            out.iter()
                .any(|o| matches!(o, Output::CloseJournalReader { agent } if *agent == AGENT))
        );
        assert!(
            out.iter().any(|o| matches!(
                o,
                Output::Ingested { agent, report }
                    if *agent == AGENT && matches!(report.end, IngestEnd::Failed(_))
            )),
            "canceling an in-flight read must resolve ingest waiters: {out:?}"
        );

        // Agent resumes and kicks off a fresh read before the stale one returns.
        out.clear();
        rig.daemon.step(Input::Nudge { agent: AGENT }, &mut out);
        let fresh_read_id = out
            .iter()
            .find_map(|o| match o {
                Output::ReadJournal { agent, read_id, .. } if *agent == AGENT => Some(*read_id),
                _ => None,
            })
            .expect("resume nudge starts a fresh ReadJournal");
        assert_ne!(stale_read_id, fresh_read_id);

        // Stale read from before the drop arrives first: must be ignored without
        // disturbing the fresh in-flight read or committing anything.
        rig.journal.append(&item(100)).unwrap();
        let stale = read_journal(&rig.daemon.options.agents, AGENT, 0, false);
        assert_eq!(stale.frames.len(), 1);
        out.clear();
        rig.daemon.step(
            Input::JournalFrames {
                agent: AGENT,
                read_id: stale_read_id,
                read: Box::new(stale.clone()),
            },
            &mut out,
        );
        assert!(out.is_empty(), "stale read must emit nothing: {out:?}");
        let key = AgentKey::new(OWN, AGENT.0);
        assert!(rig.daemon.store.get(&key, "k100").unwrap().is_none());

        // Now the fresh read completes: its frames commit normally.
        out.clear();
        rig.daemon.step(
            Input::JournalFrames {
                agent: AGENT,
                read_id: fresh_read_id,
                read: Box::new(stale),
            },
            &mut out,
        );
        assert!(
            rig.daemon.store.get(&key, "k100").unwrap().is_some(),
            "fresh read commits after stale read was ignored"
        );
    }
}
