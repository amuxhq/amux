//! How what scrolls goes on by itself: the coast after a finger let it go,
//! and how it gives way past an end. All of it is a function of the time
//! passed in.
//!
//! Lengths are in one unit throughout, points or pixels, and a speed is so
//! many of them a second. Apple's curves scale with it; Android's coast is
//! told how many of them are a point.

use std::collections::VecDeque;
use std::f32::consts::E;
use std::time::Duration;

use crate::geom::{Point, point};
use crate::window::{Bounce, Fingers, Time};

/// How an end gives way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Bends {
    Mac,
    Windows,
    Apple,
    Android,
}

impl From<Bounce> for Bends {
    fn from(bounce: Bounce) -> Self {
        match bounce {
            Bounce::Long => Self::Mac,
            Bounce::Short => Self::Windows,
        }
    }
}

impl From<Fingers> for Bends {
    fn from(fingers: Fingers) -> Self {
        match fingers {
            Fingers::Apple => Self::Apple,
            Fingers::Android => Self::Android,
        }
    }
}

impl Bends {
    /// How much of a small pull shows, the most that ever does of a view this
    /// long, how quickly it comes back, for each second, and when it is back.
    ///
    /// UIScrollView's: a pull of x shows as (1 - 1/(0.55 x/d + 1)) d in a view
    /// d long, and what is let go comes back as a weight on a spring of
    /// stiffness 100 that just does not swing, so by 10 a second. Both are as
    /// measured by those who rebuilt it; UIKit does not document them.
    fn numbers(self, long: f32) -> ([f32; 3], Duration) {
        let long = long.max(1.0);
        match self {
            Self::Mac => ([0.55, long, 13.0], Duration::from_millis(700)),
            Self::Windows => ([0.3, long * 0.1, 22.0], Duration::from_millis(700)),
            Self::Apple => ([0.55, long, 10.0], Duration::from_millis(1000)),
            // What is stretched does not go by these, but by the spring in
            // [`Pull::drawn_out`], of which a thousandth is left by then. A
            // touch until then stops it, and so presses nothing.
            Self::Android => ([0.55, long, 10.0], Duration::from_millis(400)),
        }
    }
}

/// What gives way at its ends.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Room {
    pub long: f32,
    /// How far it follows the finger past its beginning before it does.
    pub free: f32,
}

impl From<f32> for Room {
    fn from(long: f32) -> Self {
        Self { long, free: 0.0 }
    }
}

/// How far past its end something has been pulled, and its way back.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Pull {
    /// How far the fingers have pulled.
    pub fingers: f32,
    /// When it was let go, from where and how fast. It stands until the
    /// reader scrolls anew: a coast can go on for longer than the bounce it
    /// began, and is not to begin another.
    pub back: Option<(Time, f32, f32)>,
}

impl Pull {
    /// How far everything is drawn from its place. On Android nothing moves:
    /// it [stretches](Self::stretch).
    pub fn shows(&self, now: Time, bends: Bends, room: impl Into<Room>) -> f32 {
        if bends == Bends::Android {
            return 0.0;
        }
        let Room { long, free } = room.into();
        let ([gives, most, stiff], lasts) = bends.numbers(long);
        let Some((since, from, fast)) = self.back else {
            let free = self.fingers.clamp(0.0, free);
            let more = self.fingers - free;
            let shows = most - most / (more.abs() * gives / most + 1.0);
            return free + shows.copysign(more);
        };
        let gone = now.saturating_sub(since);
        if gone > lasts {
            return 0.0;
        }
        // Pushed this fast it gets as far as `most`, and no further.
        let fastest = most * stiff * E;
        let gone = gone.as_secs_f32();
        let far = from + (fast.clamp(-fastest, fastest) + stiff * from) * gone;
        far * (-stiff * gone).exp()
    }

    /// Flung at its end, which it met some time before now: by so much less
    /// than the way it would have gone past it.
    pub fn flung(now: Time, past: f32, fast: f32) -> Self {
        let since = Duration::try_from_secs_f32((past / fast).abs()).unwrap_or_default();
        Self {
            fingers: 0.0,
            back: Some((now.saturating_sub(since), 0.0, fast)),
        }
    }

    /// Let go where it is, while it went so fast.
    pub fn let_go(&self, now: Time, fast: f32, bends: Bends, room: impl Into<Room>) -> Self {
        let from = match bends {
            Bends::Android => self.fingers,
            _ => self.shows(now, bends, room),
        };
        // An edge effect that is let go only comes back.
        let fast = if bends == Bends::Android { 0.0 } else { fast };
        Self {
            fingers: 0.0,
            back: Some((now, from, fast)),
        }
    }

