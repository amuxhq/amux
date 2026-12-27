//! The feed: a chat as every client draws it, the rows that draw and
//! nothing else, in order, each placed. A client draws what it is given;
//! which rows draw, where a run's line goes and how a turn folds are
//! decided here once.
//!
//! The feed walks the transcript's outline. A finished turn folds, as
//! Codex's desktop app folds one, to what opened it, what a person sent
//! into it as it ran (as plain bubbles), its line ("Worked for 1m 31s ›")
//! and its final message, with what it presented to the person and none of
//! those shows (a generated picture, an attached file) under the line;
//! nothing else of it draws, however the turn went,
//! and what other agents sent into it is part of its work. Its line says how it
//! ended, and the row of its final message carries the words it closed
//! with, a failure's, a provider's exit or that it was stopped, to draw under it (the line
//! carries them when the turn left no message). The reader
//! opens a turn by its id, and then its work draws between the line and the
//! answer, each run folded to its line as a live turn's are, steers at
//! their place with their mark. The running turn's items draw as they
//! arrive, under the live run fold. A chat that opened on a turn already
//! running holds what opened and steered it and its newest items: between
//! them its earlier work, other agents' messages among it, draws as one row
//! ("Earlier work ›"), which the
//! reader opens as a turn's line, its rows arriving under it. A loose item
//! draws as itself.
//!
//! Opening or closing a turn, the running turn ending and a page landing
//! change the middle of the sequence, so a client follows the feed by the
//! splices [`feed_changes`] finds between two of them, keyed by row id.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};
use std::ops::RangeInclusive;
use std::sync::Arc;

use serde::Serialize;
use ui_format::{AttachmentView, ProsePart};
use ui_state::{Entry, Held, HeldTurn, Key, SessionState, Transcript, Unread, Work};
use wire::TurnOutcome;

use crate::feed::rows::{
    KeyAnswered, Placement, Row, RowKind, TurnClosing, TurnEnding, TurnLine, file_of, row,
};
use crate::feed::subagents::Groups;

/// What the reader opened, one value every client holds for a chat: the
/// turns opened by id, the runs and groups of subagent calls by any of
/// their members (see [`crate::feed::run::toggle_run`], [`crate::feed::subagents::toggle_group`]), and
/// the rows opened to their detail by key. [`settle_fold`] keeps it current
/// with the session before each read of the feed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FoldState {
    /// Kept while a turn is out of the window, so one paged back in reads
    /// open again.
    pub turns: BTreeSet<u64>,
    pub runs: HashSet<Key>,
    pub groups: HashSet<Key>,
    pub expanded: HashSet<Key>,
    /// The turn running when [`settle_fold`] last read the session, so the
    /// next read sees it end.
    pub running: Option<u64>,
}

/// What toggling a turn did, for whoever holds the chat's session to act on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TurnToggle {
    /// It reads open from now: its work is read when not held.
    Opened,
    /// It was open with its read failed, so its line drew folded and said
    /// so: it stays open and is read again. The session forgets the
    /// failure when it is told the turn closed, so the holder closes it
    /// there first and then reads it.
    Retried,
    /// It reads folded from now, and any read of it stops.
    Closed,
}

/// Opens or folds a finished turn, or the running turn's earlier work, as
/// the reader asked by its line: the line folds what draws open and opens
/// what draws folded, a turn whose read failed among the last.
pub fn toggle_turn(state: &SessionState, turn: u64, open: &mut BTreeSet<u64>) -> TurnToggle {
    if open.insert(turn) {
        return TurnToggle::Opened;
    }
    let unread = state
        .transcript()
        .turn(turn)
        .is_some_and(|held| held.unread.is_some());
    if unread {
        return TurnToggle::Retried;
    }
    open.remove(&turn);
    TurnToggle::Closed
}

