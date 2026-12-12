//! The grammars: each language's tree-sitter parser and the queries that
//! run over its trees, and how a query's capture names become token kinds.
//!
//! The highlight queries are the ones the grammars' crates ship. A
//! language whose grammar extends another's (TypeScript over JavaScript,
//! C++ over C) runs the base query first and its own after: when two
//! patterns capture the same node the later one wins, so the more specific
//! query goes last. Where a shipped query gets a language wrong, a short
//! query of the crate's own, under `queries/<language>/`, runs after it and
//! says why.
//!
//! The table holds every query the crate runs over a language's trees:
//! besides highlighting, the definitions query of each language that has
//! one, which is the crate's own (`queries/<language>/definitions.scm`).

use tree_sitter_highlight::HighlightConfiguration;
use tree_sitter_language::LanguageFn;

use crate::{Language, TokenKind};

/// A grammar's slot in [`GRAMMARS`]. The public languages, and the
/// grammars only another one injects (Markdown's inline text).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GrammarId {
    Rust,
    Swift,
    TypeScript,
    Tsx,
    JavaScript,
    Python,
    Go,
    Shell,
    Json,
    Yaml,
    Toml,
    C,
    Cpp,
    Java,
    Kotlin,
    Html,
    Css,
    Markdown,
    MarkdownInline,
}

impl GrammarId {
    pub(crate) fn of(language: Language) -> Option<GrammarId> {
        Some(match language {
            Language::Rust => GrammarId::Rust,
            Language::Swift => GrammarId::Swift,
            Language::TypeScript => GrammarId::TypeScript,
            Language::Tsx => GrammarId::Tsx,
            Language::JavaScript => GrammarId::JavaScript,
            Language::Python => GrammarId::Python,
            Language::Go => GrammarId::Go,
            Language::Shell => GrammarId::Shell,
            Language::Json => GrammarId::Json,
            Language::Yaml => GrammarId::Yaml,
            Language::Toml => GrammarId::Toml,
            Language::C => GrammarId::C,
            Language::Cpp => GrammarId::Cpp,
            Language::Java => GrammarId::Java,
            Language::Kotlin => GrammarId::Kotlin,
            Language::Html => GrammarId::Html,
            Language::Css => GrammarId::Css,
            Language::Markdown => GrammarId::Markdown,
            Language::Diff => return None,
        })
    }

    pub(crate) fn index(self) -> usize {
        self as usize
    }

    pub(crate) fn grammar(self) -> &'static Grammar {
        let grammar = &GRAMMARS[self.index()];
        debug_assert_eq!(grammar.id, self, "the grammar table is out of slot order");
        grammar
    }
}

/// One grammar and the queries the crate runs over its trees.
pub(crate) struct Grammar {
    pub(crate) id: GrammarId,
    /// The name an injection asks for this grammar by.
    pub(crate) name: &'static str,
    pub(crate) language: LanguageFn,
    /// Highlight queries, joined in this order.
    pub(crate) highlights: &'static [&'static str],
    pub(crate) injections: &'static str,
    pub(crate) locals: &'static [&'static str],
    /// The grammars this one's injections may hand text to. Each must be
    /// ready before this one counts as ready, so a block's colours never
    /// depend on which grammars happened to have been built first. Text an
    /// injection hands to any other language keeps its host's colours.
    pub(crate) injects: &'static [GrammarId],
    /// Capture names this grammar colours otherwise than the rest do.
    pub(crate) kinds: &'static [(&'static str, TokenKind)],
    /// How to find the definitions in a file, for a language that has a
    /// definitions query.
    pub(crate) definitions: Option<&'static DefinitionRules>,
}

