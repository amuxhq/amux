//! One agent's chat as this device's daemon tells it: the stream, the pages
//! and files read beside it, and what this app sent.
//!
//! [`SessionState`] reduces all of it and decides nothing about calls; this
//! makes the calls it asks for and files what comes back.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use prost::Message as _;
use ui_state::{
    BlobStatus, Connection, InputId, InputOutcome, InputWhat, Key, Msg, SessionState, Unread, Work,
};
use wire::dump::{ClientSessionEvents, ClientSessionHistory, ClientTraced, client_traced};
use wire::{Agent, BlobRef, HostEntry, Input, PromptInput, SessionEvent, session_event};

use super::app::Ms;
use super::calls::OfAgent;
use super::failure::{Failure, NotSent};
use super::flight::{Address, Asked, Flight, Landing as _, Outcome};
use super::line::{Line, Stopped};
use super::trace::{Trace, Traced};
use super::{ChatId, calls};

/// The outline entries a chat opens with: a folded turn is about a phone
/// screen and three to six on a desk, so several screens anywhere.
const WIDE_TAIL: u32 = 24;
/// The most a chat's window keeps while the reader follows the newest. It
/// guards against a flood in the running turn. The window must still hold a
/// screen and what is paged in above it after trimming, or each new entry
/// would trim what the next page reads again.
const WIDE_CAP: u32 = 200;
/// What is held of a chat nobody has open and something still waits on.
const NARROW: u32 = 8;
/// How many older entries a page asks for.
const PAGE: u32 = 24;
/// The most a daemon answers with: for the way to a far message, in the
/// fewest reads.
const LONGEST_PAGE: u32 = 500;
/// How many of a turn's items one read of opening it asks for.
const TURN_PAGE: u32 = 200;
/// Maximum in-memory attachment bytes kept per open chat.
const BLOB_CACHE_BYTES: usize = 64 * 1024 * 1024;
/// How many pictures are read at once only to learn their size, so that one
/// the reader is looking at is not behind a chat full of them.
const SIZED_AT_ONCE: usize = 4;

/// Prefixes the reason of a report a transcript that failed its own check
/// asks for, and names that check.
const TRANSCRIPT_DUMP: &str = "the client's transcript: ";
pub const TRANSCRIPT_CHECK: &str = "transcript.window";

/// How much of a chat is followed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Depth {
    #[default]
    Off,
    /// Enough to hear what becomes of it.
    Narrow,
    /// Enough to read.
    Wide,
}

/// What a chat is followed for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SessionWant {
    pub depth: Depth,
    /// Somebody has it open: what it offers is read too.
    pub open: bool,
}

/// The read of older entries, for what sits at the top of a chat.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, uniffi::Enum)]
pub enum Older {
    #[default]
    Idle,
    Loading,
    /// Only the agent's host has them, and it cannot be reached.
    Unreachable,
    Failed,
}

/// An attachment's bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Blob {
    Fetching,
    Ready(Arc<[u8]>),
    Failed(String),
}

impl Blob {
    fn status(&self) -> BlobStatus {
        match self {
            Blob::Fetching => BlobStatus::Fetching,
            Blob::Ready(_) => BlobStatus::Ready,
            Blob::Failed(why) => BlobStatus::Failed(why.clone()),
        }
    }
}

struct CachedBlob {
    blob: Blob,
    /// Kept directly for an attachment in the composer before any transcript
    /// row names it.
    kept: bool,
    /// Monotonic insertion order for evicting oldest bytes under the cap.
    seq: u64,
}

impl CachedBlob {
    fn len(&self) -> usize {
        match &self.blob {
            Blob::Ready(bytes) => bytes.len(),
            Blob::Fetching | Blob::Failed(_) => 0,
        }
    }
}

struct Page {
    asked: Asked<wire::ListEntriesResponse>,
    epoch: u64,
    /// Read on until the window reaches this message.
    to: Option<u64>,
}

#[derive(Default)]
struct Catalogue {
    /// The one last asked for.
    hash: Option<Vec<u8>>,
    asked: Option<Asked<wire::GetBlobResponse>>,
    /// A reason to ask again came while the read was out, so its failure
    /// asks again at once: the host may have come back only after the read
    /// to it was lost.
    again: bool,
}

/// Catalogues by hash, shared by every chat whose agent offers the same.
pub(super) type Catalogues = BTreeMap<Vec<u8>, wire::Catalogue>;

type History = (SessionState, Vec<(u64, Ms, Traced<Msg>)>);

pub struct SessionFollow {
    at: ChatId,
    state: SessionState,
    trace: Trace<SessionState, Msg>,
    line: Line<wire::SubscribeSessionResponse>,
    want: SessionWant,
    /// The tail of a chat just opened is still to be read in.
    fill: bool,
    /// An item being read whole because a change to it did not fit what is
    /// held. What the stream says meanwhile waits, so later changes meet it.
    whole: Option<Asked<wire::GetItemResponse>>,
    waiting: VecDeque<SessionEvent>,
    page: Option<Page>,
    older: Older,
    /// The turns being read because the reader opened them.
    reading: BTreeMap<u64, Option<(Asked<wire::ListItemsResponse>, u64)>>,
    blobs: BTreeMap<Vec<u8>, CachedBlob>,
    blob_seq: u64,
    /// The width and height each file read here says its picture has, or
    /// None where it says none. They outlive the bytes, so a row keeps its
    /// room.
    sizes: BTreeMap<Vec<u8>, Option<(u32, u32)>>,
    /// Which change the window was at when it was last gone through for
    /// pictures of no known size.
    looked_at: Option<u64>,
    fetching: BTreeMap<Vec<u8>, Asked<wire::GetBlobResponse>>,
    catalogue: Catalogue,
    /// What this app sent and has not heard of.
    sending: Vec<Sending>,
    /// Messages and settings behind the one on its way. Two calls at once may
    /// arrive in either order: what a person wrote arrives in theirs, for the
    /// model they had picked by then, and an effort after the model that has
    /// it.
    behind: VecDeque<Input>,
    /// The agent's sandbox is not up. Messages and settings wait here until it
    /// is: a call held on its way there would be lost with this app.
    held: bool,
    /// The messages that were behind and will not go, whose words are for the
    /// composer to have back. A setting before them did not take, and they
    /// were written for what was picked; or the app is ending.
    unsent: Vec<PromptInput>,
    reported: bool,
}

