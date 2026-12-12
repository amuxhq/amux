//! Turning code into lines of runs: through a grammar's highlighter, as a
//! diff's prefixes, or plain.

use std::cell::RefCell;

use tree_sitter_highlight::{HighlightEvent, Highlighter};

use crate::grammar::{Configured, GrammarId, injected};
use crate::{Line, Run, SpanLine, TokenKind, TokenSpan};

/// Lines being assembled as byte ranges into `code`, each piece one kind.
/// A line ends at each `\n` (a `\r` before it is dropped), and code ending
/// in a newline has no empty line after it, so the lines are those
/// [`str::lines`] gives.
struct SpanBuilder {
    lines: Vec<SpanLine>,
    current: SpanLine,
}

impl SpanBuilder {
    fn new() -> Self {
        SpanBuilder {
            lines: Vec::new(),
            current: Vec::new(),
        }
    }

    fn push(&mut self, code: &str, start: usize, end: usize, kind: TokenKind) {
        let mut cursor = start;
        for piece in code[start..end].split('\n') {
            if cursor > start {
                self.end_line(code);
            }
            let piece_end = cursor + piece.len();
            self.piece(cursor, piece_end, kind);
            cursor = piece_end + 1;
        }
    }

    fn piece(&mut self, start: usize, end: usize, kind: TokenKind) {
        if start == end {
            return;
        }
        match self.current.last_mut() {
            Some(last) if last.kind == kind && last.range.end == start => last.range.end = end,
            _ => self.current.push(TokenSpan {
                range: start..end,
                kind,
            }),
        }
    }

    fn end_line(&mut self, code: &str) {
        if let Some(last) = self.current.last_mut()
            && last.range.end > last.range.start
            && code.as_bytes().get(last.range.end - 1) == Some(&b'\r')
        {
            last.range.end -= 1;
            if last.range.is_empty() {
                self.current.pop();
            }
        }
        self.lines.push(std::mem::take(&mut self.current));
    }

    fn finish(mut self, code: &str) -> Vec<SpanLine> {
        if !code.is_empty() && !code.ends_with('\n') {
            self.end_line(code);
        }
        self.lines
    }
}

fn materialize(code: &str, lines: Vec<SpanLine>) -> Vec<Line> {
    lines
        .into_iter()
        .map(|line| {
            line.into_iter()
                .map(|span| Run {
                    text: code[span.range].to_owned(),
                    kind: span.kind,
                })
                .collect()
        })
        .collect()
}

/// The code in the reading ink, one span a line.
pub(crate) fn plain_spans(code: &str) -> Vec<SpanLine> {
    let mut lines = SpanBuilder::new();
    lines.push(code, 0, code.len(), TokenKind::Plain);
    lines.finish(code)
}

/// The code in the reading ink, one run a line.
pub(crate) fn plain(code: &str) -> Vec<Line> {
    materialize(code, plain_spans(code))
}

/// A unified diff coloured by its lines' prefixes, as byte ranges into
/// `code`. A file's header lines come only outside a hunk: inside one, its
/// `@@` header's counts say how many lines are the hunk's, so a removed
/// `-- comment` and an added `++ x` are a removed and an added line even
/// though they read `--- ` and `+++ `. Outside a counted hunk (before the
/// first, after one's lines run out, or in a hunk written without counts, as
/// agents often write them), a `---` line followed by a `+++` line names a
/// file's two sides, so both are headers.
pub(crate) fn diff_spans(code: &str) -> Vec<SpanLine> {
    let mut lines = SpanBuilder::new();
    let source: Vec<&str> = code.split_inclusive('\n').collect();
    // Lines each side of the counted hunk still holds.
    let (mut old_left, mut new_left) = (0u32, 0u32);
    let mut header_follows = false;
    let mut offset = 0usize;
    for (at, line) in source.iter().enumerate() {
        // No line of a hunk starts `@@` (each starts with its sign or a
        // space), so a hunk header starts a hunk even where the one before
        // claimed more lines than it had.
        let kind = if let Some(header) = line.strip_prefix("@@") {
            (old_left, new_left) = hunk_counts(header).unwrap_or((0, 0));
            header_follows = false;
            TokenKind::Plain
        } else if old_left > 0 || new_left > 0 {
            match line.as_bytes().first() {
                // A marker that the line before has no newline is no line
                // of either side.
                Some(b'\\') => TokenKind::Plain,
                Some(b'+') => {
                    new_left -= new_left.min(1);
                    TokenKind::Inserted
                }
                Some(b'-') => {
                    old_left -= old_left.min(1);
                    TokenKind::Deleted
                }
                _ => {
                    old_left -= old_left.min(1);
                    new_left -= new_left.min(1);
                    TokenKind::Plain
                }
            }
        } else {
            let header = std::mem::take(&mut header_follows)
                || (line.starts_with("--- ")
                    && source
                        .get(at + 1)
                        .is_some_and(|next| next.starts_with("+++ ")));
            header_follows = header && line.starts_with("--- ");
            match line.as_bytes().first() {
                _ if header => TokenKind::Plain,
                Some(b'+') => TokenKind::Inserted,
                Some(b'-') => TokenKind::Deleted,
                _ => TokenKind::Plain,
            }
        };
        let end = offset + line.len();
        lines.push(code, offset, end, kind);
        offset = end;
    }
    lines.finish(code)
}

