//! Code coloured by kind of token, as the values a client draws: a fenced
//! block in an agent's markdown and the fragment of a file an edit card
//! shows come back as [`HighlightedCode`], and each client maps a
//! [`TokenKind`] to its own palette. Colouring them is the `ui-code`
//! crate's; these values, and the review page that carries runs a host
//! coloured, hold only the packed spans.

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

impl TokenKind {
    /// Compact numeric tag used in [`HighlightedCode::lines`] span triples:
    /// the kinds' order above, which clients number them by.
    pub const fn tag(self) -> u32 {
        match self {
            Self::Plain => 0,
            Self::Keyword => 1,
            Self::String => 2,
            Self::Number => 3,
            Self::Type => 4,
            Self::Function => 5,
            Self::Comment => 6,
            Self::Variable => 7,
            Self::Parameter => 8,
            Self::Property => 9,
            Self::Module => 10,
            Self::Constant => 11,
            Self::Receiver => 12,
            Self::Attribute => 13,
            Self::Tag => 14,
            Self::Escape => 15,
            Self::Operator => 16,
            Self::Punctuation => 17,
            Self::Inserted => 18,
            Self::Deleted => 19,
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
            7 => Self::Variable,
            8 => Self::Parameter,
            9 => Self::Property,
            10 => Self::Module,
            11 => Self::Constant,
            12 => Self::Receiver,
            13 => Self::Attribute,
            14 => Self::Tag,
            15 => Self::Escape,
            16 => Self::Operator,
            17 => Self::Punctuation,
            18 => Self::Inserted,
            19 => Self::Deleted,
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
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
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

/// One line of a patch, numbered on the side it belongs to (the new file
/// for context and added lines, the old for removed ones) when the provider
/// said where its hunk starts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct PatchLine {
    #[uniffi(default = None)]
    pub number: Option<u32>,
    pub kind: LineKind,
    pub text: String,
}

/// A stretch of a patch whose lines are neighbours in the file: one
/// hunk of a diff, or one of the places a Claude edit replaces text.
///
/// A file's change is always carried as its hunks, by an edit ask's card
/// and by a landed edit's head alike, because the lines of two hunks are
/// not neighbours. Kept apart in the data itself, nothing that reads the
/// lines as code (the highlighting, which a comment or string one hunk
/// leaves open would otherwise run into the next) can join them, whether
/// or not a client draws where each starts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct PatchHunk {
    /// Where the hunk starts, when the provider said: a diff's hunk header
    /// does, a Claude edit's replacement is only text and does not.
    #[uniffi(default = None)]
    pub start: Option<HunkStart>,
    pub lines: Vec<PatchLine>,
}

/// A hunk's first line in the old file and in the new.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct HunkStart {
    pub old: u32,
    pub new: u32,
}

/// What turns `old` into `new`, line by line, with up to `around` lines that
/// stay on each side of a change. For texts a person reads whole: it takes
/// time and room for every pair of their lines.
pub fn changed_lines(old: &str, new: &str, around: usize) -> Vec<PatchHunk> {
    let (old, new): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
    // How many lines the rest of the two share, from each pair of places on.
    let wide = new.len() + 1;
    let mut shared = vec![0u32; (old.len() + 1) * wide];
    for at in (0..old.len()).rev() {
        for to in (0..new.len()).rev() {
            shared[at * wide + to] = match old[at] == new[to] {
                true => shared[(at + 1) * wide + to + 1] + 1,
                false => shared[(at + 1) * wide + to].max(shared[at * wide + to + 1]),
            };
        }
    }
    let line = |kind, number: usize, text: &str| PatchLine {
        number: Some(number as u32 + 1),
        kind,
        text: text.to_owned(),
    };
    let mut lines = Vec::new();
    let (mut at, mut to) = (0, 0);
    while at < old.len() || to < new.len() {
        if at < old.len() && to < new.len() && old[at] == new[to] {
            lines.push((at, to, line(LineKind::Context, to, new[to])));
            (at, to) = (at + 1, to + 1);
        } else if to == new.len()
            || at < old.len() && shared[(at + 1) * wide + to] >= shared[at * wide + to + 1]
        {
            lines.push((at, to, line(LineKind::Removed, at, old[at])));
            at += 1;
        } else {
            lines.push((at, to, line(LineKind::Added, to, new[to])));
            to += 1;
        }
    }
    let changes: Vec<usize> = (0..lines.len())
        .filter(|at| lines[*at].2.kind != LineKind::Context)
        .collect();
    let mut hunks: Vec<PatchHunk> = Vec::new();
    let mut shown = 0;
    for change in changes {
        let from = change.saturating_sub(around);
        if from > shown || hunks.is_empty() {
            let (old, new, _) = &lines[from];
            hunks.push(PatchHunk {
                start: Some(HunkStart {
                    old: *old as u32 + 1,
                    new: *new as u32 + 1,
                }),
                lines: Vec::new(),
            });
            shown = from;
        }
        let to = (change + around + 1).min(lines.len());
        let hunk = hunks.last_mut().expect("one was just begun");
        let more = lines[shown.min(to)..to].iter();
        hunk.lines.extend(more.map(|(_, _, line)| line.clone()));
        shown = shown.max(to);
    }
    hunks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_changed_text_shows_its_changes_and_what_is_beside_them() {
        let shown = |old: &str, new: &str| {
            let hunks = changed_lines(old, new, 1);
            let line = |line: &PatchLine| match line.kind {
                LineKind::Added => format!("+{}", line.text),
                LineKind::Removed => format!("-{}", line.text),
                LineKind::Context => line.text.clone(),
            };
            let of = |hunk: &PatchHunk| hunk.lines.iter().map(line).collect::<Vec<_>>().join(" ");
            hunks.iter().map(of).collect::<Vec<_>>()
        };
        assert_eq!(shown("a\nb\nc\nd", "a\nb\nnew\nc\nd"), ["b +new c"]);
        assert_eq!(shown("a\nb\nc", "a\nB\nc"), ["a -b +B c"]);
        // Two that share the line between them are one.
        assert_eq!(shown("a\nb\nc", "A\nb\nC"), ["-a +A b -c +C"]);
        assert_eq!(
            shown("a\nb\nc\nd\ne", "A\nb\nc\nd\nE"),
            ["-a +A b", "d -e +E"]
        );
        assert_eq!(shown("", "a\nb"), ["+a +b"]);
        assert_eq!(shown("a", ""), ["-a"]);
        assert_eq!(shown("a\nb", "a\nb"), [""; 0]);
        let start = changed_lines("a\nb\nc", "a\nb\nc\nd", 1)[0].start;
        assert_eq!(start, Some(HunkStart { old: 3, new: 3 }));
    }

    #[test]
    fn the_result_crosses_as_json() {
        let code = HighlightedCode {
            lines: vec![vec![0, 2, TokenKind::Keyword.tag()]],
            hashes: vec![line_hash("fn main()")],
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
