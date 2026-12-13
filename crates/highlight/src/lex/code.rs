//! Table-driven pure-Rust line-stateful lexer for all 23 programming and
//! schema languages.

use crate::lex::names::{Before, Names, Region, word_end};
use crate::lex::{Emitter, LineState, fnv32, next_char, punctuation};
use crate::{Language, TokenKind};

#[inline]
pub(super) fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

#[inline]
pub(super) fn is_ident_cont(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// How code stands inside a string.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Interp {
    None,
    /// Swift's `\(...)`.
    Paren,
    /// Kotlin's and Scala's `$name` and `${...}`.
    Dollar,
    /// Ruby's and Elixir's `#{...}`.
    Hash,
    /// `${...}`, in JavaScript's templates, HCL and Nix.
    DollarBrace,
    /// `{...}`, in Python's `f` strings.
    Brace,
}

#[derive(Clone, Copy)]
enum LineComment {
    SlashSlash,
    Hash,
    DashDash,
    SlashOrHash,
}

/// What `@name` is.
#[derive(Clone, Copy)]
enum AtStyle {
    /// Nothing of its own.
    None,
    /// An annotation, decorator or directive.
    Attribute,
    /// Zig's builtin functions.
    Function,
    /// Ruby's instance variables.
    Property,
}

/// A language's words, sorted. Every word of its code is looked up here, so
/// a lookup compares only the few that start with the same character.
#[derive(Clone, Copy)]
pub(super) struct Words {
    all: &'static [&'static str],
    /// Where in `all` the words that start with each ASCII character begin.
    starts: [u8; 129],
}

impl Words {
    const fn new(all: &'static [&'static str]) -> Self {
        let mut starts = [0; 129];
        let mut at = 0;
        let mut first = 0;
        while first < 128 {
            while at < all.len() && all[at].as_bytes()[0] as usize == first {
                at += 1;
            }
            first += 1;
            assert!(at <= u8::MAX as usize);
            starts[first] = at as u8;
        }
        Self { all, starts }
    }

    pub(super) fn has(&self, word: &str) -> bool {
        let Some(&first) = word.as_bytes().first() else {
            return false;
        };
        let first = first as usize;
        first < 128
            && self.all[self.starts[first] as usize..self.starts[first + 1] as usize]
                .contains(&word)
    }
}

pub(super) struct CodeSpec {
    pub(super) keywords: Words,
    pub(super) types: Words,
    pub(super) constants: Words,
    pub(super) case_insensitive: bool,
    line_comment: LineComment,
    block_comment: bool,
    nested_block_comment: bool,
    triple_double: bool,
    triple_single: bool,
    single_is_string: bool,
    /// `'` is a char literal (not a lifetime like `'a`)
    char_literal: bool,
    /// Backtick strings (`` `...` ``)
    backtick_string: bool,
    /// Backtick strings support `${...}` interpolation (JS/TS/TSX)
    backtick_interp: bool,
    /// Double-quoted strings support interpolation:
    double_interp: Interp,
    at_style: AtStyle,
    /// C/C++/C# `#directive` at start of line
    c_preproc: bool,
    /// Rust `#[...]` / `#![...]` attributes, `r#"..."#`, `ident!`, lifetimes `'a`
    rust_extras: bool,
    /// JSX/TSX `<tag attr="val">` support
    jsx: bool,
    /// Uppercase `SCREAMING_CASE` identifiers highlight as `Number` constants
    pub(super) screaming_constants: bool,
    /// PascalCase identifiers highlight as `Type` (unless followed by `(`)
    pub(super) pascal_types: bool,
    /// Prefix keywords after which the next identifier is a `Type` (e.g. `struct`, `class`, `enum`)
    pub(super) type_after_kw: &'static [&'static str],
    /// Prefix keywords after which the next identifier is a `Function` (e.g. `fn`, `def`, `func`, `fun`)
    pub(super) fn_after_kw: &'static [&'static str],
}

fn spec_for(lang: Language) -> &'static CodeSpec {
    match lang {
        Language::Rust => &SPEC_RUST,
        Language::Swift => &SPEC_SWIFT,
        Language::TypeScript => &SPEC_TYPESCRIPT,
        Language::Tsx => &SPEC_TSX,
        Language::JavaScript => &SPEC_JAVASCRIPT,
        Language::Python => &SPEC_PYTHON,
        Language::Go => &SPEC_GO,
        Language::C => &SPEC_C,
        Language::Cpp => &SPEC_CPP,
        Language::Java => &SPEC_JAVA,
        Language::Kotlin => &SPEC_KOTLIN,
        Language::Sql => &SPEC_SQL,
        Language::Ruby => &SPEC_RUBY,
        Language::Protobuf => &SPEC_PROTOBUF,
        Language::Zig => &SPEC_ZIG,
        Language::CSharp => &SPEC_CSHARP,
        Language::Php => &SPEC_PHP,
        Language::Lua => &SPEC_LUA,
        Language::Elixir => &SPEC_ELIXIR,
        Language::Scala => &SPEC_SCALA,
        Language::GraphQL => &SPEC_GRAPHQL,
        Language::Hcl => &SPEC_HCL,
        Language::Nix => &SPEC_NIX,
        _ => &SPEC_RUST,
    }
}

// ---------------------------------------------------------------------------
// Language tables (all slices strictly ASCII-sorted, as `Words` needs)
// ---------------------------------------------------------------------------

static SPEC_RUST: CodeSpec = CodeSpec {
    keywords: Words::new(&[
        "as",
        "async",
        "await",
        "break",
        "const",
        "continue",
        "crate",
        "dyn",
        "else",
        "enum",
        "extern",
        "fn",
        "for",
        "if",
        "impl",
        "in",
        "let",
        "loop",
        "macro_rules",
        "match",
        "mod",
        "move",
        "mut",
        "pub",
        "ref",
        "return",
        "self",
        "static",
        "struct",
        "super",
        "trait",
        "type",
        "union",
        "unsafe",
        "use",
        "where",
        "while",
        "yield",
    ]),
    types: Words::new(&[
        "Self", "bool", "char", "f32", "f64", "i128", "i16", "i32", "i64", "i8", "isize", "str",
        "u128", "u16", "u32", "u64", "u8", "usize",
    ]),
    constants: Words::new(&["false", "true"]),
    case_insensitive: false,
    line_comment: LineComment::SlashSlash,
    block_comment: true,
    nested_block_comment: true,
    triple_double: false,
    triple_single: false,
    single_is_string: false,
    char_literal: true,
    backtick_string: false,
    backtick_interp: false,
    double_interp: Interp::None,
    at_style: AtStyle::None,
    c_preproc: false,
    rust_extras: true,
    jsx: false,
    screaming_constants: true,
    pascal_types: true,
    type_after_kw: &["enum", "struct", "trait", "type", "union"],
    fn_after_kw: &["fn"],
};

static SPEC_SWIFT: CodeSpec = CodeSpec {
    keywords: Words::new(&[
        "actor",
        "any",
        "as",
        "associatedtype",
        "async",
        "await",
        "break",
        "case",
        "catch",
        "class",
        "consume",
        "continue",
        "convenience",
        "default",
        "defer",
        "deinit",
        "do",
        "dynamic",
        "else",
        "enum",
        "extension",
        "fallthrough",
        "fileprivate",
        "final",
        "for",
        "func",
        "get",
        "guard",
        "if",
        "import",
        "in",
        "indirect",
        "infix",
        "init",
        "inout",
        "internal",
        "is",
        "isolated",
        "lazy",
        "let",
        "mutating",
        "nonisolated",
        "nonmutating",
        "open",
        "operator",
        "optional",
        "override",
        "package",
        "postfix",
        "prefix",
        "private",
        "protocol",
        "public",
        "repeat",
        "required",
        "rethrows",
        "return",
        "self",
        "set",
        "some",
        "static",
        "struct",
        "subscript",
        "super",
        "switch",
        "throw",
        "throws",
        "try",
        "typealias",
        "unowned",
        "var",
        "weak",
        "where",
        "while",
        "willSet",
    ]),
    types: Words::new(&[
        "Any",
        "AnyObject",
        "Bool",
        "Character",
        "Double",
        "Float",
        "Int",
        "Int16",
        "Int32",
        "Int64",
        "Int8",
        "Never",
        "Self",
        "String",
        "UInt",
        "UInt16",
        "UInt32",
        "UInt64",
        "UInt8",
        "Void",
    ]),
    constants: Words::new(&["false", "nil", "true"]),
    case_insensitive: false,
    line_comment: LineComment::SlashSlash,
    block_comment: true,
    nested_block_comment: true,
    triple_double: true,
    triple_single: false,
    single_is_string: false,
    char_literal: false,
    backtick_string: false,
    backtick_interp: false,
    double_interp: Interp::Paren,
    at_style: AtStyle::Attribute,
    c_preproc: true,
    rust_extras: false,
    jsx: false,
    screaming_constants: false,
    pascal_types: true,
    type_after_kw: &["actor", "class", "enum", "protocol", "struct", "typealias"],
    fn_after_kw: &["func"],
};

static SPEC_TYPESCRIPT: CodeSpec = CodeSpec {
    keywords: Words::new(&[
        "abstract",
        "as",
        "asserts",
        "async",
        "await",
        "break",
        "case",
        "catch",
        "class",
        "const",
        "constructor",
        "continue",
        "debugger",
        "declare",
        "default",
        "delete",
        "do",
        "else",
        "enum",
        "export",
        "extends",
        "finally",
        "for",
        "from",
        "function",
        "get",
        "if",
        "implements",
        "import",
        "in",
        "infer",
        "instanceof",
        "interface",
        "is",
        "keyof",
        "let",
        "module",
        "namespace",
        "new",
        "of",
        "override",
        "package",
        "private",
        "protected",
        "public",
        "readonly",
        "return",
        "satisfies",
        "set",
        "static",
        "super",
        "switch",
        "this",
        "throw",
        "try",
        "type",
        "typeof",
        "using",
        "var",
        "void",
        "while",
        "with",
        "yield",
    ]),
    types: Words::new(&[
        "any", "bigint", "boolean", "never", "number", "object", "string", "symbol", "unknown",
        "void",
    ]),
    constants: Words::new(&["Infinity", "NaN", "false", "null", "true", "undefined"]),
    case_insensitive: false,
    line_comment: LineComment::SlashSlash,
    block_comment: true,
    nested_block_comment: false,
    triple_double: false,
    triple_single: false,
    single_is_string: true,
    char_literal: false,
    backtick_string: true,
    backtick_interp: true,
    double_interp: Interp::None,
    at_style: AtStyle::Attribute,
    c_preproc: false,
    rust_extras: false,
    jsx: false,
    screaming_constants: true,
    pascal_types: true,
    type_after_kw: &[
        "class",
        "enum",
        "extends",
        "implements",
        "interface",
        "type",
    ],
    fn_after_kw: &["function"],
};

