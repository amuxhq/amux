//! The transcript window and its run index.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;
use std::sync::Arc;

use wire::{Append, Item, Kind, TurnEntry};

use crate::Key;
use crate::body::{Fold, ItemBody, ItemClass, named_kind};

/// The entries below the running turn a following window keeps before it
/// trims the running turn's older work (see `Transcript::trim`): as many as
/// a chat opens with, so the turns above the newest stay on screen.
pub(crate) const KEPT_BELOW_RUNNING: usize = 24;

/// One held item, decoded once per revision.
#[derive(Clone, Debug, PartialEq)]
pub struct Held {
    pub item: Item,
    pub body: ItemBody,
    pub class: ItemClass,
}

impl Held {
    pub(crate) fn new(kind: Kind, item: Item) -> Held {
        let kind = named_kind(item.kind).unwrap_or(kind);
        let body = ItemBody::decode(kind, &item.body);
        let class = if crate::body::background_end(&item, &body) {
            ItemClass::Other
        } else {
            body.class()
        };
        Held { item, body, class }
    }
}

/// A contiguous window of a chat's outline by order: every entry the client
/// holds with order in `[oldest_held, head]`. An entry is an item, a
/// finished turn the window holds the record of, which stands for every
/// order from its first item's to its last's whether or not the window
/// holds those items (a folded turn holds only what it draws: its opener,
/// its steers, its answer; a turn the reader opened or watched happen holds
/// all of them), or the running turn, from its first order to the head.
/// Items file under their turn by `Item.turn`. With no records, as in a
/// chat that has run no turn, the window is the items alone.
///
/// The running turn is held as one unit, as a chat opens on it: what opened
/// and steered it, its earlier work or a gap where that is not held, and
/// its newest items. Between its first order and the head the orders not
/// held form at most one stretch, its gap, and the only items held inside
/// that stretch are its steers; above it every order is held. The gap is
/// read only when the reader asks for the earlier work, from the turn's
/// top (see [`Transcript::work`]), and a window following a long turn
/// trims its oldest work into the gap rather than the turn's prompt.
///
/// A row above the head appends; inside the window it upserts by key if
/// newer, else is ignored, which absorbs the overlap between a store read
/// and the broadcast; below `oldest_held` it is dropped, since a page brings
/// the current version if it is ever scrolled to. Pages only extend the low
/// edge. The session trims the oldest entries while the reader follows the
/// newest, so the window never grows past its cap then; what it trims stays
/// in the store, a page away.
#[derive(Clone, Debug, PartialEq)]
pub struct Transcript {
    kind: Kind,
    items: BTreeMap<u64, Arc<Held>>,
    /// Every turn record held, by id: each finished turn whose place is in
    /// the window, and the running turn.
    turns: BTreeMap<u64, HeldTurn>,
    /// The finished turns by their first item's order.
    placed: BTreeMap<u64, u64>,
    /// Ordered, like every map a session holds, so two equal sessions
    /// print alike: the client model tells states apart by their print.
    by_key: BTreeMap<Key, u64>,
    by_input: BTreeMap<Vec<u8>, Key>,
    /// Revisions of the running turn's earlier work that arrived while the
    /// window lacked that work and a page of it was on its way, by order,
    /// the newest of each: the page may have been answered before one
    /// arrived and carry an older revision, so it merges these when it
    /// lands, whether or not the turn has ended meanwhile. Kept only while
    /// that page is out ([`HeldTurn::asked`]): a page asked for later is
    /// answered with them, and holding them otherwise would grow outside
    /// the window's cap. Never drawn: the gap holds only the turn's steers.
    gap_revisions: BTreeMap<u64, Item>,
    exhausted: bool,
    runs: RunIndex,
    /// Where the person's messages are in the whole chat, ascending, the
    /// window's and those above and below it; None until the stream says.
    /// Here rather than beside the window, so the two are swapped together.
    marks: Option<Vec<u64>>,
}

/// A turn record the window holds.
#[derive(Clone, Debug, PartialEq)]
pub struct HeldTurn {
    /// Its newest revision.
    pub record: wire::Turn,
    /// Reading its work failed, and why; cleared when its work is whole or
    /// the reader closes it.
    pub unread: Option<Unread>,
    /// The running turn's earlier work was read because the reader asked
    /// for it: the window keeps all of the turn, as it keeps an opened
    /// finished turn, until the reader closes it.
    pub kept: bool,
    /// A page of its items is on its way: from when the driver asks for it
    /// until it lands, the read fails or the reader closes the turn.
    pub(crate) asked: bool,
}

/// Why reading a finished turn's work failed. Either way the turn stays
/// folded, its line saying so, until the reader closes it; opened again,
/// it is read again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unread {
    /// The agent's owner was out of reach.
    Unreachable,
    /// Anything else: the owner no longer keeps the turn, say.
    Failed,
}

impl HeldTurn {
    pub fn id(&self) -> u64 {
        self.record.id
    }

    pub fn finished(&self) -> bool {
        self.record.ended_at_ms.is_some()
    }

    /// The orders a finished turn's items take, when it has any. A running
    /// turn's record says only where they begin (see
    /// [`Transcript::running`]).
    pub fn span(&self) -> Option<RangeInclusive<u64>> {
        (self.finished() && self.record.first_order > 0)
            .then_some(self.record.first_order..=self.record.last_order)
    }

    /// The keys of what a folded turn draws: its openers, its steers, its
    /// answer, and what holds the things it presented.
    pub fn shown(&self) -> impl Iterator<Item = &Key> {
        self.record
            .opened_by
            .iter()
            .chain(&self.record.steers)
            .chain(&self.record.answer)
            .chain(&self.record.presented)
    }

    /// The failure's words, from the record's body.
    pub fn detail(&self) -> String {
        self.body().detail
    }

    /// For a turn its provider's exit ended, that exit's own words ("exit
    /// code 1"), when it has any.
    pub fn exit_words(&self) -> Option<String> {
        self.record
            .exit
            .as_ref()
            .and_then(wire::IncarnationEnd::words)
    }

    /// How long a finished turn worked: the provider's own measure where it
    /// gave one, else the interval between the record's times. None where
    /// they say nothing of it: no start, or a turn of an earlier chat whose
    /// provider dates all of it to one moment.
    pub fn duration_ms(&self) -> Option<i64> {
        if let Some(measured) = self.body().duration_ms {
            return Some(i64::try_from(measured).unwrap_or(i64::MAX));
        }
        let record = &self.record;
        let ended = record.ended_at_ms.unwrap_or(record.started_at_ms);
        (record.started_at_ms > 0 && ended > record.started_at_ms)
            .then(|| ended - record.started_at_ms)
    }

    fn body(&self) -> wire::TurnBody {
        use prost::Message as _;
        wire::TurnBody::decode(self.record.body.as_slice()).unwrap_or_default()
    }
}

