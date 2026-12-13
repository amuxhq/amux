//! Line-stateful scanners for HTML (with embedded `<script>` JS and
//! `<style>` CSS), XML, CSS, and Markdown.

use crate::lex::{Emitter, LineState, code, next_char, punctuation};
use crate::{Language, TokenKind, TokenSpan};

// ---------------------------------------------------------------------------
// HTML (with embedded JavaScript and CSS) & XML
// ---------------------------------------------------------------------------

const TAG_NORMAL: u64 = 0;
const TAG_SCRIPT: u64 = 1;
const TAG_STYLE: u64 = 2;

pub(crate) fn lex_html_line(line: &str, state: LineState, out: &mut Vec<TokenSpan>) -> LineState {
    lex_markup_line(line, state, out, true)
}

pub(crate) fn lex_xml_line(line: &str, state: LineState, out: &mut Vec<TokenSpan>) -> LineState {
    lex_markup_line(line, state, out, false)
}

fn lex_markup_line(
    line: &str,
    mut state: LineState,
    out: &mut Vec<TokenSpan>,
    allow_embed: bool,
) -> LineState {
    let mut emit = Emitter::new(line, out);
    let b = line.as_bytes();
    let mut i = 0;

    while i < b.len() {
        match state.mode() {
            LineState::HTML_COMMENT => {
                if let Some(off) = line[i..].find("-->") {
                    emit.emit(i, i + off + 3, TokenKind::Comment);
                    i += off + 3;
                    state = LineState::default();
                } else {
                    emit.emit(i, b.len(), TokenKind::Comment);
                    return state;
                }
            }
            LineState::XML_CDATA => {
                if let Some(off) = line[i..].find("]]>") {
                    emit.emit(i, i + off + 3, TokenKind::String);
                    i += off + 3;
                    state = LineState::default();
                } else {
                    emit.emit(i, b.len(), TokenKind::String);
                    return state;
                }
            }
            LineState::HTML_SCRIPT => {
                let inner_state = LineState(state.payload());
                if let Some(close) = find_closing_tag_ci(&line[i..], "</script") {
                    let body = &line[i..i + close];
                    let _ = lex_embedded(body, i, Language::JavaScript, inner_state, &mut emit);
                    i += close;
                    state = LineState::default();
                } else {
                    let next_inner =
                        lex_embedded(&line[i..], i, Language::JavaScript, inner_state, &mut emit);
                    return LineState::new(LineState::HTML_SCRIPT, next_inner.0);
                }
            }
            LineState::HTML_STYLE => {
                let inner_state = LineState(state.payload());
                if let Some(close) = find_closing_tag_ci(&line[i..], "</style") {
                    let body = &line[i..i + close];
                    let _ = lex_embedded(body, i, Language::Css, inner_state, &mut emit);
                    i += close;
                    state = LineState::default();
                } else {
                    let next_inner =
                        lex_embedded(&line[i..], i, Language::Css, inner_state, &mut emit);
                    return LineState::new(LineState::HTML_STYLE, next_inner.0);
                }
            }
            LineState::HTML_TAG => {
                let tag_kind = state.payload();
                let (next, closed, self_closing) = scan_tag_attrs(line, i, &mut emit);
                i = next;
                if closed {
                    state = if allow_embed && !self_closing && tag_kind == TAG_SCRIPT {
                        LineState::new(LineState::HTML_SCRIPT, 0)
                    } else if allow_embed && !self_closing && tag_kind == TAG_STYLE {
                        LineState::new(LineState::HTML_STYLE, 0)
                    } else {
                        LineState::default()
                    };
                } else {
                    return state;
                }
            }
            _ => {
                if line[i..].starts_with("<!--") {
                    if let Some(off) = line[i + 4..].find("-->") {
                        emit.emit(i, i + 4 + off + 3, TokenKind::Comment);
                        i += 4 + off + 3;
                    } else {
                        emit.emit(i, b.len(), TokenKind::Comment);
                        return LineState::new(LineState::HTML_COMMENT, 0);
                    }
                } else if line[i..].starts_with("<![CDATA[") {
                    if let Some(off) = line[i + 9..].find("]]>") {
                        emit.emit(i, i + 9 + off + 3, TokenKind::String);
                        i += 9 + off + 3;
                    } else {
                        emit.emit(i, b.len(), TokenKind::String);
                        return LineState::new(LineState::XML_CDATA, 0);
                    }
                } else if line[i..].starts_with("<!") || line[i..].starts_with("<?") {
                    emit.emit(i, i + 2, TokenKind::Punctuation);
                    i += 2;
                    let ns = i;
                    while i < b.len()
                        && (b[i].is_ascii_alphanumeric() || matches!(b[i], b'-' | b'_' | b':'))
                    {
                        i += 1;
                    }
                    emit.emit(ns, i, TokenKind::Keyword);
                    let (next, closed, _) = scan_tag_attrs(line, i, &mut emit);
                    i = next;
                    if !closed {
                        return LineState::new(LineState::HTML_TAG, TAG_NORMAL);
                    }
                } else if b[i] == b'<'
                    && i + 1 < b.len()
                    && (b[i + 1] == b'/' || b[i + 1].is_ascii_alphabetic() || b[i + 1] == b'_')
                {
                    let is_close = b[i + 1] == b'/';
                    let prefix_end = i + if is_close { 2 } else { 1 };
                    emit.emit(i, prefix_end, TokenKind::Punctuation);
                    i = prefix_end;
                    let ns = i;
                    while i < b.len()
                        && (b[i].is_ascii_alphanumeric()
                            || matches!(b[i], b'-' | b'_' | b':' | b'.'))
                    {
                        i += 1;
                    }
                    let tag_name = &line[ns..i];
                    emit.emit(ns, i, TokenKind::Tag);
                    let tag_kind = if !is_close && allow_embed {
                        if tag_name.eq_ignore_ascii_case("script") {
                            TAG_SCRIPT
                        } else if tag_name.eq_ignore_ascii_case("style") {
                            TAG_STYLE
                        } else {
                            TAG_NORMAL
                        }
                    } else {
                        TAG_NORMAL
                    };
                    let (next, closed, self_closing) = scan_tag_attrs(line, i, &mut emit);
                    i = next;
                    if closed {
                        state = if allow_embed && !self_closing && tag_kind == TAG_SCRIPT {
                            LineState::new(LineState::HTML_SCRIPT, 0)
                        } else if allow_embed && !self_closing && tag_kind == TAG_STYLE {
                            LineState::new(LineState::HTML_STYLE, 0)
                        } else {
                            LineState::default()
                        };
                    } else {
                        return LineState::new(LineState::HTML_TAG, tag_kind);
                    }
                } else {
                    let s = i;
                    i = next_char(line, i);
                    while i < b.len() && b[i] != b'<' {
                        i = next_char(line, i);
                    }
                    emit.emit(s, i, TokenKind::Plain);
                }
            }
        }
    }

    state
}

