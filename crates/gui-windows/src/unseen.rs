//! A real window past the edge of every display, drawn as the window in
//! front, for tools that take pictures. It never takes the keyboard from whoever is at the device.

use std::rc::Rc;
use std::time::{Duration, Instant};

use gui::geom::point;
use gui::window::{Content, Under};
use windows::Win32::Foundation::{LPARAM, RECT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::app::{self, App};
use crate::look::WORN;
use crate::page;
use crate::window::{Opening, Window};

/// Starts the app without running it: [`turn`] does that a little at a time.
/// It is none that a second start would find.
pub fn start(app: Rc<dyn App>) {
    app::prepare(app);
}

/// Dark or light, whatever the system is in.
pub fn wear(dark: bool) {
    WORN.set(Some(dark));
    for window in app::all_windows() {
        window.system_changed();
    }
    app::settle();
}

/// Runs the app for this long.
pub fn turn(time: Duration) {
    let until = Instant::now() + time;
    let mut message = MSG::default();
    // SAFETY: the loop every window's messages come through.
    unsafe {
        loop {
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                if message.message == WM_QUIT {
                    app::end();
                }
                app::pass_on(&message);
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            // Rounded up, or the last of it would be spent spinning.
            let left = left.as_millis() as u32 + 1;
            MsgWaitForMultipleObjects(None, false, left, QS_ALLINPUT);
        }
    }
}

impl Window {
    /// Opens a window nobody sees.
    pub fn unseen(how: Opening, content: Rc<dyn Content>) -> Self {
        let window = Self::with(how, content, true);
        // SAFETY: our own window.
        unsafe {
            let _ = ShowWindow(window.0.hwnd, SW_SHOWNOACTIVATE);
            // The system's own title bar, drawn as the front window's.
            DefWindowProcW(window.0.hwnd, WM_NCACTIVATE, WPARAM(1), LPARAM(0));
        }
        app::settle();
        window
    }

    /// Presses a web page of its, at a place in points from the top left.
    pub fn press_page(&self, x: f64, y: f64) {
        let scale = f64::from(self.0.scale());
        let at = point((x * scale) as f32, (y * scale) as f32);
        if let Under::Page(number) = self.0.content.under(at) {
            page::pointer(number, WM_LBUTTONDOWN, WPARAM(1), at);
            page::pointer(number, WM_LBUTTONUP, WPARAM(0), at);
        }
    }

    /// Gives it a size in points, as dragging its corner would.
    pub fn resize(&self, width: f64, height: f64) {
        let hwnd = self.0.hwnd;
        let scale = f64::from(self.0.scale());
        let [width, height] = [width, height].map(|it| (it * scale).round() as i32);
        let (mut whole, mut inside) = (RECT::default(), RECT::default());
        // SAFETY: our own window.
        unsafe {
            let _ = GetWindowRect(hwnd, &mut whole);
            let _ = GetClientRect(hwnd, &mut inside);
            let wide = whole.right - whole.left - inside.right + width;
            let tall = whole.bottom - whole.top - inside.bottom + height;
            let how = SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE;
            let _ = SetWindowPos(hwnd, None, 0, 0, wide, tall, how);
        }
    }
}
