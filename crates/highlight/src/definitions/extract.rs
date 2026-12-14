//! Token-based definition extractors operating directly on `(code, &HighlightedLines)`.
//!
//! Because `HighlightedLines` has already separated comments and strings from
//! code, these extractors never re-lex strings, raw strings, nested comments,
//! or heredocs.

use crate::definitions::{Definition, DefinitionKind, Definitions, LineRange};
use crate::{HighlightedLines, Language, TokenKind};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum TokKind {
    Word,
    String,
    Number,
    Punct,
}

#[derive(Clone, Copy, Debug)]
struct Tok {
    line: u32,
    start: u32,
    end: u32,
    kind: TokKind,
}

impl Tok {
    #[inline]
    fn text(self, code: &str) -> &str {
        &code[self.start as usize..self.end as usize]
    }

    #[inline]
    fn is(self, code: &str, s: &str) -> bool {
        self.text(code) == s
    }

    #[inline]
    fn is_punct(self, code: &str, ch: u8) -> bool {
        self.kind == TokKind::Punct
            && self.end - self.start == 1
            && code.as_bytes()[self.start as usize] == ch
    }
}

#[derive(Clone, Copy, Default)]
struct LineMeta {
    start_byte: u32,
    end_byte: u32,
    indent: u32,
    is_blank: bool,
    is_standalone_comment: bool,
    is_inner_rust_comment: bool,
    is_attr_line: bool,
    is_string_cont: bool,
}

struct RawDef {
    kind: DefinitionKind,
    name: String,
    label: String,
    start_line: u32,
    end_line: u32,
    start_byte: u32,
    end_byte: u32,
    name_at: u32,
    order: u32,
}

struct Stream<'a> {
    code: &'a str,
    toks: Vec<Tok>,
    lines: Vec<LineMeta>, // 0-indexed (line 1 is lines[0])
}

impl<'a> Stream<'a> {
    fn build(code: &'a str, lang: Language, hl: &HighlightedLines) -> Self {
        let mut toks: Vec<Tok> = Vec::with_capacity(hl.all_spans().len());
        let mut lines = Vec::with_capacity(hl.len());

        let mut offset = 0usize;
        let bytes = code.as_bytes();
        let mut py_triple: Option<u8> = None;

        for (line_idx, line_str) in code.lines().enumerate() {
            let line_num = (line_idx + 1) as u32;
            let is_string_cont = py_triple.is_some();
            let line_start = offset;
            let line_end = line_start + line_str.len();
            // Advance offset past line + \r\n or \n
            offset = line_end;
            if offset < bytes.len() && bytes[offset] == b'\r' {
                offset += 1;
            }
            if offset < bytes.len() && bytes[offset] == b'\n' {
                offset += 1;
            }

            let spans = hl.line(line_idx);
            let indent = line_str
                .bytes()
                .take_while(|&c| c == b' ' || c == b'\t')
                .count() as u32;
            let trimmed = line_str.trim();
            let is_blank = trimmed.is_empty();

            let mut has_comment = false;
            let mut has_non_comment = false;
            for sp in spans {
                let text = &line_str[sp.start as usize..sp.end as usize];
                if text.trim().is_empty() {
                    continue;
                }
                if sp.kind == TokenKind::Comment {
                    has_comment = true;
                } else {
                    has_non_comment = true;
                }
            }

            let is_inner_rust_comment = lang == Language::Rust
                && (trimmed.starts_with("//!") || trimmed.starts_with("#!["));
            let is_standalone_comment = has_comment && !has_non_comment;
            let is_attr_line = match lang {
                Language::Rust => trimmed.starts_with("#[") && !trimmed.starts_with("#!["),
                Language::Python
                | Language::Java
                | Language::Kotlin
                | Language::Swift
                | Language::Scala => trimmed.starts_with('@'),
                Language::Cpp => {
                    trimmed.starts_with("template")
                        && (trimmed.len() == 8 || !trimmed.as_bytes()[8].is_ascii_alphanumeric())
                }
                Language::CSharp => trimmed.starts_with('[') && trimmed.ends_with(']'),
                _ => false,
            };

            lines.push(LineMeta {
                start_byte: line_start as u32,
                end_byte: line_end as u32,
                indent,
                is_blank,
                is_standalone_comment,
                is_inner_rust_comment,
                is_attr_line,
                is_string_cont,
            });

            if lang == Language::Python {
                for sp in spans {
                    if !matches!(sp.kind, TokenKind::String | TokenKind::Escape) {
                        continue;
                    }
                    let sb = &line_str.as_bytes()[sp.start as usize..sp.end as usize];
                    let mut j = 0;
                    while j < sb.len() {
                        if sb[j] == b'\\' && j + 1 < sb.len() {
                            j += 2;
                            continue;
                        }
                        if let Some(q) = py_triple {
                            if j + 2 < sb.len() && sb[j] == q && sb[j + 1] == q && sb[j + 2] == q {
                                py_triple = None;
                                j += 3;
                                continue;
                            }
                        } else if j + 2 < sb.len()
                            && (sb[j] == b'"' || sb[j] == b'\'')
                            && sb[j + 1] == sb[j]
                            && sb[j + 2] == sb[j]
                        {
                            py_triple = Some(sb[j]);
                            j += 3;
                            continue;
                        }
                        j += 1;
                    }
                }
            }

            // Tokenize non-comment spans into `Tok`
            for sp in spans {
                match sp.kind {
                    TokenKind::Comment => continue,
                    TokenKind::String | TokenKind::Escape => {
                        let (start, end) = (
                            (line_start + sp.start as usize) as u32,
                            (line_start + sp.end as usize) as u32,
                        );
                        match toks.last_mut() {
                            // A string and its escapes are one token.
                            Some(last) if last.kind == TokKind::String && last.end == start => {
                                last.end = end;
                            }
                            _ => toks.push(Tok {
                                line: line_num,
                                start,
                                end,
                                kind: TokKind::String,
                            }),
                        }
                        continue;
                    }
                    _ => {}
                }
                // Split code span into words and punctuation
                let mut i = sp.start as usize;
                let end = sp.end as usize;
                let lb = line_str.as_bytes();
                while i < end {
                    let c = lb[i];
                    if c.is_ascii_whitespace() {
                        i += 1;
                    } else if c.is_ascii_alphabetic() || c == b'_' {
                        let s = i;
                        while i < end && (lb[i].is_ascii_alphanumeric() || lb[i] == b'_') {
                            i += 1;
                        }
                        toks.push(Tok {
                            line: line_num,
                            start: (line_start + s) as u32,
                            end: (line_start + i) as u32,
                            kind: TokKind::Word,
                        });
                    } else if c.is_ascii_digit() {
                        let s = i;
                        while i < end && (lb[i].is_ascii_alphanumeric() || lb[i] == b'_') {
                            i += 1;
                        }
                        toks.push(Tok {
                            line: line_num,
                            start: (line_start + s) as u32,
                            end: (line_start + i) as u32,
                            kind: TokKind::Number,
                        });
                    } else {
                        let char_len = if c < 0x80 {
                            1
                        } else {
                            line_str[i..].chars().next().map_or(1, char::len_utf8)
                        };
                        toks.push(Tok {
                            line: line_num,
                            start: (line_start + i) as u32,
                            end: (line_start + i + char_len) as u32,
                            kind: TokKind::Punct,
                        });
                        i += char_len;
                    }
                }
            }
        }

        Stream { code, toks, lines }
    }

    fn text(&self, idx: usize) -> &'a str {
        self.toks[idx].text(self.code)
    }

    fn is(&self, idx: usize, s: &str) -> bool {
        idx < self.toks.len() && self.toks[idx].is(self.code, s)
    }

    fn is_punct(&self, idx: usize, ch: u8) -> bool {
        idx < self.toks.len() && self.toks[idx].is_punct(self.code, ch)
    }

    fn is_word(&self, idx: usize) -> bool {
        idx < self.toks.len() && self.toks[idx].kind == TokKind::Word
    }

    /// True if `idx` is the `>` of a `->` or `=>` arrow token.
    fn is_arrow_gt(&self, idx: usize) -> bool {
        self.is_punct(idx, b'>')
            && idx > 0
            && (self.is_punct(idx - 1, b'-') || self.is_punct(idx - 1, b'='))
            && self.toks[idx - 1].end == self.toks[idx].start
    }

    /// Finds the matching closing delimiter for `{`, `(`, `[`, `<` at `open`.
    fn matching_close(&self, open: usize) -> Option<usize> {
        let open_ch = self.code.as_bytes()[self.toks[open].start as usize];
        let close_ch = match open_ch {
            b'{' => b'}',
            b'(' => b')',
            b'[' => b']',
            b'<' => b'>',
            _ => return None,
        };
        let mut depth = 0usize;
        for i in open..self.toks.len() {
            if self.is_punct(i, open_ch) {
                depth += 1;
            } else if self.is_punct(i, close_ch) {
                if open_ch == b'<' && self.is_arrow_gt(i) {
                    continue;
                }
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
        }
        None
    }

    /// Extends `start_line` (1-based) upwards across immediately adjacent
    /// standalone comment and attribute/decorator lines.
    fn attach_leading(&self, mut start_line: u32, allow_attr: bool) -> (u32, u32) {
        while start_line > 1 {
            let prev = self.lines[(start_line - 2) as usize];
            if prev.is_inner_rust_comment {
                break;
            }
            if prev.is_standalone_comment || (allow_attr && prev.is_attr_line) {
                start_line -= 1;
            } else {
                break;
            }
        }
        let start_byte = self.lines[(start_line - 1) as usize].start_byte;
        (start_line, start_byte)
    }

    fn line_start_byte(&self, line: u32) -> u32 {
        self.lines[(line - 1) as usize].start_byte
    }

    fn line_end_byte(&self, line: u32) -> u32 {
        self.lines[(line - 1) as usize].end_byte
    }

    /// Slice of `code` from token `from` through `to` inclusive, whitespace-normalized.
    fn slice_norm(&self, from: usize, to: usize) -> String {
        if from > to || to >= self.toks.len() {
            return String::new();
        }
        let s = &self.code[self.toks[from].start as usize..self.toks[to].end as usize];
        normalize_ws(s)
    }
}

fn normalize_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn finalize(mut raw: Vec<RawDef>, lines: &[LineMeta]) -> Definitions {
    raw.sort_by(|a, b| {
        a.start_byte
            .cmp(&b.start_byte)
            .then(b.end_byte.cmp(&a.end_byte))
            .then(a.order.cmp(&b.order))
            .then(a.name_at.cmp(&b.name_at))
    });
    raw.dedup_by(|later, earlier| {
        later.start_byte == earlier.start_byte
            && later.end_byte == earlier.end_byte
            && later.name == earlier.name
    });
    let mut open: Vec<(usize, u32, u32)> = Vec::new();
    let mut definitions = Vec::with_capacity(raw.len());
    for (index, item) in raw.into_iter().enumerate() {
        while open.last().is_some_and(|&(_, s, e)| {
            e < item.end_byte || (s == item.start_byte && e == item.end_byte)
        }) {
            open.pop();
        }
        definitions.push(Definition {
            kind: item.kind,
            name: item.name,
            label: item.label,
            lines: LineRange::new(item.start_line, item.end_line),
            named: lines.partition_point(|line| line.start_byte <= item.name_at) as u32,
            parent: open.last().map(|&(p, _, _)| p),
        });
        open.push((index, item.start_byte, item.end_byte));
    }
    Definitions { definitions }
}

pub(crate) fn extract_from_highlighted(
    code: &str,
    lang: Language,
    hl: &HighlightedLines,
) -> Definitions {
    if code.is_empty() {
        return Definitions::default();
    }
    let s = Stream::build(code, lang, hl);
    let raw = match lang {
        Language::Rust => extract_rust(&s),
        Language::Python => extract_python(&s),
        Language::Go => extract_go(&s),
        Language::Swift => extract_swift(&s),
        Language::C => extract_c(&s),
        Language::Cpp => extract_cpp(&s),
        Language::Java => extract_java(&s),
        Language::Kotlin => extract_kotlin(&s),
        Language::JavaScript | Language::TypeScript | Language::Tsx => {
            extract_js_ts(&s, lang != Language::JavaScript)
        }
        Language::Sql => extract_sql(&s),
        Language::Ruby => extract_ruby(&s),
        Language::Protobuf => extract_protobuf(&s),
        Language::Zig => extract_zig(&s),
        Language::CSharp => extract_csharp(&s),
        Language::Php => extract_php(&s),
        Language::Lua => extract_lua(&s),
        Language::Elixir => extract_elixir(&s),
        Language::Scala => extract_scala(&s),
        Language::GraphQL => extract_graphql(&s),
        Language::Hcl => extract_hcl(&s),
        Language::Nix => extract_nix(&s),
        Language::Shell => extract_shell(&s),
        Language::Makefile => extract_makefile(&s),
        _ => Vec::new(),
    };
    finalize(raw, &s.lines)
}

// ---------------------------------------------------------------------------
// 1. Rust
// ---------------------------------------------------------------------------

