//! Code coloured by kind of token, for the code a client draws itself: a
//! fenced block in an agent's markdown, which each client parses on its
//! own, and the fragment of a file an edit card shows. Every client calls
//! the same functions, so a block reads with the same runs on each; each
//! client maps a [`TokenKind`] to its own palette.
//!
//! The values are `ui-view`'s ([`HighlightedCode`]); this crate is the part
//! of the view layer that colours them, kept apart because the colouring is
//! tree-sitter and its grammars, which are C. A client that never draws code
//! depends on `ui-view` alone and builds without a C compiler.
//!
//! The highlighting is the `highlight` crate's, through the [`Highlighter`]
//! the caller gives: in a client, the one the process shares
//! ([`Highlighter::shared`]); in a test, one whose background work the test
//! runs when it chooses ([`HeldJobs`]). Its grammars are built in the
//! background on first use, so a result can come back plain and not
//! [settled](HighlightedCode::settled): the client draws what it got and
//! asks again soon.

use std::time::Instant;

/// What the code functions highlight with: a client passes the one the
/// process shares, [`Highlighter::shared`], and a test one built on
/// [`HeldJobs`], whose background work it runs when it chooses.
pub use highlight::{HeldJobs, Highlighter};
use highlight::{Highlighted, Language};
use ui_view::{HighlightedCode, LineKind, PatchHunk, PatchLine, TokenKind, line_hash};

