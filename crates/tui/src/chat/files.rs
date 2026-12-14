//! Looking through the files of the agent's device: the folders as a tree,
//! a search in their place, and the file being read. What is in them comes
//! from [`ui_runtime::files::Files`], which the app asks and hands what
//! moved to [`FilesPane::moved`]; this module owns where the reader is.

mod page;

use std::collections::HashMap;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Frame as Paint;
use ratatui::layout::{Position, Rect};
use ratatui::text::{Line, Span};
use ui_view::{
    FileLink, FileMarks, FilePage, FileTree, FilesDelta, FilesFound, FilesProblem, FolderRow,
    FolderRowOf, FoundFile,
};

use self::page::FileView;
use super::tool::{self, LEFT, ListAt, Place, RIGHT, Spots};
use crate::code::Runs;
use crate::editor::Editor;
use crate::markdown::LinkTo;
use crate::text::{self, push};
use crate::theme::Theme;

/// What is asked of the device's files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FilesAsk {
    /// Opens a folder of the tree, or closes it.
    Toggle(String),
    Refresh,
    /// The words searched for; none closes the search.
    Search(Option<String>),
    /// All the lines found in this file.
    Whole(String),
}

/// What a key or a click asks of the chat.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FilesAction {
    None,
    /// Back to the chat.
    Close,
    /// From full size to beside the chat, and from there to the chat.
    Back,
    Size,
    Ask(FilesAsk),
    /// Read this file, after asking again for everything shown when
    /// `refresh`.
    Read {
        link: FileLink,
        refresh: bool,
    },
    /// Open it in the app the system picks for it.
    Open {
        name: String,
        bytes: Vec<u8>,
    },
    OpenUrl(String),
    /// Put this reference in the message being written.
    Message(String),
    /// The change to this file in Review, at this line.
    /// Review, at the change to this file nearest this line; where it was
    /// left when the file is not known yet.
    Review(Option<(String, Option<u32>)>),
}

#[derive(Clone, Debug)]
enum Hit {
    Size,
    Close,
    /// A row of the list.
    Row(usize),
    /// The file's change, in Review.
    Change,
    Link(LinkTo),
}

/// One row of the list: the tree's, or what a search found.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Listed {
    Tree(usize),
    /// What the rows under it are; no key rests on it.
    Said(&'static str),
    Name(usize),
    Lately(usize),
    /// A line of a file, by both their places.
    Line(usize, usize),
    /// How many more lines of a file were found.
    More(usize),
    Problem(FilesProblem),
}

#[derive(Debug, Default)]
pub struct FilesPane {
    tree: FileTree,
    found: FilesFound,
    marks: HashMap<String, FileMarks>,
    /// The agent's device, for what is said of it.
    pub device: String,
    list: ListAt,
    /// The path the list's keys are on, so they stay there as folders open
    /// around it.
    on: Option<String>,
    /// The list has the keys, and beside the chat the file's place.
    listing: bool,
    finding: Option<Editor>,
    file: Option<FileView>,
    /// The file was opened from the chat, so leaving it closes the pane
    /// rather than going to the list.
    linked: bool,
    /// It was opened from Review, and leaving it goes back there.
    from_review: bool,
    /// The lines the reader dragged over.
    pub picked: Option<(u32, u32)>,
    stream_area: Rect,
    stream_gutters: Vec<u16>,
    spots: Spots<Hit>,
}

/// Why what was asked for can't be shown, in words.
pub(crate) fn problem_words(problem: &FilesProblem, device: &str, folder: bool) -> String {
    let device = if device.is_empty() {
        "this device"
    } else {
        device
    };
    match problem {
        FilesProblem::Offline => format!("{device} is offline."),
        FilesProblem::Gone if folder => "This folder is gone.".into(),
        FilesProblem::Gone => "This file is gone.".into(),
        FilesProblem::NotAllowed if folder => {
            format!("amux can't read this folder on {device}.")
        }
        FilesProblem::NotAllowed => format!("amux can't read this file on {device}."),
        FilesProblem::Ask => {
            format!("Allow amux on {device}'s own screen: macOS is asking.")
        }
        FilesProblem::NotAFile => "This isn't a file.".into(),
        FilesProblem::NotAFolder => "This isn't a folder.".into(),
        FilesProblem::Failed { reason } => reason.clone(),
    }
}

