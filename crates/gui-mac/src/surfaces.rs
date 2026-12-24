//! What stands in a window's view: a surface for each layer painted, and a
//! web page's view between two of them.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use gui::geom::{Rect, Round};
use gui::paint::{FAINTEST, Frame, Layer, PagePlace, Paint, Rgba};
use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSView, NSViewLayerContentsRedrawPolicy, NSWindowOrderingMode,
};
use objc2_core_graphics::{CGColorSpace, kCGColorSpaceSRGB};
use objc2_foundation::{NSArray, NSNumber, NSObjectProtocol, NSPoint, NSRect, NSSize, ns_string};
use objc2_metal::MTLPixelFormat;
use objc2_quartz_core::{
    CACornerMask, CACurrentMediaTime, CAFrameRateRange, CAKeyframeAnimation, CALayer,
    CAMediaTiming as _, CAMetalLayer, CATransaction, kCAGravityTopLeft,
};

use crate::metal::Gpu;
use crate::page;

/// The surfaces of one window, from the bottom up.
#[derive(Default)]
pub struct Stack {
    pieces: RefCell<Vec<Piece>>,
    /// The system is moving the window to or from full screen. What is shown
    /// as part of its changes to the window then never arrives, so until it
    /// is done frames go up on their own.
    pub moving: Cell<bool>,
}

#[derive(Clone)]
enum Piece {
    Paint(Retained<Surface>),
    Page(u64, Retained<Clip>),
}

impl Piece {
    fn view(&self) -> &NSView {
        match self {
            Self::Paint(view) => view,
            Self::Page(_, view) => view,
        }
    }
}

impl Stack {
    /// Puts a frame up in `on`, drawing again only the layers that differ
    /// from what they show. False when one could not be drawn for now.
    pub fn show(&self, frame: &Rc<Frame>, gpu: &Gpu, scale: f64, on: &NSView) -> bool {
        let mtm = on.mtm();
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        let pieces = self.fit(frame, gpu, on, mtm);
        let mut whole = true;
        for (at, (piece, layer)) in pieces.iter().zip(&frame.layers).enumerate() {
            match (piece, layer) {
                (Piece::Paint(surface), _) => {
                    let within = !self.moving.get();
                    surface.metal().setPresentsWithTransaction(within);
                    whole &= surface.show(frame, at, gpu, scale);
                    whole &= surface.breathe(frame, at, gpu, scale, within);
                }
                (Piece::Page(_, clip), Layer::Page(place)) => clip.place(place, scale),
                (Piece::Page(..), Layer::Paint(_)) => {}
            }
        }
        self.pieces.replace(pieces);
        CATransaction::commit();
        whole
    }

    /// One piece for each layer, keeping those there are.
    fn fit(&self, frame: &Frame, gpu: &Gpu, on: &NSView, mtm: MainThreadMarker) -> Vec<Piece> {
        let old = self.pieces.take();
        let mut surfaces = old.iter().filter_map(|it| match it {
            Piece::Paint(surface) => Some(surface.clone()),
            Piece::Page(..) => None,
        });
        let pieces: Vec<_> = frame
            .layers
            .iter()
            .map(|layer| match layer {
                Layer::Paint(_) => Piece::Paint(
                    surfaces
                        .next()
                        .unwrap_or_else(|| Surface::new(gpu, on.bounds(), mtm)),
                ),
                Layer::Page(place) => {
                    let kept = old.iter().find_map(|it| match it {
                        Piece::Page(page, clip) if *page == place.page => Some(clip.clone()),
                        _ => None,
                    });
                    Piece::Page(place.page, kept.unwrap_or_else(|| Clip::new(mtm)))
                }
            })
            .collect();
        for gone in &old {
            if !pieces.iter().any(|it| std::ptr::eq(it.view(), gone.view())) {
                gone.view().removeFromSuperview();
            }
        }
        // Only when the order changed: a page put back is a page laid out
        // again.
        let same = old.len() == pieces.len()
            && old
                .iter()
                .zip(&pieces)
                .all(|(old, new)| std::ptr::eq(old.view(), new.view()));
        if !same {
            for piece in &pieces {
                on.addSubview_positioned_relativeTo(
                    piece.view(),
                    NSWindowOrderingMode::Above,
                    None,
                );
            }
        }
        pieces
    }

    /// Lets go of all but what is on screen. Metal keeps two or three pictures
    /// of the whole window for as long as a layer may draw again, 17 MB each
    /// for a window of a common size, and gives up those of another size than
    /// the layer's. The next frame sets the size right again.
    pub fn let_go(&self) {
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        for piece in &*self.pieces.borrow() {
            if let Piece::Paint(surface) = piece {
                surface.metal().setDrawableSize(NSSize::new(1.0, 1.0));
            }
        }
        CATransaction::commit();
    }

    /// Which page a view is in.
    pub fn page_of(&self, view: &NSView) -> Option<u64> {
        self.pieces.borrow().iter().find_map(|it| match it {
            Piece::Page(page, clip) if view.isDescendantOf(clip) => Some(*page),
            _ => None,
        })
    }

