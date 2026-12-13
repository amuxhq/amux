//! Table-driven pure-Rust line-stateful lexer for all 23 programming and
//! schema languages.

use crate::lex::{Emitter, LineState, fnv32};
use crate::{Language, TokenKind, TokenSpan};

#[inline]
fn next_char(s: &str, i: usize) -> usize {
    let b = s.as_bytes()[i];
    if b < 0x80 {
        i + 1
    } else {
        i + s[i..].chars().next().map_or(1, char::len_utf8)
    }
}

#[inline]
fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

#[inline]
fn is_ident_cont(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

#[derive(Clone, Copy)]
enum LineComment {
    SlashSlash,
    Hash,
    DashDash,
    SlashOrHash,
}

#[derive(Clone, Copy)]
enum AtStyle {
    None,
    /// `@Ident` whole token is `Type` (Swift, Kotlin, Elixir, Scala)
    TypeWithAt,
    /// `@` is `Plain`, `Ident` is `Type` (Java, C#)
    TypeAfterAt,
    /// `@Ident` whole token is `Function` (Python decorators, Zig builtins, GraphQL directives)
    FuncWithAt,
}

struct CodeSpec {
    keywords: &'static [&'static str],
    types: &'static [&'static str],
    constants: &'static [&'static str],
    case_insensitive: bool,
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
    /// 0 = none, 1 = Swift `\(...)`, 2 = Kotlin `$x`/`${...}`, 3 = Ruby/Elixir `#{...}`, 4 = HCL/Nix `${...}`
    double_interp: u8,
    at_style: AtStyle,
    /// C/C++/C# `#directive` at start of line
    c_preproc: bool,
    /// Rust `#[...]` / `#![...]` attributes, `r#"..."#`, `ident!`, lifetimes `'a`
    rust_extras: bool,
    /// JSX/TSX `<tag attr="val">` support
    jsx: bool,
    /// Uppercase `SCREAMING_CASE` identifiers highlight as `Number` constants
    screaming_constants: bool,
    /// PascalCase identifiers highlight as `Type` (unless followed by `(`)
    pascal_types: bool,
    /// Prefix keywords after which the next identifier is a `Type` (e.g. `struct`, `class`, `enum`)
    type_after_kw: &'static [&'static str],
    /// Prefix keywords after which the next identifier is a `Function` (e.g. `fn`, `def`, `func`, `fun`)
    fn_after_kw: &'static [&'static str],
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
// Language tables (all slices strictly ASCII-sorted for binary_search)
// ---------------------------------------------------------------------------

static SPEC_RUST: CodeSpec = CodeSpec {
    keywords: &[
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
    ],
    types: &[
        "Self", "bool", "char", "f32", "f64", "i128", "i16", "i32", "i64", "i8", "isize", "str",
        "u128", "u16", "u32", "u64", "u8", "usize",
    ],
    constants: &["false", "true"],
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
    double_interp: 0,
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
    keywords: &[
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
    ],
    types: &[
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
    ],
    constants: &["false", "nil", "true"],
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
    double_interp: 1,
    at_style: AtStyle::TypeWithAt,
    c_preproc: true,
    rust_extras: false,
    jsx: false,
    screaming_constants: false,
    pascal_types: true,
    type_after_kw: &["actor", "class", "enum", "protocol", "struct", "typealias"],
    fn_after_kw: &["func"],
};

static SPEC_TYPESCRIPT: CodeSpec = CodeSpec {
    keywords: &[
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
    ],
    types: &[
        "any", "bigint", "boolean", "never", "number", "object", "string", "symbol", "unknown",
        "void",
    ],
    constants: &["Infinity", "NaN", "false", "null", "true", "undefined"],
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
    double_interp: 0,
    at_style: AtStyle::TypeWithAt,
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
    keywords: &[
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
    ],
    types: &[],
    constants: &["Infinity", "NaN", "false", "null", "true", "undefined"],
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
    double_interp: 0,
    at_style: AtStyle::TypeWithAt,
    c_preproc: false,
    rust_extras: false,
    jsx: true,
    screaming_constants: true,
    pascal_types: true,
    type_after_kw: &["class", "extends"],
    fn_after_kw: &["function"],
};

static SPEC_PYTHON: CodeSpec = CodeSpec {
    keywords: &[
        "and", "as", "assert", "async", "await", "break", "case", "class", "continue", "def",
        "del", "elif", "else", "except", "finally", "for", "from", "global", "if", "import", "in",
        "is", "lambda", "match", "nonlocal", "not", "or", "pass", "raise", "return", "try",
        "while", "with", "yield",
    ],
    types: &[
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
    ],
    constants: &["Ellipsis", "False", "None", "NotImplemented", "True"],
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
    double_interp: 0,
    at_style: AtStyle::FuncWithAt,
    c_preproc: false,
    rust_extras: false,
    jsx: false,
    screaming_constants: true,
    pascal_types: true,
    type_after_kw: &["class"],
    fn_after_kw: &["def"],
};