    /// Taken again by the fingers, where it is.
    pub fn caught(&mut self, now: Time, bends: Bends, room: impl Into<Room>) {
        if self.back.is_none() {
            return;
        }
        let fingers = match bends {
            Bends::Android => self.drawn_out(now),
            _ => {
                let Room { long, free } = room.into();
                let ([gives, most, _], _) = bends.numbers(long);
                let shows = self.shows(now, bends, long);
                let free = shows.clamp(0.0, free);
                let more = shows - free;
                let left = (1.0 - more.abs() / most).max(0.01);
                free + ((1.0 / left - 1.0) * most / gives).copysign(more)
            }
        };
        *self = Self {
            fingers,
            back: None,
        };
    }

    pub fn is_back(&self, now: Time, bends: Bends) -> bool {
        let (_, lasts) = bends.numbers(1.0);
        self.back.is_none_or(|(since, ..)| now > since + lasts)
    }

    /// When and how fast what was let go past an end comes through it, where
    /// it was flung back hard enough.
    pub fn comes_through(&self, now: Time, bends: Bends) -> Option<(Time, f32)> {
        let (since, from, fast) = self.back.filter(|_| bends == Bends::Apple)?;
        let ([_, _, stiff], _) = bends.numbers(1.0);
        let on = fast + stiff * from;
        let after = -from / on;
        let through = from != 0.0 && after > 0.0 && after < 1.0;
        let at = since
            + Duration::try_from_secs_f32(after)
                .ok()
                .filter(|_| through)?;
        (at <= now).then(|| (at, on * (-stiff * after).exp()))
    }

    // Android's EdgeEffect.

    /// How far the pull counts as, once let go: a spring that swings a hair.
    fn drawn_out(&self, now: Time) -> f32 {
        /// EdgeEffect's NATURAL_FREQUENCY and DAMPING_RATIO.
        const OFTEN: f32 = 24.657;
        const DAMPS: f32 = 0.98;
        /// Its ON_ABSORB_VELOCITY_ADJUSTMENT.
        const ABSORBS: f32 = 13.0;
        let Some((since, from, fast)) = self.back else {
            return self.fingers;
        };
        let gone = now.saturating_sub(since).as_secs_f32();
        let swings = OFTEN * (1.0 - DAMPS * DAMPS).sqrt();
        let sine = (DAMPS * OFTEN * from + ABSORBS * fast) / swings;
        let (sin, cos) = (swings * gone).sin_cos();
        let far = (-DAMPS * OFTEN * gone).exp() * (from * cos + sine * sin);
        // It never pulls the other way.
        match far * (from + fast) > 0.0 {
            true => far,
            false => 0.0,
        }
    }

    /// How much longer a view so long is drawn, as a part of it: above zero
    /// it is stretched down from its top, and below, up from its bottom.
    pub fn stretch(&self, now: Time, bends: Bends, long: f32) -> f32 {
        /// EdgeEffect's LINEAR_STRETCH_INTENSITY and EXP_STRETCH_INTENSITY,
        /// and its SCROLL_DIST_AFFECTED_BY_EXP_STRETCH.
        const EVENLY: f32 = 0.016;
        const AT_FIRST: f32 = 0.016;
        const FIRST: f32 = 0.33;
        let rests = self.back.is_some() && self.is_back(now, bends);
        if bends != Bends::Android || rests {
            return 0.0;
        }
        let far = (self.drawn_out(now) / long.max(1.0)).clamp(-1.0, 1.0);
        let by = far.abs();
        (EVENLY * by + AT_FIRST * (1.0 - (-by * E / FIRST).exp())).copysign(far)
    }
}

/// Something let go while it moved.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Coast {
    since: Time,
    pub fast: f32,
    ways: Fingers,
    /// How many lengths a point is.
    scale: f32,
    /// How much of its speed Apple's loses, in a second.
    slows: f32,
    /// How far of its way it was, when it was last asked.
    gone: f32,
}

/// How slow a finger UIScrollView stops at once as it lifts, in points a second:
/// measured in the system's own lists, which stopped at 215 and went on from
/// 236. UIKit does not say.
const SLOWEST: f32 = 230.0;
/// UIScrollView.DecelerationRate.normal: what is left of a speed after a
/// millisecond.
const KEEPS: f32 = 0.998;
/// OverScroller's INFLEXION, and where its curve is pulled to.
const TURNS: f32 = 0.35;
const PULLS: [f32; 2] = [0.5 * TURNS, 1.0 - (1.0 - TURNS)];
/// ViewConfiguration's scroll friction, on the gravity of the Earth in inches
/// at 160 points to one, and OverScroller's own 0.84.
const FRICTION: f32 = 0.015 * 9.806_65 * 39.37 * 160.0 * 0.84;
/// ViewConfiguration's MINIMUM_FLING_VELOCITY and MAXIMUM_FLING_VELOCITY.
const FLINGS: [f32; 2] = [50.0, 8000.0];

