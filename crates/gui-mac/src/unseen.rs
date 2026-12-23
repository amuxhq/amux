//! A real window past the edge of every display, drawn as the window in
//! front and photographed by the window server, for tests and for tools that
//! take pictures. It never takes the keyboard from whoever is at the Mac.

use std::rc::Rc;
use std::time::Duration;

use gui::geom::Point;
use gui::window::Content;
use objc2::rc::Retained;
use objc2::runtime::NSObjectProtocol;
use objc2::{AnyThread, MainThreadMarker, MainThreadOnly, define_class};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSBitmapImageFileType, NSBitmapImageRep, NSEvent,
    NSEventMask, NSScreen, NSView, NSWindow,
};
use objc2_core_foundation::{CFRetained, CGRect};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGColorSpace, CGContext, CGImage, CGImageAlphaInfo, CGWindowImageOption,
    CGWindowListOption, kCGColorSpaceSRGB,
};
use objc2_foundation::{
    NSActivityOptions, NSDate, NSDefaultRunLoopMode, NSDictionary, NSPoint, NSProcessInfo, NSRect,
    NSSize, ns_string,
};

use crate::app::{self, App};
use crate::window::{Opening, Panel, Window};

/// Starts the process as an app with nothing in the Dock, without running it:
/// [`turn`] does that a little at a time.
pub fn start(app: Rc<dyn App>) {
    let mtm = MainThreadMarker::new().expect("AppKit runs on the first thread");
    let application = app::prepare(app, mtm);
    application.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    application.finishLaunching();
    // macOS lets an app with nothing in sight sleep between its timers.
    let awake = NSProcessInfo::processInfo().beginActivityWithOptions_reason(
        NSActivityOptions::UserInitiated | NSActivityOptions::LatencyCritical,
        ns_string!("Drawing windows nobody sees"),
    );
    std::mem::forget(awake);
}

/// Runs the app for this long.
pub fn turn(time: Duration) {
    let mtm = MainThreadMarker::new().expect("AppKit runs on the first thread");
    let application = NSApplication::sharedApplication(mtm);
    let until = NSDate::dateWithTimeIntervalSinceNow(time.as_secs_f64());
    while until.timeIntervalSinceNow() > 0.0 {
        let event = application.nextEventMatchingMask_untilDate_inMode_dequeue(
            NSEventMask::Any,
            Some(&until),
            unsafe { NSDefaultRunLoopMode },
            true,
        );
        if let Some(event) = event {
            application.sendEvent(&event);
        }
    }
}

impl Window {
    /// Opens a window nobody sees.
    pub fn unseen(how: Opening, content: Rc<dyn Content>) -> Self {
        let mtm = MainThreadMarker::new().expect("windows are opened on the first thread");
        let window = Self::with(OffDisplay::alloc(mtm), how, content, true);
        window
            .system()
            .setFrameOrigin(NSPoint::new(-20000.0, -20000.0));
        window.system().orderBack(None);
        app::in_front(window.system());
        app::look_round();
        window
    }

    /// Gives it a size in points, as dragging its corner would.
    pub fn resize(&self, width: f64, height: f64) {
        self.system().setContentSize(NSSize::new(width, height));
    }

    /// Hands it an event as the system would.
    pub fn send(&self, event: &NSEvent) {
        self.system().sendEvent(event);
    }

    pub fn content_view(&self) -> Retained<NSView> {
        self.system().contentView().expect("made with one")
    }

    pub fn ns_window(&self) -> &NSWindow {
        self.system()
    }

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
}

define_class!(
    // The app drawing it is never in front, so AppKit would draw the window
    // as one in the background, with grey buttons. These are what it asks
    // before drawing one as active; the last three have no public name.
    #[unsafe(super(Panel, NSWindow))]
    #[thread_kind = MainThreadOnly]
    #[name = "AmuxUnseenWindow"]
    struct OffDisplay;

    impl OffDisplay {
        // AppKit otherwise pulls a titled window back onto a display.
        #[unsafe(method(constrainFrameRect:toScreen:))]
        fn constrain(&self, frame: NSRect, _: Option<&NSScreen>) -> NSRect {
            frame
        }

        #[unsafe(method(isKeyWindow))]
        fn is_key(&self) -> bool {
            true
        }

        #[unsafe(method(isMainWindow))]
        fn is_main(&self) -> bool {
            true
        }

        #[unsafe(method(hasKeyAppearance))]
        fn has_key_appearance(&self) -> bool {
            true
        }

        #[unsafe(method(_hasActiveAppearance))]
        fn has_active_appearance(&self) -> bool {
            true
        }

        #[unsafe(method(_hasActiveControls))]
        fn has_active_controls(&self) -> bool {
            true
        }
    }

    unsafe impl NSObjectProtocol for OffDisplay {}
);
