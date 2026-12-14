//! What a word of code is: a keyword, a type, a call, and for the names
//! that are none of those, whether they are parameters, fields, modules or
//! plain variables.
//!
//! There is no parser behind this. A word is told by its spelling, by the
//! tokens either side of it, and by being inside a signature, an attribute
//! or a `use` list ([`Region`], which carries over the line). Where that
//! cannot tell, such as a parameter used in its function's body, the name is
//! a variable.

use super::code::{CodeSpec, is_ident_cont, is_ident_start, scan_balanced_group};
use super::{LineState, next_char, punctuation};
use crate::{Language, TokenKind};

/// How far ahead on a line to look for the end of a parameter list. Past it
/// the names are variables; without a bound a minified file would be scanned
/// to its end from every bracket.
const LOOK_AHEAD: usize = 256;

/// How a language writes a signature's parameters.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Params {
    /// There are none, or nothing tells them.
    None,
    /// `name: Type`, or only `name`.
    Named,
    /// `name Type` (Go).
    Spaced,
    /// `Type name` (C, Java, C#). A call and a declaration open alike, and
    /// are told apart by the type.
    Typed,
    /// `Type $name` (PHP).
    Dollar,
}

struct NameRules {
    receivers: &'static [&'static str],
    params: Params,
    /// Keywords other than a function's whose `(` opens a signature.
    param_keywords: &'static [&'static str],
    /// `class Name(` opens a signature.
    type_params: bool,
    /// `x => …`, `(a, b) -> …`
    arrows: bool,
    /// Keywords after which names are modules, to the end of the statement.
    module_keywords: &'static [&'static str],
    /// After which a module may be spelled like a type.
    module_pascal: bool,
    /// Keywords that bind a variable, whose `name:` is no field.
    binding_keywords: &'static [&'static str],
    /// `name:` is a field or key.
    keys: bool,
    /// …however it is spelled: `Name:`, and `type:` though it is a keyword.
    any_key: bool,
    /// `f(name = …)` names an argument.
    named_args: bool,
    /// `name = …` sets a field.
    assigned_keys: bool,
    /// Keywords that are ordinary names in a name's place: `get(key)`,
    /// `data.size`.
    soft_keywords: &'static [&'static str],
    /// What a name is when nothing tells.
    other: TokenKind,
}

impl NameRules {
    const NONE: Self = Self {
        receivers: &[],
        params: Params::None,
        param_keywords: &[],
        type_params: false,
        arrows: false,
        module_keywords: &[],
        module_pascal: false,
        binding_keywords: &[],
        keys: false,
        any_key: false,
        named_args: false,
        assigned_keys: false,
        soft_keywords: &[],
        other: TokenKind::Variable,
    };
}