fn find_closing_tag_ci(s: &str, pat: &str) -> Option<usize> {
    let pb = pat.as_bytes();
    let sb = s.as_bytes();
    if sb.len() < pb.len() {
        return None;
    }
    for i in 0..=sb.len() - pb.len() {
        if sb[i] == b'<'
            && sb[i..i + pb.len()].eq_ignore_ascii_case(pb)
            && sb
                .get(i + pb.len())
                .is_none_or(|&c| c == b'>' || c.is_ascii_whitespace())
        {
            return Some(i);
        }
    }
    None
}

fn lex_embedded(
    slice: &str,
    base_offset: usize,
    lang: Language,
    state: LineState,
    emit: &mut Emitter,
) -> LineState {
    emit.nest(
        base_offset,
        base_offset + slice.len(),
        |part, emit| match lang {
            Language::Css => lex_css_line(part, state, emit),
            _ => code::lex_code_line(part, lang, state, emit),
        },
    )
}

fn scan_tag_attrs(line: &str, mut i: usize, emit: &mut Emitter) -> (usize, bool, bool) {
    let b = line.as_bytes();
    let mut self_closing = false;
    while i < b.len() {
        match b[i] {
            b'>' => {
                emit.emit(i, i + 1, TokenKind::Punctuation);
                return (i + 1, true, self_closing);
            }
            b'/' if i + 1 < b.len() && b[i + 1] == b'>' => {
                emit.emit(i, i + 2, TokenKind::Punctuation);
                return (i + 2, true, true);
            }
            b'?' if i + 1 < b.len() && b[i + 1] == b'>' => {
                emit.emit(i, i + 2, TokenKind::Punctuation);
                return (i + 2, true, true);
            }
            b'"' | b'\'' => {
                let q = b[i];
                let vs = i;
                i += 1;
                while i < b.len() && b[i] != q {
                    i = next_char(line, i);
                }
                i = (i + 1).min(b.len());
                emit.emit(vs, i, TokenKind::String);
                self_closing = false;
            }
            c if c.is_ascii_alphabetic() || matches!(c, b'_' | b'@' | b':') => {
                let s = i;
                i += 1;
                while i < b.len()
                    && (b[i].is_ascii_alphanumeric() || matches!(b[i], b'-' | b'_' | b':' | b'.'))
                {
                    i += 1;
                }
                emit.emit(s, i, TokenKind::Attribute);
                self_closing = false;
            }
            b'=' => {
                emit.emit(i, i + 1, TokenKind::Operator);
                i += 1;
                // A value may go without quotes.
                let s = i;
                while i < b.len() && !matches!(b[i], b' ' | b'\t' | b'>' | b'"' | b'\'') {
                    i = next_char(line, i);
                }
                emit.emit(s, i, TokenKind::String);
            }
            c => {
                let s = i;
                i = next_char(line, i);
                emit.emit(s, i, punctuation(c));
            }
        }
    }
    (b.len(), false, self_closing)
}

