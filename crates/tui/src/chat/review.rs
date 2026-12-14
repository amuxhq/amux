//! The review page: an agent's changes as one snapshot of its working tree
//! shows them, with the person's comments placed on their lines, and beside
//! it the map of the change, which leads to every file and function in it.
//!
//! The page is ui-view's [`ReviewPage`], composed from what the agent's
//! review last fetched and the person's own choices; this module draws its
//! rows exactly as that composition places them and owns only the cursor,
//! the range being selected, the scroll, the map, the comment editor and the
//! windows that ask before discarding drafts or starting over. Nothing here
//! does I/O: keys answer [`ReviewAction`]s, which the chat hands to the app
//! to carry out against the review, and what the review fetches comes back
//! through [`Page::update`].
//!
//! The same page shows, to read only, the round a review sent into the chat
//! closed: its whole diff, from the base commit the round was recorded with
//! to its snapshot, with the comments it sent on their lines; each comment
//! with the code stored with it when the host no longer keeps the round's
//! snapshot; or, when the agent's host no longer holds the round, the text
//! the agent read ([`Page::round`]).

mod draw;
mod map;

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Frame as Paint;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ui_view::{
    LineKind, ReviewAnchor, ReviewBreak, ReviewCommentAt, ReviewCommentRow, ReviewCommentState,
    ReviewContextAsk, ReviewFileHead, ReviewFound, ReviewHeader, ReviewLines, ReviewNotice,
    ReviewPage, ReviewPageComposer, ReviewPageState, ReviewRow, ReviewRowOf, ReviewView,
};
use wire::{ReviewEdit, ReviewFileDiff, ReviewLine, ReviewPutComment, ReviewSummary, review_edit};

use super::tool::{ListAt, Spots};
use crate::editor::Editor;
use crate::text;
use crate::theme::Theme;

/// What the page draws from, as the agent's review last fetched it.
#[derive(Clone, Debug, Default)]
pub struct Fetched {
    pub summary: Option<Arc<ReviewSummary>>,
    /// The bodies fetched for each view of the summary, by path.
    pub all: BTreeMap<String, Arc<ReviewFileDiff>>,
    pub since_last: BTreeMap<String, Arc<ReviewFileDiff>>,
    /// The answers to the page's asks for more context.
    pub context: Vec<(ReviewContextAsk, Vec<ReviewLine>)>,
}

/// What a key on the page asks of the chat.
#[derive(Clone, Debug, PartialEq)]
pub enum ReviewAction {
    None,
    /// Back to the chat; the review stays, its drafts on the agent's host.
    Close,
    /// Open the review again; `refresh` takes a new snapshot even with
    /// drafts, moving them onto it.
    Open {
        refresh: bool,
    },
    /// Make these edits at the agent's host, all or none; `reopen` opens
    /// the review afterwards, as after starting over.
    Edit {
        edits: Vec<ReviewEdit>,
        reopen: bool,
    },
    /// Read these lines out of the file's breaks.
    Context(Vec<ReviewContextAsk>),
    /// Mark this file read, or not.
    Mark {
        path: String,
        read: bool,
    },
    /// One step out: from full size to beside the chat, and from there to
    /// the chat.
    Back,
    /// Full size, or beside the chat again.
    Size,
    /// The whole file in Files, from this line.
    WholeFile {
        path: String,
        line: Option<u32>,
    },
    /// Say this on the notice line.
    Notice(&'static str),
}

/// What a window asks before it goes ahead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Confirm {
    /// Delete every draft; sent comments stay.
    Discard { drafts: u32 },
    /// Delete the review: the next look is a first look.
    StartOver,
}

/// A window asking, and the button Enter presses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Asking {
    pub what: Confirm,
    /// Enter goes ahead rather than cancelling.
    pub go: bool,
}

impl Asking {
    pub fn new(what: Confirm) -> Asking {
        Asking { what, go: true }
    }

    /// A key in the window: Some(true) goes ahead, Some(false) cancels,
    /// None keeps it open.
    pub fn key(&mut self, key: KeyEvent) -> Option<bool> {
        match key.code {
            KeyCode::Enter => return Some(self.go),
            KeyCode::Esc => return Some(false),
            KeyCode::Left => self.go = true,
            KeyCode::Right => self.go = false,
            KeyCode::Tab | KeyCode::BackTab => self.go = !self.go,
            _ => {}
        }
        None
    }

    /// The edit going ahead makes.
    pub fn edit(&self) -> ReviewEdit {
        ReviewEdit {
            of: Some(match self.what {
                Confirm::Discard { .. } => review_edit::Of::DiscardDrafts(wire::Empty {}),
                Confirm::StartOver => review_edit::Of::StartOver(wire::Empty {}),
            }),
        }
    }

