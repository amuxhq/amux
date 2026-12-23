//! The system's fonts, for what the bundled ones have no sign for.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{OsString, c_void};
use std::fs::File;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gui::text::{SystemFont, SystemFonts, Type};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Globalization::GetUserDefaultLocaleName;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_READ, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile, PAGE_READONLY,
    UnmapViewOfFile,
};
use windows::core::{Interface, Result, implement, w};

type Bytes = Arc<dyn AsRef<[u8]> + Send + Sync>;

/// The fonts the system's own apps would fill in from, by the person's
/// language.
pub struct Installed;

struct Finder {
    fallback: IDWriteFontFallback,
    /// How the person's language is written: the same sign looks one way in
    /// Japanese and another in Chinese.
    locale: Vec<u16>,
    /// Files seen so far, by where they are, so each is there once.
    files: RefCell<HashMap<PathBuf, Bytes>>,
}

thread_local! {
    /// Many signs are asked about, and few files hold them all.
    static FINDER: Option<Finder> = Finder::new().ok();
}

impl Finder {
    fn new() -> Result<Self> {
        let mut locale = vec![0; 85];
        // SAFETY: the room is as large as is said; the rest makes objects.
        let fallback = unsafe {
            GetUserDefaultLocaleName(&mut locale);
            let write: IDWriteFactory2 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            write.GetSystemFontFallback()?
        };
        Ok(Self {
            fallback,
            locale,
            files: RefCell::default(),
        })
    }

    fn find(&self, sign: char, like: Type) -> Result<Option<SystemFont>> {
        let mut units = [0; 2];
        let units = sign.encode_utf16(&mut units).to_vec();
        let count = units.len() as u32;
        let source: IDWriteTextAnalysisSource = Asked {
            units,
            locale: self.locale.clone(),
        }
        .into();
        let style = match like.italic {
            true => DWRITE_FONT_STYLE_ITALIC,
            false => DWRITE_FONT_STYLE_NORMAL,
        };
        let (mut long, mut font, mut scale) = (0, None, 1.0);
        // SAFETY: the source outlives the call, and what is handed out is
        // looked at only where the call says it went well.
        unsafe {
            self.fallback.MapCharacters(
                &source,
                0,
                count,
                None,
                w!("Segoe UI"),
                DWRITE_FONT_WEIGHT(like.weight.into()),
                style,
                DWRITE_FONT_STRETCH_NORMAL,
                &mut long,
                &mut font,
                &mut scale,
            )?;
            let Some(font) = font else { return Ok(None) };
            let face = font.CreateFontFace()?;
            let mut count = 1;
            let mut file = None;
            face.GetFiles(&mut count, Some(&mut file))?;
            let Some(file) = file else { return Ok(None) };
            let (mut key, mut size) = (std::ptr::null_mut::<c_void>(), 0);
            file.GetReferenceKey(&mut key, &mut size)?;
            let local: IDWriteLocalFontFileLoader = file.GetLoader()?.cast()?;
            let long = local.GetFilePathLengthFromKey(key, size)?;
            let mut path = vec![0; long as usize + 1];
            local.GetFilePathFromKey(key, size, &mut path)?;
            let path = PathBuf::from(OsString::from_wide(&path[..long as usize]));
            let known = self.files.borrow().get(&path).cloned();
            let file = match known {
                Some(file) => file,
                None => {
                    let file: Bytes = Arc::new(Mapped::new(&path)?);
                    self.files.borrow_mut().insert(path, file.clone());
                    file
                }
            };
            Ok(Some(SystemFont {
                file,
                face: face.GetIndex(),
            }))
        }
    }
}

impl SystemFonts for Installed {
    fn font_for(&self, sign: char, like: Type) -> Option<SystemFont> {
        FINDER.with(|finder| finder.as_ref()?.find(sign, like).ok().flatten())
    }
}

/// A font's file as the system maps it. Some are tens of megabytes, of which
/// a few signs are read.
struct Mapped {
    at: *const u8,
    size: usize,
}

// SAFETY: it is only ever read.
unsafe impl Send for Mapped {}
// SAFETY: as above.
unsafe impl Sync for Mapped {}

impl Mapped {
    fn new(path: &Path) -> Result<Self> {
        let file = File::open(path)?;
        let size = file.metadata()?.len() as usize;
        // SAFETY: the view keeps the mapping, and the mapping the file, after
        // both are closed.
        unsafe {
            let handle = HANDLE(file.as_raw_handle());
            let mapping = CreateFileMappingW(handle, None, PAGE_READONLY, 0, 0, None)?;
            let view = MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, 0);
            let failed = windows::core::Error::from_thread();
            let _ = CloseHandle(mapping);
            if view.Value.is_null() {
                return Err(failed);
            }
            Ok(Self {
                at: view.Value.cast(),
                size,
            })
        }
    }
}

impl AsRef<[u8]> for Mapped {
    fn as_ref(&self) -> &[u8] {
        // SAFETY: the view is this long, and there until this is dropped. The
        // system lets nobody change the file of a font in use.
        unsafe { std::slice::from_raw_parts(self.at, self.size) }
    }
}

impl Drop for Mapped {
    fn drop(&mut self) {
        let at = MEMORY_MAPPED_VIEW_ADDRESS {
            Value: self.at.cast_mut().cast(),
        };
        // SAFETY: our own view, which nobody borrows any more.
        let _ = unsafe { UnmapViewOfFile(at) };
    }
}

/// One sign, as DirectWrite asks about words.
#[implement(IDWriteTextAnalysisSource)]
struct Asked {
    units: Vec<u16>,
    locale: Vec<u16>,
}

#[allow(non_snake_case)]
impl IDWriteTextAnalysisSource_Impl for Asked_Impl {
    fn GetTextAtPosition(&self, at: u32, text: *mut *mut u16, long: *mut u32) -> Result<()> {
        let rest = self.units.get(at as usize..).unwrap_or_default();
        // SAFETY: the caller's room; the units outlive the call this is in.
        unsafe {
            *text = match rest {
                [] => std::ptr::null_mut(),
                rest => rest.as_ptr().cast_mut(),
            };
            *long = rest.len() as u32;
        }
        Ok(())
    }

    fn GetTextBeforePosition(&self, _: u32, text: *mut *mut u16, long: *mut u32) -> Result<()> {
        // SAFETY: the caller's room.
        unsafe {
            *text = std::ptr::null_mut();
            *long = 0;
        }
        Ok(())
    }

    fn GetParagraphReadingDirection(&self) -> DWRITE_READING_DIRECTION {
        DWRITE_READING_DIRECTION_LEFT_TO_RIGHT
    }

    fn GetLocaleName(&self, at: u32, long: *mut u32, name: *mut *mut u16) -> Result<()> {
        // SAFETY: the caller's room; the name outlives the call this is in.
        unsafe {
            *long = self.units.len() as u32 - at;
            *name = self.locale.as_ptr().cast_mut();
        }
        Ok(())
    }

    fn GetNumberSubstitution(
        &self,
        at: u32,
        long: *mut u32,
        how: windows::core::OutRef<IDWriteNumberSubstitution>,
    ) -> Result<()> {
        // SAFETY: the caller's room.
        unsafe { *long = self.units.len() as u32 - at };
        how.write(None)
    }
}
