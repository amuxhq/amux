//! The session driver: one open chat's stream, its RPCs and its model.
//!
//! The driver owns the Subscribe stream and the client handle and feeds
//! everything into [`SessionState`]; nothing else about a chat does I/O. It
//! never holds a cursor and never sees the origin: the local runtime answers
//! from its rows, and CaughtUp and Detached on the stream say whether the
//! chat is current.

use std::collections::{BTreeSet, HashMap};
use std::ops::Deref;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use client::{Client, Clock, EventStream, NotSent, RpcError};
use futures_util::{FutureExt as _, StreamExt as _};
use prost::Message as _;
use sha2::{Digest as _, Sha256};
use tokio::sync::{Notify, watch};
use tokio::task::JoinHandle;
use ui_state::{
    BlobStatus, Connection, InputId, InputOutcome, InputState, InputWhat, Key, Msg, Outcome,
    Refusal, SessionState,
};
use ui_view::SessionLine;
use wire::dump::{ClientSessionEvents, ClientSessionHistory, ClientTraced, client_traced};
use wire::{
    Agent, BlobRef, DumpRequest, GetChangesResponse, HostEntry, Input, PromptSubmission,
    SendInputResponse, SessionEvent, attachment, send_input_response, session_event,
};

use crate::start::HeldFile;
use crate::trace::{DriverError, DriverEvent, DriverTrace, Ring, TraceEvent};

/// Prefixes the reason of a dump a chat's transcript asked for.
pub const TRANSCRIPT_DUMP: &str = "the client's transcript: ";
/// The check a transcript that fails its own check broke, as dumps and
/// usage events name it.
pub const TRANSCRIPT_CHECK: &str = "transcript.window";
use crate::{Backoff, inputs};

/// How many outline entries a chat opens with, on every client: a folded
/// turn is about a phone screen and three to six on a desk, so this is
/// several screens anywhere, at a median of 36 KB measured against the 150
/// to 398 KB of the 200 items it replaces.
pub const OPEN_TAIL_ENTRIES: u32 = 24;
/// The most outline entries a chat's window keeps while the reader follows
/// the newest, on every client. It guards against a flood in the running
/// turn, whose items are entries of their own. A client pages older only to
/// keep rows above the screen, and the window must still hold a full screen
/// and that lookahead after trimming, or each live entry would trim what the
/// next page fetches again: this many entries draw far more than any screen.
pub const CHAT_CAP: u32 = 200;
/// How many older entries a page asks for. Older than any opening are
/// finished turns and loose items only, a finished turn always drawing its
/// line, so a page of them draws and one fixed size serves.
pub const PAGE_ENTRIES: u32 = 24;
/// How many older entries each page on the way to a far message asks for:
/// the most a node answers with, so the fewest reads.
const MOST_PAGE_ENTRIES: u32 = 500;
/// How many of a turn's items one page of opening it reads: a p90 turn
/// (41 items, 74 KB measured) in one call, a p99 one in two or three.
pub const TURN_PAGE_ITEMS: u32 = 200;
/// The largest picture a session keeps the bytes of when it is attached:
/// the largest the Mac reads down to a thumbnail (its `Thumbnails.limit`).
/// A larger one is drawn as a chip, which needs no bytes.
const KEPT_PICTURE_BYTES: usize = 16 * 1024 * 1024;
/// Why an input sent while a new agent was being made did not go.
const NOT_MADE: &str = "the agent was not started";

/// What became of a send.
#[derive(Clone, Debug, PartialEq)]
pub struct Sent {
    pub id: InputId,
    pub outcome: InputOutcome,
}

/// Why an act on the chat did not take effect.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum InputError {
    #[error("rejected: {0:?}")]
    Rejected(Refusal),
    /// The connection dropped before the verdict: the chat shows it not
    /// confirmed until it has caught up again.
    #[error("not confirmed: the connection dropped before the agent answered")]
    Uncertain,
}

/// Why an older page did not arrive.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum PageError {
    /// Older history is held only by the agent's host, which cannot be
    /// reached. The chat says so; it is never an empty page.
    #[error("older history is on the agent's host, which cannot be reached")]
    OriginUnreachable,
    #[error(transparent)]
    Rpc(RpcError),
}

/// What changed since the host last asked.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    /// Every row key an update may have changed, once each.
    pub keys: Vec<Key>,
    /// Every turn whose record, or the work of it held, moved, once each:
    /// the rows its fold draws may differ.
    pub turns: Vec<u64>,
    /// A Reset's transcript was swapped in: every row id may be new.
    pub reloaded: bool,
    /// Something outside the rows moved.
    pub session: bool,
}

impl Changes {
    fn absorb(&mut self, outcome: &Outcome, seen: &mut BTreeSet<Key>) {
        for key in &outcome.changed {
            if seen.insert(key.clone()) {
                self.keys.push(key.clone());
            }
        }
        for turn in &outcome.turns {
            if !self.turns.contains(turn) {
                self.turns.push(*turn);
            }
        }
        self.reloaded |= outcome.reloaded;
        self.session |= outcome.session;
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty() && self.turns.is_empty() && !self.reloaded && !self.session
    }
}

struct Model {
    state: SessionState,
    trace: Ring<SessionState, Msg>,
    /// The trace as it stood when the transcript first failed its check,
    /// ending at the message that broke it: what the dump carries.
    cut: Option<DriverTrace<SessionState, Msg>>,
    changes: Changes,
    changed_keys: BTreeSet<Key>,
    /// Attachment bytes fetched during this open, and pictures attached
    /// from here ([`Session::put_blob`]). Dropped with the session.
    blobs: HashMap<Vec<u8>, Arc<[u8]>>,
    /// The runtime refused to serve the stream again: the agent is gone.
    ended: Option<RpcError>,
    /// What home last drew for this agent, as of the rows applied so far;
    /// home is woken when a row moves it.
    home_line: Option<SessionLine>,
}

/// Called when something outside the rows arrived on the stream, or rows
/// that move the line home draws for the agent: what the fleet's home is
/// woken by.
pub(crate) type HomeWake = Box<dyn Fn() + Send + Sync>;

/// The catalogues this client fetched, by hash: one fetch per version,
/// shared by every chat whose agent offers the same.
#[derive(Default)]
pub(crate) struct Catalogues(Mutex<HashMap<Vec<u8>, wire::Catalogue>>);

impl Catalogues {
    fn get(&self, hash: &[u8]) -> Option<wire::Catalogue> {
        self.held().get(hash).cloned()
    }

    fn keep(&self, hash: Vec<u8>, catalogue: wire::Catalogue) {
        self.held().insert(hash, catalogue);
    }

    fn held(&self) -> MutexGuard<'_, HashMap<Vec<u8>, wire::Catalogue>> {
        self.0.lock().unwrap_or_else(|poison| poison.into_inner())
    }
}

pub(crate) struct Inner {
    client: Client,
    /// The agent's host services, at its host.
    agent: client::Agent,
    agent_id: Vec<u8>,
    /// The outline entries a (re)opened stream starts with.
    tail: AtomicU32,
    /// The turns being read because the reader opened them, each with the
    /// read's number: a read stops once its turn is closed or read anew.
    reading: Mutex<HashMap<u64, u64>>,
    next_read: AtomicU64,
    clock: Arc<dyn Clock>,
    model: Mutex<Model>,
    changed: watch::Sender<()>,
    home: OnceLock<HomeWake>,
    /// Whether anybody takes the changes: a session held off screen does
    /// not gather them, so they cannot grow while nobody reads them.
    gathering: AtomicBool,
    /// The model asked for a reload: the pump reopens the stream.
    reload: Notify,
    closed: AtomicBool,
    /// The transcript failed its check and a dump was asked for.
    dumped: AtomicBool,
    catalogues: Arc<Catalogues>,
    asked: Mutex<Asked>,
    /// Whether the agent exists to be subscribed to.
    making: watch::Sender<Making>,
    /// The files attached while a new agent was being made, whose own
    /// directory they are stored in: each stays until it is stored there.
    held: Mutex<Vec<HeldFile>>,
    /// None while a new agent's first message is on its way; then whether
    /// the agent was made. What this client sends meanwhile waits for it.
    first: watch::Sender<Option<bool>>,
    /// Held while a prompt waits for the first message or is on its way:
    /// prompts reach the agent in the order they were sent.
    prompts: tokio::sync::Mutex<()>,
}