static SPEC_TSX: CodeSpec = CodeSpec {
    jsx: true,
    ..SPEC_TYPESCRIPT
};

static SPEC_JAVASCRIPT: CodeSpec = CodeSpec {
    keywords: Words::new(&[
        "as",
        "async",
        "await",
        "break",
        "case",
        "catch",
        "class",
        "const",
        "continue",
        "debugger",
        "default",
        "delete",
        "do",
        "else",
        "export",
        "extends",
        "finally",
        "for",
        "from",
        "function",
        "get",
        "if",
        "import",
        "in",
        "instanceof",
        "let",
        "new",
        "of",
        "return",
        "set",
        "static",
        "super",
        "switch",
        "this",
        "throw",
        "try",
        "typeof",
        "var",
        "void",
        "while",
        "with",
        "yield",
    ]),
    types: Words::new(&[]),
    constants: Words::new(&["Infinity", "NaN", "false", "null", "true", "undefined"]),
    case_insensitive: false,
    line_comment: LineComment::SlashSlash,
    block_comment: true,
    nested_block_comment: false,
    triple_double: false,
    triple_single: false,
    single_is_string: true,
    char_literal: false,
    backtick_string: true,
    backtick_interp: true,
    double_interp: Interp::None,
    at_style: AtStyle::Attribute,
    c_preproc: false,
    rust_extras: false,
    jsx: true,
    screaming_constants: true,
    pascal_types: true,
    type_after_kw: &["class", "extends"],
    fn_after_kw: &["function"],
};

static SPEC_PYTHON: CodeSpec = CodeSpec {
    keywords: Words::new(&[
        "and", "as", "assert", "async", "await", "break", "case", "class", "continue", "def",
        "del", "elif", "else", "except", "finally", "for", "from", "global", "if", "import", "in",
        "is", "lambda", "match", "nonlocal", "not", "or", "pass", "raise", "return", "try",
        "while", "with", "yield",
    ]),
    types: Words::new(&[
        "bool",
        "bytearray",
        "bytes",
        "complex",
        "dict",
        "float",
        "frozenset",
        "int",
        "list",
        "object",
        "set",
        "str",
        "tuple",
        "type",
    ]),
    constants: Words::new(&["Ellipsis", "False", "None", "NotImplemented", "True"]),
    case_insensitive: false,
    line_comment: LineComment::Hash,
    block_comment: false,
    nested_block_comment: false,
    triple_double: true,
    triple_single: true,
    single_is_string: true,
    char_literal: false,
    backtick_string: false,
    backtick_interp: false,
    double_interp: Interp::None,
    at_style: AtStyle::Attribute,
    c_preproc: false,
    rust_extras: false,
    jsx: false,
    screaming_constants: true,
    pascal_types: true,
    type_after_kw: &["class"],
    fn_after_kw: &["def"],
};

static SPEC_GO: CodeSpec = CodeSpec {
    keywords: Words::new(&[
        "break",
        "case",
        "chan",
        "const",
        "continue",
        "default",
        "defer",
        "else",
        "fallthrough",
        "for",
        "func",
        "go",
        "goto",
        "if",
        "import",
        "interface",
        "map",
        "package",
        "range",
        "return",
        "select",
        "struct",
        "switch",
        "type",
        "var",
    ]),
    types: Words::new(&[
        "any",
        "bool",
        "byte",
        "comparable",
        "complex128",
        "complex64",
        "error",
        "float32",
        "float64",
        "int",
        "int16",
        "int32",
        "int64",
        "int8",
        "rune",
        "string",
        "uint",
        "uint16",
        "uint32",
        "uint64",
        "uint8",
        "uintptr",
    ]),
    constants: Words::new(&["false", "iota", "nil", "true"]),
    case_insensitive: false,
    line_comment: LineComment::SlashSlash,
    block_comment: true,
    nested_block_comment: false,
    triple_double: false,
    triple_single: false,
    single_is_string: false,
    char_literal: true,
    backtick_string: true,
    backtick_interp: false,
    double_interp: Interp::None,
    at_style: AtStyle::None,
    c_preproc: false,
    rust_extras: false,
    jsx: false,
    screaming_constants: false,
    pascal_types: true,
    type_after_kw: &["type"],
    fn_after_kw: &["func"],
};

static SPEC_C: CodeSpec = CodeSpec {
    keywords: Words::new(&[
        "auto", "break", "case", "const", "continue", "default", "do", "else", "enum", "extern",
        "for", "goto", "if", "inline", "register", "restrict", "return", "sizeof", "static",
        "struct", "switch", "typedef", "union", "volatile", "while",
    ]),
    types: Words::new(&[
        "FILE",
        "bool",
        "char",
        "double",
        "float",
        "int",
        "int16_t",
        "int32_t",
        "int64_t",
        "int8_t",
        "intptr_t",
        "long",
        "ptrdiff_t",
        "short",
        "signed",
        "size_t",
        "ssize_t",
        "uint16_t",
        "uint32_t",
        "uint64_t",
        "uint8_t",
        "uintptr_t",
        "unsigned",
        "void",
    ]),
    constants: Words::new(&["EOF", "NULL", "false", "true"]),
    case_insensitive: false,
    line_comment: LineComment::SlashSlash,
    block_comment: true,
    nested_block_comment: false,
    triple_double: false,
    triple_single: false,
    single_is_string: false,
    char_literal: true,
    backtick_string: false,
    backtick_interp: false,
    double_interp: Interp::None,
    at_style: AtStyle::None,
    c_preproc: true,
    rust_extras: false,
    jsx: false,
    screaming_constants: true,
    pascal_types: true,
    type_after_kw: &["enum", "struct", "union"],
    fn_after_kw: &[],
};

static SPEC_CPP: CodeSpec = CodeSpec {
    keywords: Words::new(&[
        "alignas",
        "alignof",
        "auto",
        "break",
        "case",
        "catch",
        "class",
        "co_await",
        "co_return",
        "co_yield",
        "concept",
        "const",
        "const_cast",
        "consteval",
        "constexpr",
        "constinit",
        "continue",
        "decltype",
        "default",
        "delete",
        "do",
        "dynamic_cast",
        "else",
        "enum",
        "explicit",
        "export",
        "extern",
        "final",
        "for",
        "friend",
        "goto",
        "if",
        "inline",
        "mutable",
        "namespace",
        "new",
        "noexcept",
        "operator",
        "override",
        "private",
        "protected",
        "public",
        "register",
        "reinterpret_cast",
        "requires",
        "return",
        "sizeof",
        "static",
        "static_assert",
        "static_cast",
        "struct",
        "switch",
        "template",
        "this",
        "thread_local",
        "throw",
        "try",
        "typedef",
        "typeid",
        "typename",
        "union",
        "using",
        "virtual",
        "volatile",
        "while",
    ]),
    types: Words::new(&[
        "bool",
        "char",
        "char16_t",
        "char32_t",
        "char8_t",
        "double",
        "float",
        "int",
        "int16_t",
        "int32_t",
        "int64_t",
        "int8_t",
        "intptr_t",
        "long",
        "ptrdiff_t",
        "short",
        "signed",
        "size_t",
        "ssize_t",
        "uint16_t",
        "uint32_t",
        "uint64_t",
        "uint8_t",
        "uintptr_t",
        "unsigned",
        "void",
        "wchar_t",
    ]),
    constants: Words::new(&["EOF", "NULL", "false", "nullptr", "true"]),
    case_insensitive: false,
    line_comment: LineComment::SlashSlash,
    block_comment: true,
    nested_block_comment: false,
    triple_double: false,
    triple_single: false,
    single_is_string: false,
    char_literal: true,
    backtick_string: false,
    backtick_interp: false,
    double_interp: Interp::None,
    at_style: AtStyle::None,
    c_preproc: true,
    rust_extras: false,
    jsx: false,
    screaming_constants: true,
    pascal_types: true,
    type_after_kw: &["class", "enum", "struct", "typename", "union"],
    fn_after_kw: &[],
};

static SPEC_JAVA: CodeSpec = CodeSpec {
    keywords: Words::new(&[
        "abstract",
        "assert",
        "break",
        "case",
        "catch",
        "class",
        "continue",
        "default",
        "do",
        "else",
        "enum",
        "extends",
        "final",
        "finally",
        "for",
        "if",
        "implements",
        "import",
        "instanceof",
        "interface",
        "native",
        "new",
        "non-sealed",
        "package",
        "permits",
        "private",
        "protected",
        "public",
        "record",
        "return",
        "sealed",
        "static",
        "strictfp",
        "super",
        "switch",
        "synchronized",
        "this",
        "throw",
        "throws",
        "transient",
        "try",
        "var",
        "volatile",
        "while",
        "yield",
    ]),
    types: Words::new(&[
        "boolean", "byte", "char", "double", "float", "int", "long", "short", "void",
    ]),
    constants: Words::new(&["false", "null", "true"]),
    case_insensitive: false,
    line_comment: LineComment::SlashSlash,
    block_comment: true,
    nested_block_comment: false,
    triple_double: true,
    triple_single: false,
    single_is_string: false,
    char_literal: true,
    backtick_string: false,
    backtick_interp: false,
    double_interp: Interp::None,
    at_style: AtStyle::Attribute,
    c_preproc: false,
    rust_extras: false,
    jsx: false,
    screaming_constants: true,
    pascal_types: true,
    type_after_kw: &[
        "class",
        "enum",
        "extends",
        "implements",
        "interface",
        "record",
    ],
    fn_after_kw: &[],
};

