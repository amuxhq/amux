//! Line-stateful scanners for data and configuration formats:
//! JSON/JSONC/JSON5, YAML, TOML, and INI/.env.

use crate::lex::{Emitter, LineState, next_char, punctuation};
use crate::{TokenKind, TokenSpan};

/// Scans a C-style block comment continuation `/* ... */` across lines.
fn scan_block_comment(line: &str, start: usize, emit: &mut Emitter) -> (usize, bool) {
    let b = line.as_bytes();
    let mut i = start;
    while i + 1 < b.len() {
        if b[i] == b'*' && b[i + 1] == b'/' {
            emit.emit(start, i + 2, TokenKind::Comment);
            return (i + 2, false);
        }
        i = next_char(line, i);
    }
    emit.emit(start, b.len(), TokenKind::Comment);
    (b.len(), true)
}

/// Scans a double- or single-quoted string with `\` escapes on one line.
fn scan_quoted(line: &str, start: usize, quote: u8, emit: &mut Emitter) -> usize {
    let end = quoted_end(line, start, quote);
    emit.emit_escaped(start, end);
    end
}

/// The end of the string whose opening quote is at `start`.
fn quoted_end(line: &str, start: usize, quote: u8) -> usize {
    let b = line.as_bytes();
    let mut i = start + 1;
    while i < b.len() {
        if b[i] == b'\\' && i + 1 < b.len() {
            i = next_char(line, i + 1);
        } else if b[i] == quote {
            i += 1;
            break;
        } else {
            i = next_char(line, i);
        }
    }
    i
}

fn is_number_literal(s: &str) -> bool {
    let s = s
        .strip_prefix('-')
        .or_else(|| s.strip_prefix('+'))
        .unwrap_or(s);
    if s.is_empty() {
        return false;
    }
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        return !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit() || b == b'_');
    }
    if let Some(oct) = s.strip_prefix("0o").or_else(|| s.strip_prefix("0O")) {
        return !oct.is_empty() && oct.bytes().all(|b| (b'0'..=b'7').contains(&b) || b == b'_');
    }
    if let Some(bin) = s.strip_prefix("0b").or_else(|| s.strip_prefix("0B")) {
        return !bin.is_empty() && bin.bytes().all(|b| b == b'0' || b == b'1' || b == b'_');
    }
    let bytes = s.as_bytes();
    if !bytes[0].is_ascii_digit() {
        return false;
    }
    let mut seen_dot = false;
    let mut seen_exp = false;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'0'..=b'9' | b'_' => {}
            b'.' if !seen_dot && !seen_exp => seen_dot = true,
            b'e' | b'E' if !seen_exp => {
                seen_exp = true;
                if i + 1 < bytes.len() && (bytes[i + 1] == b'+' || bytes[i + 1] == b'-') {
                    i += 1;
                }
                if i + 1 >= bytes.len() || !bytes[i + 1].is_ascii_digit() {
                    return false;
                }
            }
            _ => return false,
        }
        i += 1;
    }
    true
}

// ---------------------------------------------------------------------------
// JSON / JSONC / JSON5
// ---------------------------------------------------------------------------

pub(crate) fn lex_json_line(line: &str, state: LineState, out: &mut Vec<TokenSpan>) -> LineState {
    let mut emit = Emitter::new(line, out);
    let b = line.as_bytes();
    let mut i = 0;
    if state.mode() == LineState::BLOCK_COMMENT {
        let (next, still) = scan_block_comment(line, 0, &mut emit);
        if still {
            return state;
        }
        i = next;
    }
    while i < b.len() {
        match b[i] {
            b'"' | b'\'' => {
                let end = quoted_end(line, i, b[i]);
                if line[end..].trim_start().starts_with(':') {
                    emit.emit(i, end, TokenKind::Property);
                } else {
                    emit.emit_escaped(i, end);
                }
                i = end;
            }
            b'/' if i + 1 < b.len() && b[i + 1] == b'/' => {
                emit.emit(i, b.len(), TokenKind::Comment);
                return LineState::default();
            }
            b'/' if i + 1 < b.len() && b[i + 1] == b'*' => {
                emit.emit(i, i + 2, TokenKind::Comment);
                let (next, still) = scan_block_comment(line, i + 2, &mut emit);
                if still {
                    return LineState::new(LineState::BLOCK_COMMENT, 1);
                }
                i = next;
            }
            b'-' if i + 1 < b.len() && b[i + 1].is_ascii_digit() => {
                let start = i;
                i += 1;
                i = scan_json_number(b, i);
                emit.emit(start, i, TokenKind::Number);
            }
            b'0'..=b'9' => {
                let start = i;
                i = scan_json_number(b, i);
                emit.emit(start, i, TokenKind::Number);
            }
            c if c.is_ascii_alphabetic() || c == b'_' => {
                let start = i;
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                    i += 1;
                }
                let word = &line[start..i];
                let kind = match word {
                    "true" | "false" | "null" | "Infinity" | "NaN" => TokenKind::Constant,
                    _ if line[i..].trim_start().starts_with(':') => TokenKind::Property,
                    _ => TokenKind::Plain,
                };
                emit.emit(start, i, kind);
            }
            c => {
                let start = i;
                i = next_char(line, i);
                emit.emit(start, i, punctuation(c));
            }
        }
    }
    LineState::default()
}