    /// The window, centred over `area`.
    pub fn draw(&self, paint: &mut Paint<'_>, area: Rect, theme: Theme) {
        let (title, act, sentence, rest) = match self.what {
            Confirm::Discard { drafts } => (
                "Discard",
                "Discard",
                match drafts {
                    1 => "Discard your draft comment?".to_owned(),
                    n => format!("Discard your {n} draft comments?"),
                },
                "They go without being sent. Sent comments stay.",
            ),
            Confirm::StartOver => (
                "Start over",
                "Start over",
                "Start the review over?".to_owned(),
                "Its comments and rounds go; the next look is a first look.",
            ),
        };
        let (buttons, _) = crate::panel::buttons(
            &[(act, true), ("Cancel", false)],
            usize::from(!self.go),
            theme,
        );
        let legend = crate::panel::legend(
            &[("←→", "choose"), ("enter", "press"), ("esc", "cancel")],
            theme,
        );
        let inner = text::str_width(rest)
            .max(crate::panel::content_width(std::slice::from_ref(&legend)))
            .clamp(36, 64)
            .min(usize::from(area.width).saturating_sub(8));
        let mut rows = vec![Line::default()];
        rows.push(Line::from(Span::styled(sentence, theme.text())));
        for part in text::wrap(rest, inner.max(1)) {
            rows.push(Line::from(Span::styled(part, theme.muted())));
        }
        rows.extend([Line::default(), buttons, legend]);
        let lines = crate::panel::bordered(title, rows, inner, &[], None, theme);
        crate::panel::centre(paint, lines, area);
    }
}

/// A comment being written or edited under the row it is on.
#[derive(Debug)]
struct Composing {
    /// The row the editor opens under, by its key.
    under: String,
    anchor: wire::ReviewAnchor,
    /// The comment's id: made now for a new one.
    id: Vec<u8>,
    /// An existing draft's words are being changed.
    editing: bool,
    /// Where it goes, for its placeholder: lines, or the whole file.
    whole_file: bool,
    editor: Editor,
    /// Sent to the agent's host, its answer awaited.
    saving: bool,
    /// Why the last save did not land.
    failed: Option<String>,
}

/// A sent review's round, shown to read only.
#[derive(Debug)]
struct Round {
    /// The round's number: the chip's until the host's is read.
    number: u32,
    /// What the agent read, once the host is found to hold none of the
    /// round, or cannot be reached with none of it loaded: the page shows
    /// it in place of the round.
    gone: Option<String>,
    /// The host could not be reached, rather than holding none of it.
    unreachable: bool,
}

/// What a click on the page or its map does.
#[derive(Clone, Debug)]
enum Hit {
    Size,
    Close,
    View(ReviewView),
    /// Marks the file read, or not.
    Read(String),
    /// What Enter does on the row: folds or opens a file, opens a break.
    Open(usize),
    Row(usize),
    /// The sticky head: up to the file's own.
    Head(usize),
    /// A row of the map.
    Map(usize),
    /// A file's arrow in the map.
    Unfold(String),
}

/// The rows' places among the lines of the page, at one width.
#[derive(Debug, Default)]
struct Laid {
    width: usize,
    /// Each row's height, with the blank line above a file's head.
    heights: Vec<u16>,
    digits: usize,
}

#[derive(Debug, Default)]
pub struct Page {
    fetched: Fetched,
    /// Showing a sent round rather than the review as it stands.
    round: Option<Round>,
    state: ReviewPageState,
    page: ReviewPage,
    composer: ReviewPageComposer,
    /// The rows that are files' heads.
    heads: Vec<usize>,
    /// The row the keys are on, by index and by key, so it stays on its
    /// row as the page is composed again.
    cursor: usize,
    cursor_key: Option<String>,
    /// The file and the line it is on, for when that row goes.
    cursor_at: Option<(String, u32)>,
    /// The row to go to once the page has it: its file was folded, or is
    /// still on its way.
    wanted: Option<String>,
    /// Where a range being selected started, by key.
    mark: Option<String>,
    /// The first body line on screen, and the cursor's line counted from it:
    /// however the rows around it change, the line being read stays where it
    /// is.
    scroll: usize,
    screen: usize,
    /// The cursor was sent somewhere: the next draw puts it near the top.
    high: bool,
    laid: Option<Laid>,
    /// The body's height at the last draw, for paging.
    height: usize,
    composing: Option<Composing>,
    asking: Option<Asking>,
    /// The map has the keys, and beside the chat the page's place.
    listing: bool,
    list: ListAt,
    /// Files opened in the map to their functions; the one being read is
    /// always.
    unfolded: HashSet<String>,
    /// Words being searched for in the change, in the map's place.
    finding: Option<Editor>,
    found: ReviewFound,
    /// Where the body was last drawn, the columns of each of its rows that
    /// are a diff's gutter rather than code.
    stream_area: Rect,
    stream_gutters: Vec<u16>,
    spots: Spots<Hit>,
}

impl Page {
    pub fn new() -> Page {
        let mut page = Page::default();
        page.compose();
        page
    }

    /// The page of a review's round `number`, as a sent review's chip
    /// names it, while the round is read from the agent's host.
    pub fn round(number: u32) -> Page {
        let mut page = Page {
            round: Some(Round {
                number,
                gone: None,
                unreachable: false,
            }),
            ..Page::default()
        };
        page.compose();
        page
    }