/// Where a session's agent stands as a thing to stream and send to. A
/// session opened at a new agent's start exists before the agent does, so
/// the person's first message draws at once; it subscribes only once the
/// create has answered and the fleet lists the agent, since until the
/// local runtime lists it there is nothing there to subscribe to, and the
/// two answers may arrive in either order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Making {
    /// The create has not answered; `listed` once the fleet lists the agent.
    Asked { listed: bool },
    /// The answer to the create was lost and the fleet does not list the
    /// agent: nobody here knows whether it was made.
    Lost,
    /// The agent was made, and the fleet does not list it yet.
    Made,
    /// The agent exists and is listed: the session streams it.
    Open,
    /// The host did not make the agent.
    Refused,
}

/// The fetch of the catalogue a snapshot names. One that failed is not
/// repeated at every event after it, which would ask a host that cannot
/// answer over and over; it is repeated when it may end differently: the
/// chat caught up with the agent's host, or opened anew.
#[derive(Default)]
struct Asked {
    /// The hash last fetched for.
    hash: Option<Vec<u8>>,
    /// That fetch has not answered yet.
    out: bool,
    /// A reason to ask again came while the fetch was out, so its failure
    /// asks again at once: the host may have come back only after the
    /// call to it was lost.
    again: bool,
}

impl Inner {
    fn new(
        client: Client,
        agent: Agent,
        (tail, cap): (u32, u32),
        clock: Arc<dyn Clock>,
        on_screen: bool,
        catalogues: Arc<Catalogues>,
        making: Making,
    ) -> Arc<Inner> {
        let state = SessionState::new(agent.clone(), cap.max(tail) as usize);
        let (changed, _) = watch::channel(());
        Arc::new(Inner {
            agent: client.agent(&agent),
            client,
            agent_id: agent.agent_id,
            tail: AtomicU32::new(tail),
            reading: Mutex::default(),
            next_read: AtomicU64::new(1),
            clock,
            model: Mutex::new(Model {
                trace: Ring::new(state.clone()),
                cut: None,
                state,
                changes: Changes::default(),
                changed_keys: BTreeSet::new(),
                blobs: HashMap::new(),
                ended: None,
                home_line: None,
            }),
            changed,
            home: OnceLock::new(),
            gathering: AtomicBool::new(on_screen),
            reload: Notify::new(),
            closed: AtomicBool::new(false),
            dumped: AtomicBool::new(false),
            catalogues,
            asked: Mutex::default(),
            making: watch::Sender::new(making),
            held: Mutex::default(),
            first: watch::Sender::new(Some(true)),
            prompts: tokio::sync::Mutex::default(),
        })
    }

    /// Moves a starting session along; true when this step is the one that
    /// lets it stream.
    fn step(&self, next: impl FnOnce(Making) -> Option<Making>) -> bool {
        let mut opened = false;
        self.making.send_if_modified(|making| {
            let Some(next) = next(*making) else {
                return false;
            };
            opened = next == Making::Open;
            *making = next;
            true
        });
        opened
    }

    fn reading(&self) -> MutexGuard<'_, HashMap<u64, u64>> {
        self.reading
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    fn asked(&self) -> MutexGuard<'_, Asked> {
        self.asked
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    /// A fetch that failed may succeed now: the next look at the catalogue
    /// asks again, or the fetch still out does if it fails.
    fn ask_again(&self) {
        let mut asked = self.asked();
        if asked.out {
            asked.again = true;
        } else {
            asked.hash = None;
        }
    }

    fn model(&self) -> MutexGuard<'_, Model> {
        self.model
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    /// Applies one message; after close, a late result changes nothing.
    fn apply(&self, msg: Msg) -> Outcome {
        if self.closed.load(Ordering::Acquire) {
            return Outcome::default();
        }
        let at_ms = self.clock.now_ms();
        let streamed = matches!(msg, Msg::Event(_));
        let mut model = self.model();
        let Model {
            state,
            trace,
            cut,
            changes,
            changed_keys,
            home_line,
            ..
        } = &mut *model;
        trace.record(state, at_ms, TraceEvent::Msg(msg.clone()));
        let outcome = state.update(msg);
        // Taken under the same guard, before another message applies.
        if outcome.broken.is_some() && cut.is_none() && !self.dumped.load(Ordering::Acquire) {
            *cut = Some(trace.trace());
        }
        if self.gathering.load(Ordering::Acquire) {
            changes.absorb(&outcome, changed_keys);
        }
        let home = self.home.get().filter(|_| streamed);
        // Rows wake home only when they move the line it draws for the
        // agent: a new running step, the step ending, what it last said.
        // Read at time zero, so a step's age alone never counts as a move.
        let rows_moved = !outcome.changed.is_empty() || !outcome.turns.is_empty();
        let line_moved = home.is_some() && (rows_moved || outcome.reloaded || outcome.session) && {
            let line = ui_view::session_line(state);
            home_line.replace(line.clone()).as_ref() != Some(&line)
        };
        drop(model);
        let moved = rows_moved || outcome.reloaded || outcome.session;
        if moved {
            self.changed.send_replace(());
        }
        // Besides those rows, a snapshot (and with it a turn's end), the
        // queue or the stream's markers wake home.
        if let Some(home) = home
            && (outcome.session || line_moved)
        {
            home();
        }
        if outcome.reload {
            self.reload.notify_one();
        }
        outcome
    }

    fn note(&self, event: DriverEvent) {
        if self.closed.load(Ordering::Acquire) {
            return;
        }
        let at_ms = self.clock.now_ms();
        let mut model = self.model();
        let Model { state, trace, .. } = &mut *model;
        trace.record(state, at_ms, TraceEvent::Driver(event));
    }

    async fn subscribe(&self) -> Result<EventStream<SessionEvent>, RpcError> {
        let tail = self.tail.load(Ordering::Acquire);
        self.client.sessions().subscribe(&self.agent_id, tail).await
    }

    fn subscribed(&self) -> DriverEvent {
        let tail = self.tail.load(Ordering::Acquire);
        DriverEvent::Subscribed { tail }
    }

    /// Applies one stream event, answering an Append whose base is not
    /// held with Get before the next event, so later appends meet it.
    async fn event(self: &Arc<Self>, event: SessionEvent) -> Outcome {
        let caught_up = matches!(event.of, Some(session_event::Of::CaughtUp(_)));
        let outcome = self.apply(Msg::Event(event));
        if caught_up {
            // The agent's host answers, so a fetch that failed while it
            // could not be reached is worth asking again.
            self.ask_again();
        }
        if outcome.session {
            self.want_catalogue();
        }
        if let Some(why) = &outcome.broken {
            self.dump_broken(why);
        }
        if let Some(key) = &outcome.need_get {
            self.note(DriverEvent::Get { key: key.clone() });
            match self.client.sessions().get_item(&self.agent_id, key).await {
                Ok(item) => {
                    self.apply(Msg::Event(SessionEvent {
                        of: Some(session_event::Of::Item(item)),
                    }));
                }
                Err(error) => self.note(DriverEvent::GetFailed {
                    key: key.clone(),
                    error: DriverError::from(&error),
                }),
            }
        }
        outcome
    }

