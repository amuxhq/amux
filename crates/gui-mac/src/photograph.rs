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
        let pixels = pixels_of(&picture)?;
        Some(Photograph {
            scale: f64::from(pixels.width) / self.system().frame().size.width,
            pixels,
            picture,
        })
    }
}

/// A picture of the system's, to be drawn as it is.
pub(crate) fn pixels_of(picture: &CGImage) -> Option<Arc<Pixels>> {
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
    let whole = CGRect::new(NSPoint::ZERO, NSSize::new(width as f64, height as f64));
    CGContext::draw_image(Some(&context), whole, Some(picture));
    drop(context);
    let (width, height) = (width as u32, height as u32);
    Some(Pixels::new(width, height, Data::Colour(pixels)))
}

pub struct Photograph {
    /// How many of its pixels make a point: fewer than the window's own
    /// while the display sleeps.
    pub scale: f64,
    pixels: Arc<Pixels>,
    picture: CFRetained<CGImage>,
}

impl Photograph {
    /// The colour at a place in points: red, green, blue and alpha in sRGB.
    pub fn at(&self, at: Point) -> Option<[u8; 4]> {
        let [x, y] = [at.x, at.y].map(|it| (f64::from(it) * self.scale) as usize);
        let Data::Colour(colours) = &self.pixels.data else {
            return None;
        };
        let row = colours
            .chunks_exact(self.pixels.width as usize * 4)
            .nth(y)?;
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
        self.pixels.clone()
    }
}
