//! Line-stateful scanners for Shell (bash/sh/zsh), Makefile, and Dockerfile.

use crate::lex::code::scan_balanced_group;
use crate::lex::{Emitter, LineState, fnv32, next_char, punctuation};
use crate::{TokenKind, TokenSpan};

// ---------------------------------------------------------------------------
// Shell (bash / sh / zsh)
// ---------------------------------------------------------------------------

const SHELL_KEYWORDS: &[&str] = &[
    "break", "case", "continue", "coproc", "declare", "do", "done", "elif", "else", "esac", "eval",
    "exec", "exit", "export", "fi", "for", "function", "if", "in", "local", "readonly", "return",
    "select", "set", "shift", "source", "then", "time", "trap", "typeset", "unset", "until",
    "while",
];

/// After this many `$(` a line never closes, the rest are taken to be the
/// same without a look through the whole line for each.
const MOST_UNCLOSED: u8 = 8;

pub(crate) fn lex_shell_line(line: &str, state: LineState, emit: &mut Emitter) -> LineState {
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
        let (next, closed) = scan_shell_single(line, 0, emit);
        if !closed {
            return state;
        }
        i = next;
    } else if state.mode() == LineState::DOUBLE_STRING {
        let (next, closed) = scan_shell_double(line, 0, emit);
        if !closed {
            return state;
        }
        i = next;
    }

    let mut cmd_pos = i == 0 && state.mode() != LineState::SHELL_ARGS;
    let mut expect_fn_name = false;
    // The variable a `for` or `select` names.
    let mut expect_variable = false;
    let mut pending_heredoc: Option<LineState> = None;
    let mut unclosed = 0;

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
                let (next, closed) = scan_shell_single(line, s + 1, emit);
                if !closed {
                    return LineState::new(LineState::SINGLE_STRING, 0);
                }
                i = next;
                cmd_pos = false;
            }
            b'"' => {
                let s = i;
                emit.emit(s, s + 1, TokenKind::String);
                let (next, closed) = scan_shell_double(line, s + 1, emit);
                if !closed {
                    return LineState::new(LineState::DOUBLE_STRING, 0);
                }
                i = next;
                cmd_pos = false;
            }
            b'$' => {
                // A `$(…)` the line does not close is read on as code, so a
                // string opened in it carries over.
                if b.get(i + 1) == Some(&b'(')
                    && (unclosed == MOST_UNCLOSED
                        || !scan_balanced_group(line, i + 1, b'(', b')').1)
                {
                    unclosed = (unclosed + 1).min(MOST_UNCLOSED);
                    emit.emit(i, i + 2, TokenKind::Escape);
                    i += 2;
                    cmd_pos = true;
                } else {
                    i = scan_shell_dollar(line, i, emit);
                    cmd_pos = false;
                }
            }
            b';' | b'|' | b'&' | b'(' | b'{' => {
                emit.emit(i, i + 1, punctuation(b[i]));
                // `2>&1` names a file and starts no command.
                cmd_pos = b[i] != b'&' || i == 0 || !matches!(b[i - 1], b'<' | b'>');
                i += 1;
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
                emit.emit(s, i, TokenKind::Operator);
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
                emit.emit(i, next, TokenKind::Escape);
                i = next;
                cmd_pos = false;
            }
            b'\\' => {
                // The command goes on over the line.
                emit.emit(i, i + 1, TokenKind::Escape);
                if !cmd_pos {
                    return pending_heredoc.unwrap_or(LineState::new(LineState::SHELL_ARGS, 0));
                }
                i += 1;
            }
            b'`' => {
                emit.emit(i, i + 1, TokenKind::Escape);
                i += 1;
                cmd_pos = true;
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
                } else if expect_variable {
                    emit.emit(s, i, TokenKind::Variable);
                    expect_variable = false;
                } else if word == "function" && cmd_pos {
                    emit.emit(s, i, TokenKind::Keyword);
                    expect_fn_name = true;
                    cmd_pos = false;
                } else if SHELL_KEYWORDS.binary_search(&word).is_ok()
                    && (cmd_pos || matches!(word, "in" | "do" | "then" | "done" | "fi" | "esac"))
                {
                    emit.emit(s, i, TokenKind::Keyword);
                    cmd_pos = matches!(
                        word,
                        "then"
                            | "do"
                            | "else"
                            | "elif"
                            | "time"
                            | "exec"
                            | "if"
                            | "while"
                            | "until"
                    );
                    expect_variable = matches!(word, "for" | "select");
                } else if let Some(eq) = assignment(word) {
                    emit.emit(s, s + eq, TokenKind::Variable);
                    emit.emit(s + eq, s + eq + 1, TokenKind::Operator);
                    emit.emit(s + eq + 1, i, shell_word(&word[eq + 1..]));
                    // Leading `VAR=1 cmd` keeps command position
                } else if cmd_pos && word.bytes().all(|c| matches!(c, b'[' | b'!')) {
                    // A test, or a command's negation.
                    emit.emit(s, i, punctuation(word.as_bytes()[0]));
                    cmd_pos = word == "!";
                } else if cmd_pos
                    && (line[i..].trim_start().starts_with("()") || !word.starts_with('-'))
                {
                    emit.emit(s, i, TokenKind::Function);
                    cmd_pos = false;
                } else {
                    emit.emit(s, i, shell_word(word));
                    cmd_pos = false;
                }
            }
            _ => {
                let s = i;
                i = next_char(line, i);
                emit.emit(s, i, punctuation(b[s]));
                if matches!(b[s], b')' | b'}' | b']') {
                    cmd_pos = false;
                }
            }
        }
    }

    pending_heredoc.unwrap_or_default()
}

