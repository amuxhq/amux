//! Code in the colours the app has for it.

use gui::color::Shade;
use ui_format::TokenKind;

use crate::theme::code::*;
use crate::theme::{ADDED, REMOVED, TEXT};

pub fn shade(kind: TokenKind) -> Shade {
    match kind {
        TokenKind::Plain | TokenKind::Variable => TEXT,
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