struct Sending {
    id: InputId,
    in_turn: bool,
    setting: bool,
    outcome: Outcome<wire::SendInputResponse>,
}

fn prompt_of(input: &Input) -> Option<PromptInput> {
    match InputWhat::of(input) {
        InputWhat::Prompt { text, attachments } => Some(PromptInput {
            text,
            attachments,
            ..Default::default()
        }),
        _ => None,
    }
}

impl SessionFollow {
    pub(super) fn new(at: ChatId, agent: Agent) -> Self {
        let state = SessionState::new(agent, NARROW as usize);
        Self {
            at,
            trace: Trace::new(state.clone()),
            state,
            line: Line::default(),
            want: SessionWant::default(),
            fill: false,
            whole: None,
            waiting: VecDeque::new(),
            page: None,
            older: Older::Idle,
            reading: BTreeMap::new(),
            blobs: BTreeMap::new(),
            blob_seq: 0,
            sizes: BTreeMap::new(),
            looked_at: None,
            fetching: BTreeMap::new(),
            catalogue: Catalogue::default(),
            sending: Vec::new(),
            behind: VecDeque::new(),
            held: false,
            unsent: Vec::new(),
            reported: false,
        }
    }

    pub fn state(&self) -> &SessionState {
        &self.state
    }

    pub fn older(&self) -> Older {
        self.older
    }

    /// Whether a turn's work is still being read.
    pub fn reads(&self, turn: u64) -> bool {
        self.reading.contains_key(&turn)
    }

    pub fn blob(&self, hash: &[u8]) -> Option<&Blob> {
        self.blobs.get(hash).map(|entry| &entry.blob)
    }

    /// Each attachment whose bytes were asked for, and how they stand.
    pub fn blobs(&self) -> impl Iterator<Item = (&[u8], BlobStatus)> {
        let blobs = self.blobs.iter();
        blobs.map(|(hash, entry)| (hash.as_slice(), entry.blob.status()))
    }

    /// A picture's width and height, from its reference or else from its
    /// file, once that was read.
    pub fn picture_size(&self, picture: &BlobRef) -> Option<(u32, u32)> {
        if picture.width > 0 && picture.height > 0 {
            return Some((picture.width, picture.height));
        }
        self.sizes.get(&picture.hash).copied().flatten()
    }

    /// Why the daemon will not serve it any more: the agent is gone.
    pub fn refused(&self) -> Option<&Failure> {
        self.line.refused()
    }

    /// Something sent has not been answered, so this must not be let go.
    pub(super) fn busy(&self) -> bool {
        !self.sending.is_empty() || !self.behind.is_empty() || !self.unsent.is_empty()
    }

    /// What it was told since the trace began, as a report carries it, with
    /// nothing anybody wrote.
    pub fn record(&self) -> ClientSessionHistory {
        ui_state::record(history(&self.at.agent.agent, self.trace.whole()))
    }

    fn ask<R: calls::Ask<calls::Profile> + OfAgent>(
        &self,
        flight: &mut Flight,
        mut request: R,
    ) -> Asked<R::Answer> {
        request.of_agent(self.at.agent.agent.clone());
        flight.ask(Address::Profile(self.at.profile.clone()), request)
    }

    fn apply(&mut self, now: Ms, flight: &mut Flight, msg: Msg) -> ui_state::Outcome {
        self.trace
            .record(&self.state, now, Traced::Msg(msg.clone()));
        let outcome = self.state.update(msg);
        if let Some(why) = &outcome.broken {
            self.report(flight, why);
        }
        if outcome.reload {
            self.line.drop_stream();
            self.apply(now, flight, Msg::Reloading);
        }
        outcome
    }

    fn note(&mut self, now: Ms, what: String) {
        self.trace.record(&self.state, now, Traced::Note(what));
    }

    /// A transcript that fails its own check is a fault of this app. The
    /// profile is asked for a report with the trace as it stands, which
    /// replays to the break. Once, as the same transcript fails again each
    /// time it is checked.
    fn report(&mut self, flight: &mut Flight, why: &str) {
        if std::mem::replace(&mut self.reported, true) {
            return;
        }
        let request = wire::DumpRequest {
            reason: format!("{TRANSCRIPT_DUMP}{why}"),
            automatic: true,
            sessions: vec![self.record().encode_to_vec()],
            check: TRANSCRIPT_CHECK.to_owned(),
        };
        flight
            .change(Address::Profile(self.at.profile.clone()), request)
            .hand_over(flight, |_, _| {});
    }

    // --- what the fleet says of it ---------------------------------------

    pub(super) fn set_entry(&mut self, now: Ms, flight: &mut Flight, agent: &Agent) {
        if self.state.agent() != agent {
            self.apply(now, flight, Msg::Entry(agent.clone()));
        }
    }

