//! An agent's files beside its chat: the tree of its folder, a search of
//! it, and a file opened from either, as the core holds them, scrolled
//! here.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use app_core::files::{
    FileAct, FileContent, FileShows, FileView, FilesAct, FilesOf, FilesPane, FindAct, Finder,
    Listing,
};
use app_core::kit::ChatId;
use app_core::{Act, FieldId, FilesProblem, FolderRowOf, MarkedLines, Tool};
use app_term::TermIntent;
use ratatui::Frame as Paint;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ui_format::{FileLink, FoundRun};
use wire::ByteKey;

use super::doc::{Doc, MARGIN};
use super::{Click, Face, Job, Spot};
use crate::code::Runs;
use crate::text;
use crate::theme::Theme;

/// What the face keeps of files: their contents as read from the core,
/// coloured once, where each list and file is scrolled, and keyboard
/// navigation over tree rows and search results.
#[derive(Debug, Default)]
pub(crate) struct FilesFace {
    contents: HashMap<ByteKey, Held>,
    /// The file the last frame drew without its colours.
    wanted: Option<ByteKey>,
    /// A file is being coloured.
    colouring: bool,
    tops: BTreeMap<(FilesOf, Tool), usize>,
    nav: BTreeMap<(FilesOf, Tool), Nav>,
    /// Files already scrolled to their initial `opens_at` line.
    opened_at: HashSet<(FilesOf, u64)>,
    /// Doc line indices of matches in an open file's search.
    file_matches: BTreeMap<(FilesOf, u64), FileMatches>,
}

#[derive(Debug, Default)]
struct Nav {
    searching: bool,
    items: Vec<(usize, TermIntent)>,
    walk: Option<usize>,
    moved: bool,
}

#[derive(Debug, Default)]
struct FileMatches {
    query: String,
    lines: Vec<usize>,
    next: usize,
}

#[derive(Debug)]
struct Held {
    content: Arc<FileContent>,
    /// Its lines, coloured away from the thread the person waits for: a
    /// large file takes far longer than a frame.
    runs: Option<Vec<Runs>>,
}

impl FilesFace {
    /// Keeps the contents of the files open on `screen`, read through
    /// `read` once each, and lets go of the rest.
    pub(crate) fn hold(
        &mut self,
        panes: &BTreeMap<FilesOf, FilesPane>,
        read: impl Fn(&ByteKey) -> Option<Arc<FileContent>>,
    ) {
        let open: Vec<&ByteKey> = panes
            .values()
            .flat_map(|pane| &pane.open)
            .filter_map(|file| match &file.shows {
                FileShows::Lines(key) | FileShows::Prose(key) => Some(key),
                _ => None,
            })
            .collect();
        self.contents.retain(|key, _| open.contains(&key));
        let open_ids: HashSet<(FilesOf, u64)> = panes
            .iter()
            .flat_map(|(of, pane)| pane.open.iter().map(move |file| (of.clone(), file.id)))
            .collect();
        self.opened_at.retain(|id| open_ids.contains(id));
        self.file_matches.retain(|id, _| open_ids.contains(id));
        for key in open {
            if !self.contents.contains_key(key)
                && let Some(content) = read(key)
            {
                self.contents.insert(
                    key.clone(),
                    Held {
                        content,
                        runs: None,
                    },
                );
            }
        }
    }

    /// The file the last frame drew, to colour, once no other is being
    /// coloured. Files opened one after another so take one thread between
    /// them, and one closed before its turn is never coloured.
    pub(crate) fn job(&mut self, theme: Theme) -> Option<Job> {
        let key = self.wanted.take().filter(|_| !self.colouring)?;
        let content = self.contents.get(&key)?.content.clone();
        self.colouring = true;
        Some(Job::Code(key, content, theme))
    }

