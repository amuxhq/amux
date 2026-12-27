//! What is scrolled sideways within its room: how far, and the thin bar that
//! shows while it moves.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use crate::brush::Brush;
use crate::coast::{Coast, Pull};
use crate::color::Shade;
use crate::geom::{Point, Rect, rect};
use crate::window::{Fingers, Time};

/// How long the bar shows after it moved.
const SHOWS: Duration = Duration::from_millis(900);

/// What something kept scrolls sideways within itself.
#[derive(Clone, Default)]
pub struct Aside(pub(crate) Rc<RefCell<Sideways>>);

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Sideways {
    gone: f32,
    /// How far it can go.
    most: f32,
    /// How wide its room is.
    wide: f32,
    moved: Option<Time>,
    now: Time,
    /// Whose finger last moved it.
    fingers: Fingers,
    pull: Pull,
    coast: Option<Coast>,
}

impl Sideways {
    /// On its start, or on its end wherever that turns out to be.
    pub fn opens(end: bool) -> Self {
        let gone = if end { f32::INFINITY } else { 0.0 };
        Self {
            gone,
            ..Self::default()
        }
    }

    /// How far to the left it is drawn from its start.
    pub fn gone(&self) -> f32 {
        self.gone - self.pull.shows(self.now, self.fingers.into(), self.wide)
    }

    /// How far it can go to the left and to the right.
    pub fn room(&self) -> [f32; 2] {
        [self.gone, self.most - self.gone]
    }

    /// Whether it has anywhere to go.
    pub fn moves(&self) -> bool {
        self.most > 0.0
    }

    /// Whether a move of the wheel or of fingers is for it: one that goes
    /// more down than sideways is for what is around it.
    pub fn takes(&self, by: Point) -> bool {
        self.moves() && by.x.abs() > by.y.abs()
    }

    /// Goes on to the right, and says whether that moved it.
    pub fn go(&mut self, by: f32) -> bool {
        (self.pull, self.coast) = (Pull::default(), None);
        let was = self.gone;
        self.goes(by);
        self.gone != was
    }

    /// Goes on by most of what shows, or back.
    pub fn turn_page(&mut self, back: bool) {
        let by = self.wide * 0.9;
        self.go(if back { -by } else { by });
    }

    /// The same, and how much of it was past an end.
    fn goes(&mut self, by: f32) -> f32 {
        let to = self.gone + by;
        let gone = to.clamp(0.0, self.most);
        if gone != self.gone {
            self.moved = Some(self.now);
        }
        self.gone = gone;
        to - gone
    }

    // Under a finger. What it does moves the content to the right where it is
    // above zero, as the finger goes.

    pub fn is_coasting(&self) -> bool {
        self.coast.is_some() || !self.pull.is_back(self.now, self.fingers.into())
    }

    /// A finger holds it, and stops it. Says how fast it went.
    pub fn take(&mut self, fingers: Fingers) -> f32 {
        let coast = self.coast.take();
        self.pull.caught(self.now, self.fingers.into(), self.wide);
        self.fingers = fingers;
        coast.map_or(0.0, |coast| coast.speed(self.now))
    }

    pub fn drag(&mut self, by: f32) {
        let mut by = by;
        if self.pull.fingers != 0.0 {
            // First back to the edge, then on from it.
            let left = self.pull.fingers + by;
            if left * self.pull.fingers > 0.0 {
                self.pull.fingers = left;
                return;
            }
            (self.pull.fingers, by) = (0.0, left);
        }
        let past = -self.goes(-by);
        // Android stretches what is past its end, and only up and down here.
        if self.fingers == Fingers::Apple {
            self.pull.fingers += past;
        }
    }

    pub fn let_go(&mut self, fast: f32, when: Time) {
        let bends = self.fingers.into();
        match self.pull.fingers == 0.0 {
            true => self.coast = Coast::new(when, fast, self.fingers, 1.0),
            false => self.pull = self.pull.let_go(when, fast, bends, self.wide),
        }
    }

    /// Goes on by itself, and says whether it does.
    pub fn runs(&mut self, now: Time) -> bool {
        let was = self.is_coasting();
        self.now = self.now.max(now);
        if let Some((when, fast)) = self.pull.comes_through(self.now, self.fingers.into()) {
            self.pull = Pull::default();
            self.coast = Coast::new(when, fast, self.fingers, 1.0);
        }
        if let Some(mut coast) = self.coast {
            let by = coast.goes_on(self.now);
            let past = -self.goes(-by);
            self.coast = (past == 0.0 && !coast.is_over(self.now)).then_some(coast);
            if past != 0.0 {
                self.pull = Pull::flung(self.now, past, coast.speed(self.now));
            }
        }
        was
    }

    /// How much wider than its room it is now. Says whether that moved it.
    pub fn fit(&mut self, most: f32, wide: f32) -> bool {
        self.wide = wide;
        self.most = most.max(0.0);
        let gone = self.gone.min(self.most);
        std::mem::replace(&mut self.gone, gone) != gone
    }

    /// What time it is. Says whether its bar went.
    pub fn pass(&mut self, now: Time) -> bool {
        self.now = now;
        self.moved.take_if(|at| *at + SHOWS <= now).is_some()
    }

    pub fn wakes(&self) -> Option<Time> {
        match self.is_coasting() {
            true => Some(Time::ZERO),
            false => self.moved.map(|at| at + SHOWS),
        }
    }