impl FilesPane {
    pub fn new() -> FilesPane {
        FilesPane {
            listing: true,
            ..FilesPane::default()
        }
    }

    /// What moved at the device.
    pub fn moved(&mut self, delta: FilesDelta) {
        if let Some(tree) = delta.tree {
            self.tree = tree;
            self.land();
        }
        if let Some(found) = delta.found {
            self.found = found;
        }
        for marks in delta.marks {
            if let Some(file) = &mut self.file
                && file.path() == Some(marks.path.as_str())
            {
                file.mark(&marks);
            }
            self.marks.insert(marks.path.clone(), marks);
        }
    }

    /// Puts the list's keys back on the path they were on, or were sent to
    /// before its folder was listed.
    fn land(&mut self) {
        if self.finding.is_none()
            && let Some(on) = &self.on
            && let Some(at) = self.tree.rows.iter().position(|row| row.path == *on)
            && at != self.list.row
        {
            self.list.go(at);
        }
    }

    /// Opens a file: from the chat's own words, `linked`, or from Review.
    pub fn open(&mut self, link: FileLink, linked: bool, from_review: bool) -> FilesAction {
        self.linked = linked;
        self.from_review = from_review;
        self.listing = false;
        self.picked = None;
        self.file = Some(FileView::open(link.clone()));
        FilesAction::Read {
            link,
            refresh: false,
        }
    }

    /// Whether a link from Review is open, whose path is from the top of
    /// the repository.
    pub fn from_top(&self) -> bool {
        self.from_review
    }

    /// Takes in a read, unless another file was opened since it was asked.
    pub fn read(&mut self, link: &FileLink, read: Result<FilePage, FilesProblem>) {
        let Some(file) = self.file.as_mut().filter(|file| file.link() == link) else {
            return;
        };
        let read = read.map_err(|problem| problem_words(&problem, &self.device, false));
        file.read(read);
        if let Some(path) = file.path().map(str::to_owned) {
            if let Some(marks) = self.marks.get(&path) {
                file.mark(marks);
            }
            if self.finding.is_none() {
                self.on = Some(path);
                self.land();
            }
        }
    }

    /// Whether a field has the keys and holds text, for Ctrl+C.
    pub fn editing(&self) -> bool {
        self.finding.as_ref().is_some_and(|words| !words.is_empty())
    }

    pub fn kill_field(&mut self) -> FilesAction {
        match self.finding.as_mut().is_some_and(Editor::kill_all) {
            true => self.search(),
            false => FilesAction::None,
        }
    }

    pub fn paste(&mut self, text: &str) -> FilesAction {
        match &mut self.finding {
            Some(words) => {
                words.insert_str(text::first_line(text));
                self.search()
            }
            None => FilesAction::None,
        }
    }

    fn search(&mut self) -> FilesAction {
        self.list.go(0);
        let words = self.finding.as_ref().map(|words| words.text().to_owned());
        FilesAction::Ask(FilesAsk::Search(words))
    }

    fn listed(&self) -> Vec<Listed> {
        if self.finding.is_none() {
            return (0..self.tree.rows.len()).map(Listed::Tree).collect();
        }
        let found = &self.found;
        let bare = found.words.trim().is_empty();
        let mut rows = Vec::new();
        if !found.files.is_empty() {
            rows.push(Listed::Said(match bare {
                true => "Changed by this agent",
                false => "Files",
            }));
            rows.extend((0..found.files.len()).map(Listed::Name));
        }
        if !found.lately.is_empty() {
            rows.push(Listed::Said("Opened lately"));
            rows.extend((0..found.lately.len()).map(Listed::Lately));
        }
        if !found.text.is_empty() {
            rows.push(Listed::Said("In files"));
            for (at, file) in found.text.iter().enumerate() {
                rows.extend((0..file.lines.len()).map(|line| Listed::Line(at, line)));
                if file.more > 0 {
                    rows.push(Listed::More(at));
                }
            }
        }
        if let Some(problem) = &found.problem {
            rows.push(Listed::Problem(problem.clone()));
        }
        rows
    }

    fn rests(row: &Listed) -> bool {
        !matches!(row, Listed::Said(_) | Listed::Problem(_))
    }

