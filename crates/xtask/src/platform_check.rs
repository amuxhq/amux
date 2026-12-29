//! Keep desktop-platform code in the homes named for it.
//!
//! Replaces the 1,200-line regex/brace-counting `build/checks/platform_check.py`
//! with a `syn` AST checker (`xtask platform-check`).
//!
//! A desktop-platform conditional is any of:
//! - a `cfg` predicate (in `#[cfg(...)]`, `#![cfg(...)]`, `cfg!(...)`, and
//!   `#[cfg_attr(...)]`'s predicate or any nested `cfg`/`cfg_attr` it applies)
//!   that names `unix`, `windows`, `target_family` (other than `"wasm"`), or a
//!   `target_os` other than `"ios"` and `"android"`;
//! - a path into `std::os::unix`, `std::os::windows`, `libc`, or `windows_sys`:
//!   in a `use` (including grouped trees and `use os::unix::..` after
//!   `use std::os`), or in an expression/type path (`libc::kill`,
//!   `os::unix::fs::symlink`).
//!
//! Three rules hold them:
//! 1. They appear only in `HOMES`. Exempt everywhere: mobile-only predicates
//!    (`ios`/`android`), `cfg!` read as data (picking a value rather than
//!    gating execution), a gate carrying `// out of scope on Windows: <feature>`
//!    whose predicate leaves out Windows, and (in test code only) a gate
//!    carrying `// <side> only by nature: <reason>` whose predicate leaves out
//!    every desktop OS the side isn't.
//! 2. Test code is held to the same rule. Inside a home, production code is
//!    free but tests are held unless the file is for one OS (`unix.rs`,
//!    `windows_tests.rs`, `macos/mod.rs`, ...). Integration tests under
//!    `<crate>/tests/` are always held.
//! 3. No test is ignored on Windows (`#[cfg_attr(windows, ignore = ...)]` or
//!    any nested ignore under a desktop predicate fails everywhere, including
//!    homes and out-of-scope modules).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use proc_macro2::{Delimiter, LineColumn, TokenStream, TokenTree};
use syn::parse::{Parse, ParseStream, Parser};
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{
    Arm, Attribute, Expr, ExprIf, ExprMatch, ExprUnary, Field, FnArg, ForeignItem, ImplItem, Item,
    ItemMod, ItemUse, Macro, Path as SynPath, Stmt, TraitItem, UnOp, UseTree, Variant,
};

/// Where desktop-platform code lives (docs/TESTING.md, "Holding a test back
/// on Windows"): a folder ends in `/`, a file is named whole.
const HOMES: &[&str] = &[
    "crates/os/",
    "crates/agent-dir/src/local_socket/",
    "crates/agent-dir/src/local_socket.rs",
    "crates/link-layer/src/platform/",
    "crates/link-layer/src/platform.rs",
    "crates/amux/src/own_server/",
    "crates/node/src/own_server/facts/",
    "crates/node/src/supervisor/login/",
    "crates/node/src/supervisor/login.rs",
    "crates/node/src/supervisor/keep_awake/",
    "crates/node/src/supervisor/keep_awake.rs",
    "crates/tui/src/platform/",
    "crates/tui/src/platform.rs",
    "crates/app-bridge/",
    "crates/desk-app/src/installed.rs",
    "crates/desk-app/src/lib.rs",
    "crates/desk-app/src/mac.rs",
    "crates/desk-app/src/main.rs",
    "crates/desk-app/src/windows.rs",
    "crates/guard-apple/",
    "crates/gui-android/",
    "crates/gui-mac/",
    "crates/gui-windows/",
    "crates/launch/",
    "crates/look/src/signs.rs",
    "crates/mac-vm/",
    "crates/page-proxy/",
    "crates/qualification/src/platform/",
    "crates/vm-net/",
];

const OUT_OF_SCOPE_FEATURES: &[&str] = &[
    "browser",
    "native host",
    "ssh",
    "arm64",
    "tui",
    "holding sandboxes",
];

const MOBILE_OS: &[&str] = &["ios", "android"];

const OS_WORDS: &[&str] = &[
    "unix", "windows", "macos", "linux", "apple", "posix", "ios", "android",
];

const SIDE_EFFECT_MACROS: &[&str] = &[
    "assert",
    "assert_eq",
    "assert_ne",
    "debug_assert",
    "debug_assert_eq",
    "debug_assert_ne",
    "panic",
    "print",
    "println",
    "eprint",
    "eprintln",
    "write",
    "writeln",
    "unreachable",
    "todo",
    "unimplemented",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NatureSide {
    Windows,
    Unix,
    MacOS,
    Linux,
}

impl NatureSide {
    fn as_str(self) -> &'static str {
        match self {
            Self::Windows => "Windows",
            Self::Unix => "Unix",
            Self::MacOS => "macOS",
            Self::Linux => "Linux",
        }
    }

    fn leaves_out_oses(self) -> &'static [&'static str] {
        match self {
            Self::Windows => &["macos", "linux"],
            Self::Unix => &["windows"],
            Self::MacOS => &["windows", "linux"],
            Self::Linux => &["windows", "macos"],
        }
    }
}

fn os_display_name(os: &str) -> &'static str {
    match os {
        "windows" => "Windows",
        "macos" => "macOS",
        "linux" => "Linux",
        _ => "unknown",
    }
}

pub fn main(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let mut listing = false;
    let mut root: Option<PathBuf> = None;
    let mut tracked: Option<PathBuf> = None;

    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--list" => listing = true,
            "--root" => {
                let value = iter.next().ok_or("--root needs a directory")?;
                root = Some(PathBuf::from(value));
            }
            "--tracked" => {
                let value = iter.next().ok_or("--tracked needs a file")?;
                tracked = Some(PathBuf::from(value));
            }
            "-h" | "--help" => {
                println!("usage: xtask platform-check [--list] [--root DIR] [--tracked FILE]");
                return Ok(());
            }
            other => return Err(format!("platform-check: unknown option {other}").into()),
        }
    }

    let root = match root {
        Some(dir) => dir,
        None => std::env::current_dir()?,
    };
    let mut stdout = std::io::stdout().lock();
    let code = check(&root, listing, tracked.as_deref(), &mut stdout)?;
    if code != 0 {
        std::process::exit(code);
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub path: String,
    pub line: usize, // 1-based
    pub what: String,
    pub text: String,
    pub test: bool,
}

#[derive(Default, Debug)]
pub struct ScanResult {
    pub violations: BTreeMap<String, Vec<Found>>,
    pub ignores: Vec<Found>,
    pub marked: Vec<Found>,
    pub by_nature: Vec<(String, Found)>,
}

/// Source text metadata: raw lines, byte offsets per line, and extracted comments.
struct SourceInfo {
    path: String,
    text: String,
    line_starts: Vec<usize>, // 0-indexed: line_starts[line - 1] is byte offset of 1-based `line`
    lines: Vec<String>,      // 0-indexed: lines[line - 1]
    comments: BTreeMap<usize, String>, // 1-based line -> concatenated comment text
    has_code: Vec<bool>,     // 1-based indexed (len = lines.len() + 1)
}

impl SourceInfo {
    fn new(path: String, text: String) -> Self {
        let mut line_starts = vec![0usize];
        for (i, b) in text.bytes().enumerate() {
            if b == b'\n' {
                line_starts.push(i + 1);
            }
        }
        let lines: Vec<String> = text.split('\n').map(ToOwned::to_owned).collect();
        let (comments, has_code) = extract_comments(&text, lines.len());
        Self {
            path,
            text,
            line_starts,
            lines,
            comments,
            has_code,
        }
    }

    fn line_text(&self, line: usize) -> &str {
        self.lines
            .get(line.saturating_sub(1))
            .map(String::as_str)
            .unwrap_or("")
    }

    fn byte_offset(&self, loc: LineColumn) -> usize {
        let line_idx = loc.line.saturating_sub(1);
        let Some(&start) = self.line_starts.get(line_idx) else {
            return self.text.len();
        };
        let line_str = &self.text[start..];
        let mut chars = line_str.char_indices();
        for _ in 0..loc.column {
            if chars.next().is_none() {
                return self.text.len();
            }
        }
        start + chars.next().map(|(i, _)| i).unwrap_or(line_str.len())
    }

    fn slice_span(&self, start: LineColumn, end: LineColumn) -> &str {
        let lo = self.byte_offset(start);
        let hi = self.byte_offset(end);
        if lo <= hi && hi <= self.text.len() {
            &self.text[lo..hi]
        } else {
            ""
        }
    }

    fn comment_lines_for(&self, line: usize) -> Vec<&str> {
        let mut out = Vec::new();
        if let Some(c) = self.comments.get(&line) {
            out.push(c.as_str());
        }
        let mut j = line.saturating_sub(1);
        while j >= 1 && !self.has_code.get(j).copied().unwrap_or(false) {
            if let Some(c) = self.comments.get(&j) {
                out.push(c.as_str());
                j -= 1;
            } else {
                break;
            }
        }
        out
    }

    fn out_of_scope_marker(&self, line: usize) -> Option<&'static str> {
        for c in self.comment_lines_for(line) {
            if let Some(m) = find_out_of_scope(c) {
                return Some(m);
            }
        }
        None
    }

    fn nature_marker(&self, line: usize) -> Option<(NatureSide, String)> {
        for c in self.comment_lines_for(line) {
            if let Some(m) = find_nature(c) {
                return Some(m);
            }
        }
        None
    }
}

