//! One open chat's state: the agent's entry and snapshot, the transcript
//! window, and this client's inputs.

mod history;
mod record;

use std::collections::{BTreeMap, BTreeSet};

pub use record::record;
use wire::{Agent, HostEntry, Input, Item, Kind, QueuedInput, SessionEvent, session_event};

use crate::Key;
use crate::body::{AgentState, ItemClass, OpenAsk};
use crate::inputs::{InputId, InputOutcome, InputState, InputWhat, Inputs, SentInput};
pub use crate::model::{
    Activity, ActivityKind, BlobStatus, Composer, Connection, JobStop, PhaseView, Waiting,
};
use crate::transcript::{Appended, Changed, Held, HeldTurn, Transcript, Unread};

/// Everything the driver forwards to a session.
#[derive(Clone, Debug, PartialEq)]
pub enum Msg {
    Event(SessionEvent),
    /// An older page of the outline (`ListEntries`), newest first,
    /// requested under `epoch`. A page requested before a Reset swap
    /// describes a transcript that is gone and is dropped.
    Entries {
        entries: Vec<wire::Entry>,
        exhausted: bool,
        epoch: u64,
    },
    /// A page of one turn's items (`ListItems` of the turn), oldest first,
    /// read because the reader opened it or asked for the running turn's
    /// earlier work; `done` when the turn's last item is in it. Under
    /// `epoch` as a page is.
    TurnItems {
        turn: u64,
        items: Vec<Item>,
        done: bool,
        epoch: u64,
    },
    /// A page of a turn's items (`ListItems`) was asked for under `epoch`;
    /// what it lands as, or why it failed, follows. Live revisions of the
    /// running turn's earlier work the window lacks are kept until then
    /// for the page to merge, which may have been answered without them.
    TurnAsked {
        turn: u64,
        epoch: u64,
    },
    /// Reading a turn's work failed, and why. Under `epoch` as a page is.
    TurnUnread {
        turn: u64,
        epoch: u64,
        why: Unread,
    },
    /// The reader closed a turn: a read of it that failed is tried again
    /// the next time it opens, and the running turn's earlier work goes
    /// back into its gap.
    TurnClosed {
        turn: u64,
    },
    /// The last reader left the chat. Which turns were open was theirs to
    /// know, so no turn is open to anyone now: the work read into the
    /// window for them goes, each turn keeping what it draws folded and
    /// the running turn its newest items, as a chat opens.
    Left,
    Connection(Connection),
    /// This client is sending an input: the optimistic row exists from now.
    Send(Input),
    /// What became of it.
    Sent(InputId, InputOutcome),
    /// The person discarded an input that was not confirmed.
    Discard(InputId),
    /// The agent's inventory row: lifecycle and the fleet's phase.
    Entry(Agent),
    /// The agent's host, for the header.
    Host(HostEntry),
    /// An attachment's bytes changed state in the driver's blob cache.
    Blob {
        hash: Vec<u8>,
        status: BlobStatus,
    },
    /// The reader left the newest row (false) or returned to it (true).
    /// Only the client knows where its reader is; this is how the window
    /// learns whether to trim its top or to hold what arrives.
    Following(bool),
    /// The driver reopened the stream for the reload a return asked for:
    /// what follows is a fresh tail, built apart and swapped in at CaughtUp.
    Reloading,
    /// The window's cap changed: a chat opened on screen widens it, and a
    /// session the fleet holds off screen narrows to a few rows, trimmed at
    /// once while the reader follows.
    Window(usize),
    /// A catalogue the driver fetched or held for the agent, with the hash
    /// it was fetched by.
    Catalogue {
        hash: Vec<u8>,
        catalogue: wire::Catalogue,
    },
}

/// What one update did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    /// Every key whose row may differ, including a run's members when its
    /// attributes moved, and nothing else.
    pub changed: Vec<Key>,
    /// Every turn whose record, or the work of it held, moved: the rows a
    /// folded or opened turn draws may differ.
    pub turns: Vec<u64>,
    /// An Append to a held item at another revision than its base: the
    /// driver answers with Get and feeds the item back. An Append for a key
    /// the client holds nothing for is dropped instead.
    pub need_get: Option<Key>,
    /// A Reset's transcript was swapped in: every row id may be new.
    pub reloaded: bool,
    /// Something outside the rows moved: the snapshot, entry, host, inputs,
    /// connection or caught-up state.
    pub session: bool,
    /// The reader returned after the head moved on past what the session
    /// holds: the driver reopens the stream with a fresh tail and says so
    /// with [`Msg::Reloading`].
    pub reload: bool,
    /// The transcript failed its own check at a Reset or a CaughtUp, saying
    /// how: the driver asks for a dump.
    pub broken: Option<String>,
}

/// A queued prompt as the composer draws it.
#[derive(Clone, Debug, PartialEq)]
pub struct QueueRow<'a> {
    pub entry: &'a QueuedInput,
    /// Sent now into the running turn, by the queue's word or by this
    /// client's Send now in flight; reads "steered" until its reflection.
    pub steered: bool,
}

/// One open chat. No I/O, no clock, no handles, no view state; never
/// persisted, because the runtime can re-serve every record it was built
/// from.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionState {
    agent: Agent,
    host: Option<HostEntry>,
    state: AgentState,
    /// The newest snapshot as it arrived: `state` is decoded from it, and a
    /// dump carries it so a replay decodes the same.
    snapshot: Option<wire::Snapshot>,
    /// The catalogue last fetched for the agent, with the hash it was
    /// fetched by; what it offers shows while
    /// the newest snapshot names its hash.
    catalogue: Option<(Vec<u8>, wire::Catalogue)>,
    transcript: Transcript,
    /// A Reset's fresh transcript, or a re-tail that does not meet the held
    /// window, swapped in at the next CaughtUp.
    pending: Option<Transcript>,
    /// The stream was reopened; a tail that leaves a gap above the head
    /// builds a pending transcript instead of appending.
    retail: bool,
    /// The re-tail under way has yet to bring the running turn's newest
    /// items: the first of them says where the work it brings again
    /// begins, and what the window holds of the turn below it goes.
    retail_owes_work: bool,
    /// The origin generation the window's rows belong to, or the pending
    /// transcript's while one builds: from the first stream's Opening, then
    /// from each Reset, which names the block it replaces the rows with.
    generation: Option<u64>,
    inputs: Inputs,
    caught_up: bool,
    detached: bool,
    connection: Connection,
    /// The incarnation a Send was rejected as exited under.
    exited_under: Option<u32>,
    epoch: u64,
    blobs: BTreeMap<Vec<u8>, BlobStatus>,
    /// The most rows the window keeps while the reader follows.
    cap: usize,
    /// Which change the session is at (see [`SessionState::revision`]).
    revision: Revision,
    /// The same without what grows apart from the window (see
    /// [`SessionState::window`]).
    window: Revision,
    /// The same for what is above the running turn (see
    /// [`SessionState::settled`]).
    settled: Revision,
    /// The reader is at the newest row, as the client last said.
    following: bool,
    /// What arrived above the head while the reader was in history.
    arrivals: Arrivals,
    /// The reader returned after the head moved on: a reload is owed, and
    /// the driver has not reopened the stream for it yet.
    reload_owed: bool,
}