static SPEC_GO: CodeSpec = CodeSpec {
    keywords: &[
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
    ],
    types: &[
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
    ],
    constants: &["false", "iota", "nil", "true"],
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
    double_interp: 0,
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
    keywords: &[
        "auto", "break", "case", "const", "continue", "default", "do", "else", "enum", "extern",
        "for", "goto", "if", "inline", "register", "restrict", "return", "sizeof", "static",
        "struct", "switch", "typedef", "union", "volatile", "while",
    ],
    types: &[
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
    ],
    constants: &["EOF", "NULL", "false", "true"],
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
    double_interp: 0,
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
    keywords: &[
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
    ],
    types: &[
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
    ],
    constants: &["EOF", "NULL", "false", "nullptr", "true"],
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
    double_interp: 0,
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
    keywords: &[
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
    ],
    types: &[
        "boolean", "byte", "char", "double", "float", "int", "long", "short", "void",
    ],
    constants: &["false", "null", "true"],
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
    double_interp: 0,
    at_style: AtStyle::TypeAfterAt,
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
    keywords: &[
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
    ],
    types: &[
        "Any", "Boolean", "Byte", "Char", "Double", "Float", "Int", "Long", "Nothing", "Short",
        "String", "Unit",
    ],
    constants: &["false", "null", "true"],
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
    double_interp: 2,
    at_style: AtStyle::TypeWithAt,
    c_preproc: false,
    rust_extras: false,
    jsx: false,
    screaming_constants: true,
    pascal_types: true,
    type_after_kw: &["class", "interface", "object", "typealias"],
    fn_after_kw: &["fun"],
};

static SPEC_SQL: CodeSpec = CodeSpec {
    keywords: &[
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
    ],
    types: &[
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
    ],
    constants: &["false", "null", "true"],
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
    double_interp: 0,
    at_style: AtStyle::None,
    c_preproc: false,
    rust_extras: false,
    jsx: false,
    screaming_constants: false,
    pascal_types: false,
    type_after_kw: &[],
    fn_after_kw: &[],
};

static SPEC_RUBY: CodeSpec = CodeSpec {
    keywords: &[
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
    ],
    types: &[],
    constants: &["false", "nil", "true"],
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
    double_interp: 3,
    at_style: AtStyle::None,
    c_preproc: false,
    rust_extras: false,
    jsx: false,
    screaming_constants: true,
    pascal_types: true,
    type_after_kw: &["class", "module"],
    fn_after_kw: &["def"],
};

static SPEC_PROTOBUF: CodeSpec = CodeSpec {
    keywords: &[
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
    ],
    types: &[
        "bool", "bytes", "double", "fixed32", "fixed64", "float", "int32", "int64", "sfixed32",
        "sfixed64", "sint32", "sint64", "string", "uint32", "uint64",
    ],
    constants: &["false", "true"],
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
    double_interp: 0,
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
    keywords: &[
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
    ],
    types: &[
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
    ],
    constants: &["false", "null", "true", "undefined"],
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
    double_interp: 0,
    at_style: AtStyle::FuncWithAt,
    c_preproc: false,
    rust_extras: false,
    jsx: false,
    screaming_constants: true,
    pascal_types: true,
    type_after_kw: &["enum", "struct", "union"],
    fn_after_kw: &["fn"],
};

static SPEC_CSHARP: CodeSpec = CodeSpec {
    keywords: &[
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
    ],
    types: &[
        "bool", "byte", "char", "decimal", "double", "dynamic", "float", "int", "long", "nint",
        "nuint", "object", "sbyte", "short", "string", "uint", "ulong", "ushort", "void",
    ],
    constants: &["false", "null", "true"],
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
    double_interp: 0,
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
    keywords: &[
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
    ],
    types: &[
        "array", "bool", "float", "int", "iterable", "mixed", "never", "null", "object", "string",
        "void",
    ],
    constants: &["FALSE", "NULL", "TRUE", "false", "null", "true"],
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
    double_interp: 0,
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
    keywords: &[
        "and", "break", "do", "else", "elseif", "end", "for", "function", "goto", "if", "in",
        "local", "not", "or", "repeat", "return", "then", "until", "while",
    ],
    types: &[],
    constants: &["false", "nil", "true"],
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
    double_interp: 0,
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
    keywords: &[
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
    ],
    types: &[],
    constants: &["false", "nil", "true"],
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
    double_interp: 3,
    at_style: AtStyle::TypeWithAt,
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
    keywords: &[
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
    ],
    types: &[
        "Any", "AnyRef", "AnyVal", "Boolean", "Byte", "Char", "Double", "Float", "Int", "Long",
        "Nothing", "Null", "Short", "String", "Unit",
    ],
    constants: &["false", "null", "true"],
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
    double_interp: 2,
    at_style: AtStyle::TypeWithAt,
    c_preproc: false,
    rust_extras: false,
    jsx: false,
    screaming_constants: true,
    pascal_types: true,
    type_after_kw: &["class", "enum", "object", "trait", "type"],
    fn_after_kw: &["def"],
};

static SPEC_GRAPHQL: CodeSpec = CodeSpec {
    keywords: &[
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
    ],
    types: &["Boolean", "Float", "ID", "Int", "String"],
    constants: &["false", "null", "true"],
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
    double_interp: 0,
    at_style: AtStyle::FuncWithAt,
    c_preproc: false,
    rust_extras: false,
    jsx: false,
    screaming_constants: true,
    pascal_types: true,
    type_after_kw: &["enum", "input", "interface", "scalar", "type", "union"],
    fn_after_kw: &["fragment", "mutation", "query", "subscription"],
};