fn rules_for(lang: Language) -> &'static NameRules {
    const NONE: NameRules = NameRules::NONE;
    const SCRIPT: NameRules = NameRules {
        receivers: &["super", "this"],
        params: Params::Named,
        param_keywords: &["constructor"],
        arrows: true,
        binding_keywords: &["const", "let", "var"],
        keys: true,
        any_key: true,
        soft_keywords: &[
            "abstract",
            "as",
            "declare",
            "from",
            "get",
            "infer",
            "is",
            "module",
            "namespace",
            "of",
            "package",
            "set",
            "type",
        ],
        ..NONE
    };
    const C: NameRules = NameRules {
        receivers: &["this"],
        params: Params::Typed,
        module_keywords: &["namespace"],
        ..NONE
    };
    match lang {
        Language::Rust => &NameRules {
            receivers: &["self"],
            params: Params::Named,
            module_keywords: &["mod"],
            binding_keywords: &["const", "let", "static"],
            keys: true,
            ..NONE
        },
        Language::Swift => &NameRules {
            receivers: &["self", "super"],
            params: Params::Named,
            param_keywords: &["init", "subscript"],
            module_keywords: &["import"],
            module_pascal: true,
            binding_keywords: &["let", "var"],
            keys: true,
            any_key: true,
            soft_keywords: &[
                "any", "get", "open", "optional", "package", "prefix", "set", "some",
            ],
            ..NONE
        },
        Language::TypeScript | Language::Tsx | Language::JavaScript => &SCRIPT,
        Language::Python => &NameRules {
            receivers: &["cls", "self"],
            params: Params::Named,
            module_keywords: &["from", "import"],
            named_args: true,
            soft_keywords: &["match", "type"],
            ..NONE
        },
        Language::Go => &NameRules {
            params: Params::Spaced,
            module_keywords: &["package"],
            keys: true,
            any_key: true,
            ..NONE
        },
        Language::C | Language::Cpp => &C,
        Language::Java => &NameRules {
            receivers: &["super", "this"],
            params: Params::Typed,
            arrows: true,
            module_keywords: &["import", "package"],
            ..NONE
        },
        Language::CSharp => &NameRules {
            receivers: &["base", "this"],
            params: Params::Typed,
            arrows: true,
            module_keywords: &["namespace", "using"],
            module_pascal: true,
            keys: true,
            ..NONE
        },
        Language::Kotlin => &NameRules {
            receivers: &["super", "this"],
            params: Params::Named,
            param_keywords: &["constructor"],
            type_params: true,
            arrows: true,
            module_keywords: &["import", "package"],
            binding_keywords: &["val", "var"],
            named_args: true,
            soft_keywords: &[
                "actual",
                "annotation",
                "data",
                "expect",
                "get",
                "inner",
                "open",
                "operator",
                "out",
                "set",
                "value",
            ],
            keys: true,
            ..NONE
        },
        Language::Scala => &NameRules {
            receivers: &["super", "this"],
            params: Params::Named,
            type_params: true,
            arrows: true,
            module_keywords: &["import", "package"],
            binding_keywords: &["val", "var"],
            named_args: true,
            keys: true,
            ..NONE
        },
        Language::Ruby => &NameRules {
            receivers: &["self", "super"],
            params: Params::Named,
            keys: true,
            ..NONE
        },
        Language::Php => &NameRules {
            receivers: &["$this", "parent", "self"],
            params: Params::Dollar,
            keys: true,
            ..NONE
        },
        Language::Lua => &NameRules {
            receivers: &["self"],
            params: Params::Named,
            ..NONE
        },
        Language::Zig => &NameRules {
            params: Params::Named,
            binding_keywords: &["const", "var"],
            keys: true,
            ..NONE
        },
        Language::Elixir => &NameRules {
            params: Params::Named,
            arrows: true,
            keys: true,
            ..NONE
        },
        Language::Protobuf => &NameRules {
            module_keywords: &["package"],
            assigned_keys: true,
            ..NONE
        },
        Language::GraphQL => &NameRules {
            keys: true,
            other: TokenKind::Property,
            ..NONE
        },
        Language::Hcl | Language::Nix => &NameRules {
            assigned_keys: true,
            ..NONE
        },
        _ => &NONE,
    }
}

/// A bracketed stretch whose names mean something of their own, which may
/// run over many lines.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum RegionKind {
    /// A function's parameters, or for a [`Params::Typed`] language any
    /// call's arguments.
    Signature = 0,
    /// Rust's `#[…]`.
    Attribute = 1,
    /// Rust's `use …;`.
    Use = 2,
}

#[derive(Clone, Copy)]
pub(super) struct Region {
    kind: RegionKind,
    /// Brackets of any sort open inside it.
    depth: u8,
}

impl Region {
    pub(super) const ATTRIBUTE: Self = Self {
        kind: RegionKind::Attribute,
        depth: 0,
    };
}

/// What the line so far says about its next word.
pub(super) struct Names<'a> {
    line: &'a str,
    lang: Language,
    spec: &'static CodeSpec,
    rules: &'static NameRules,
    region: Option<Region>,
    /// The next name in a signature is a parameter's, or in an attribute
    /// the attribute's own; after it come types and values.
    naming: bool,
    /// Where a parameter list found by looking ahead ends.
    params_until: usize,
    /// A function's keyword came, and its `(` has not.
    signature_next: bool,
    fn_next: bool,
    type_next: bool,
    module: bool,
    binding: bool,
    new: bool,
    case: bool,
    /// A statement whose condition runs up to its `{`.
    control: bool,
    parens: u32,
    angles: u32,
    /// The last word, since a `,` or an opening bracket.
    last_word: Option<TokenKind>,
    /// No word has come on the line.
    first: bool,
    /// What stands before the `a.b.c` the next word may continue.
    chain_prev: u8,
    /// Where Go writes only types: after a field's name, and between a
    /// signature and its body.
    type_place: bool,
}

/// The bytes that end what stands before a token: the last one that is not
/// space, and the one before that.
#[derive(Clone, Copy)]
pub(super) struct Before(pub(super) u8, pub(super) u8);

