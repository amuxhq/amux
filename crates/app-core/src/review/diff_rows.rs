//! The rows of one file on the review page: its changed lines with the code
//! around them, the breaks where lines are hidden and what each offers to
//! show, and the comments under the lines they were written on.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use ui_format::changed_words::changed_words;
use ui_format::code::{LineKind, TokenKind};
use ui_format::scopes::{CodeScope, code_scopes};
use wire::{
    ReviewComment, ReviewDefinition, ReviewDefinitionKind, ReviewFileDiff, ReviewLine,
    ReviewLineKind, ReviewSide, ReviewTokenKind, review_placement,
};

use crate::review::page::{
    ReviewBreak, ReviewCodeLine, ReviewCommentAt, ReviewCommentRow, ReviewCommentState,
    ReviewContextAsk, ReviewFileHead, ReviewLines, ReviewNoLines, ReviewOutlineEntry, ReviewRow,
    ReviewRowOf, ReviewRun, ReviewWhole, ReviewWholeOf,
};

/// How many lines a break's arrows read on by, and the most it hides and
/// still only offers to show all of.
const STEP: u32 = 20;

/// The fewest lines worth hiding, as the agent's host counts when it decides
/// what the page first shows.
const NEAR: u32 = 10;

/// The longest function, type or value offered whole. A longer one is read in
/// steps, or as the file.
const MOST_WHOLE: u32 = 400;

/// What an open file's body is.
pub(crate) enum Body<'a> {
    Code(&'a CodeRows),
    Loading,
    NoLines(ReviewNoLines),
    /// Only its comments, each with its snippet: a file the view shown has
    /// no change of, or a round whose code is gone.
    CommentsOnly,
}

/// What placing files' rows reads beside each file.
pub(crate) struct Place<'a> {
    pub snapshot: &'a str,
    /// The commit the view shown compares the snapshot against.
    pub compared: &'a str,
    /// The lines that came for what was asked.
    pub context: &'a [(ReviewContextAsk, Vec<ReviewLine>)],
    pub asked: &'a [ReviewContextAsk],
    pub opened: &'a HashSet<&'a [u8]>,
}

/// The line a comment sits under.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Seat {
    /// The snapshot's line with this number.
    New(u32),
    /// The removed line with this number of the commit the view compares
    /// against.
    Removed(u32),
}

/// A file's code as the page draws it with nothing written on it: its lines
/// and the breaks between them. A comment beside them changes none, so they
/// are worked out once for a body.
pub(crate) struct CodeRows {
    rows: Vec<CodeRow>,
    scopes: Vec<CodeScope>,
}

struct CodeRow {
    row: Arc<ReviewRow>,
    holds: Holds,
}

/// What a comment finds at a row of code.
#[derive(Clone, Copy)]
enum Holds {
    Line(Seat),
    /// The snapshot's lines up to this one, left out.
    Hidden(u32),
}

/// The comments of one file seated under its lines, and the lines they
/// cover.
#[derive(Default)]
struct Seating<'a> {
    seated: Vec<(Seat, &'a ReviewComment, ReviewCommentAt)>,
    new: HashSet<u32>,
    old: HashSet<u32>,
}

impl Seating<'_> {
    /// Pushes a line, marked when a seated comment covers it, and the
    /// comments seated under it.
    fn push(
        &self,
        place: &Place,
        path: &str,
        rows: &mut Vec<Arc<ReviewRow>>,
        row: &Arc<ReviewRow>,
        seat: Seat,
    ) {
        let covered = match seat {
            Seat::New(number) => self.new.contains(&number),
            Seat::Removed(number) => self.old.contains(&number),
        };
        rows.push(match covered {
            false => row.clone(),
            true => {
                let mut row = ReviewRow::clone(row);
                if let ReviewRowOf::Line(line) = &mut row.of {
                    line.commented = true;
                }
                Arc::new(row)
            }
        });
        for (under, comment, at) in &self.seated {
            if *under == seat {
                rows.push(place.comment(path, comment, *at, false));
            }
        }
    }
}

/// A file's definitions as the snapshot holds it, asked what its lines sit
/// in.
struct Code<'a> {
    definitions: &'a [ReviewDefinition],
    scopes: &'a [CodeScope],
}

impl<'a> Code<'a> {
    /// The innermost definition holding `line`. One comes after those around
    /// it.
    fn innermost(&self, line: u32) -> Option<&'a ReviewDefinition> {
        self.definitions
            .iter()
            .rev()
            .find(|def| def.start_line <= line && line <= def.end_line)
    }

    /// The scope of `line`, as its place among the file's.
    fn scope(&self, line: u32) -> Option<u32> {
        let at = self
            .scopes
            .partition_point(|scope| scope.line <= line)
            .checked_sub(1)?;
        (!self.scopes[at].labels.is_empty()).then_some(at as u32)
    }
}

