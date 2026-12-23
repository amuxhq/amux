//! How the person has set their system: dark or light, less motion, more
//! contrast, scroll bars.

use std::cell::Cell;

use windows::Win32::Graphics::Gdi::{COLOR_WINDOW, GetSysColor, SYS_COLOR_INDEX};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PCSTR, PCWSTR, w};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub dark: bool,
    pub contrast: bool,
    pub still: bool,
    pub bars_stay: bool,
}

thread_local! {
    /// Dark or light, whatever the system is in.
    pub static WORN: Cell<Option<bool>> = const { Cell::new(None) };
}

fn number(key: PCWSTR, name: PCWSTR) -> Option<u32> {
    let (mut value, mut size) = (0u32, 4u32);
    // SAFETY: the value is as large as is said.
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            name,
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut size),
        )
    };
    read.is_ok().then_some(value)
}

/// One of the system's colours, as red, green and blue.
pub fn system_color(which: SYS_COLOR_INDEX) -> [u8; 3] {
    // SAFETY: asks for a number.
    let [r, g, b, _] = unsafe { GetSysColor(which) }.to_le_bytes();
    [r, g, b]
}

impl Look {
    pub fn now() -> Self {
        let mut contrast = HIGHCONTRASTW {
            cbSize: size_of::<HIGHCONTRASTW>() as u32,
            ..Default::default()
        };
        let mut moves = BOOL(1);
        let plain = SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0);
        // SAFETY: each asks for a value of the kind it is handed.
        unsafe {
            let size = contrast.cbSize;
            let at = Some((&raw mut contrast).cast());
            let _ = SystemParametersInfoW(SPI_GETHIGHCONTRAST, size, at, plain);
            let at = Some((&raw mut moves).cast());
            let _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, at, plain);
        }
        let contrast = contrast.dwFlags.contains(HCF_HIGHCONTRASTON);
        let dark = if contrast {
            // A contrast theme has colours of its own, and the setting for
            // apps says nothing about them.
            let [r, g, b] = system_color(COLOR_WINDOW).map(u32::from);
            r + g + b < 3 * 128
        } else {
            let key = w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
            number(key, w!("AppsUseLightTheme")) == Some(0)
        };
        let bars = number(w!(r"Control Panel\Accessibility"), w!("DynamicScrollbars"));
        Self {
            dark: WORN.get().unwrap_or(dark),
            contrast,
            still: !moves.as_bool(),
            bars_stay: bars == Some(0),
        }
    }
}

/// Has the system draw menus dark while apps are. The system's own apps ask
/// this way; it has no name to call it by, only its number in the library.
/// Where it is not there, menus stay light.
pub fn allow_dark_menus() {
    const SET_PREFERRED_APP_MODE: usize = 135;
    const ALLOW_DARK: i32 = 1;
    // SAFETY: the function takes and returns a number, and has since 2019.
    unsafe {
        let Ok(library) = LoadLibraryW(w!("uxtheme.dll")) else {
            return;
        };
        if let Some(set) = GetProcAddress(library, PCSTR(SET_PREFERRED_APP_MODE as _)) {
            let set: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(set);
            set(ALLOW_DARK);
        }
    }
}

/// Menus drawn so far keep the look they had; this has them made anew.
pub fn menus_changed() {
    const FLUSH_MENU_THEMES: usize = 136;
    // SAFETY: the function takes and returns nothing.
    unsafe {
        let Ok(library) = LoadLibraryW(w!("uxtheme.dll")) else {
            return;
        };
        if let Some(flush) = GetProcAddress(library, PCSTR(FLUSH_MENU_THEMES as _)) {
            let flush: unsafe extern "system" fn() = std::mem::transmute(flush);
            flush();
        }
    }
}