    /// A file's lines are coloured, unless it closed meanwhile.
    pub(crate) fn made(&mut self, key: &ByteKey, runs: Vec<Runs>) {
        self.colouring = false;
        if let Some(held) = self.contents.get_mut(key) {
            held.runs = Some(runs);
        }
    }

    pub(crate) fn scroll(&mut self, of: &FilesOf, tool: &Tool, delta: isize) {
        let top = self.tops.entry((of.clone(), tool.clone())).or_default();
        *top = top.saturating_add_signed(delta);
    }

    pub(crate) fn walk(&mut self, of: &FilesOf, tool: &Tool, down: bool) {
        let nav = self.nav.entry((of.clone(), tool.clone())).or_default();
        let Some(last) = nav.items.len().checked_sub(1) else {
            nav.walk = None;
            return;
        };
        nav.walk = Some(match (nav.walk, down) {
            (None, _) => 0,
            (Some(at), true) => (at + 1).min(last),
            (Some(at), false) => at.saturating_sub(1),
        });
        nav.moved = true;
    }

    pub(crate) fn activate(
        &self,
        of: &FilesOf,
        tool: &Tool,
        default_first: bool,
    ) -> Option<TermIntent> {
        let nav = self.nav.get(&(of.clone(), tool.clone()))?;
        let at = nav.walk.or_else(|| default_first.then_some(0))?;
        nav.items.get(at).map(|(_, intent)| intent.clone())
    }

    pub(crate) fn next_file_match(&mut self, of: &FilesOf, id: u64) {
        let Some(matches) = self.file_matches.get_mut(&(of.clone(), id)) else {
            return;
        };
        if matches.lines.is_empty() {
            return;
        }
        let line = matches.lines[matches.next % matches.lines.len()];
        matches.next = (matches.next + 1) % matches.lines.len();
        let top = self.tops.entry((of.clone(), Tool::File(id))).or_default();
        *top = line.saturating_sub(3);
    }
}

fn problem_words(problem: &FilesProblem, folder: bool) -> String {
    match problem {
        FilesProblem::Offline => "Its device is offline.".into(),
        FilesProblem::Gone if folder => "This folder is gone.".into(),
        FilesProblem::Gone => "This file is gone.".into(),
        FilesProblem::NotAllowed if folder => "amux can't read this folder.".into(),
        FilesProblem::NotAllowed => "amux can't read this file.".into(),
        FilesProblem::Ask => "Allow amux on the device's own screen: macOS is asking.".into(),
        FilesProblem::NotAFile => "This isn't a file.".into(),
        FilesProblem::NotAFolder => "This isn't a folder.".into(),
        FilesProblem::Failed { reason } => reason.clone(),
    }
}