/// How much of a finished turn's work the window holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Work {
    /// Some of it: its items are held from its top through `through` (zero
    /// when not its first), which is where a read of the rest starts.
    /// Others may be held beyond it: what it draws folded, and what
    /// arrived live after the reader joined it.
    Folded { through: u64 },
    /// Every item of it.
    Whole,
}

/// One entry of the window's outline.
#[derive(Clone, Copy, Debug)]
pub enum Entry<'a> {
    /// A loose item, one of the running turn's, or one whose turn the
    /// window holds no record of.
    Item(&'a Held),
    /// A finished turn, at its first item's order.
    Turn(&'a HeldTurn),
    /// The running turn, from its first order to the head: the newest
    /// entry.
    Running {
        turn: &'a HeldTurn,
        first: u64,
        head: u64,
    },
}

impl Entry<'_> {
    /// The orders it covers.
    pub fn span(&self) -> RangeInclusive<u64> {
        match self {
            Entry::Item(held) => held.item.order..=held.item.order,
            Entry::Turn(turn) => turn.record.first_order..=turn.record.last_order,
            Entry::Running { first, head, .. } => *first..=*head,
        }
    }
}

/// What an append did.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Appended {
    Applied,
    /// Nothing to apply: the held revision already covers it, or nothing is
    /// held for the key. An item not held is below the window or let go of,
    /// and every stream of appends ends with the item whole, so whoever
    /// reads that row later fetches it whole.
    Dropped,
    /// A held item is at another revision than the base; the driver answers
    /// with Get.
    NeedGet,
}

impl Transcript {
    pub fn new(kind: Kind) -> Transcript {
        Transcript {
            kind,
            items: BTreeMap::new(),
            turns: BTreeMap::new(),
            placed: BTreeMap::new(),
            by_key: BTreeMap::new(),
            by_input: BTreeMap::new(),
            gap_revisions: BTreeMap::new(),
            exhausted: false,
            runs: RunIndex::default(),
            marks: None,
        }
    }

    /// A transcript holding `items` as they are, with its indexes rebuilt
    /// from them: how a dump's rows become a window again. Nothing is
    /// checked or repaired, so a window a dump caught broken stays broken.
    pub(crate) fn restore(
        kind: Kind,
        items: Vec<Item>,
        turns: Vec<HeldTurn>,
        gap_revisions: Vec<Item>,
        exhausted: bool,
        marks: Option<Vec<u64>>,
    ) -> Transcript {
        let mut transcript = Transcript::new(kind);
        transcript.marks = marks;
        transcript.exhausted = exhausted;
        transcript.gap_revisions = gap_revisions
            .into_iter()
            .map(|item| (item.order, item))
            .collect();
        for turn in turns {
            if turn.finished()
                && let Some(span) = turn.span()
            {
                transcript.placed.insert(*span.start(), turn.id());
            }
            transcript.turns.insert(turn.id(), turn);
        }
        for item in items {
            let held = Held::new(kind, item);
            transcript
                .by_key
                .insert(held.item.key.clone(), held.item.order);
            if !held.item.input_id.is_empty() {
                transcript
                    .by_input
                    .insert(held.item.input_id.clone(), held.item.key.clone());
            }
            transcript.items.insert(held.item.order, Arc::new(held));
        }
        transcript.runs = RunIndex::rebuild(&transcript);
        transcript
    }

    /// The orders of the person's messages in the whole chat, ascending,
    /// held here or not; None while the stream has not said where they are.
    pub fn marks(&self) -> Option<&[u64]> {
        self.marks.as_deref()
    }

    /// A preview of the person's message at `order`, when the window holds
    /// it, read as the agent's host reads one it is asked for: the message,
    /// and what its turn answered once that is over. Whole: the reader cuts
    /// it to what it draws.
    pub fn message_preview(&self, order: u64) -> Option<wire::MessagePreview> {
        let item = &self
            .items
            .get(&order)
            .filter(|held| held.item.from_person)?
            .item;
        let turn = self.turns.get(&item.turn).filter(|turn| turn.finished());
        let answer = turn
            .iter()
            .flat_map(|turn| &turn.record.answer)
            .filter_map(|key| self.get(key))
            .find(|held| !held.item.text.trim().is_empty());
        Some(wire::MessagePreview {
            order,
            key: item.key.clone(),
            at_ms: item.at_ms,
            text: item.text.clone(),
            turn: item.turn,
            answer: answer.map_or_else(String::new, |held| held.item.text.clone()),
        })
    }

    pub(crate) fn set_marks(&mut self, marks: Option<Vec<u64>>) {
        self.marks = marks;
    }

    /// Adds a message of the person's that arrived. One already known
    /// changes nothing, and while the stream has not said where the others
    /// are there is nothing to add it to.
    pub(crate) fn mark(&mut self, order: u64) {
        if let Some(marks) = &mut self.marks
            && let Err(at) = marks.binary_search(&order)
        {
            marks.insert(at, order);
        }
    }

    /// Whether the oldest row held is known to be the agent's first.
    pub(crate) fn exhausted(&self) -> bool {
        self.exhausted
    }

    /// The revisions of earlier work kept for a read of it to merge, oldest
    /// first.
    pub(crate) fn gap_revisions(&self) -> impl Iterator<Item = &Item> {
        self.gap_revisions.values()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty() && self.placed.is_empty()
    }

    /// How many items it holds, whatever their part in the outline.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// How many entries its outline has: what the window's cap counts. The
    /// running turn counts each item of it held, so a long one following
    /// the newest row is trimmed like any flood, unless the reader asked
    /// for its earlier work.
    pub fn entries_len(&self) -> usize {
        self.entries()
            .map(|entry| match entry {
                Entry::Running { turn, first, head } if !turn.kept => {
                    self.items.range(first..=head).count()
                }
                _ => 1,
            })
            .sum()
    }

    /// How many older outline entries an opening of `tail` entries would
    /// still hold beyond this window: none when nothing older exists. The
    /// running turn counts once here, as an opening counts it, however
    /// many of its items are held.
    pub fn tail_wanted(&self, tail: usize) -> usize {
        if !self.has_older() {
            return 0;
        }
        tail.saturating_sub(self.entries().count())
    }

    /// The oldest order the outline covers: the page-older cursor.
    pub fn oldest_held(&self) -> Option<u64> {
        let item = self.items.keys().next().copied();
        let turn = self.placed.keys().next().copied();
        let running = self.running().map(|(_, span)| *span.start());
        item.into_iter().chain(turn).chain(running).min()
    }

    /// The newest order the outline covers.
    pub fn head(&self) -> Option<u64> {
        let item = self.items.keys().next_back().copied();
        let turn = self
            .placed
            .values()
            .next_back()
            .map(|id| self.turns[id].record.last_order);
        item.into_iter().chain(turn).max()
    }

