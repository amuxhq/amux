//! What a video is shown by: one of its frames, and its length.

use std::path::Path;
use std::sync::Arc;

use gui::paint::{Data, Pixels};
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GetDIBits, GetObjectW, HBITMAP,
};
use windows::Win32::Storage::EnhancedStorage::PKEY_Media_Duration;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::Shell::{
    IShellItem2, IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_THUMBNAILONLY,
};
use windows::core::{HSTRING, Interface as _};

/// The frame the system itself shows a video by, no side longer than this,
/// and how many seconds the video lasts. None where the system cannot read
/// it. It takes a while.
pub fn still(file: &Path, longest: u32) -> Option<(Arc<Pixels>, f64)> {
    // SAFETY: what is made here is let go of before the thread's use of COM
    // ends.
    unsafe {
        let ours = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let read = read(&HSTRING::from(file), longest as i32);
        if ours {
            CoUninitialize();
        }
        read
    }
}

unsafe fn read(file: &HSTRING, longest: i32) -> Option<(Arc<Pixels>, f64)> {
    // SAFETY: the frame is ours to let go of, once its pixels are copied.
    unsafe {
        let video: IShellItem2 = SHCreateItemFromParsingName(file, None).ok()?;
        let frames: IShellItemImageFactory = video.cast().ok()?;
        let room = SIZE {
            cx: longest,
            cy: longest,
        };
        // Without this it would give the icon of the app that plays it.
        let frame = frames.GetImage(room, SIIGBF_THUMBNAILONLY).ok()?;
        let pixels = pixels_of(frame);
        let _ = DeleteObject(frame.into());
        // In tenths of a millionth of a second.
        let long = video.GetUInt64(&PKEY_Media_Duration).ok()?;
        Some((pixels?, long as f64 / 1e7))
    }
}

unsafe fn pixels_of(frame: HBITMAP) -> Option<Arc<Pixels>> {
    let mut about = BITMAP::default();
    let long = size_of::<BITMAP>() as i32;
    // SAFETY: it writes a `BITMAP`, and then as many rows as there is room
    // for.
    unsafe {
        if GetObjectW(frame.into(), long, Some((&raw mut about).cast())) == 0 {
            return None;
        }
        let (width, height) = (about.bmWidth, about.bmHeight);
        let mut how = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                // Rows from the top.
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = vec![0; (width * height * 4) as usize];
        let on = CreateCompatibleDC(None);
        let to = Some(pixels.as_mut_ptr().cast());
        let rows = GetDIBits(on, frame, 0, height as u32, to, &mut how, DIB_RGB_COLORS);
        let _ = DeleteDC(on);
        if rows != height {
            return None;
        }
        // Blue first, and nothing said of how solid a pixel is.
        for pixel in pixels.as_chunks_mut::<4>().0 {
            let [blue, green, red, _] = *pixel;
            *pixel = [red, green, blue, 255];
        }
        let colours = Data::Colour(pixels);
        Some(Pixels::new(width as u32, height as u32, colours))
    }
}