    pub(super) fn set_host(&mut self, now: Ms, flight: &mut Flight, host: &HostEntry) {
        if self.state.host() != Some(host) {
            self.apply(now, flight, Msg::Host(host.clone()));
        }
    }

    // --- how much is wanted ----------------------------------------------

    pub(super) fn set_want(&mut self, now: Ms, flight: &mut Flight, want: SessionWant) {
        let was = std::mem::replace(&mut self.want, want);
        if was == want {
            return;
        }
        if was.depth == Depth::Wide && want.depth < Depth::Wide {
            // Where the reader was, which turns were open, and the
            // attachment bytes fetched for reading go when they leave.
            self.reading.clear();
            self.page = None;
            self.older = Older::Idle;
            self.blobs.clear();
            self.fetching.clear();
            self.apply(now, flight, Msg::Following(true));
            self.apply(now, flight, Msg::Left);
        }
        if want.open && !was.open {
            self.ask_for_catalogue_again();
        }
        if was.depth != want.depth {
            let cap = match want.depth {
                Depth::Wide => WIDE_CAP,
                Depth::Narrow | Depth::Off => NARROW,
            };
            self.apply(now, flight, Msg::Window(cap as usize));
            // A stream not open yet brings the tail itself.
            self.fill = want.depth == Depth::Wide && self.line.is_open();
        }
    }

    fn tail(&self) -> u32 {
        match self.want.depth {
            Depth::Wide => WIDE_TAIL,
            Depth::Narrow | Depth::Off => NARROW,
        }
    }

    // --- each step --------------------------------------------------------

    /// Files everything that came back.
    pub(super) fn hear(&mut self, now: Ms, flight: &mut Flight, catalogues: &mut Catalogues) {
        self.hear_sent(now, flight);
        loop {
            if let Some(whole) = &mut self.whole {
                let Some(read) = whole.take(flight) else {
                    break;
                };
                self.whole = None;
                match read {
                    Ok(wire::GetItemResponse { item: Some(item) }) => {
                        let of = Some(session_event::Of::Item(item));
                        self.apply(now, flight, Msg::Event(SessionEvent { of }));
                    }
                    Ok(_) => {}
                    Err(why) => self.note(now, format!("GetFailed {}", kind_of(&why))),
                }
            }
            let next = match self.waiting.pop_front() {
                Some(event) => Some(event),
                None => self.line.next(flight).and_then(|said| said.event),
            };
            match next {
                Some(event) => self.event(now, flight, event),
                None => break,
            }
        }
        match self.line.stopped(now, flight) {
            Some(Stopped::Broke) => {
                self.apply(now, flight, Msg::Connection(Connection::Reconnecting));
            }
            Some(Stopped::Refused) => self.note(now, "Ended".to_owned()),
            None => {}
        }
        self.hear_page(now, flight);
        self.hear_turns(now, flight);
        self.prune_unreferenced_blobs(now, flight);
        self.hear_blobs(now, flight);
        self.hear_catalogue(now, flight, catalogues);
    }

    fn event(&mut self, now: Ms, flight: &mut Flight, event: SessionEvent) {
        if self.state.connection() != Connection::Live {
            self.apply(now, flight, Msg::Connection(Connection::Live));
        }
        let caught_up = matches!(event.of, Some(session_event::Of::CaughtUp(_)));
        let lagged = matches!(event.of, Some(session_event::Of::Lagged(_)));
        let outcome = self.apply(now, flight, Msg::Event(event));
        if caught_up {
            self.line.steady();
            // The agent's host answers, so a read that failed while it
            // could not be reached is worth making again.
            self.ask_for_catalogue_again();
            self.fetch_failed_again(now, flight);
        }
        if lagged {
            // The daemon closes it and serves a fresh tail at once.
            self.line.drop_stream();
        }
        if let Some(key) = outcome.need_get {
            self.read_whole(flight, key);
        }
    }

    fn read_whole(&mut self, flight: &mut Flight, key: Key) {
        let request = wire::GetItemRequest {
            key,
            ..Default::default()
        };
        self.whole = Some(self.ask(flight, request));
    }

    /// Opens what should be open, and reads on what is being read. `may` is
    /// whether the agent is there to be followed and the app may hold a
    /// stream. Says when it next has something to do.
    pub(super) fn tend(
        &mut self,
        now: Ms,
        flight: &mut Flight,
        may: bool,
        catalogues: &Catalogues,
    ) -> Option<Ms> {
        let mut wake = None;
        if !may {
            if self.line.is_open() {
                self.line.drop_stream();
                self.waiting.clear();
                self.whole = None;
                self.apply(now, flight, Msg::Connection(Connection::Reconnecting));
            }
        } else {
            let mut request = wire::SubscribeSessionRequest {
                tail: self.tail(),
                ..Default::default()
            };
            request.of_agent(self.at.agent.agent.clone());
            let to = Address::Profile(self.at.profile.clone());
            wake = self.line.tend(now, || flight.listen(to, request));
        }
        if self.fill && self.page.is_none() && self.state.has_snapshot() {
            self.fill = false;
            let wanted = self.state.transcript().tail_wanted(WIDE_TAIL as usize);
            self.read_page(now, flight, u32::try_from(wanted).unwrap_or(PAGE), None);
        }
        self.read_turns(now, flight);
        self.want_catalogue(now, flight, catalogues);
        self.size_pictures(now, flight);
        wake
    }

    // --- sending ----------------------------------------------------------