/// A unified diff coloured by its lines' prefixes.
pub(crate) fn diff(code: &str) -> Vec<Line> {
    materialize(code, diff_spans(code))
}

/// The old and new line counts of a hunk header after its `@@`: `-3,2
/// +3,4 @@`, a count left out being one. None for a header without both
/// ranges.
fn hunk_counts(header: &str) -> Option<(u32, u32)> {
    let count = |sign: char| {
        let range = header
            .split_whitespace()
            .find_map(|part| part.strip_prefix(sign))?;
        let mut parts = range.split(',');
        parts.next()?.parse::<u32>().ok()?;
        parts.next().map_or(Some(1), |count| count.parse().ok())
    };
    Some((count('-')?, count('+')?))
}

thread_local! {
    /// The highlighter keeps a parser and query cursors between calls; one
    /// per thread, since it is not shared.
    static HIGHLIGHTER: RefCell<Highlighter> = RefCell::new(Highlighter::new());
}

/// The code through `host`'s grammar as byte ranges into `code`. `config`
/// finds a built grammar for the host and for each grammar it injects; the
/// caller has made sure they are all built. Code the highlighter fails on is
/// drawn plain.
pub(crate) fn highlighted_spans<'a>(
    code: &str,
    host: GrammarId,
    config: impl Fn(GrammarId) -> Option<&'a Configured>,
) -> Vec<SpanLine> {
    let Some(configured) = config(host) else {
        return plain_spans(code);
    };
    let kinds = &configured.kinds;
    HIGHLIGHTER.with(|highlighter| {
        let Ok(mut highlighter) = highlighter.try_borrow_mut() else {
            return plain_spans(code);
        };
        let events =
            highlighter.highlight(&configured.config, code.as_bytes(), None, None, |name| {
                injected(host, name)
                    .and_then(&config)
                    .map(|injected| &injected.config)
            });
        let Ok(events) = events else {
            return plain_spans(code);
        };
        let mut lines = SpanBuilder::new();
        let mut stack: Vec<TokenKind> = Vec::new();
        for event in events {
            match event {
                Ok(HighlightEvent::HighlightStart(highlight)) => {
                    stack.push(kinds.get(highlight.0).copied().unwrap_or(TokenKind::Plain));
                }
                Ok(HighlightEvent::HighlightEnd) => {
                    stack.pop();
                }
                Ok(HighlightEvent::Source { start, end }) => {
                    let kind = stack.last().copied().unwrap_or(TokenKind::Plain);
                    if code.get(start..end).is_some() {
                        lines.push(code, start, end, kind);
                    } else {
                        return plain_spans(code);
                    }
                }
                Err(_) => return plain_spans(code),
            }
        }
        lines.finish(code)
    })
}

/// The code through `host`'s grammar. `config` finds a built grammar for
/// the host and for each grammar it injects; the caller has made sure they
/// are all built. Code the highlighter fails on is drawn plain.
pub(crate) fn highlighted<'a>(
    code: &str,
    host: GrammarId,
    config: impl Fn(GrammarId) -> Option<&'a Configured>,
) -> Vec<Line> {
    materialize(code, highlighted_spans(code, host, config))
}

#[cfg(test)]
mod tests {
    use TokenKind::*;

    use super::*;

