//! A picture's width and height, read from the start of its file.
//!
//! Only the headers are read, so this costs next to nothing for a file of
//! any size and may run where decoding a picture may not.

/// The width and height, in pixels, that a picture of a type
/// [`native_image`](crate::native_image) names is shown at: a photograph
/// taken with the camera on its side is stored lying down, with a note to
/// turn it, and its size here is the turned one. None for anything else, and
/// for a picture whose header does not say.
pub fn picture_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let (width, height, turned) = match crate::native_image(bytes)? {
        "image/png" => png(bytes)?,
        "image/jpeg" => jpeg(bytes)?,
        "image/gif" => (
            number(bytes, 6, 2, false)?,
            number(bytes, 8, 2, false)?,
            false,
        ),
        _ => webp(bytes)?,
    };
    if width == 0 || height == 0 {
        return None;
    }
    Some(if turned {
        (height, width)
    } else {
        (width, height)
    })
}

/// A width, a height, and whether the picture is shown on its side.
type Found = (u32, u32, bool);

fn png(bytes: &[u8]) -> Option<Found> {
    if bytes.get(12..16)? != b"IHDR" {
        return None;
    }
    let (width, height) = (number(bytes, 16, 4, true)?, number(bytes, 20, 4, true)?);
    // Each chunk is a length, a name, that many bytes and a checksum. The
    // note may come after the picture itself.
    let mut at = 8;
    while let Some(length) = number(bytes, at, 4, true) {
        let body = at + 8;
        let end = body.checked_add(length as usize)?;
        if bytes.get(at + 4..body) == Some(b"eXIf") {
            return Some((width, height, on_its_side(bytes.get(body..end)?)));
        }
        at = end.checked_add(4)?;
    }
    Some((width, height, false))
}

fn jpeg(bytes: &[u8]) -> Option<Found> {
    let mut turned = false;
    let mut at = 2;
    loop {
        if *bytes.get(at)? != 0xff {
            return None;
        }
        let marker = *bytes.get(at + 1)?;
        at += match marker {
            // A marker may be led by any number of these.
            0xff => {
                at += 1;
                continue;
            }
            // Markers with nothing after them.
            0x01 | 0xd0..=0xd7 => 2,
            // The picture's data, or its end, with no size before it.
            0xd9 | 0xda => return None,
            // The frame's header, whichever way it is compressed.
            0xc0..=0xcf if !matches!(marker, 0xc4 | 0xc8 | 0xcc) => {
                let height = number(bytes, at + 5, 2, true)?;
                let width = number(bytes, at + 7, 2, true)?;
                return Some((width, height, turned));
            }
            _ => {
                let length = number(bytes, at + 2, 2, true)? as usize;
                let body = bytes.get(at + 4..at + 2 + length)?;
                if marker == 0xe1 && body.starts_with(EXIF) {
                    turned = on_its_side(body);
                }
                2 + length
            }
        };
    }
}

fn webp(bytes: &[u8]) -> Option<Found> {
    let (width, height) = match bytes.get(12..16)? {
        b"VP8X" => (
            number(bytes, 24, 3, false)? + 1,
            number(bytes, 27, 3, false)? + 1,
        ),
        // Two sizes of fourteen bits, one after the other.
        b"VP8L" if bytes.get(20) == Some(&0x2f) => {
            let both = number(bytes, 21, 4, false)?;
            ((both & 0x3fff) + 1, ((both >> 14) & 0x3fff) + 1)
        }
        // The two bits above each size say how to scale it, which no
        // reader does.
        b"VP8 " if bytes.get(23..26) == Some(&[0x9d, 0x01, 0x2a]) => (
            number(bytes, 26, 2, false)? & 0x3fff,
            number(bytes, 28, 2, false)? & 0x3fff,
        ),
        _ => return None,
    };
    let mut at = 12;
    while let Some(length) = number(bytes, at + 4, 4, false) {
        let body = at + 8;
        let end = body.checked_add(length as usize)?;
        if bytes.get(at..at + 4) == Some(b"EXIF") {
            return Some((width, height, on_its_side(bytes.get(body..end)?)));
        }
        // An odd length is followed by a byte that evens it.
        at = end.checked_add(length as usize % 2)?;
    }
    Some((width, height, false))
}

const EXIF: &[u8] = b"Exif\0\0";

/// Whether EXIF data has its picture turned a quarter, either way. A JPEG
/// names the data before it begins; elsewhere it may not be named.
fn on_its_side(exif: &[u8]) -> bool {
    /// The tag that says which way up the picture is shown.
    const ORIENTATION: u32 = 0x0112;
    let exif = exif.strip_prefix(EXIF).unwrap_or(exif);
    let big = exif.starts_with(b"MM");
    let orientation = || {
        let table = number(exif, 4, 4, big)? as usize;
        let entries = number(exif, table, 2, big)? as usize;
        (0..entries)
            .map(|n| table + 2 + 12 * n)
            .find(|&entry| number(exif, entry, 2, big) == Some(ORIENTATION))
            .and_then(|entry| number(exif, entry + 8, 2, big))
    };
    matches!(orientation(), Some(5..=8))
}

/// The number written in the `count` bytes from `at`.
fn number(bytes: &[u8], at: usize, count: usize, big: bool) -> Option<u32> {
    let bytes = bytes.get(at..at.checked_add(count)?)?;
    let add = |sum: u32, byte: &u8| sum << 8 | u32::from(*byte);
    Some(if big {
        bytes.iter().fold(0, add)
    } else {
        bytes.iter().rev().fold(0, add)
    })
}
