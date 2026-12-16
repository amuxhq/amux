//! Draft paste thresholds, reply quoting, and live markdown styling runs.

use serde::Serialize;

/// Text pasted into a draft at least this many lines long joins it as one
/// text attachment instead of as words.
pub const PASTE_LINES: usize = 8;
/// Text pasted into a draft at least this many characters long joins it as
/// one text attachment instead of as words.
pub const PASTE_CHARS: usize = 1_000;

/// Whether text arriving in a draft in one paste joins it as one text
/// attachment rather than as words: [`PASTE_LINES`] lines or
/// [`PASTE_CHARS`] characters. A last line break ends a line rather than
/// starting one.
#[uniffi::export]
pub fn pastes_as_attachment(pasted: &str) -> bool {
    pasted.lines().count() >= PASTE_LINES || pasted.chars().count() >= PASTE_CHARS
}

/// The block that quotes `words` into a draft whose text before the cursor
/// is `before`: each line of the words as a markdown `> ` line (an empty
/// one as a bare `>`), on lines of their own with a blank line before them
/// when the draft has words already, and a blank line after, so the reply
/// starts right after the block. Every client quotes this way, the terminal
/// at its cursor and the phones and the Mac at the draft's end.
pub fn quote_block(before: &str, words: &str) -> String {
    let mut block = String::new();
    if !before.is_empty() {
        if !before.ends_with('\n') {
            block.push('\n');
        }
        if !before.ends_with("\n\n") {
            block.push('\n');
        }
    }
    for line in words.lines() {
        block.push('>');
        if !line.is_empty() {
            block.push(' ');
            block.push_str(line);
        }
        block.push('\n');
    }
    block.push('\n');
    block
}

/// `draft` with `words` quoted at its end (see [`quote_block`]), the reply
/// to be typed after it.
pub fn quoted(draft: &str, words: &str) -> String {
    let mut out = draft.to_owned();
    out.push_str(&quote_block(draft, words));
    out
}

/// How one character of a draft reads where it is typed: markdown shown as
/// it will read without hiding a mark, so the cursor and the draft's length
/// never depend on the styling.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct DraftInk {
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    /// A `*`, `_` or `` ` `` that asks for a style: kept, and receding.
    pub mark: bool,
    /// On a quoted line, a line starting `>`.
    pub quote: bool,
    /// The `>` a quoted line starts with: drawn as a rail where a client
    /// can, receding where it cannot.
    pub rail: bool,
}

/// A run of a draft that reads alike, `start..end` counted in UTF-16 code
/// units, as the phones' and the Mac's text fields count.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct DraftRun {
    pub start: u32,
    pub end: u32,
    pub ink: DraftInk,
}

/// The ink of every character of `text`, one per `char`. The parser is the
/// chat's, so `2 * 3 * 4` stays plain, and an unclosed `**` until it closes.
pub fn draft_inks(text: &str) -> Vec<DraftInk> {
    use pulldown_cmark::{Event, Options, Parser, Tag};

    let mut chars_at = vec![0usize; text.len() + 1];
    let mut count = 0;
    for (byte, c) in text.char_indices() {
        chars_at[byte..byte + c.len_utf8()].fill(count);
        count += 1;
    }
    chars_at[text.len()] = count;
    let mut out = vec![DraftInk::default(); count];

    let mut start = 0;
    for line in text.split('\n') {
        let chars = line.chars().count();
        if line.starts_with('>') {
            for ink in &mut out[start..start + chars] {
                ink.quote = true;
            }
            out[start].rail = true;
        }
        start += chars + 1;
    }

    let mut styled = |range: std::ops::Range<usize>, marks: usize, set: fn(&mut DraftInk)| {
        let (from, to) = (chars_at[range.start], chars_at[range.end]);
        if to < from + 2 * marks {
            return;
        }
        for ink in &mut out[from..from + marks] {
            ink.mark = true;
        }
        for ink in &mut out[to - marks..to] {
            ink.mark = true;
        }
        for ink in &mut out[from + marks..to - marks] {
            set(ink);
        }
    };
    for (event, range) in Parser::new_ext(text, Options::empty()).into_offset_iter() {
        match event {
            Event::Start(Tag::Strong) => styled(range, 2, |ink| ink.bold = true),
            Event::Start(Tag::Emphasis) => styled(range, 1, |ink| ink.italic = true),
            Event::Code(_) => {
                let ticks = text[range.clone()]
                    .chars()
                    .take_while(|c| *c == '`')
                    .count();
                styled(range, ticks, |ink| ink.code = true);
            }
            _ => {}
        }
    }
    out
}

/// [`draft_inks`] as runs of the draft that read alike and differ from
/// plain text, in UTF-16 code units. The phones and the Mac style their
/// drafts from these, as the terminal does from the inks.
#[uniffi::export]
pub fn draft_runs(text: &str) -> Vec<DraftRun> {
    let mut runs: Vec<DraftRun> = Vec::new();
    let mut at = 0u32;
    for (c, ink) in text.chars().zip(draft_inks(text)) {
        let width = c.len_utf16() as u32;
        match runs.last_mut() {
            Some(run) if run.end == at && run.ink == ink => run.end += width,
            _ if ink != DraftInk::default() => runs.push(DraftRun {
                start: at,
                end: at + width,
                ink,
            }),
            _ => {}
        }
        at += width;
    }
    runs
}

#[cfg(test)]
mod quote_tests {
    use super::{DraftInk, DraftRun, draft_runs, quote_block, quoted};

    #[test]
    fn a_quote_into_an_empty_draft_starts_it() {
        assert_eq!(quoted("", "one\n\ntwo"), "> one\n>\n> two\n\n");
    }

    #[test]
    fn a_quote_after_words_stands_a_blank_line_below_them() {
        assert_eq!(quoted("See:", "it"), "See:\n\n> it\n\n");
        assert_eq!(quote_block("See:\n", "it"), "\n> it\n\n");
        assert_eq!(quote_block("See:\n\n", "it"), "> it\n\n");
    }

    #[test]
    fn a_draft_reads_its_markdown_in_runs_counted_as_text_fields_count() {
        let ink = |set: fn(&mut DraftInk)| {
            let mut ink = DraftInk::default();
            set(&mut ink);
            ink
        };
        let run = |start, end, ink| DraftRun { start, end, ink };
        let quote = ink(|i| i.quote = true);
        let rail = ink(|i| {
            i.quote = true;
            i.rail = true;
        });
        let mark = ink(|i| i.mark = true);
        assert_eq!(
            draft_runs("> it\n\nso **this**"),
            vec![
                run(0, 1, rail),
                run(1, 4, quote),
                run(9, 11, mark),
                run(11, 15, ink(|i| i.bold = true)),
                run(15, 17, mark),
            ]
        );
        // An emoji is two UTF-16 units; `2 * 3 * 4` is no emphasis.
        assert_eq!(
            draft_runs("😀 `x`"),
            vec![
                run(3, 4, mark),
                run(4, 5, ink(|i| i.code = true)),
                run(5, 6, mark)
            ]
        );
        assert_eq!(draft_runs("2 * 3 * 4"), vec![]);
    }
}