static SPEC_KOTLIN: CodeSpec = CodeSpec {
    // Note: `init` is handled contextually (only when followed by `{`),
    // and `field` stays plain, matching Kotlin's soft-keyword rules.
    keywords: Words::new(&[
        "abstract",
        "actual",
        "annotation",
        "as",
        "break",
        "by",
        "catch",
        "class",
        "companion",
        "const",
        "constructor",
        "continue",
        "crossinline",
        "data",
        "do",
        "else",
        "enum",
        "expect",
        "external",
        "final",
        "finally",
        "for",
        "fun",
        "if",
        "import",
        "in",
        "infix",
        "inline",
        "inner",
        "interface",
        "internal",
        "is",
        "lateinit",
        "noinline",
        "object",
        "open",
        "operator",
        "out",
        "override",
        "package",
        "private",
        "protected",
        "public",
        "reified",
        "return",
        "sealed",
        "super",
        "suspend",
        "tailrec",
        "this",
        "throw",
        "try",
        "typealias",
        "val",
        "value",
        "var",
        "vararg",
        "when",
        "where",
        "while",
    ]),
    types: Words::new(&[
        "Any", "Boolean", "Byte", "Char", "Double", "Float", "Int", "Long", "Nothing", "Short",
        "String", "Unit",
    ]),
    constants: Words::new(&["false", "null", "true"]),
    case_insensitive: false,
    line_comment: LineComment::SlashSlash,
    block_comment: true,
    nested_block_comment: true,
    triple_double: true,
    triple_single: false,
    single_is_string: false,
    char_literal: true,
    backtick_string: false,
    backtick_interp: false,
    double_interp: Interp::Dollar,
    at_style: AtStyle::Attribute,
    c_preproc: false,
    rust_extras: false,
    jsx: false,
    screaming_constants: true,
    pascal_types: true,
    type_after_kw: &["class", "interface", "object", "typealias"],
    fn_after_kw: &["fun"],
};

static SPEC_SQL: CodeSpec = CodeSpec {
    keywords: Words::new(&[
        "add",
        "all",
        "alter",
        "and",
        "as",
        "asc",
        "begin",
        "between",
        "by",
        "cascade",
        "case",
        "check",
        "column",
        "commit",
        "conflict",
        "constraint",
        "create",
        "cross",
        "current",
        "database",
        "default",
        "delete",
        "desc",
        "distinct",
        "do",
        "drop",
        "else",
        "end",
        "except",
        "exists",
        "explain",
        "fetch",
        "filter",
        "for",
        "foreign",
        "from",
        "full",
        "function",
        "grant",
        "group",
        "having",
        "if",
        "ilike",
        "in",
        "index",
        "inner",
        "insert",
        "intersect",
        "into",
        "is",
        "join",
        "key",
        "language",
        "lateral",
        "left",
        "like",
        "limit",
        "materialized",
        "natural",
        "not",
        "nulls",
        "offset",
        "on",
        "only",
        "or",
        "order",
        "outer",
        "over",
        "partition",
        "primary",
        "procedure",
        "recursive",
        "references",
        "replace",
        "returning",
        "returns",
        "revoke",
        "right",
        "rollback",
        "row",
        "rows",
        "schema",
        "select",
        "set",
        "table",
        "temp",
        "temporary",
        "then",
        "to",
        "transaction",
        "trigger",
        "truncate",
        "type",
        "union",
        "unique",
        "update",
        "using",
        "values",
        "view",
        "when",
        "where",
        "window",
        "with",
    ]),
    types: Words::new(&[
        "bigint",
        "bigserial",
        "bit",
        "blob",
        "bool",
        "boolean",
        "bytea",
        "char",
        "character",
        "clob",
        "date",
        "decimal",
        "double",
        "float",
        "int",
        "int2",
        "int4",
        "int8",
        "integer",
        "interval",
        "json",
        "jsonb",
        "numeric",
        "real",
        "serial",
        "smallint",
        "text",
        "time",
        "timestamp",
        "timestamptz",
        "tinyint",
        "uuid",
        "varbinary",
        "varchar",
    ]),
    constants: Words::new(&["false", "null", "true"]),
    case_insensitive: true,
    line_comment: LineComment::DashDash,
    block_comment: true,
    nested_block_comment: false,
    triple_double: false,
    triple_single: false,
    single_is_string: true,
    char_literal: false,
    backtick_string: false,
    backtick_interp: false,
    double_interp: Interp::None,
    at_style: AtStyle::None,
    c_preproc: false,
    rust_extras: false,
    jsx: false,
    screaming_constants: false,
    pascal_types: false,
    type_after_kw: &["from", "into", "join", "table", "update"],
    fn_after_kw: &[],
};

static SPEC_RUBY: CodeSpec = CodeSpec {
    keywords: Words::new(&[
        "BEGIN",
        "END",
        "alias",
        "and",
        "begin",
        "break",
        "case",
        "class",
        "def",
        "defined?",
        "do",
        "else",
        "elsif",
        "end",
        "ensure",
        "extend",
        "for",
        "if",
        "in",
        "include",
        "module",
        "next",
        "not",
        "or",
        "prepend",
        "private",
        "protected",
        "public",
        "raise",
        "redo",
        "require",
        "require_relative",
        "rescue",
        "retry",
        "return",
        "self",
        "super",
        "then",
        "undef",
        "unless",
        "until",
        "when",
        "while",
        "yield",
    ]),
    types: Words::new(&[]),
    constants: Words::new(&["false", "nil", "true"]),
    case_insensitive: false,
    line_comment: LineComment::Hash,
    block_comment: false,
    nested_block_comment: false,
    triple_double: false,
    triple_single: false,
    single_is_string: true,
    char_literal: false,
    backtick_string: true,
    backtick_interp: false,
    double_interp: Interp::Hash,
    at_style: AtStyle::Property,
    c_preproc: false,
    rust_extras: false,
    jsx: false,
    screaming_constants: true,
    pascal_types: true,
    type_after_kw: &["class", "module"],
    fn_after_kw: &["def"],
};

static SPEC_PROTOBUF: CodeSpec = CodeSpec {
    keywords: Words::new(&[
        "edition",
        "enum",
        "extend",
        "extensions",
        "group",
        "import",
        "map",
        "max",
        "message",
        "oneof",
        "option",
        "optional",
        "package",
        "public",
        "repeated",
        "required",
        "reserved",
        "returns",
        "rpc",
        "service",
        "stream",
        "syntax",
        "to",
        "weak",
    ]),
    types: Words::new(&[
        "bool", "bytes", "double", "fixed32", "fixed64", "float", "int32", "int64", "sfixed32",
        "sfixed64", "sint32", "sint64", "string", "uint32", "uint64",
    ]),
    constants: Words::new(&["false", "true"]),
    case_insensitive: false,
    line_comment: LineComment::SlashSlash,
    block_comment: true,
    nested_block_comment: false,
    triple_double: false,
    triple_single: false,
    single_is_string: true,
    char_literal: false,
    backtick_string: false,
    backtick_interp: false,
    double_interp: Interp::None,
    at_style: AtStyle::None,
    c_preproc: false,
    rust_extras: false,
    jsx: false,
    screaming_constants: true,
    pascal_types: true,
    type_after_kw: &["enum", "message", "service"],
    fn_after_kw: &["rpc"],
};

static SPEC_ZIG: CodeSpec = CodeSpec {
    keywords: Words::new(&[
        "addrspace",
        "align",
        "allowzero",
        "and",
        "anyframe",
        "asm",
        "async",
        "await",
        "break",
        "callconv",
        "catch",
        "comptime",
        "const",
        "continue",
        "defer",
        "else",
        "enum",
        "errdefer",
        "error",
        "export",
        "extern",
        "fn",
        "for",
        "if",
        "inline",
        "linksection",
        "noalias",
        "noinline",
        "nosuspend",
        "opaque",
        "or",
        "orelse",
        "packed",
        "pub",
        "resume",
        "return",
        "struct",
        "suspend",
        "switch",
        "test",
        "threadlocal",
        "try",
        "union",
        "unreachable",
        "usingnamespace",
        "var",
        "volatile",
        "while",
    ]),
    types: Words::new(&[
        "anyerror",
        "anyopaque",
        "anytype",
        "bool",
        "c_char",
        "c_int",
        "c_long",
        "c_longdouble",
        "c_longlong",
        "c_short",
        "c_uint",
        "c_ulong",
        "c_ulonglong",
        "c_ushort",
        "comptime_float",
        "comptime_int",
        "f128",
        "f16",
        "f32",
        "f64",
        "f80",
        "i128",
        "i16",
        "i32",
        "i64",
        "i8",
        "isize",
        "noreturn",
        "type",
        "u128",
        "u16",
        "u32",
        "u64",
        "u8",
        "usize",
        "void",
    ]),
    constants: Words::new(&["false", "null", "true", "undefined"]),
    case_insensitive: false,
    line_comment: LineComment::SlashSlash,
    block_comment: false,
    nested_block_comment: false,
    triple_double: false,
    triple_single: false,
    single_is_string: false,
    char_literal: true,
    backtick_string: false,
    backtick_interp: false,
    double_interp: Interp::None,
    at_style: AtStyle::Function,
    c_preproc: false,
    rust_extras: false,
    jsx: false,
    screaming_constants: true,
    pascal_types: true,
    type_after_kw: &["enum", "struct", "union"],
    fn_after_kw: &["fn"],
};

static SPEC_CSHARP: CodeSpec = CodeSpec {
    keywords: Words::new(&[
        "abstract",
        "as",
        "async",
        "await",
        "base",
        "break",
        "case",
        "catch",
        "checked",
        "class",
        "const",
        "continue",
        "default",
        "delegate",
        "do",
        "else",
        "enum",
        "event",
        "explicit",
        "extern",
        "file",
        "finally",
        "fixed",
        "for",
        "foreach",
        "get",
        "global",
        "goto",
        "if",
        "implicit",
        "in",
        "init",
        "interface",
        "internal",
        "is",
        "lock",
        "namespace",
        "new",
        "operator",
        "out",
        "override",
        "params",
        "partial",
        "private",
        "protected",
        "public",
        "readonly",
        "record",
        "ref",
        "required",
        "return",
        "scoped",
        "sealed",
        "set",
        "sizeof",
        "stackalloc",
        "static",
        "struct",
        "switch",
        "this",
        "throw",
        "try",
        "typeof",
        "unchecked",
        "unsafe",
        "using",
        "var",
        "virtual",
        "volatile",
        "when",
        "where",
        "while",
        "with",
        "yield",
    ]),
    types: Words::new(&[
        "bool", "byte", "char", "decimal", "double", "dynamic", "float", "int", "long", "nint",
        "nuint", "object", "sbyte", "short", "string", "uint", "ulong", "ushort", "void",
    ]),
    constants: Words::new(&["false", "null", "true"]),
    case_insensitive: false,
    line_comment: LineComment::SlashSlash,
    block_comment: true,
    nested_block_comment: false,
    triple_double: true,
    triple_single: false,
    single_is_string: false,
    char_literal: true,
    backtick_string: false,
    backtick_interp: false,
    double_interp: Interp::None,
    at_style: AtStyle::None,
    c_preproc: true,
    rust_extras: false,
    jsx: false,
    screaming_constants: true,
    pascal_types: true,
    type_after_kw: &["class", "enum", "interface", "record", "struct"],
    fn_after_kw: &[],
};

