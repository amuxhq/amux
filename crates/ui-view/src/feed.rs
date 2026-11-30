//! The feed: a chat as every client draws it, the rows that draw and
//! nothing else, in order, each placed. A client draws what it is given;
//! which rows draw, where a run's line goes and how a turn folds are
//! decided here once.
//!
//! The feed walks the transcript's outline. A finished turn folds, as
//! Codex's desktop app folds one, to what opened it, any steers it took (as
//! plain bubbles), its line ("Worked for 1m 31s ›") and its final message;
//! nothing else of it draws, however the turn went: its line says how it
//! ended and names the row of its final message, under which a failure's
//! words sit (under the line itself when the turn left no message). The reader
//! opens a turn by its id, and then its work draws between the line and the
//! answer, each run folded to its line as a live turn's are, steers at
//! their place with their mark. The running turn's items draw as they
//! arrive, under the live run fold. A chat that opened on a turn already
//! running holds what opened and steered it and its newest items: between
//! them its earlier work draws as one row ("Earlier work ›"), which the
//! reader opens as a turn's line, its rows arriving under it. A loose item
//! draws as itself. Each kind's own turn-end item never draws: the line
//! stands for it.
//!
//! Opening or closing a turn, the running turn ending and a page landing
//! change the middle of the sequence, so a client follows the feed by the
//! splices [`feed_changes`] finds between two of them, keyed by row id.

use std::collections::{BTreeSet, HashSet};
use std::ops::RangeInclusive;

#[cfg(feature = "schema")]
use schemars::JsonSchema;
use serde::Serialize;
use ui_state::{Entry, Held, HeldTurn, Key, SessionState, Unread, Work};
use wire::TurnOutcome;

use crate::ToolRows;
use crate::rows::{Placement, Row, RowKind, TurnEnding, TurnLine, row};
use crate::subagents::Groups;
use crate::turn::TurnCache;

/// What the reader opened, one value every client holds for a chat: the
/// turns opened by id, the runs and groups of subagent calls by any of
/// their members (see [`crate::toggle_run`], [`crate::toggle_group`]), and
/// the rows opened to their detail by key.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FoldState {
    pub turns: BTreeSet<u64>,
    pub runs: HashSet<Key>,
    pub groups: HashSet<Key>,
    pub expanded: HashSet<Key>,
}

/// The rows a chat draws, in order: only rows that draw.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct Feed {
    pub rows: Vec<Row>,
}

/// The id of a finished turn's line.
pub fn turn_line_id(turn: u64) -> Key {
    format!("turn-line:{turn}")
}

/// The id of the running turn's earlier-work row.
pub fn earlier_work_id(turn: u64) -> Key {
    format!("earlier-work:{turn}")
}

/// The chat as the reader has it folded.
pub fn feed(state: &SessionState, fold: &FoldState) -> Feed {
    let mut open: HashSet<Key> = fold.runs.clone();
    open.extend(fold.groups.iter().cloned());
    let mut out = Out {
        state,
        tools: ToolRows::Collapse { open: &open },
        groups: Groups::default(),
        turns: TurnCache::default(),
        seen: HashSet::new(),
        rows: Vec::new(),
    };
    for entry in state.transcript().entries() {
        match entry {
            Entry::Item(held) => out.item(held, None),
            Entry::Turn(turn) => out.finished(turn, fold.turns.contains(&turn.id())),
            Entry::Running { turn, first, head } => {
                out.running(turn, first..=head, fold.turns.contains(&turn.id()));
            }
        }
    }
    Feed { rows: out.rows }
}

/// The feed being built.
struct Out<'a> {
    state: &'a SessionState,
    tools: ToolRows<'a>,
    groups: Groups,
    turns: TurnCache,
    /// Each row id once, whatever names an item twice.
    seen: HashSet<Key>,
    rows: Vec<Row>,
}