    /// The row the list's keys are on, the first they can rest on when they
    /// were just put at the top.
    fn row(&mut self, rows: &[Listed]) -> Option<Listed> {
        let at = self.list.row.min(rows.len().saturating_sub(1));
        let at = (at..rows.len()).find(|at| Self::rests(&rows[*at]))?;
        self.list.row = at;
        Some(rows[at].clone())
    }

    /// Does what the list's row is for.
    fn enter(&mut self, row: &Listed, folds: bool) -> FilesAction {
        let path = match row {
            Listed::Tree(at) => {
                let row = &self.tree.rows[*at];
                match row.of {
                    FolderRowOf::Folder { open } => {
                        self.on = Some(row.path.clone());
                        return match open && !folds {
                            true => FilesAction::None,
                            false => FilesAction::Ask(FilesAsk::Toggle(row.path.clone())),
                        };
                    }
                    FolderRowOf::File { .. } => row.path.clone(),
                    _ => return FilesAction::None,
                }
            }
            Listed::Name(at) => {
                let found = &self.found.files[*at];
                if found.folder {
                    let path = found.path.clone();
                    self.finding = None;
                    self.on = Some(path.clone());
                    return FilesAction::Ask(FilesAsk::Toggle(path));
                }
                found.path.clone()
            }
            Listed::Lately(at) => self.found.lately[*at].path.clone(),
            Listed::Line(at, line) => {
                let file = &self.found.text[*at];
                let link = FileLink {
                    line: Some(file.lines[*line].line),
                    ..FileLink::whole(&file.path)
                };
                return self.open(link, false, false);
            }
            Listed::More(at) => {
                let path = self.found.text[*at].path.clone();
                return FilesAction::Ask(FilesAsk::Whole(path));
            }
            Listed::Said(_) | Listed::Problem(_) => return FilesAction::None,
        };
        self.open(FileLink::whole(&path), false, false)
    }

    /// The reference to what the reader is on: the file with the lines
    /// picked or named, or the list's row.
    fn reference(&mut self, rows: &[Listed]) -> Option<String> {
        if !self.listing
            && let Some(file) = &self.file
        {
            let page = file.page()?;
            let lines = (self.picked.take())
                .or_else(|| file.selected())
                .or_else(|| file.named());
            return Some(ui_view::file_reference(
                &page.place,
                lines.map(|(first, _)| first),
                lines.map(|(_, last)| last),
            ));
        }
        let (path, line) = match self.row(rows)? {
            Listed::Tree(at) => (self.tree.rows[at].path.clone(), None),
            Listed::Name(at) => (self.found.files[at].path.clone(), None),
            Listed::Lately(at) => (self.found.lately[at].path.clone(), None),
            Listed::Line(at, line) => {
                let file = &self.found.text[at];
                (file.path.clone(), Some(file.lines[line].line))
            }
            Listed::More(at) => (self.found.text[at].path.clone(), None),
            Listed::Said(_) | Listed::Problem(_) => return None,
        };
        let place = (self.tree.repository)
            .then(|| ui_view::below(&self.tree.root, &path))
            .flatten()
            .unwrap_or(path);
        Some(ui_view::file_reference(&place, line, line))
    }

    pub fn key(&mut self, key: KeyEvent) -> FilesAction {
        let rows = self.listed();
        if self.finding.is_some() && self.listing {
            return self.finding_key(key, &rows);
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            return FilesAction::None;
        }
        match key.code {
            KeyCode::Char('q') => return FilesAction::Close,
            KeyCode::Char('f') => return FilesAction::Size,
            KeyCode::Char('/') => {
                self.listing = true;
                self.finding = Some(Editor::default());
                return self.search();
            }
            KeyCode::Char('a') => {
                return match self.reference(&rows) {
                    Some(words) => FilesAction::Message(words),
                    None => FilesAction::None,
                };
            }
            KeyCode::Char('r') => {
                let link = (self.file.as_mut())
                    .filter(|_| !self.listing)
                    .map(FileView::again);
                return match link {
                    Some(link) => FilesAction::Read {
                        link,
                        refresh: true,
                    },
                    None => FilesAction::Ask(FilesAsk::Refresh),
                };
            }
            _ => {}
        }
        match self.file.is_some() && !self.listing {
            true => self.file_key(key),
            false => self.list_key(key, &rows),
        }
    }

