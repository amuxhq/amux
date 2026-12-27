//! The one fold for tool steps. A run is every tool step between two pieces
//! of what the agent or the person put in the transcript: a turn reads as
//! the agent's text with its work in between, and a client folds each run
//! of that work to one line, what it did, not every call. While a run is
//! under way it shows its newest step and any step still running, under a
//! line of what the steps it no longer shows did. Thinking, retry
//! notices, a subagent's own steps and items that draw nothing pass through
//! a run; anything else ends it.
//!
//! Membership is the session's run index; this module states it on each
//! row, so any client's list gets the fold with the rows. A client chooses
//! between showing every step, hiding them and folding them, and holds
//! which runs are open.
//!
//! A run's ends move with the window: a page of older history grows it
//! below, and a window following the newest row trims its oldest steps. So
//! a client holds an open run by one of its steps, not by either end: a run
//! is open when the open set holds any of its members. Opening holds its
//! newest step, which no page moves; [`keep_open_runs`] moves each hold to
//! its run's newest step as the run grows, so a trim never takes it.

use std::collections::{BTreeSet, HashSet};
use std::ops::RangeInclusive;

use serde::Serialize;
use ui_state::{Fold, Held, ItemClass, Key, SessionState};

use crate::feed::rows::{
    CallPhase, ChildAction, ExploreVerb, Placement, RowKind, StepTally, kind_of, subject_of,
    tally_step,
};

/// How many of a run's newest steps say how many steps follow them: the
/// newest, and the one before it, which a client draws last while the
/// newest is the composer's to ask about.
const RECENT_STEPS: u32 = 2;

/// What a row's run says that a client draws: the line a folded run
/// draws and the words of its counts. Where the row stands in the run is
/// its [`Placement`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct Run {
    /// Its newest step, where a folded run draws its one line, and the
    /// step a client opens or folds it by.
    pub last: Key,
    pub steps: u32,
    /// Nothing but steps follows it yet: the agent is still at it.
    pub live: bool,
    /// It starts at the oldest held rows and older history exists, so it may
    /// continue below: its counts are a floor.
    pub open_below: bool,
    /// It starts where the running turn's earlier work, which the window
    /// does not hold, ends: some of its steps may sit in that work, and
    /// nothing says how many, so its line says what it did without
    /// numbers ("Read files, ran commands") until that work is read in.
    pub gap_below: bool,
    /// For one of the run's two newest steps, how many steps follow it
    /// (none for the newest); absent for the rest.
    #[uniffi(default = None)]
    pub recent: Option<u32>,
}

impl Run {
    /// This row is the run's newest step.
    pub fn is_last(&self) -> bool {
        self.recent == Some(0)
    }
}

/// What a run's steps did.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct RunCounts {
    pub commands: u32,
    /// Files changed, each counted once however often it changed.
    pub edits: u32,
    /// Files read, each counted once however often it was read.
    pub reads: u32,
    /// Searches of files or the web.
    pub searches: u32,
    /// Folders listed.
    pub lists: u32,
    /// Pages fetched.
    pub fetches: u32,
    /// Web requests made with a key of the person's, by what the keys are
    /// called, in the order first asked.
    pub asked: Vec<AskedCount>,
    /// Subagents run, started or stopped.
    pub subagents: u32,
    /// Tool-server calls, images and the rest.
    pub other: u32,
    /// Steps refused before they ran, by the person or the agent's own
    /// rules: counted here and not as what they would have done, so a run
    /// whose one command was denied does not read as having run it.
    pub denied: u32,
}

/// How often a run asked for something with the keys called this.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct AskedCount {
    pub keys: String,
    pub times: u32,
}

impl RunCounts {
    fn is_empty(&self) -> bool {
        *self == RunCounts::default()
    }
}

/// How a run clause's count should be formatted by each client.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum RunCount {
    /// Exact count (`n >= 1`).
    Exact(u32),
    /// Floor count (`open_below`: `n+`, always plural even when `n == 1`).
    AtLeast(u32),
    /// Unknown count (`gap_below`: omit number entirely).
    Uncounted,
}