impl<'a> Place<'a> {
    /// The lines of `path` asked for, as the snapshot shown holds them.
    pub fn asked_of(&self, path: &str) -> impl Iterator<Item = &'a ReviewContextAsk> {
        self.asked
            .iter()
            .filter(move |ask| ask.path == path && ask.commit == self.snapshot)
    }

    /// The lines that came for `ask`.
    pub fn answer(&self, ask: &ReviewContextAsk) -> Option<&'a [ReviewLine]> {
        self.context
            .iter()
            .find(|(answered, _)| answered == ask)
            .map(|(_, lines)| lines.as_slice())
    }

    /// A file's rows: its head, and unless it is folded, its body.
    pub fn section(
        &self,
        mut head: ReviewFileHead,
        comments: &[&'a ReviewComment],
        body: Body<'_>,
    ) -> Vec<Arc<ReviewRow>> {
        let path = head.path.clone();
        let folded = head.folded;
        if !folded && let Body::Code(code) = body {
            head.scopes = code.scopes.clone();
        }
        let mut rows = vec![row(format!("f/{path}"), ReviewRowOf::File(head))];
        if !folded {
            self.body(&mut rows, &path, comments, body);
        }
        rows
    }

    /// Pushes an open file's rows after its head.
    fn body(
        &self,
        rows: &mut Vec<Arc<ReviewRow>>,
        path: &str,
        comments: &[&'a ReviewComment],
        body: Body<'_>,
    ) {
        let mut whole = Vec::new();
        let mut on_lines = Vec::new();
        for &comment in comments {
            match placed(comment) {
                (at @ ReviewCommentAt::Lines { start, end }, None) => {
                    on_lines.push((end, comment, at, (start..=end, false)));
                }
                // On removed lines of the commit this view compares
                // against: on those lines, on the removed side. Of any
                // other commit, the view does not show them.
                (at @ ReviewCommentAt::Lines { start, end }, Some(commit))
                    if commit == self.compared =>
                {
                    on_lines.push((end, comment, at, (start..=end, true)));
                }
                (at, _) => whole.push((comment, at)),
            }
        }
        // Comments on the file come first under its head, then outdated
        // ones.
        whole.sort_by_key(|(_, at)| *at == ReviewCommentAt::Outdated);
        for (comment, at) in whole {
            rows.push(self.comment(path, comment, at, true));
        }
        on_lines.sort_by_key(|(end, ..)| *end);
        let code = match body {
            Body::Code(code) => &code.rows[..],
            Body::Loading => {
                let path = path.to_owned();
                rows.push(row(format!("w/{path}"), ReviewRowOf::Loading { path }));
                &[]
            }
            Body::NoLines(why) => {
                let path = path.to_owned();
                rows.push(row(format!("n/{path}"), ReviewRowOf::NoLines { path, why }));
                &[]
            }
            Body::CommentsOnly => &[],
        };
        let mut seating = Seating::default();
        let mut unseated = Vec::new();
        for (end, comment, at, (lines, removed)) in on_lines {
            let (seat, covered) = match removed {
                true => (Seat::Removed(end), &mut seating.old),
                false => (Seat::New(end), &mut seating.new),
            };
            let shown = |row: &CodeRow| matches!(row.holds, Holds::Line(at) if at == seat);
            if code.iter().any(shown) {
                covered.extend(lines);
                seating.seated.push((seat, comment, at));
            } else {
                unseated.push((end, comment, at));
            }
        }
        let mut unseated = unseated.into_iter().peekable();
        for CodeRow { row, holds } in code {
            match holds {
                Holds::Line(seat) => seating.push(self, path, rows, row, *seat),
                Holds::Hidden(last) => {
                    rows.push(row.clone());
                    while let Some((_, comment, at)) = unseated.next_if(|(line, ..)| line <= last) {
                        rows.push(self.comment(path, comment, at, true));
                    }
                }
            }
        }
        for (_, comment, at) in unseated {
            rows.push(self.comment(path, comment, at, true));
        }
    }

    /// A file's lines, those opened out of its breaks among them, and the
    /// breaks that are left.
    pub fn code_rows(&self, path: &str, diff: &ReviewFileDiff) -> CodeRows {
        let mut making = CodeMaking::of(diff);
        making.make(self, path, diff, usize::MAX);
        making.made()
    }

    /// The break hiding the lines from `first` to `last` of a file of `total`
    /// lines; `delta` turns the snapshot's numbers in it into the compared
    /// commit's.
    fn hidden(
        &self,
        path: &str,
        code: &Code,
        first: u32,
        last: u32,
        total: u32,
        delta: i64,
    ) -> ReviewRow {
        let hidden = last - first + 1;
        let at_end = last == total;
        let key = |line: u32| {
            let old = u32::try_from(i64::from(line) + delta).unwrap_or(0);
            format!("l/{path}/{old}/{line}")
        };
        let (above, below) = (key(first.saturating_sub(1)), key(last + 1));
        let beside = if at_end { &above } else { &below };
        let lines = |start: u32, end: u32, hold: &String| ReviewLines {
            start,
            end,
            hold: hold.clone(),
        };
        // The code the break is read from: below it, or above at the end of
        // the file. What is around that code matters here when the break
        // hides where it starts or ends.
        let next_to = if at_end { first - 1 } else { last + 1 };
        let around = code
            .innermost(next_to)
            .filter(|def| def.start_line <= last && def.end_line >= first);
        let mut offered = ReviewBreak {
            path: path.to_owned(),
            hidden,
            scope: around
                .and(code.scope(next_to))
                .map(|at| code.scopes[at as usize].labels.clone())
                .unwrap_or_default(),
            all: None,
            whole: None,
            up: None,
            down: None,
            loading: self
                .asked_of(path)
                .any(|ask| ask.start <= last && ask.end >= first && self.answer(ask).is_none()),
        };
        if hidden <= STEP {
            offered.all = Some(lines(first, last, beside));
        } else {
            offered.whole = around.and_then(|def| {
                let count = def.end_line - def.start_line + 1;
                let of = whole_of(def.kind()).filter(|_| count <= MOST_WHOLE)?;
                Some(ReviewWhole {
                    lines: lines(def.start_line, def.end_line, beside),
                    of,
                    count,
                })
            });
            if !at_end {
                // Not past where the function the code below is in starts.
                let edge = around.map(|def| def.start_line);
                let start = (last + 1 - STEP).max(edge.unwrap_or_default());
                // Nor leaving too few lines to hide.
                let start = if start - first < NEAR { first } else { start };
                offered.up = Some(lines(start, last, &below));
            }
            if first > 1 {
                // Not past where the function the code above is in ends.
                let edge = code
                    .innermost(first - 1)
                    .map(|def| def.end_line)
                    .filter(|end| *end >= first);
                let end = (first + STEP - 1).min(edge.unwrap_or(u32::MAX));
                let end = if last - end < NEAR { last } else { end };
                offered.down = Some(lines(first, end, &above));
            }
        }
        ReviewRow {
            key: format!("b/{path}/{first}"),
            of: ReviewRowOf::Break(offered),
        }
    }

    /// The snapshot's lines that came for what was asked of one file.
    fn extra_lines(&self, path: &str) -> BTreeMap<u32, &'a ReviewLine> {
        self.asked_of(path)
            .filter_map(|ask| self.answer(ask))
            .flatten()
            .map(|line| (line.new_line, line))
            .collect()
    }

    fn comment(
        &self,
        path: &str,
        comment: &ReviewComment,
        at: ReviewCommentAt,
        with_snippet: bool,
    ) -> Arc<ReviewRow> {
        let snippet = match with_snippet {
            true => comment_code(path, comment),
            false => Vec::new(),
        };
        row(
            format!("c/{}", hex(&comment.id)),
            ReviewRowOf::Comment(ReviewCommentRow {
                id: wire::ByteKey(comment.id.clone()),
                path: path.to_owned(),
                text: comment.text.clone(),
                state: match comment.round {
                    Some(round) => ReviewCommentState::Sent { round },
                    None => ReviewCommentState::Draft,
                },
                at,
                changed_near: comment
                    .placement
                    .as_ref()
                    .is_some_and(|placement| placement.changed_near),
                scope: comment.scope.iter().map(|def| def.label.clone()).collect(),
                snippet,
                folded: at == ReviewCommentAt::Outdated
                    && !self.opened.contains(comment.id.as_slice()),
            }),
        )
    }
}