static SPEC_PHP: CodeSpec = CodeSpec {
    keywords: Words::new(&[
        "abstract",
        "and",
        "as",
        "break",
        "callable",
        "case",
        "catch",
        "class",
        "clone",
        "const",
        "continue",
        "declare",
        "default",
        "do",
        "echo",
        "else",
        "elseif",
        "empty",
        "enum",
        "extends",
        "final",
        "finally",
        "fn",
        "for",
        "foreach",
        "function",
        "global",
        "goto",
        "if",
        "implements",
        "include",
        "include_once",
        "instanceof",
        "interface",
        "isset",
        "list",
        "match",
        "namespace",
        "new",
        "or",
        "print",
        "private",
        "protected",
        "public",
        "readonly",
        "require",
        "require_once",
        "return",
        "self",
        "static",
        "switch",
        "throw",
        "trait",
        "try",
        "unset",
        "use",
        "var",
        "while",
        "xor",
        "yield",
    ]),
    types: Words::new(&[
        "array", "bool", "float", "int", "iterable", "mixed", "never", "null", "object", "string",
        "void",
    ]),
    constants: Words::new(&["FALSE", "NULL", "TRUE", "false", "null", "true"]),
    case_insensitive: false,
    line_comment: LineComment::SlashOrHash,
    block_comment: true,
    nested_block_comment: false,
    triple_double: false,
    triple_single: false,
    single_is_string: true,
    char_literal: false,
    backtick_string: false,
    backtick_interp: false,
    double_interp: Interp::None,
    at_style: AtStyle::None,
    c_preproc: false,
    rust_extras: false,
    jsx: false,
    screaming_constants: true,
    pascal_types: true,
    type_after_kw: &[
        "class",
        "enum",
        "extends",
        "implements",
        "interface",
        "trait",
    ],
    fn_after_kw: &["function"],
};

static SPEC_LUA: CodeSpec = CodeSpec {
    keywords: Words::new(&[
        "and", "break", "do", "else", "elseif", "end", "for", "function", "goto", "if", "in",
        "local", "not", "or", "repeat", "return", "then", "until", "while",
    ]),
    types: Words::new(&[]),
    constants: Words::new(&["false", "nil", "true"]),
    case_insensitive: false,
    line_comment: LineComment::DashDash,
    block_comment: false,
    nested_block_comment: false,
    triple_double: false,
    triple_single: false,
    single_is_string: true,
    char_literal: false,
    backtick_string: false,
    backtick_interp: false,
    double_interp: Interp::None,
    at_style: AtStyle::None,
    c_preproc: false,
    rust_extras: false,
    jsx: false,
    screaming_constants: true,
    pascal_types: false,
    type_after_kw: &[],
    fn_after_kw: &["function"],
};

static SPEC_ELIXIR: CodeSpec = CodeSpec {
    keywords: Words::new(&[
        "after",
        "alias",
        "and",
        "case",
        "catch",
        "cond",
        "def",
        "defdelegate",
        "defexception",
        "defguard",
        "defguardp",
        "defimpl",
        "defmacro",
        "defmacrop",
        "defmodule",
        "defoverridable",
        "defp",
        "defprotocol",
        "defstruct",
        "do",
        "else",
        "end",
        "fn",
        "for",
        "if",
        "import",
        "in",
        "not",
        "or",
        "quote",
        "raise",
        "receive",
        "require",
        "rescue",
        "super",
        "throw",
        "try",
        "unless",
        "unquote",
        "use",
        "when",
        "with",
    ]),
    types: Words::new(&[]),
    constants: Words::new(&["false", "nil", "true"]),
    case_insensitive: false,
    line_comment: LineComment::Hash,
    block_comment: false,
    nested_block_comment: false,
    triple_double: true,
    triple_single: true,
    single_is_string: true,
    char_literal: false,
    backtick_string: false,
    backtick_interp: false,
    double_interp: Interp::Hash,
    at_style: AtStyle::Attribute,
    c_preproc: false,
    rust_extras: false,
    jsx: false,
    screaming_constants: false,
    pascal_types: true,
    type_after_kw: &["defimpl", "defmodule", "defprotocol"],
    fn_after_kw: &[
        "def",
        "defguard",
        "defguardp",
        "defmacro",
        "defmacrop",
        "defp",
    ],
};

static SPEC_SCALA: CodeSpec = CodeSpec {
    keywords: Words::new(&[
        "abstract",
        "case",
        "catch",
        "class",
        "def",
        "derives",
        "do",
        "else",
        "end",
        "enum",
        "export",
        "extends",
        "extension",
        "final",
        "finally",
        "for",
        "given",
        "if",
        "implicit",
        "import",
        "inline",
        "lazy",
        "match",
        "new",
        "object",
        "opaque",
        "open",
        "override",
        "package",
        "private",
        "protected",
        "return",
        "sealed",
        "super",
        "then",
        "this",
        "throw",
        "trait",
        "transparent",
        "try",
        "type",
        "using",
        "val",
        "var",
        "while",
        "with",
        "yield",
    ]),
    types: Words::new(&[
        "Any", "AnyRef", "AnyVal", "Boolean", "Byte", "Char", "Double", "Float", "Int", "Long",
        "Nothing", "Null", "Short", "String", "Unit",
    ]),
    constants: Words::new(&["false", "null", "true"]),
    case_insensitive: false,
    line_comment: LineComment::SlashSlash,
    block_comment: true,
    nested_block_comment: true,
    triple_double: true,
    triple_single: false,
    single_is_string: false,
    char_literal: true,
    backtick_string: false,
    backtick_interp: false,
    double_interp: Interp::Dollar,
    at_style: AtStyle::Attribute,
    c_preproc: false,
    rust_extras: false,
    jsx: false,
    screaming_constants: true,
    pascal_types: true,
    type_after_kw: &["class", "enum", "object", "trait", "type"],
    fn_after_kw: &["def"],
};

static SPEC_GRAPHQL: CodeSpec = CodeSpec {
    keywords: Words::new(&[
        "directive",
        "enum",
        "extend",
        "fragment",
        "implements",
        "input",
        "interface",
        "mutation",
        "on",
        "query",
        "repeatable",
        "scalar",
        "schema",
        "subscription",
        "type",
        "union",
    ]),
    types: Words::new(&["Boolean", "Float", "ID", "Int", "String"]),
    constants: Words::new(&["false", "null", "true"]),
    case_insensitive: false,
    line_comment: LineComment::Hash,
    block_comment: false,
    nested_block_comment: false,
    triple_double: true,
    triple_single: false,
    single_is_string: false,
    char_literal: false,
    backtick_string: false,
    backtick_interp: false,
    double_interp: Interp::None,
    at_style: AtStyle::Attribute,
    c_preproc: false,
    rust_extras: false,
    jsx: false,
    screaming_constants: true,
    pascal_types: true,
    type_after_kw: &["enum", "input", "interface", "scalar", "type", "union"],
    fn_after_kw: &["fragment", "mutation", "query", "subscription"],
};

static SPEC_HCL: CodeSpec = CodeSpec {
    keywords: Words::new(&[
        "backend",
        "data",
        "dynamic",
        "else",
        "for",
        "for_each",
        "if",
        "in",
        "lifecycle",
        "locals",
        "module",
        "output",
        "provider",
        "required_providers",
        "resource",
        "terraform",
        "variable",
    ]),
    types: Words::new(&[
        "any", "bool", "list", "map", "number", "object", "set", "string", "tuple",
    ]),
    constants: Words::new(&["false", "null", "true"]),
    case_insensitive: false,
    line_comment: LineComment::SlashOrHash,
    block_comment: true,
    nested_block_comment: false,
    triple_double: false,
    triple_single: false,
    single_is_string: false,
    char_literal: false,
    backtick_string: false,
    backtick_interp: false,
    double_interp: Interp::DollarBrace,
    at_style: AtStyle::None,
    c_preproc: false,
    rust_extras: false,
    jsx: false,
    screaming_constants: false,
    pascal_types: false,
    type_after_kw: &[],
    fn_after_kw: &[],
};

static SPEC_NIX: CodeSpec = CodeSpec {
    keywords: Words::new(&[
        "assert", "builtins", "else", "if", "import", "in", "inherit", "let", "or", "rec", "then",
        "with",
    ]),
    types: Words::new(&[]),
    constants: Words::new(&["false", "null", "true"]),
    case_insensitive: false,
    line_comment: LineComment::Hash,
    block_comment: true,
    nested_block_comment: false,
    triple_double: false,
    triple_single: false,
    single_is_string: false,
    char_literal: false,
    backtick_string: false,
    backtick_interp: false,
    double_interp: Interp::DollarBrace,
    at_style: AtStyle::None,
    c_preproc: false,
    rust_extras: false,
    jsx: false,
    screaming_constants: false,
    pascal_types: false,
    type_after_kw: &[],
    fn_after_kw: &[],
};

// ---------------------------------------------------------------------------
// Main line scanner
// ---------------------------------------------------------------------------

