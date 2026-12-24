//! The clipboard, and what a drag carries, which is another of the same.

use std::path::PathBuf;

use gui::window::Clip;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{AnyThread, ClassType};
use objc2_app_kit::{
    NSBitmapImageFileType, NSBitmapImageRep, NSPasteboard, NSPasteboardItem, NSPasteboardTypePNG,
    NSPasteboardTypeString, NSPasteboardTypeTIFF, NSPasteboardURLReadingFileURLsOnlyKey,
    NSPasteboardWriting,
};
use objc2_foundation::{NSArray, NSData, NSDictionary, NSNumber, NSString, NSURL, ns_string};

/// What a field copied, for itself alone.
fn own() -> &'static NSString {
    ns_string!("sh.amux.words")
}

pub fn write(board: &NSPasteboard, clip: &Clip) {
    let mut all: Vec<Retained<ProtocolObject<dyn NSPasteboardWriting>>> = Vec::new();
    for file in &clip.files {
        let file = NSURL::fileURLWithPath(&NSString::from_str(&file.to_string_lossy()));
        all.push(ProtocolObject::from_retained(file));
    }
    if clip.text.is_some() || clip.picture.is_some() {
        let item = NSPasteboardItem::new();
        if let Some(text) = &clip.text {
            item.setString_forType(&NSString::from_str(text), unsafe { NSPasteboardTypeString });
        }
        if let Some(picture) = &clip.picture {
            item.setData_forType(&NSData::with_bytes(picture), unsafe { NSPasteboardTypePNG });
        }
        if let Some(words) = &clip.own {
            item.setData_forType(&NSData::with_bytes(words), own());
        }
        all.push(ProtocolObject::from_retained(item));
    }
    board.clearContents();
    board.writeObjects(&NSArray::from_retained_slice(&all));
}

pub fn read(board: &NSPasteboard) -> Clip {
    Clip {
        text: board
            .stringForType(unsafe { NSPasteboardTypeString })
            .map(|it| it.to_string()),
        files: files(board),
        picture: picture(board),
        own: board.dataForType(own()).map(|it| it.to_vec()),
    }
}

/// What a drag brings.
pub enum Dragged {
    Files(Vec<PathBuf>),
    /// Its bytes are the most of it, and read once it is let go.
    Picture,
    Words(String),
}

/// The one thing meant of all a drag has: a browser puts the address of a
/// picture beside it, and a sheet a picture of its cells beside their words.
pub fn dragged(board: &NSPasteboard) -> Option<Dragged> {
    let files = files(board);
    if !files.is_empty() {
        return Some(Dragged::Files(files));
    }
    let words = board.stringForType(unsafe { NSPasteboardTypeString });
    let words = words.map(|it| it.to_string()).filter(|it| !it.is_empty());
    let kinds = NSArray::from_slice(&unsafe { [NSPasteboardTypePNG, NSPasteboardTypeTIFF] });
    let pictured = board.availableTypeFromArray(&kinds).is_some();
    let is_address = |words: &String| {
        words.starts_with("http") && words.contains("://") && !words.contains(char::is_whitespace)
    };
    match words {
        Some(words) if !(pictured && is_address(&words)) => Some(Dragged::Words(words)),
        _ => pictured.then_some(Dragged::Picture),
    }
}

/// The same, whole.
pub fn dropped(board: &NSPasteboard) -> Clip {
    let mut clip = Clip::default();
    match dragged(board) {
        Some(Dragged::Files(files)) => clip.files = files,
        Some(Dragged::Picture) => clip.picture = picture(board),
        Some(Dragged::Words(words)) => clip.text = Some(words),
        None => {}
    }
    clip
}

fn files(board: &NSPasteboard) -> Vec<PathBuf> {
    let yes = NSNumber::new_bool(true);
    let yes: &AnyObject = &yes;
    let only_files =
        NSDictionary::from_slices(&[unsafe { NSPasteboardURLReadingFileURLsOnlyKey }], &[yes]);
    let found = unsafe {
        board.readObjectsForClasses_options(
            &NSArray::from_slice(&[NSURL::class()]),
            Some(&only_files),
        )
    };
    let found = found.map(|it| it.to_vec()).unwrap_or_default();
    found
        .into_iter()
        .filter_map(|it| it.downcast::<NSURL>().ok()?.path())
        .map(|path| PathBuf::from(path.to_string()))
        .collect()
}

/// Most apps put a picture there as a PNG; some, and Preview, only as a TIFF.
fn picture(board: &NSPasteboard) -> Option<Vec<u8>> {
    if let Some(data) = board.dataForType(unsafe { NSPasteboardTypePNG }) {
        return Some(data.to_vec());
    }
    let data = board.dataForType(unsafe { NSPasteboardTypeTIFF })?;
    let picture = NSBitmapImageRep::initWithData(NSBitmapImageRep::alloc(), &data)?;
    let png = unsafe {
        picture.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
    };
    Some(png?.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drag_is_the_one_thing_meant_of_all_it_has() {
        let png = [0x89, b'P', b'N', b'G'].to_vec();
        let clip = |text: Option<&str>, picture: bool, files: &[&str]| Clip {
            text: text.map(str::to_owned),
            picture: picture.then(|| png.clone()),
            files: files.iter().map(PathBuf::from).collect(),
            ..Clip::default()
        };
        let board = NSPasteboard::pasteboardWithUniqueName();
        let comes_as = |given: Clip| {
            write(&board, &given);
            dropped(&board)
        };
        let words = clip(Some("two words"), false, &[]);
        assert_eq!(comes_as(words.clone()), words);
        let cells = clip(Some("1\t2"), true, &[]);
        assert_eq!(comes_as(cells), clip(Some("1\t2"), false, &[]));
        let of_a_page = clip(Some("https://example.com/a.png"), true, &[]);
        assert_eq!(comes_as(of_a_page), clip(None, true, &[]));
        let file = clip(Some("a.png"), true, &["/tmp/a.png"]);
        assert_eq!(comes_as(file), clip(None, false, &["/tmp/a.png"]));
        assert_eq!(comes_as(Clip::default()), Clip::default());
    }
}