/// Brings the reader's fold up to the session for the feed to be read
/// with it. Every client calls it before reading the feed whenever the
/// session or the fold moved, and starts a read (`open_turn`) of each turn
/// it answers.
///
/// - Open runs and groups are held again by their newest member, so a
///   window trimming their oldest steps never folds them.
/// - The running turn ending while the reader is in history stays open:
///   they may be reading it, and what they read does not fold away under
///   them. Following the newest row, they see it fold to its line.
/// - A turn the reader opened stays open when it leaves the window, and
///   reads open again when a page brings it back.
///
/// It answers every opened turn the window holds without all its work and
/// whose read has not failed: one just opened, one paged back in, one that
/// ended in history after the chat opened on it mid-way, and one whose
/// work a Reset or a reconnect let go. The session reads a turn once
/// however often it is asked, so a client asks for each without keeping
/// track of what it asked; a failed read waits for the reader to open the
/// turn again ([`toggle_turn`]).
pub fn settle_fold(state: &SessionState, fold: &mut FoldState) -> Vec<u64> {
    crate::feed::run::keep_open_runs(state, &mut fold.runs);
    crate::feed::run::keep_open_runs(state, &mut fold.groups);
    let transcript = state.transcript();
    let running = transcript.running_turn().map(HeldTurn::id);
    if let Some(ended) = fold.running.filter(|turn| Some(*turn) != running)
        && !state.following()
        && transcript.turn(ended).is_some_and(HeldTurn::finished)
    {
        fold.turns.insert(ended);
    }
    fold.running = running;
    fold.turns
        .iter()
        .copied()
        .filter(|&turn| {
            matches!(transcript.work(turn), Some(Work::Folded { .. }))
                && transcript
                    .turn(turn)
                    .is_some_and(|held| held.unread.is_none())
        })
        .collect()
}

/// The rows a chat draws, in order: only rows that draw.
#[derive(Clone, Debug, Default, PartialEq, Serialize, uniffi::Record)]
pub struct Feed {
    pub rows: Vec<Row>,
}

/// The id of a finished turn's line.
pub fn turn_line_id(turn: u64) -> Key {
    format!("turn-line:{turn}")
}

/// The id of the row that keeps in view what the item `key` presented.
pub fn presented_id(key: &str) -> Key {
    format!("presented:{key}")
}

/// The id of the row that says a turn's keys are locked again.
pub fn key_locked_id(turn: u64) -> Key {
    format!("key-locked:{turn}")
}

/// The id of the running turn's earlier-work row.
pub fn earlier_work_id(turn: u64) -> Key {
    format!("earlier-work:{turn}")
}

/// The rows of a feed as last built, for the next build of the same chat to
/// reuse: a client builds the feed again on every change to the chat while a
/// turn streams in, and a long chat holds hundreds of rows that did not
/// change. An item's row that reads as it did is the same row (see
/// [`feed_rows`]), so telling it from the last one looks inside neither.
///
/// A finished turn never changes, and folded it draws its opener, its
/// steers, its line and its final message, each built from the turn's record
/// and those few items. Its rows are reused while its record's revision, how
/// its work was read and the revisions of the items it draws are what they
/// were built from. The folded turns a chat starts with are not even gone
/// through while nothing above the running turn moved.
#[derive(Debug, Default)]
pub struct FeedCache {
    /// The provider the rows were built for: a line names it when the
    /// provider exited under the turn.
    provider: String,
    /// The session's epoch the rows were built under. A Reset replaces the
    /// transcript with the origin's rewritten history, which can reuse a
    /// turn's id and its items' revisions for different words, so nothing
    /// built before the swap is reused after it.
    epoch: u64,
    above: Above,
    /// The folded turns after those.
    folded: Folded,
    /// The rows of items outside folded turns, by the item's order, which is
    /// its own for good. One built from its item alone (a prompt or prose
    /// outside runs and groups) says what it was built from, and is reused
    /// while that holds. The rest are built again each time, and only
    /// compared with what they were.
    items: ByOrder<(Option<ItemFrom>, Arc<Row>)>,
}

type Folded = ByOrder<(FoldedFrom, Vec<Arc<Row>>)>;

/// The folded turns a chat starts with, up to the first entry of another
/// kind that draws: in a long chat nearly all of it.
#[derive(Debug, Default)]
struct Above {
    /// What the session's [`SessionState::settled`] was, and the turns that
    /// were open.
    from: Option<(u64, BTreeSet<u64>)>,
    /// The orders of the last of them.
    last: Option<RangeInclusive<u64>>,
    rows: Vec<Arc<Row>>,
    seen: Seen,
    folded: Folded,
}