impl Coast {
    /// None where it was too slow to go on by itself.
    pub fn new(since: Time, fast: f32, ways: Fingers, scale: f32) -> Option<Self> {
        let points = fast / scale;
        let fast = match ways {
            Fingers::Apple if points.abs() < SLOWEST => 0.0,
            Fingers::Apple => fast,
            Fingers::Android if points.abs() < FLINGS[0] => 0.0,
            Fingers::Android => points.clamp(-FLINGS[1], FLINGS[1]) * scale,
        };
        let coast = Self {
            since,
            fast,
            ways,
            scale,
            slows: -1000.0 * KEEPS.ln(),
            gone: 0.0,
        };
        (!coast.is_over(since)).then_some(coast)
    }

    /// How far Apple's goes in all.
    pub fn all(&self) -> f32 {
        self.fast / self.slows
    }

    /// Apple's, from as fast, but to stop after so much instead: what is left
    /// of the way is gone sooner or later. None where that would show.
    pub fn stops_after(self, far: f32) -> Option<Self> {
        let slows = self.fast / far;
        let shows = !(0.6..=1.6).contains(&(slows / self.slows));
        (!shows).then_some(Self { slows, ..self })
    }

    /// How long Android's takes, and how far it goes.
    fn way(&self) -> (f32, f32) {
        // OverScroller's DECELERATION_RATE.
        let rate = 0.78_f32.ln() / 0.9_f32.ln();
        let friction = FRICTION * self.scale;
        let hard = (TURNS * self.fast.abs() / friction).ln();
        let long = (hard / (rate - 1.0)).exp();
        let far = friction * (rate / (rate - 1.0) * hard).exp();
        (long, far.copysign(self.fast))
    }

    /// How far it has gone by now.
    fn far(&self, now: Time) -> f32 {
        let gone = now.saturating_sub(self.since).as_secs_f32();
        match self.ways {
            Fingers::Apple => self.all() * (1.0 - (-self.slows * gone).exp()),
            Fingers::Android => {
                let (long, far) = self.way();
                far * eased((gone / long).min(1.0))
            }
        }
    }

    /// How far it goes on from when this was last asked.
    pub fn goes_on(&mut self, now: Time) -> f32 {
        let far = self.far(now);
        far - std::mem::replace(&mut self.gone, far)
    }

    pub fn speed(&self, now: Time) -> f32 {
        let gone = now.saturating_sub(self.since).as_secs_f32();
        match self.ways {
            Fingers::Apple => self.fast * (-self.slows * gone).exp(),
            Fingers::Android => {
                /// A part of its way short enough to be straight.
                const STEP: f32 = 0.005;
                let (long, far) = self.way();
                let at = (gone / long).clamp(0.0, 1.0 - STEP);
                far * (eased(at + STEP) - eased(at)) / (STEP * long)
            }
        }
    }

    /// It has come to rest, or to where nobody would see it go on.
    pub fn is_over(&self, now: Time) -> bool {
        match self.ways {
            Fingers::Apple => self.speed(now).abs() / self.slows < 0.5 * self.scale,
            Fingers::Android => {
                let gone = now.saturating_sub(self.since).as_secs_f32();
                self.fast == 0.0 || gone >= self.way().0
            }
        }
    }
}

/// How much of Android's way is gone after so much of its time: OverScroller's
/// SPLINE_POSITION, of which it keeps a hundred places.
fn eased(time: f32) -> f32 {
    let curve = |at: f32, [first, second]: [f32; 2]| {
        let left = 1.0 - at;
        3.0 * at * left * (left * first + at * second) + at * at * at
    };
    let (mut from, mut to) = (0.0, 1.0);
    for _ in 0..20 {
        let middle = (from + to) / 2.0;
        match curve(middle, PULLS) < time {
            true => from = middle,
            false => to = middle,
        }
    }
    curve((from + to) / 2.0, [0.5, 1.0])
}