    /// Sends an input, drawn as on its way from now. What becomes of it is
    /// in the state, by its id.
    pub(super) fn send(&mut self, now: Ms, flight: &mut Flight, input: Input) {
        self.apply(now, flight, Msg::Send(input.clone()));
        self.carry(flight, input);
    }

    /// Sends an input already drawn as on its way.
    pub(super) fn carry(&mut self, flight: &mut Flight, input: Input) {
        let what = InputWhat::of(&input);
        let setting = what == InputWhat::Setting;
        let in_turn = setting || matches!(what, InputWhat::Prompt { .. });
        if in_turn && (self.held || self.sending.iter().any(|sent| sent.in_turn)) {
            self.behind.push_back(input);
            return;
        }
        let id = input.input_id.clone();
        let request = wire::SendInputRequest {
            agent_id: self.at.agent.agent.clone(),
            input: Some(input),
        };
        let to = Address::Host(self.at.profile.clone(), self.at.agent.host.clone());
        self.sending.push(Sending {
            id,
            in_turn,
            setting,
            outcome: flight.change(to, request),
        });
    }

    /// Draws an input as on its way without sending it: something else
    /// carries it.
    pub(super) fn show_sending(&mut self, now: Ms, flight: &mut Flight, input: Input) {
        self.apply(now, flight, Msg::Send(input));
    }

    /// What became of an input something else carried.
    pub(super) fn sent(
        &mut self,
        now: Ms,
        flight: &mut Flight,
        id: InputId,
        outcome: InputOutcome,
    ) {
        self.apply(now, flight, Msg::Sent(id, outcome));
    }

    pub(super) fn discard(&mut self, now: Ms, flight: &mut Flight, id: InputId) {
        self.behind.retain(|input| input.input_id != id);
        self.apply(now, flight, Msg::Discard(id));
    }

    fn hear_sent(&mut self, now: Ms, flight: &mut Flight) {
        let mut landed = Vec::new();
        self.sending.retain_mut(|sent| {
            let Some(result) = sent.outcome.take(flight) else {
                return true;
            };
            landed.push((sent.id.clone(), sent.setting, outcome_of(result)));
            false
        });
        for (id, setting, outcome) in landed {
            let taken = took(&outcome);
            self.apply(now, flight, Msg::Sent(id, outcome));
            if setting && !taken {
                self.recall(now, flight);
            }
        }
        self.next_goes(flight);
    }

    fn next_goes(&mut self, flight: &mut Flight) {
        if !self.held
            && !self.sending.iter().any(|sent| sent.in_turn)
            && let Some(next) = self.behind.pop_front()
        {
            self.carry(flight, next);
        }
    }

    /// Whether what is sent waits here for its agent's sandbox.
    pub(super) fn hold(&mut self, flight: &mut Flight, held: bool) {
        self.held = held;
        self.next_goes(flight);
    }

    /// Whether something waits its turn.
    pub(crate) fn waits(&self) -> bool {
        !self.behind.is_empty()
    }

    /// The messages that wait their turn, oldest first.
    pub(crate) fn waiting(&self) -> impl Iterator<Item = PromptInput> {
        self.behind.iter().filter_map(prompt_of)
    }

    /// Whether anything the person sent is still to be answered or to go.
    pub(super) fn sends(&self) -> bool {
        !self.sending.is_empty() || self.waits()
    }

    /// Nothing follows from how what it sent lands.
    pub(super) fn let_go(self, flight: &mut Flight) {
        for sent in self.sending {
            sent.outcome.hand_over(flight, |_, _| {});
        }
    }

    /// Lets nothing more go of what waits its turn.
    pub(super) fn recall(&mut self, now: Ms, flight: &mut Flight) {
        for input in std::mem::take(&mut self.behind) {
            self.apply(now, flight, Msg::Discard(input.input_id.clone()));
            self.unsent.extend(prompt_of(&input));
        }
    }

    /// The messages that will not go, oldest first, for the composer to have
    /// back.
    pub(super) fn take_unsent(&mut self) -> Vec<PromptInput> {
        std::mem::take(&mut self.unsent)
    }

    // --- reading back -----------------------------------------------------

    /// Where the reader is: at the newest, or in history.
    pub(super) fn following(&mut self, now: Ms, flight: &mut Flight, following: bool) {
        if self.state.following() != following {
            self.apply(now, flight, Msg::Following(following));
        }
    }

    /// Reads a page of older entries in above the window, unless one is on
    /// its way or there are none.
    pub(super) fn read_older(&mut self, now: Ms, flight: &mut Flight) {
        if self.page.is_none() && self.state.transcript().has_older() {
            self.read_page(now, flight, PAGE, None);
        }
    }

    /// Reads older entries in until the window reaches `order`, however far
    /// back. Say first that the reader left the newest, as a window that
    /// follows it takes only what fits.
    pub(super) fn read_back_to(&mut self, now: Ms, flight: &mut Flight, order: u64) {
        let transcript = self.state.transcript();
        let held = transcript.oldest_held().is_some_and(|held| held <= order);
        if !held && transcript.has_older() {
            self.read_page(now, flight, LONGEST_PAGE, Some(order));
        }
    }

    fn read_page(&mut self, now: Ms, flight: &mut Flight, most: u32, to: Option<u64>) {
        let room = self.state.page_room().map(|room| room as u64);
        let page_size = room.map_or(most, |room| room.min(most.into()) as u32);
        if page_size == 0 {
            return;
        }
        let before_order = self.state.oldest_entry();
        self.note(now, format!("Entries {before_order:?} {page_size}"));
        let request = wire::ListEntriesRequest {
            before_order,
            page_size,
            ..Default::default()
        };
        self.older = Older::Loading;
        self.page = Some(Page {
            asked: self.ask(flight, request),
            epoch: self.state.epoch(),
            to,
        });
    }