    /// The round, as `Review::round` read it from the agent's review; when
    /// the host holds none of it, or cannot be reached and none of it was
    /// loaded, the page shows `text`, what the agent read.
    pub fn round_read(
        &mut self,
        read: Result<Option<ui_runtime::review::Round>, ui_runtime::review::ReviewError>,
        text: &str,
    ) {
        let Some(round) = &mut self.round else {
            return;
        };
        let read = match read {
            Ok(read) => read,
            Err(error) => {
                round.unreachable = ui_runtime::review::unreachable(&error);
                None
            }
        };
        match read {
            Some(read) => {
                if let Some(number) = read.summary.comments.iter().filter_map(|c| c.round).min() {
                    round.number = number;
                }
                // Every file of a past round opens, a flagged one too.
                for notice in read.state.notices {
                    if !self.state.notices.contains(&notice) {
                        self.state.notices.push(notice);
                    }
                }
                self.state.folds = read.state.folds;
                self.update(Fetched {
                    summary: Some(Arc::new(read.summary)),
                    all: read
                        .files
                        .into_iter()
                        .map(|file| (file.path.clone(), Arc::new(file)))
                        .collect(),
                    ..Fetched::default()
                });
            }
            None => {
                round.gone = Some(text.to_owned());
                self.scroll = 0;
            }
        }
    }

    /// The text the agent read, shown when the round is gone.
    fn gone(&self) -> Option<&str> {
        self.round.as_ref().and_then(|round| round.gone.as_deref())
    }

    /// The page as composed now.
    pub fn page(&self) -> &ReviewPage {
        &self.page
    }

    /// The row the keys are on.
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// The person's choices on it.
    pub fn state(&self) -> &ReviewPageState {
        &self.state
    }

    /// The review's fetches changed: compose the page again from them.
    pub fn update(&mut self, fetched: Fetched) {
        self.fetched = fetched;
        self.compose();
    }

    /// Says or stops saying something the summary does not.
    pub fn notice(&mut self, notice: ReviewNotice, shown: bool) {
        let at = self.state.notices.iter().position(|held| *held == notice);
        match (at, shown) {
            (None, true) => self.state.notices.push(notice),
            (Some(at), false) => {
                self.state.notices.remove(at);
            }
            _ => return,
        }
        self.compose();
    }

    /// The view the page shows, as composing it decided.
    pub fn view(&self) -> ReviewView {
        self.page
            .header
            .as_ref()
            .map_or(ReviewView::All, |header| header.view)
    }

    /// The files the view shown still needs the bodies of, in page order.
    pub fn to_fetch(&self) -> &[String] {
        &self.page.to_fetch
    }

    /// Every ask for more context made on the page, answered or not.
    pub fn asks(&self) -> &[ReviewContextAsk] {
        &self.state.asked
    }

    /// An ask for more lines that could not be answered: the break offers
    /// them again.
    pub fn unask(&mut self, ask: &ReviewContextAsk) {
        self.state.asked.retain(|asked| asked != ask);
        self.compose();
    }

    /// The bodies fetched for the view shown.
    fn bodies(&self) -> &BTreeMap<String, Arc<ReviewFileDiff>> {
        match self.view() {
            ReviewView::All => &self.fetched.all,
            ReviewView::SinceLast => &self.fetched.since_last,
        }
    }

    fn compose(&mut self) {
        let fetched = &self.fetched;
        self.page = self.composer.read(
            fetched.summary.as_deref(),
            |view| {
                match view {
                    ReviewView::All => &fetched.all,
                    ReviewView::SinceLast => &fetched.since_last,
                }
                .values()
                .cloned()
                .collect()
            },
            &fetched.context,
            &self.state,
        );
        let rows = &self.page.rows;
        self.heads = (rows.iter().enumerate())
            .filter(|(_, row)| matches!(row.of, ReviewRowOf::File(_)))
            .map(|(at, _)| at)
            .collect();
        self.laid = None;
        self.search();
        if let Some(wanted) = self.wanted.take() {
            match self.row_index(&wanted) {
                Some(at) => {
                    self.high = true;
                    self.set_cursor(at);
                }
                None => self.wanted = Some(wanted),
            }
        }
        let kept = self.cursor_key.as_ref().and_then(|key| self.row_index(key));
        let at = kept.or_else(|| self.nearest()).unwrap_or(0);
        self.set_cursor(at);
        if self
            .mark
            .as_ref()
            .is_some_and(|mark| self.row_index(mark).is_none())
        {
            self.mark = None;
        }
        self.reseat();
    }

    /// Keeps the comment being written on screen when the row it was under
    /// has gone, as when its file is folded or the code moved: it goes under
    /// the next line of its place, else its file's head, else the cursor.
    fn reseat(&mut self) {
        let Some(composing) = &self.composing else {
            return;
        };
        if self.row_index(&composing.under).is_some() {
            return;
        }
        let anchor = &composing.anchor;
        let at = (anchor.lines.filter(|lines| lines.end > 0))
            .and_then(|lines| self.line_of(&anchor.path, lines.end))
            .or_else(|| self.row_index(&format!("f/{}", anchor.path)))
            .unwrap_or(self.cursor);
        let under = self.page.rows.get(at).map(|row| row.key.clone());
        if let (Some(composing), Some(under)) = (&mut self.composing, under) {
            composing.under = under;
        }
    }

    /// The row nearest the one the cursor was on, which has gone: the next
    /// line of its file, else its file's head.
    fn nearest(&self) -> Option<usize> {
        let (path, line) = self.cursor_at.as_ref()?;
        self.line_of(path, *line)
            .or_else(|| self.row_index(&format!("f/{path}")))
    }

    /// The row of the first line of `path` at or after `line` of the
    /// snapshot.
    fn line_of(&self, path: &str, line: u32) -> Option<usize> {
        self.page.rows.iter().position(|row| {
            matches!(&row.of, ReviewRowOf::Line(code)
                if code.path == path && code.new_line.is_some_and(|new| new >= line))
        })
    }

