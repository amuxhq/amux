//! A terminal's screen as a view holds it: the frames its host sends
//! applied to a grid of cells, the history rows fetched for scrolling back,
//! and what the app draws from them.
//!
//! Rows are kept as cells, one per column, so selection and the cursor's
//! moves count characters the way the terminal does: a wide character is
//! one character over two cells, and a spacer left at a soft-wrapped row's
//! end is no character at all.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use ui_view::terminal::{Cell, spans};
pub(crate) use ui_view::terminal::{CellKind, Row};
use wire::experimental::{
    TerminalCursor, TerminalFrame, TerminalModes, TerminalPoint as WirePoint, TerminalRows,
    TerminalStyle, TerminalSummary, TerminalViewState, terminal_color,
};

use super::links;
use crate::values::{
    TerminalCursorShape, TerminalCursorView, TerminalLine, TerminalLink, TerminalMarkView,
    TerminalPoint,
};

/// Everything a view knows of the terminal it shows.
#[derive(Debug, Default)]
pub(crate) struct Screen {
    pub cols: u32,
    pub rows: u32,
    pub lines: Vec<Row>,
    styles: HashMap<u32, TerminalStyle>,
    pub cursor: Option<TerminalCursor>,
    pub title: String,
    pub cwd: String,
    pub modes: TerminalModes,
    pub scrollback: u64,
    pub generation: u64,
    pub view: TerminalViewState,
    pub input_start: Option<WirePoint>,
    pub summary: TerminalSummary,
    /// History rows fetched, at `generation`.
    history: BTreeMap<u64, Row>,
    /// Since the app last took what moved: every line moved.
    full: bool,
    dirty: BTreeSet<u32>,
    history_moved: bool,
    /// The links each screen line held when handed over.
    handed_links: Vec<Vec<TerminalLink>>,
    /// A frame has arrived.
    pub framed: bool,
}

/// What moved on the screen since the app last took it.
pub(crate) struct Moved {
    pub full: bool,
    pub lines: Vec<(u32, TerminalLine)>,
    pub history: bool,
}

impl Screen {
    /// Applies a frame: what the view acks once the app has it.
    pub fn apply(&mut self, frame: TerminalFrame) {
        let size = frame.size.unwrap_or_default();
        if frame.full || size.cols != self.cols || size.rows != self.rows {
            self.cols = size.cols;
            self.rows = size.rows;
            self.lines = vec![Row::default(); size.rows as usize];
            self.handed_links = vec![Vec::new(); size.rows as usize];
            if frame.full {
                self.styles.clear();
                self.history.clear();
                self.history_moved = true;
            }
            self.full = true;
            self.dirty.clear();
        }
        for style in frame.styles {
            self.styles.insert(style.id, style);
        }
        for row in &frame.rows {
            let Some(line) = self.lines.get_mut(row.y as usize) else {
                continue;
            };
            *line = Row::decode(row);
            self.dirty.insert(row.y as u32);
        }
        if frame.generation != self.generation {
            self.history.clear();
            self.history_moved = true;
        }
        if frame.scrollback != self.scrollback {
            self.history_moved = true;
        }
        self.generation = frame.generation;
        self.scrollback = frame.scrollback;
        self.cursor = frame.cursor;
        self.title = frame.title;
        self.cwd = frame.cwd;
        self.modes = frame.modes.unwrap_or_default();
        self.view = frame.view.unwrap_or_default();
        self.input_start = frame.input_start;
        if let Some(summary) = frame.summary {
            self.summary = summary;
        }
        self.framed = true;
    }

    /// Takes history rows that arrived, unless the history moved since they
    /// were asked for.
    pub fn apply_rows(&mut self, rows: TerminalRows) {
        // Kept whatever the rows are worth: the host counts them as sent.
        for style in rows.styles {
            self.styles.insert(style.id, style);
        }
        if rows.generation != self.generation {
            return;
        }
        for row in &rows.rows {
            if row.y < self.scrollback {
                self.history.insert(row.y, Row::decode(row));
            }
        }
        self.history_moved = true;
    }

