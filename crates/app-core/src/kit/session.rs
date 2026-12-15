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
use wire::{Agent, HostEntry, Input, SessionEvent, session_event};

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
/// What is held of a chat nobody has open: its line in the list reads the
/// newest of it.
const NARROW: u32 = 8;
/// How many older entries a page asks for.
const PAGE: u32 = 24;
/// The most a daemon answers with: for the way to a far message, in the
/// fewest reads.
const LONGEST_PAGE: u32 = 500;
/// How many of a turn's items one read of opening it asks for.
const TURN_PAGE: u32 = 200;

/// Prefixes the reason of a report a transcript that failed its own check
/// asks for, and names that check.
const TRANSCRIPT_DUMP: &str = "the client's transcript: ";
pub const TRANSCRIPT_CHECK: &str = "transcript.window";

/// How much of a chat is followed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Depth {
    #[default]
    Off,
    /// Enough for its line in a list.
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
    blobs: BTreeMap<Vec<u8>, Blob>,
    fetching: BTreeMap<Vec<u8>, Asked<wire::GetBlobResponse>>,
    catalogue: Catalogue,
    /// What this app sent and has not heard of.
    sending: Vec<Sending>,
    /// Messages behind the one on its way. Two calls at once may arrive in
    /// either order, and what a person wrote arrives in theirs.
    behind: VecDeque<Input>,
    reported: bool,
}

struct Sending {
    id: InputId,
    message: bool,
    outcome: Outcome<wire::SendInputResponse>,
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
            fetching: BTreeMap::new(),
            catalogue: Catalogue::default(),
            sending: Vec::new(),
            behind: VecDeque::new(),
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
        self.blobs.get(hash)
    }

    /// Each attachment whose bytes were asked for, and how they stand.
    pub fn blobs(&self) -> impl Iterator<Item = (&[u8], BlobStatus)> {
        let blobs = self.blobs.iter();
        blobs.map(|(hash, blob)| (hash.as_slice(), blob.status()))
    }

    /// Why the daemon will not serve it any more: the agent is gone.
    pub fn refused(&self) -> Option<&Failure> {
        self.line.refused()
    }

    /// Something sent has not been answered, so this must not be let go.
    pub(super) fn busy(&self) -> bool {
        !self.sending.is_empty() || !self.behind.is_empty()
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
            // Where the reader was and which turns were open go with what
            // they were reading.
            self.reading.clear();
            self.page = None;
            self.older = Older::Idle;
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
        let message = matches!(InputWhat::of(&input), InputWhat::Prompt { .. });
        if message && self.sending.iter().any(|sent| sent.message) {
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
            message,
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
            landed.push((sent.id.clone(), outcome_of(result)));
            false
        });
        for (id, outcome) in landed {
            self.apply(now, flight, Msg::Sent(id, outcome));
        }
        if !self.sending.iter().any(|sent| sent.message)
            && let Some(next) = self.behind.pop_front()
        {
            self.carry(flight, next);
        }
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
        if matches!(self.blobs.get(hash), Some(Blob::Fetching | Blob::Ready(_))) {
            return;
        }
        let request = wire::GetBlobRequest {
            hash: hash.to_vec(),
            ..Default::default()
        };
        let asked = self.ask(flight, request);
        self.fetching.insert(hash.to_vec(), asked);
        self.set_blob(now, flight, hash.to_vec(), Blob::Fetching);
    }

    /// Holds bytes this app already has: a picture just attached is drawn
    /// from here rather than read back from the host it went to.
    pub(super) fn keep(&mut self, now: Ms, flight: &mut Flight, hash: Vec<u8>, bytes: Arc<[u8]>) {
        self.fetching.remove(&hash);
        self.set_blob(now, flight, hash, Blob::Ready(bytes));
    }

    fn set_blob(&mut self, now: Ms, flight: &mut Flight, hash: Vec<u8>, blob: Blob) {
        let status = blob.status();
        self.blobs.insert(hash.clone(), blob);
        self.apply(now, flight, Msg::Blob { hash, status });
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
            self.set_blob(now, flight, hash, blob);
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