    fn row_index(&self, key: &str) -> Option<usize> {
        self.page.rows.iter().position(|row| row.key == key)
    }

    /// Whether the cursor stops on a row: what a key can act on.
    fn stops(&self, at: usize) -> bool {
        (self.page.rows.get(at)).is_some_and(|row| {
            !matches!(
                row.of,
                ReviewRowOf::Loading { .. } | ReviewRowOf::NoLines { .. }
            )
        })
    }

    fn set_cursor(&mut self, at: usize) {
        self.cursor = at;
        self.cursor_key = self.page.rows.get(at).map(|row| row.key.clone());
        self.cursor_at = self.page.rows.get(at).and_then(|row| match &row.of {
            ReviewRowOf::Line(line) => Some((
                line.path.clone(),
                line.new_line.or(line.old_line).unwrap_or(0),
            )),
            ReviewRowOf::File(head) => Some((head.path.clone(), 0)),
            ReviewRowOf::Break(gap) => Some((gap.path.clone(), 0)),
            ReviewRowOf::Comment(comment) => Some((comment.path.clone(), 0)),
            _ => None,
        });
    }

    /// Goes to a row, which the next draw puts near the top.
    fn go(&mut self, at: usize) {
        self.mark = None;
        self.high = true;
        self.set_cursor(at);
    }

    /// Goes to the row `key` names in the file at `path`, opening the file
    /// when it is folded.
    fn go_to(&mut self, path: &str, key: String) {
        self.mark = None;
        if self.file(path).is_some_and(|head| head.folded) {
            self.state.folds.insert(path.to_owned(), false);
            self.compose();
        }
        match self.row_index(&key) {
            Some(at) => self.go(at),
            None => {
                if let Some(head) = self.row_index(&format!("f/{path}")) {
                    self.go(head);
                }
                self.wanted = Some(key);
            }
        }
    }

    /// Moves the cursor `by` stops; over the text of a gone round, scrolls
    /// it `by` lines.
    fn step(&mut self, by: isize) {
        if self.gone().is_some() {
            self.scroll = self.scroll.saturating_add_signed(by);
            return;
        }
        let mut at = self.cursor;
        let mut left = by.unsigned_abs();
        while left > 0 {
            // A range passes over the comments among its lines.
            let stops = |at: &usize| {
                let comment = matches!(self.page.rows[*at].of, ReviewRowOf::Comment(_));
                self.stops(*at) && !(comment && self.mark.is_some())
            };
            let next = if by > 0 {
                (at + 1..self.page.rows.len()).find(stops)
            } else {
                (0..at).rev().find(stops)
            };
            let Some(next) = next else { break };
            // A range stays on the lines of one file.
            if self.mark.is_some() && !self.same_run(at, next) {
                break;
            }
            at = next;
            left -= 1;
        }
        self.set_cursor(at);
    }

    /// Whether two rows are both lines of code of one file, with nothing
    /// hidden between them.
    fn same_run(&self, a: usize, b: usize) -> bool {
        let path = |at: usize| match self.page.rows.get(at).map(|row| &row.of) {
            Some(ReviewRowOf::Line(line)) => Some(&line.path),
            _ => None,
        };
        let between = a.min(b) + 1..a.max(b);
        path(a).is_some()
            && path(a) == path(b)
            && !between
                .into_iter()
                .any(|at| matches!(self.page.rows[at].of, ReviewRowOf::Break(_)))
    }

    /// Goes to the next or previous of the rows `starts` picks.
    fn jump(&mut self, forward: bool, starts: impl Fn(&[ReviewRow], usize) -> bool) -> bool {
        let rows = &self.page.rows;
        let found = if forward {
            (self.cursor + 1..rows.len()).find(|at| starts(rows, *at))
        } else {
            (0..self.cursor.min(rows.len()))
                .rev()
                .find(|at| starts(rows, *at))
        };
        self.mark = None;
        if let Some(at) = found {
            self.set_cursor(at);
        }
        found.is_some()
    }

    /// The selected rows, first and last: the range being selected, or the
    /// cursor's row.
    fn selected(&self) -> (usize, usize) {
        let mark = self
            .mark
            .as_ref()
            .and_then(|key| self.row_index(key))
            .unwrap_or(self.cursor);
        (mark.min(self.cursor), mark.max(self.cursor))
    }

    fn header(&self) -> Option<&ReviewHeader> {
        self.page.header.as_ref()
    }

    fn row(&self) -> Option<&ReviewRow> {
        self.page.rows.get(self.cursor)
    }

    fn files(&self) -> impl DoubleEndedIterator<Item = &ReviewFileHead> {
        self.heads
            .iter()
            .filter_map(|at| match &self.page.rows.get(*at)?.of {
                ReviewRowOf::File(head) => Some(head),
                _ => None,
            })
    }

    fn file(&self, path: &str) -> Option<&ReviewFileHead> {
        self.files().find(|head| head.path == path)
    }

    /// The head of the file a row is in: its row and what it says.
    fn head_of(&self, at: usize) -> Option<(usize, &ReviewFileHead)> {
        let head = *self.heads.get(
            self.heads
                .partition_point(|head| *head <= at)
                .checked_sub(1)?,
        )?;
        match &self.page.rows.get(head)?.of {
            ReviewRowOf::File(of) => Some((head, of)),
            _ => None,
        }
    }