/// Lexes comments and tracks which 1-based lines contain non-comment code.
fn extract_comments(text: &str, line_count: usize) -> (BTreeMap<usize, String>, Vec<bool>) {
    let mut comments: BTreeMap<usize, String> = BTreeMap::new();
    let mut has_code = vec![false; line_count + 2];
    let bytes = text.as_bytes();
    let n = bytes.len();
    let mut i = 0usize;
    let mut line = 1usize;

    let mut push_comment = |l: usize, part: &str| {
        let entry = comments.entry(l).or_default();
        entry.push(' ');
        entry.push_str(part);
    };

    while i < n {
        let b = bytes[i];
        if b == b'\n' {
            line += 1;
            i += 1;
            continue;
        }
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        // Line comment `//...`
        if b == b'/' && i + 1 < n && bytes[i + 1] == b'/' {
            let start = i;
            while i < n && bytes[i] != b'\n' {
                i += 1;
            }
            push_comment(line, &text[start..i]);
            continue;
        }
        // Nested block comment `/* ... */`
        if b == b'/' && i + 1 < n && bytes[i + 1] == b'*' {
            let mut depth = 1usize;
            let mut seg_start = i;
            i += 2;
            while i < n && depth > 0 {
                if bytes[i] == b'/' && i + 1 < n && bytes[i + 1] == b'*' {
                    depth += 1;
                    i += 2;
                } else if bytes[i] == b'*' && i + 1 < n && bytes[i + 1] == b'/' {
                    depth -= 1;
                    i += 2;
                    if depth == 0 {
                        push_comment(line, &text[seg_start..i]);
                    }
                } else if bytes[i] == b'\n' {
                    push_comment(line, &text[seg_start..i]);
                    line += 1;
                    i += 1;
                    seg_start = i;
                } else {
                    i += 1;
                }
            }
            if depth > 0 {
                push_comment(line, &text[seg_start..n]);
            }
            continue;
        }

        // Code token starting at `i`
        has_code[line] = true;

        // Raw string: `r#"..."#`, `br#"..."#`, `cr#"..."#`
        if let Some((after_open, hashes)) = match_raw_string_open(bytes, i) {
            i = after_open;
            while i < n {
                if bytes[i] == b'\n' {
                    line += 1;
                    has_code[line] = true;
                    i += 1;
                } else if bytes[i] == b'"' && has_hashes(bytes, i + 1, hashes) {
                    i += 1 + hashes;
                    break;
                } else {
                    i += 1;
                }
            }
            continue;
        }

        // String literal `"..."`
        if b == b'"' {
            i += 1;
            while i < n {
                if bytes[i] == b'\\' && i + 1 < n {
                    if bytes[i + 1] == b'\n' {
                        line += 1;
                        has_code[line] = true;
                        i += 2;
                    } else if bytes[i + 1] == b'\r' && i + 2 < n && bytes[i + 2] == b'\n' {
                        line += 1;
                        has_code[line] = true;
                        i += 3;
                    } else {
                        i += 2;
                    }
                } else if bytes[i] == b'"' {
                    i += 1;
                    break;
                } else {
                    if bytes[i] == b'\n' {
                        line += 1;
                        has_code[line] = true;
                    }
                    i += 1;
                }
            }
            continue;
        }

        // Char literal `'a'`, `'\''`, `'\x41'`, `'\u{1234}'` (not lifetime `'a`)
        if b == b'\''
            && let Some(end) = match_char_literal(text, i)
        {
            i = end;
            continue;
        }

        // Advance one UTF-8 char
        let ch_len = text[i..].chars().next().map(char::len_utf8).unwrap_or(1);
        i += ch_len;
    }

    (comments, has_code)
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn match_raw_string_open(bytes: &[u8], i: usize) -> Option<(usize, usize)> {
    if i > 0 && is_ident_byte(bytes[i - 1]) {
        return None;
    }
    let mut j = i;
    if bytes[j] == b'b' || bytes[j] == b'c' {
        j += 1;
    }
    if j >= bytes.len() || bytes[j] != b'r' {
        return None;
    }
    j += 1;
    let hash_start = j;
    while j < bytes.len() && bytes[j] == b'#' {
        j += 1;
    }
    if j < bytes.len() && bytes[j] == b'"' {
        Some((j + 1, j - hash_start))
    } else {
        None
    }
}

fn has_hashes(bytes: &[u8], start: usize, count: usize) -> bool {
    start + count <= bytes.len() && bytes[start..start + count].iter().all(|&b| b == b'#')
}

fn match_char_literal(text: &str, i: usize) -> Option<usize> {
    let rest = &text[i + 1..];
    let mut chars = rest.char_indices();
    let (_, first) = chars.next()?;
    if first == '\'' || first == '\n' {
        return None;
    }
    if first == '\\' {
        let (_, esc) = chars.next()?;
        match esc {
            'x' => {
                chars.next()?;
                chars.next()?;
            }
            'u' => {
                let (_, open) = chars.next()?;
                if open != '{' {
                    return None;
                }
                loop {
                    let (_, c) = chars.next()?;
                    if c == '}' {
                        break;
                    }
                    if !c.is_ascii_hexdigit() && c != '_' {
                        return None;
                    }
                }
            }
            _ => {}
        }
    }
    let (close_off, close) = chars.next()?;
    if close == '\'' {
        Some(i + 1 + close_off + 1)
    } else {
        None
    }
}

fn strip_comments_in_slice(slice: &str) -> String {
    let bytes = slice.as_bytes();
    let n = bytes.len();
    let mut out = String::with_capacity(n);
    let mut i = 0;
    while i < n {
        if bytes[i] == b'/' && i + 1 < n && bytes[i + 1] == b'/' {
            while i < n && bytes[i] != b'\n' {
                i += 1;
            }
            out.push(' ');
        } else if bytes[i] == b'/' && i + 1 < n && bytes[i + 1] == b'*' {
            let mut depth = 1usize;
            i += 2;
            while i < n && depth > 0 {
                if bytes[i] == b'/' && i + 1 < n && bytes[i + 1] == b'*' {
                    depth += 1;
                    i += 2;
                } else if bytes[i] == b'*' && i + 1 < n && bytes[i + 1] == b'/' {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            out.push(' ');
        } else if bytes[i] == b'"' {
            out.push('"');
            i += 1;
            while i < n {
                if bytes[i] == b'\\' && i + 1 < n {
                    out.push(bytes[i] as char);
                    out.push(bytes[i + 1] as char);
                    i += 2;
                } else {
                    let ch = slice[i..].chars().next().unwrap();
                    out.push(ch);
                    i += ch.len_utf8();
                    if ch == '"' {
                        break;
                    }
                }
            }
        } else {
            let ch = slice[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn collapse_whitespace(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn find_word_boundary_ci(haystack: &str, needle: &str) -> bool {
    let h = haystack.to_ascii_lowercase();
    let n = needle.to_ascii_lowercase();
    let h_bytes = h.as_bytes();
    let mut start = 0;
    while let Some(pos) = h[start..].find(&n) {
        let abs = start + pos;
        let end = abs + n.len();
        let left_ok = abs == 0 || !is_ident_byte(h_bytes[abs - 1]);
        let right_ok = end == h_bytes.len() || !is_ident_byte(h_bytes[end]);
        if left_ok && right_ok {
            return true;
        }
        start = abs + 1;
    }
    false
}

fn find_out_of_scope(comment: &str) -> Option<&'static str> {
    let prefix = "out of scope on Windows:";
    let pos = comment.find(prefix)?;
    let rest = &comment[pos + prefix.len()..];
    for &feat in OUT_OF_SCOPE_FEATURES {
        if find_word_boundary_ci(rest, feat) {
            return Some(feat);
        }
    }
    Some("")
}

fn find_nature(comment: &str) -> Option<(NatureSide, String)> {
    const SIDES: &[(NatureSide, &str)] = &[
        (NatureSide::Windows, "Windows only by nature:"),
        (NatureSide::Unix, "Unix only by nature:"),
        (NatureSide::MacOS, "macOS only by nature:"),
        (NatureSide::Linux, "Linux only by nature:"),
    ];
    let bytes = comment.as_bytes();
    for &(side, pat) in SIDES {
        let mut start = 0;
        while let Some(pos) = comment[start..].find(pat) {
            let abs = start + pos;
            let left_ok = abs == 0 || !is_ident_byte(bytes[abs - 1]);
            if left_ok {
                let reason = comment[abs + pat.len()..].trim().to_string();
                return Some((side, reason));
            }
            start = abs + 1;
        }
    }
    None
}

// ---------------------------------------------------------------------------
// `cfg(...)` and `cfg_attr(...)` AST representation & 3-valued evaluation
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
enum CfgExpr {
    Name(String),
    KeyValue(String, String),
    Any(Vec<CfgExpr>),
    All(Vec<CfgExpr>),
    Not(Box<CfgExpr>),
    Other,
}

fn ident_name(ident: &syn::Ident) -> String {
    let s = ident.to_string();
    s.strip_prefix("r#").unwrap_or(&s).to_string()
}

impl Parse for CfgExpr {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let ident: syn::Ident = match input.parse() {
            Ok(id) => id,
            Err(_) => {
                // Consume whatever unexpected tokens remain up to `,` or end.
                while !input.is_empty() && !input.peek(syn::Token![,]) {
                    let _: TokenTree = input.parse()?;
                }
                return Ok(Self::Other);
            }
        };
        let name = ident_name(&ident);
        if matches!(name.as_str(), "any" | "all" | "not") && input.peek(syn::token::Paren) {
            let content;
            syn::parenthesized!(content in input);
            let mut items = Vec::new();
            while !content.is_empty() {
                items.push(content.parse::<CfgExpr>()?);
                if content.peek(syn::Token![,]) {
                    let _: syn::Token![,] = content.parse()?;
                } else {
                    break;
                }
            }
            return Ok(match name.as_str() {
                "any" => Self::Any(items),
                "all" => Self::All(items),
                "not" => items
                    .into_iter()
                    .next()
                    .map(|inner| Self::Not(Box::new(inner)))
                    .unwrap_or(Self::Other),
                _ => unreachable!(),
            });
        }
        if input.peek(syn::Token![=]) {
            let _: syn::Token![=] = input.parse()?;
            if let Ok(lit) = input.parse::<syn::LitStr>() {
                return Ok(Self::KeyValue(name, lit.value()));
            }
            while !input.is_empty() && !input.peek(syn::Token![,]) {
                let _: TokenTree = input.parse()?;
            }
            return Ok(Self::Other);
        }
        Ok(Self::Name(name))
    }
}

impl CfgExpr {
    fn parse_tokens(tokens: TokenStream) -> Self {
        let parser = |input: ParseStream<'_>| -> syn::Result<CfgExpr> {
            let expr: CfgExpr = input.parse()?;
            if input.peek(syn::Token![,]) {
                let _: syn::Token![,] = input.parse()?;
            }
            Ok(expr)
        };
        parser.parse2(tokens).unwrap_or(Self::Other)
    }

    fn is_desktop(&self) -> bool {
        match self {
            Self::Name(n) => matches!(n.as_str(), "unix" | "windows" | "target_family"),
            Self::KeyValue(k, v) => {
                (k == "target_os" && !MOBILE_OS.contains(&v.as_str()))
                    || (k == "target_family" && v != "wasm")
            }
            Self::Any(xs) | Self::All(xs) => xs.iter().any(Self::is_desktop),
            Self::Not(x) => x.is_desktop(),
            Self::Other => false,
        }
    }

    fn eval(&self, atom: &impl Fn(&str, Option<&str>) -> Option<bool>) -> Option<bool> {
        match self {
            Self::Name(n) => atom(n, None),
            Self::KeyValue(k, v) => atom(k, Some(v)),
            Self::Not(x) => x.eval(atom).map(|b| !b),
            Self::Any(xs) => {
                let mut all_false = true;
                for x in xs {
                    match x.eval(atom) {
                        Some(true) => return Some(true),
                        Some(false) => {}
                        None => all_false = false,
                    }
                }
                if all_false { Some(false) } else { None }
            }
            Self::All(xs) => {
                let mut all_true = true;
                for x in xs {
                    match x.eval(atom) {
                        Some(false) => return Some(false),
                        Some(true) => {}
                        None => all_true = false,
                    }
                }
                if all_true { Some(true) } else { None }
            }
            Self::Other => None,
        }
    }

    fn eval_on_os(&self, os_name: &str) -> Option<bool> {
        self.eval(&|name, value| match value {
            None => match name {
                "windows" => Some(os_name == "windows"),
                "unix" => Some(os_name != "windows"),
                _ => None,
            },
            Some(v) => match name {
                "target_os" => Some(v == os_name),
                "target_family" => Some(
                    v == if os_name == "windows" {
                        "windows"
                    } else {
                        "unix"
                    },
                ),
                _ => None,
            },
        })
    }

    fn needs_test(&self) -> bool {
        self.eval(&|name, value| {
            if name == "test" && value.is_none() {
                Some(false)
            } else {
                None
            }
        }) == Some(false)
    }

    fn is_bare_windows(&self) -> bool {
        matches!(self, Self::Name(n) if n == "windows")
    }
}

#[derive(Clone, Debug)]
enum NestedAttr {
    Cfg(CfgExpr, Vec<CfgExpr>),
    CfgAttr(CfgExpr),
    Ignore {
        msg: Option<String>,
        chain: Vec<CfgExpr>,
    },
    Other,
}

#[derive(Clone, Debug)]
struct ParsedGateAttr {
    is_cfg_attr: bool,
    predicate: CfgExpr,
    tree: Vec<NestedAttr>,
    top_level_items: usize,
}

impl ParsedGateAttr {
    fn from_tokens(is_cfg_attr: bool, tokens: TokenStream) -> Option<Self> {
        if !is_cfg_attr {
            return Some(Self {
                is_cfg_attr: false,
                predicate: CfgExpr::parse_tokens(tokens),
                tree: Vec::new(),
                top_level_items: 0,
            });
        }
        let parser = |input: ParseStream<'_>| -> syn::Result<(CfgExpr, Vec<TokenStream>)> {
            let pred: CfgExpr = input.parse()?;
            let mut rest = Vec::new();
            if input.peek(syn::Token![,]) {
                let _: syn::Token![,] = input.parse()?;
                rest = split_comma_streams(input)?;
            }
            Ok((pred, rest))
        };
        let (predicate, rest) = parser.parse2(tokens).ok()?;
        let top_level_items = rest.len();
        let mut tree = Vec::new();
        let chain = vec![predicate.clone()];
        for item in rest {
            parse_nested_attr(item, &chain, &mut tree);
        }
        Some(Self {
            is_cfg_attr: true,
            predicate,
            tree,
            top_level_items,
        })
    }

    fn is_desktop(&self) -> bool {
        self.predicate.is_desktop()
            || self.tree.iter().any(|n| match n {
                NestedAttr::Cfg(p, _) | NestedAttr::CfgAttr(p) => p.is_desktop(),
                _ => false,
            })
    }

    fn is_windows_ignore(&self) -> bool {
        if !self.is_cfg_attr || !self.predicate.is_bare_windows() || self.top_level_items != 1 {
            return false;
        }
        if self.tree.len() != 1 {
            return false;
        }
        matches!(
            &self.tree[0],
            NestedAttr::Ignore { msg: Some(m), chain }
                if chain.len() == 1
                    && m.strip_prefix("windows: ")
                        .and_then(|rest| rest.chars().next())
                        .is_some_and(|c| !c.is_whitespace())
        )
    }

    fn is_bad_ignore(&self) -> bool {
        if self.is_windows_ignore() {
            return false;
        }
        self.tree.iter().any(|n| match n {
            NestedAttr::Ignore { chain, .. } => chain.iter().any(CfgExpr::is_desktop),
            _ => false,
        })
    }

    fn leaves_out(&self, os_name: &str) -> bool {
        if !self.is_cfg_attr {
            return self.predicate.eval_on_os(os_name) == Some(false);
        }
        self.tree.iter().any(|n| match n {
            NestedAttr::Cfg(p, chain) => {
                p.eval_on_os(os_name) == Some(false)
                    && chain.iter().all(|c| c.eval_on_os(os_name) == Some(true))
            }
            _ => false,
        })
    }

    fn needs_test(&self) -> bool {
        !self.is_cfg_attr && self.predicate.needs_test()
    }
}

fn split_comma_streams(input: ParseStream<'_>) -> syn::Result<Vec<TokenStream>> {
    let mut parts = Vec::new();
    let mut current = Vec::new();
    while !input.is_empty() {
        if input.peek(syn::Token![,]) {
            let _: syn::Token![,] = input.parse()?;
            if !current.is_empty() {
                parts.push(current.drain(..).collect());
            }
        } else {
            let tt: TokenTree = input.parse()?;
            current.push(tt);
        }
    }
    if !current.is_empty() {
        parts.push(current.into_iter().collect());
    }
    Ok(parts)
}

fn parse_nested_attr(tokens: TokenStream, chain: &[CfgExpr], out: &mut Vec<NestedAttr>) {
    let parser = |input: ParseStream<'_>| -> syn::Result<()> {
        let Ok(ident) = input.parse::<syn::Ident>() else {
            out.push(NestedAttr::Other);
            return Ok(());
        };
        let name = ident_name(&ident);
        if name == "cfg" && input.peek(syn::token::Paren) {
            let content;
            syn::parenthesized!(content in input);
            let pred: CfgExpr = content.parse()?;
            if content.peek(syn::Token![,]) {
                let _: syn::Token![,] = content.parse()?;
            }
            out.push(NestedAttr::Cfg(pred, chain.to_vec()));
        } else if name == "cfg_attr" && input.peek(syn::token::Paren) {
            let content;
            syn::parenthesized!(content in input);
            let pred: CfgExpr = content.parse()?;
            out.push(NestedAttr::CfgAttr(pred.clone()));
            if content.peek(syn::Token![,]) {
                let _: syn::Token![,] = content.parse()?;
                let inner_items = split_comma_streams(&content)?;
                let mut next_chain = chain.to_vec();
                next_chain.push(pred);
                for item in inner_items {
                    parse_nested_attr(item, &next_chain, out);
                }
            }
        } else if name == "ignore" {
            let msg = if input.peek(syn::Token![=]) {
                let _: syn::Token![=] = input.parse()?;
                input.parse::<syn::LitStr>().ok().map(|s| s.value())
            } else {
                None
            };
            out.push(NestedAttr::Ignore {
                msg,
                chain: chain.to_vec(),
            });
        } else {
            out.push(NestedAttr::Other);
        }
        // Drain any remaining tokens so parse2 succeeds.
        while !input.is_empty() {
            let _: TokenTree = input.parse()?;
        }
        Ok(())
    };
    let _ = parser.parse2(tokens);
}

// ---------------------------------------------------------------------------
// Path classification helpers
// ---------------------------------------------------------------------------

fn is_home(path: &str) -> bool {
    HOMES
        .iter()
        .any(|home| path == *home || (home.ends_with('/') && path.starts_with(home)))
}

fn crate_dir(path: &str) -> String {
    let mut parts = path.split('/');
    let p0 = parts.next().unwrap_or("");
    let p1 = parts.next().unwrap_or("");
    format!("{p0}/{p1}/")
}

fn per_os(path: &str) -> bool {
    let cdir = crate_dir(path);
    let inside = path.strip_prefix(&cdir).unwrap_or(path);
    inside.split('/').any(|part| {
        let stem = part.strip_suffix(".rs").unwrap_or(part);
        OS_WORDS.contains(&stem)
            || stem
                .strip_suffix("_tests")
                .is_some_and(|s| OS_WORDS.contains(&s))
    })
}

fn is_integration_test(path: &str) -> bool {
    path.starts_with(&format!("{}tests/", crate_dir(path)))
}

fn is_test_file(path: &str) -> bool {
    let parts: Vec<&str> = path.split('/').collect();
    let Some((&name, parents)) = parts.split_last() else {
        return false;
    };
    parents.contains(&"tests")
        || name == "tests.rs"
        || name.ends_with("_test.rs")
        || name.ends_with("_tests.rs")
}

fn module_base(path: &str) -> String {
    let (parent, name) = match path.rsplit_once('/') {
        Some((p, n)) => (p, n),
        None => ("", path),
    };
    let cdir = crate_dir(path);
    let inside = path.strip_prefix(&cdir).unwrap_or(path);
    let is_root =
        matches!(name, "lib.rs" | "main.rs" | "mod.rs" | "build.rs") || is_crate_root_entry(inside);
    if is_root {
        format!("{parent}/")
    } else {
        let stem = name.strip_suffix(".rs").unwrap_or(name);
        format!("{parent}/{stem}/")
    }
}

fn is_crate_root_entry(inside: &str) -> bool {
    if let Some(rest) = inside.strip_prefix("src/bin/") {
        return !rest.contains('/') && rest.ends_with(".rs");
    }
    for dir in ["tests/", "examples/", "benches/"] {
        if let Some(rest) = inside.strip_prefix(dir) {
            return !rest.contains('/') && rest.ends_with(".rs");
        }
    }
    false
}

fn module_targets(file_path: &str, inline_mods: &[String], mod_name: &str) -> [String; 2] {
    let mut base = module_base(file_path);
    for m in inline_mods {
        base.push_str(m);
        base.push('/');
    }
    base.push_str(mod_name);
    [format!("{base}.rs"), format!("{base}/")]
}

fn under(path: &str, prefixes: &BTreeSet<String>) -> bool {
    prefixes.contains(path)
        || prefixes
            .iter()
            .any(|p| p.ends_with('/') && path.starts_with(p.as_str()))
}

// ---------------------------------------------------------------------------
// Attribute inspection helpers
// ---------------------------------------------------------------------------

fn is_test_attr(attr: &Attribute) -> bool {
    if let Some(parsed) = parse_gate_attr(attr) {
        return parsed.needs_test();
    }
    attr.path()
        .segments
        .last()
        .is_some_and(|seg| ident_name(&seg.ident) == "test")
}

fn parse_gate_attr(attr: &Attribute) -> Option<ParsedGateAttr> {
    let ident = attr.path().get_ident()?;
    let is_cfg_attr = match ident_name(ident).as_str() {
        "cfg" => false,
        "cfg_attr" => true,
        _ => return None,
    };
    let syn::Meta::List(list) = &attr.meta else {
        return None;
    };
    ParsedGateAttr::from_tokens(is_cfg_attr, list.tokens.clone())
}

fn format_attr_what(source: &SourceInfo, attr: &Attribute) -> String {
    let raw = source.slice_span(
        attr.pound_token.span.start(),
        attr.bracket_token.span.close().end(),
    );
    if !raw.is_empty() {
        let cleaned = strip_comments_in_slice(raw);
        let collapsed = collapse_whitespace(&cleaned);
        // Normalize spaces around `#[` / `#![` / `(` / `]` to match compact form.
        return normalize_attr_formatting(&collapsed);
    }
    let bang = matches!(attr.style, syn::AttrStyle::Inner(_));
    let name = attr
        .path()
        .get_ident()
        .map(|i| i.to_string())
        .unwrap_or_default();
    let tokens = match &attr.meta {
        syn::Meta::List(list) => collapse_whitespace(&list.tokens.to_string()),
        _ => String::new(),
    };
    format!("#{}[{name}({tokens})]", if bang { "!" } else { "" })
}

fn normalize_attr_formatting(s: &str) -> String {
    // Strip space right after `(` and right before `)` / `]` outside strings.
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut in_str = false;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if in_str {
            if b == b'\\' && i + 1 < bytes.len() {
                out.push(b as char);
                out.push(bytes[i + 1] as char);
                i += 2;
                continue;
            }
            if b == b'"' {
                in_str = false;
            }
            let ch = s[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
            continue;
        }
        if b == b'"' {
            in_str = true;
            out.push('"');
            i += 1;
            continue;
        }
        if b == b' ' {
            let prev = out.bytes().last();
            let next = bytes.get(i + 1).copied();
            if matches!(prev, Some(b'(' | b'[' | b'#' | b'!'))
                || matches!(next, Some(b')' | b']' | b','))
            {
                i += 1;
                continue;
            }
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn attr_line(attr: &Attribute) -> usize {
    attr.pound_token.span.start().line
}

// ---------------------------------------------------------------------------
// Pass 1: discover external `mod name;` declarations gated as test or scoped
// ---------------------------------------------------------------------------

struct ModDecl {
    targets: [String; 2],
    is_test: bool,
    is_out_of_scope: bool,
    is_by_nature_if_test: bool,
    enclosing_is_test: bool,
}

struct ModDeclCollector<'a> {
    source: &'a SourceInfo,
    inline_mods: Vec<String>,
    in_test: bool,
    in_out_of_scope: bool,
    in_by_nature_if_test: bool,
    decls: Vec<ModDecl>,
}

impl ModDeclCollector<'_> {
    fn scope_from_attrs(&self, attrs: &[Attribute]) -> (bool, bool, bool) {
        let mut has_test = false;
        let mut is_out_of_scope = false;
        let mut is_by_nature_if_test = false;
        for attr in attrs {
            if is_test_attr(attr) {
                has_test = true;
            }
            let Some(parsed) = parse_gate_attr(attr) else {
                continue;
            };
            if !parsed.is_desktop() {
                continue;
            }
            let line = attr_line(attr);
            if let Some(feat) = self.source.out_of_scope_marker(line)
                && !feat.is_empty()
                && parsed.leaves_out("windows")
            {
                is_out_of_scope = true;
            }
            if let Some((side, reason)) = self.source.nature_marker(line)
                && !reason.is_empty()
                && side
                    .leaves_out_oses()
                    .iter()
                    .all(|os| parsed.leaves_out(os))
            {
                is_by_nature_if_test = true;
            }
        }
        (has_test, is_out_of_scope, is_by_nature_if_test)
    }
}

impl<'ast> Visit<'ast> for ModDeclCollector<'_> {
    fn visit_file(&mut self, node: &'ast syn::File) {
        let (has_test, is_oos, is_nature) = self.scope_from_attrs(&node.attrs);
        let prev = (
            self.in_test,
            self.in_out_of_scope,
            self.in_by_nature_if_test,
        );
        self.in_test |= has_test;
        self.in_out_of_scope |= is_oos;
        self.in_by_nature_if_test |= is_nature;
        visit::visit_file(self, node);
        (
            self.in_test,
            self.in_out_of_scope,
            self.in_by_nature_if_test,
        ) = prev;
    }

    fn visit_item_mod(&mut self, node: &'ast ItemMod) {
        let prev = (
            self.in_test,
            self.in_out_of_scope,
            self.in_by_nature_if_test,
        );
        let (has_test_attr, is_oos, is_nature) = self.scope_from_attrs(&node.attrs);
        let node_test = self.in_test || has_test_attr;
        let node_oos = self.in_out_of_scope || is_oos;
        let node_nature = self.in_by_nature_if_test || is_nature;

        if node.content.is_none() {
            self.decls.push(ModDecl {
                targets: module_targets(
                    &self.source.path,
                    &self.inline_mods,
                    &node.ident.to_string(),
                ),
                is_test: has_test_attr,
                is_out_of_scope: node_oos,
                is_by_nature_if_test: node_nature,
                enclosing_is_test: node_test,
            });
        } else {
            self.in_test = node_test;
            self.in_out_of_scope = node_oos;
            self.in_by_nature_if_test = node_nature;
            self.inline_mods.push(node.ident.to_string());
            visit::visit_item_mod(self, node);
            self.inline_mods.pop();
            (
                self.in_test,
                self.in_out_of_scope,
                self.in_by_nature_if_test,
            ) = prev;
        }
    }
}

// ---------------------------------------------------------------------------
// Pass 2: AST visitor for platform conditionals, paths, and ignores
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum CondMode {
    Data,
    Gate,
}

struct FileChecker<'a> {
    source: &'a SourceInfo,
    held_tests_only: bool,
    only_ignores: bool,
    os_imported: bool,
    in_test: bool,
    in_scoped: bool,
    cond_mode: CondMode,
    result: &'a mut ScanResult,
}

impl<'a> FileChecker<'a> {
    fn add_violation(&mut self, line: usize, what: String, is_test: bool) {
        let entry = self
            .result
            .violations
            .entry(self.source.path.clone())
            .or_default();
        entry.push(Found {
            path: self.source.path.clone(),
            line,
            what,
            text: self.source.line_text(line).trim().to_string(),
            test: is_test,
        });
    }

    fn make_found(&self, line: usize, what: String, is_test: bool) -> Found {
        Found {
            path: self.source.path.clone(),
            line,
            what,
            text: self.source.line_text(line).trim().to_string(),
            test: is_test,
        }
    }

    /// Evaluates a slice of attributes attached to one AST node (item, field,
    /// variant, param, arm, stmt, expr, or file). Returns `(new_in_test,
    /// new_in_scoped)` for visiting the node's children.
    fn check_attrs(&mut self, attrs: &[Attribute]) -> (bool, bool) {
        let has_test_attr = attrs.iter().any(is_test_attr);
        let node_test = self.in_test || has_test_attr;
        let mut node_scoped = self.in_scoped;

        for attr in attrs {
            let Some(parsed) = parse_gate_attr(attr) else {
                continue;
            };
            let line = attr_line(attr);
            let what = format_attr_what(self.source, attr);

            // Rule 3: ignores on Windows fail EVERYWHERE (homes, per_os, scoped).
            if parsed.is_windows_ignore() {
                self.result.ignores.push(self.make_found(line, what, true));
                continue;
            }
            if parsed.is_bad_ignore() {
                self.add_violation(
                    line,
                    format!(
                        "{what} (an ignore on Windows reads `ignore = \"windows: <symptom>\"`)"
                    ),
                    true,
                );
                continue;
            }
            if self.only_ignores || !parsed.is_desktop() {
                continue;
            }
            if self.held_tests_only && !node_test {
                continue;
            }

            let feature = self.source.out_of_scope_marker(line);
            let excludes_windows = parsed.leaves_out("windows");
            if feature.is_some_and(|f| !f.is_empty()) && excludes_windows {
                self.result.marked.push(self.make_found(line, what, true));
                node_scoped = true;
                continue;
            }

            let nature = self.source.nature_marker(line);
            let nature_leaves_out = nature.as_ref().is_some_and(|(side, _)| {
                side.leaves_out_oses()
                    .iter()
                    .all(|os| parsed.leaves_out(os))
            });
            if let Some((side, ref reason)) = nature
                && !reason.is_empty()
                && nature_leaves_out
                && node_test
            {
                self.result.by_nature.push((
                    format!("{} only by nature ({reason})", side.as_str()),
                    self.make_found(line, what, true),
                ));
                node_scoped = true;
                continue;
            }

            if node_scoped {
                continue;
            }

            let mut msg = what;
            if let Some(feat) = feature {
                if feat.is_empty() {
                    msg.push_str(
                        " (its `out of scope on Windows:` comment names no feature Windows leaves out)",
                    );
                } else {
                    msg.push_str(
                        " (marked out of scope on Windows, but what it gates is built for Windows)",
                    );
                }
            } else if let Some((side, reason)) = nature {
                if reason.is_empty() {
                    let _ = write!(
                        msg,
                        " (its `{} only by nature:` comment gives no reason)",
                        side.as_str()
                    );
                } else if !nature_leaves_out {
                    let others = side
                        .leaves_out_oses()
                        .iter()
                        .map(|o| os_display_name(o))
                        .collect::<Vec<_>>()
                        .join(" or ");
                    let _ = write!(
                        msg,
                        " (marked {} only by nature, but it does not leave out {others})",
                        side.as_str()
                    );
                } else {
                    let _ = write!(
                        msg,
                        " (only a test may be {} only by nature; code goes in a home)",
                        side.as_str()
                    );
                }
            }
            self.add_violation(line, msg, node_test);
        }

        (node_test, node_scoped)
    }

    /// Evaluates a `cfg!(...)` macro. `bare_if_negated` is `Some(false)` for
    /// `if cfg!(...) {`, `Some(true)` for `if !cfg!(...) {`, or `None` otherwise.
    /// Returns `true` if this gate exempts its `then` block.
    fn check_cfg_macro(&mut self, mac: &Macro, bare_if_negated: Option<bool>) -> bool {
        if self.only_ignores {
            return false;
        }
        let pred = CfgExpr::parse_tokens(mac.tokens.clone());
        if !pred.is_desktop() {
            return false;
        }
        if self.cond_mode == CondMode::Data && bare_if_negated.is_none() {
            return false;
        }
        if self.held_tests_only && !self.in_test {
            return false;
        }
        let line = mac.path.span().start().line;
        let what = format!("cfg!({})", collapse_whitespace(&mac.tokens.to_string()));
        let feature = self.source.out_of_scope_marker(line);
        let excludes_windows = match bare_if_negated {
            Some(false) => pred.eval_on_os("windows") == Some(false),
            Some(true) => pred.eval_on_os("windows") == Some(true),
            None => false,
        };
        if feature.is_some_and(|f| !f.is_empty()) && excludes_windows {
            self.result.marked.push(self.make_found(line, what, true));
            return true;
        }
        if self.in_scoped {
            return false;
        }
        let mut msg = what;
        if let Some(feat) = feature {
            if feat.is_empty() {
                msg.push_str(
                    " (its `out of scope on Windows:` comment names no feature Windows leaves out)",
                );
            } else {
                msg.push_str(
                    " (marked out of scope on Windows, but what it gates is built for Windows)",
                );
            }
        }
        self.add_violation(line, msg, self.in_test);
        false
    }

    fn check_path_segments(&mut self, path: &SynPath) {
        if self.only_ignores || self.in_scoped {
            return;
        }
        if self.held_tests_only && !self.in_test {
            return;
        }
        let segs: Vec<String> = path.segments.iter().map(|s| s.ident.to_string()).collect();
        let what = match segs.as_slice() {
            [a, b, c, ..]
                if a == "std" && b == "os" && matches!(c.as_str(), "unix" | "windows") =>
            {
                format!("std::os::{c}")
            }
            [a, b, ..]
                if path.leading_colon.is_none()
                    && a == "os"
                    && matches!(b.as_str(), "unix" | "windows") =>
            {
                format!("std::os::{b}")
            }
            [a, _, ..] if matches!(a.as_str(), "libc" | "windows_sys") => format!("{a}::"),
            _ => return,
        };
        let line = path.span().start().line;
        self.add_violation(line, what, self.in_test);
    }

    fn scan_macro_tokens(&mut self, tokens: TokenStream) {
        if tokens.is_empty() {
            return;
        }
        // Prefer real AST traversal whenever the macro body (or a `macro_rules!`
        // arm's `{ ... }` group) parses as Rust items, statements, or expressions.
        if let Ok(file) = syn::parse2::<syn::File>(tokens.clone()) {
            let prev = self.cond_mode;
            self.cond_mode = CondMode::Data;
            self.visit_file(&file);
            self.cond_mode = prev;
            return;
        }
        if let Ok(stmts) = syn::Block::parse_within.parse2(tokens.clone()) {
            let prev = self.cond_mode;
            self.cond_mode = CondMode::Data;
            for stmt in &stmts {
                self.visit_stmt(stmt);
            }
            self.cond_mode = prev;
            return;
        }
        if let Ok(exprs) = syn::punctuated::Punctuated::<Expr, syn::Token![,]>::parse_terminated
            .parse2(tokens.clone())
        {
            let prev = self.cond_mode;
            self.cond_mode = CondMode::Data;
            for expr in &exprs {
                self.visit_expr(expr);
            }
            self.cond_mode = prev;
            return;
        }

        // Token-level fallback for unparsed macro definitions (`macro_rules!` arms
        // with `$metavar`s) or custom DSLs.
        let tts: Vec<TokenTree> = tokens.into_iter().collect();
        let n = tts.len();
        let mut i = 0;
        while i < n {
            // Check for consecutive `#[...]` / `#![...]` attribute runs so sibling
            // `#[test]` and `out of scope on Windows:` markers apply together.
            if let TokenTree::Punct(p) = &tts[i]
                && p.as_char() == '#'
            {
                let mut run_end = i;
                let mut parsed_attrs = Vec::new();
                let mut run_has_test = false;
                while run_end < n {
                    let TokenTree::Punct(hash) = &tts[run_end] else {
                        break;
                    };
                    if hash.as_char() != '#' {
                        break;
                    }
                    let mut j = run_end + 1;
                    let mut is_inner = false;
                    if let Some(TokenTree::Punct(bang)) = tts.get(j)
                        && bang.as_char() == '!'
                    {
                        is_inner = true;
                        j += 1;
                    }
                    let Some(TokenTree::Group(g)) = tts.get(j) else {
                        break;
                    };
                    if g.delimiter() != Delimiter::Bracket {
                        break;
                    }
                    if bracket_is_test_attr(g.stream()) {
                        run_has_test = true;
                    }
                    if let Some((is_cfg_attr, inner_tokens)) = extract_cfg_from_bracket(g.stream())
                        && let Some(parsed) =
                            ParsedGateAttr::from_tokens(is_cfg_attr, inner_tokens.clone())
                    {
                        if parsed.needs_test() {
                            run_has_test = true;
                        }
                        parsed_attrs.push((
                            hash.span().start().line,
                            is_inner,
                            is_cfg_attr,
                            inner_tokens,
                            parsed,
                        ));
                    }
                    run_end = j + 1;
                }
                if run_end > i {
                    let attr_test = self.in_test || run_has_test;
                    let mut run_scoped = self.in_scoped;
                    for (line, is_inner, is_cfg_attr, inner_tokens, parsed) in parsed_attrs {
                        let kind = if is_cfg_attr { "cfg_attr" } else { "cfg" };
                        let what = format!(
                            "#{}[{kind}({})]",
                            if is_inner { "!" } else { "" },
                            collapse_whitespace(&inner_tokens.to_string())
                        );
                        if parsed.is_windows_ignore() {
                            self.result.ignores.push(self.make_found(line, what, true));
                        } else if parsed.is_bad_ignore() {
                            self.add_violation(
                                line,
                                format!("{what} (an ignore on Windows reads `ignore = \"windows: <symptom>\"`)"),
                                true,
                            );
                        } else if !self.only_ignores
                            && parsed.is_desktop()
                            && (!self.held_tests_only || attr_test)
                        {
                            let feature = self.source.out_of_scope_marker(line);
                            if feature.is_some_and(|f| !f.is_empty())
                                && parsed.leaves_out("windows")
                            {
                                self.result.marked.push(self.make_found(line, what, true));
                                run_scoped = true;
                                continue;
                            }
                            let nature = self.source.nature_marker(line);
                            let nature_leaves_out = nature.as_ref().is_some_and(|(side, _)| {
                                side.leaves_out_oses()
                                    .iter()
                                    .all(|os| parsed.leaves_out(os))
                            });
                            if let Some((side, ref reason)) = nature
                                && !reason.is_empty()
                                && nature_leaves_out
                                && attr_test
                            {
                                self.result.by_nature.push((
                                    format!("{} only by nature ({reason})", side.as_str()),
                                    self.make_found(line, what, true),
                                ));
                                run_scoped = true;
                                continue;
                            }
                            if !run_scoped {
                                self.add_violation(line, what, attr_test);
                            }
                        }
                    }
                    i = run_end;
                    continue;
                }
            }

            // Check for `libc::`, `windows_sys::`, `std::os::(unix|windows)`, `os::(unix|windows)`
            if !self.only_ignores
                && !self.in_scoped
                && (!self.held_tests_only || self.in_test)
                && let TokenTree::Ident(id) = &tts[i]
            {
                let s = ident_name(id);
                if s == "cfg" {
                    if let (Some(TokenTree::Punct(bang)), Some(TokenTree::Group(g))) =
                        (tts.get(i + 1), tts.get(i + 2))
                        && bang.as_char() == '!'
                        && g.delimiter() == Delimiter::Parenthesis
                    {
                        // Look back past unary `!` for `if`/`while`/`match`.
                        let mut prev_idx = i;
                        while prev_idx > 0
                            && matches!(&tts[prev_idx - 1], TokenTree::Punct(p) if p.as_char() == '!')
                        {
                            prev_idx -= 1;
                        }
                        let prev_is_gate = prev_idx > 0
                            && matches!(&tts[prev_idx - 1], TokenTree::Ident(prev) if matches!(prev.to_string().as_str(), "if" | "while" | "match"));
                        if prev_is_gate || self.cond_mode == CondMode::Gate {
                            let pred = CfgExpr::parse_tokens(g.stream());
                            if pred.is_desktop() {
                                let line = id.span().start().line;
                                let what = format!(
                                    "cfg!({})",
                                    collapse_whitespace(&g.stream().to_string())
                                );
                                self.add_violation(line, what, self.in_test);
                            }
                        }
                        i += 3;
                        continue;
                    }
                } else if matches!(s.as_str(), "libc" | "windows_sys")
                    && is_double_colon(&tts, i + 1)
                {
                    self.add_violation(id.span().start().line, format!("{s}::"), self.in_test);
                    i += 3;
                    continue;
                } else if s == "std"
                    && is_double_colon(&tts, i + 1)
                    && is_ident(&tts, i + 3, "os")
                    && is_double_colon(&tts, i + 4)
                {
                    if let Some(os_name) = ident_if_unix_or_windows(&tts, i + 6) {
                        self.add_violation(
                            id.span().start().line,
                            format!("std::os::{os_name}"),
                            self.in_test,
                        );
                        i += 7;
                        continue;
                    }
                } else if s == "os" && is_double_colon(&tts, i + 1) {
                    let preceded_by_colon =
                        i >= 1 && matches!(&tts[i - 1], TokenTree::Punct(p) if p.as_char() == ':');
                    if !preceded_by_colon
                        && let Some(os_name) = ident_if_unix_or_windows(&tts, i + 3)
                    {
                        self.add_violation(
                            id.span().start().line,
                            format!("std::os::{os_name}"),
                            self.in_test,
                        );
                        i += 4;
                        continue;
                    }
                }
            }

            if let TokenTree::Group(g) = &tts[i] {
                self.scan_macro_tokens(g.stream());
            }
            i += 1;
        }
    }

    fn with_scope<F: FnOnce(&mut Self)>(&mut self, attrs: &[Attribute], f: F) {
        let prev_test = self.in_test;
        let prev_scoped = self.in_scoped;
        let (next_test, next_scoped) = self.check_attrs(attrs);
        self.in_test = next_test;
        self.in_scoped = next_scoped;
        f(self);
        self.in_test = prev_test;
        self.in_scoped = prev_scoped;
    }
}

fn is_double_colon(tts: &[TokenTree], i: usize) -> bool {
    matches!(
        (tts.get(i), tts.get(i + 1)),
        (Some(TokenTree::Punct(p1)), Some(TokenTree::Punct(p2)))
            if p1.as_char() == ':' && p2.as_char() == ':'
    )
}

fn is_ident(tts: &[TokenTree], i: usize, name: &str) -> bool {
    matches!(tts.get(i), Some(TokenTree::Ident(id)) if id == name)
}

fn ident_if_unix_or_windows(tts: &[TokenTree], i: usize) -> Option<&'static str> {
    match tts.get(i) {
        Some(TokenTree::Ident(id)) if id == "unix" => Some("unix"),
        Some(TokenTree::Ident(id)) if id == "windows" => Some("windows"),
        _ => None,
    }
}

fn bracket_is_test_attr(stream: TokenStream) -> bool {
    let tts: Vec<TokenTree> = stream.into_iter().collect();
    let mut last_ident: Option<String> = None;
    let mut i = 0;
    while i < tts.len() {
        match &tts[i] {
            TokenTree::Ident(id) => {
                last_ident = Some(ident_name(id));
                i += 1;
            }
            TokenTree::Punct(p) if p.as_char() == ':' && is_double_colon(&tts, i) => {
                i += 2;
            }
            TokenTree::Group(g)
                if g.delimiter() == Delimiter::Parenthesis && i + 1 == tts.len() =>
            {
                break;
            }
            _ => return false,
        }
    }
    last_ident.as_deref() == Some("test")
}

fn extract_cfg_from_bracket(stream: TokenStream) -> Option<(bool, TokenStream)> {
    let mut it = stream.into_iter();
    let TokenTree::Ident(id) = it.next()? else {
        return None;
    };
    let is_cfg_attr = match ident_name(&id).as_str() {
        "cfg" => false,
        "cfg_attr" => true,
        _ => return None,
    };
    let TokenTree::Group(g) = it.next()? else {
        return None;
    };
    if g.delimiter() != Delimiter::Parenthesis || it.next().is_some() {
        return None;
    }
    Some((is_cfg_attr, g.stream()))
}

fn is_cfg_macro_path(path: &SynPath) -> bool {
    let segs: Vec<&syn::Ident> = path.segments.iter().map(|s| &s.ident).collect();
    match segs.as_slice() {
        [a] => *a == "cfg",
        [a, b] => (*a == "core" || *a == "std") && *b == "cfg",
        _ => false,
    }
}

fn extract_bare_or_negated_cfg_macro(expr: &Expr) -> Option<(&Macro, bool)> {
    match expr {
        Expr::Macro(m) if is_cfg_macro_path(&m.mac.path) => Some((&m.mac, false)),
        Expr::Unary(ExprUnary {
            op: UnOp::Not(_),
            expr: inner,
            ..
        }) => match inner.as_ref() {
            Expr::Macro(m) if is_cfg_macro_path(&m.mac.path) => Some((&m.mac, true)),
            _ => None,
        },
        _ => None,
    }
}

fn if_chain_is_value(node: &ExprIf) -> bool {
    if block_runs_code(&node.then_branch) {
        return false;
    }
    let Some((_, else_expr)) = &node.else_branch else {
        return false;
    };
    match else_expr.as_ref() {
        Expr::If(next) => if_chain_is_value(next),
        Expr::Block(b) => !block_runs_code(&b.block),
        _ => false,
    }
}

fn match_is_value(node: &ExprMatch) -> bool {
    !node.arms.is_empty() && node.arms.iter().all(|arm| !expr_runs_code(&arm.body))
}

fn block_runs_code(block: &syn::Block) -> bool {
    match block.stmts.as_slice() {
        [] => true,
        [Stmt::Expr(expr, None)] => expr_runs_code(expr),
        _ => true,
    }
}

fn expr_runs_code(expr: &Expr) -> bool {
    match expr {
        Expr::Block(b) => block_runs_code(&b.block),
        Expr::Tuple(t) if t.elems.is_empty() => true,
        Expr::Return(_) | Expr::Break(_) | Expr::Continue(_) => true,
        Expr::Macro(m) => m
            .mac
            .path
            .segments
            .last()
            .is_some_and(|seg| SIDE_EFFECT_MACROS.contains(&seg.ident.to_string().as_str())),
        _ => false,
    }
}

fn collect_use_paths(tree: &UseTree, prefix: &mut Vec<String>, out: &mut Vec<Vec<String>>) {
    match tree {
        UseTree::Path(p) => {
            prefix.push(p.ident.to_string());
            collect_use_paths(&p.tree, prefix, out);
            prefix.pop();
        }
        UseTree::Name(n) => {
            let mut path = prefix.clone();
            path.push(n.ident.to_string());
            out.push(path);
        }
        UseTree::Rename(r) => {
            let mut path = prefix.clone();
            path.push(r.ident.to_string());
            out.push(path);
        }
        UseTree::Glob(_) => {
            out.push(prefix.clone());
        }
        UseTree::Group(g) => {
            for item in &g.items {
                collect_use_paths(item, prefix, out);
            }
        }
    }
}

fn file_imports_std_os(file: &syn::File) -> bool {
    struct OsImportFinder(bool);
    impl<'ast> Visit<'ast> for OsImportFinder {
        fn visit_item_use(&mut self, node: &'ast ItemUse) {
            if self.0 {
                return;
            }
            let mut paths = Vec::new();
            let mut prefix = Vec::new();
            collect_use_paths(&node.tree, &mut prefix, &mut paths);
            for path in paths {
                let segs: Vec<&str> = path.iter().map(String::as_str).collect();
                if matches!(segs.as_slice(), ["std", "os"] | ["std", "os", "self"]) {
                    self.0 = true;
                    return;
                }
            }
        }
    }
    let mut finder = OsImportFinder(false);
    finder.visit_file(file);
    finder.0
}

fn item_attrs(item: &Item) -> &[Attribute] {
    match item {
        Item::Const(i) => &i.attrs,
        Item::Enum(i) => &i.attrs,
        Item::ExternCrate(i) => &i.attrs,
        Item::Fn(i) => &i.attrs,
        Item::ForeignMod(i) => &i.attrs,
        Item::Impl(i) => &i.attrs,
        Item::Macro(i) => &i.attrs,
        Item::Mod(i) => &i.attrs,
        Item::Static(i) => &i.attrs,
        Item::Struct(i) => &i.attrs,
        Item::Trait(i) => &i.attrs,
        Item::TraitAlias(i) => &i.attrs,
        Item::Type(i) => &i.attrs,
        Item::Union(i) => &i.attrs,
        Item::Use(i) => &i.attrs,
        _ => &[],
    }
}

fn impl_item_attrs(item: &ImplItem) -> &[Attribute] {
    match item {
        ImplItem::Const(i) => &i.attrs,
        ImplItem::Fn(i) => &i.attrs,
        ImplItem::Type(i) => &i.attrs,
        ImplItem::Macro(i) => &i.attrs,
        _ => &[],
    }
}

fn trait_item_attrs(item: &TraitItem) -> &[Attribute] {
    match item {
        TraitItem::Const(i) => &i.attrs,
        TraitItem::Fn(i) => &i.attrs,
        TraitItem::Type(i) => &i.attrs,
        TraitItem::Macro(i) => &i.attrs,
        _ => &[],
    }
}

fn foreign_item_attrs(item: &ForeignItem) -> &[Attribute] {
    match item {
        ForeignItem::Fn(i) => &i.attrs,
        ForeignItem::Static(i) => &i.attrs,
        ForeignItem::Type(i) => &i.attrs,
        ForeignItem::Macro(i) => &i.attrs,
        _ => &[],
    }
}

fn expr_attrs(expr: &Expr) -> &[Attribute] {
    match expr {
        Expr::Array(e) => &e.attrs,
        Expr::Assign(e) => &e.attrs,
        Expr::Async(e) => &e.attrs,
        Expr::Await(e) => &e.attrs,
        Expr::Binary(e) => &e.attrs,
        Expr::Block(e) => &e.attrs,
        Expr::Break(e) => &e.attrs,
        Expr::Call(e) => &e.attrs,
        Expr::Cast(e) => &e.attrs,
        Expr::Closure(e) => &e.attrs,
        Expr::Const(e) => &e.attrs,
        Expr::Continue(e) => &e.attrs,
        Expr::Field(e) => &e.attrs,
        Expr::ForLoop(e) => &e.attrs,
        Expr::Group(e) => &e.attrs,
        Expr::If(e) => &e.attrs,
        Expr::Index(e) => &e.attrs,
        Expr::Infer(e) => &e.attrs,
        Expr::Let(e) => &e.attrs,
        Expr::Lit(e) => &e.attrs,
        Expr::Loop(e) => &e.attrs,
        Expr::Macro(e) => &e.attrs,
        Expr::Match(e) => &e.attrs,
        Expr::MethodCall(e) => &e.attrs,
        Expr::Paren(e) => &e.attrs,
        Expr::Path(e) => &e.attrs,
        Expr::Range(e) => &e.attrs,
        Expr::RawAddr(e) => &e.attrs,
        Expr::Reference(e) => &e.attrs,
        Expr::Repeat(e) => &e.attrs,
        Expr::Return(e) => &e.attrs,
        Expr::Struct(e) => &e.attrs,
        Expr::Try(e) => &e.attrs,
        Expr::TryBlock(e) => &e.attrs,
        Expr::Tuple(e) => &e.attrs,
        Expr::Unary(e) => &e.attrs,
        Expr::Unsafe(e) => &e.attrs,
        Expr::While(e) => &e.attrs,
        Expr::Yield(e) => &e.attrs,
        _ => &[],
    }
}

impl<'ast> Visit<'ast> for FileChecker<'_> {
    fn visit_file(&mut self, node: &'ast syn::File) {
        self.with_scope(&node.attrs, |this| {
            for item in &node.items {
                this.visit_item(item);
            }
        });
    }

    fn visit_item(&mut self, node: &'ast Item) {
        let attrs = item_attrs(node);
        self.with_scope(attrs, |this| {
            // `visit_item` would call `visit_attribute` again, which we don't override,
            // so delegating to `visit::visit_item` visits all children cleanly.
            visit::visit_item(this, node);
        });
    }

    fn visit_item_use(&mut self, node: &'ast ItemUse) {
        if !self.only_ignores && !self.in_scoped && (!self.held_tests_only || self.in_test) {
            let mut paths = Vec::new();
            let mut prefix = Vec::new();
            collect_use_paths(&node.tree, &mut prefix, &mut paths);
            let mut named = BTreeSet::new();
            for path in paths {
                let segs: Vec<&str> = path.iter().map(String::as_str).collect();
                let hit = match segs.as_slice() {
                    ["std", "os", os @ ("unix" | "windows"), ..] => {
                        Some(format!("use std::os::{os}"))
                    }
                    ["os", os @ ("unix" | "windows"), ..]
                        if self.os_imported && node.leading_colon.is_none() =>
                    {
                        Some(format!("use std::os::{os}"))
                    }
                    [c @ ("libc" | "windows_sys"), ..] => Some(format!("use {c}")),
                    _ => None,
                };
                if let Some(what) = hit {
                    named.insert(what);
                }
            }
            let line = node.use_token.span.start().line;
            for what in named {
                self.add_violation(line, what, self.in_test);
            }
        }
    }

    fn visit_impl_item(&mut self, node: &'ast ImplItem) {
        self.with_scope(impl_item_attrs(node), |this| {
            visit::visit_impl_item(this, node);
        });
    }

    fn visit_trait_item(&mut self, node: &'ast TraitItem) {
        self.with_scope(trait_item_attrs(node), |this| {
            visit::visit_trait_item(this, node);
        });
    }

    fn visit_foreign_item(&mut self, node: &'ast ForeignItem) {
        self.with_scope(foreign_item_attrs(node), |this| {
            visit::visit_foreign_item(this, node);
        });
    }

    fn visit_field(&mut self, node: &'ast Field) {
        self.with_scope(&node.attrs, |this| {
            visit::visit_field(this, node);
        });
    }

    fn visit_variant(&mut self, node: &'ast Variant) {
        self.with_scope(&node.attrs, |this| {
            visit::visit_variant(this, node);
        });
    }

    fn visit_fn_arg(&mut self, node: &'ast FnArg) {
        let attrs = match node {
            FnArg::Receiver(r) => &r.attrs,
            FnArg::Typed(t) => &t.attrs,
        };
        self.with_scope(attrs, |this| {
            visit::visit_fn_arg(this, node);
        });
    }

    fn visit_field_value(&mut self, node: &'ast syn::FieldValue) {
        self.with_scope(&node.attrs, |this| {
            visit::visit_field_value(this, node);
        });
    }

    fn visit_generic_param(&mut self, node: &'ast syn::GenericParam) {
        let attrs = match node {
            syn::GenericParam::Lifetime(l) => &l.attrs,
            syn::GenericParam::Type(t) => &t.attrs,
            syn::GenericParam::Const(c) => &c.attrs,
        };
        self.with_scope(attrs, |this| {
            visit::visit_generic_param(this, node);
        });
    }

    fn visit_stmt(&mut self, node: &'ast Stmt) {
        match node {
            Stmt::Local(local) => {
                self.with_scope(&local.attrs, |this| {
                    visit::visit_local(this, local);
                });
            }
            Stmt::Item(item) => self.visit_item(item),
            Stmt::Expr(expr, _) => self.visit_expr(expr),
            Stmt::Macro(m) => {
                self.with_scope(&m.attrs, |this| {
                    this.visit_macro(&m.mac);
                });
            }
        }
    }

    fn visit_arm(&mut self, node: &'ast Arm) {
        self.with_scope(&node.attrs, |this| {
            this.visit_pat(&node.pat);
            if let Some((_, guard)) = &node.guard {
                let prev = this.cond_mode;
                this.cond_mode = CondMode::Gate;
                this.visit_expr(guard);
                this.cond_mode = prev;
            }
            let prev = this.cond_mode;
            this.cond_mode = CondMode::Data;
            this.visit_expr(&node.body);
            this.cond_mode = prev;
        });
    }

    fn visit_expr(&mut self, node: &'ast Expr) {
        // Handle Expr::If iteratively so `else if` inherits chain value-ness cleanly.
        if let Expr::If(expr_if) = node {
            self.visit_if_chain(expr_if);
            return;
        }
        let attrs = expr_attrs(node);
        self.with_scope(attrs, |this| match node {
            Expr::While(w) => {
                let prev = this.cond_mode;
                this.cond_mode = CondMode::Gate;
                this.visit_expr(&w.cond);
                this.cond_mode = CondMode::Data;
                this.visit_block(&w.body);
                this.cond_mode = prev;
            }
            Expr::Match(m) => {
                let prev = this.cond_mode;
                this.cond_mode = if match_is_value(m) {
                    CondMode::Data
                } else {
                    CondMode::Gate
                };
                this.visit_expr(&m.expr);
                this.cond_mode = CondMode::Data;
                for arm in &m.arms {
                    this.visit_arm(arm);
                }
                this.cond_mode = prev;
            }
            Expr::Block(b) => {
                let prev = this.cond_mode;
                this.cond_mode = CondMode::Data;
                visit::visit_expr_block(this, b);
                this.cond_mode = prev;
            }
            Expr::Async(a) => {
                let prev = this.cond_mode;
                this.cond_mode = CondMode::Data;
                visit::visit_expr_async(this, a);
                this.cond_mode = prev;
            }
            Expr::Loop(l) => {
                let prev = this.cond_mode;
                this.cond_mode = CondMode::Data;
                visit::visit_expr_loop(this, l);
                this.cond_mode = prev;
            }
            Expr::ForLoop(f) => {
                let prev = this.cond_mode;
                this.cond_mode = CondMode::Data;
                visit::visit_expr_for_loop(this, f);
                this.cond_mode = prev;
            }
            _ => visit::visit_expr(this, node),
        });
    }

    fn visit_macro(&mut self, node: &'ast Macro) {
        if is_cfg_macro_path(&node.path) {
            self.check_cfg_macro(node, None);
        } else {
            self.visit_path(&node.path);
            self.scan_macro_tokens(node.tokens.clone());
        }
    }

    fn visit_path(&mut self, node: &'ast SynPath) {
        self.check_path_segments(node);
        visit::visit_path(self, node);
    }
}

