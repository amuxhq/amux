//! Keys as a view sends them: what the app's keyboard and the phone's key
//! row type, with the key row's ⌃ armed for one key or locked.

use wire::experimental::{TerminalInput, TerminalKey, TerminalKeyCode, terminal_input};

use crate::values::{TerminalControlKey, TerminalKeyPress, TerminalNamedKey, TerminalRowKey};

const SHIFT: u32 = 1;
const CTRL: u32 = 2;
const ALT: u32 = 4;
const SUPER: u32 = 8;

/// How the key row's ⌃ stands.
#[derive(Debug)]
pub(crate) struct KeyRow {
    pub control: TerminalControlKey,
}

impl Default for KeyRow {
    fn default() -> Self {
        KeyRow {
            control: TerminalControlKey::Off,
        }
    }
}

impl KeyRow {
    /// The keys the row shows: the shell's, or a full-screen program's.
    pub fn keys(alt_screen: bool) -> Vec<TerminalRowKey> {
        use TerminalRowKey::*;
        if alt_screen {
            vec![Quit, Space, Up, Down, Escape, Control, Keyboard]
        } else {
            vec![Tab, Right, Up, ControlC, Escape, Control, Keyboard]
        }
    }

    /// ⌃ tapped: a tap arms it for the next key, a double tap locks it, and
    /// a tap on an armed or locked ⌃ lets it go.
    pub fn tap_control(&mut self, double: bool) {
        use TerminalControlKey::*;
        self.control = match (self.control, double) {
            (Off, false) => Armed,
            (_, true) => Locked,
            (Armed | Locked, false) => Off,
        };
    }

    /// Whether ⌃ applies to the key being sent; an armed ⌃ is spent.
    fn take_control(&mut self) -> bool {
        match self.control {
            TerminalControlKey::Off => false,
            TerminalControlKey::Armed => {
                self.control = TerminalControlKey::Off;
                true
            }
            TerminalControlKey::Locked => true,
        }
    }

    /// What a key on the row sends; None for one the app handles itself
    /// (⌃ and the keyboard key).
    pub fn row_key(&mut self, key: TerminalRowKey) -> Option<TerminalInput> {
        use TerminalRowKey::*;
        let named = |code| Some((code, String::new()));
        let (code, text) = match key {
            Tab => named(TerminalKeyCode::Tab)?,
            Right => named(TerminalKeyCode::Right)?,
            Left => named(TerminalKeyCode::Left)?,
            Up => named(TerminalKeyCode::Up)?,
            Down => named(TerminalKeyCode::Down)?,
            Escape => named(TerminalKeyCode::Escape)?,
            ControlC => {
                return Some(key_input(TerminalKeyCode::Character, "c", CTRL));
            }
            Quit => (TerminalKeyCode::Character, "q".to_owned()),
            Space => (TerminalKeyCode::Character, " ".to_owned()),
            Control => {
                self.tap_control(false);
                return None;
            }
            Keyboard => return None,
        };
        let mods = if self.take_control() { CTRL } else { 0 };
        Some(key_input(code, &text, mods))
    }

    /// What a key typed sends: text as typed, but with ⌃ armed or locked
    /// each character as ⌃ and it, an armed ⌃ for the first alone.
    pub fn press(&mut self, press: TerminalKeyPress) -> Vec<TerminalInput> {
        match press {
            TerminalKeyPress::Text { text } => {
                let mut inputs = Vec::new();
                let mut rest = String::new();
                for c in text.chars() {
                    if rest.is_empty()
                        && self.control != TerminalControlKey::Off
                        && self.take_control()
                    {
                        inputs.push(key_input(
                            TerminalKeyCode::Character,
                            &c.to_lowercase().to_string(),
                            CTRL,
                        ));
                    } else {
                        rest.push(c);
                    }
                }
                if !rest.is_empty() {
                    inputs.push(TerminalInput {
                        of: Some(terminal_input::Of::Text(rest)),
                    });
                }
                inputs
            }
            TerminalKeyPress::Named {
                key,
                shift,
                control,
                alt,
                command,
            } => {
                let control = control || self.take_control();
                vec![key_input(
                    code_of(key),
                    "",
                    mods(shift, control, alt, command),
                )]
            }
            TerminalKeyPress::Chord {
                character,
                shift,
                control,
                alt,
                command,
            } => {
                let control = control || self.take_control();
                vec![key_input(
                    TerminalKeyCode::Character,
                    &character.to_lowercase(),
                    mods(shift, control, alt, command),
                )]
            }
        }
    }
}