pub(super) fn draw(
    face: &mut Face,
    chat: &ChatId,
    tool: &Tool,
    paint: &mut Paint<'_>,
    area: Rect,
) -> Vec<Spot> {
    let theme = face.theme();
    let width = usize::from(area.width);
    let height = usize::from(area.height);
    let of = FilesOf::Agent(chat.clone());
    let Some(pane) = face.screen.files.get(&of).cloned() else {
        let mut doc = Doc::new(width, theme);
        doc.blank().para("Reading the files…", 2, theme.faint());
        return doc.paint(paint, area, 0);
    };
    let mut doc = Doc::new(width, theme);
    let act = |files: FilesAct| TermIntent::Act(Act::Files(of.clone(), files));
    let mut jump_to = None;
    match tool {
        Tool::File(id) => match pane.open.iter().find(|file| file.id == *id) {
            Some(file) => {
                jump_to = self::file(face, &mut doc, &of, file, &act);
            }
            None => {
                doc.blank().para("Opening the file…", 2, theme.faint());
            }
        },
        Tool::Files | Tool::Folder(_) => {
            let listing = match tool {
                Tool::Folder(path) => Listing::Folder(path.clone()),
                _ => Listing::Tree,
            };
            let (searching, items) = folder(face, &mut doc, &pane, &of, &listing, &act);
            let nav = face
                .files
                .nav
                .entry((of.clone(), tool.clone()))
                .or_default();
            if nav.searching != searching {
                nav.searching = searching;
                nav.walk = None;
                nav.moved = false;
                face.files.tops.insert((of.clone(), tool.clone()), 0);
            }
            nav.items = items;
            nav.walk = nav
                .walk
                .filter(|_| !nav.items.is_empty())
                .map(|at| at.min(nav.items.len() - 1));
            if let Some(at) = nav.walk {
                let line = nav.items[at].0;
                mark_row(&mut doc, line, theme);
                if nav.moved {
                    nav.moved = false;
                    let top = face
                        .files
                        .tops
                        .entry((of.clone(), tool.clone()))
                        .or_default();
                    *top = (*top).min(line).max((line + 2).saturating_sub(height));
                }
            }
        }
        _ => {}
    }
    // The head (the folder, or the file's name and place) stays while the
    // rest scrolls under it.
    let pinned = doc.pinned.min(height);
    let room = height - pinned;
    let furthest = doc.lines.len().saturating_sub(pinned + room);
    let top = face.files.tops.entry((of, tool.clone())).or_default();
    if let Some(line) = jump_to {
        *top = line.saturating_sub(pinned + 3);
    }
    *top = (*top).min(furthest);
    let top = *top;
    doc.paint(paint, area, top)
}

fn mark_row(doc: &mut Doc, row: usize, theme: Theme) {
    let Some(line) = doc.lines.get_mut(row) else {
        return;
    };
    if let Some(first) = line.spans.first_mut()
        && first.content.len() >= MARGIN
        && first.content.chars().all(|c| c == ' ')
    {
        *first = Span::styled(format!("{}›", " ".repeat(MARGIN - 1)), theme.attention());
    }
}

fn put_runs(doc: &mut Doc, runs: &[FoundRun], base: Style, lit: Style) {
    for run in runs {
        doc.put(&run.text, if run.lit { lit } else { base });
    }
}