    /// Asks the runtime for a dump of the agent with this session's trace
    /// as it stood at the message that broke the transcript: a transcript
    /// that fails its own check is a client bug, and a replay of the trace
    /// stops where it broke. Once per session, since the same transcript
    /// fails again at the next CaughtUp.
    fn dump_broken(self: &Arc<Self>, why: &str) {
        let Some(cut) = self.model().cut.take() else {
            return;
        };
        if self.dumped.swap(true, Ordering::AcqRel) {
            return;
        }
        self.note(DriverEvent::Broken {
            why: why.to_owned(),
        });
        let request = DumpRequest {
            reason: format!("{TRANSCRIPT_DUMP}{why}"),
            automatic: true,
            // Its record as it stood at the break, which replays to it.
            sessions: vec![cut.record(&self.agent_id).encode_to_vec()],
            check: TRANSCRIPT_CHECK.to_owned(),
        };
        let inner = self.clone();
        tokio::spawn(async move {
            if let Err(error) = inner.client.admin().dump(request).await {
                inner.note(DriverEvent::DumpFailed {
                    error: DriverError::from(&error),
                });
            }
        });
    }

    /// This session as a dump carries it: the trace from the state its
    /// oldest segment began from.
    fn history(&self) -> ClientSessionHistory {
        self.model().trace.trace().history(&self.agent_id)
    }

    fn record(&self) -> ClientSessionHistory {
        self.model().trace.trace().record(&self.agent_id)
    }

    /// On screen, fetches the catalogue the newest snapshot names unless
    /// this client holds it; off screen nothing is fetched.
    fn want_catalogue(self: &Arc<Self>) {
        if !self.gathering.load(Ordering::Acquire) || self.closed.load(Ordering::Acquire) {
            return;
        }
        let (wanted, held) = {
            let model = self.model();
            // A provider subagent runs on its parent's settings and offers
            // nothing to pick: its parent's chat has the catalogue.
            if model.state.native() {
                return;
            }
            (
                model.state.agent_state().catalogue.clone(),
                model.state.held_catalogue().map(<[u8]>::to_vec),
            )
        };
        let Some(wanted) = wanted else {
            return;
        };
        if held.as_ref() == Some(&wanted) {
            return;
        }
        if let Some(catalogue) = self.catalogues.get(&wanted) {
            self.apply(Msg::Catalogue {
                hash: wanted,
                catalogue,
            });
            return;
        }
        {
            let mut asked = self.asked();
            if asked.hash.as_ref() == Some(&wanted) {
                return;
            }
            *asked = Asked {
                hash: Some(wanted.clone()),
                out: true,
                again: false,
            };
        }
        tokio::spawn(self.clone().fetch_catalogue(wanted));
    }

    /// Reads the catalogue blob the snapshot named and keeps it under the
    /// hash asked for; it shows while a snapshot names it.
    async fn fetch_catalogue(self: Arc<Self>, wanted: Vec<u8>) {
        self.note(DriverEvent::Catalogue {
            hash: wanted.clone(),
        });
        let fetched = match self
            .client
            .sessions()
            .get_blob(&self.agent_id, &wanted)
            .await
        {
            Ok(bytes) => {
                wire::Catalogue::decode(bytes.as_slice()).map_err(|_| DriverError::Undecodable)
            }
            Err(error) => Err(DriverError::from(&error)),
        };
        let again = {
            let mut asked = self.asked();
            // A fetch for a hash the snapshot has since replaced leaves the
            // newer one's fetch alone.
            if asked.hash.as_ref() == Some(&wanted) {
                asked.out = false;
                let again = std::mem::take(&mut asked.again) && fetched.is_err();
                if again {
                    asked.hash = None;
                }
                again
            } else {
                false
            }
        };
        match fetched {
            Ok(catalogue) => {
                self.catalogues.keep(wanted.clone(), catalogue.clone());
                self.apply(Msg::Catalogue {
                    hash: wanted,
                    catalogue,
                });
            }
            Err(error) => self.note(DriverEvent::CatalogueFailed {
                hash: wanted,
                error,
            }),
        }
        if again {
            self.want_catalogue();
        }
    }

    fn held(&self) -> MutexGuard<'_, Vec<HeldFile>> {
        self.held
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    /// Holds a file until the agent exists to store it, its picture drawn
    /// from here meanwhile.
    fn hold(&self, held: &mut Vec<HeldFile>, file: HeldFile) {
        if let Some(picture) = picture(&file.blob.mime, &file.bytes) {
            self.model().blobs.insert(file.blob.hash.clone(), picture);
        }
        if !held.iter().any(|other| other.blob.hash == file.blob.hash) {
            held.push(file);
        }
    }

    /// The bytes of a file held for its agent, which are nowhere else yet.
    fn held_bytes(&self, hash: &[u8]) -> Option<Arc<[u8]>> {
        let held = self.held();
        let file = held.iter().find(|file| file.blob.hash == hash)?;
        Some(file.bytes.as_slice().into())
    }

    /// Stores the held files `wanted` picks with the agent, now that it
    /// exists, or says which could not be and why. One that could not stays
    /// held, so the next message that carries it stores it first.
    async fn store_held(&self, wanted: impl Fn(&BlobRef) -> bool) -> Result<(), String> {
        let files: Vec<BlobRef> = self
            .held()
            .iter()
            .filter(|file| wanted(&file.blob))
            .map(|file| file.blob.clone())
            .collect();
        let mut stored = Ok(());
        for BlobRef {
            hash, name, mime, ..
        } in files
        {
            let same = |file: &HeldFile| file.blob.hash == hash;
            let Some(file) = self.held().iter().find(|file| same(file)).cloned() else {
                continue;
            };
            match self.agent.put_blob(&name, &mime, file.bytes).await {
                Ok(_) => self.held().retain(|file| !same(file)),
                Err(error) if stored.is_ok() => {
                    stored = Err(format!("{name} could not be attached: {error}"));
                }
                Err(_) => {}
            }
        }
        stored
    }

    /// Waits while a new agent's first message is on its way, so nothing
    /// sent meanwhile overtakes it: whether the agent was made.
    async fn first_gone(&self) -> bool {
        let mut first = self.first.subscribe();
        let gone = first.wait_for(Option::is_some).await.map(|made| *made);
        gone.ok().flatten().unwrap_or(false)
    }

    async fn send(self: &Arc<Self>, mut input: Input) -> Sent {
        if input.input_id.is_empty() {
            input.input_id = inputs::input_id();
        }
        let id = input.input_id.clone();
        self.apply(Msg::Send(input.clone()));
        let _turn = match InputWhat::of(&input) {
            InputWhat::Prompt { .. } => Some(self.prompts.lock().await),
            _ => None,
        };
        if !self.first_gone().await {
            let outcome = InputOutcome::Reply(rejected(wire::Rejected {
                refusal: wire::Refusal::Unspecified as i32,
                detail: Some(NOT_MADE.to_owned()),
            }));
            self.apply(Msg::Sent(id.clone(), outcome.clone()));
            return Sent { id, outcome };
        }
        self.deliver(id, input).await
    }

    /// Sends an input whose optimistic row is drawn, after any file it
    /// carries that is still held here, and applies what became of it.
    async fn deliver(&self, id: InputId, input: Input) -> Sent {
        let carried = match InputWhat::of(&input) {
            InputWhat::Prompt { attachments, .. } => attachments,
            _ => Vec::new(),
        };
        let stored = self
            .store_held(|held| {
                carried.iter().any(|attachment| {
                    matches!(
                        &attachment.of,
                        Some(attachment::Of::Image(blob) | attachment::Of::File(blob))
                            if blob.hash == held.hash
                    )
                })
            })
            .await;
        let outcome = match stored {
            Ok(()) => match self.agent.send_input(input).await {
                Ok(reply) => InputOutcome::Reply(reply),
                // The connection failed, or the node carried the input to
                // the agent's host and lost the answer: it may or may not
                // have arrived.
                Err(error) if error.uncertain() => InputOutcome::Lost,
                // Any other refusal never reached the agent, which is a
                // rejection, never uncertain.
                Err(error) => refused(error),
            },
            Err(why) => InputOutcome::Reply(rejected(wire::Rejected {
                refusal: wire::Refusal::Unspecified as i32,
                detail: Some(why),
            })),
        };
        self.apply(Msg::Sent(id.clone(), outcome.clone()));
        Sent { id, outcome }
    }

