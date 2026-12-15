//! An agent's files beside its chat: the tree of its folder, a search of
//! it, and a file opened from either, as the core holds them, scrolled
//! here.

use std::collections::HashMap;
use std::sync::Arc;

use app_core::files::{
    FileAct, FileContent, FileShows, FileView, FilesAct, FilesOf, FilesPane, FindAct, Finder,
    Listing,
};
use app_core::kit::ChatId;
use app_core::{Act, FieldId, Tool};
use app_term::TermIntent;
use ratatui::Frame as Paint;
use ratatui::layout::Rect;
use ratatui::text::Line;
use app_core::{FilesProblem, FolderRowOf};
use ui_format::FileLink;
use wire::ByteKey;

use super::doc::Doc;
use super::{Click, Face, Spot};
use crate::code::Runs;
use crate::text;

/// What the face keeps of files: their contents as read from the core,
/// coloured once, and where each list and file is scrolled.
#[derive(Debug, Default)]
pub(crate) struct FilesFace {
    contents: HashMap<ByteKey, Held>,
    tops: std::collections::BTreeMap<(FilesOf, Tool), usize>,
}

#[derive(Debug)]
struct Held {
    content: Arc<FileContent>,
    /// Its lines coloured, once something drew them.
    runs: Option<Vec<Runs>>,
}

