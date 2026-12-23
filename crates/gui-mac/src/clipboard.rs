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

pub fn files(board: &NSPasteboard) -> Vec<PathBuf> {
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
