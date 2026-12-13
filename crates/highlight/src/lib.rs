//! Pure-Rust, line-stateful syntax highlighting and token-based definitions
//! for the code amux shows in chats, diffs, and file views.
//!
//! Highlighting is stateless, synchronous, and zero-startup: there are no
//! C grammars, no query compilation, no background compilation threads, and
//! no unsettled placeholder frames. Every language is scanned with a copyable
//! cross-line [`LineState`], so callers can highlight:
//!
//! - one line at a time ([`highlight_line`]) for O(new lines) streaming or
//!   viewport rendering,
//! - a whole block into a streaming callback ([`highlight_with`]) with zero
//!   per-token string allocations,
//! - a whole file into a flat two-allocation buffer ([`highlight`]), or
//! - a whole file for both highlighting and [`Definitions`] in one pass
//!   ([`analyze`]).
//!
//! A client maps each [`TokenKind`] to a colour of its own palette, so code
//! reads in the user's colours on every client. A language is picked from a
//! fence's info string or a file's path and `#!` line ([`Language`]);
//! unrecognised languages stay plain.

mod definitions;
mod language;
mod lex;

pub use definitions::{Definition, DefinitionKind, Definitions, LineRange};
pub use language::Language;
pub use lex::LineState;

/// What a run of code is, as far as colouring it goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TokenKind {
    /// Spaces, prose, and whatever else is not code.
    Plain,
    Keyword,
    String,
    Number,
    /// A type's name, and a lifetime.
    Type,
    /// A function's name, where it is defined and where it is called.
    Function,
    Comment,
    /// A name that is none of the more telling kinds below.
    Variable,
    /// A parameter where it is declared, an argument's name where it is
    /// given, and a command's flag.
    Parameter,
    /// A field, an object's key or a setting's.
    Property,
    /// A module, namespace or package.
    Module,
    /// A literal word (`true`, `nil`), a symbol, or a named constant.
    Constant,
    /// The object at hand: `self`, `this`, `super`.
    Receiver,
    /// An annotation's name, or a markup tag's attribute.
    Attribute,
    /// A markup element's name.
    Tag,
    /// What is not a string's own text: an escape, and an interpolation's
    /// marks.
    Escape,
    Operator,
    /// Brackets and separators.
    Punctuation,
    /// A diff's added and removed lines.
    Inserted,
    Deleted,
}

/// A stretch of one line's text as a byte range into that line, tagged with
/// its [`TokenKind`]. Neighbouring spans on a line differ in kind; an empty
/// line has none. Space after a token belongs to the token's span: it shows
/// no colour, and a run of its own would only cost the one who draws it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TokenSpan {
    pub start: u32,
    pub end: u32,
    pub kind: TokenKind,
}

impl TokenSpan {
    #[inline]
    pub fn len(self) -> usize {
        (self.end - self.start) as usize
    }

    #[inline]
    pub fn is_empty(self) -> bool {
        self.start == self.end
    }
}

/// A whole block or file highlighted into two flat allocations: every line's
/// spans packed contiguously, plus `line_starts` (length `lines + 1`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HighlightedLines {
    spans: Vec<TokenSpan>,
    line_starts: Vec<u32>,
}

impl HighlightedLines {
    /// An empty highlighted block (zero lines).
    pub fn empty() -> Self {
        Self {
            spans: Vec::new(),
            line_starts: vec![0],
        }
    }

    /// Number of lines (matches `code.lines().count()`).
    #[inline]
    pub fn len(&self) -> usize {
        self.line_starts.len().saturating_sub(1)
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The spans of line `index`, with byte offsets into that line.
    #[inline]
    pub fn line(&self, index: usize) -> &[TokenSpan] {
        let start = self.line_starts[index] as usize;
        let end = self.line_starts[index + 1] as usize;
        &self.spans[start..end]
    }

    /// All spans across every line, packed flat.
    #[inline]
    pub fn all_spans(&self) -> &[TokenSpan] {
        &self.spans
    }

    /// Start index into [`all_spans`](Self::all_spans) for each line, with a
    /// trailing sentinel equal to `all_spans().len()`.
    #[inline]
    pub fn line_starts(&self) -> &[u32] {
        &self.line_starts
    }

    /// Iterate over every line's `&[TokenSpan]`.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = &[TokenSpan]> {
        (0..self.len()).map(|i| self.line(i))
    }
}

/// Both the syntax highlighting and the definitions of a file, produced in
/// one pass.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Analysis {
    pub lines: HighlightedLines,
    pub definitions: Definitions,
}

/// Highlights a single line (without trailing `\r` or `\n`), clearing and
/// filling `out` with merged non-empty spans covering `0..line.len()`, and
/// returning the [`LineState`] to feed into the next line.
pub fn highlight_line(
    line: &str,
    language: Option<Language>,
    state: LineState,
    out: &mut Vec<TokenSpan>,
) -> LineState {
    out.clear();
    let Some(language) = language else {
        if !line.is_empty() {
            out.push(TokenSpan {
                start: 0,
                end: line.len() as u32,
                kind: TokenKind::Plain,
            });
        }
        return LineState::default();
    };
    lex::lex_line(line, language, state, out)
}

/// Highlights `code` line by line (matching [`str::lines`]), invoking
/// `on_line(line_str, spans)` with a reused scratch buffer so callers can
/// pack or emit runs with zero per-token string allocations.
pub fn highlight_with(
    code: &str,
    language: Option<Language>,
    mut on_line: impl FnMut(&str, &[TokenSpan]),
) {
    if code.is_empty() {
        return;
    }
    if language == Some(Language::Diff) {
        lex::highlight_diff_with(code, on_line);
        return;
    }
    let mut state = LineState::default();
    let mut spans = Vec::with_capacity(32);
    for line in code.lines() {
        state = highlight_line(line, language, state, &mut spans);
        on_line(line, &spans);
    }
}

/// Highlights a whole block or file into a flat [`HighlightedLines`].
pub fn highlight(code: &str, language: Option<Language>) -> HighlightedLines {
    if code.is_empty() {
        return HighlightedLines::empty();
    }
    // Rough initial capacity avoids repeated reallocs on large files.
    let est_lines = (code.len() / 32).max(4);
    let mut spans = Vec::with_capacity(est_lines * 4);
    let mut line_starts = Vec::with_capacity(est_lines + 1);
    line_starts.push(0);
    highlight_with(code, language, |_line, line_spans| {
        spans.extend_from_slice(line_spans);
        line_starts.push(spans.len() as u32);
    });
    HighlightedLines { spans, line_starts }
}

/// Highlights `code` and extracts its [`Definitions`] in a single pass,
/// reusing the highlighted spans so comments and strings are never scanned
/// twice.
pub fn analyze(code: &str, language: Option<Language>) -> Analysis {
    let lines = highlight(code, language);
    let definitions = match language {
        Some(lang) if Definitions::supported(lang) => definitions::extract(code, lang, &lines),
        _ => Definitions::default(),
    };
    Analysis { lines, definitions }
}

#[cfg(test)]
mod tests;
