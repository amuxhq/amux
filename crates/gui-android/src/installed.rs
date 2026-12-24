//! The phone's own fonts, for what the app's have no sign for: other scripts
//! and emoji.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{CStr, c_char, c_void};
use std::fs::File;
use std::sync::Arc;

use gui::text::{Face, SystemFont, SystemFonts, Type};
use memmap2::Mmap;

/// The fonts the system fills in from, as in any of its own fields.
pub struct Installed;

type Read = Arc<dyn AsRef<[u8]> + Send + Sync>;

thread_local! {
    /// By path. Many letters are asked about, and few files hold them all.
    static OPENED: RefCell<HashMap<String, Read>> = RefCell::default();
}

#[link(name = "android")]
unsafe extern "C" {
    fn AFontMatcher_create() -> *mut c_void;
    fn AFontMatcher_destroy(matcher: *mut c_void);
    fn AFontMatcher_setStyle(matcher: *mut c_void, weight: u16, italic: bool);
    fn AFontMatcher_match(
        matcher: *const c_void,
        family: *const c_char,
        text: *const u16,
        length: u32,
        run: *mut u32,
    ) -> *mut c_void;
    fn AFont_getFontFilePath(font: *const c_void) -> *const c_char;
    fn AFont_getCollectionIndex(font: *const c_void) -> usize;
    fn AFont_close(font: *mut c_void);
}

impl SystemFonts for Installed {
    fn font_for(&self, sign: char, like: Type) -> Option<SystemFont> {
        let family = match like.face {
            Face::Words => c"sans-serif",
            Face::Code => c"monospace",
        };
        let mut units = [0; 2];
        let units = sign.encode_utf16(&mut units);
        // SAFETY: each is made and let go here, and read only between.
        let (path, face) = unsafe {
            let matcher = AFontMatcher_create();
            AFontMatcher_setStyle(matcher, like.weight, like.italic);
            let length = units.len() as u32;
            let none = std::ptr::null_mut();
            let font = AFontMatcher_match(matcher, family.as_ptr(), units.as_ptr(), length, none);
            let path = CStr::from_ptr(AFont_getFontFilePath(font));
            let found = (
                path.to_str().ok()?.to_owned(),
                AFont_getCollectionIndex(font),
            );
            AFont_close(font);
            AFontMatcher_destroy(matcher);
            found
        };
        let file = OPENED.with_borrow_mut(|opened| {
            if let Some(file) = opened.get(&path) {
                return Some(file.clone());
            }
            // Read only as far as it is looked at.
            let file = unsafe { Mmap::map(&File::open(&path).ok()?) }.ok()?;
            let file: Read = Arc::new(file);
            opened.insert(path.clone(), file.clone());
            Some(file)
        })?;
        Some(SystemFont {
            file,
            face: face as u32,
        })
    }
}

/// Where a file that came from here lies.
pub fn path_of(file: &[u8]) -> Option<String> {
    OPENED.with_borrow(|opened| {
        let mut opened = opened.iter();
        let (path, _) = opened.find(|(_, it)| std::ptr::eq((***it).as_ref(), file))?;
        Some(path.clone())
    })
}