    async fn fetch_blob(self: Arc<Self>, hash: Vec<u8>) -> Result<Arc<[u8]>, RpcError> {
        self.note(DriverEvent::Blob);
        self.apply(Msg::Blob {
            hash: hash.clone(),
            status: BlobStatus::Fetching,
        });
        let fetched = self
            .client
            .sessions()
            .get_blob(&self.agent_id, &hash)
            .await
            .map(Arc::<[u8]>::from);
        let status = match &fetched {
            Ok(bytes) => {
                self.model().blobs.insert(hash.clone(), bytes.clone());
                BlobStatus::Ready
            }
            Err(error) => BlobStatus::Failed(error.to_string()),
        };
        self.apply(Msg::Blob { hash, status });
        fetched
    }
}

/// The bytes to draw an attached picture or video from; None for any other
/// file, and for one too large to draw as more than a chip.
fn picture(mime: &str, bytes: &[u8]) -> Option<Arc<[u8]>> {
    let drawn = mime.starts_with("image/") || mime.starts_with("video/");
    (drawn && bytes.len() <= KEPT_PICTURE_BYTES).then(|| bytes.into())
}

fn rejected(refusal: wire::Rejected) -> SendInputResponse {
    SendInputResponse {
        of: Some(send_input_response::Of::Rejected(refusal)),
    }
}

/// An input refused before the agent had it. One that never left for the
/// agent's host, because no link reached it or because only the relay does
/// and the plan lapsed, is the host's being away: the composer holds it,
/// the lapse saying its own reason. Anything else is refused in the words
/// it came with.
fn refused(error: RpcError) -> InputOutcome {
    let never_left = match error.not_sent() {
        Some(NotSent::Unreachable) => Some(None),
        Some(NotSent::Lapsed) => Some(Some(error.to_string())),
        Some(NotSent::Revoked) | None => {
            (error.code() == Some(wire::ErrorCode::Unavailable)).then_some(None)
        }
    };
    match never_left {
        Some(detail) => InputOutcome::NotSent { detail },
        None => InputOutcome::Reply(rejected(wire::Rejected {
            refusal: wire::Refusal::Unspecified as i32,
            detail: Some(error.to_string()),
        })),
    }
}

/// The session's state while the guard lives. Never hold it across an
/// await: the pump waits for it to apply the next event.
pub struct StateGuard<'a>(MutexGuard<'a, Model>);

impl StateGuard<'_> {
    /// The bounded trace: the state its oldest segment began from and every
    /// event since, in this client's order. Read under the same guard as
    /// the state, so it replays to exactly that state while events arrive.
    pub fn trace(&self) -> DriverTrace<SessionState, Msg> {
        self.0.trace.trace()
    }
}

impl Deref for StateGuard<'_> {
    type Target = SessionState;

    fn deref(&self) -> &SessionState {
        &self.0.state
    }
}

/// One agent's chat. The fleet holds one for every live agent, with a
/// small window while it is off screen, and widens it for a chat.
pub struct Session {
    inner: Arc<Inner>,
    /// None while suspended.
    pump: Mutex<Option<JoinHandle<()>>>,
}

/// How a stream the pump was reading ended.
enum End {
    /// Lagged: the runtime closed it; reopen with a tail at once.
    Lagged,
    /// Back in the foreground: reopen with a tail at once.
    Resumed,
    /// The reader returned after the head moved on: reopen with a tail at
    /// once and build the window from it apart.
    Reload,
    /// The stream is gone: reconnect with backoff.
    Closed(Option<RpcError>),
}

impl Session {
    /// Subscribes with a tail of `tail` outline entries and resolves once
    /// the Snapshot and the entries the runtime already holds are applied,
    /// so the first render is correct: at once for an own agent, and from
    /// the replica for another host's even with that host away. CaughtUp
    /// may follow. While the reader follows, the window keeps at most `cap`
    /// entries, never fewer than the tail.
    pub async fn open(
        client: Client,
        agent: Agent,
        tail: u32,
        cap: u32,
        clock: impl Clock,
    ) -> Result<Session, RpcError> {
        Self::start(client, agent, (tail, cap), clock, true, Arc::default()).await
    }

    /// Opens on screen, fetching the catalogue, or off screen, where
    /// nothing is fetched until a chat shows it.
    pub(crate) async fn start(
        client: Client,
        agent: Agent,
        (tail, cap): (u32, u32),
        clock: impl Clock,
        on_screen: bool,
        catalogues: Arc<Catalogues>,
    ) -> Result<Session, RpcError> {
        let inner = Inner::new(
            client,
            agent,
            (tail, cap),
            Arc::new(clock),
            on_screen,
            catalogues,
            Making::Open,
        );
        let mut stream = inner.subscribe().await?;
        inner.note(inner.subscribed());
        inner.apply(Msg::Connection(Connection::Live));
        let mut ended = None;
        // The Opening and the Snapshot lead the opening.
        loop {
            match stream.next().await {
                Some(Ok(event)) => {
                    let snapshot = matches!(event.of, Some(session_event::Of::Snapshot(_)));
                    let lagged = matches!(event.of, Some(session_event::Of::Lagged(_)));
                    inner.event(event).await;
                    if lagged {
                        ended = Some(End::Lagged);
                        break;
                    }
                    if snapshot {
                        break;
                    }
                }
                Some(Err(error)) => {
                    return Err(error);
                }
                None => {
                    return Err(RpcError::Transport(
                        "the stream ended before its snapshot".into(),
                    ));
                }
            }
        }
        // The held rows are already on their way: apply what has arrived,
        // up to the marker. Anything later is the pump's.
        while ended.is_none() {
            let Some(next) = stream.next().now_or_never() else {
                break;
            };
            match next {
                Some(Ok(event)) => {
                    let marker = matches!(
                        event.of,
                        Some(session_event::Of::CaughtUp(_) | session_event::Of::Detached(_))
                    );
                    let lagged = matches!(event.of, Some(session_event::Of::Lagged(_)));
                    inner.event(event).await;
                    if lagged {
                        ended = Some(End::Lagged);
                    } else if marker {
                        break;
                    }
                }
                Some(Err(error)) => ended = Some(End::Closed(Some(error))),
                None => ended = Some(End::Closed(None)),
            }
        }
        inner.want_catalogue();
        let pump = tokio::spawn(pump(inner.clone(), Some(stream), ended));
        Ok(Session {
            inner,
            pump: Mutex::new(Some(pump)),
        })
    }

    /// A session on an agent its host has not made yet, from `agent` as the
    /// create asks for it: `first`, the new agent's first message, is drawn
    /// as sent from now and tracked as any input this client sends, and
    /// `files` are those it carries, held here. Nothing streams until
    /// [`Session::made`] and [`Session::listed`] have both been said, in
    /// either order.
    pub(crate) fn new_agent(
        client: Client,
        agent: Agent,
        window: (u32, u32),
        clock: Arc<dyn Clock>,
        catalogues: Arc<Catalogues>,
        first: Option<Input>,
        files: Vec<HeldFile>,
    ) -> Session {
        let inner = Inner::new(
            client,
            agent,
            window,
            clock,
            false,
            catalogues,
            Making::Asked { listed: false },
        );
        inner.first.send_replace(None);
        for file in files {
            inner.hold(&mut inner.held(), file);
        }
        if let Some(first) = first {
            inner.apply(Msg::Send(first));
        }
        Session {
            inner,
            pump: Mutex::new(None),
        }
    }

    /// The create of a starting session's agent answered that it was made:
    /// true when the session may stream now, the fleet listing it already.
    pub(crate) fn made(&self) -> bool {
        self.inner.step(|making| match making {
            Making::Asked { listed: true } => Some(Making::Open),
            Making::Asked { listed: false } => Some(Making::Made),
            _ => None,
        })
    }

    /// The fleet lists a starting session's agent: true when the session
    /// may stream now, the create having answered already.
    pub(crate) fn listed(&self) -> bool {
        self.inner.step(|making| match making {
            Making::Asked { listed: false } | Making::Lost => Some(Making::Asked { listed: true }),
            Making::Made => Some(Making::Open),
            _ => None,
        })
    }

