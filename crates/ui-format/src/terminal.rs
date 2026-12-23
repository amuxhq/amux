//! A terminal's rows as a client reads them: cells, one per column, and the
//! runs of text and style an app draws; and a terminal's output sent into
//! the chat, drawn as a card.

use std::collections::HashMap;

use serde::Serialize;
use wire::{
    BlobRef, TerminalCapture, TerminalColor, TerminalCommandMark, TerminalRow, TerminalRunKind,
    TerminalStyle, terminal_color,
};

use crate::text::without_direction_controls;

/// A colour as the terminal names it; each app turns it into its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, uniffi::Enum)]
pub enum TerminalInk {
    /// The terminal's foreground or background, as the app's theme has it.
    Default,
    /// One of the 256 colours of the palette; 0–15 are the theme's.
    Palette {
        index: u8,
    },
    Rgb {
        r: u8,
        g: u8,
        b: u8,
    },
}

/// A run of cells of one style on one line.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct TerminalSpan {
    pub text: String,
    /// The cells it covers: a wide character takes two.
    pub cells: u32,
    /// The column it starts at.
    pub column: u32,
    pub fg: TerminalInk,
    pub bg: TerminalInk,
    pub bold: bool,
    pub italic: bool,
    pub faint: bool,
    pub inverse: bool,
    pub invisible: bool,
    pub strikethrough: bool,
    pub underline: TerminalUnderlineStyle,
    pub underline_color: TerminalInk,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, uniffi::Enum)]
pub enum TerminalUnderlineStyle {
    None,
    Single,
    Double,
    Curly,
    Dotted,
    Dashed,
}

/// Whether a program that ended with this was stopped with ⌃C: ended by the
/// person, which is no failure. A shell on Unix says 128 and the signal, 2;
/// Windows says `STATUS_CONTROL_C_EXIT`.
pub fn stopped(exit_code: i32) -> bool {
    exit_code == 130 || exit_code == 0xC000_013A_u32 as i32
}

/// A terminal's output sent into the chat, as its card draws it: the
/// command and how it went, and the output's last rows in the terminal's
/// colours. What the agent read is the whole output, in `text` or `file`.
#[derive(Clone, Debug, PartialEq, Serialize, uniffi::Record)]
pub struct TerminalCard {
    /// The file name the agent saw: `cargo-output.txt`.
    pub name: String,
    /// The command it is the output of; empty for rows or a whole screen.
    pub command: String,
    pub exit_code: Option<i32>,
    pub duration_ms: Option<u64>,
    pub cwd: String,
    /// The whole output, when it was short enough to travel in the message.
    pub text: Option<String>,
    /// The stored file, when it was not.
    pub file: Option<BlobRef>,
    /// The output's last rows, top to bottom, as spans.
    pub tail: Vec<Vec<TerminalSpan>>,
}