fn folder(
    face: &Face,
    doc: &mut Doc,
    pane: &FilesPane,
    of: &FilesOf,
    listing: &Listing,
    act: &impl Fn(FilesAct) -> TermIntent,
) -> (bool, Vec<(usize, TermIntent)>) {
    let theme = doc.theme;
    let mut items = Vec::new();
    doc.line();
    let view = pane.folders.iter().find(|folder| folder.at == *listing);
    let title = view.map_or("Files".to_owned(), |view| text::tilde(&view.shown));
    doc.put(title, theme.bright());
    if pane.refresh.going {
        doc.put("  refreshing…", theme.faint());
    }
    let finder = Finder::In(listing.clone());
    let find = pane.finds.iter().find(|find| find.at == finder);
    doc.pinned = doc.lines.len() + usize::from(find.is_some());
    if let Some(find) = find {
        doc.line();
        let id = FieldId::FindFiles(of.clone(), finder.clone());
        let editor = face.editor(&id);
        let focused = face.screen.frame.field.as_ref() == Some(&id);
        doc.field(id, editor, "files and folders", None, focused, false);
        if let Some(problem) = &find.found.problem {
            doc.blank()
                .para(&problem_words(problem, true), 2, theme.warning());
        }
        doc.blank();
        for found in find.found.files.iter().chain(&find.found.lately) {
            doc.line();
            let row = doc.lines.len() - 1;
            let link = FileLink {
                path: found.path.clone(),
                line: None,
                last_line: None,
            };
            let open = match found.folder {
                true => FilesAct::Folder(found.path.clone()),
                false => FilesAct::Open { link, aside: true },
            };
            let intent = act(open);
            put_runs(doc, &found.name, theme.text(), theme.attention());
            if !found.place.is_empty() {
                doc.put("  ", theme.faint());
                put_runs(doc, &found.place, theme.faint(), theme.attention());
            }
            if let Some(changed) = &found.changed {
                doc.put(
                    format!("  +{} −{}", changed.added, changed.removed),
                    theme.muted(),
                );
            }
            doc.press_line(intent.clone());
            items.push((row, intent));
        }
        if !find.found.text.is_empty() {
            doc.heading("In files");
            for file_hit in &find.found.text {
                doc.line().put(&file_hit.name, theme.bright());
                if !file_hit.place.is_empty() {
                    doc.put(format!("  {}", file_hit.place), theme.faint());
                }
                for hit in &file_hit.lines {
                    doc.line();
                    let row = doc.lines.len() - 1;
                    doc.put(format!("  {:>4}  ", hit.line), theme.faint());
                    put_runs(doc, &hit.runs, theme.text(), theme.attention());
                    let link = FileLink {
                        path: file_hit.path.clone(),
                        line: Some(hit.line),
                        last_line: None,
                    };
                    let intent = act(FilesAct::Open { link, aside: true });
                    doc.press_line(intent.clone());
                    items.push((row, intent));
                }
                if file_hit.more > 0 {
                    doc.line();
                    let row = doc.lines.len() - 1;
                    let intent = act(FilesAct::Find(
                        finder.clone(),
                        FindAct::Whole(file_hit.path.clone()),
                    ));
                    doc.put("  ", theme.faint()).press(
                        &format!("+{} more", file_hit.more),
                        theme.attention(),
                        intent.clone(),
                    );
                    items.push((row, intent));
                }
            }
        }
        if find.found.searching {
            doc.blank().para("Searching…", 2, theme.faint());
        } else if !find.found.words.trim().is_empty()
            && find.found.files.is_empty()
            && find.found.text.is_empty()
            && find.found.problem.is_none()
        {
            doc.blank().para("Nothing matches.", 2, theme.faint());
        }
        return (true, items);
    }
    if let Some(problem) = view.and_then(|view| view.not_again.as_ref()) {
        doc.blank()
            .para(&problem_words(problem, true), 2, theme.warning());
    }
    doc.blank();
    let Some(rows) = pane.rows.get(listing) else {
        doc.para("Reading the folder…", 2, theme.faint());
        return (false, items);
    };
    for row in rows.iter() {
        doc.line()
            .put("  ".repeat(row.depth as usize), theme.muted());
        let line_idx = doc.lines.len() - 1;
        let ink = if row.ignored {
            theme.faint()
        } else {
            theme.text()
        };
        match &row.of {
            FolderRowOf::Folder { open } => {
                let mark = if *open { "▾ " } else { "▸ " };
                let intent = act(FilesAct::Toggle(row.path.clone()));
                doc.press(&format!("{mark}{}/", row.name), ink, intent.clone());
                items.push((line_idx, intent));
            }
            FolderRowOf::File { .. } => {
                let link = FileLink {
                    path: row.path.clone(),
                    line: None,
                    last_line: None,
                };
                let intent = act(FilesAct::Open { link, aside: true });
                doc.press(&format!("  {}", row.name), ink, intent.clone());
                items.push((line_idx, intent));
            }
            FolderRowOf::Other => {
                doc.put(format!("  {}", row.name), theme.faint());
            }
            FolderRowOf::Loading => {
                doc.put("  loading…", theme.faint());
            }
            FolderRowOf::Empty => {
                doc.put("  empty", theme.faint());
            }
            FolderRowOf::Cut => {
                doc.put("  and more", theme.faint());
            }
            FolderRowOf::Problem { problem } => {
                doc.put(
                    format!("  {}", problem_words(problem, true)),
                    theme.warning(),
                );
            }
        }
        if let Some(changed) = &row.changed {
            doc.put(
                format!("  +{} −{}", changed.added, changed.removed),
                theme.muted(),
            );
        } else if row.changed_inside {
            doc.put("  •", theme.attention());
        }
    }
    (false, items)
}