/// A fenced code block, its language from the fence's info string (its
/// first word, through the alias table agents' words need: `zsh` is
/// shell, `jsonc` JSON). An unknown or missing language is drawn plain; a
/// `diff` block is coloured by its lines' `+` and `-`. One line comes back
/// for each of the code's lines, as `str::lines` splits them.
///
/// `streaming` is for the one block still being written: the last block
/// of a message still streaming in, whose closing fence has not arrived.
/// Its completed lines are highlighted in the background at a bounded rate
/// and the rest comes back plain, because highlighting it whole on every
/// line that arrives costs time quadratic in its length. Every other block,
/// a finished one, is highlighted once and kept by content.
pub fn highlight_block(
    highlighter: &Highlighter,
    code: &str,
    info: &str,
    streaming: bool,
) -> HighlightedCode {
    block(highlighter, code, info, streaming.then(Instant::now))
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
pub fn highlight_patch(
    highlighter: &Highlighter,
    path: &str,
    hunks: &[PatchHunk],
) -> HighlightedCode {
    let mut out = HighlightedCode {
        lines: Vec::new(),
        hashes: Vec::new(),
        settled: true,
    };
    // A file without an extension is read by a `#!` on the patch's first
    // line, where an edit that writes or starts a script carries it; the
    // later hunks are of the same file.
    let first = hunks.iter().flat_map(|hunk| &hunk.lines).next();
    let language = first.and_then(|line| Language::from_file(path, &line.text));
    for hunk in hunks {
        let code = match language {
            Some(language) => fragment(highlighter, language, &hunk.lines),
            None => HighlightedCode {
                lines: vec![Vec::new(); hunk.lines.len()],
                hashes: hunk
                    .lines
                    .iter()
                    .map(|line| line_hash(&line.text))
                    .collect(),
                settled: true,
            },
        };
        out.lines.extend(code.lines);
        out.hashes.extend(code.hashes);
        out.settled &= code.settled;
    }
    out
}

/// The longest file that is coloured, in bytes. Its colours are several
/// numbers for every word, so a file of megabytes would take seconds to
/// read and many times its own size to hold; past this it is data more than
/// code.
const COLOURED: usize = 1_000_000;

/// A whole file, coloured as the file at `path` is: one result line for
/// each of its lines, as `str::lines` splits them. One too long to colour
/// comes back plain. Nothing is kept: the page showing the file holds its
/// colours and lets them go with it.
pub fn highlight_file(highlighter: &Highlighter, path: &str, text: &str) -> HighlightedCode {
    let first = text.lines().next().unwrap_or_default();
    let language = Language::from_file(path, first).filter(|_| text.len() <= COLOURED);
    packed(highlighter.highlight_unkept(text, language))
}

/// `streaming` carries the time a streaming block is asked at, which a
/// test fixes.
fn block(
    highlighter: &Highlighter,
    code: &str,
    info: &str,
    streaming: Option<Instant>,
) -> HighlightedCode {
    let language = Language::from_fence(info);
    let highlighted = match streaming {
        Some(now) => highlighter.highlight_streaming(code, language, now),
        None => highlighter.highlight(code, language),
    };
    packed(highlighted)
}

fn packed(highlighted: Highlighted) -> HighlightedCode {
    let mut lines = Vec::with_capacity(highlighted.lines.len());
    let mut hashes = Vec::with_capacity(highlighted.lines.len());
    for line in highlighted.lines.iter() {
        let (spans, hash) = pack_runs(line);
        lines.push(spans);
        hashes.push(hash);
    }
    HighlightedCode {
        lines,
        hashes,
        settled: highlighted.settled,
    }
}

/// One hunk's lines, coloured in place: the old side (context and removed
/// lines) and the new side (context and added lines) each as code of its
/// own, the context taking the new side's colours.
fn fragment(highlighter: &Highlighter, language: Language, lines: &[PatchLine]) -> HighlightedCode {
    let mut out = HighlightedCode {
        lines: vec![Vec::new(); lines.len()],
        hashes: lines.iter().map(|line| line_hash(&line.text)).collect(),
        settled: true,
    };
    // The old side colours only its removed lines: the context it shares
    // with the new side takes the new side's colours.
    for (left_out, only) in [
        (LineKind::Added, Some(LineKind::Removed)),
        (LineKind::Removed, None),
    ] {
        let side: Vec<(usize, &PatchLine)> = lines
            .iter()
            .enumerate()
            .filter(|(_, line)| line.kind != left_out)
            .collect();
        if !side
            .iter()
            .any(|(_, line)| only.is_none_or(|only| line.kind == only))
        {
            continue;
        }
        let mut code = String::new();
        for (_, line) in &side {
            code.push_str(&line.text);
            code.push('\n');
        }
        let Highlighted {
            lines: coloured,
            settled,
        } = highlighter.highlight(&code, Some(language));
        out.settled &= settled;
        for ((at, line), runs_of) in side.iter().zip(coloured.iter()) {
            if only.is_none_or(|only| line.kind == only) {
                let (spans, hash) = pack_runs(runs_of);
                out.lines[*at] = spans;
                out.hashes[*at] = hash;
            }
        }
    }
    out
}

/// Packs non-plain runs into `(start, end, kind_tag)` UTF-8 byte triples and
/// computes the line's 31-bit FNV-1a hash in a single pass without cloning text.
fn pack_runs(line: &[highlight::Run]) -> (Vec<u32>, u32) {
    let mut spans = Vec::new();
    let mut offset: u32 = 0;
    let mut hash: u32 = 0x811c_9dc5;
    for run in line {
        for &b in run.text.as_bytes() {
            hash ^= u32::from(b);
            hash = hash.wrapping_mul(0x0100_0193);
        }
        let len = run.text.len() as u32;
        let end = offset + len;
        let kind = token_kind(run.kind);
        if kind != TokenKind::Plain && len > 0 {
            spans.push(offset);
            spans.push(end);
            spans.push(kind.tag());
        }
        offset = end;
    }
    (spans, hash & 0x7fff_ffff)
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
            .any(|run| run.text == text && run.kind == kind)
    }

    #[test]
    fn a_block_draws_plain_and_unsettled_until_its_grammar_is_built() {
        let queue = HeldJobs::default();
        let highlighter = queue.highlighter();
        let src = ["fn main() {}"];
        let first = block(&highlighter, "fn main() {}\n", "rust", None);
        assert!(!first.settled);
        assert_eq!(
            kinds(&first, &src),
            vec![vec![("fn main() {}".into(), TokenKind::Plain)]]
        );
        queue.run();
        let ready = block(&highlighter, "fn main() {}\n", "rust", None);
        assert!(ready.settled);
        assert!(has(&ready, &src, 0, "fn", TokenKind::Keyword));
    }

    #[test]
    fn an_unknown_fence_is_plain_and_a_diff_fence_keeps_its_signs() {
        let queue = HeldJobs::default();
        let highlighter = queue.highlighter();
        let plain = block(&highlighter, "puts 1\n", "ruby", None);
        assert!(plain.settled);
        assert_eq!(
            kinds(&plain, &["puts 1"]),
            vec![vec![("puts 1".into(), TokenKind::Plain)]]
        );
        let diff = block(&highlighter, "-a\n+b\n c\n", "diff", Some(Instant::now()));
        assert!(diff.settled);
        assert_eq!(
            kinds(&diff, &["-a", "+b", " c"]),
            vec![
                vec![("-a".into(), TokenKind::Deleted)],
                vec![("+b".into(), TokenKind::Inserted)],
                vec![(" c".into(), TokenKind::Plain)],
            ]
        );
    }

    #[test]
    fn a_streaming_block_colours_its_completed_lines_in_the_background() {
        let queue = HeldJobs::default();
        let highlighter = queue.highlighter();
        highlighter.prepare(Language::Rust);
        let now = Instant::now();
        let src = ["let a = 1;", "let"];
        let first = block(&highlighter, "let a = 1;\nlet", "rust", Some(now));
        assert!(!first.settled, "a pass over the first line is under way");
        assert!(!has(&first, &src, 0, "let", TokenKind::Keyword));
        queue.run();
        let passed = block(&highlighter, "let a = 1;\nlet", "rust", Some(now));
        assert!(passed.settled);
        assert!(has(&passed, &src, 0, "let", TokenKind::Keyword));
        assert_eq!(
            kinds(&passed, &src)[1],
            vec![("let".into(), TokenKind::Plain)]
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
        let queue = HeldJobs::default();
        let highlighter = queue.highlighter();
        highlighter.prepare(Language::Python);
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
        let code = highlight_patch(&highlighter, "src/f.py", &hunks);
        assert!(code.settled);
        assert_eq!(code.lines.len(), 4);
        assert!(has(&code, &src, 0, "def", TokenKind::Keyword));
        assert!(has(&code, &src, 1, "\"\"\"", TokenKind::String));
        assert!(has(&code, &src, 2, "1", TokenKind::Number));
        assert!(has(&code, &src, 3, "    \"\"\"", TokenKind::String));
        let interleaved = block(
            &highlighter,
            "def f():\n    s = \"\"\"\n    n = 1\n    \"\"\"\n",
            "python",
            None,
        );
        assert!(!has(&interleaved, &src, 2, "1", TokenKind::Number));
    }

    #[test]
    fn a_patch_takes_its_files_language_and_none_is_plain() {
        let queue = HeldJobs::default();
        let highlighter = queue.highlighter();
        highlighter.prepare(Language::Python);
        let hunks = [hunk(vec![line(LineKind::Added, "def b(): pass")])];
        let src = patch_sources(&hunks);
        let code = highlight_patch(&highlighter, "b.py", &hunks);
        assert!(code.settled);
        assert!(has(&code, &src, 0, "def", TokenKind::Keyword));
        let plain = highlight_patch(&highlighter, "notes.txt", &hunks);
        assert!(plain.settled);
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
        let queue = HeldJobs::default();
        let highlighter = queue.highlighter();
        highlighter.prepare(Language::Rust);
        let hunks = [
            hunk(vec![
                line(LineKind::Context, "fn a() {}"),
                line(LineKind::Added, "/* opened here"),
            ]),
            hunk(vec![line(LineKind::Added, "fn far() {}")]),
        ];
        let src = patch_sources(&hunks);
        let code = highlight_patch(&highlighter, "src/lib.rs", &hunks);
        assert!(code.settled);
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
        let joined = highlight_patch(&highlighter, "src/lib.rs", &joined);
        assert!(!has(&joined, &joined_src, 2, "fn", TokenKind::Keyword));
    }

    /// A script without an extension is read by the `#!` its patch starts
    /// with, in every hunk: the later ones are of the same file.
    #[test]
    fn a_scripts_later_hunks_take_the_language_its_first_line_names() {
        let queue = HeldJobs::default();
        let highlighter = queue.highlighter();
        highlighter.prepare(Language::Python);
        let hunks = [
            hunk(vec![line(LineKind::Context, "#!/usr/bin/env python3")]),
            hunk(vec![line(LineKind::Added, "def far(): pass")]),
        ];
        let src = patch_sources(&hunks);
        let code = highlight_patch(&highlighter, "bin/tool", &hunks);
        assert!(code.settled);
        assert!(
            has(&code, &src, 1, "def", TokenKind::Keyword),
            "{:?}",
            kinds(&code, &src)
        );
    }

    #[test]
    fn an_edit_whose_grammar_is_building_is_unsettled() {
        let queue = HeldJobs::default();
        let highlighter = queue.highlighter();
        let hunks = [hunk(vec![line(LineKind::Added, "func main() {}")])];
        let src = patch_sources(&hunks);
        let code = highlight_patch(&highlighter, "main.go", &hunks);
        assert!(!code.settled);
        assert_eq!(
            kinds(&code, &src),
            vec![vec![("func main() {}".into(), TokenKind::Plain)]]
        );
    }

    #[test]
    fn a_file_is_coloured_by_its_name_or_its_first_line() {
        let highlighter = Highlighter::shared();
        highlighter.preload();
        for (path, text) in [
            ("/app/main.rs", "// hi\nfn main() {}\n"),
            ("/app/run", "#!/bin/sh\n# hi\n"),
        ] {
            let code = highlight_file(highlighter, path, text);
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
        let highlighter = Highlighter::shared();
        highlighter.preload();
        let text = "// hi\n".repeat(COLOURED / 6 + 1);
        let code = highlight_file(highlighter, "/app/main.rs", &text);
        assert!(code.settled);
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