    /// The outline, oldest first: each finished turn whose record is held
    /// once, at its first order, every other held item below the running
    /// turn as itself, and the running turn last.
    pub fn entries(&self) -> impl Iterator<Item = Entry<'_>> {
        self.entries_after(None)
    }

    /// The outline after the finished turn that has these orders, or all of
    /// it.
    pub fn entries_after(
        &self,
        turn: Option<&RangeInclusive<u64>>,
    ) -> impl Iterator<Item = Entry<'_>> + use<'_> {
        let (item, turn) = turn.map_or((0, 0), |it| (it.end() + 1, it.start() + 1));
        let running = self.running();
        let until = running.as_ref().map_or(u64::MAX, |(_, span)| *span.start());
        let mut running = running.map(|(turn, span)| Entry::Running {
            turn,
            first: *span.start(),
            head: *span.end(),
        });
        let mut items = self
            .items
            .range(item.min(until)..until)
            .map(|(_, held)| &**held)
            .peekable();
        let mut turns = self
            .placed
            .range(turn.min(until)..until)
            .map(|(_, id)| &self.turns[id])
            .peekable();
        std::iter::from_fn(move || match (items.peek(), turns.peek()) {
            (held, Some(turn))
                if held.is_none_or(|held| turn.record.first_order <= held.item.order) =>
            {
                let turn = turns.next()?;
                while items
                    .peek()
                    .is_some_and(|held| held.item.order <= turn.record.last_order)
                {
                    items.next();
                }
                Some(Entry::Turn(turn))
            }
            (Some(_), _) => items.next().map(Entry::Item),
            (None, _) => running.take(),
        })
    }

    /// A turn's record, when the window holds it.
    pub fn turn(&self, id: u64) -> Option<&HeldTurn> {
        self.turns.get(&id)
    }

    /// Every turn record held, oldest first.
    pub fn turns(&self) -> impl DoubleEndedIterator<Item = &HeldTurn> {
        self.turns.values()
    }

    /// The running turn: the newest record held, when it has not ended.
    pub fn running_turn(&self) -> Option<&HeldTurn> {
        self.turns
            .values()
            .next_back()
            .filter(|turn| !turn.finished())
    }

    /// The running turn and the orders it takes in the window, from its
    /// first to the head; None while it has no item at or below the head.
    /// Its first order is its record's, or for a record written before the
    /// turn had items, the first of its items held: the window keeps that
    /// item (see [`Transcript::trim`]).
    pub fn running(&self) -> Option<(&HeldTurn, RangeInclusive<u64>)> {
        let turn = self.running_turn()?;
        let first = match turn.record.first_order {
            0 => {
                self.items
                    .values()
                    .find(|held| held.item.turn == turn.id())?
                    .item
                    .order
            }
            first => first,
        };
        let head = self.items.keys().next_back().copied()?;
        (first <= head).then_some((turn, first..=head))
    }

    /// The running turn's gap: the orders from the first of its earlier
    /// work the window lacks to the last, inside which it holds only its
    /// steers. None when it holds all of the turn.
    pub fn running_gap(&self) -> Option<RangeInclusive<u64>> {
        let (_, span) = self.running()?;
        let mut expected = *span.start();
        let mut gap: Option<RangeInclusive<u64>> = None;
        for &order in self.items.range(span).map(|(order, _)| order) {
            if order > expected {
                let from = gap.as_ref().map_or(expected, |gap| *gap.start());
                gap = Some(from..=order - 1);
            }
            expected = order + 1;
        }
        gap
    }

    /// Whether an item the window does not hold falls in the running
    /// turn's gap and is not what opened or steered it: the only items the
    /// gap holds are its steers.
    fn in_running_gap(&self, item: &Item) -> bool {
        // The gap lies below the head, which is held: an item arriving at
        // the head, as nearly every one does, is decided without walking
        // the turn, which a reader who keeps its earlier work open lets
        // grow past the window's cap.
        if self.head().is_none_or(|head| item.order >= head) {
            return false;
        }
        let Some(gap) = self.running_gap() else {
            return false;
        };
        gap.contains(&item.order)
            && self
                .running_turn()
                .is_some_and(|turn| !Self::inputs(turn).contains(&item.key))
    }

    /// The keys of what draws of a turn above its work: its openers and
    /// steers.
    fn inputs(turn: &HeldTurn) -> BTreeSet<Key> {
        turn.record
            .opened_by
            .iter()
            .chain(&turn.record.steers)
            .cloned()
            .collect()
    }

    /// The finished turn whose orders hold `order`, when its record is held.
    pub fn finished_at(&self, order: u64) -> Option<&HeldTurn> {
        let (_, id) = self.placed.range(..=order).next_back()?;
        let turn = &self.turns[id];
        (turn.record.last_order >= order).then_some(turn)
    }

    /// How much of a finished turn's work is held, or of the running
    /// turn's up to the head; None for a turn the window holds no record
    /// of, or a running one with nothing held yet.
    pub fn work(&self, id: u64) -> Option<Work> {
        let span = self.work_span(id)?;
        let mut through = 0;
        let mut expected = *span.start();
        for &order in self.items.range(span.clone()).map(|(order, _)| order) {
            if order != expected {
                return Some(Work::Folded { through });
            }
            through = order;
            expected = order + 1;
        }
        Some(if expected > *span.end() {
            Work::Whole
        } else {
            Work::Folded { through }
        })
    }

    /// The orders a turn's work takes that the window reads it into: a
    /// finished turn's, or the running turn's up to the head.
    fn work_span(&self, id: u64) -> Option<RangeInclusive<u64>> {
        match self.turns.get(&id)? {
            turn if turn.finished() => turn.span(),
            _ => self
                .running()
                .filter(|(turn, _)| turn.id() == id)
                .map(|(_, span)| span),
        }
    }

    /// Whether the turn the item at `order` belongs to has ended, as its
    /// record says.
    pub fn turn_ended(&self, order: u64) -> bool {
        let Some(held) = self.items.get(&order) else {
            return false;
        };
        self.turns
            .get(&held.item.turn)
            .is_some_and(HeldTurn::finished)
    }

    /// Whether outline entries older than the window's exist: what a reader
    /// pages for below [`Transcript::oldest_held`]. Orders start at one and
    /// are assigned densely, so a window reaching order one has everything;
    /// a page that came back exhausted says the rest is gone.
    pub fn has_older(&self) -> bool {
        !self.exhausted && self.oldest_held().is_some_and(|oldest| oldest > 1)
    }

    pub fn get(&self, key: &str) -> Option<&Held> {
        self.by_key
            .get(key)
            .and_then(|order| self.items.get(order).map(|held| &**held))
    }

    pub fn at(&self, order: u64) -> Option<&Held> {
        self.items.get(&order).map(|held| &**held)
    }

    /// The key of the item carrying this input id, a prompt's reflection.
    pub fn key_for_input(&self, input_id: &[u8]) -> Option<&Key> {
        self.by_input.get(input_id)
    }

    /// Held items, oldest first.
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &Held> {
        self.items.values().map(|held| &**held)
    }

    pub fn range(&self, range: RangeInclusive<u64>) -> impl DoubleEndedIterator<Item = &Held> {
        self.items.range(range).map(|(_, held)| &**held)
    }

    pub fn keys(&self) -> impl Iterator<Item = &Key> {
        self.items.values().map(|held| &held.item.key)
    }

    pub fn runs(&self) -> &RunIndex {
        &self.runs
    }

    /// The run an order belongs to, if it is in one.
    pub fn run_at(&self, order: u64) -> Option<Run> {
        self.runs.run_at(order, self)
    }

    /// The held orders of the run the item at `order` sits in, from its
    /// oldest step to its newest, without reading the rows.
    pub fn run_span(&self, order: u64) -> Option<RangeInclusive<u64>> {
        self.runs
            .containing(order)
            .map(|(&start, segment)| start..=segment.end)
    }

    /// Whether something that ends a run follows the one the item at `order`
    /// sits in.
    pub fn run_closed(&self, order: u64) -> bool {
        let run = self.runs.containing(order);
        run.is_some_and(|(_, segment)| segment.closed)
    }

    /// Applies one full item under the window rules and returns the keys whose
    /// rows may differ.
    pub(crate) fn upsert(&mut self, item: Item, changed: &mut Changed) {
        let order = item.order;
        match self.by_key.get(&item.key) {
            Some(&held_order) => {
                let held = &self.items[&held_order];
                if held.item.revision >= item.revision {
                    return;
                }
                // Order is assigned once per key; trust the held position.
                let mut item = item;
                item.order = held_order;
                self.replace(held_order, item, changed);
            }
            None => {
                let below = self.oldest_held().is_some_and(|oldest| order < oldest);
                if below {
                    return;
                }
                if self.items.contains_key(&order) {
                    // One key per order; a second key at a held order is not
                    // this agent's history.
                    return;
                }
                if self.in_running_gap(&item) {
                    // A revision of earlier work the window lacks (a step
                    // that began before the tail and ends now): it comes
                    // with the rest when the reader asks for that work,
                    // and is kept for a page of it already on its way to
                    // merge, which may have been answered before it.
                    let newer = self
                        .gap_revisions
                        .get(&order)
                        .is_none_or(|kept| kept.key != item.key || kept.revision < item.revision);
                    if newer && self.running_turn().is_some_and(|turn| turn.asked) {
                        self.gap_revisions.insert(order, item);
                    }
                    return;
                }
                self.insert(item, changed);
            }
        }
    }

    /// Extends the low edge with an older page. Rows inside the window upsert
    /// by key if newer; rows below it insert; nothing lands above the head.
    fn merge_older(&mut self, items: Vec<Item>, exhausted: bool, changed: &mut Changed) {
        let head = self.head();
        let mut items = items;
        // Newest first from the store; merge downward so each row lands below
        // the one merged before it.
        items.sort_by_key(|item| std::cmp::Reverse(item.order));
        for item in items {
            if head.is_some_and(|head| item.order > head) {
                continue;
            }
            match self.by_key.get(&item.key) {
                Some(&held_order) => {
                    if self.items[&held_order].item.revision < item.revision {
                        let mut item = item;
                        item.order = held_order;
                        self.replace(held_order, item, changed);
                    }
                }
                None if !self.items.contains_key(&item.order) => self.insert(item, changed),
                None => {}
            }
        }
        if exhausted && !self.exhausted {
            // Ruling out older history clears the open-below mark of the run
            // at the low edge.
            let before = self.runs.first(self);
            self.exhausted = true;
            let after = self.runs.first(self);
            if before != after
                && let Some(run) = after
            {
                self.runs.members(&run, self, changed);
            }
        }
    }

    pub(crate) fn append(&mut self, append: &Append, changed: &mut Changed) -> Appended {
        let Some(&order) = self.by_key.get(&append.key) else {
            return Appended::Dropped;
        };
        let held = &self.items[&order];
        if held.item.revision >= append.revision {
            return Appended::Dropped;
        }
        if held.item.revision != append.base_revision {
            return Appended::NeedGet;
        }
        let mut item = held.item.clone();
        item.text.push_str(&append.text);
        item.revision = append.revision;
        self.replace(order, item, changed);
        Appended::Applied
    }

    /// Applies a turn record and the items it carries in full under the
    /// window rules: a record newer than the one held replaces it, and a
    /// finished one takes its place in the outline, covering every order of
    /// its items, which may reach below the window's low edge (a turn whose
    /// first items the window trimmed while it ran). Every held item of the
    /// turn may read differently once its record arrives or ends.
    pub(crate) fn apply_turn(&mut self, entry: TurnEntry, changed: &mut Changed) {
        let Some(record) = entry.turn else { return };
        let id = record.id;
        if id == 0
            || self
                .turns
                .get(&id)
                .is_some_and(|held| held.record.revision >= record.revision)
        {
            return;
        }
        let before = self.turns.get(&id).map(HeldTurn::finished);
        if let Some(held) = self.turns.get(&id)
            && held.finished()
            && let Some(span) = held.span()
        {
            self.placed.remove(span.start());
        }
        let kept =
            record.ended_at_ms.is_none() && self.turns.get(&id).is_some_and(|held| held.kept);
        // A page asked for while the turn ran still lands once it has
        // ended, merging what it may have been answered without.
        let asked = self.turns.get(&id).is_some_and(|held| held.asked);
        let turn = HeldTurn {
            record,
            unread: None,
            kept,
            asked,
        };
        let finished = turn.finished();
        match turn.span() {
            // A finished turn with no items has no place in the outline.
            None if finished => {
                self.turns.remove(&id);
                self.answered(id);
            }
            Some(span) if finished => {
                self.placed.insert(*span.start(), id);
                self.turns.insert(id, turn);
            }
            _ => {
                self.turns.insert(id, turn);
            }
        }
        changed.turn(id);
        if before != self.turns.get(&id).map(HeldTurn::finished) {
            for held in self.items.values().filter(|held| held.item.turn == id) {
                changed.key(&held.item.key);
            }
        }
        for item in entry.shown {
            self.upsert(item, changed);
        }
        if self.work(id) == Some(Work::Whole)
            && let Some(turn) = self.turns.get_mut(&id)
        {
            turn.unread = None;
        }
    }

    /// Lets go of what the window holds of a turn's work, keeping what it
    /// draws folded (`shown`) and, of the running turn, its first item:
    /// items held of it that may no longer be what its owner holds, so a
    /// read of it starts after its opener again.
    pub(crate) fn forget_work(&mut self, id: u64, shown: &[&Key], changed: &mut Changed) {
        self.forget_work_below(id, u64::MAX, shown, changed);
    }

    /// Whether the window holds work of a turn below `order` that
    /// [`Self::forget_work_below`] would let go of.
    pub(crate) fn holds_work_below(&self, id: u64, order: u64, shown: &[&Key]) -> bool {
        !self.work_below(id, order, shown).is_empty()
    }

    /// [`Self::forget_work`] for the work below `order` only: what a fresh
    /// tail of the running turn, whose oldest item is at `order`, does not
    /// bring again.
    pub(crate) fn forget_work_below(
        &mut self,
        id: u64,
        order: u64,
        shown: &[&Key],
        changed: &mut Changed,
    ) {
        let work = self.work_below(id, order, shown);
        if let Some(turn) = self.turns.get_mut(&id) {
            turn.kept = false;
        }
        self.gap_revisions.retain(|_, item| item.turn != id);
        self.let_go(work, changed);
        changed.turn(id);
    }

    /// The orders of a turn's held work below `order`: not what it draws
    /// folded (`shown`), nor the running turn's first item.
    fn work_below(&self, id: u64, order: u64, shown: &[&Key]) -> Vec<u64> {
        let first = self
            .running()
            .filter(|(turn, _)| turn.id() == id)
            .map(|(_, span)| *span.start());
        self.items
            .range(..order)
            .map(|(_, held)| held)
            .filter(|held| held.item.turn == id && !shown.contains(&&held.item.key))
            .map(|held| held.item.order)
            .filter(|order| Some(*order) != first)
            .collect()
    }

    /// Lets go of the held items at `orders`, keeping the indexes and the
    /// runs around them current.
    fn let_go(&mut self, orders: Vec<u64>, changed: &mut Changed) {
        if orders.is_empty() {
            return;
        }
        let first_before = self.runs.first(self);
        for order in orders {
            self.remove(order, changed);
        }
        // The window's oldest run may read open below now, or no longer.
        // The same run is the one ending at the same step; any other was
        // not the oldest before, and only the oldest reads open below.
        if let Some(run) = self.runs.first(self) {
            let was_open = first_before
                .filter(|before| before.newest == run.newest)
                .is_some_and(|before| before.open_below);
            if run.open_below != was_open {
                self.runs.members(&run, self, changed);
            }
        }
    }

    /// The driver asked for a page of the turn's items: until it lands, the
    /// read fails or the reader closes the turn, revisions of its earlier
    /// work the window lacks are kept for the page to merge.
    pub(crate) fn asked(&mut self, id: u64) {
        if let Some(turn) = self.turns.get_mut(&id) {
            turn.asked = true;
        }
    }

    /// No page of the turn's items is on its way any more: what was kept
    /// for one goes.
    fn answered(&mut self, id: u64) {
        if let Some(turn) = self.turns.get_mut(&id) {
            turn.asked = false;
        }
        self.gap_revisions.retain(|_, item| item.turn != id);
    }

    /// A page of one turn's items, read from its top because the reader
    /// opened it, or asked for the running turn's earlier work: each lands
    /// inside the turn's orders (the running turn's up to the head), where
    /// it upserts by key if newer. The running turn is kept whole from now
    /// until the reader closes it.
    pub(crate) fn turn_items(&mut self, id: u64, items: Vec<Item>, changed: &mut Changed) {
        let Some(span) = self.work_span(id) else {
            self.answered(id);
            return;
        };
        if let Some(turn) = self.turns.get_mut(&id)
            && !turn.finished()
            && !turn.kept
        {
            turn.kept = true;
        }
        for mut item in items {
            if !span.contains(&item.order) {
                continue;
            }
            // What arrived live for this work while the read was on its
            // way, when it is newer than what the read brought.
            if let Some(kept) = self.gap_revisions.remove(&item.order)
                && kept.key == item.key
                && kept.revision > item.revision
            {
                item = kept;
            }
            match self.by_key.get(&item.key) {
                Some(&held_order) => {
                    if self.items[&held_order].item.revision < item.revision {
                        let mut item = item;
                        item.order = held_order;
                        self.replace(held_order, item, changed);
                    }
                }
                None if !self.items.contains_key(&item.order) => self.insert(item, changed),
                None => {}
            }
        }
        self.answered(id);
        changed.turn(id);
        if self.work(id) == Some(Work::Whole)
            && let Some(turn) = self.turns.get_mut(&id)
        {
            turn.unread = None;
        }
    }

    /// The reader closed a turn: one whose read failed is read again when
    /// it opens next, and the running turn's earlier work goes back into
    /// its gap, the window keeping what opened and steered it and its
    /// newest [`wire::RUNNING_TURN_TAIL`] items, as a chat opens on it.
    pub(crate) fn close(&mut self, id: u64, changed: &mut Changed) {
        self.unread(id, None, changed);
        if self.running().is_none_or(|(turn, _)| turn.id() != id) {
            return;
        }
        if let Some(turn) = self.turns.get_mut(&id) {
            turn.kept = false;
        }
        // Holding no more than a tail past the first item (the window's cap
        // or a page's byte budget kept fewer), there is nothing to let go.
        self.let_go_running_work(usize::MAX, wire::RUNNING_TURN_TAIL as usize, changed);
        changed.turn(id);
    }

    /// Nobody reads the chat any more: every turn is closed, and a
    /// finished turn's work goes too, back to what it draws folded. While a
    /// reader is there a closed finished turn keeps its work, so opening it
    /// again is instant; with nobody there it is held for no one.
    pub(crate) fn close_all(&mut self, changed: &mut Changed) {
        let ids: Vec<u64> = self.turns.keys().copied().collect();
        for id in ids {
            self.close(id, changed);
            let turn = &self.turns[&id];
            if !turn.finished() {
                continue;
            }
            let shown: Vec<Key> = turn.shown().cloned().collect();
            let shown: Vec<&Key> = shown.iter().collect();
            if self.holds_work_below(id, u64::MAX, &shown) {
                self.forget_work(id, &shown, changed);
            }
        }
    }

    /// Why the turn's work could not be read, or None: the reader closed
    /// it, so opening it later tries again. A turn held whole reads.
    pub(crate) fn unread(&mut self, id: u64, why: Option<Unread>, changed: &mut Changed) {
        // Either way no page of it is coming: the read failed, or the
        // reader closed the turn and the page in flight lands nowhere.
        self.answered(id);
        let why = why.filter(|_| self.work(id) != Some(Work::Whole));
        if let Some(turn) = self.turns.get_mut(&id)
            && turn.unread != why
        {
            turn.unread = why;
            changed.turn(id);
        }
    }

    /// Extends the low edge with an older page of the outline, newest
    /// first: an item lands as a page's item does, and a turn as its record
    /// does, both only below the head.
    pub(crate) fn entries_page(
        &mut self,
        entries: Vec<wire::Entry>,
        exhausted: bool,
        changed: &mut Changed,
    ) {
        let head = self.head();
        let mut items = Vec::new();
        for entry in entries {
            match entry.of {
                Some(wire::entry::Of::Item(item)) => items.push(item),
                Some(wire::entry::Of::Turn(turn)) => {
                    let first = turn.turn.as_ref().map_or(0, |turn| turn.first_order);
                    if head.is_none_or(|head| first <= head) {
                        self.apply_turn(turn, changed);
                    }
                }
                None => {}
            }
        }
        self.merge_older(items, exhausted, changed);
        // The owner may have trimmed its oldest rows since it said where
        // the messages are: below the chat's first row there are none.
        if exhausted && let (Some(oldest), Some(marks)) = (self.oldest_held(), &mut self.marks) {
            marks.retain(|order| *order >= oldest);
        }
    }

    /// Drops the oldest entries until at most `cap` remain: an item, or a
    /// finished turn with its record and every item of it held. Older
    /// history then exists again, and the run at the new low edge reads
    /// open below; its indexes forget the dropped rows, so a later revision
    /// of one is ignored like any row below the window. The running turn's
    /// oldest work goes into its gap, keeping its first item, what opened
    /// and steered it and its newest item; the reader's earlier work, once
    /// read, is not trimmed.
    ///
    /// The running turn's older work goes before the last
    /// [`KEPT_BELOW_RUNNING`] entries below it, and its newest
    /// [`wire::RUNNING_TURN_TAIL`] items go only after them: the shape a
    /// chat opens with. Dropping the entries first, a long turn streaming in
    /// trimmed every finished turn away for work that draws nothing (a run
    /// under way shows its newest step), and a client paging for rows above
    /// the screen fetched them again for the next item to trim, page after
    /// page.
    pub(crate) fn trim(&mut self, cap: usize, changed: &mut Changed) {
        let count = self.entries_len();
        if count <= cap {
            return;
        }
        let mut excess = count - cap;
        excess -= self.drop_oldest_entries(excess, KEPT_BELOW_RUNNING, changed);
        excess -= self.let_go_running_work(excess, wire::RUNNING_TURN_TAIL as usize, changed);
        excess -= self.drop_oldest_entries(excess, 0, changed);
        self.let_go_running_work(excess, 1, changed);
    }

    /// Drops up to `excess` of the oldest entries below the running turn,
    /// keeping the newest `keep` of them; answers how many went.
    fn drop_oldest_entries(&mut self, excess: usize, keep: usize, changed: &mut Changed) -> usize {
        let starts: Vec<u64> = self
            .entries()
            .filter(|entry| !matches!(entry, Entry::Running { .. }))
            .map(|entry| *entry.span().start())
            .collect();
        let whole = excess.min(starts.len().saturating_sub(keep));
        if whole == 0 {
            return 0;
        }
        let cut = match starts.get(whole) {
            Some(&start) => start,
            None => self.running().map_or(u64::MAX, |(_, span)| *span.start()),
        };
        self.cut_below(cut, changed);
        whole
    }

    /// Lets up to `excess` of the running turn's oldest work go into its
    /// gap, keeping its first item, what opened and steered it, and its
    /// newest `keep` items; answers how many went. Earlier work the reader
    /// opened stays until they close it.
    fn let_go_running_work(&mut self, excess: usize, keep: usize, changed: &mut Changed) -> usize {
        if excess == 0 {
            return 0;
        }
        let Some((turn, span)) = self.running().filter(|(turn, _)| !turn.kept) else {
            return 0;
        };
        let first = *span.start();
        let newest = self
            .items
            .range(span.clone())
            .rev()
            .nth(keep.saturating_sub(1))
            .map_or(first, |(&order, _)| order)
            .max(first + 1);
        let inputs = Self::inputs(turn);
        let work: Vec<u64> = self
            .items
            .range(first + 1..newest)
            .filter(|(_, held)| !inputs.contains(&held.item.key))
            .map(|(&order, _)| order)
            .take(excess)
            .collect();
        let went = work.len();
        self.let_go(work, changed);
        went
    }

    /// Drops every entry below `cut`.
    fn cut_below(&mut self, cut: u64, changed: &mut Changed) {
        let first_before = self.runs.first(self);
        while let Some((_, id)) = self
            .placed
            .first_key_value()
            .map(|(&first, &id)| (first, id))
        {
            if self.turns[&id].record.last_order >= cut {
                break;
            }
            self.placed.pop_first();
            self.turns.remove(&id);
            self.gap_revisions.retain(|_, item| item.turn != id);
            changed.turn(id);
        }
        while self
            .items
            .first_key_value()
            .is_some_and(|(&order, _)| order < cut)
        {
            let Some((_, held)) = self.items.pop_first() else {
                break;
            };
            let key = &held.item.key;
            self.by_key.remove(key);
            if self.by_input.get(&held.item.input_id) == Some(key) {
                self.by_input.remove(&held.item.input_id);
            }
            changed.key(key);
        }
        self.exhausted = false;
        let Some(oldest) = self.oldest_held() else {
            self.runs = RunIndex::default();
            return;
        };
        // A run the cut went through loses members; whatever run starts at
        // the new low edge now reads open below.
        let cut_run = self
            .runs
            .containing(oldest)
            .filter(|(start, _)| **start < oldest)
            .map(|(_, segment)| segment.end);
        let mut runs = std::mem::take(&mut self.runs);
        runs.cut_below(oldest, self);
        self.runs = runs;
        if let Some(end) = cut_run {
            for held in self.items.range(oldest..=end).map(|(_, held)| held) {
                changed.key(&held.item.key);
            }
        }
        if let Some(run) = self.runs.first(self) {
            // The same run is the one ending at the same step; any other was
            // ended below by something the cut took.
            let was_open = first_before
                .filter(|before| before.newest == run.newest)
                .is_some_and(|before| before.open_below);
            if run.open_below != was_open {
                self.runs.members(&run, self, changed);
            }
        }
    }

    /// Checks the block invariant: the outline's orders contiguous, every
    /// item inside a finished turn's orders that turn's, the running turn
    /// held as its unit (one gap at most, holding only its steers), and
    /// every index naming only held rows.
    pub fn check(&self) -> Result<(), String> {
        let mut next = self.oldest_held();
        for entry in self.entries() {
            let span = entry.span();
            if let Some(expected) = next
                && *span.start() != expected
            {
                return Err(format!(
                    "nothing held between {} and {}",
                    expected.saturating_sub(1),
                    span.start()
                ));
            }
            next = Some(span.end() + 1);
        }
        for (&first, id) in &self.placed {
            let turn = &self.turns[id];
            if turn.record.first_order != first || !turn.finished() {
                return Err(format!(
                    "turn {id} is placed at {first} but its record says otherwise"
                ));
            }
            if let Some(stray) = self
                .items
                .range(first..=turn.record.last_order)
                .find(|(_, held)| held.item.turn != *id && held.item.turn != 0)
            {
                return Err(format!(
                    "turn {id} holds {}, an item of turn {}",
                    stray.1.item.key, stray.1.item.turn
                ));
            }
        }
        if let Some((turn, _)) = self.running()
            && let Some(gap) = self.running_gap()
        {
            let inputs = Self::inputs(turn);
            if let Some((_, stray)) = self
                .items
                .range(gap.clone())
                .find(|(_, held)| !inputs.contains(&held.item.key))
            {
                return Err(format!(
                    "the running turn {} holds {} inside the earlier work it lacks ({}..={})",
                    turn.id(),
                    stray.item.key,
                    gap.start(),
                    gap.end()
                ));
            }
        }
        if let Some(stray) = self
            .gap_revisions
            .values()
            .find(|item| !self.turns.get(&item.turn).is_some_and(|turn| turn.asked))
        {
            return Err(format!(
                "{} is kept for a page of turn {} that is not on its way",
                stray.key, stray.turn
            ));
        }
        for (key, order) in &self.by_key {
            if self.items.get(order).map(|held| &held.item.key) != Some(key) {
                return Err(format!("key {key} indexed at {order}, which holds another"));
            }
        }
        if self.by_key.len() != self.items.len() {
            return Err("a held row is not indexed by key".into());
        }
        for key in self.by_input.values() {
            if !self.by_key.contains_key(key) {
                return Err(format!("input id indexes {key}, which is not held"));
            }
        }
        if self.runs != RunIndex::rebuild(self) {
            return Err("run index drifted from a rebuild".into());
        }
        Ok(())
    }

    fn reindex(&mut self, order: u64, inserted: bool) {
        let mut runs = std::mem::take(&mut self.runs);
        runs.reindex(order, inserted, self);
        self.runs = runs;
    }

    fn insert(&mut self, item: Item, changed: &mut Changed) {
        let order = item.order;
        let held = Held::new(self.kind, item);
        // What passes through a run, arriving at the head, moves none; past
        // a gap it ends the run below the gap.
        let quiet =
            held.class.fold() == Fold::Through && self.head().is_none_or(|head| order == head + 1);
        let before = (!quiet).then(|| self.runs.capture(order, self));
        self.by_key.insert(held.item.key.clone(), order);
        if !held.item.input_id.is_empty() {
            self.by_input
                .insert(held.item.input_id.clone(), held.item.key.clone());
        }
        changed.key(&held.item.key);
        self.items.insert(order, Arc::new(held));
        if let Some(before) = before {
            self.reindex(order, true);
            self.runs.compare(before, self, changed);
        }
    }

    /// Lets go of one held item, keeping the indexes and the runs around it
    /// current.
    fn remove(&mut self, order: u64, changed: &mut Changed) {
        if !self.items.contains_key(&order) {
            return;
        }
        let before = self.runs.capture(order, self);
        let Some(held) = self.items.remove(&order) else {
            return;
        };
        let key = &held.item.key;
        self.by_key.remove(key);
        if self.by_input.get(&held.item.input_id) == Some(key) {
            self.by_input.remove(&held.item.input_id);
        }
        changed.key(key);
        self.reindex(order, false);
        self.runs.compare(before, self, changed);
    }

    fn replace(&mut self, order: u64, item: Item, changed: &mut Changed) {
        let held = Held::new(self.kind, item);
        let old = &self.items[&order];
        if old.item.input_id != held.item.input_id {
            self.by_input.remove(&old.item.input_id);
        }
        if !held.item.input_id.is_empty() {
            self.by_input
                .insert(held.item.input_id.clone(), held.item.key.clone());
        }
        let fold_moved = old.class.fold() != held.class.fold();
        changed.key(&held.item.key);
        if fold_moved {
            let before = self.runs.capture(order, self);
            self.items.insert(order, Arc::new(held));
            self.reindex(order, false);
            self.runs.compare(before, self, changed);
        } else {
            self.items.insert(order, Arc::new(held));
        }
    }
}