impl<'a> Names<'a> {
    pub(super) fn new(
        line: &'a str,
        lang: Language,
        spec: &'static CodeSpec,
        state: LineState,
    ) -> Self {
        let payload = state.payload();
        let region = (state.mode() == LineState::REGION).then_some(Region {
            kind: match payload & 3 {
                0 => RegionKind::Signature,
                1 => RegionKind::Attribute,
                _ => RegionKind::Use,
            },
            depth: (payload >> 3) as u8,
        });
        Self {
            line,
            lang,
            spec,
            rules: rules_for(lang),
            naming: region.is_some() && payload & 4 != 0,
            region,
            params_until: 0,
            signature_next: false,
            fn_next: false,
            type_next: false,
            module: false,
            binding: false,
            new: false,
            case: false,
            control: false,
            parens: 0,
            angles: 0,
            last_word: None,
            first: true,
            chain_prev: 0,
            type_place: false,
        }
    }

    /// The state to carry into the next line.
    pub(super) fn state(&self) -> LineState {
        self.region.map_or_else(LineState::default, |region| {
            LineState::new(
                LineState::REGION,
                region.kind as u64 | u64::from(self.naming) << 2 | u64::from(region.depth) << 3,
            )
        })
    }

    pub(super) fn enter(&mut self, region: Region) {
        self.region = Some(region);
        self.naming = true;
    }

    /// The state of a line that is only a [`Region`]'s start.
    pub(super) fn entering(region: Region) -> LineState {
        LineState::new(
            LineState::REGION,
            region.kind as u64 | 4 | u64::from(region.depth) << 3,
        )
    }

    /// A string, number or other literal.
    pub(super) fn literal(&mut self) {
        self.after_word(None);
    }

    fn after_word(&mut self, kind: Option<TokenKind>) {
        self.fn_next = false;
        self.type_next = false;
        self.binding = false;
        self.new = false;
        self.case = false;
        self.first = false;
        self.last_word = kind;
    }

    fn region_is(&self, kind: RegionKind) -> bool {
        self.region.is_some_and(|region| region.kind == kind)
    }

    /// The word at `start..end`, which is not only digits.
    pub(super) fn word(&mut self, start: usize, end: usize, before: Before) -> TokenKind {
        let word = &self.line[start..end];
        let member = self.is_member(before);
        if !member {
            self.chain_prev = before.0;
        }
        let kind = self.classify(word, start, end, before, member);
        if kind == TokenKind::Keyword {
            self.after_keyword(word, end, member);
        } else {
            let signature = self.type_next
                && self.rules.type_params
                && self.line[end..].trim_start().starts_with(['(', '<']);
            self.signature_next |= signature;
            self.after_word(Some(kind));
        }
        kind
    }

    fn is_member(&self, Before(last, prior): Before) -> bool {
        match last {
            b'.' => prior != b'.' && self.lang != Language::Php,
            b'>' => {
                prior == b'-' && matches!(self.lang, Language::C | Language::Cpp | Language::Php)
            }
            _ => false,
        }
    }

    fn after_keyword(&mut self, word: &str, end: usize, member: bool) {
        let lower;
        let word = if self.spec.case_insensitive {
            lower = word.to_ascii_lowercase();
            lower.as_str()
        } else {
            word
        };
        let first = self.first;
        let (bound, module) = (self.binding, self.module);
        self.after_word(None);
        self.type_next = self.spec.type_after_kw.contains(&word);
        self.fn_next = self.spec.fn_after_kw.contains(&word);
        self.signature_next |= !member
            && (self.fn_next
                || (self.rules.param_keywords.contains(&word)
                    && self.line[end..].starts_with(['(', '?', '<'])));
        self.binding = self.rules.binding_keywords.contains(&word) || (bound && word == "mut");
        self.new = word == "new";
        self.case = word == "case";
        self.control |= matches!(
            word,
            "catch" | "for" | "guard" | "if" | "switch" | "when" | "while"
        );
        self.module = if self.rules.module_keywords.contains(&word) {
            // Python's `from a import b` names a module only before the
            // `import`, and `yield from` names none.
            self.lang != Language::Python || (first && !module)
        } else {
            module && matches!(word, "as" | "static")
        };
        if self.lang == Language::Rust && word == "use" && self.region.is_none() {
            self.region = Some(Region {
                kind: RegionKind::Use,
                depth: 0,
            });
        }
        if word == "lambda"
            && self.lang == Language::Python
            && let Some(colon) = self.line[end..].find(':')
        {
            self.look_ahead_to(end + colon);
        }
    }