impl TerminalCard {
    pub(crate) fn of(
        capture: TerminalCapture,
        name: &str,
        text: Option<String>,
        file: Option<BlobRef>,
    ) -> TerminalCard {
        let styles: HashMap<u32, TerminalStyle> = capture
            .styles
            .into_iter()
            .map(|style| (style.id, style))
            .collect();
        TerminalCard {
            name: without_direction_controls(name),
            command: without_direction_controls(&capture.command),
            exit_code: capture.exit_code.filter(|code| !stopped(*code)),
            duration_ms: capture.duration_ms,
            cwd: capture.cwd,
            text,
            file,
            tail: capture
                .tail
                .iter()
                .map(|row| spans(&Row::decode(row), &styles))
                .collect(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellKind {
    /// One character in one cell.
    Char,
    /// The first of a wide character's two cells.
    Wide,
    /// The second, which holds nothing of its own.
    WideTail,
    /// A blank at a wrapped row's end that holds no character.
    Spacer,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    pub text: String,
    pub style: u32,
    pub kind: CellKind,
}

impl Cell {
    pub fn blank() -> Cell {
        Cell {
            text: " ".into(),
            style: 0,
            kind: CellKind::Char,
        }
    }

    /// The cell is where a character is: not a wide character's tail or a
    /// spacer.
    pub fn holds(&self) -> bool {
        matches!(self.kind, CellKind::Char | CellKind::Wide)
    }

    pub fn is_blank(&self) -> bool {
        self.text.trim().is_empty()
    }
}

/// A row: its cells as sent (blank cells after the last are not held), and
/// how it goes on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Row {
    pub cells: Vec<Cell>,
    pub wrapped: bool,
    pub mark: Option<TerminalCommandMark>,
}

impl Row {
    pub fn decode(row: &TerminalRow) -> Row {
        let mut cells = Vec::new();
        for run in &row.runs {
            match TerminalRunKind::try_from(run.kind).unwrap_or(TerminalRunKind::Narrow) {
                TerminalRunKind::Unspecified | TerminalRunKind::Narrow => {
                    cells.extend(run.text.chars().map(|c| Cell {
                        text: c.to_string(),
                        style: run.style,
                        kind: CellKind::Char,
                    }))
                }
                TerminalRunKind::Cluster => cells.push(Cell {
                    text: run.text.clone(),
                    style: run.style,
                    kind: CellKind::Char,
                }),
                TerminalRunKind::Wide => {
                    cells.push(Cell {
                        text: run.text.clone(),
                        style: run.style,
                        kind: CellKind::Wide,
                    });
                    cells.push(Cell {
                        text: String::new(),
                        style: run.style,
                        kind: CellKind::WideTail,
                    });
                }
                TerminalRunKind::Spacer => cells.push(Cell {
                    text: " ".into(),
                    style: run.style,
                    kind: CellKind::Spacer,
                }),
            }
        }
        Row {
            cells,
            wrapped: row.wrapped,
            mark: row.mark.clone(),
        }
    }

    /// The cell at `column`: a blank past the cells held.
    pub fn cell(&self, column: usize) -> Cell {
        self.cells.get(column).cloned().unwrap_or_else(Cell::blank)
    }

    /// The row's text from `from` to `to` (cells, exclusive), characters
    /// only.
    pub fn text(&self, from: usize, to: usize) -> String {
        let to = to.min(self.cells.len());
        let mut text = String::new();
        let mut column = from;
        while column < to {
            let cell = &self.cells[column];
            if cell.holds() {
                text.push_str(&cell.text);
            }
            column += 1;
        }
        text
    }
}

/// A row's cells as spans: a run of narrow characters of one style is
/// one span, and every wide or many-scalar character a span of its own,
/// so an app can place each at its column whatever its font measures.
pub fn spans(row: &Row, styles: &HashMap<u32, TerminalStyle>) -> Vec<TerminalSpan> {
    // (style, text, column, cells, joinable)
    let mut runs: Vec<(u32, String, usize, u32, bool)> = Vec::new();
    for (column, cell) in row.cells.iter().enumerate() {
        let single = cell.kind == CellKind::Spacer
            || cell.kind == CellKind::Char && cell.text.chars().count() == 1;
        match (cell.kind, runs.last_mut()) {
            (CellKind::WideTail, _) => {}
            (_, Some(run)) if single && run.4 && run.0 == cell.style => {
                run.1.push_str(&cell.text);
                run.3 += 1;
            }
            _ => runs.push((
                cell.style,
                cell.text.clone(),
                column,
                if cell.kind == CellKind::Wide { 2 } else { 1 },
                single,
            )),
        }
    }
    runs.into_iter()
        .map(|(style, text, column, cells, _)| TerminalSpan {
            text,
            cells,
            column: column as u32,
            ..styled(styles.get(&style))
        })
        .collect()
}

fn styled(style: Option<&TerminalStyle>) -> TerminalSpan {
    let style = style.cloned().unwrap_or_default();
    let flag = |bit: u32| style.flags & bit != 0;
    TerminalSpan {
        text: String::new(),
        cells: 0,
        column: 0,
        fg: ink(style.fg.as_ref()),
        bg: ink(style.bg.as_ref()),
        bold: flag(1),
        italic: flag(2),
        faint: flag(4),
        inverse: flag(16),
        invisible: flag(32),
        strikethrough: flag(64),
        underline: match style.underline {
            1 => TerminalUnderlineStyle::Single,
            2 => TerminalUnderlineStyle::Double,
            3 => TerminalUnderlineStyle::Curly,
            4 => TerminalUnderlineStyle::Dotted,
            5 => TerminalUnderlineStyle::Dashed,
            _ => TerminalUnderlineStyle::None,
        },
        underline_color: ink(style.underline_color.as_ref()),
    }
}

fn ink(color: Option<&TerminalColor>) -> TerminalInk {
    match color.and_then(|color| color.of.as_ref()) {
        None => TerminalInk::Default,
        Some(terminal_color::Of::Palette(index)) => TerminalInk::Palette {
            index: (*index).min(255) as u8,
        },
        Some(terminal_color::Of::Rgb(rgb)) => TerminalInk::Rgb {
            r: (rgb >> 16) as u8,
            g: (rgb >> 8) as u8,
            b: *rgb as u8,
        },
    }
}
