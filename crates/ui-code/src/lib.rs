//! Code coloured by kind of token, for the code a client draws itself: a
//! fenced block in an agent's markdown, the fragment of a file an edit card
//! shows, and a file opened in the file view. Every client calls the same
//! pure synchronous functions, so a block reads with the same runs on each;
//! each client maps a [`TokenKind`] to its own palette.
//!
//! Spans are packed directly from `highlight::highlight_with` byte offsets
//! into `(start, end, kind_tag)` `u32` triples and 31-bit FNV-1a line hashes
//! with zero per-token string allocations.

use highlight::{Language, TokenSpan};
use ui_format::{HighlightedCode, LineKind, PatchHunk, PatchLine, TokenKind, line_hash};

/// A fenced code block, its language from the fence's info string (its
/// first word, through the alias table agents' words need: `zsh` is
/// shell, `jsonc` JSON). An unknown or missing language is drawn plain; a
/// `diff` block is coloured by its lines' `+` and `-`. One line comes back
/// for each of the code's lines, as `str::lines` splits them.
pub fn highlight_block(code: &str, info: &str) -> HighlightedCode {
    pack_text(code, Language::from_fence(info))
}

/// A file's change as an edit card shows it, coloured as the file at
/// `path` is: one result line for each of its lines, hunk after hunk. The
/// ask card and a landed edit's head both carry a file's change as its
/// hunks, and both are coloured here.
///
/// Each hunk is coloured as a fragment of its own, since its lines are not
/// neighbours of the next hunk's: a block comment or string one leaves open
/// does not colour the next. Within a hunk, removed lines are highlighted
/// with the context around them as the old file read, added lines with it
/// as the new file reads, so neither side's tokens run into the other's.
pub fn highlight_patch(path: &str, hunks: &[PatchHunk]) -> HighlightedCode {
    let total: usize = hunks.iter().map(|h| h.lines.len()).sum();
    let mut out = HighlightedCode {
        lines: Vec::with_capacity(total),
        hashes: Vec::with_capacity(total),
    };
    // A file without an extension is read by a `#!` on the patch's first
    // line, where an edit that writes or starts a script carries it; the
    // later hunks are of the same file.
    let first = hunks.iter().flat_map(|hunk| &hunk.lines).next();
    let language = first.and_then(|line| Language::from_file(path, &line.text));
    for hunk in hunks {
        match language {
            Some(language) => {
                let code = fragment(language, &hunk.lines);
                out.lines.extend(code.lines);
                out.hashes.extend(code.hashes);
            }
            None => {
                for line in &hunk.lines {
                    out.lines.push(Vec::new());
                    out.hashes.push(line_hash(&line.text));
                }
            }
        }
    }
    out
}

/// The longest file that is coloured, in bytes. Past this it is data more
/// than code, so it comes back plain.
const COLOURED: usize = 1_000_000;

/// A whole file, coloured as the file at `path` is: one result line for
/// each of its lines, as `str::lines` splits them. One too long to colour
/// comes back plain.
pub fn highlight_file(path: &str, text: &str) -> HighlightedCode {
    let first = text.lines().next().unwrap_or_default();
    let language = Language::from_file(path, first).filter(|_| text.len() <= COLOURED);
    pack_text(text, language)
}

fn pack_text(code: &str, language: Option<Language>) -> HighlightedCode {
    if code.is_empty() {
        return HighlightedCode::default();
    }
    let Some(language) = language else {
        let mut lines = Vec::new();
        let mut hashes = Vec::new();
        for line in code.lines() {
            lines.push(Vec::new());
            hashes.push(line_hash(line));
        }
        return HighlightedCode { lines, hashes };
    };
    let mut lines = Vec::new();
    let mut hashes = Vec::new();
    highlight::highlight_with(code, Some(language), |line, spans| {
        lines.push(pack_spans(spans));
        hashes.push(line_hash(line));
    });
    HighlightedCode { lines, hashes }
}

/// One hunk's lines, coloured in place: the old side (context and removed
/// lines) and the new side (context and added lines) each as code of its
/// own, the context taking the new side's colours.
fn fragment(language: Language, lines: &[PatchLine]) -> HighlightedCode {
    let mut out = HighlightedCode {
        lines: vec![Vec::new(); lines.len()],
        hashes: lines.iter().map(|line| line_hash(&line.text)).collect(),
    };
    let mut scratch = Vec::with_capacity(32);
    // The old side colours only its removed lines: the context it shares
    // with the new side takes the new side's colours.
    for (left_out, only) in [
        (LineKind::Added, Some(LineKind::Removed)),
        (LineKind::Removed, None),
    ] {
        let has_target = lines
            .iter()
            .any(|line| line.kind != left_out && only.is_none_or(|only| line.kind == only));
        if !has_target {
            continue;
        }
        let mut state = highlight::LineState::default();
        for (at, line) in lines.iter().enumerate() {
            if line.kind == left_out {
                continue;
            }
            let text = line.text.strip_suffix('\r').unwrap_or(&line.text);
            state = highlight::highlight_line(text, Some(language), state, &mut scratch);
            if only.is_none_or(|only| line.kind == only) {
                out.lines[at] = pack_spans(&scratch);
            }
        }
    }
    out
}