    fn finding_key(&mut self, key: KeyEvent, rows: &[Listed]) -> FilesAction {
        let skip = |at: usize| !Self::rests(&rows[at]);
        match key.code {
            KeyCode::Down => self.list.step(1, rows.len(), skip),
            KeyCode::Up => self.list.step(-1, rows.len(), skip),
            KeyCode::PageDown => self.list.step(self.list.page(), rows.len(), skip),
            KeyCode::PageUp => self.list.step(-self.list.page(), rows.len(), skip),
            KeyCode::Enter => {
                if let Some(row) = self.row(rows) {
                    return self.enter(&row, true);
                }
            }
            KeyCode::Esc => {
                self.finding = None;
                self.list.go(0);
                self.land();
                return FilesAction::Ask(FilesAsk::Search(None));
            }
            _ => {
                let words = self.finding.as_mut().expect("the caller looked");
                if words.key(key) {
                    return self.search();
                }
            }
        }
        FilesAction::None
    }

    fn list_key(&mut self, key: KeyEvent, rows: &[Listed]) -> FilesAction {
        let by = match key.code {
            KeyCode::Char('j') | KeyCode::Down => 1,
            KeyCode::Char('k') | KeyCode::Up => -1,
            KeyCode::PageDown | KeyCode::Char(' ') => self.list.page(),
            KeyCode::PageUp => -self.list.page(),
            KeyCode::Char('g') | KeyCode::Home => isize::MIN / 2,
            KeyCode::Char('G') | KeyCode::End => isize::MAX / 2,
            _ => 0,
        };
        if by != 0 {
            self.list.step(by, rows.len(), |at| !Self::rests(&rows[at]));
            self.on = self
                .tree
                .rows
                .get(self.list.row)
                .map(|row| row.path.clone());
            return FilesAction::None;
        }
        match key.code {
            KeyCode::Esc => return FilesAction::Back,
            KeyCode::Tab if self.file.is_some() => self.listing = false,
            KeyCode::Enter | KeyCode::Char('l') | KeyCode::Right => {
                if let Some(row) = self.row(rows) {
                    return self.enter(&row, key.code == KeyCode::Enter);
                }
            }
            KeyCode::Char('h') | KeyCode::Left => {
                let at = self.list.row;
                let Some(row) = self.tree.rows.get(at) else {
                    return FilesAction::None;
                };
                if row.of == (FolderRowOf::Folder { open: true }) {
                    self.on = Some(row.path.clone());
                    return FilesAction::Ask(FilesAsk::Toggle(row.path.clone()));
                }
                let depth = row.depth;
                let parent = self.tree.rows[..at]
                    .iter()
                    .rposition(|row| row.depth < depth);
                if let Some(parent) = parent {
                    self.list.go(parent);
                    self.on = Some(self.tree.rows[parent].path.clone());
                }
            }
            _ => {}
        }
        FilesAction::None
    }

    fn file_key(&mut self, key: KeyEvent) -> FilesAction {
        let Some(file) = &mut self.file else {
            return FilesAction::None;
        };
        match key.code {
            KeyCode::Esc if file.let_go() => {}
            KeyCode::Esc if self.from_review => return self.change(),
            KeyCode::Esc if self.linked => return FilesAction::Close,
            KeyCode::Esc | KeyCode::Char('h') | KeyCode::Left | KeyCode::Tab => {
                self.back_to_list();
            }
            KeyCode::Char('d') => return self.change(),
            KeyCode::Char('m') => file.turn(),
            KeyCode::Char('o') => {
                if let Some((name, bytes)) = file.picture() {
                    return FilesAction::Open { name, bytes };
                }
            }
            _ => file.key(key),
        }
        FilesAction::None
    }

    /// The list, on the file being read.
    fn back_to_list(&mut self) {
        self.listing = true;
        if let Some(path) = self.file.as_ref().and_then(FileView::path) {
            self.on = Some(path.to_owned());
        }
        self.land();
    }

