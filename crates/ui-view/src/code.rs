//! Code coloured by kind of token, as the values a client draws: a fenced
//! block in an agent's markdown and the fragment of a file an edit card
//! shows come back as [`HighlightedCode`], and each client maps a
//! [`TokenKind`] to its own palette. Colouring them is the `ui-code`
//! crate's, which holds the highlighter and its grammars; these values, and
//! the review page that carries runs a host coloured, need neither.

use serde::{Deserialize, Serialize};

/// Which side of a change a line of a diff is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum LineKind {
    Context,
    Added,
    Removed,
}

/// What a run of code is, as far as colouring it goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, uniffi::Enum)]
pub enum TokenKind {
    /// Names, operators and punctuation: the reading ink.
    Plain,
    Keyword,
    String,
    /// Numbers and other literal constants.
    Number,
    Type,
    Function,
    Comment,
    /// A diff's added and removed lines, in a block written as a diff.
    Inserted,
    Deleted,
}

impl TokenKind {
    /// Compact numeric tag used in [`HighlightedCode::lines`] span triples.
    pub const fn tag(self) -> u32 {
        match self {
            Self::Plain => 0,
            Self::Keyword => 1,
            Self::String => 2,
            Self::Number => 3,
            Self::Type => 4,
            Self::Function => 5,
            Self::Comment => 6,
            Self::Inserted => 7,
            Self::Deleted => 8,
        }
    }

    pub const fn from_tag(tag: u32) -> Self {
        match tag {
            1 => Self::Keyword,
            2 => Self::String,
            3 => Self::Number,
            4 => Self::Type,
            5 => Self::Function,
            6 => Self::Comment,
            7 => Self::Inserted,
            8 => Self::Deleted,
            _ => Self::Plain,
        }
    }
}

/// 31-bit FNV-1a hash of a line's UTF-8 bytes, fitting cleanly in both
/// unsigned `u32` (Rust/Swift) and signed 32-bit `Int` (Kotlin).
pub fn line_hash(line: &str) -> u32 {
    let line = line.strip_suffix('\r').unwrap_or(line);
    let mut h: u32 = 0x811c_9dc5;
    for &b in line.as_bytes() {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    h & 0x7fff_ffff
}

/// A stretch of one line's text that is all one kind.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, uniffi::Record)]
pub struct CodeRun {
    pub text: String,
    pub kind: TokenKind,
}

/// Highlighted code returned across the bridge: packed non-plain token spans
/// per line referencing the caller's own line strings by UTF-8 byte offsets.
///
/// Each element of `lines` is a flat list of `(start, end, kind)` triples
/// (`start < end`, UTF-8 byte offsets into that line, `kind` =
/// [`TokenKind::tag`]); `TokenKind::Plain` runs are omitted. `hashes` holds
/// [`line_hash`] for each highlighted line so a client holding an earlier
/// streaming answer skips any line whose text moved on.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct HighlightedCode {
    pub lines: Vec<Vec<u32>>,
    pub hashes: Vec<u32>,
    /// False while work under way would colour more of it: a grammar being
    /// built, or a block still streaming that has lines not yet passed
    /// over. A client that draws an unsettled result draws it again soon
    /// (within a tenth of a second), asking afresh.
    pub settled: bool,
}

impl HighlightedCode {
    /// Expands the packed spans against `source_lines`, producing plain runs
    /// for gaps and for any line whose text no longer matches `hashes`.
    pub fn runs(&self, source_lines: &[&str]) -> Vec<Vec<CodeRun>> {
        source_lines
            .iter()
            .enumerate()
            .map(|(index, &raw)| {
                let line = raw.strip_suffix('\r').unwrap_or(raw);
                if line.is_empty() {
                    return Vec::new();
                }
                let Some(spans) = self.lines.get(index) else {
                    return vec![CodeRun {
                        text: line.to_owned(),
                        kind: TokenKind::Plain,
                    }];
                };
                if self.hashes.get(index).copied() != Some(line_hash(line)) || spans.is_empty() {
                    return vec![CodeRun {
                        text: line.to_owned(),
                        kind: TokenKind::Plain,
                    }];
                }
                let mut out = Vec::with_capacity((spans.len() / 3) * 2 + 1);
                let mut cursor = 0usize;
                for &[start, end, tag] in spans.as_chunks::<3>().0 {
                    let start = start as usize;
                    let end = end as usize;
                    let kind = TokenKind::from_tag(tag);
                    if start < cursor || end <= start || end > line.len() {
                        continue;
                    }
                    if !line.is_char_boundary(start) || !line.is_char_boundary(end) {
                        continue;
                    }
                    if start > cursor {
                        out.push(CodeRun {
                            text: line[cursor..start].to_owned(),
                            kind: TokenKind::Plain,
                        });
                    }
                    out.push(CodeRun {
                        text: line[start..end].to_owned(),
                        kind,
                    });
                    cursor = end;
                }
                if cursor < line.len() {
                    out.push(CodeRun {
                        text: line[cursor..].to_owned(),
                        kind: TokenKind::Plain,
                    });
                }
                out
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_result_crosses_as_json() {
        let code = HighlightedCode {
            lines: vec![vec![0, 2, TokenKind::Keyword.tag()]],
            hashes: vec![line_hash("fn main()")],
            settled: true,
        };
        let json = serde_json::to_string(&code).unwrap();
        assert_eq!(
            serde_json::from_str::<HighlightedCode>(&json).unwrap(),
            code
        );
        assert_eq!(
            code.runs(&["fn main()"]),
            vec![vec![
                CodeRun {
                    text: "fn".into(),
                    kind: TokenKind::Keyword,
                },
                CodeRun {
                    text: " main()".into(),
                    kind: TokenKind::Plain,
                },
            ]]
        );
        // CRLF lines strip the trailing `\r` before hashing and slicing spans.
        assert_eq!(line_hash("fn main()\r"), line_hash("fn main()"));
        assert_eq!(
            code.runs(&["fn main()\r"]),
            vec![vec![
                CodeRun {
                    text: "fn".into(),
                    kind: TokenKind::Keyword,
                },
                CodeRun {
                    text: " main()".into(),
                    kind: TokenKind::Plain,
                },
            ]]
        );
    }
}