/// Rows that arrived above the window's head while the reader was in
/// history, held apart so the window the reader is in does not move. They
/// continue the window without a gap, at most the window's cap of them;
/// past that, or past a gap, the session holds nothing more and remembers
/// only that the head moved on.
#[derive(Clone, Debug, Default, PartialEq)]
struct Arrivals {
    rows: BTreeMap<u64, Held>,
    by_key: BTreeMap<Key, u64>,
    /// Records of turns that ended above the window's head, by id.
    turns: BTreeMap<u64, wire::TurnEntry>,
    moved_on: bool,
    /// Counts every change, so an update can say the activity line and the
    /// affordance, which read these rows, may have moved.
    changes: u64,
}

impl Arrivals {
    fn clear(&mut self) {
        let changes = self.changes;
        *self = Arrivals::default();
        self.changes = changes + 1;
    }

    fn get(&self, key: &str) -> Option<&Held> {
        self.by_key.get(key).and_then(|order| self.rows.get(order))
    }

    fn key_for_input(&self, input_id: &[u8]) -> bool {
        self.rows
            .values()
            .any(|held| held.item.input_id == input_id)
    }

    /// Holds a row, or gives up holding when it would leave a gap or pass
    /// the cap.
    fn hold(&mut self, kind: Kind, item: Item, head: u64, cap: usize) {
        if self.moved_on {
            return;
        }
        if let Some(&order) = self.by_key.get(&item.key) {
            if self.rows[&order].item.revision < item.revision {
                let mut item = item;
                item.order = order;
                self.rows.insert(order, Held::new(kind, item));
                self.changes += 1;
            }
            return;
        }
        let next = self.rows.keys().next_back().copied().unwrap_or(head) + 1;
        if item.order < next {
            // One key per order: another key at a held order is not this
            // agent's history.
            return;
        }
        if item.order > next || self.rows.len() >= cap {
            self.give_up();
            return;
        }
        self.by_key.insert(item.key.clone(), item.order);
        self.rows.insert(item.order, Held::new(kind, item));
        self.changes += 1;
    }

    /// Holds nothing more: the head moved on past what can be held, and
    /// the reader's return reloads the window.
    fn give_up(&mut self) {
        self.clear();
        self.moved_on = true;
    }

    /// Holds a turn's record until the reader returns, unless the head has
    /// already moved on past what is held.
    fn hold_turn(&mut self, entry: wire::TurnEntry) {
        let Some(id) = entry.turn.as_ref().map(|turn| turn.id) else {
            return;
        };
        if self.moved_on {
            return;
        }
        self.turns.insert(id, entry);
        self.changes += 1;
    }

    fn append(&mut self, kind: Kind, append: &wire::Append) -> Appended {
        let Some(&order) = self.by_key.get(&append.key) else {
            return Appended::Dropped;
        };
        let held = &self.rows[&order];
        if held.item.revision >= append.revision {
            return Appended::Dropped;
        }
        if held.item.revision != append.base_revision {
            return Appended::NeedGet;
        }
        let mut item = held.item.clone();
        item.text.push_str(&append.text);
        item.revision = append.revision;
        self.rows.insert(order, Held::new(kind, item));
        self.changes += 1;
        Appended::Applied
    }
}

/// Which change a session is at: a number no other change of any session
/// in this process was given. It says nothing about what the session holds,
/// so two sessions holding the same are equal and print alike whatever
/// their histories.
#[derive(Clone, Copy)]
pub(crate) struct Revision(u64);

impl Revision {
    pub(crate) fn next() -> Revision {
        static CHANGES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Revision(CHANGES.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
    }
}

impl PartialEq for Revision {
    fn eq(&self, _: &Revision) -> bool {
        true
    }
}

impl std::fmt::Debug for Revision {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("_")
    }
}

impl SessionState {
    /// A session following the newest row, whose window keeps at most `cap`
    /// rows while it does.
    pub fn new(agent: Agent, cap: usize) -> SessionState {
        let kind = agent.kind();
        SessionState {
            // Until a snapshot arrives the phase is the entry's (see
            // `phase`), so this one is never read.
            state: AgentState {
                kind,
                ..AgentState::default()
            },
            agent,
            host: None,
            snapshot: None,
            catalogue: None,
            transcript: Transcript::new(kind),
            pending: None,
            retail: false,
            retail_owes_work: false,
            generation: None,
            inputs: Inputs::default(),
            caught_up: false,
            detached: false,
            connection: Connection::Connecting,
            exited_under: None,
            epoch: 0,
            blobs: BTreeMap::new(),
            cap: cap.max(1),
            following: true,
            arrivals: Arrivals::default(),
            reload_owed: false,
            revision: Revision::next(),
            window: Revision::next(),
            settled: Revision::next(),
        }
    }

    /// The most rows the window keeps while the reader follows.
    pub fn cap(&self) -> usize {
        self.cap
    }

    /// Whether the reader is at the newest row, as the client last said.
    pub fn following(&self) -> bool {
        self.following
    }

    /// Rows arrived above the window while the reader is in history: what
    /// the new-activity affordance shows from.
    pub fn arrivals_held(&self) -> bool {
        !self.following
            && (!self.arrivals.rows.is_empty()
                || !self.arrivals.turns.is_empty()
                || self.arrivals.moved_on)
    }

    /// How many rows arrived and are held outside the window.
    pub fn held_arrivals(&self) -> usize {
        self.arrivals.rows.len()
    }

    /// Whether the head moved on past what the session holds, so a return
    /// to the newest row reloads it.
    pub fn head_moved_on(&self) -> bool {
        self.arrivals.moved_on
    }

    /// How many older rows a page may bring: while the reader follows, only
    /// what fits under the cap, so a following client never fetches rows
    /// the next live row would trim; in history, any number.
    pub fn page_room(&self) -> Option<usize> {
        self.following
            .then(|| self.cap.saturating_sub(self.transcript.entries_len()))
    }

