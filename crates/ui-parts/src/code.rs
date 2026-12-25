//! Code in the colours every app has for it.

use std::sync::Arc;

use gui::code::Inks;
use gui::color::Shade;
use ui_format::{HighlightedCode, TokenKind};

use crate::look::Look;

const KEYWORD: Shade = Shade::hex(0xA626A4, 0xC678DD);
const STRING: Shade = Shade::hex(0x1F7220, 0x98C379);
const NUMBER: Shade = Shade::hex(0xAE3F00, 0xD8905A);
const TYPE: Shade = Shade::hex(0x885A01, 0xE5C07B);
const FUNCTION: Shade = Shade::hex(0x2859D7, 0x61AFEF);
const COMMENT: Shade = Shade::hex(0x62626A, 0x898E98);
const PROPERTY: Shade = Shade::hex(0xBB233E, 0xE06C75);
const OPERATOR: Shade = Shade::hex(0x006A87, 0x56B6C2);
const PUNCTUATION: Shade = Shade::hex(0x5E5E66, 0xABB2BF);

pub fn shade(look: &Look, kind: TokenKind) -> Shade {
    match kind {
        TokenKind::Plain | TokenKind::Variable => look.prose,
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
        TokenKind::Inserted => look.added,
        TokenKind::Deleted => look.removed,
    }
}

/// The colours of a whole text, from those of each of its lines.
pub fn inks(look: &Look, text: &str, colours: &HighlightedCode) -> Inks {
    let mut inks = Vec::new();
    let mut start = 0;
    for (line, spans) in text.split_inclusive('\n').zip(&colours.lines) {
        for &[from, to, tag] in spans.as_chunks::<3>().0 {
            let ink = shade(look, TokenKind::from_tag(tag));
            inks.push((start + from as usize..start + to as usize, ink));
        }
        start += line.len();
    }
    Arc::new(inks)
}