    fn hear_page(&mut self, now: Ms, flight: &mut Flight) {
        let Some(page) = &mut self.page else { return };
        let Some(read) = page.asked.take(flight) else {
            return;
        };
        let (epoch, to) = (page.epoch, page.to);
        self.page = None;
        match read {
            Ok(page) => {
                self.older = Older::Idle;
                let any = !page.entries.is_empty();
                let entries = Msg::Entries {
                    entries: page.entries,
                    exhausted: page.exhausted,
                    epoch,
                };
                self.apply(now, flight, entries);
                if let Some(order) = to.filter(|_| any) {
                    self.read_back_to(now, flight, order);
                }
            }
            Err(why) => {
                self.note(now, format!("PageFailed {}", kind_of(&why)));
                self.older = match why {
                    Failure::NotSent(NotSent::Unreachable) => Older::Unreachable,
                    _ => Older::Failed,
                };
            }
        }
    }

    /// Reads the work of a finished turn, or the running turn's earlier
    /// work, until the window holds it whole or the reader closes it.
    pub(super) fn open_turn(&mut self, turn: u64) {
        self.reading.entry(turn).or_default();
    }

    /// A read of the turn stops, and one that failed is made again when it
    /// opens next. Its items stay while the turn is in the window.
    pub(super) fn close_turn(&mut self, now: Ms, flight: &mut Flight, turn: u64) {
        self.reading.remove(&turn);
        self.apply(now, flight, Msg::TurnClosed { turn });
        self.prune_unreferenced_blobs(now, flight);
    }

    fn read_turns(&mut self, now: Ms, flight: &mut Flight) {
        let idle: Vec<u64> = self
            .reading
            .iter()
            .filter(|(_, read)| read.is_none())
            .map(|(turn, _)| *turn)
            .collect();
        for turn in idle {
            let transcript = self.state.transcript();
            let failed = transcript
                .turn(turn)
                .is_some_and(|held| held.unread.is_some());
            let Some(Work::Folded { through }) = transcript.work(turn).filter(|_| !failed) else {
                self.reading.remove(&turn);
                continue;
            };
            let epoch = self.state.epoch();
            self.apply(now, flight, Msg::TurnAsked { turn, epoch });
            let request = wire::ListItemsRequest {
                turn,
                after_order: through,
                page_size: TURN_PAGE,
                ..Default::default()
            };
            let asked = self.ask(flight, request);
            self.reading.insert(turn, Some((asked, epoch)));
        }
    }

    fn hear_turns(&mut self, now: Ms, flight: &mut Flight) {
        let mut read = Vec::new();
        for (turn, reading) in &mut self.reading {
            if let Some((asked, epoch)) = reading
                && let Some(page) = asked.take(flight)
            {
                read.push((*turn, *epoch, page));
                *reading = None;
            }
        }
        for (turn, epoch, page) in read {
            let page = match page {
                Ok(page) => page,
                Err(why) => {
                    let why = match why {
                        Failure::NotSent(NotSent::Unreachable) => Unread::Unreachable,
                        _ => Unread::Failed,
                    };
                    self.reading.remove(&turn);
                    self.apply(now, flight, Msg::TurnUnread { turn, epoch, why });
                    continue;
                }
            };
            let over = page.done || page.items.is_empty();
            let items = Msg::TurnItems {
                turn,
                items: page.items,
                done: page.done,
                epoch,
            };
            self.apply(now, flight, items);
            if over {
                self.reading.remove(&turn);
                // Its owner says that was all of it, yet it is not whole
                // here: nothing more will come, so it stops reading as
                // loading.
                let folded = self.state.transcript().work(turn);
                if matches!(folded, Some(Work::Folded { .. })) {
                    let why = Unread::Failed;
                    self.apply(now, flight, Msg::TurnUnread { turn, epoch, why });
                }
            }
        }
    }

    // --- attachments ------------------------------------------------------

    /// Reads an attachment's bytes, unless they are here or on their way.
    pub(super) fn fetch(&mut self, now: Ms, flight: &mut Flight, hash: &[u8]) {
        if matches!(self.blob(hash), Some(Blob::Fetching | Blob::Ready(_))) {
            return;
        }
        let request = wire::GetBlobRequest {
            hash: hash.to_vec(),
            ..Default::default()
        };
        let asked = self.ask(flight, request);
        self.fetching.insert(hash.to_vec(), asked);
        self.set_blob(now, flight, hash.to_vec(), Blob::Fetching, false);
    }

    /// Reads the pictures whose references do not say how large they are,
    /// newest first, while somebody has the chat open. A client draws one
    /// only once its room is known, so it asks for none of these itself. An
    /// agent that writes a picture's element out again may leave its size
    /// out, and the references made before they had one never say.
    fn size_pictures(&mut self, now: Ms, flight: &mut Flight) {
        use wire::attachment::Of;
        if !self.want.open || self.looked_at == Some(self.state.window()) {
            return;
        }
        // Whatever comes of a read moves it, and so has the rest looked for.
        self.looked_at = Some(self.state.window());
        let room = SIZED_AT_ONCE.saturating_sub(self.fetching.len());
        let held = self.state.transcript().iter().rev();
        let pictures = held.flat_map(|held| &held.item.attachments);
        let pictures = pictures.filter_map(|attachment| match &attachment.of {
            Some(Of::Image(picture)) => Some(picture),
            _ => None,
        });
        let wanted = pictures.filter(|picture| {
            (picture.width == 0 || picture.height == 0)
                && picture.size <= ui_format::THUMBNAIL_SIZE_LIMIT
                && !self.sizes.contains_key(&picture.hash)
                && !self.blobs.contains_key(&picture.hash)
        });
        let wanted: Vec<_> = wanted.take(room).map(|it| it.hash.clone()).collect();
        for hash in wanted {
            self.fetch(now, flight, &hash);
        }
    }