/// The code a comment was written on, as stored when it was saved; empty for
/// one on a whole file.
pub fn comment_code(path: &str, comment: &ReviewComment) -> Vec<ReviewCodeLine> {
    let lines = comment.snippet.iter();
    let texts: Vec<(LineKind, &str)> = lines
        .clone()
        .map(|line| (line_kind(line.kind()), line.text.as_str()))
        .collect();
    let lines = lines.zip(changed_words(&texts));
    lines
        .map(|(line, spans)| code_line(path, line, &spans))
        .collect()
}

/// The lines to ask for when `start` to `end` of a file are to be shown, with
/// those in `asked` on their way: wider when what would stay hidden beside
/// them is too little to be worth a break.
pub fn lines_to_show(
    diff: &ReviewFileDiff,
    asked: &[ReviewContextAsk],
    start: u32,
    end: u32,
) -> (u32, u32) {
    let mut shown: Vec<(u32, u32)> = diff
        .hunks
        .iter()
        .filter_map(|hunk| {
            let lines = || hunk.lines.iter().map(|line| line.new_line);
            Some((first_number(lines())?, lines().max()?))
        })
        .chain(
            asked
                .iter()
                .filter(|ask| ask.path == diff.path)
                .map(|ask| (ask.start, ask.end)),
        )
        .collect();
    shown.sort_unstable();
    let hidden = |line: u32| !shown.iter().any(|(from, to)| (*from..=*to).contains(&line));
    // The last line shown before `start`, and the first after `end`.
    let before = shown.iter().map(|(_, to)| *to).filter(|to| *to < start);
    let after = shown
        .iter()
        .map(|(from, _)| *from)
        .filter(|from| *from > end);
    let before = before.max().unwrap_or(0);
    let after = after.min().unwrap_or(diff.lines + 1);
    (
        match start - before - 1 {
            1..NEAR if hidden(start - 1) => before + 1,
            _ => start,
        },
        match after.saturating_sub(end + 1) {
            1..NEAR if hidden(end + 1) => after - 1,
            _ => end.min(diff.lines),
        },
    )
}