fn extract_rust(s: &Stream) -> Vec<RawDef> {
    let mut out = Vec::new();
    let mut order = 0u32;
    // Track brace scopes: (close_idx, is_method_container, is_fn_body)
    let mut scopes: Vec<(usize, bool, bool)> = Vec::new();
    let mut i = 0;

    while i < s.toks.len() {
        while scopes.last().is_some_and(|&(end, _, _)| i > end) {
            scopes.pop();
        }
        // Skip attributes `#[...]` or `#![...]`
        if s.is_punct(i, b'#') {
            if s.is_punct(i + 1, b'[')
                && let Some(c) = s.matching_close(i + 1)
            {
                i = c + 1;
                continue;
            }
            if s.is_punct(i + 1, b'!')
                && s.is_punct(i + 2, b'[')
                && let Some(c) = s.matching_close(i + 2)
            {
                i = c + 1;
                continue;
            }
        }

        let in_fn = scopes.iter().any(|&(_, _, f)| f);
        let direct_method_container = scopes.last().is_some_and(|&(_, m, _)| m);

        let kw = if s.is_word(i) { s.text(i) } else { "" };

        // Walk back to statement start on this line for `pub`, `async`, `unsafe`, `const`, `default`, `extern`
        let item_start = rust_item_start(s, i);

        match kw {
            "const" if !in_fn => {
                // `const fn` is handled when we reach `fn`; `const X: ...;` is a constant
                if s.is(i + 1, "fn") || s.is(i + 1, "unsafe") {
                    i += 1;
                    continue;
                }
                if s.is_word(i + 1) {
                    let name = s.text(i + 1);
                    if name != "_" {
                        let end_idx = find_semi_or_block_end(s, i + 1);
                        let (start_line, start_byte) =
                            s.attach_leading(s.toks[item_start].line, true);
                        let end_line = s.toks[end_idx].line;
                        out.push(RawDef {
                            kind: DefinitionKind::Constant,
                            name: name.to_owned(),
                            label: format!("const {name}"),
                            start_line,
                            end_line,
                            start_byte: start_byte.min(s.toks[item_start].start),
                            end_byte: s.toks[end_idx].end,
                            name_at: s.toks[i + 1].start,
                            order,
                        });
                        order += 1;
                        i = end_idx + 1;
                        continue;
                    }
                }
            }
            "static" if !in_fn => {
                let mut n = i + 1;
                if s.is(n, "mut") {
                    n += 1;
                }
                if s.is_word(n) {
                    let name = s.text(n);
                    if name != "_" {
                        let end_idx = find_semi_or_block_end(s, n);
                        let (start_line, start_byte) =
                            s.attach_leading(s.toks[item_start].line, true);
                        out.push(RawDef {
                            kind: DefinitionKind::Static,
                            name: name.to_owned(),
                            label: format!("static {name}"),
                            start_line,
                            end_line: s.toks[end_idx].line,
                            start_byte: start_byte.min(s.toks[item_start].start),
                            end_byte: s.toks[end_idx].end,
                            name_at: s.toks[n].start,
                            order,
                        });
                        order += 1;
                        i = end_idx + 1;
                        continue;
                    }
                }
            }
            "struct" | "enum" | "union" | "trait" | "mod" | "type" if !in_fn => {
                if s.is_word(i + 1) {
                    let name = s.text(i + 1);
                    let kind = match kw {
                        "struct" => DefinitionKind::Struct,
                        "enum" => DefinitionKind::Enum,
                        "union" => DefinitionKind::Union,
                        "trait" => DefinitionKind::Interface,
                        "mod" => DefinitionKind::Module,
                        _ => DefinitionKind::TypeAlias,
                    };
                    let (end_idx, body_open) = find_rust_body_or_semi(s, i + 1);
                    let (start_line, start_byte) = s.attach_leading(s.toks[item_start].line, true);
                    let start_byte = if start_line < s.toks[item_start].line {
                        start_byte
                    } else {
                        s.toks[item_start].start
                    };
                    out.push(RawDef {
                        kind,
                        name: name.to_owned(),
                        label: format!("{kw} {name}"),
                        start_line,
                        end_line: s.toks[end_idx].line,
                        start_byte,
                        end_byte: s.toks[end_idx].end,
                        name_at: s.toks[i + 1].start,
                        order,
                    });
                    order += 1;
                    if let Some(open) = body_open
                        && matches!(kw, "trait" | "mod")
                    {
                        scopes.push((end_idx, kw == "trait", false));
                        i = open + 1;
                        continue;
                    }
                    i = end_idx + 1;
                    continue;
                }
            }
            "impl" if !in_fn => {
                // Skip optional `<...>` generics on `impl<...>`
                let mut k = i + 1;
                if s.is_punct(k, b'<')
                    && let Some(c) = s.matching_close(k)
                {
                    k = c + 1;
                }
                let header_start = k;
                // Find `{` (stopping before `where` for header name)
                let mut header_end = k;
                let mut open_brace = None;
                let mut angle_depth = 0usize;
                let mut paren_depth = 0usize;
                while k < s.toks.len() {
                    if s.is_punct(k, b'<') {
                        angle_depth += 1;
                    } else if s.is_punct(k, b'>') && !s.is_arrow_gt(k) {
                        angle_depth = angle_depth.saturating_sub(1);
                    } else if s.is_punct(k, b'(') {
                        paren_depth += 1;
                    } else if s.is_punct(k, b')') {
                        paren_depth = paren_depth.saturating_sub(1);
                    } else if angle_depth == 0 && paren_depth == 0 {
                        if s.is(k, "where") && header_end == header_start {
                            header_end = k;
                        } else if s.is_punct(k, b'{') {
                            if header_end == header_start {
                                header_end = k;
                            }
                            open_brace = Some(k);
                            break;
                        } else if s.is_punct(k, b';') {
                            break;
                        }
                    }
                    k += 1;
                }
                if let Some(open) = open_brace
                    && let Some(close) = s.matching_close(open)
                    && header_end > header_start
                {
                    let name = s.slice_norm(header_start, header_end - 1);
                    let (start_line, start_byte) = s.attach_leading(s.toks[item_start].line, true);
                    let start_byte = if start_line < s.toks[item_start].line {
                        start_byte
                    } else {
                        s.toks[item_start].start
                    };
                    out.push(RawDef {
                        kind: DefinitionKind::Impl,
                        label: format!("impl {name}"),
                        name,
                        start_line,
                        end_line: s.toks[close].line,
                        start_byte,
                        end_byte: s.toks[close].end,
                        name_at: s.toks[header_start].start,
                        order,
                    });
                    order += 1;
                    scopes.push((close, true, false));
                    i = open + 1;
                    continue;
                }
            }
            "macro_rules" if !in_fn && s.is_punct(i + 1, b'!') && s.is_word(i + 2) => {
                let name = s.text(i + 2);
                let mut end_idx = i + 2;
                if i + 3 < s.toks.len()
                    && (s.is_punct(i + 3, b'{')
                        || s.is_punct(i + 3, b'(')
                        || s.is_punct(i + 3, b'['))
                    && let Some(c) = s.matching_close(i + 3)
                {
                    end_idx = c;
                    if s.is_punct(end_idx + 1, b';') {
                        end_idx += 1;
                    }
                }
                let (start_line, start_byte) = s.attach_leading(s.toks[item_start].line, true);
                let start_byte = if start_line < s.toks[item_start].line {
                    start_byte
                } else {
                    s.toks[item_start].start
                };
                out.push(RawDef {
                    kind: DefinitionKind::Macro,
                    name: name.to_owned(),
                    label: format!("macro_rules! {name}"),
                    start_line,
                    end_line: s.toks[end_idx].line,
                    start_byte,
                    end_byte: s.toks[end_idx].end,
                    name_at: s.toks[i + 2].start,
                    order,
                });
                order += 1;
                i = end_idx + 1;
                continue;
            }
            "fn" if s.is_word(i + 1) => {
                let name = s.text(i + 1);
                let (end_idx, body_open) = find_rust_body_or_semi(s, i + 1);
                let kind = if direct_method_container {
                    DefinitionKind::Method
                } else {
                    DefinitionKind::Function
                };
                let (start_line, start_byte) = s.attach_leading(s.toks[item_start].line, true);
                let start_byte = if start_line < s.toks[item_start].line {
                    start_byte
                } else {
                    s.toks[item_start].start
                };
                out.push(RawDef {
                    kind,
                    name: name.to_owned(),
                    label: format!("fn {name}"),
                    start_line,
                    end_line: s.toks[end_idx].line,
                    start_byte,
                    end_byte: s.toks[end_idx].end,
                    name_at: s.toks[i + 1].start,
                    order,
                });
                order += 1;
                if let Some(open) = body_open {
                    scopes.push((end_idx, false, true));
                    i = open + 1;
                    continue;
                }
                i = end_idx + 1;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    out
}

fn rust_item_start(s: &Stream, idx: usize) -> usize {
    let line = s.toks[idx].line;
    let mut k = idx;
    while k > 0 && s.toks[k - 1].line == line {
        let prev = k - 1;
        if s.is_punct(prev, b')') {
            // `pub(crate)`
            let mut depth = 0usize;
            let mut p = prev;
            loop {
                if s.is_punct(p, b')') {
                    depth += 1;
                } else if s.is_punct(p, b'(') {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                if p == 0 {
                    break;
                }
                p -= 1;
            }
            if p > 0 && s.is(p - 1, "pub") {
                k = p - 1;
                continue;
            }
            break;
        }
        if s.toks[prev].kind == TokKind::String && prev > 0 && s.is(prev - 1, "extern") {
            k = prev - 1;
            continue;
        }
        if s.is_word(prev)
            && matches!(
                s.text(prev),
                "pub" | "default" | "const" | "async" | "unsafe" | "extern"
            )
        {
            k = prev;
            continue;
        }
        break;
    }
    k
}

fn find_rust_body_or_semi(s: &Stream, mut k: usize) -> (usize, Option<usize>) {
    let mut paren = 0usize;
    let mut bracket = 0usize;
    while k < s.toks.len() {
        if s.is_punct(k, b'(') {
            paren += 1;
        } else if s.is_punct(k, b')') {
            paren = paren.saturating_sub(1);
        } else if s.is_punct(k, b'[') {
            bracket += 1;
        } else if s.is_punct(k, b']') {
            bracket = bracket.saturating_sub(1);
        } else if paren == 0 && bracket == 0 {
            if s.is_punct(k, b'{') {
                if let Some(c) = s.matching_close(k) {
                    return (c, Some(k));
                }
                return (s.toks.len() - 1, Some(k));
            }
            if s.is_punct(k, b';') {
                return (k, None);
            }
        }
        k += 1;
    }
    (s.toks.len().saturating_sub(1), None)
}

fn find_semi_or_block_end(s: &Stream, mut k: usize) -> usize {
    let mut paren = 0usize;
    let mut brace = 0usize;
    let mut bracket = 0usize;
    while k < s.toks.len() {
        if s.is_punct(k, b'(') {
            paren += 1;
        } else if s.is_punct(k, b')') {
            paren = paren.saturating_sub(1);
        } else if s.is_punct(k, b'{') {
            brace += 1;
        } else if s.is_punct(k, b'}') {
            if brace == 0 {
                return k.saturating_sub(1);
            }
            brace -= 1;
        } else if s.is_punct(k, b'[') {
            bracket += 1;
        } else if s.is_punct(k, b']') {
            bracket = bracket.saturating_sub(1);
        } else if paren == 0 && brace == 0 && bracket == 0 && s.is_punct(k, b';') {
            return k;
        }
        k += 1;
    }
    s.toks.len().saturating_sub(1)
}

// ---------------------------------------------------------------------------
// 2. Python (indentation-based)
// ---------------------------------------------------------------------------

fn extract_python(s: &Stream) -> Vec<RawDef> {
    let mut out = Vec::new();
    let mut order = 0u32;

    // Group tokens by 1-based line
    let mut line_toks: Vec<(usize, usize)> = vec![(0, 0); s.lines.len()];
    let mut idx = 0;
    for (li, slot) in line_toks.iter_mut().enumerate() {
        let ln = (li + 1) as u32;
        let start = idx;
        while idx < s.toks.len() && s.toks[idx].line == ln {
            idx += 1;
        }
        *slot = (start, idx);
    }

    // Active enclosing scopes: (indent, is_class)
    let mut scopes: Vec<(u32, bool)> = Vec::new();
    let mut skip_until_li: usize = 0;

    for (li, (&meta, &(ts, te))) in s.lines.iter().zip(line_toks.iter()).enumerate() {
        if li < skip_until_li
            || meta.is_blank
            || meta.is_standalone_comment
            || meta.is_attr_line
            || meta.is_string_cont
        {
            continue;
        }
        if ts == te {
            continue;
        }
        let indent = meta.indent;
        while scopes.last().is_some_and(|&(ind, _)| ind >= indent) {
            scopes.pop();
        }
        let in_fn = scopes.iter().any(|&(_, is_class)| !is_class);
        let direct_class = scopes.last().is_some_and(|&(_, is_class)| is_class);
        let line_num = (li + 1) as u32;

        let first = s.text(ts);
        if first == "class" && ts + 1 < te && s.is_word(ts + 1) {
            let name = s.text(ts + 1);
            let header_end_li = python_header_end_li(s, ts, li);
            let end_line = python_block_end(s, header_end_li, indent);
            let (start_line, start_byte) = s.attach_leading(line_num, true);
            out.push(RawDef {
                kind: DefinitionKind::Class,
                name: name.to_owned(),
                label: format!("class {name}"),
                start_line,
                end_line,
                start_byte,
                end_byte: s.line_end_byte(end_line),
                name_at: s.toks[ts + 1].start,
                order,
            });
            order += 1;
            scopes.push((indent, true));
            skip_until_li = header_end_li + 1;
        } else if (first == "def" && ts + 1 < te && s.is_word(ts + 1))
            || (first == "async" && ts + 2 < te && s.is(ts + 1, "def") && s.is_word(ts + 2))
        {
            let name_idx = if first == "def" { ts + 1 } else { ts + 2 };
            let name = s.text(name_idx);
            let header_end_li = python_header_end_li(s, ts, li);
            let end_line = python_block_end(s, header_end_li, indent);
            let (start_line, start_byte) = s.attach_leading(line_num, true);
            let kind = if direct_class {
                DefinitionKind::Method
            } else {
                DefinitionKind::Function
            };
            out.push(RawDef {
                kind,
                name: name.to_owned(),
                label: format!("def {name}"),
                start_line,
                end_line,
                start_byte,
                end_byte: s.line_end_byte(end_line),
                name_at: s.toks[name_idx].start,
                order,
            });
            order += 1;
            scopes.push((indent, false));
            skip_until_li = header_end_li + 1;
        } else if !in_fn
            && s.is_word(ts)
            && is_python_constant_name(first)
            && ts + 1 < te
            && (s.is_punct(ts + 1, b'=') || s.is_punct(ts + 1, b':'))
            && !(s.is_punct(ts + 1, b'=') && ts + 2 < te && s.is_punct(ts + 2, b'='))
        {
            let (start_line, start_byte) = s.attach_leading(line_num, false);
            out.push(RawDef {
                kind: DefinitionKind::Constant,
                name: first.to_owned(),
                label: first.to_owned(),
                start_line,
                end_line: line_num,
                start_byte,
                end_byte: s.line_end_byte(line_num),
                name_at: s.toks[ts].start,
                order,
            });
            order += 1;
        }
    }
    out
}

fn is_python_constant_name(word: &str) -> bool {
    let b = word.as_bytes();
    b.len() >= 2
        && b.iter().any(|c| c.is_ascii_uppercase())
        && b.iter()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || *c == b'_')
}

fn python_header_end_li(s: &Stream, start_tok: usize, start_li: usize) -> usize {
    let mut depth = 0usize;
    let mut k = start_tok;
    while k < s.toks.len() {
        if s.is_punct(k, b'(') || s.is_punct(k, b'[') || s.is_punct(k, b'{') {
            depth += 1;
        } else if s.is_punct(k, b')') || s.is_punct(k, b']') || s.is_punct(k, b'}') {
            depth = depth.saturating_sub(1);
        } else if depth == 0 && s.is_punct(k, b':') {
            return (s.toks[k].line as usize).saturating_sub(1);
        }
        k += 1;
    }
    start_li
}

fn python_block_end(s: &Stream, start_li: usize, base_indent: u32) -> u32 {
    let mut end_line = (start_li + 1) as u32;
    for li in (start_li + 1)..s.lines.len() {
        let meta = s.lines[li];
        if meta.is_string_cont {
            end_line = (li + 1) as u32;
            continue;
        }
        if meta.is_blank {
            continue;
        }
        if meta.indent <= base_indent {
            break;
        }
        if !meta.is_standalone_comment {
            end_line = (li + 1) as u32;
        }
    }
    end_line
}

// ---------------------------------------------------------------------------
// 3. Go
// ---------------------------------------------------------------------------

fn extract_go(s: &Stream) -> Vec<RawDef> {
    let mut out = Vec::new();
    let mut order = 0u32;
    let mut brace_depth = 0usize;
    let mut i = 0;

    while i < s.toks.len() {
        if s.is_punct(i, b'{') {
            brace_depth += 1;
            i += 1;
            continue;
        }
        if s.is_punct(i, b'}') {
            brace_depth = brace_depth.saturating_sub(1);
            i += 1;
            continue;
        }
        if brace_depth > 0 {
            i += 1;
            continue;
        }

        let kw = if s.is_word(i) { s.text(i) } else { "" };
        match kw {
            "const" | "var" => {
                let kind = if kw == "const" {
                    DefinitionKind::Constant
                } else {
                    DefinitionKind::Static
                };
                if s.is_punct(i + 1, b'(')
                    && let Some(close) = s.matching_close(i + 1)
                {
                    // Collect spec lines inside `const (...)` / `var (...)`
                    let mut specs: Vec<(u32, Vec<usize>)> = Vec::new();
                    let mut k = i + 2;
                    while k < close {
                        let ln = s.toks[k].line;
                        let mut names = Vec::new();
                        // Collect comma-separated identifiers at start of spec line
                        while k < close && s.toks[k].line == ln && s.is_word(k) {
                            names.push(k);
                            k += 1;
                            if k < close && s.toks[k].line == ln && s.is_punct(k, b',') {
                                k += 1;
                            } else {
                                break;
                            }
                        }
                        // Skip rest of this spec line (tracking parens/braces for multiline RHS)
                        let mut p = 0usize;
                        let mut br = 0usize;
                        while k < close && (s.toks[k].line == ln || p > 0 || br > 0) {
                            if s.is_punct(k, b'(') {
                                p += 1;
                            } else if s.is_punct(k, b')') {
                                p = p.saturating_sub(1);
                            } else if s.is_punct(k, b'{') {
                                br += 1;
                            } else if s.is_punct(k, b'}') {
                                br = br.saturating_sub(1);
                            }
                            k += 1;
                        }
                        if !names.is_empty() {
                            specs.push((ln, names));
                        }
                    }
                    let wraps_alone = specs.len() == 1;
                    for (ln, names) in specs {
                        let (start_line, end_line, start_byte, end_byte) = if wraps_alone {
                            let (sl, sb) = s.attach_leading(s.toks[i].line, false);
                            (sl, s.toks[close].line, sb, s.toks[close].end)
                        } else {
                            let (sl, sb) = s.attach_leading(ln, false);
                            (sl, ln, sb, s.line_end_byte(ln))
                        };
                        for nidx in names {
                            let name = s.text(nidx);
                            if name == "_" {
                                continue;
                            }
                            out.push(RawDef {
                                kind,
                                name: name.to_owned(),
                                label: format!("{kw} {name}"),
                                start_line,
                                end_line,
                                start_byte,
                                end_byte,
                                name_at: s.toks[nidx].start,
                                order,
                            });
                            order += 1;
                        }
                    }
                    i = close + 1;
                    continue;
                } else {
                    // Single spec `var one, two int` / `const MaxBlobs = 1024`
                    let ln = s.toks[i].line;
                    let mut names = Vec::new();
                    let mut k = i + 1;
                    while k < s.toks.len() && s.toks[k].line == ln && s.is_word(k) {
                        names.push(k);
                        k += 1;
                        if k < s.toks.len() && s.toks[k].line == ln && s.is_punct(k, b',') {
                            k += 1;
                        } else {
                            break;
                        }
                    }
                    let (start_line, start_byte) = s.attach_leading(ln, false);
                    let end_line = ln;
                    let end_byte = s.line_end_byte(end_line);
                    for nidx in names {
                        let name = s.text(nidx);
                        if name == "_" {
                            continue;
                        }
                        out.push(RawDef {
                            kind,
                            name: name.to_owned(),
                            label: format!("{kw} {name}"),
                            start_line,
                            end_line,
                            start_byte,
                            end_byte,
                            name_at: s.toks[nidx].start,
                            order,
                        });
                        order += 1;
                    }
                    i = k;
                    continue;
                }
            }
            "type" if s.is_word(i + 1) => {
                let name = s.text(i + 1);
                let mut k = i + 2;
                // Skip optional type parameters `[T any]`
                if s.is_punct(k, b'[')
                    && let Some(c) = s.matching_close(k)
                {
                    k = c + 1;
                }
                let kind = if s.is(k, "struct") {
                    DefinitionKind::Struct
                } else if s.is(k, "interface") {
                    DefinitionKind::Interface
                } else {
                    DefinitionKind::TypeAlias
                };
                let (end_line, end_byte, next_i) =
                    if matches!(kind, DefinitionKind::Struct | DefinitionKind::Interface)
                        && s.is_punct(k + 1, b'{')
                        && let Some(close) = s.matching_close(k + 1)
                    {
                        (s.toks[close].line, s.toks[close].end, close + 1)
                    } else {
                        let ln = s.toks[i].line;
                        (ln, s.line_end_byte(ln), k)
                    };
                let (start_line, start_byte) = s.attach_leading(s.toks[i].line, false);
                out.push(RawDef {
                    kind,
                    name: name.to_owned(),
                    label: format!("type {name}"),
                    start_line,
                    end_line,
                    start_byte,
                    end_byte,
                    name_at: s.toks[i + 1].start,
                    order,
                });
                order += 1;
                i = next_i;
                continue;
            }
            "func" => {
                let mut k = i + 1;
                let mut receiver: Option<String> = None;
                if s.is_punct(k, b'(')
                    && let Some(close) = s.matching_close(k)
                {
                    // Receiver `(s *Store)` or `(*Store)` -> extract type part
                    let inner_start = k + 1;
                    let inner_end = close;
                    if inner_end > inner_start {
                        // If first token is a plain name followed by `*` or another word, drop receiver var name
                        let type_start = if s.is_word(inner_start)
                            && inner_start + 1 < inner_end
                            && (s.is_punct(inner_start + 1, b'*') || s.is_word(inner_start + 1))
                        {
                            inner_start + 1
                        } else {
                            inner_start
                        };
                        receiver = Some(s.slice_norm(type_start, inner_end - 1));
                    }
                    k = close + 1;
                }
                if s.is_word(k) {
                    let fn_name = s.text(k);
                    let name_at = s.toks[k].start;
                    // Find function body `{ ... }`
                    let mut body = k + 1;
                    let mut p = 0usize;
                    let mut br = 0usize;
                    while body < s.toks.len() {
                        if s.is_punct(body, b'(') {
                            p += 1;
                        } else if s.is_punct(body, b')') {
                            p = p.saturating_sub(1);
                        } else if s.is_punct(body, b'[') {
                            br += 1;
                        } else if s.is_punct(body, b']') {
                            br = br.saturating_sub(1);
                        } else if p == 0
                            && br == 0
                            && (s.is_punct(body, b'{')
                                || (s.toks[body].line > s.toks[k].line
                                    && s.is_word(body)
                                    && matches!(s.text(body), "func" | "type" | "const" | "var")))
                        {
                            break;
                        }
                        body += 1;
                    }
                    let (end_line, end_byte, next_i) = if s.is_punct(body, b'{')
                        && let Some(close) = s.matching_close(body)
                    {
                        (s.toks[close].line, s.toks[close].end, close + 1)
                    } else {
                        (s.toks[k].line, s.line_end_byte(s.toks[k].line), body)
                    };
                    if fn_name != "_" {
                        let (start_line, start_byte) = s.attach_leading(s.toks[i].line, false);
                        let (kind, name) = if let Some(recv) = receiver {
                            (DefinitionKind::Method, format!("({recv}).{fn_name}"))
                        } else {
                            (DefinitionKind::Function, fn_name.to_owned())
                        };
                        out.push(RawDef {
                            kind,
                            label: format!("func {name}"),
                            name,
                            start_line,
                            end_line,
                            start_byte,
                            end_byte,
                            name_at,
                            order,
                        });
                        order += 1;
                    }
                    i = next_i;
                    continue;
                }
            }
            _ => {}
        }
        i += 1;
    }
    out
}

// ---------------------------------------------------------------------------
// 4. Swift
// ---------------------------------------------------------------------------

fn extract_swift(s: &Stream) -> Vec<RawDef> {
    let mut out = Vec::new();
    let mut order = 0u32;
    // (close_idx, is_type_container, is_fn_body)
    let mut scopes: Vec<(usize, bool, bool)> = Vec::new();
    let mut i = 0;

    while i < s.toks.len() {
        while scopes.last().is_some_and(|&(end, _, _)| i > end) {
            scopes.pop();
        }
        let in_fn = scopes.iter().any(|&(_, _, f)| f);
        let in_type = scopes.last().is_some_and(|&(_, t, _)| t);
        let top_level = scopes.is_empty();

        let kw = if s.is_word(i) { s.text(i) } else { "" };
        match kw {
            "let" if top_level => {
                // Top-level `let one = 1, two = 2`
                let ln = s.toks[i].line;
                let (start_line, start_byte) = s.attach_leading(ln, true);
                let end_byte = s.line_end_byte(ln);
                let mut k = i + 1;
                let mut depth = 0usize;
                let mut expect_name = true;
                while k < s.toks.len() && s.toks[k].line == ln {
                    if s.is_punct(k, b'(') || s.is_punct(k, b'[') || s.is_punct(k, b'{') {
                        depth += 1;
                    } else if s.is_punct(k, b')') || s.is_punct(k, b']') || s.is_punct(k, b'}') {
                        depth = depth.saturating_sub(1);
                    } else if depth == 0 && s.is_punct(k, b',') {
                        expect_name = true;
                    } else if depth == 0 && expect_name && s.is_word(k) {
                        let name = s.text(k);
                        if name != "_" {
                            out.push(RawDef {
                                kind: DefinitionKind::Constant,
                                name: name.to_owned(),
                                label: format!("let {name}"),
                                start_line,
                                end_line: ln,
                                start_byte,
                                end_byte,
                                name_at: s.toks[k].start,
                                order,
                            });
                            order += 1;
                        }
                        expect_name = false;
                    }
                    k += 1;
                }
                i = k;
                continue;
            }
            "class" | "actor" | "struct" | "enum" | "protocol" if !in_fn && s.is_word(i + 1) => {
                let name = s.text(i + 1);
                let kind = match kw {
                    "class" | "actor" => DefinitionKind::Class,
                    "struct" => DefinitionKind::Struct,
                    "enum" => DefinitionKind::Enum,
                    _ => DefinitionKind::Interface,
                };
                if let Some((open, close)) = find_next_brace_pair(s, i + 2) {
                    let (start_line, start_byte) = s.attach_leading(s.toks[i].line, true);
                    out.push(RawDef {
                        kind,
                        name: name.to_owned(),
                        label: format!("{kw} {name}"),
                        start_line,
                        end_line: s.toks[close].line,
                        start_byte,
                        end_byte: s.toks[close].end,
                        name_at: s.toks[i + 1].start,
                        order,
                    });
                    order += 1;
                    scopes.push((close, true, false));
                    i = open + 1;
                    continue;
                }
            }
            "extension" if !in_fn && s.is_word(i + 1) => {
                if let Some((open, close)) = find_next_brace_pair(s, i + 1) {
                    let mut header_end = open;
                    for k in (i + 1)..open {
                        if s.is(k, "where") {
                            header_end = k;
                            break;
                        }
                    }
                    let raw_header = s.slice_norm(i + 1, header_end - 1);
                    // Normalize `Store : Backend , Foo` -> `Store: Backend, Foo`
                    let name = raw_header.replace(" :", ":").replace(" ,", ",");
                    let (start_line, start_byte) = s.attach_leading(s.toks[i].line, true);
                    out.push(RawDef {
                        kind: DefinitionKind::Impl,
                        label: format!("extension {name}"),
                        name,
                        start_line,
                        end_line: s.toks[close].line,
                        start_byte,
                        end_byte: s.toks[close].end,
                        name_at: s.toks[i + 1].start,
                        order,
                    });
                    order += 1;
                    scopes.push((close, true, false));
                    i = open + 1;
                    continue;
                }
            }
            "typealias" if !in_fn && s.is_word(i + 1) => {
                let name = s.text(i + 1);
                let ln = s.toks[i].line;
                let (start_line, start_byte) = s.attach_leading(ln, true);
                out.push(RawDef {
                    kind: DefinitionKind::TypeAlias,
                    name: name.to_owned(),
                    label: format!("typealias {name}"),
                    start_line,
                    end_line: ln,
                    start_byte,
                    end_byte: s.line_end_byte(ln),
                    name_at: s.toks[i + 1].start,
                    order,
                });
                order += 1;
            }
            "init" if in_type && !in_fn => {
                let mut k = i + 1;
                if s.is_punct(k, b'?') || s.is_punct(k, b'!') {
                    k += 1;
                }
                if s.is_punct(k, b'(')
                    && let Some(pclose) = s.matching_close(k)
                {
                    let (end_line, end_byte, next_i) = swift_body_end(s, pclose + 1);
                    let (start_line, start_byte) = s.attach_leading(s.toks[i].line, true);
                    out.push(RawDef {
                        kind: DefinitionKind::Constructor,
                        name: "init".to_owned(),
                        label: "init".to_owned(),
                        start_line,
                        end_line,
                        start_byte,
                        end_byte,
                        name_at: s.toks[i].start,
                        order,
                    });
                    order += 1;
                    i = next_i;
                    continue;
                }
            }
            "func" if !in_fn && s.is_word(i + 1) => {
                let name = s.text(i + 1);
                let kind = if in_type {
                    DefinitionKind::Method
                } else {
                    DefinitionKind::Function
                };
                // Skip optional `<...>` and `(...)`
                let mut k = i + 2;
                if s.is_punct(k, b'<')
                    && let Some(c) = s.matching_close(k)
                {
                    k = c + 1;
                }
                if s.is_punct(k, b'(')
                    && let Some(c) = s.matching_close(k)
                {
                    k = c + 1;
                }
                let (end_line, end_byte, next_i) = swift_body_end(s, k);
                let (start_line, start_byte) = s.attach_leading(s.toks[i].line, true);
                out.push(RawDef {
                    kind,
                    name: name.to_owned(),
                    label: format!("func {name}"),
                    start_line,
                    end_line,
                    start_byte,
                    end_byte,
                    name_at: s.toks[i + 1].start,
                    order,
                });
                order += 1;
                i = next_i;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    out
}

fn swift_body_end(s: &Stream, mut k: usize) -> (u32, u32, usize) {
    let start_ln = s.toks[k.saturating_sub(1)].line;
    let mut paren = 0usize;
    while k < s.toks.len() {
        if s.is_punct(k, b'(') {
            paren += 1;
        } else if s.is_punct(k, b')') {
            paren = paren.saturating_sub(1);
        } else if paren == 0 {
            if s.is_punct(k, b'{')
                && let Some(c) = s.matching_close(k)
            {
                return (s.toks[c].line, s.toks[c].end, c + 1);
            }
            if s.toks[k].line > start_ln
                && (s.is_punct(k, b'}')
                    || (s.is_word(k)
                        && matches!(
                            s.text(k),
                            "func"
                                | "var"
                                | "let"
                                | "init"
                                | "class"
                                | "struct"
                                | "enum"
                                | "protocol"
                                | "extension"
                                | "actor"
                                | "typealias"
                                | "public"
                                | "private"
                                | "internal"
                                | "fileprivate"
                                | "open"
                                | "static"
                                | "override"
                                | "final"
                        )))
            {
                return (start_ln, s.line_end_byte(start_ln), k);
            }
        }
        k += 1;
    }
    (start_ln, s.line_end_byte(start_ln), k)
}

fn find_next_brace_pair(s: &Stream, mut k: usize) -> Option<(usize, usize)> {
    let mut paren = 0usize;
    let mut angle = 0usize;
    while k < s.toks.len() {
        if s.is_punct(k, b'(') {
            paren += 1;
        } else if s.is_punct(k, b')') {
            paren = paren.saturating_sub(1);
        } else if s.is_punct(k, b'<') {
            angle += 1;
        } else if s.is_punct(k, b'>') {
            angle = angle.saturating_sub(1);
        } else if paren == 0 && angle == 0 {
            if s.is_punct(k, b'{') {
                return s.matching_close(k).map(|c| (k, c));
            }
            if s.is_punct(k, b';') {
                return None;
            }
        }
        k += 1;
    }
    None
}

// ---------------------------------------------------------------------------
// 5. C
// ---------------------------------------------------------------------------

fn extract_c(s: &Stream) -> Vec<RawDef> {
    let mut out = Vec::new();
    let mut order = 0u32;
    let mut i = 0;

    while i < s.toks.len() {
        // Skip preprocessor directives `#...`
        if s.is_punct(i, b'#') {
            let ln = s.toks[i].line;
            while i < s.toks.len() && s.toks[i].line == ln {
                i += 1;
            }
            continue;
        }
        // `typedef struct/enum/union [tag] { ... } NAME;`
        if s.is(i, "typedef")
            && s.is_word(i + 1)
            && matches!(s.text(i + 1), "struct" | "enum" | "union")
        {
            let tag_kw = s.text(i + 1);
            let mut k = i + 2;
            if s.is_word(k) {
                k += 1;
            }
            if s.is_punct(k, b'{')
                && let Some(close) = s.matching_close(k)
                && s.is_word(close + 1)
            {
                let name = s.text(close + 1);
                let end_idx = if s.is_punct(close + 2, b';') {
                    close + 2
                } else {
                    close + 1
                };
                let kind = match tag_kw {
                    "struct" => DefinitionKind::Struct,
                    "enum" => DefinitionKind::Enum,
                    _ => DefinitionKind::Union,
                };
                let (start_line, start_byte) = s.attach_leading(s.toks[i].line, false);
                out.push(RawDef {
                    kind,
                    name: name.to_owned(),
                    label: format!("typedef {tag_kw} {name}"),
                    start_line,
                    end_line: s.toks[end_idx].line,
                    start_byte,
                    end_byte: s.toks[end_idx].end,
                    name_at: s.toks[close + 1].start,
                    order,
                });
                order += 1;
                i = end_idx + 1;
                continue;
            }
        }

        // `struct|enum|union NAME { ... };`
        if s.is_word(i)
            && matches!(s.text(i), "struct" | "enum" | "union")
            && s.is_word(i + 1)
            && s.is_punct(i + 2, b'{')
            && let Some(close) = s.matching_close(i + 2)
        {
            let kw = s.text(i);
            let name = s.text(i + 1);
            let end_idx = if s.is_punct(close + 1, b';') {
                close + 1
            } else {
                close
            };
            let kind = match kw {
                "struct" => DefinitionKind::Struct,
                "enum" => DefinitionKind::Enum,
                _ => DefinitionKind::Union,
            };
            let (start_line, start_byte) = s.attach_leading(s.toks[i].line, false);
            out.push(RawDef {
                kind,
                name: name.to_owned(),
                label: format!("{kw} {name}"),
                start_line,
                end_line: s.toks[end_idx].line,
                start_byte,
                end_byte: s.toks[end_idx].end,
                name_at: s.toks[i + 1].start,
                order,
            });
            order += 1;
            i = end_idx + 1;
            continue;
        }

        // Top-level statement up to `;` or `{ ... }`
        let stmt_start = i;
        let mut has_const = false;
        let mut paren_open = None;
        let mut k = i;
        while k < s.toks.len() {
            if s.is(k, "const") {
                has_const = true;
            }
            if s.is_punct(k, b'(') {
                if paren_open.is_none() {
                    paren_open = Some(k);
                }
                if let Some(c) = s.matching_close(k) {
                    k = c + 1;
                    continue;
                }
            }
            if s.is_punct(k, b'{') {
                let close = s.matching_close(k).unwrap_or(s.toks.len() - 1);
                // Function definition: `... NAME(...) { ... }`
                if let Some(po) = paren_open
                    && po > stmt_start
                    && s.is_word(po - 1)
                {
                    let name = s.text(po - 1);
                    let (start_line, start_byte) = s.attach_leading(s.toks[stmt_start].line, false);
                    out.push(RawDef {
                        kind: DefinitionKind::Function,
                        name: name.to_owned(),
                        label: format!("{name}()"),
                        start_line,
                        end_line: s.toks[close].line,
                        start_byte,
                        end_byte: s.toks[close].end,
                        name_at: s.toks[po - 1].start,
                        order,
                    });
                    order += 1;
                }
                i = close + 1;
                break;
            }
            if s.is_punct(k, b';') {
                // Top-level `const` declaration: `static const size_t max_name = 64;` or `const int low = 1, high = 2;`
                if has_const && paren_open.is_none() {
                    let (start_line, start_byte) = s.attach_leading(s.toks[stmt_start].line, false);
                    for nidx in c_like_const_names(s, stmt_start, k) {
                        let name = s.text(nidx);
                        out.push(RawDef {
                            kind: DefinitionKind::Constant,
                            name: name.to_owned(),
                            label: name.to_owned(),
                            start_line,
                            end_line: s.toks[k].line,
                            start_byte,
                            end_byte: s.toks[k].end,
                            name_at: s.toks[nidx].start,
                            order,
                        });
                        order += 1;
                    }
                }
                i = k + 1;
                break;
            }
            k += 1;
        }
        if k >= s.toks.len() {
            break;
        }
    }
    out
}

/// Extracts declared variable names from a C/C++/Java declaration `[mods] <type> a = 1, b = 2;`.
fn c_like_const_names(s: &Stream, start: usize, semi: usize) -> Vec<usize> {
    let mut names = Vec::new();
    let mut depth = 0usize;
    let mut k = start;
    while k < semi {
        if s.is_punct(k, b'(') || s.is_punct(k, b'[') || s.is_punct(k, b'{') || s.is_punct(k, b'<')
        {
            depth += 1;
        } else if s.is_punct(k, b')')
            || s.is_punct(k, b']')
            || s.is_punct(k, b'}')
            || s.is_punct(k, b'>')
        {
            depth = depth.saturating_sub(1);
        } else if depth == 0 && s.is_punct(k, b'=') && k > start && s.is_word(k - 1) {
            names.push(k - 1);
        }
        k += 1;
    }
    names
}

// ---------------------------------------------------------------------------
// 6. C++
// ---------------------------------------------------------------------------

enum CppScope {
    Namespace(usize),
    Class(usize, String),
}

impl CppScope {
    fn end(&self) -> usize {
        match *self {
            CppScope::Namespace(e) | CppScope::Class(e, _) => e,
        }
    }
}

fn extract_cpp(s: &Stream) -> Vec<RawDef> {
    let mut out = Vec::new();
    let mut order = 0u32;
    let mut scopes: Vec<CppScope> = Vec::new();
    let mut i = 0;

    while i < s.toks.len() {
        while scopes.last().is_some_and(|sc| i > sc.end()) {
            scopes.pop();
        }
        if s.is_punct(i, b'}') {
            i += 1;
            continue;
        }
        if s.is_punct(i, b'#') {
            let ln = s.toks[i].line;
            while i < s.toks.len() && s.toks[i].line == ln {
                i += 1;
            }
            continue;
        }
        // Skip access specifiers `public:`, `private:`, `protected:`
        if s.is_word(i)
            && matches!(s.text(i), "public" | "private" | "protected")
            && s.is_punct(i + 1, b':')
        {
            i += 2;
            continue;
        }
        // Skip `template <...>` (leading line will be attached to the next declaration!)
        if s.is(i, "template")
            && s.is_punct(i + 1, b'<')
            && let Some(c) = s.matching_close(i + 1)
        {
            i = c + 1;
            continue;
        }

        // `namespace NAME { ... }`
        if s.is(i, "namespace") {
            let mut k = i + 1;
            let ns_start = k;
            while k < s.toks.len() && (s.is_word(k) || s.is_punct(k, b':')) {
                k += 1;
            }
            if k > ns_start
                && s.is_punct(k, b'{')
                && let Some(close) = s.matching_close(k)
            {
                let name = s.slice_norm(ns_start, k - 1);
                let (start_line, start_byte) = s.attach_leading(s.toks[i].line, true);
                out.push(RawDef {
                    kind: DefinitionKind::Module,
                    label: format!("namespace {name}"),
                    name,
                    start_line,
                    end_line: s.toks[close].line,
                    start_byte,
                    end_byte: s.toks[close].end,
                    name_at: s.toks[ns_start].start,
                    order,
                });
                order += 1;
                scopes.push(CppScope::Namespace(close));
                i = k + 1;
                continue;
            }
        }

        // `enum [class|struct] NAME { ... };`
        if s.is(i, "enum") {
            let mut n = i + 1;
            if s.is(n, "class") || s.is(n, "struct") {
                n += 1;
            }
            if s.is_word(n)
                && let Some((_open, close)) = find_next_brace_pair(s, n + 1)
            {
                let name = s.text(n);
                let end_idx = if s.is_punct(close + 1, b';') {
                    close + 1
                } else {
                    close
                };
                let (start_line, start_byte) = s.attach_leading(s.toks[i].line, true);
                out.push(RawDef {
                    kind: DefinitionKind::Enum,
                    name: name.to_owned(),
                    label: format!("enum {name}"),
                    start_line,
                    end_line: s.toks[end_idx].line,
                    start_byte,
                    end_byte: s.toks[end_idx].end,
                    name_at: s.toks[n].start,
                    order,
                });
                order += 1;
                i = end_idx + 1;
                continue;
            }
        }

        // `class|struct|union NAME [: ...] { ... };`
        if s.is_word(i) && matches!(s.text(i), "class" | "struct" | "union") && s.is_word(i + 1) {
            let kw = s.text(i);
            let name = s.text(i + 1);
            if let Some((open, close)) = find_next_brace_pair(s, i + 2) {
                let end_idx = if s.is_punct(close + 1, b';') {
                    close + 1
                } else {
                    close
                };
                let kind = match kw {
                    "class" => DefinitionKind::Class,
                    "struct" => DefinitionKind::Struct,
                    _ => DefinitionKind::Union,
                };
                let (start_line, start_byte) = s.attach_leading(s.toks[i].line, true);
                out.push(RawDef {
                    kind,
                    name: name.to_owned(),
                    label: format!("{kw} {name}"),
                    start_line,
                    end_line: s.toks[end_idx].line,
                    start_byte,
                    end_byte: s.toks[end_idx].end,
                    name_at: s.toks[i + 1].start,
                    order,
                });
                order += 1;
                scopes.push(CppScope::Class(close, name.to_owned()));
                i = open + 1;
                continue;
            }
        }

        // `using NAME = ...;`
        if s.is(i, "using") && s.is_word(i + 1) && s.is_punct(i + 2, b'=') {
            let name = s.text(i + 1);
            let end_idx = find_semi_or_block_end(s, i + 2);
            let (start_line, start_byte) = s.attach_leading(s.toks[i].line, true);
            out.push(RawDef {
                kind: DefinitionKind::TypeAlias,
                name: name.to_owned(),
                label: format!("using {name}"),
                start_line,
                end_line: s.toks[end_idx].line,
                start_byte,
                end_byte: s.toks[end_idx].end,
                name_at: s.toks[i + 1].start,
                order,
            });
            order += 1;
            i = end_idx + 1;
            continue;
        }

        // Parse declaration / function / method / constructor / constexpr
        let enclosing_class = match scopes.last() {
            Some(CppScope::Class(_, cname)) => Some(cname.as_str()),
            _ => None,
        };
        let stmt_start = i;
        let mut is_const = false;
        let mut first_paren: Option<(usize, usize)> = None;
        let mut k = i;
        while k < s.toks.len() {
            if (s.is(k, "constexpr") || s.is(k, "const")) && first_paren.is_none() {
                is_const = true;
            }
            if s.is_punct(k, b'(')
                && let Some(pc) = s.matching_close(k)
            {
                if first_paren.is_none() {
                    first_paren = Some((k, pc));
                }
                k = pc + 1;
                continue;
            }
            if s.is_punct(k, b'{') {
                let close = s.matching_close(k).unwrap_or(s.toks.len() - 1);
                if let Some((po, _)) = first_paren {
                    emit_cpp_callable(
                        s,
                        stmt_start,
                        po,
                        close,
                        enclosing_class,
                        &mut out,
                        &mut order,
                    );
                }
                i = close + 1;
                break;
            }
            if s.is_punct(k, b';') {
                if let Some((po, _)) = first_paren {
                    // Inside a class, declarations like `Store() = default;`, `~Store();`, `bool put(...);` are definitions!
                    if enclosing_class.is_some() {
                        emit_cpp_callable(
                            s,
                            stmt_start,
                            po,
                            k,
                            enclosing_class,
                            &mut out,
                            &mut order,
                        );
                    }
                } else if is_const && enclosing_class.is_none() {
                    let (start_line, start_byte) = s.attach_leading(s.toks[stmt_start].line, true);
                    for nidx in c_like_const_names(s, stmt_start, k) {
                        let name = s.text(nidx);
                        out.push(RawDef {
                            kind: DefinitionKind::Constant,
                            name: name.to_owned(),
                            label: name.to_owned(),
                            start_line,
                            end_line: s.toks[k].line,
                            start_byte,
                            end_byte: s.toks[k].end,
                            name_at: s.toks[nidx].start,
                            order,
                        });
                        order += 1;
                    }
                }
                i = k + 1;
                break;
            }
            if s.is_punct(k, b'}') {
                i = k;
                break;
            }
            k += 1;
        }
        if k >= s.toks.len() {
            break;
        }
    }
    out
}

fn emit_cpp_callable(
    s: &Stream,
    stmt_start: usize,
    paren_open: usize,
    end_idx: usize,
    enclosing_class: Option<&str>,
    out: &mut Vec<RawDef>,
    order: &mut u32,
) {
    if paren_open == 0 || !s.is_word(paren_open - 1) {
        return;
    }
    // Walk backwards from `paren_open - 1` to include `~` and `ns::Class<T>::` qualifiers
    let name_end = paren_open - 1;
    let mut name_start = name_end;
    if name_start > stmt_start && s.is_punct(name_start - 1, b'~') {
        name_start -= 1;
    }
    loop {
        if name_start >= stmt_start + 2
            && s.is_punct(name_start - 1, b':')
            && s.is_punct(name_start - 2, b':')
        {
            let mut prev = name_start - 2;
            if prev > stmt_start && s.is_punct(prev - 1, b'>') {
                // Walk back over `<...>`
                let mut depth = 0usize;
                while prev > stmt_start {
                    prev -= 1;
                    if s.is_punct(prev, b'>') {
                        depth += 1;
                    } else if s.is_punct(prev, b'<') {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                }
            }
            if prev > stmt_start && s.is_word(prev - 1) {
                name_start = prev - 1;
                continue;
            }
        }
        break;
    }

    // Check if there are non-modifier return-type tokens before `name_start`
    let has_return_type = (stmt_start..name_start).any(|t| {
        !(s.is_word(t)
            && matches!(
                s.text(t),
                "inline" | "virtual" | "explicit" | "constexpr" | "consteval" | "static" | "friend"
            ))
    });

    let full_name = s
        .slice_norm(name_start, name_end)
        .replace(" :: ", "::")
        .replace(" ::", "::")
        .replace(":: ", "::")
        .replace("~ ", "~");
    let full_name = full_name
        .replace(" <", "<")
        .replace("< ", "<")
        .replace(" >", ">");

    let kind = if let Some(cname) = enclosing_class {
        if !has_return_type && full_name == cname {
            DefinitionKind::Constructor
        } else {
            DefinitionKind::Method
        }
    } else if !has_return_type && is_cpp_out_of_line_ctor(&full_name) {
        DefinitionKind::Constructor
    } else {
        DefinitionKind::Function
    };

    let (start_line, start_byte) = s.attach_leading(s.toks[stmt_start].line, true);
    out.push(RawDef {
        kind,
        label: format!("{full_name}()"),
        name: full_name,
        start_line,
        end_line: s.toks[end_idx].line,
        start_byte,
        end_byte: s.toks[end_idx].end,
        name_at: s.toks[name_start].start,
        order: *order,
    });
    *order += 1;
}

fn is_cpp_out_of_line_ctor(full_name: &str) -> bool {
    let parts: Vec<&str> = full_name.split("::").collect();
    if parts.len() < 2 {
        return false;
    }
    let last = parts[parts.len() - 1];
    if last.starts_with('~') {
        return false;
    }
    let prev = parts[parts.len() - 2];
    let prev_base = prev.split('<').next().unwrap_or(prev);
    prev_base == last
}

// ---------------------------------------------------------------------------
// 7. Java
// ---------------------------------------------------------------------------

struct JavaScope {
    end: usize,
    name: String,
    is_record: bool,
    is_enum: bool,
    enum_body_started: bool,
}

fn extract_java(s: &Stream) -> Vec<RawDef> {
    let mut out = Vec::new();
    let mut order = 0u32;
    let mut scopes: Vec<JavaScope> = Vec::new();
    let mut i = 0;

    while i < s.toks.len() {
        while scopes.last().is_some_and(|sc| i > sc.end) {
            scopes.pop();
        }
        if s.is_punct(i, b'}') {
            i += 1;
            continue;
        }
        // Skip annotations `@Override`, `@SuppressWarnings(...)`
        if s.is_punct(i, b'@') {
            i += 1;
            if s.is_word(i) {
                i += 1;
            }
            if s.is_punct(i, b'(')
                && let Some(c) = s.matching_close(i)
            {
                i = c + 1;
            }
            continue;
        }
        // Skip package / import statements
        if scopes.is_empty() && s.is_word(i) && matches!(s.text(i), "package" | "import") {
            let semi = find_semi_or_block_end(s, i + 1);
            i = semi + 1;
            continue;
        }
        // In an enum, skip enum constants before `;`
        if let Some(sc) = scopes.last_mut()
            && sc.is_enum
            && !sc.enum_body_started
        {
            if s.is_punct(i, b';') {
                sc.enum_body_started = true;
            } else if s.is_punct(i, b'{')
                && let Some(c) = s.matching_close(i)
            {
                i = c + 1;
                continue;
            }
            i += 1;
            continue;
        }

        // Scan member or type declaration
        let stmt_start = i;
        let mut is_static = false;
        let mut is_final = false;
        let mut type_kw: Option<usize> = None;
        let mut first_paren: Option<(usize, usize)> = None;
        let mut k = i;

        while k < s.toks.len() {
            if s.is_punct(k, b'@') {
                k += 1;
                if s.is_word(k) {
                    k += 1;
                }
                if s.is_punct(k, b'(')
                    && let Some(c) = s.matching_close(k)
                {
                    k = c + 1;
                }
                continue;
            }
            if s.is_word(k) && first_paren.is_none() && type_kw.is_none() {
                match s.text(k) {
                    "static" => is_static = true,
                    "final" => is_final = true,
                    "class" | "interface" | "enum" | "record" => {
                        type_kw = Some(k);
                    }
                    _ => {}
                }
            }
            if s.is_punct(k, b'(')
                && let Some(pc) = s.matching_close(k)
            {
                if first_paren.is_none() {
                    first_paren = Some((k, pc));
                }
                k = pc + 1;
                continue;
            }
            if s.is_punct(k, b'{') {
                let close = s.matching_close(k).unwrap_or(s.toks.len() - 1);
                if let Some(tk) = type_kw
                    && s.is_word(tk + 1)
                {
                    let kw = s.text(tk);
                    let name = s.text(tk + 1);
                    let kind = match kw {
                        "interface" => DefinitionKind::Interface,
                        "enum" => DefinitionKind::Enum,
                        _ => DefinitionKind::Class,
                    };
                    let (start_line, start_byte) = s.attach_leading(s.toks[stmt_start].line, true);
                    out.push(RawDef {
                        kind,
                        name: name.to_owned(),
                        label: format!("{kw} {name}"),
                        start_line,
                        end_line: s.toks[close].line,
                        start_byte,
                        end_byte: s.toks[close].end,
                        name_at: s.toks[tk + 1].start,
                        order,
                    });
                    order += 1;
                    scopes.push(JavaScope {
                        end: close,
                        name: name.to_owned(),
                        is_record: kw == "record",
                        is_enum: kw == "enum",
                        enum_body_started: false,
                    });
                    i = k + 1;
                    break;
                }
                // Compact record constructor: `Blob { ... }`
                if first_paren.is_none()
                    && let Some(sc) = scopes.last()
                    && sc.is_record
                    && k > stmt_start
                    && s.is(k - 1, &sc.name)
                {
                    let (start_line, start_byte) = s.attach_leading(s.toks[stmt_start].line, true);
                    out.push(RawDef {
                        kind: DefinitionKind::Constructor,
                        name: sc.name.clone(),
                        label: sc.name.clone(),
                        start_line,
                        end_line: s.toks[close].line,
                        start_byte,
                        end_byte: s.toks[close].end,
                        name_at: s.toks[k - 1].start,
                        order,
                    });
                    order += 1;
                    i = close + 1;
                    break;
                }
                // Method or regular constructor
                if let Some((po, _)) = first_paren
                    && po > stmt_start
                    && s.is_word(po - 1)
                {
                    let name = s.text(po - 1);
                    let is_ctor = scopes.last().is_some_and(|sc| sc.name == name);
                    let kind = if is_ctor {
                        DefinitionKind::Constructor
                    } else {
                        DefinitionKind::Method
                    };
                    let (start_line, start_byte) = s.attach_leading(s.toks[stmt_start].line, true);
                    out.push(RawDef {
                        kind,
                        name: name.to_owned(),
                        label: format!("{name}()"),
                        start_line,
                        end_line: s.toks[close].line,
                        start_byte,
                        end_byte: s.toks[close].end,
                        name_at: s.toks[po - 1].start,
                        order,
                    });
                    order += 1;
                }
                i = close + 1;
                break;
            }
            if s.is_punct(k, b';') {
                if let Some((po, _)) = first_paren
                    && !is_static
                    && !is_final
                    && po > stmt_start
                    && s.is_word(po - 1)
                    && scopes.last().is_some()
                {
                    // Interface / abstract method declaration: `byte[] read(String name);`
                    // Make sure there is no `=` before `po` (which would be a field initialized by a call)
                    let has_eq_before = (stmt_start..po).any(|t| s.is_punct(t, b'='));
                    if !has_eq_before {
                        let name = s.text(po - 1);
                        let (start_line, start_byte) =
                            s.attach_leading(s.toks[stmt_start].line, true);
                        out.push(RawDef {
                            kind: DefinitionKind::Method,
                            name: name.to_owned(),
                            label: format!("{name}()"),
                            start_line,
                            end_line: s.toks[k].line,
                            start_byte,
                            end_byte: s.toks[k].end,
                            name_at: s.toks[po - 1].start,
                            order,
                        });
                        order += 1;
                    }
                } else if is_static && is_final && scopes.last().is_some() {
                    let (start_line, start_byte) = s.attach_leading(s.toks[stmt_start].line, true);
                    for nidx in c_like_const_names(s, stmt_start, k) {
                        let name = s.text(nidx);
                        out.push(RawDef {
                            kind: DefinitionKind::Constant,
                            name: name.to_owned(),
                            label: name.to_owned(),
                            start_line,
                            end_line: s.toks[k].line,
                            start_byte,
                            end_byte: s.toks[k].end,
                            name_at: s.toks[nidx].start,
                            order,
                        });
                        order += 1;
                    }
                }
                i = k + 1;
                break;
            }
            k += 1;
        }
        if k >= s.toks.len() {
            break;
        }
    }
    out
}

// ---------------------------------------------------------------------------
// 8. Kotlin
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum KtScopeKind {
    Class,
    Object, // object or companion object (allows `const val`)
    Function,
    AnonObject, // `object : Listener { ... }` — members are NOT definitions
}

fn extract_kotlin(s: &Stream) -> Vec<RawDef> {
    let mut out = Vec::new();
    let mut order = 0u32;
    let mut scopes: Vec<(usize, KtScopeKind)> = Vec::new();
    let mut i = 0;

    while i < s.toks.len() {
        while scopes.last().is_some_and(|&(end, _)| i > end) {
            scopes.pop();
        }
        // Skip annotations `@Suppress(...)`
        if s.is_punct(i, b'@') {
            i += 1;
            if s.is_word(i) {
                i += 1;
            }
            if s.is_punct(i, b'(')
                && let Some(c) = s.matching_close(i)
            {
                i = c + 1;
            }
            continue;
        }

        let in_anon = scopes.iter().any(|&(_, k)| k == KtScopeKind::AnonObject);
        if in_anon {
            i += 1;
            continue;
        }

        let top_kind = scopes.last().map(|&(_, k)| k);
        let in_type = matches!(top_kind, Some(KtScopeKind::Class | KtScopeKind::Object));
        let in_object_or_top = matches!(top_kind, None | Some(KtScopeKind::Object));
        let top_level = scopes.is_empty();

        let kw = if s.is_word(i) { s.text(i) } else { "" };

        // Anonymous object expression `object : Listener { ... }` or `object { ... }`
        if kw == "object"
            && (s.is_punct(i + 1, b':') || s.is_punct(i + 1, b'{'))
            && !(i > 0 && s.is(i - 1, "companion"))
            && let Some((open, close)) = find_next_brace_pair(s, i + 1)
        {
            scopes.push((close, KtScopeKind::AnonObject));
            i = open + 1;
            continue;
        }

        match kw {
            "enum" if s.is(i + 1, "class") && s.is_word(i + 2) => {
                let name = s.text(i + 2);
                let (end_line, end_byte, body) = kt_type_end(s, i + 3);
                let (start_line, start_byte) = s.attach_leading(s.toks[i].line, true);
                out.push(RawDef {
                    kind: DefinitionKind::Enum,
                    name: name.to_owned(),
                    label: format!("enum class {name}"),
                    start_line,
                    end_line,
                    start_byte,
                    end_byte,
                    name_at: s.toks[i + 2].start,
                    order,
                });
                order += 1;
                if let Some((open, close)) = body {
                    scopes.push((close, KtScopeKind::Class));
                    i = open + 1;
                    continue;
                }
                i += 3;
                continue;
            }
            "class" | "interface" if s.is_word(i + 1) => {
                let name = s.text(i + 1);
                let kind = if kw == "class" {
                    DefinitionKind::Class
                } else {
                    DefinitionKind::Interface
                };
                let (end_line, end_byte, body) = kt_type_end(s, i + 2);
                let (start_line, start_byte) = s.attach_leading(s.toks[i].line, true);
                out.push(RawDef {
                    kind,
                    name: name.to_owned(),
                    label: format!("{kw} {name}"),
                    start_line,
                    end_line,
                    start_byte,
                    end_byte,
                    name_at: s.toks[i + 1].start,
                    order,
                });
                order += 1;
                if let Some((open, close)) = body {
                    scopes.push((close, KtScopeKind::Class));
                    i = open + 1;
                    continue;
                }
                i += 2;
                continue;
            }
            "companion" if s.is(i + 1, "object") => {
                let (name, label, scan_from) = if s.is_word(i + 2) {
                    let n = s.text(i + 2).to_owned();
                    (n.clone(), format!("companion object {n}"), i + 3)
                } else {
                    ("object".to_owned(), "companion object".to_owned(), i + 2)
                };
                let (end_line, end_byte, body) = kt_type_end(s, scan_from);
                let (start_line, start_byte) = s.attach_leading(s.toks[i].line, true);
                out.push(RawDef {
                    kind: DefinitionKind::Class,
                    name,
                    label,
                    start_line,
                    end_line,
                    start_byte,
                    end_byte,
                    name_at: s.toks[i + 1].start,
                    order,
                });
                order += 1;
                if let Some((open, close)) = body {
                    scopes.push((close, KtScopeKind::Object));
                    i = open + 1;
                    continue;
                }
                i = scan_from;
                continue;
            }
            "object" if s.is_word(i + 1) => {
                let name = s.text(i + 1);
                let (end_line, end_byte, body) = kt_type_end(s, i + 2);
                let (start_line, start_byte) = s.attach_leading(s.toks[i].line, true);
                out.push(RawDef {
                    kind: DefinitionKind::Class,
                    name: name.to_owned(),
                    label: format!("object {name}"),
                    start_line,
                    end_line,
                    start_byte,
                    end_byte,
                    name_at: s.toks[i + 1].start,
                    order,
                });
                order += 1;
                if let Some((open, close)) = body {
                    scopes.push((close, KtScopeKind::Object));
                    i = open + 1;
                    continue;
                }
                i += 2;
                continue;
            }
            "typealias" if s.is_word(i + 1) => {
                let name = s.text(i + 1);
                let ln = s.toks[i].line;
                let (start_line, start_byte) = s.attach_leading(ln, true);
                out.push(RawDef {
                    kind: DefinitionKind::TypeAlias,
                    name: name.to_owned(),
                    label: format!("typealias {name}"),
                    start_line,
                    end_line: ln,
                    start_byte,
                    end_byte: s.line_end_byte(ln),
                    name_at: s.toks[i + 1].start,
                    order,
                });
                order += 1;
            }
            "init" if in_type && s.is_punct(i + 1, b'{') => {
                if let Some(close) = s.matching_close(i + 1) {
                    let (start_line, start_byte) = s.attach_leading(s.toks[i].line, true);
                    out.push(RawDef {
                        kind: DefinitionKind::Constructor,
                        name: "init".to_owned(),
                        label: "init".to_owned(),
                        start_line,
                        end_line: s.toks[close].line,
                        start_byte,
                        end_byte: s.toks[close].end,
                        name_at: s.toks[i].start,
                        order,
                    });
                    order += 1;
                    i = close + 1;
                    continue;
                }
            }
            "constructor" if in_type && s.is_punct(i + 1, b'(') => {
                let ln = s.toks[i].line;
                let pclose = s.matching_close(i + 1).unwrap_or(i + 1);
                let (end_line, end_byte, next_i) = kt_stmt_or_body_end(s, pclose + 1, ln);
                let (start_line, start_byte) = s.attach_leading(ln, true);
                out.push(RawDef {
                    kind: DefinitionKind::Constructor,
                    name: "constructor".to_owned(),
                    label: "constructor".to_owned(),
                    start_line,
                    end_line,
                    start_byte,
                    end_byte,
                    name_at: s.toks[i].start,
                    order,
                });
                order += 1;
                i = next_i;
                continue;
            }
            "fun" if !s.is(i + 1, "interface") => {
                let mut k = i + 1;
                if s.is_punct(k, b'<')
                    && let Some(c) = s.matching_close(k)
                {
                    k = c + 1;
                }
                // Parse `[Receiver.]name` up to `(`
                let sig_start = k;
                let mut paren = None;
                let mut angle = 0usize;
                while k < s.toks.len() {
                    if s.is_punct(k, b'<') {
                        angle += 1;
                    } else if s.is_punct(k, b'>') {
                        angle = angle.saturating_sub(1);
                    } else if angle == 0 && s.is_punct(k, b'(') {
                        paren = Some(k);
                        break;
                    } else if angle == 0 && (s.is_punct(k, b'{') || s.toks[k].line > s.toks[i].line)
                    {
                        break;
                    }
                    k += 1;
                }
                if let Some(po) = paren
                    && po > sig_start
                {
                    let name = s
                        .slice_norm(sig_start, po - 1)
                        .replace(" . ", ".")
                        .replace(" .", ".")
                        .replace(". ", ".")
                        .replace(" <", "<")
                        .replace("< ", "<")
                        .replace(" >", ">");
                    let pclose = s.matching_close(po).unwrap_or(po);
                    let (end_line, end_byte, body_open, body_close) =
                        kt_fun_end(s, pclose + 1, s.toks[pclose].line);
                    let kind = if in_type {
                        DefinitionKind::Method
                    } else {
                        DefinitionKind::Function
                    };
                    let (start_line, start_byte) = s.attach_leading(s.toks[i].line, true);
                    out.push(RawDef {
                        kind,
                        label: format!("fun {name}"),
                        name,
                        start_line,
                        end_line,
                        start_byte,
                        end_byte,
                        name_at: s.toks[sig_start].start,
                        order,
                    });
                    order += 1;
                    if let (Some(bo), Some(bc)) = (body_open, body_close) {
                        scopes.push((bc, KtScopeKind::Function));
                        i = bo + 1;
                        continue;
                    }
                    i = pclose + 1;
                    continue;
                }
            }
            "val" | "var" => {
                let is_const =
                    i > 0 && s.is(i - 1, "const") && s.toks[i - 1].line == s.toks[i].line;
                if (is_const && in_object_or_top) || top_level {
                    // Parse `[Receiver.]name` up to `:` or `=`
                    let sig_start = i + 1;
                    let mut k = sig_start;
                    let mut angle = 0usize;
                    while k < s.toks.len() && s.toks[k].line == s.toks[i].line {
                        if s.is_punct(k, b'<') {
                            angle += 1;
                        } else if s.is_punct(k, b'>') {
                            angle = angle.saturating_sub(1);
                        } else if angle == 0 && (s.is_punct(k, b':') || s.is_punct(k, b'=')) {
                            break;
                        }
                        k += 1;
                    }
                    if k > sig_start {
                        let name = s
                            .slice_norm(sig_start, k - 1)
                            .replace(" . ", ".")
                            .replace(" .", ".")
                            .replace(". ", ".");
                        let (mut end_line, mut end_byte, mut next_i) =
                            kt_stmt_or_body_end(s, k, s.toks[i].line);
                        // Attach trailing Kotlin property accessors `get()` / `set(...)`
                        while next_i < s.toks.len()
                            && s.is_word(next_i)
                            && matches!(s.text(next_i), "get" | "set")
                            && s.is_punct(next_i + 1, b'(')
                        {
                            let pc = s.matching_close(next_i + 1).unwrap_or(next_i + 1);
                            let (el, eb, ni) = kt_accessor_end(s, pc + 1, s.toks[next_i].line);
                            end_line = el;
                            end_byte = eb;
                            next_i = ni;
                        }
                        let (kind, kw_label) = if is_const {
                            (DefinitionKind::Constant, "const val")
                        } else if kw == "val" {
                            (DefinitionKind::Constant, "val")
                        } else {
                            (DefinitionKind::Static, "var")
                        };
                        let (start_line, start_byte) = s.attach_leading(s.toks[i].line, true);
                        out.push(RawDef {
                            kind,
                            label: format!("{kw_label} {name}"),
                            name,
                            start_line,
                            end_line,
                            start_byte,
                            end_byte,
                            name_at: s.toks[sig_start].start,
                            order,
                        });
                        order += 1;
                        i = next_i;
                        continue;
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }
    out
}

fn kt_type_end(s: &Stream, mut k: usize) -> (u32, u32, Option<(usize, usize)>) {
    let mut last_ln = s.toks[k.saturating_sub(1)].line;
    let mut paren = 0usize;
    while k < s.toks.len() {
        if s.is_punct(k, b'(') {
            paren += 1;
            last_ln = s.toks[k].line;
        } else if s.is_punct(k, b')') {
            paren = paren.saturating_sub(1);
            last_ln = s.toks[k].line;
        } else if paren > 0 {
            last_ln = s.toks[k].line;
        } else {
            if s.is_punct(k, b'{')
                && let Some(c) = s.matching_close(k)
            {
                return (s.toks[c].line, s.toks[c].end, Some((k, c)));
            }
            if s.toks[k].line > last_ln {
                return (last_ln, s.line_end_byte(last_ln), None);
            }
            if s.is_punct(k, b':') || s.is_punct(k, b',') {
                // Allow a supertype list to wrap onto the next line.
                if k + 1 < s.toks.len() && s.toks[k + 1].line == last_ln + 1 {
                    last_ln = s.toks[k + 1].line;
                }
            }
        }
        k += 1;
    }
    (last_ln, s.line_end_byte(last_ln), None)
}

fn kt_fun_end(s: &Stream, mut k: usize, start_ln: u32) -> (u32, u32, Option<usize>, Option<usize>) {
    while k < s.toks.len() {
        if s.is_punct(k, b'{')
            && let Some(c) = s.matching_close(k)
        {
            return (s.toks[c].line, s.toks[c].end, Some(k), Some(c));
        }
        if s.is_punct(k, b'=') {
            let (el, eb, _) = kt_accessor_end(s, k, start_ln);
            return (el, eb, None, None);
        }
        if s.toks[k].line > start_ln {
            return (start_ln, s.line_end_byte(start_ln), None, None);
        }
        k += 1;
    }
    (start_ln, s.line_end_byte(start_ln), None, None)
}

fn kt_stmt_or_body_end(s: &Stream, mut k: usize, start_ln: u32) -> (u32, u32, usize) {
    let mut paren = 0usize;
    while k < s.toks.len() {
        if s.is_punct(k, b'(') {
            paren += 1;
        } else if s.is_punct(k, b')') {
            paren = paren.saturating_sub(1);
        } else if paren == 0 && s.is_punct(k, b'{') {
            if let Some(c) = s.matching_close(k) {
                return (s.toks[c].line, s.toks[c].end, c + 1);
            }
        } else if paren == 0 && s.toks[k].line > start_ln {
            return (start_ln, s.line_end_byte(start_ln), k);
        }
        k += 1;
    }
    (start_ln, s.line_end_byte(start_ln), k)
}

fn kt_accessor_end(s: &Stream, mut k: usize, start_ln: u32) -> (u32, u32, usize) {
    // Handle `= when (...) { ... }` or `{ ... }` or single-line `= expr`
    let mut paren = 0usize;
    while k < s.toks.len() {
        if s.is_punct(k, b'(') {
            paren += 1;
        } else if s.is_punct(k, b')') {
            paren = paren.saturating_sub(1);
        } else if paren == 0 && s.is_punct(k, b'{') {
            if let Some(c) = s.matching_close(k) {
                return (s.toks[c].line, s.toks[c].end, c + 1);
            }
        } else if paren == 0 && s.toks[k].line > start_ln {
            return (start_ln, s.line_end_byte(start_ln), k);
        }
        k += 1;
    }
    (start_ln, s.line_end_byte(start_ln), k)
}

// ---------------------------------------------------------------------------
// 9. JavaScript / TypeScript / TSX
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum JsScopeKind {
    Namespace,
    Class,
    Interface,
    Function,
    ExprClass, // anonymous / class expression — members are NOT definitions
}

fn extract_js_ts(s: &Stream, is_ts: bool) -> Vec<RawDef> {
    let mut out = Vec::new();
    let mut order = 0u32;
    let mut scopes: Vec<(usize, JsScopeKind)> = Vec::new();
    let mut i = 0;

    while i < s.toks.len() {
        while scopes.last().is_some_and(|&(end, _)| i > end) {
            scopes.pop();
        }
        if s.is_punct(i, b'}') {
            i += 1;
            continue;
        }
        let top = scopes.last().map(|&(_, k)| k);
        if scopes.iter().any(|&(_, k)| k == JsScopeKind::ExprClass) {
            i += 1;
            continue;
        }

        let in_module_level = matches!(top, None | Some(JsScopeKind::Namespace));
        let in_class = top == Some(JsScopeKind::Class);
        let in_interface = top == Some(JsScopeKind::Interface);

        let kw = if s.is_word(i) { s.text(i) } else { "" };

        // Class expression `=> class { ... }` or `return class { ... }` or `= class { ... }`: skip its body!
        if kw == "class"
            && (!s.is_word(i + 1)
                || (i > 0
                    && (s.is_punct(i - 1, b'=')
                        || s.is_punct(i - 1, b'>')
                        || s.is(i - 1, "return"))))
            && let Some((open, close)) = find_next_brace_pair(s, i + 1)
        {
            scopes.push((close, JsScopeKind::ExprClass));
            i = open + 1;
            continue;
        }

        let item_start = js_item_start(s, i);

        // Class / Interface members
        if in_class || in_interface {
            if let Some(next_i) = try_js_member(s, i, in_interface, &mut out, &mut order) {
                i = next_i;
                continue;
            }
            i += 1;
            continue;
        }

        match kw {
            "namespace" | "module" if is_ts && s.is_word(i + 1) => {
                if let Some((open, close)) = find_next_brace_pair(s, i + 2) {
                    let name = s.text(i + 1);
                    let (start_line, start_byte) = s.attach_leading(s.toks[item_start].line, true);
                    out.push(RawDef {
                        kind: DefinitionKind::Module,
                        name: name.to_owned(),
                        label: format!("{kw} {name}"),
                        start_line,
                        end_line: s.toks[close].line,
                        start_byte,
                        end_byte: s.toks[close].end,
                        name_at: s.toks[i + 1].start,
                        order,
                    });
                    order += 1;
                    scopes.push((close, JsScopeKind::Namespace));
                    i = open + 1;
                    continue;
                }
            }
            "interface" if is_ts && s.is_word(i + 1) => {
                if let Some((open, close)) = find_next_brace_pair(s, i + 2) {
                    let name = s.text(i + 1);
                    let (start_line, start_byte) = s.attach_leading(s.toks[item_start].line, true);
                    out.push(RawDef {
                        kind: DefinitionKind::Interface,
                        name: name.to_owned(),
                        label: format!("interface {name}"),
                        start_line,
                        end_line: s.toks[close].line,
                        start_byte,
                        end_byte: s.toks[close].end,
                        name_at: s.toks[i + 1].start,
                        order,
                    });
                    order += 1;
                    scopes.push((close, JsScopeKind::Interface));
                    i = open + 1;
                    continue;
                }
            }
            "type" if is_ts && in_module_level && s.is_word(i + 1) => {
                let name = s.text(i + 1);
                let end_idx = find_js_decl_end(s, i + 1);
                let (start_line, start_byte) = s.attach_leading(s.toks[item_start].line, true);
                out.push(RawDef {
                    kind: DefinitionKind::TypeAlias,
                    name: name.to_owned(),
                    label: format!("type {name}"),
                    start_line,
                    end_line: s.toks[end_idx].line,
                    start_byte,
                    end_byte: s.toks[end_idx].end,
                    name_at: s.toks[i + 1].start,
                    order,
                });
                order += 1;
                i = end_idx + 1;
                continue;
            }
            "enum" if is_ts && s.is_word(i + 1) => {
                if let Some((_open, close)) = find_next_brace_pair(s, i + 2) {
                    let name = s.text(i + 1);
                    let (start_line, start_byte) = s.attach_leading(s.toks[item_start].line, true);
                    out.push(RawDef {
                        kind: DefinitionKind::Enum,
                        name: name.to_owned(),
                        label: format!("enum {name}"),
                        start_line,
                        end_line: s.toks[close].line,
                        start_byte,
                        end_byte: s.toks[close].end,
                        name_at: s.toks[i + 1].start,
                        order,
                    });
                    order += 1;
                    i = close + 1;
                    continue;
                }
            }
            "class" if s.is_word(i + 1) => {
                let is_abstract =
                    i > 0 && s.is(i - 1, "abstract") && s.toks[i - 1].line == s.toks[i].line;
                if let Some((open, close)) = find_next_brace_pair(s, i + 2) {
                    let name = s.text(i + 1);
                    let label = if is_abstract {
                        format!("abstract class {name}")
                    } else {
                        format!("class {name}")
                    };
                    let (start_line, start_byte) = s.attach_leading(s.toks[item_start].line, true);
                    out.push(RawDef {
                        kind: DefinitionKind::Class,
                        name: name.to_owned(),
                        label,
                        start_line,
                        end_line: s.toks[close].line,
                        start_byte,
                        end_byte: s.toks[close].end,
                        name_at: s.toks[i + 1].start,
                        order,
                    });
                    order += 1;
                    scopes.push((close, JsScopeKind::Class));
                    i = open + 1;
                    continue;
                }
            }
            "function" => {
                let is_gen = s.is_punct(i + 1, b'*');
                let nidx = if is_gen { i + 2 } else { i + 1 };
                if s.is_word(nidx) {
                    let name = s.text(nidx);
                    if let Some((open, close)) = find_next_brace_pair(s, nidx + 1) {
                        let (start_line, start_byte) =
                            s.attach_leading(s.toks[item_start].line, true);
                        let kw_label = if is_gen { "function*" } else { "function" };
                        out.push(RawDef {
                            kind: DefinitionKind::Function,
                            name: name.to_owned(),
                            label: format!("{kw_label} {name}"),
                            start_line,
                            end_line: s.toks[close].line,
                            start_byte,
                            end_byte: s.toks[close].end,
                            name_at: s.toks[nidx].start,
                            order,
                        });
                        order += 1;
                        scopes.push((close, JsScopeKind::Function));
                        i = open + 1;
                        continue;
                    }
                }
            }
            "const" if in_module_level && s.is_word(i + 1) => {
                let name = s.text(i + 1);
                let end_idx = find_js_decl_end(s, i + 1);
                // Check if RHS is an arrow function `=>` or `function` at depth 0
                let is_fn_val = js_const_rhs_is_fn(s, i + 2, end_idx);
                let kind = if is_fn_val {
                    DefinitionKind::Function
                } else {
                    DefinitionKind::Constant
                };
                let (start_line, start_byte) = s.attach_leading(s.toks[item_start].line, true);
                out.push(RawDef {
                    kind,
                    name: name.to_owned(),
                    label: format!("const {name}"),
                    start_line,
                    end_line: s.toks[end_idx].line,
                    start_byte,
                    end_byte: s.toks[end_idx].end,
                    name_at: s.toks[i + 1].start,
                    order,
                });
                order += 1;
                // Skip over RHS body (do not descend into class expressions inside `const factory = () => class { ... }`)
                i = end_idx + 1;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    out
}

fn js_item_start(s: &Stream, idx: usize) -> usize {
    let line = s.toks[idx].line;
    let mut k = idx;
    while k > 0 && s.toks[k - 1].line == line {
        if s.is_word(k - 1)
            && matches!(
                s.text(k - 1),
                "export" | "default" | "declare" | "abstract" | "async"
            )
        {
            k -= 1;
        } else {
            break;
        }
    }
    k
}

fn js_prev_continues(s: &Stream, idx: usize) -> bool {
    if s.is_word(idx) {
        return matches!(
            s.text(idx),
            "extends"
                | "implements"
                | "typeof"
                | "keyof"
                | "readonly"
                | "infer"
                | "new"
                | "return"
                | "await"
                | "async"
                | "in"
                | "of"
                | "as"
                | "satisfies"
                | "is"
        );
    }
    let t = s.text(idx);
    if t.len() == 1 {
        let b = t.as_bytes()[0];
        if matches!(
            b,
            b'=' | b':'
                | b','
                | b'.'
                | b'?'
                | b'|'
                | b'&'
                | b'+'
                | b'-'
                | b'*'
                | b'/'
                | b'%'
                | b'^'
                | b'!'
                | b'~'
                | b'<'
        ) {
            return true;
        }
        if b == b'>' && s.is_arrow_gt(idx) {
            return true;
        }
    }
    false
}

fn js_next_continues(s: &Stream, idx: usize) -> bool {
    if s.is_word(idx) {
        return matches!(s.text(idx), "extends" | "implements" | "as" | "satisfies");
    }
    let t = s.text(idx);
    if t.len() == 1 {
        return matches!(
            t.as_bytes()[0],
            b'.' | b'?' | b':' | b'|' | b'&' | b'+' | b'-' | b'*' | b'/' | b'='
        );
    }
    false
}

fn find_js_decl_end(s: &Stream, start: usize) -> usize {
    if start >= s.toks.len() {
        return s.toks.len().saturating_sub(1);
    }
    let mut k = start;
    let mut paren = 0usize;
    let mut brace = 0usize;
    let mut bracket = 0usize;
    while k < s.toks.len() {
        if paren == 0
            && brace == 0
            && bracket == 0
            && k > start
            && s.toks[k].line > s.toks[k - 1].line
            && !js_prev_continues(s, k - 1)
            && !js_next_continues(s, k)
        {
            return k - 1;
        }
        if s.is_punct(k, b'(') {
            paren += 1;
        } else if s.is_punct(k, b')') {
            paren = paren.saturating_sub(1);
        } else if s.is_punct(k, b'{') {
            brace += 1;
        } else if s.is_punct(k, b'}') {
            if brace == 0 {
                return k.saturating_sub(1);
            }
            brace -= 1;
        } else if s.is_punct(k, b'[') {
            bracket += 1;
        } else if s.is_punct(k, b']') {
            bracket = bracket.saturating_sub(1);
        } else if paren == 0 && brace == 0 && bracket == 0 && s.is_punct(k, b';') {
            return k;
        }
        k += 1;
    }
    s.toks.len().saturating_sub(1)
}

fn js_const_rhs_is_fn(s: &Stream, mut k: usize, end: usize) -> bool {
    // Advance to `=`
    let mut depth = 0usize;
    while k <= end {
        if s.is_punct(k, b'(') || s.is_punct(k, b'<') || s.is_punct(k, b'{') {
            depth += 1;
        } else if s.is_punct(k, b')')
            || (s.is_punct(k, b'>') && !s.is_arrow_gt(k))
            || s.is_punct(k, b'}')
        {
            depth = depth.saturating_sub(1);
        } else if depth == 0 && s.is_punct(k, b'=') && !s.is_punct(k + 1, b'>') {
            k += 1;
            break;
        }
        k += 1;
    }
    if k > end {
        return false;
    }
    if s.is(k, "async") {
        k += 1;
    }
    if s.is(k, "function") {
        return true;
    }
    // Check for arrow `(...) =>` or `x =>` at depth 0
    if s.is_punct(k, b'<')
        && let Some(c) = s.matching_close(k)
    {
        k = c + 1;
    }
    if s.is_punct(k, b'(')
        && let Some(pc) = s.matching_close(k)
    {
        k = pc + 1;
        // Skip optional TS return type `: Promise<void>`
        let mut d = 0usize;
        while k <= end {
            if s.is_punct(k, b'<') || s.is_punct(k, b'(') || s.is_punct(k, b'{') {
                d += 1;
            } else if (s.is_punct(k, b'>') && !s.is_arrow_gt(k))
                || s.is_punct(k, b')')
                || s.is_punct(k, b'}')
            {
                d = d.saturating_sub(1);
            } else if d == 0 && s.is_punct(k, b'=') && s.is_punct(k + 1, b'>') {
                return true;
            } else if d == 0 && s.is_punct(k, b';') {
                return false;
            }
            k += 1;
        }
    } else if s.is_word(k) && s.is_punct(k + 1, b'=') && s.is_punct(k + 2, b'>') {
        return true;
    }
    false
}

fn try_js_member(
    s: &Stream,
    stmt_start: usize,
    in_interface: bool,
    out: &mut Vec<RawDef>,
    order: &mut u32,
) -> Option<usize> {
    let mut k = stmt_start;
    let mut accessor: Option<&str> = None;

    // Modifiers (`public`, `private`, `protected`, `static`, `readonly`, `abstract`, `override`, `async`, `get`, `set`)
    while k < s.toks.len() && s.is_word(k) {
        let w = s.text(k);
        if matches!(
            w,
            "public"
                | "private"
                | "protected"
                | "static"
                | "readonly"
                | "abstract"
                | "override"
                | "async"
        ) {
            k += 1;
        } else if matches!(w, "get" | "set") && s.is_word(k + 1) && !s.is_punct(k + 1, b'(') {
            accessor = Some(w);
            k += 1;
        } else {
            break;
        }
    }

    if !s.is_word(k) {
        return None;
    }
    let name_idx = k;
    let name = s.text(name_idx);
    k += 1;
    // Skip optional `?` or `<...>`
    if s.is_punct(k, b'?') {
        k += 1;
    }
    if s.is_punct(k, b'<')
        && let Some(c) = s.matching_close(k)
    {
        k = c + 1;
    }

    // Method: `name(...) [: Ret] { ... }` or `name(...): Ret;`
    if s.is_punct(k, b'(')
        && let Some(pc) = s.matching_close(k)
    {
        let mut scan = pc + 1;
        let mut angle = 0usize;
        let mut paren = 0usize;
        let mut end_idx = pc;
        while scan < s.toks.len() {
            if s.is_punct(scan, b'<') {
                angle += 1;
            } else if s.is_punct(scan, b'>') && !s.is_arrow_gt(scan) {
                angle = angle.saturating_sub(1);
            } else if s.is_punct(scan, b'(') {
                paren += 1;
            } else if s.is_punct(scan, b')') {
                paren = paren.saturating_sub(1);
            } else if angle == 0 && paren == 0 {
                if s.is_punct(scan, b'{') {
                    end_idx = s.matching_close(scan).unwrap_or(s.toks.len() - 1);
                    break;
                }
                if s.is_punct(scan, b';') {
                    end_idx = scan;
                    break;
                }
            }
            scan += 1;
        }
        let (kind, label) = if name == "constructor" && !in_interface && accessor.is_none() {
            (DefinitionKind::Constructor, "constructor".to_owned())
        } else if let Some(acc) = accessor {
            (DefinitionKind::Method, format!("{acc} {name}"))
        } else {
            (DefinitionKind::Method, format!("{name}()"))
        };
        let (start_line, start_byte) = s.attach_leading(s.toks[stmt_start].line, true);
        out.push(RawDef {
            kind,
            name: name.to_owned(),
            label,
            start_line,
            end_line: s.toks[end_idx].line,
            start_byte,
            end_byte: s.toks[end_idx].end,
            name_at: s.toks[name_idx].start,
            order: *order,
        });
        *order += 1;
        return Some(end_idx + 1);
    }

    // Class field: `onChange = () => { ... };` vs `private blobs: Blobs = new Map();`
    let end_idx = find_js_decl_end(s, k);
    if !in_interface && js_const_rhs_is_fn(s, k, end_idx) {
        let (start_line, start_byte) = s.attach_leading(s.toks[stmt_start].line, true);
        out.push(RawDef {
            kind: DefinitionKind::Method,
            name: name.to_owned(),
            label: format!("{name}()"),
            start_line,
            end_line: s.toks[end_idx].line,
            start_byte,
            end_byte: s.toks[end_idx].end,
            name_at: s.toks[name_idx].start,
            order: *order,
        });
        *order += 1;
    }
    Some(end_idx + 1)
}

// ---------------------------------------------------------------------------
// 10-23. New code & schema languages
// ---------------------------------------------------------------------------

fn extract_sql(s: &Stream) -> Vec<RawDef> {
    let mut out = Vec::new();
    let mut order = 0u32;
    let mut i = 0;
    while i < s.toks.len() {
        if s.is_word(i) && s.text(i).eq_ignore_ascii_case("create") {
            let start_i = i;
            let mut k = i + 1;
            // Skip `OR REPLACE`, `TEMP`, `TEMPORARY`, `UNIQUE`, `MATERIALIZED`
            while k < s.toks.len() && s.is_word(k) {
                let w = s.text(k).to_ascii_lowercase();
                if matches!(
                    w.as_str(),
                    "or" | "replace" | "temp" | "temporary" | "unique" | "materialized"
                ) {
                    k += 1;
                } else {
                    break;
                }
            }
            if k < s.toks.len() && s.is_word(k) {
                let obj = s.text(k).to_ascii_lowercase();
                let kind = match obj.as_str() {
                    "table" | "view" => Some(DefinitionKind::Struct),
                    "function" | "procedure" | "trigger" => Some(DefinitionKind::Function),
                    "schema" => Some(DefinitionKind::Module),
                    "type" => Some(DefinitionKind::TypeAlias),
                    "index" => Some(DefinitionKind::Constant),
                    _ => None,
                };
                if let Some(kind) = kind {
                    let mut n = k + 1;
                    // Skip `IF NOT EXISTS` or `CONCURRENTLY`
                    while n < s.toks.len() && s.is_word(n) {
                        let w = s.text(n).to_ascii_lowercase();
                        if matches!(w.as_str(), "if" | "not" | "exists" | "concurrently") {
                            n += 1;
                        } else {
                            break;
                        }
                    }
                    if n < s.toks.len() && (s.is_word(n) || s.toks[n].kind == TokKind::String) {
                        let ns = n;
                        let mut ne = n;
                        if ne + 2 < s.toks.len() && s.is_punct(ne + 1, b'.') {
                            ne += 2;
                        }
                        let name = s.slice_norm(ns, ne).replace(" . ", ".");
                        let end_idx = find_semi_or_block_end(s, ne + 1);
                        let (start_line, start_byte) =
                            s.attach_leading(s.toks[start_i].line, false);
                        out.push(RawDef {
                            kind,
                            label: format!("{obj} {name}"),
                            name,
                            start_line,
                            end_line: s.toks[end_idx].line,
                            start_byte,
                            end_byte: s.toks[end_idx].end,
                            name_at: s.toks[ns].start,
                            order,
                        });
                        order += 1;
                        i = end_idx + 1;
                        continue;
                    }
                }
            }
        }
        i += 1;
    }
    out
}

fn extract_ruby(s: &Stream) -> Vec<RawDef> {
    let mut out = Vec::new();
    let mut order = 0u32;
    // Block stack: (Option<index into out>, is_container)
    let mut stack: Vec<(Option<usize>, bool)> = Vec::new();
    let mut i = 0;

    while i < s.toks.len() {
        let w = if s.is_word(i) { s.text(i) } else { "" };
        let at_line_start = i == 0 || s.toks[i - 1].line < s.toks[i].line;
        match w {
            "module" | "class" if s.is_word(i + 1) => {
                let mut ne = i + 1;
                while ne + 2 < s.toks.len()
                    && s.is_punct(ne + 1, b':')
                    && s.is_punct(ne + 2, b':')
                    && s.is_word(ne + 3)
                {
                    ne += 3;
                }
                let name = s.slice_norm(i + 1, ne).replace(" :: ", "::");
                let kind = if w == "module" {
                    DefinitionKind::Module
                } else {
                    DefinitionKind::Class
                };
                let (start_line, start_byte) = s.attach_leading(s.toks[i].line, false);
                let idx = out.len();
                out.push(RawDef {
                    kind,
                    label: format!("{w} {name}"),
                    name,
                    start_line,
                    end_line: s.toks[i].line,
                    start_byte,
                    end_byte: s.line_end_byte(s.toks[i].line),
                    name_at: s.toks[i + 1].start,
                    order,
                });
                order += 1;
                stack.push((Some(idx), true));
                i = ne + 1;
                continue;
            }
            "def" if s.is_word(i + 1) => {
                let mut ne = i + 1;
                if s.is_punct(ne + 1, b'.') && s.is_word(ne + 2) {
                    ne += 2;
                }
                let name = s.slice_norm(i + 1, ne).replace(" . ", ".");
                let in_container = stack.last().is_some_and(|&(_, c)| c);
                let kind = if name == "initialize" {
                    DefinitionKind::Constructor
                } else if in_container {
                    DefinitionKind::Method
                } else {
                    DefinitionKind::Function
                };
                let (start_line, start_byte) = s.attach_leading(s.toks[i].line, false);
                let idx = out.len();
                out.push(RawDef {
                    kind,
                    label: format!("def {name}"),
                    name,
                    start_line,
                    end_line: s.toks[i].line,
                    start_byte,
                    end_byte: s.line_end_byte(s.toks[i].line),
                    name_at: s.toks[i + 1].start,
                    order,
                });
                order += 1;
                stack.push((Some(idx), false));
                i = ne + 1;
                continue;
            }
            "if" | "unless" | "while" | "until" | "for" | "case" | "begin" if at_line_start => {
                stack.push((None, false));
            }
            "do" => {
                stack.push((None, false));
            }
            "end" => {
                if let Some((Some(idx), _)) = stack.pop() {
                    out[idx].end_line = s.toks[i].line;
                    out[idx].end_byte = s.toks[i].end;
                }
            }
            _ if at_line_start
                && is_python_constant_name(w)
                && s.is_punct(i + 1, b'=')
                && !s.is_punct(i + 2, b'=')
                && stack.iter().all(|&(_, c)| c) =>
            {
                let ln = s.toks[i].line;
                let (start_line, start_byte) = s.attach_leading(ln, false);
                out.push(RawDef {
                    kind: DefinitionKind::Constant,
                    name: w.to_owned(),
                    label: w.to_owned(),
                    start_line,
                    end_line: ln,
                    start_byte,
                    end_byte: s.line_end_byte(ln),
                    name_at: s.toks[i].start,
                    order,
                });
                order += 1;
            }
            _ => {}
        }
        i += 1;
    }
    out
}

fn extract_protobuf(s: &Stream) -> Vec<RawDef> {
    let mut out = Vec::new();
    let mut order = 0u32;
    let mut i = 0;
    while i < s.toks.len() {
        let kw = if s.is_word(i) { s.text(i) } else { "" };
        match kw {
            "message" | "enum" | "service" | "oneof" if s.is_word(i + 1) => {
                let name = s.text(i + 1);
                if let Some((open, close)) = find_next_brace_pair(s, i + 2) {
                    let kind = match kw {
                        "message" => DefinitionKind::Struct,
                        "enum" => DefinitionKind::Enum,
                        "service" => DefinitionKind::Interface,
                        _ => DefinitionKind::Union,
                    };
                    let (start_line, start_byte) = s.attach_leading(s.toks[i].line, false);
                    out.push(RawDef {
                        kind,
                        name: name.to_owned(),
                        label: format!("{kw} {name}"),
                        start_line,
                        end_line: s.toks[close].line,
                        start_byte,
                        end_byte: s.toks[close].end,
                        name_at: s.toks[i + 1].start,
                        order,
                    });
                    order += 1;
                    i = open + 1;
                    continue;
                }
            }
            "rpc" if s.is_word(i + 1) => {
                let name = s.text(i + 1);
                let end_idx = find_semi_or_block_end(s, i + 2);
                let (start_line, start_byte) = s.attach_leading(s.toks[i].line, false);
                out.push(RawDef {
                    kind: DefinitionKind::Method,
                    name: name.to_owned(),
                    label: format!("rpc {name}"),
                    start_line,
                    end_line: s.toks[end_idx].line,
                    start_byte,
                    end_byte: s.toks[end_idx].end,
                    name_at: s.toks[i + 1].start,
                    order,
                });
                order += 1;
                i = end_idx + 1;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    out
}

fn extract_zig(s: &Stream) -> Vec<RawDef> {
    let mut out = Vec::new();
    let mut order = 0u32;
    let mut scopes: Vec<(usize, bool, bool)> = Vec::new(); // (end, is_type, is_fn)
    let mut i = 0;

    while i < s.toks.len() {
        while scopes.last().is_some_and(|&(end, _, _)| i > end) {
            scopes.pop();
        }
        let in_fn = scopes.iter().any(|&(_, _, f)| f);
        let in_type = scopes.last().is_some_and(|&(_, t, _)| t);
        let kw = if s.is_word(i) { s.text(i) } else { "" };

        match kw {
            "const" | "var" if !in_fn && s.is_word(i + 1) => {
                let name = s.text(i + 1);
                // Check `const Name = [packed|extern] struct|enum|union { ... };`
                let mut eq = i + 2;
                while eq < s.toks.len() && !s.is_punct(eq, b'=') && !s.is_punct(eq, b';') {
                    eq += 1;
                }
                if s.is_punct(eq, b'=') {
                    let mut rhs = eq + 1;
                    while rhs < s.toks.len()
                        && s.is_word(rhs)
                        && matches!(s.text(rhs), "packed" | "extern")
                    {
                        rhs += 1;
                    }
                    let type_kw = if s.is_word(rhs) { s.text(rhs) } else { "" };
                    if matches!(type_kw, "struct" | "enum" | "union")
                        && let Some((open, close)) = find_next_brace_pair(s, rhs + 1)
                    {
                        let end_idx = if s.is_punct(close + 1, b';') {
                            close + 1
                        } else {
                            close
                        };
                        let kind = match type_kw {
                            "struct" => DefinitionKind::Struct,
                            "enum" => DefinitionKind::Enum,
                            _ => DefinitionKind::Union,
                        };
                        let (start_line, start_byte) = s.attach_leading(s.toks[i].line, false);
                        out.push(RawDef {
                            kind,
                            name: name.to_owned(),
                            label: format!("{type_kw} {name}"),
                            start_line,
                            end_line: s.toks[end_idx].line,
                            start_byte,
                            end_byte: s.toks[end_idx].end,
                            name_at: s.toks[i + 1].start,
                            order,
                        });
                        order += 1;
                        scopes.push((close, true, false));
                        i = open + 1;
                        continue;
                    }
                    let end_idx = find_semi_or_block_end(s, eq + 1);
                    let kind = if kw == "const" {
                        DefinitionKind::Constant
                    } else {
                        DefinitionKind::Static
                    };
                    let (start_line, start_byte) = s.attach_leading(s.toks[i].line, false);
                    out.push(RawDef {
                        kind,
                        name: name.to_owned(),
                        label: format!("{kw} {name}"),
                        start_line,
                        end_line: s.toks[end_idx].line,
                        start_byte,
                        end_byte: s.toks[end_idx].end,
                        name_at: s.toks[i + 1].start,
                        order,
                    });
                    order += 1;
                    i = end_idx + 1;
                    continue;
                }
            }
            "fn" if !in_fn && s.is_word(i + 1) => {
                let name = s.text(i + 1);
                if let Some((open, close)) = find_next_brace_pair(s, i + 2) {
                    let kind = if in_type {
                        DefinitionKind::Method
                    } else {
                        DefinitionKind::Function
                    };
                    let (start_line, start_byte) = s.attach_leading(s.toks[i].line, false);
                    out.push(RawDef {
                        kind,
                        name: name.to_owned(),
                        label: format!("fn {name}"),
                        start_line,
                        end_line: s.toks[close].line,
                        start_byte,
                        end_byte: s.toks[close].end,
                        name_at: s.toks[i + 1].start,
                        order,
                    });
                    order += 1;
                    scopes.push((close, false, true));
                    i = open + 1;
                    continue;
                }
            }
            "test" if !in_fn && i + 1 < s.toks.len() && s.toks[i + 1].kind == TokKind::String => {
                let name = s.text(i + 1);
                if let Some((open, close)) = find_next_brace_pair(s, i + 2) {
                    let (start_line, start_byte) = s.attach_leading(s.toks[i].line, false);
                    out.push(RawDef {
                        kind: DefinitionKind::Function,
                        name: name.to_owned(),
                        label: format!("test {name}"),
                        start_line,
                        end_line: s.toks[close].line,
                        start_byte,
                        end_byte: s.toks[close].end,
                        name_at: s.toks[i + 1].start,
                        order,
                    });
                    order += 1;
                    scopes.push((close, false, true));
                    i = open + 1;
                    continue;
                }
            }
            _ => {}
        }
        i += 1;
    }
    out
}

fn extract_csharp(s: &Stream) -> Vec<RawDef> {
    let mut out = Vec::new();
    let mut order = 0u32;
    let mut scopes: Vec<(usize, Option<String>)> = Vec::new(); // (end, Some(type_name) if type)
    let mut i = 0;

    while i < s.toks.len() {
        while scopes.last().is_some_and(|&(end, _)| i > end) {
            scopes.pop();
        }
        if s.is_punct(i, b'}') {
            i += 1;
            continue;
        }
        if s.is_punct(i, b'#') {
            let ln = s.toks[i].line;
            while i < s.toks.len() && s.toks[i].line == ln {
                i += 1;
            }
            continue;
        }
        // Skip `[Attribute]`
        if s.is_punct(i, b'[')
            && let Some(c) = s.matching_close(i)
        {
            i = c + 1;
            continue;
        }
        if s.is(i, "using") {
            let end = find_semi_or_block_end(s, i + 1);
            i = end + 1;
            continue;
        }
        if s.is(i, "namespace") && s.is_word(i + 1) {
            let mut ne = i + 1;
            while ne + 2 < s.toks.len() && s.is_punct(ne + 1, b'.') && s.is_word(ne + 2) {
                ne += 2;
            }
            let name = s.slice_norm(i + 1, ne).replace(" . ", ".");
            if let Some((open, close)) = find_next_brace_pair(s, ne + 1) {
                let (start_line, start_byte) = s.attach_leading(s.toks[i].line, true);
                out.push(RawDef {
                    kind: DefinitionKind::Module,
                    label: format!("namespace {name}"),
                    name,
                    start_line,
                    end_line: s.toks[close].line,
                    start_byte,
                    end_byte: s.toks[close].end,
                    name_at: s.toks[i + 1].start,
                    order,
                });
                order += 1;
                scopes.push((close, None));
                i = open + 1;
                continue;
            } else {
                // File-scoped `namespace Foo.Bar;`
                let end_idx = find_semi_or_block_end(s, ne + 1);
                let last_line = s.lines.len() as u32;
                let (start_line, start_byte) = s.attach_leading(s.toks[i].line, true);
                out.push(RawDef {
                    kind: DefinitionKind::Module,
                    label: format!("namespace {name}"),
                    name,
                    start_line,
                    end_line: last_line,
                    start_byte,
                    end_byte: s.line_end_byte(last_line),
                    name_at: s.toks[i + 1].start,
                    order,
                });
                order += 1;
                i = end_idx + 1;
                continue;
            }
        }

        let stmt_start = i;
        let mut is_const = false;
        let mut type_kw: Option<usize> = None;
        let mut first_paren: Option<(usize, usize)> = None;
        let mut k = i;
        while k < s.toks.len() {
            if s.is_word(k) && first_paren.is_none() && type_kw.is_none() {
                match s.text(k) {
                    "const" => is_const = true,
                    "class" | "struct" | "enum" | "interface" | "record" => type_kw = Some(k),
                    _ => {}
                }
            }
            if s.is_punct(k, b'(')
                && let Some(pc) = s.matching_close(k)
            {
                if first_paren.is_none() {
                    first_paren = Some((k, pc));
                }
                k = pc + 1;
                continue;
            }
            if s.is_punct(k, b'{') {
                let close = s.matching_close(k).unwrap_or(s.toks.len() - 1);
                if let Some(tk) = type_kw
                    && s.is_word(tk + 1)
                {
                    let kw = s.text(tk);
                    let name = s.text(tk + 1);
                    let kind = match kw {
                        "struct" => DefinitionKind::Struct,
                        "enum" => DefinitionKind::Enum,
                        "interface" => DefinitionKind::Interface,
                        _ => DefinitionKind::Class,
                    };
                    let (start_line, start_byte) = s.attach_leading(s.toks[stmt_start].line, true);
                    out.push(RawDef {
                        kind,
                        name: name.to_owned(),
                        label: format!("{kw} {name}"),
                        start_line,
                        end_line: s.toks[close].line,
                        start_byte,
                        end_byte: s.toks[close].end,
                        name_at: s.toks[tk + 1].start,
                        order,
                    });
                    order += 1;
                    scopes.push((close, Some(name.to_owned())));
                    i = k + 1;
                    break;
                }
                if let Some((po, _)) = first_paren
                    && po > stmt_start
                    && s.is_word(po - 1)
                {
                    let name = s.text(po - 1);
                    let is_ctor = scopes
                        .last()
                        .and_then(|(_, t)| t.as_deref())
                        .is_some_and(|t| t == name);
                    let kind = if is_ctor {
                        DefinitionKind::Constructor
                    } else {
                        DefinitionKind::Method
                    };
                    let (start_line, start_byte) = s.attach_leading(s.toks[stmt_start].line, true);
                    out.push(RawDef {
                        kind,
                        name: name.to_owned(),
                        label: format!("{name}()"),
                        start_line,
                        end_line: s.toks[close].line,
                        start_byte,
                        end_byte: s.toks[close].end,
                        name_at: s.toks[po - 1].start,
                        order,
                    });
                    order += 1;
                }
                i = close + 1;
                break;
            }
            if s.is_punct(k, b';') {
                if is_const {
                    let (start_line, start_byte) = s.attach_leading(s.toks[stmt_start].line, true);
                    for nidx in c_like_const_names(s, stmt_start, k) {
                        let name = s.text(nidx);
                        out.push(RawDef {
                            kind: DefinitionKind::Constant,
                            name: name.to_owned(),
                            label: name.to_owned(),
                            start_line,
                            end_line: s.toks[k].line,
                            start_byte,
                            end_byte: s.toks[k].end,
                            name_at: s.toks[nidx].start,
                            order,
                        });
                        order += 1;
                    }
                }
                i = k + 1;
                break;
            }
            k += 1;
        }
        if k >= s.toks.len() {
            break;
        }
    }
    out
}

fn extract_php(s: &Stream) -> Vec<RawDef> {
    let mut out = Vec::new();
    let mut order = 0u32;
    let mut scopes: Vec<(usize, bool, bool)> = Vec::new(); // (end, is_type, is_fn)
    let mut i = 0;

    while i < s.toks.len() {
        while scopes.last().is_some_and(|&(end, _, _)| i > end) {
            scopes.pop();
        }
        let in_fn = scopes.iter().any(|&(_, _, f)| f);
        let in_type = scopes.last().is_some_and(|&(_, t, _)| t);
        let kw = if s.is_word(i) { s.text(i) } else { "" };

        match kw {
            "namespace" if !in_fn && s.is_word(i + 1) => {
                let mut ne = i + 1;
                while ne + 2 < s.toks.len() && s.is_punct(ne + 1, b'\\') && s.is_word(ne + 2) {
                    ne += 2;
                }
                let name = s.slice_norm(i + 1, ne).replace(" \\ ", "\\");
                if let Some((open, close)) = find_next_brace_pair(s, ne + 1) {
                    let (start_line, start_byte) = s.attach_leading(s.toks[i].line, false);
                    out.push(RawDef {
                        kind: DefinitionKind::Module,
                        label: format!("namespace {name}"),
                        name,
                        start_line,
                        end_line: s.toks[close].line,
                        start_byte,
                        end_byte: s.toks[close].end,
                        name_at: s.toks[i + 1].start,
                        order,
                    });
                    order += 1;
                    scopes.push((close, false, false));
                    i = open + 1;
                    continue;
                }
            }
            "class" | "interface" | "trait" | "enum" if !in_fn && s.is_word(i + 1) => {
                let name = s.text(i + 1);
                if let Some((open, close)) = find_next_brace_pair(s, i + 2) {
                    let kind = match kw {
                        "class" => DefinitionKind::Class,
                        "enum" => DefinitionKind::Enum,
                        _ => DefinitionKind::Interface,
                    };
                    let (start_line, start_byte) = s.attach_leading(s.toks[i].line, false);
                    out.push(RawDef {
                        kind,
                        name: name.to_owned(),
                        label: format!("{kw} {name}"),
                        start_line,
                        end_line: s.toks[close].line,
                        start_byte,
                        end_byte: s.toks[close].end,
                        name_at: s.toks[i + 1].start,
                        order,
                    });
                    order += 1;
                    scopes.push((close, true, false));
                    i = open + 1;
                    continue;
                }
            }
            "function" if !in_fn && s.is_word(i + 1) => {
                let name = s.text(i + 1);
                if let Some((open, close)) = find_next_brace_pair(s, i + 2) {
                    let kind = if name == "__construct" {
                        DefinitionKind::Constructor
                    } else if in_type {
                        DefinitionKind::Method
                    } else {
                        DefinitionKind::Function
                    };
                    let (start_line, start_byte) = s.attach_leading(s.toks[i].line, false);
                    out.push(RawDef {
                        kind,
                        name: name.to_owned(),
                        label: format!("function {name}"),
                        start_line,
                        end_line: s.toks[close].line,
                        start_byte,
                        end_byte: s.toks[close].end,
                        name_at: s.toks[i + 1].start,
                        order,
                    });
                    order += 1;
                    scopes.push((close, false, true));
                    i = open + 1;
                    continue;
                }
            }
            "const" if !in_fn && s.is_word(i + 1) => {
                let name = s.text(i + 1);
                let end_idx = find_semi_or_block_end(s, i + 2);
                let (start_line, start_byte) = s.attach_leading(s.toks[i].line, false);
                out.push(RawDef {
                    kind: DefinitionKind::Constant,
                    name: name.to_owned(),
                    label: format!("const {name}"),
                    start_line,
                    end_line: s.toks[end_idx].line,
                    start_byte,
                    end_byte: s.toks[end_idx].end,
                    name_at: s.toks[i + 1].start,
                    order,
                });
                order += 1;
                i = end_idx + 1;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    out
}

fn extract_lua(s: &Stream) -> Vec<RawDef> {
    let mut out = Vec::new();
    let mut order = 0u32;
    let mut stack: Vec<Option<usize>> = Vec::new();
    let mut i = 0;

    while i < s.toks.len() {
        let w = if s.is_word(i) { s.text(i) } else { "" };
        match w {
            "function" => {
                if s.is_word(i + 1) {
                    let mut ne = i + 1;
                    let mut is_method = false;
                    while ne + 2 < s.toks.len()
                        && (s.is_punct(ne + 1, b'.') || s.is_punct(ne + 1, b':'))
                        && s.is_word(ne + 2)
                    {
                        is_method = true;
                        ne += 2;
                    }
                    let name = s
                        .slice_norm(i + 1, ne)
                        .replace(" . ", ".")
                        .replace(" : ", ":");
                    let start_tok =
                        if i > 0 && s.is(i - 1, "local") && s.toks[i - 1].line == s.toks[i].line {
                            i - 1
                        } else {
                            i
                        };
                    let (start_line, start_byte) = s.attach_leading(s.toks[start_tok].line, false);
                    let idx = out.len();
                    out.push(RawDef {
                        kind: if is_method {
                            DefinitionKind::Method
                        } else {
                            DefinitionKind::Function
                        },
                        label: format!("function {name}"),
                        name,
                        start_line,
                        end_line: s.toks[i].line,
                        start_byte,
                        end_byte: s.line_end_byte(s.toks[i].line),
                        name_at: s.toks[i + 1].start,
                        order,
                    });
                    order += 1;
                    stack.push(Some(idx));
                    i = ne + 1;
                    continue;
                } else {
                    // Anonymous function
                    stack.push(None);
                }
            }
            "if" | "for" | "while" => {
                stack.push(None);
            }
            "do" => {
                // `for ... do` / `while ... do` already pushed
                if i == 0 || !matches!(s.text(i - 1), "for" | "while") {
                    // Standalone `do` block only when at start of statement
                    let prev_ln = if i > 0 { s.toks[i - 1].line } else { 0 };
                    if prev_ln < s.toks[i].line {
                        stack.push(None);
                    }
                }
            }
            "end" => {
                if let Some(Some(idx)) = stack.pop() {
                    out[idx].end_line = s.toks[i].line;
                    out[idx].end_byte = s.toks[i].end;
                }
            }
            _ => {}
        }
        i += 1;
    }
    out
}

fn extract_elixir(s: &Stream) -> Vec<RawDef> {
    let mut out = Vec::new();
    let mut order = 0u32;
    let mut stack: Vec<(Option<usize>, bool)> = Vec::new();
    let mut i = 0;

    while i < s.toks.len() {
        let w = if s.is_word(i) { s.text(i) } else { "" };
        match w {
            "defmodule" | "defprotocol" | "defimpl" if s.is_word(i + 1) => {
                let mut ne = i + 1;
                while ne + 2 < s.toks.len() && s.is_punct(ne + 1, b'.') && s.is_word(ne + 2) {
                    ne += 2;
                }
                let mut name = s.slice_norm(i + 1, ne).replace(" . ", ".");
                if w == "defimpl"
                    && s.is_punct(ne + 1, b',')
                    && s.is(ne + 2, "for")
                    && s.is_punct(ne + 3, b':')
                    && s.is_word(ne + 4)
                {
                    name = format!("{name} for {}", s.text(ne + 4));
                }
                let kind = match w {
                    "defmodule" => DefinitionKind::Module,
                    "defprotocol" => DefinitionKind::Interface,
                    _ => DefinitionKind::Impl,
                };
                let (start_line, start_byte) = s.attach_leading(s.toks[i].line, false);
                let idx = out.len();
                out.push(RawDef {
                    kind,
                    label: format!("{w} {name}"),
                    name,
                    start_line,
                    end_line: s.toks[i].line,
                    start_byte,
                    end_byte: s.line_end_byte(s.toks[i].line),
                    name_at: s.toks[i + 1].start,
                    order,
                });
                order += 1;
                stack.push((Some(idx), true));
                i = ne + 1;
                continue;
            }
            "def" | "defp" | "defmacro" | "defmacrop" if s.is_word(i + 1) => {
                let name = s.text(i + 1);
                let in_mod = stack.last().is_some_and(|&(_, c)| c);
                let kind = if matches!(w, "defmacro" | "defmacrop") {
                    DefinitionKind::Macro
                } else if in_mod {
                    DefinitionKind::Method
                } else {
                    DefinitionKind::Function
                };
                // Check for one-line `, do:` (no matching `end`)
                let ln = s.toks[i].line;
                let mut k = i + 2;
                let mut is_one_liner = false;
                while k < s.toks.len() && s.toks[k].line == ln {
                    if s.is(k, "do") && s.is_punct(k + 1, b':') {
                        is_one_liner = true;
                        break;
                    }
                    k += 1;
                }
                let (start_line, start_byte) = s.attach_leading(ln, false);
                let idx = out.len();
                out.push(RawDef {
                    kind,
                    name: name.to_owned(),
                    label: format!("{w} {name}"),
                    start_line,
                    end_line: ln,
                    start_byte,
                    end_byte: s.line_end_byte(ln),
                    name_at: s.toks[i + 1].start,
                    order,
                });
                order += 1;
                if !is_one_liner {
                    stack.push((Some(idx), false));
                }
                i += 2;
                continue;
            }
            "do" if !s.is_punct(i + 1, b':') => {
                // `do` that belongs to a `def*` already pushed; push only for `if`/`case`/`cond`/`with`/`for`/`try`/`fn`
                let line = s.toks[i].line;
                let line_has_def = (0..i)
                    .rev()
                    .take_while(|&t| s.toks[t].line == line)
                    .any(|t| {
                        s.is_word(t)
                            && matches!(
                                s.text(t),
                                "defmodule"
                                    | "defprotocol"
                                    | "defimpl"
                                    | "def"
                                    | "defp"
                                    | "defmacro"
                                    | "defmacrop"
                            )
                    });
                if !line_has_def {
                    stack.push((None, false));
                }
            }
            "fn" => {
                stack.push((None, false));
            }
            "end" => {
                if let Some((Some(idx), _)) = stack.pop() {
                    out[idx].end_line = s.toks[i].line;
                    out[idx].end_byte = s.toks[i].end;
                }
            }
            _ => {}
        }
        i += 1;
    }
    out
}

fn extract_scala(s: &Stream) -> Vec<RawDef> {
    let mut out = Vec::new();
    let mut order = 0u32;
    let mut scopes: Vec<(usize, bool, bool)> = Vec::new();
    let mut i = 0;

    while i < s.toks.len() {
        while scopes.last().is_some_and(|&(end, _, _)| i > end) {
            scopes.pop();
        }
        let in_fn = scopes.iter().any(|&(_, _, f)| f);
        let in_type = scopes.last().is_some_and(|&(_, t, _)| t);
        let kw = if s.is_word(i) { s.text(i) } else { "" };

        match kw {
            "class" | "object" | "trait" | "enum" if !in_fn && s.is_word(i + 1) => {
                let name = s.text(i + 1);
                let kind = match kw {
                    "trait" => DefinitionKind::Interface,
                    "enum" => DefinitionKind::Enum,
                    _ => DefinitionKind::Class,
                };
                let (end_line, end_byte, body) = kt_type_end(s, i + 2);
                let (start_line, start_byte) = s.attach_leading(s.toks[i].line, true);
                out.push(RawDef {
                    kind,
                    name: name.to_owned(),
                    label: format!("{kw} {name}"),
                    start_line,
                    end_line,
                    start_byte,
                    end_byte,
                    name_at: s.toks[i + 1].start,
                    order,
                });
                order += 1;
                if let Some((open, close)) = body {
                    scopes.push((close, true, false));
                    i = open + 1;
                    continue;
                }
                i += 2;
                continue;
            }
            "type" if !in_fn && s.is_word(i + 1) => {
                let name = s.text(i + 1);
                let ln = s.toks[i].line;
                let (start_line, start_byte) = s.attach_leading(ln, true);
                out.push(RawDef {
                    kind: DefinitionKind::TypeAlias,
                    name: name.to_owned(),
                    label: format!("type {name}"),
                    start_line,
                    end_line: ln,
                    start_byte,
                    end_byte: s.line_end_byte(ln),
                    name_at: s.toks[i + 1].start,
                    order,
                });
                order += 1;
            }
            "def" if !in_fn && s.is_word(i + 1) => {
                let name = s.text(i + 1);
                let mut k = i + 2;
                let mut sig_ln = s.toks[i].line;
                if s.is_punct(k, b'[')
                    && let Some(c) = s.matching_close(k)
                {
                    sig_ln = s.toks[c].line;
                    k = c + 1;
                }
                while s.is_punct(k, b'(')
                    && let Some(c) = s.matching_close(k)
                {
                    sig_ln = s.toks[c].line;
                    k = c + 1;
                }
                let (end_line, end_byte, body_open, body_close) = kt_fun_end(s, k, sig_ln);
                let kind = if in_type {
                    DefinitionKind::Method
                } else {
                    DefinitionKind::Function
                };
                let (start_line, start_byte) = s.attach_leading(s.toks[i].line, true);
                out.push(RawDef {
                    kind,
                    name: name.to_owned(),
                    label: format!("def {name}"),
                    start_line,
                    end_line,
                    start_byte,
                    end_byte,
                    name_at: s.toks[i + 1].start,
                    order,
                });
                order += 1;
                if let (Some(bo), Some(bc)) = (body_open, body_close) {
                    scopes.push((bc, false, true));
                    i = bo + 1;
                    continue;
                }
                i += 2;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    out
}

fn extract_graphql(s: &Stream) -> Vec<RawDef> {
    let mut out = Vec::new();
    let mut order = 0u32;
    let mut i = 0;

    while i < s.toks.len() {
        let kw = if s.is_word(i) { s.text(i) } else { "" };
        match kw {
            "type" | "input" | "interface" | "enum" | "query" | "mutation" | "subscription"
            | "fragment"
                if s.is_word(i + 1) =>
            {
                let name = s.text(i + 1);
                if let Some((_open, close)) = find_next_brace_pair(s, i + 2) {
                    let kind = match kw {
                        "type" | "input" => DefinitionKind::Struct,
                        "interface" => DefinitionKind::Interface,
                        "enum" => DefinitionKind::Enum,
                        _ => DefinitionKind::Function,
                    };
                    let (start_line, start_byte) = s.attach_leading(s.toks[i].line, false);
                    out.push(RawDef {
                        kind,
                        name: name.to_owned(),
                        label: format!("{kw} {name}"),
                        start_line,
                        end_line: s.toks[close].line,
                        start_byte,
                        end_byte: s.toks[close].end,
                        name_at: s.toks[i + 1].start,
                        order,
                    });
                    order += 1;
                    i = close + 1;
                    continue;
                }
            }
            "union" | "scalar" if s.is_word(i + 1) => {
                let name = s.text(i + 1);
                let ln = s.toks[i].line;
                let kind = if kw == "union" {
                    DefinitionKind::Union
                } else {
                    DefinitionKind::TypeAlias
                };
                let (start_line, start_byte) = s.attach_leading(ln, false);
                out.push(RawDef {
                    kind,
                    name: name.to_owned(),
                    label: format!("{kw} {name}"),
                    start_line,
                    end_line: ln,
                    start_byte,
                    end_byte: s.line_end_byte(ln),
                    name_at: s.toks[i + 1].start,
                    order,
                });
                order += 1;
            }
            _ => {}
        }
        i += 1;
    }
    out
}

fn extract_hcl(s: &Stream) -> Vec<RawDef> {
    let mut out = Vec::new();
    let mut order = 0u32;
    let mut brace_depth = 0usize;
    let mut i = 0;

    while i < s.toks.len() {
        if s.is_punct(i, b'{') {
            brace_depth += 1;
            i += 1;
            continue;
        }
        if s.is_punct(i, b'}') {
            brace_depth = brace_depth.saturating_sub(1);
            i += 1;
            continue;
        }
        if brace_depth > 0 {
            i += 1;
            continue;
        }
        let kw = if s.is_word(i) { s.text(i) } else { "" };
        if matches!(
            kw,
            "resource" | "data" | "module" | "variable" | "output" | "provider" | "locals"
        ) {
            let mut k = i + 1;
            let mut labels = Vec::new();
            while k < s.toks.len() && (s.toks[k].kind == TokKind::String || s.is_word(k)) {
                labels.push(s.text(k).trim_matches('"').to_owned());
                k += 1;
            }
            if s.is_punct(k, b'{')
                && let Some(close) = s.matching_close(k)
            {
                let (kind, name, label) = match kw {
                    "resource" | "data" => {
                        let n = labels.join(".");
                        (DefinitionKind::Struct, n.clone(), format!("{kw} {n}"))
                    }
                    "variable" => {
                        let n = labels.join(".");
                        (DefinitionKind::Static, n.clone(), format!("variable {n}"))
                    }
                    "output" => {
                        let n = labels.join(".");
                        (DefinitionKind::Constant, n.clone(), format!("output {n}"))
                    }
                    "locals" => (
                        DefinitionKind::Module,
                        "locals".to_owned(),
                        "locals".to_owned(),
                    ),
                    _ => {
                        let n = labels.join(".");
                        (DefinitionKind::Module, n.clone(), format!("{kw} {n}"))
                    }
                };
                if !name.is_empty() {
                    let (start_line, start_byte) = s.attach_leading(s.toks[i].line, false);
                    out.push(RawDef {
                        kind,
                        name,
                        label,
                        start_line,
                        end_line: s.toks[close].line,
                        start_byte,
                        end_byte: s.toks[close].end,
                        name_at: s.toks[i].start,
                        order,
                    });
                    order += 1;
                }
                i = close + 1;
                continue;
            }
        }
        i += 1;
    }
    out
}

fn extract_nix(s: &Stream) -> Vec<RawDef> {
    let mut out = Vec::new();
    let mut order = 0u32;
    let mut i = 0;

    // Top-level or direct attrset bindings `name = ...;`
    let mut depth = 0usize;
    while i < s.toks.len() {
        if s.is_punct(i, b'{') {
            depth += 1;
            i += 1;
            continue;
        }
        if s.is_punct(i, b'}') {
            depth = depth.saturating_sub(1);
            i += 1;
            continue;
        }
        // Match `name = <rhs>;` at depth <= 1
        if depth <= 1
            && s.is_word(i)
            && !matches!(
                s.text(i),
                "let" | "in" | "with" | "inherit" | "if" | "then" | "else"
            )
            && s.is_punct(i + 1, b'=')
            && !s.is_punct(i + 2, b'=')
        {
            let name = s.text(i);
            let rhs = i + 2;
            let end_idx = find_semi_or_block_end(s, rhs);
            let kind = if s.is_word(rhs) && s.is_punct(rhs + 1, b':') {
                DefinitionKind::Function
            } else if s.is_punct(rhs, b'{')
                && let Some(c) = s.matching_close(rhs)
                && s.is_punct(c + 1, b':')
            {
                DefinitionKind::Function
            } else if s.is_punct(rhs, b'{') {
                DefinitionKind::Module
            } else {
                DefinitionKind::Constant
            };
            let (start_line, start_byte) = s.attach_leading(s.toks[i].line, false);
            out.push(RawDef {
                kind,
                name: name.to_owned(),
                label: name.to_owned(),
                start_line,
                end_line: s.toks[end_idx].line,
                start_byte,
                end_byte: s.toks[end_idx].end,
                name_at: s.toks[i].start,
                order,
            });
            order += 1;
            i = end_idx + 1;
            continue;
        }
        i += 1;
    }
    out
}

fn extract_shell(s: &Stream) -> Vec<RawDef> {
    let mut out = Vec::new();
    let mut order = 0u32;
    let mut brace_depth = 0usize;
    let mut i = 0;

    while i < s.toks.len() {
        if s.is_punct(i, b'{') {
            brace_depth += 1;
            i += 1;
            continue;
        }
        if s.is_punct(i, b'}') {
            brace_depth = brace_depth.saturating_sub(1);
            i += 1;
            continue;
        }
        if brace_depth > 0 {
            i += 1;
            continue;
        }
        // `function name [()] { ... }`
        if s.is(i, "function") && s.is_word(i + 1) {
            let name = s.text(i + 1);
            let mut k = i + 2;
            if s.is_punct(k, b'(') && s.is_punct(k + 1, b')') {
                k += 2;
            }
            if s.is_punct(k, b'{')
                && let Some(close) = s.matching_close(k)
            {
                let (start_line, start_byte) = s.attach_leading(s.toks[i].line, false);
                out.push(RawDef {
                    kind: DefinitionKind::Function,
                    name: name.to_owned(),
                    label: format!("function {name}"),
                    start_line,
                    end_line: s.toks[close].line,
                    start_byte,
                    end_byte: s.toks[close].end,
                    name_at: s.toks[i + 1].start,
                    order,
                });
                order += 1;
                i = close + 1;
                continue;
            }
        }
        // `name() { ... }`
        if s.is_word(i)
            && s.is_punct(i + 1, b'(')
            && s.is_punct(i + 2, b')')
            && s.is_punct(i + 3, b'{')
            && let Some(close) = s.matching_close(i + 3)
        {
            let name = s.text(i);
            let (start_line, start_byte) = s.attach_leading(s.toks[i].line, false);
            out.push(RawDef {
                kind: DefinitionKind::Function,
                name: name.to_owned(),
                label: format!("{name}()"),
                start_line,
                end_line: s.toks[close].line,
                start_byte,
                end_byte: s.toks[close].end,
                name_at: s.toks[i].start,
                order,
            });
            order += 1;
            i = close + 1;
            continue;
        }
        // Top-level `readonly NAME=...` / `export NAME=...` (ALL_CAPS)
        if s.is_word(i)
            && matches!(s.text(i), "readonly" | "export")
            && s.is_word(i + 1)
            && is_python_constant_name(s.text(i + 1))
            && s.is_punct(i + 2, b'=')
        {
            let name = s.text(i + 1);
            let ln = s.toks[i].line;
            let (start_line, start_byte) = s.attach_leading(ln, false);
            out.push(RawDef {
                kind: DefinitionKind::Constant,
                name: name.to_owned(),
                label: format!("{} {name}", s.text(i)),
                start_line,
                end_line: ln,
                start_byte,
                end_byte: s.line_end_byte(ln),
                name_at: s.toks[i + 1].start,
                order,
            });
            order += 1;
        }
        i += 1;
    }
    out
}

fn extract_makefile(s: &Stream) -> Vec<RawDef> {
    let mut out = Vec::new();
    let mut order = 0u32;

    let code_lines: Vec<&str> = s.code.lines().collect();
    let mut li = 0;
    while li < code_lines.len() {
        let line = code_lines[li];
        let ln = (li + 1) as u32;
        if line.is_empty()
            || line.starts_with('\t')
            || line.trim_start().starts_with('#')
            || line.starts_with(' ')
        {
            li += 1;
            continue;
        }
        // Variable assignment `VAR := ...` / `VAR = ...`
        if let Some(eq) = line.find('=') {
            let lhs = line[..eq].trim_end_matches([':', '?', '+', '!']).trim();
            if !lhs.is_empty()
                && !lhs.contains(' ')
                && !lhs.contains(':')
                && !matches!(lhs, "ifeq" | "ifneq" | "ifdef" | "ifndef" | "export")
            {
                let (start_line, start_byte) = s.attach_leading(ln, false);
                out.push(RawDef {
                    kind: DefinitionKind::Constant,
                    name: lhs.to_owned(),
                    label: lhs.to_owned(),
                    start_line,
                    end_line: ln,
                    start_byte,
                    end_byte: s.line_end_byte(ln),
                    name_at: s.line_start_byte(ln),
                    order,
                });
                order += 1;
                li += 1;
                continue;
            }
        }
        // Target rule `target: deps` followed by `\t` recipe lines
        if let Some(colon) = line.find(':')
            && !line[colon + 1..].starts_with('=')
        {
            let target = line[..colon].trim();
            if !target.is_empty() && !target.starts_with('.') {
                let mut end_li = li;
                while end_li + 1 < code_lines.len()
                    && (code_lines[end_li + 1].starts_with('\t')
                        || code_lines[end_li + 1].trim().is_empty())
                {
                    if code_lines[end_li + 1].starts_with('\t')
                        || (end_li + 2 < code_lines.len()
                            && code_lines[end_li + 2].starts_with('\t'))
                    {
                        end_li += 1;
                    } else {
                        break;
                    }
                }
                let end_line = (end_li + 1) as u32;
                let (start_line, start_byte) = s.attach_leading(ln, false);
                out.push(RawDef {
                    kind: DefinitionKind::Function,
                    name: target.to_owned(),
                    label: format!("{target}:"),
                    start_line,
                    end_line,
                    start_byte,
                    end_byte: s.line_end_byte(end_line),
                    name_at: s.line_start_byte(ln),
                    order,
                });
                order += 1;
                li = end_li + 1;
                continue;
            }
        }
        li += 1;
    }
    out
}