/// How much of the speed something still had when it was caught is added to a
/// new flick of it the same way: flicks one after another go faster and
/// faster on an iPhone. The curve is the one Flutter fitted to it
/// (BouncingScrollPhysics.carriedMomentum), in points a second.
///
/// Android's do not add up: what is caught is stopped there.
pub(crate) fn carries(ways: Fingers, caught: f32, flick: f32) -> f32 {
    let same = caught * flick > 0.0 && flick.abs() > caught.abs() * 0.5;
    match ways {
        Fingers::Apple if same => {
            let more = 0.000_816 * caught.abs().powf(1.967);
            more.min(40_000.0).copysign(caught)
        }
        Fingers::Apple | Fingers::Android => 0.0,
    }
}

/// Where a finger has been, to tell how fast it went as it let go.
#[derive(Clone, Debug, Default)]
pub(crate) struct Track(VecDeque<(Time, Point)>);

/// A finger still for so long before it lifts has stopped.
const STOPS: Duration = Duration::from_millis(40);
/// How far back Android's VelocityTracker looks.
const LOOKS_BACK: Duration = Duration::from_millis(100);
const KEPT: usize = 20;

impl Track {
    pub fn push(&mut self, when: Time, at: Point) {
        if let Some((last, place)) = self.0.back_mut()
            && *last >= when
        {
            *place = at;
            return;
        }
        // How fast it went before it rested is nothing to go on by, though it is
        // heard of once more as it lifts.
        if self.still(when) > STOPS {
            self.0.clear();
        }
        if self.0.len() == KEPT {
            self.0.pop_front();
        }
        self.0.push_back((when, at));
    }

    /// How long ago it last moved.
    pub fn still(&self, now: Time) -> Duration {
        let last = self.0.back();
        last.map_or(Duration::ZERO, |(when, _)| now.saturating_sub(*when))
    }

    pub fn speed(&self, up: Time, ways: Fingers) -> Point {
        if self.still(up) > STOPS {
            return Point::default();
        }
        match ways {
            Fingers::Apple => self.lately(),
            Fingers::Android => point(self.fitted(|at| at.x), self.fitted(|at| at.y)),
        }
    }

    /// As UIPanGestureRecognizer tells it, as near as Flutter found
    /// (IOSScrollViewFlingVelocityTracker): mostly from the last moves but
    /// two and one, since the very last is often of a finger already lifting.
    fn lately(&self) -> Point {
        let steps = self.0.iter().zip(self.0.iter().skip(1)).rev();
        let mut speed = Point::default();
        let mut whole = 0.0;
        for (((from, a), (to, b)), share) in steps.zip([0.05, 0.35, 0.6]) {
            let took = (*to - *from).as_secs_f32();
            speed = speed + (*b - *a) * (share / took);
            whole += share;
        }
        speed * if whole > 0.0 { 1.0 / whole } else { 0.0 }
    }