pub(crate) fn lex_code_line(
    line: &str,
    lang: Language,
    state: LineState,
    emit: &mut Emitter,
) -> LineState {
    let spec = spec_for(lang);
    let b = line.as_bytes();
    let mut i = 0usize;
    // Whether the line is among an element's children, where a line of
    // words is text.
    let mut jsx_child = false;
    // Whether the line has opened an attribute it does not close.
    let mut open_attribute = false;

    // 1. Resume cross-line state
    match state.mode() {
        LineState::BLOCK_COMMENT => {
            let depth = (state.payload().max(1)) as u8;
            let (next, rem_depth) =
                scan_block_comment(line, 0, depth, spec.nested_block_comment, emit);
            if rem_depth > 0 {
                return LineState::new(LineState::BLOCK_COMMENT, rem_depth as u64);
            }
            i = next;
        }
        LineState::RUBY_COMMENT => {
            emit.emit(0, b.len(), TokenKind::Comment);
            if line.starts_with("=end") && (b.len() == 4 || b[4].is_ascii_whitespace()) {
                return LineState::default();
            }
            return state;
        }
        LineState::LUA_COMMENT => {
            let eqs = state.payload() as usize;
            let (next, closed) = scan_lua_long_body(line, 0, eqs, TokenKind::Comment, emit);
            if !closed {
                return state;
            }
            i = next;
        }
        LineState::HEREDOC => {
            let p = state.payload();
            let delim_hash = (p & 0xffff_ffff) as u32;
            let strip = ((p >> 32) & 1) != 0;
            let candidate = if strip { line.trim_start() } else { line };
            if fnv32(candidate.as_bytes()) == delim_hash && !candidate.is_empty() {
                emit.emit(0, b.len(), TokenKind::Keyword);
                return LineState::default();
            }
            emit.emit(0, b.len(), TokenKind::String);
            return state;
        }
        mode @ (LineState::TRIPLE_DOUBLE_STRING
        | LineState::TRIPLE_SINGLE_STRING
        | LineState::DOUBLE_STRING
        | LineState::SINGLE_STRING
        | LineState::BACKTICK_STRING) => {
            let style = match mode {
                LineState::TRIPLE_DOUBLE_STRING => triple(b'"', lang, spec),
                LineState::TRIPLE_SINGLE_STRING => triple(b'\'', lang, spec),
                LineState::DOUBLE_STRING => quoted(line, 0, b'"', lang, spec),
                LineState::SINGLE_STRING => quoted(line, 0, b'\'', lang, spec),
                _ => backtick(spec),
            };
            let (next, closed) = scan_string(line, 0, &style, lang, emit);
            if !closed {
                return state;
            }
            i = next;
        }
        LineState::RAW_STRING => {
            let (next, closed) = resume_raw_string(line, 0, lang, state.payload(), emit);
            if !closed {
                return state;
            }
            i = next;
        }
        LineState::SQL_DOLLAR_STRING => {
            let (next, closed) = scan_sql_dollar_body(line, 0, state.payload() as u32, emit);
            if !closed {
                return state;
            }
            i = next;
        }
        LineState::JSX_TAG => {
            let (next, end) = scan_jsx_attributes(line, 0, lang, spec, emit);
            match end {
                TagEnd::Attributes => return state,
                TagEnd::Code => return LineState::default(),
                TagEnd::Open => i = scan_jsx_text(line, next, lang, emit),
                TagEnd::Closed => i = next,
            }
            jsx_child = true;
        }
        LineState::JSX_TEXT => {
            if line.trim().is_empty() {
                emit.emit(0, b.len(), TokenKind::Plain);
                return state;
            }
            if !is_jsx_code(line) {
                i = scan_jsx_text(line, 0, lang, emit);
                jsx_child = true;
            }
        }
        _ => {}
    }

    // Ruby `=begin` at column 0
    if i == 0
        && lang == Language::Ruby
        && line.starts_with("=begin")
        && (b.len() == 6 || b[6].is_ascii_whitespace())
    {
        emit.emit(0, b.len(), TokenKind::Comment);
        return LineState::new(LineState::RUBY_COMMENT, 0);
    }

    // Zig multiline string line `\\...`
    if i == 0 && lang == Language::Zig {
        let ws = b.iter().take_while(|&&c| c == b' ' || c == b'\t').count();
        if line[ws..].starts_with("\\\\") {
            emit.emit(0, ws, TokenKind::Plain);
            emit.emit(ws, b.len(), TokenKind::String);
            return LineState::default();
        }
    }

    // C / C++ / C# / Swift leading preprocessor `#directive`
    if i == 0 && spec.c_preproc {
        let ws = b.iter().take_while(|&&c| c == b' ' || c == b'\t').count();
        if ws < b.len() && b[ws] == b'#' {
            let mut k = ws + 1;
            while k < b.len() && (b[k] == b' ' || b[k] == b'\t') {
                k += 1;
            }
            let ds = k;
            while k < b.len() && b[k].is_ascii_alphabetic() {
                k += 1;
            }
            let dir = &line[ds..k];
            if !dir.is_empty() {
                emit.emit(0, ws, TokenKind::Plain);
                emit.emit(ws, k, TokenKind::Keyword);
                i = k;
                // `#include <stdio.h>` -> `<stdio.h>` as String
                if dir == "include" || dir == "import" {
                    let ws2 = i;
                    while i < b.len() && (b[i] == b' ' || b[i] == b'\t') {
                        i += 1;
                    }
                    emit.emit(ws2, i, TokenKind::Plain);
                    if i < b.len()
                        && b[i] == b'<'
                        && let Some(close) = line[i + 1..].find('>')
                    {
                        emit.emit(i, i + 1 + close + 1, TokenKind::String);
                        i += close + 2;
                    }
                }
            }
        }
    }

    let dollar = matches!(
        lang,
        Language::JavaScript | Language::TypeScript | Language::Tsx
    );
    let mut names = Names::new(line, lang, spec, state);
    let mut pending_heredoc: Option<LineState> = None;
    // Whether an expression starts here, where `<` opens a JSX tag and `/`
    // a regular expression.
    let mut expr_start = true;
    // Where the last token that is not space ended.
    let mut token_end = i;
    let mut after_space = false;

    while i < b.len() {
        let c = b[i];
        if !after_space {
            token_end = i;
        }
        after_space = c == b' ' || c == b'\t';

        // Whitespace
        if after_space {
            let s = i;
            while i < b.len() && (b[i] == b' ' || b[i] == b'\t') {
                i += 1;
            }
            emit.emit(s, i, TokenKind::Plain);
            continue;
        }
        let at = |back: usize| token_end.checked_sub(back).map_or(0, |at| b[at]);
        let before = Before(at(1), at(2));

        // Line comments
        let comment = match spec.line_comment {
            LineComment::SlashSlash => c == b'/' && b.get(i + 1) == Some(&b'/'),
            LineComment::Hash => c == b'#',
            LineComment::SlashOrHash => {
                (c == b'/' && b.get(i + 1) == Some(&b'/'))
                    || (c == b'#' && b.get(i + 1) != Some(&b'['))
            }
            LineComment::DashDash => c == b'-' && b.get(i + 1) == Some(&b'-'),
        };
        if comment {
            // Lua long comment `--[=[...]=]`
            if lang == Language::Lua
                && let Some((body_start, eqs)) = match_lua_long_open(b, i + 2)
            {
                emit.emit(i, body_start, TokenKind::Comment);
                let (next, closed) =
                    scan_lua_long_body(line, body_start, eqs, TokenKind::Comment, emit);
                if !closed {
                    return LineState::new(LineState::LUA_COMMENT, eqs as u64);
                }
                i = next;
                continue;
            }
            emit.emit(i, b.len(), TokenKind::Comment);
            break;
        }

        // Block comments `/* ... */`
        if spec.block_comment && c == b'/' && b.get(i + 1) == Some(&b'*') {
            emit.emit(i, i + 2, TokenKind::Comment);
            let (next, rem) = scan_block_comment(line, i + 2, 1, spec.nested_block_comment, emit);
            if rem > 0 {
                return LineState::new(LineState::BLOCK_COMMENT, rem as u64);
            }
            i = next;
            continue;
        }

        // JSX / TSX opening or closing tag `<div ...>` / `</div>`
        if spec.jsx && c == b'<' && is_jsx_tag_start(line, i, expr_start) {
            let child = jsx_child || line[..i].trim().is_empty();
            let (next, end) = scan_jsx_tag(line, i, lang, spec, emit);
            i = next;
            expr_start = true;
            jsx_child = match end {
                TagEnd::Attributes => return LineState::new(LineState::JSX_TAG, 0),
                TagEnd::Code => return LineState::default(),
                TagEnd::Open => true,
                TagEnd::Closed => child && !is_jsx_code(&line[i..]),
            };
            if jsx_child {
                i = scan_jsx_text(line, i, lang, emit);
            }
            continue;
        }
        jsx_child = false;

        // PHP `<?php`, `<?=`, `?>`
        if lang == Language::Php
            && let Some(mark) = ["<?php", "<?=", "?>"]
                .iter()
                .find(|mark| line[i..].starts_with(*mark))
        {
            emit.emit(i, i + mark.len(), TokenKind::Keyword);
            i += mark.len();
            continue;
        }

        // Rust attributes `#[...]` / `#![...]`
        if spec.rust_extras && c == b'#' && !open_attribute {
            let open = if b.get(i + 1) == Some(&b'!') {
                i + 2
            } else {
                i + 1
            };
            if b.get(open) == Some(&b'[') {
                emit.emit(i, open, TokenKind::Attribute);
                let (end, closed) = scan_balanced_group(line, open, b'[', b']');
                if closed {
                    // Lexed apart, so a signature around it goes on after.
                    let state = Names::entering(Region::ATTRIBUTE);
                    lex_part(open, end, lang, state, emit);
                    i = end;
                } else {
                    names.enter(Region::ATTRIBUTE);
                    open_attribute = true;
                    i = open;
                }
                continue;
            }
        }

        // Swift raw strings `#"..."#`
        if lang == Language::Swift && c == b'#' {
            let hashes = b[i..].iter().take_while(|&&ch| ch == b'#').count();
            if b.get(i + hashes) == Some(&b'"') {
                emit.emit(i, i + hashes + 1, TokenKind::String);
                let (next, closed) = scan_hash_raw_string(line, i + hashes + 1, hashes, emit);
                if !closed {
                    return LineState::new(LineState::RAW_STRING, hashes as u64);
                }
                i = next;
                names.literal();
                expr_start = false;
                continue;
            }
        }

        // Rust raw strings `r#"..."#`, `br#"..."#`, `cr#"..."#`
        if spec.rust_extras
            && let Some((prefix_end, hashes)) = match_rust_raw_string(b, i)
        {
            emit.emit(i, prefix_end, TokenKind::String);
            let (next, closed) = scan_hash_raw_string(line, prefix_end, hashes, emit);
            if !closed {
                return LineState::new(LineState::RAW_STRING, hashes as u64);
            }
            i = next;
            names.literal();
            continue;
        }

        // C++ raw strings `R"delim(...)delim"`
        if lang == Language::Cpp
            && c == b'R'
            && b.get(i + 1) == Some(&b'"')
            && let Some(paren) = line[i + 2..].find('(')
        {
            let delim = &b[i + 2..i + 2 + paren];
            if delim.len() <= 16
                && !delim
                    .iter()
                    .any(|&ch| ch.is_ascii_whitespace() || ch == b')' || ch == b'\\')
            {
                let body_start = i + 2 + paren + 1;
                let hash = fnv32(delim);
                emit.emit(i, body_start, TokenKind::String);
                let (next, closed) = scan_cpp_raw_body(line, body_start, hash, emit);
                if !closed {
                    return LineState::new(LineState::RAW_STRING, hash as u64);
                }
                i = next;
                names.literal();
                continue;
            }
        }

        // Lua long strings `[=[...]=]`
        if lang == Language::Lua
            && c == b'['
            && let Some((body_start, eqs)) = match_lua_long_open(b, i)
        {
            emit.emit(i, body_start, TokenKind::String);
            let (next, closed) = scan_lua_long_body(line, body_start, eqs, TokenKind::String, emit);
            if !closed {
                return LineState::new(LineState::RAW_STRING, eqs as u64);
            }
            i = next;
            continue;
        }

        // Nix multiline indented strings `''...''`
        if lang == Language::Nix && c == b'\'' && b.get(i + 1) == Some(&b'\'') {
            emit.emit(i, i + 2, TokenKind::String);
            let (next, closed) = scan_nix_multiline(line, i + 2, emit);
            if !closed {
                return LineState::new(LineState::RAW_STRING, 1);
            }
            i = next;
            continue;
        }

        // SQL dollar-quoted strings `$tag$...$tag$`
        if lang == Language::Sql
            && c == b'$'
            && let Some((end_tag, hash)) = match_sql_dollar_open(b, i)
        {
            emit.emit(i, end_tag, TokenKind::String);
            let (next, closed) = scan_sql_dollar_body(line, end_tag, hash, emit);
            if !closed {
                return LineState::new(LineState::SQL_DOLLAR_STRING, hash as u64);
            }
            i = next;
            continue;
        }

        // HCL heredoc `<<EOF` / `<<-EOF`
        if lang == Language::Hcl && c == b'<' && b.get(i + 1) == Some(&b'<') {
            let s = i;
            i += 2;
            let strip = if i < b.len() && b[i] == b'-' {
                i += 1;
                true
            } else {
                false
            };
            emit.emit(s, i, TokenKind::Operator);
            let ds = i;
            while i < b.len() && is_ident_cont(b[i]) {
                i += 1;
            }
            if i > ds {
                emit.emit(ds, i, TokenKind::Keyword);
                let h = fnv32(&b[ds..i]) as u64 | ((strip as u64) << 32);
                pending_heredoc = Some(LineState::new(LineState::HEREDOC, h));
            }
            continue;
        }

        // A regular expression literal, which is a string to its reader
        if c == b'/'
            && expr_start
            && (dollar || lang == Language::Ruby)
            && let Some(end) = match_regex(line, i)
        {
            emit.emit_escaped(i, end);
            i = end;
            names.literal();
            expr_start = false;
            continue;
        }

        // Python / C# / Rust / Scala string prefixes (`f"..."`, `r"..."`, `b"..."`, `$"..."`, `@"..."`, `s"..."`)
        if let Some(quote_at) = match_string_prefix(lang, b, i) {
            emit.emit(i, quote_at, TokenKind::String);
            i = quote_at;
            // Fall through to string handling right below!
        }

        let c = b[i];

        // Strings: `"""…"""`, `'''…'''`, `"…"`, `'…'` and `` `…` ``
        let opening = if spec.triple_double && b[i..].starts_with(b"\"\"\"") {
            let mut style = triple(b'"', lang, spec);
            // An `f` before the quotes is an `f` string's on its first line.
            if lang == Language::Python {
                style.interp = quoted(line, i + 1, b'"', lang, spec).interp;
            }
            Some((3, style, Some(LineState::TRIPLE_DOUBLE_STRING)))
        } else if spec.triple_single && b[i..].starts_with(b"'''") {
            let style = triple(b'\'', lang, spec);
            Some((3, style, Some(LineState::TRIPLE_SINGLE_STRING)))
        } else if c == b'"' {
            let over_lines = matches!(lang, Language::Rust | Language::Go | Language::Sql);
            Some((
                1,
                quoted(line, i + 1, c, lang, spec),
                over_lines.then_some(LineState::DOUBLE_STRING),
            ))
        } else if c == b'\'' && spec.single_is_string {
            Some((
                1,
                quoted(line, i + 1, c, lang, spec),
                (lang == Language::Sql).then_some(LineState::SINGLE_STRING),
            ))
        } else if c == b'`' && spec.backtick_string {
            Some((1, backtick(spec), Some(LineState::BACKTICK_STRING)))
        } else {
            None
        };
        if let Some((quotes, style, over_lines)) = opening {
            emit.emit(i, i + quotes, TokenKind::String);
            let (next, closed) = scan_string(line, i + quotes, &style, lang, emit);
            if !closed {
                if let Some(mode) = over_lines {
                    return LineState::new(mode, 0);
                }
                break;
            }
            i = next;
            names.literal();
            expr_start = false;
            continue;
        }

        // A character, or a Rust lifetime `'a`
        if c == b'\'' && spec.char_literal {
            if let Some(end) = match_char_literal(line, i) {
                emit.emit_escaped(i, end);
                i = end;
                names.literal();
                expr_start = false;
                continue;
            }
            let end = word_end(line, i + 1, false);
            let lifetime = lang == Language::Rust && end > i + 1;
            emit.emit(
                i,
                end,
                if lifetime {
                    TokenKind::Type
                } else {
                    TokenKind::Plain
                },
            );
            i = end;
            continue;
        }

        // `@` attributes / decorators / builtins
        if c == b'@' && !matches!(spec.at_style, AtStyle::None) {
            let s = i;
            while i < b.len() && b[i] == b'@' {
                i += 1;
            }
            let ns = i;
            while i < b.len() && is_ident_cont(b[i]) {
                i += 1;
            }
            let kind = match spec.at_style {
                _ if i == ns => TokenKind::Operator,
                AtStyle::Function => TokenKind::Function,
                AtStyle::Property => TokenKind::Property,
                _ => TokenKind::Attribute,
            };
            emit.emit(s, i, kind);
            expr_start = false;
            continue;
        }

        // Ruby / Elixir `:symbol` / `:atom`
        if matches!(lang, Language::Ruby | Language::Elixir)
            && c == b':'
            && b.get(i + 1).is_some_and(|&ch| is_ident_start(ch))
            && (i == 0 || !is_ident_cont(b[i - 1]) && b[i - 1] != b':')
        {
            let s = i;
            i += 1;
            while i < b.len() && (is_ident_cont(b[i]) || matches!(b[i], b'?' | b'!')) {
                i += 1;
            }
            emit.emit(s, i, TokenKind::Constant);
            names.literal();
            continue;
        }

        // Numbers
        if c.is_ascii_digit()
            || (c == b'.'
                && b.get(i + 1).is_some_and(|d| d.is_ascii_digit())
                && (i == 0 || !is_ident_cont(b[i - 1])))
        {
            let s = i;
            i = scan_number(b, i);
            emit.emit(s, i, TokenKind::Number);
            names.literal();
            expr_start = false;
            continue;
        }

        // JavaScript's private `#field`
        if dollar && c == b'#' && b.get(i + 1).is_some_and(|&c| is_ident_start(c)) {
            let s = i;
            i = word_end(line, i + 1, true);
            let kind = if line[i..].starts_with('(') {
                TokenKind::Function
            } else {
                TokenKind::Property
            };
            emit.emit(s, i, kind);
            names.literal();
            expr_start = false;
            continue;
        }

        // Identifiers, keywords, types, functions, constants
        let word = is_ident_start(c)
            || (c == b'$'
                && (dollar
                    || (matches!(lang, Language::Php | Language::Sql | Language::Swift)
                        && b.get(i + 1).is_some_and(|&c| is_ident_cont(c)))))
            || (c >= 0x80 && line[i..].starts_with(char::is_alphabetic));
        if word {
            let s = i;
            i = word_end(line, i, dollar);
            // Ruby/Elixir trailing `?` or `!` on method/keyword names
            if matches!(lang, Language::Ruby | Language::Elixir)
                && i < b.len()
                && (b[i] == b'?' || b[i] == b'!')
                && b.get(i + 1) != Some(&b'=')
            {
                i += 1;
            }

            // Rust macro invocation `ident!` (except `macro_rules!`)
            if spec.rust_extras && b.get(i) == Some(&b'!') && b.get(i + 1) != Some(&b'=') {
                let kind = if &line[s..i] == "macro_rules" {
                    TokenKind::Keyword
                } else {
                    TokenKind::Function
                };
                i += 1;
                emit.emit(s, i, kind);
                names.literal();
                continue;
            }

            let kind = names.word(s, i, before);
            emit.emit(s, i, kind);
            expr_start = kind == TokenKind::Keyword
                && matches!(
                    &line[s..i],
                    "return"
                        | "case"
                        | "yield"
                        | "await"
                        | "export"
                        | "default"
                        | "if"
                        | "unless"
                        | "when"
                );
            continue;
        }

        // Punctuation & operators
        let s = i;
        i = next_char(line, i);
        emit.emit(s, i, names.punctuation(s, before));
        expr_start = matches!(
            c,
            b';' | b'('
                | b'['
                | b'{'
                | b','
                | b':'
                | b'?'
                | b'='
                | b'!'
                | b'&'
                | b'|'
                | b'>'
                | b'~'
        );
    }

    if let Some(heredoc) = pending_heredoc {
        heredoc
    } else if jsx_child {
        LineState::new(LineState::JSX_TEXT, 0)
    } else {
        names.state()
    }
}