/// What kind of work a run clause represents, in canonical display order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum RunClauseKind {
    Reads,
    Edits,
    Commands,
    Searches,
    Lists,
    Fetches,
    /// Web requests made with the keys it names in [`RunClause::of`].
    Asked,
    OtherTools,
    Subagents,
    Denied,
    /// Fallback when all nine category counts are zero.
    Steps,
}

/// One ordered, localized-ready clause in a run summary (zero English strings).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct RunClause {
    pub kind: RunClauseKind,
    pub count: RunCount,
    /// What it was done to, where that has a name of its own.
    #[uniffi(default = None)]
    pub of: Option<String>,
}

/// Resolves the canonical ordered list of [`RunClause`]s for `counts` under
/// `run`'s `steps` / `open_below` / `gap_below` flags.
pub fn run_clauses(counts: &RunCounts, run: &Run) -> Vec<RunClause> {
    let counted = |n: u32| match () {
        () if run.gap_below => RunCount::Uncounted,
        () if run.open_below => RunCount::AtLeast(n),
        () => RunCount::Exact(n),
    };
    let make = |n: u32, kind: RunClauseKind| -> Option<RunClause> {
        (n > 0).then(|| RunClause {
            kind,
            count: counted(n),
            of: None,
        })
    };
    let asked = counts.asked.iter().map(|asked| RunClause {
        kind: RunClauseKind::Asked,
        count: counted(asked.times),
        of: Some(asked.keys.clone()),
    });
    let mut clauses: Vec<RunClause> = [
        make(counts.reads, RunClauseKind::Reads),
        make(counts.edits, RunClauseKind::Edits),
        make(counts.commands, RunClauseKind::Commands),
        make(counts.searches, RunClauseKind::Searches),
        make(counts.lists, RunClauseKind::Lists),
        make(counts.fetches, RunClauseKind::Fetches),
    ]
    .into_iter()
    .flatten()
    .chain(asked)
    .collect();
    let rest = [
        make(counts.other, RunClauseKind::OtherTools),
        make(counts.subagents, RunClauseKind::Subagents),
        make(counts.denied, RunClauseKind::Denied),
    ];
    clauses.extend(rest.into_iter().flatten());
    if clauses.is_empty() {
        clauses.push(RunClause {
            kind: RunClauseKind::Steps,
            count: counted(run.steps),
            of: None,
        });
    }
    clauses
}

/// Where an item's row stands among the runs.
pub(crate) enum InRun {
    /// It is in no run.
    Outside,
    /// Its run folds it away: no row draws it.
    FoldedAway,
    /// It draws, as its run and its place in it say.
    Placed(Run, Placement),
}