fn scan_json_number(b: &[u8], mut i: usize) -> usize {
    if i + 1 < b.len() && b[i] == b'0' && matches!(b[i + 1], b'x' | b'X') {
        i += 2;
        while i < b.len() && b[i].is_ascii_hexdigit() {
            i += 1;
        }
        return i;
    }
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    if i < b.len() && b[i] == b'.' {
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        i += 1;
        if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
            i += 1;
        }
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
    }
    i
}

// ---------------------------------------------------------------------------
// YAML
// ---------------------------------------------------------------------------

pub(crate) fn lex_yaml_line(line: &str, state: LineState, out: &mut Vec<TokenSpan>) -> LineState {
    let mut emit = Emitter::new(line, out);
    let b = line.as_bytes();
    let indent = b.iter().take_while(|&&c| c == b' ').count();

    // Multi-line block scalar (`|` or `>`).
    if state.mode() == LineState::YAML_BLOCK {
        let parent_indent = state.payload() as usize;
        if line.trim().is_empty() {
            emit.emit(0, b.len(), TokenKind::Plain);
            return state;
        }
        if indent > parent_indent {
            emit.emit(0, indent, TokenKind::Plain);
            emit.emit(indent, b.len(), TokenKind::String);
            return state;
        }
    }

    if indent == b.len() {
        emit.emit(0, b.len(), TokenKind::Plain);
        return LineState::default();
    }

    // Document markers `---` / `...`
    let trimmed = &line[indent..];
    if trimmed == "---"
        || trimmed == "..."
        || trimmed.starts_with("--- ")
        || trimmed.starts_with("... ")
    {
        emit.emit(0, indent, TokenKind::Plain);
        emit.emit(indent, indent + 3, TokenKind::Keyword);
        emit.emit(indent + 3, b.len(), TokenKind::Plain);
        return LineState::default();
    }

    // Full-line comment
    if b[indent] == b'#' {
        emit.emit(0, indent, TokenKind::Plain);
        emit.emit(indent, b.len(), TokenKind::Comment);
        return LineState::default();
    }

    emit.emit(0, indent, TokenKind::Plain);
    let mut i = indent;

    // Optional sequence item marker `- `
    while i < b.len() && b[i] == b'-' && (i + 1 == b.len() || b[i + 1] == b' ') {
        emit.emit(i, i + 1, TokenKind::Operator);
        i += 1;
        let ws = i;
        while i < b.len() && b[i] == b' ' {
            i += 1;
        }
        emit.emit(ws, i, TokenKind::Plain);
    }

    if i >= b.len() {
        return LineState::default();
    }
    if b[i] == b'#' {
        emit.emit(i, b.len(), TokenKind::Comment);
        return LineState::default();
    }

    // Check for `key:` at this position (not inside flow `[...]` / `{...}`).
    if let Some(colon) = find_yaml_colon(line, i) {
        if b[i] == b'"' || b[i] == b'\'' {
            emit.emit(i, colon, TokenKind::Property);
        } else {
            let key_end = line[i..colon].trim_end().len() + i;
            emit.emit(i, key_end, TokenKind::Property);
            emit.emit(key_end, colon, TokenKind::Plain);
        }
        emit.emit(colon, colon + 1, TokenKind::Punctuation);
        i = colon + 1;
        let ws = i;
        while i < b.len() && b[i] == b' ' {
            i += 1;
        }
        emit.emit(ws, i, TokenKind::Plain);
        if i >= b.len() {
            return LineState::default();
        }
        return lex_yaml_value(line, i, indent, &mut emit);
    }

    lex_yaml_value(line, i, indent, &mut emit)
}

