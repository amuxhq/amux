//! Turning code into lines of runs: through a grammar's highlighter, as a
//! diff's prefixes, or plain.

use std::cell::RefCell;
use std::ops::Range;

use tree_sitter::{Node, Parser, QueryCursor, StreamingIterator};
use tree_sitter_highlight::{HighlightEvent, Highlighter};

use crate::definitions::Definitions;
use crate::grammar::{CaptureRole, Configured, GrammarId, injected};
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
    /// Single-parse parser and query cursor used by
    /// [`highlighted_spans_and_definitions`] so one tree-sitter parse serves
    /// both syntax highlighting and definitions extraction.
    static PARSER: RefCell<Parser> = RefCell::new(Parser::new());
    static CURSOR: RefCell<QueryCursor> = RefCell::new(QueryCursor::new());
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

/// Parses `code` once and computes both syntax highlight spans and
/// [`Definitions`] from the same syntax tree.
pub(crate) fn highlighted_spans_and_definitions<'a>(
    code: &str,
    host: GrammarId,
    config: impl Fn(GrammarId) -> Option<&'a Configured>,
) -> (Vec<SpanLine>, Definitions) {
    if host.grammar().definitions.is_none() {
        return (
            highlighted_spans(code, host, config),
            Definitions::default(),
        );
    }
    let Some(configured) = config(host) else {
        return (plain_spans(code), Definitions::default());
    };
    let tree = PARSER.with(|parser| {
        let Ok(mut parser) = parser.try_borrow_mut() else {
            return None;
        };
        parser.set_included_ranges(&[]).ok()?;
        parser.set_language(&configured.language).ok()?;
        parser.parse(code, None)
    });
    let Some(tree) = tree else {
        return (plain_spans(code), Definitions::default());
    };
    let definitions = Definitions::from_tree(host, tree.root_node(), code);
    let mut intervals = Vec::new();
    collect_layer(
        code,
        host,
        configured,
        tree.root_node(),
        0..code.len(),
        &config,
        &mut intervals,
        0,
    );
    let lines = intervals_to_spans(code, &intervals);
    (lines, definitions)
}

/// An interval of bytes in `code` with a resolved highlight kind. Intervals
/// pushed later take precedence over earlier overlapping intervals (matching
/// nested captures and injected sub-layers).
#[derive(Clone, Copy)]
struct HighlightSpan {
    start: usize,
    end: usize,
    kind: TokenKind,
}

struct LocalDef<'a> {
    name: &'a str,
    def_end: usize,
    value_range: Range<usize>,
    highlight: Option<TokenKind>,
}

struct LocalScope<'a> {
    end_byte: usize,
    inherits: bool,
    defs: Vec<LocalDef<'a>>,
}

struct PendingInjection {
    grammar: GrammarId,
    ranges: Vec<tree_sitter::Range>,
}

const MAX_INJECTION_DEPTH: usize = 8;