    /// The bar, along the bottom of its room.
    pub fn paint(&self, brush: &mut Brush, room: Rect, ink: Shade) {
        if self.moved.is_none() || self.most <= 0.0 {
            return;
        }
        let share = room.width / (room.width + self.most);
        let long = (room.width * share).max(24.0);
        let x = room.x + (room.width - long) * self.gone / self.most;
        brush.fill(rect(x, room.bottom() - 5.0, long, 4.0), [2.0; 4], ink);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::el::*;
    use crate::geom::point;
    use crate::tests::{AROUND, INK, say, theme};
    use crate::turns::{App, Turns};
    use crate::window::*;

    /// Three cells, each most of the width of the window, in what scrolls
    /// down.
    struct Made;

    impl App for Made {
        type Action = ();
        type Effect = ();

        fn step(&mut self, (): ()) -> Vec<()> {
            Vec::new()
        }

        fn screen(&self, _: &Around) -> El<()> {
            let cell = |said: &str| {
                let button = layers([]).height(10.0).name(format!("press {said}"));
                let button = button.press(Offer::Ready(()));
                column([say(said), button]).width(300.0)
            };
            let cells = row([cell("one"), cell("two"), cell("three")]);
            let all = column([
                say("above"),
                sideways("table", cells).name("table"),
                say("below"),
                layers([]).height(1000.0),
            ]);
            scroll("all", all.selects())
        }

        fn carry_out(&mut self, (): (), _: &dyn Window) {}
    }

    fn shown() -> Turns<Made> {
        let turns = Turns::new(Made, theme());
        turns.around(AROUND, Time::ZERO);
        turns
    }

    fn at(turns: &Turns<Made>, name: &str) -> Rect {
        turns.look(|_, ui| {
            let seen = ui.all_seen();
            let found = seen.iter().find(|it| it.name == name);
            found.unwrap_or_else(|| panic!("no {name:?}")).at
        })
    }

    fn scrolls(turns: &Turns<Made>, by: Point) {
        let scroll = Scroll {
            at: at(turns, "table").centre(),
            by,
            how: Scrolling::Wheel,
        };
        turns.input(Input::Scroll(scroll), Time::ZERO);
    }

    fn bars(turns: &Turns<Made>, now: Time) -> usize {
        use crate::paint::{Layer, What};
        let frame = turns.frame(now);
        let paints = frame.layers.iter().flat_map(|layer| match layer {
            Layer::Paint(paints) => &paints[..],
            Layer::Page(_) => &[],
        });
        let bar =
            |shape: &crate::paint::Shape| shape.fill[0] == INK.light && shape.at.rect.height == 4.0;
        paints
            .filter(|paint| matches!(&paint.what, What::Shape(shape) if bar(shape)))
            .count()
    }

    #[test]
    fn what_is_too_wide_goes_sideways_and_what_goes_down_is_for_the_rest() {
        let turns = shown();
        assert_eq!(at(&turns, "table").width, 400.0);
        assert_eq!(at(&turns, "one").x, 0.0);
        assert_eq!(bars(&turns, Time::ZERO), 0);
        scrolls(&turns, point(-120.0, 20.0));
        assert_eq!(at(&turns, "one").x, -120.0);
        assert_eq!(bars(&turns, Time::ZERO), 1);
        assert_eq!(bars(&turns, 2 * SHOWS), 0);
        scrolls(&turns, point(-9000.0, 0.0));
        assert_eq!(at(&turns, "three").x, 100.0, "as far as its end");
        let top = at(&turns, "above").y;
        scrolls(&turns, point(5.0, -30.0));
        assert_eq!(at(&turns, "three").x, 100.0);
        assert_eq!(at(&turns, "above").y, top - 30.0);
    }

    #[test]
    fn what_opens_on_its_end_goes_back_from_there() {
        let mut strip = Sideways::opens(true);
        strip.fit(200.0, 100.0);
        assert_eq!(strip.gone(), 200.0);
        strip.go(-50.0);
        strip.fit(200.0, 100.0);
        assert_eq!(strip.gone(), 150.0);
    }

    #[test]
    fn wide_enough_a_window_shows_all_of_it() {
        let turns = shown();
        scrolls(&turns, point(-9000.0, 0.0));
        let width = 1000;
        turns.around(Around { width, ..AROUND }, Time::ZERO);
        assert_eq!(at(&turns, "one").x, 0.0);
        scrolls(&turns, point(-50.0, 0.0));
        assert_eq!(at(&turns, "one").x, 0.0);
    }

    #[test]
    fn tab_and_a_drag_past_its_side_bring_what_is_out_of_sight() {
        let turns = shown();
        for _ in 0..3 {
            let press = KeyPress {
                key: Key::Tab,
                modifiers: Modifiers::default(),
                repeat: false,
            };
            turns.input(Input::Key(press), Time::ZERO);
        }
        assert_eq!(at(&turns, "press three").right(), 400.0);

        let turns = shown();
        let y = at(&turns, "one").centre().y;
        let press = Press {
            at: point(1.0, y),
            button: Button::Main,
            clicks: 1,
            modifiers: Modifiers::default(),
        };
        turns.input(Input::Down(press), Time::ZERO);
        turns.input(Input::Moved(point(430.0, y)), Time::ZERO);
        for frame in 1..600 {
            turns.frame(Duration::from_millis(8 * frame));
        }
        assert_eq!(at(&turns, "three").x, 100.0);
        let picked = turns.look(|_, ui| ui.picked_words());
        assert_eq!(picked.as_deref(), Some("one\ttwo\tthree"));
    }
}