// ---------------------------------------------------------------------------
// Scanning helpers
// ---------------------------------------------------------------------------

fn scan_block_comment(
    line: &str,
    start: usize,
    mut depth: u8,
    nested: bool,
    emit: &mut Emitter,
) -> (usize, u8) {
    let b = line.as_bytes();
    let mut i = start;
    while i < b.len() {
        if nested && b[i] == b'/' && b.get(i + 1) == Some(&b'*') {
            depth = depth.saturating_add(1);
            i += 2;
        } else if b[i] == b'*' && b.get(i + 1) == Some(&b'/') {
            depth = depth.saturating_sub(1);
            i += 2;
            if depth == 0 {
                emit.emit(start, i, TokenKind::Comment);
                return (i, 0);
            }
        } else {
            i = next_char(line, i);
        }
    }
    emit.emit(start, b.len(), TokenKind::Comment);
    (b.len(), depth)
}

fn match_rust_raw_string(b: &[u8], i: usize) -> Option<(usize, usize)> {
    let mut k = i;
    if matches!(b[k], b'b' | b'c') && b.get(k + 1) == Some(&b'r') {
        k += 1;
    }
    if b[k] != b'r' {
        return None;
    }
    k += 1;
    let mut hashes = 0usize;
    while k < b.len() && b[k] == b'#' {
        hashes += 1;
        k += 1;
    }
    if b.get(k) == Some(&b'"') {
        Some((k + 1, hashes))
    } else {
        None
    }
}

fn scan_hash_raw_string(
    line: &str,
    start: usize,
    hashes: usize,
    emit: &mut Emitter,
) -> (usize, bool) {
    let b = line.as_bytes();
    let mut i = start;
    while i < b.len() {
        if b[i] == b'"' {
            let mut h = 0;
            while h < hashes && b.get(i + 1 + h) == Some(&b'#') {
                h += 1;
            }
            if h == hashes {
                let end = i + 1 + hashes;
                emit.emit(start, end, TokenKind::String);
                return (end, true);
            }
            i += 1;
        } else {
            i = next_char(line, i);
        }
    }
    emit.emit(start, b.len(), TokenKind::String);
    (b.len(), false)
}

