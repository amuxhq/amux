//! What a key is, and what it typed.

use gui::window::{Key, Modifiers};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

fn held(key: VIRTUAL_KEY) -> bool {
    // SAFETY: asks how a key stood when the message being handled was sent.
    unsafe { GetKeyState(i32::from(key.0)) < 0 }
}

pub fn modifiers() -> Modifiers {
    Modifiers {
        shift: held(VK_SHIFT),
        control: held(VK_CONTROL),
        alt: held(VK_MENU),
        command: held(VK_LWIN) || held(VK_RWIN),
    }
}

/// The key of a message, if the toolkit has a name for it.
pub fn key(code: u16) -> Option<Key> {
    Some(match VIRTUAL_KEY(code) {
        VK_RETURN => Key::Enter,
        VK_TAB => Key::Tab,
        VK_SPACE => Key::Space,
        VK_ESCAPE => Key::Escape,
        VK_BACK => Key::Backspace,
        VK_DELETE => Key::Delete,
        VK_INSERT => Key::Insert,
        VK_LEFT => Key::Left,
        VK_RIGHT => Key::Right,
        VK_UP => Key::Up,
        VK_DOWN => Key::Down,
        VK_HOME => Key::Home,
        VK_END => Key::End,
        VK_PRIOR => Key::PageUp,
        VK_NEXT => Key::PageDown,
        VK_APPS => Key::Menu,
        VIRTUAL_KEY(code @ 0x70..=0x87) => Key::F((code - 0x6F) as u8),
        // Windows gives each layout's keys these names by what they type, or
        // on a layout with no Latin letters by where they are, which is where
        // people look for Ctrl+C there.
        VIRTUAL_KEY(code @ (0x30..=0x39 | 0x41..=0x5A)) => {
            Key::Char(char::from(code as u8).to_ascii_lowercase())
        }
        _ => {
            // SAFETY: asks the layout in use about a key.
            let typed = unsafe {
                let layout = GetKeyboardLayout(0);
                MapVirtualKeyExW(u32::from(code), MAPVK_VK_TO_CHAR, Some(layout))
            };
            // The top bit says it is a dead key.
            let typed = char::from_u32(typed & 0x7FFF_FFFF).filter(|it| !it.is_control())?;
            Key::Char(typed.to_lowercase().next()?)
        }
    })
}

/// Has the system work out what a key typed, and takes that out of the queue
/// at once, so it is known while the key is handled. A dead key types
/// nothing yet; the system keeps it for the next one.
pub fn typed(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> String {
    let mut units = Vec::new();
    // SAFETY: a message as it came, and our own queue.
    unsafe {
        let _ = TranslateMessage(&MSG {
            hwnd: window,
            message,
            wParam: w,
            lParam: l,
            ..Default::default()
        });
        let mut came = MSG::default();
        let mut next = |from, to| {
            PeekMessageW(&mut came, Some(window), from, to, PM_REMOVE)
                .as_bool()
                .then_some((came.message, came.wParam.0 as u16))
        };
        while let Some((message, unit)) = next(WM_CHAR, WM_DEADCHAR) {
            if message == WM_CHAR {
                units.push(unit);
            }
        }
        while next(WM_SYSCHAR, WM_SYSDEADCHAR).is_some() {}
    }
    // Control or Alt alone makes a command of a key, though some still have a
    // character. Both together are AltGr, which types.
    let held = modifiers();
    if held.control != held.alt || held.command {
        return String::new();
    }
    let typed = String::from_utf16_lossy(&units);
    typed.chars().filter(|it| !it.is_control()).collect()
}