    /// The path of the file the cursor is in.
    fn here(&self) -> Option<&str> {
        self.head_of(self.cursor)
            .map(|(_, head)| head.path.as_str())
    }

    /// The line of the snapshot the cursor is at.
    fn line_here(&self) -> Option<u32> {
        let (from, _) = self.head_of(self.cursor)?;
        let line = |at: usize| match &self.page.rows.get(at)?.of {
            ReviewRowOf::Line(line) => line.new_line,
            _ => None,
        };
        let end = self.heads.iter().find(|at| **at > from);
        let end = end.copied().unwrap_or(self.page.rows.len());
        (self.cursor..end)
            .chain((from..self.cursor).rev())
            .find_map(line)
    }

    /// The field with the keys, when one is open: the comment being written,
    /// or the words searched for.
    fn field(&mut self) -> Option<&mut Editor> {
        match &mut self.composing {
            Some(composing) => Some(&mut composing.editor),
            None => self.finding.as_mut(),
        }
    }

    /// Whether a field has the keys and holds text, for Ctrl+C.
    pub fn editing(&self) -> bool {
        match &self.composing {
            Some(composing) => !composing.editor.is_empty(),
            None => self.finding.as_ref().is_some_and(|words| !words.is_empty()),
        }
    }

    /// Ctrl+C in a field clears it as a kill.
    pub fn kill_field(&mut self) -> bool {
        let killed = self.field().is_some_and(Editor::kill_all);
        self.search();
        killed
    }

    /// A bracketed paste types into the field with the keys.
    pub fn paste(&mut self, text: &str) {
        if self
            .composing
            .as_ref()
            .is_some_and(|composing| composing.saving)
        {
            return;
        }
        if let Some(field) = self.field() {
            field.insert_str(text);
            self.search();
        }
    }

    /// Searches the change for the words typed.
    fn search(&mut self) {
        self.found = match &self.finding {
            Some(words) => {
                let words = words.text().to_owned();
                let files = self.bodies().values().map(Arc::as_ref);
                self.composer.find(&words, files)
            }
            None => ReviewFound::default(),
        };
    }

    /// The answer to an edit of `comments`: one being saved closes, or stays
    /// open with its words and why it did not land.
    pub fn edited(&mut self, comments: &[Vec<u8>], result: Result<(), String>) {
        let saving = self.composing.as_mut();
        let Some(composing) = saving.filter(|c| c.saving && comments.contains(&c.id)) else {
            return;
        };
        match result {
            Ok(()) => self.composing = None,
            Err(why) => {
                composing.saving = false;
                composing.failed = Some(why);
            }
        }
    }

    /// Takes the cursor to the file at `path`, when the page lists it: to
    /// the line of the snapshot named, or the next one shown after it, and
    /// otherwise to its head. A file not changed since the last review is
    /// among all the changes.
    pub fn show_file(&mut self, path: &str, line: Option<u32>) {
        self.listing = false;
        self.finding = None;
        if !self.file(path).is_some_and(|head| head.changed_since_last) {
            self.show_view(ReviewView::All);
        }
        if line.is_some() && self.file(path).is_some_and(|head| head.folded) {
            self.state.folds.insert(path.to_owned(), false);
            self.compose();
        }
        let at = line
            .and_then(|line| self.line_of(path, line))
            .or_else(|| self.row_index(&format!("f/{path}")));
        match at {
            Some(at) => self.go(at),
            None => self.wanted = Some(format!("f/{path}")),
        }
    }

    /// The wheel: the page or the map under the pointer moves, and the
    /// cursor only to stay on screen.
    pub fn scroll_by(&mut self, over_list: bool, by: isize) {
        if over_list {
            self.list.scroll_by(by);
            return;
        }
        if self.gone().is_some() {
            return self.step(by);
        }
        if self.composing.is_some() || self.height == 0 {
            return;
        }
        let Some(starts) = self.laid.as_ref().map(Laid::starts) else {
            return;
        };
        let last = starts.last().copied().unwrap_or(0);
        let most = last.saturating_sub(self.height);
        self.scroll = self.scroll.saturating_add_signed(by).min(most);
        // The file's head covers the first line on screen.
        let (top, end) = (self.scroll + 1, self.scroll + self.height);
        let first = |at: usize| starts[at + 1] - self.lines_of_row(at);
        if first(self.cursor) < top {
            let next =
                (self.cursor..self.page.rows.len()).find(|at| first(*at) >= top && self.stops(*at));
            if let Some(at) = next {
                self.set_cursor(at);
            }
        } else if starts[self.cursor + 1] > end {
            let before = (0..self.cursor)
                .rev()
                .find(|at| starts[at + 1] <= end && self.stops(*at));
            if let Some(at) = before {
                self.set_cursor(at);
            }
        }
    }

    /// How many lines a row itself takes, without the blank above a head.
    fn lines_of_row(&self, at: usize) -> usize {
        let blank = usize::from(at > 0 && self.heads.binary_search(&at).is_ok());
        let laid = self.laid.as_ref();
        usize::from(
            laid.and_then(|laid| laid.heights.get(at).copied())
                .unwrap_or(0),
        )
        .saturating_sub(blank)
    }

    /// Where a drag selects text.
    pub fn stream_area(&self) -> Rect {
        self.stream_area
    }