fn find_yaml_colon(line: &str, start: usize) -> Option<usize> {
    let b = line.as_bytes();
    if matches!(b.get(start), Some(b'[' | b'{' | b'#' | b'|' | b'>')) {
        return None;
    }
    let mut i = start;
    if b[i] == b'"' || b[i] == b'\'' {
        let q = b[i];
        i += 1;
        while i < b.len() {
            if q == b'"' && b[i] == b'\\' && i + 1 < b.len() {
                i += 2;
            } else if b[i] == q {
                i += 1;
                break;
            } else {
                i += 1;
            }
        }
        while i < b.len() && b[i] == b' ' {
            i += 1;
        }
        if i < b.len() && b[i] == b':' && (i + 1 == b.len() || b[i + 1] == b' ') {
            return Some(i);
        }
        return None;
    }
    while i < b.len() {
        if b[i] == b':' && (i + 1 == b.len() || b[i + 1] == b' ') {
            return Some(i);
        }
        if b[i] == b'#' && i > start && b[i - 1] == b' ' {
            return None;
        }
        i += 1;
    }
    None
}

fn lex_yaml_value(line: &str, start: usize, indent: usize, emit: &mut Emitter) -> LineState {
    let b = line.as_bytes();
    let rest = &line[start..];

    if b[start] == b'#' {
        emit.emit(start, b.len(), TokenKind::Comment);
        return LineState::default();
    }

    // Block scalar indicator `|`, `>`, `|-`, `>+`, `|2`, etc.
    if b[start] == b'|' || b[start] == b'>' {
        let after = rest[1..].trim_start_matches(|c: char| matches!(c, '+' | '-' | '0'..='9'));
        let after_trim = after.trim_start();
        if after_trim.is_empty() || after_trim.starts_with('#') {
            let comment_at = rest.find('#').map(|o| start + o);
            if let Some(c) = comment_at {
                emit.emit(start, c, TokenKind::Operator);
                emit.emit(c, b.len(), TokenKind::Comment);
            } else {
                emit.emit(start, b.len(), TokenKind::Operator);
            }
            return LineState::new(LineState::YAML_BLOCK, indent as u64);
        }
    }

    // Anchors/aliases/tags `&name`, `*name`, `!tag`
    if matches!(b[start], b'&' | b'*' | b'!') {
        let mut end = start + 1;
        while end < b.len() && !b[end].is_ascii_whitespace() {
            end += 1;
        }
        emit.emit(start, end, TokenKind::Type);
        if end < b.len() {
            let ws = end;
            while end < b.len() && b[end] == b' ' {
                end += 1;
            }
            emit.emit(ws, end, TokenKind::Plain);
            if end < b.len() {
                return lex_yaml_value(line, end, indent, emit);
            }
        }
        return LineState::default();
    }

    // Flow collection `[...]` or `{...}`
    if b[start] == b'[' || b[start] == b'{' {
        lex_yaml_flow(line, start, emit);
        return LineState::default();
    }

    // Quoted string
    if b[start] == b'"' || b[start] == b'\'' {
        let end = quoted_end(line, start, b[start]);
        if b[start] == b'"' {
            emit.emit_escaped(start, end);
        } else {
            emit.emit(start, end, TokenKind::String);
        }
        let tail = line[end..].trim_start();
        if tail.starts_with('#') {
            let hash = end + (line[end..].len() - tail.len());
            emit.emit(end, hash, TokenKind::Plain);
            emit.emit(hash, b.len(), TokenKind::Comment);
        } else {
            emit.emit(end, b.len(), TokenKind::Plain);
        }
        return LineState::default();
    }

    // Unquoted scalar up to trailing ` #comment`
    let val_end = find_yaml_inline_comment(line, start).unwrap_or(b.len());
    let raw = &line[start..val_end];
    let trimmed = raw.trim_end();
    let trimmed_end = start + trimmed.len();
    let kind = classify_yaml_scalar(trimmed);
    emit.emit(start, trimmed_end, kind);
    emit.emit(trimmed_end, val_end, TokenKind::Plain);
    if val_end < b.len() {
        emit.emit(val_end, b.len(), TokenKind::Comment);
    }
    LineState::default()
}