fn line_mark(marks: &[MarkedLines], number: u32, theme: Theme) -> Option<(&'static str, Style)> {
    for mark in marks {
        if mark.count > 0 && number >= mark.start && number < mark.start + mark.count {
            let ink = match mark.removed > 0 {
                true => theme.attention(),
                false => theme.ok(),
            };
            return Some(("▎", ink));
        }
        if mark.count == 0 && number == mark.start {
            return Some(("−", theme.error()));
        }
    }
    None
}

fn file(
    face: &mut Face,
    doc: &mut Doc,
    of: &FilesOf,
    file: &FileView,
    act: &impl Fn(FilesAct) -> TermIntent,
) -> Option<usize> {
    let theme = doc.theme;
    let on = |one: FileAct| act(FilesAct::File(file.id, one));
    doc.line().put(&file.name, theme.bright());
    if let Some(changed) = &file.changed {
        doc.put(
            format!("  +{} −{}", changed.added, changed.removed),
            theme.muted(),
        );
    }
    let place = file
        .crumbs
        .iter()
        .map(|crumb| crumb.name.as_str())
        .collect::<Vec<_>>()
        .join("/");
    doc.line().put(place, theme.faint());
    let search_state = if let Some(search) = &file.search {
        let id = FieldId::FileSearch(of.clone(), file.id);
        let editor = face.editor(&id);
        let focused = face.screen.frame.field.as_ref() == Some(&id);
        let query = editor
            .map_or(search.words.words.text.as_str(), |e| e.text())
            .to_owned();
        doc.line();
        let line_idx = doc.lines.len() - 1;
        doc.field(id, editor, "find in file", None, focused, false);
        Some((line_idx, query))
    } else {
        face.files.file_matches.remove(&(of.clone(), file.id));
        None
    };
    doc.pinned = doc.lines.len();
    if let Some(problem) = &file.not_again {
        doc.blank()
            .para(&problem_words(problem, false), 2, theme.warning());
    }
    doc.blank();
    let key = match &file.shows {
        FileShows::Reading => {
            doc.para("Reading…", 2, theme.faint());
            return None;
        }
        FileShows::Not(problem) => {
            doc.para(&problem_words(problem, false), 2, theme.warning());
            doc.line().offer("try again", &file.again);
            return None;
        }
        FileShows::Empty => {
            doc.para("This file is empty.", 2, theme.faint());
            return None;
        }
        FileShows::Picture { .. } => {
            doc.para("A picture.", 2, theme.faint());
            return None;
        }
        FileShows::Nothing => return None,
        FileShows::Lines(key) | FileShows::Prose(key) => key,
    };
    let Some(held) = face.files.contents.get_mut(key) else {
        doc.para("Reading…", 2, theme.faint());
        return None;
    };
    let Some(runs) = &held.runs else {
        face.files.wanted = Some(key.clone());
        doc.para("Reading…", 2, theme.faint());
        return None;
    };
    let matched_lines: HashSet<u32> = match &search_state {
        Some((line_idx, query)) if !query.is_empty() => {
            let found = held.content.find(query);
            let count = found.count;
            let count_words = match count {
                0 => "  no matches".to_owned(),
                1 => "  1 match".to_owned(),
                n => format!("  {n} matches"),
            };
            if let Some(search_line) = doc.lines.get_mut(*line_idx) {
                text::push(search_line, count_words, theme.muted(), doc.width);
            }
            found.places.into_iter().map(|place| place.line).collect()
        }
        _ => HashSet::new(),
    };
    let digits = runs.len().to_string().len().max(3);
    let room = doc.width.saturating_sub(digits + 4).max(8);
    let mut match_doc_lines = Vec::new();
    let mut jump_to = None;
    let want_open = file
        .opens_at
        .filter(|_| !face.files.opened_at.contains(&(of.clone(), file.id)));
    for (at, line) in runs.iter().enumerate() {
        let number = at as u32 + 1;
        let picked = file
            .picked
            .is_some_and(|range| number >= range.first && number <= range.last);
        let matched = matched_lines.contains(&number);
        let mark = line_mark(&file.marks, number, theme);
        let (indent, parts) = crate::code::wrapped(line.clone(), room);
        for (part_at, part) in parts.into_iter().enumerate() {
            let doc_line = doc.lines.len();
            if part_at == 0 {
                if matched {
                    match_doc_lines.push(doc_line);
                }
                if want_open.is_some_and(|range| range.first == number) {
                    jump_to = Some(doc_line);
                }
            }
            let mut drawn = Line::default();
            if part_at == 0 {
                let num_ink = if picked || matched {
                    theme.attention()
                } else {
                    theme.faint()
                };
                match mark {
                    Some((sym, ink)) => {
                        text::push(&mut drawn, format!("{number:>digits$}"), num_ink, doc.width);
                        text::push(&mut drawn, sym, ink, doc.width);
                        text::push(&mut drawn, " ", theme.faint(), doc.width);
                    }
                    None => {
                        text::push(
                            &mut drawn,
                            format!("{number:>digits$}  "),
                            num_ink,
                            doc.width,
                        );
                    }
                }
            } else {
                text::push(
                    &mut drawn,
                    " ".repeat(digits + 2 + indent),
                    theme.faint(),
                    doc.width,
                );
            }
            text::push_runs(&mut drawn, &part, doc.width);
            doc.lines.push(drawn);
            if part_at == 0 {
                let pick = on(FileAct::Pick {
                    line: number,
                    stretch: false,
                });
                doc.spot(0, digits, Click::Do(pick));
            }
        }
    }
    if want_open.is_some() {
        face.files.opened_at.insert((of.clone(), file.id));
    }
    if let Some((_, query)) = search_state {
        let entry = face
            .files
            .file_matches
            .entry((of.clone(), file.id))
            .or_default();
        if entry.query != query {
            entry.query = query;
            entry.next = 0;
        }
        entry.lines = match_doc_lines;
    }
    jump_to
}