    /// The answer to the create was lost: true when the fleet lists the
    /// agent all the same, so it was made. Otherwise the session says it is
    /// not known ([`Session::start_unknown`]) until the fleet does.
    pub(crate) fn answer_lost(&self) -> bool {
        self.inner.step(|making| match making {
            Making::Asked { listed: false } => Some(Making::Lost),
            _ => None,
        });
        self.inner.changed.send_replace(());
        !self.start_unknown()
    }

    /// Waits until the fleet lists an agent whose create lost its answer:
    /// false when the session went first, which this does not keep alive.
    pub(crate) fn found(&self) -> impl Future<Output = bool> + Send + use<> {
        let mut making = self.inner.making.subscribe();
        async move {
            let found = making.wait_for(|making| *making != Making::Lost).await;
            found.is_ok()
        }
    }

    /// Whether nobody here knows if the session's agent was made: the
    /// answer to its create was lost, and the fleet does not list it.
    pub fn start_unknown(&self) -> bool {
        *self.inner.making.borrow() == Making::Lost
    }

    /// The new agent's first message went, or did not: the files attached
    /// since are stored, and what the person sent meanwhile goes. A file
    /// that could not be stored is tried again with the message carrying it,
    /// which says why if it still cannot.
    pub(crate) async fn first_gone(&self) {
        let _ = self.inner.store_held(|_| true).await;
        self.inner.first.send_replace(Some(true));
    }

    /// The host did not make the agent: the session ends with why, and
    /// nothing sent to it goes. Answers the prompts waiting behind `first`,
    /// the first message, in the order they were sent, and every file held
    /// for the agent: they leave the session, so no chat gives them back
    /// beside whoever takes them.
    pub(crate) fn refuse(
        &self,
        error: RpcError,
        first: &[u8],
    ) -> (Vec<wire::Draft>, Vec<HeldFile>) {
        let waiting: Vec<(InputId, wire::Draft)> = self
            .state()
            .inputs()
            .iter()
            .filter(|sent| sent.state == InputState::Sent && sent.id != first)
            .filter_map(|sent| match &sent.what {
                InputWhat::Prompt { text, attachments } => Some((
                    sent.id.clone(),
                    wire::Draft {
                        text: text.clone(),
                        attachments: attachments.clone(),
                    },
                )),
                _ => None,
            })
            .collect();
        for (id, _) in &waiting {
            self.inner.apply(Msg::Discard(id.clone()));
        }
        self.inner.making.send_replace(Making::Refused);
        let files = std::mem::take(&mut *self.inner.held());
        self.inner.first.send_replace(Some(false));
        self.inner.note(DriverEvent::Ended {
            error: DriverError::from(&error),
        });
        self.inner.model().ended = Some(error);
        self.inner.changed.send_replace(());
        let sent = waiting.into_iter().map(|(_, draft)| draft).collect();
        (sent, files)
    }

    /// Whether the session's agent is still being made, or made and not
    /// listed yet: it draws what this client sent it and nothing streams.
    pub fn starting(&self) -> bool {
        matches!(
            *self.inner.making.borrow(),
            Making::Asked { .. } | Making::Lost | Making::Made
        )
    }

    /// Whether there is an agent behind the session: false while a new one
    /// is being made, and after its host refused to make it.
    pub fn agent_exists(&self) -> bool {
        *self.inner.making.borrow() == Making::Open
    }

    /// Sends a new agent's first message, already drawn, ahead of anything
    /// sent since.
    pub(crate) async fn send_first(&self, input: Input) -> Sent {
        self.inner.deliver(input.input_id.clone(), input).await
    }

    /// Applies what the start learned of its first message.
    pub(crate) fn apply(&self, msg: Msg) {
        self.inner.apply(msg);
    }

    /// Wakes the fleet's home when something outside the rows arrives, or
    /// rows that move the line home draws for the agent.
    pub(crate) fn on_home(&self, wake: HomeWake) {
        {
            let mut model = self.inner.model();
            model.home_line = Some(ui_view::session_line(&model.state));
        }
        let _ = self.inner.home.set(wake);
    }

    /// Sets the window: the tail a reopened stream starts with and the
    /// most entries held while the reader follows. Off screen the reader
    /// follows and nobody takes the changes; on screen they are gathered
    /// from now. The stream open now carries on as it is.
    pub(crate) fn set_window(&self, tail: u32, cap: u32, on_screen: bool) {
        self.inner.tail.store(tail, Ordering::Release);
        self.inner.note(DriverEvent::Window { tail, cap });
        {
            let mut model = self.inner.model();
            model.changes = Changes::default();
            model.changed_keys.clear();
        }
        let was_on_screen = self.inner.gathering.swap(on_screen, Ordering::AcqRel);
        if !on_screen {
            self.inner.apply(Msg::Following(true));
        }
        if was_on_screen && !on_screen {
            // Under the lock a turn's read lands under, so a page in
            // flight for a turn the reader had open lands nowhere.
            let mut reading = self.inner.reading();
            reading.clear();
            self.inner.apply(Msg::Left);
            drop(reading);
        }
        self.inner.apply(Msg::Window(cap.max(tail) as usize));
        if on_screen && !was_on_screen {
            // A chat opening anew asks again after a failed fetch.
            self.inner.ask_again();
        }
        if on_screen {
            self.inner.want_catalogue();
        }
    }

    /// Out of the foreground the stream is dropped, the rows stay and the
    /// chat reads as reconnecting; back in it, the stream reopens with a
    /// tail at once.
    pub(crate) fn set_foreground(&self, foreground: bool) {
        if foreground {
            self.reopen();
            return;
        }
        let Some(pump) = self.pump().take() else {
            return;
        };
        pump.abort();
        self.inner.note(DriverEvent::Suspended);
        self.inner.apply(Msg::Connection(Connection::Reconnecting));
    }

    fn reopen(&self) {
        let mut pump = self.pump();
        let open = *self.inner.making.borrow() == Making::Open;
        if pump.is_some() || !open || self.inner.model().ended.is_some() {
            return;
        }
        self.inner.note(DriverEvent::Resumed);
        *pump = Some(tokio::spawn(self::pump(
            self.inner.clone(),
            None,
            Some(End::Resumed),
        )));
    }

    /// Whether the stream is dropped for the phone's background.
    pub fn suspended(&self) -> bool {
        self.pump().is_none()
    }

    fn pump(&self) -> MutexGuard<'_, Option<JoinHandle<()>>> {
        self.pump
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    pub fn agent_id(&self) -> &[u8] {
        &self.inner.agent_id
    }

    /// The agent's host services, at its host.
    pub(crate) fn host_services(&self) -> &client::Agent {
        &self.inner.agent
    }

    /// The terminals of the agent's workspace, at its host.
    pub fn terminals(&self) -> client::terminals::AgentTerminals {
        self.inner.agent.terminals()
    }

