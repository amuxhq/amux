//! What stands in a view: a surface for each layer painted, and a native view
//! of the app's between two of them.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gui::geom::{Rect, Round, rect};
use gui::paint::{Frame, Layer, PagePlace, Paint};
use gui_apple::{Gpu, Painted, Shows};
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyClass, AnyObject, ProtocolObject};
use objc2::{
    ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::NSObjectProtocol;
use objc2_quartz_core::{CACornerMask, CAMetalLayer, CATransaction};
use objc2_ui_kit::{
    UIGestureRecognizer, UIGestureRecognizerDelegate, UIPanGestureRecognizer, UIView,
};

/// The surfaces of one view, from the bottom up.
#[derive(Default)]
pub struct Stack {
    pieces: RefCell<Vec<Piece>>,
    /// Where the app's own views stand, by the number the page has a place for
    /// each under. The app puts its view in one.
    places: RefCell<HashMap<u64, Retained<Clip>>>,
}

#[derive(Clone)]
enum Piece {
    Paint(Retained<Surface>),
    Hosted(u64, Retained<Clip>),
}

impl Piece {
    fn view(&self) -> &UIView {
        match self {
            Self::Paint(view) => view,
            Self::Hosted(_, view) => view,
        }
    }
}

impl Stack {
    /// Puts a frame up in `on`, drawing again only the layers that differ
    /// from what they show, so that they and the native views move in one
    /// step. False when one could not be drawn for now.
    pub fn show(&self, frame: &Rc<Frame>, gpu: &Gpu, scale: f64, on: &UIView) -> bool {
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        let pieces = self.fit(frame, gpu, on);
        let mut whole = true;
        for (at, (piece, layer)) in pieces.iter().zip(&frame.layers).enumerate() {
            match (piece, layer) {
                (Piece::Paint(surface), _) => {
                    let metal = surface.metal();
                    let part = part_of(frame, at);
                    metal.setFrame(points(part, scale));
                    whole &=
                        surface
                            .ivars()
                            .show(&metal, Shows { frame, at, part }, gpu, scale, true);
                }
                (Piece::Hosted(_, clip), Layer::Page(place)) => clip.place(place, scale),
                (Piece::Hosted(..), Layer::Paint(_)) => {}
            }
        }
        self.pieces.replace(pieces);
        CATransaction::commit();
        whole
    }

    /// Where the view of this number stands, or is to stand once the page has
    /// room for it.
    pub fn place(&self, number: u64, on: &UIView) -> Retained<Clip> {
        let mut places = self.places.borrow_mut();
        places
            .entry(number)
            .or_insert_with(|| Clip::new(on))
            .clone()
    }

    pub fn unhost(&self, number: u64) {
        let gone = self.places.borrow_mut().remove(&number);
        if let Some(gone) = gone {
            gone.removeFromSuperview();
            for view in gone.subviews() {
                view.removeFromSuperview();
            }
        }
    }

    pub fn hosted(&self, number: u64) -> Option<Retained<UIView>> {
        self.places.borrow().get(&number)?.subviews().firstObject()
    }

    /// One piece for each layer, keeping those there are.
    fn fit(&self, frame: &Frame, gpu: &Gpu, on: &UIView) -> Vec<Piece> {
        let mtm = on.mtm();
        let old = self.pieces.take();
        let mut surfaces = old.iter().filter_map(|it| match it {
            Piece::Paint(surface) => Some(surface.clone()),
            Piece::Hosted(..) => None,
        });
        let mut piece = |layer: &Layer| match layer {
            Layer::Paint(_) => {
                let kept = surfaces.next();
                Piece::Paint(kept.unwrap_or_else(|| Surface::new(gpu, on.bounds(), mtm)))
            }
            Layer::Page(place) => Piece::Hosted(place.page, self.place(place.page, on)),
        };
        let pieces: Vec<_> = frame.layers.iter().map(&mut piece).collect();
        for gone in &old {
            if !pieces.iter().any(|it| std::ptr::eq(it.view(), gone.view())) {
                gone.view().removeFromSuperview();
            }
        }
        // Only when the order changed: a field taken out of its window loses
        // the keyboard.
        let same = old.len() == pieces.len()
            && old
                .iter()
                .zip(&pieces)
                .all(|(old, new)| std::ptr::eq(old.view(), new.view()));
        if !same {
            for (at, piece) in pieces.iter().enumerate() {
                on.insertSubview_atIndex(piece.view(), at as isize);
            }
        }
        pieces
    }

    /// What was drawn may be lost, so the next frame draws all of it.
    pub fn forget(&self) {
        for piece in &*self.pieces.borrow() {
            if let Piece::Paint(surface) = piece {
                surface.ivars().forget();
            }
        }
    }

    /// Gives up what was drawn, and the memory of it. The native views stay.
    pub fn let_go(&self) {
        self.pieces.borrow_mut().retain(|piece| match piece {
            Piece::Paint(surface) => {
                surface.removeFromSuperview();
                false
            }
            Piece::Hosted(..) => true,
        });
    }

    /// The view a native one stands in.
    pub fn clip(&self, wanted: u64) -> Option<Retained<Clip>> {
        self.pieces.borrow().iter().find_map(|it| match it {
            Piece::Hosted(number, clip) if *number == wanted => Some(clip.clone()),
            _ => None,
        })
    }

    pub fn clips(&self) -> Vec<(u64, Retained<Clip>)> {
        let pieces = self.pieces.borrow();
        let clips = pieces.iter().filter_map(|it| match it {
            Piece::Hosted(number, clip) => Some((*number, clip.clone())),
            Piece::Paint(_) => None,
        });
        clips.collect()
    }
}

define_class!(
    /// A view drawn with Metal, that no touch lands on.
    #[unsafe(super(UIView))]
    #[thread_kind = MainThreadOnly]
    #[name = "AmuxSurface"]
    #[ivars = Painted]
    pub struct Surface;

    impl Surface {
        #[unsafe(method(layerClass))]
        fn layer_class() -> &'static AnyClass {
            CAMetalLayer::class()
        }
    }

    unsafe impl NSObjectProtocol for Surface {}
);