fn resume_raw_string(
    line: &str,
    start: usize,
    lang: Language,
    payload: u64,
    emit: &mut Emitter,
) -> (usize, bool) {
    match lang {
        Language::Lua => scan_lua_long_body(line, start, payload as usize, TokenKind::String, emit),
        Language::Cpp => scan_cpp_raw_body(line, start, payload as u32, emit),
        Language::Nix => scan_nix_multiline(line, start, emit),
        _ => scan_hash_raw_string(line, start, payload as usize, emit),
    }
}

fn scan_cpp_raw_body(
    line: &str,
    start: usize,
    delim_hash: u32,
    emit: &mut Emitter,
) -> (usize, bool) {
    let b = line.as_bytes();
    let mut i = start;
    while i < b.len() {
        if b[i] == b')'
            && let Some(q_off) = line[i + 1..].find('"')
        {
            let cand = &b[i + 1..i + 1 + q_off];
            if fnv32(cand) == delim_hash {
                let end = i + 1 + q_off + 1;
                emit.emit(start, end, TokenKind::String);
                return (end, true);
            }
        }
        i = next_char(line, i);
    }
    emit.emit(start, b.len(), TokenKind::String);
    (b.len(), false)
}

fn match_lua_long_open(b: &[u8], i: usize) -> Option<(usize, usize)> {
    if b.get(i) != Some(&b'[') {
        return None;
    }
    let mut k = i + 1;
    let mut eqs = 0;
    while k < b.len() && b[k] == b'=' {
        eqs += 1;
        k += 1;
    }
    if b.get(k) == Some(&b'[') {
        Some((k + 1, eqs))
    } else {
        None
    }
}

fn scan_lua_long_body(
    line: &str,
    start: usize,
    eqs: usize,
    kind: TokenKind,
    emit: &mut Emitter,
) -> (usize, bool) {
    let b = line.as_bytes();
    let mut i = start;
    while i < b.len() {
        if b[i] == b']' {
            let mut k = i + 1;
            let mut seen = 0;
            while seen < eqs && k < b.len() && b[k] == b'=' {
                seen += 1;
                k += 1;
            }
            if seen == eqs && b.get(k) == Some(&b']') {
                emit.emit(start, k + 1, kind);
                return (k + 1, true);
            }
            i += 1;
        } else {
            i = next_char(line, i);
        }
    }
    emit.emit(start, b.len(), kind);
    (b.len(), false)
}

fn scan_nix_multiline(line: &str, start: usize, emit: &mut Emitter) -> (usize, bool) {
    let b = line.as_bytes();
    let mut i = start;
    while i < b.len() {
        if b[i] == b'\'' && b.get(i + 1) == Some(&b'\'') {
            // `'''` or `''$` or `''\` are escapes inside Nix `''...''`
            if matches!(b.get(i + 2), Some(b'\'' | b'$' | b'\\')) {
                i += 3;
                continue;
            }
            emit.emit(start, i + 2, TokenKind::String);
            return (i + 2, true);
        }
        i = next_char(line, i);
    }
    emit.emit(start, b.len(), TokenKind::String);
    (b.len(), false)
}

fn match_sql_dollar_open(b: &[u8], i: usize) -> Option<(usize, u32)> {
    let mut k = i + 1;
    while k < b.len() && (b[k].is_ascii_alphanumeric() || b[k] == b'_') {
        k += 1;
    }
    if k < b.len() && b[k] == b'$' {
        let hash = fnv32(&b[i + 1..k]);
        Some((k + 1, hash))
    } else {
        None
    }
}

fn scan_sql_dollar_body(
    line: &str,
    start: usize,
    tag_hash: u32,
    emit: &mut Emitter,
) -> (usize, bool) {
    let b = line.as_bytes();
    let mut i = start;
    while i < b.len() {
        if b[i] == b'$'
            && let Some((end_tag, hash)) = match_sql_dollar_open(b, i)
            && hash == tag_hash
        {
            emit.emit(start, end_tag, TokenKind::String);
            return (end_tag, true);
        }
        i = next_char(line, i);
    }
    emit.emit(start, b.len(), TokenKind::String);
    (b.len(), false)
}

fn match_string_prefix(lang: Language, b: &[u8], i: usize) -> Option<usize> {
    match lang {
        Language::Python => {
            let mut k = i;
            while k < b.len()
                && k < i + 2
                && matches!(b[k], b'f' | b'F' | b'r' | b'R' | b'b' | b'B' | b'u' | b'U')
            {
                k += 1;
            }
            if k > i && matches!(b.get(k), Some(b'"' | b'\'')) {
                return Some(k);
            }
        }
        Language::Rust => {
            if matches!(b[i], b'b' | b'c') && b.get(i + 1) == Some(&b'"') {
                return Some(i + 1);
            }
        }
        Language::CSharp => {
            let mut k = i;
            while k < b.len() && k < i + 2 && matches!(b[k], b'$' | b'@') {
                k += 1;
            }
            if k > i && b.get(k) == Some(&b'"') {
                return Some(k);
            }
        }
        Language::Scala if matches!(b[i], b's' | b'f') && b.get(i + 1) == Some(&b'"') => {
            return Some(i + 1);
        }
        _ => {}
    }
    None
}

fn match_char_literal(line: &str, start: usize) -> Option<usize> {
    let b = line.as_bytes();
    let mut i = start + 1;
    if i >= b.len() {
        return None;
    }
    if b[i] == b'\\' {
        i += 1;
        if i >= b.len() {
            return None;
        }
        // `\n`, `\x7f`, `\u{1234}`, `\u1234`
        while i < b.len() && b[i] != b'\'' && i - start < 14 {
            i = next_char(line, i);
        }
        if i < b.len() && b[i] == b'\'' {
            return Some(i + 1);
        }
        return None;
    }
    if b[i] == b'\'' {
        return None;
    }
    let after = next_char(line, i);
    if b.get(after) == Some(&b'\'') {
        Some(after + 1)
    } else {
        None
    }
}

/// How a string's body reads up to its closing quotes.
struct StringStyle {
    close: &'static [u8],
    interp: Interp,
    /// `\` keeps the character after it in the string…
    skips: bool,
    /// …and stands with it for another.
    escapes: bool,
    /// The quote written twice stands for itself (SQL).
    doubled: bool,
}

/// Scans a string's body from `start`, just past its opening quotes or at
/// the start of a line it runs over. Says where it ended, and whether it
/// closed.
fn scan_string(
    line: &str,
    start: usize,
    style: &StringStyle,
    lang: Language,
    emit: &mut Emitter,
) -> (usize, bool) {
    let b = line.as_bytes();
    let text = |emit: &mut Emitter, from: usize, to: usize| {
        if style.escapes {
            emit.emit_escaped(from, to);
        } else {
            emit.emit(from, to, TokenKind::String);
        }
    };
    let mut i = start;
    let mut seg = start;
    while i < b.len() {
        if style.doubled && b[i] == style.close[0] && b.get(i + 1) == Some(&style.close[0]) {
            i += 2;
        } else if let Some(open) = interpolation(&b[i..], style.interp) {
            text(emit, seg, i);
            emit.emit(i, i + open, TokenKind::Escape);
            if b[i + open - 1] == b'$' {
                // `$name`, with no brackets.
                let end = word_end(line, i + open, false);
                emit.emit(i + open, end, TokenKind::Variable);
                i = end;
            } else {
                let bracket = b[i + open - 1];
                let closing = if bracket == b'(' { b')' } else { b'}' };
                let (end, closed) = scan_balanced_group(line, i + open - 1, bracket, closing);
                let inner = if closed { end - 1 } else { end };
                lex_interpolated(line, i + open, inner, style.interp, lang, emit);
                emit.emit(inner, end, TokenKind::Escape);
                i = end;
            }
            seg = i;
        } else if b[i..].starts_with(style.close) {
            text(emit, seg, i + style.close.len());
            return (i + style.close.len(), true);
        } else if style.skips && b[i] == b'\\' && i + 1 < b.len() {
            i = next_char(line, i + 1);
        } else if style.interp == Interp::Brace && b[i] == b'{' {
            i += 2;
        } else {
            i = next_char(line, i);
        }
    }
    let end = b.len();
    text(emit, seg, end);
    (end, false)
}

/// The length of the mark that opens an interpolation at the start of `b`.
fn interpolation(b: &[u8], interp: Interp) -> Option<usize> {
    let next = b.get(1).copied().unwrap_or(0);
    let opens = match interp {
        Interp::None => return None,
        Interp::Paren => b[0] == b'\\' && next == b'(',
        Interp::Dollar if b[0] == b'$' && is_ident_start(next) => return Some(1),
        Interp::Dollar | Interp::DollarBrace => b[0] == b'$' && next == b'{',
        Interp::Hash => b[0] == b'#' && next == b'{',
        Interp::Brace => return (b[0] == b'{' && next != b'{').then_some(1),
    };
    opens.then_some(2)
}

/// The code of an interpolation. Python's ends at its format: `{x:>4}`,
/// `{x!r}`.
fn lex_interpolated(
    line: &str,
    start: usize,
    end: usize,
    interp: Interp,
    lang: Language,
    emit: &mut Emitter,
) {
    let mut code_end = end;
    if interp == Interp::Brace {
        let b = line.as_bytes();
        let mut depth = 0u32;
        for at in start..end {
            match b[at] {
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => depth = depth.saturating_sub(1),
                b':' if depth == 0 => {
                    code_end = at;
                    break;
                }
                b'!' if depth == 0 && b.get(at + 1) != Some(&b'=') => {
                    code_end = at;
                    break;
                }
                _ => {}
            }
        }
    }
    lex_subexpr(start, code_end, lang, emit);
    emit.emit(code_end, end, TokenKind::Escape);
}

/// A string opened by one `quote` whose opening ends at `body`.
fn quoted(line: &str, body: usize, quote: u8, lang: Language, spec: &CodeSpec) -> StringStyle {
    let prefix = &line[..body - usize::from(body > 0)];
    let letters = prefix.len()
        - prefix
            .bytes()
            .rev()
            .take(2)
            .take_while(|c| c.is_ascii_alphabetic() || matches!(c, b'$' | b'@'))
            .count();
    let prefix = &prefix[letters..];
    let has = |c: char| prefix.contains([c, c.to_ascii_uppercase()]);
    let raw = match lang {
        Language::Python => has('r'),
        Language::CSharp => has('@'),
        Language::Sql => true,
        _ => false,
    };
    StringStyle {
        close: if quote == b'"' { b"\"" } else { b"'" },
        interp: if (lang == Language::Python && has('f')) || (lang == Language::CSharp && has('$'))
        {
            Interp::Brace
        } else if quote == b'"' {
            spec.double_interp
        } else {
            Interp::None
        },
        skips: !raw || lang == Language::Python,
        escapes: !raw,
        doubled: lang == Language::Sql && quote == b'\'',
    }
}