    fn look_ahead_to(&mut self, end: usize) {
        self.params_until = end;
        self.naming = true;
    }

    fn classify(
        &mut self,
        word: &str,
        start: usize,
        end: usize,
        before: Before,
        member: bool,
    ) -> TokenKind {
        let rest = &self.line[end..];
        let after = rest.trim_start();
        let next = after.as_bytes().first().copied().unwrap_or(0);
        let path_next = after.starts_with("::");
        let call =
            next == b'(' || (path_next && after.starts_with("::<")) || self.generic_call(rest);
        let pascal = self.spec.pascal_types && is_pascal_case(word);
        let is_param = start < self.params_until
            || (self.region_is(RegionKind::Signature) && self.rules.params != Params::Typed);

        if self.region_is(RegionKind::Attribute) && self.naming {
            if path_next {
                return TokenKind::Module;
            }
            self.naming = false;
            return TokenKind::Attribute;
        }
        if self.fn_next
            // Kotlin's `fun Store?.open` names its receiver first.
            && next != b'.'
            && !after.starts_with("?.")
            && !(self.lang == Language::Kotlin && word == "interface")
            && !matches!(word, "self" | "Self")
        {
            return TokenKind::Function;
        }
        // A keyword's word is an ordinary name after a dot, but for these.
        if member
            && !matches!(
                word,
                "await" | "class" | "init" | "new" | "self" | "super" | "this"
            )
        {
            return self.member(word, after, next, call, pascal);
        }
        if self.rules.receivers.contains(&word) && !self.module {
            return TokenKind::Receiver;
        }
        if is_param && self.naming && self.names_param(word, after, next, pascal, call) {
            if self.rules.params == Params::Spaced {
                self.naming = false;
            }
            return TokenKind::Parameter;
        }
        // `name:` and TypeScript's `name?:`, and no `a ? b : c` or `a::b`.
        let key = self.rules.keys
            && !self.binding
            && !self.case
            && (rest.starts_with(':') || (self.rules.any_key && rest.starts_with("?:")))
            && !path_next;
        if key
            && self.rules.any_key
            && !(pascal && self.lang == Language::Swift)
            && !self.type_next
            && word != "default"
            && !self.region_is(RegionKind::Signature)
        {
            return self.labelled();
        }
        if let Some(kind) = self.listed(word, call, next) {
            return kind;
        }
        if self.module || self.region_is(RegionKind::Use) {
            return if pascal && !self.rules.module_pascal {
                TokenKind::Type
            } else if self.spec.screaming_constants && is_screaming_constant(word) {
                TokenKind::Constant
            } else {
                TokenKind::Module
            };
        }
        if self.lang == Language::Go && self.is_go_field(rest) {
            self.type_place = true;
            return TokenKind::Property;
        }
        if self.type_next {
            return TokenKind::Type;
        }
        if path_next && !call && !matches!(self.lang, Language::Java | Language::Kotlin) {
            return if pascal {
                TokenKind::Type
            } else {
                TokenKind::Module
            };
        }
        if key && !pascal {
            return self.labelled();
        }
        if self.lang == Language::Python && self.is_python_field(start, rest) {
            return TokenKind::Property;
        }
        if self.is_typed_param(next, before) {
            return TokenKind::Parameter;
        }
        if call {
            // What is called and spelled like a type is its constructor, in
            // the languages that hold to it.
            let constructs = matches!(
                self.lang,
                Language::Rust | Language::Python | Language::Swift
            );
            return if self.new || (constructs && pascal) {
                TokenKind::Type
            } else {
                TokenKind::Function
            };
        }
        if self.is_named_arg(start, rest, after, before) {
            return TokenKind::Parameter;
        }
        if self.spec.screaming_constants && is_screaming_constant(word) {
            return TokenKind::Constant;
        }
        if self.binding && self.is_script() && self.binds_function(end) {
            return TokenKind::Function;
        }
        if self.is_declared(next, before) {
            return TokenKind::Property;
        }
        if pascal {
            return TokenKind::Type;
        }
        if matches!(self.lang, Language::C | Language::Cpp)
            && word.len() > 2
            && word.ends_with("_t")
        {
            return TokenKind::Type;
        }
        if before.0 == b':' && before.1 == b':' {
            // `std::string` is a type; `str::trim` is a function.
            return if self.lang == Language::Cpp {
                TokenKind::Type
            } else {
                TokenKind::Function
            };
        }
        if self.region_is(RegionKind::Attribute) {
            return TokenKind::Property;
        }
        if self.rules.assigned_keys && next == b'=' && !after.starts_with("==") {
            return TokenKind::Property;
        }
        if matches!(self.lang, Language::Swift | Language::Kotlin) && next == b'{' && !self.control
        {
            return TokenKind::Function;
        }
        if self.lang == Language::Go && next == b'.' && self.takes_type() {
            return TokenKind::Module;
        }
        if matches!(self.lang, Language::Ruby | Language::Elixir) && self.is_command(rest) {
            return TokenKind::Function;
        }
        if self.rules.arrows && (after.starts_with("=>") || after.starts_with("->")) {
            return TokenKind::Parameter;
        }
        self.rules.other
    }