    pub fn state(&self) -> StateGuard<'_> {
        StateGuard(self.inner.model())
    }

    /// Level-triggered: marked on every change; the host draws on change
    /// and never on a clock, so changes during a draw collapse into one.
    pub fn changed(&self) -> watch::Receiver<()> {
        self.inner.changed.subscribe()
    }

    /// Everything that changed since the last call, for a host that
    /// reconfigures only the rows an update touched.
    pub fn take_changes(&self) -> Changes {
        let mut model = self.inner.model();
        model.changed_keys.clear();
        std::mem::take(&mut model.changes)
    }

    /// Set when the runtime would no longer serve the chat, as when the
    /// agent was deleted: the host closes it to the fleet.
    pub fn ended(&self) -> Option<RpcError> {
        self.inner.model().ended.clone()
    }

    /// The agent's inventory row, from the fleet: lifecycle and phase.
    pub fn set_entry(&self, agent: Agent) {
        self.inner.apply(Msg::Entry(agent));
    }

    /// The agent's host, from the fleet, for the header.
    pub fn set_host(&self, host: HostEntry) {
        self.inner.apply(Msg::Host(host));
    }

    /// Where the reader is: at the newest row, or in history. A session
    /// starts following; the client says when that changes.
    pub fn follow(&self, following: bool) {
        self.inner.apply(Msg::Following(following));
    }

    /// Fetches [`PAGE_ENTRIES`] older outline entries and merges them under
    /// the window; returns how many arrived. While the reader follows it
    /// fetches only what fits under the cap, and nothing at the cap.
    pub async fn page_older(&self) -> Result<usize, PageError> {
        self.page_entries(PAGE_ENTRIES).await
    }

    /// Pages older entries in until the window reaches `order`, a message of
    /// the person's however far up, in as few reads as the node allows. The
    /// client says first that the reader left the newest row
    /// ([`Session::follow`]), as a window that follows takes only what fits.
    /// False when the chat does not go back that far, or the reader is at
    /// the newest row again.
    pub async fn page_to(&self, order: u64) -> Result<bool, PageError> {
        loop {
            let (oldest, older) = {
                let model = self.inner.model();
                let transcript = model.state.transcript();
                (transcript.oldest_held(), transcript.has_older())
            };
            if oldest.is_some_and(|oldest| oldest <= order) {
                return Ok(true);
            }
            if !older || self.page_entries(MOST_PAGE_ENTRIES).await? == 0 {
                return Ok(false);
            }
        }
    }

    /// Previews of the person's messages at `orders`: those the window holds
    /// read from it, the others asked of the node at once. One nobody can
    /// give now is missing from the answer.
    pub async fn message_previews(&self, orders: &[u64]) -> Vec<wire::MessagePreview> {
        let (mut previews, missing) = {
            let model = self.inner.model();
            let transcript = model.state.transcript();
            let mut previews = Vec::new();
            let mut missing = Vec::new();
            for order in orders {
                match transcript.message_preview(*order) {
                    Some(preview) => previews.push(preview),
                    None => missing.push(*order),
                }
            }
            (previews, missing)
        };
        if !missing.is_empty() {
            let sessions = self.inner.client.sessions();
            let asked = sessions.list_messages(&self.inner.agent_id, missing);
            previews.extend(asked.await.unwrap_or_default());
        }
        previews
    }

    /// Fetches the `n` entries a chat's opening tail still lacks below the
    /// oldest held, in one read.
    pub(crate) async fn fill_tail(&self, n: u32) -> Result<usize, PageError> {
        self.page_entries(n).await
    }

    /// Pages `n` entries older than the oldest held.
    async fn page_entries(&self, n: u32) -> Result<usize, PageError> {
        let (before, epoch, room) = {
            let model = self.inner.model();
            (
                model.state.oldest_entry(),
                model.state.epoch(),
                model.state.page_room(),
            )
        };
        let n = within(n, room);
        if n == 0 {
            return Ok(0);
        }
        self.inner.note(DriverEvent::Entries { before, limit: n });
        let page = self
            .inner
            .client
            .sessions()
            .list_entries(&self.inner.agent_id, before, n)
            .await
            .map_err(|error| self.page_failed(error))?;
        let count = page.entries.len();
        self.inner.apply(Msg::Entries {
            entries: page.entries,
            exhausted: page.exhausted,
            epoch,
        });
        Ok(count)
    }

    fn page_failed(&self, error: RpcError) -> PageError {
        self.inner.note(DriverEvent::PageFailed {
            error: DriverError::from(&error),
        });
        if error.reason() == Some(wire::ErrorReason::HostUnreachable) {
            PageError::OriginUnreachable
        } else {
            PageError::Rpc(error)
        }
    }

    /// Reads the work of a finished turn the reader opened, or the running
    /// turn's earlier work, from its top, [`TURN_PAGE_ITEMS`] at a time,
    /// until the window holds it whole or the reader closes it; each page
    /// lands as it arrives, and the running turn's newest items go on
    /// arriving live meanwhile. A turn already held whole, already being
    /// read, or not one the window holds reads nothing. A read that fails, with the agent's owner out
    /// of reach or for any other reason, marks the turn unread with why, so
    /// it stays folded with its line saying so until the reader closes it.
    pub async fn open_turn(&self, turn: u64) -> Result<(), PageError> {
        let read = self.inner.next_read.fetch_add(1, Ordering::Relaxed);
        {
            let mut reading = self.inner.reading();
            if reading.contains_key(&turn) {
                return Ok(());
            }
            reading.insert(turn, read);
        }
        let result = self.read_turn(turn, read).await;
        let mut reading = self.inner.reading();
        if reading.get(&turn) == Some(&read) {
            reading.remove(&turn);
        }
        result
    }

    async fn read_turn(&self, turn: u64, read: u64) -> Result<(), PageError> {
        loop {
            let (after, epoch) = {
                // Under the lock `close_turn` takes, as the page's landing
                // is: the session hears that the page is out only while
                // this read is the turn's, so what follows it (the page,
                // its failure, or the close) always reaches the session.
                let reading = self.inner.reading();
                if reading.get(&turn) != Some(&read) {
                    return Ok(());
                }
                let (after, epoch) = {
                    let model = self.inner.model();
                    let transcript = model.state.transcript();
                    let unread = transcript
                        .turn(turn)
                        .is_some_and(|held| held.unread.is_some());
                    match transcript.work(turn) {
                        Some(ui_state::Work::Folded { through }) if !unread => {
                            (through, model.state.epoch())
                        }
                        _ => return Ok(()),
                    }
                };
                self.inner.apply(Msg::TurnAsked { turn, epoch });
                (after, epoch)
            };
            self.inner.note(DriverEvent::TurnPage {
                turn,
                after,
                limit: TURN_PAGE_ITEMS,
            });
            let page = self
                .inner
                .client
                .sessions()
                .list_items(&self.inner.agent_id, turn, after, TURN_PAGE_ITEMS)
                .await;
            let page = match page {
                Ok(page) => page,
                Err(error) => {
                    let error = self.page_failed(error);
                    let why = match error {
                        PageError::OriginUnreachable => ui_state::Unread::Unreachable,
                        PageError::Rpc(_) => ui_state::Unread::Failed,
                    };
                    self.unread(turn, read, epoch, why);
                    return Err(error);
                }
            };
            let (count, done) = (page.items.len(), page.done);
            {
                // Under the lock `close_turn` takes: a page that answers
                // after the reader closed the turn lands nowhere, or it
                // would put back the work the close let go of.
                let reading = self.inner.reading();
                if reading.get(&turn) != Some(&read) {
                    return Ok(());
                }
                self.inner.apply(Msg::TurnItems {
                    turn,
                    items: page.items,
                    done,
                    epoch,
                });
            }
            if done || count == 0 {
                // The owner says it sent all of the turn, yet the window
                // does not hold it whole: nothing more will come of
                // reading it, so its line stops reading as loading.
                let folded = matches!(
                    self.inner.model().state.transcript().work(turn),
                    Some(ui_state::Work::Folded { .. })
                );
                if folded {
                    self.unread(turn, read, epoch, ui_state::Unread::Failed);
                }
                return Ok(());
            }
        }
    }

    /// Marks a turn unread while `read` is still its read. Held under the
    /// lock [`Session::close_turn`] takes, so a reader closing the turn
    /// while its page was out is never followed by the failure of that
    /// page, which would keep the turn from being read when it opens next.
    fn unread(&self, turn: u64, read: u64, epoch: u64, why: ui_state::Unread) {
        let reading = self.inner.reading();
        if reading.get(&turn) == Some(&read) {
            self.inner.apply(Msg::TurnUnread { turn, epoch, why });
        }
        drop(reading);
    }

    /// The reader closed a turn: a read of it stops after the page in
    /// flight, and a turn whose read failed is tried again when it opens
    /// next. Its items stay while the turn is in the window.
    pub fn close_turn(&self, turn: u64) {
        let mut reading = self.inner.reading();
        reading.remove(&turn);
        self.inner.apply(Msg::TurnClosed { turn });
        drop(reading);
    }

    /// Sends an input, under a fresh id when it has none. The optimistic
    /// row exists from now. One refused, its host unreachable among the
    /// reasons, is rejected and never sent again; a dropped connection
    /// leaves the input uncertain, and that is never resent on its own.
    pub async fn send(&self, input: Input) -> Sent {
        self.inner.send(input).await
    }

    /// A prompt in this agent's kind. One carrying an attachment the agent
    /// does not take (an image to an agent that takes none) is refused at
    /// once and never sent, as a prompt the agent refused is: it is among
    /// `ui_view::refused_prompts` with its words and attachments, so every
    /// client gives the draft back with why.
    pub async fn send_prompt(&self, text: &str, attachments: Vec<wire::Attachment>) -> Sent {
        let untaken = ui_view::untaken(&self.inner.model().state, &attachments);
        let unsupported = || {
            InputOutcome::Reply(rejected(wire::Rejected {
                refusal: wire::Refusal::Unsupported as i32,
                detail: None,
            }))
        };
        match inputs::prompt(self.kind(), text, attachments) {
            Some(input) if untaken.is_none() => self.send(input).await,
            Some(input) => {
                let id = input.input_id.clone();
                self.inner.apply(Msg::Send(input));
                self.inner.apply(Msg::Sent(id.clone(), unsupported()));
                Sent {
                    id,
                    outcome: unsupported(),
                }
            }
            None => Sent {
                id: Vec::new(),
                outcome: unsupported(),
            },
        }
    }

    /// Resumes an exited agent with no first message.
    pub async fn resume(&self) -> Result<Agent, RpcError> {
        let agent = self.inner.agent.resume(None).await?;
        self.inner.apply(Msg::Entry(agent.clone()));
        Ok(agent)
    }

    /// The exited composer's one tap: the draft becomes the new
    /// incarnation's first prompt. On failure the draft is the composer's
    /// to keep.
    pub async fn resume_with(&self, mut draft: PromptSubmission) -> Result<Agent, RpcError> {
        if draft.input_id.is_empty() {
            draft.input_id = inputs::input_id();
        }
        let id = draft.input_id.clone();
        // The draft shows as a prompt on its way until the resume answers.
        if let Some(sending) = inputs::submitted(self.kind(), &draft) {
            self.inner.apply(Msg::Send(sending));
        }
        match self.inner.agent.resume(Some(draft)).await {
            Ok(agent) => {
                self.inner.apply(Msg::Entry(agent.clone()));
                let accepted = SendInputResponse {
                    of: Some(send_input_response::Of::Accepted(wire::Accepted {
                        queued: false,
                    })),
                };
                self.inner
                    .apply(Msg::Sent(id, InputOutcome::Reply(accepted)));
                Ok(agent)
            }
            Err(error) => {
                self.inner.apply(Msg::Discard(id));
                Err(error)
            }
        }
    }

    /// amux's rename of this agent. Never held: a host that cannot be
    /// reached fails it at once, with the reason.
    pub async fn rename(&self, name: &str) -> Result<Agent, RpcError> {
        let agent = self.inner.agent.rename(name).await?;
        self.inner.apply(Msg::Entry(agent.clone()));
        Ok(agent)
    }

    /// Takes a queued prompt back out of the queue.
    pub async fn withdraw(&self, queued: &[u8]) -> Result<(), InputError> {
        self.act(inputs::withdraw(self.kind(), queued)).await
    }

    /// Steers a queued prompt into the running turn; the entry reads
    /// steered until its reflection lands.
    pub async fn send_now(&self, queued: &[u8]) -> Result<(), InputError> {
        self.act(inputs::send_now(self.kind(), &self.capabilities(), queued))
            .await
    }

    /// Answers an open ask with the input `ui_view::answer_input` made
    /// from its card and the person's choice; any open ask can be answered.
    pub async fn answer(&self, input: Input) -> Result<(), InputError> {
        self.act(Some(input)).await
    }

    pub async fn interrupt(&self) -> Result<(), InputError> {
        self.act(inputs::interrupt(self.kind())).await
    }

    /// Stops one background job by its key; the agent keeps running.
    pub async fn stop_job(&self, key: &str) -> Result<(), InputError> {
        self.act(inputs::stop_job(self.kind(), &self.capabilities(), key))
            .await
    }

    /// Forgets an input that was not confirmed.
    pub fn discard(&self, id: &[u8]) {
        self.inner.apply(Msg::Discard(id.to_vec()));
    }

    /// Sends a not-confirmed input again under a new id, forgetting the
    /// old one; None when this client sent no such input.
    pub async fn resend(&self, id: &[u8]) -> Option<Sent> {
        let mut input = self.state().inputs().get(id)?.input.clone();
        self.discard(id);
        input.input_id.clear();
        Some(self.send(input).await)
    }

    async fn act(&self, input: Option<Input>) -> Result<(), InputError> {
        let Some(input) = input else {
            return Err(InputError::Rejected(Refusal::of(
                wire::Refusal::Unsupported,
            )));
        };
        let sent = self.send(input).await;
        match sent.outcome {
            InputOutcome::Reply(SendInputResponse {
                of: Some(send_input_response::Of::Accepted(_)),
            }) => Ok(()),
            InputOutcome::Reply(SendInputResponse {
                of: Some(send_input_response::Of::Rejected(rejected)),
            }) => Err(InputError::Rejected(ui_state::refusal(&rejected))),
            InputOutcome::NotSent { detail } => Err(InputError::Rejected(ui_state::Refusal {
                reason: ui_state::RefusalReason::HostUnreachable,
                detail,
            })),
            InputOutcome::Reply(SendInputResponse { of: None }) | InputOutcome::Lost => {
                Err(InputError::Uncertain)
            }
        }
    }

    fn kind(&self) -> wire::Kind {
        self.inner.model().state.kind()
    }

    fn capabilities(&self) -> wire::AgentCapabilities {
        self.inner.model().state.capabilities()
    }

    /// An attachment's bytes, if fetched or still held for its agent. A missing one starts its fetch,
    /// and the rows that show it change when it lands; until then they
    /// draw a placeholder from the reference.
    pub fn blob(&self, hash: &[u8]) -> Option<Arc<[u8]>> {
        let status = {
            let model = self.inner.model();
            if let Some(bytes) = model.blobs.get(hash) {
                return Some(bytes.clone());
            }
            model.state.blob(hash)
        };
        if let Some(bytes) = self.inner.held_bytes(hash) {
            return Some(bytes);
        }
        if status == BlobStatus::Missing {
            self.fetch_blob(hash);
        }
        None
    }

    /// Fetches an attachment's bytes again, as after a failure.
    pub fn fetch_blob(&self, hash: &[u8]) {
        if self.inner.closed.load(Ordering::Acquire) {
            return;
        }
        // Marked here, not in the task: whoever asks next, a chat opening
        // the attachment among them, must not read the old failure.
        self.inner.apply(Msg::Blob {
            hash: hash.to_vec(),
            status: BlobStatus::Fetching,
        });
        let (inner, hash) = (self.inner.clone(), hash.to_vec());
        tokio::spawn(async move {
            // A failure is recorded on the state, where the rows read it.
            let _ = inner.fetch_blob(hash).await;
        });
    }

    /// An attachment's bytes, fetched now if they are not here yet, for
    /// someone who asked to open it.
    ///
    /// A fetch already under way is waited for, so a thumbnail still
    /// downloading or a second click never downloads the bytes twice.
    pub async fn attachment(&self, hash: &[u8]) -> Result<Arc<[u8]>, RpcError> {
        if let Some(bytes) = self.inner.held_bytes(hash) {
            return Ok(bytes);
        }
        let mut changed = self.changed();
        loop {
            let status = {
                let model = self.inner.model();
                if let Some(bytes) = model.blobs.get(hash) {
                    return Ok(bytes.clone());
                }
                model.state.blob(hash)
            };
            if status != BlobStatus::Fetching || changed.changed().await.is_err() {
                return self.inner.clone().fetch_blob(hash.to_vec()).await;
            }
        }
    }

    /// What changed in the agent's working tree, for an overview's list of
    /// changed files. Its host picks what it is compared with, by the rule
    /// its review uses: only the host has the repository, so only it knows
    /// the branch's upstream.
    pub async fn changes(&self) -> Result<GetChangesResponse, RpcError> {
        self.inner.agent.changes(None, Vec::new()).await
    }

    /// A file a page opened from the chat asked for, by its absolute path
    /// on the agent's device: what it really is, and its bytes.
    pub async fn page_file(&self, path: &str) -> Result<(String, Vec<u8>), RpcError> {
        /// The most of one a page is given: past this it is a download.
        const MOST: usize = 64 << 20;
        let read = crate::files::read_up_to(&self.inner.agent.files(), path, MOST).await?;
        Ok((read.head.path, read.bytes))
    }

    /// Stores bytes to attach to a prompt. A picture is kept here too: the
    /// message that carries it draws it from this device's own copy rather
    /// than fetching back from the host what it was just sent. Any other
    /// file is drawn as a chip from its reference, so its bytes are not
    /// kept, nor is a picture too large to draw as more than a chip.
    ///
    /// An agent's files are stored with it, so one attached while the agent
    /// is being made is held here and answered at once, named by its hash
    /// as the host names what it stores. It is stored once the agent is
    /// made, before any message that carries it goes.
    pub async fn put_blob(
        &self,
        name: &str,
        mime: &str,
        bytes: Vec<u8>,
    ) -> Result<BlobRef, RpcError> {
        {
            // Read under the lock, so a file is held before the start takes
            // what was held, or not at all.
            let mut held = self.inner.held();
            let making = *self.inner.making.borrow();
            match making {
                Making::Asked { .. } | Making::Lost => {
                    let blob = BlobRef {
                        hash: Sha256::digest(&bytes).to_vec(),
                        size: bytes.len() as u64,
                        name: name.to_owned(),
                        mime: mime.to_owned(),
                    };
                    let file = HeldFile {
                        blob: blob.clone(),
                        bytes,
                    };
                    self.inner.hold(&mut held, file);
                    return Ok(blob);
                }
                Making::Refused => {
                    return Err(RpcError::Refused(wire::Error::new(
                        wire::ErrorCode::FailedPrecondition,
                        NOT_MADE,
                    )));
                }
                Making::Made | Making::Open => {}
            }
        }
        let kept = picture(mime, &bytes);
        let stored = self.inner.agent.put_blob(name, mime, bytes).await?;
        if let Some(kept) = kept {
            self.inner.model().blobs.insert(stored.hash.clone(), kept);
        }
        Ok(stored)
    }

    /// This session's whole history: the state its trace began from and
    /// every event since, which its record is checked against. It never
    /// goes into a dump.
    pub fn history(&self) -> ClientSessionHistory {
        self.inner.history()
    }

    /// This session's record: its history with nothing anybody wrote, as a
    /// dump carries it (see [`ui_state::record`]).
    pub fn record(&self) -> ClientSessionHistory {
        self.inner.record()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.inner.closed.store(true, Ordering::Release);
        if let Some(pump) = self.pump().take() {
            pump.abort();
        }
    }
}