fn triple(quote: u8, lang: Language, spec: &CodeSpec) -> StringStyle {
    let escapes = !matches!(lang, Language::Kotlin | Language::CSharp | Language::Scala);
    StringStyle {
        close: if quote == b'"' { b"\"\"\"" } else { b"'''" },
        interp: if quote == b'"' {
            spec.double_interp
        } else {
            Interp::None
        },
        skips: escapes,
        escapes,
        doubled: false,
    }
}

/// JavaScript's templates, and Go's raw strings.
fn backtick(spec: &CodeSpec) -> StringStyle {
    StringStyle {
        close: b"`",
        interp: if spec.backtick_interp {
            Interp::DollarBrace
        } else {
            Interp::None
        },
        skips: spec.backtick_interp,
        escapes: spec.backtick_interp,
        doubled: false,
    }
}

/// The end of the regular expression literal that opens at `start`, with
/// its flags.
fn match_regex(line: &str, start: usize) -> Option<usize> {
    let b = line.as_bytes();
    if matches!(b.get(start + 1), None | Some(b' ' | b'/' | b'*')) {
        return None;
    }
    let mut i = start + 1;
    let mut class = false;
    while i < b.len() {
        match b[i] {
            b'\\' if i + 1 < b.len() => {
                i = next_char(line, i + 1);
                continue;
            }
            b'[' => class = true,
            b']' => class = false,
            b'/' if !class => {
                let flags = b[i + 1..]
                    .iter()
                    .take_while(|c| c.is_ascii_alphabetic())
                    .count();
                return Some(i + 1 + flags);
            }
            _ => {}
        }
        i = next_char(line, i);
    }
    None
}

pub(crate) fn scan_balanced_group(
    line: &str,
    open_pos: usize,
    open: u8,
    close: u8,
) -> (usize, bool) {
    let b = line.as_bytes();
    let mut i = open_pos + 1;
    let mut depth = 1usize;
    while i < b.len() && depth > 0 {
        let c = b[i];
        if c == open {
            depth += 1;
            i += 1;
        } else if c == close {
            depth -= 1;
            i += 1;
        } else if c == b'"' || c == b'\'' {
            let q = c;
            i += 1;
            while i < b.len() {
                if b[i] == b'\\' && i + 1 < b.len() {
                    i = next_char(line, i + 1);
                } else if b[i] == q {
                    i += 1;
                    break;
                } else {
                    i = next_char(line, i);
                }
            }
        } else {
            i = next_char(line, i);
        }
    }
    (i, depth == 0)
}

fn lex_subexpr(start: usize, end: usize, lang: Language, emit: &mut Emitter) {
    lex_part(start, end, lang, LineState::default(), emit);
}

fn lex_part(start: usize, end: usize, lang: Language, state: LineState, emit: &mut Emitter) {
    if start < end {
        emit.nest(start, end, |part, emit| {
            lex_code_line(part, lang, state, emit)
        });
    }
}

fn is_jsx_tag_start(line: &str, i: usize, expr_start: bool) -> bool {
    let b = line.as_bytes();
    let Some(&next) = b.get(i + 1) else {
        return false;
    };
    if next == b'/' {
        return b
            .get(i + 2)
            .is_some_and(|&c| c.is_ascii_alphabetic() || c == b'>');
    }
    if next == b'>' {
        return expr_start;
    }
    if !next.is_ascii_alphabetic() {
        return false;
    }
    if !expr_start {
        return false;
    }
    // Check there's a closing `>` on this line (or tag attribute / self-close)
    // and avoid TS generic `<T>` in `const f = <T>(x: T)` (no `>` followed by `(`).
    let mut k = i + 1;
    while k < b.len() && (b[k].is_ascii_alphanumeric() || matches!(b[k], b'-' | b'_' | b'.')) {
        k += 1;
    }
    matches!(b.get(k), Some(b'>' | b'/' | b' ' | b'\t') | None)
}

/// How a JSX tag ended.
#[derive(Clone, Copy, PartialEq, Eq)]
enum TagEnd {
    /// `<a>`: its children follow.
    Open,
    /// `</a>` or `<a/>`.
    Closed,
    /// Its attributes run over the line.
    Attributes,
    /// The line ended inside an attribute's `{…}`, which is code.
    Code,
}

fn scan_jsx_tag(
    line: &str,
    start: usize,
    lang: Language,
    spec: &CodeSpec,
    emit: &mut Emitter,
) -> (usize, TagEnd) {
    let b = line.as_bytes();
    let is_close = b.get(start + 1) == Some(&b'/');
    let name_start = start + if is_close { 2 } else { 1 };
    emit.emit(start, name_start, TokenKind::Punctuation);
    let mut i = name_start;
    while i < b.len() && (b[i].is_ascii_alphanumeric() || matches!(b[i], b'-' | b'_' | b'.')) {
        i += 1;
    }
    if i > name_start {
        let kind = if b[name_start].is_ascii_uppercase() {
            TokenKind::Type
        } else {
            TokenKind::Tag
        };
        emit.emit(name_start, i, kind);
    }
    let (end, tag) = scan_jsx_attributes(line, i, lang, spec, emit);
    if is_close && tag == TagEnd::Open {
        (end, TagEnd::Closed)
    } else {
        (end, tag)
    }
}

fn scan_jsx_attributes(
    line: &str,
    mut i: usize,
    lang: Language,
    spec: &CodeSpec,
    emit: &mut Emitter,
) -> (usize, TagEnd) {
    let b = line.as_bytes();
    while i < b.len() {
        match b[i] {
            b'>' => {
                emit.emit(i, i + 1, TokenKind::Punctuation);
                return (i + 1, TagEnd::Open);
            }
            b'/' if b.get(i + 1) == Some(&b'>') => {
                emit.emit(i, i + 2, TokenKind::Punctuation);
                return (i + 2, TagEnd::Closed);
            }
            q @ (b'"' | b'\'') => {
                emit.emit(i, i + 1, TokenKind::String);
                i = scan_string(line, i + 1, &quoted(line, i + 1, q, lang, spec), lang, emit).0;
            }
            b'{' => {
                let (end, closed) = scan_jsx_expression(line, i, lang, emit);
                if !closed {
                    return (end, TagEnd::Code);
                }
                i = end;
            }
            c if is_ident_start(c) => {
                let s = i;
                while i < b.len() && (is_ident_cont(b[i]) || matches!(b[i], b'-' | b':')) {
                    i += 1;
                }
                emit.emit(s, i, TokenKind::Attribute);
            }
            c => {
                let s = i;
                i = next_char(line, i);
                emit.emit(s, i, punctuation(c));
            }
        }
    }
    (i, TagEnd::Attributes)
}

/// JSX's `{…}`, whose `{` is at `open`.
fn scan_jsx_expression(
    line: &str,
    open: usize,
    lang: Language,
    emit: &mut Emitter,
) -> (usize, bool) {
    let (end, closed) = scan_balanced_group(line, open, b'{', b'}');
    let inner = if closed { end - 1 } else { end };
    emit.emit(open, open + 1, TokenKind::Punctuation);
    lex_subexpr(open + 1, inner, lang, emit);
    emit.emit(inner, end, TokenKind::Punctuation);
    (end, closed)
}

/// The text between JSX tags, and the `{…}` within it, up to the next tag.
/// Stops short of a `{` the line does not close.
fn scan_jsx_text(line: &str, mut i: usize, lang: Language, emit: &mut Emitter) -> usize {
    let b = line.as_bytes();
    while i < b.len() {
        match b[i] {
            b'<' => break,
            b'{' => {
                if !scan_balanced_group(line, i, b'{', b'}').1 {
                    break;
                }
                i = scan_jsx_expression(line, i, lang, emit).0;
            }
            _ => {
                let s = i;
                while i < b.len() && !matches!(b[i], b'<' | b'{') {
                    i = next_char(line, i);
                }
                emit.emit(s, i, TokenKind::Plain);
            }
        }
    }
    i
}

/// What follows an element reads as code and not as its parent's text,
/// which may go on with a comma.
fn is_jsx_code(rest: &str) -> bool {
    let rest = rest.trim();
    rest == "," || rest.starts_with([')', '}', ']', ';', ':', '?', '&', '|'])
}

fn scan_number(b: &[u8], start: usize) -> usize {
    let mut i = start;
    if b[i] == b'0' && i + 1 < b.len() {
        match b[i + 1] {
            b'x' | b'X' => {
                i += 2;
                while i < b.len() && (b[i].is_ascii_hexdigit() || b[i] == b'_') {
                    i += 1;
                }
                return scan_number_suffix(b, i);
            }
            b'b' | b'B' => {
                i += 2;
                while i < b.len() && matches!(b[i], b'0' | b'1' | b'_') {
                    i += 1;
                }
                return scan_number_suffix(b, i);
            }
            b'o' | b'O' => {
                i += 2;
                while i < b.len() && (matches!(b[i], b'0'..=b'7') || b[i] == b'_') {
                    i += 1;
                }
                return scan_number_suffix(b, i);
            }
            _ => {}
        }
    }
    while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'_') {
        i += 1;
    }
    if i < b.len() && b[i] == b'.' && b.get(i + 1).is_some_and(|c| c.is_ascii_digit()) {
        i += 1;
        while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'_') {
            i += 1;
        }
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        let exp = i;
        i += 1;
        if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
            i += 1;
        }
        if i < b.len() && b[i].is_ascii_digit() {
            while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'_') {
                i += 1;
            }
        } else {
            i = exp;
        }
    }
    scan_number_suffix(b, i)
}

fn scan_number_suffix(b: &[u8], mut i: usize) -> usize {
    // Rust/C/Java/Go numeric suffixes (`u32`, `f64`, `usize`, `ULL`, `L`, `f`, `n`)
    if i < b.len() && b[i].is_ascii_alphabetic() {
        while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
            i += 1;
        }
    }
    i
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_spec_tables_are_sorted() {
        for lang in Language::ALL {
            let spec = spec_for(lang);
            assert!(
                spec.keywords.all.windows(2).all(|w| w[0] < w[1]),
                "{lang:?} keywords not strictly sorted"
            );
            assert!(
                spec.types.all.windows(2).all(|w| w[0] < w[1]),
                "{lang:?} types not strictly sorted"
            );
            assert!(
                spec.constants.all.windows(2).all(|w| w[0] < w[1]),
                "{lang:?} constants not strictly sorted"
            );
        }
    }
}
