//! Keys as AppKit tells them, and as its menus want them written.

use gui::window::{Key, KeyPress, Modifiers, Shortcut};
use objc2_app_kit::{NSEvent, NSEventModifierFlags};

pub fn modifiers(flags: NSEventModifierFlags) -> Modifiers {
    Modifiers {
        shift: flags.contains(NSEventModifierFlags::Shift),
        control: flags.contains(NSEventModifierFlags::Control),
        alt: flags.contains(NSEventModifierFlags::Option),
        command: flags.contains(NSEventModifierFlags::Command),
    }
}

pub fn flags(modifiers: Modifiers) -> NSEventModifierFlags {
    let mut flags = NSEventModifierFlags::empty();
    flags.set(NSEventModifierFlags::Shift, modifiers.shift);
    flags.set(NSEventModifierFlags::Control, modifiers.control);
    flags.set(NSEventModifierFlags::Option, modifiers.alt);
    flags.set(NSEventModifierFlags::Command, modifiers.command);
    flags
}

/// `None` for a key with no name here, as the ones that change the volume.
pub fn press(event: &NSEvent) -> Option<KeyPress> {
    let mut modifiers = modifiers(event.modifierFlags());
    let mut key = key(event, modifiers)?;
    // A Mac's other way of saying Escape.
    let command = Modifiers {
        command: true,
        ..Modifiers::default()
    };
    if key == Key::Char('.') && modifiers == command {
        (key, modifiers) = (Key::Escape, Modifiers::default());
    }
    Some(KeyPress {
        key,
        modifiers,
        repeat: event.isARepeat(),
    })
}

fn key(event: &NSEvent, modifiers: Modifiers) -> Option<Key> {
    // A key's place on the board, the same on every layout.
    Some(match event.keyCode() {
        36 | 76 => Key::Enter,
        48 => Key::Tab,
        49 => Key::Space,
        51 => Key::Backspace,
        53 => Key::Escape,
        114 => Key::Insert,
        115 => Key::Home,
        116 => Key::PageUp,
        117 => Key::Delete,
        119 => Key::End,
        121 => Key::PageDown,
        123 => Key::Left,
        124 => Key::Right,
        125 => Key::Down,
        126 => Key::Up,
        122 => Key::F(1),
        120 => Key::F(2),
        99 => Key::F(3),
        118 => Key::F(4),
        96 => Key::F(5),
        97 => Key::F(6),
        98 => Key::F(7),
        100 => Key::F(8),
        101 => Key::F(9),
        109 => Key::F(10),
        103 => Key::F(11),
        111 => Key::F(12),
        _ => {
            let typed = |flags| {
                let typed = event.charactersByApplyingModifiers(flags)?.to_string();
                typed.chars().next().filter(|it| !it.is_control())
            };
            let plain = typed(NSEventModifierFlags::empty());
            // A layout with no Latin letters, as Russian, has them under
            // Command, which is where its shortcuts are read from.
            let latin =
                (modifiers.command || modifiers.control) && !plain.is_some_and(|it| it.is_ascii());
            let found = match latin {
                true => typed(NSEventModifierFlags::Command).or(plain),
                false => plain,
            };
            Key::Char(found?)
        }
    })
}

/// A shortcut as a menu item takes it: the character its key types, by
/// AppKit's numbers for the keys that type none.
pub fn equivalent(shortcut: Shortcut) -> (String, NSEventModifierFlags) {
    let typed = match shortcut.key {
        Key::Char(typed) => typed.to_lowercase().next().unwrap_or(typed),
        Key::Enter => '\r',
        Key::Tab => '\t',
        Key::Space => ' ',
        Key::Escape => '\u{1b}',
        Key::Backspace => '\u{8}',
        Key::Delete => '\u{f728}',
        Key::Up => '\u{f700}',
        Key::Down => '\u{f701}',
        Key::Left => '\u{f702}',
        Key::Right => '\u{f703}',
        Key::Insert => '\u{f727}',
        Key::Home => '\u{f729}',
        Key::End => '\u{f72b}',
        Key::PageUp => '\u{f72c}',
        Key::PageDown => '\u{f72d}',
        // No Mac keyboard has it.
        Key::Menu => return (String::new(), flags(shortcut.modifiers)),
        Key::F(number) => char::from_u32(0xf703 + u32::from(number)).unwrap_or(' '),
    };
    (typed.to_string(), flags(shortcut.modifiers))
}
