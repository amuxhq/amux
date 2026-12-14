//! Runs an app's core in a test, as the person using it and the platform
//! under it would.
//!
//! [`TestApp`] holds a core, a clock only the test moves, and a copy of the
//! screen kept level by what the core hands over, as a native app keeps
//! one: what a test reads is what a person would see. After every step the
//! copy is compared with a screen built from nothing, and the app's own
//! always-true rules are checked.
//!
//! On its own a test app has no daemon: what the core asks for is parked
//! where the test can see it. `app-world` carries it to a real one.

mod kept;
mod story;

use std::cell::{OnceCell, RefCell};
use std::fmt::Debug;
use std::rc::Rc;

use app_core::kit::{
    App, Control, Effect, Handed, HostNews, Input, Ms, Offer, Output, Seed, without_memos,
};
use kept::Kept;
pub use story::{Story, Who};

/// Where a test's clock starts.
pub const START: Ms = 1_700_000_000_000;

/// An app, held by the test that uses it and, in a world, by the world that
/// answers it.
pub struct TestApp<A: App> {
    inside: Rc<RefCell<Inside<A>>>,
    /// The screens and calls read since this was last used, so what a test
    /// reads stays as it was read while a world steps the app.
    screens: Kept<A::Screen>,
    calls: Kept<Vec<Output>>,
}

struct Inside<A: App> {
    /// What the story calls it, when it is one of several.
    name: String,
    /// Whether a world carries its calls and moves its clock.
    carried: bool,
    core: A,
    now: Ms,
    copy: Option<Rc<A::Screen>>,
    /// What the core asked for and nobody has carried yet.
    asked: Rc<Vec<Output>>,
    effects: Vec<Effect>,
    wake: Option<Ms>,
    story: Story,
}

impl<A: App> TestApp<A>
where
    A::Screen: Handed + Debug,
    A::Intent: Debug + Clone + 'static,
{
    /// An app with no daemon to talk to.
    pub fn bare(config: A::Config) -> Self {
        Self::seeded([7; 32], config)
    }

    pub fn seeded(seed: Seed, config: A::Config) -> Self {
        Self::start(seed, config, START, Story::default(), None)
    }

    /// An app a world carries, called `name` in the story they share.
    pub fn carried(seed: Seed, config: A::Config, now: Ms, story: Story, name: &str) -> Self {
        Self::start(seed, config, now, story, Some(name))
    }

    fn start(seed: Seed, config: A::Config, now: Ms, story: Story, name: Option<&str>) -> Self {
        let mut app = Self {
            inside: Rc::new(RefCell::new(Inside {
                name: name.map_or_else(String::new, |name| format!("{name}: ")),
                carried: name.is_some(),
                core: A::new(seed, config),
                now,
                copy: None,
                asked: Rc::default(),
                effects: Vec::new(),
                wake: None,
                story,
            })),
            screens: Kept::default(),
            calls: Kept::default(),
        };
        app.step(Input::Start);
        app
    }

    /// Another hold on the same app.
    pub fn handle(&self) -> Self {
        Self {
            inside: self.inside.clone(),
            screens: Kept::default(),
            calls: Kept::default(),
        }
    }

    pub fn is(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.inside, &other.inside)
    }

    /// The app, what was read of it let go.
    fn inside(&mut self) -> std::cell::RefMut<'_, Inside<A>> {
        self.screens = Kept::default();
        self.calls = Kept::default();
        self.inside.borrow_mut()
    }

    pub fn now(&self) -> Ms {
        self.inside.borrow().now
    }

    /// Steps the core, brings the copy of the screen level, and checks what
    /// always holds.
    pub fn step(&mut self, input: Input<A::Intent>) -> &mut Self {
        self.inside().step(input);
        self
    }

    /// The person does something the screen offers.
    pub fn press<W: Debug>(&mut self, offer: &Offer<A::Intent, W>) -> &mut Self {
        match offer {
            Offer::Ready(act) => self.step(Input::Intent(act.clone())),
            Offer::Hidden => panic!("it is not on screen"),
            Offer::Disabled(why) => panic!("it is disabled: {why:?}"),
        }
    }

    pub fn press_control<W: Debug>(&mut self, control: &Control<A::Intent, W>) -> &mut Self {
        self.press(&control.offer)
    }

    /// Does something the screen may no longer offer, on purpose: a press
    /// that was on its way as the screen changed.
    pub fn press_stale(&mut self, act: A::Intent) -> &mut Self {
        self.step(Input::Intent(act))
    }

    pub fn host(&mut self, news: HostNews) -> &mut Self {
        self.step(Input::Host(news))
    }

    /// When the app next wants to run by the clock.
    pub fn wakes_at(&self) -> Option<Ms> {
        self.inside.borrow().wake
    }

    /// Runs the app if its time has come.
    pub fn due(&mut self) -> bool {
        let mut inside = self.inside();
        let due = inside.wake.is_some_and(|at| at <= inside.now);
        if due {
            inside.wake = None;
            inside.step(Input::Due);
        }
        due
    }

    /// Moves the clock without running anything.
    pub fn set_now(&mut self, now: Ms) {
        let mut inside = self.inside();
        inside.now = inside.now.max(now);
    }

    /// Passes time, stopping at each moment the app asked for.
    pub fn advance(&mut self, ms: Ms) -> &mut Self {
        assert!(
            !self.inside.borrow().carried,
            "an app in a world has the world's clock: pass time with World::advance"
        );
        let until = self.now() + ms;
        while let Some(at) = self.wakes_at().filter(|at| *at <= until) {
            self.set_now(at);
            self.due();
        }
        self.set_now(until);
        self
    }

    /// Throws the native copy of the screen away and builds it again, as a
    /// window closed and opened does. Nothing is done twice for it.
    pub fn remount(&mut self) -> &mut Self {
        let mut inside = self.inside();
        let whole = inside.core.screen().since(None);
        inside.copy = A::Screen::apply(None, whole).map(Rc::new);
        drop(inside);
        self
    }

    /// What a native app shows now.
    pub fn screen(&self) -> &A::Screen {
        let inside = self.inside.borrow();
        let copy = inside.copy.as_ref().expect("a started app has a screen");
        self.screens.keep(copy)
    }

    /// What the app asked of the platform since this was last read.
    pub fn effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.inside().effects)
    }

    /// The calls nobody has carried yet, oldest first.
    pub fn asked(&self) -> &[Output] {
        self.calls.keep(&self.inside.borrow().asked)
    }

    /// Takes them, to carry.
    pub fn take_asked(&mut self) -> Vec<Output> {
        Rc::unwrap_or_clone(std::mem::take(&mut self.inside().asked))
    }
}