/// Items drawn, by order.
type Seen = HashSet<u64, BuildHasherDefault<OrderHasher>>;

/// Rows by their item's order. Every build looks up and keeps each row it
/// draws, so the default hasher's cost, there to resist keys chosen to
/// collide, counts; orders are handed out by the transcript, and a multiply
/// spreads them well enough.
type ByOrder<T> = HashMap<u64, T, BuildHasherDefault<OrderHasher>>;

#[derive(Default)]
struct OrderHasher(u64);

impl Hasher for OrderHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        bytes
            .iter()
            .for_each(|byte| self.write_u64(u64::from(*byte)));
    }

    fn write_u64(&mut self, n: u64) {
        self.0 = (self.0.rotate_left(5) ^ n).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
}

/// What a folded turn's rows were built from.
#[derive(Debug, PartialEq)]
struct FoldedFrom {
    revision: u64,
    unread: Option<Unread>,
    /// Each item the record names, by order and revision while it is held:
    /// an order is the item's own for good and a lookup by it costs less
    /// than one by key, which every build makes for every folded turn.
    items: Vec<Option<(u64, u64)>>,
}

impl FoldedFrom {
    /// Zero-allocation check against `turn`'s current record and item revisions.
    fn matches(&self, state: &SessionState, turn: &HeldTurn) -> bool {
        let record = &turn.record;
        if self.revision != record.revision || self.unread != turn.unread {
            return false;
        }
        let transcript = state.transcript();
        let mut keys = (record.opened_by.iter())
            .chain(&record.steers)
            .chain(&record.answer)
            .chain(&record.presented);
        let mut items = self.items.iter();
        let same = keys.all(|key| match items.next() {
            Some(Some((order, revision))) => transcript
                .at(*order)
                .is_some_and(|held| held.item.revision == *revision),
            Some(None) => transcript.get(key).is_none(),
            None => false,
        });
        same && items.next().is_none()
    }
}

/// What a cached standalone item row was built from.
#[derive(Debug, PartialEq, Eq)]
struct ItemFrom {
    revision: u64,
    settled: bool,
    asked: bool,
    steered: Option<bool>,
}

/// The chat as the reader has it folded.
pub fn feed(state: &SessionState, fold: &FoldState) -> Feed {
    feed_with(state, fold, &mut FeedCache::default())
}

/// [`feed`], reusing the rows `cache` holds from an earlier build of the
/// same chat, and keeping this build's for the next.
pub fn feed_with(state: &SessionState, fold: &FoldState, cache: &mut FeedCache) -> Feed {
    let rows = feed_rows(state, fold, cache).into_iter();
    Feed {
        rows: rows.map(Arc::unwrap_or_clone).collect(),
    }
}