    /// The view a page stands in.
    pub fn clip(&self, wanted: u64) -> Option<Retained<Clip>> {
        self.pieces.borrow().iter().find_map(|it| match it {
            Piece::Page(page, clip) if *page == wanted => Some(clip.clone()),
            _ => None,
        })
    }

    pub fn pages(&self) -> Vec<Retained<Clip>> {
        let pieces = self.pieces.borrow();
        let clips = pieces.iter().filter_map(|it| match it {
            Piece::Page(_, clip) => Some(clip.clone()),
            Piece::Paint(_) => None,
        });
        clips.collect()
    }
}

#[derive(Default)]
pub struct Drawn {
    /// The frame it last drew a layer of, and which.
    last: RefCell<Option<(Rc<Frame>, usize)>>,
    /// What breathes on it, each with what was drawn into it.
    breaths: RefCell<Vec<(Retained<CAMetalLayer>, Option<Paint>)>>,
}

define_class!(
    /// A view drawn with Metal, that no press lands on.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "AmuxSurface"]
    #[ivars = Drawn]
    pub struct Surface;

    impl Surface {
        #[unsafe(method_id(makeBackingLayer))]
        fn make_backing_layer(&self) -> Retained<CALayer> {
            Retained::into_super(CAMetalLayer::new())
        }

        #[unsafe(method_id(hitTest:))]
        fn hit_test(&self, _: NSPoint) -> Option<Retained<NSView>> {
            None
        }
    }

    unsafe impl NSObjectProtocol for Surface {}
);

impl Surface {
    fn new(gpu: &Gpu, frame: NSRect, mtm: MainThreadMarker) -> Retained<Self> {
        let made = Self::alloc(mtm).set_ivars(Drawn::default());
        let made: Retained<Self> = unsafe { msg_send![super(made), initWithFrame: frame] };
        made.setWantsLayer(true);
        made.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        made.setLayerContentsRedrawPolicy(NSViewLayerContentsRedrawPolicy::Never);
        let layer = made.metal();
        ready(&layer, gpu);
        // At its own size from the top left, should the window ever be a
        // step ahead of it, rather than stretched.
        layer.setContentsGravity(unsafe { kCAGravityTopLeft });
        made
    }

    fn metal(&self) -> Retained<CAMetalLayer> {
        let layer = self
            .layer()
            .and_then(|it| it.downcast::<CAMetalLayer>().ok());
        layer.expect("made with a Metal layer")
    }

    fn show(&self, frame: &Rc<Frame>, at: usize, gpu: &Gpu, scale: f64) -> bool {
        let ground = if at == 0 { frame.ground } else { Rgba::CLEAR };
        let same = self
            .ivars()
            .last
            .borrow()
            .as_ref()
            .is_some_and(|(last, was)| {
                (last.width, last.height) == (frame.width, frame.height)
                    && (if *was == 0 { last.ground } else { Rgba::CLEAR }) == ground
                    && last.layers.get(*was) == frame.layers.get(at)
            });
        if !same {
            let Some(Layer::Paint(paints)) = frame.layers.get(at) else {
                return true;
            };
            let layer = self.metal();
            layer.setContentsScale(scale);
            layer.setOpaque(ground.0[3] == 255);
            layer.setDrawableSize(NSSize::new(frame.width.into(), frame.height.into()));
            if !gpu.draw(&layer, ground, paints) {
                self.ivars().last.replace(None);
                return false;
            }
        }
        self.ivars().last.replace(Some((frame.clone(), at)));
        true
    }

    /// Puts what breathes on it in place, each in a layer of its own that Core
    /// Animation fades. One that only moved is not drawn again.
    fn breathe(&self, frame: &Frame, at: usize, gpu: &Gpu, scale: f64, within: bool) -> bool {
        let mut breaths = self.ivars().breaths.borrow_mut();
        let (mut many, mut whole) = (0, true);
        for breath in frame.breaths.iter().filter(|it| it.layer == at) {
            if breaths.len() == many {
                let layer = CAMetalLayer::new();
                ready(&layer, gpu);
                layer.setOpaque(false);
                self.metal().addSublayer(&layer);
                breaths.push((layer, None));
            }
            let (layer, drawn) = &mut breaths[many];
            many += 1;
            let Rect { width, height, .. } = breath.at;
            // A layer counts from the bottom.
            let y = frame.height as f32 - breath.at.bottom();
            layer.setFrame(points(Rect { y, ..breath.at }, scale));
            layer.setContentsScale(scale);
            fade(layer, breath.over);
            if drawn.as_ref() != Some(&breath.paint) {
                layer.setPresentsWithTransaction(within);
                layer.setDrawableSize(NSSize::new(width.into(), height.into()));
                let drew = gpu.draw(layer, Rgba::CLEAR, std::slice::from_ref(&breath.paint));
                *drawn = drew.then(|| breath.paint.clone());
                whole &= drew;
            }
        }
        for (gone, _) in breaths.drain(many..) {
            gone.removeFromSuperlayer();
        }
        whole
    }
}

