//! What the keys do in words, on each system. A window tells only of keys
//! that typed nothing and that no input method took.

use crate::window::{Edit, Key, KeyPress, Modifiers};

/// A way for the caret to go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Go {
    /// A letter, as they stand on screen.
    Left,
    Right,
    /// A letter, in the order they are written.
    Back,
    On,
    /// To the edge of a word: the Mac stops at the end of one going on.
    WordLeft,
    WordRight,
    WordBack,
    WordOn,
    Up,
    Down,
    LineStart,
    LineEnd,
    ParagraphStart,
    ParagraphEnd,
    /// To the start of this paragraph, or of the one above.
    ParagraphUp,
    ParagraphDown,
    PageUp,
    PageDown,
    Start,
    End,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Does {
    Go(Go),
    /// The same, taking the selection along.
    Extend(Go),
    /// Rubs out from the caret to there.
    Rub(Go),
    Edit(Edit),
    NewLine,
    /// A new line, with the caret staying before it.
    OpenLine,
    CutToEnd,
    PutLine,
    Swap,
}

/// What a key does in words, by the system's own rules: the Mac's where
/// shortcuts are made with Command.
pub fn does(press: &KeyPress, mac: bool) -> Option<Does> {
    if mac {
        on_mac(press)
    } else {
        on_windows(press)
    }
}

fn go(go: Go, held: Modifiers) -> Option<Does> {
    Some(if held.shift {
        Does::Extend(go)
    } else {
        Does::Go(go)
    })
}

fn on_mac(press: &KeyPress) -> Option<Does> {
    use Does::{Edit as Do, Rub};
    let held = press.modifiers;
    let ways = match (held.command, held.alt, held.control) {
        (false, false, false) => match press.key {
            Key::Left => Go::Left,
            Key::Right => Go::Right,
            Key::Up => Go::Up,
            Key::Down => Go::Down,
            Key::Home => Go::Start,
            Key::End => Go::End,
            Key::PageUp => Go::PageUp,
            Key::PageDown => Go::PageDown,
            Key::Backspace => return Some(Rub(Go::Back)),
            Key::Delete => return Some(Rub(Go::On)),
            Key::Enter => return Some(Does::NewLine),
            _ => return None,
        },
        (true, false, false) => match press.key {
            Key::Left => Go::LineStart,
            Key::Right => Go::LineEnd,
            Key::Up => Go::Start,
            Key::Down => Go::End,
            Key::Backspace => return Some(Rub(Go::LineStart)),
            Key::Delete => return Some(Rub(Go::LineEnd)),
            Key::Char('a') if !held.shift => return Some(Do(Edit::SelectAll)),
            Key::Char('c') if !held.shift => return Some(Do(Edit::Copy)),
            Key::Char('x') if !held.shift => return Some(Do(Edit::Cut)),
            Key::Char('v') => return Some(Do(Edit::Paste)),
            Key::Char('z') if held.shift => return Some(Do(Edit::Redo)),
            Key::Char('z') => return Some(Do(Edit::Undo)),
            _ => return None,
        },
        // "Paste and match style".
        (true, true, false) if held.shift && press.key == Key::Char('v') => {
            return Some(Do(Edit::Paste));
        }
        (false, true, false) => match press.key {
            Key::Left => Go::WordLeft,
            Key::Right => Go::WordRight,
            Key::Up => Go::ParagraphUp,
            Key::Down => Go::ParagraphDown,
            Key::PageUp => Go::PageUp,
            Key::PageDown => Go::PageDown,
            Key::Backspace => return Some(Rub(Go::WordBack)),
            Key::Delete => return Some(Rub(Go::WordOn)),
            Key::Enter => return Some(Does::NewLine),
            _ => return None,
        },
        // What every text field of the Mac has from Emacs.
        (false, false, true) => match press.key {
            Key::Char('a') => Go::ParagraphStart,
            Key::Char('e') => Go::ParagraphEnd,
            Key::Char('b') => Go::Back,
            Key::Char('f') => Go::On,
            Key::Char('p') => Go::Up,
            Key::Char('n') => Go::Down,
            Key::Char('v') => Go::PageDown,
            Key::Char('h') | Key::Backspace => return Some(Rub(Go::Back)),
            Key::Char('d') => return Some(Rub(Go::On)),
            Key::Char('k') => return Some(Does::CutToEnd),
            Key::Char('y') => return Some(Does::PutLine),
            Key::Char('t') => return Some(Does::Swap),
            Key::Char('o') => return Some(Does::OpenLine),
            _ => return None,
        },
        _ => return None,
    };
    go(ways, held)
}

fn on_windows(press: &KeyPress) -> Option<Does> {
    use Does::{Edit as Do, Rub};
    let held = press.modifiers;
    if held.command {
        return None;
    }
    let ways = match (held.control, held.alt) {
        (false, false) => match press.key {
            Key::Left => Go::Left,
            Key::Right => Go::Right,
            Key::Up => Go::Up,
            Key::Down => Go::Down,
            Key::Home => Go::LineStart,
            Key::End => Go::LineEnd,
            Key::PageUp => Go::PageUp,
            Key::PageDown => Go::PageDown,
            Key::Backspace => return Some(Rub(Go::Back)),
            Key::Delete if held.shift => return Some(Do(Edit::Cut)),
            Key::Delete => return Some(Rub(Go::On)),
            Key::Enter => return Some(Does::NewLine),
            _ => return None,
        },
        (true, false) => match press.key {
            Key::Left => Go::WordLeft,
            Key::Right => Go::WordRight,
            Key::Up => Go::ParagraphUp,
            Key::Down => Go::ParagraphDown,
            Key::Home => Go::Start,
            Key::End => Go::End,
            Key::Backspace if held.shift => return Some(Rub(Go::LineStart)),
            Key::Backspace => return Some(Rub(Go::WordBack)),
            Key::Delete if held.shift => return Some(Rub(Go::LineEnd)),
            Key::Delete => return Some(Rub(Go::WordOn)),
            Key::Char('a') if !held.shift => return Some(Do(Edit::SelectAll)),
            Key::Char('c') if !held.shift => return Some(Do(Edit::Copy)),
            Key::Char('x') if !held.shift => return Some(Do(Edit::Cut)),
            Key::Char('v') => return Some(Do(Edit::Paste)),
            Key::Char('z') if held.shift => return Some(Do(Edit::Redo)),
            Key::Char('z') => return Some(Do(Edit::Undo)),
            Key::Char('y') if !held.shift => return Some(Do(Edit::Redo)),
            _ => return None,
        },
        (false, true) => match press.key {
            Key::Enter => return Some(Does::NewLine),
            Key::Backspace if held.shift => return Some(Do(Edit::Redo)),
            Key::Backspace => return Some(Do(Edit::Undo)),
            _ => return None,
        },
        (true, true) => return None,
    };
    go(ways, held)
}