    /// Reads again the attachments whose bytes could not be read, so a
    /// picture on screen comes in by itself once its host answers.
    fn fetch_failed_again(&mut self, now: Ms, flight: &mut Flight) {
        let failed = self.blobs.iter();
        let failed = failed.filter(|(_, entry)| matches!(entry.blob, Blob::Failed(_)));
        let failed: Vec<Vec<u8>> = failed.map(|(hash, _)| hash.clone()).collect();
        for hash in failed {
            self.fetch(now, flight, &hash);
        }
    }

    /// Holds bytes this app already has: a picture just attached is drawn
    /// from here rather than read back from the host it went to.
    pub(super) fn keep(&mut self, now: Ms, flight: &mut Flight, hash: Vec<u8>, bytes: Arc<[u8]>) {
        self.fetching.remove(&hash);
        self.set_blob(now, flight, hash, Blob::Ready(bytes), true);
    }

    fn set_blob(&mut self, now: Ms, flight: &mut Flight, hash: Vec<u8>, blob: Blob, kept: bool) {
        let status = blob.status();
        let is_ready = matches!(blob, Blob::Ready(_));
        if let Blob::Ready(bytes) = &blob {
            let size = attachments::picture_size(bytes);
            self.sizes.insert(hash.clone(), size);
        }
        self.blob_seq += 1;
        let seq = self.blob_seq;
        self.blobs
            .insert(hash.clone(), CachedBlob { blob, kept, seq });
        self.apply(
            now,
            flight,
            Msg::Blob {
                hash: hash.clone(),
                status,
            },
        );
        if is_ready {
            self.enforce_blob_cap(now, flight, &hash);
        }
    }

    fn evict_blob(&mut self, now: Ms, flight: &mut Flight, hash: Vec<u8>) {
        self.blobs.remove(&hash);
        self.apply(
            now,
            flight,
            Msg::Blob {
                hash,
                status: BlobStatus::Missing,
            },
        );
    }

    /// Drops cached blobs whose rows have aged out of the window, leaving
    /// in-flight fetches and composer attachments untouched until their rows
    /// land and age out.
    fn prune_unreferenced_blobs(&mut self, now: Ms, flight: &mut Flight) {
        if self.blobs.is_empty() {
            return;
        }
        for (hash, entry) in &mut self.blobs {
            if entry.kept && self.state.transcript_references_blob(hash) {
                entry.kept = false;
            }
        }
        let drop: Vec<Vec<u8>> = self
            .blobs
            .iter()
            .filter(|(hash, entry)| {
                !entry.kept
                    && !matches!(entry.blob, Blob::Fetching)
                    && !self.state.references_blob(hash)
            })
            .map(|(hash, _)| hash.clone())
            .collect();
        for hash in drop {
            self.evict_blob(now, flight, hash);
        }
    }

    /// Evicts oldest cached bytes when total ready bytes exceed the per-chat
    /// cap, never evicting `protect` or in-flight fetches and preferring
    /// non-composer blobs first.
    fn enforce_blob_cap(&mut self, now: Ms, flight: &mut Flight, protect: &[u8]) {
        let mut total: usize = self.blobs.values().map(CachedBlob::len).sum();
        while total > BLOB_CACHE_BYTES {
            let victim = self
                .blobs
                .iter()
                .filter(|(hash, entry)| {
                    hash.as_slice() != protect
                        && !matches!(entry.blob, Blob::Fetching)
                        && entry.len() > 0
                })
                .min_by_key(|(_, entry)| (entry.kept, entry.seq))
                .map(|(hash, entry)| (hash.clone(), entry.len()));
            let Some((hash, bytes)) = victim else {
                break;
            };
            total = total.saturating_sub(bytes);
            self.evict_blob(now, flight, hash);
        }
    }

    fn hear_blobs(&mut self, now: Ms, flight: &mut Flight) {
        let mut read = Vec::new();
        self.fetching.retain(|hash, asked| {
            let Some(landed) = asked.take(flight) else {
                return true;
            };
            read.push((hash.clone(), landed));
            false
        });
        for (hash, landed) in read {
            let blob = match landed {
                Ok(blob) => Blob::Ready(blob.bytes.into()),
                Err(why) => Blob::Failed(why.to_string()),
            };
            self.set_blob(now, flight, hash, blob, false);
        }
    }

    // --- what the agent offers --------------------------------------------

    fn ask_for_catalogue_again(&mut self) {
        match self.catalogue.asked {
            Some(_) => self.catalogue.again = true,
            None => self.catalogue.hash = None,
        }
    }

    /// Reads the catalogue the newest snapshot names, while somebody has
    /// the chat open. A read that failed is not made again at every change
    /// after it, only when it may end differently.
    fn want_catalogue(&mut self, now: Ms, flight: &mut Flight, held: &Catalogues) {
        // A provider's own subagent offers nothing to pick: its parent's
        // chat has the catalogue.
        if !self.want.open || self.state.native() {
            return;
        }
        let Some(wanted) = self.state.agent_state().catalogue.clone() else {
            return;
        };
        if self.state.held_catalogue() == Some(&wanted) {
            return;
        }
        if let Some(catalogue) = held.get(&wanted) {
            let catalogue = Msg::Catalogue {
                hash: wanted,
                catalogue: catalogue.clone(),
            };
            self.apply(now, flight, catalogue);
            return;
        }
        if self.catalogue.hash.as_ref() == Some(&wanted) {
            return;
        }
        let request = wire::GetBlobRequest {
            hash: wanted.clone(),
            ..Default::default()
        };
        self.catalogue = Catalogue {
            hash: Some(wanted),
            asked: Some(self.ask(flight, request)),
            again: false,
        };
    }