/// A language's definitions query and the node kinds that decide how far
/// each definition it finds reaches.
pub(crate) struct DefinitionRules {
    /// Each pattern captures a definition's node as `@definition.<kind>`
    /// and its name as `@name` (or, capturing no name, takes the node's
    /// `name` field), and may set `keyword` (the word before the name in
    /// its label) and `suffix` (the text after it). A node two patterns
    /// capture is the first's. A pattern's predicates go inside its
    /// parentheses, `((x) @definition.y (#set! keyword "z"))`: written
    /// after the capture at the top level, tree-sitter drops them without
    /// a word.
    pub(crate) query: &'static str,
    /// Nodes that, wrapping a definition and nothing like it, belong to
    /// it: `export`, decorators, `template <...>`.
    pub(crate) wrappers: &'static [&'static str],
    /// Nodes that belong to the definition straight below them: its doc
    /// comment, attributes and decorators.
    pub(crate) leading: &'static [&'static str],
    /// Nodes that belong to the definition straight above them, where the
    /// grammar puts a part of it beside it: Kotlin's property accessors on
    /// a line of their own.
    pub(crate) trailing: &'static [&'static str],
    /// The name that binds nothing, where the language has one: Go's and
    /// Rust's `_`. A name spelled so is no definition (`var matcher, _ =
    /// ...` defines only `matcher`), since nothing can refer to it.
    pub(crate) blank: Option<&'static str>,
}

static RUST: DefinitionRules = DefinitionRules {
    query: include_str!("../queries/rust/definitions.scm"),
    wrappers: &[],
    leading: &["attribute_item", "line_comment", "block_comment"],
    trailing: &[],
    blank: Some("_"),
};

static SWIFT: DefinitionRules = DefinitionRules {
    query: include_str!("../queries/swift/definitions.scm"),
    wrappers: &[],
    leading: &["comment", "multiline_comment"],
    trailing: &[],
    blank: None,
};

/// TypeScript's, which TSX shares: TSX only adds JSX's nodes, and no
/// definition is one.
static TYPESCRIPT: DefinitionRules = DefinitionRules {
    query: include_str!("../queries/typescript/definitions.scm"),
    wrappers: &[
        "export_statement",
        "lexical_declaration",
        "ambient_declaration",
    ],
    leading: &["comment", "decorator"],
    trailing: &[],
    blank: None,
};

static JAVASCRIPT: DefinitionRules = DefinitionRules {
    query: include_str!("../queries/javascript/definitions.scm"),
    wrappers: &["export_statement", "lexical_declaration"],
    leading: &["comment", "decorator"],
    trailing: &[],
    blank: None,
};

static PYTHON: DefinitionRules = DefinitionRules {
    query: include_str!("../queries/python/definitions.scm"),
    wrappers: &["decorated_definition"],
    leading: &["comment"],
    trailing: &[],
    blank: None,
};

static GO: DefinitionRules = DefinitionRules {
    query: include_str!("../queries/go/definitions.scm"),
    wrappers: &["type_declaration", "const_declaration", "var_declaration"],
    leading: &["comment"],
    trailing: &[],
    blank: Some("_"),
};

static C: DefinitionRules = DefinitionRules {
    query: include_str!("../queries/c/definitions.scm"),
    wrappers: &[],
    leading: &["comment"],
    trailing: &[],
    blank: None,
};

static CPP: DefinitionRules = DefinitionRules {
    query: include_str!("../queries/cpp/definitions.scm"),
    wrappers: &["template_declaration"],
    leading: &["comment"],
    trailing: &[],
    blank: None,
};

static JAVA: DefinitionRules = DefinitionRules {
    query: include_str!("../queries/java/definitions.scm"),
    wrappers: &[],
    leading: &["line_comment", "block_comment"],
    trailing: &[],
    blank: None,
};

static KOTLIN: DefinitionRules = DefinitionRules {
    query: include_str!("../queries/kotlin/definitions.scm"),
    wrappers: &[],
    leading: &["line_comment", "multiline_comment"],
    trailing: &["getter", "setter"],
    blank: None,
};

