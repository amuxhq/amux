//! A message being written, as the composer draws it: its words styled as
//! they will read, its files as chips, and a long quote folded while the
//! caret is outside it.

use app_core::kit::FILE;
use app_core::message::Chip;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ui_format::Segment;
use unicode_segmentation::UnicodeSegmentation as _;

use super::field::Editor;
use crate::chat::rows::chip;
use crate::text::{self, push};
use crate::theme::Theme;

/// Most lines the composer grows to before it scrolls.
pub const COMPOSER_LINES: usize = 6;

/// The words and files in order, each file as the core shows it and
/// whether it is still on its way.
fn segments(editor: &Editor, chips: &[Chip]) -> Vec<(Segment, bool)> {
    let mut out = Vec::new();
    let mut files = editor.files().iter();
    for (index, prose) in editor.text().split(FILE).enumerate() {
        if index > 0
            && let Some(file) = files.next()
            && let Some(chip) = chips.iter().find(|chip| chip.file == *file)
        {
            out.push((Segment::Attachment(chip.view.clone()), chip.attaching));
        }
        if !prose.is_empty() {
            out.push((Segment::Text(prose.to_owned()), false));
        }
    }
    out
}

/// A quote drawn on more rows than this folds once the cursor leaves it.
const QUOTE_FOLDS_OVER: usize = 4;
/// The rows of a folded quote still drawn.
const QUOTE_FOLDED_ROWS: usize = 2;
/// The rail a quoted row starts with, in the columns of its `> `.
const RAIL: &str = "│";

/// How one drawn piece of the draft reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Ink {
    bold: bool,
    italic: bool,
    code: bool,
    /// The `*` or `` ` `` that asks for the style: kept, and receding.
    mark: bool,
    quote: bool,
    rail: bool,
    chip: bool,
    /// A chip whose file is still on its way.
    attaching: bool,
    fold: bool,
}

impl Ink {
    fn style(self, theme: Theme) -> Style {
        if self.attaching {
            return theme.chip_raised().fg(theme.color(theme.tokens.warning));
        }
        if self.chip {
            return theme.chip_raised();
        }
        if self.rail || self.fold || self.mark {
            return theme.faint();
        }
        let mut style = if self.code {
            theme.code()
        } else if self.quote {
            theme.muted()
        } else {
            theme.text()
        };
        if self.bold {
            style = style.add_modifier(Modifier::BOLD);
        }
        if self.italic {
            style = style.add_modifier(Modifier::ITALIC);
        }
        style
    }
}

/// A piece of a drawn row. `at` counts as the cursor does; `chars` is what
/// it covers of the draft, none for what only the drawing adds.
#[derive(Clone, Debug)]
struct Cell {
    shown: String,
    width: usize,
    at: usize,
    chars: usize,
    ink: Ink,
}

impl Cell {
    fn rail(at: usize) -> Cell {
        Cell {
            shown: format!("{RAIL} "),
            width: 2,
            at,
            chars: 0,
            ink: Ink {
                rail: true,
                ..Ink::default()
            },
        }
    }
}

/// The ink of every character of the draft, as every client reads it
/// ([`ui_format::draft_inks`]).
fn inks(text: &str) -> Vec<Ink> {
    ui_format::draft_inks(text)
        .into_iter()
        .map(|ink| Ink {
            bold: ink.bold,
            italic: ink.italic,
            code: ink.code,
            mark: ink.mark,
            quote: ink.quote,
            rail: ink.rail,
            ..Ink::default()
        })
        .collect()
}

/// The draft's quotes, each a run of lines starting `>`, as the characters
/// from the first's start to the last's end.
fn quote_blocks(text: &str) -> Vec<(usize, usize)> {
    let mut blocks: Vec<(usize, usize)> = Vec::new();
    let mut start = 0;
    let mut open = false;
    for line in text.split('\n') {
        let chars = line.chars().count();
        if line.starts_with('>') {
            match blocks.last_mut() {
                Some(block) if open => block.1 = start + chars,
                _ => blocks.push((start, start + chars)),
            }
            open = true;
        } else {
            open = false;
        }
        start += chars + 1;
    }
    blocks
}

