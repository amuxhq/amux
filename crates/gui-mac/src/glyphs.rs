//! Letters drawn by Core Text, each once, side by side in two textures: one
//! of coverage and one of colour, for emoji.

use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::{self, NonNull};
use std::sync::{Arc, Weak};

use block2::RcBlock;
use gui::paint::{Font, Rgba};
use objc2::AnyThread;
use objc2::rc::Retained;
use objc2_core_foundation::{
    CFArray, CFData, CFDictionary, CFNumber, CFRetained, CFString, CFType, CGAffineTransform,
    CGFloat, CGPoint,
};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGColorSpace, CGContext, CGImageAlphaInfo, kCGColorSpaceSRGB,
};
use objc2_core_text::{
    CTFont, CTFontDescriptor, CTFontManagerCreateFontDescriptorsFromData, CTFontOrientation,
    CTFontSymbolicTraits, kCTFontVariationAttribute, kCTFontVariationAxisDefaultValueKey,
    kCTFontVariationAxisIdentifierKey,
};
use objc2_foundation::NSData;

use crate::installed;

/// Core Text places a letter to a quarter of a pixel, so four pictures of
/// each are all there are.
pub const STEPS: f32 = 4.0;

/// Roughly the colour a letter is for. Core Graphics thickens light letters,
/// which look thin on a dark ground, as it does for every other app's, so a
/// letter's coverage depends on it; how finely was measured, not promised.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Ink([u8; 3]);

impl Ink {
    pub fn of(color: Rgba) -> Self {
        let [red, green, blue, _] = color.0;
        Self([red, green, blue].map(|it| it >> 5))
    }
}

/// One letter as drawn: pixels, how wide, and where they start from its
/// place on the baseline, down being positive.
pub struct Letter {
    pub pixels: Vec<u8>,
    pub width: usize,
    pub height: usize,
    pub left: i32,
    pub top: i32,
    /// Four bytes a pixel, red first and multiplied by alpha, rather than one
    /// of coverage.
    pub colour: bool,
}

#[derive(Default)]
pub struct Fonts {
    faces: HashMap<u64, Face>,
}

pub(crate) struct Face {
    /// Whose it is, to let go of it with the font.
    font: Weak<Font>,
    pub(crate) descriptor: CFRetained<CTFontDescriptor>,
    lean: CGAffineTransform,
    sizes: HashMap<u32, CFRetained<CTFont>>,
}

impl Fonts {
    /// Draws one glyph `step` quarters of a pixel right of a whole one.
    /// `None` where it leaves no mark, as a space.
    pub fn draw(
        &mut self,
        font: &Arc<Font>,
        size: f32,
        glyph: u32,
        step: u8,
        ink: Ink,
    ) -> Option<Letter> {
        let sized = self.sized(font, size)?;
        letter(
            &sized,
            glyph as u16,
            f64::from(step) / f64::from(STEPS),
            ink,
        )
    }

    fn sized(&mut self, font: &Arc<Font>, size: f32) -> Option<CFRetained<CTFont>> {
        if !self.faces.contains_key(&font.id) {
            self.faces.retain(|_, face| face.font.strong_count() > 0);
            self.faces.insert(font.id, Face::open(font)?);
        }
        let face = self.faces.get_mut(&font.id)?;
        let made = face.sizes.entry(size.to_bits()).or_insert_with(|| unsafe {
            CTFont::with_font_descriptor(&face.descriptor, size.into(), &face.lean)
        });
        Some(made.clone())
    }
}