    /// The change to the file being read, at the line being read.
    fn change(&self) -> FilesAction {
        let Some(page) = self.file.as_ref().and_then(FileView::page) else {
            return match self.from_review {
                true => FilesAction::Review(None),
                false => FilesAction::None,
            };
        };
        let changed = (self.marks.get(&page.path)).is_some_and(|marks| marks.changed.is_some());
        if !changed && !self.from_review {
            return FilesAction::None;
        }
        let line = self.file.as_ref().and_then(FileView::line_read);
        FilesAction::Review(Some((page.place.clone(), line)))
    }

    pub fn scroll_by(&mut self, over_list: bool, by: isize) {
        match &mut self.file {
            Some(file) if !over_list => file.scroll_by(by),
            _ => self.list.scroll_by(by),
        }
    }

    pub fn stream_area(&self) -> Rect {
        self.stream_area
    }

    pub fn stream_gutters(&self) -> &[u16] {
        &self.stream_gutters
    }

    /// The file's lines on the screen's rows `from..=to`.
    pub fn lines_at(&self, from: u16, to: u16) -> Option<(u32, u32)> {
        let row = |y: u16| usize::from(y.saturating_sub(self.stream_area.y));
        self.file.as_ref()?.lines_at(row(from), row(to))
    }

    pub fn click(&mut self, x: u16, y: u16) -> FilesAction {
        match self.spots.at(x, y) {
            Some(Hit::Size) => FilesAction::Size,
            Some(Hit::Close) => FilesAction::Close,
            Some(Hit::Change) => self.change(),
            Some(Hit::Link(LinkTo::Url(url))) => FilesAction::OpenUrl(url),
            Some(Hit::Link(LinkTo::File(link))) => self.open(link, false, false),
            Some(Hit::Row(at)) => {
                let rows = self.listed();
                self.listing = true;
                self.list.go(at);
                match rows.get(at) {
                    Some(row) => self.enter(&row.clone(), true),
                    None => FilesAction::None,
                }
            }
            None => {
                // The file itself was clicked: it has the keys.
                if let Some(file) = &mut self.file
                    && self.stream_area.contains(Position::new(x, y))
                {
                    self.listing = false;
                    file.point(usize::from(y - self.stream_area.y));
                }
                FilesAction::None
            }
        }
    }

