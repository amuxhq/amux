//! The screen frozen for a report of a problem, as the report carries it:
//! `frame.txt`, the cells as text to read, and `frame.json`, the same
//! cells with their colours and styles, from which a picture can be drawn
//! later (`amux-shot frame`) without a font in this binary. A terminal
//! frame has no pixels, so marks and sizes are in cells.

use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Modifier};
use serde_json::json;

use crate::dotted::DOTTED;
use crate::text;
use crate::theme::Theme;

/// The frozen cells with these areas blanked, as a mark hidden by the
/// person asks.
pub(crate) fn blanked(frame: &Buffer, hidden: &[Rect]) -> Buffer {
    let mut frame = frame.clone();
    for area in hidden {
        let area = area.intersection(frame.area);
        for y in area.top()..area.bottom() {
            for x in area.left()..area.right() {
                frame[(x, y)].reset();
            }
        }
    }
    frame
}

/// The rectangle two corners span, both included.
pub(crate) fn spanned(a: Position, b: Position) -> Rect {
    let (left, right) = (a.x.min(b.x), a.x.max(b.x));
    let (top, bottom) = (a.y.min(b.y), a.y.max(b.y));
    Rect::new(left, top, right - left + 1, bottom - top + 1)
}

/// A mark shows as its cells reversed, so what it marks stays readable.
pub(crate) fn highlight(buffer: &mut Buffer, area: Rect) {
    for y in area.top()..area.bottom() {
        for x in area.left()..area.right() {
            let cell = &mut buffer[(x, y)];
            let style = cell.style().add_modifier(Modifier::REVERSED);
            cell.set_style(style);
        }
    }
}

/// The frozen cells as lines of text, trailing blanks dropped.
pub(crate) fn frame_text(frame: &Buffer) -> String {
    let mut out = String::new();
    for y in frame.area.top()..frame.area.bottom() {
        let mut line = String::new();
        let mut skip = 0;
        for x in frame.area.left()..frame.area.right() {
            if skip > 0 {
                skip -= 1;
                continue;
            }
            let symbol = frame[(x, y)].symbol();
            skip = text::str_width(symbol).saturating_sub(1);
            line.push_str(symbol);
        }
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

/// The frozen cells with what they were drawn in: each row as runs of
/// cells sharing one style, from their first column. A blank cell on the
/// same ground joins the run before it, its ink being invisible, so words
/// stay in one run with the spaces between them. A colour is `#rrggbb`,
/// `ansi:N` for one of the terminal's own numbered colours, or `default`
/// for the terminal's own ink or ground, whose values `default` gives as
/// this client's palette had them.
pub(crate) fn frame_cells(frame: &Buffer, theme: Theme) -> serde_json::Value {
    let hex = |(red, green, blue): (u8, u8, u8)| format!("#{red:02x}{green:02x}{blue:02x}");
    let rows: Vec<serde_json::Value> = (frame.area.top()..frame.area.bottom())
        .map(|y| {
            let mut runs: Vec<serde_json::Value> = Vec::new();
            let mut current: Option<(u16, String, Color, Color, Modifier)> = None;
            let mut skip = 0;
            for x in frame.area.left()..frame.area.right() {
                if skip > 0 {
                    skip -= 1;
                    continue;
                }
                let cell = &frame[(x, y)];
                let symbol = cell.symbol();
                skip = text::str_width(symbol).saturating_sub(1);
                let style = (cell.fg, cell.bg, cell.modifier);
                let drawn_on_blank =
                    Modifier::UNDERLINED | DOTTED | Modifier::REVERSED | Modifier::CROSSED_OUT;
                let blank =
                    |modifier: Modifier| symbol == " " && !modifier.intersects(drawn_on_blank);
                match &mut current {
                    Some((_, text, fg, bg, modifier))
                        if (*fg, *bg, *modifier) == style
                            || (*bg == cell.bg && blank(cell.modifier) && blank(*modifier)) =>
                    {
                        text.push_str(symbol);
                    }
                    _ => {
                        runs.extend(current.take().map(run));
                        current = Some((x, symbol.to_owned(), style.0, style.1, style.2));
                    }
                }
            }
            runs.extend(current.map(run));
            serde_json::Value::Array(runs)
        })
        .collect();
    json!({
        "width": frame.area.width,
        "height": frame.area.height,
        "default": {
            "fg": hex(theme.tokens.text.rgb),
            "bg": hex(theme.tokens.background.rgb),
        },
        "rows": rows,
    })
}

fn run((x, text, fg, bg, modifier): (u16, String, Color, Color, Modifier)) -> serde_json::Value {
    let mut out = json!({ "x": x, "text": text, "fg": color_name(fg), "bg": color_name(bg) });
    let styles: Vec<&str> = [
        (Modifier::BOLD, "bold"),
        (Modifier::DIM, "dim"),
        (Modifier::ITALIC, "italic"),
        (Modifier::UNDERLINED, "underlined"),
        (DOTTED, "dotted"),
        (Modifier::REVERSED, "reversed"),
        (Modifier::CROSSED_OUT, "crossed_out"),
        (Modifier::HIDDEN, "hidden"),
    ]
    .into_iter()
    .filter(|(flag, _)| modifier.contains(*flag))
    .map(|(_, name)| name)
    .collect();
    if !styles.is_empty() {
        out["styles"] = json!(styles);
    }
    out
}

fn color_name(color: Color) -> String {
    let ansi = |index: u8| format!("ansi:{index}");
    match color {
        Color::Reset => "default".to_owned(),
        Color::Rgb(red, green, blue) => format!("#{red:02x}{green:02x}{blue:02x}"),
        Color::Indexed(index) => ansi(index),
        Color::Black => ansi(0),
        Color::Red => ansi(1),
        Color::Green => ansi(2),
        Color::Yellow => ansi(3),
        Color::Blue => ansi(4),
        Color::Magenta => ansi(5),
        Color::Cyan => ansi(6),
        Color::Gray => ansi(7),
        Color::DarkGray => ansi(8),
        Color::LightRed => ansi(9),
        Color::LightGreen => ansi(10),
        Color::LightYellow => ansi(11),
        Color::LightBlue => ansi(12),
        Color::LightMagenta => ansi(13),
        Color::LightCyan => ansi(14),
        Color::White => ansi(15),
    }
}

#[cfg(test)]
mod tests {
    use ratatui::buffer::Buffer;
    use ratatui::layout::{Position, Rect};

    use super::{frame_text, spanned};

    #[test]
    fn a_drag_spans_both_corners_whichever_way_it_went() {
        let up_left = spanned(Position::new(9, 7), Position::new(2, 3));
        assert_eq!(up_left, Rect::new(2, 3, 8, 5));
        assert_eq!(
            spanned(Position::new(4, 4), Position::new(4, 4)),
            Rect::new(4, 4, 1, 1)
        );
    }

    #[test]
    fn the_frame_text_is_the_cells_without_trailing_blanks() {
        let mut frame = Buffer::empty(Rect::new(0, 0, 6, 2));
        frame.set_string(0, 0, "amux", ratatui::style::Style::default());
        frame.set_string(1, 1, "日本", ratatui::style::Style::default());
        assert_eq!(frame_text(&frame), "amux\n 日本\n");
    }
}
