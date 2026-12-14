//! The panel a new agent's folder is chosen in: the folders used on its
//! device, whichever of them match what is typed, or any folder there, by
//! walking to it from home or typing its path.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Frame as Paint;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ui_view::{FolderChoice, FolderChoices};

use super::Flyover;
use crate::chat::files::problem_words;
use crate::chat::tool;
use crate::editor::Editor;
use crate::text::{self, push};
use crate::theme::Theme;

/// Folders shown at once.
const SHOWN: usize = 9;
/// The widest the panel is inside its border.
const WIDE: usize = 64;
/// The column the folders' paths line up at.
const NAMES: usize = 20;

/// What a key or a click in the panel did.
#[derive(Clone, Debug, PartialEq)]
pub enum FolderPick {
    None,
    Close,
    /// The folder the agent will start in.
    Take(FolderChoice),
    /// The folder to take off the device's recent ones, or out of the
    /// repositories it keeps.
    Remove {
        folder: String,
        pinned: bool,
    },
}

/// One line that can be picked.
#[derive(Clone, Debug, PartialEq)]
enum Row {
    Folder(FolderChoice),
    /// Home, to walk from.
    Browse,
    /// The folder walked to or typed, as it stands.
    Use(FolderChoice),
}

#[derive(Debug)]
pub struct FolderPicker {
    /// The device its folders are on.
    device: String,
    field: Editor,
    /// The folder walked to.
    inside: Option<String>,
    choices: FolderChoices,
    selected: usize,
    /// The pointer was moved, so it stays on its folder as others arrive.
    moved: bool,
}

impl FolderPicker {
    pub fn new(device: String) -> FolderPicker {
        FolderPicker {
            device,
            field: Editor::default(),
            inside: None,
            choices: FolderChoices {
                loading: true,
                ..FolderChoices::default()
            },
            selected: 0,
            moved: false,
        }
    }

    /// What its folders are asked for by: the words typed, and the folder
    /// walked to.
    pub fn asks(&self) -> (&str, Option<&str>) {
        (self.field.text(), self.inside.as_deref())
    }

    /// The folders as the device says them now; the pointer stays on the
    /// one it was on.
    pub fn take(&mut self, choices: FolderChoices) {
        if choices.words != self.field.text() {
            return;
        }
        let on = self
            .rows()
            .into_iter()
            .nth(self.selected)
            .filter(|_| self.moved);
        self.choices = choices;
        let rows = self.rows();
        self.selected = on
            .and_then(|on| rows.iter().position(|row| *row == on))
            .unwrap_or(0);
    }

    fn top(&mut self) {
        (self.selected, self.moved) = (0, false);
    }

    /// Nothing typed and nowhere walked to: the folders used there.
    fn at_start(&self) -> bool {
        self.field.text().trim().is_empty() && self.inside.is_none()
    }

    fn rows(&self) -> Vec<Row> {
        let choices = &self.choices;
        let mut rows: Vec<Row> = (choices.folders.iter().chain(&choices.recent))
            .cloned()
            .map(Row::Folder)
            .collect();
        if self.at_start() {
            rows.push(Row::Browse);
        }
        if let Some(take) = &choices.take
            && !choices
                .folders
                .iter()
                .any(|folder| folder.takes && folder.path == take.path)
        {
            rows.push(Row::Use(take.clone()));
        }
        rows
    }

    /// Looks inside a folder: by its path while one is being typed.
    fn go_in(&mut self, path: &str, shown: &str) {
        match self.field.text().trim().is_empty() {
            true => self.inside = Some(path.to_owned()),
            false => {
                let slash = if shown.contains('\\') { '\\' } else { '/' };
                let shown = shown.trim_end_matches(slash);
                self.field.set(&format!("{shown}{slash}"), Vec::new());
            }
        }
        self.top();
    }