#[allow(clippy::too_many_arguments)]
fn collect_layer<'a>(
    code: &str,
    host: GrammarId,
    configured: &'a Configured,
    root: Node<'_>,
    bounds: Range<usize>,
    config: &impl Fn(GrammarId) -> Option<&'a Configured>,
    out: &mut Vec<HighlightSpan>,
    depth: usize,
) {
    let mut injections: Vec<PendingInjection> = Vec::new();
    let mut scope_stack: Vec<LocalScope<'_>> = Vec::new();
    if configured.has_locals {
        scope_stack.push(LocalScope {
            end_byte: bounds.end,
            inherits: false,
            defs: Vec::new(),
        });
    }

    // Track the most recent recognised highlight capture on a given byte range
    // so multiple captures on the same node resolve with last-capture-wins
    // while unrecognised captures leave earlier recognised highlights intact.
    let mut last_node_range: Option<Range<usize>> = None;
    let mut last_node_span_index: Option<usize> = None;
    let mut last_local_ref_range: Option<Range<usize>> = None;
    let mut last_local_ref_highlight: Option<TokenKind> = None;
    let mut last_local_def_range: Option<Range<usize>> = None;

    CURSOR.with(|cursor_cell| {
        let mut cursor = cursor_cell.borrow_mut();
        let mut captures = cursor.captures(&configured.config.query, root, code.as_bytes());
        while let Some((mat, capture_index)) = captures.next() {
            let capture = mat.captures()[*capture_index];
            let node = capture.node;
            let range = node.byte_range();
            if range.is_empty() || range.start < bounds.start || range.end > bounds.end {
                continue;
            }
            let role = configured.roles[capture.index as usize];

            if configured.has_locals {
                while scope_stack.len() > 1
                    && scope_stack
                        .last()
                        .is_some_and(|scope| scope.end_byte <= range.start)
                {
                    scope_stack.pop();
                }
            }

            match role {
                CaptureRole::LocalScope => {
                    let inherits = configured
                        .config
                        .query
                        .property_settings(mat.pattern_index)
                        .iter()
                        .all(|prop| {
                            !(&*prop.key == "local.scope-inherits"
                                && prop.value.as_deref() == Some("false"))
                        });
                    scope_stack.push(LocalScope {
                        end_byte: range.end,
                        inherits,
                        defs: Vec::new(),
                    });
                }
                CaptureRole::LocalDef => {
                    let value_range = mat
                        .captures()
                        .iter()
                        .find(|c| configured.roles[c.index as usize] == CaptureRole::LocalDefValue)
                        .map_or(0..0, |c| c.node.byte_range());
                    if let Some(scope) = scope_stack.last_mut()
                        && let Some(name) = code.get(range.clone())
                    {
                        scope.defs.push(LocalDef {
                            name,
                            def_end: range.end,
                            value_range,
                            highlight: None,
                        });
                        last_local_def_range = Some(range);
                    }
                }
                CaptureRole::LocalDefValue => {}
                CaptureRole::LocalRef => {
                    if let Some(name) = code.get(range.clone()) {
                        let mut found = None;
                        for scope in scope_stack.iter().rev() {
                            if let Some(def) = scope.defs.iter().rev().find(|def| {
                                def.name == name
                                    && range.start >= def.def_end
                                    && range.start >= def.value_range.end
                            }) {
                                found = Some(def.highlight);
                                break;
                            }
                            if !scope.inherits {
                                break;
                            }
                        }
                        if let Some(highlight) = found {
                            last_local_ref_range = Some(range);
                            last_local_ref_highlight = highlight;
                        }
                    }
                }
                CaptureRole::InjectionLanguage => {}
                CaptureRole::InjectionContent => {
                    if !configured.has_injections || depth >= MAX_INJECTION_DEPTH {
                        continue;
                    }
                    let lang_name = configured.injection_languages[mat.pattern_index]
                        .as_deref()
                        .or_else(|| {
                            mat.captures().iter().find_map(|c| {
                                (configured.roles[c.index as usize]
                                    == CaptureRole::InjectionLanguage)
                                    .then(|| code.get(c.node.byte_range()))
                                    .flatten()
                            })
                        });
                    let Some(target) = lang_name.and_then(|name| injected(host, name)) else {
                        continue;
                    };
                    let include_children = configured.injection_include_children[mat.pattern_index];
                    let ranges = injection_ranges(node, include_children);
                    if !ranges.is_empty() {
                        injections.push(PendingInjection {
                            grammar: target,
                            ranges,
                        });
                    }
                }
                CaptureRole::Highlight(mut kind) => {
                    let is_local_ref = last_local_ref_range.as_ref() == Some(&range);
                    if is_local_ref {
                        if configured.non_local_patterns[mat.pattern_index] {
                            continue;
                        }
                        if let Some(def_kind) = last_local_ref_highlight {
                            kind = Some(def_kind);
                        }
                    }
                    if last_local_def_range.as_ref() == Some(&range)
                        && let Some(def) = scope_stack
                            .last_mut()
                            .and_then(|scope| scope.defs.last_mut())
                    {
                        def.highlight = kind;
                    }

                    let same_node = last_node_range.as_ref() == Some(&range);
                    if same_node {
                        if let Some(kind) = kind {
                            if let Some(idx) = last_node_span_index {
                                out[idx].kind = kind;
                            } else {
                                last_node_span_index = Some(out.len());
                                out.push(HighlightSpan {
                                    start: range.start,
                                    end: range.end,
                                    kind,
                                });
                            }
                        }
                    } else {
                        last_node_range = Some(range.clone());
                        if let Some(kind) = kind {
                            last_node_span_index = Some(out.len());
                            out.push(HighlightSpan {
                                start: range.start,
                                end: range.end,
                                kind,
                            });
                        } else {
                            last_node_span_index = None;
                        }
                    }
                }
            }
        }
    });

    for injection in injections {
        let Some(sub_configured) = config(injection.grammar) else {
            continue;
        };
        let sub_bounds = injection.ranges[0].start_byte..injection.ranges.last().unwrap().end_byte;
        let sub_tree = PARSER.with(|parser| {
            let Ok(mut parser) = parser.try_borrow_mut() else {
                return None;
            };
            parser.set_language(&sub_configured.language).ok()?;
            parser.set_included_ranges(&injection.ranges).ok()?;
            let parsed = parser.parse(code, None);
            let _ = parser.set_included_ranges(&[]);
            parsed
        });
        let Some(sub_tree) = sub_tree else {
            continue;
        };
        // Reset the injected range to Plain before applying the injected
        // language's own highlights, so host highlights don't bleed through.
        for r in &injection.ranges {
            out.push(HighlightSpan {
                start: r.start_byte,
                end: r.end_byte,
                kind: TokenKind::Plain,
            });
        }
        collect_layer(
            code,
            injection.grammar,
            sub_configured,
            sub_tree.root_node(),
            sub_bounds,
            config,
            out,
            depth + 1,
        );
    }
}