    /// As Android's VelocityTracker does (its LSQ2): how steep a parabola laid
    /// through the last tenth of a second is at its end.
    fn fitted(&self, of: fn(&Point) -> f32) -> f32 {
        let Some((last, _)) = self.0.back() else {
            return 0.0;
        };
        let near = self.0.iter().rev();
        let near = near.take_while(|(when, _)| *last - *when <= LOOKS_BACK);
        let near: Vec<[f32; 2]> = near
            .map(|(when, at)| [-(*last - *when).as_secs_f32(), of(at)])
            .collect();
        if near.len() < 3 {
            let Some([a, b]) = near.first_chunk() else {
                return 0.0;
            };
            return (a[1] - b[1]) / (a[0] - b[0]);
        }
        // y = a + bt + ctt, for the b that is least wrong.
        let count = near.len() as f32;
        let mean = |of: &dyn Fn(f32, f32) -> f32| {
            near.iter().map(|[t, y]| of(*t, *y)).sum::<f32>() / count
        };
        let (t, y, tt) = (mean(&|t, _| t), mean(&|_, y| y), mean(&|t, _| t * t));
        let with = |of: &dyn Fn(f32, f32) -> f32, a: f32, b: f32| mean(of) - a * b;
        let (s_tt, s_ty) = (with(&|t, _| t * t, t, t), with(&|t, y| t * y, t, y));
        let s_t2 = with(&|t, _| t * t * t, t, tt);
        let s_22 = with(&|t, _| t * t * t * t, tt, tt);
        let s_2y = with(&|t, y| t * t * y, tt, y);
        let whole = s_tt * s_22 - s_t2 * s_t2;
        match whole.abs() > f32::EPSILON * s_tt * s_22 {
            true => (s_ty * s_22 - s_2y * s_t2) / whole,
            false => s_ty / s_tt,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(ms: u64) -> Time {
        Duration::from_millis(ms)
    }

    fn near(is: f32, was: f32) {
        assert!(
            (is - was).abs() < was.abs() * 0.002 + 0.01,
            "{is}, not {was}"
        );
    }

    #[test]
    fn a_coast_goes_as_far_as_each_system_has_it() {
        // 1000 points a second, by the systems' own formulas.
        let mut apple = Coast::new(ms(0), 1000.0, Fingers::Apple, 1.0).unwrap();
        near(apple.goes_on(ms(1000)), 432.0);
        near(apple.speed(ms(1000)), 135.1);
        assert!(!apple.is_over(ms(3000)) && apple.is_over(ms(3500)));

        let mut android = Coast::new(ms(0), 1000.0, Fingers::Android, 1.0).unwrap();
        assert!(!android.is_over(ms(550)) && android.is_over(ms(556)));
        near(android.goes_on(ms(600)), 194.3);
        // As far in points on any screen.
        let mut dense = Coast::new(ms(0), 3000.0, Fingers::Android, 3.0).unwrap();
        near(dense.goes_on(ms(600)), 3.0 * 194.3);
        // It begins as fast as the finger went.
        near(android.speed(ms(0)) / 1000.0, 1.0);
    }

    #[test]
    fn what_is_too_slow_does_not_go_on() {
        assert!(Coast::new(ms(0), 229.0, Fingers::Apple, 1.0).is_none());
        assert!(Coast::new(ms(0), 500.0, Fingers::Apple, 3.0).is_none());
        assert!(Coast::new(ms(0), 49.0, Fingers::Android, 1.0).is_none());
        assert!(Coast::new(ms(0), 100.0, Fingers::Android, 3.0).is_none());
    }

    #[test]
    fn a_track_tells_the_speed_a_finger_went() {
        let mut track = Track::default();
        for at in 0..8 {
            track.push(ms(at * 8), point(0.0, at as f32 * 8.0));
        }
        for ways in [Fingers::Apple, Fingers::Android] {
            near(track.speed(ms(60), ways).y, 1000.0);
            assert_eq!(track.speed(ms(100), ways).y, 0.0, "it rested");
        }
        track.push(ms(256), point(0.0, 56.0));
        for ways in [Fingers::Apple, Fingers::Android] {
            assert_eq!(track.speed(ms(257), ways).y, 0.0, "and then lifted");
        }
        // Speeding up, a parabola's end is steeper than its middle.
        let mut track = Track::default();
        for at in 0..8 {
            let gone = at as f32 * 0.008;
            track.push(ms(at * 8), point(0.0, 10_000.0 * gone * gone));
        }
        near(
            track.speed(ms(56), Fingers::Android).y,
            2.0 * 10_000.0 * 0.056,
        );
    }

    #[test]
    fn what_can_be_read_again_gives_way_only_past_the_spinner() {
        let room = Room {
            long: 700.0,
            free: 60.0,
        };
        let shows = |fingers| {
            let pull = Pull {
                fingers,
                back: None,
            };
            pull.shows(ms(0), Bends::Apple, room)
        };
        assert_eq!(shows(50.0), 50.0);
        // As far as UIKit's own list went.
        assert!((shows(130.0) - 96.0).abs() < 1.5, "{}", shows(130.0));
        assert!((shows(190.0) - 124.0).abs() < 1.5, "{}", shows(190.0));
        assert!((shows(-70.0) + 36.5).abs() < 1.0, "only at its beginning");
        // Caught on its way back it is where the finger would have had it.
        let mut pull = Pull {
            fingers: 0.0,
            back: Some((ms(0), 96.0, 0.0)),
        };
        pull.caught(ms(0), Bends::Apple, room);
        assert!((pull.shows(ms(0), Bends::Apple, room) - 96.0).abs() < 0.1);
    }

    #[test]
    fn an_edge_effect_stretches_and_comes_back_without_going_past() {
        let pull = Pull {
            fingers: 300.0,
            back: None,
        };
        let stretch = |pull: &Pull, at| pull.stretch(ms(at), Bends::Android, 300.0);
        near(stretch(&pull, 0), 0.032);
        assert_eq!(pull.shows(ms(0), Bends::Android, 300.0), 0.0);
        let pull = pull.let_go(ms(0), 5000.0, Bends::Android, 300.0);
        let back: Vec<f32> = (0..60).map(|at| stretch(&pull, at * 16)).collect();
        assert!(back.is_sorted_by(|a, b| a >= b), "{back:?}");
        assert_eq!(back.last(), Some(&0.0));
        // Flung at its end it stretches, and that comes back too.
        let flung = Pull {
            fingers: 0.0,
            back: Some((ms(0), 0.0, -3000.0)),
        };
        assert!(stretch(&flung, 40) < -0.02);
        assert_eq!(stretch(&flung, 1001), 0.0);
    }
}