fn ready(layer: &CAMetalLayer, gpu: &Gpu) {
    layer.setDevice(Some(&gpu.device));
    layer.setPixelFormat(MTLPixelFormat::BGRA8Unorm);
    let space = unsafe { CGColorSpace::with_name(Some(kCGColorSpaceSRGB)) };
    layer.setColorspace(space.as_deref());
}

/// Has a layer breathe in this time, unless it does.
fn fade(layer: &CALayer, over: Duration) {
    const STEPS: u8 = 16;
    let (key, over) = (ns_string!("breath"), over.as_secs_f64());
    // SAFETY: only its length is read.
    let was = unsafe { layer.animationForKey(key) };
    if was.is_some_and(|it| it.duration() == over) {
        return;
    }
    let strong = |step: u8| {
        let wave = (f32::from(step) / f32::from(STEPS) * std::f32::consts::TAU).cos();
        NSNumber::new_f32(FAINTEST + (1.0 - FAINTEST) * (0.5 + 0.5 * wave))
    };
    let steps: Vec<_> = (0..=STEPS).map(strong).collect();
    let breath = CAKeyframeAnimation::animationWithKeyPath(Some(ns_string!("opacity")));
    unsafe { breath.setValues(Some(NSArray::from_retained_slice(&steps).cast_unchecked())) };
    breath.setDuration(over);
    breath.setRepeatCount(f32::INFINITY);
    // As if all had begun when the Mac did, so they are level.
    let now = CACurrentMediaTime();
    breath.setBeginTime(now - now % over);
    // More often than this nobody sees on something so small and slow.
    breath.setPreferredFrameRateRange(CAFrameRateRange {
        minimum: 10.0,
        maximum: 30.0,
        preferred: 15.0,
    });
    layer.addAnimation_forKey(&breath, Some(key));
}

define_class!(
    /// Shows the part of a page's view that nothing cuts off.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "AmuxPageClip"]
    pub struct Clip;

    impl Clip {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }
    }

    unsafe impl NSObjectProtocol for Clip {}
);

impl Clip {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let made = Self::alloc(mtm).set_ivars(());
        let made: Retained<Self> = unsafe { msg_send![super(made), initWithFrame: NSRect::ZERO] };
        made.setWantsLayer(true);
        made.setClipsToBounds(true);
        made
    }

    fn place(&self, place: &PagePlace, scale: f64) {
        let Round { rect, radii } = place.clip;
        self.setFrame(points(rect, scale));
        if let Some(layer) = self.layer() {
            // Corners are rounded alike or not at all, which is all a layer
            // can do and all a page's place asks.
            let round = radii.iter().copied().fold(0.0, f32::max);
            layer.setCornerRadius(f64::from(round) / scale);
            let mut corners = CACornerMask::empty();
            for (radius, corner) in radii.iter().zip([
                CACornerMask::LayerMinXMinYCorner,
                CACornerMask::LayerMaxXMinYCorner,
                CACornerMask::LayerMaxXMaxYCorner,
                CACornerMask::LayerMinXMaxYCorner,
            ]) {
                corners.set(corner, *radius > 0.0);
            }
            layer.setMaskedCorners(corners);
            layer.setMasksToBounds(true);
        }
        let Some(web) = page::view(place.page) else {
            return;
        };
        if unsafe { web.superview() }.is_none_or(|it| !std::ptr::eq::<NSView>(&*it, &**self)) {
            // Where WebKit hands the keyboard to when Tab goes past the
            // page's last control, or back past its first.
            for old in self.subviews() {
                old.removeFromSuperview();
            }
            let [before, after] = [true, false].map(|back| Edge::new(place.page, back, self.mtm()));
            self.addSubview(&before);
            self.addSubview(&web);
            self.addSubview(&after);
            unsafe {
                before.setNextKeyView(Some(&web));
                web.setNextKeyView(Some(&after));
            }
        }
        let at = points(place.at, scale);
        let start = self.frame().origin;
        let at = NSRect::new(
            NSPoint::new(at.origin.x - start.x, at.origin.y - start.y),
            at.size,
        );
        if web.frame() != at {
            web.setFrame(at);
        }
    }
}

define_class!(
    /// The stop before or after a page on the way round its window by Tab.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "AmuxPageEdge"]
    #[ivars = (u64, bool)]
    pub struct Edge;

    impl Edge {
        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }
    }

    unsafe impl NSObjectProtocol for Edge {}
);

impl Edge {
    fn new(page: u64, back: bool, mtm: MainThreadMarker) -> Retained<Self> {
        let made = Self::alloc(mtm).set_ivars((page, back));
        unsafe { msg_send![super(made), initWithFrame: NSRect::ZERO] }
    }

    /// Which page was left, and whether backwards.
    pub fn left(&self) -> (u64, bool) {
        *self.ivars()
    }
}

/// From the window's pixels to its points.
pub fn points(rect: Rect, scale: f64) -> NSRect {
    let [x, y, width, height] =
        [rect.x, rect.y, rect.width, rect.height].map(|it| f64::from(it) / scale);
    NSRect::new(NSPoint::new(x, y), NSSize::new(width, height))
}