impl FileChecker<'_> {
    fn visit_if_chain(&mut self, root_if: &ExprIf) {
        let is_value = if_chain_is_value(root_if);
        let mut cur = root_if;
        let mut depth = 0usize;
        let mut saved_scopes: Vec<(bool, bool)> = Vec::new();

        loop {
            let prev_test = self.in_test;
            let prev_scoped = self.in_scoped;
            let (next_test, next_scoped) = self.check_attrs(&cur.attrs);
            saved_scopes.push((prev_test, prev_scoped));
            depth += 1;
            self.in_test = next_test;
            self.in_scoped = next_scoped;

            let prev_cond = self.cond_mode;
            let then_exempt = if is_value {
                self.cond_mode = CondMode::Data;
                self.visit_expr(&cur.cond);
                false
            } else if let Some((mac, negated)) = extract_bare_or_negated_cfg_macro(&cur.cond) {
                self.cond_mode = CondMode::Gate;
                self.check_cfg_macro(mac, Some(negated))
            } else {
                self.cond_mode = CondMode::Gate;
                self.visit_expr(&cur.cond);
                false
            };

            self.cond_mode = CondMode::Data;
            let before_then_scoped = self.in_scoped;
            if then_exempt {
                self.in_scoped = true;
            }
            self.visit_block(&cur.then_branch);
            self.in_scoped = before_then_scoped;
            self.cond_mode = prev_cond;

            match &cur.else_branch {
                Some((_, else_expr)) => {
                    if let Expr::If(next_if) = else_expr.as_ref() {
                        cur = next_if;
                        continue;
                    }
                    let prev_c = self.cond_mode;
                    self.cond_mode = CondMode::Data;
                    self.visit_expr(else_expr);
                    self.cond_mode = prev_c;
                    break;
                }
                None => break,
            }
        }

        for _ in 0..depth {
            if let Some((pt, ps)) = saved_scopes.pop() {
                self.in_test = pt;
                self.in_scoped = ps;
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Tree walking, two-pass scan, and CLI reporting
// ---------------------------------------------------------------------------

fn rust_files(root: &Path) -> Result<Vec<String>, std::io::Error> {
    let crates = root.join("crates");
    if !crates.exists() {
        return Ok(Vec::new());
    }
    let mut files = Vec::new();
    collect_rs_files(root, &crates, &mut files)?;
    files.sort();
    Ok(files)
}

fn collect_rs_files(root: &Path, dir: &Path, out: &mut Vec<String>) -> Result<(), std::io::Error> {
    let mut entries: Vec<_> = fs::read_dir(dir)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        let path = entry.path();
        let ft = entry.file_type()?;
        if ft.is_dir() {
            if name_str == "target" || name_str.starts_with('.') {
                continue;
            }
            collect_rs_files(root, &path, out)?;
        } else if name_str.ends_with(".rs")
            && (ft.is_file() || (ft.is_symlink() && fs::metadata(&path).is_ok_and(|m| m.is_file())))
        {
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            out.push(rel);
        }
    }
    Ok(())
}

fn is_relevant(text: &str) -> bool {
    text.contains("cfg")
        || text.contains("libc")
        || text.contains("windows_sys")
        || text.contains("os::")
}

pub fn scan(root: &Path) -> Result<ScanResult, std::io::Error> {
    let files = rust_files(root)?;
    let mut parsed_files: Vec<(SourceInfo, Option<syn::File>, Vec<ModDecl>)> = Vec::new();
    let mut result = ScanResult::default();

    for path in files {
        let bytes = fs::read(root.join(&path))?;
        let text = String::from_utf8_lossy(&bytes).into_owned();
        if !is_relevant(&text) {
            continue;
        }
        let info = SourceInfo::new(path.clone(), text);
        match syn::parse_file(&info.text) {
            Ok(ast) => {
                let mut collector = ModDeclCollector {
                    source: &info,
                    inline_mods: Vec::new(),
                    in_test: false,
                    in_out_of_scope: false,
                    in_by_nature_if_test: false,
                    decls: Vec::new(),
                };
                collector.visit_file(&ast);
                let decls = collector.decls;
                parsed_files.push((info, Some(ast), decls));
            }
            Err(err) => {
                let line = err.span().start().line.max(1);
                result
                    .violations
                    .entry(path.clone())
                    .or_default()
                    .push(Found {
                        path,
                        line,
                        what: format!("parse error: {err}"),
                        text: info.line_text(line).trim().to_string(),
                        test: false,
                    });
            }
        }
    }

    // Pass 1a: propagate `test_modules` fixpoint.
    let mut test_modules = BTreeSet::new();
    loop {
        let before = test_modules.len();
        for (info, _, decls) in &parsed_files {
            let file_is_test = is_test_file(&info.path) || under(&info.path, &test_modules);
            for decl in decls {
                if file_is_test || decl.is_test || decl.enclosing_is_test {
                    for t in &decl.targets {
                        test_modules.insert(t.clone());
                    }
                }
            }
        }
        if test_modules.len() == before {
            break;
        }
    }

    // Pass 1b: propagate `scoped_modules` fixpoint (out-of-scope or valid by-nature test mod).
    let mut scoped_modules = BTreeSet::new();
    loop {
        let before = scoped_modules.len();
        for (info, _, decls) in &parsed_files {
            let file_is_test = is_test_file(&info.path) || under(&info.path, &test_modules);
            let file_is_scoped = under(&info.path, &scoped_modules);
            for decl in decls {
                let decl_is_test = file_is_test || decl.enclosing_is_test;
                if file_is_scoped
                    || decl.is_out_of_scope
                    || (decl.is_by_nature_if_test && decl_is_test)
                {
                    for t in &decl.targets {
                        scoped_modules.insert(t.clone());
                    }
                }
            }
        }
        if scoped_modules.len() == before {
            break;
        }
    }

    // Pass 2: check every parsed file.
    for (info, ast, _) in &parsed_files {
        let Some(ast) = ast else { continue };
        let home = is_home(&info.path);
        let only_ignores = under(&info.path, &scoped_modules) || (home && per_os(&info.path));
        let held_tests_only = home && !is_integration_test(&info.path);
        let in_test = is_test_file(&info.path) || under(&info.path, &test_modules);
        let os_imported = file_imports_std_os(ast);

        let mut checker = FileChecker {
            source: info,
            held_tests_only,
            only_ignores,
            os_imported,
            in_test,
            in_scoped: false,
            cond_mode: CondMode::Data,
            result: &mut result,
        };
        checker.visit_file(ast);
    }

    for violations in result.violations.values_mut() {
        violations.sort_by_key(|f| f.line);
    }
    Ok(result)
}

fn missing_inputs(root: &Path, tracked: &Path) -> Result<Vec<String>, String> {
    if !tracked.exists() {
        return Err(format!(
            "platform-check: no {}; build/checks/inputs.py writes it, and `just test` runs that first",
            tracked.display()
        ));
    }
    let content = fs::read_to_string(tracked)
        .map_err(|e| format!("platform-check: reading {}: {e}", tracked.display()))?;
    Ok(content
        .lines()
        .filter(|n| n.starts_with("crates/") && n.ends_with(".rs") && !root.join(n).exists())
        .map(ToOwned::to_owned)
        .collect())
}

fn show(found: &Found, kind: Option<&str>) -> String {
    let kind = kind.unwrap_or(if found.test { "test" } else { "code" });
    let what = if found.what.starts_with('#') {
        &found.what
    } else {
        &found.text
    };
    format!("  {}:{}: {kind}: {what}", found.path, found.line)
}

pub fn check(
    root: &Path,
    listing: bool,
    tracked: Option<&Path>,
    out: &mut impl Write,
) -> Result<i32, Box<dyn std::error::Error>> {
    if let Some(tracked) = tracked {
        let missing = missing_inputs(root, tracked)?;
        if !missing.is_empty() {
            writeln!(
                out,
                "platform-check: tracked Rust files the check was not given (a crate build/crates.bzl lacks: list it in Cargo.toml's members and run `just buckify`):"
            )?;
            for name in missing.iter().take(20) {
                writeln!(out, "  {name}")?;
            }
            return Ok(1);
        }
    }

    let result = scan(root)?;
    if !result.violations.is_empty() {
        writeln!(
            out,
            "platform-check: desktop-platform conditionals outside the homes (or in their tests)"
        )?;
        writeln!(
            out,
            "(move them into a home, docs/TESTING.md \"Holding a test back on Windows\"):"
        )?;
        for (name, found) in &result.violations {
            writeln!(out, "{name}: {}", found.len())?;
            if !listing {
                for f in found {
                    writeln!(out, "{}", show(f, None))?;
                }
            }
        }
    }
    if !result.ignores.is_empty() {
        writeln!(
            out,
            "platform-check: tests ignored on Windows; fix them, or compile them out naming what Windows leaves out:"
        )?;
        if !listing {
            for f in &result.ignores {
                writeln!(out, "{}", show(f, Some("ignore")))?;
            }
        }
    }
    if listing {
        for found in result.violations.values() {
            for f in found {
                writeln!(out, "{}", show(f, None))?;
            }
        }
        for f in &result.ignores {
            writeln!(out, "{}", show(f, Some("ignore")))?;
        }
        for f in &result.marked {
            writeln!(out, "{}", show(f, Some("out of scope on Windows")))?;
        }
        for (kind, f) in &result.by_nature {
            writeln!(out, "{}", show(f, Some(kind)))?;
        }
    }

    let total: usize = result.violations.values().map(Vec::len).sum();
    let tests: usize = result
        .violations
        .values()
        .flat_map(|v| v.iter())
        .filter(|f| f.test)
        .count();
    writeln!(
        out,
        "platform-check: {total} desktop-platform conditionals held ({tests} in tests) in {} files; {} `ignore = \"windows: ...\"`; {} gates out of scope on Windows; {} gates only on one OS by nature",
        result.violations.len(),
        result.ignores.len(),
        result.marked.len(),
        result.by_nature.len(),
    )?;

    Ok(if total > 0 || !result.ignores.is_empty() {
        1
    } else {
        0
    })
}

// ---------------------------------------------------------------------------
// Unit tests (ported from scripts/tests/platform_check_test.py)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    struct Room {
        dir: TempDir,
    }

    impl Room {
        fn new() -> Self {
            Self {
                dir: TempDir::new().unwrap(),
            }
        }

        fn write(&self, rel: &str, src: &str) {
            let path = self.dir.path().join(rel);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, src).unwrap();
        }

        fn check(&self, tracked: Option<&Path>) -> (i32, String) {
            let mut buf = Vec::new();
            let code = check(self.dir.path(), false, tracked, &mut buf).unwrap();
            (code, String::from_utf8(buf).unwrap())
        }

        fn check_list(&self) -> (i32, String) {
            let mut buf = Vec::new();
            let code = check(self.dir.path(), true, None, &mut buf).unwrap();
            (code, String::from_utf8(buf).unwrap())
        }

        fn counted(&self) -> BTreeMap<String, Vec<usize>> {
            scan(self.dir.path())
                .unwrap()
                .violations
                .into_iter()
                .map(|(k, v)| (k, v.into_iter().map(|f| f.line).collect()))
                .collect()
        }
    }

    fn map(entries: &[(&str, &[usize])]) -> BTreeMap<String, Vec<usize>> {
        entries
            .iter()
            .map(|(k, v)| ((*k).to_string(), v.to_vec()))
            .collect()
    }

    #[test]
    fn a_new_cfg_unix_outside_a_home_fails() {
        let r = Room::new();
        r.write("crates/agent/src/lib.rs", "pub fn a() {}\n");
        assert_eq!(r.check(None).0, 0);
        r.write("crates/agent/src/lib.rs", "#[cfg(unix)]\npub fn a() {}\n");
        let (code, out) = r.check(None);
        assert_eq!(code, 1);
        assert!(out.contains("crates/agent/src/lib.rs: 1\n"), "{out}");
        assert!(
            out.contains("crates/agent/src/lib.rs:1: code: #[cfg(unix)]"),
            "{out}"
        );
    }

    #[test]
    fn every_conditional_in_a_file_is_counted_and_printed() {
        let r = Room::new();
        r.write(
            "crates/node/src/spawn.rs",
            "#[cfg(unix)]\nuse std::os::unix::process::CommandExt;\npub fn kill(pid: i32) {\n    unsafe { libc::kill(pid, libc::SIGKILL) };\n}\n",
        );
        assert_eq!(
            r.counted(),
            map(&[("crates/node/src/spawn.rs", &[1, 2, 4, 4])])
        );
        let (code, out) = r.check(None);
        assert_eq!(code, 1);
        assert!(out.contains("crates/node/src/spawn.rs: 4\n"), "{out}");
        assert!(
            out.contains(
                "crates/node/src/spawn.rs:2: code: use std::os::unix::process::CommandExt;"
            ),
            "{out}"
        );
    }

    #[test]
    fn the_mobile_axis_is_not_flagged() {
        let r = Room::new();
        r.write(
            "crates/node/src/lib.rs",
            concat!(
                "#[cfg(any(target_os = \"ios\", target_os = \"android\"))]\n",
                "mod phone;\n",
                "#[cfg(not(any(target_os = \"ios\", target_os = \"android\")))]\n",
                "mod desktop;\n",
                "#[cfg_attr(target_os = \"ios\", allow(dead_code))]\n",
                "fn f() -> bool { cfg!(target_os = \"android\") }\n",
                "#[cfg(target_os = \"macos\")]\n",
                "fn mac() {}\n",
                "#[cfg(all(unix, not(target_os = \"ios\")))]\n",
                "fn unix() {}\n",
            ),
        );
        assert_eq!(r.counted(), map(&[("crates/node/src/lib.rs", &[7, 9])]));
    }

    #[test]
    fn gate_out_of_scope_on_windows_exempts_self_and_body() {
        let r = Room::new();
        r.write(
            "crates/node/src/workspaces/mod.rs",
            concat!(
                "#[cfg(unix)] // out of scope on Windows: tui\n",
                "mod tui;\n",
                "// out of scope on Windows: the tui workspace backend, which\n",
                "// speaks to tui over its socket.\n",
                "#[cfg(unix)]\n",
                "mod inline {\n",
                "    use std::os::unix::net::UnixStream;\n",
                "    fn f() { unsafe { libc::getpid() }; }\n",
                "}\n",
                "#[cfg(unix)] // out of scope on Windows: something else\n",
                "fn not_a_feature() {}\n",
                "#[cfg(unix)]\n",
                "fn counted() {}\n",
            ),
        );
        r.write(
            "crates/node/src/workspaces/tui.rs",
            "use std::os::unix::fs::PermissionsExt;\n#[cfg(target_os = \"macos\")]\nfn mac() {}\n",
        );
        r.write(
            "crates/amux/src/browser_host.rs",
            "#![cfg(not(windows))] // out of scope on Windows: browser native host\nuse std::os::unix::net::UnixListener;\n",
        );
        let (_, out) = r.check(None);
        assert_eq!(
            r.counted(),
            map(&[("crates/node/src/workspaces/mod.rs", &[10, 12])])
        );
        assert!(out.contains("names no feature Windows leaves out"), "{out}");
        assert!(out.contains("3 gates out of scope on Windows"), "{out}");
    }

    #[test]
    fn test_only_one_os_has_by_nature_is_exempt() {
        let r = Room::new();
        r.write(
            "crates/amux/tests/integration.rs",
            concat!(
                "#[cfg(windows)] // Windows only by nature: Windows' installer\n",
                "mod windows_install;\n",
                "// Unix only by nature: a terminal's hangup is a Unix signal,\n",
                "// which Windows has no counterpart of.\n",
                "#[cfg(unix)]\n",
                "mod hangup {\n",
                "    fn f() { unsafe { libc::kill(1, libc::SIGHUP) }; }\n",
                "}\n",
                "#[cfg(target_os = \"macos\")] // Unix only by nature: launchd\n",
                "mod launchd;\n",
                "#[cfg(windows)] // Windows only by nature:\n",
                "mod no_reason;\n",
                "#[cfg(unix)] // Windows only by nature: the wrong side\n",
                "mod wrong_side;\n",
                "#[cfg(not(windows))] // Windows only by nature: the wrong side\n",
                "mod not_windows;\n",
                "#[cfg(any(windows, feature = \"x\"))] // Windows only by nature: maybe Unix too\n",
                "mod maybe;\n",
                "#[cfg(windows)] // Unix only by nature: the wrong side\n",
                "mod windows_as_unix;\n",
                "#[cfg(target_os = \"macos\")] // macOS only by nature: dns-sd\n",
                "mod bonjour;\n",
                "#[cfg(target_os = \"linux\")] // Linux only by nature: systemd\n",
                "mod systemd;\n",
                "#[cfg(unix)] // macOS only by nature: Linux builds it too\n",
                "mod unix_as_macos;\n",
                "#[cfg(not(target_os = \"macos\"))] // Linux only by nature: Windows builds it too\n",
                "mod not_mac_as_linux;\n",
            ),
        );
        r.write(
            "crates/amux/tests/windows_install.rs",
            "use windows_sys::Win32::Foundation::HANDLE;\n",
        );
        r.write(
            "crates/amux/tests/launchd.rs",
            "use std::os::unix::fs::PermissionsExt;\n",
        );
        r.write(
            "crates/node/src/lib.rs",
            concat!(
                "#[cfg(windows)] // Windows only by nature: code goes in a home\n",
                "fn code() {}\n",
                "#[cfg(test)]\n",
                "mod tests {\n",
                "    #[cfg(windows)] // Windows only by nature: a Job Object\n",
                "    #[test]\n",
                "    fn job() { let _ = std::os::windows::io::RawHandle::default; }\n",
                "}\n",
            ),
        );
        let (_, out) = r.check(None);
        assert_eq!(
            r.counted(),
            map(&[
                (
                    "crates/amux/tests/integration.rs",
                    &[11, 13, 15, 17, 19, 25, 27]
                ),
                ("crates/node/src/lib.rs", &[1]),
            ])
        );
        assert!(out.contains("comment gives no reason"), "{out}");
        assert!(
            out.contains("marked Windows only by nature, but it does not leave out macOS or Linux"),
            "{out}"
        );
        assert!(
            out.contains("marked Unix only by nature, but it does not leave out Windows"),
            "{out}"
        );
        assert!(
            out.contains("marked macOS only by nature, but it does not leave out Windows or Linux"),
            "{out}"
        );
        assert!(
            out.contains("marked Linux only by nature, but it does not leave out Windows or macOS"),
            "{out}"
        );
        assert!(
            out.contains("only a test may be Windows only by nature; code goes in a home"),
            "{out}"
        );
        assert!(out.contains("6 gates only on one OS by nature"), "{out}");
        let (_, listing) = r.check_list();
        assert!(
            listing.contains(
                "crates/amux/tests/integration.rs:1: Windows only by nature (Windows' installer): #[cfg(windows)]"
            ),
            "{listing}"
        );
        assert!(
            listing.contains(
                "crates/amux/tests/integration.rs:5: Unix only by nature (a terminal's hangup"
            ),
            "{listing}"
        );
    }

    #[test]
    fn homes_hold_platform_code_but_their_integration_tests_are_held() {
        let r = Room::new();
        let unix = "#[cfg(unix)]\nuse std::os::unix::fs::PermissionsExt;\n";
        for p in [
            "crates/os/src/process/unix.rs",
            "crates/agent-dir/src/local_socket.rs",
            "crates/agent-dir/src/local_socket/windows.rs",
            "crates/link-layer/src/platform/linux.rs",
            "crates/node/src/supervisor/login.rs",
            "crates/node/src/supervisor/keep_awake/macos.rs",
            "crates/tui/src/platform/mod.rs",
            "crates/app-bridge/src/lib.rs",
            "crates/launch/src/main.rs",
            "crates/os/tests/fs.rs",
            "crates/node/src/supervisor/mod.rs",
        ] {
            r.write(p, unix);
        }
        assert_eq!(
            r.counted(),
            map(&[
                ("crates/node/src/supervisor/mod.rs", &[1, 2]),
                ("crates/os/tests/fs.rs", &[1, 2]),
            ])
        );
    }

    #[test]
    fn tests_are_labelled_and_ignore_on_windows_fails() {
        let r = Room::new();
        r.write(
            "crates/agent/src/lib.rs",
            concat!(
                "pub fn a() {}\n",
                "#[cfg(test)]\n",
                "mod tests {\n",
                "    #[cfg(unix)]\n",
                "    #[test]\n",
                "    fn b() {}\n",
                "    #[test]\n",
                "    #[cfg_attr(windows, ignore = \"windows: the pipe is never answered\")]\n",
                "    fn c() {}\n",
                "    #[test]\n",
                "    #[cfg_attr(\n",
                "        windows,\n",
                "        ignore = \"windows: times out after 30 s\"\n",
                "    )]\n",
                "    fn d() {}\n",
                "    #[test]\n",
                "    #[cfg_attr(windows, ignore = \"flaky\")]\n",
                "    fn e() {}\n",
                "}\n",
                "#[cfg(test)]\n",
                "mod more;\n",
            ),
        );
        r.write("crates/agent/src/more.rs", "#[cfg(windows)]\nfn f() {}\n");
        r.write("crates/agent/tests/journeys.rs", "#![cfg(unix)]\n");
        let res = scan(r.dir.path()).unwrap();
        let labels: BTreeMap<(String, usize), bool> = res
            .violations
            .values()
            .flatten()
            .map(|f| ((f.path.clone(), f.line), f.test))
            .collect();
        assert_eq!(
            labels,
            BTreeMap::from([
                (("crates/agent/src/lib.rs".into(), 4), true),
                (("crates/agent/src/lib.rs".into(), 17), true),
                (("crates/agent/src/more.rs".into(), 1), true),
                (("crates/agent/tests/journeys.rs".into(), 1), true),
            ])
        );
        assert_eq!(
            res.ignores.iter().map(|f| f.line).collect::<Vec<_>>(),
            vec![8, 11]
        );
        let (code, out) = r.check(None);
        assert_eq!(code, 1);
        assert!(out.contains("2 `ignore = \"windows: ...\"`"), "{out}");
    }

    #[test]
    fn cfg_macro_as_data_is_allowed_and_as_gate_is_counted() {
        let r = Room::new();
        r.write(
            "crates/amux/src/config.rs",
            concat!(
                "fn editor() -> String {\n",
                "    std::env::var(\"EDITOR\").unwrap_or_else(|_| if cfg!(windows) { \"notepad\" } else { \"vi\" }.to_owned())\n",
                "}\n",
                "fn separator() -> char {\n",
                "    let separator = if cfg!(windows) { ';' } else { ':' };\n",
                "    separator\n",
                "}\n",
                "fn capabilities() -> Capabilities {\n",
                "    Capabilities { windows: cfg!(windows), resumable: !cfg!(windows) }\n",
                "}\n",
                "fn managed() -> Option<&'static str> {\n",
                "    let platform = if cfg!(target_os = \"macos\") {\n",
                "        Some(\"/Library\")\n",
                "    } else if cfg!(windows) {\n",
                "        Some(r\"C:\\Program Files\")\n",
                "    } else {\n",
                "        None\n",
                "    };\n",
                "    platform\n",
                "}\n",
                "fn platform() -> Platform {\n",
                "    if cfg!(target_os = \"macos\") {\n",
                "        Platform::Mac\n",
                "    } else if cfg!(windows) {\n",
                "        Platform::Windows\n",
                "    } else {\n",
                "        Platform::Other\n",
                "    }\n",
                "}\n",
                "fn gate() {\n",
                "    if cfg!(windows) {\n",
                "        return;\n",
                "    }\n",
                "    if !cfg!(target_os = \"macos\") {\n",
                "        eprintln!(\"only on a Mac\");\n",
                "    }\n",
                "    if ready() && cfg!(unix) {\n",
                "        go();\n",
                "    }\n",
                "    match kind {\n",
                "        Kind::Codex if cfg!(windows) => none(),\n",
                "        _ => some(),\n",
                "    }\n",
                "}\n",
            ),
        );
        assert_eq!(
            r.counted(),
            map(&[("crates/amux/src/config.rs", &[31, 34, 37, 41])])
        );
    }

    #[test]
    fn comments_and_strings_are_not_code() {
        let r = Room::new();
        r.write(
            "crates/agent/src/lib.rs",
            concat!(
                "//! On Unix this is `#[cfg(unix)]` and calls libc::kill.\n",
                "/// `std::os::unix::fs` gives the mode.\n",
                "/* #[cfg(windows)] /* nested */ windows_sys::Foo */\n",
                "const A: &str = \"#[cfg(unix)] libc::getpid()\";\n",
                "const B: &str = r#\"cfg!(windows) \"quoted\" std::os::windows\"#;\n",
                "const C: char = '\"';\n",
                "fn f<'a>(x: &'a str) -> &'a str { x }\n",
                "#[cfg(windows)]\n",
                "fn g() {}\n",
            ),
        );
        assert_eq!(r.counted(), map(&[("crates/agent/src/lib.rs", &[8])]));
    }

    #[test]
    fn grouped_and_os_imported_uses_count() {
        let r = Room::new();
        r.write(
            "crates/agent/src/lib.rs",
            concat!(
                "use std::{os::windows::fs::OpenOptionsExt};\n",
                "use std::{\n",
                "    io,\n",
                "    os::{fd::AsRawFd, unix::{fs::PermissionsExt, net::UnixStream}},\n",
                "};\n",
                "use ::libc;\n",
                "use std::{fs, path::Path};\n",
                "use std::os;\n",
                "fn link() { os::unix::fs::symlink(\"a\", \"b\").unwrap(); }\n",
            ),
        );
        assert_eq!(
            r.counted(),
            map(&[("crates/agent/src/lib.rs", &[1, 2, 6, 9])])
        );

        let r2 = Room::new();
        r2.write(
            "crates/agent/src/lib.rs",
            concat!(
                "use std::os;\n",
                "use os::{unix::fs::PermissionsExt};\n",
                "use os::windows::ffi::OsStrExt;\n",
                "use os::fd::AsRawFd;\n",
            ),
        );
        r2.write(
            "crates/agent/src/other.rs",
            "use os::process::Family;\nuse os::fs::{private_open_options};\n",
        );
        assert_eq!(r2.counted(), map(&[("crates/agent/src/lib.rs", &[2, 3])]));
    }

    #[test]
    fn nested_cfg_attr_and_home_tests_and_ignores() {
        let r = Room::new();
        r.write(
            "crates/agent/src/lib.rs",
            concat!(
                "#[cfg(test)]\n",
                "mod tests {\n",
                "    #[test]\n",
                "    #[cfg_attr(test, cfg(unix))]\n",
                "    fn a() {}\n",
                "    #[test]\n",
                "    #[cfg_attr(feature = \"slow\", cfg_attr(windows, ignore))]\n",
                "    fn b() {}\n",
                "    #[cfg_attr(test, derive(Debug))]\n",
                "    struct C;\n",
                "}\n",
            ),
        );
        assert_eq!(r.counted(), map(&[("crates/agent/src/lib.rs", &[4, 7])]));

        let r2 = Room::new();
        r2.write(
            "crates/os/src/lib.rs",
            concat!(
                "#[cfg(unix)]\n",
                "mod unix;\n",
                "pub fn private() { unsafe { libc::umask(0o077) }; }\n",
                "#[cfg(test)]\n",
                "mod tests {\n",
                "    #[cfg(unix)]\n",
                "    #[test]\n",
                "    fn mode_is_owner_only() {}\n",
                "    #[test]\n",
                "    #[cfg_attr(windows, ignore)]\n",
                "    fn a() {}\n",
                "    #[test]\n",
                "    #[cfg_attr(windows, ignore = \"windows: the DACL reads back empty\")]\n",
                "    fn b() {}\n",
                "    #[test]\n",
                "    fn c() { if cfg!(windows) { check(); } }\n",
                "}\n",
                "#[cfg(any(windows, test))]\n",
                "fn helper() {}\n",
            ),
        );
        r2.write(
            "crates/os/src/process/unix.rs",
            concat!(
                "#[cfg(test)]\n",
                "mod tests {\n",
                "    #[cfg(target_os = \"linux\")]\n",
                "    #[test]\n",
                "    fn proc_stat() {}\n",
                "    #[test]\n",
                "    #[cfg_attr(windows, ignore = \"windows: never built there\")]\n",
                "    fn d() {}\n",
                "    #[test]\n",
                "    #[cfg_attr(test, cfg_attr(windows, ignore))]\n",
                "    fn e() {}\n",
                "}\n",
            ),
        );
        let res = scan(r2.dir.path()).unwrap();
        assert_eq!(
            r2.counted(),
            map(&[
                ("crates/os/src/lib.rs", &[6, 10, 16]),
                ("crates/os/src/process/unix.rs", &[10]),
            ])
        );
        assert_eq!(
            res.ignores
                .iter()
                .map(|f| (f.path.as_str(), f.line))
                .collect::<Vec<_>>(),
            vec![
                ("crates/os/src/lib.rs", 13),
                ("crates/os/src/process/unix.rs", 7),
            ]
        );
    }

    #[test]
    fn match_and_closure_and_member_and_bare_if_edge_cases() {
        let r = Room::new();
        r.write(
            "crates/agent/src/lib.rs",
            concat!(
                "fn a() {\n",
                "    match cfg!(windows) { true => (), false => assert!(ready()) }\n",
                "}\n",
                "fn b() -> &'static str {\n",
                "    match cfg!(windows) { true => \";\", false => \":\" }\n",
                "}\n",
                "fn c() {\n",
                "    match cfg!(unix) {\n",
                "        true => {\n",
                "            go();\n",
                "        }\n",
                "        false => {}\n",
                "    }\n",
                "}\n",
                "fn d() {\n",
                "    let x = if cfg!(windows) { () } else { assert!(ready()) };\n",
                "}\n",
                "fn e(items: &[u8]) {\n",
                "    if items.iter().any(|item| { check(item) }) && cfg!(windows) {\n",
                "        return;\n",
                "    }\n",
                "    let ok = items.iter().any(|i| if *i > 0 { true } else { false }) && cfg!(windows);\n",
                "}\n",
            ),
        );
        assert_eq!(
            r.counted(),
            map(&[("crates/agent/src/lib.rs", &[2, 8, 16, 19])])
        );

        let r2 = Room::new();
        r2.write(
            "crates/node/src/lib.rs",
            concat!(
                "struct Host {\n",
                "    #[cfg(unix)] // out of scope on Windows: tui\n",
                "    tui: std::os::unix::net::UnixStream,\n",
                "    #[cfg(windows)]\n",
                "    pipe: u32,\n",
                "    name: String,\n",
                "}\n",
                "enum Backend {\n",
                "    #[cfg(unix)] // out of scope on Windows: tui\n",
                "    Wt { socket: std::os::unix::net::UnixStream },\n",
                "    #[cfg(windows)]\n",
                "    Pipe,\n",
                "}\n",
                "fn f(#[cfg(unix)] a: u8, #[cfg(windows)] b: u8) {}\n",
                "fn g(x: u8) -> u8 {\n",
                "    match x {\n",
                "        #[cfg(unix)] // out of scope on Windows: tui\n",
                "        0 => if ready() {\n",
                "            1\n",
                "        } else {\n",
                "            unsafe { libc::getpid() as u8 }\n",
                "        }\n",
                "        #[cfg(windows)]\n",
                "        _ => 2,\n",
                "    }\n",
                "}\n",
                "fn h() {\n",
                "    if cfg!(unix) == false { // out of scope on Windows: tui\n",
                "        unsafe { libc::getpid() };\n",
                "    }\n",
                "    if cfg!(unix) && ready() { // out of scope on Windows: tui\n",
                "        unsafe { libc::getpid() };\n",
                "    }\n",
                "    if cfg!(unix) { // out of scope on Windows: tui\n",
                "        unsafe { libc::getpid() };\n",
                "    }\n",
                "    if !cfg!(windows) { // out of scope on Windows: tui\n",
                "        unsafe { libc::getpid() };\n",
                "    }\n",
                "}\n",
            ),
        );
        assert_eq!(
            r2.counted(),
            map(&[(
                "crates/node/src/lib.rs",
                &[4, 11, 14, 14, 23, 28, 29, 31, 32]
            )])
        );
    }

    #[test]
    fn nested_cfg_attr_enclosing_predicates_and_comments_in_predicate() {
        let r = Room::new();
        r.write(
            "crates/node/src/lib.rs",
            concat!(
                "#[cfg_attr(windows, cfg_attr(unix, cfg(unix)))] // out of scope on Windows: tui\n",
                "mod built_on_windows {\n",
                "    fn f() { unsafe { libc::getpid() }; }\n",
                "}\n",
                "#[cfg_attr(windows, cfg_attr(windows, cfg(unix)))] // out of scope on Windows: tui\n",
                "mod left_out {\n",
                "    fn f() { unsafe { libc::getpid() }; }\n",
                "}\n",
                "#[cfg(any(test /* not unix-specific */, feature = \"slow\"))]\n",
                "fn a() {}\n",
                "#[cfg(any(feature = \"unix\", feature = \"windows\"))]\n",
                "fn b() {}\n",
                "#[cfg(all(/* on a Mac */ target_os = \"macos\"))]\n",
                "fn c() {}\n",
            ),
        );
        assert_eq!(r.counted(), map(&[("crates/node/src/lib.rs", &[1, 3, 13])]));
    }

    #[test]
    fn tracked_missing_file_fails() {
        let r = Room::new();
        r.write("crates/agent/src/lib.rs", "fn a() {}\n");
        let tracked = r.dir.path().join("tracked");
        fs::write(&tracked, "crates/agent/src/lib.rs\ndocs/README.md\n").unwrap();
        assert_eq!(r.check(Some(&tracked)).0, 0);
        fs::write(&tracked, "crates/agent/src/lib.rs\ncrates/os/src/lib.rs\n").unwrap();
        let (code, out) = r.check(Some(&tracked));
        assert_eq!(code, 1);
        assert!(out.contains("crates/os/src/lib.rs"), "{out}");
    }

    #[test]
    fn string_line_continuation_keeps_comment_lines_aligned() {
        let r = Room::new();
        r.write(
            "crates/link-layer/src/transport/ssh.rs",
            concat!(
                "fn s() -> &'static str {\n",
                "    \"line1\\n\\\n",
                "     line2\\n\"\n",
                "}\n",
                "#[cfg(not(windows))] // out of scope on Windows: SSH\n",
                "fn unix_only() {\n",
                "    use std::os::unix::fs::PermissionsExt as _;\n",
                "}\n",
            ),
        );
        assert_eq!(r.check(None).0, 0);
    }

    #[test]
    fn test_attr_before_gate_and_standalone_test_in_home() {
        let r = Room::new();
        r.write(
            "crates/os/src/lib.rs",
            concat!(
                "pub fn a() { unsafe { libc::getpid() }; }\n",
                "#[test]\n",
                "#[cfg(unix)]\n",
                "fn before() {}\n",
                "#[tokio::test]\n",
                "#[cfg(unix)]\n",
                "async fn tokio_before() {}\n",
                "#[cfg_attr(test, derive(Debug))]\n",
                "#[cfg(unix)]\n",
                "struct NotATest;\n",
                "#[test]\n",
                "fn standalone() {\n",
                "    if cfg!(windows) { return; }\n",
                "}\n",
                "#[tokio::test]\n",
                "async fn standalone_async() {\n",
                "    let _ = unsafe { libc::getpid() };\n",
                "}\n",
            ),
        );
        let res = scan(r.dir.path()).unwrap();
        let got: BTreeMap<usize, bool> = res.violations["crates/os/src/lib.rs"]
            .iter()
            .map(|f| (f.line, f.test))
            .collect();
        assert_eq!(
            got,
            BTreeMap::from([(3, true), (6, true), (13, true), (17, true)])
        );

        let r2 = Room::new();
        let src = "use std::os::windows::io::AsRawHandle;\n#[test]\nfn handle() { let _ = libc::getpid; }\n";
        r2.write("crates/os/src/fs/windows_tests.rs", src);
        r2.write("crates/os/src/fs/tests.rs", src);
        assert_eq!(r2.counted(), map(&[("crates/os/src/fs/tests.rs", &[1, 3])]));
    }

    #[test]
    fn out_of_scope_gate_must_leave_windows_out_and_multiline_conditions() {
        let r = Room::new();
        r.write(
            "crates/node/src/lib.rs",
            concat!(
                "#[cfg(windows)] // out of scope on Windows: tui\n",
                "mod only_windows;\n",
                "#[cfg(not(windows))] // out of scope on Windows: tui\n",
                "mod tui;\n",
                "#[cfg(any(unix, feature = \"tui\"))] // out of scope on Windows: tui\n",
                "mod maybe;\n",
                "#[cfg_attr(unix, allow(dead_code))] // out of scope on Windows: tui\n",
                "fn lint() {}\n",
                "#[cfg_attr(test, cfg(not(windows)))] // out of scope on Windows: tui\n",
                "fn test_only() {}\n",
                "fn run() {\n",
                "    if !cfg!(windows) { // out of scope on Windows: tui\n",
                "        unsafe { libc::getpid() };\n",
                "    }\n",
                "    if cfg!(windows) { // out of scope on Windows: tui\n",
                "        go();\n",
                "    }\n",
                "    if (\n",
                "        cfg!(windows)\n",
                "            && ready()\n",
                "    ) {\n",
                "        go();\n",
                "    }\n",
                "    while\n",
                "        cfg!(unix)\n",
                "    {\n",
                "        go();\n",
                "    }\n",
                "}\n",
            ),
        );
        r.write(
            "crates/node/src/only_windows.rs",
            "use windows_sys::Win32::Foundation::HANDLE;\n",
        );
        r.write(
            "crates/node/src/tui.rs",
            "use std::os::unix::net::UnixStream;\n",
        );
        r.write(
            "crates/node/src/maybe.rs",
            "use std::os::unix::net::UnixStream;\n",
        );
        assert_eq!(
            r.counted(),
            map(&[
                ("crates/node/src/lib.rs", &[1, 5, 7, 9, 15, 19, 25]),
                ("crates/node/src/maybe.rs", &[1]),
                ("crates/node/src/only_windows.rs", &[1]),
            ])
        );
    }

    #[test]
    fn conditionals_inside_macro_invocations_count() {
        let r = Room::new();
        r.write(
            "crates/agent/src/lib.rs",
            concat!(
                "macro_rules! sneaky {\n",
                "    () => {\n",
                "        #[cfg(unix)]\n",
                "        fn hidden() { let _ = unsafe { libc::getpid() }; }\n",
                "    };\n",
                "}\n",
            ),
        );
        assert_eq!(r.counted(), map(&[("crates/agent/src/lib.rs", &[3, 4])]));
    }

    #[test]
    fn trailing_comma_raw_ident_and_generic_param_cfg_count() {
        let r = Room::new();
        r.write(
            "crates/agent/src/lib.rs",
            concat!(
                "#[cfg(unix,)]\n",
                "fn a() {}\n",
                "fn b() { if cfg!(windows,) { go(); } }\n",
                "#[test]\n",
                "#[cfg_attr(r#windows, ignore)]\n",
                "fn c() {}\n",
                "pub fn d<#[cfg(unix)] T>() {}\n",
            ),
        );
        assert_eq!(
            r.counted(),
            map(&[("crates/agent/src/lib.rs", &[1, 3, 5, 7])])
        );
    }

    #[test]
    fn file_level_cfg_propagates_to_external_modules() {
        let r = Room::new();
        r.write("crates/os/src/lib.rs", "#![cfg(test)]\nmod common;\n");
        r.write("crates/os/src/common.rs", "#[cfg(unix)]\nfn helper() {}\n");
        r.write(
            "crates/amux/src/ssh_only.rs",
            "#![cfg(not(windows))] // out of scope on Windows: ssh\nmod helper;\n",
        );
        r.write(
            "crates/amux/src/ssh_only/helper.rs",
            "use std::os::unix::net::UnixStream;\n",
        );
        assert_eq!(r.counted(), map(&[("crates/os/src/common.rs", &[1])]));
    }

    #[test]
    fn macros_distinguish_cfg_values_from_gates_and_preserve_scope() {
        let r = Room::new();
        r.write(
            "crates/agent/src/lib.rs",
            concat!(
                "macro_rules! m {\n",
                "    () => {\n",
                "        fn ok() -> char { if cfg!(windows) { ';' } else { ':' } }\n",
                "        fn bad() {\n",
                "            if !cfg!(windows) { run(); }\n",
                "            match cfg!(windows) { true => (), false => assert!(ready()) }\n",
                "        }\n",
                "        #[cfg(unix)] // out of scope on Windows: ssh\n",
                "        fn exempt() { use std::os::unix::net::UnixStream; }\n",
                "    };\n",
                "}\n",
            ),
        );
        r.write(
            "crates/os/src/lib.rs",
            concat!(
                "macro_rules! mk_test {\n",
                "    ($name:ident) => {\n",
                "        #[test]\n",
                "        #[cfg(unix)]\n",
                "        fn $name() {}\n",
                "    };\n",
                "}\n",
            ),
        );
        assert_eq!(
            r.counted(),
            map(&[
                ("crates/agent/src/lib.rs", &[5, 6]),
                ("crates/os/src/lib.rs", &[4]),
            ])
        );
    }

    #[test]
    fn cfg_inside_condition_closure_counts_while_data_closure_does_not() {
        let r = Room::new();
        r.write(
            "crates/agent/src/lib.rs",
            concat!(
                "fn ok() {\n",
                "    let f = || cfg!(windows);\n",
                "    let _ = f();\n",
                "}\n",
                "fn bad(items: &[u8]) {\n",
                "    if items.iter().any(|_| cfg!(windows)) {\n",
                "        run();\n",
                "    }\n",
                "}\n",
            ),
        );
        assert_eq!(r.counted(), map(&[("crates/agent/src/lib.rs", &[6])]));
    }

    #[cfg(unix)] // Unix only by nature: symlink fixture for Buck2 linked inputs
    #[test]
    fn symlinked_rust_file_is_scanned() {
        let r = Room::new();
        let target = r.dir.path().join("outside.rs");
        fs::write(&target, "#[cfg(unix)]\nfn linked() {}\n").unwrap();
        let link = r.dir.path().join("crates/agent/src/lib.rs");
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert_eq!(r.counted(), map(&[("crates/agent/src/lib.rs", &[1])]));
    }
}
