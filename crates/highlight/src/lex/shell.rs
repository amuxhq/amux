//! Line-stateful scanners for Shell (bash/sh/zsh), Makefile, and Dockerfile.

use crate::lex::{Emitter, LineState, fnv32};
use crate::{TokenKind, TokenSpan};

#[inline]
fn next_char(s: &str, i: usize) -> usize {
    let b = s.as_bytes()[i];
    if b < 0x80 {
        i + 1
    } else {
        i + s[i..].chars().next().map_or(1, char::len_utf8)
    }
}

// ---------------------------------------------------------------------------
// Shell (bash / sh / zsh)
// ---------------------------------------------------------------------------

const SHELL_KEYWORDS: &[&str] = &[
    "break", "case", "continue", "coproc", "declare", "do", "done", "elif", "else", "esac", "eval",
    "exec", "exit", "export", "fi", "for", "function", "if", "in", "local", "readonly", "return",
    "select", "set", "shift", "source", "then", "time", "trap", "typeset", "unset", "until",
    "while",
];

pub(crate) fn lex_shell_line(line: &str, state: LineState, out: &mut Vec<TokenSpan>) -> LineState {
    let mut emit = Emitter::new(out);
    let b = line.as_bytes();

    // Heredoc body
    if state.mode() == LineState::HEREDOC {
        let p = state.payload();
        let delim_hash = (p & 0xffff_ffff) as u32;
        let strip_tabs = ((p >> 32) & 1) != 0;
        let candidate = if strip_tabs {
            line.trim_start_matches('\t')
        } else {
            line
        };
        if fnv32(candidate.as_bytes()) == delim_hash && !candidate.is_empty() {
            emit.emit(0, b.len(), TokenKind::Keyword);
            return LineState::default();
        }
        emit.emit(0, b.len(), TokenKind::String);
        return state;
    }

    let mut i = 0;
    if state.mode() == LineState::SINGLE_STRING {
        let (next, closed) = scan_shell_single(line, 0, &mut emit);
        if !closed {
            return state;
        }
        i = next;
    } else if state.mode() == LineState::DOUBLE_STRING {
        let (next, closed) = scan_shell_double(line, 0, &mut emit);
        if !closed {
            return state;
        }
        i = next;
    }

    let mut cmd_pos = i == 0;
    let mut expect_fn_name = false;
    let mut pending_heredoc: Option<LineState> = None;

    while i < b.len() {
        match b[i] {
            b' ' | b'\t' => {
                let s = i;
                while i < b.len() && (b[i] == b' ' || b[i] == b'\t') {
                    i += 1;
                }
                emit.emit(s, i, TokenKind::Plain);
            }
            b'#' if i == 0
                || matches!(b[i - 1], b' ' | b'\t' | b';' | b'&' | b'|' | b'(' | b'{') =>
            {
                emit.emit(i, b.len(), TokenKind::Comment);
                return pending_heredoc.unwrap_or_default();
            }
            b'\'' => {
                let s = i;
                emit.emit(s, s + 1, TokenKind::String);
                let (next, closed) = scan_shell_single(line, s + 1, &mut emit);
                if !closed {
                    return LineState::new(LineState::SINGLE_STRING, 0);
                }
                i = next;
                cmd_pos = false;
            }
            b'"' => {
                let s = i;
                emit.emit(s, s + 1, TokenKind::String);
                let (next, closed) = scan_shell_double(line, s + 1, &mut emit);
                if !closed {
                    return LineState::new(LineState::DOUBLE_STRING, 0);
                }
                i = next;
                cmd_pos = false;
            }
            b'$' => {
                i = scan_shell_dollar(line, i, &mut emit);
                cmd_pos = false;
            }
            b';' | b'|' | b'&' | b'(' | b'{' => {
                emit.emit(i, i + 1, TokenKind::Plain);
                i += 1;
                cmd_pos = true;
            }
            b'<' if i + 1 < b.len() && b[i + 1] == b'<' && b.get(i + 2) != Some(&b'<') => {
                let s = i;
                i += 2;
                let strip_tabs = if i < b.len() && b[i] == b'-' {
                    i += 1;
                    true
                } else {
                    false
                };
                emit.emit(s, i, TokenKind::Plain);
                let ws = i;
                while i < b.len() && (b[i] == b' ' || b[i] == b'\t') {
                    i += 1;
                }
                emit.emit(ws, i, TokenKind::Plain);
                let ds = i;
                let quoted = i < b.len() && (b[i] == b'\'' || b[i] == b'"');
                if quoted {
                    let q = b[i];
                    i += 1;
                    let wstart = i;
                    while i < b.len() && b[i] != q {
                        i += 1;
                    }
                    let wend = i;
                    if i < b.len() {
                        i += 1;
                    }
                    emit.emit(ds, i, TokenKind::Keyword);
                    if wend > wstart {
                        let h = fnv32(&b[wstart..wend]) as u64 | ((strip_tabs as u64) << 32);
                        pending_heredoc = Some(LineState::new(LineState::HEREDOC, h));
                    }
                } else {
                    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                        i += 1;
                    }
                    if i > ds {
                        emit.emit(ds, i, TokenKind::Keyword);
                        let h = fnv32(&b[ds..i]) as u64 | ((strip_tabs as u64) << 32);
                        pending_heredoc = Some(LineState::new(LineState::HEREDOC, h));
                    }
                }
                cmd_pos = false;
            }
            b'\\' if i + 1 < b.len() => {
                let next = next_char(line, i + 1);
                emit.emit(i, next, TokenKind::Plain);
                i = next;
                cmd_pos = false;
            }
            c if is_shell_word_char(c) => {
                let s = i;
                while i < b.len() && is_shell_word_char(b[i]) {
                    i = next_char(line, i);
                }
                let word = &line[s..i];
                if expect_fn_name {
                    emit.emit(s, i, TokenKind::Function);
                    expect_fn_name = false;
                    cmd_pos = false;
                } else if word == "function" && cmd_pos {
                    emit.emit(s, i, TokenKind::Keyword);
                    expect_fn_name = true;
                    cmd_pos = false;
                } else if SHELL_KEYWORDS.binary_search(&word).is_ok()
                    && (cmd_pos || matches!(word, "in" | "do" | "then" | "done" | "fi" | "esac"))
                {
                    emit.emit(s, i, TokenKind::Keyword);
                    cmd_pos = matches!(word, "then" | "do" | "else" | "elif" | "time" | "exec");
                } else if let Some(eq) = word.find('=')
                    && eq > 0
                    && word[..eq]
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || c == b'_')
                    && !word.as_bytes()[0].is_ascii_digit()
                {
                    // Assignment `FOO=bar`
                    emit.emit(s, s + eq, TokenKind::Plain);
                    emit.emit(s + eq, s + eq + 1, TokenKind::Plain);
                    let val = &word[eq + 1..];
                    if !val.is_empty() && val.bytes().all(|c| c.is_ascii_digit()) {
                        emit.emit(s + eq + 1, i, TokenKind::Number);
                    } else {
                        emit.emit(s + eq + 1, i, TokenKind::Plain);
                    }
                    // Leading `VAR=1 cmd` keeps command position
                } else if cmd_pos
                    && (line[i..].trim_start().starts_with("()") || !word.starts_with('-'))
                {
                    emit.emit(s, i, TokenKind::Function);
                    cmd_pos = false;
                } else if word.bytes().all(|c| c.is_ascii_digit()) {
                    emit.emit(s, i, TokenKind::Number);
                    cmd_pos = false;
                } else {
                    emit.emit(s, i, TokenKind::Plain);
                    cmd_pos = false;
                }
            }
            _ => {
                let s = i;
                i = next_char(line, i);
                emit.emit(s, i, TokenKind::Plain);
                if matches!(b[s], b')' | b'}' | b']') {
                    cmd_pos = false;
                }
            }
        }
    }

    pending_heredoc.unwrap_or_default()
}

