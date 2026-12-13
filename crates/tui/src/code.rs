//! Code in the terminal's colours: the shared view's highlighting, each
//! token kind mapped to a style by the theme, for chat code blocks, file
//! views, and edit cards.

use ratatui::style::Style;
use ui_view::{CodeRun, PatchHunk};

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

/// A whole file's lines as styled runs; see [`ui_code::highlight_file`].
pub(crate) fn file(path: &str, text: &str, theme: Theme) -> Vec<Runs> {
    let highlighted = ui_code::highlight_file(path, text);
    let source: Vec<&str> = text.lines().collect();
    styled(highlighted.runs(&source), theme)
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

#[cfg(test)]
mod tests {
    use ratatui::text::Line;
    use ui_view::{LineKind, PatchHead, PatchHunk, PatchLine, TokenKind};

    use super::*;

    fn style_of(line: &Line<'_>, text: &str) -> Option<Style> {
        line.spans
            .iter()
            .find(|span| span.content.trim_end() == text)
            .map(|span| span.style)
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
