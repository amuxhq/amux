//! Code in the terminal's colours: the shared view's highlighting, each
//! token kind mapped to a style by the theme, for chat code blocks, file
//! views, and edit cards.

use app_core::files::FileContent;
use ratatui::style::Style;
use ui_format::{CodeRun, PatchHunk};
use unicode_segmentation::UnicodeSegmentation as _;

use crate::text;
use crate::theme::Theme;

/// A line of code as styled runs.
pub(crate) type Runs = Vec<(String, Style)>;

/// A code block's lines as styled runs; see [`ui_code::highlight_block`].
pub(crate) fn block(code: &str, info: &str, theme: Theme) -> Vec<Runs> {
    let highlighted = ui_code::highlight_block(code, info);
    let source: Vec<&str> = code.lines().collect();
    styled(highlighted.runs(&source), theme)
}

fn styled(lines: Vec<Vec<CodeRun>>, theme: Theme) -> Vec<Runs> {
    lines
        .into_iter()
        .map(|line| {
            line.into_iter()
                .map(|run| {
                    let style = theme.syntax(run.kind);
                    (run.text, style)
                })
                .collect()
        })
        .collect()
}

/// A whole file's lines as styled runs. A file may be 64 MB: not for the
/// draw loop.
pub(crate) fn file(content: &FileContent, theme: Theme) -> Vec<Runs> {
    let source: Vec<&str> = content.text().lines().collect();
    styled(content.code().runs(&source), theme)
}

/// A file's change's code, for an edit card or a landed edit's head: one
/// line for each of its hunks' lines, hunk after hunk; see
/// [`ui_code::highlight_patch`].
pub(crate) fn patch(path: &str, hunks: &[PatchHunk]) -> Vec<Vec<CodeRun>> {
    let source: Vec<&str> = hunks
        .iter()
        .flat_map(|hunk| hunk.lines.iter().map(|line| line.text.as_str()))
        .collect();
    ui_code::highlight_patch(path, hunks).runs(&source)
}

/// A diff line's runs in the line's style, each token in its colour.
pub(crate) fn diff_runs(runs: &[CodeRun], line: Style, theme: Theme) -> Runs {
    runs.iter()
        .map(|run| (run.text.clone(), theme.syntax_on_diff(line, run.kind)))
        .collect()
}

/// A line of code folded to `room` columns: each line after the first holds
/// what is left, to be set under the line's own indentation, whose width
/// comes first. It folds after a space where there is one far enough along.
pub(crate) fn wrapped(runs: Runs, room: usize) -> (usize, Vec<Runs>) {
    let room = room.max(1);
    let width: usize = runs.iter().map(|(words, _)| text::str_width(words)).sum();
    if width <= room {
        return (0, vec![runs]);
    }
    let blank = |(words, _): &(String, Style)| words.len() - words.trim_start_matches(' ').len();
    let mut indent = 0;
    for run in &runs {
        indent += blank(run);
        if blank(run) < run.0.len() {
            break;
        }
    }
    // Deep in its nesting a line would be left no room to fold into.
    let indent = indent.min(room / 2);
    let mut lines: Vec<Runs> = vec![Vec::new()];
    let mut used = 0;
    // Where the line being filled could fold: past its last space, as a run
    // of it and a place in that run.
    let mut fold: Option<(usize, usize)> = None;
    for (words, style) in runs {
        for grapheme in words.graphemes(true) {
            let wide = text::str_width(grapheme);
            let most = if lines.len() == 1 {
                room
            } else {
                room - indent
            };
            if used + wide > most && used > 0 {
                let line = lines.last_mut().expect("there is always one");
                let mut rest = Runs::new();
                if let Some((run, at)) = fold.take() {
                    rest = line.split_off(run + 1);
                    let (words, style) = &mut line[run];
                    let after = words.split_off(at);
                    if !after.is_empty() {
                        rest.insert(0, (after, *style));
                    }
                }
                used = rest.iter().map(|(words, _)| text::str_width(words)).sum();
                lines.push(rest);
            }
            let first = lines.len() == 1;
            let most = if first { room } else { room - indent };
            let line = lines.last_mut().expect("there is always one");
            match line.last_mut() {
                Some((held, ink)) if *ink == style => held.push_str(grapheme),
                _ => line.push((grapheme.to_owned(), style)),
            }
            used += wide;
            if grapheme == " " && used > most / 2 {
                let run = line.len() - 1;
                fold = Some((run, line[run].0.len()));
            }
        }
    }
    (indent, lines)
}