impl Face {
    pub(crate) fn open(font: &Arc<Font>) -> Option<Self> {
        let bytes = (*font.file).as_ref();
        let found = installed::listed(bytes).unwrap_or_else(|| {
            let data = shared(&font.file);
            let data: &CFData = data.as_ref();
            unsafe { CTFontManagerCreateFontDescriptorsFromData(data) }
        });
        let found: &CFArray<CTFontDescriptor> = unsafe { found.cast_unchecked() };
        let mut descriptor = found.get(*places(bytes).get(font.face as usize)?)?;
        let axes = axes(&descriptor, &font.axes);
        if !axes.is_empty() {
            let (tags, values): (Vec<_>, Vec<_>) = axes
                .iter()
                .map(|(tag, value)| (CFNumber::new_i64(*tag), CFNumber::new_f64(*value)))
                .unzip();
            let tags: Vec<&CFNumber> = tags.iter().map(|it| &**it).collect();
            let values: Vec<&CFNumber> = values.iter().map(|it| &**it).collect();
            let axes = CFDictionary::<CFNumber, CFNumber>::from_slices(&tags, &values);
            let variation: &CFString = unsafe { kCTFontVariationAttribute };
            let axes: &CFType = &axes;
            let attributes = CFDictionary::<CFString, CFType>::from_slices(&[variation], &[axes]);
            descriptor = unsafe { descriptor.copy_with_attributes(attributes.as_opaque()) };
        }
        Some(Self {
            font: Arc::downgrade(font),
            descriptor,
            lean: CGAffineTransform {
                a: 1.0,
                b: 0.0,
                c: f64::from(font.lean).to_radians().tan(),
                d: 1.0,
                tx: 0.0,
                ty: 0.0,
            },
            sizes: HashMap::new(),
        })
    }
}

/// A font's bytes as Core Text takes them, not copied.
fn shared(file: &Arc<dyn AsRef<[u8]> + Send + Sync>) -> Retained<NSData> {
    let bytes = (**file).as_ref();
    let held = file.clone();
    let let_go = RcBlock::new(move |_: NonNull<c_void>, _: usize| {
        // Holding it is all that is asked.
        let _ = &held;
    });
    unsafe {
        NSData::initWithBytesNoCopy_length_deallocator(
            NSData::alloc(),
            NonNull::from(bytes).cast(),
            bytes.len(),
            Some(&let_go),
        )
    }
}

/// Where Core Text lists the first of each face: it lists every named weight
/// of a variable font as a face, and a file's faces one after another.
pub(crate) fn places(file: &[u8]) -> Vec<usize> {
    let mut next = 0;
    let first = |head| {
        let first = next;
        let varied = table(file, head, b"fvar");
        let named = varied.and_then(|at| short(file, long(file, at + 8)? + 12));
        next += named.unwrap_or(0).max(1);
        first
    };
    heads(file).into_iter().map(first).collect()
}

/// Where each face has said where its table of this name is.
pub(crate) fn tables(file: &[u8], name: &[u8; 4]) -> Vec<usize> {
    let heads = heads(file).into_iter();
    heads.filter_map(|head| table(file, head, name)).collect()
}

fn table(file: &[u8], head: usize, name: &[u8; 4]) -> Option<usize> {
    let mut tables = (0..short(file, head + 4)?).map(|table| head + 12 + 16 * table);
    tables.find(|at| file.get(*at..at + 4) == Some(name))
}

/// Where each face of a file begins.
fn heads(file: &[u8]) -> Vec<usize> {
    if file.get(..4) != Some(b"ttcf") {
        return vec![0];
    }
    let faces = 0..long(file, 8).unwrap_or(0);
    faces.map_while(|face| long(file, 12 + 4 * face)).collect()
}

fn long(file: &[u8], at: usize) -> Option<usize> {
    let bytes = file.get(at..at + 4)?.try_into().ok()?;
    Some(u32::from_be_bytes(bytes) as usize)
}

fn short(file: &[u8], at: usize) -> Option<usize> {
    Some(long(file, at)? >> 16)
}

