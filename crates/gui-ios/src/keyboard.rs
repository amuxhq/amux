//! How far the keyboard covers a view, at any moment of its coming and going.
//!
//! UIKit keeps a guide at the keyboard's top edge and moves whatever is tied
//! to it: in the keyboard's own animation as it comes and goes, and with the
//! finger while it is dragged away. A view nobody sees is tied to it here and
//! asked where it is. During an animation that is worked out for the moment
//! the frame will be seen, since what UIKit would say is where it was as the
//! last one was.

use std::cell::Cell;

use gui::window::Time;
use objc2::rc::Retained;
use objc2::{MainThreadMarker, Message as _, msg_send};
use objc2_core_foundation::CGPoint;
use objc2_foundation::{NSArray, NSString, NSValue};
use objc2_quartz_core::{
    CAAnimation, CABasicAnimation, CAMediaTiming as _, CAPropertyAnimation, CASpringAnimation,
};
use objc2_ui_kit::{NSLayoutConstraint, NSValueUIGeometryExtensions as _, UIView};

pub struct Keyboard {
    tied: Retained<UIView>,
    /// It has been over the view, and has not all gone since.
    here: Cell<bool>,
}

/// How far the keyboard covers a view, in points, and whether that goes on
/// changing by itself.
#[derive(Clone, Copy, Default)]
pub struct Covers {
    pub by: f64,
    pub moving: bool,
}

impl Keyboard {
    pub fn of(view: &UIView, mtm: MainThreadMarker) -> Self {
        let tied = UIView::new(mtm);
        tied.setHidden(true);
        tied.setTranslatesAutoresizingMaskIntoConstraints(false);
        view.addSubview(&tied);
        let guide = view.keyboardLayoutGuide();
        // With no keyboard it is then at the very bottom.
        guide.setUsesBottomSafeArea(false);
        let ties = [
            tied.topAnchor().constraintEqualToAnchor(&guide.topAnchor()),
            tied.leadingAnchor()
                .constraintEqualToAnchor(&view.leadingAnchor()),
            tied.widthAnchor().constraintEqualToConstant(1.0),
            tied.heightAnchor().constraintEqualToConstant(0.0),
        ];
        NSLayoutConstraint::activateConstraints(&NSArray::from_retained_slice(&ties), mtm);
        Self {
            tied,
            here: Cell::new(false),
        }
    }

    pub fn covers(&self, on: &UIView, now: Time) -> Covers {
        let layer = self.tied.layer();
        let mut top = layer.position().y;
        // With no keyboard the guide is at the bottom of the window, which a
        // sheet on its way in or out is partly below: nothing covers it there.
        let up = on.window().is_some_and(|window| {
            let all = on.convertRect_fromView(window.bounds(), Some(&window));
            top < all.origin.y + all.size.height - 0.5
        });
        let left = left_to_go(&layer, now);
        let moving = left.is_some();
        top += left.unwrap_or(0.0);
        self.here.set(up || self.here.get() && moving);
        if !self.here.get() {
            return Covers::default();
        }
        let by = (on.bounds().size.height - top).max(0.0);
        Covers { by, moving }
    }
}

/// How far down a layer still is from where it is to end up, at a moment, or
/// none where it is not on its way.
pub fn left_to_go(layer: &objc2_quartz_core::CALayer, now: Time) -> Option<f64> {
    let keys = layer.animationKeys();
    let moves = keys.iter().flatten();
    let moves = moves.filter_map(|key| animation(layer, &key));
    let now = layer.convertTime_fromLayer(now.as_secs_f64(), None);
    moves
        .map(|animation| still_to_go(&animation, now))
        .reduce(|a, b| a + b)
}

fn animation(
    layer: &objc2_quartz_core::CALayer,
    key: &NSString,
) -> Option<Retained<CABasicAnimation>> {
    // SAFETY: it is read and not changed.
    let found: Retained<CAAnimation> = unsafe { layer.animationForKey(key) }?;
    let moves = found.downcast_ref::<CAPropertyAnimation>()?;
    if moves.keyPath()?.to_string() != "position" || !moves.isAdditive() {
        return None;
    }
    Some(found.downcast_ref::<CABasicAnimation>()?.retain())
}

/// How far from its end an animation is at a moment. UIKit adds each to where
/// the view is to end up, so one begun while another runs joins it smoothly.
fn still_to_go(animation: &CABasicAnimation, now: f64) -> f64 {
    let place = |value: Option<Retained<objc2::runtime::AnyObject>>| {
        let value = value.and_then(|it| it.downcast::<NSValue>().ok());
        // SAFETY: a place is animated from and to places.
        value
            .map_or(CGPoint::ZERO, |it| unsafe { it.CGPointValue() })
            .y
    };
    let (from, to) = (place(animation.fromValue()), place(animation.toValue()));
    // Not yet given its beginning, it has not begun.
    let since = match animation.beginTime() {
        0.0 => 0.0,
        began => (now - began).max(0.0) * f64::from(animation.speed()),
    };
    let done = match animation.downcast_ref::<CASpringAnimation>() {
        Some(spring) => {
            let (mass, stiffness) = (spring.mass(), spring.stiffness());
            sprung(mass, stiffness, spring.damping(), since)
        }
        None => {
            let part = (since / animation.duration().max(f64::EPSILON)).min(1.0);
            eased(animation, part)
        }
    };
    from + (to - from) * done
}

/// How much of its way a spring let go at rest has gone after this long.
fn sprung(mass: f64, stiffness: f64, damping: f64, since: f64) -> f64 {
    let own = (stiffness / mass).sqrt();
    let slowed = damping / (2.0 * mass);
    let inside = slowed * slowed - own * own;
    let left = if inside > 1e-6 {
        // Too stiff to swing: two decays, the slower of which is what is seen.
        let apart = inside.sqrt();
        let (slow, fast) = (slowed - apart, slowed + apart);
        (fast * (-slow * since).exp() - slow * (-fast * since).exp()) / (fast - slow)
    } else if inside < -1e-6 {
        let swings = (-inside).sqrt();
        let at = swings * since;
        (-slowed * since).exp() * (at.cos() + slowed / swings * at.sin())
    } else {
        (-own * since).exp() * (1.0 + own * since)
    };
    1.0 - left
}

/// Along the curve an animation was given.
fn eased(animation: &CABasicAnimation, part: f64) -> f64 {
    let Some(curve) = animation.timingFunction() else {
        return part;
    };
    let mut ends = [[0.0_f32; 2]; 4];
    for (at, end) in ends.iter_mut().enumerate() {
        // SAFETY: room for the two numbers of each of its four points.
        let _: () =
            unsafe { msg_send![&*curve, getControlPointAtIndex: at, values: end.as_mut_ptr()] };
    }
    let along = |axis: usize, at: f64| {
        let [a, b, c, d] = ends.map(|end| f64::from(end[axis]));
        let rest = 1.0 - at;
        rest.powi(3) * a + 3.0 * rest * rest * at * b + 3.0 * rest * at * at * c + at.powi(3) * d
    };
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..24 {
        let middle = (low + high) / 2.0;
        match along(0, middle) < part {
            true => low = middle,
            false => high = middle,
        }
    }
    along(1, (low + high) / 2.0)
}