impl FilesFace {
    /// Keeps the contents of the files open on `screen`, read through
    /// `read` once each, and lets go of the rest.
    pub(crate) fn hold(
        &mut self,
        panes: &std::collections::BTreeMap<FilesOf, FilesPane>,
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

    pub(crate) fn scroll(&mut self, of: &FilesOf, tool: &Tool, delta: isize) {
        let top = self.tops.entry((of.clone(), tool.clone())).or_default();
        *top = top.saturating_add_signed(delta);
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
    let of = FilesOf::Agent(chat.clone());
    let Some(pane) = face.screen.files.get(&of).cloned() else {
        let mut doc = Doc::new(width, theme);
        doc.blank().para("Reading the files…", 2, theme.faint());
        return doc.paint(paint, area, 0);
    };
    let mut doc = Doc::new(width, theme);
    let act = |files: FilesAct| TermIntent::Act(Act::Files(of.clone(), files));
    match tool {
        Tool::File(id) => match pane.open.iter().find(|file| file.id == *id) {
            Some(file) => self::file(face, &mut doc, file, &act),
            None => {
                doc.blank().para("Opening the file…", 2, theme.faint());
            }
        },
        Tool::Files | Tool::Folder(_) => {
            let listing = match tool {
                Tool::Folder(path) => Listing::Folder(path.clone()),
                _ => Listing::Tree,
            };
            folder(face, &mut doc, &pane, &of, &listing, &act);
        }
        _ => {}
    }
    let height = usize::from(area.height);
    let furthest = doc.lines.len().saturating_sub(height);
    let top = face.files.tops.entry((of, tool.clone())).or_default();
    *top = (*top).min(furthest);
    let top = *top;
    doc.paint(paint, area, top)
}

fn folder(
    face: &Face,
    doc: &mut Doc,
    pane: &FilesPane,
    of: &FilesOf,
    listing: &Listing,
    act: &impl Fn(FilesAct) -> TermIntent,
) {
    let theme = doc.theme;
    doc.line();
    let view = pane.folders.iter().find(|folder| folder.at == *listing);
    let title = view.map_or("Files".to_owned(), |view| text::tilde(&view.shown));
    doc.put(title, theme.bright()).put("  ", theme.muted());
    doc.offer(
        if pane.refresh.going {
            "refreshing…"
        } else {
            "refresh"
        },
        &pane.refresh.press,
    );
    let finder = Finder::In(listing.clone());
    let find = pane.finds.iter().find(|find| find.at == finder);
    match find {
        Some(find) => {
            doc.line();
            let id = FieldId::FindFiles(of.clone(), finder.clone());
            let editor = face.editor(&id);
            let focused = face.screen.frame.field.as_ref() == Some(&id);
            doc.field(id, editor, "files and folders", None, focused, false);
            doc.put(" ", theme.muted()).offer("close", &find.close);
            doc.blank();
            for found in find.found.files.iter().chain(&find.found.lately) {
                doc.line();
                let name: String = found.name.iter().map(|run| run.text.as_str()).collect();
                let link = FileLink {
                    path: found.path.clone(),
                    line: None,
                    last_line: None,
                };
                let open = match found.folder {
                    true => FilesAct::Folder(found.path.clone()),
                    false => FilesAct::Open { link, aside: true },
                };
                doc.press(&name, theme.text(), act(open));
                let place: String = found.place.iter().map(|run| run.text.as_str()).collect();
                doc.put(format!("  {place}"), theme.faint());
            }
            return;
        }
        None => {
            let open = act(FilesAct::Find(finder, FindAct::Open));
            doc.put(" ", theme.muted())
                .press("[search]", theme.attention(), open);
        }
    }
    if let Some(problem) = view.and_then(|view| view.not_again.as_ref()) {
        doc.blank()
            .para(&problem_words(problem, true), 2, theme.warning());
    }
    doc.blank();
    let Some(rows) = pane.rows.get(listing) else {
        doc.para("Reading the folder…", 2, theme.faint());
        return;
    };
    for row in rows.iter() {
        doc.line()
            .put("  ".repeat(row.depth as usize), theme.muted());
        let ink = if row.ignored {
            theme.faint()
        } else {
            theme.text()
        };
        match &row.of {
            FolderRowOf::Folder { open } => {
                let mark = if *open { "▾ " } else { "▸ " };
                doc.press(
                    &format!("{mark}{}/", row.name),
                    ink,
                    act(FilesAct::Toggle(row.path.clone())),
                );
            }
            FolderRowOf::File { .. } => {
                let link = FileLink {
                    path: row.path.clone(),
                    line: None,
                    last_line: None,
                };
                doc.press(
                    &format!("  {}", row.name),
                    ink,
                    act(FilesAct::Open { link, aside: true }),
                );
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
}

fn file(face: &mut Face, doc: &mut Doc, file: &FileView, act: &impl Fn(FilesAct) -> TermIntent) {
    let theme = doc.theme;
    let on = |one: FileAct| act(FilesAct::File(file.id, one));
    doc.line().put(&file.name, theme.bright());
    if let Some(changed) = &file.changed {
        doc.put(
            format!("  +{} −{}", changed.added, changed.removed),
            theme.muted(),
        );
    }
    doc.put("  ", theme.muted())
        .offer("close", &file.close)
        .offer("show the change", &file.show_change)
        .offer("copy", &file.copy)
        .offer("edit", &file.edit)
        .offer("reveal", &file.reveal);
    let place = file
        .crumbs
        .iter()
        .map(|crumb| crumb.name.as_str())
        .collect::<Vec<_>>()
        .join("/");
    doc.line().put(place, theme.faint());
    if let Some(problem) = &file.not_again {
        doc.blank()
            .para(&problem_words(problem, false), 2, theme.warning());
    }
    doc.blank();
    let key = match &file.shows {
        FileShows::Reading => {
            doc.para("Reading…", 2, theme.faint());
            return;
        }
        FileShows::Not(problem) => {
            doc.para(&problem_words(problem, false), 2, theme.warning());
            doc.line().offer("try again", &file.again);
            return;
        }
        FileShows::Empty => {
            doc.para("This file is empty.", 2, theme.faint());
            return;
        }
        FileShows::Picture { .. } => {
            doc.para("A picture.", 2, theme.faint());
            return;
        }
        FileShows::Nothing => return,
        FileShows::Lines(key) | FileShows::Prose(key) => key,
    };
    let Some(held) = face.files.contents.get_mut(key) else {
        doc.para("Reading…", 2, theme.faint());
        return;
    };
    let text = held.content.text();
    let runs = held
        .runs
        .get_or_insert_with(|| crate::code::file(&file.path, text, theme));
    let digits = runs.len().to_string().len().max(3);
    let room = doc.width.saturating_sub(digits + 4).max(8);
    for (at, line) in runs.iter().enumerate() {
        let number = at as u32 + 1;
        let (indent, parts) = crate::code::wrapped(line.clone(), room);
        for (part_at, part) in parts.into_iter().enumerate() {
            let mut drawn = Line::default();
            let lead = match part_at {
                0 => format!("{number:>digits$}  "),
                _ => " ".repeat(digits + 2 + indent),
            };
            text::push(&mut drawn, lead, theme.faint(), doc.width);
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
}
