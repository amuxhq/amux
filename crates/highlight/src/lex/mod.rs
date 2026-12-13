//! Line-stateful pure-Rust lexers for every supported [`Language`].

pub(crate) mod code;
mod data;
mod markup;
mod shell;

use crate::{Language, TokenKind, TokenSpan};

/// Copyable cross-line lexer state (64 bits, zero heap allocations).
///
/// Feed [`LineState::default()`] into the first line of a file, and pass the
/// returned [`LineState`] into the next line. Two lines highlighted with the
/// same input [`LineState`] produce identical spans and identical output state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct LineState(pub(crate) u64);

impl LineState {
    pub(crate) const BLOCK_COMMENT: u8 = 1;
    pub(crate) const DOUBLE_STRING: u8 = 2;
    pub(crate) const SINGLE_STRING: u8 = 3;
    pub(crate) const TRIPLE_DOUBLE_STRING: u8 = 4;
    pub(crate) const TRIPLE_SINGLE_STRING: u8 = 5;
    pub(crate) const BACKTICK_STRING: u8 = 6;
    /// Rust `r#"..."#`, Swift `#"..."#`, Lua `[=[...]=]`, C++ `R"d(...)d"`, Nix `''...''`.
    pub(crate) const RAW_STRING: u8 = 7;
    pub(crate) const HTML_COMMENT: u8 = 8;
    pub(crate) const XML_CDATA: u8 = 9;
    pub(crate) const HTML_TAG: u8 = 10;
    pub(crate) const HTML_SCRIPT: u8 = 11;
    pub(crate) const HTML_STYLE: u8 = 12;
    pub(crate) const MD_FENCE: u8 = 13;
    pub(crate) const YAML_BLOCK: u8 = 14;
    pub(crate) const HEREDOC: u8 = 15;
    pub(crate) const RUBY_COMMENT: u8 = 16;
    pub(crate) const DOCKER_CONT: u8 = 17;
    pub(crate) const DIFF: u8 = 18;
    pub(crate) const CSS_BLOCK: u8 = 19;
    pub(crate) const LUA_COMMENT: u8 = 20;
    pub(crate) const SQL_DOLLAR_STRING: u8 = 21;

    #[inline]
    pub(crate) const fn new(mode: u8, payload: u64) -> Self {
        Self((mode as u64) | (payload << 8))
    }

    #[inline]
    pub(crate) const fn mode(self) -> u8 {
        (self.0 & 0xff) as u8
    }

    #[inline]
    pub(crate) const fn payload(self) -> u64 {
        self.0 >> 8
    }
}

/// Accumulates byte spans for a single line, merging adjacent spans of the
/// same [`TokenKind`] and dropping empty spans.
pub(crate) struct Emitter<'a> {
    out: &'a mut Vec<TokenSpan>,
}

impl<'a> Emitter<'a> {
    #[inline]
    pub(crate) fn new(out: &'a mut Vec<TokenSpan>) -> Self {
        Self { out }
    }

    #[inline]
    pub(crate) fn emit(&mut self, start: usize, end: usize, kind: TokenKind) {
        if start >= end {
            return;
        }
        let start = start as u32;
        let end = end as u32;
        if let Some(last) = self.out.last_mut()
            && last.kind == kind
            && last.end == start
        {
            last.end = end;
            return;
        }
        self.out.push(TokenSpan { start, end, kind });
    }
}

/// 32-bit FNV-1a hash for compact cross-line delimiters (heredocs, SQL `$tag$`, C++ `R"d(...)d"`).
#[inline]
pub(crate) fn fnv32(bytes: &[u8]) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for &b in bytes {
        h ^= b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

/// Dispatches one line to its language scanner.
pub(crate) fn lex_line(
    line: &str,
    language: Language,
    state: LineState,
    out: &mut Vec<TokenSpan>,
) -> LineState {
    match language {
        Language::Diff => lex_diff_line(line, state, out),
        Language::Json => data::lex_json_line(line, state, out),
        Language::Yaml => data::lex_yaml_line(line, state, out),
        Language::Toml => data::lex_toml_line(line, state, out),
        Language::Ini => data::lex_ini_line(line, state, out),
        Language::Shell => shell::lex_shell_line(line, state, out),
        Language::Makefile => shell::lex_makefile_line(line, state, out),
        Language::Dockerfile => shell::lex_dockerfile_line(line, state, out),
        Language::Html => markup::lex_html_line(line, state, out),
        Language::Xml => markup::lex_xml_line(line, state, out),
        Language::Css => markup::lex_css_line(line, state, out),
        Language::Markdown => markup::lex_markdown_line(line, state, out),
        _ => code::lex_code_line(line, language, state, out),
    }
}

/// Unified diff highlighting for a whole block (with 1-line lookahead for
/// `--- ` / `+++ ` headers outside a counted hunk).
pub(crate) fn highlight_diff_with(code: &str, mut on_line: impl FnMut(&str, &[TokenSpan])) {
    let lines: Vec<&str> = code.lines().collect();
    let (mut old_left, mut new_left) = (0u32, 0u32);
    let mut header_follows = false;
    let mut spans = Vec::with_capacity(1);
    for (at, &line) in lines.iter().enumerate() {
        let kind = if let Some(header) = line.strip_prefix("@@") {
            (old_left, new_left) = hunk_counts(header).unwrap_or((0, 0));
            header_follows = false;
            TokenKind::Plain
        } else if old_left > 0 || new_left > 0 {
            match line.as_bytes().first() {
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
                    && lines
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
        spans.clear();
        if !line.is_empty() {
            spans.push(TokenSpan {
                start: 0,
                end: line.len() as u32,
                kind,
            });
        }
        on_line(line, &spans);
    }
}

/// Single-line diff highlighting using `LineState` (no next-line lookahead).
fn lex_diff_line(line: &str, state: LineState, out: &mut Vec<TokenSpan>) -> LineState {
    let (mut old_left, mut new_left, mut expect_plus) = if state.mode() == LineState::DIFF {
        let p = state.payload();
        (
            (p & 0xffff) as u32,
            ((p >> 16) & 0xffff) as u32,
            ((p >> 32) & 1) != 0,
        )
    } else {
        (0, 0, false)
    };
    let kind = if let Some(header) = line.strip_prefix("@@") {
        (old_left, new_left) = hunk_counts(header).unwrap_or((0, 0));
        expect_plus = false;
        TokenKind::Plain
    } else if old_left > 0 || new_left > 0 {
        expect_plus = false;
        match line.as_bytes().first() {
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
    } else if expect_plus && line.starts_with("+++ ") {
        expect_plus = false;
        TokenKind::Plain
    } else if line.starts_with("--- ") {
        expect_plus = true;
        TokenKind::Plain
    } else {
        expect_plus = false;
        match line.as_bytes().first() {
            Some(b'+') => TokenKind::Inserted,
            Some(b'-') => TokenKind::Deleted,
            _ => TokenKind::Plain,
        }
    };
    if !line.is_empty() {
        out.push(TokenSpan {
            start: 0,
            end: line.len() as u32,
            kind,
        });
    }
    let payload = (old_left.min(0xffff) as u64)
        | ((new_left.min(0xffff) as u64) << 16)
        | ((expect_plus as u64) << 32);
    if payload == 0 {
        LineState::default()
    } else {
        LineState::new(LineState::DIFF, payload)
    }
}

/// The old and new line counts of a hunk header after its `@@`: `-3,2 +3,4 @@`,
/// a count left out being one. None for a header without both ranges.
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