    fn enter(&mut self, at: usize) -> FolderPick {
        match self.rows().get(at) {
            Some(Row::Folder(folder)) if folder.takes => FolderPick::Take(folder.clone()),
            Some(Row::Use(folder)) => FolderPick::Take(folder.clone()),
            Some(Row::Folder(folder)) => {
                self.go_in(&folder.path, &folder.shown);
                FolderPick::None
            }
            Some(Row::Browse) => {
                self.go_in("~", "~");
                FolderPick::None
            }
            None => FolderPick::None,
        }
    }

    pub fn click(&mut self, at: usize) -> FolderPick {
        self.enter(at)
    }

    pub fn key(&mut self, key: KeyEvent) -> FolderPick {
        let rows = self.rows();
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let walking = self.field.is_empty();
        match key.code {
            KeyCode::Esc => return FolderPick::Close,
            KeyCode::Up => {
                self.moved = true;
                self.selected = self.selected.saturating_sub(1);
            }
            KeyCode::Down => {
                self.moved = true;
                self.selected = (self.selected + 1).min(rows.len().saturating_sub(1));
            }
            KeyCode::Enter => return self.enter(self.selected),
            KeyCode::Tab => self.look_in(&rows),
            KeyCode::Right if walking => self.look_in(&rows),
            KeyCode::Left if walking => {
                if self.inside.is_some() {
                    self.inside = self.choices.above.clone();
                    self.top();
                }
            }
            KeyCode::Char('x') if ctrl => {
                if let Some((folder, pinned)) = self.removable() {
                    return FolderPick::Remove { folder, pinned };
                }
            }
            _ if !ctrl || matches!(key.code, KeyCode::Char('a' | 'e' | 'k' | 'u' | 'w')) => {
                let before = self.field.text().to_owned();
                self.field.key(key);
                if self.field.text() != before {
                    self.top();
                }
            }
            _ => {}
        }
        FolderPick::None
    }

    fn look_in(&mut self, rows: &[Row]) {
        match rows.get(self.selected) {
            Some(Row::Folder(folder)) => self.go_in(&folder.path, &folder.shown),
            Some(Row::Browse) => self.go_in("~", "~"),
            Some(Row::Use(_)) | None => {}
        }
    }

    pub fn paste(&mut self, words: &str) {
        self.field.insert_str(text::first_line(words).trim());
        self.top();
    }

    /// The folder under the pointer when the device keeps or remembers it,
    /// and whether it is one of its repositories.
    fn removable(&self) -> Option<(String, bool)> {
        if !self.at_start() {
            return None;
        }
        let kept = self.choices.folders.len();
        match self.rows().get(self.selected)? {
            Row::Folder(folder) => Some((folder.path.clone(), self.selected < kept)),
            Row::Browse | Row::Use(_) => None,
        }
    }

    /// The keys while it is open, as (key, action) pairs.
    pub fn hints(&self) -> Vec<(&'static str, &'static str)> {
        let rows = self.rows();
        let on = rows.get(self.selected);
        let mut keys = match on {
            Some(Row::Folder(folder)) if !folder.takes => vec![("enter", "open")],
            Some(Row::Browse) => vec![("enter", "open")],
            Some(_) => vec![("enter", "use")],
            None => vec![],
        };
        if matches!(on, Some(Row::Folder(_))) {
            let typed = !self.field.text().trim().is_empty();
            keys.push(("tab", if typed { "complete" } else { "look inside" }));
        }
        if self.inside.is_some() && self.field.is_empty() {
            keys.push(("←", "up"));
        }
        if self.removable().is_some() {
            keys.push(("ctrl+x", "remove"));
        }
        keys.push(("esc", "close"));
        keys
    }