    /// The columns of each of the body's rows on screen that are not code.
    pub fn stream_gutters(&self) -> &[u16] {
        &self.stream_gutters
    }

    /// A click on the page or its map.
    pub fn click(&mut self, x: u16, y: u16) -> ReviewAction {
        if self.asking.is_some() || self.composing.is_some() {
            return ReviewAction::None;
        }
        let Some(hit) = self.spots.at(x, y) else {
            return ReviewAction::None;
        };
        match hit {
            Hit::Size => return ReviewAction::Size,
            Hit::Close => return ReviewAction::Close,
            Hit::View(view) => self.show_view(view),
            Hit::Read(path) => return self.mark_read(&path),
            Hit::Row(at) => {
                self.listing = false;
                self.mark = None;
                self.set_cursor(at);
            }
            Hit::Open(at) => {
                self.listing = false;
                self.mark = None;
                self.set_cursor(at);
                return self.enter();
            }
            Hit::Head(at) => self.go(at),
            Hit::Unfold(path) => self.unfold(&path),
            Hit::Map(at) => {
                self.list.go(at);
                self.map_enter();
            }
        }
        ReviewAction::None
    }

    /// Asks before discarding the drafts, when there are any.
    pub fn ask_discard(&mut self) -> bool {
        let drafts = self.header().map_or(0, |header| header.drafts);
        if drafts == 0 {
            return false;
        }
        self.asking = Some(Asking::new(Confirm::Discard { drafts }));
        true
    }

