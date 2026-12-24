//! The first thing a person sees of the app: a line that says it is being
//! installed.
//!
//! The system looks through a new program as it is written and again before
//! it runs, which took ten seconds and more in which nothing was to be seen.
//! Nothing of the app's own can draw yet, so this is a window of the system's
//! plainest kind, on a thread of its own since the other one is at work.

use std::process::Child;
use std::sync::mpsc::channel;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::CreateFontIndirectW;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemServices::{SS_CENTER, SS_CENTERIMAGE};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForSystem, SetProcessDpiAwarenessContext,
    SystemParametersInfoForDpi,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, DispatchMessageW, EnumWindows, GetMessageW,
    GetWindowThreadProcessId, ICON_BIG, IsWindowVisible, LoadIconW, MSG, NONCLIENTMETRICSW,
    PostThreadMessageW, SPI_GETNONCLIENTMETRICS, SPI_GETWORKAREA, SW_SHOW,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SendMessageW, ShowWindow, SystemParametersInfoW,
    WINDOW_STYLE, WM_QUIT, WM_SETFONT, WM_SETICON, WS_EX_APPWINDOW, WS_POPUP,
};
use windows::core::{BOOL, PCWSTR, Result, w};

/// The line, there until this is dropped.
pub struct Installing {
    thread: Option<JoinHandle<()>>,
    id: u32,
}

impl Installing {
    pub fn new() -> Self {
        let (up, is_up) = channel();
        let thread = std::thread::spawn(move || {
            // SAFETY: only asks for this thread's number.
            let id = unsafe { GetCurrentThreadId() };
            // SAFETY: the window is made, used and removed on this thread.
            let shown = unsafe { show() };
            let _ = up.send(id);
            let Ok(window) = shown else {
                return;
            };
            let mut message = MSG::default();
            // SAFETY: as above.
            unsafe {
                while GetMessageW(&mut message, None, 0, 0).as_bool() {
                    DispatchMessageW(&message);
                }
                let _ = DestroyWindow(window);
            }
        });
        Self {
            id: is_up.recv().unwrap_or_default(),
            thread: Some(thread),
        }
    }

    /// Stays until the app shows a window of its own.
    pub fn until_shown(self, mut app: Child) {
        // An app that shows nothing in this time will not.
        let end = Instant::now() + Duration::from_secs(60);
        while Instant::now() < end && matches!(app.try_wait(), Ok(None)) && !has_window(app.id()) {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

impl Drop for Installing {
    fn drop(&mut self) {
        // SAFETY: a message with nothing in it. A thread that has ended, as
        // one that could show nothing has, gets none.
        let _ = unsafe { PostThreadMessageW(self.id, WM_QUIT, WPARAM(0), LPARAM(0)) };
        let _ = self.thread.take().map(JoinHandle::join);
    }
}

unsafe fn show() -> Result<HWND> {
    // SAFETY: plain values of the kinds the calls take, and strings that
    // outlast them.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let dpi = GetDpiForSystem();
        let [wide, tall] = [280, 88].map(|it| it * dpi as i32 / 96);
        let mut room = RECT::default();
        let as_is = SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0);
        SystemParametersInfoW(SPI_GETWORKAREA, 0, Some((&raw mut room).cast()), as_is)?;
        let module = GetModuleHandleW(None)?;
        let window = CreateWindowExW(
            WS_EX_APPWINDOW,
            w!("STATIC"),
            w!("Installing Amux…"),
            WS_POPUP | WINDOW_STYLE(SS_CENTER.0 | SS_CENTERIMAGE.0),
            (room.left + room.right - wide) / 2,
            (room.top + room.bottom - tall) / 2,
            wide,
            tall,
            None,
            None,
            Some(module.into()),
            None,
        )?;
        let round = DWMWCP_ROUND;
        let long = size_of_val(&round) as u32;
        let round = (&raw const round).cast();
        let _ = DwmSetWindowAttribute(window, DWMWA_WINDOW_CORNER_PREFERENCE, round, long);
        let mut looks = NONCLIENTMETRICSW {
            cbSize: size_of::<NONCLIENTMETRICSW>() as u32,
            ..Default::default()
        };
        let (what, long) = (SPI_GETNONCLIENTMETRICS.0, looks.cbSize);
        SystemParametersInfoForDpi(what, long, Some((&raw mut looks).cast()), 0, dpi)?;
        let font = CreateFontIndirectW(&looks.lfMessageFont);
        SendMessageW(window, WM_SETFONT, Some(WPARAM(font.0 as usize)), None);
        // What the taskbar shows it by.
        if let Ok(icon) = LoadIconW(Some(module.into()), PCWSTR(1 as _)) {
            let icon = LPARAM(icon.0 as isize);
            SendMessageW(
                window,
                WM_SETICON,
                Some(WPARAM(ICON_BIG as usize)),
                Some(icon),
            );
        }
        let _ = ShowWindow(window, SW_SHOW);
        Ok(window)
    }
}

/// Whether there is a window of this process to be seen.
fn has_window(process: u32) -> bool {
    unsafe extern "system" fn look(window: HWND, sought: LPARAM) -> BOOL {
        let mut process = 0;
        // SAFETY: only looks at the window; the number outlasts the search.
        unsafe {
            GetWindowThreadProcessId(window, Some(&mut process));
            let found = IsWindowVisible(window).as_bool() && process == sought.0 as u32;
            // Going on is what is said, and it stops at the one.
            (!found).into()
        }
    }
    // SAFETY: the function is of the kind it takes. It fails where the search
    // was stopped.
    unsafe { EnumWindows(Some(look), LPARAM(process as isize)) }.is_err()
}