impl Out<'_> {
    /// The item's row, when it draws. `steered` overrides a steer's mark:
    /// a folded turn draws its steers as plain bubbles.
    fn item(&mut self, held: &Held, steered: Option<bool>) {
        if self.seen.contains(&held.item.key) {
            return;
        }
        let mut row = row(
            self.state,
            held,
            self.tools,
            &mut self.turns,
            &mut self.groups,
        );
        if !draws(&row) {
            return;
        }
        if let (Some(mark), RowKind::Prompt { steered, .. }) = (steered, &mut row.kind) {
            *steered = mark;
        }
        self.seen.insert(row.id.clone());
        self.rows.push(row);
    }

    fn key(&mut self, key: &Key, steered: Option<bool>) {
        if let Some(held) = self.state.transcript().get(key) {
            self.item(held, steered);
        }
    }

    /// A finished turn: folded, or opened by the reader.
    fn finished(&mut self, turn: &HeldTurn, opened: bool) {
        let transcript = self.state.transcript();
        let record = &turn.record;
        let whole = transcript.work(turn.id()) == Some(Work::Whole);
        // A turn whose work could not be read stays folded, its line
        // saying why.
        let open = opened && turn.unread.is_none();
        for key in &record.opened_by {
            self.key(key, None);
        }
        if !open {
            for key in &record.steers {
                self.key(key, Some(false));
            }
        }
        let line = self.rows.len();
        self.line(turn, open, open && !whole);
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
            self.key(key, None);
        }
        // The line names the row its closing words go under: a client
        // never guesses it from what follows the line, which for a turn
        // that left no message is its last step.
        let answer = self.rows[answered..].last().map(|row| row.id.clone());
        if let RowKind::TurnLine(line) = &mut self.rows[line].kind {
            line.answer = answer;
        }
    }

    /// The running turn: as its items arrived when the window holds all of
    /// it; otherwise what opened it, the steers below its newest items (as
    /// plain bubbles), the earlier-work row and its newest items, or opened
    /// by the reader, everything held in place under the row.
    fn running(&mut self, turn: &HeldTurn, span: RangeInclusive<u64>, opened: bool) {
        let transcript = self.state.transcript();
        let gap = transcript.running_gap();
        if gap.is_none() && !opened {
            for held in transcript.range(span) {
                self.item(held, None);
            }
            return;
        }
        let record = &turn.record;
        let open = opened && turn.unread.is_none();
        for key in &record.opened_by {
            self.key(key, None);
        }
        let newest = gap.as_ref().map_or(*span.start(), |gap| gap.end() + 1);
        if !open {
            for key in &record.steers {
                if transcript
                    .get(key)
                    .is_some_and(|held| held.item.order < newest)
                {
                    self.key(key, Some(false));
                }
            }
        }
        self.earlier(turn, *span.start(), open, open && gap.is_some());
        let from = if open { *span.start() } else { newest };
        for held in transcript.range(from..=*span.end()) {
            if !record.opened_by.contains(&held.item.key) {
                self.item(held, None);
            }
        }
    }

    fn earlier(&mut self, turn: &HeldTurn, order: u64, open: bool, loading: bool) {
        let id = earlier_work_id(turn.id());
        self.seen.insert(id.clone());
        self.rows.push(Row {
            id,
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
            collapsed: false,
            decision: None,
            attention: false,
            opens: None,
            group: None,
            turn: None,
        });
    }

    fn line(&mut self, turn: &HeldTurn, open: bool, loading: bool) {
        let record = &turn.record;
        let outcome = match TurnOutcome::try_from(record.outcome).unwrap_or_default() {
            TurnOutcome::Completed => TurnEnding::Completed,
            TurnOutcome::Interrupted | TurnOutcome::Stopped => TurnEnding::Stopped,
            TurnOutcome::Failed => TurnEnding::Failed,
            TurnOutcome::Exited => TurnEnding::Exited,
            TurnOutcome::Unspecified => TurnEnding::Ended,
        };
        let ended = record.ended_at_ms.unwrap_or(record.started_at_ms);
        let id = turn_line_id(turn.id());
        self.seen.insert(id.clone());
        self.rows.push(Row {
            id,
            order: record.first_order,
            at_ms: ended,
            kind: RowKind::TurnLine(TurnLine {
                turn: turn.id(),
                duration_ms: (record.started_at_ms > 0)
                    .then(|| (ended - record.started_at_ms).max(0)),
                outcome,
                detail: detail(self.state, turn, outcome),
                answer: None,
                open,
                loading,
                unreachable: turn.unread == Some(Unread::Unreachable),
                failed: turn.unread == Some(Unread::Failed),
            }),
            run: None,
            placement: Placement::Own,
            collapsed: false,
            decision: None,
            attention: outcome == TurnEnding::Failed,
            opens: None,
            group: None,
            turn: None,
        });
    }
}

/// What the line says under the turn's final message: a failure's words,
/// or for a provider that exited under the turn its name and the exit's
/// own words when it gave any ("Claude exited: exit code 1").
fn detail(state: &SessionState, turn: &HeldTurn, outcome: TurnEnding) -> String {
    let words = turn.detail();
    match outcome {
        TurnEnding::Exited if words.is_empty() => format!("{} exited", state.provider_name()),
        TurnEnding::Exited => format!("{} exited: {words}", state.provider_name()),
        _ => words,
    }
}

/// Whether a row draws in the feed: not folded away, and something a
/// client draws. A kind's own turn-end item is the turn line's to say.
fn draws(row: &Row) -> bool {
    !row.collapsed
        && !matches!(
            row.kind,
            RowKind::Hidden | RowKind::TurnEnd { .. } | RowKind::Stopped
        )
}

/// One change to a feed's sequence: after the row `after` (None: at the
/// top), the rows `removed` go and the rows `inserted` take their place.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct Splice {
    pub after: Option<Key>,
    pub removed: Vec<Key>,
    pub inserted: Vec<Key>,
}

/// How one feed became another: the splices that turn its sequence of ids
/// into the other's, top first, and the rows in both whose content moved.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct FeedChanges {
    pub splices: Vec<Splice>,
    pub changed: Vec<Key>,
}

/// The changes from `before` to `after`. Rows never trade places in a
/// feed, so the rows both hold stand in the same order and the splices
/// fall between them; were that ever not so, the change is one splice of
/// everything.
pub fn feed_changes(before: &Feed, after: &Feed) -> FeedChanges {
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