/// The draft as rows at `room`. A line too long for its row breaks after
/// its last space, so a word moves down whole and only a word wider than
/// the row is cut. A secret is cut at the edge and styled not at all: its
/// spaces and marks would show. A long quote the cursor is outside folds.
fn draft_rows(editor: &Editor, chips: &[Chip], room: usize) -> Vec<Vec<Cell>> {
    let inks = if editor.secret {
        Vec::new()
    } else {
        inks(editor.text())
    };
    let ink_at = |at: usize| inks.get(at).copied().unwrap_or_default();
    let mut rows: Vec<Vec<Cell>> = vec![Vec::new()];
    let mut used = 0usize;
    let mut at = 0usize;
    // Just after this row's last space: its cells and width to there.
    let mut after_space: Option<(usize, usize)> = None;
    for (segment, attaching) in segments(editor, chips) {
        match segment {
            Segment::Text(text) => {
                for grapheme in text.graphemes(true) {
                    let chars = grapheme.chars().count();
                    if grapheme == "\n" || grapheme == "\r\n" {
                        rows.last_mut().expect("a row").push(Cell {
                            shown: String::new(),
                            width: 0,
                            at,
                            chars,
                            ink: Ink::default(),
                        });
                        rows.push(Vec::new());
                        used = 0;
                        after_space = None;
                        at += chars;
                        continue;
                    }
                    let ink = ink_at(at);
                    let shown = if editor.secret {
                        "•"
                    } else if ink.rail {
                        RAIL
                    } else {
                        grapheme
                    };
                    let width = text::str_width(shown);
                    if used + width > room {
                        // A quoted line's later rows carry its rail too.
                        let rail = ink.quote && room > 4;
                        let indent = if rail { 2 } else { 0 };
                        let mut row = if rail {
                            vec![Cell::rail(at)]
                        } else {
                            Vec::new()
                        };
                        match after_space.take() {
                            Some((cells, before)) if indent + used - before + width <= room => {
                                let current = rows.last_mut().expect("a row");
                                row.extend(current.split_off(cells));
                                used = indent + used - before;
                            }
                            _ => used = indent,
                        }
                        if let (true, Some(next)) = (rail, row.get(1).map(|cell| cell.at)) {
                            row[0].at = next;
                        }
                        rows.push(row);
                    }
                    let row = rows.last_mut().expect("a row");
                    row.push(Cell {
                        shown: shown.to_owned(),
                        width,
                        at,
                        chars,
                        ink,
                    });
                    used += width;
                    at += chars;
                    if !editor.secret && grapheme.trim().is_empty() {
                        after_space = Some((row.len(), used));
                    }
                }
            }
            Segment::Attachment(view) => {
                let words = chip(&view);
                // A file still on its way says so inside its chip.
                let words = match attaching {
                    true => format!("[⋯ {}", words.trim_start_matches('[')),
                    false => words,
                };
                let shown = text::ellipsize(&words, room);
                let width = text::str_width(&shown);
                if used > 0 && used + width > room {
                    rows.push(Vec::new());
                    used = 0;
                    after_space = None;
                }
                rows.last_mut().expect("a row").push(Cell {
                    shown,
                    width,
                    at,
                    chars: 1,
                    ink: Ink {
                        chip: true,
                        attaching,
                        ..Ink::default()
                    },
                });
                used += width;
                at += 1;
            }
        }
    }
    if !editor.secret {
        fold_quotes(&mut rows, editor);
    }
    rows
}

/// Folds each long quote the cursor is outside to its first rows and a
/// count of the rest. The count's position is the first row it hides, so a
/// click on it puts the cursor there and opens the quote.
fn fold_quotes(rows: &mut Vec<Vec<Cell>>, editor: &Editor) {
    let cursor = editor.cursor_chars();
    for (start, end) in quote_blocks(editor.text()).into_iter().rev() {
        if (start..=end).contains(&cursor) {
            continue;
        }
        let inside = |row: &Vec<Cell>| {
            row.iter()
                .find(|cell| cell.chars > 0)
                .is_some_and(|cell| (start..end).contains(&cell.at))
        };
        let Some(first) = rows.iter().position(inside) else {
            continue;
        };
        let count = rows[first..].iter().take_while(|row| inside(row)).count();
        if count <= QUOTE_FOLDS_OVER {
            continue;
        }
        let hidden = count - QUOTE_FOLDED_ROWS;
        let at = rows[first + QUOTE_FOLDED_ROWS]
            .iter()
            .find(|cell| cell.chars > 0)
            .map_or(start, |cell| cell.at);
        let words = format!("… {hidden} more lines");
        let fold = vec![
            Cell::rail(at),
            Cell {
                width: text::str_width(&words),
                shown: words,
                at,
                chars: 0,
                ink: Ink {
                    fold: true,
                    ..Ink::default()
                },
            },
        ];
        rows.splice(first + QUOTE_FOLDED_ROWS..first + count, [fold]);
    }
}