/// What opening all of a definition is called; none for one that only holds
/// others, as a module or an impl does.
fn whole_of(kind: ReviewDefinitionKind) -> Option<ReviewWholeOf> {
    use ReviewDefinitionKind as Kind;
    match kind {
        Kind::Function | Kind::Method | Kind::Constructor | Kind::Macro => {
            Some(ReviewWholeOf::Function)
        }
        Kind::Class
        | Kind::Struct
        | Kind::Enum
        | Kind::Union
        | Kind::Interface
        | Kind::TypeAlias => Some(ReviewWholeOf::Type),
        Kind::Constant | Kind::Static => Some(ReviewWholeOf::Value),
        Kind::Module | Kind::Impl | Kind::Unspecified => None,
    }
}

/// What a file's change touches, for the list of the change: the innermost
/// definitions, each with the row its change starts at.
pub(crate) fn outline(path: &str, diff: &ReviewFileDiff) -> Vec<ReviewOutlineEntry> {
    let mut making = OutlineMaking::of(diff);
    making.make(path, diff, usize::MAX);
    making.entries
}

/// A file's outline and code rows, made some at a time: a file of thousands
/// of lines is made over several steps, each short. Made at once or in
/// steps, they are the same.
pub(crate) struct FileMaking {
    outline: OutlineMaking,
    code: CodeMaking,
}

impl FileMaking {
    pub fn of(diff: &ReviewFileDiff) -> Self {
        Self {
            outline: OutlineMaking::of(diff),
            code: CodeMaking::of(diff),
        }
    }

    /// Makes about `room` more definitions and lines, and says how much room
    /// is left.
    pub fn make(&mut self, place: &Place, path: &str, diff: &ReviewFileDiff, room: usize) -> usize {
        let room = self.outline.make(path, diff, room);
        self.code.make(place, path, diff, room)
    }

    pub fn done(&self, diff: &ReviewFileDiff) -> bool {
        self.outline.next == diff.outline.len() && self.code.done()
    }

    pub fn made(self) -> (Vec<ReviewOutlineEntry>, CodeRows) {
        (self.outline.entries, self.code.made())
    }
}

struct OutlineMaking {
    changes: Changes,
    /// The definitions that hold others, which the outline leaves out.
    around: HashSet<u32>,
    /// The next of the file's touched definitions to look at.
    next: usize,
    entries: Vec<ReviewOutlineEntry>,
}

impl OutlineMaking {
    fn of(diff: &ReviewFileDiff) -> Self {
        let around = diff.outline.iter();
        let around = around.filter_map(|touched| touched.definition.as_ref()?.parent);
        Self {
            changes: Changes::of(diff),
            around: around.collect(),
            next: 0,
            entries: Vec::new(),
        }
    }

    fn make(&mut self, path: &str, diff: &ReviewFileDiff, mut room: usize) -> usize {
        let definition = |at: usize| diff.outline.get(at)?.definition.as_ref();
        while room > 0 && self.next < diff.outline.len() {
            let at = self.next;
            self.next += 1;
            room -= 1;
            if self.around.contains(&(at as u32)) {
                continue;
            }
            let Some(def) = definition(at) else {
                continue;
            };
            let mut scope = vec![def.label.clone()];
            let mut parent = def.parent;
            while let Some(around) = parent.and_then(|at| definition(at as usize))
                && scope.len() <= diff.outline.len()
            {
                scope.insert(0, around.label.clone());
                parent = around.parent;
            }
            let (word, name) = def.label.rsplit_once(' ').unwrap_or(("", &def.label));
            let touched = &diff.outline[at];
            self.entries.push(ReviewOutlineEntry {
                word: word.to_owned(),
                name: name.to_owned(),
                scope,
                added: touched.added,
                removed: touched.removed,
                gone: def.side() == ReviewSide::Compared,
                target: self.changes.first(path, def),
            });
        }
        room
    }
}

/// A file's code rows, made a stretch of lines at a time.
pub(crate) struct CodeMaking {
    /// Where every line of the snapshot sits among the file's definitions.
    scopes: Vec<CodeScope>,
    stretches: Vec<Stretch>,
    /// The stretch being made.
    next: usize,
    /// The scopes the lines made sit in, which they name by their place
    /// here: a file has many that no line shown is in.
    drawn: Vec<CodeScope>,
    placed: HashMap<u32, u32>,
    rows: Vec<CodeRow>,
}

/// The snapshot's lines from `at` to `to`, hidden or opened, and then the
/// lines of a hunk from its `line`th; `delta` turns the snapshot's numbers
/// before the hunk into the compared commit's.
struct Stretch {
    at: u32,
    to: u32,
    delta: i64,
    /// None after the last hunk.
    hunk: Option<usize>,
    line: usize,
}