    fn hear_catalogue(&mut self, now: Ms, flight: &mut Flight, held: &mut Catalogues) {
        let Some(asked) = &mut self.catalogue.asked else {
            return;
        };
        let Some(read) = asked.take(flight) else {
            return;
        };
        self.catalogue.asked = None;
        let again = std::mem::take(&mut self.catalogue.again);
        let decoded = read.ok().and_then(|blob| {
            let catalogue = wire::Catalogue::decode(blob.bytes.as_slice()).ok()?;
            Some((self.catalogue.hash.clone()?, catalogue))
        });
        match decoded {
            Some((hash, catalogue)) => {
                held.insert(hash, catalogue);
            }
            None => {
                self.note(now, "CatalogueFailed".to_owned());
                if again {
                    self.catalogue.hash = None;
                }
            }
        }
    }
}

/// What a send's answer says of the input. One that never left is the
/// host's being away, and the composer holds it; one whose answer was lost
/// may have arrived, and is never sent again on its own.
fn outcome_of(result: Result<wire::SendInputResponse, Failure>) -> InputOutcome {
    let refused = |words: String| {
        InputOutcome::Reply(wire::SendInputResponse {
            of: Some(wire::send_input_response::Of::Rejected(wire::Rejected {
                refusal: wire::Refusal::Unspecified as i32,
                detail: Some(words),
            })),
        })
    };
    match result {
        Ok(reply) => InputOutcome::Reply(reply),
        Err(Failure::Unsure(_)) => InputOutcome::Lost,
        Err(Failure::NotSent(NotSent::Unreachable)) => InputOutcome::NotSent { detail: None },
        Err(Failure::NotSent(NotSent::Lapsed(words))) => InputOutcome::NotSent {
            detail: Some(words),
        },
        Err(Failure::NotSent(NotSent::Revoked(words))) => refused(words),
        Err(Failure::Refused(error)) if error.code() == wire::ErrorCode::Unavailable => {
            InputOutcome::NotSent { detail: None }
        }
        Err(Failure::Refused(error)) => refused(error.message),
    }
}

/// Whether the agent is known to have done what it was asked.
fn took(outcome: &InputOutcome) -> bool {
    use wire::send_input_response::Of;
    matches!(outcome, InputOutcome::Reply(reply) if matches!(reply.of, Some(Of::Accepted(_))))
}

/// What kind of failure, never its words: a refusal's may be another
/// host's, and are not this app's to put in a report.
fn kind_of(why: &Failure) -> String {
    match why {
        Failure::NotSent(_) => "not sent".to_owned(),
        Failure::Refused(error) => format!("{:?}", error.code()),
        Failure::Unsure(_) => "lost".to_owned(),
    }
}