/// The quote folded right above the cursor, with nothing but its blank
/// line or two between: one Backspace there takes the quote and the gap, as
/// characters `from..to`, rather than a line break no one can see.
pub fn folded_quote_above(editor: &Editor, chips: &[Chip], width: usize) -> Option<(usize, usize)> {
    let cursor = editor.cursor_chars();
    let chars: Vec<char> = editor.text().chars().collect();
    let (start, end) = quote_blocks(editor.text())
        .into_iter()
        .take_while(|(_, end)| *end < cursor)
        .last()?;
    let gap = &chars[end..cursor];
    if gap.is_empty() || gap.len() > 2 || gap.iter().any(|c| *c != '\n') {
        return None;
    }
    let room = width.saturating_sub(2).max(1);
    draft_rows(editor, chips, room)
        .iter()
        .flatten()
        .any(|cell| cell.ink.fold && (start..end).contains(&cell.at))
        .then_some((start, cursor))
}

/// The draft position under a click in the composer: `row` and `col` count
/// from the first wrapped line and the first column after the prompt mark,
/// wrapped at `width` as [`editor_lines`] wraps, so a click never lands
/// inside a character. The answer is a count of characters, an attachment's
/// placeholder one.
pub fn cursor_at(
    editor: &Editor,
    chips: &[Chip],
    width: usize,
    target_row: usize,
    target_col: usize,
) -> usize {
    let room = width.saturating_sub(2).max(1);
    let rows = draft_rows(editor, chips, room);
    let end = editor.text().chars().count();
    let Some(row) = rows.get(target_row) else {
        return end;
    };
    let mut used = 0usize;
    for cell in row {
        if cell.ink.fold || cell.width == 0 {
            return cell.at;
        }
        if cell.chars > 0 && used + cell.width > target_col {
            return cell.at;
        }
        used += cell.width;
    }
    // Past the end of the words: the end of the draft, or of a wrapped row.
    if target_row + 1 == rows.len() {
        end
    } else {
        row.last().map_or(end, |cell| cell.at + cell.chars)
    }
}

/// The composer's lines at `width` and where its cursor is: text runs and
/// attachment chips at their places, a chip one cursor position.
pub fn editor_lines(
    editor: &Editor,
    chips: &[Chip],
    placeholder: &str,
    width: usize,
    theme: Theme,
) -> (Vec<Line<'static>>, (usize, usize)) {
    let lead = "▎ ";
    let room = width.saturating_sub(2).max(1);
    if editor.is_empty() {
        let mut line = Line::from(Span::styled(lead, theme.attention()));
        push(&mut line, placeholder, theme.muted(), width);
        return (vec![line], (0, 2));
    }
    let rows = draft_rows(editor, chips, room);
    let cursor = editor.cursor_chars();
    let mut position = None;
    let lines = rows
        .iter()
        .enumerate()
        .map(|(i, row)| {
            let mut line = Line::from(Span::styled(
                if i == 0 { lead } else { "  " },
                theme.attention(),
            ));
            let mut used = 0;
            for cell in row {
                if position.is_none() && cell.chars > 0 && cell.at == cursor {
                    position = Some((i, used));
                }
                if !cell.shown.is_empty() {
                    line.spans
                        .push(Span::styled(cell.shown.clone(), cell.ink.style(theme)));
                }
                used += cell.width;
            }
            line
        })
        .collect();
    let (row, col) = position.unwrap_or_else(|| {
        let last = rows.len() - 1;
        (last, rows[last].iter().map(|cell| cell.width).sum())
    });
    (lines, (row, col + 2))
}

#[cfg(test)]
mod tests {
    use ratatui::style::{Modifier, Style};

    use super::{Editor, cursor_at, editor_lines, folded_quote_above};
    use crate::theme::{ColorMode, Theme};

    const THEME: Theme = Theme::dark(ColorMode::TrueColor);

    fn drafted(words: &str, cursor: usize) -> Editor {
        let mut editor = Editor::default();
        editor.set(words, Vec::new());
        editor.set_cursor_chars(cursor);
        editor
    }