/// A line's runs with each tab widened to the next stop, counted across
/// them.
pub(crate) fn widened(mut runs: Runs) -> Runs {
    let mut column = 0;
    for (words, _) in &mut runs {
        if !words.contains('\t') {
            column += text::str_width(words);
            continue;
        }
        let mut wide = String::with_capacity(words.len() + text::TAB_STOP);
        for grapheme in words.graphemes(true) {
            if grapheme == "\t" {
                let to = (column / text::TAB_STOP + 1) * text::TAB_STOP;
                wide.extend(std::iter::repeat_n(' ', to - column));
                column = to;
            } else {
                wide.push_str(grapheme);
                column += text::str_width(grapheme);
            }
        }
        *words = wide;
    }
    runs
}

#[cfg(test)]
mod tests {
    use app_core::PatchHead;
    use ratatui::text::Line;
    use ui_format::{LineKind, PatchHunk, PatchLine, TokenKind};

    use super::*;

    fn style_of(line: &Line<'_>, text: &str) -> Option<Style> {
        line.spans
            .iter()
            .find(|span| span.content.trim_end() == text)
            .map(|span| span.style)
    }

    #[test]
    fn a_long_line_folds_at_a_space_under_its_own_indentation() {
        let plain = Style::default();
        let fold = |words: &str, room| {
            let (indent, lines) = wrapped(vec![(words.to_owned(), plain)], room);
            let lines = (lines.into_iter())
                .map(|line| line.into_iter().map(|(words, _)| words).collect::<String>());
            (indent, lines.collect::<Vec<_>>())
        };
        assert_eq!(
            fold("    let a = b;", 20),
            (0, vec!["    let a = b;".into()])
        );
        assert_eq!(
            fold("    let name = other.thing();", 18),
            (4, vec!["    let name = ".into(), "other.thing();".into()])
        );
        // With no space far enough along, it is cut at the edge.
        assert_eq!(
            fold("abcdefghij", 4),
            (0, vec!["abcd".into(), "efgh".into(), "ij".into()])
        );
        let deep = format!("{}word", " ".repeat(30));
        assert_eq!(fold(&deep, 20).0, 10);
    }

    #[test]
    fn a_landed_edit_colours_its_code_over_the_diff_tints() {
        let theme = Theme::default();
        let line = |number, kind, text: &str| PatchLine {
            number: Some(number),
            kind,
            text: text.into(),
        };
        let patch = PatchHead {
            hunks: vec![PatchHunk {
                start: None,
                lines: vec![
                    line(1, LineKind::Context, "fn ready() -> bool {"),
                    line(2, LineKind::Removed, "    false"),
                    line(2, LineKind::Added, "    true"),
                    line(3, LineKind::Context, "}"),
                ],
            }],
            more: 0,
            cut: false,
        };
        let lines = crate::chat::rows::patch_lines(&patch, "src/ready.rs", true, 'b', 80, theme);
        let keyword = |base: Style| theme.syntax_on_diff(base, TokenKind::Keyword);
        assert_eq!(
            style_of(&lines[0], "fn"),
            Some(keyword(theme.diff_context()))
        );
        assert_eq!(
            style_of(&lines[0], "ready"),
            Some(theme.syntax_on_diff(theme.diff_context(), TokenKind::Function))
        );
        let removed = theme.diff_removed();
        assert_eq!(style_of(&lines[1], "-"), Some(removed));
        assert_eq!(
            style_of(&lines[1], "false"),
            Some(theme.syntax_on_diff(removed, TokenKind::Number))
        );
        let added = theme.diff_added();
        assert_eq!(
            style_of(&lines[2], "true"),
            Some(theme.syntax_on_diff(added, TokenKind::Number))
        );
        // The token's colour sits on the line's tint.
        assert_eq!(theme.syntax_on_diff(added, TokenKind::Number).bg, added.bg);
        assert_ne!(theme.syntax_on_diff(added, TokenKind::Number).fg, added.fg);

        // A file no language matches stays in the diff's own inks.
        let plain = crate::chat::rows::patch_lines(&patch, "notes.txt", true, 'b', 80, theme);
        assert_eq!(style_of(&plain[2], "    true"), Some(added));
    }
}
