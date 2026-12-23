//! A picture of one of the app's own windows, by the window server.

use std::sync::Arc;

use gui::geom::Point;
use gui::paint::{Data, Pixels};
use objc2::AnyThread as _;
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep};
use objc2_core_foundation::{CFRetained, CGRect};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGColorSpace, CGContext, CGImage, CGImageAlphaInfo, CGWindowImageOption,
    CGWindowListOption, kCGColorSpaceSRGB,
};
use objc2_foundation::{NSDictionary, NSPoint, NSSize};

use crate::window::Window;

impl Window {
    /// The window as the window server shows it, without its shadow.
    pub fn photograph(&self) -> Option<Photograph> {
        #[expect(
            deprecated,
            reason = "what replaced it asks the person's leave to record the screen, even for \
                      the process's own windows"
        )]
        let picture = objc2_core_graphics::CGWindowListCreateImage(
            CGRect::new(
                NSPoint::new(f64::INFINITY, f64::INFINITY),
                NSSize::new(0.0, 0.0),
            ),
            CGWindowListOption::OptionIncludingWindow,
            self.system().windowNumber() as u32,
            CGWindowImageOption::BoundsIgnoreFraming | CGWindowImageOption::BestResolution,
        );
        let picture = picture?;
        let (width, height) = (
            CGImage::width(Some(&picture)),
            CGImage::height(Some(&picture)),
        );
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
        let whole = CGRect::new(NSPoint::ZERO, NSSize::new(width as f64, height as f64));
        CGContext::draw_image(Some(&context), whole, Some(&picture));
        Some(Photograph {
            width,
            height,
            scale: width as f64 / self.system().frame().size.width,
            pixels,
            picture,
        })
    }
}

pub struct Photograph {
    pub width: usize,
    pub height: usize,
    /// How many of its pixels make a point: fewer than the window's own
    /// while the display sleeps.
    pub scale: f64,
    pixels: Vec<u8>,
    picture: CFRetained<CGImage>,
}

impl Photograph {
    /// The colour at a place in points: red, green, blue and alpha in sRGB.
    pub fn at(&self, at: Point) -> Option<[u8; 4]> {
        let [x, y] = [at.x, at.y].map(|it| (f64::from(it) * self.scale) as usize);
        let row = self.pixels.chunks_exact(self.width * 4).nth(y)?;
        row.as_chunks().0.get(x).copied()
    }

    pub fn png(&self) -> Vec<u8> {
        let picture = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), &self.picture);
        let png = unsafe {
            picture.representationUsingType_properties(
                NSBitmapImageFileType::PNG,
                &NSDictionary::new(),
            )
        };
        png.map(|it| it.to_vec()).unwrap_or_default()
    }

    /// To be drawn as it is.
    pub fn pixels(&self) -> Arc<Pixels> {
        let (width, height) = (self.width as u32, self.height as u32);
        Pixels::new(width, height, Data::Colour(self.pixels.clone()))
    }
}