/// The keys for where the person is in the files, the most needed first.
pub(super) fn hints(face: &Face, chat: &ChatId, tool: &Tool, full: bool) -> Vec<(String, String)> {
    let mut keys: Vec<(String, String)> = Vec::new();
    let mut add = |key: &str, words: &str| keys.push((key.to_owned(), words.to_owned()));
    let size = if full { "beside the chat" } else { "full size" };
    let of = FilesOf::Agent(chat.clone());
    let Some(pane) = face.screen.files.get(&of) else {
        add("esc", "close");
        return keys;
    };
    match tool {
        Tool::File(id) => {
            let Some(file) = pane.open.iter().find(|file| file.id == *id) else {
                add("esc", "close");
                return keys;
            };
            add("j/k", "scroll");
            if file.find.ready().is_some() {
                add("/", "find");
            }
            if file.refer.ready().is_some() {
                add("a", "add to message");
            }
            if file.show_change.ready().is_some() {
                add("d", "its change");
            }
            if matches!(file.shows, FileShows::Not(_)) && file.again.ready().is_some() {
                add("r", "try again");
            }
            add("tab", "message");
            // The rarer ones come last, so a narrow row drops them first;
            // ctrl+a lists them all.
            if file.copy.ready().is_some() {
                add("c", "copy");
            }
            if file.edit.ready().is_some() {
                add("e", "edit");
            }
            if file.reveal.ready().is_some() {
                add("o", "reveal");
            }
            if file.turn.ready().is_some() {
                add("m", "page / source");
            }
        }
        _ => {
            add("enter", "open");
            add("j/k", "move");
            add("/", "find");
            if pane.refresh.press.ready().is_some() {
                add("r", "refresh");
            }
            add("f", size);
            add("tab", "message");
        }
    }
    keys
}
