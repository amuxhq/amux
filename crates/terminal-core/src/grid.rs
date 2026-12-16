//! Rows as the wire carries them: runs of cells in one style, each style
//! named by a number the view was sent once.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use ghostty_vt::{Color, Row, Style, Underline, Width};
use wire::experimental::{
    TerminalColor, TerminalCommandMark, TerminalRow, TerminalRun, TerminalRunKind, TerminalStyle,
    TerminalUnderline, terminal_color,
};

/// The styles one view has been sent, by the number it knows each by.
/// Style 0 is the default style, which is never sent.
#[derive(Default)]
pub struct Styles {
    ids: HashMap<Style, u32>,
}

/// More styles than this and the view starts afresh with a full frame:
/// a program cycling through true colours would otherwise grow it forever.
const MAX_STYLES: usize = 4096;

impl Styles {
    pub fn full(&self) -> bool {
        self.ids.len() > MAX_STYLES
    }

    pub fn clear(&mut self) {
        self.ids.clear();
    }

    /// The style's number, adding it to `sent` when this view has not been
    /// sent it before.
    fn id(&mut self, style: &Style, sent: &mut Vec<TerminalStyle>) -> u32 {
        if style.is_default() {
            return 0;
        }
        if let Some(id) = self.ids.get(style) {
            return *id;
        }
        let id = self.ids.len() as u32 + 1;
        self.ids.insert(*style, id);
        sent.push(encode_style(id, style));
        id
    }
}

/// A row and the command mark on it, as a hash: what a view holds is the
/// same exactly when the hashes are.
pub fn row_hash(row: &Row, mark: Option<&TerminalCommandMark>) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    row.text.hash(&mut hasher);
    for cell in &row.cells {
        (cell.start, cell.end, cell.width, cell.style).hash(&mut hasher);
    }
    row.wrap.hash(&mut hasher);
    if let Some(mark) = mark {
        (&mark.command, mark.exit_code, mark.duration_ms).hash(&mut hasher);
    }
    hasher.finish()
}

/// The row as runs: blank cells after the last with text or colour left
/// out, a wide or many-scalar character a run of its own, every other run
/// one Unicode scalar per cell.
pub fn encode_row(
    y: u64,
    row: &Row,
    mark: Option<TerminalCommandMark>,
    styles: &mut Styles,
    sent: &mut Vec<TerminalStyle>,
) -> TerminalRow {
    let end = row
        .cells
        .iter()
        .rposition(|c| c.start != c.end && row.cell_text(c) != " " || !c.style.is_default())
        .map_or(0, |i| i + 1);
    let mut runs: Vec<TerminalRun> = Vec::new();
    for cell in &row.cells[..end] {
        let text = row.cell_text(cell);
        let style = styles.id(&cell.style, sent);
        let kind = match cell.width {
            Width::SpacerTail => continue,
            Width::SpacerHead => TerminalRunKind::Spacer,
            Width::Wide => TerminalRunKind::Wide,
            _ if text.chars().count() > 1 => TerminalRunKind::Cluster,
            _ => TerminalRunKind::Narrow,
        };
        // A cell never written, or a spacer, draws as a blank.
        let text = if text.is_empty() || kind == TerminalRunKind::Spacer {
            " "
        } else {
            text
        };
        match runs.last_mut() {
            Some(run)
                if kind == TerminalRunKind::Narrow
                    && run.kind == kind as i32
                    && run.style == style =>
            {
                run.text.push_str(text);
            }
            _ => runs.push(TerminalRun {
                text: text.to_string(),
                style,
                kind: kind as i32,
            }),
        }
    }
    TerminalRow {
        y,
        runs,
        wrapped: row.wrap,
        mark,
    }
}

fn encode_color(color: Color) -> Option<TerminalColor> {
    let of = match color {
        Color::Default => return None,
        Color::Palette(i) => terminal_color::Of::Palette(u32::from(i)),
        Color::Rgb(r, g, b) => {
            terminal_color::Of::Rgb(u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b))
        }
    };
    Some(TerminalColor { of: Some(of) })
}

fn encode_style(id: u32, style: &Style) -> TerminalStyle {
    let mut flags = 0;
    for (on, bit) in [
        (style.bold, 1),
        (style.italic, 2),
        (style.faint, 4),
        (style.blink, 8),
        (style.inverse, 16),
        (style.invisible, 32),
        (style.strikethrough, 64),
    ] {
        if on {
            flags |= bit;
        }
    }
    let underline = match style.underline {
        Underline::None => TerminalUnderline::None,
        Underline::Single => TerminalUnderline::Single,
        Underline::Double => TerminalUnderline::Double,
        Underline::Curly => TerminalUnderline::Curly,
        Underline::Dotted => TerminalUnderline::Dotted,
        Underline::Dashed => TerminalUnderline::Dashed,
    };
    TerminalStyle {
        id,
        fg: encode_color(style.fg),
        bg: encode_color(style.bg),
        underline_color: encode_color(style.underline_color),
        flags,
        underline: underline as i32,
    }
}

/// A row's text as a view shows it: what a capture's reader sees.
pub fn row_text(row: &TerminalRow) -> String {
    let mut text: String = row
        .runs
        .iter()
        .filter(|run| run.kind != TerminalRunKind::Spacer as i32)
        .map(|run| run.text.as_str())
        .collect();
    text.truncate(text.trim_end().len());
    text
}

#[cfg(test)]
mod tests {
    use ghostty_vt::Terminal;

    use super::*;

    fn first_row(bytes: &[u8]) -> (TerminalRow, Vec<TerminalStyle>) {
        let mut t = Terminal::new(20, 2, 100).unwrap();
        t.write(bytes);
        let screen = t.screen().unwrap();
        let mut styles = Styles::default();
        let mut sent = Vec::new();
        (
            encode_row(0, &screen.rows[0], None, &mut styles, &mut sent),
            sent,
        )
    }

    #[test]
    fn runs_split_at_styles_and_wide_characters() {
        let (row, sent) = first_row("ab\x1b[31mcd\x1b[0m日e\u{301}f  ".as_bytes());
        let runs: Vec<(&str, u32, i32)> = row
            .runs
            .iter()
            .map(|r| (r.text.as_str(), r.style, r.kind))
            .collect();
        assert_eq!(
            runs,
            [
                ("ab", 0, TerminalRunKind::Narrow as i32),
                ("cd", 1, TerminalRunKind::Narrow as i32),
                ("日", 0, TerminalRunKind::Wide as i32),
                ("e\u{301}", 0, TerminalRunKind::Cluster as i32),
                ("f", 0, TerminalRunKind::Narrow as i32),
            ]
        );
        assert_eq!(sent.len(), 1);
        assert_eq!(
            sent[0].fg,
            Some(TerminalColor {
                of: Some(terminal_color::Of::Palette(1))
            })
        );
    }

    #[test]
    fn keeps_coloured_blanks_and_drops_plain_ones() {
        let (row, _) = first_row(b"a \x1b[44m  \x1b[0m   ");
        let runs: Vec<&str> = row.runs.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(runs, ["a ", "  "]);
    }

    #[test]
    fn a_style_is_sent_once() {
        let mut t = Terminal::new(20, 2, 100).unwrap();
        t.write(b"\x1b[1mA\x1b[0m\r\n\x1b[1mB");
        let screen = t.screen().unwrap();
        let mut styles = Styles::default();
        let mut sent = Vec::new();
        encode_row(0, &screen.rows[0], None, &mut styles, &mut sent);
        encode_row(1, &screen.rows[1], None, &mut styles, &mut sent);
        assert_eq!(sent.len(), 1);
    }
}