    /// The row at `row` of the whole history: fetched history, then the
    /// screen; None for history not fetched.
    pub fn row(&self, row: u64) -> Option<&Row> {
        match row.checked_sub(self.scrollback) {
            Some(screen) => self.lines.get(screen as usize),
            None => self.history.get(&row),
        }
    }

    /// History rows from `first`, `count` of them, that are not held.
    pub fn missing(&self, first: u64, count: u64) -> Vec<u64> {
        let end = (first + count).min(self.scrollback);
        (first..end)
            .filter(|row| !self.history.contains_key(row))
            .collect()
    }

    /// What moved since the app last took it, or everything with `whole`.
    pub fn take(&mut self, whole: bool) -> Moved {
        let links = links::of_screen(self);
        let full = whole || std::mem::take(&mut self.full);
        let mut changed: BTreeSet<u32> = std::mem::take(&mut self.dirty);
        for (index, links) in links.iter().enumerate() {
            if self.handed_links.get(index) != Some(links) {
                changed.insert(index as u32);
            }
        }
        if full {
            changed = (0..self.rows).collect();
        }
        let lines = changed
            .into_iter()
            .filter(|index| (*index as usize) < self.lines.len())
            .map(|index| {
                let row = &self.lines[index as usize];
                let line = self.line(
                    row,
                    self.scrollback + u64::from(index),
                    links[index as usize].clone(),
                );
                (index, line)
            })
            .collect();
        self.handed_links = links;
        Moved {
            full,
            lines,
            history: std::mem::take(&mut self.history_moved),
        }
    }

    /// History lines held from `first`, `count` of them.
    pub fn history_lines(&self, first: u64, count: u64) -> Vec<(u64, TerminalLine)> {
        let end = (first + count).min(self.scrollback);
        let rows: Vec<(u64, &Row)> = (first..end)
            .filter_map(|row| self.history.get(&row).map(|held| (row, held)))
            .collect();
        let links = links::of_rows(&rows, &self.summary.cwd);
        rows.iter()
            .zip(links)
            .map(|((at, row), links)| (*at, self.line(row, *at, links)))
            .collect()
    }

    /// A row as the app draws it. A full-screen program's rows carry no
    /// marks: the command they would name is the program itself.
    fn line(&self, row: &Row, at: u64, links: Vec<TerminalLink>) -> TerminalLine {
        TerminalLine {
            spans: spans(row, &self.styles),
            wrapped: row.wrapped,
            mark: row
                .mark
                .as_ref()
                .filter(|_| !self.modes.alt_screen)
                .map(|mark| TerminalMarkView {
                    command: mark.command.clone(),
                    exit_code: mark.exit_code,
                    duration_ms: mark.duration_ms,
                    row: at,
                }),
            links,
        }
    }

    /// The style a cell's text is drawn in.
    pub fn style(&self, id: u32) -> TerminalStyle {
        self.styles.get(&id).cloned().unwrap_or_default()
    }

    pub fn cursor_view(&self) -> Option<TerminalCursorView> {
        self.cursor.as_ref().map(|cursor| TerminalCursorView {
            column: cursor.x,
            line: cursor.y,
            shape: match cursor.shape {
                1 => TerminalCursorShape::Bar,
                2 => TerminalCursorShape::Underline,
                _ => TerminalCursorShape::Block,
            },
            blinking: cursor.blinking,
        })
    }

    /// The text from `start` to `end`, both inclusive cells on the whole
    /// history, as a copy gives it: each row's trailing blanks dropped,
    /// soft-wrapped rows joined into one line. The rows are all held: a
    /// copy fetches those that are not first.
    pub fn text(&self, start: TerminalPoint, end: TerminalPoint) -> String {
        let (start, end) = ordered(start, end);
        let mut text = String::new();
        for at in start.row..=end.row {
            let Some(row) = self.row(at) else { continue };
            let mut from = if at == start.row {
                start.column as usize
            } else {
                0
            };
            while from > 0 && row.cell(from).kind == CellKind::WideTail {
                from -= 1;
            }
            let to = if at == end.row {
                end.column as usize + 1
            } else {
                usize::MAX
            };
            let piece = row.text(from, to);
            let joins = row.wrapped && at != end.row;
            if joins {
                text.push_str(&piece);
            } else {
                text.push_str(piece.trim_end());
                if at != end.row {
                    text.push('\n');
                }
            }
        }
        text
    }