/// Where the `=` of `NAME=value` is.
fn assignment(word: &str) -> Option<usize> {
    let eq = word.find('=')?;
    let name = word[..eq].strip_suffix('+').unwrap_or(&word[..eq]);
    let is_name = name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
        && name.as_bytes().first().is_some_and(|c| !c.is_ascii_digit());
    is_name.then_some(eq)
}

/// What a word that is no command is: a flag, a number, an operator of a
/// test, or text.
fn shell_word(word: &str) -> TokenKind {
    let b = word.as_bytes();
    if b.iter().all(u8::is_ascii_digit) {
        TokenKind::Number
    } else if b[0] == b'-' && b.len() > 1 {
        TokenKind::Parameter
    } else if b.iter().all(|c| matches!(c, b'[' | b']')) {
        TokenKind::Punctuation
    } else if b
        .iter()
        .all(|c| matches!(c, b'=' | b'!' | b'~' | b'*' | b'?' | b'-'))
    {
        TokenKind::Operator
    } else {
        TokenKind::String
    }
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
            emit.emit(i, next, TokenKind::Escape);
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
            emit.emit(start, i, TokenKind::Variable);
        }
        b'(' => {
            let inner = i + 1;
            let closed;
            (i, closed) = scan_balanced_group(line, i, b'(', b')');
            let end = if closed { i - 1 } else { i };
            emit.emit(start, inner, TokenKind::Escape);
            if b.get(inner) == Some(&b'(') {
                lex_arithmetic(line, inner, end, emit);
                emit.emit(end, i, TokenKind::Escape);
                return i;
            }
            emit.nest(inner, end, |part, emit| {
                lex_shell_line(part, LineState::default(), emit)
            });
            emit.emit(end, i, TokenKind::Escape);
        }
        c if c.is_ascii_alphabetic() || c == b'_' => {
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            emit.emit(start, i, TokenKind::Variable);
        }
        // `$1`, `$@`, `$?`
        c if c.is_ascii_digit() || matches!(c, b'@' | b'?' | b'#' | b'*' | b'$' | b'!' | b'-') => {
            i += 1;
            emit.emit(start, i, TokenKind::Variable);
        }
        _ => {
            emit.emit(start, i, TokenKind::Plain);
        }
    }
    i
}

