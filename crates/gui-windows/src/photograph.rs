//! A picture of one of the app's own windows, as the system composes it.

use std::sync::Arc;

use gui::paint::{Data, Pixels};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Dwm::{
    DWMWA_EXTENDED_FRAME_BOUNDS, DWMWA_VISIBLE_FRAME_BORDER_THICKNESS, DwmGetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::clip;
use crate::window::Window;

impl Window {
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
            done.then_some(Photograph {
                width: width as u32,
                height: height as u32,
                scale: self.0.scale().into(),
                dib,
            })
        }
    }
}

pub struct Photograph {
    pub width: u32,
    pub height: u32,
    /// How many of its pixels make a point.
    pub scale: f64,
    /// As Windows holds a picture in memory.
    dib: Vec<u8>,
}

impl Photograph {
    pub fn png(&self) -> Vec<u8> {
        clip::png_of(&self.dib).unwrap_or_default()
    }

    /// To be drawn as it is.
    pub fn pixels(&self) -> Arc<Pixels> {
        // Rows from the bottom, blue first, and nothing said of how solid a
        // pixel is.
        let rows = self.dib[size_of::<BITMAPINFOHEADER>()..].chunks_exact(self.width as usize * 4);
        let pixels = rows.rev().flat_map(|row| row.as_chunks::<4>().0);
        let pixels = pixels.flat_map(|[blue, green, red, _]| [*red, *green, *blue, 255]);
        Pixels::new(self.width, self.height, Data::Colour(pixels.collect()))
    }
}