fn find_yaml_inline_comment(line: &str, start: usize) -> Option<usize> {
    let b = line.as_bytes();
    let mut i = start;
    while i < b.len() {
        if b[i] == b'#' && i > start && b[i - 1] == b' ' {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn classify_yaml_scalar(s: &str) -> TokenKind {
    if matches!(
        s,
        "true" | "false" | "True" | "False" | "TRUE" | "FALSE" | "null" | "Null" | "NULL" | "~"
    ) {
        TokenKind::Constant
    } else if is_number_literal(s) {
        TokenKind::Number
    } else {
        TokenKind::String
    }
}

fn lex_yaml_flow(line: &str, start: usize, emit: &mut Emitter) {
    let b = line.as_bytes();
    let mut i = start;
    while i < b.len() {
        match b[i] {
            b'[' | b']' | b'{' | b'}' | b',' | b':' | b' ' | b'\t' => {
                emit.emit(i, i + 1, punctuation(b[i]));
                i += 1;
            }
            b'#' => {
                emit.emit(i, b.len(), TokenKind::Comment);
                return;
            }
            b'"' | b'\'' => {
                i = scan_quoted(line, i, b[i], emit);
            }
            _ => {
                let s = i;
                while i < b.len() && !matches!(b[i], b'[' | b']' | b'{' | b'}' | b',' | b':' | b'#')
                {
                    i = next_char(line, i);
                }
                let trimmed = line[s..i].trim_end();
                let tend = s + trimmed.len();
                let kind = if i < b.len() && b[i] == b':' {
                    TokenKind::Property
                } else {
                    classify_yaml_scalar(trimmed)
                };
                emit.emit(s, tend, kind);
                emit.emit(tend, i, TokenKind::Plain);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// TOML
// ---------------------------------------------------------------------------

pub(crate) fn lex_toml_line(line: &str, state: LineState, out: &mut Vec<TokenSpan>) -> LineState {
    let mut emit = Emitter::new(line, out);
    let b = line.as_bytes();
    let mut i = 0;

    // Multiline `"""` or `'''` string continuation.
    if state.mode() == LineState::TRIPLE_DOUBLE_STRING
        || state.mode() == LineState::TRIPLE_SINGLE_STRING
    {
        let q = if state.mode() == LineState::TRIPLE_DOUBLE_STRING {
            b'"'
        } else {
            b'\''
        };
        let (next, closed) = scan_triple_string_body(line, 0, q, q == b'"', &mut emit);
        if !closed {
            return state;
        }
        i = next;
    }

    if i == 0 {
        let ws_end = b.iter().take_while(|&&c| c == b' ' || c == b'\t').count();
        emit.emit(0, ws_end, TokenKind::Plain);
        i = ws_end;
        if i >= b.len() {
            return LineState::default();
        }
        if b[i] == b'#' {
            emit.emit(i, b.len(), TokenKind::Comment);
            return LineState::default();
        }
        // Table header `[package]` or `[[bin]]`
        if b[i] == b'[' {
            return lex_toml_header(line, i, &mut emit);
        }
        // Key before `=`
        if let Some(eq) = find_toml_equals(line, i) {
            lex_toml_key(line, i, eq, &mut emit);
            emit.emit(eq, eq + 1, TokenKind::Operator);
            i = eq + 1;
        }
    }

    lex_toml_value(line, i, &mut emit)
}

fn scan_triple_string_body(
    line: &str,
    start: usize,
    q: u8,
    escapes: bool,
    emit: &mut Emitter,
) -> (usize, bool) {
    let b = line.as_bytes();
    let text = |emit: &mut Emitter, end: usize| {
        if escapes {
            emit.emit_escaped(start, end);
        } else {
            emit.emit(start, end, TokenKind::String);
        }
    };
    let mut i = start;
    while i < b.len() {
        if escapes && b[i] == b'\\' && i + 1 < b.len() {
            i = next_char(line, i + 1);
        } else if i + 2 < b.len() && b[i] == q && b[i + 1] == q && b[i + 2] == q {
            text(emit, i + 3);
            return (i + 3, true);
        } else {
            i = next_char(line, i);
        }
    }
    text(emit, b.len());
    (b.len(), false)
}

fn lex_toml_header(line: &str, mut i: usize, emit: &mut Emitter) -> LineState {
    let b = line.as_bytes();
    while i < b.len() {
        match b[i] {
            b'[' | b']' | b'.' | b' ' | b'\t' => {
                emit.emit(i, i + 1, punctuation(b[i]));
                i += 1;
            }
            b'#' => {
                emit.emit(i, b.len(), TokenKind::Comment);
                return LineState::default();
            }
            b'"' | b'\'' => {
                let end = scan_quoted_end(line, i, b[i]);
                emit.emit(i, end, TokenKind::Type);
                i = end;
            }
            _ => {
                let s = i;
                while i < b.len() && !matches!(b[i], b'[' | b']' | b'.' | b' ' | b'\t' | b'#') {
                    i = next_char(line, i);
                }
                emit.emit(s, i, TokenKind::Type);
            }
        }
    }
    LineState::default()
}

fn scan_quoted_end(line: &str, start: usize, q: u8) -> usize {
    let b = line.as_bytes();
    let mut i = start + 1;
    while i < b.len() {
        if q == b'"' && b[i] == b'\\' && i + 1 < b.len() {
            i = next_char(line, i + 1);
        } else if b[i] == q {
            return i + 1;
        } else {
            i = next_char(line, i);
        }
    }
    b.len()
}

fn find_toml_equals(line: &str, start: usize) -> Option<usize> {
    let b = line.as_bytes();
    let mut i = start;
    while i < b.len() {
        match b[i] {
            b'"' | b'\'' => i = scan_quoted_end(line, i, b[i]),
            b'=' => return Some(i),
            b'#' | b'{' | b'[' => return None,
            _ => i += 1,
        }
    }
    None
}

fn lex_toml_key(line: &str, mut i: usize, end: usize, emit: &mut Emitter) {
    let b = line.as_bytes();
    while i < end {
        match b[i] {
            c @ (b' ' | b'\t' | b'.') => {
                emit.emit(i, i + 1, punctuation(c));
                i += 1;
            }
            b'"' | b'\'' => {
                let qend = scan_quoted_end(line, i, b[i]).min(end);
                emit.emit(i, qend, TokenKind::Property);
                i = qend;
            }
            _ => {
                let s = i;
                while i < end && !matches!(b[i], b' ' | b'\t' | b'.') {
                    i = next_char(line, i);
                }
                emit.emit(s, i, TokenKind::Property);
            }
        }
    }
}

fn lex_toml_value(line: &str, mut i: usize, emit: &mut Emitter) -> LineState {
    let b = line.as_bytes();
    while i < b.len() {
        match b[i] {
            b'#' => {
                emit.emit(i, b.len(), TokenKind::Comment);
                return LineState::default();
            }
            b'"' if i + 2 < b.len() && b[i + 1] == b'"' && b[i + 2] == b'"' => {
                emit.emit(i, i + 3, TokenKind::String);
                let (next, closed) = scan_triple_string_body(line, i + 3, b'"', true, emit);
                if !closed {
                    return LineState::new(LineState::TRIPLE_DOUBLE_STRING, 0);
                }
                i = next;
            }
            b'\'' if i + 2 < b.len() && b[i + 1] == b'\'' && b[i + 2] == b'\'' => {
                emit.emit(i, i + 3, TokenKind::String);
                let (next, closed) = scan_triple_string_body(line, i + 3, b'\'', false, emit);
                if !closed {
                    return LineState::new(LineState::TRIPLE_SINGLE_STRING, 0);
                }
                i = next;
            }
            b'"' => {
                i = scan_quoted(line, i, b'"', emit);
            }
            b'\'' => {
                let start = i;
                i += 1;
                while i < b.len() && b[i] != b'\'' {
                    i = next_char(line, i);
                }
                if i < b.len() {
                    i += 1;
                }
                emit.emit(start, i, TokenKind::String);
            }
            b'0'..=b'9' => {
                let s = i;
                while i < b.len()
                    && (b[i].is_ascii_alphanumeric()
                        || matches!(b[i], b'_' | b'.' | b'-' | b':' | b'+'))
                {
                    i += 1;
                }
                emit.emit(s, i, TokenKind::Number);
            }
            b'-' | b'+' if i + 1 < b.len() && b[i + 1].is_ascii_digit() => {
                let s = i;
                i += 1;
                while i < b.len()
                    && (b[i].is_ascii_alphanumeric() || matches!(b[i], b'_' | b'.' | b'-' | b'+'))
                {
                    i += 1;
                }
                emit.emit(s, i, TokenKind::Number);
            }
            c if c.is_ascii_alphabetic() || c == b'_' => {
                let s = i;
                while i < b.len() && (b[i].is_ascii_alphanumeric() || matches!(b[i], b'_' | b'-')) {
                    i += 1;
                }
                let word = &line[s..i];
                // Inline table key `k = v`
                let rest = line[i..].trim_start();
                let kind = if rest.starts_with(['=', '.']) {
                    TokenKind::Property
                } else if matches!(word, "true" | "false" | "inf" | "nan") {
                    TokenKind::Constant
                } else {
                    TokenKind::Plain
                };
                emit.emit(s, i, kind);
            }
            c => {
                let s = i;
                i = next_char(line, i);
                emit.emit(s, i, punctuation(c));
            }
        }
    }
    LineState::default()
}

// ---------------------------------------------------------------------------
// INI / .cfg / .env / .properties
// ---------------------------------------------------------------------------

pub(crate) fn lex_ini_line(line: &str, _state: LineState, out: &mut Vec<TokenSpan>) -> LineState {
    let mut emit = Emitter::new(line, out);
    let b = line.as_bytes();
    let ws = b.iter().take_while(|&&c| c == b' ' || c == b'\t').count();
    emit.emit(0, ws, TokenKind::Plain);
    let mut i = ws;
    if i >= b.len() {
        return LineState::default();
    }
    if b[i] == b'#' || b[i] == b';' {
        emit.emit(i, b.len(), TokenKind::Comment);
        return LineState::default();
    }
    if b[i] == b'['
        && let Some(close) = line[i + 1..].find(']')
    {
        emit.emit(i, i + 1, TokenKind::Punctuation);
        let end = i + 1 + close;
        emit.emit(i + 1, end, TokenKind::Type);
        emit.emit(end, end + 1, TokenKind::Punctuation);
        if end + 1 < b.len() {
            let rest = line[end + 1..].trim_start();
            if rest.starts_with('#') || rest.starts_with(';') {
                let c = b.len() - rest.len();
                emit.emit(end + 1, c, TokenKind::Plain);
                emit.emit(c, b.len(), TokenKind::Comment);
            } else {
                emit.emit(end + 1, b.len(), TokenKind::Plain);
            }
        }
        return LineState::default();
    }
    // Optional `.env` `export ` prefix
    if line[i..].starts_with("export ") || line[i..].starts_with("export\t") {
        emit.emit(i, i + 6, TokenKind::Keyword);
        i += 6;
        let ws2 = i;
        while i < b.len() && (b[i] == b' ' || b[i] == b'\t') {
            i += 1;
        }
        emit.emit(ws2, i, TokenKind::Plain);
    }
    if let Some(sep_off) = line[i..].find(['=', ':']) {
        let sep = i + sep_off;
        let key_end = i + line[i..sep].trim_end().len();
        emit.emit(i, key_end, TokenKind::Property);
        emit.emit(key_end, sep, TokenKind::Plain);
        emit.emit(sep, sep + 1, punctuation(b[sep]));
        let mut v = sep + 1;
        while v < b.len() && (b[v] == b' ' || b[v] == b'\t') {
            v += 1;
        }
        emit.emit(sep + 1, v, TokenKind::Plain);
        if v < b.len() {
            if b[v] == b'"' || b[v] == b'\'' {
                let end = scan_quoted(line, v, b[v], &mut emit);
                emit.emit(end, b.len(), TokenKind::Plain);
            } else {
                let val_end = find_ini_comment(line, v).unwrap_or(b.len());
                let raw = line[v..val_end].trim_end();
                let tend = v + raw.len();
                let kind = if matches!(raw, "true" | "false" | "True" | "False" | "yes" | "no") {
                    TokenKind::Constant
                } else if is_number_literal(raw) {
                    TokenKind::Number
                } else {
                    TokenKind::String
                };
                emit.emit(v, tend, kind);
                emit.emit(tend, val_end, TokenKind::Plain);
                if val_end < b.len() {
                    emit.emit(val_end, b.len(), TokenKind::Comment);
                }
            }
        }
        return LineState::default();
    }
    emit.emit(i, b.len(), TokenKind::Plain);
    LineState::default()
}

fn find_ini_comment(line: &str, start: usize) -> Option<usize> {
    let b = line.as_bytes();
    let mut i = start;
    while i < b.len() {
        if (b[i] == b'#' || b[i] == b';') && i > start && (b[i - 1] == b' ' || b[i - 1] == b'\t') {
            return Some(i);
        }
        i += 1;
    }
    None
}