    pub fn key(&mut self, key: KeyEvent) -> ReviewAction {
        if let Some(mut asking) = self.asking.take() {
            return match asking.key(key) {
                Some(true) => ReviewAction::Edit {
                    edits: vec![asking.edit()],
                    reopen: asking.what == Confirm::StartOver,
                },
                Some(false) => ReviewAction::None,
                None => {
                    self.asking = Some(asking);
                    ReviewAction::None
                }
            };
        }
        if self.composing.is_some() {
            return self.composing_key(key);
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && !(self.listing && self.finding.is_some()) {
            return ReviewAction::None;
        }
        if self.listing {
            return self.map_key(key);
        }
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let page = self.height.saturating_sub(3).max(1) as isize;
        match key.code {
            KeyCode::Esc if self.mark.is_some() => self.mark = None,
            KeyCode::Esc => return ReviewAction::Back,
            KeyCode::Char('q') => return ReviewAction::Close,
            KeyCode::Char('f') => return ReviewAction::Size,
            KeyCode::Down | KeyCode::Up if shift && self.round.is_none() => {
                if self.mark.is_none() && self.on_line() {
                    self.mark = self.cursor_key.clone();
                }
                self.step(if key.code == KeyCode::Down { 1 } else { -1 });
            }
            KeyCode::Char('j') | KeyCode::Down => self.step(1),
            KeyCode::Char('k') | KeyCode::Up => self.step(-1),
            KeyCode::PageDown | KeyCode::Char(' ') => self.step(page),
            KeyCode::PageUp => self.step(-page),
            KeyCode::Char('g') | KeyCode::Home => self.step(isize::MIN / 2),
            KeyCode::Char('G') | KeyCode::End => self.step(isize::MAX / 2),
            KeyCode::Char(c @ ('J' | 'K')) => {
                self.jump(c == 'J', starts_change);
            }
            KeyCode::Char(c @ (']' | '[')) => {
                let head =
                    |rows: &[ReviewRow], at: usize| matches!(rows[at].of, ReviewRowOf::File(_));
                self.high = self.jump(c == ']', head);
            }
            KeyCode::Enter => return self.enter(),
            _ if self.gone().is_some() => {}
            KeyCode::Char('h') | KeyCode::Tab => self.open_map(false),
            KeyCode::Char('/') => self.open_map(true),
            KeyCode::Char('+' | '=') => return self.open_break(true),
            KeyCode::Char('-') => self.only_changes(),
            KeyCode::Char('s') => return self.switch_view(),
            KeyCode::Char('o') => {
                if let Some(path) = self.here() {
                    return ReviewAction::WholeFile {
                        path: path.to_owned(),
                        line: self.line_here(),
                    };
                }
            }
            // A sent round is read and changes nothing.
            _ if self.round.is_some() => {}
            KeyCode::Char('r') => return ReviewAction::Open { refresh: true },
            KeyCode::Char('D') => {
                if !self.ask_discard() {
                    return ReviewAction::Notice("no drafts to discard");
                }
            }
            KeyCode::Char('S') if self.header().is_some_and(|header| header.start_over) => {
                self.asking = Some(Asking::new(Confirm::StartOver));
            }
            KeyCode::Char('v') => {
                self.mark = match self.mark {
                    None if self.on_line() => self.cursor_key.clone(),
                    _ => None,
                };
            }
            KeyCode::Char('x') => {
                if let Some(path) = self.here().map(str::to_owned) {
                    return self.mark_read(&path);
                }
            }
            KeyCode::Char('c') => return self.compose_new(),
            KeyCode::Char('d') => return self.delete(),
            // The drafts are on the composer, where the message is written.
            KeyCode::Char('w') if self.header().is_some_and(|header| header.drafts > 0) => {
                return ReviewAction::Close;
            }
            _ => {}
        }
        ReviewAction::None
    }

    fn on_line(&self) -> bool {
        matches!(self.row().map(|row| &row.of), Some(ReviewRowOf::Line(_)))
    }

    /// `s`: the other view, where there are two.
    fn switch_view(&mut self) -> ReviewAction {
        let Some(header) = self.header() else {
            return ReviewAction::None;
        };
        if header.views.len() < 2 {
            return ReviewAction::Notice("since your last review shows once a review is sent");
        }
        self.show_view(match header.view {
            ReviewView::All => ReviewView::SinceLast,
            ReviewView::SinceLast => ReviewView::All,
        });
        ReviewAction::None
    }

    fn show_view(&mut self, view: ReviewView) {
        if self.view() == view {
            return;
        }
        self.state.view = Some(view);
        self.mark = None;
        self.cursor_key = None;
        self.cursor_at = None;
        self.high = true;
        self.compose();
    }

    /// Marks a file read, which folds it, and goes on to the next one that
    /// is not; or takes its mark away.
    fn mark_read(&mut self, path: &str) -> ReviewAction {
        let Some(head) = self.file(path).filter(|_| self.round.is_none()) else {
            return ReviewAction::None;
        };
        if !head.in_change {
            return ReviewAction::Notice("this file is no longer part of the change");
        }
        let read = !head.read;
        // It folds or opens with its mark, whatever was done to it before.
        self.state.folds.remove(path);
        if read {
            let order: Vec<(&str, bool)> = self
                .files()
                .map(|head| (head.path.as_str(), head.in_change && !head.read))
                .collect();
            let at = order
                .iter()
                .position(|(each, _)| *each == path)
                .unwrap_or(0);
            let next = (order.iter().skip(at + 1))
                .chain(order.iter().take(at))
                .find(|(_, unread)| *unread)
                .map(|(each, _)| (*each).to_owned());
            let to = next.unwrap_or_else(|| path.to_owned());
            if let Some(at) = self.row_index(&format!("f/{to}")) {
                self.go(at);
            }
            if self.listing {
                self.map_to_here();
            }
        }
        ReviewAction::Mark {
            path: path.to_owned(),
            read,
        }
    }

    /// Folds a file, or opens it.
    fn fold(&mut self, head: &ReviewFileHead) {
        self.state.folds.insert(head.path.clone(), !head.folded);
        self.compose();
    }

    /// Enter does what the row under the cursor is for.
    fn enter(&mut self) -> ReviewAction {
        match self.row().map(|row| row.of.clone()) {
            Some(ReviewRowOf::File(head)) => {
                self.fold(&head);
                ReviewAction::None
            }
            Some(ReviewRowOf::Comment(comment)) => {
                if comment.folded || comment.at == ReviewCommentAt::Outdated {
                    self.state.toggle_comment(&comment.id);
                    self.compose();
                    return ReviewAction::None;
                }
                match comment.state {
                    _ if self.round.is_some() => ReviewAction::None,
                    ReviewCommentState::Draft => self.compose_edit(&comment),
                    ReviewCommentState::Sent { .. } => {
                        ReviewAction::Notice("a sent comment stays as it was sent; d deletes it")
                    }
                }
            }
            Some(ReviewRowOf::Break(_)) => self.open_break(false),
            _ if self.round.is_some() => ReviewAction::None,
            _ => self.compose_new(),
        }
    }

    /// Shows lines out of the break under the cursor: what it offers first,
    /// or `few` of them from both its ends. The cursor goes to the code
    /// beside it, which stays where it is on screen.
    fn open_break(&mut self, few: bool) -> ReviewAction {
        let Some(ReviewRowOf::Break(gap)) = self.row().map(|row| &row.of) else {
            return ReviewAction::None;
        };
        if gap.loading {
            return ReviewAction::None;
        }
        let path = gap.path.clone();
        let wanted: Vec<ReviewLines> = if few && gap.all.is_none() {
            gap.up.iter().chain(&gap.down).cloned().collect()
        } else {
            offer(gap)
                .map(|(lines, _)| lines.clone())
                .into_iter()
                .collect()
        };
        let Some(hold) = wanted.first().map(|lines| lines.hold.clone()) else {
            return ReviewAction::None;
        };
        let Some(snapshot) = self.header().map(|header| header.snapshot.clone()) else {
            return ReviewAction::None;
        };
        let Some(diff) = self.bodies().get(&path).cloned() else {
            return ReviewAction::None;
        };
        let mut asks = Vec::new();
        for lines in wanted {
            let (start, end) =
                ui_view::lines_to_show(&diff, &self.state.asked, lines.start, lines.end);
            let ask = ReviewContextAsk {
                path: path.clone(),
                commit: snapshot.clone(),
                start,
                end,
            };
            if !self.state.asked.contains(&ask) {
                self.state.asked.push(ask.clone());
                asks.push(ask);
            }
        }
        if let Some(at) = self.row_index(&hold) {
            let (from, to) = (self.cursor, at);
            self.screen = self.screen_line(from, to);
            self.set_cursor(at);
        }
        self.compose();
        ReviewAction::Context(asks)
    }

    /// Where the row `to` is on screen, the cursor's being known.
    fn screen_line(&self, from: usize, to: usize) -> usize {
        let Some(starts) = self.laid.as_ref().map(Laid::starts) else {
            return self.screen;
        };
        let first = |at: usize| starts[at + 1] - self.lines_of_row(at);
        (self.screen + first(to)).saturating_sub(first(from))
    }

    /// `-`: the file's changes alone again, the line being read kept.
    fn only_changes(&mut self) {
        let Some(path) = self.here().map(str::to_owned) else {
            return;
        };
        let before = self.state.asked.len();
        self.state.asked.retain(|ask| ask.path != path);
        if self.state.asked.len() != before {
            self.compose();
        }
    }

    /// `c`: a comment on the selected lines, or on the whole file from its
    /// head alone.
    fn compose_new(&mut self) -> ReviewAction {
        let (from, to) = self.selected();
        let Some(anchor) = ui_view::anchor(&self.page, from, to) else {
            return ReviewAction::Notice("a comment goes on lines, or on a file from its heading");
        };
        let under = self.page.rows[to].key.clone();
        self.composing = Some(Composing {
            under,
            whole_file: anchor.start == 0,
            anchor: ReviewAnchor::to_wire(&anchor),
            id: ui_runtime::inputs::input_id(),
            editing: false,
            editor: Editor::default(),
            saving: false,
            failed: None,
        });
        self.mark = None;
        ReviewAction::None
    }

    /// Enter on a draft: its words, to change.
    fn compose_edit(&mut self, comment: &ReviewCommentRow) -> ReviewAction {
        let Some(anchor) = self
            .fetched
            .summary
            .as_ref()
            .and_then(|summary| summary.comments.iter().find(|held| held.id == comment.id))
            .and_then(|held| held.anchor.clone())
        else {
            return ReviewAction::None;
        };
        let mut editor = Editor::default();
        editor.set(&comment.text, Vec::new());
        self.composing = Some(Composing {
            under: format!("c/{}", hex(&comment.id)),
            whole_file: comment.at == ReviewCommentAt::File,
            anchor,
            id: comment.id.0.clone(),
            editing: true,
            editor,
            saving: false,
            failed: None,
        });
        ReviewAction::None
    }

    /// `d` on a comment deletes it: a draft goes; a sent one leaves the
    /// page, and the chat still holds it.
    fn delete(&mut self) -> ReviewAction {
        let Some(ReviewRowOf::Comment(comment)) = self.row().map(|row| &row.of) else {
            return ReviewAction::Notice("d deletes the comment the cursor is on");
        };
        ReviewAction::Edit {
            edits: vec![ReviewEdit {
                of: Some(review_edit::Of::Delete(comment.id.0.clone())),
            }],
            reopen: false,
        }
    }

    fn composing_key(&mut self, key: KeyEvent) -> ReviewAction {
        let Some(composing) = &mut self.composing else {
            return ReviewAction::None;
        };
        if key.code == KeyCode::Esc {
            self.composing = None;
            return ReviewAction::None;
        }
        if composing.saving {
            return ReviewAction::None;
        }
        if key.code == KeyCode::Enter && !key.modifiers.contains(KeyModifiers::SHIFT) {
            let words = composing.editor.text().trim().to_owned();
            let edit = match (composing.editing, words.is_empty()) {
                (false, true) => {
                    self.composing = None;
                    return ReviewAction::None;
                }
                (true, true) => review_edit::Of::Delete(composing.id.clone()),
                (_, false) => review_edit::Of::Put(ReviewPutComment {
                    id: composing.id.clone(),
                    anchor: Some(composing.anchor.clone()),
                    text: words,
                }),
            };
            composing.saving = true;
            composing.failed = None;
            return ReviewAction::Edit {
                edits: vec![ReviewEdit { of: Some(edit) }],
                reopen: false,
            };
        }
        composing.editor.key(key);
        ReviewAction::None
    }
}

impl Laid {
    /// The line each row starts at, and the end of the last.
    fn starts(&self) -> Vec<usize> {
        let mut at = 0;
        std::iter::once(0)
            .chain(self.heights.iter().map(|height| {
                at += usize::from(*height);
                at
            }))
            .collect()
    }
}

/// Whether a row is the first of lines changed together.
fn starts_change(rows: &[ReviewRow], at: usize) -> bool {
    let changed = |at: usize| matches!(&rows[at].of, ReviewRowOf::Line(line) if line.kind != LineKind::Context);
    // Comments sit among the lines they are on.
    let before = (0..at)
        .rev()
        .find(|at| !matches!(rows[*at].of, ReviewRowOf::Comment(_)));
    changed(at) && !before.is_some_and(changed)
}

/// What Enter opens of a break, and what that is called.
fn offer(gap: &ReviewBreak) -> Option<(&ReviewLines, String)> {
    use ui_view::ReviewWholeOf;
    if let Some(all) = &gap.all {
        return Some((all, format!("show {}", counted(gap.hidden, "line"))));
    }
    if let Some(whole) = &gap.whole {
        let of = match whole.of {
            ReviewWholeOf::Function => "function",
            ReviewWholeOf::Type => "type",
            ReviewWholeOf::Value => "value",
        };
        return Some((&whole.lines, format!("whole {of}, {} lines", whole.count)));
    }
    let lines = gap.up.as_ref().or(gap.down.as_ref())?;
    let count = lines.end - lines.start + 1;
    let words = match count == gap.hidden {
        true => format!("show {count} lines"),
        false => format!("{count} more"),
    };
    Some((lines, words))
}

/// "1 file", "3 files".
fn counted(count: u32, noun: &str) -> String {
    match count {
        1 => format!("1 {noun}"),
        n => format!("{} {noun}s", text::thousands(n as usize)),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