/// Where the item `held` stands in its run, the one rule every client
/// draws runs by; `kind` and `failed` are its row's own, and `open` the
/// runs the reader opened by a step. Opened, a run lists every step on its
/// own line, under the line that folds it again on its oldest step. Under
/// way, it shows its newest step and any still running, under what the
/// steps it no longer shows did. Over, it draws its one line on its newest
/// step, and keeps in view each failed step its turn never fixed: under
/// that line when the newest step is one, else on its own row.
pub(crate) fn place(
    state: &SessionState,
    held: &Held,
    kind: &RowKind,
    failed: bool,
    open: &HashSet<Key>,
) -> InRun {
    let transcript = state.transcript();
    let order = held.item.order;
    let Some(run) = transcript.run_at(order) else {
        return InRun::Outside;
    };
    let step = held.class.fold() == Fold::Step;
    // Nothing but steps follows it, and its turn has not ended: a turn's
    // last run is over when its record says the turn is.
    let live = !run.closed && !transcript.turn_ended(order);
    let recent = step.then(|| steps_after(state, &run, order)).flatten();
    // Only once its turn has ended, so never in a live run.
    let kept = step && (failed || failed_kind(kind)) && unresolved(state, held);
    let run_view = Run {
        last: run.newest_key.clone(),
        steps: run.steps,
        live,
        open_below: run.open_below,
        gap_below: gap_below(state, &run),
        recent,
    };
    let placement = if run_is_open(state, order, open) {
        if held.item.key == run.oldest_key {
            let counts = tally(state, &run, false).all;
            let clauses = run_clauses(&counts, &run_view);
            Placement::Under {
                counts,
                clauses,
                open: true,
            }
        } else {
            Placement::Own
        }
    } else if live {
        if !(step && shows_live(held, &run)) {
            return InRun::FoldedAway;
        }
        let tally = tally(state, &run, true);
        if tally.first_shown == Some(order) && !tally.hidden.is_empty() {
            let counts = tally.hidden;
            let clauses = run_clauses(&counts, &run_view);
            Placement::Under {
                counts,
                clauses,
                open: false,
            }
        } else {
            Placement::Own
        }
    } else if recent == Some(0) {
        let counts = tally(state, &run, false).all;
        let clauses = run_clauses(&counts, &run_view);
        Placement::Folded {
            counts,
            clauses,
            kept,
        }
    } else if kept {
        Placement::Kept
    } else {
        return InRun::FoldedAway;
    };
    InRun::Placed(run_view, placement)
}

/// Whether the item is in a run of a turn still under way and that run
/// folds it away, which no row draws whatever it holds: a run under way
/// shows only its newest step and any still running, a run the agent spoke
/// after only its newest step (no failure in it is kept before its turn
/// ends), and an opened run everything. Decided before the row is built,
/// since building a step's row reads its output, and a long turn under way
/// holds hundreds of steps that draw nothing and are built again on every
/// change.
pub(crate) fn folded_unbuilt(state: &SessionState, held: &Held, open: &HashSet<Key>) -> bool {
    let order = held.item.order;
    !state.transcript().turn_ended(order)
        && FoldedRun::at(state, order, open).is_some_and(|run| run.hides(held))
}

/// The run an item of a turn under way sits in, as [`folded_unbuilt`]
/// reads it: looked up once for a whole run, a turn under way growing by
/// a step every moment it streams.
pub(crate) struct FoldedRun {
    /// The run's held orders, from its oldest step to its newest.
    pub(crate) span: RangeInclusive<u64>,
    closed: bool,
    opened: bool,
}

impl FoldedRun {
    pub(crate) fn at(state: &SessionState, order: u64, open: &HashSet<Key>) -> Option<Self> {
        let transcript = state.transcript();
        Some(Self {
            span: transcript.run_span(order)?,
            closed: transcript.run_closed(order),
            opened: run_is_open(state, order, open),
        })
    }

    /// Whether the run, in a turn under way, folds the item away.
    pub(crate) fn hides(&self, held: &Held) -> bool {
        // A run ends at its newest step.
        let shown = held.item.order == *self.span.end()
            || (held.class.fold() == Fold::Step && in_flight(held) && !self.closed);
        !shown && !self.opened
    }
}

/// Whether the run starts at the running turn's earlier work: below its
/// oldest step, past only what passes through a run, an order of that
/// turn the window does not hold. Costs those few steps back, never a
/// walk of the turn.
fn gap_below(state: &SessionState, run: &ui_state::Run) -> bool {
    let transcript = state.transcript();
    let Some((_, span)) = transcript.running() else {
        return false;
    };
    let mut order = run.oldest;
    while order > *span.start() {
        order -= 1;
        match transcript.at(order) {
            None => return true,
            Some(held) if held.class.fold() == Fold::Break => return false,
            Some(_) => {}
        }
    }
    false
}

/// A live run's step shows when it is the newest or still running, so
/// calls made side by side all show while they run.
fn shows_live(held: &Held, run: &ui_state::Run) -> bool {
    held.item.order == run.newest || in_flight(held)
}

fn in_flight(held: &Held) -> bool {
    matches!(&held.class, ItemClass::Tool(tool) if tool.in_flight)
}

