//! The Mac's own fonts, for what the app's have no sign for: other scripts
//! and emoji.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs::File;
use std::sync::Arc;

use gui::text::{Face, SystemFont, SystemFonts, Type};
use memmap2::MmapOptions;
use objc2_core_foundation::{CFArray, CFRange, CFRetained, CFString, CFType};
use objc2_core_text::{
    CTFont, CTFontDescriptor, CTFontManagerCreateFontDescriptorsFromURL, CTFontUIFontType,
    kCTFontNameAttribute, kCTFontURLAttribute,
};
use objc2_foundation::NSURL;

use crate::glyphs::{places, tables};

/// The fonts Core Text would fill in from, by the person's languages.
pub struct Installed;

struct Opened {
    file: Arc<dyn AsRef<[u8]> + Send + Sync>,
    listed: CFRetained<CFArray>,
    /// By name.
    faces: HashMap<String, u32>,
}

thread_local! {
    /// By path. Many letters are asked about, and few files hold them all.
    static OPENED: RefCell<HashMap<String, Opened>> = RefCell::default();
}

impl SystemFonts for Installed {
    fn font_for(&self, sign: char, like: Type) -> Option<SystemFont> {
        let beside = match like.face {
            Face::Words => CTFontUIFontType::System,
            Face::Code => CTFontUIFontType::UserFixedPitch,
        };
        let beside = unsafe { CTFont::new_ui_font_for_language(beside, 0.0, None) }?;
        let words = CFString::from_str(&sign.to_string());
        let all = CFRange::new(0, sign.len_utf16() as isize);
        let found = unsafe { beside.for_string(&words, all) };
        let name = unsafe { found.post_script_name() }.to_string();
        // Boxes with the name of a script in them, for what no font has.
        if name == "LastResort" {
            return None;
        }
        let url = unsafe { found.attribute(kCTFontURLAttribute) }?;
        let url: *const CFType = &*url;
        let url = unsafe { &*url.cast::<NSURL>() };
        let path = url.path()?.to_string();
        OPENED.with_borrow_mut(|opened| {
            if !opened.contains_key(&path) {
                opened.insert(path.clone(), Opened::open(&path, url)?);
            }
            let opened = &opened[&path];
            Some(SystemFont {
                file: opened.file.clone(),
                face: *opened.faces.get(&name)?,
            })
        })
    }
}

impl Opened {
    fn open(path: &str, url: &NSURL) -> Option<Self> {
        // Read only as far as it is looked at: the one for emoji is 190 MB.
        let mut file = unsafe { MmapOptions::new().map_copy(&File::open(path).ok()?) }.ok()?;
        rename_outlines(&mut file);
        let listed = unsafe { CTFontManagerCreateFontDescriptorsFromURL(url.as_ref()) }?;
        let places = places(&file);
        let named: &CFArray<CTFontDescriptor> = unsafe { listed.cast_unchecked() };
        let faces = named.iter().enumerate().filter_map(|(at, it)| {
            let name = unsafe { it.attribute(kCTFontNameAttribute) }?;
            let name = name.downcast_ref::<CFString>()?.to_string();
            Some((
                name,
                places.partition_point(|first| *first <= at) as u32 - 1,
            ))
        });
        Some(Self {
            faces: faces.collect(),
            file: Arc::new(file),
            listed,
        })
    }
}

/// The faces of a file that came from here, as Core Text lists them. It
/// opens the Mac's Chinese font from where it lies, and not from its bytes.
pub(crate) fn listed(file: &[u8]) -> Option<CFRetained<CFArray>> {
    OPENED.with_borrow(|opened| {
        let mut opened = opened.values();
        let from = opened.find(|it| std::ptr::eq((*it.file).as_ref(), file))?;
        Some(from.listed.clone())
    })
}

/// The Mac's Chinese font keeps its outlines in a table of Apple's own, and
/// the toolkit's font library passes over any font with one, for it could not
/// draw it. Core Text draws it here and the library only measures, so in our
/// copy the table goes by a name it does not know.
fn rename_outlines(file: &mut [u8]) {
    for at in tables(file, b"hvgl") {
        file[at..at + 4].copy_from_slice(b"hvgz");
    }
}

#[cfg(test)]
mod tests {
    use std::ptr::NonNull;

    use gui::color::Shade;
    use gui::text::{Cut, Fonts, Paragraph, span};

    use super::*;
    use crate::glyphs::Face as Opened;

    /// What is typed in any script is drawn from a font that has it: the
    /// glyph the words were set with is the one Core Text finds for the
    /// letter in the font we hand it.
    #[test]
    fn other_scripts_are_set_in_the_macs_fonts() {
        let mut fonts = Fonts::default();
        fonts.from_system(Installed);
        for sign in ['日', 'あ', '한', 'ا', 'ก', 'अ', 'א', '😀'] {
            let set = Type::words(14.0);
            let said = Paragraph {
                spans: vec![span(sign.to_string(), set, Shade::default())],
                lines: None,
                cut: Cut::End,
                leading: 0.0,
                centred: false,
            };
            let mut shaped = fonts.shape(said);
            let lines = fonts.lines(&mut shaped, 500.0);
            let run = &lines.runs[0];
            let opened = Opened::open(&run.font).expect("it opens");
            let font =
                unsafe { CTFont::with_font_descriptor(&opened.descriptor, 0.0, std::ptr::null()) };
            let mut units = [0; 2];
            let units = sign.encode_utf16(&mut units);
            let mut ours = [0; 2];
            unsafe {
                font.glyphs_for_characters(
                    NonNull::from(&mut units[0]),
                    NonNull::from(&mut ours[0]),
                    units.len() as isize,
                )
            };
            assert_ne!(ours[0], 0, "{sign}");
            assert_eq!(run.glyphs[0].id, u32::from(ours[0]), "{sign}");
        }
    }
}