    /// The word at `point`, across soft wraps: what a long press selects.
    /// None on a blank.
    pub fn word_at(&self, point: TerminalPoint) -> Option<(TerminalPoint, TerminalPoint)> {
        let row = self.row(point.row)?;
        let mut column = point.column as usize;
        while column > 0 && row.cell(column).kind == CellKind::WideTail {
            column -= 1;
        }
        if !in_word(&row.cell(column)) {
            return None;
        }
        let mut start = TerminalPoint {
            row: point.row,
            column: column as u32,
        };
        while let Some(before) = self.before(start) {
            let cell = self.row(before.row)?.cell(before.column as usize);
            if !in_word(&cell) {
                break;
            }
            start = before;
        }
        let mut end = TerminalPoint {
            row: point.row,
            column: column as u32,
        };
        while let Some(after) = self.after(end) {
            let cell = self.row(after.row)?.cell(after.column as usize);
            if !in_word(&cell) {
                break;
            }
            end = after;
        }
        // A wide character's tail belongs to the selection too.
        if self
            .row(end.row)
            .is_some_and(|row| row.cell(end.column as usize).kind == CellKind::Wide)
        {
            end.column += 1;
        }
        Some((start, end))
    }

    /// The character before `point` on its line, across a soft wrap.
    fn before(&self, point: TerminalPoint) -> Option<TerminalPoint> {
        let mut at = point;
        loop {
            if at.column > 0 {
                at.column -= 1;
            } else {
                let above = self.row(at.row.checked_sub(1)?)?;
                if !above.wrapped {
                    return None;
                }
                at = TerminalPoint {
                    row: at.row - 1,
                    column: self.cols.saturating_sub(1),
                };
            }
            let row = self.row(at.row)?;
            if row.cell(at.column as usize).holds() {
                return Some(at);
            }
        }
    }

    /// The character after `point` on its line, across a soft wrap.
    fn after(&self, point: TerminalPoint) -> Option<TerminalPoint> {
        let mut at = point;
        loop {
            if at.column + 1 < self.cols {
                at.column += 1;
            } else {
                if !self.row(at.row)?.wrapped {
                    return None;
                }
                at = TerminalPoint {
                    row: at.row + 1,
                    column: 0,
                };
            }
            let row = self.row(at.row)?;
            if row.cell(at.column as usize).holds() {
                return Some(at);
            }
        }
    }

    /// The arrows that move the cursor to a tap at `line`, `column` of the
    /// screen, in the command being typed: negative for ←, positive for →.
    /// None when the shell is not taking a command, or the tap is not in
    /// it.
    ///
    /// The command runs from where the shell says its input starts, on
    /// through soft-wrapped rows, to its last character; a tap past that
    /// goes to its end. A grey suggestion after the cursor is not part of
    /// it, since → would take the suggestion rather than move.
    pub fn arrows_to(&self, line: u32, column: u32) -> Option<i64> {
        let typed = self.typed()?;
        if line < typed.first_row
            || line > typed.last_row
            || line == typed.first_row && column < typed.first_column
        {
            return None;
        }
        let target = typed
            .index_of(line, column)
            .map_or(typed.end, |index| index.min(typed.end));
        Some(target as i64 - typed.at as i64)
    }

    /// How many characters of the command being typed are before the cursor
    /// and after it: as far as ← and → move it.
    pub fn cursor_room(&self) -> Option<(u32, u32)> {
        let typed = self.typed()?;
        Some((typed.at as u32, (typed.end - typed.at) as u32))
    }