    /// The keys for where the person is, the most needed first.
    pub(crate) fn hints(&self, full: bool) -> Vec<(&'static str, String)> {
        let mut keys: Vec<(&'static str, String)> = Vec::new();
        let mut add = |key, words: &str| keys.push((key, words.to_owned()));
        let size = if full { "beside the chat" } else { "full size" };
        if self.finding.is_some() && self.listing {
            add("enter", "open");
            add("↑↓", "move");
            add("esc", "back to the folders");
            return keys;
        }
        let Some(file) = self.file.as_ref().filter(|_| !self.listing) else {
            add("enter", "open");
            add("h", "fold");
            if self.file.is_some() {
                add("tab", "the file");
            }
            add("/", "find");
            add("f", size);
            add("a", "add to message");
            add("r", "refresh");
            add("esc", if full { "beside the chat" } else { "close" });
            return keys;
        };
        if file.selected().is_some() {
            add("j/k", "extend");
            add("a", "add to message");
            add("esc", "clear");
            return keys;
        }
        if self.from_review || self.linked {
            add("h", "the list");
        }
        add("/", "find");
        add("f", size);
        if file.line_read().is_some() {
            add("v", "select");
        }
        add("a", "add to message");
        add("r", "refresh");
        if let Some(turned) = file.turns() {
            add("m", turned);
        }
        if file.picture().is_some() {
            add("o", "open the picture");
        }
        if file
            .path()
            .and_then(|path| self.marks.get(path))
            .is_some_and(|marks| marks.changed.is_some())
        {
            add("d", "its change");
        }
        add(
            "esc",
            match (self.from_review, self.linked) {
                (true, _) => "back to the review",
                (_, true) => "close",
                _ => "the list",
            },
        );
        keys
    }

    pub(crate) fn draw(&mut self, paint: &mut Paint<'_>, place: Place, theme: Theme) {
        self.spots.clear();
        self.stream_area = Rect::default();
        self.stream_gutters.clear();
        let parts = place.parts(paint, self.listing, self.file.is_some(), theme);
        if let Some(part) = parts.page {
            let controls = parts.list.is_none().then_some(&place);
            self.draw_file(paint, part, controls, place.keys && !self.listing, theme);
        }
        if let Some(part) = parts.list {
            self.draw_list(paint, part, &place, theme);
        }
    }

    fn draw_file(
        &mut self,
        paint: &mut Paint<'_>,
        part: Rect,
        controls: Option<&Place>,
        keys: bool,
        theme: Theme,
    ) {
        let Some(file) = &mut self.file else {
            return;
        };
        let width = usize::from(part.width);
        let body = Rect {
            y: part.y + 3.min(part.height),
            height: part.height.saturating_sub(3),
            ..part
        };
        let shown = file.draw(width, usize::from(body.height), keys, theme);
        let end = width.saturating_sub(controls.map_or(RIGHT, Place::controls_width));
        let mut title = Line::from(Span::raw(" ".repeat(LEFT)));
        let ink = if keys { theme.bright() } else { theme.text() };
        push(&mut title, file.name(), ink, end);
        if let Some(place) = controls {
            let spots = place.controls(&mut title, width, (Hit::Size, Hit::Close), theme);
            for (columns, hit) in spots {
                self.spots.push(part, 0, columns, hit);
            }
        }
        let changed = file
            .path()
            .and_then(|path| self.marks.get(path))
            .and_then(|marks| marks.changed);
        let (under, counts) = file.under(changed, width, theme);
        if let Some(columns) = counts {
            self.spots.push(part, 1, columns, Hit::Change);
        }
        for (row, columns, link) in shown.links {
            self.spots.push(body, row, columns, Hit::Link(link));
        }
        tool::lay(paint, part, vec![title, under, Line::default()]);
        tool::lay(paint, body, shown.lines);
        self.stream_area = body;
        self.stream_gutters = shown.gutters;
    }

    fn draw_list(&mut self, paint: &mut Paint<'_>, part: Rect, place: &Place, theme: Theme) {
        let width = usize::from(part.width);
        let room = width.saturating_sub(place.controls_width());
        let keys = place.keys && (self.listing || self.file.is_none());
        let mut title = Line::from(Span::raw(" ".repeat(LEFT)));
        push(
            &mut title,
            "Files",
            if keys { theme.bright() } else { theme.text() },
            room,
        );
        let shown = match self.device.is_empty() {
            true => self.tree.shown.clone(),
            false => format!("{} on {}", self.tree.shown, self.device),
        };
        if !self.tree.shown.is_empty() && text::line_width(&title) + 12 < room {
            let left = room - text::line_width(&title) - 2;
            push(&mut title, "  ", theme.muted(), room);
            push(&mut title, text::tail(&shown, left), theme.muted(), room);
        }
        for (columns, hit) in place.controls(&mut title, width, (Hit::Size, Hit::Close), theme) {
            self.spots.push(part, 0, columns, hit);
        }
        let mut field = Line::default();
        let mut cursor = None;
        if let Some(words) = &self.finding {
            field = Line::from(Span::raw(" ".repeat(LEFT)));
            push(&mut field, "/ ", theme.muted(), width);
            if words.is_empty() {
                cursor = Some(text::line_width(&field));
                let invite = match self.tree.repository {
                    true => "Search files and text",
                    false => "Filter these folders",
                };
                push(&mut field, invite, theme.faint(), width - RIGHT);
            } else {
                let left = width.saturating_sub(LEFT + 3 + RIGHT);
                push(
                    &mut field,
                    text::tail(words.text(), left),
                    theme.bright(),
                    width,
                );
                cursor = Some(text::line_width(&field));
            }
        }
        let mut lines = vec![title, field, Line::default()];
        let rows = self.listed();
        if self.finding.is_some() {
            // Where the keys rest is settled by what there is now.
            self.row(&rows);
        }
        let height = usize::from(part.height).saturating_sub(lines.len());
        let shown = self.list.shown(rows.len(), height);
        for at in shown {
            let row = &rows[at];
            let mut line = self.list_line(row, width, theme);
            let here = at == self.list.row && Self::rests(row);
            tool::lit(&mut line, here, keys, width, theme);
            if Self::rests(row) {
                self.spots.push(part, lines.len(), (0, width), Hit::Row(at));
            }
            lines.push(line);
        }
        if rows.is_empty() {
            let words = match &self.finding {
                Some(_) if self.found.searching => "Searching…",
                Some(words) if words.is_empty() => "",
                Some(_) => "Nothing matches.",
                None => "Reading the folders…",
            };
            let mut line = Line::from(Span::raw(" ".repeat(LEFT)));
            push(&mut line, words, theme.muted(), width);
            lines.push(line);
        }
        tool::lay(paint, part, lines);
        if keys && let Some(x) = cursor {
            paint.set_cursor_position(Position::new(part.x + x as u16, part.y + 1));
        }
    }

    /// One row of the list, without the column its bar takes.
    fn list_line(&self, row: &Listed, width: usize, theme: Theme) -> Line<'static> {
        let end = width.saturating_sub(LEFT + RIGHT);
        let mut left: Runs = Vec::new();
        let mut right: Runs = Vec::new();
        match row {
            Listed::Tree(at) => {
                let row = &self.tree.rows[*at];
                (left, right) = self.tree_row(row, theme);
            }
            Listed::Said(words) => left.push(((*words).to_owned(), theme.faint())),
            Listed::Name(at) => (left, right) = found_row(&self.found.files[*at], theme),
            Listed::Lately(at) => (left, right) = found_row(&self.found.lately[*at], theme),
            Listed::Line(at, line) => {
                let file = &self.found.text[*at];
                let line = &file.lines[*line];
                let name = format!("{}:{}", file.name, line.line);
                left.push((format!("{name:<22}  "), theme.muted()));
                let mut runs = tool::found(&line.runs, theme.text(), theme);
                if let Some((first, _)) = runs.first_mut() {
                    *first = first.trim_start().to_owned();
                }
                left.extend(runs);
            }
            Listed::More(at) => {
                let file = &self.found.text[*at];
                left.push((
                    format!("{} more in {}", file.more, file.name),
                    theme.faint(),
                ));
            }
            Listed::Problem(problem) => {
                left.push((problem_words(problem, &self.device, true), theme.muted()))
            }
        }
        let right_width: usize = right.iter().map(|(words, _)| text::str_width(words)).sum();
        let room = match right_width {
            0 => end,
            wide => end.saturating_sub(wide + 1),
        };
        let mut line = Line::default();
        text::push_runs(&mut line, &left, room);
        if right_width > 0 {
            text::pad_to(&mut line, end.saturating_sub(right_width));
            text::push_runs(&mut line, &right, end);
        }
        line
    }

