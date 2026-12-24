//! What stands in a view: a surface for each layer painted, and a native view
//! of the app's between two of them.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gui::geom::{Rect, Round};
use gui::paint::{Frame, Layer, PagePlace};
use gui_apple::{Gpu, Painted};
use objc2::rc::Retained;
use objc2::runtime::AnyClass;
use objc2::{
    ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::NSObjectProtocol;
use objc2_quartz_core::{CACornerMask, CAMetalLayer, CATransaction};
use objc2_ui_kit::{UIGestureRecognizer, UIPanGestureRecognizer, UIView};

/// The surfaces of one view, from the bottom up.
#[derive(Default)]
pub struct Stack {
    pieces: RefCell<Vec<Piece>>,
    /// The app's own views, by the number the page has a place for each under.
    hosted: RefCell<HashMap<u64, Retained<UIView>>>,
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
                    metal.setFrame(on.bounds());
                    whole &= surface.ivars().show(&metal, frame, at, gpu, scale, true);
                }
                (Piece::Hosted(number, clip), Layer::Page(place)) => {
                    let view = self.hosted.borrow().get(number).cloned();
                    if let Some(view) = view {
                        clip.place(&view, place, scale);
                    }
                }
                (Piece::Hosted(..), Layer::Paint(_)) => {}
            }
        }
        self.pieces.replace(pieces);
        CATransaction::commit();
        whole
    }

    pub fn host(&self, number: u64, view: Retained<UIView>) {
        self.hosted.borrow_mut().insert(number, view);
    }

    pub fn unhost(&self, number: u64) {
        let gone = self.hosted.borrow_mut().remove(&number);
        if let Some(gone) = gone {
            gone.removeFromSuperview();
        }
    }

    pub fn hosted(&self, number: u64) -> Option<Retained<UIView>> {
        self.hosted.borrow().get(&number).cloned()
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
            Layer::Page(place) => {
                let kept = old.iter().find_map(|it| match it {
                    Piece::Hosted(number, clip) if *number == place.page => Some(clip.clone()),
                    _ => None,
                });
                Piece::Hosted(place.page, kept.unwrap_or_else(|| Clip::new(on)))
            }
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

    /// The view a native one stands in.
    pub fn clip(&self, wanted: u64) -> Option<Retained<Clip>> {
        self.pieces.borrow().iter().find_map(|it| match it {
            Piece::Hosted(number, clip) if *number == wanted => Some(clip.clone()),
            _ => None,
        })
    }

    pub fn clips(&self) -> Vec<Retained<Clip>> {
        let pieces = self.pieces.borrow();
        let clips = pieces.iter().filter_map(|it| match it {
            Piece::Hosted(_, clip) => Some(clip.clone()),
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
    pub struct Clip;

    impl Clip {
        // A drag to the side may be the swipe that goes back.
        #[unsafe(method(gestureRecognizerShouldBegin:))]
        fn gesture_should_begin(&self, gesture: &UIGestureRecognizer) -> bool {
            let pan = gesture.downcast_ref::<UIPanGestureRecognizer>();
            pan.is_none_or(|pan| {
                let by = pan.velocityInView(Some(self));
                by.y.abs() > by.x.abs()
            })
        }
    }

    unsafe impl NSObjectProtocol for Clip {}
);

impl Clip {
    /// `on` is told of a drag on the native view that it has no use for: its
    /// own gestures come first, and one with nothing to scroll has none.
    fn new(on: &UIView) -> Retained<Self> {
        let made = Self::alloc(on.mtm()).set_ivars(());
        let made: Retained<Self> = unsafe { msg_send![super(made), initWithFrame: CGRect::ZERO] };
        made.setClipsToBounds(true);
        let pan = UIPanGestureRecognizer::new(on.mtm());
        // SAFETY: a recognizer holds its target weakly, and `on` has the method.
        unsafe { pan.addTarget_action(on, sel!(draggedOver:)) };
        pan.setMaximumNumberOfTouches(1);
        made.addGestureRecognizer(&pan);
        made
    }

    fn place(&self, hosted: &UIView, place: &PagePlace, scale: f64) {
        let Round { rect, radii } = place.clip;
        let clip = points(rect, scale);
        if self.frame() != clip {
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
        if hosted
            .superview()
            .is_none_or(|it| !std::ptr::eq::<UIView>(&*it, &**self))
        {
            for old in self.subviews() {
                old.removeFromSuperview();
            }
            // It is placed by its frame, like all else here.
            hosted.setTranslatesAutoresizingMaskIntoConstraints(true);
            self.addSubview(hosted);
        }
        let at = points(place.at, scale);
        let at = CGRect::new(
            CGPoint::new(at.origin.x - clip.origin.x, at.origin.y - clip.origin.y),
            at.size,
        );
        if hosted.frame() != at {
            hosted.setFrame(at);
        }
    }
}

/// From the view's pixels to its points.
pub fn points(rect: Rect, scale: f64) -> CGRect {
    let [x, y, width, height] =
        [rect.x, rect.y, rect.width, rect.height].map(|it| f64::from(it) / scale);
    CGRect::new(CGPoint::new(x, y), CGSize::new(width, height))
}