impl CodeMaking {
    pub fn of(diff: &ReviewFileDiff) -> Self {
        let definitions = diff.definitions.iter();
        let scopes =
            code_scopes(definitions.map(|def| (def.start_line, def.end_line, &*def.label)));
        // The first line of the snapshot not yet drawn, and how far the
        // compared commit's numbers are from the snapshot's there.
        let (mut next, mut delta) = (1, 0);
        let mut stretches = Vec::new();
        let stretch = |at, to, delta, hunk| Stretch {
            at,
            to,
            delta,
            hunk,
            line: 0,
        };
        for (at, hunk) in diff.hunks.iter().enumerate() {
            let first = first_number(hunk.lines.iter().map(|line| line.new_line));
            let Some(first) = first else {
                // No line of the snapshot: the file is empty there.
                stretches.push(stretch(next, 0, delta, Some(at)));
                continue;
            };
            let old = first_number(hunk.lines.iter().map(|line| line.old_line));
            delta = old.map_or(0, |old| i64::from(old) - i64::from(first));
            stretches.push(stretch(next, first - 1, delta, Some(at)));
            let last = |number: fn(&ReviewLine) -> u32| hunk.lines.iter().map(number).max();
            let (old, new) = (last(|line| line.old_line), last(|line| line.new_line));
            next = new.unwrap_or(first) + 1;
            delta = i64::from(old.unwrap_or(0)) - i64::from(next - 1);
        }
        if !diff.hunks.is_empty() {
            stretches.push(stretch(next, diff.lines, delta, None));
        }
        Self {
            scopes,
            stretches,
            next: 0,
            drawn: Vec::new(),
            placed: HashMap::new(),
            rows: Vec::new(),
        }
    }

    pub fn done(&self) -> bool {
        self.next == self.stretches.len()
    }

    /// Makes about `room` more rows, and says how much room is left.
    pub fn make(
        &mut self,
        place: &Place,
        path: &str,
        diff: &ReviewFileDiff,
        mut room: usize,
    ) -> usize {
        let code = Code {
            definitions: &diff.definitions,
            scopes: &self.scopes,
        };
        let extra = place.extra_lines(path);
        let mut made = Vec::new();
        while room > 0
            && let Some(stretch) = self.stretches.get_mut(self.next)
        {
            while room > 0 && stretch.at <= stretch.to {
                let at = stretch.at;
                if let Some(line) = extra.get(&at) {
                    let mut drawn = code_line(path, line, &[]);
                    drawn.old_line = u32::try_from(i64::from(at) + stretch.delta)
                        .ok()
                        .filter(|old| *old > 0);
                    drawn.extra = true;
                    drawn.scope = code.scope(at);
                    made.push(line_row(drawn));
                    stretch.at += 1;
                } else {
                    let end = extra.range(at..=stretch.to).next();
                    let end = end.map_or(stretch.to, |(next, _)| next - 1);
                    let hidden = place.hidden(path, &code, at, end, diff.lines, stretch.delta);
                    made.push((hidden, Holds::Hidden(end)));
                    stretch.at = end + 1;
                }
                room -= 1;
            }
            let lines = stretch.hunk.map_or(&[][..], |at| &diff.hunks[at].lines[..]);
            if room == 0 && (stretch.at <= stretch.to || stretch.line < lines.len()) {
                break;
            }
            let (start, end) = (stretch.line, cut(lines, stretch.line, room));
            let chunk = &lines[start..end];
            let texts: Vec<(LineKind, &str)> = chunk
                .iter()
                .map(|line| (line_kind(line.kind()), line.text.as_str()))
                .collect();
            // A removed line sits where the next line of the snapshot does.
            let after = lines[end..].iter().find(|line| line.new_line > 0);
            let mut scope = after.and_then(|line| code.scope(line.new_line));
            let mut scopes = vec![None; chunk.len()];
            for (line, at) in chunk.iter().zip(&mut scopes).rev() {
                if line.new_line > 0 {
                    scope = code.scope(line.new_line);
                }
                *at = scope;
            }
            for ((line, spans), scope) in chunk.iter().zip(changed_words(&texts)).zip(scopes) {
                let mut drawn = code_line(path, line, &spans);
                drawn.scope = scope;
                made.push(line_row(drawn));
            }
            room = room.saturating_sub(end - start);
            stretch.line = end;
            if end == lines.len() {
                self.next += 1;
            }
        }
        self.place(made);
        room
    }

    /// Takes rows made, each line naming its scope by its place among those
    /// drawn.
    fn place(&mut self, made: Vec<(ReviewRow, Holds)>) {
        for (mut row, holds) in made {
            if let ReviewRowOf::Line(line) = &mut row.of
                && let Some(at) = &mut line.scope
            {
                *at = *self.placed.entry(*at).or_insert_with(|| {
                    self.drawn.push(self.scopes[*at as usize].clone());
                    self.drawn.len() as u32 - 1
                });
            }
            self.rows.push(CodeRow {
                row: Arc::new(row),
                holds,
            });
        }
    }