pub(crate) static GRAMMARS: [Grammar; 19] = [
    Grammar {
        id: GrammarId::Rust,
        name: "rust",
        language: tree_sitter_rust::LANGUAGE,
        highlights: &[
            tree_sitter_rust::HIGHLIGHTS_QUERY,
            include_str!("../queries/rust/highlights.scm"),
        ],
        // Macro bodies parse as Rust, so `vec![..]` and `format!(..)` are
        // coloured like the code around them.
        injections: tree_sitter_rust::INJECTIONS_QUERY,
        locals: &[],
        injects: &[GrammarId::Rust],
        kinds: &[],
        definitions: Some(&RUST),
    },
    Grammar {
        id: GrammarId::Swift,
        name: "swift",
        language: tree_sitter_swift::LANGUAGE,
        highlights: &[tree_sitter_swift::HIGHLIGHTS_QUERY],
        // Its injections are for regex and comment grammars the crate does
        // not have.
        injections: "",
        locals: &[tree_sitter_swift::LOCALS_QUERY],
        injects: &[],
        kinds: &[],
        definitions: Some(&SWIFT),
    },
    Grammar {
        id: GrammarId::TypeScript,
        name: "typescript",
        language: tree_sitter_typescript::LANGUAGE_TYPESCRIPT,
        highlights: &[
            tree_sitter_javascript::HIGHLIGHT_QUERY,
            tree_sitter_typescript::HIGHLIGHTS_QUERY,
        ],
        injections: "",
        locals: &[
            tree_sitter_javascript::LOCALS_QUERY,
            tree_sitter_typescript::LOCALS_QUERY,
        ],
        injects: &[],
        kinds: &[],
        definitions: Some(&TYPESCRIPT),
    },
    Grammar {
        id: GrammarId::Tsx,
        name: "tsx",
        language: tree_sitter_typescript::LANGUAGE_TSX,
        highlights: &[
            tree_sitter_javascript::HIGHLIGHT_QUERY,
            tree_sitter_typescript::HIGHLIGHTS_QUERY,
            tree_sitter_javascript::JSX_HIGHLIGHT_QUERY,
        ],
        injections: "",
        locals: &[
            tree_sitter_javascript::LOCALS_QUERY,
            tree_sitter_typescript::LOCALS_QUERY,
        ],
        injects: &[],
        kinds: &[],
        definitions: Some(&TYPESCRIPT),
    },
    Grammar {
        id: GrammarId::JavaScript,
        name: "javascript",
        // The JavaScript grammar parses JSX too, so its tag query runs
        // over every JavaScript block.
        language: tree_sitter_javascript::LANGUAGE,
        highlights: &[
            tree_sitter_javascript::HIGHLIGHT_QUERY,
            tree_sitter_javascript::JSX_HIGHLIGHT_QUERY,
        ],
        // Its injections hand tagged templates to whatever language the tag
        // names, and regexes and doc comments to grammars the crate lacks.
        injections: "",
        locals: &[tree_sitter_javascript::LOCALS_QUERY],
        injects: &[],
        kinds: &[],
        definitions: Some(&JAVASCRIPT),
    },
    Grammar {
        id: GrammarId::Python,
        name: "python",
        language: tree_sitter_python::LANGUAGE,
        highlights: &[
            tree_sitter_python::HIGHLIGHTS_QUERY,
            include_str!("../queries/python/highlights.scm"),
        ],
        injections: "",
        locals: &[],
        injects: &[],
        kinds: &[],
        definitions: Some(&PYTHON),
    },
    Grammar {
        id: GrammarId::Go,
        name: "go",
        language: tree_sitter_go::LANGUAGE,
        highlights: &[
            tree_sitter_go::HIGHLIGHTS_QUERY,
            include_str!("../queries/go/highlights.scm"),
        ],
        injections: "",
        locals: &[],
        injects: &[],
        kinds: &[],
        definitions: Some(&GO),
    },
    Grammar {
        id: GrammarId::Shell,
        name: "bash",
        language: tree_sitter_bash::LANGUAGE,
        highlights: &[tree_sitter_bash::HIGHLIGHT_QUERY],
        injections: "",
        locals: &[],
        injects: &[],
        kinds: &[],
        definitions: None,
    },
    Grammar {
        id: GrammarId::Json,
        name: "json",
        language: tree_sitter_json::LANGUAGE,
        highlights: &[tree_sitter_json::HIGHLIGHTS_QUERY],
        injections: "",
        locals: &[],
        injects: &[],
        kinds: &[],
        definitions: None,
    },
    Grammar {
        id: GrammarId::Yaml,
        name: "yaml",
        language: tree_sitter_yaml::LANGUAGE,
        highlights: &[tree_sitter_yaml::HIGHLIGHTS_QUERY],
        injections: "",
        locals: &[],
        injects: &[],
        // A YAML file is mostly keys: in the reading ink it would be one
        // colour down the left, so they take the keyword's, as tags do.
        kinds: &[("property", TokenKind::Keyword)],
        definitions: None,
    },
    Grammar {
        id: GrammarId::Toml,
        name: "toml",
        language: tree_sitter_toml_ng::LANGUAGE,
        highlights: &[tree_sitter_toml_ng::HIGHLIGHTS_QUERY],
        injections: "",
        locals: &[],
        injects: &[],
        kinds: &[("property", TokenKind::Keyword)],
        definitions: None,
    },
    Grammar {
        id: GrammarId::C,
        name: "c",
        language: tree_sitter_c::LANGUAGE,
        highlights: &[
            tree_sitter_c::HIGHLIGHT_QUERY,
            include_str!("../queries/c/highlights.scm"),
        ],
        injections: "",
        locals: &[],
        injects: &[],
        kinds: &[],
        definitions: Some(&C),
    },
    Grammar {
        id: GrammarId::Cpp,
        name: "cpp",
        language: tree_sitter_cpp::LANGUAGE,
        highlights: &[
            tree_sitter_c::HIGHLIGHT_QUERY,
            tree_sitter_cpp::HIGHLIGHT_QUERY,
            include_str!("../queries/c/highlights.scm"),
        ],
        // Its one injection hands a raw string to the language its
        // delimiter names, which is rarely one the crate has.
        injections: "",
        locals: &[],
        injects: &[],
        kinds: &[],
        definitions: Some(&CPP),
    },
    Grammar {
        id: GrammarId::Java,
        name: "java",
        language: tree_sitter_java::LANGUAGE,
        highlights: &[tree_sitter_java::HIGHLIGHTS_QUERY],
        injections: "",
        locals: &[],
        injects: &[],
        kinds: &[],
        definitions: Some(&JAVA),
    },
    Grammar {
        id: GrammarId::Kotlin,
        name: "kotlin",
        language: tree_sitter_kotlin_sg::LANGUAGE,
        highlights: &[
            tree_sitter_kotlin_sg::HIGHLIGHTS_QUERY,
            include_str!("../queries/kotlin/highlights.scm"),
        ],
        injections: "",
        locals: &[],
        injects: &[],
        kinds: &[],
        definitions: Some(&KOTLIN),
    },
    Grammar {
        id: GrammarId::Html,
        name: "html",
        language: tree_sitter_html::LANGUAGE,
        highlights: &[tree_sitter_html::HIGHLIGHTS_QUERY],
        // `<script>` and `<style>` bodies are JavaScript and CSS.
        injections: tree_sitter_html::INJECTIONS_QUERY,
        locals: &[],
        injects: &[GrammarId::JavaScript, GrammarId::Css],
        kinds: &[],
        definitions: None,
    },
    Grammar {
        id: GrammarId::Css,
        name: "css",
        language: tree_sitter_css::LANGUAGE,
        highlights: &[tree_sitter_css::HIGHLIGHTS_QUERY],
        injections: "",
        locals: &[],
        injects: &[],
        // Property names, as against the values they are given.
        kinds: &[("property", TokenKind::Type)],
        definitions: None,
    },
    Grammar {
        id: GrammarId::Markdown,
        name: "markdown",
        language: tree_sitter_md::LANGUAGE,
        highlights: &[tree_sitter_md::HIGHLIGHT_QUERY_BLOCK],
        // The block grammar leaves a paragraph's text to the inline one,
        // for code spans and links. A fence's code is drawn plain between
        // its literal-coloured fences.
        injections: include_str!("../queries/markdown/injections.scm"),
        locals: &[],
        injects: &[GrammarId::MarkdownInline],
        kinds: &[],
        definitions: None,
    },
    Grammar {
        id: GrammarId::MarkdownInline,
        name: "markdown_inline",
        language: tree_sitter_md::INLINE_LANGUAGE,
        highlights: &[tree_sitter_md::HIGHLIGHT_QUERY_INLINE],
        injections: "",
        locals: &[],
        injects: &[],
        kinds: &[],
        definitions: None,
    },
];