fn is_shell_word_char(c: u8) -> bool {
    !matches!(
        c,
        b' ' | b'\t'
            | b'\''
            | b'"'
            | b'$'
            | b';'
            | b'|'
            | b'&'
            | b'('
            | b')'
            | b'{'
            | b'}'
            | b'<'
            | b'>'
            | b'\\'
            | b'`'
    )
}

fn scan_shell_single(line: &str, start: usize, emit: &mut Emitter) -> (usize, bool) {
    let b = line.as_bytes();
    let mut i = start;
    while i < b.len() {
        if b[i] == b'\'' {
            emit.emit(start, i + 1, TokenKind::String);
            return (i + 1, true);
        }
        i = next_char(line, i);
    }
    emit.emit(start, b.len(), TokenKind::String);
    (b.len(), false)
}

fn scan_shell_double(line: &str, start: usize, emit: &mut Emitter) -> (usize, bool) {
    let b = line.as_bytes();
    let mut i = start;
    while i < b.len() {
        if b[i] == b'\\' && i + 1 < b.len() {
            let next = next_char(line, i + 1);
            emit.emit(i, next, TokenKind::String);
            i = next;
        } else if b[i] == b'"' {
            emit.emit(i, i + 1, TokenKind::String);
            return (i + 1, true);
        } else if b[i] == b'$' {
            i = scan_shell_dollar(line, i, emit);
        } else {
            let next = next_char(line, i);
            emit.emit(i, next, TokenKind::String);
            i = next;
        }
    }
    (b.len(), false)
}