fn mods(shift: bool, control: bool, alt: bool, command: bool) -> u32 {
    [
        (shift, SHIFT),
        (control, CTRL),
        (alt, ALT),
        (command, SUPER),
    ]
    .into_iter()
    .filter(|(on, _)| *on)
    .fold(0, |mods, (_, bit)| mods | bit)
}

pub(crate) fn key_input(code: TerminalKeyCode, text: &str, mods: u32) -> TerminalInput {
    TerminalInput {
        of: Some(terminal_input::Of::Key(TerminalKey {
            code: code as i32,
            text: text.to_owned(),
            mods,
        })),
    }
}

fn code_of(key: TerminalNamedKey) -> TerminalKeyCode {
    use TerminalKeyCode as C;
    use TerminalNamedKey as N;
    match key {
        N::Enter => C::Enter,
        N::Tab => C::Tab,
        N::Backspace => C::Backspace,
        N::Escape => C::Escape,
        N::Up => C::Up,
        N::Down => C::Down,
        N::Left => C::Left,
        N::Right => C::Right,
        N::Home => C::Home,
        N::End => C::End,
        N::PageUp => C::PageUp,
        N::PageDown => C::PageDown,
        N::Delete => C::Delete,
        N::Insert => C::Insert,
        N::F1 => C::F1,
        N::F2 => C::F2,
        N::F3 => C::F3,
        N::F4 => C::F4,
        N::F5 => C::F5,
        N::F6 => C::F6,
        N::F7 => C::F7,
        N::F8 => C::F8,
        N::F9 => C::F9,
        N::F10 => C::F10,
        N::F11 => C::F11,
        N::F12 => C::F12,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(input: &TerminalInput) -> (i32, &str, u32) {
        match input.of.as_ref() {
            Some(terminal_input::Of::Key(key)) => (key.code, key.text.as_str(), key.mods),
            other => panic!("not a key: {other:?}"),
        }
    }

    /// ⌃ tapped once applies to the next key alone; tapped twice it stays
    /// until tapped again.
    #[test]
    fn control_arms_for_one_key_and_locks_on_a_double_tap() {
        let mut row = KeyRow::default();
        row.row_key(TerminalRowKey::Control);
        assert_eq!(row.control, TerminalControlKey::Armed);
        let sent = row.press(TerminalKeyPress::Text { text: "Rx".into() });
        assert_eq!(
            key(&sent[0]),
            (TerminalKeyCode::Character as i32, "r", CTRL)
        );
        assert_eq!(sent[1].of, Some(terminal_input::Of::Text("x".into())));
        assert_eq!(row.control, TerminalControlKey::Off);

        row.tap_control(false);
        row.tap_control(true);
        assert_eq!(row.control, TerminalControlKey::Locked);
        let up = row.row_key(TerminalRowKey::Up).unwrap();
        assert_eq!(key(&up), (TerminalKeyCode::Up as i32, "", CTRL));
        let typed = row.press(TerminalKeyPress::Text { text: "a".into() });
        assert_eq!(key(&typed[0]).2, CTRL);
        assert_eq!(row.control, TerminalControlKey::Locked);
        row.tap_control(false);
        assert_eq!(row.control, TerminalControlKey::Off);
        assert_eq!(
            row.press(TerminalKeyPress::Text { text: "a".into() })[0].of,
            Some(terminal_input::Of::Text("a".into()))
        );
    }

    /// The row shows a pager's keys while a full-screen program runs.
    #[test]
    fn the_row_follows_the_screen() {
        assert!(KeyRow::keys(false).contains(&TerminalRowKey::Tab));
        assert!(KeyRow::keys(true).contains(&TerminalRowKey::Quit));
        let mut row = KeyRow::default();
        assert_eq!(
            key(&row.row_key(TerminalRowKey::ControlC).unwrap()),
            (TerminalKeyCode::Character as i32, "c", CTRL)
        );
        assert_eq!(
            key(&row.row_key(TerminalRowKey::Quit).unwrap()),
            (TerminalKeyCode::Character as i32, "q", 0)
        );
    }
}