impl DriverTrace<SessionState, Msg> {
    /// The state the trace ends in, rebuilt from its start and messages.
    pub fn replay(&self) -> SessionState {
        let mut state = self.start.clone();
        for msg in self.msgs() {
            state.update(msg.clone());
        }
        state
    }

    /// The trace as a dump carries it: the start and each message in wire
    /// form, the driver's own acts as it describes them.
    pub fn history(&self, agent_id: &[u8]) -> ClientSessionHistory {
        let traced = self
            .events
            .iter()
            .map(|traced| {
                let (event, size) = match &traced.event {
                    TraceEvent::Msg(msg) => {
                        let msg = msg.to_wire();
                        let size = msg.encoded_len();
                        (client_traced::Event::Msg(msg), size)
                    }
                    TraceEvent::Driver(driver) => {
                        let driver = format!("{driver:?}");
                        let size = driver.len();
                        (client_traced::Event::Driver(driver), size)
                    }
                };
                ClientTraced {
                    seq: traced.seq,
                    at_ms: traced.at_ms,
                    event: Some(event),
                    size: u32::try_from(size).unwrap_or(u32::MAX),
                }
            })
            .collect();
        ClientSessionHistory {
            agent_id: agent_id.to_vec(),
            start: Some(self.start.to_wire()),
            events: Some(ClientSessionEvents { traced }),
            structure_only: false,
        }
    }