/// Keys whose rows may differ, in first-touched order, without repeats;
/// and the turns whose record or held work moved.
#[derive(Debug, Default)]
pub(crate) struct Changed {
    keys: Vec<Key>,
    seen: BTreeSet<Key>,
    turns: BTreeSet<u64>,
}

impl Changed {
    pub(crate) fn key(&mut self, key: &str) {
        if !self.seen.contains(key) {
            self.seen.insert(key.to_owned());
            self.keys.push(key.to_owned());
        }
    }

    pub(crate) fn turn(&mut self, id: u64) {
        self.turns.insert(id);
    }

    pub(crate) fn into_parts(self) -> (Vec<Key>, Vec<u64>) {
        (self.keys, self.turns.into_iter().collect())
    }
}

/// A run: the tool steps between two pieces of what the agent or the
/// person put in the transcript, with whatever passes through between them
/// (see [`Fold`]). Every held item from its oldest step to its newest is in
/// it. `open_below` marks a run that may continue below the window: older
/// history exists and nothing below its oldest step ends it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub oldest: u64,
    pub newest: u64,
    pub oldest_key: Key,
    pub newest_key: Key,
    pub steps: u32,
    /// Something that ends a run follows its newest step.
    pub closed: bool,
    pub open_below: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Segment {
    /// The newest step.
    end: u64,
    steps: u32,
    closed: bool,
}