    pub fn made(self) -> CodeRows {
        CodeRows {
            rows: self.rows,
            scopes: self.drawn,
        }
    }
}

/// Where a stretch of a hunk's lines from `start` ends with about `room` of
/// them: never between the removed and the added lines of one change, which
/// are read as edits of each other.
fn cut(lines: &[ReviewLine], start: usize, room: usize) -> usize {
    let end = start.saturating_add(room).min(lines.len());
    let kind = |at: usize| line_kind(lines[at].kind());
    if end == start || end == lines.len() || kind(end - 1) == LineKind::Context {
        return end;
    }
    if kind(end) == LineKind::Context {
        return end;
    }
    // The change goes on past `end`. One that began before `start` was cut
    // there already, so it is only added or only removed.
    let first = (start..end)
        .rev()
        .take_while(|&at| kind(at) != LineKind::Context);
    let first = first.last().unwrap_or(end);
    let rest = (end..lines.len()).find(|&at| kind(at) == LineKind::Context);
    let last = rest.unwrap_or(lines.len());
    let has = |wanted| (first..last).any(|at| kind(at) == wanted);
    match has(LineKind::Removed) && has(LineKind::Added) {
        true => last,
        false => end,
    }
}

/// The changed lines of a file in order, each where it stands, to find the
/// first in each definition without reading the file again for each.
struct Changes {
    /// On the snapshot's side: an added line at twice its number, and a
    /// removed one just before the snapshot's next line; each with its
    /// numbers.
    snapshot: Vec<(i64, (u32, u32))>,
    /// Removed lines, by their number in the compared commit.
    compared: Vec<(i64, (u32, u32))>,
}

impl Changes {
    fn of(diff: &ReviewFileDiff) -> Self {
        let (mut snapshot, mut compared) = (Vec::new(), Vec::new());
        for hunk in &diff.hunks {
            // Where a removed line stood is before the snapshot's next line.
            let mut next = i64::from(hunk.new_start);
            for line in &hunk.lines {
                let numbers = (line.old_line, line.new_line);
                match line.kind() {
                    ReviewLineKind::Added => {
                        snapshot.push((2 * i64::from(line.new_line), numbers));
                    }
                    ReviewLineKind::Removed => {
                        snapshot.push((2 * next - 1, numbers));
                        compared.push((i64::from(line.old_line), numbers));
                    }
                    _ => {}
                }
                if line.new_line > 0 {
                    next = i64::from(line.new_line) + 1;
                }
            }
        }
        Self { snapshot, compared }
    }

    /// The key of the first line changed in `def`.
    fn first(&self, path: &str, def: &ReviewDefinition) -> String {
        let (start, end) = (i64::from(def.start_line), i64::from(def.end_line));
        let (lines, low, high) = match def.side() {
            ReviewSide::Compared => (&self.compared, start, end),
            _ => (&self.snapshot, 2 * start, 2 * end),
        };
        let at = lines.partition_point(|(stands, _)| *stands < low);
        match lines.get(at).filter(|(stands, _)| *stands <= high) {
            Some((_, (old, new))) => key(path, *old, *new),
            None => format!("f/{path}"),
        }
    }
}

fn first_number(numbers: impl Iterator<Item = u32>) -> Option<u32> {
    numbers.filter(|number| *number > 0).min()
}

/// Where a comment's placement puts it: on lines of the snapshot, on
/// removed lines of the commit named beside them, on its file, or outdated.
/// One with no placement sits on the lines it was written on, or on its
/// file when it was written on the whole file.
fn placed(comment: &ReviewComment) -> (ReviewCommentAt, Option<&str>) {
    let lines = |range: wire::ReviewLineRange| ReviewCommentAt::Lines {
        start: range.start,
        end: range.end.max(range.start),
    };
    match comment
        .placement
        .as_ref()
        .and_then(|placement| placement.at.as_ref())
    {
        Some(review_placement::At::Outdated(_)) => (ReviewCommentAt::Outdated, None),
        Some(review_placement::At::File(_)) => (ReviewCommentAt::File, None),
        Some(review_placement::At::Lines(range)) if range.start > 0 => (lines(*range), None),
        Some(review_placement::At::Compared(compared)) => match compared.lines {
            Some(range) if range.start > 0 => (lines(range), Some(compared.commit.as_str())),
            _ => (ReviewCommentAt::File, None),
        },
        _ => match comment.anchor.as_ref().and_then(|anchor| anchor.lines) {
            Some(range) if range.start > 0 => (lines(range), None),
            _ => (ReviewCommentAt::File, None),
        },
    }
}