fn scan_shell_dollar(line: &str, start: usize, emit: &mut Emitter) -> usize {
    let b = line.as_bytes();
    let mut i = start + 1;
    if i >= b.len() {
        emit.emit(start, i, TokenKind::Plain);
        return i;
    }
    match b[i] {
        b'{' => {
            let mut depth = 1usize;
            i += 1;
            while i < b.len() && depth > 0 {
                if b[i] == b'{' {
                    depth += 1;
                } else if b[i] == b'}' {
                    depth -= 1;
                }
                i = next_char(line, i);
            }
            emit.emit(start, i, TokenKind::Plain);
            i
        }
        b'(' => {
            emit.emit(start, i + 1, TokenKind::Plain);
            i += 1;
            // Highlight simple `$(cmd ...)` command name inside
            let ws = i;
            while i < b.len() && b[i] == b' ' {
                i += 1;
            }
            emit.emit(ws, i, TokenKind::Plain);
            let cs = i;
            while i < b.len()
                && (b[i].is_ascii_alphanumeric() || matches!(b[i], b'_' | b'-' | b'/'))
            {
                i += 1;
            }
            if i > cs {
                emit.emit(cs, i, TokenKind::Function);
            }
            let mut depth = 1usize;
            while i < b.len() && depth > 0 {
                if b[i] == b'(' {
                    depth += 1;
                } else if b[i] == b')' {
                    depth -= 1;
                }
                let next = next_char(line, i);
                emit.emit(i, next, TokenKind::Plain);
                i = next;
            }
            i
        }
        c if c.is_ascii_alphabetic() || c == b'_' => {
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            emit.emit(start, i, TokenKind::Plain);
            i
        }
        _ => {
            let next = next_char(line, i);
            emit.emit(start, next, TokenKind::Plain);
            next
        }
    }
}

// ---------------------------------------------------------------------------
// Makefile
// ---------------------------------------------------------------------------

const MAKE_DIRECTIVES: &[&str] = &[
    "-include", "define", "else", "endef", "endif", "export", "ifeq", "ifdef", "ifneq", "ifndef",
    "include", "override", "private", "sinclude", "undefine", "unexport", "vpath",
];

