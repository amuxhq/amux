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
use objc2_foundation::{NSArray, NSNumber, NSString, NSValue};
use objc2_quartz_core::{
    CAAnimation, CABasicAnimation, CAKeyframeAnimation, CAMediaTiming as _, CAPropertyAnimation,
    CASpringAnimation, kCAFillModeBoth,
};
use objc2_ui_kit::{NSLayoutConstraint, NSValueUIGeometryExtensions as _, UIView};

pub struct Keyboard {
    tied: Retained<UIView>,
    /// It has been over the view, and has not all gone since.
    here: Cell<bool>,
    /// It was up for another page as this one came, and leaves with that.
    others: Cell<bool>,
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
            others: Cell::new(false),
        }
    }

    /// The view comes into a window. A keyboard that is up there belongs to the
    /// page that goes, and slides away with it: this one stands at once as it
    /// will without.
    pub fn enters(&self) {
        self.here.set(false);
        self.others.set(true);
    }

    /// How far it covers the view, `ours` where something in that has it.
    pub fn covers(&self, on: &UIView, ours: bool, now: Time) -> Covers {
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
        if self.others.get() && (ours || !up && !moving) {
            self.others.set(false);
        }
        if self.others.get() {
            return Covers::default();
        }
        self.here.set(up || self.here.get() && moving);
        if !self.here.get() {
            return Covers::default();
        }
        let by = (on.bounds().size.height - top).max(0.0);
        Covers { by, moving }
    }
}

/// How often the page's way beside the keyboard is worked out, in seconds.
const STEP: f64 = 1.0 / 120.0;
const EARLY: Time = Time::from_millis(50);

impl Keyboard {
    /// It is on its way up, by an animation that has begun: all of the way is
    /// known.
    pub fn is_rising(&self, now: Time) -> bool {
        let layer = self.tied.layer();
        let keys = layer.animationKeys();
        let moves = keys.iter().flatten();
        let mut moves = moves.filter_map(|key| animation(&layer, &key));
        left_to_go(&layer, now).is_some_and(|left| left > 0.0)
            && moves.all(|it| it.beginTime() != 0.0)
    }

    /// The way a page laid out for the moment `laid` has yet to go to stay on the
    /// keyboard: Core Animation takes it there, as it does the keyboard, for
    /// as long as no later frame of the page is up. The keyboard leaves `foot`
    /// uncovered before it is all gone.
    pub fn goes_on(
        &self,
        on: &UIView,
        foot: f64,
        laid: Time,
        now: Time,
    ) -> Option<Retained<CAAnimation>> {
        let layer = self.tied.layer();
        let tall = on.bounds().size.height;
        let place = layer.position().y;
        let covers = |at: Time| {
            let left = left_to_go(&layer, at);
            left.map(|left| (tall - place - left).max(foot))
        };
        let is = covers(laid)?;
        let ends = left_for(&layer, now)?;
        // This may be up some time before the moment it is laid out for.
        let from = now.saturating_sub(EARLY);
        let steps = ((ends + EARLY.as_secs_f64()) / STEP).ceil().max(1.0);
        let way = (0..=steps as u32).map(|step| {
            let at = from + Time::from_secs_f64(f64::from(step) * STEP);
            let goes = is - covers(at).unwrap_or((tall - place).max(foot));
            NSNumber::new_f64(goes)
        });
        let way: Vec<_> = way.collect();
        let path = NSString::from_str("position.y");
        let goes = CAKeyframeAnimation::animationWithKeyPath(Some(&path));
        // SAFETY: a place across one axis is animated by numbers.
        unsafe { goes.setValues(Some(&NSArray::from_retained_slice(&way).cast_unchecked())) };
        goes.setAdditive(true);
        goes.setDuration(steps * STEP);
        goes.setBeginTime(layer.convertTime_fromLayer(from.as_secs_f64(), None));
        // Until the next frame takes it away, however late that is.
        goes.setRemovedOnCompletion(false);
        goes.setFillMode(unsafe { kCAFillModeBoth });
        Some(Retained::into_super(Retained::into_super(goes)))
    }
}

/// How long a layer is still on its way, in seconds.
fn left_for(layer: &objc2_quartz_core::CALayer, now: Time) -> Option<f64> {
    let keys = layer.animationKeys();
    let moves = keys.iter().flatten();
    let moves = moves.filter_map(|key| animation(layer, &key));
    let now = layer.convertTime_fromLayer(now.as_secs_f64(), None);
    let ends = moves.map(|it| match it.beginTime() {
        0.0 => it.duration(),
        began => began + it.duration() - now,
    });
    ends.reduce(f64::max).filter(|left| *left > 0.0)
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