    /// The rows drawn, without the mark at their start.
    fn shown(editor: &Editor, width: usize) -> Vec<String> {
        let (lines, _) = editor_lines(editor, &[], "", width, THEME);
        lines
            .iter()
            .map(|line| {
                let words: String = line
                    .spans
                    .iter()
                    .map(|span| span.content.as_ref())
                    .collect();
                words.chars().skip(2).collect()
            })
            .collect()
    }

    /// The style of the character at `at` on the only row.
    fn style_at(editor: &Editor, at: usize) -> Style {
        let (lines, _) = editor_lines(editor, &[], "", 80, THEME);
        let mut seen = 0;
        for span in lines[0].spans.iter().skip(1) {
            let count = span.content.chars().count();
            if at < seen + count {
                return span.style;
            }
            seen += count;
        }
        panic!("no character {at}");
    }

    #[test]
    fn bold_and_italic_show_styled_with_their_marks_kept() {
        let editor = drafted("a **bold** and *slant* word", 0);
        assert_eq!(shown(&editor, 80), ["a **bold** and *slant* word"]);
        assert!(style_at(&editor, 4).add_modifier.contains(Modifier::BOLD));
        assert!(!style_at(&editor, 2).add_modifier.contains(Modifier::BOLD));
        assert_eq!(style_at(&editor, 2).fg, THEME.faint().fg, "a mark recedes");
        assert!(
            style_at(&editor, 16)
                .add_modifier
                .contains(Modifier::ITALIC)
        );
    }

    #[test]
    fn inline_code_is_styled_and_arithmetic_is_not() {
        let editor = drafted("run `make` now", 0);
        assert_eq!(style_at(&editor, 5).fg, THEME.code().fg);
        assert_eq!(style_at(&editor, 4).fg, THEME.faint().fg);
        let sums = drafted("2 * 3 * 4 and **open", 0);
        for at in 0..20 {
            let style = style_at(&sums, at);
            assert!(
                !style
                    .add_modifier
                    .intersects(Modifier::ITALIC | Modifier::BOLD)
            );
        }
    }

    #[test]
    fn a_secret_is_never_styled_or_folded() {
        let mut editor = drafted("> **a** b\n> c\n> d\n> e\n> f\n> g\n\nh", 0);
        editor.secret = true;
        let drawn = shown(&editor, 80);
        assert_eq!(drawn.len(), 8);
        assert!(drawn[0].chars().all(|c| c == '•'), "{drawn:?}");
    }

    #[test]
    fn a_quote_draws_on_a_rail_and_its_wrapped_lines_keep_it() {
        let editor = drafted("> one two three four five six\n\nreply", 35);
        assert_eq!(
            shown(&editor, 18),
            ["│ one two three ", "│ four five six", "", "reply"]
        );
    }

    #[test]
    fn a_long_quote_folds_once_the_cursor_is_outside_it() {
        let words = "> one\n> two\n> three\n> four\n> five\n> six\n\nreply";
        let outside = drafted(words, words.chars().count());
        assert_eq!(
            shown(&outside, 40),
            ["│ one", "│ two", "│ … 4 more lines", "", "reply"]
        );
        assert_eq!(
            cursor_at(&outside, &[], 40, 2, 3),
            12,
            "a click on the count opens at the first row it hides"
        );
        assert_eq!(
            shown(&drafted(words, 3), 40).len(),
            8,
            "the cursor is in it"
        );
    }

    #[test]
    fn a_short_quote_never_folds() {
        let words = "> one\n> two\n> three\n> four\n\nreply";
        assert_eq!(shown(&drafted(words, words.len()), 40).len(), 6);
    }

    #[test]
    fn one_backspace_below_a_folded_quote_removes_it() {
        let quote = "> one\n> two\n> three\n> four\n> five\n> six";
        let words = format!("{quote}\n\nreply");
        let start = quote.chars().count() + 2;
        let mut editor = drafted(&words, start);
        let (from, to) = folded_quote_above(&editor, &[], 40).expect("a folded quote above");
        editor.remove_chars(from, to);
        assert_eq!(editor.text(), "reply");
        let editor = drafted(&words, start + 2);
        assert_eq!(
            folded_quote_above(&editor, &[], 40),
            None,
            "mid-reply it is a Backspace"
        );
    }

    #[test]
    fn a_click_past_a_wrapped_row_lands_after_its_last_character() {
        assert_eq!(
            cursor_at(&drafted("abcdefghijklmnop", 0), &[], 12, 0, 11),
            10
        );
    }
}