pub(crate) fn lex_makefile_line(
    line: &str,
    _state: LineState,
    out: &mut Vec<TokenSpan>,
) -> LineState {
    let mut emit = Emitter::new(out);
    let b = line.as_bytes();
    if b.is_empty() {
        return LineState::default();
    }

    // Recipe line (leading tab)
    if b[0] == b'\t' {
        emit.emit(0, 1, TokenKind::Plain);
        lex_make_expr(line, 1, &mut emit, true);
        return LineState::default();
    }

    let ws = b.iter().take_while(|&&c| c == b' ').count();
    emit.emit(0, ws, TokenKind::Plain);
    let i = ws;
    if i >= b.len() {
        return LineState::default();
    }
    if b[i] == b'#' {
        emit.emit(i, b.len(), TokenKind::Comment);
        return LineState::default();
    }

    // Directive at start of line
    let word_end = line[i..]
        .find(|c: char| c.is_whitespace() || c == '(')
        .map_or(b.len(), |o| i + o);
    let first_word = &line[i..word_end];
    if MAKE_DIRECTIVES.contains(&first_word) {
        emit.emit(i, word_end, TokenKind::Keyword);
        lex_make_expr(line, word_end, &mut emit, false);
        return LineState::default();
    }

    // Check assignment (`=`, `:=`, `::=`, `?=`, `+=`, `!=`) vs target (`:`)
    let mut scan = i;
    let mut colon_pos = None;
    let mut assign_pos = None;
    while scan < b.len() {
        match b[scan] {
            b'#' => break,
            b'=' if scan > i => {
                let op_start = if matches!(b[scan - 1], b':' | b'?' | b'+' | b'!') {
                    if scan >= i + 2 && b[scan - 1] == b':' && b[scan - 2] == b':' {
                        scan - 2
                    } else {
                        scan - 1
                    }
                } else {
                    scan
                };
                assign_pos = Some((op_start, scan + 1));
                break;
            }
            b':' if b.get(scan + 1) != Some(&b'=') && colon_pos.is_none() => {
                colon_pos = Some(scan);
            }
            _ => {}
        }
        scan += 1;
    }

    if let Some((op_start, op_end)) = assign_pos {
        let name_end = i + line[i..op_start].trim_end().len();
        emit.emit(i, name_end, TokenKind::Type);
        emit.emit(name_end, op_end, TokenKind::Plain);
        lex_make_expr(line, op_end, &mut emit, false);
        return LineState::default();
    }

    if let Some(colon) = colon_pos {
        let target = line[i..colon].trim_end();
        let tend = i + target.len();
        let kind = if target.starts_with('.')
            && target[1..]
                .bytes()
                .all(|c| c.is_ascii_uppercase() || c == b'_')
        {
            TokenKind::Keyword
        } else {
            TokenKind::Function
        };
        emit.emit(i, tend, kind);
        emit.emit(tend, colon + 1, TokenKind::Plain);
        lex_make_expr(line, colon + 1, &mut emit, false);
        return LineState::default();
    }

    lex_make_expr(line, i, &mut emit, false);
    LineState::default()
}