    /// What `name:` names.
    fn labelled(&self) -> TokenKind {
        match self.lang {
            Language::Swift | Language::CSharp => TokenKind::Parameter,
            _ => TokenKind::Property,
        }
    }

    /// `name: Type` on a line of its own below another, as in a class.
    fn is_python_field(&self, start: usize, rest: &str) -> bool {
        start > 0
            && self.line[..start].trim().is_empty()
            && self.region.is_none()
            && rest.starts_with(": ")
    }

    fn is_script(&self) -> bool {
        matches!(
            self.lang,
            Language::TypeScript | Language::Tsx | Language::JavaScript
        )
    }

    /// A word the language's own tables hold.
    fn listed(&self, word: &str, call: bool, next: u8) -> Option<TokenKind> {
        // Kotlin's `init { … }`; `init` elsewhere is a name.
        if self.lang == Language::Kotlin && word == "init" {
            return (next == b'{').then_some(TokenKind::Keyword);
        }
        let lower;
        let word = if self.spec.case_insensitive {
            lower = word.to_ascii_lowercase();
            lower.as_str()
        } else {
            word
        };
        // Nothing a keyword goes before starts with these.
        let soft = (next == 0 || (next != b':' && next.is_ascii_punctuation()))
            && !matches!(
                next,
                b'{' | b'}' | b'"' | b'\'' | b'`' | b'@' | b'_' | b'$' | b'#'
            )
            && self.rules.soft_keywords.contains(&word);
        if !soft && self.spec.keywords.has(word) {
            // TypeScript's `void` is an operator and, far more often, a type.
            let void_type =
                matches!(self.lang, Language::TypeScript | Language::Tsx) && word == "void";
            return Some(if void_type && !call {
                TokenKind::Type
            } else {
                TokenKind::Keyword
            });
        }
        if self.spec.constants.has(word) {
            return Some(TokenKind::Constant);
        }
        if self.spec.types.has(word) && (!call || self.spec.case_insensitive) {
            return Some(TokenKind::Type);
        }
        None
    }

    fn member(&self, word: &str, after: &str, next: u8, call: bool, pascal: bool) -> TokenKind {
        if self.module || self.region_is(RegionKind::Use) {
            return if pascal && !self.rules.module_pascal {
                TokenKind::Type
            } else {
                TokenKind::Module
            };
        }
        // `items.map { … }`, where no condition ends at the `{`.
        let closure = match self.lang {
            Language::Swift | Language::Kotlin => next == b'{' && !self.control,
            Language::Ruby => after == "do" || after.starts_with("do ") || next == b'{',
            _ => false,
        };
        if call || closure {
            return TokenKind::Function;
        }
        if self.spec.screaming_constants && is_screaming_constant(word) {
            return TokenKind::Constant;
        }
        // Go and C# spell a field and a type alike, so a place that only
        // takes a type tells them apart.
        let is_type = pascal
            && match self.lang {
                Language::Go => next == b'{' || self.takes_type(),
                Language::CSharp => is_ident_start(next),
                _ => true,
            };
        if is_type {
            TokenKind::Type
        } else {
            TokenKind::Property
        }
    }

    fn names_param(&self, word: &str, after: &str, next: u8, pascal: bool, call: bool) -> bool {
        // `context.Context`, and not `opts ...Option`.
        let package = after.starts_with('.') && !after.starts_with("..");
        match self.rules.params {
            Params::None => false,
            Params::Dollar => word.starts_with('$'),
            Params::Spaced => !pascal && !package && !self.spec.types.has(word),
            Params::Typed => !pascal && !is_ident_start(next) && !self.spec.types.has(word),
            Params::Named => {
                let name = !self.spec.keywords.has(word) && !self.spec.constants.has(word);
                !pascal
                    && !call
                    && (name || (self.is_script() && matches!(next, b',' | b')' | b':')))
            }
        }
    }