    fn tree_row(&self, row: &FolderRow, theme: Theme) -> (Runs, Runs) {
        let indent = "  ".repeat(row.depth as usize);
        let said = |words: String| {
            (
                vec![(format!("{indent}  {words}"), theme.faint())],
                Vec::new(),
            )
        };
        let name = match row.ignored {
            true => theme.faint(),
            false => theme.text(),
        };
        let (arrow, mark) = match &row.of {
            FolderRowOf::File { .. } | FolderRowOf::Other => ("  ", ""),
            FolderRowOf::Folder { open: true } => ("▾ ", "/"),
            FolderRowOf::Folder { open: false } => ("▸ ", "/"),
            FolderRowOf::Loading => return said("loading…".into()),
            FolderRowOf::Empty => return said("empty".into()),
            FolderRowOf::Cut => return said("more than can be listed here".into()),
            FolderRowOf::Problem { problem } => {
                return said(problem_words(problem, &self.device, true));
            }
        };
        let left = vec![
            (format!("{indent}{arrow}"), theme.muted()),
            (format!("{}{mark}", row.name), name),
        ];
        let right = match row.changed {
            Some(changed) => tool::counts(changed.added, changed.removed, theme),
            None if row.changed_inside => vec![("•".into(), theme.muted())],
            None => Vec::new(),
        };
        (left, right)
    }
}

/// A file found by name: its folders receding before it.
fn found_row(found: &FoundFile, theme: Theme) -> (Runs, Runs) {
    let mut left = tool::found(&found.name, theme.text(), theme);
    if found.folder {
        left.push(("/".into(), theme.text()));
    }
    left.push(("  ".into(), theme.muted()));
    left.extend(tool::found(&found.place, theme.muted(), theme));
    let right = found.changed.map_or_else(Vec::new, |changed| {
        tool::counts(changed.added, changed.removed, theme)
    });
    (left, right)
}
