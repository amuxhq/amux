//! Code in the colours the app has for it.

use std::sync::Arc;

use gui::code::Inks;
use gui::color::Shade;
use ui_format::{HighlightedCode, TokenKind};

use crate::theme::code::*;
use crate::theme::{ADDED, PROSE, REMOVED};

pub fn shade(kind: TokenKind) -> Shade {
    match kind {
        TokenKind::Plain | TokenKind::Variable => PROSE,
        TokenKind::Keyword => KEYWORD,
        TokenKind::String => STRING,
        TokenKind::Number | TokenKind::Constant | TokenKind::Parameter | TokenKind::Attribute => {
            NUMBER
        }
        TokenKind::Type | TokenKind::Module | TokenKind::Receiver => TYPE,
        TokenKind::Function => FUNCTION,
        TokenKind::Comment => COMMENT,
        TokenKind::Property | TokenKind::Tag => PROPERTY,
        TokenKind::Operator | TokenKind::Escape => OPERATOR,
        TokenKind::Punctuation => PUNCTUATION,
        TokenKind::Inserted => ADDED,
        TokenKind::Deleted => REMOVED,
    }
}

/// The colours of a whole text, from those of each of its lines.
pub fn inks(text: &str, colours: &HighlightedCode) -> Inks {
    let mut inks = Vec::new();
    let mut start = 0;
    for (line, spans) in text.split_inclusive('\n').zip(&colours.lines) {
        for &[from, to, tag] in spans.as_chunks::<3>().0 {
            let ink = shade(TokenKind::from_tag(tag));
            inks.push((start + from as usize..start + to as usize, ink));
        }
        start += line.len();
    }
    Arc::new(inks)
}