    /// Where Go writes a type and not a value.
    fn takes_type(&self) -> bool {
        self.type_place
            || matches!(self.chain_prev, b'*' | b']' | b'&')
            || (self.region_is(RegionKind::Signature) && !self.naming)
    }

    /// Go's `Body io.Reader`: no statement puts a name after a name.
    fn is_go_field(&self, rest: &str) -> bool {
        let b = rest.as_bytes();
        self.first
            && self.region.is_none()
            && b.first() == Some(&b' ')
            && rest
                .trim_start()
                .starts_with(|c: char| c.is_ascii_alphabetic() || matches!(c, '_' | '*' | '['))
    }

    /// Ruby's `puts "x"`: a call with no brackets.
    fn is_command(&self, rest: &str) -> bool {
        let Some(rest) = rest.strip_prefix(' ') else {
            return false;
        };
        self.first
            && rest.starts_with(|c: char| {
                c.is_ascii_alphanumeric() || matches!(c, '"' | '\'' | ':' | '@' | '_' | '%')
            })
            && !["and ", "do", "if ", "in ", "or ", "unless ", "when "]
                .iter()
                .any(|word| rest.starts_with(word))
    }

    /// C#'s `string Name { get; }`, spelled like a type.
    fn is_declared(&self, next: u8, Before(last, _): Before) -> bool {
        self.lang == Language::CSharp
            && self.last_word == Some(TokenKind::Type)
            && matches!(next, b'{' | b'=' | b';')
            && (is_ident_cont(last) || matches!(last, b'>' | b']' | b'?'))
    }

    fn is_typed_param(&self, next: u8, Before(last, _): Before) -> bool {
        self.rules.params == Params::Typed
            && matches!(next, b',' | b')' | b'=' | b'[' | 0)
            && self
                .region
                .is_some_and(|region| region.kind == RegionKind::Signature && region.depth == 1)
            && match self.last_word {
                Some(TokenKind::Type) => {
                    is_ident_cont(last) || matches!(last, b'>' | b']' | b'*' | b'&' | b'?' | b'.')
                }
                Some(_) => is_ident_cont(last),
                None => false,
            }
    }

    /// `f(name=1)`, and alone on its line inside a call's brackets.
    fn is_named_arg(&self, start: usize, rest: &str, after: &str, before: Before) -> bool {
        self.rules.named_args
            && after.starts_with('=')
            && !after.starts_with("==")
            && ((self.parens > 0 && matches!(before.0, b'(' | b','))
                || (self.lang == Language::Python
                    && start > 0
                    && before.0 == 0
                    && rest.starts_with('=')))
    }

    /// `name<T>(`, in the languages that call so.
    fn generic_call(&self, rest: &str) -> bool {
        if !rest.starts_with('<')
            || !matches!(
                self.lang,
                Language::TypeScript
                    | Language::Tsx
                    | Language::Cpp
                    | Language::CSharp
                    | Language::Kotlin
                    | Language::Swift
            )
        {
            return false;
        }
        let mut depth = 0u32;
        for (at, c) in rest.bytes().take(LOOK_AHEAD).enumerate() {
            match c {
                b'<' => depth += 1,
                b'>' => {
                    depth -= 1;
                    if depth == 0 {
                        return rest.as_bytes().get(at + 1) == Some(&b'(');
                    }
                }
                b';' | b'(' | b')' | b'=' | b'&' | b'+' => return false,
                _ => {}
            }
        }
        false
    }

    /// `const name = (a, b) => …` and `const name = function …`.
    fn binds_function(&self, end: usize) -> bool {
        let Some(value) = self.line[end..].trim_start().strip_prefix('=') else {
            return false;
        };
        let value = value.trim_start();
        let value = value.strip_prefix("async").map_or(value, str::trim_start);
        if value.starts_with("function") {
            return true;
        }
        let at = self.line.len() - value.len();
        if value.starts_with('(') {
            return self.arrow_params(at).is_some();
        }
        let name = value.bytes().take_while(|&c| is_ident_cont(c)).count();
        name > 0 && value[name..].trim_start().starts_with("=>")
    }

