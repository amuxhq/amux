//! A key as the terminal program decoded it. What it means is decided here,
//! from where the person is; only the text being edited and a list being
//! scrolled take keys before the core sees them.

/// One key pressed, with Control or Alt held. A capital letter is its own
/// character, so Shift is only told apart where it makes a key of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    pub code: Code,
    pub ctrl: bool,
    pub alt: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Code {
    Char(char),
    Enter,
    Esc,
    Tab,
    /// Shift and Tab.
    BackTab,
    Backspace,
    Delete,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
}

impl Key {
    pub fn plain(code: Code) -> Self {
        Self {
            code,
            ctrl: false,
            alt: false,
        }
    }

    pub fn char(c: char) -> Self {
        Self::plain(Code::Char(c))
    }

    /// Control and this letter.
    pub fn ctrl(c: char) -> Self {
        Self {
            ctrl: true,
            ..Self::char(c)
        }
    }

    /// The letter, with no Control or Alt.
    pub(crate) fn bare(&self) -> Option<char> {
        match self.code {
            Code::Char(c) if !self.ctrl && !self.alt => Some(c),
            _ => None,
        }
    }

    /// The letter, Control held or not, Alt not.
    pub(crate) fn letter(&self) -> Option<char> {
        match self.code {
            Code::Char(c) if !self.alt => Some(c),
            _ => None,
        }
    }

    pub(crate) fn is(&self, code: Code) -> bool {
        self.code == code && !self.ctrl && !self.alt
    }
}
