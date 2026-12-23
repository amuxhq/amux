//! Letters drawn by Core Text, each once, side by side in two textures: one
//! of coverage and one of colour, for emoji.

use std::collections::HashMap;
use std::ptr::{self, NonNull};
use std::sync::{Arc, Weak};

use gui::paint::Font;
use objc2_core_foundation::{
    CFArray, CFData, CFDictionary, CFNumber, CFRetained, CFString, CFType, CGAffineTransform,
    CGFloat, CGPoint,
};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGColorSpace, CGContext, CGImageAlphaInfo, kCGColorSpaceSRGB,
};
use objc2_core_text::{
    CTFont, CTFontDescriptor, CTFontManagerCreateFontDescriptorsFromData, CTFontOrientation,
    CTFontSymbolicTraits, kCTFontVariationAttribute, kCTFontVariationAxisDefaultValueKey, kCTFontVariationAxisIdentifierKey,
};

/// Core Text places a letter to a quarter of a pixel, so four pictures of
/// each are all there are.
pub const STEPS: f32 = 4.0;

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

struct Face {
    /// Whose it is, to let go of it with the font.
    font: Weak<Font>,
    descriptor: CFRetained<CTFontDescriptor>,
    lean: CGAffineTransform,
    sizes: HashMap<u32, CFRetained<CTFont>>,
}

impl Fonts {
    /// Draws one glyph `step` quarters of a pixel right of a whole one.
    /// `None` where it leaves no mark, as a space.
    pub fn draw(&mut self, font: &Arc<Font>, size: f32, glyph: u32, step: u8) -> Option<Letter> {
        let sized = self.sized(font, size)?;
        letter(&sized, glyph as u16, f64::from(step) / f64::from(STEPS))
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
    fn open(font: &Arc<Font>) -> Option<Self> {
        let bytes = (*font.file).as_ref();
        let data = unsafe { CFData::new(None, bytes.as_ptr(), bytes.len().try_into().ok()?) }?;
        let found = unsafe { CTFontManagerCreateFontDescriptorsFromData(&data) };
        let found: &CFArray<CTFontDescriptor> = unsafe { found.cast_unchecked() };
        let mut descriptor = found.get(font.face as usize).or_else(|| found.get(0))?;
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

fn letter(font: &CTFont, glyph: u16, along: CGFloat) -> Option<Letter> {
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
    let each = if colour { 4 } else { 1 };
    let mut pixels = vec![0; width * height * each];
    let space = colour.then(|| unsafe { CGColorSpace::with_name(Some(kCGColorSpaceSRGB)) }).flatten();
    let info = if colour {
        CGImageAlphaInfo::PremultipliedLast
    } else {
        CGImageAlphaInfo::Only
    };
    let context = unsafe {
        CGBitmapContextCreate(
            pixels.as_mut_ptr().cast(),
            width,
            height,
            8,
            width * each,
            space.as_deref(),
            info.0,
        )
    }?;
    let context = Some(&*context);
    CGContext::set_allows_font_subpixel_positioning(context, true);
    CGContext::set_should_subpixel_position_fonts(context, true);
    CGContext::set_allows_font_subpixel_quantization(context, false);
    CGContext::set_should_subpixel_quantize_fonts(context, false);
    let at = CGPoint::new(along - left, -low);
    unsafe { font.draw_glyphs(glyphs, NonNull::from(&at), 1, context?) };
    Some(Letter {
        pixels,
        width,
        height,
        left: left as i32,
        top: -(high as i32),
        colour,
    })
}
