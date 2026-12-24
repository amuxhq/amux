//! The system's pictures as the toolkit's.

use std::sync::Arc;

use gui::paint::{Data, Pixels};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGColorSpace, CGContext, CGImage, CGImageAlphaInfo, kCGColorSpaceSRGB,
};

/// A picture of the system's, to be drawn as it is.
pub fn pixels_of(picture: &CGImage) -> Option<Arc<Pixels>> {
    let (width, height) = (
        CGImage::width(Some(picture)),
        CGImage::height(Some(picture)),
    );
    let mut pixels = vec![0; width * height * 4];
    let space = unsafe { CGColorSpace::with_name(Some(kCGColorSpaceSRGB)) };
    // SAFETY: the room is as large as is said, and outlasts what is drawn.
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
    let whole = CGRect::new(CGPoint::ZERO, CGSize::new(width as f64, height as f64));
    CGContext::draw_image(Some(&context), whole, Some(picture));
    drop(context);
    let (width, height) = (width as u32, height as u32);
    Some(Pixels::new(width, height, Data::Colour(pixels)))
}