    fn typed(&self) -> Option<Typed> {
        if self.modes.alt_screen {
            return None;
        }
        let start = self.input_start.as_ref()?;
        let cursor = self.cursor.as_ref()?;
        // Every character position of the input, in order.
        let mut cells: Vec<(u32, u32, Cell)> = Vec::new();
        let mut y = start.y;
        let mut x = start.x;
        loop {
            let row = self.lines.get(y as usize)?;
            // A wide character that does not fit at the margin goes to the
            // next row: the terminal leaves a spacer, and a shell that
            // lays its line out itself (zsh) pads with a blank, which is
            // no character of the command either.
            let padded = row.wrapped
                && self
                    .lines
                    .get(y as usize + 1)
                    .is_some_and(|next| next.cell(0).kind == CellKind::Wide);
            while x < self.cols {
                let cell = row.cell(x as usize);
                let pad = padded && x + 1 == self.cols && cell.is_blank();
                if cell.holds() && !pad {
                    cells.push((y, x, cell));
                }
                x += 1;
            }
            if !row.wrapped || y + 1 >= self.rows {
                break;
            }
            y += 1;
            x = 0;
        }
        let mut typed = Typed {
            first_row: start.y,
            first_column: start.x,
            last_row: y,
            at: 0,
            end: cells.len(),
            cells,
        };
        let at = typed.index_of(cursor.y, cursor.x)?;
        let mut end = typed.without_right_prompt(at, self.cols);
        while end > 0 {
            let (_, _, cell) = &typed.cells[end - 1];
            let suggested = end > at && self.suggested(cell.style);
            if !cell.is_blank() && !suggested {
                break;
            }
            end -= 1;
        }
        typed.at = at;
        typed.end = end.max(at);
        Some(typed)
    }

    /// A style shells draw a grey suggestion in: faint, or the palette's
    /// bright black or one of its greys.
    fn suggested(&self, style: u32) -> bool {
        let style = self.style(style);
        if style.flags & 4 != 0 {
            return true;
        }
        match style.fg.and_then(|fg| fg.of) {
            Some(terminal_color::Of::Palette(index)) => index == 8 || (232..=250).contains(&index),
            _ => false,
        }
    }
}

/// The command being typed, as it lies on the screen.
struct Typed {
    first_row: u32,
    first_column: u32,
    last_row: u32,
    /// Its characters in order, each with its row and column.
    cells: Vec<(u32, u32, Cell)>,
    /// The character the cursor is on.
    at: usize,
    /// Past its last character.
    end: usize,
}

impl Typed {
    /// Past its last character but for a prompt the shell draws at the right
    /// of the line, which no mark tells from the command: text after the
    /// cursor that stands apart from it and ends at the margin. Shells take
    /// it away before a command comes near it, so a command on more than one
    /// row has none.
    fn without_right_prompt(&self, at: usize, cols: u32) -> usize {
        let drawn = |index: &usize| !self.cells[*index].2.is_blank();
        let Some(last) = (at..self.end).rev().find(drawn) else {
            return self.end;
        };
        // zsh leaves the margin's own column blank.
        if self.first_row != self.last_row || self.cells[last].1 + 2 < cols {
            return self.end;
        }
        (at..last)
            .find(|i| !drawn(i) && !drawn(&(i + 1)))
            .unwrap_or(self.end)
    }

    /// The character at a cell, or the first after it: a wide character's
    /// second cell is the character, and a spacer is the character it was
    /// left for.
    fn index_of(&self, y: u32, x: u32) -> Option<usize> {
        self.cells.iter().position(|(cy, cx, cell)| {
            let last = if cell.kind == CellKind::Wide {
                cx + 1
            } else {
                *cx
            };
            (*cy, last) >= (y, x)
        })
    }
}

fn in_word(cell: &Cell) -> bool {
    !cell.is_blank()
        && !cell.text.chars().any(|c| {
            matches!(
                c,
                '"' | '\'' | '`' | '(' | ')' | '[' | ']' | '{' | '}' | '<' | '>' | '|' | ',' | ';'
            )
        })
}

fn ordered(a: TerminalPoint, b: TerminalPoint) -> (TerminalPoint, TerminalPoint) {
    if (a.row, a.column) <= (b.row, b.column) {
        (a, b)
    } else {
        (b, a)
    }
}
