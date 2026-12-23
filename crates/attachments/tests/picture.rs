use std::io::Cursor;

use attachments::picture_size;
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};

/// A picture as an encoder writes it.
fn encoded(format: ImageFormat) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    DynamicImage::new_rgb8(6, 4)
        .write_to(&mut out, format)
        .unwrap();
    out.into_inner()
}

/// EXIF data saying only which way up its picture is shown.
fn exif(orientation: u8, big: bool) -> Vec<u8> {
    if big {
        [
            &b"MM\0\x2a\0\0\0\x08\0\x01"[..],
            &[0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, orientation, 0, 0],
            &[0; 4],
        ]
        .concat()
    } else {
        [
            &b"II\x2a\0\x08\0\0\0\x01\0"[..],
            &[0x12, 0x01, 3, 0, 1, 0, 0, 0, orientation, 0, 0, 0],
            &[0; 4],
        ]
        .concat()
    }
}

fn turned_jpeg(orientation: u8, big: bool) -> Vec<u8> {
    let exif = [&b"Exif\0\0"[..], &exif(orientation, big)].concat();
    let mut out = vec![0xff, 0xd8, 0xff, 0xe1];
    out.extend((exif.len() as u16 + 2).to_be_bytes());
    out.extend(exif);
    out.extend(&encoded(ImageFormat::Jpeg)[2..]);
    out
}

/// A chunk of a WebP file, evened as the format has it.
fn chunk(name: &[u8], body: &[u8]) -> Vec<u8> {
    let mut out = name.to_vec();
    out.extend((body.len() as u32).to_le_bytes());
    out.extend(body);
    out.resize(out.len().next_multiple_of(2), 0);
    out
}

/// A lossless picture in the longer form of the format, turned, which holds
/// the picture as its short form does.
fn turned_webp(orientation: u8) -> Vec<u8> {
    let picture = encoded(ImageFormat::WebP)[12..].to_vec();
    let body = [
        b"WEBP".to_vec(),
        // It holds EXIF data; its sizes are less one.
        chunk(b"VP8X", &[8, 0, 0, 0, 5, 0, 0, 3, 0, 0]),
        picture,
        chunk(b"EXIF", &exif(orientation, false)),
    ]
    .concat();
    [
        &b"RIFF"[..],
        &(body.len() as u32).to_le_bytes(),
        body.as_slice(),
    ]
    .concat()
}

/// The size a reader that decodes the picture finds, turned as it says.
fn decoded(bytes: &[u8]) -> (u32, u32) {
    let file = ImageReader::new(Cursor::new(bytes));
    let mut decoder = file.with_guessed_format().unwrap().into_decoder().unwrap();
    let way_up: Orientation = decoder.orientation().unwrap();
    let mut image = DynamicImage::from_decoder(decoder).unwrap();
    image.apply_orientation(way_up);
    (image.width(), image.height())
}

#[test]
fn a_pictures_size_is_the_one_it_is_shown_at() {
    // Six by four, lossy, as `cwebp` writes it.
    let lossy =
        b"RIFF\x2e\0\0\0WEBPVP8 \x22\0\0\0\x70\x01\0\x9d\x01\x2a\x06\0\x04\0\x0c\xc0\xce\x25\
        \xa0\x02\x74\x01\x40\0\0\xfe\xd4\x98\x34\x88\x41\xfc\x5d\xb4\x5a\x65\x70\0";
    for (what, bytes) in [
        ("png", encoded(ImageFormat::Png)),
        ("jpeg", encoded(ImageFormat::Jpeg)),
        ("gif", encoded(ImageFormat::Gif)),
        ("lossless webp", encoded(ImageFormat::WebP)),
        ("lossy webp", lossy.to_vec()),
        ("upside down jpeg", turned_jpeg(3, true)),
    ] {
        assert_eq!(picture_size(&bytes), Some((6, 4)), "{what}");
        assert_eq!(decoded(&bytes), (6, 4), "{what}, decoded");
    }
    for (what, bytes) in [
        ("jpeg", turned_jpeg(6, true)),
        ("little-endian jpeg", turned_jpeg(8, false)),
        ("webp", turned_webp(6)),
    ] {
        assert_eq!(picture_size(&bytes), Some((4, 6)), "a {what} on its side");
        assert_eq!(decoded(&bytes), (4, 6), "a {what} on its side, decoded");
    }
}

#[test]
fn what_says_no_size_has_none() {
    let png = encoded(ImageFormat::Png);
    let jpeg = turned_jpeg(6, true);
    for bytes in [
        &b"plain words"[..],
        b"",
        b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"6\" height=\"4\"/>",
        &png[..20],
        &jpeg[..40],
        b"\xff\xd8\xff\xe0 a jpeg",
        b"GIF89a\0\0\0\0",
        b"RIFF\x10\0\0\0WEBPVP8 ",
    ] {
        assert_eq!(picture_size(bytes), None, "{bytes:?}");
    }
}