    pub fn kind(&self) -> Kind {
        self.agent.kind()
    }

    pub fn agent(&self) -> &Agent {
        &self.agent
    }

    pub fn host(&self) -> Option<&HostEntry> {
        self.host.as_ref()
    }

    /// What the agent can do: what its newest snapshot says, else, before
    /// its first, what its host says an agent of its provider and kind can
    /// do, else nothing beyond what every agent can.
    pub fn capabilities(&self) -> wire::AgentCapabilities {
        self.snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.capabilities.as_deref().cloned())
            .unwrap_or_else(|| crate::offered_capabilities(self.host.as_ref(), &self.agent))
    }

    /// What people call the agent's provider: its host's name for it, else
    /// its id.
    pub fn provider_name(&self) -> String {
        crate::provider_name(self.host.as_ref(), &self.agent)
    }

    /// The newest snapshot, decoded, with what the agent offers when its
    /// catalogue is held.
    pub fn agent_state(&self) -> &AgentState {
        &self.state
    }

    /// A catalogue fetched for the agent under `hash`, the hash it was
    /// fetched by. What it offers shows while the newest snapshot names it.
    /// Fetches can answer out of order, so a held catalogue the newest
    /// snapshot names is never replaced by one it does not name; any other
    /// is. Returns whether it was kept.
    pub fn set_catalogue(&mut self, hash: Vec<u8>, catalogue: wire::Catalogue) -> bool {
        self.revision = Revision::next();
        self.window = self.revision;
        let named = |hash: &[u8]| self.state.catalogue.as_deref() == Some(hash);
        if self.catalogue.as_ref().is_some_and(|(held, _)| named(held)) && !named(&hash) {
            return false;
        }
        self.catalogue = Some((hash, catalogue));
        self.offer();
        true
    }

    /// The hash of the catalogue held, whether or not the newest snapshot
    /// still names it.
    pub fn held_catalogue(&self) -> Option<&[u8]> {
        self.catalogue.as_ref().map(|(hash, _)| hash.as_slice())
    }

    fn offer(&mut self) {
        let offered = match &self.catalogue {
            Some((hash, catalogue)) if self.state.catalogue.as_ref() == Some(hash) => {
                catalogue.clone()
            }
            _ => wire::Catalogue::default(),
        };
        self.state.models = offered.models;
        self.state.commands = offered.commands;
        self.state.skills = offered.skills;
        self.state.permissions = offered.permissions;
        self.state.modes = offered.modes;
    }

    pub fn has_snapshot(&self) -> bool {
        self.snapshot.is_some()
    }

    /// The window on screen. During a Reset it is the old one, until the
    /// next CaughtUp swaps the fresh one in.
    pub fn transcript(&self) -> &Transcript {
        &self.transcript
    }

    pub fn reset_pending(&self) -> bool {
        self.pending.is_some()
    }

    pub fn inputs(&self) -> &Inputs {
        &self.inputs
    }

    pub fn caught_up(&self) -> bool {
        self.caught_up
    }

    /// The origin generation the rows belong to, once a stream named one.
    pub fn generation(&self) -> Option<u64> {
        self.generation
    }

    pub fn connection(&self) -> Connection {
        self.connection
    }

    /// Stamped on page requests; bumped at every Reset swap.
    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    /// The cursor of a page of older outline entries.
    pub fn oldest_entry(&self) -> Option<u64> {
        self.transcript.oldest_held()
    }

    pub fn blob(&self, hash: &[u8]) -> BlobStatus {
        self.blobs.get(hash).cloned().unwrap_or_default()
    }

    /// Whether any held row in the transcript (or its pending/arrival
    /// buffers) references `hash`.
    pub fn transcript_references_blob(&self, hash: &[u8]) -> bool {
        self.transcript
            .iter()
            .chain(self.arrivals.rows.values())
            .chain(self.pending.iter().flat_map(Transcript::iter))
            .any(|held| references(&held.item, hash))
    }

    /// What the person called the file `hash` that came with a message.
    pub fn attached_name(&self, hash: &[u8]) -> Option<&str> {
        self.transcript
            .iter()
            .chain(self.arrivals.rows.values())
            .find_map(|held| attached(&held.item.attachments, hash))
            .map(|blob| blob.name.as_str())
            .filter(|name| !name.is_empty())
    }

    /// Whether any held row or unsettled client input references `hash`.
    pub fn references_blob(&self, hash: &[u8]) -> bool {
        self.transcript_references_blob(hash)
            || self.inputs.iter().any(|sent| {
                matches!(
                    sent.state,
                    InputState::Sent | InputState::Queued | InputState::Uncertain
                ) && match &sent.what {
                    InputWhat::Prompt { attachments, .. } => {
                        attachments_reference(attachments, hash)
                    }
                    _ => false,
                }
            })
    }

    pub fn input_state(&self, id: &[u8]) -> Option<InputState> {
        self.inputs.get(id).map(|sent| sent.state.clone())
    }

    /// Whether the item an input became is held, in the window or among
    /// the rows arrived above it.
    pub fn holds_input(&self, id: &[u8]) -> bool {
        self.transcript.key_for_input(id).is_some() || self.arrivals.key_for_input(id)
    }

    fn exited(&self) -> bool {
        self.agent.lifecycle() == wire::Lifecycle::Exited || self.exited_under.is_some()
    }

    /// Caught up and the entry says live: whether a send goes now. Drafting
    /// is never gated; while the chat is not current a client refuses a
    /// send at once and keeps the draft (see [`Composer::Waiting`]). A
    /// subagent its parent's provider runs takes nothing from a composer. A
    /// sandbox takes them asleep, as they wake it. A
    /// new agent takes sends before its chat first streams: they wait for
    /// its first message and go after it.
    pub fn can_send(&self) -> bool {
        (self.caught_up || self.never_streamed() || self.wakes())
            && !self.exited()
            && !self.native()
    }

    /// The agent is in a sandbox, and what is sent to it wakes it: whether
    /// the chat is followed there just now holds nothing up.
    pub fn wakes(&self) -> bool {
        let host = self.host.as_ref();
        self.connection != Connection::Reconnecting
            && host.is_some_and(|host| host.is_sandbox() && host.reachable())
    }

    /// Nothing has streamed here yet, as in the chat of a new agent its
    /// host is still making: there is nothing to catch up on, and no link
    /// to wait for. That holds from the stream opening until its first
    /// snapshot too, which is one round trip later: a chat that read as
    /// catching up between them flickered from sending to waiting and back.
    pub fn never_streamed(&self) -> bool {
        self.connection != Connection::Reconnecting && !self.has_snapshot()
    }

    /// A subagent its parent's provider runs: no process, folder, terminal,
    /// settings or composer of its own (see [`Composer::Native`]).
    pub fn native(&self) -> bool {
        self.agent.native.is_some()
    }

    /// Stopping a provider subagent from its own chat: its own job, which
    /// its snapshot lists under the provider's id for it while it can be
    /// stopped. An agent that stops no single job stops no single subagent
    /// either, so lists none.
    pub fn native_stop(&self) -> JobStop {
        let Some(native) = &self.agent.native else {
            return JobStop::Unavailable;
        };
        let own = self.state.background.jobs.iter().find(|job| {
            job.kind() == wire::BackgroundKind::Subagent && job.key == native.provider_child_id
        });
        match own {
            _ if self.exited() || !self.capabilities().stops_job => JobStop::Unavailable,
            None => JobStop::Unavailable,
            Some(job) if job.key.is_empty() => JobStop::Unavailable,
            Some(job) if job.stopping => JobStop::Stopping,
            Some(job) if !job.stop_error.is_empty() => JobStop::Refused {
                key: job.key.clone(),
                error: job.stop_error.clone(),
            },
            Some(job) => JobStop::Offered {
                key: job.key.clone(),
            },
        }
    }

    pub fn composer(&self) -> Composer {
        // Whatever else holds, a provider subagent never takes a draft:
        // saying so beats saying the draft waits.
        if self.native() {
            Composer::Native {
                stop: self.native_stop(),
            }
        } else if self.exited() && self.capabilities().resumable {
            Composer::Resume
        } else if self.exited() {
            Composer::Ended
        } else if self.can_send() {
            Composer::Send
        } else if self.connection == Connection::Reconnecting {
            Composer::Waiting(Waiting::Reconnecting)
        } else if self.detached {
            Composer::Waiting(Waiting::Detached)
        } else {
            Composer::Waiting(Waiting::CatchingUp)
        }
    }

    pub fn phase(&self) -> PhaseView {
        if self.exited() {
            return PhaseView::Exited {
                cause: crate::exit_cause(self.host.as_ref(), &self.agent),
            };
        }
        // Suspended: live with no process, idle whatever snapshot an exit
        // left saying starting.
        if self.agent.exit_cause() == wire::ExitCause::Suspended {
            return PhaseView::Idle;
        }
        let phase = if self.has_snapshot() {
            self.state.phase
        } else {
            self.agent.phase()
        };
        match phase {
            wire::Phase::Starting => PhaseView::Starting,
            // A phase from a newer build reads as the quietest one.
            wire::Phase::Idle | wire::Phase::Unspecified => PhaseView::Idle,
            wire::Phase::Working => PhaseView::Working,
            wire::Phase::NeedsYou => PhaseView::NeedsYou,
        }
    }

    /// The asks to draw, head first. Before CaughtUp an ask is drawn only if
    /// the entry says needs_you, so an ask answered elsewhere does not flash
    /// from a cached snapshot.
    pub fn open_asks(&self) -> &[OpenAsk] {
        if !self.caught_up && !self.exited() && self.agent.phase() != wire::Phase::NeedsYou {
            return &[];
        }
        &self.state.asks
    }

    /// An exited agent's open asks are drawn dismissed.
    pub fn asks_dismissed(&self) -> bool {
        self.exited()
    }

    /// This client's newest answer to an ask, while the card shows it.
    pub fn answering(&self, ask_key: &str) -> Option<&SentInput> {
        self.inputs
            .iter()
            .rev()
            .find(|sent| matches!(&sent.what, InputWhat::Answer { ask_key: key } if key == ask_key))
    }

    /// The shared queue as the composer draws it. An entry this client holds
    /// as uncertain is not shown as queued: it is drawn once, as not
    /// confirmed, until it is resolved.
    pub fn queue(&self) -> Vec<QueueRow<'_>> {
        self.state
            .queue
            .iter()
            .filter_map(|entry| {
                let own = self.inputs.get(&entry.input_id);
                if own.is_some_and(|sent| sent.state == InputState::Uncertain) {
                    return None;
                }
                let sending_now = self.inputs.iter().any(|sent| {
                    sent.state == InputState::Sent
                        && matches!(&sent.what, InputWhat::SendNow { target } if *target == entry.input_id)
                });
                Some(QueueRow { entry, steered: entry.steer || sending_now })
            })
            .collect()
    }

    /// Inputs to draw as "not confirmed", with resend and discard.
    pub fn not_confirmed(&self) -> impl Iterator<Item = &SentInput> {
        self.inputs
            .iter()
            .filter(|sent| sent.state == InputState::Uncertain)
    }

    /// Prompts to draw optimistically: sent and not yet reflected or queued.
    pub fn sending(&self) -> impl Iterator<Item = &SentInput> {
        self.inputs.iter().filter(|sent| {
            sent.state == InputState::Sent && matches!(sent.what, InputWhat::Prompt { .. })
        })
    }

    /// The activity line, derived from the newest items and the phase.
    pub fn activity(&self) -> Option<Activity> {
        if self.exited() || self.phase() != PhaseView::Working {
            return None;
        }
        let transcript = &self.transcript;
        // Arrivals held above the window are the newest rows there are.
        let newest_first = || {
            self.arrivals
                .rows
                .values()
                .rev()
                .chain(transcript.iter().rev())
        };
        let running_tasks = self
            .state
            .active_tasks
            .iter()
            .filter(|task| task.state() == wire::TaskState::Running)
            .count() as u32;
        // The running turn's items are the newest held, each stamped with
        // it: the subagent calls among them still run. Its record, which a
        // stream carries before any of its items, says when it started.
        // Counted only when the newest item does not settle the line: it
        // walks the whole turn, and every screen of a streaming chat asks.
        let turn = newest_first().next().map(|held| held.item.turn);
        let subagents = || {
            let calls = newest_first()
                .take_while(|held| Some(held.item.turn) == turn)
                .filter(|held| matches!(&held.class, ItemClass::Tool(tool) if tool.subagent));
            (calls.count() as u32).max(running_tasks)
        };
        let turn_start = self
            .running_turn()
            .map_or(self.state.at_ms, |turn| turn.started_at_ms);
        // Waiting on background work and nothing else: the agent level
        // says how many jobs run, not that the agent works. A provider
        // subagent's own job is the subagent itself, not work it waits on.
        let own = self
            .agent
            .native
            .as_ref()
            .map(|native| &native.provider_child_id);
        let jobs = self
            .state
            .background
            .jobs
            .iter()
            .filter(|job| !(job.kind() == wire::BackgroundKind::Subagent && Some(&job.key) == own))
            .count() as u32;
        let idle_kind = || {
            if jobs > 0 {
                ActivityKind::Background { jobs }
            } else {
                ActivityKind::Working
            }
        };
        let at = |since_ms: i64, kind| Activity {
            kind,
            since_ms,
            turn_since_ms: turn_start,
        };
        let Some(newest) = newest_first().find(|held| held.class != ItemClass::Ask) else {
            return Some(at(turn_start, idle_kind()));
        };
        let since = newest.item.at_ms;
        Some(match &newest.class {
            ItemClass::Retrying {
                attempt,
                max_attempts,
                retry_at_ms,
            } => at(
                since,
                ActivityKind::Retrying {
                    attempt: *attempt,
                    max_attempts: *max_attempts,
                    retry_at_ms: *retry_at_ms,
                },
            ),
            ItemClass::Compacting => at(since, ActivityKind::Compacting),
            ItemClass::SafetyCheck => at(since, ActivityKind::SafetyCheck),
            ItemClass::Thinking { complete: false } => at(since, ActivityKind::Thinking),
            ItemClass::Tool(tool) if tool.in_flight && !tool.subagent => at(
                since,
                ActivityKind::Running {
                    key: newest.item.key.clone(),
                },
            ),
            class => match subagents() {
                0 if matches!(class, ItemClass::Prose { complete: false }) => {
                    // Text being written is the agent at work, whatever runs
                    // beside.
                    at(turn_start, ActivityKind::Working)
                }
                0 => at(turn_start, idle_kind()),
                count => at(turn_start, ActivityKind::Subagents { count }),
            },
        })
    }

    /// The running turn's record: the transcript's, or, while the reader is
    /// in history, one held apart above it.
    fn running_turn(&self) -> Option<&wire::Turn> {
        let held = self
            .arrivals
            .turns
            .values()
            .next_back()
            .and_then(|entry| entry.turn.as_ref());
        let window = self.transcript.running_turn().map(|turn| &turn.record);
        [held, window]
            .into_iter()
            .flatten()
            .max_by_key(|turn| turn.id)
            .filter(|turn| turn.ended_at_ms.is_none())
    }

    /// Which change the session is at: it moves with every message and
    /// catalogue the session takes, and no two changes of any session in
    /// this process share one, so what a reader built from the session (a
    /// chat's feed) still holds while the number has not moved.
    pub fn revision(&self) -> u64 {
        self.revision.0
    }

    /// Which change the session is at, but for a row growing apart from the
    /// window: a reply that goes on while the reader is in history. That
    /// comes in many small pieces, and the window may hold thousands of rows
    /// by then, so what is built from those alone is kept by this number.
    pub fn window(&self) -> u64 {
        self.window.0
    }

    /// Whether it is more text for a row that is not in the window, which
    /// leaves the window as it was, whatever becomes of it.
    fn grows_apart(&self, msg: &Msg) -> bool {
        let Msg::Event(event) = msg else { return false };
        matches!(&event.of, Some(session_event::Of::Append(append))
            if self.transcript.get(&append.key).is_none())
    }

    /// Which change the transcript above the running turn is at. It stands
    /// while that turn's own work comes and grows, which is most of what a
    /// chat hears, so what was built from the rest need not be looked
    /// through for each piece of a reply. The person's own words and the
    /// turn's start and end move it.
    pub fn settled(&self) -> u64 {
        self.settled.0
    }

    pub fn update(&mut self, msg: Msg) -> Outcome {
        let apart = self.grows_apart(&msg);
        self.revision = Revision::next();
        if !apart {
            self.window = self.revision;
        }
        let ran = self.transcript.running_turn().map(HeldTurn::id);
        let mut outcome = Outcome::default();
        let mut changed = Changed::default();
        match msg {
            Msg::Event(event) => self.event(event, &mut changed, &mut outcome),
            Msg::Entries {
                entries,
                exhausted,
                epoch,
            } => {
                if epoch == self.epoch {
                    let marks = self.transcript.marks().map(<[u64]>::len);
                    self.transcript
                        .entries_page(entries, exhausted, &mut changed);
                    outcome.session = self.transcript.marks().map(<[u64]>::len) != marks;
                }
            }
            Msg::TurnItems {
                turn,
                items,
                done: _,
                epoch,
            } => {
                // Whether the turn is whole is what its held items say:
                // `done` only tells the driver to stop reading.
                if epoch == self.epoch {
                    self.transcript.turn_items(turn, items, &mut changed);
                }
            }
            Msg::TurnAsked { turn, epoch } => {
                if epoch == self.epoch {
                    self.transcript.asked(turn);
                }
            }
            Msg::TurnUnread { turn, epoch, why } => {
                if epoch == self.epoch {
                    self.transcript.unread(turn, Some(why), &mut changed);
                }
            }
            Msg::TurnClosed { turn } => self.transcript.close(turn, &mut changed),
            Msg::Left => {
                self.transcript.close_all(&mut changed);
                self.blobs.clear();
            }
            Msg::Connection(connection) => {
                self.connection = connection;
                if connection == Connection::Reconnecting {
                    self.caught_up = false;
                    self.reopened();
                }
                outcome.session = true;
            }
            Msg::Send(input) => {
                let id = input.input_id.clone();
                let to_feed = matches!(self.phase(), PhaseView::Idle | PhaseView::Starting)
                    && self.queue().is_empty();
                outcome.session = self.inputs.push(input);
                if outcome.session
                    && let Some(sent) = self.inputs.get_mut(&id)
                {
                    sent.in_feed = to_feed;
                }
                // A reflection can beat the optimistic row only on a resend
                // of a known id, which the push refuses.
            }
            Msg::Sent(id, result) => outcome.session = self.sent(&id, result),
            Msg::Discard(id) => outcome.session = self.inputs.remove(&id),
            Msg::Entry(agent) => {
                if agent.lifecycle() == wire::Lifecycle::Live
                    && self
                        .exited_under
                        .is_some_and(|incarnation| agent.incarnation > incarnation)
                {
                    self.exited_under = None;
                }
                self.agent = agent;
                outcome.session = true;
            }
            Msg::Host(host) => {
                self.host = Some(host);
                outcome.session = true;
            }
            Msg::Blob { hash, status } => {
                if self.blob(&hash) != status {
                    for held in self.transcript.iter() {
                        if references(&held.item, &hash) {
                            changed.key(&held.item.key);
                        }
                    }
                    if status == BlobStatus::Missing {
                        self.blobs.remove(&hash);
                    } else {
                        self.blobs.insert(hash, status);
                    }
                }
            }
            Msg::Following(following) => self.follow(following, &mut changed, &mut outcome),
            Msg::Window(cap) => {
                self.cap = cap.max(1);
                self.trim(&mut changed);
            }
            Msg::Catalogue { hash, catalogue } => {
                outcome.session = self.set_catalogue(hash, catalogue);
            }
            Msg::Reloading => {
                // Every reopened stream re-tails; a reload builds apart.
                self.retail = true;
                self.retail_owes_work = true;
                if self.reload_owed {
                    self.reload_owed = false;
                    self.pending = Some(Transcript::new(self.kind()));
                    outcome.session = true;
                }
            }
        }
        (outcome.changed, outcome.turns) = changed.into_parts();
        let transcript = &self.transcript;
        let working = |key: &Key| {
            let held = transcript.get(key);
            held.is_some_and(|held| Some(held.item.turn) == ran && !held.item.from_person)
        };
        let stands = transcript.running_turn().map(HeldTurn::id) == ran
            && outcome.turns.iter().all(|turn| Some(*turn) == ran)
            && outcome.changed.iter().all(working);
        if !stands {
            self.settled = Revision::next();
        }
        outcome
    }

    fn event(&mut self, event: SessionEvent, changed: &mut Changed, outcome: &mut Outcome) {
        let Some(event) = event.of else { return };
        let arrivals = self.arrivals.changes;
        self.apply_event(event, changed, outcome);
        if self.arrivals.changes != arrivals {
            outcome.session = true;
        }
    }

    fn apply_event(
        &mut self,
        event: session_event::Of,
        changed: &mut Changed,
        outcome: &mut Outcome,
    ) {
        use session_event::Of;
        match event {
            Of::Snapshot(snapshot) => {
                self.state = AgentState::from_snapshot(self.kind(), &snapshot);
                self.offer();
                self.snapshot = Some(snapshot);
                self.queue_moved();
                outcome.session = true;
            }
            Of::Item(item) => {
                if item.from_person {
                    self.building().mark(item.order);
                    outcome.session = true;
                }
                let settles = !item.input_id.is_empty();
                let input_id = item.input_id.clone();
                let visible = self.item(item, changed);
                if settles && self.reflected(&input_id, visible) {
                    outcome.session = true;
                }
            }
            // A finished turn's shown items reflect inputs as items do: an
            // outline catch-up may bring a prompt only inside its turn.
            Of::Turn(entry) => {
                for item in entry.shown.iter().filter(|item| item.from_person) {
                    self.building().mark(item.order);
                    outcome.session = true;
                }
                let inputs: Vec<(Key, Vec<u8>)> = entry
                    .shown
                    .iter()
                    .filter(|item| !item.input_id.is_empty())
                    .map(|item| (item.key.clone(), item.input_id.clone()))
                    .collect();
                self.turn_entry(entry, changed);
                for (key, input_id) in inputs {
                    let visible = self.pending.is_none() && self.transcript.get(&key).is_some();
                    if self.reflected(&input_id, visible) {
                        outcome.session = true;
                    }
                }
            }
            Of::Append(append) => {
                let kind = self.kind();
                let target = if let Some(pending) = &mut self.pending {
                    pending.append(&append, &mut Changed::default())
                } else if self.transcript.get(&append.key).is_some() {
                    self.transcript.append(&append, changed)
                } else if self.arrivals.get(&append.key).is_some() {
                    self.arrivals.append(kind, &append)
                } else {
                    // Nothing held for the key: the row is below the window
                    // or let go of, and comes whole when it is read again.
                    Appended::Dropped
                };
                if target == Appended::NeedGet {
                    outcome.need_get = Some(append.key);
                }
            }
            Of::CaughtUp(_) => {
                self.caught_up = true;
                self.detached = false;
                self.retail = false;
                self.retail_owes_work = false;
                if let Some(fresh) = self.pending.take() {
                    self.swap(fresh, changed);
                    outcome.reloaded = true;
                }
                self.trim(changed);
                self.resolve_uncertain();
                outcome.session = true;
                outcome.broken = self.transcript.check().err();
            }
            Of::Lagged(_) => {
                self.caught_up = false;
                self.reopened();
                outcome.session = true;
            }
            Of::Reset(reset) => {
                // The transcript as it stood before the origin's history
                // changed under it.
                outcome.broken = self.transcript.check().err();
                self.caught_up = false;
                self.generation = Some(reset.generation);
                self.pending = Some(Transcript::new(self.kind()));
                outcome.session = true;
            }
            Of::Detached(_) => {
                self.caught_up = false;
                self.detached = true;
                outcome.session = true;
            }
            Of::Marks(marks) => {
                self.building().set_marks(Some(marks.orders));
                outcome.session = true;
            }
            // A stream reopened under another generation follows a Reset
            // the gap in the stream may have carried: the rows held are of
            // a history the origin no longer has, so the tail is built
            // apart and swapped in at CaughtUp.
            Of::Opening(opening) => {
                let known = self.generation.replace(opening.generation);
                if known.is_some_and(|known| known != opening.generation) {
                    self.caught_up = false;
                    self.pending = Some(Transcript::new(self.kind()));
                    outcome.session = true;
                }
            }
        }
    }

    /// The transcript what arrives belongs to: the one being built apart
    /// while there is one, else the window.
    fn building(&mut self) -> &mut Transcript {
        self.pending.as_mut().unwrap_or(&mut self.transcript)
    }

    /// A transcript to build apart for a re-tail that does not meet the
    /// window: the same chat, so its messages are where the stream has just
    /// said they are.
    fn apart(&self) -> Transcript {
        let mut fresh = Transcript::new(self.kind());
        fresh.set_marks(self.transcript.marks().map(<[u64]>::to_vec));
        fresh
    }

    /// Applies an item to the transcript it belongs to; true when that is the
    /// one on screen.
    fn item(&mut self, item: Item, changed: &mut Changed) -> bool {
        if let Some(pending) = &mut self.pending {
            pending.upsert(item, &mut Changed::default());
            return false;
        }
        let kind = self.kind();
        self.retailed_work(&item, changed);
        if self.transcript.get(&item.key).is_none()
            && let Some(head) = self.transcript.head()
            && item.order > head
        {
            if self.arrivals.get(&item.key).is_some() || !self.following {
                // In history the window stays put: what arrives above it
                // is held apart.
                self.arrivals.hold(kind, item, head, self.cap);
                return false;
            }
            if self.arrivals.moved_on {
                // Back at the newest row with the reload on its way.
                return false;
            }
        }
        let beyond = self.retail
            && self.transcript.get(&item.key).is_none()
            && self
                .transcript
                .head()
                .is_some_and(|head| item.order > head + 1);
        // The running turn's newest items go above a gap of its own when
        // they do not meet what the window holds of it (`retailed_work` let
        // go of the work below them); any other item past the head leaves
        // a gap the window cannot hold.
        let running = self
            .transcript
            .running_turn()
            .is_some_and(|turn| turn.id() == item.turn);
        let gap = beyond && !running;
        if gap {
            // A re-tail that does not meet the held window: build it apart
            // and swap it in at CaughtUp, as for a Reset.
            let mut fresh = self.apart();
            fresh.upsert(item, &mut Changed::default());
            self.pending = Some(fresh);
            return false;
        }
        self.transcript.upsert(item, changed);
        self.trim(changed);
        true
    }

    /// Applies a turn's record to the transcript it belongs to. One that
    /// ended above the head while the reader is in history is held apart
    /// with the rows that arrived there, unless it ended while the stream
    /// was down with work of it held, which may since have changed: then
    /// the window stays as the reader sees it and their return reloads it.
    /// On a re-tail, one that does not meet the held window starts a
    /// transcript built apart.
    fn turn_entry(&mut self, entry: wire::TurnEntry, changed: &mut Changed) {
        let Some(record) = entry.turn.as_ref() else {
            return;
        };
        if let Some(pending) = &mut self.pending {
            pending.apply_turn(entry, &mut Changed::default());
            return;
        }
        let finished = record.ended_at_ms.is_some();
        // A turn that ends in a re-tail ran on while the stream was down:
        // what the window held of its work may have been revised since, and
        // the tail carries only what the turn draws folded. Its other items
        // go, as a copy keeps only final items of a finished turn, so
        // reading the turn reads what its owner holds. So does one that
        // ends while the stream is detached: the copy serving it lost its
        // owner, and its catch-up brings a turn that ended meanwhile as its
        // entry alone, without the revisions its work had while the copy
        // was away. One that ended while the stream was current holds its
        // final items and keeps them.
        let shown: Vec<Key> = record
            .opened_by
            .iter()
            .chain(&record.steers)
            .chain(&record.answer)
            .chain(&record.presented)
            .cloned()
            .collect();
        let stale = (self.retail || self.detached)
            && finished
            && !self
                .transcript
                .turn(record.id)
                .is_some_and(|held| held.finished())
            && self
                .transcript
                .iter()
                .chain(self.arrivals.rows.values())
                .any(|held| held.item.turn == record.id && !shown.contains(&held.item.key));
        let head = self.transcript.head();
        // Of the running turn the entry carries what opened and steered it,
        // which may lie above the head: held apart while the reader is in
        // history, and on a re-tail that does not meet the window built
        // apart, as an ended turn's are.
        let reaches = match finished {
            true => record.last_order,
            false => entry
                .shown
                .iter()
                .map(|item| item.order)
                .chain([record.first_order])
                .max()
                .unwrap_or(0),
        };
        if let Some(head) = head
            && reaches > head
        {
            if !self.following || self.arrivals.turns.contains_key(&record.id) {
                if stale {
                    // The reader is in history, perhaps in this turn's
                    // work: it stays as drawn until they return, and then
                    // a reload brings the turn as its owner ended it.
                    self.arrivals.give_up();
                } else {
                    self.arrivals.hold_turn(entry);
                }
                return;
            }
            if self.arrivals.moved_on {
                return;
            }
            if self.retail && record.first_order > head + 1 {
                let mut fresh = self.apart();
                fresh.apply_turn(entry, &mut Changed::default());
                self.pending = Some(fresh);
                return;
            }
            // A re-tail whose running turn steered past what the window
            // holds of it: its newest items will not meet the window
            // either.
            if self.retail
                && !finished
                && reaches > head + 1
                && self
                    .transcript
                    .running_turn()
                    .is_some_and(|held| held.id() == record.id)
            {
                self.forget_running_work(record, changed);
            }
        }
        if stale {
            let shown: Vec<&Key> = shown.iter().collect();
            self.transcript.forget_work(record.id, &shown, changed);
        }
        self.transcript.apply_turn(entry, changed);
        self.trim(changed);
    }

    /// A re-tail brings the running turn as an opening does: its record,
    /// then its newest items. `item` is the first of those, so the work the
    /// window holds of the turn below it is not brought again, and may have
    /// been revised while the stream was down (a step that was running then
    /// and has ended since): it goes into the turn's gap, to be read from
    /// its owner like any earlier work. In history the window stays as the
    /// reader sees it, and their return reloads it.
    fn retailed_work(&mut self, item: &Item, changed: &mut Changed) {
        if !self.retail_owes_work {
            return;
        }
        let Some(record) = self
            .transcript
            .running_turn()
            .filter(|turn| turn.id() == item.turn)
            .map(|turn| turn.record.clone())
        else {
            return;
        };
        self.retail_owes_work = false;
        let inputs: Vec<&Key> = record.opened_by.iter().chain(&record.steers).collect();
        if !self
            .transcript
            .holds_work_below(record.id, item.order, &inputs)
        {
            return;
        }
        if self.following {
            self.transcript
                .forget_work_below(record.id, item.order, &inputs, changed);
        } else {
            self.arrivals.give_up();
        }
    }

    /// Lets go of the running turn's work but its first item and what
    /// opened and steered it, as `record` names them.
    fn forget_running_work(&mut self, record: &wire::Turn, changed: &mut Changed) {
        let inputs: Vec<&Key> = record.opened_by.iter().chain(&record.steers).collect();
        self.transcript.forget_work(record.id, &inputs, changed);
    }

    /// The stream ended and the driver opens it again with a fresh tail. A
    /// transcript being built apart starts over: the tail that follows is
    /// its whole, and what it held may not meet it.
    fn reopened(&mut self) {
        self.retail = true;
        self.retail_owes_work = true;
        let kind = self.kind();
        if let Some(pending) = &mut self.pending {
            *pending = Transcript::new(kind);
        }
    }

    /// While the reader follows, the window keeps only the newest rows.
    fn trim(&mut self, changed: &mut Changed) {
        if self.following && self.pending.is_none() {
            self.transcript.trim(self.cap, changed);
        }
    }

    /// The reader moved to or from the newest row. Leaving holds what
    /// arrives from now; returning releases what was held when it all was
    /// and continues the window, and otherwise asks the driver for a reload.
    fn follow(&mut self, following: bool, changed: &mut Changed, outcome: &mut Outcome) {
        if self.following == following {
            return;
        }
        self.following = following;
        outcome.session = true;
        if !following {
            return;
        }
        if self.arrivals.moved_on {
            self.reload_owed = true;
            outcome.reload = true;
            return;
        }
        let held = std::mem::take(&mut self.arrivals);
        for (_, held) in held.rows {
            self.transcript.upsert(held.item, changed);
        }
        for (_, entry) in held.turns {
            self.transcript.apply_turn(entry, changed);
        }
        // A window grown past the cap by paging is trimmed here too, which
        // fetches nothing and keeps the block contiguous.
        self.trim(changed);
    }

    fn swap(&mut self, fresh: Transcript, changed: &mut Changed) {
        self.arrivals.clear();
        self.reload_owed = false;
        let old = std::mem::replace(&mut self.transcript, fresh);
        self.settled = Revision::next();
        let new = &self.transcript;
        let keys: BTreeSet<&Key> = old.keys().chain(new.keys()).collect();
        let read = |transcript: &Transcript, held: &Held| {
            let record = transcript.turn(held.item.turn).map(|turn| turn.finished());
            (transcript.run_at(held.item.order), record)
        };
        for key in keys {
            let before = old.get(key).map(|held| (held, read(&old, held)));
            let after = new.get(key).map(|held| (held, read(new, held)));
            if before != after {
                changed.key(key);
            }
        }
        let turns: BTreeSet<u64> = old
            .turns()
            .chain(new.turns())
            .map(|turn| turn.id())
            .collect();
        for id in turns {
            if old.turn(id) != new.turn(id) {
                changed.turn(id);
            }
        }
        self.epoch += 1;
    }

    /// A reflection carries an input id: this client's prompt landed.
    fn reflected(&mut self, input_id: &[u8], visible: bool) -> bool {
        let caught_up = self.caught_up;
        let Some(sent) = self.inputs.get_mut(input_id) else {
            return false;
        };
        let settle = match sent.state {
            InputState::Sent | InputState::Queued => true,
            // An uncertain input is judged against caught-up state only.
            InputState::Uncertain => caught_up && visible,
            InputState::Settled | InputState::Rejected(_) => false,
        };
        if settle {
            sent.state = InputState::Settled;
        }
        settle
    }

    fn sent(&mut self, id: &[u8], result: InputOutcome) -> bool {
        use wire::send_input_response::Of;
        let incarnation = self.agent.incarnation;
        let reflected =
            self.transcript.key_for_input(id).is_some() || self.arrivals.key_for_input(id);
        let listed = self.state.queue.iter().any(|entry| entry.input_id == id);
        let Some(sent) = self.inputs.get_mut(id) else {
            // A late result for an input this open never sent.
            return false;
        };
        if sent.state != InputState::Sent {
            return false;
        }
        sent.state = match result {
            InputOutcome::Lost => InputState::Uncertain,
            // A host that could not be reached never had it: refused like
            // any other, its words go back to the composer.
            InputOutcome::NotSent { detail } => InputState::Rejected(crate::Refusal {
                reason: crate::RefusalReason::HostUnreachable,
                detail,
            }),
            InputOutcome::Reply(reply) => match reply.of {
                // Queued while the queue lists it, or until it first does;
                // seen listed and gone again before this reply, it already
                // left (withdrawn or submitted).
                Some(Of::Accepted(accepted)) if accepted.queued => {
                    if listed || (!sent.seen_queued && !reflected) {
                        InputState::Queued
                    } else {
                        InputState::Settled
                    }
                }
                // One it had taken before may have been drawn or taken back
                // long ago, so nothing more is waited for.
                Some(Of::Accepted(accepted)) => match sent.what {
                    InputWhat::Prompt { .. } if !reflected && !accepted.repeated => {
                        InputState::Sent
                    }
                    _ => InputState::Settled,
                },
                Some(Of::Rejected(rejected)) => {
                    let refusal = crate::refusal(&rejected);
                    if refusal.reason == crate::RefusalReason::Exited {
                        self.exited_under = Some(incarnation);
                    }
                    InputState::Rejected(refusal)
                }
                None => InputState::Uncertain,
            },
        };
        true
    }

    /// A new snapshot: inputs it lists were seen queued, even before the
    /// reply accepting them arrived; a queued one seen before and gone now
    /// was submitted or withdrawn, and is settled either way. An uncertain
    /// one it lists once a CaughtUp has judged it is queued: CaughtUp says
    /// the replay is complete, not that the host has read all the agent
    /// wrote, so what the agent did with the input can arrive after it.
    fn queue_moved(&mut self) {
        let caught_up = self.caught_up;
        let queue = &self.state.queue;
        for sent in self.inputs.iter_mut() {
            let listed = queue.iter().any(|entry| entry.input_id == sent.id);
            match sent.state {
                InputState::Sent | InputState::Queued if listed => sent.seen_queued = true,
                InputState::Uncertain if listed && caught_up && sent.judged => {
                    sent.state = InputState::Queued;
                    sent.seen_queued = true;
                }
                InputState::Queued if sent.seen_queued => sent.state = InputState::Settled,
                _ => {}
            }
        }
    }

    /// At CaughtUp: an uncertain input found in the queue is queued, one found
    /// among the items is settled, and the rest stay for the person, judged:
    /// what arrives live after this resolves them too.
    fn resolve_uncertain(&mut self) {
        let queue = &self.state.queue;
        let transcript = &self.transcript;
        let arrivals = &self.arrivals;
        for sent in self.inputs.iter_mut() {
            if sent.state != InputState::Uncertain {
                continue;
            }
            if queue.iter().any(|entry| entry.input_id == sent.id) {
                sent.state = InputState::Queued;
                sent.seen_queued = true;
            } else if transcript.key_for_input(&sent.id).is_some()
                || arrivals.key_for_input(&sent.id)
            {
                sent.state = InputState::Settled;
            } else {
                sent.judged = true;
            }
        }
    }
}

fn references(item: &Item, hash: &[u8]) -> bool {
    attachments_reference(&item.attachments, hash)
}

fn attachments_reference(attachments: &[wire::Attachment], hash: &[u8]) -> bool {
    attached(attachments, hash).is_some()
}

fn attached<'a>(attachments: &'a [wire::Attachment], hash: &[u8]) -> Option<&'a wire::BlobRef> {
    use wire::attachment::Of;
    attachments
        .iter()
        .find_map(|attachment| match &attachment.of {
            Some(Of::Image(blob) | Of::File(blob)) => Some(blob).filter(|blob| blob.hash == hash),
            Some(Of::Page(page)) => page
                .comments
                .iter()
                .filter_map(|comment| comment.image.as_ref())
                .find(|image| image.hash == hash),
            Some(Of::Text(_)) | None => None,
        })
}