static SPEC_HCL: CodeSpec = CodeSpec {
    keywords: &[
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
    ],
    types: &[
        "any", "bool", "list", "map", "number", "object", "set", "string", "tuple",
    ],
    constants: &["false", "null", "true"],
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
    double_interp: 4,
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
    keywords: &[
        "assert", "builtins", "else", "if", "import", "in", "inherit", "let", "or", "rec", "then",
        "with",
    ],
    types: &[],
    constants: &["false", "null", "true"],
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
    double_interp: 4,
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
    out: &mut Vec<TokenSpan>,
) -> LineState {
    let spec = spec_for(lang);
    let mut emit = Emitter::new(out);
    let b = line.as_bytes();
    let mut i = 0usize;

    // 1. Resume cross-line state
    match state.mode() {
        LineState::BLOCK_COMMENT => {
            let depth = (state.payload().max(1)) as u8;
            let (next, rem_depth) =
                scan_block_comment(line, 0, depth, spec.nested_block_comment, &mut emit);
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
            let (next, closed) = scan_lua_long_body(line, 0, eqs, TokenKind::Comment, &mut emit);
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
        LineState::TRIPLE_DOUBLE_STRING => {
            let (next, closed) = scan_triple_double(line, 0, lang, spec, &mut emit);
            if !closed {
                return state;
            }
            i = next;
        }
        LineState::TRIPLE_SINGLE_STRING => {
            let (next, closed) = scan_triple_single(line, 0, &mut emit);
            if !closed {
                return state;
            }
            i = next;
        }
        LineState::BACKTICK_STRING => {
            let (next, closed) = scan_backtick(line, 0, lang, spec, &mut emit);
            if !closed {
                return state;
            }
            i = next;
        }
        LineState::RAW_STRING => {
            let (next, closed) = resume_raw_string(line, 0, lang, state.payload(), &mut emit);
            if !closed {
                return state;
            }
            i = next;
        }
        LineState::SQL_DOLLAR_STRING => {
            let (next, closed) = scan_sql_dollar_body(line, 0, state.payload() as u32, &mut emit);
            if !closed {
                return state;
            }
            i = next;
        }
        LineState::DOUBLE_STRING => {
            let (next, closed) = scan_double_string(line, 0, lang, spec, &mut emit);
            if !closed {
                return state;
            }
            i = next;
        }
        LineState::SINGLE_STRING => {
            let (next, closed) = scan_single_string(line, 0, lang, &mut emit);
            if !closed {
                return state;
            }
            i = next;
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

    let mut pending_heredoc: Option<LineState> = None;
    // Remember last significant keyword for `type_after_kw` / `fn_after_kw`
    // and whether we're in a position where `<tag` starts JSX.
    let mut after_type_kw = false;
    let mut after_fn_kw = false;
    let mut jsx_expr_start = true;
    let mut in_pkg_or_import = false;

    while i < b.len() {
        let c = b[i];

        // Whitespace
        if c == b' ' || c == b'\t' {
            let s = i;
            while i < b.len() && (b[i] == b' ' || b[i] == b'\t') {
                i += 1;
            }
            emit.emit(s, i, TokenKind::Plain);
            continue;
        }

        // Line comments
        match spec.line_comment {
            LineComment::SlashSlash if c == b'/' && b.get(i + 1) == Some(&b'/') => {
                emit.emit(i, b.len(), TokenKind::Comment);
                return pending_heredoc.unwrap_or_default();
            }
            LineComment::Hash if c == b'#' => {
                emit.emit(i, b.len(), TokenKind::Comment);
                return pending_heredoc.unwrap_or_default();
            }
            LineComment::SlashOrHash if (c == b'/' && b.get(i + 1) == Some(&b'/')) || c == b'#' => {
                emit.emit(i, b.len(), TokenKind::Comment);
                return pending_heredoc.unwrap_or_default();
            }
            LineComment::DashDash if c == b'-' && b.get(i + 1) == Some(&b'-') => {
                // Lua long comment `--[=[...]=]`
                if lang == Language::Lua
                    && let Some((body_start, eqs)) = match_lua_long_open(b, i + 2)
                {
                    emit.emit(i, body_start, TokenKind::Comment);
                    let (next, closed) =
                        scan_lua_long_body(line, body_start, eqs, TokenKind::Comment, &mut emit);
                    if !closed {
                        return LineState::new(LineState::LUA_COMMENT, eqs as u64);
                    }
                    i = next;
                    continue;
                }
                emit.emit(i, b.len(), TokenKind::Comment);
                return pending_heredoc.unwrap_or_default();
            }
            _ => {}
        }

        // Block comments `/* ... */`
        if spec.block_comment && c == b'/' && b.get(i + 1) == Some(&b'*') {
            emit.emit(i, i + 2, TokenKind::Comment);
            let (next, rem) =
                scan_block_comment(line, i + 2, 1, spec.nested_block_comment, &mut emit);
            if rem > 0 {
                return LineState::new(LineState::BLOCK_COMMENT, rem as u64);
            }
            i = next;
            continue;
        }

        // PHP `<?php`, `<?=`, `?>`
        if lang == Language::Php {
            if line[i..].starts_with("<?php") {
                emit.emit(i, i + 5, TokenKind::Keyword);
                i += 5;
                continue;
            }
            if line[i..].starts_with("<?=") || line[i..].starts_with("?>") {
                let len = if b[i] == b'<' { 3 } else { 2 };
                emit.emit(i, i + len, TokenKind::Keyword);
                i += len;
                continue;
            }
        }

        // Rust attributes `#[...]` / `#![...]`
        if spec.rust_extras && c == b'#' {
            let bracket_at = if b.get(i + 1) == Some(&b'[') {
                Some(i + 1)
            } else if b.get(i + 1) == Some(&b'!') && b.get(i + 2) == Some(&b'[') {
                Some(i + 2)
            } else {
                None
            };
            if let Some(br) = bracket_at {
                let end = scan_balanced_brackets(line, br);
                emit.emit(i, end, TokenKind::Type);
                i = end;
                continue;
            }
        }

        // Swift raw strings `#"..."#`
        if lang == Language::Swift && c == b'#' {
            let hashes = b[i..].iter().take_while(|&&ch| ch == b'#').count();
            if b.get(i + hashes) == Some(&b'"') {
                emit.emit(i, i + hashes + 1, TokenKind::String);
                let (next, closed) = scan_hash_raw_string(line, i + hashes + 1, hashes, &mut emit);
                if !closed {
                    return LineState::new(LineState::RAW_STRING, hashes as u64);
                }
                i = next;
                jsx_expr_start = false;
                continue;
            }
        }

        // Rust raw strings `r#"..."#`, `br#"..."#`, `cr#"..."#`, byte/c strings `b"..."`, `c"..."`
        if spec.rust_extras
            && let Some((prefix_end, hashes)) = match_rust_raw_string(b, i)
        {
            emit.emit(i, prefix_end, TokenKind::String);
            let (next, closed) = scan_hash_raw_string(line, prefix_end, hashes, &mut emit);
            if !closed {
                return LineState::new(LineState::RAW_STRING, hashes as u64);
            }
            i = next;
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
                let (next, closed) = scan_cpp_raw_body(line, body_start, hash, &mut emit);
                if !closed {
                    return LineState::new(LineState::RAW_STRING, hash as u64);
                }
                i = next;
                continue;
            }
        }

        // Lua long strings `[=[...]=]`
        if lang == Language::Lua
            && c == b'['
            && let Some((body_start, eqs)) = match_lua_long_open(b, i)
        {
            emit.emit(i, body_start, TokenKind::String);
            let (next, closed) =
                scan_lua_long_body(line, body_start, eqs, TokenKind::String, &mut emit);
            if !closed {
                return LineState::new(LineState::RAW_STRING, eqs as u64);
            }
            i = next;
            continue;
        }

        // Nix multiline indented strings `''...''`
        if lang == Language::Nix && c == b'\'' && b.get(i + 1) == Some(&b'\'') {
            emit.emit(i, i + 2, TokenKind::String);
            let (next, closed) = scan_nix_multiline(line, i + 2, &mut emit);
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
            let (next, closed) = scan_sql_dollar_body(line, end_tag, hash, &mut emit);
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
            emit.emit(s, i, TokenKind::Plain);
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

        // Python / C# / Rust / Scala string prefixes (`f"..."`, `r"..."`, `b"..."`, `$"..."`, `@"..."`, `s"..."`)
        if let Some(quote_at) = match_string_prefix(lang, b, i) {
            emit.emit(i, quote_at, TokenKind::String);
            i = quote_at;
            // Fall through to string handling right below!
        }

        let c = b[i];

        // Triple double-quoted string `"""..."""`
        if spec.triple_double
            && c == b'"'
            && b.get(i + 1) == Some(&b'"')
            && b.get(i + 2) == Some(&b'"')
        {
            emit.emit(i, i + 3, TokenKind::String);
            let (next, closed) = scan_triple_double(line, i + 3, lang, spec, &mut emit);
            if !closed {
                return LineState::new(LineState::TRIPLE_DOUBLE_STRING, 0);
            }
            i = next;
            jsx_expr_start = false;
            continue;
        }

        // Triple single-quoted string `'''...'''`
        if spec.triple_single
            && c == b'\''
            && b.get(i + 1) == Some(&b'\'')
            && b.get(i + 2) == Some(&b'\'')
        {
            emit.emit(i, i + 3, TokenKind::String);
            let (next, closed) = scan_triple_single(line, i + 3, &mut emit);
            if !closed {
                return LineState::new(LineState::TRIPLE_SINGLE_STRING, 0);
            }
            i = next;
            continue;
        }

        // Double-quoted string `"..."`
        if c == b'"' {
            emit.emit(i, i + 1, TokenKind::String);
            let (next, closed) = scan_double_string(line, i + 1, lang, spec, &mut emit);
            if !closed {
                if matches!(lang, Language::Rust | Language::Go | Language::Sql) {
                    return LineState::new(LineState::DOUBLE_STRING, 0);
                }
                return pending_heredoc.unwrap_or_default();
            }
            i = next;
            after_type_kw = false;
            after_fn_kw = false;
            jsx_expr_start = false;
            continue;
        }

        // Single-quoted string or char literal
        if c == b'\'' {
            if spec.single_is_string {
                emit.emit(i, i + 1, TokenKind::String);
                let (next, closed) = scan_single_string(line, i + 1, lang, &mut emit);
                if !closed {
                    if lang == Language::Sql {
                        return LineState::new(LineState::SINGLE_STRING, 0);
                    }
                    return pending_heredoc.unwrap_or_default();
                }
                i = next;
                jsx_expr_start = false;
                continue;
            } else if spec.char_literal {
                if let Some(end) = match_char_literal(line, i) {
                    emit.emit(i, end, TokenKind::String);
                    i = end;
                    jsx_expr_start = false;
                    continue;
                }
                // Rust lifetime `'a` or `'static` -> Plain
                let s = i;
                i += 1;
                while i < b.len() && is_ident_cont(b[i]) {
                    i += 1;
                }
                emit.emit(s, i, TokenKind::Plain);
                continue;
            }
        }

        // Backtick string / JS template string
        if spec.backtick_string && c == b'`' {
            emit.emit(i, i + 1, TokenKind::String);
            let (next, closed) = scan_backtick(line, i + 1, lang, spec, &mut emit);
            if !closed {
                return LineState::new(LineState::BACKTICK_STRING, 0);
            }
            i = next;
            jsx_expr_start = false;
            continue;
        }

        // `@` attributes / decorators / builtins
        if c == b'@' && !matches!(spec.at_style, AtStyle::None) {
            let s = i;
            i += 1;
            let ns = i;
            while i < b.len() && is_ident_cont(b[i]) {
                i += 1;
            }
            if i > ns {
                match spec.at_style {
                    AtStyle::TypeWithAt => emit.emit(s, i, TokenKind::Type),
                    AtStyle::TypeAfterAt => {
                        emit.emit(s, ns, TokenKind::Plain);
                        emit.emit(ns, i, TokenKind::Type);
                    }
                    AtStyle::FuncWithAt => emit.emit(s, i, TokenKind::Function),
                    AtStyle::None => {}
                }
            } else {
                emit.emit(s, i, TokenKind::Plain);
            }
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
            emit.emit(s, i, TokenKind::Number);
            continue;
        }

        // JSX / TSX opening or closing tag `<div ...>` / `</div>`
        if spec.jsx && c == b'<' && is_jsx_tag_start(line, i, jsx_expr_start) {
            i = scan_jsx_tag(line, i, lang, spec, &mut emit);
            jsx_expr_start = true;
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
            after_type_kw = false;
            after_fn_kw = false;
            jsx_expr_start = false;
            continue;
        }

        // Identifiers, keywords, types, functions, constants
        if is_ident_start(c) {
            let s = i;
            while i < b.len() && is_ident_cont(b[i]) {
                i += 1;
            }
            // Ruby/Elixir trailing `?` or `!` on method/keyword names
            if matches!(lang, Language::Ruby | Language::Elixir)
                && i < b.len()
                && (b[i] == b'?' || b[i] == b'!')
            {
                i += 1;
            }
            let word = &line[s..i];

            // Rust macro invocation `ident!` (except `macro_rules!`)
            if spec.rust_extras && b.get(i) == Some(&b'!') && b.get(i + 1) != Some(&b'=') {
                if word == "macro_rules" {
                    emit.emit(s, i, TokenKind::Keyword);
                    emit.emit(i, i + 1, TokenKind::Plain);
                } else {
                    emit.emit(s, i + 1, TokenKind::Function);
                }
                i += 1;
                after_type_kw = false;
                after_fn_kw = false;
                continue;
            }

            let after_ws = line[i..].trim_start();
            let followed_by_paren = after_ws.starts_with('(');
            let followed_by_turbo = spec.rust_extras && after_ws.starts_with("::<");

            let kind = classify_ident(
                lang,
                spec,
                word,
                after_type_kw,
                after_fn_kw,
                in_pkg_or_import,
                followed_by_paren || followed_by_turbo,
                after_ws,
            );
            emit.emit(s, i, kind);

            if kind == TokenKind::Keyword {
                let lw;
                let kw = if spec.case_insensitive {
                    lw = word.to_ascii_lowercase();
                    lw.as_str()
                } else {
                    word
                };
                after_type_kw = spec.type_after_kw.contains(&kw);
                after_fn_kw = spec.fn_after_kw.contains(&kw);
                if matches!(kw, "package" | "import")
                    && matches!(lang, Language::Kotlin | Language::Java)
                {
                    in_pkg_or_import = true;
                }
                jsx_expr_start = matches!(
                    kw,
                    "return" | "case" | "yield" | "await" | "export" | "default"
                );
            } else {
                after_type_kw = false;
                after_fn_kw = false;
                jsx_expr_start = false;
            }
            continue;
        }

        // Punctuation & operators
        let s = i;
        i = next_char(line, i);
        emit.emit(s, i, TokenKind::Plain);
        match c {
            b';' => {
                after_type_kw = false;
                after_fn_kw = false;
                in_pkg_or_import = false;
                jsx_expr_start = true;
            }
            b'(' | b'[' | b'{' | b',' | b':' | b'?' | b'=' | b'!' | b'&' | b'|' | b'>' => {
                if c != b':' {
                    after_type_kw = false;
                    after_fn_kw = false;
                }
                jsx_expr_start = true;
            }
            b'.' => {
                jsx_expr_start = false;
            }
            _ => {
                if c != b'*' {
                    after_fn_kw = false;
                }
                jsx_expr_start = false;
            }
        }
    }

    pending_heredoc.unwrap_or_default()
}

#[allow(clippy::too_many_arguments)]
fn classify_ident(
    lang: Language,
    spec: &CodeSpec,
    word: &str,
    after_type_kw: bool,
    after_fn_kw: bool,
    in_pkg_or_import: bool,
    is_call: bool,
    after_ws: &str,
) -> TokenKind {
    if after_fn_kw
        && !after_ws.starts_with('.')
        && !(lang == Language::Kotlin && word == "interface")
        && !(matches!(lang, Language::Ruby | Language::Rust | Language::Python)
            && matches!(word, "self" | "Self"))
    {
        return TokenKind::Function;
    }

    // Kotlin `init { ... }` contextual keyword; `init` elsewhere stays Plain.
    if lang == Language::Kotlin && word == "init" {
        return if after_ws.starts_with('{') {
            TokenKind::Keyword
        } else {
            TokenKind::Plain
        };
    }

    // Lookup in keyword / constant / builtin type tables.
    if spec.case_insensitive {
        let lower = word.to_ascii_lowercase();
        let w = lower.as_str();
        if spec.keywords.binary_search(&w).is_ok() {
            return TokenKind::Keyword;
        }
        if spec.constants.binary_search(&w).is_ok() {
            return TokenKind::Number;
        }
        if spec.types.binary_search(&w).is_ok() {
            return TokenKind::Type;
        }
    } else {
        if spec.keywords.binary_search(&word).is_ok() {
            // In TS, `void` is both keyword and primitive type; treat as Type after `:`
            if (lang == Language::TypeScript || lang == Language::Tsx) && word == "void" && !is_call
            {
                return TokenKind::Type;
            }
            return TokenKind::Keyword;
        }
        if spec.constants.binary_search(&word).is_ok() {
            return TokenKind::Number;
        }
        if !is_call && spec.types.binary_search(&word).is_ok() {
            return TokenKind::Type;
        }
    }

    if in_pkg_or_import {
        // Keep `package a.b` plain; PascalCase class in `import a.c.Thing` is Type.
        return if spec.pascal_types && is_pascal_case(word) {
            TokenKind::Type
        } else {
            TokenKind::Plain
        };
    }

    if after_type_kw {
        return TokenKind::Type;
    }

    if is_call {
        // In Rust, PascalCase followed by `(` is a tuple struct or enum variant
        // constructor (`Some(x)`, `Ok(v)`), not a function call.
        if lang == Language::Rust && is_pascal_case(word) {
            return TokenKind::Type;
        }
        return TokenKind::Function;
    }

    if spec.screaming_constants && is_screaming_constant(word) {
        return TokenKind::Number;
    }

    if spec.pascal_types && is_pascal_case(word) {
        return TokenKind::Type;
    }

    // C/C++ `*_t` types (e.g., `ssize_t`, `off_t`, `socklen_t`)
    if matches!(lang, Language::C | Language::Cpp) && word.len() > 2 && word.ends_with("_t") {
        return TokenKind::Type;
    }

    TokenKind::Plain
}

#[inline]
fn is_pascal_case(word: &str) -> bool {
    let b = word.as_bytes();
    if b.is_empty() || !b[0].is_ascii_uppercase() {
        return false;
    }
    // Single uppercase letter (`T`, `A`, `B`, `C`) or mixed case (`Store`, `PathBuf`, `IO`)
    b.len() == 1 || b.iter().any(|c| c.is_ascii_lowercase()) || b.len() == 2
}

#[inline]
fn is_screaming_constant(word: &str) -> bool {
    let b = word.as_bytes();
    if b.len() < 2 {
        return false;
    }
    let has_upper = b.iter().any(|c| c.is_ascii_uppercase());
    let has_underscore = b.contains(&b'_');
    has_upper
        && (b.len() >= 3 || has_underscore)
        && b.iter()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || *c == b'_')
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

fn scan_balanced_brackets(line: &str, open_bracket: usize) -> usize {
    let b = line.as_bytes();
    let mut i = open_bracket + 1;
    let mut depth = 1usize;
    while i < b.len() && depth > 0 {
        match b[i] {
            b'[' => {
                depth += 1;
                i += 1;
            }
            b']' => {
                depth -= 1;
                i += 1;
            }
            b'"' => {
                i += 1;
                while i < b.len() {
                    if b[i] == b'\\' && i + 1 < b.len() {
                        i = next_char(line, i + 1);
                    } else if b[i] == b'"' {
                        i += 1;
                        break;
                    } else {
                        i = next_char(line, i);
                    }
                }
            }
            _ => i = next_char(line, i),
        }
    }
    i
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

fn scan_double_string(
    line: &str,
    start: usize,
    lang: Language,
    spec: &CodeSpec,
    emit: &mut Emitter,
) -> (usize, bool) {
    let b = line.as_bytes();
    let mut i = start;
    let mut seg = start;
    while i < b.len() {
        // Swift `\(expr)` interpolation
        if spec.double_interp == 1 && b[i] == b'\\' && b.get(i + 1) == Some(&b'(') {
            emit.emit(seg, i, TokenKind::String);
            let (close, closed) = scan_balanced_group(line, i + 1, b'(', b')');
            emit.emit(i, i + 2, TokenKind::Plain);
            let inner_end = if closed { close - 1 } else { close };
            lex_subexpr(line, i + 2, inner_end, lang, emit);
            if closed {
                emit.emit(close - 1, close, TokenKind::Plain);
            }
            i = close;
            seg = i;
            continue;
        }
        // Kotlin / Scala `$name` or `${expr}` interpolation
        if spec.double_interp == 2 && b[i] == b'$' {
            if b.get(i + 1) == Some(&b'{') {
                emit.emit(seg, i, TokenKind::String);
                let (close, closed) = scan_balanced_group(line, i + 1, b'{', b'}');
                emit.emit(i, i + 2, TokenKind::Plain);
                let inner_end = if closed { close - 1 } else { close };
                lex_subexpr(line, i + 2, inner_end, lang, emit);
                if closed {
                    emit.emit(close - 1, close, TokenKind::Plain);
                }
                i = close;
                seg = i;
                continue;
            } else if b.get(i + 1).is_some_and(|&ch| is_ident_start(ch)) {
                // Keep `$` in the preceding String run (`"n $`), then identifier Plain
                emit.emit(seg, i + 1, TokenKind::String);
                let ns = i + 1;
                i = ns;
                while i < b.len() && is_ident_cont(b[i]) {
                    i += 1;
                }
                emit.emit(ns, i, TokenKind::Plain);
                seg = i;
                continue;
            }
        }
        // Ruby / Elixir `#{expr}` interpolation
        if spec.double_interp == 3 && b[i] == b'#' && b.get(i + 1) == Some(&b'{') {
            emit.emit(seg, i, TokenKind::String);
            let (close, closed) = scan_balanced_group(line, i + 1, b'{', b'}');
            emit.emit(i, i + 2, TokenKind::Plain);
            let inner_end = if closed { close - 1 } else { close };
            lex_subexpr(line, i + 2, inner_end, lang, emit);
            if closed {
                emit.emit(close - 1, close, TokenKind::Plain);
            }
            i = close;
            seg = i;
            continue;
        }
        // HCL / Nix `${expr}` interpolation
        if spec.double_interp == 4 && b[i] == b'$' && b.get(i + 1) == Some(&b'{') {
            emit.emit(seg, i, TokenKind::String);
            let (close, closed) = scan_balanced_group(line, i + 1, b'{', b'}');
            emit.emit(i, i + 2, TokenKind::Plain);
            let inner_end = if closed { close - 1 } else { close };
            lex_subexpr(line, i + 2, inner_end, lang, emit);
            if closed {
                emit.emit(close - 1, close, TokenKind::Plain);
            }
            i = close;
            seg = i;
            continue;
        }
        if b[i] == b'\\' && i + 1 < b.len() {
            i = next_char(line, i + 1);
        } else if b[i] == b'"' {
            emit.emit(seg, i + 1, TokenKind::String);
            return (i + 1, true);
        } else {
            i = next_char(line, i);
        }
    }
    emit.emit(seg, b.len(), TokenKind::String);
    (b.len(), false)
}

fn scan_single_string(
    line: &str,
    start: usize,
    lang: Language,
    emit: &mut Emitter,
) -> (usize, bool) {
    let b = line.as_bytes();
    let mut i = start;
    while i < b.len() {
        if lang == Language::Sql && b[i] == b'\'' && b.get(i + 1) == Some(&b'\'') {
            // SQL escaped quote `''`
            i += 2;
        } else if lang != Language::Sql && b[i] == b'\\' && i + 1 < b.len() {
            i = next_char(line, i + 1);
        } else if b[i] == b'\'' {
            emit.emit(start, i + 1, TokenKind::String);
            return (i + 1, true);
        } else {
            i = next_char(line, i);
        }
    }
    emit.emit(start, b.len(), TokenKind::String);
    (b.len(), false)
}

fn scan_triple_double(
    line: &str,
    start: usize,
    lang: Language,
    spec: &CodeSpec,
    emit: &mut Emitter,
) -> (usize, bool) {
    let b = line.as_bytes();
    let mut i = start;
    let mut seg = start;
    let raw_escapes = matches!(lang, Language::Kotlin | Language::CSharp | Language::Scala);
    while i < b.len() {
        if spec.double_interp == 1 && b[i] == b'\\' && b.get(i + 1) == Some(&b'(') {
            emit.emit(seg, i, TokenKind::String);
            let (close, closed) = scan_balanced_group(line, i + 1, b'(', b')');
            emit.emit(i, i + 2, TokenKind::Plain);
            let inner_end = if closed { close - 1 } else { close };
            lex_subexpr(line, i + 2, inner_end, lang, emit);
            if closed {
                emit.emit(close - 1, close, TokenKind::Plain);
            }
            i = close;
            seg = i;
            continue;
        }
        if spec.double_interp == 2 && b[i] == b'$' {
            if b.get(i + 1) == Some(&b'{') {
                emit.emit(seg, i, TokenKind::String);
                let (close, closed) = scan_balanced_group(line, i + 1, b'{', b'}');
                emit.emit(i, i + 2, TokenKind::Plain);
                let inner_end = if closed { close - 1 } else { close };
                lex_subexpr(line, i + 2, inner_end, lang, emit);
                if closed {
                    emit.emit(close - 1, close, TokenKind::Plain);
                }
                i = close;
                seg = i;
                continue;
            } else if b.get(i + 1).is_some_and(|&ch| is_ident_start(ch)) {
                emit.emit(seg, i + 1, TokenKind::String);
                let ns = i + 1;
                i = ns;
                while i < b.len() && is_ident_cont(b[i]) {
                    i += 1;
                }
                emit.emit(ns, i, TokenKind::Plain);
                seg = i;
                continue;
            }
        }
        if !raw_escapes && b[i] == b'\\' && i + 1 < b.len() {
            i = next_char(line, i + 1);
        } else if i + 2 < b.len() && b[i] == b'"' && b[i + 1] == b'"' && b[i + 2] == b'"' {
            emit.emit(seg, i + 3, TokenKind::String);
            return (i + 3, true);
        } else {
            i = next_char(line, i);
        }
    }
    emit.emit(seg, b.len(), TokenKind::String);
    (b.len(), false)
}

fn scan_triple_single(line: &str, start: usize, emit: &mut Emitter) -> (usize, bool) {
    let b = line.as_bytes();
    let mut i = start;
    while i < b.len() {
        if b[i] == b'\\' && i + 1 < b.len() {
            i = next_char(line, i + 1);
        } else if i + 2 < b.len() && b[i] == b'\'' && b[i + 1] == b'\'' && b[i + 2] == b'\'' {
            emit.emit(start, i + 3, TokenKind::String);
            return (i + 3, true);
        } else {
            i = next_char(line, i);
        }
    }
    emit.emit(start, b.len(), TokenKind::String);
    (b.len(), false)
}

fn scan_backtick(
    line: &str,
    start: usize,
    lang: Language,
    spec: &CodeSpec,
    emit: &mut Emitter,
) -> (usize, bool) {
    let b = line.as_bytes();
    let mut i = start;
    let mut seg = start;
    while i < b.len() {
        if spec.backtick_interp && b[i] == b'$' && b.get(i + 1) == Some(&b'{') {
            emit.emit(seg, i, TokenKind::String);
            let (close, closed) = scan_balanced_group(line, i + 1, b'{', b'}');
            emit.emit(i, i + 2, TokenKind::Plain);
            let inner_end = if closed { close - 1 } else { close };
            lex_subexpr(line, i + 2, inner_end, lang, emit);
            if closed {
                emit.emit(close - 1, close, TokenKind::Plain);
            }
            i = close;
            seg = i;
            continue;
        }
        if spec.backtick_interp && b[i] == b'\\' && i + 1 < b.len() {
            i = next_char(line, i + 1);
        } else if b[i] == b'`' {
            emit.emit(seg, i + 1, TokenKind::String);
            return (i + 1, true);
        } else {
            i = next_char(line, i);
        }
    }
    emit.emit(seg, b.len(), TokenKind::String);
    (b.len(), false)
}

fn scan_balanced_group(line: &str, open_pos: usize, open: u8, close: u8) -> (usize, bool) {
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

fn lex_subexpr(line: &str, start: usize, end: usize, lang: Language, emit: &mut Emitter) {
    if start >= end || end > line.len() {
        return;
    }
    let mut sub = Vec::with_capacity(8);
    let _ = lex_code_line(&line[start..end], lang, LineState::default(), &mut sub);
    for span in sub {
        emit.emit(
            start + span.start as usize,
            start + span.end as usize,
            span.kind,
        );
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

fn scan_jsx_tag(
    line: &str,
    mut i: usize,
    lang: Language,
    spec: &CodeSpec,
    emit: &mut Emitter,
) -> usize {
    let b = line.as_bytes();
    let is_close = b.get(i + 1) == Some(&b'/');
    let prefix_end = i + if is_close { 2 } else { 1 };
    emit.emit(i, prefix_end, TokenKind::Plain);
    i = prefix_end;

    // Tag name
    let ns = i;
    while i < b.len() && (b[i].is_ascii_alphanumeric() || matches!(b[i], b'-' | b'_' | b'.')) {
        i += 1;
    }
    if i > ns {
        let name = &line[ns..i];
        let kind = if name.as_bytes()[0].is_ascii_uppercase() {
            TokenKind::Type
        } else {
            TokenKind::Keyword
        };
        emit.emit(ns, i, kind);
    }

    // Attributes until `>` or `/>`
    while i < b.len() {
        match b[i] {
            b'>' => {
                emit.emit(i, i + 1, TokenKind::Plain);
                return i + 1;
            }
            b'/' if b.get(i + 1) == Some(&b'>') => {
                emit.emit(i, i + 2, TokenKind::Plain);
                return i + 2;
            }
            b'"' | b'\'' => {
                let q = b[i];
                emit.emit(i, i + 1, TokenKind::String);
                let (next, _) = if q == b'"' {
                    scan_double_string(line, i + 1, lang, spec, emit)
                } else {
                    scan_single_string(line, i + 1, lang, emit)
                };
                i = next;
            }
            b'{' => {
                let (close, closed) = scan_balanced_group(line, i, b'{', b'}');
                emit.emit(i, i + 1, TokenKind::Plain);
                let inner_end = if closed { close - 1 } else { close };
                lex_subexpr(line, i + 1, inner_end, lang, emit);
                if closed {
                    emit.emit(close - 1, close, TokenKind::Plain);
                }
                i = close;
            }
            c if is_ident_start(c) => {
                let s = i;
                while i < b.len() && (is_ident_cont(b[i]) || b[i] == b'-') {
                    i += 1;
                }
                emit.emit(s, i, TokenKind::Type);
            }
            _ => {
                let s = i;
                i = next_char(line, i);
                emit.emit(s, i, TokenKind::Plain);
            }
        }
    }
    i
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
                spec.keywords.windows(2).all(|w| w[0] < w[1]),
                "{lang:?} keywords not strictly sorted"
            );
            assert!(
                spec.types.windows(2).all(|w| w[0] < w[1]),
                "{lang:?} types not strictly sorted"
            );
            assert!(
                spec.constants.windows(2).all(|w| w[0] < w[1]),
                "{lang:?} constants not strictly sorted"
            );
        }
    }
}