fn code_line(path: &str, line: &ReviewLine, spans: &[Range<usize>]) -> ReviewCodeLine {
    let kind = line_kind(line.kind());
    ReviewCodeLine {
        path: path.to_owned(),
        kind,
        old_line: (kind != LineKind::Added && line.old_line > 0).then_some(line.old_line),
        new_line: (kind != LineKind::Removed && line.new_line > 0).then_some(line.new_line),
        text: line.text.clone(),
        runs: runs(&line.text, &line.runs, spans),
        commented: false,
        extra: false,
        scope: None,
    }
}

/// The text cut at every run's end and every changed span's edge, each
/// piece with its run's kind and whether a span covers it; neighbouring
/// pieces alike are joined. A run's length past the text, or ending inside
/// a character, is cut at the next character's start; text past the runs
/// is plain.
fn runs(text: &str, given: &[wire::ReviewRun], spans: &[Range<usize>]) -> Vec<ReviewRun> {
    if text.is_empty() {
        return Vec::new();
    }
    let boundary = |at: usize| {
        let mut at = at.min(text.len());
        while !text.is_char_boundary(at) {
            at += 1;
        }
        at
    };
    // Fast path: no changed-word spans (context lines, pure added/deleted
    // blocks — >90% of lines). Walks `given` once with zero intermediate Vecs.
    if spans.is_empty() {
        let mut out: Vec<ReviewRun> = Vec::with_capacity(given.len().max(1));
        let mut at = 0usize;
        for run in given {
            let end = boundary(at + run.len as usize);
            if end > at {
                let kind = token_kind(run.kind());
                let len = (end - at) as u32;
                match out.last_mut() {
                    Some(last) if last.kind == kind => last.len += len,
                    _ => out.push(ReviewRun {
                        len,
                        kind,
                        changed: false,
                    }),
                }
                at = end;
            }
        }
        if at < text.len() {
            let len = (text.len() - at) as u32;
            match out.last_mut() {
                Some(last) if last.kind == TokenKind::Plain => last.len += len,
                _ => out.push(ReviewRun {
                    len,
                    kind: TokenKind::Plain,
                    changed: false,
                }),
            }
        }
        return out;
    }

    let mut kinds: Vec<(usize, TokenKind)> = Vec::with_capacity(given.len() + 1);
    let mut at = 0;
    for run in given {
        let end = boundary(at + run.len as usize);
        if end > at {
            kinds.push((end, token_kind(run.kind())));
            at = end;
        }
    }
    if at < text.len() {
        kinds.push((text.len(), TokenKind::Plain));
    }
    let mut cuts: Vec<usize> = Vec::with_capacity(kinds.len() + spans.len() * 2);
    cuts.extend(kinds.iter().map(|(end, _)| *end));
    for span in spans {
        cuts.push(boundary(span.start));
        cuts.push(boundary(span.end));
    }
    cuts.sort_unstable();
    cuts.dedup();
    let mut out: Vec<ReviewRun> = Vec::with_capacity(cuts.len());
    let mut kinds = kinds.into_iter().peekable();
    let mut start = 0;
    for cut in cuts {
        if cut <= start {
            continue;
        }
        while kinds.next_if(|(end, _)| *end <= start).is_some() {}
        let kind = kinds.peek().map_or(TokenKind::Plain, |(_, kind)| *kind);
        let changed = spans
            .iter()
            .any(|span| span.start <= start && start < span.end);
        let len = (cut - start) as u32;
        match out.last_mut() {
            Some(last) if last.kind == kind && last.changed == changed => {
                last.len += len;
            }
            _ => out.push(ReviewRun { len, kind, changed }),
        }
        start = cut;
    }
    out
}

fn row(key: String, of: ReviewRowOf) -> Arc<ReviewRow> {
    Arc::new(ReviewRow { key, of })
}

/// A line's row, and where a comment on it sits.
fn line_row(line: ReviewCodeLine) -> (ReviewRow, Holds) {
    let seat = match (line.kind, line.old_line, line.new_line) {
        (LineKind::Removed, Some(number), _) => Seat::Removed(number),
        (_, _, number) => Seat::New(number.unwrap_or_default()),
    };
    let row = ReviewRow {
        key: line_key(&line),
        of: ReviewRowOf::Line(line),
    };
    (row, Holds::Line(seat))
}

fn line_key(line: &ReviewCodeLine) -> String {
    let number = |line: Option<u32>| line.unwrap_or_default();
    key(&line.path, number(line.old_line), number(line.new_line))
}

