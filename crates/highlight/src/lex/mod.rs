//! Line-stateful pure-Rust lexers for every supported [`Language`].

pub(crate) mod code;
mod data;
mod markup;
mod names;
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
    /// Inside a signature, an attribute or a `use` list.
    pub(crate) const REGION: u8 = 22;
    /// Inside a JSX tag whose attributes run over the line.
    pub(crate) const JSX_TAG: u8 = 23;
    /// Between JSX tags, where words are text.
    pub(crate) const JSX_TEXT: u8 = 24;
    /// A shell command's arguments, carried over the line by a `\`.
    pub(crate) const SHELL_ARGS: u8 = 25;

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
/// same [`TokenKind`], giving the space after a token to that token's span,
/// and dropping empty spans.
pub(crate) struct Emitter<'a> {
    line: &'a str,
    out: &'a mut Vec<TokenSpan>,
    /// How many strings the line is within: `"${"${line}"}"`.
    nested: u8,
}

/// Code within strings within strings is told apart this deep. What lies
/// deeper is plain, so that no file can exhaust the stack.
const MAX_NESTED: u8 = 8;

impl<'a> Emitter<'a> {
    #[inline]
    pub(crate) fn new(line: &'a str, out: &'a mut Vec<TokenSpan>) -> Self {
        Self {
            line,
            out,
            nested: 0,
        }
    }

    /// Lexes a stretch of the line that is code of its own, such as a
    /// string's `${…}`. `lex` fills in the spans of the text it is given.
    pub(crate) fn nest(
        &mut self,
        start: usize,
        end: usize,
        lex: impl FnOnce(&str, &mut Emitter) -> LineState,
    ) -> LineState {
        if self.nested == MAX_NESTED {
            self.emit(start, end, TokenKind::Plain);
            return LineState::default();
        }
        let line = &self.line[start..end];
        let mut out = Vec::with_capacity(8);
        let state = lex(
            line,
            &mut Emitter {
                line,
                out: &mut out,
                nested: self.nested + 1,
            },
        );
        for span in &out {
            self.emit(
                start + span.start as usize,
                start + span.end as usize,
                span.kind,
            );
        }
        state
    }

    /// Space joins the token before it, to keep spans few. A string's end is
    /// left exact: two in a row are two strings.
    #[inline]
    pub(crate) fn emit(&mut self, start: usize, end: usize, kind: TokenKind) {
        if start >= end {
            return;
        }
        if let Some(last) = self.out.last_mut()
            && last.end == start as u32
            && (last.kind == kind
                || (kind == TokenKind::Plain
                    && last.kind != TokenKind::String
                    && self.line.as_bytes()[start..end]
                        .iter()
                        .all(|b| matches!(b, b' ' | b'\t'))))
        {
            last.end = end as u32;
            return;
        }
        self.out.push(TokenSpan {
            start: start as u32,
            end: end as u32,
            kind,
        });
    }

    /// A stretch of a string's text whose `\` escapes are told apart.
    pub(crate) fn emit_escaped(&mut self, start: usize, end: usize) {
        let b = self.line.as_bytes();
        let mut from = start;
        // Strings are short, and a plain scan beats a searcher's setup.
        while let Some(at) = b[from..end].iter().position(|&c| c == b'\\')
            && from + at + 1 < end
        {
            let at = from + at;
            let next = escape_end(self.line, at).min(end);
            self.emit(from, at, TokenKind::String);
            self.emit(at, next, TokenKind::Escape);
            from = next;
        }
        self.emit(from, end, TokenKind::String);
    }
}

/// Where the escape whose `\` is at `at` ends: `\n`, `\x7f`, `\u00e9`,
/// `\u{1f600}`. Something follows the `\`.
fn escape_end(line: &str, at: usize) -> usize {
    let b = line.as_bytes();
    let hex = |from: usize, most: usize| {
        from + b[from..]
            .iter()
            .take(most)
            .take_while(|c| c.is_ascii_hexdigit())
            .count()
    };
    match b[at + 1] {
        b'x' => hex(at + 2, 2),
        b'u' if b.get(at + 2) == Some(&b'{') => {
            let digits = hex(at + 3, 8);
            digits + usize::from(b.get(digits) == Some(&b'}'))
        }
        b'u' => hex(at + 2, 4),
        b'U' => hex(at + 2, 8),
        _ => next_char(line, at + 1),
    }
}

/// The byte after the character at `i`.
#[inline]
pub(crate) fn next_char(s: &str, i: usize) -> usize {
    if s.as_bytes()[i] < 0x80 {
        i + 1
    } else {
        i + s[i..].chars().next().map_or(1, char::len_utf8)
    }
}

/// How punctuation is coloured where a language gives it no other meaning.
pub(crate) fn punctuation(c: u8) -> TokenKind {
    match c {
        b'(' | b')' | b'[' | b']' | b'{' | b'}' | b',' | b';' | b':' | b'.' => {
            TokenKind::Punctuation
        }
        b'+' | b'-' | b'*' | b'/' | b'%' | b'=' | b'<' | b'>' | b'!' | b'&' | b'|' | b'^'
        | b'~' | b'?' | b'@' => TokenKind::Operator,
        _ => TokenKind::Plain,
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
        Language::Shell => shell::lex_shell_line(line, state, &mut Emitter::new(line, out)),
        Language::Makefile => shell::lex_makefile_line(line, state, out),
        Language::Dockerfile => shell::lex_dockerfile_line(line, state, out),
        Language::Html => markup::lex_html_line(line, state, out),
        Language::Xml => markup::lex_xml_line(line, state, out),
        Language::Css => markup::lex_css_line(line, state, &mut Emitter::new(line, out)),
        Language::Markdown => markup::lex_markdown_line(line, state, out),
        _ => code::lex_code_line(line, language, state, &mut Emitter::new(line, out)),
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