/// Run membership, derived from the transcript and kept current on each
/// message: one segment per run, keyed by its oldest step. A step at the
/// head extends the last open run or starts one, and anything ending a run
/// closes it, in place; a change inside the window rescans only the runs
/// around it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RunIndex {
    segments: BTreeMap<u64, Segment>,
}

/// The runs around one order before a change, to compare after it: each
/// held order there, with the run it was in.
pub(crate) struct Captured {
    orders: Vec<(u64, Option<usize>)>,
    runs: Vec<Run>,
}

impl RunIndex {
    /// Rebuilds the index from a transcript: the oracle the incremental
    /// upkeep is tested against.
    pub fn rebuild(transcript: &Transcript) -> RunIndex {
        let mut index = RunIndex::default();
        if let Some(lo) = transcript.oldest_held() {
            index.scan(lo, u64::MAX, transcript);
        }
        index
    }

    pub fn run_at(&self, order: u64, transcript: &Transcript) -> Option<Run> {
        let (&start, segment) = self.containing(order)?;
        let oldest_held = transcript.oldest_held()?;
        let open_below = transcript.has_older()
            && transcript
                .items
                .range(oldest_held..start)
                .all(|(_, held)| held.class.fold() != Fold::Break);
        Some(Run {
            oldest: start,
            newest: segment.end,
            oldest_key: transcript.items[&start].item.key.clone(),
            newest_key: transcript.items[&segment.end].item.key.clone(),
            steps: segment.steps,
            closed: segment.closed,
            open_below,
        })
    }