/// [`feed_with`], the row of an item that reads as it did in the last build
/// being that same row.
pub fn feed_rows(state: &SessionState, fold: &FoldState, cache: &mut FeedCache) -> Vec<Arc<Row>> {
    let mut open: HashSet<Key> = fold.runs.clone();
    open.extend(fold.groups.iter().cloned());
    let provider = state.provider_name();
    if cache.provider != provider || cache.epoch != state.epoch() {
        cache.above = Above::default();
        cache.folded.clear();
        cache.items.clear();
        cache.provider = provider;
        cache.epoch = state.epoch();
    }
    let above = &mut cache.above;
    let mut kept = std::mem::take(&mut cache.folded);
    let from = (state.settled(), &fold.turns);
    let stands = above
        .from
        .as_ref()
        .map(|(settled, turns)| (*settled, turns))
        == Some(from);
    if !stands {
        let after = std::mem::replace(&mut kept, std::mem::take(&mut above.folded));
        kept.extend(after);
        *above = Above {
            from: Some((state.settled(), fold.turns.clone())),
            ..Above::default()
        };
    }
    // Each build draws about what the last one did: sized for that, the
    // maps are not grown again item by item.
    let mut kept_items = std::mem::take(&mut cache.items);
    cache.items.reserve(kept_items.len());
    let drawn = kept_items.len() + kept.values().map(|(_, rows)| rows.len()).sum::<usize>();
    let mut rows = Vec::with_capacity(above.rows.len() + drawn);
    rows.extend(above.rows.iter().cloned());
    let entries = state.transcript().entries_after(above.last.as_ref());
    let mut out = Out {
        state,
        open: &open,
        groups: Groups::default(),
        seen: Seen::with_capacity_and_hasher(drawn, Default::default()),
        rows,
        above,
        starts: !stands,
        kept: &mut kept,
        built: &mut cache.folded,
        kept_items: &mut kept_items,
        built_items: &mut cache.items,
    };
    for entry in entries {
        match entry {
            Entry::Turn(turn) if !fold.turns.contains(&turn.id()) => out.folded(turn),
            // Every chat starts with one, before its first turn.
            Entry::Item(held) if crate::feed::rows::only_marks(held) => {}
            _ => {
                out.starts_with_no_more();
                match entry {
                    Entry::Item(held) => out.item(held, None),
                    Entry::Turn(turn) => out.opened(turn),
                    Entry::Running { turn, first, head } => {
                        out.running(turn, first..=head, fold.turns.contains(&turn.id()));
                    }
                }
            }
        }
    }
    out.starts_with_no_more();
    out.rows
}

/// The feed being built.
struct Out<'a> {
    state: &'a SessionState,
    /// The runs and groups the reader opened.
    open: &'a HashSet<Key>,
    groups: Groups,
    /// The items drawn, by order: each once, whatever names it twice.
    seen: Seen,
    rows: Vec<Arc<Row>>,
    /// What the chat starts with, and whether this build is still finding
    /// out.
    above: &'a mut Above,
    starts: bool,
    /// Folded turns' rows from the last build, taken as they are reused.
    kept: &'a mut Folded,
    /// Folded turns' rows from this build, for the next.
    built: &'a mut Folded,
    /// Items' rows from the last build, taken as they are reused.
    kept_items: &'a mut ByOrder<(Option<ItemFrom>, Arc<Row>)>,
    /// Items' rows from this build, for the next.
    built_items: &'a mut ByOrder<(Option<ItemFrom>, Arc<Row>)>,
}

/// The steers a folded turn draws above its work: the ones a person sent.
/// The record names every input that joined the turn, and an agent working
/// with others takes dozens of messages in one: those are its work, and
/// draw at their place when the reader opens it.
fn persons_steers<'a>(
    transcript: &'a Transcript,
    turn: &'a HeldTurn,
) -> impl Iterator<Item = &'a Held> {
    let steers = turn.record.steers.iter();
    steers
        .filter_map(|key| transcript.get(key))
        .filter(|held| held.item.from_person)
}

/// Whether a finished turn has items other than the ones it draws folded,
/// counted from its record, so a reader who holds only those says the same
/// as one who watched it. One of the few items no client draws counts too:
/// its line then offers to open nothing, which is rare and harmless.
fn has_work(transcript: &Transcript, turn: &HeldTurn) -> bool {
    let drawn = turn.record.opened_by.len()
        + persons_steers(transcript, turn).count()
        + turn.record.answer.len();
    turn.span().is_some_and(|span| span.count() > drawn)
}

/// The orders of the items `rows` draw: a turn's line draws none.
fn items_of(rows: &[Arc<Row>]) -> impl Iterator<Item = u64> {
    let items = rows
        .iter()
        .filter(|row| !matches!(row.kind, RowKind::TurnLine(_)));
    items.map(|row| row.order)
}