impl Surface {
    fn new(gpu: &Gpu, frame: CGRect, mtm: MainThreadMarker) -> Retained<Self> {
        let made = Self::alloc(mtm).set_ivars(Painted::default());
        let made: Retained<Self> = unsafe { msg_send![super(made), initWithFrame: frame] };
        made.setUserInteractionEnabled(false);
        Painted::prepare(&made.metal(), gpu);
        made
    }

    fn metal(&self) -> Retained<CAMetalLayer> {
        let layer = self.layer().downcast::<CAMetalLayer>().ok();
        layer.expect("made with a Metal layer")
    }
}

define_class!(
    /// Shows the part of a native view that nothing cuts off.
    #[unsafe(super(UIView))]
    #[thread_kind = MainThreadOnly]
    #[name = "AmuxHostedClip"]
    #[ivars = RefCell<Option<Weak<AnyObject>>>]
    pub struct Clip;

    impl Clip {
        // VoiceOver goes on from here in what lists this one.
        #[unsafe(method_id(accessibilityContainer))]
        fn accessibility_container(&self) -> Option<Retained<AnyObject>> {
            let listed = self.ivars().borrow().as_ref().and_then(Weak::load);
            listed.or_else(|| Some(unsafe { self.superview() }?.into()))
        }

        // A drag to the side is left to the swipe that goes back, which UIKit
        // asks about here too.
        #[unsafe(method(gestureRecognizerShouldBegin:))]
        fn gesture_should_begin(&self, gesture: &UIGestureRecognizer) -> bool {
            let pan = gesture.downcast_ref::<UIPanGestureRecognizer>();
            let own = |pan: &&UIPanGestureRecognizer| {
                pan.view()
                    .is_some_and(|it| std::ptr::eq::<UIView>(&*it, &**self))
            };
            pan.filter(own).is_none_or(|pan| {
                let by = pan.velocityInView(Some(self));
                by.y.abs() > by.x.abs()
            })
        }
    }

    unsafe impl NSObjectProtocol for Clip {}

    unsafe impl UIGestureRecognizerDelegate for Clip {}
);