    /// The oldest held run: the one that may read open below.
    fn first(&self, transcript: &Transcript) -> Option<Run> {
        let (&start, _) = self.segments.iter().next()?;
        self.run_at(start, transcript)
    }

    /// Every run, oldest first, as (oldest step, newest step).
    pub fn spans(&self) -> impl Iterator<Item = RangeInclusive<u64>> + '_ {
        self.segments
            .iter()
            .map(|(&start, segment)| start..=segment.end)
    }

    fn containing(&self, order: u64) -> Option<(&u64, &Segment)> {
        self.segments
            .range(..=order)
            .next_back()
            .filter(|(_, segment)| segment.end >= order)
    }

    /// Where a change at `order` can move runs: from the oldest step of the
    /// run at or before it to the newest step of the run after it.
    fn span(&self, order: u64) -> RangeInclusive<u64> {
        let before = self.segments.range(..=order).next_back();
        let after = self.segments.range(order + 1..).next();
        let lo = before.map_or(order, |(&start, _)| start);
        let hi = [
            Some(order),
            before.map(|(_, segment)| segment.end),
            after.map(|(_, segment)| segment.end),
        ]
        .into_iter()
        .flatten()
        .max()
        .unwrap_or(order);
        lo..=hi
    }

    fn capture(&self, order: u64, transcript: &Transcript) -> Captured {
        let mut captured = Captured {
            orders: Vec::new(),
            runs: Vec::new(),
        };
        // Every member of a run reads the same run, and a run around a
        // trimmed edge can hold hundreds of steps: each is read once.
        let mut last = None;
        for &at in transcript.items.range(self.span(order)).map(|(at, _)| at) {
            let start = self.containing(at).map(|(&start, _)| start);
            if start.is_some() && start != last {
                last = start;
                captured.runs.extend(self.run_at(at, transcript));
            }
            let run = start.map(|_| captured.runs.len() - 1);
            captured.orders.push((at, run));
        }
        captured
    }

    fn reindex(&mut self, order: u64, inserted: bool, transcript: &Transcript) {
        // Fast path: a new head item extends, starts or closes the last run.
        // One past a gap closes it first: no run spans a gap.
        if inserted && transcript.head() == Some(order) {
            let gap = transcript
                .items
                .range(..order)
                .next_back()
                .is_some_and(|(&below, _)| below + 1 != order);
            if gap && let Some((_, segment)) = self.segments.iter_mut().next_back() {
                segment.closed = true;
            }
            let last = self.segments.iter_mut().next_back();
            match (transcript.items[&order].class.fold(), last) {
                (Fold::Through, _) => {}
                (Fold::Step, Some((_, segment))) if !segment.closed => {
                    segment.end = order;
                    segment.steps += 1;
                }
                (Fold::Step, _) => {
                    let segment = Segment {
                        end: order,
                        steps: 1,
                        closed: false,
                    };
                    self.segments.insert(order, segment);
                }
                (Fold::Break, Some((_, segment))) => segment.closed = true,
                (Fold::Break, None) => {}
            }
            return;
        }
        let span = self.span(order);
        self.scan(*span.start(), *span.end(), transcript);
    }

    /// Forgets rows below `oldest`: runs that started there go, and one
    /// that reached past it is scanned again from `oldest`.
    fn cut_below(&mut self, oldest: u64, transcript: &Transcript) {
        let cut: Vec<(u64, Segment)> = self
            .segments
            .range(..oldest)
            .map(|(&start, segment)| (start, *segment))
            .collect();
        for (start, segment) in cut {
            self.segments.remove(&start);
            if segment.end >= oldest {
                self.scan(oldest, segment.end, transcript);
            }
        }
    }

    /// Scans from `lo` up to the first item at or past `through` that ends
    /// a run, or the head, and replaces every run starting in what it read.
    /// A gap in what is held ends a run as anything that ends one does: the
    /// running turn's newest items are not one run with what sits below
    /// its gap.
    fn scan(&mut self, lo: u64, through: u64, transcript: &Transcript) {
        let mut found = Vec::new();
        let mut open: Option<(u64, Segment)> = None;
        let mut read = lo;
        let mut below: Option<u64> = None;
        for (&order, held) in transcript.items.range(lo..) {
            if below.is_some_and(|below| below + 1 != order)
                && let Some((start, mut segment)) = open.take()
            {
                segment.closed = true;
                found.push((start, segment));
            }
            below = Some(order);
            read = order;
            match held.class.fold() {
                Fold::Step => {
                    let (_, segment) = open.get_or_insert((
                        order,
                        Segment {
                            end: order,
                            steps: 0,
                            closed: false,
                        },
                    ));
                    segment.end = order;
                    segment.steps += 1;
                }
                Fold::Through => {}
                Fold::Break => {
                    if let Some((start, mut segment)) = open.take() {
                        segment.closed = true;
                        found.push((start, segment));
                    }
                    if order >= through {
                        break;
                    }
                }
            }
        }
        found.extend(open);
        let stale: Vec<u64> = self
            .segments
            .range(lo..=read)
            .map(|(&start, _)| start)
            .collect();
        for start in stale {
            self.segments.remove(&start);
        }
        self.segments.extend(found);
    }

    /// Every row whose run changed. A change at one order only touches the
    /// runs beside it, all captured before it.
    fn compare(&self, before: Captured, transcript: &Transcript, changed: &mut Changed) {
        let mut now: Option<(u64, Run)> = None;
        for (order, was) in before.orders {
            let Some(held) = transcript.items.get(&order) else {
                continue;
            };
            let start = self.containing(order).map(|(&start, _)| start);
            if let Some(start) = start
                && now.as_ref().is_none_or(|(at, _)| *at != start)
            {
                now = self.run_at(order, transcript).map(|run| (start, run));
            }
            let is = start.and(now.as_ref()).map(|(_, run)| run);
            if is != was.map(|at| &before.runs[at]) {
                changed.key(&held.item.key);
            }
        }
    }

    fn members(&self, run: &Run, transcript: &Transcript, changed: &mut Changed) {
        for held in transcript.range(run.oldest..=run.newest) {
            changed.key(&held.item.key);
        }
    }
}