/// The capture names the crate colours, and the kind each becomes. A
/// capture takes the entry that shares the most of its dotted parts
/// (`function.method.builtin` is a function); a capture matching none,
/// like `variable`, `operator` or `punctuation`, adds no colour of its own
/// and reads in the colour of what encloses it, so the quotes of a string
/// are the string's. Every configuration recognises the same names in the
/// same order, because a highlight event carries only the name's index and
/// injected text is reported in the host's events.
const NAMES: [(&str, TokenKind); 25] = [
    ("keyword", TokenKind::Keyword),
    ("tag", TokenKind::Keyword),
    // The words of CSS's at-rules.
    ("charset", TokenKind::Keyword),
    ("import", TokenKind::Keyword),
    ("keyframes", TokenKind::Keyword),
    ("media", TokenKind::Keyword),
    ("namespace", TokenKind::Keyword),
    ("supports", TokenKind::Keyword),
    // `self` and `this`.
    ("variable.builtin", TokenKind::Keyword),
    ("string", TokenKind::String),
    ("escape", TokenKind::String),
    ("number", TokenKind::Number),
    ("boolean", TokenKind::Number),
    ("constant", TokenKind::Number),
    ("type", TokenKind::Type),
    ("constructor", TokenKind::Type),
    ("attribute", TokenKind::Type),
    ("function", TokenKind::Function),
    ("comment", TokenKind::Comment),
    // Markdown's headings and literals.
    ("text.title", TokenKind::Keyword),
    ("text.literal", TokenKind::String),
    // Recognised so the grammars above can colour them; plain otherwise.
    ("property", TokenKind::Plain),
    // An interpolation inside a string is code, not the string: its plain
    // capture stops the string's colour reaching in.
    ("embedded", TokenKind::Plain),
    ("none", TokenKind::Plain),
    // An `=` inside a TOML pair, which the grammar captures whole as its
    // key, is not part of the key.
    ("operator", TokenKind::Plain),
];

