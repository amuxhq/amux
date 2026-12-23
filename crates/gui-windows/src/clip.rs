//! The clipboard, and files carried in the same form by a drag.

use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;

use gui::window::Clip;
use windows::Win32::Foundation::{HANDLE, HGLOBAL, HWND};
use windows::Win32::Graphics::Gdi::{BI_BITFIELDS, BITMAPINFOHEADER};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::{CreateStreamOnHGlobal, GetHGlobalFromStream};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IStream};
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Ole::{CF_DIB, CF_DIBV5, CF_HDROP, CF_UNICODETEXT, CLIPBOARD_FORMAT};
use windows::Win32::UI::Shell::{DROPFILES, DragQueryFileW, HDROP, SHCreateMemStream};
use windows::core::{Interface, Result, w};

/// The clipboard, ours for as long as this lives.
struct Open;

impl Open {
    fn new(window: HWND) -> Option<Self> {
        // Another program may be looking at it: clipboard histories do, the
        // moment it changes.
        for _ in 0..10 {
            // SAFETY: our own window.
            if unsafe { OpenClipboard(Some(window)) }.is_ok() {
                return Some(Self);
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        None
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: it is open, by us.
        let _ = unsafe { CloseClipboard() };
    }
}

fn png() -> u32 {
    // SAFETY: gives the number of a name; the same one each time.
    unsafe { RegisterClipboardFormatW(w!("PNG")) }
}

/// What a field copied, for itself alone.
fn own() -> u32 {
    // SAFETY: as above.
    unsafe { RegisterClipboardFormatW(w!("amux words")) }
}

fn bytes(from: HGLOBAL) -> Option<Vec<u8>> {
    // SAFETY: the memory is as large as it says, and held while it is read.
    unsafe {
        let at = GlobalLock(from);
        if at.is_null() {
            return None;
        }
        let bytes = std::slice::from_raw_parts(at.cast::<u8>(), GlobalSize(from)).to_vec();
        let _ = GlobalUnlock(from);
        Some(bytes)
    }
}

fn got(format: u32) -> Option<Vec<u8>> {
    // SAFETY: the clipboard is open, and keeps what it hands out until it is
    // closed.
    let handle = unsafe { GetClipboardData(format) }.ok()?;
    bytes(HGLOBAL(handle.0))
}

pub fn files(from: HDROP) -> Vec<PathBuf> {
    // SAFETY: asks how many there are, how long each is, and then for each.
    unsafe {
        let count = DragQueryFileW(from, u32::MAX, None);
        (0..count)
            .map(|at| {
                let mut name = vec![0; DragQueryFileW(from, at, None) as usize + 1];
                let long = DragQueryFileW(from, at, Some(&mut name));
                std::ffi::OsString::from_wide(&name[..long as usize]).into()
            })
            .collect()
    }
}

/// What is there to paste, in the first form there is: text, then files,
/// then a picture. Whoever copied may only make a form once it is asked for,
/// and we wait while they do.
pub fn read(window: HWND) -> Clip {
    let Some(_open) = Open::new(window) else {
        return Clip::default();
    };
    let text = got(u32::from(CF_UNICODETEXT.0)).map(|bytes| {
        let units = bytes.as_chunks().0.iter();
        let units = units.map(|unit| u16::from_ne_bytes(*unit));
        let units: Vec<_> = units.take_while(|unit| *unit != 0).collect();
        String::from_utf16_lossy(&units).replace("\r\n", "\n")
    });
    if text.as_ref().is_some_and(|text| !text.is_empty()) {
        return Clip {
            text,
            own: got(own()),
            ..Clip::default()
        };
    }
    // SAFETY: the clipboard is open.
    let files = unsafe { GetClipboardData(u32::from(CF_HDROP.0)) };
    let files = files.map(files_of).unwrap_or_default();
    if !files.is_empty() {
        return Clip {
            files,
            ..Clip::default()
        };
    }
    let picture = got(png()).or_else(|| {
        let [five, plain] = [CF_DIBV5, CF_DIB].map(|format| u32::from(format.0));
        // The system makes the newer form from the older, and may lose the
        // picture's clearness on the way; a program that has it offers both.
        png_of(&got(plain).or_else(|| got(five))?)
    });
    Clip {
        picture,
        ..Clip::default()
    }
}

fn files_of(drop: HANDLE) -> Vec<PathBuf> {
    files(HDROP(drop.0))
}

pub fn write(window: HWND, clip: &Clip) {
    let Some(_open) = Open::new(window) else {
        return;
    };
    // SAFETY: the clipboard is open.
    if unsafe { EmptyClipboard() }.is_err() {
        return;
    }
    if let Some(text) = &clip.text {
        let text = text.replace("\r\n", "\n").replace('\n', "\r\n");
        let units = text.encode_utf16().chain([0]);
        put(
            CF_UNICODETEXT,
            &units.flat_map(u16::to_ne_bytes).collect::<Vec<_>>(),
        );
    }
    if let Some(words) = &clip.own {
        put(CLIPBOARD_FORMAT(own() as u16), words);
    }
    if !clip.files.is_empty() {
        put(CF_HDROP, &dropped(&clip.files));
    }
    if let Some(picture) = &clip.picture {
        put(CLIPBOARD_FORMAT(png() as u16), picture);
        // For the many programs that know no PNG here. A BMP file is the
        // same picture after a header of 14 bytes.
        if let Ok(bmp) = converted(picture, &GUID_ContainerFormatBmp) {
            put(CF_DIB, &bmp[14..]);
        }
    }
}

fn put(format: CLIPBOARD_FORMAT, data: &[u8]) {
    // SAFETY: the memory is as large as the data, and is the clipboard's once
    // it takes it.
    unsafe {
        let Ok(memory) = GlobalAlloc(GMEM_MOVEABLE, data.len()) else {
            return;
        };
        let at = GlobalLock(memory);
        std::ptr::copy_nonoverlapping(data.as_ptr(), at.cast(), data.len());
        let _ = GlobalUnlock(memory);
        let _ = SetClipboardData(u32::from(format.0), Some(HANDLE(memory.0)));
    }
}

fn dropped(files: &[PathBuf]) -> Vec<u8> {
    let head = DROPFILES {
        pFiles: size_of::<DROPFILES>() as u32,
        fWide: true.into(),
        ..Default::default()
    };
    // SAFETY: plain numbers, looked at as the bytes they are.
    let head: [u8; size_of::<DROPFILES>()] = unsafe { std::mem::transmute(head) };
    let names = files
        .iter()
        .flat_map(|file| file.as_os_str().encode_wide().chain([0]));
    let mut data = head.to_vec();
    data.extend(names.chain([0]).flat_map(u16::to_ne_bytes));
    data
}

/// A picture as it is on the clipboard, as the file it would be.
fn bmp(dib: &[u8]) -> Option<Vec<u8>> {
    if dib.len() < size_of::<BITMAPINFOHEADER>() {
        return None;
    }
    // SAFETY: there are enough bytes, wherever they start.
    let head: BITMAPINFOHEADER = unsafe { std::ptr::read_unaligned(dib.as_ptr().cast()) };
    let colors = match (head.biClrUsed, head.biBitCount) {
        (0, bits @ 1..=8) => 1 << bits,
        (used, _) => used,
    };
    // An old header has its three masks after it.
    let old = head.biSize as usize == size_of::<BITMAPINFOHEADER>();
    let masks = if old && head.biCompression == BI_BITFIELDS.0 {
        12
    } else {
        0
    };
    let start = 14 + head.biSize + masks + colors * 4;
    let mut file = b"BM".to_vec();
    file.extend((14 + dib.len() as u32).to_le_bytes());
    file.extend([0; 4]);
    file.extend(start.to_le_bytes());
    file.extend(dib);
    Some(file)
}

/// A picture as Windows holds it in memory, as a PNG file.
pub fn png_of(dib: &[u8]) -> Option<Vec<u8>> {
    converted(&bmp(dib)?, &GUID_ContainerFormatPng).ok()
}

/// A picture's file as another kind of picture file.
fn converted(from: &[u8], to: *const windows::core::GUID) -> Result<Vec<u8>> {
    // SAFETY: imaging calls; the streams own what they hold.
    unsafe {
        let imaging: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let from: IStream =
            SHCreateMemStream(Some(from)).ok_or_else(windows::core::Error::empty)?;
        let picture = imaging.CreateDecoderFromStream(
            &from,
            std::ptr::null(),
            WICDecodeMetadataCacheOnDemand,
        )?;
        let picture = picture.GetFrame(0)?;
        let out = CreateStreamOnHGlobal(HGLOBAL::default(), true)?;
        let encoder = imaging.CreateEncoder(to, std::ptr::null())?;
        encoder.Initialize(&out, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.ok_or_else(windows::core::Error::empty)?;
        frame.Initialize(None)?;
        let source: IWICBitmapSource = picture.cast()?;
        frame.WriteSource(&source, std::ptr::null())?;
        frame.Commit()?;
        encoder.Commit()?;
        let mut size = 0;
        out.Seek(
            0,
            windows::Win32::System::Com::STREAM_SEEK_CUR,
            Some(&mut size),
        )?;
        let mut data = bytes(GetHGlobalFromStream(&out)?).unwrap_or_default();
        data.truncate(size as usize);
        Ok(data)
    }
}