    fn runs(lines: &[Line]) -> Vec<Vec<(&str, TokenKind)>> {
        lines
            .iter()
            .map(|line| {
                line.iter()
                    .map(|run| (run.text.as_str(), run.kind))
                    .collect()
            })
            .collect()
    }

    #[test]
    fn plain_lines_are_the_lines_of_the_code() {
        assert!(plain("").is_empty());
        assert_eq!(runs(&plain("a\n")), vec![vec![("a", Plain)]]);
        assert_eq!(
            runs(&plain("a\nb")),
            vec![vec![("a", Plain)], vec![("b", Plain)]]
        );
        assert_eq!(
            runs(&plain("a\r\n\nb\n")),
            vec![vec![("a", Plain)], vec![], vec![("b", Plain)]]
        );
        for code in ["", "\n", "a", "a\n", "a\n\n", "\n\nb", "x\r\ny"] {
            assert_eq!(plain(code).len(), code.lines().count(), "{code:?}");
        }
    }

    #[test]
    fn a_diff_is_coloured_by_its_prefixes() {
        let code = "diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -1,2 +1,2 @@\n keep\n-old\n+new\n--- removed dashes\n\
                    diff --git a/y b/y\n--- a/y\n+++ b/y\n@@ -1 +1 @@\n-y\n";
        assert_eq!(
            runs(&diff(code)),
            vec![
                vec![("diff --git a/x b/x", Plain)],
                vec![("--- a/x", Plain)],
                vec![("+++ b/x", Plain)],
                vec![("@@ -1,2 +1,2 @@", Plain)],
                vec![(" keep", Plain)],
                vec![("-old", Deleted)],
                vec![("+new", Inserted)],
                vec![("--- removed dashes", Deleted)],
                vec![("diff --git a/y b/y", Plain)],
                vec![("--- a/y", Plain)],
                vec![("+++ b/y", Plain)],
                vec![("@@ -1 +1 @@", Plain)],
                vec![("-y", Deleted)],
            ]
        );
        // Inside a counted hunk, a removed `-- ` and an added `++ ` line are
        // lines of the hunk, not a file's headers; once the hunk's lines
        // run out, headers are read again.
        let code = "--- a/q.sql\n+++ b/q.sql\n@@ -1,2 +1,2 @@\n--- old note\n+++ new note\n select 1;\n\\ No newline at end of file\n--- a/r.sql\n+++ b/r.sql\n";
        assert_eq!(
            runs(&diff(code)),
            vec![
                vec![("--- a/q.sql", Plain)],
                vec![("+++ b/q.sql", Plain)],
                vec![("@@ -1,2 +1,2 @@", Plain)],
                vec![("--- old note", Deleted)],
                vec![("+++ new note", Inserted)],
                vec![(" select 1;", Plain)],
                vec![("\\ No newline at end of file", Plain)],
                vec![("--- a/r.sql", Plain)],
                vec![("+++ b/r.sql", Plain)],
            ]
        );
        // A hunk written without counts gives no way to tell, so the pair
        // reads as headers there.
        assert_eq!(
            runs(&diff("@@\n--- a\n+++ b\n-x\n")),
            vec![
                vec![("@@", Plain)],
                vec![("--- a", Plain)],
                vec![("+++ b", Plain)],
                vec![("-x", Deleted)],
            ]
        );
        // Lines an agent writes without headers or hunks are still added
        // and removed.
        assert_eq!(
            runs(&diff("-a\n+b")),
            vec![vec![("-a", Deleted)], vec![("+b", Inserted)]]
        );
    }

    #[test]
    fn highlight_spans_now_matches_highlight_now() {
        let highlighter = crate::Highlighter::new();
        for (code, lang) in [
            (
                "fn main() {\r\n    let x = \"hi\";\r\n}\n",
                Some(crate::Language::Rust),
            ),
            ("-old\n+new\n ctx\n", Some(crate::Language::Diff)),
            ("plain\r\n\nline\n", None),
        ] {
            let owned = highlighter.highlight_now(code, lang);
            let spans = highlighter.highlight_spans_now(code, lang);
            let rebuilt: Vec<Vec<(&str, TokenKind)>> = spans
                .iter()
                .map(|line| {
                    line.iter()
                        .map(|s| (&code[s.range.clone()], s.kind))
                        .collect()
                })
                .collect();
            assert_eq!(rebuilt, runs(&owned));
        }
    }
}