impl Clip {
    /// `on` is told of a drag on the native view that it has no use for: its
    /// own gestures come first, and one with nothing to scroll has none.
    fn new(on: &UIView) -> Retained<Self> {
        let made = Self::alloc(on.mtm()).set_ivars(RefCell::default());
        let made: Retained<Self> = unsafe { msg_send![super(made), initWithFrame: CGRect::ZERO] };
        made.setClipsToBounds(true);
        let pan = UIPanGestureRecognizer::new(on.mtm());
        // SAFETY: a recognizer holds its target weakly, and `on` has the method.
        unsafe { pan.addTarget_action(on, sel!(draggedOver:)) };
        pan.setMaximumNumberOfTouches(1);
        // UIKit would ask only the view the finger is on, inside the native
        // one. It is held weakly.
        pan.setDelegate(Some(ProtocolObject::from_ref(&*made)));
        made.addGestureRecognizer(&pan);
        made
    }

    /// What lists it for VoiceOver, where that is not the view it is in.
    pub fn listed_in(&self, container: Option<&AnyObject>) {
        self.ivars().replace(container.map(Weak::new));
    }

    fn place(&self, place: &PagePlace, scale: f64) {
        let Round { rect, radii } = place.clip;
        let clip = points(rect, scale);
        let moved = self.frame() != clip;
        if moved {
            self.setFrame(clip);
        }
        // Corners are rounded alike or not at all, which is all a layer can
        // do and all a place asks.
        let layer = self.layer();
        layer.setCornerRadius(f64::from(radii.into_iter().fold(0.0, f32::max)) / scale);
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
        let Some(hosted) = self.subviews().firstObject() else {
            return;
        };
        let at = points(place.at, scale);
        let at = CGRect::new(
            CGPoint::new(at.origin.x - clip.origin.x, at.origin.y - clip.origin.y),
            at.size,
        );
        if hosted.frame() != at {
            hosted.setFrame(at);
        }
        // What the app has stand beside it goes with it.
        if moved {
            hosted.setNeedsLayout();
        }
    }
}

/// What of the frame a layer is painted over: all of it for the lowest, and
/// for one over a native view a strip that holds what is on it, or the few
/// buttons beside a field would take the memory of whole screens.
fn part_of(frame: &Frame, at: usize) -> Rect {
    // A strip that moves or grows a little keeps the memory it has.
    const STEP: f32 = 64.0;
    let (width, height) = (frame.width as f32, frame.height as f32);
    let all = rect(0.0, 0.0, width, height);
    let Some(Layer::Paint(paints)) = frame.layers.get(at).filter(|_| at > 0) else {
        return all;
    };
    let breaths = frame.breaths.iter().filter(|it| it.layer == at);
    let reaches = paints
        .iter()
        .map(Paint::reach)
        .chain(breaths.map(|it| it.at));
    let ends = reaches.map(|it| it.both(all)).filter(|it| !it.is_empty());
    let ends = ends.map(|it| [it.y, it.bottom()]);
    let [top, bottom] = ends
        .reduce(|a, b| [a[0].min(b[0]), a[1].max(b[1])])
        .unwrap_or_default();
    let tall = (((bottom - top) / STEP).ceil().max(1.0) * STEP).min(height);
    rect(0.0, top.floor().min(height - tall), width, tall)
}

/// From the view's pixels to its points.
pub fn points(rect: Rect, scale: f64) -> CGRect {
    let [x, y, width, height] =
        [rect.x, rect.y, rect.width, rect.height].map(|it| f64::from(it) / scale);
    CGRect::new(CGPoint::new(x, y), CGSize::new(width, height))
}
