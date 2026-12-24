//! The system's own menus.

use gui::window::MenuItem;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, Result};

/// A menu, and those under it, for as long as it is open.
struct Menu(HMENU);

impl Drop for Menu {
    fn drop(&mut self) {
        // SAFETY: ours; it takes the menus under it with it.
        let _ = unsafe { DestroyMenu(self.0) };
    }
}

fn filled(items: &[MenuItem]) -> Result<Menu> {
    // SAFETY: menus of our own, given text that is copied.
    unsafe {
        let menu = Menu(CreatePopupMenu()?);
        for item in items {
            match item {
                MenuItem::Line => AppendMenuW(menu.0, MF_SEPARATOR, 0, None)?,
                MenuItem::Title(said) => {
                    let said = HSTRING::from(shown(said));
                    AppendMenuW(menu.0, MF_STRING | MF_GRAYED, 0, &said)?;
                }
                MenuItem::Item {
                    number,
                    name,
                    off,
                    ticked,
                    shortcut,
                    ..
                } => {
                    let mut how = MF_STRING;
                    if off.is_some() {
                        how |= MF_GRAYED;
                    }
                    if *ticked {
                        how |= MF_CHECKED;
                    }
                    let keys = shortcut.map(|keys| format!("\t{}", keys.said(false)));
                    let name = shown(name) + &keys.unwrap_or_default();
                    // One more, since no choice at all is told as 0.
                    let number = *number as usize + 1;
                    AppendMenuW(menu.0, how, number, &HSTRING::from(name))?;
                }
                MenuItem::Under { name, items } => {
                    let under = filled(items)?;
                    let name = HSTRING::from(shown(name));
                    AppendMenuW(menu.0, MF_POPUP, under.0.0 as usize, &name)?;
                    // It is the menu's now.
                    std::mem::forget(under);
                }
            }
        }
        Ok(menu)
    }
}

/// A name as it is: `&` would underline the letter after it.
fn shown(name: &str) -> String {
    name.replace('&', "&&")
}

/// Shows a menu and waits for the choice. The window's messages go on
/// meanwhile.
pub fn choose(window: HWND, items: &[MenuItem], at: POINT) -> Option<u32> {
    let menu = filled(items).ok()?;
    let how = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON;
    // SAFETY: our own window and menu.
    let chosen = unsafe { TrackPopupMenuEx(menu.0, how.0, at.x, at.y, window, None) };
    (chosen.0 as u32).checked_sub(1)
}

/// Shows the window's own menu, as a second press on its title does, and does
/// what was chosen.
pub fn window(window: HWND, at: POINT) {
    // SAFETY: our own window and its menu.
    unsafe {
        let menu = GetSystemMenu(window, false);
        let (large, small) = (IsZoomed(window).as_bool(), IsIconic(window).as_bool());
        for (item, on) in [
            (SC_RESTORE, large || small),
            (SC_MOVE, !large && !small),
            (SC_SIZE, !large && !small),
            (SC_MINIMIZE, !small),
            (SC_MAXIMIZE, !large),
        ] {
            let how = if on { MF_ENABLED } else { MF_GRAYED };
            let _ = EnableMenuItem(menu, item, MF_BYCOMMAND | how);
        }
        let _ = SetMenuDefaultItem(menu, SC_CLOSE, 0);
        let chosen = TrackPopupMenuEx(menu, TPM_RETURNCMD.0, at.x, at.y, window, None);
        if chosen.0 != 0 {
            let command = WPARAM(chosen.0 as usize);
            let _ = PostMessageW(Some(window), WM_SYSCOMMAND, command, LPARAM(0));
        }
    }
}