/// The key of a line's row, from its number on each side, zero on the one it
/// is not on.
pub(crate) fn key(path: &str, old: u32, new: u32) -> String {
    format!("l/{path}/{old}/{new}")
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn line_kind(kind: ReviewLineKind) -> LineKind {
    match kind {
        ReviewLineKind::Added => LineKind::Added,
        ReviewLineKind::Removed => LineKind::Removed,
        ReviewLineKind::Context | ReviewLineKind::Unspecified => LineKind::Context,
    }
}

fn token_kind(kind: ReviewTokenKind) -> TokenKind {
    match kind {
        ReviewTokenKind::Plain | ReviewTokenKind::Unspecified => TokenKind::Plain,
        ReviewTokenKind::Keyword => TokenKind::Keyword,
        ReviewTokenKind::String => TokenKind::String,
        ReviewTokenKind::Number => TokenKind::Number,
        ReviewTokenKind::Type => TokenKind::Type,
        ReviewTokenKind::Function => TokenKind::Function,
        ReviewTokenKind::Comment => TokenKind::Comment,
        ReviewTokenKind::Variable => TokenKind::Variable,
        ReviewTokenKind::Parameter => TokenKind::Parameter,
        ReviewTokenKind::Property => TokenKind::Property,
        ReviewTokenKind::Module => TokenKind::Module,
        ReviewTokenKind::Constant => TokenKind::Constant,
        ReviewTokenKind::Receiver => TokenKind::Receiver,
        ReviewTokenKind::Attribute => TokenKind::Attribute,
        ReviewTokenKind::Tag => TokenKind::Tag,
        ReviewTokenKind::Escape => TokenKind::Escape,
        ReviewTokenKind::Operator => TokenKind::Operator,
        ReviewTokenKind::Punctuation => TokenKind::Punctuation,
        ReviewTokenKind::Inserted => TokenKind::Inserted,
        ReviewTokenKind::Deleted => TokenKind::Deleted,
    }
}

#[cfg(test)]
mod tests {
    use wire::{ReviewHunk, ReviewOutlineEntry as Touched};

    use super::*;

    fn line(kind: ReviewLineKind, old: u32, new: u32, text: String) -> ReviewLine {
        ReviewLine {
            kind: kind as i32,
            old_line: old,
            new_line: new,
            text,
            runs: Vec::new(),
        }
    }

    fn context(old: u32, new: u32) -> ReviewLine {
        line(ReviewLineKind::Context, old, new, format!("line {old}"))
    }

    fn definition(label: &str, lines: (u32, u32), parent: Option<u32>) -> ReviewDefinition {
        ReviewDefinition {
            kind: ReviewDefinitionKind::Function as i32,
            label: label.into(),
            start_line: lines.0,
            end_line: lines.1,
            parent,
            ..ReviewDefinition::default()
        }
    }

    /// A file of 200 lines with thirty of them edited, which are read as
    /// edits of each other, and twenty new ones further on.
    fn changed() -> ReviewFileDiff {
        let mut edit: Vec<ReviewLine> = (47..50).map(|at| context(at, at)).collect();
        let was = (50..80).map(|at| line(ReviewLineKind::Removed, at, 0, format!("line {at}")));
        let now =
            (50..80).map(|at| line(ReviewLineKind::Added, 0, at, format!("line {at} edited")));
        edit.extend(was.chain(now).chain((80..83).map(|at| context(at, at))));
        let mut add: Vec<ReviewLine> = (148..151).map(|at| context(at, at)).collect();
        add.extend((151..171).map(|at| line(ReviewLineKind::Added, 0, at, format!("new {at}"))));
        add.extend((151..154).map(|at| context(at, at + 20)));
        let definitions = vec![
            definition("impl Store", (41, 220), None),
            definition("fn open", (45, 100), Some(0)),
            definition("fn close", (140, 190), Some(0)),
        ];
        let touched = |at: usize, added, removed| Touched {
            definition: Some(definitions[at].clone()),
            added,
            removed,
        };
        ReviewFileDiff {
            path: "store.rs".into(),
            hunks: vec![
                ReviewHunk {
                    old_start: 47,
                    new_start: 47,
                    lines: edit,
                },
                ReviewHunk {
                    old_start: 148,
                    new_start: 148,
                    lines: add,
                },
            ],
            outline: vec![touched(0, 50, 30), touched(1, 30, 30), touched(2, 20, 0)],
            definitions,
            lines: 220,
            ..ReviewFileDiff::default()
        }
    }

    #[test]
    fn a_file_made_in_steps_is_made_as_it_is_at_once() {
        let diff = changed();
        let opened = HashSet::new();
        let place = Place {
            snapshot: "s",
            compared: "b",
            context: &[],
            asked: &[],
            opened: &opened,
        };
        let whole = place.code_rows("store.rs", &diff);
        let rows = |code: &CodeRows| -> Vec<ReviewRow> {
            code.rows
                .iter()
                .map(|row| ReviewRow::clone(&row.row))
                .collect()
        };
        let drawn = rows(&whole);
        let edited = drawn.iter().filter(|row| match &row.of {
            ReviewRowOf::Line(line) => line.runs.iter().any(|run| run.changed),
            _ => false,
        });
        assert_eq!(edited.count(), 30, "the edits are read as edits");
        for room in [1, 7, 45] {
            let mut making = FileMaking::of(&diff);
            let mut steps = 0;
            while !making.done(&diff) {
                making.make(&place, "store.rs", &diff, room);
                steps += 1;
            }
            assert!(steps > 1);
            let (outline_made, code) = making.made();
            assert_eq!(outline_made, outline("store.rs", &diff));
            assert_eq!(rows(&code), drawn, "in steps of {room}");
            assert_eq!(code.scopes, whole.scopes);
        }
    }
}