/// Packs non-plain spans into `(start, end, kind_tag)` UTF-8 byte triples.
fn pack_spans(spans: &[TokenSpan]) -> Vec<u32> {
    let non_plain = spans
        .iter()
        .filter(|s| s.kind != highlight::TokenKind::Plain && !s.is_empty())
        .count();
    if non_plain == 0 {
        return Vec::new();
    }
    let mut packed = Vec::with_capacity(non_plain * 3);
    for span in spans {
        let kind = token_kind(span.kind);
        if kind != TokenKind::Plain && !span.is_empty() {
            packed.push(span.start);
            packed.push(span.end);
            packed.push(kind.tag());
        }
    }
    packed
}

fn token_kind(kind: highlight::TokenKind) -> TokenKind {
    match kind {
        highlight::TokenKind::Plain => TokenKind::Plain,
        highlight::TokenKind::Keyword => TokenKind::Keyword,
        highlight::TokenKind::String => TokenKind::String,
        highlight::TokenKind::Number => TokenKind::Number,
        highlight::TokenKind::Type => TokenKind::Type,
        highlight::TokenKind::Function => TokenKind::Function,
        highlight::TokenKind::Comment => TokenKind::Comment,
        highlight::TokenKind::Variable => TokenKind::Variable,
        highlight::TokenKind::Parameter => TokenKind::Parameter,
        highlight::TokenKind::Property => TokenKind::Property,
        highlight::TokenKind::Module => TokenKind::Module,
        highlight::TokenKind::Constant => TokenKind::Constant,
        highlight::TokenKind::Receiver => TokenKind::Receiver,
        highlight::TokenKind::Attribute => TokenKind::Attribute,
        highlight::TokenKind::Tag => TokenKind::Tag,
        highlight::TokenKind::Escape => TokenKind::Escape,
        highlight::TokenKind::Operator => TokenKind::Operator,
        highlight::TokenKind::Punctuation => TokenKind::Punctuation,
        highlight::TokenKind::Inserted => TokenKind::Inserted,
        highlight::TokenKind::Deleted => TokenKind::Deleted,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(code: &HighlightedCode, source: &[&str]) -> Vec<Vec<(String, TokenKind)>> {
        code.runs(source)
            .into_iter()
            .map(|line| line.into_iter().map(|run| (run.text, run.kind)).collect())
            .collect()
    }

    fn has(
        code: &HighlightedCode,
        source: &[&str],
        line: usize,
        text: &str,
        kind: TokenKind,
    ) -> bool {
        code.runs(source)[line]
            .iter()
            .any(|run| run.text.trim_end() == text && run.kind == kind)
    }

    #[test]
    fn a_block_colours_synchronously_on_first_call() {
        let src = ["fn main() {}"];
        let ready = highlight_block("fn main() {}\n", "rust");
        assert!(has(&ready, &src, 0, "fn", TokenKind::Keyword));
        assert!(has(&ready, &src, 0, "main", TokenKind::Function));
    }

    #[test]
    fn an_unknown_fence_is_plain_and_a_diff_fence_keeps_its_signs() {
        let plain = highlight_block("some plain log\n", "plaintext");
        assert_eq!(
            kinds(&plain, &["some plain log"]),
            vec![vec![("some plain log".into(), TokenKind::Plain)]]
        );
        let diff = highlight_block("-a\n+b\n c\n", "diff");
        assert_eq!(
            kinds(&diff, &["-a", "+b", " c"]),
            vec![
                vec![("-a".into(), TokenKind::Deleted)],
                vec![("+b".into(), TokenKind::Inserted)],
                vec![(" c".into(), TokenKind::Plain)],
            ]
        );
    }

    fn line(kind: LineKind, text: &str) -> PatchLine {
        PatchLine {
            number: None,
            kind,
            text: text.to_owned(),
        }
    }

    fn hunk(lines: Vec<PatchLine>) -> PatchHunk {
        PatchHunk { start: None, lines }
    }

    fn patch_sources(hunks: &[PatchHunk]) -> Vec<&str> {
        hunks
            .iter()
            .flat_map(|h| h.lines.iter().map(|l| l.text.as_str()))
            .collect()
    }

    #[test]
    fn an_edit_colours_each_side_as_its_file_reads() {
        // Read as one text, the added line would sit inside the string the
        // removed lines open and close.
        let lines = vec![
            line(LineKind::Context, "def f():"),
            line(LineKind::Removed, "    s = \"\"\""),
            line(LineKind::Added, "    n = 1"),
            line(LineKind::Removed, "    \"\"\""),
        ];
        let hunks = [hunk(lines)];
        let src = patch_sources(&hunks);
        let code = highlight_patch("src/f.py", &hunks);
        assert_eq!(code.lines.len(), 4);
        assert!(has(&code, &src, 0, "def", TokenKind::Keyword));
        assert!(has(&code, &src, 1, "\"\"\"", TokenKind::String));
        assert!(has(&code, &src, 2, "1", TokenKind::Number));
        assert!(has(&code, &src, 3, "    \"\"\"", TokenKind::String));
        let interleaved = highlight_block(
            "def f():\n    s = \"\"\"\n    n = 1\n    \"\"\"\n",
            "python",
        );
        assert!(!has(&interleaved, &src, 2, "1", TokenKind::Number));
    }

    #[test]
    fn a_patch_takes_its_files_language_and_none_is_plain() {
        let hunks = [hunk(vec![line(LineKind::Added, "def b(): pass")])];
        let src = patch_sources(&hunks);
        let code = highlight_patch("b.py", &hunks);
        assert!(has(&code, &src, 0, "def", TokenKind::Keyword));
        let plain = highlight_patch("notes.txt", &hunks);
        assert_eq!(
            kinds(&plain, &src),
            vec![vec![("def b(): pass".into(), TokenKind::Plain)]]
        );
    }

    /// A patch's hunks are fragments of their own: the block comment the
    /// first leaves open does not run into the second, which is elsewhere
    /// in the file.
    #[test]
    fn a_patchs_hunks_are_coloured_apart() {
        let hunks = [
            hunk(vec![
                line(LineKind::Context, "fn a() {}"),
                line(LineKind::Added, "/* opened here"),
            ]),
            hunk(vec![line(LineKind::Added, "fn far() {}")]),
        ];
        let src = patch_sources(&hunks);
        let code = highlight_patch("src/lib.rs", &hunks);
        assert_eq!(code.lines.len(), 3, "one result line for each patch line");
        assert!(has(&code, &src, 1, "/* opened here", TokenKind::Comment));
        assert!(
            has(&code, &src, 2, "fn", TokenKind::Keyword),
            "{:?}",
            kinds(&code, &src)
        );
        // Read as one fragment, the second hunk would be inside the comment.
        let joined = [hunk(hunks.iter().flat_map(|h| h.lines.clone()).collect())];
        let joined_src = patch_sources(&joined);
        let joined = highlight_patch("src/lib.rs", &joined);
        assert!(!has(&joined, &joined_src, 2, "fn", TokenKind::Keyword));
    }

    /// A script without an extension is read by the `#!` its patch starts
    /// with, in every hunk: the later ones are of the same file.
    #[test]
    fn a_scripts_later_hunks_take_the_language_its_first_line_names() {
        let hunks = [
            hunk(vec![line(LineKind::Context, "#!/usr/bin/env python3")]),
            hunk(vec![line(LineKind::Added, "def far(): pass")]),
        ];
        let src = patch_sources(&hunks);
        let code = highlight_patch("bin/tool", &hunks);
        assert!(
            has(&code, &src, 1, "def", TokenKind::Keyword),
            "{:?}",
            kinds(&code, &src)
        );
    }

    #[test]
    fn a_file_is_coloured_by_its_name_or_its_first_line() {
        for (path, text) in [
            ("/app/main.rs", "// hi\nfn main() {}\n"),
            ("/app/run", "#!/bin/sh\n# hi\n"),
        ] {
            let code = highlight_file(path, text);
            let source: Vec<&str> = text.lines().collect();
            assert_eq!(code.lines.len(), source.len(), "{path}");
            assert!(
                kinds(&code, &source)
                    .iter()
                    .flatten()
                    .any(|(_, kind)| *kind == TokenKind::Comment),
                "{path}"
            );
        }
    }

    #[test]
    fn a_file_too_long_to_colour_comes_back_plain() {
        let text = "// hi\n".repeat(COLOURED / 6 + 1);
        let code = highlight_file("/app/main.rs", &text);
        let source: Vec<&str> = text.lines().collect();
        assert_eq!(code.lines.len(), source.len());
        assert!(
            kinds(&code, &source)
                .iter()
                .flatten()
                .all(|(_, kind)| *kind == TokenKind::Plain)
        );
    }
}