impl Out<'_> {
    /// The item's row, when it draws. `steered` overrides a steer's mark:
    /// a folded turn draws its steers as plain bubbles.
    fn item(&mut self, held: &Held, steered: Option<bool>) {
        let order = held.item.order;
        if self.has_drawn(order) || crate::feed::run::folded_unbuilt(self.state, held, self.open) {
            return;
        }
        let transcript = self.state.transcript();
        let settled = matches!(self.state.phase(), ui_state::PhaseView::Exited { .. })
            || transcript.turn_ended(order);
        let asked = self
            .state
            .open_asks()
            .iter()
            .any(|ask| ask.item_key() == held.item.key);
        let from = ItemFrom {
            revision: held.item.revision,
            settled,
            asked,
            steered,
        };
        let was = self.kept_items.remove(&order);
        if let Some((Some(built_from), row)) = &was
            && *built_from == from
            && transcript.run_span(order).is_none()
        {
            self.draw(order, Some(from), row.clone());
            return;
        }
        let Some(mut row) = row(self.state, held, self.open, &mut self.groups) else {
            return;
        };
        if let (Some(mark), RowKind::Prompt { steered, .. }) = (steered, &mut row.kind) {
            *steered = mark;
        }
        let alone = row.run.is_none()
            && row.group.is_none()
            && matches!(row.kind, RowKind::Prompt { .. } | RowKind::Prose { .. });
        let row = match was {
            Some((_, was)) if *was == row => was,
            _ => Arc::new(row),
        };
        self.draw(order, alone.then_some(from), row);
    }

    fn has_drawn(&self, order: u64) -> bool {
        self.seen.contains(&order) || self.above.seen.contains(&order)
    }

    fn draw(&mut self, order: u64, from: Option<ItemFrom>, row: Arc<Row>) {
        self.seen.insert(order);
        self.built_items.insert(order, (from, row.clone()));
        self.rows.push(row);
    }

    fn key(&mut self, key: &Key) {
        if let Some(held) = self.state.transcript().get(key) {
            self.item(held, None);
        }
    }

    /// A finished turn the reader opened. One whose work could not be read
    /// stays folded, its line saying why.
    fn opened(&mut self, turn: &HeldTurn) {
        match turn.unread {
            None => self.finished_rows(turn, true),
            Some(_) => self.folded(turn),
        }
    }

    fn folded(&mut self, turn: &HeldTurn) {
        let was = self.kept.remove(&turn.id());
        let first = self.rows.len();
        let kept = match was {
            Some((was, rows))
                if was.matches(self.state, turn)
                    && items_of(&rows).all(|order| !self.has_drawn(order)) =>
            {
                self.seen.extend(items_of(&rows));
                self.rows.extend(rows.iter().cloned());
                Some((was, rows))
            }
            _ => {
                let from = self.folded_from(turn);
                self.finished_rows(turn, false);
                let rows = &self.rows[first..];
                // Only rows built from the turn alone are kept: a row in a
                // run reads the reader's fold, and the rest may read the
                // agent's state.
                let alone = rows.iter().all(|row| {
                    row.run.is_none()
                        && matches!(
                            row.kind,
                            RowKind::Prompt { .. } | RowKind::Prose { .. } | RowKind::TurnLine(_)
                        )
                });
                alone.then(|| (from, rows.to_vec()))
            }
        };
        match (kept, turn.span()) {
            (Some(kept), Some(span)) if self.starts => {
                self.above.last = Some(span);
                self.above.rows.extend(kept.1.iter().cloned());
                self.above.folded.insert(turn.id(), kept);
            }
            (kept, _) => {
                self.starts_with_no_more();
                self.built.extend(kept.map(|kept| (turn.id(), kept)));
            }
        }
    }

    /// The folded turns the chat starts with end here.
    fn starts_with_no_more(&mut self) {
        if std::mem::take(&mut self.starts) {
            self.above.seen = items_of(&self.above.rows).collect();
        }
    }

    /// What a folded turn's rows are built from: its record, how its work
    /// was read, and the items it draws.
    fn folded_from(&self, turn: &HeldTurn) -> FoldedFrom {
        let transcript = self.state.transcript();
        let record = &turn.record;
        FoldedFrom {
            revision: record.revision,
            unread: turn.unread,
            items: record
                .opened_by
                .iter()
                .chain(&record.steers)
                .chain(&record.answer)
                .chain(&record.presented)
                .map(|key| {
                    transcript
                        .get(key)
                        .map(|held| (held.item.order, held.item.revision))
                })
                .collect(),
        }
    }

    fn finished_rows(&mut self, turn: &HeldTurn, open: bool) {
        let transcript = self.state.transcript();
        let record = &turn.record;
        let whole = transcript.work(turn.id()) == Some(Work::Whole);
        let work = has_work(transcript, turn);
        let open = open && work;
        let first = self.rows.len();
        for key in &record.opened_by {
            self.key(key);
        }
        if !open {
            for held in persons_steers(transcript, turn) {
                self.item(held, Some(false));
            }
        }
        let line = self.rows.len();
        self.line(turn, work, open, open && !whole);
        if open {
            let shown: HashSet<&Key> = record.opened_by.iter().chain(&record.answer).collect();
            if let Some(span) = turn.span() {
                for held in transcript.range(span) {
                    if !shown.contains(&held.item.key) {
                        self.item(held, None);
                    }
                }
            }
        }
        let answered = self.rows.len();
        for key in &record.answer {
            self.key(key);
        }
        // The turn's closing words go under its final message, or under
        // its line when it left none: never under whatever else follows
        // the line, which for an opened turn that left no message is its
        // last step.
        let answers = self.rows.len() > answered;
        if let Some(closing) = closing(self.state, turn, answers) {
            let under = if answers { self.rows.len() - 1 } else { line };
            Arc::make_mut(&mut self.rows[under]).closing = Some(closing);
        }
        self.presented(turn, first, line + 1);
        self.locked_again(turn, first);
    }

    /// What the agent could read with a person's key until it was done is
    /// locked again: said last, where a row from `first` on says that it was
    /// allowed.
    fn locked_again(&mut self, turn: &HeldTurn, first: usize) {
        let mut opened: Vec<String> = Vec::new();
        for row in &self.rows[first..] {
            if let RowKind::KeyAnswer {
                answered: KeyAnswered::WasOpen,
                names,
                ..
            } = &row.kind
            {
                let new = names.iter().filter(|name| !opened.contains(name));
                let new: Vec<String> = new.cloned().collect();
                opened.extend(new);
            }
        }
        let Some(last) = self.rows.last().filter(|_| !opened.is_empty()) else {
            return;
        };
        let row = Row {
            id: key_locked_id(turn.id()),
            order: last.order,
            at_ms: turn.record.ended_at_ms.unwrap_or(last.at_ms),
            kind: RowKind::KeyLocked {
                said: crate::approvals::words::locked_again(&opened),
            },
            run: None,
            placement: Placement::Own,
            decision: None,
            attention: false,
            opens: None,
            reads: None,
            group: None,
            closing: None,
        };
        self.rows.push(Arc::new(row));
    }

    /// What the turn presented outside its reply stays in view: at `at`,
    /// under its line and above the answer, whatever of it no row from
    /// `first` on draws. So a file the answer names, or a picture an opened
    /// turn's step shows, draws there alone.
    fn presented(&mut self, turn: &HeldTurn, first: usize, at: usize) {
        if turn.record.presented.is_empty() {
            return;
        }
        let transcript = self.state.transcript();
        let drawn = self.rows[first..].iter().flat_map(|row| row.files());
        let mut drawn: HashSet<Vec<u8>> = drawn.map(|file| file.hash.clone()).collect();
        let mut rows = Vec::new();
        for held in (turn.record.presented.iter()).filter_map(|key| transcript.get(key)) {
            let text: Vec<ProsePart> = (held.item.attachments.iter())
                .map(|attachment| AttachmentView::of(attachment, &held.item.input_id))
                .filter(|view| file_of(view).is_some_and(|file| drawn.insert(file.hash.clone())))
                .map(ProsePart::Attachment)
                .collect();
            if text.is_empty() {
                continue;
            }
            rows.push(Arc::new(Row {
                id: presented_id(&held.item.key),
                order: held.item.order,
                at_ms: held.item.at_ms,
                kind: RowKind::Prose {
                    text,
                    streaming: false,
                    working_note: false,
                },
                run: None,
                placement: Placement::Own,
                decision: None,
                attention: false,
                opens: None,
                reads: None,
                group: None,
                closing: None,
            }));
        }
        self.rows.splice(at..at, rows);
    }

    /// The running turn: as its items arrived when the window holds all of
    /// it; otherwise what opened it, a person's steers from before its newest
    /// items (as plain bubbles), the earlier-work row and its newest items, or opened
    /// by the reader, everything held in place under the row.
    fn running(&mut self, turn: &HeldTurn, span: RangeInclusive<u64>, opened: bool) {
        let transcript = self.state.transcript();
        let gap = transcript.running_gap();
        if gap.is_none() && !opened {
            self.running_items(turn, span, &[]);
            return;
        }
        let record = &turn.record;
        let open = opened && turn.unread.is_none();
        for key in &record.opened_by {
            self.key(key);
        }
        let newest = gap.as_ref().map_or(*span.start(), |gap| gap.end() + 1);
        if !open {
            for held in persons_steers(transcript, turn) {
                if held.item.order < newest {
                    self.item(held, Some(false));
                }
            }
        }
        self.earlier(turn, *span.start(), open, open && gap.is_some());
        let from = if open { *span.start() } else { newest };
        self.running_items(turn, from..=*span.end(), &record.opened_by);
    }

    /// The running turn's items in `range` but those `drawn` already. Most
    /// are steps a run folds away, passed over by what the run says once
    /// rather than each looked up on its own: the turn grows by a step
    /// every moment it streams, and every change builds the feed again.
    fn running_items(&mut self, turn: &HeldTurn, range: RangeInclusive<u64>, drawn: &[Key]) {
        let transcript = self.state.transcript();
        let mut run: Option<crate::feed::run::FoldedRun> = None;
        for held in transcript.range(range) {
            let order = held.item.order;
            if !run.as_ref().is_some_and(|run| run.span.contains(&order)) {
                run = crate::feed::run::FoldedRun::at(self.state, order, self.open);
            }
            // Its own turn is under way, so its run's word is final.
            let ours = held.item.turn == turn.id();
            if ours && run.as_ref().is_some_and(|run| run.hides(held)) {
                continue;
            }
            if !drawn.contains(&held.item.key) {
                self.item(held, None);
            }
        }
    }

    fn earlier(&mut self, turn: &HeldTurn, order: u64, open: bool, loading: bool) {
        self.rows.push(Arc::new(Row {
            id: earlier_work_id(turn.id()),
            order,
            at_ms: turn.record.started_at_ms,
            kind: RowKind::EarlierWork {
                turn: turn.id(),
                open,
                loading,
                unreachable: turn.unread == Some(Unread::Unreachable),
                failed: turn.unread == Some(Unread::Failed),
            },
            run: None,
            placement: Placement::Own,
            decision: None,
            attention: false,
            opens: None,
            reads: None,
            group: None,
            closing: None,
        }));
    }

    fn line(&mut self, turn: &HeldTurn, work: bool, open: bool, loading: bool) {
        let record = &turn.record;
        let outcome = match TurnOutcome::try_from(record.outcome).unwrap_or_default() {
            TurnOutcome::Completed => TurnEnding::Completed,
            TurnOutcome::Interrupted | TurnOutcome::Stopped => TurnEnding::Stopped,
            TurnOutcome::Failed => TurnEnding::Failed,
            TurnOutcome::Exited => TurnEnding::Exited,
            TurnOutcome::Unspecified => TurnEnding::Ended,
        };
        let ended = record.ended_at_ms.unwrap_or(record.started_at_ms);
        self.rows.push(Arc::new(Row {
            id: turn_line_id(turn.id()),
            order: record.first_order,
            at_ms: ended,
            kind: RowKind::TurnLine(TurnLine {
                turn: turn.id(),
                duration_ms: turn.duration_ms(),
                outcome,
                work,
                open,
                loading,
                unreachable: turn.unread == Some(Unread::Unreachable),
                failed: turn.unread == Some(Unread::Failed),
            }),
            run: None,
            placement: Placement::Own,
            decision: None,
            attention: outcome == TurnEnding::Failed,
            opens: None,
            reads: None,
            group: None,
            closing: None,
        }));
    }
}