// ---------------------------------------------------------------------------
// CSS / SCSS / LESS
// ---------------------------------------------------------------------------

pub(crate) fn lex_css_line(line: &str, state: LineState, emit: &mut Emitter) -> LineState {
    let b = line.as_bytes();
    let mut brace_depth: u16 = if state.mode() == LineState::CSS_BLOCK {
        (state.payload() & 0xffff) as u16
    } else {
        0
    };
    let in_comment = state.mode() == LineState::BLOCK_COMMENT
        || (state.mode() == LineState::CSS_BLOCK && ((state.payload() >> 16) & 1) != 0);
    // A declaration's value, which may run over lines.
    let mut in_value = state.mode() == LineState::CSS_BLOCK && ((state.payload() >> 17) & 1) != 0;
    // Whether a `(` is open, as `(max-width: 600px)`'s is.
    let mut in_parens = false;
    let last_open = line.rfind('{');
    let mut i = 0;

    if in_comment {
        if let Some(off) = line.find("*/") {
            emit.emit(0, off + 2, TokenKind::Comment);
            i = off + 2;
        } else {
            emit.emit(0, b.len(), TokenKind::Comment);
            return css_state(brace_depth, true, in_value);
        }
    }

    while i < b.len() {
        match b[i] {
            b'/' if i + 1 < b.len() && b[i + 1] == b'*' => {
                if let Some(off) = line[i + 2..].find("*/") {
                    emit.emit(i, i + 2 + off + 2, TokenKind::Comment);
                    i += 2 + off + 2;
                } else {
                    emit.emit(i, b.len(), TokenKind::Comment);
                    return css_state(brace_depth, true, in_value);
                }
            }
            b'/' if i + 1 < b.len() && b[i + 1] == b'/' => {
                emit.emit(i, b.len(), TokenKind::Comment);
                return css_state(brace_depth, false, in_value);
            }
            b'"' | b'\'' => {
                let q = b[i];
                let s = i;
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
                emit.emit_escaped(s, i);
            }
            b'@' => {
                let s = i;
                i += 1;
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'-') {
                    i += 1;
                }
                emit.emit(s, i, TokenKind::Keyword);
            }
            b'{' => {
                emit.emit(i, i + 1, TokenKind::Punctuation);
                brace_depth = brace_depth.saturating_add(1);
                in_value = false;
                i += 1;
            }
            b'}' => {
                emit.emit(i, i + 1, TokenKind::Punctuation);
                brace_depth = brace_depth.saturating_sub(1);
                in_value = false;
                i += 1;
            }
            b';' => {
                emit.emit(i, i + 1, TokenKind::Punctuation);
                in_value = false;
                i += 1;
            }
            b':' if brace_depth > 0 && !in_value && last_open < Some(i) => {
                emit.emit(i, i + 1, TokenKind::Punctuation);
                in_value = true;
                i += 1;
            }
            // `(max-width: 600px)`
            b':' if in_parens => {
                emit.emit(i, i + 1, TokenKind::Punctuation);
                i += 1;
            }
            b':' => {
                let s = i;
                i += 1;
                if i < b.len() && b[i] == b':' {
                    i += 1;
                }
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'-') {
                    i += 1;
                }
                emit.emit(s, i, TokenKind::Function);
            }
            b'#' => {
                let s = i;
                i += 1;
                while i < b.len() && (b[i].is_ascii_alphanumeric() || matches!(b[i], b'-' | b'_')) {
                    i += 1;
                }
                let kind = if in_value {
                    TokenKind::Number
                } else {
                    TokenKind::Attribute
                };
                emit.emit(s, i, kind);
            }
            b'.' if i + 1 < b.len()
                && (b[i + 1].is_ascii_alphabetic() || b[i + 1] == b'_' || b[i + 1] == b'-') =>
            {
                let s = i;
                i += 1;
                while i < b.len() && (b[i].is_ascii_alphanumeric() || matches!(b[i], b'-' | b'_')) {
                    i += 1;
                }
                emit.emit(s, i, TokenKind::Attribute);
            }
            b'0'..=b'9' => {
                let s = i;
                while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.') {
                    i += 1;
                }
                // With its unit: `px`, `em`, `%`
                while i < b.len() && (b[i].is_ascii_alphabetic() || b[i] == b'%') {
                    i += 1;
                }
                emit.emit(s, i, TokenKind::Number);
            }
            b'!' => {
                let s = i;
                i += 1;
                while i < b.len() && b[i].is_ascii_alphabetic() {
                    i += 1;
                }
                emit.emit(s, i, TokenKind::Keyword);
            }
            b'$' if b.get(i + 1).is_some_and(u8::is_ascii_alphabetic) => {
                let s = i;
                i += 1;
                while i < b.len() && (b[i].is_ascii_alphanumeric() || matches!(b[i], b'-' | b'_')) {
                    i += 1;
                }
                emit.emit(s, i, TokenKind::Variable);
            }
            c if c.is_ascii_alphabetic() || c == b'-' || c == b'_' => {
                let s = i;
                while i < b.len() && (b[i].is_ascii_alphanumeric() || matches!(b[i], b'-' | b'_')) {
                    i += 1;
                }
                let after = line[i..].trim_start();
                let kind = if line[s..i].starts_with("--") {
                    TokenKind::Variable
                } else if matches!(&line[s..i], "and" | "not" | "only" | "or") && brace_depth == 0 {
                    TokenKind::Keyword
                } else if after.starts_with('(') {
                    TokenKind::Function
                } else if after.starts_with(':') && !after.starts_with("::") && !in_value {
                    // Property inside `{ ... }` or media feature `(max-width: 600px)`
                    if brace_depth > 0 || in_parens {
                        TokenKind::Property
                    } else {
                        TokenKind::Tag
                    }
                } else if brace_depth == 0 && !in_value {
                    // Tag selector (`body`, `div`, `a`)
                    TokenKind::Tag
                } else if in_value {
                    TokenKind::Constant
                } else {
                    TokenKind::Tag
                };
                emit.emit(s, i, kind);
            }
            c => {
                match c {
                    b'(' => in_parens = true,
                    b')' => in_parens = false,
                    _ => {}
                }
                let s = i;
                i = next_char(line, i);
                emit.emit(s, i, punctuation(c));
            }
        }
    }

    css_state(brace_depth, false, in_value)
}

