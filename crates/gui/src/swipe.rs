//! A row a finger pulls aside, and what can be done with it that shows then.

use std::time::Duration;

use crate::geom::{Point, Rect, Round, rect};
use crate::window::{Fingers, Time};

/// UIKit names no numbers for these. The row stays open where it was let go
/// past half of what is beside it; all the way is past the middle of the row,
/// and well past what is beside it.
const PAST: f32 = 40.0;
/// Until the first of them has the room of the others, all the way.
const GROWS: Duration = Duration::from_millis(150);
/// Material's `SwipeToDismissBox`: how far, or how fast, lets a row go.
const LETS_GO: f32 = 56.0;
const FAST: f32 = 125.0;
/// How fast it comes to where it stays, for each second, as a weight on a
/// spring that just does not swing, and when it is there.
const SPRINGS: f32 = 16.0;
const THERE: Duration = Duration::from_millis(450);

/// Which side something is on: before the row, where it goes to the right, or
/// after it.
const BEFORE: usize = 0;
const AFTER: usize = 1;

#[derive(Debug, Default)]
pub(crate) struct Swipe {
    /// How many of what is beside it is before it; the rest is after.
    pub before: usize,
    /// How far it stands to the right of its place.
    gone: f32,
    wide: f32,
    /// How wide what is on each side is.
    sides: [f32; 2],
    /// The first of a side can be done.
    can: [bool; 2],
    fingers: Fingers,
    now: Time,
    runs: Option<Run>,
    /// It is all the way since then, or no more.
    all: Option<(bool, Time)>,
}

#[derive(Clone, Copy, Debug)]
struct Run {
    since: Time,
    to: f32,
    /// How far from there it began, and how fast.
    from: f32,
    fast: f32,
    /// What is first on this side is done once it is there.
    does: Option<usize>,
}

impl Swipe {
    pub fn fit(&mut self, wide: f32, sides: [f32; 2], can: [bool; 2], fingers: Fingers) {
        (self.wide, self.sides, self.can, self.fingers) = (wide, sides, can, fingers);
        let [right, left] = self.ends();
        self.gone = self.gone.clamp(-left, right);
    }

    /// How far it goes to the right and to the left.
    fn ends(&self) -> [f32; 2] {
        self.sides
            .map(|side| if side > 0.0 { self.wide } else { 0.0 })
    }

    /// Whether a finger moves it to the right, and to the left.
    pub fn goes(&self) -> [bool; 2] {
        [
            self.sides[BEFORE] > 0.0 || self.gone < 0.0,
            self.sides[AFTER] > 0.0 || self.gone > 0.0,
        ]
    }

    pub fn takes(&self, by: Point) -> bool {
        by.x.abs() > by.y.abs() && self.goes()[usize::from(by.x < 0.0)]
    }

    pub fn is_aside(&self) -> bool {
        self.gone != 0.0
    }

    fn side(&self) -> usize {
        if self.gone > 0.0 { BEFORE } else { AFTER }
    }

    /// Far enough for the first to be done as it is let go.
    fn is_all(&self) -> bool {
        let side = self.side();
        let far = (self.wide / 2.0).max(self.sides[side] + PAST);
        self.fingers == Fingers::Apple && self.can[side] && self.gone.abs() > far.min(self.wide)
    }

    // Under a finger.

    pub fn take(&mut self) {
        self.runs = None;
    }

    /// Says whether it came to be all the way, or is no more: the hand is to
    /// feel that.
    pub fn drag(&mut self, by: f32) -> bool {
        let [right, left] = self.ends();
        self.gone = (self.gone + by).clamp(-left, right);
        let was = self.all.is_some_and(|it| it.0);
        let all = self.is_all();
        if was != all {
            self.all = Some((all, self.now));
        }
        was != all
    }

