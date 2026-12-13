//! The definitions in a file: its modules, types, functions and item-level
//! constants, each with its kind, name, lines and the definition it sits
//! in. From them come where a line sits in the code, as a chain of short
//! labels (`impl Store › fn open`), and the outline of the definitions a
//! set of changed lines touches.
//!
//! Definitions are extracted directly from the highlighted token stream in
//! pure Rust, with zero external parsers or query compilation.

mod extract;

use crate::{HighlightedLines, Language, highlight};

/// What a definition is, across languages. The language's own word for it
/// is in the definition's [label](Definition::label); this is for what
/// a client does with any language alike, such as picking an icon.
///
/// Each kind's number is fixed for good, as a protocol enum's values are:
/// a kind is only ever added, with a new number. None is 0, which a
/// protocol enum keeps for a value left unset.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u32)]
pub enum DefinitionKind {
    /// A module or namespace: Rust's `mod`, C++'s and TypeScript's
    /// `namespace`.
    Module = 1,
    /// A class, and its relatives: Swift's `actor`, Java's `record`.
    Class = 2,
    Struct = 3,
    Enum = 4,
    Union = 5,
    /// A set of requirements a type meets: an interface, Rust's `trait`,
    /// Swift's `protocol`.
    Interface = 6,
    /// Methods given to a type declared elsewhere: Rust's `impl`, Swift's
    /// `extension`.
    Impl = 7,
    /// A new name for a type: Rust's and TypeScript's `type`, C++'s
    /// `using`, Swift's `typealias`, and Go's `type` for anything but a
    /// struct or interface.
    TypeAlias = 8,
    /// A function outside any type.
    Function = 9,
    /// A function inside a type, or Go's function with a receiver.
    Method = 10,
    Constructor = 11,
    /// A value fixed at item level: `const`, a module-level all-caps name
    /// in Python, Java's `static final`.
    Constant = 12,
    /// A variable at item level: Rust's `static`, Go's `var`.
    Static = 13,
    /// A macro: Rust's `macro_rules!`.
    Macro = 14,
}

/// A span of a file's lines, counted from 1, both ends included, as a
/// diff counts them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LineRange {
    pub start: u32,
    pub end: u32,
}

impl LineRange {
    /// The lines from `start` to `end`. A range given backwards is read
    /// forwards.
    pub fn new(start: u32, end: u32) -> LineRange {
        LineRange {
            start: start.min(end),
            end: start.max(end),
        }
    }

    /// One line.
    pub fn line(line: u32) -> LineRange {
        LineRange::new(line, line)
    }

    pub fn contains(self, other: LineRange) -> bool {
        self.start <= other.start && other.end <= self.end
    }

    pub fn overlaps(self, other: LineRange) -> bool {
        self.start <= other.end && other.start <= self.end
    }
}

/// One definition in a file.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Definition {
    pub kind: DefinitionKind,
    /// What the definition is called, as the code spells it, with any run
    /// of whitespace as one space.
    pub name: String,
    /// The name as a reader sees it in a chain: with the language's word
    /// for the definition before it (`impl Store`, `fn open`, `func
    /// (*Store).Open`, `class Foo`) or, where the language has none, a
    /// function's parentheses after (`open()` in Java, C or a JavaScript
    /// class).
    pub label: String,
    /// The definition's lines: from its doc comment, attributes or
    /// decorators, if any, to its last line.
    pub lines: LineRange,
    /// The definition this one is inside, as an index into the list it
    /// came in. Parents come before their children.
    pub parent: Option<usize>,
}

/// Every definition in one file, in the order they start, parents before
/// their children.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Definitions {
    pub(crate) definitions: Vec<Definition>,
}

impl Definitions {
    /// The definitions in a whole file. A language without definitions
    /// support, or no language, gives none.
    pub fn of(code: &str, language: Option<Language>) -> Definitions {
        let Some(lang) = language else {
            return Definitions::default();
        };
        if !Definitions::supported(lang) {
            return Definitions::default();
        }
        let lines = highlight(code, Some(lang));
        extract(code, lang, &lines)
    }

    /// Whether the language supports definition extraction.
    pub fn supported(language: Language) -> bool {
        matches!(
            language,
            Language::Rust
                | Language::Swift
                | Language::TypeScript
                | Language::Tsx
                | Language::JavaScript
                | Language::Python
                | Language::Go
                | Language::Shell
                | Language::C
                | Language::Cpp
                | Language::Java
                | Language::Kotlin
                | Language::Sql
                | Language::Ruby
                | Language::Protobuf
                | Language::Zig
                | Language::CSharp
                | Language::Php
                | Language::Lua
                | Language::Elixir
                | Language::Scala
                | Language::GraphQL
                | Language::Hcl
                | Language::Nix
                | Language::Makefile
        )
    }

    pub fn all(&self) -> &[Definition] {
        &self.definitions
    }

    pub fn is_empty(&self) -> bool {
        self.definitions.is_empty()
    }

    /// Where the lines sit in the code: the definitions that hold all of
    /// them, outermost first. For a hunk, pass its changed lines, not its
    /// context, which may reach into the definition before.
    ///
    /// Where two definitions share the lines, as two one-line functions on
    /// one line can, the first is taken.
    pub fn enclosing(&self, lines: LineRange) -> Vec<&Definition> {
        let mut innermost: Option<(usize, usize)> = None;
        for (index, definition) in self.definitions.iter().enumerate() {
            if !definition.lines.contains(lines) {
                continue;
            }
            let depth = self.depth(index);
            if innermost.is_none_or(|(_, deepest)| depth > deepest) {
                innermost = Some((index, depth));
            }
        }
        let mut chain = Vec::new();
        let mut at = innermost.map(|(index, _)| index);
        while let Some(index) = at {
            chain.push(&self.definitions[index]);
            at = self.definitions[index].parent;
        }
        chain.reverse();
        chain
    }

    /// The definitions that any of the changed lines falls in, with what
    /// holds them: a change inside `fn open` gives `impl Store` and `fn
    /// open` under it. Each definition's [parent](Definition::parent) is
    /// an index into the outline itself, so the outline stands alone.
    pub fn outline(&self, changed: &[LineRange]) -> Vec<Definition> {
        let mut at = vec![None; self.definitions.len()];
        let mut outline = Vec::new();
        for (index, definition) in self.definitions.iter().enumerate() {
            if changed
                .iter()
                .any(|lines| definition.lines.overlaps(*lines))
            {
                at[index] = Some(outline.len());
                outline.push(Definition {
                    parent: definition.parent.and_then(|parent| at[parent]),
                    ..definition.clone()
                });
            }
        }
        outline
    }

    fn depth(&self, mut index: usize) -> usize {
        let mut depth = 0;
        while let Some(parent) = self.definitions[index].parent {
            depth += 1;
            index = parent;
        }
        depth
    }
}

/// Extracts definitions directly from an already-highlighted file (single-pass
/// `highlight::analyze` entry point).
pub(crate) fn extract(code: &str, lang: Language, lines: &HighlightedLines) -> Definitions {
    extract::extract_from_highlighted(code, lang, lines)
}

#[cfg(test)]
mod tests;