fn lex_make_expr(line: &str, mut i: usize, emit: &mut Emitter, is_recipe: bool) {
    let b = line.as_bytes();
    let mut cmd_pos = is_recipe;
    while i < b.len() {
        match b[i] {
            b'#' => {
                emit.emit(i, b.len(), TokenKind::Comment);
                return;
            }
            b'$' if i + 1 < b.len() => {
                let s = i;
                i += 1;
                if b[i] == b'(' || b[i] == b'{' {
                    let close = if b[i] == b'(' { b')' } else { b'}' };
                    let mut depth = 1usize;
                    i += 1;
                    while i < b.len() && depth > 0 {
                        if b[i] == b'(' || b[i] == b'{' {
                            depth += 1;
                        } else if b[i] == close {
                            depth -= 1;
                        }
                        i = next_char(line, i);
                    }
                    emit.emit(s, i, TokenKind::Type);
                } else {
                    i = next_char(line, i);
                    emit.emit(s, i, TokenKind::Type);
                }
                cmd_pos = false;
            }
            b'"' | b'\'' => {
                let q = b[i];
                let s = i;
                i += 1;
                while i < b.len() {
                    if q == b'"' && b[i] == b'\\' && i + 1 < b.len() {
                        i = next_char(line, i + 1);
                    } else if b[i] == q {
                        i += 1;
                        break;
                    } else {
                        i = next_char(line, i);
                    }
                }
                emit.emit(s, i, TokenKind::String);
                cmd_pos = false;
            }
            b'@' | b'-' | b'+' if cmd_pos => {
                emit.emit(i, i + 1, TokenKind::Plain);
                i += 1;
            }
            b' ' | b'\t' => {
                emit.emit(i, i + 1, TokenKind::Plain);
                i += 1;
            }
            c if cmd_pos && (c.is_ascii_alphabetic() || c == b'_') => {
                let s = i;
                while i < b.len()
                    && (b[i].is_ascii_alphanumeric() || matches!(b[i], b'_' | b'-' | b'/' | b'.'))
                {
                    i += 1;
                }
                emit.emit(s, i, TokenKind::Function);
                cmd_pos = false;
            }
            _ => {
                let s = i;
                i = next_char(line, i);
                emit.emit(s, i, TokenKind::Plain);
                if matches!(b[s], b';' | b'|' | b'&') {
                    cmd_pos = is_recipe;
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Dockerfile
// ---------------------------------------------------------------------------

const DOCKER_INSTRUCTIONS: &[&str] = &[
    "ADD",
    "ARG",
    "CMD",
    "COPY",
    "ENTRYPOINT",
    "ENV",
    "EXPOSE",
    "FROM",
    "HEALTHCHECK",
    "LABEL",
    "MAINTAINER",
    "ONBUILD",
    "RUN",
    "SHELL",
    "STOPSIGNAL",
    "USER",
    "VOLUME",
    "WORKDIR",
];

pub(crate) fn lex_dockerfile_line(
    line: &str,
    state: LineState,
    out: &mut Vec<TokenSpan>,
) -> LineState {
    let mut emit = Emitter::new(out);
    let b = line.as_bytes();
    let ws = b.iter().take_while(|&&c| c == b' ' || c == b'\t').count();
    emit.emit(0, ws, TokenKind::Plain);
    let mut i = ws;
    if i >= b.len() {
        return LineState::default();
    }
    if b[i] == b'#' {
        emit.emit(i, b.len(), TokenKind::Comment);
        return state;
    }

    // Leading Dockerfile instruction when not continuing a previous line
    if state.mode() != LineState::DOCKER_CONT {
        let s = i;
        while i < b.len() && b[i].is_ascii_alphabetic() {
            i += 1;
        }
        let word = &line[s..i];
        let upper = word.to_ascii_uppercase();
        if DOCKER_INSTRUCTIONS.binary_search(&upper.as_str()).is_ok() {
            emit.emit(s, i, TokenKind::Keyword);
        } else {
            emit.emit(s, i, TokenKind::Plain);
        }
    }

    while i < b.len() {
        match b[i] {
            b'"' | b'\'' => {
                let q = b[i];
                let s = i;
                i += 1;
                while i < b.len() {
                    if q == b'"' && b[i] == b'\\' && i + 1 < b.len() {
                        i = next_char(line, i + 1);
                    } else if b[i] == q {
                        i += 1;
                        break;
                    } else {
                        i = next_char(line, i);
                    }
                }
                emit.emit(s, i, TokenKind::String);
            }
            b'$' => {
                let s = i;
                i += 1;
                if i < b.len() && b[i] == b'{' {
                    while i < b.len() && b[i] != b'}' {
                        i = next_char(line, i);
                    }
                    if i < b.len() {
                        i += 1;
                    }
                } else {
                    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                        i += 1;
                    }
                }
                emit.emit(s, i, TokenKind::Type);
            }
            b'-' if i + 1 < b.len() && b[i + 1] == b'-' => {
                let s = i;
                while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'=' {
                    i += 1;
                }
                emit.emit(s, i, TokenKind::Type);
            }
            b'0'..=b'9' if i == 0 || !b[i - 1].is_ascii_alphanumeric() => {
                let s = i;
                while i < b.len() && b[i].is_ascii_digit() {
                    i += 1;
                }
                if i == b.len() || b[i].is_ascii_whitespace() || b[i] == b'/' {
                    emit.emit(s, i, TokenKind::Number);
                } else {
                    emit.emit(s, i, TokenKind::Plain);
                }
            }
            c if c.is_ascii_alphabetic() => {
                let s = i;
                while i < b.len() && b[i].is_ascii_alphabetic() {
                    i += 1;
                }
                let word = &line[s..i];
                if word.eq_ignore_ascii_case("AS")
                    && (s == 0 || b[s - 1].is_ascii_whitespace())
                    && (i == b.len() || b[i].is_ascii_whitespace())
                {
                    emit.emit(s, i, TokenKind::Keyword);
                } else {
                    emit.emit(s, i, TokenKind::Plain);
                }
            }
            _ => {
                let s = i;
                i = next_char(line, i);
                emit.emit(s, i, TokenKind::Plain);
            }
        }
    }

    if line.trim_end().ends_with('\\') {
        LineState::new(LineState::DOCKER_CONT, 1)
    } else {
        LineState::default()
    }
}
