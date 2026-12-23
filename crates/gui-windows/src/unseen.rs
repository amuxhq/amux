//! A real window past the edge of every display, drawn as the window in
//! front and photographed as the system composes it, for tools that take
//! pictures. It never takes the keyboard from whoever is at the device.

use std::rc::Rc;
use std::time::{Duration, Instant};

use gui::window::Content;
use windows::Win32::Foundation::{LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_EXTENDED_FRAME_BOUNDS, DWMWA_VISIBLE_FRAME_BORDER_THICKNESS, DwmGetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::app::{self, App};
use crate::clip;
use crate::look::WORN;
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

    /// The window as the system composes it, pages included, without its
    /// shadow.
    pub fn photograph(&self) -> Option<Photograph> {
        let hwnd = self.0.hwnd;
        // The one that asks for what is drawn on the graphics card too.
        const FULL: PRINT_WINDOW_FLAGS = PRINT_WINDOW_FLAGS(2);
        let (mut whole, mut seen) = (RECT::default(), RECT::default());
        // SAFETY: a picture of our own window in memory that is as large as
        // is said, all of it let go of at the end.
        unsafe {
            GetWindowRect(hwnd, &mut whole).ok()?;
            let size = size_of::<RECT>() as u32;
            let at = (&raw mut seen).cast();
            DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, at, size).ok()?;
            // Its border is see-through, which a picture made this way is not.
            let mut border = 0;
            let at = (&raw mut border).cast();
            DwmGetWindowAttribute(hwnd, DWMWA_VISIBLE_FRAME_BORDER_THICKNESS, at, 4).ok()?;
            let _ = InflateRect(&mut seen, -border, -border);
            let (wide, tall) = (whole.right - whole.left, whole.bottom - whole.top);
            let screen = GetDC(None);
            let picture = CreateCompatibleDC(Some(screen));
            let bits = CreateCompatibleBitmap(screen, wide, tall);
            let was = SelectObject(picture, bits.into());
            let done = PrintWindow(hwnd, picture, FULL).as_bool();
            // What is outside the border the system draws is for grabbing.
            let (width, height) = (seen.right - seen.left, seen.bottom - seen.top);
            let (x, y) = (seen.left - whole.left, seen.top - whole.top);
            let cut = CreateCompatibleBitmap(screen, width, height);
            let into = CreateCompatibleDC(Some(screen));
            let before = SelectObject(into, cut.into());
            let _ = BitBlt(into, 0, 0, width, height, Some(picture), x, y, SRCCOPY);
            SelectObject(into, before);
            let about = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: height,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            };
            let mut dib = vec![0; size_of_val(&about) + (width * height * 4) as usize];
            let (start, pixels) = dib.split_at_mut(size_of_val(&about));
            start.copy_from_slice(std::slice::from_raw_parts(
                (&raw const about).cast(),
                size_of_val(&about),
            ));
            let to = Some(pixels.as_mut_ptr().cast());
            let how = start.as_mut_ptr().cast();
            GetDIBits(into, cut, 0, height as u32, to, how, DIB_RGB_COLORS);
            SelectObject(picture, was);
            let _ = DeleteDC(into);
            let _ = DeleteDC(picture);
            let _ = DeleteObject(cut.into());
            let _ = DeleteObject(bits.into());
            ReleaseDC(None, screen);
            done.then_some(Photograph { dib })
        }
    }
}

pub struct Photograph {
    /// As Windows holds a picture in memory.
    dib: Vec<u8>,
}

impl Photograph {
    pub fn png(&self) -> Vec<u8> {
        clip::png_of(&self.dib).unwrap_or_default()
    }
}