fn history(agent_id: &[u8], (start, events): History) -> ClientSessionHistory {
    let traced = events
        .into_iter()
        .map(|(seq, at_ms, event)| {
            let (event, size) = match event {
                Traced::Msg(msg) => {
                    let msg = msg.to_wire();
                    let size = msg.encoded_len();
                    (client_traced::Event::Msg(msg), size)
                }
                Traced::Note(note) => {
                    let size = note.len();
                    (client_traced::Event::Driver(note), size)
                }
            };
            ClientTraced {
                seq,
                at_ms,
                event: Some(event),
                size: u32::try_from(size).unwrap_or(u32::MAX),
            }
        })
        .collect();
    ClientSessionHistory {
        agent_id: agent_id.to_vec(),
        start: Some(start.to_wire()),
        events: Some(ClientSessionEvents { traced }),
        structure_only: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kit::app::Output;
    use crate::kit::calls::Response;
    use crate::kit::failure::{Failure, NotSent};

    fn test_session() -> SessionFollow {
        let chat = ChatId {
            profile: vec![1; 16],
            agent: ui_state::AgentKey {
                host: vec![2; 16],
                agent: vec![3; 16],
            },
        };
        let agent = Agent {
            agent_id: vec![3; 16],
            host_id: vec![2; 16],
            kind: wire::Kind::Claude as i32,
            ..Default::default()
        };
        SessionFollow::new(chat, agent)
    }

    fn wide() -> SessionWant {
        SessionWant {
            depth: Depth::Wide,
            open: true,
        }
    }

    fn narrow() -> SessionWant {
        SessionWant {
            depth: Depth::Narrow,
            open: false,
        }
    }

    fn item_with_blob(order: u64, hash: Vec<u8>) -> wire::Item {
        wire::Item {
            key: format!("k{order}"),
            order,
            revision: 1,
            turn: 1,
            from_person: true,
            text: "look".into(),
            attachments: vec![wire::Attachment {
                of: Some(wire::attachment::Of::Image(wire::BlobRef {
                    hash,
                    name: "shot.png".into(),
                    mime: "image/png".into(),
                    size: 4,
                    ..Default::default()
                })),
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    #[test]
    fn a_picture_that_could_not_be_read_is_read_again_once_the_host_answers() {
        let mut session = test_session();
        let mut flight = Flight::default();
        let mut catalogues = Catalogues::new();
        session.set_want(1, &mut flight, wide());
        let hash = vec![10; 32];
        let item = session_event::Of::Item(item_with_blob(1, hash.clone()));
        session.event(2, &mut flight, SessionEvent { of: Some(item) });

        session.fetch(3, &mut flight, &hash);
        let call = flight
            .drain()
            .find_map(|output| match output {
                Output::Call { call, .. } => Some(call),
                _ => None,
            })
            .expect("GetBlob call");
        flight.answered(call, Err(Failure::NotSent(NotSent::Unreachable)));
        session.hear(4, &mut flight, &mut catalogues);
        assert!(matches!(session.blob(&hash), Some(Blob::Failed(_))));

        let caught_up = session_event::Of::CaughtUp(wire::CaughtUp { revision: 0 });
        let caught_up = SessionEvent {
            of: Some(caught_up),
        };
        session.event(5, &mut flight, caught_up);
        assert!(matches!(session.blob(&hash), Some(Blob::Fetching)));
    }

    #[test]
    fn wide_to_narrow_clears_blobs_and_cancels_in_flight_fetches() {
        let mut session = test_session();
        let mut flight = Flight::default();
        session.set_want(1, &mut flight, wide());

        let ready_hash = vec![1; 32];
        let fetching_hash = vec![2; 32];
        session.keep(2, &mut flight, ready_hash.clone(), vec![9u8; 8].into());
        session.fetch(3, &mut flight, &fetching_hash);
        let _ = flight.drain().collect::<Vec<_>>();

        assert!(matches!(session.blob(&ready_hash), Some(Blob::Ready(_))));
        assert!(matches!(session.blob(&fetching_hash), Some(Blob::Fetching)));
        assert_eq!(session.state().blob(&ready_hash), BlobStatus::Ready);

        session.set_want(4, &mut flight, narrow());
        flight.sweep();
        let cancelled = flight
            .drain()
            .any(|output| matches!(output, Output::Cancel { .. }));

        assert!(cancelled, "in-flight blob fetch should be cancelled");
        assert!(session.blob(&ready_hash).is_none());
        assert!(session.blob(&fetching_hash).is_none());
        assert_eq!(session.state().blob(&ready_hash), BlobStatus::Missing);
        assert_eq!(session.state().blob(&fetching_hash), BlobStatus::Missing);
    }

    #[test]
    fn unreferenced_blobs_are_pruned_while_composer_and_in_flight_blobs_stay() {
        let mut session = test_session();
        let mut flight = Flight::default();
        let mut catalogues = Catalogues::new();
        session.set_want(1, &mut flight, wide());

        let old_hash = vec![10; 32];
        let kept_hash = vec![11; 32];
        let inflight_hash = vec![12; 32];

        // Put a row with old_hash in the window, fetch it, and land its bytes.
        session.event(
            2,
            &mut flight,
            SessionEvent {
                of: Some(session_event::Of::Item(item_with_blob(1, old_hash.clone()))),
            },
        );
        session.fetch(3, &mut flight, &old_hash);
        let call = flight
            .drain()
            .find_map(|output| match output {
                Output::Call { call, .. } => Some(call),
                _ => None,
            })
            .expect("GetBlob call");
        flight.answered(
            call,
            Ok(Response::GetBlob(Box::new(wire::GetBlobResponse {
                bytes: vec![7u8; 16],
            }))),
        );
        session.hear(4, &mut flight, &mut catalogues);
        assert!(matches!(session.blob(&old_hash), Some(Blob::Ready(_))));

        // Keep an unsent composer blob and start an in-flight fetch.
        session.keep(5, &mut flight, kept_hash.clone(), vec![8u8; 16].into());
        session.fetch(6, &mut flight, &inflight_hash);
        let _ = flight.drain().collect::<Vec<_>>();

        // Reset the transcript so order 1 ages out completely.
        session.event(
            7,
            &mut flight,
            SessionEvent {
                of: Some(session_event::Of::Reset(wire::Reset { generation: 2 })),
            },
        );
        session.event(
            8,
            &mut flight,
            SessionEvent {
                of: Some(session_event::Of::CaughtUp(wire::CaughtUp { revision: 0 })),
            },
        );
        session.hear(9, &mut flight, &mut catalogues);

        assert!(session.blob(&old_hash).is_none());
        assert_eq!(session.state().blob(&old_hash), BlobStatus::Missing);
        assert!(
            matches!(session.blob(&kept_hash), Some(Blob::Ready(_))),
            "unsent composer blob stays until reflected and aged out"
        );
        assert!(
            matches!(session.blob(&inflight_hash), Some(Blob::Fetching)),
            "in-flight blob fetch stays"
        );
    }

    #[test]
    fn blob_cache_evicts_oldest_ready_bytes_past_cap() {
        let mut session = test_session();
        let mut flight = Flight::default();
        session.set_want(1, &mut flight, wide());

        let chunk = BLOB_CACHE_BYTES / 2 + 1;
        let first = vec![20; 32];
        let second = vec![21; 32];
        session.set_blob(
            2,
            &mut flight,
            first.clone(),
            Blob::Ready(vec![1u8; chunk].into()),
            false,
        );
        session.set_blob(
            3,
            &mut flight,
            second.clone(),
            Blob::Ready(vec![2u8; chunk].into()),
            false,
        );

        assert!(session.blob(&first).is_none());
        assert_eq!(session.state().blob(&first), BlobStatus::Missing);
        assert!(matches!(session.blob(&second), Some(Blob::Ready(_))));
    }
}