fn css_state(brace_depth: u16, in_comment: bool, in_value: bool) -> LineState {
    if brace_depth == 0 && !in_comment {
        LineState::default()
    } else {
        LineState::new(
            LineState::CSS_BLOCK,
            (brace_depth as u64) | ((in_comment as u64) << 16) | ((in_value as u64) << 17),
        )
    }
}

// ---------------------------------------------------------------------------
// Markdown
// ---------------------------------------------------------------------------

pub(crate) fn lex_markdown_line(
    line: &str,
    state: LineState,
    out: &mut Vec<TokenSpan>,
) -> LineState {
    let mut emit = Emitter::new(line, out);
    let b = line.as_bytes();
    let ws = b.iter().take_while(|&&c| c == b' ').count();

    // Inside a fenced code block: body stays plain; matching closing fence is String.
    if state.mode() == LineState::MD_FENCE {
        let fence_ch = (state.payload() & 0xff) as u8;
        let fence_len = ((state.payload() >> 8) & 0xff) as usize;
        if ws <= 3 && b.get(ws) == Some(&fence_ch) {
            let run = b[ws..].iter().take_while(|&&c| c == fence_ch).count();
            if run >= fence_len && line[ws + run..].trim().is_empty() {
                emit.emit(0, ws, TokenKind::Plain);
                emit.emit(ws, ws + run, TokenKind::String);
                emit.emit(ws + run, b.len(), TokenKind::Plain);
                return LineState::default();
            }
        }
        emit.emit(0, b.len(), TokenKind::Plain);
        return state;
    }

    // Opening fence (``` or ~~~)
    if ws <= 3 && matches!(b.get(ws), Some(b'`' | b'~')) {
        let fence_ch = b[ws];
        let run = b[ws..].iter().take_while(|&&c| c == fence_ch).count();
        if run >= 3 && (fence_ch == b'~' || !line[ws + run..].contains('`')) {
            emit.emit(0, ws, TokenKind::Plain);
            emit.emit(ws, b.len(), TokenKind::String);
            let payload = (fence_ch as u64) | ((run.min(255) as u64) << 8);
            return LineState::new(LineState::MD_FENCE, payload);
        }
    }

    // ATX heading (`# Title`)
    if ws <= 3 && b.get(ws) == Some(&b'#') {
        let hashes = b[ws..].iter().take_while(|&&c| c == b'#').count();
        if hashes <= 6 && (ws + hashes == b.len() || b[ws + hashes] == b' ') {
            let text_start = (ws + hashes + 1).min(b.len());
            emit.emit(0, text_start, TokenKind::Plain);
            emit.emit(text_start, b.len(), TokenKind::Keyword);
            return LineState::default();
        }
    }

    // Blockquote
    if ws <= 3 && b.get(ws) == Some(&b'>') {
        emit.emit(0, ws, TokenKind::Plain);
        emit.emit(ws, b.len(), TokenKind::Comment);
        return LineState::default();
    }

    // Thematic break (`---`, `***`, `___`)
    let trimmed = line[ws..].trim_end();
    if trimmed.len() >= 3
        && matches!(trimmed.as_bytes()[0], b'-' | b'*' | b'_')
        && trimmed
            .bytes()
            .all(|c| c == trimmed.as_bytes()[0] || c == b' ')
        && trimmed
            .bytes()
            .filter(|&c| c == trimmed.as_bytes()[0])
            .count()
            >= 3
    {
        emit.emit(0, b.len(), TokenKind::Comment);
        return LineState::default();
    }

    let last_bracket = line.rfind(']');
    // Inline markdown (inline code `` `...` ``, links `[text](url)`, bold/italic)
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'`' => {
                let s = i;
                let ticks = b[i..].iter().take_while(|&&c| c == b'`').count();
                i += ticks;
                let mut closed = false;
                while i < b.len() {
                    if b[i] == b'`' {
                        let run = b[i..].iter().take_while(|&&c| c == b'`').count();
                        i += run;
                        if run == ticks {
                            closed = true;
                            break;
                        }
                    } else {
                        i = next_char(line, i);
                    }
                }
                if closed {
                    emit.emit(s, i, TokenKind::String);
                } else {
                    emit.emit(s, s + ticks, TokenKind::Plain);
                    i = s + ticks;
                }
            }
            b'[' => {
                if Some(i) < last_bracket
                    && let Some(close_br) = line[i + 1..].find(']')
                {
                    let mid = i + 1 + close_br;
                    if b.get(mid + 1) == Some(&b'(')
                        && let Some(close_p) = line[mid + 2..].find(')')
                    {
                        let end = mid + 2 + close_p;
                        emit.emit(i, i + 1, TokenKind::Plain);
                        emit.emit(i + 1, mid, TokenKind::Function);
                        emit.emit(mid, mid + 2, TokenKind::Plain);
                        emit.emit(mid + 2, end, TokenKind::String);
                        emit.emit(end, end + 1, TokenKind::Plain);
                        i = end + 1;
                        continue;
                    }
                }
                emit.emit(i, i + 1, TokenKind::Plain);
                i += 1;
            }
            _ => {
                let s = i;
                i = line[i..].find(['`', '[']).map_or(b.len(), |at| i + at);
                emit.emit(s, i, TokenKind::Plain);
            }
        }
    }
    LineState::default()
}