/// The sum of a `$((…))`.
fn lex_arithmetic(line: &str, start: usize, end: usize, emit: &mut Emitter) {
    let b = line.as_bytes();
    let mut i = start;
    while i < end {
        let s = i;
        if b[i] == b'$' {
            i = scan_shell_dollar(line, i, emit);
            continue;
        }
        while i < end && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
            i += 1;
        }
        if i == s {
            i = next_char(line, i);
            emit.emit(s, i, punctuation(b[s]));
        } else if b[s].is_ascii_digit() {
            emit.emit(s, i, TokenKind::Number);
        } else {
            emit.emit(s, i, TokenKind::Variable);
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
    let mut emit = Emitter::new(line, out);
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
        emit.emit(i, name_end, TokenKind::Variable);
        emit.emit(name_end, op_start, TokenKind::Plain);
        emit.emit(op_start, op_end, TokenKind::Operator);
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
        emit.emit(tend, colon, TokenKind::Plain);
        emit.emit(colon, colon + 1, TokenKind::Punctuation);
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
                    emit.emit(s, i, TokenKind::Variable);
                } else {
                    i = next_char(line, i);
                    emit.emit(s, i, TokenKind::Variable);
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
                emit.emit(i, i + 1, TokenKind::Operator);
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
            c if c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.' | b'/') => {
                let s = i;
                while i < b.len()
                    && (b[i].is_ascii_alphanumeric()
                        || matches!(b[i], b'_' | b'-' | b'.' | b'/' | b'=' | b'%' | b':'))
                {
                    i += 1;
                }
                emit.emit(s, i, shell_word(&line[s..i]));
            }
            _ => {
                let s = i;
                i = next_char(line, i);
                emit.emit(s, i, punctuation(b[s]));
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

/// A line that goes on over a `RUN`'s, in a [`LineState::DOCKER_CONT`]'s
/// payload beside whether the command's name has come.
const DOCKER_SHELL: u64 = 2;

pub(crate) fn lex_dockerfile_line(
    line: &str,
    state: LineState,
    out: &mut Vec<TokenSpan>,
) -> LineState {
    let mut emit = Emitter::new(line, out);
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

    // A `RUN`'s command is shell, and so are the lines it goes on over.
    let shell = |from: usize, state: LineState, emit: &mut Emitter| {
        let next = emit.nest(from, line.len(), |part, emit| {
            lex_shell_line(part, state, emit)
        });
        if line.trim_end().ends_with('\\') {
            let args = u64::from(next.mode() == LineState::SHELL_ARGS);
            LineState::new(LineState::DOCKER_CONT, DOCKER_SHELL | args)
        } else {
            LineState::default()
        }
    };
    if state.mode() == LineState::DOCKER_CONT && state.payload() & DOCKER_SHELL != 0 {
        let mode = if state.payload() & 1 != 0 {
            LineState::new(LineState::SHELL_ARGS, 0)
        } else {
            LineState::default()
        };
        return shell(i, mode, &mut emit);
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
            let rest = line[i..].trim_start();
            if upper == "RUN" && !rest.starts_with(['-', '[']) {
                return shell(i, LineState::default(), &mut emit);
            }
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
                emit.emit(s, i, TokenKind::Variable);
            }
            b'-' if i + 1 < b.len() && b[i + 1] == b'-' => {
                let s = i;
                while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'=' {
                    i += 1;
                }
                emit.emit(s, i, TokenKind::Parameter);
            }
            c if c.is_ascii_alphanumeric() || matches!(c, b'/' | b'.' | b'_') => {
                let s = i;
                while i < b.len()
                    && !matches!(
                        b[i],
                        b' ' | b'\t' | b'=' | b'$' | b'"' | b'\'' | b',' | b']'
                    )
                {
                    i = next_char(line, i);
                }
                let word = &line[s..i];
                let kind = if word.eq_ignore_ascii_case("AS") {
                    TokenKind::Keyword
                } else if b.get(i) == Some(&b'=') {
                    TokenKind::Variable
                } else {
                    shell_word(word)
                };
                emit.emit(s, i, kind);
            }
            _ => {
                let s = i;
                i = next_char(line, i);
                emit.emit(s, i, punctuation(b[s]));
            }
        }
    }

    if line.trim_end().ends_with('\\') {
        LineState::new(LineState::DOCKER_CONT, 0)
    } else {
        LineState::default()
    }
}