    /// The trace's record: its history with every body, text, name and
    /// path emptied and each event's size kept.
    pub fn record(&self, agent_id: &[u8]) -> ClientSessionHistory {
        ui_state::record(self.history(agent_id))
    }
}

/// `n`, or less when only `room` more fit under the window's cap.
fn within(n: u32, room: Option<usize>) -> u32 {
    room.map_or(n, |room| n.min(u32::try_from(room).unwrap_or(u32::MAX)))
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Reads one stream until it ends or the model asks for a reload.
async fn read(
    inner: &Arc<Inner>,
    stream: &mut EventStream<SessionEvent>,
    backoff: &mut Backoff,
) -> End {
    loop {
        let next = tokio::select! {
            next = stream.next() => next,
            () = inner.reload.notified() => return End::Reload,
        };
        match next {
            Some(Ok(event)) => {
                let lagged = matches!(event.of, Some(session_event::Of::Lagged(_)));
                let caught_up = matches!(event.of, Some(session_event::Of::CaughtUp(_)));
                inner.event(event).await;
                if lagged {
                    return End::Lagged;
                }
                if caught_up {
                    backoff.reset();
                }
            }
            Some(Err(error)) => return End::Closed(Some(error)),
            None => return End::Closed(None),
        }
    }
}

/// The pump: Lagged reopens with a tail at once; the end of the stream
/// reconnects with backoff on the session's clock and re-tails. Uncertain
/// inputs settle at the next CaughtUp from the queue or the items, and the
/// rest stay for the person; nothing is resent.
async fn pump(inner: Arc<Inner>, stream: Option<EventStream<SessionEvent>>, ended: Option<End>) {
    let mut backoff = Backoff::default();
    let mut stream = stream;
    let mut ended = ended;
    loop {
        let end = match ended.take() {
            Some(end) => end,
            None => match stream.as_mut() {
                Some(stream) => read(&inner, stream, &mut backoff).await,
                None => End::Closed(None),
            },
        };
        stream = None;
        let mut wait = match end {
            End::Lagged => {
                inner.note(DriverEvent::Retail);
                false
            }
            End::Resumed => false,
            End::Reload => {
                inner.note(DriverEvent::Reload);
                inner.apply(Msg::Reloading);
                false
            }
            End::Closed(error) => {
                inner.note(DriverEvent::StreamEnded {
                    error: error.as_ref().map(DriverError::from),
                });
                inner.apply(Msg::Connection(Connection::Reconnecting));
                true
            }
        };
        while stream.is_none() {
            if wait {
                let until_ms = inner.clock.now_ms() + backoff.next_ms();
                inner.note(DriverEvent::Backoff { until_ms });
                inner.clock.sleep_until(until_ms).await;
            }
            match inner.subscribe().await {
                Ok(opened) => {
                    inner.note(inner.subscribed());
                    inner.apply(Msg::Connection(Connection::Live));
                    stream = Some(opened);
                }
                Err(error) if error.is_transport() => {
                    inner.note(DriverEvent::SubscribeFailed);
                    if !wait {
                        inner.apply(Msg::Connection(Connection::Reconnecting));
                    }
                    wait = true;
                }
                Err(error) => {
                    inner.note(DriverEvent::Ended {
                        error: DriverError::from(&error),
                    });
                    inner.model().ended = Some(error);
                    inner.changed.send_replace(());
                    return;
                }
            }
        }
    }
}