    /// Draws it with its foot on the row above `above`, its left edge under
    /// `anchor` where it fits.
    pub fn draw(
        &self,
        paint: &mut Paint<'_>,
        anchor: u16,
        above: u16,
        area: Rect,
        theme: Theme,
    ) -> Flyover {
        let inner = usize::from(area.width).saturating_sub(8).clamp(8, WIDE);
        let mut field = Line::from(Span::styled("/ ", theme.muted()));
        let mut at = 2;
        match (self.field.is_empty(), &self.choices.inside) {
            (false, _) => {
                let words = text::tail(self.field.text(), inner - 3);
                at += text::str_width(&words);
                push(&mut field, words, theme.bright(), inner);
            }
            (true, Some(inside)) if self.inside.is_some() => {
                push(
                    &mut field,
                    text::tail(&inside.name, inner - 3),
                    theme.muted(),
                    inner,
                );
            }
            _ => push(&mut field, "search, or type a path", theme.faint(), inner),
        }
        let rows = self.rows();
        let selected = self.selected.min(rows.len().saturating_sub(1));
        let from = selected.saturating_sub(SHOWN - 1);
        let mut lines = vec![field];
        let mut hits = vec![None];
        for (at, row) in rows.iter().enumerate().skip(from).take(SHOWN) {
            lines.push(self.line(row, at == selected, inner, theme));
            hits.push(Some(at));
        }
        if let Some(words) = self.said(rows.is_empty()) {
            for words in text::wrap(&words, inner - 2) {
                let mut line = Line::from(Span::raw("  "));
                push(&mut line, words, theme.muted(), inner);
                lines.push(line);
                hits.push(None);
            }
        }
        let title = match self.device.is_empty() {
            true => "Folder".to_owned(),
            false => format!("Folder on {}", self.device),
        };
        let lines = crate::panel::bordered(&title, lines, inner, &[], None, theme);
        let hits = std::iter::once(None).chain(hits).chain([None]).collect();
        Flyover::rise(paint, (lines, hits, Some((at + 2, 1))), anchor, above, area)
    }

    /// What there is to say where the folders would be.
    fn said(&self, none: bool) -> Option<String> {
        let choices = &self.choices;
        if let Some(problem) = &choices.problem {
            return Some(problem_words(problem, &self.device, true));
        }
        if let Some(path) = &choices.missing {
            return Some(format!("There is no {path} here."));
        }
        match none {
            true if choices.loading => Some("Reading the folders…".into()),
            true => Some("Nothing matches.".into()),
            false => None,
        }
    }

    fn line(&self, row: &Row, lit: bool, inner: usize, theme: Theme) -> Line<'static> {
        let pointer = if lit { "› " } else { "  " };
        let mut line = Line::from(Span::styled(pointer, theme.attention()));
        let ink = if lit { theme.bright() } else { theme.text() };
        match row {
            Row::Browse => {
                let words = match self.device.is_empty() {
                    true => "Browse…".to_owned(),
                    false => format!("Browse {}…", self.device),
                };
                push(&mut line, words, ink, inner);
            }
            Row::Use(folder) => {
                push(&mut line, "Use ", ink, inner);
                let room = inner.saturating_sub(text::line_width(&line));
                push(&mut line, text::tail(&folder.shown, room), ink, inner);
            }
            Row::Folder(folder) => {
                let kept = if folder.takes && folder.in_repository {
                    "repository"
                } else {
                    ""
                };
                let end = match kept {
                    "" => inner,
                    words => inner.saturating_sub(words.len() + 2),
                };
                for (words, ink) in tool::found(&folder.name, ink, theme) {
                    push(&mut line, words, ink, end);
                }
                // A folder that opens ends as a path to it would.
                if !folder.takes {
                    push(&mut line, "/", ink, end);
                }
                // Where it is, unless that is what is being looked through.
                if self.choices.inside.is_none() {
                    let at = (text::line_width(&line) + 2).max(NAMES + 2);
                    if at + 8 < end {
                        text::pad_to(&mut line, at);
                        push(
                            &mut line,
                            text::tail(&folder.shown, end - at),
                            theme.muted(),
                            end,
                        );
                    }
                }
                if !kept.is_empty() {
                    text::pad_to(&mut line, inner - kept.len());
                    push(&mut line, kept, theme.faint(), inner);
                }
            }
        }
        line
    }
}