impl<A: App> Inside<A>
where
    A::Screen: Handed + Debug,
    A::Intent: Debug + Clone + 'static,
{
    fn step(&mut self, input: Input<A::Intent>) {
        let mut out = Vec::new();
        // Told first, so the story of a step that panics has it.
        let asked = self.tell(input.clone());
        self.core.step(self.now, input, &mut out);
        let _ = asked.set(out.clone());
        for output in out {
            match output {
                Output::Wake(at) => self.wake = at,
                Output::Effect(effect) => self.effects.push(effect),
                asked => Rc::make_mut(&mut self.asked).push(asked),
            }
        }
        let handed = self.core.screen();
        let changes = handed.since(self.copy.as_deref());
        let copy = self.copy.take().map(Rc::unwrap_or_clone);
        let copy = A::Screen::apply(copy, changes);
        let fresh = without_memos(|| self.core.screen());
        assert!(
            copy.as_ref() == Some(&fresh),
            "what a native app would show is not what the core shows\nshown: {copy:#?}\ncore: {fresh:#?}",
        );
        self.copy = copy.map(Rc::new);
        if let Err(broken) = self.core.check() {
            panic!("{}", broken.0);
        }
    }

    /// Puts a step in the story, and returns where what it asks for goes.
    fn tell(&self, input: Input<A::Intent>) -> Rc<OnceCell<Vec<Output>>> {
        let who = match &input {
            Input::Intent(_) | Input::Host(_) => Who::Person,
            Input::Start | Input::Due => Who::App,
            Input::Answer { .. } | Input::Event { .. } | Input::Ended { .. } => Who::Host,
        };
        let name = self.name.clone();
        let asked = Rc::new(OnceCell::new());
        let out = asked.clone();
        self.story.say(self.now, who, move || {
            let what = match &input {
                Input::Intent(intent) => format!("{intent:?}"),
                input => format!("{input:?}"),
            };
            let out: Vec<String> = out
                .get()
                .into_iter()
                .flatten()
                .map(|output: &Output| format!("{output:?}"))
                .collect();
            match out.is_empty() {
                true => format!("{name}{what}"),
                false => format!("{name}{what}  -> {}", out.join("; ")),
            }
        });
        asked
    }
}

/// A failing test says what happened, step by step. A world tells the story
/// of the apps it carries.
impl<A: App> Drop for TestApp<A> {
    fn drop(&mut self) {
        if std::thread::panicking()
            && Rc::strong_count(&self.inside) == 1
            && let Ok(inside) = self.inside.try_borrow()
            && !inside.carried
        {
            inside.story.tell();
        }
    }
}

#[cfg(test)]
mod tests;