    /// Let go this fast. Says which side's first is to be done now.
    pub fn let_go(&mut self, fast: f32) -> Option<usize> {
        let side = self.side();
        let out = self.gone.signum() * fast;
        match self.fingers {
            Fingers::Apple if self.is_all() => {
                self.runs_to(0.0, 0.0, None);
                Some(side)
            }
            Fingers::Apple => {
                // Where it would have come to by itself.
                let gone = self.gone.abs() + out * 0.1;
                let stays = self.gone != 0.0 && gone > self.sides[side] / 2.0;
                let to = if stays { self.sides[side] } else { 0.0 };
                self.runs_to(self.gone.signum() * to, fast, None);
                None
            }
            Fingers::Android => {
                let goes = self.gone.abs() > LETS_GO && out > -FAST || out > FAST;
                match goes && self.can[side] && self.gone != 0.0 {
                    true => self.runs_to(self.gone.signum() * self.wide, fast, Some(side)),
                    false => self.runs_to(0.0, fast, None),
                }
                None
            }
        }
    }

    pub fn puts_back(&mut self) {
        // What is on its way to be done is done.
        if self.runs.is_none_or(|run| run.does.is_none()) {
            self.runs_to(0.0, 0.0, None);
        }
    }

    fn runs_to(&mut self, to: f32, fast: f32, does: Option<usize>) {
        self.runs = Some(Run {
            since: self.now,
            to,
            from: self.gone - to,
            fast,
            does,
        });
    }

    /// Goes on by itself. Says whether it does, and which side's first is to
    /// be done now that it is there.
    pub fn runs(&mut self, now: Time, still: bool) -> (bool, Option<usize>) {
        // Up to the last of it, which is after the time it takes.
        let grows = self.all.is_some_and(|it| self.now < it.1 + GROWS);
        self.now = self.now.max(now);
        let Some(run) = self.runs else {
            return (grows, None);
        };
        let gone = self.now.saturating_sub(run.since);
        if gone < THERE && !still {
            let past = gone.as_secs_f32();
            let on = run.from + (run.fast + SPRINGS * run.from) * past;
            let [right, left] = self.ends();
            self.gone = (run.to + on * (-SPRINGS * past).exp()).clamp(-left, right);
            return (true, None);
        }
        (self.gone, self.runs) = (run.to, None);
        if self.gone == 0.0 {
            self.all = None;
        }
        if run.does.is_some() {
            // It is there no more once that is done, or is wanted back.
            self.runs_to(0.0, 0.0, None);
        }
        (true, run.does)
    }

    pub fn wakes(&self) -> Option<Time> {
        let grows = self.all.is_some_and(|it| self.now < it.1 + GROWS);
        (self.runs.is_some() || grows).then_some(Time::ZERO)
    }

    /// Where the row is, and what is beside it that shows, by its number,
    /// with the room that has. Those on a side stand from the edge of the
    /// screen in and share what the row has left; Android has only the first,
    /// under the row.
    pub fn places(&self, at: Rect, widths: &[f32]) -> (Rect, Vec<(usize, Rect, Round)>) {
        let row = rect(at.x + self.gone, at.y, at.width, at.height);
        let reach = self.gone.abs();
        if reach == 0.0 {
            return (row, Vec::new());
        }
        let side = self.side();
        let from = if side == BEFORE { 0 } else { self.before };
        let widths = match side {
            BEFORE => &widths[..self.before],
            _ => &widths[self.before..],
        };
        // From here in, `far` from the edge.
        let stands = |far: f32, wide: f32| match side {
            BEFORE => rect(at.x + far, at.y, wide, at.height),
            _ => rect(at.right() - far - wide, at.y, wide, at.height),
        };
        let open = Round::from(stands(0.0, reach));
        if self.fingers == Fingers::Android {
            return (row, vec![(from, at, open)]);
        }
        let grown = self.all.map_or(0.0, |(all, since)| {
            let part = self.now.saturating_sub(since).as_secs_f32() / GROWS.as_secs_f32();
            let part = part.min(1.0);
            if all { part } else { 1.0 - part }
        });
        let sum: f32 = widths.iter().sum();
        let mut far = 0.0;
        let all = widths.iter().enumerate().map(|(at, wide)| {
            let share = reach * wide / sum.max(1.0);
            let wide = match at {
                0 => share + (reach - share) * grown,
                _ => share * (1.0 - grown),
            };
            far += wide;
            (from + at, stands(far - wide, wide), open)
        });
        (row, all.filter(|it| it.1.width > 0.0).collect())
    }
}