/// Whether the run the item at `order` sits in is open: `open` holds one
/// of its steps. Costs a lookup per held key, never a walk of the run.
pub fn run_is_open(state: &SessionState, order: u64, open: &HashSet<Key>) -> bool {
    let transcript = state.transcript();
    let Some(span) = transcript.run_span(order) else {
        return false;
    };
    open.iter().any(|key| {
        transcript
            .get(key)
            .is_some_and(|held| span.contains(&held.item.order))
    })
}

/// Opens the run `member` sits in, holding its newest step, or closes it,
/// forgetting every step of it the set holds.
pub fn toggle_run(state: &SessionState, member: &Key, open: &mut HashSet<Key>) {
    let transcript = state.transcript();
    let Some(span) = transcript
        .get(member)
        .and_then(|held| transcript.run_span(held.item.order))
    else {
        return;
    };
    let held: Vec<Key> = open
        .iter()
        .filter(|key| {
            transcript
                .get(key)
                .is_some_and(|held| span.contains(&held.item.order))
        })
        .cloned()
        .collect();
    if held.is_empty() {
        if let Some(newest) = transcript.at(*span.end()) {
            open.insert(newest.item.key.clone());
        }
    } else {
        for key in held {
            open.remove(&key);
        }
    }
}

/// Moves each hold on an open run to the run's newest step, so a window
/// that trims the run's oldest steps while it grows never drops the hold.
/// A key no longer held stays: its run opens again when it pages back in.
/// The set holds open groups of subagent calls too, which no run holds
/// (a call that opens an agent ends a run): each moves to its group's
/// newest call the same way.
pub(crate) fn keep_open_runs(state: &SessionState, open: &mut HashSet<Key>) {
    crate::feed::subagents::keep_open_groups(state, open);
    let transcript = state.transcript();
    let moved: Vec<(Key, Key)> = open
        .iter()
        .filter_map(|key| {
            let span = transcript.run_span(transcript.get(key)?.item.order)?;
            let newest = &transcript.at(*span.end())?.item.key;
            (newest != key).then(|| (key.clone(), newest.clone()))
        })
        .collect();
    for (old, new) in moved {
        open.remove(&old);
        open.insert(new);
    }
}

/// How many steps follow the one at `order` in `run`, when it is among the
/// run's two newest; the walk stops there, so a long run costs no more.
fn steps_after(state: &SessionState, run: &ui_state::Run, order: u64) -> Option<u32> {
    let mut after = 0;
    for held in state.transcript().range(order..=run.newest).rev() {
        if held.class.fold() != Fold::Step {
            continue;
        }
        if held.item.order == order {
            return Some(after);
        }
        after += 1;
        if after >= RECENT_STEPS {
            return None;
        }
    }
    None
}

/// What a run's steps did: all of them, and, under way, those it does not
/// show; and the oldest step it shows.
struct Tally {
    all: RunCounts,
    hidden: RunCounts,
    first_shown: Option<u64>,
}

fn tally(state: &SessionState, run: &ui_state::Run, live: bool) -> Tally {
    let mut all = Counting::default();
    let mut hidden = Counting::default();
    let mut first_shown = None;
    for held in state.transcript().range(run.oldest..=run.newest) {
        if held.class.fold() != Fold::Step {
            continue;
        }
        let shown = live && shows_live(held, run);
        if shown {
            first_shown.get_or_insert(held.item.order);
        }
        if let Some(step) = tally_step(state, held) {
            if shown {
                all.count_step(&step);
            } else {
                all.count_step(&step);
                hidden.count_step(&step);
            }
        } else {
            let kind = kind_of(state, held).0;
            all.count(&kind);
            if !shown {
                hidden.count(&kind);
            }
        }
    }
    Tally {
        all: all.counts,
        hidden: hidden.counts,
        first_shown,
    }
}

/// Counts with the files already counted, so a file changed or read twice
/// counts once.
#[derive(Default)]
struct Counting {
    counts: RunCounts,
    edited: BTreeSet<String>,
    read: BTreeSet<String>,
}