/// Byte/point ranges of an injected node, excluding named children unless
/// `include_children` is set (matching `tree-sitter-highlight`).
fn injection_ranges(node: Node<'_>, include_children: bool) -> Vec<tree_sitter::Range> {
    if include_children || node.child_count() == 0 {
        return vec![node.range()];
    }
    let mut ranges = Vec::new();
    let mut start_byte = node.start_byte();
    let mut start_point = node.start_position();
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.start_byte() > start_byte {
            ranges.push(tree_sitter::Range {
                start_byte,
                end_byte: child.start_byte(),
                start_point,
                end_point: child.start_position(),
            });
        }
        start_byte = child.end_byte();
        start_point = child.end_position();
    }
    if node.end_byte() > start_byte {
        ranges.push(tree_sitter::Range {
            start_byte,
            end_byte: node.end_byte(),
            start_point,
            end_point: node.end_position(),
        });
    }
    ranges
}

/// Flattens layered highlight intervals (where later intervals take priority
/// over earlier overlapping ones) into line-by-line [`SpanLine`]s.
fn intervals_to_spans(code: &str, intervals: &[HighlightSpan]) -> Vec<SpanLine> {
    if code.is_empty() {
        return Vec::new();
    }
    if intervals.is_empty() {
        return plain_spans(code);
    }
    // Event-sweep with a small active stack when intervals are already
    // start-ordered (common case: no injections), or priority-sorted sweep
    // when injections appended out-of-order layers at the end.
    let ordered = intervals
        .windows(2)
        .all(|pair| pair[0].start <= pair[1].start);
    let mut lines = SpanBuilder::new();
    if ordered {
        let mut stack: Vec<(usize, TokenKind)> = Vec::new();
        let mut cursor = 0usize;
        for span in intervals {
            while let Some(&(end, kind)) = stack.last() {
                if end <= span.start {
                    if end > cursor {
                        lines.push(code, cursor, end, kind);
                        cursor = end;
                    }
                    stack.pop();
                } else {
                    break;
                }
            }
            if span.start > cursor {
                let kind = stack.last().map_or(TokenKind::Plain, |&(_, k)| k);
                lines.push(code, cursor, span.start, kind);
                cursor = span.start;
            }
            // If an inner span extends past an outer span (rare), clamp.
            stack.push((span.end, span.kind));
        }
        while let Some((end, kind)) = stack.pop() {
            if end > cursor {
                lines.push(code, cursor, end, kind);
                cursor = end;
            }
        }
        if cursor < code.len() {
            lines.push(code, cursor, code.len(), TokenKind::Plain);
        }
        return lines.finish(code);
    }

    // With injections: collect boundary events sorted by byte offset,
    // keeping a small active set where the highest interval index wins.
    let mut events: Vec<(usize, bool, usize)> = Vec::with_capacity(intervals.len() * 2);
    for (idx, span) in intervals.iter().enumerate() {
        if span.start < span.end {
            events.push((span.start, true, idx));
            events.push((span.end, false, idx));
        }
    }
    events.sort_unstable_by_key(|&(pos, _, _)| pos);
    let mut active: Vec<usize> = Vec::new();
    let mut cursor = 0usize;
    let mut i = 0usize;
    while i < events.len() {
        let pos = events[i].0;
        if pos > cursor {
            let kind = active
                .iter()
                .max()
                .map_or(TokenKind::Plain, |&idx| intervals[idx].kind);
            lines.push(code, cursor, pos, kind);
            cursor = pos;
        }
        while i < events.len() && events[i].0 == pos {
            let (_, is_start, idx) = events[i];
            if is_start {
                active.push(idx);
            } else if let Some(at) = active.iter().rposition(|&x| x == idx) {
                active.swap_remove(at);
            }
            i += 1;
        }
    }
    if cursor < code.len() {
        lines.push(code, cursor, code.len(), TokenKind::Plain);
    }
    lines.finish(code)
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