/// The words a finished turn closes with: a failure's, or for a provider
/// that exited under the turn its name and the exit's own words when it
/// gave any ("Claude exited: exit code 1"). One the person stopped closes its
/// answer with "Stopped", since words cut off mid-thought can read as
/// finished; with no answer its line has said so already. None when it has
/// none to say.
fn closing(state: &SessionState, turn: &HeldTurn, answers: bool) -> Option<TurnClosing> {
    let outcome = TurnOutcome::try_from(turn.record.outcome).unwrap_or_default();
    let words = match outcome {
        TurnOutcome::Exited => exited(state, turn),
        TurnOutcome::Interrupted | TurnOutcome::Stopped if answers => "Stopped".to_owned(),
        _ => turn.detail(),
    };
    (!words.trim().is_empty()).then(|| TurnClosing {
        words,
        failed: outcome == TurnOutcome::Failed,
    })
}

fn exited(state: &SessionState, turn: &HeldTurn) -> String {
    match turn.exit_words() {
        Some(words) => format!("{} exited: {words}", state.provider_name()),
        None => format!("{} exited", state.provider_name()),
    }
}

/// What the chat's last turn closes with, where an exit ended it.
pub fn exit_closing(state: &SessionState) -> Option<String> {
    let turn = state.transcript().turns().next_back()?;
    (turn.record.outcome() == TurnOutcome::Exited).then(|| exited(state, turn))
}