impl Counting {
    fn count_step(&mut self, step: &StepTally) {
        let counts = &mut self.counts;
        match step {
            StepTally::Denied => counts.denied += 1,
            StepTally::Command => counts.commands += 1,
            StepTally::Edits(files) => {
                for path in files {
                    if self.edited.insert(path.clone()) {
                        counts.edits += 1;
                    }
                }
            }
            StepTally::Read(subject) => {
                if self.read.insert(subject.clone()) {
                    counts.reads += 1;
                }
            }
            StepTally::Search => counts.searches += 1,
            StepTally::List => counts.lists += 1,
            StepTally::Fetch => counts.fetches += 1,
            StepTally::Subagent => counts.subagents += 1,
            StepTally::Hidden => {}
            StepTally::Other => counts.other += 1,
        }
    }

    fn count(&mut self, kind: &RowKind) {
        let counts = &mut self.counts;
        if crate::feed::rows::phase_of(kind) == Some(crate::feed::rows::CallPhase::Denied) {
            counts.denied += 1;
            return;
        }
        match kind {
            RowKind::Command { .. } | RowKind::Background { .. } => counts.commands += 1,
            RowKind::FileChange { files, .. } => {
                for file in files {
                    if self.edited.insert(file.path.clone()) {
                        counts.edits += 1;
                    }
                }
            }
            RowKind::Explore { verb, subject, .. } => match verb {
                ExploreVerb::Read => {
                    if self.read.insert(subject.clone()) {
                        counts.reads += 1;
                    }
                }
                ExploreVerb::Search | ExploreVerb::WebSearch => counts.searches += 1,
                ExploreVerb::List => counts.lists += 1,
                ExploreVerb::Fetch => counts.fetches += 1,
            },
            RowKind::Child {
                action: ChildAction::StartTopLevel,
                ..
            } => counts.other += 1,
            RowKind::Subagent { .. } | RowKind::Child { .. } => counts.subagents += 1,
            RowKind::Asked { keys, .. } => {
                match counts.asked.iter_mut().find(|asked| asked.keys == *keys) {
                    Some(asked) => asked.times += 1,
                    None => counts.asked.push(AskedCount {
                        keys: keys.clone(),
                        times: 1,
                    }),
                }
            }
            // Bookkeeping and amux's own look around draw nothing, so
            // they did nothing the person would count.
            RowKind::Hidden => {}
            _ => counts.other += 1,
        }
    }
}

/// A failed step stays unresolved when its turn has ended and no later
/// step of that turn with the same subject succeeded, as a lint rerun that
/// passes. Until the turn ends the agent may still fix it.
fn unresolved(state: &SessionState, failed: &Held) -> bool {
    let transcript = state.transcript();
    if !transcript.turn_ended(failed.item.order) {
        return false;
    }
    let subject = subject_of(failed);
    if subject.is_empty() {
        return true;
    }
    let turn = failed.item.turn;
    for later in transcript.range(failed.item.order + 1..=u64::MAX) {
        if later.item.turn != turn {
            break;
        }
        if later.class.fold() != Fold::Step || subject_of(later) != subject {
            continue;
        }
        let (kind, _, did_fail) = kind_of(state, later);
        if !did_fail && !failed_kind(&kind) {
            return false;
        }
    }
    true
}

/// Whether a step's own facts say it failed: its state, or a command's
/// non-zero exit.
fn failed_kind(kind: &RowKind) -> bool {
    match kind {
        RowKind::Command {
            state, exit_code, ..
        } => *state == CallPhase::Failed || exit_code.is_some_and(|code| code != 0),
        RowKind::Explore { state, .. }
        | RowKind::ToolCall { state, .. }
        | RowKind::Asked { state, .. }
        | RowKind::Child { state, .. }
        | RowKind::FileChange { state, .. } => *state == CallPhase::Failed,
        _ => false,
    }
}