/// What a capture in `HighlightConfiguration::query` does during single-parse
/// highlighting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CaptureRole {
    /// A syntax highlight capture; `Some(kind)` colours it, `None` is an
    /// unrecognised capture (e.g. `@variable`, `@operator`) which leaves the
    /// enclosing colour intact unless overriding a same-range capture.
    Highlight(Option<TokenKind>),
    LocalScope,
    LocalDef,
    LocalDefValue,
    LocalRef,
    InjectionContent,
    InjectionLanguage,
}

/// A grammar's highlight configuration, and the kind each of its
/// recognised names becomes.
pub(crate) struct Configured {
    pub(crate) config: HighlightConfiguration,
    pub(crate) kinds: Vec<TokenKind>,
    pub(crate) language: tree_sitter::Language,
    pub(crate) has_locals: bool,
    pub(crate) has_injections: bool,
    pub(crate) roles: Vec<CaptureRole>,
    pub(crate) non_local_patterns: Vec<bool>,
    pub(crate) injection_languages: Vec<Option<Box<str>>>,
    pub(crate) injection_include_children: Vec<bool>,
}

/// Resolves a tree-sitter highlight capture name (like `function.method.call`)
/// to its [`TokenKind`] using the longest matching dotted prefix in [`NAMES`],
/// overridden by `own_kinds`.
fn resolve_token_kind(name: &str, own_kinds: &[(&str, TokenKind)]) -> Option<TokenKind> {
    let mut best: Option<(usize, TokenKind)> = None;
    for &(recognized, default_kind) in &NAMES {
        let matches = name == recognized
            || (name.len() > recognized.len()
                && name.starts_with(recognized)
                && name.as_bytes()[recognized.len()] == b'.');
        if matches && best.is_none_or(|(len, _)| recognized.len() > len) {
            let kind = own_kinds
                .iter()
                .find(|(own, _)| *own == recognized)
                .map_or(default_kind, |(_, own)| *own);
            best = Some((recognized.len(), kind));
        }
    }
    best.map(|(_, kind)| kind)
}