/// One change to a feed's sequence: after the row `after` (None: at the
/// top), the rows `removed` go and the rows `inserted` take their place.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Splice {
    pub after: Option<Key>,
    pub removed: Vec<Key>,
    pub inserted: Vec<Key>,
}

/// How one feed became another: the splices that turn its sequence of ids
/// into the other's, top first, and the rows in both whose content moved.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct FeedChanges {
    pub splices: Vec<Splice>,
    pub changed: Vec<Key>,
}

/// The changes from `before` to `after`. Rows never trade places in a
/// feed, so the rows both hold stand in the same order and the splices
/// fall between them; were that ever not so, the change is one splice of
/// everything.
pub fn feed_changes(before: &Feed, after: &Feed) -> FeedChanges {
    // Fast path for the common streaming case where no rows were inserted,
    // removed, or reordered: avoid allocating index maps/sets or cloning anchors.
    if before.rows.len() == after.rows.len()
        && before
            .rows
            .iter()
            .zip(&after.rows)
            .all(|(was, is)| was.id == is.id)
    {
        let mut changed = Vec::new();
        for (was, is) in before.rows.iter().zip(&after.rows) {
            if was != is {
                changed.push(is.id.clone());
            }
        }
        return FeedChanges {
            splices: Vec::new(),
            changed,
        };
    }
    let in_after: std::collections::HashMap<&Key, usize> = after
        .rows
        .iter()
        .enumerate()
        .map(|(at, row)| (&row.id, at))
        .collect();
    let in_before: HashSet<&Key> = before.rows.iter().map(|row| &row.id).collect();
    let common: Vec<usize> = before
        .rows
        .iter()
        .filter_map(|row| in_after.get(&row.id).copied())
        .collect();
    if common.windows(2).any(|pair| pair[0] > pair[1]) {
        return FeedChanges {
            splices: vec![Splice {
                after: None,
                removed: before.rows.iter().map(|row| row.id.clone()).collect(),
                inserted: after.rows.iter().map(|row| row.id.clone()).collect(),
            }],
            changed: Vec::new(),
        };
    }
    let mut changes = FeedChanges::default();
    let (mut old, mut new) = (before.rows.iter().peekable(), after.rows.iter().peekable());
    let mut anchor: Option<Key> = None;
    loop {
        let mut splice = Splice {
            after: anchor.clone(),
            ..Splice::default()
        };
        while let Some(row) = old.next_if(|row| !in_after.contains_key(&row.id)) {
            splice.removed.push(row.id.clone());
        }
        while let Some(row) = new.next_if(|row| !in_before.contains(&row.id)) {
            splice.inserted.push(row.id.clone());
        }
        if !splice.removed.is_empty() || !splice.inserted.is_empty() {
            changes.splices.push(splice);
        }
        match (old.next(), new.next()) {
            (Some(was), Some(is)) => {
                if was != is {
                    changes.changed.push(is.id.clone());
                }
                anchor = Some(is.id.clone());
            }
            _ => break,
        }
    }
    changes
}