    /// The `)` of the parameters that open at `open`, when an arrow follows
    /// them.
    fn arrow_params(&self, open: usize) -> Option<usize> {
        let (close, rest) = self.matching(open)?;
        let typed = self.is_script()
            && rest.starts_with(':')
            && rest
                .find("=>")
                .is_some_and(|arrow| !rest[..arrow].contains([';', ',', '{', '?']));
        (rest.starts_with("=>") || rest.starts_with("->") || typed).then_some(close)
    }

    /// The end of the group that opens at `open`, and what follows it.
    fn matching(&self, open: usize) -> Option<(usize, &'a str)> {
        let mut limit = (open + LOOK_AHEAD).min(self.line.len());
        while !self.line.is_char_boundary(limit) {
            limit -= 1;
        }
        let (close, closed) = scan_balanced_group(&self.line[..limit], open, b'(', b')');
        closed.then(|| (close, self.line[close..].trim_start()))
    }

    /// The end of a closure's parameters after the `{` before `from`:
    /// Swift's `a, b in`, Kotlin's `a, b ->`.
    fn brace_params(&self, from: usize) -> Option<usize> {
        let rest = &self.line[from..];
        let b = rest.as_bytes();
        if rest.trim_start().starts_with("for ") {
            return None;
        }
        for at in 0..b.len().min(LOOK_AHEAD) {
            let ends = match self.lang {
                Language::Swift => {
                    at > 0
                        && b[at..].starts_with(b"in")
                        && b[at - 1] == b' '
                        && b.get(at + 2).is_none_or(|&c| c == b' ')
                }
                Language::Kotlin => b[at..].starts_with(b"->"),
                _ => return None,
            };
            if ends {
                return Some(from + at);
            }
            let in_params = is_ident_cont(b[at])
                || matches!(
                    b[at],
                    b' ' | b',' | b':' | b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'?' | b'.'
                );
            if !in_params {
                return None;
            }
        }
        None
    }

    /// The punctuation character at `at`.
    pub(super) fn punctuation(&mut self, at: usize, before: Before) -> TokenKind {
        let b = self.line.as_bytes();
        let (c, next) = (b[at], b.get(at + 1).copied().unwrap_or(0));
        match c {
            b'(' => {
                self.parens += 1;
                self.open_paren(at, before);
            }
            b')' => self.parens = self.parens.saturating_sub(1),
            b'{' => {
                if self.region.is_none() {
                    self.signature_next = false;
                }
                self.type_place = false;
                if let Some(end) = self.brace_params(at + 1) {
                    self.look_ahead_to(end);
                }
            }
            b'|' => self.pipe(at, next, before),
            _ => {}
        }
        self.count_region(c);
        self.follow(c, at, next, before);

        match c {
            // `<` and `>` are brackets around types: `Vec<T>`, `fun <T>`.
            b'<' if self.opens_generics(at, next, before) => {
                self.angles += 1;
                TokenKind::Punctuation
            }
            b'>' if self.angles > 0 && !matches!(before.0, b'-' | b'=') => {
                self.angles -= 1;
                TokenKind::Punctuation
            }
            b'.' if next == b'.' || (at > 0 && b[at - 1] == b'.') => TokenKind::Operator,
            b'@' if at > 0 && b[at - 1] == b'@' => TokenKind::Plain,
            c => punctuation(c),
        }
    }

    fn open_paren(&mut self, at: usize, before: Before) {
        if self.rules.params == Params::Typed {
            if is_ident_cont(before.0)
                && matches!(self.last_word, Some(TokenKind::Function | TokenKind::Type))
            {
                // The count that follows makes it one deep.
                self.region = Some(Region {
                    kind: RegionKind::Signature,
                    depth: 0,
                });
                return;
            }
        } else if self.signature_next && self.angles == 0 && self.region.is_none() {
            self.region = Some(Region {
                kind: RegionKind::Signature,
                depth: 0,
            });
            self.naming = true;
            // Go's receiver comes before the name, and its results after.
            self.signature_next = self.lang == Language::Go;
            return;
        }
        if !self.rules.arrows || self.region_is(RegionKind::Signature) && self.naming {
            return;
        }
        if !is_ident_cont(before.0) || self.last_word.is_none() {
            if let Some(end) = self.arrow_params(at) {
                self.look_ahead_to(end);
            }
        } else if self.is_script()
            && self.last_word == Some(TokenKind::Function)
            && let Some((end, rest)) = self.matching(at)
            && (rest.starts_with('{') || (rest.starts_with(':') && rest.ends_with('{')))
        {
            // A method has no keyword; its body tells it from a call.
            self.look_ahead_to(end);
        }
    }

