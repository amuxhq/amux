//! The map of the change: its files by folder, each opening to the
//! functions and types it touches, and in its place what a search of the
//! change finds. Every row goes to its code.

use crossterm::event::{KeyCode, KeyEvent};

use super::{Page, ReviewAction};
use crate::editor::Editor;

/// One line of the map.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum MapRow {
    /// The files under it are in this folder; no key rests on it.
    Folder(String),
    File {
        path: String,
        /// Its functions are listed under it.
        open: bool,
        /// It has some to list.
        opens: bool,
    },
    /// One of them, by its place in the file's outline.
    Definition {
        path: String,
        entry: usize,
    },
    /// What was found, by its place among its kind.
    FoundFile(usize),
    FoundDefinition(usize),
    FoundLine(usize),
    /// How many more lines were found than are listed.
    More(usize),
}

impl MapRow {
    fn rests(&self) -> bool {
        !matches!(self, MapRow::Folder(_) | MapRow::More(_))
    }
}

impl Page {
    pub(super) fn map_rows(&self) -> Vec<MapRow> {
        if self.finding.is_some() {
            let found = &self.found;
            let more = (found.count as usize).saturating_sub(found.lines.len());
            return (0..found.files.len())
                .map(MapRow::FoundFile)
                .chain((0..found.definitions.len()).map(MapRow::FoundDefinition))
                .chain((0..found.lines.len()).map(MapRow::FoundLine))
                .chain((more > 0).then_some(MapRow::More(more)))
                .collect();
        }
        let here = self.here();
        let mut rows = Vec::new();
        let mut folder = None;
        for head in self.files() {
            let of = head.path.rsplit_once('/').map_or("", |(folder, _)| folder);
            if folder != Some(of) {
                folder = Some(of);
                rows.push(MapRow::Folder(of.to_owned()));
            }
            let opens = !head.outline.is_empty();
            let open = opens && (here == Some(&head.path) || self.unfolded.contains(&head.path));
            rows.push(MapRow::File {
                path: head.path.clone(),
                open,
                opens,
            });
            if open {
                rows.extend((0..head.outline.len()).map(|entry| MapRow::Definition {
                    path: head.path.clone(),
                    entry,
                }));
            }
        }
        rows
    }

    /// Gives the map the keys, on the file being read; `finding` with its
    /// search open.
    pub(super) fn open_map(&mut self, finding: bool) {
        self.mark = None;
        self.listing = true;
        if finding {
            self.finding = Some(Editor::default());
            self.search();
            self.list.go(0);
        } else {
            self.map_to_here();
        }
    }

    pub(super) fn map_to_here(&mut self) {
        let here = self.here();
        let at = self.map_rows().iter().position(
            |row| matches!(row, MapRow::File { path, .. } if Some(path.as_str()) == here),
        );
        self.list.go(at.unwrap_or(0));
    }

    pub(super) fn unfold(&mut self, path: &str) {
        if !self.unfolded.remove(path) {
            self.unfolded.insert(path.to_owned());
        }
    }

    /// A key while the map has them.
    pub(super) fn map_key(&mut self, key: KeyEvent) -> ReviewAction {
        let rows = self.map_rows();
        let by = match key.code {
            KeyCode::Down => 1,
            KeyCode::Up => -1,
            KeyCode::PageDown => self.list.page(),
            KeyCode::PageUp => -self.list.page(),
            KeyCode::Char('j') if self.finding.is_none() => 1,
            KeyCode::Char('k') if self.finding.is_none() => -1,
            KeyCode::Char('g') | KeyCode::Home if self.finding.is_none() => isize::MIN / 2,
            KeyCode::Char('G') | KeyCode::End if self.finding.is_none() => isize::MAX / 2,
            _ => 0,
        };
        if by != 0 {
            self.list.step(by, rows.len(), |at| !rows[at].rests());
            return ReviewAction::None;
        }
        if key.code == KeyCode::Enter {
            self.map_enter();
            return ReviewAction::None;
        }
        if let Some(words) = &mut self.finding {
            if key.code == KeyCode::Esc {
                self.finding = None;
                self.map_to_here();
            } else if words.key(key) {
                self.search();
                self.list.go(0);
            }
            return ReviewAction::None;
        }
        let path = match rows.get(self.list.row) {
            Some(MapRow::File { path, .. } | MapRow::Definition { path, .. }) => Some(path.clone()),
            _ => None,
        };
        match key.code {
            KeyCode::Esc | KeyCode::Tab | KeyCode::Char('h') => self.listing = false,
            KeyCode::Char('q') => return ReviewAction::Close,
            KeyCode::Char('f') => return ReviewAction::Size,
            KeyCode::Char('/') => self.open_map(true),
            KeyCode::Char('s') => return self.switch_view(),
            KeyCode::Char('l') | KeyCode::Right | KeyCode::Left => {
                if let Some(path) = path {
                    self.unfold(&path);
                    let file = |row: &MapRow| matches!(row, MapRow::File { path: each, .. } if *each == path);
                    if let Some(at) = self.map_rows().iter().position(file) {
                        self.list.go(at);
                    }
                }
            }
            KeyCode::Char('x') => {
                if let Some(path) = path {
                    return self.mark_read(&path);
                }
            }
            _ => {}
        }
        ReviewAction::None
    }

    /// Goes to the code the map's row is of.
    pub(super) fn map_enter(&mut self) {
        let found = &self.found;
        let to = match self.map_rows().get(self.list.row) {
            Some(MapRow::File { path, .. }) => Some((path.clone(), format!("f/{path}"))),
            Some(MapRow::Definition { path, entry }) => self
                .file(path)
                .and_then(|head| head.outline.get(*entry))
                .map(|entry| (path.clone(), entry.target.clone())),
            Some(MapRow::FoundFile(at)) => {
                let path = &found.files[*at].path;
                Some((path.clone(), format!("f/{path}")))
            }
            Some(MapRow::FoundDefinition(at)) => {
                let found = &found.definitions[*at];
                Some((found.path.clone(), found.target.clone()))
            }
            Some(MapRow::FoundLine(at)) => {
                let found = &found.lines[*at];
                Some((found.path.clone(), found.target.clone()))
            }
            Some(MapRow::Folder(_) | MapRow::More(_)) | None => None,
        };
        let Some((path, key)) = to else { return };
        self.finding = None;
        self.listing = false;
        self.search();
        self.go_to(&path, key);
        self.map_to_here();
    }
}