impl Grammar {
    /// Compiles the grammar's queries. This is the expensive step (tens of
    /// milliseconds for most grammars, nearer half a second for Swift's),
    /// which is why it runs once per grammar and off the draw thread.
    pub(crate) fn configure(&self) -> Result<Configured, tree_sitter::QueryError> {
        let highlights = without_editor_captures(&self.highlights.concat());
        let locals = self.locals.concat();
        let language: tree_sitter::Language = self.language.into();
        let mut config = HighlightConfiguration::new(
            language.clone(),
            self.name,
            &highlights,
            self.injections,
            &locals,
        )?;
        config.configure(&NAMES.map(|(name, _)| name));
        let kinds = NAMES
            .iter()
            .map(|(name, kind)| {
                self.kinds
                    .iter()
                    .find(|(own, _)| own == name)
                    .map_or(*kind, |(_, own)| *own)
            })
            .collect();
        let roles = config
            .query
            .capture_names()
            .iter()
            .map(|name| match *name {
                "local.scope" => CaptureRole::LocalScope,
                "local.definition" => CaptureRole::LocalDef,
                "local.definition-value" => CaptureRole::LocalDefValue,
                "local.reference" => CaptureRole::LocalRef,
                "injection.content" => CaptureRole::InjectionContent,
                "injection.language" => CaptureRole::InjectionLanguage,
                other => CaptureRole::Highlight(resolve_token_kind(other, self.kinds)),
            })
            .collect();
        let pattern_count = config.query.pattern_count();
        let non_local_patterns = (0..pattern_count)
            .map(|pattern| {
                config
                    .query
                    .property_predicates(pattern)
                    .iter()
                    .any(|(prop, positive)| !positive && &*prop.key == "local")
            })
            .collect();
        let injection_languages = (0..pattern_count)
            .map(|pattern| {
                config
                    .query
                    .property_settings(pattern)
                    .iter()
                    .find(|prop| &*prop.key == "injection.language")
                    .and_then(|prop| prop.value.clone())
            })
            .collect();
        let injection_include_children = (0..pattern_count)
            .map(|pattern| {
                config
                    .query
                    .property_settings(pattern)
                    .iter()
                    .any(|prop| &*prop.key == "injection.include-children")
            })
            .collect();
        Ok(Configured {
            config,
            kinds,
            language,
            has_locals: !self.locals.is_empty(),
            has_injections: !self.injections.is_empty(),
            roles,
            non_local_patterns,
            injection_languages,
            injection_include_children,
        })
    }
}

/// The query without the captures that mean something to an editor and
/// nothing to a highlighter (`@spell` marks text to spellcheck). Such a
/// capture shares a pattern with the one that colours the node, and the
/// last capture on a node decides its colour, so an unrecognised one would
/// leave Swift's comments plain.
fn without_editor_captures(query: &str) -> String {
    let mut out = String::with_capacity(query.len());
    let mut rest = query;
    while let Some(at) = rest.find('@') {
        out.push_str(&rest[..at]);
        let name_len = rest[at + 1..]
            .find(|c: char| !(c.is_alphanumeric() || matches!(c, '.' | '_' | '-')))
            .unwrap_or(rest.len() - at - 1);
        let name = &rest[at + 1..at + 1 + name_len];
        if !matches!(name, "spell" | "nospell") {
            out.push_str(&rest[at..at + 1 + name_len]);
        }
        rest = &rest[at + 1 + name_len..];
    }
    out.push_str(rest);
    out
}

/// The grammar an injection names, among those `host` may hand text to.
pub(crate) fn injected(host: GrammarId, name: &str) -> Option<GrammarId> {
    let host = host.grammar();
    host.injects.iter().copied().find(|id| {
        let grammar = id.grammar();
        grammar.name == name || Language::from_fence(name).and_then(GrammarId::of) == Some(*id)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_is_in_slot_order() {
        for (index, grammar) in GRAMMARS.iter().enumerate() {
            assert_eq!(
                grammar.id.index(),
                index,
                "{} is out of place",
                grammar.name
            );
        }
    }

    #[test]
    fn every_grammar_compiles_its_queries() {
        for grammar in &GRAMMARS {
            if let Err(error) = grammar.configure() {
                panic!("{}: {error}", grammar.name);
            }
        }
    }

    #[test]
    fn editor_captures_are_dropped_and_others_kept() {
        assert_eq!(
            without_editor_captures("(comment) @comment @spell\n(x) @nospell @string.special"),
            "(comment) @comment \n(x)  @string.special"
        );
    }

    #[test]
    fn injections_name_the_grammars_they_reach() {
        assert_eq!(
            injected(GrammarId::Html, "javascript"),
            Some(GrammarId::JavaScript)
        );
        assert_eq!(injected(GrammarId::Html, "css"), Some(GrammarId::Css));
        assert_eq!(injected(GrammarId::Rust, "rust"), Some(GrammarId::Rust));
        assert_eq!(
            injected(GrammarId::Markdown, "markdown_inline"),
            Some(GrammarId::MarkdownInline)
        );
        assert_eq!(injected(GrammarId::Markdown, "yaml"), None);
        assert_eq!(injected(GrammarId::Python, "python"), None);
    }
}