    /// `|a, b|` around a closure's parameters.
    fn pipe(&mut self, at: usize, next: u8, before: Before) {
        if at == self.params_until {
            self.params_until = 0;
            return;
        }
        let opens = match self.lang {
            Language::Rust => {
                matches!(
                    before.0,
                    b'(' | b',' | b'=' | b'{' | b';' | b'[' | b'>' | b':'
                ) || (is_ident_cont(before.0) && self.last_word.is_none())
            }
            Language::Ruby => before.0 == b'{' || self.last_word.is_none(),
            Language::Zig => before.0 == b')',
            _ => false,
        };
        if opens
            && next != b'|'
            && let Some(close) = self.line.as_bytes()[at + 1..]
                .iter()
                .take(LOOK_AHEAD)
                .position(|&c| c == b'|')
        {
            self.look_ahead_to(at + 1 + close);
        }
    }

    fn count_region(&mut self, c: u8) {
        let Some(region) = &mut self.region else {
            return;
        };
        match c {
            b'(' | b'[' | b'{' => region.depth = region.depth.saturating_add(1),
            b')' | b']' | b'}' => {
                region.depth = region.depth.saturating_sub(1);
                if region.depth == 0 && region.kind != RegionKind::Use {
                    self.type_place =
                        region.kind == RegionKind::Signature && self.lang == Language::Go;
                    self.region = None;
                }
            }
            b';' if region.depth <= 1 => self.region = None,
            _ => {}
        }
    }

    /// What a separator or an operator says about the word after it.
    fn follow(&mut self, c: u8, at: usize, next: u8, before: Before) {
        let shallow = at < self.params_until
            || self
                .region
                .is_some_and(|region| region.kind == RegionKind::Signature && region.depth == 1);
        match c {
            b',' if shallow && self.angles == 0 => self.naming = true,
            b':' if shallow && next != b':' && before.0 != b':' => self.naming = false,
            b'=' if shallow => self.naming = false,
            _ => {}
        }
        match c {
            b';' => {
                self.module = false;
                self.fn_next = false;
                self.type_next = false;
            }
            b'(' | b'[' | b'{' | b',' | b'?' | b'=' | b'!' | b'&' | b'|' | b'>' => {
                self.fn_next = false;
                self.type_next = false;
                if matches!(c, b'=' | b'{' | b'(') {
                    self.module = false;
                }
            }
            b':' | b'*' => {}
            _ => self.fn_next = false,
        }
        if matches!(c, b',' | b'(' | b'{' | b';' | b'=') {
            self.last_word = None;
        }
        self.binding = false;
        self.new = false;
        self.case = false;
    }

    fn opens_generics(&self, at: usize, next: u8, Before(last, prior): Before) -> bool {
        let adjacent = at > 0 && self.line.as_bytes()[at - 1] == last;
        let after_name = adjacent && (is_ident_cont(last) || (last == b':' && prior == b':'));
        let after_keyword = self.signature_next || self.line[..at].ends_with("template ");
        !matches!(next, b' ' | b'=' | b'<' | b'-' | 0)
            && (after_name || after_keyword)
            && !matches!(self.lang, Language::Go | Language::Python | Language::C)
    }
}

fn is_pascal_case(word: &str) -> bool {
    let b = word.as_bytes();
    if b.is_empty() || !b[0].is_ascii_uppercase() {
        return false;
    }
    // Single uppercase letter (`T`, `A`, `B`, `C`) or mixed case (`Store`, `PathBuf`, `IO`)
    b.len() <= 2 || b.iter().any(u8::is_ascii_lowercase)
}

fn is_screaming_constant(word: &str) -> bool {
    let b = word.as_bytes();
    (b.len() >= 3 || (b.len() == 2 && b.contains(&b'_')))
        && b.iter().any(u8::is_ascii_uppercase)
        && b.iter()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || *c == b'_')
}

/// Where the word that starts at `start` ends: letters of any script,
/// digits and `_`, and `$` where the language has it in names.
pub(super) fn word_end(line: &str, start: usize, dollar: bool) -> usize {
    let b = line.as_bytes();
    let mut i = start;
    while i < b.len() {
        let c = b[i];
        if is_ident_cont(c) || (c == b'$' && (dollar || i == start)) {
            i += 1;
        } else if c >= 0x80 && line[i..].starts_with(char::is_alphanumeric) {
            i = next_char(line, i);
        } else {
            break;
        }
    }
    i
}