/// Where a face stands on each of its axes: where it was asked to, or else in
/// the font's own middle. Core Text begins a variable font at the first of
/// its named weights, which is its thinnest.
fn axes(of: &CTFontDescriptor, asked: &[([u8; 4], f32)]) -> Vec<(i64, f64)> {
    let font = unsafe { CTFont::with_font_descriptor(of, 0.0, ptr::null()) };
    let Some(axes) = (unsafe { font.variation_axes() }) else {
        return Vec::new();
    };
    let axes: &CFArray<CFDictionary<CFString, CFType>> = unsafe { axes.cast_unchecked() };
    let read = |axis: &CFDictionary<CFString, CFType>, key: &CFString| {
        axis.get(key)?.downcast_ref::<CFNumber>()?.as_f64()
    };
    axes.iter()
        .filter_map(|axis| {
            let tag = read(&axis, unsafe { kCTFontVariationAxisIdentifierKey })? as i64;
            let value = asked
                .iter()
                .find(|(asked, _)| i64::from(u32::from_be_bytes(*asked)) == tag)
                .map(|(_, value)| f64::from(*value))
                .or_else(|| read(&axis, unsafe { kCTFontVariationAxisDefaultValueKey }))?;
            Some((tag, value))
        })
        .collect()
}

fn letter(font: &CTFont, glyph: u16, along: CGFloat, ink: Ink) -> Option<Letter> {
    let glyphs = NonNull::from(&glyph);
    let bounds = unsafe {
        font.bounding_rects_for_glyphs(CTFontOrientation::Horizontal, glyphs, ptr::null_mut(), 1)
    };
    if bounds.size.width <= 0.0 || bounds.size.height <= 0.0 {
        return None;
    }
    // A pixel more all round, for the smoothing and for hinting's rounding.
    let left = (bounds.origin.x + along).floor() - 1.0;
    let right = (bounds.origin.x + along + bounds.size.width).ceil() + 1.0;
    let low = bounds.origin.y.floor() - 1.0;
    let high = (bounds.origin.y + bounds.size.height).ceil() + 1.0;
    let (width, height) = ((right - left) as usize, (high - low) as usize);
    let colour = unsafe { font.symbolic_traits() }.contains(CTFontSymbolicTraits::TraitColorGlyphs);
    // In colour even for coverage: Core Graphics looks at the ink's only then.
    let mut pixels = vec![0; width * height * 4];
    let space = unsafe { CGColorSpace::with_name(Some(kCGColorSpaceSRGB)) };
    let context = unsafe {
        CGBitmapContextCreate(
            pixels.as_mut_ptr().cast(),
            width,
            height,
            8,
            width * 4,
            space.as_deref(),
            CGImageAlphaInfo::PremultipliedLast.0,
        )
    }?;
    let context = Some(&*context);
    CGContext::set_allows_font_smoothing(context, true);
    CGContext::set_should_smooth_fonts(context, true);
    CGContext::set_allows_font_subpixel_positioning(context, true);
    CGContext::set_should_subpixel_position_fonts(context, true);
    CGContext::set_allows_font_subpixel_quantization(context, false);
    CGContext::set_should_subpixel_quantize_fonts(context, false);
    let [red, green, blue] = ink.0.map(|it| f64::from(it) / 7.0);
    CGContext::set_rgb_fill_color(context, red, green, blue, 1.0);
    let at = CGPoint::new(along - left, -low);
    unsafe { font.draw_glyphs(glyphs, NonNull::from(&at), 1, context?) };
    if !colour {
        pixels = pixels.iter().skip(3).step_by(4).copied().collect();
    }
    Some(Letter {
        pixels,
        width,
        height,
        left: left as i32,
        top: -(high as i32),
        colour,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The faces of a collection are drawn as themselves, whether Core Text
    /// lists each once or once for every weight it has a name for.
    #[test]
    fn a_face_in_a_collection_is_the_one_asked_for() {
        for (file, face, name) in [
            (
                "/System/Library/Fonts/Hiragino Sans GB.ttc",
                2,
                "HiraginoSansGB-W6",
            ),
            (
                "/System/Library/Fonts/SFIndia.ttc",
                1,
                ".SFDevanagari-Regular",
            ),
        ] {
            let font = Arc::new(Font {
                id: gui::paint::new_id(),
                file: Arc::new(std::fs::read(file).expect("a font every Mac has")),
                face,
                axes: Vec::new(),
                lean: 0.0,
            });
            let opened = Face::open(&font).expect("it opens");
            let plain =
                unsafe { CTFont::with_font_descriptor(&opened.descriptor, 0.0, ptr::null()) };
            assert_eq!(unsafe { plain.post_script_name() }.to_string(), name);
        }
    }
}
