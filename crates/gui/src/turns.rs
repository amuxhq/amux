//! Whose turn it is.
//!
//! A press can remove the very button pressed, and a system can call a window
//! in the middle of the window's own call. So handling input only returns
//! actions, and one place does the rest, a turn at a time: it steps the app,
//! refreshes the screen, and carries out what the app asked for, in order.
//! Whatever is raised meanwhile waits until the turn is over.
//!
//! What a window asks in the middle of a turn is answered from the last
//! finished layout.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::{Rc, Weak};

use crate::el::{Came, El, Id, Item};
use crate::geom::{Point, Rect, Size};
use crate::paint::Frame;
use crate::ui::{Geometry, Theme, Ui};
use crate::window::accesskit::TreeUpdate;
use crate::window::{Around, Ask, Content, Input, MenuOf, Time, Typing, Under, Wants, Window};

/// What is behind a screen.
pub trait App {
    type Action: Clone + PartialEq + 'static;
    /// Something to be done outside it, once the screen is level.
    type Effect;

    fn step(&mut self, action: Self::Action) -> Vec<Self::Effect>;
    /// Its screen in a window that stands like this.
    fn screen(&self, around: &Around) -> El<Self::Action>;
    /// Takes in how its window stands, before a screen is made for it: what
    /// fits there, say.
    fn stands_in(&mut self, _around: &Around) -> Vec<Self::Effect> {
        Vec::new()
    }
    /// Whether the screen it last made stays as it is, for all that it was
    /// told since. It is then neither made nor laid out again.
    fn stays(&mut self) -> bool {
        false
    }
    /// When the screen it made, `now`, stops being so though nothing happens,
    /// as one with a clock on it does.
    fn stands_until(&self, _now: Time) -> Option<Time> {
        None
    }
    fn menus(&self) -> Vec<Item<Self::Action>> {
        Vec::new()
    }
    /// What it is told as the keyboard comes `somewhere` that nothing says of
    /// ([`El::has_keys`]), or else as nothing has it any more.
    fn keys_go(&self, _somewhere: bool) -> Option<Self::Action> {
        None
    }
    fn title(&self) -> String {
        String::new()
    }
    /// The least size it works at, in points.
    fn least(&self) -> Size {
        Size::default()
    }
    fn carry_out(&mut self, effect: Self::Effect, window: &dyn Window);
}

type News<M> = Box<dyn FnOnce(&mut M) -> Vec<<M as App>::Effect>>;

enum Turn<M: App> {
    Around(Around),
    Input(Input),
    /// Nothing but what was typed.
    Typed,
    News(News<M>),
}

/// An app in a window.
pub struct Turns<M: App> {
    waiting: RefCell<VecDeque<(Turn<M>, Time)>>,
    /// A turn is under way.
    busy: Cell<bool>,
    /// When the last turn was.
    last: Cell<Time>,
    inside: RefCell<Inside<M>>,
    window: RefCell<Weak<dyn Window>>,
    finished: RefCell<Finished<M::Action>>,
}

struct Inside<M: App> {
    app: M,
    ui: Ui<M::Action>,
    stands_until: Option<Time>,
    /// What the app was last told of where the keyboard is.
    keys: Option<M::Action>,
}

impl<M: App> Inside<M> {
    /// Where the keyboard is now, for the app, if it was told of another
    /// place or something was given it anew.
    fn keys_news(&mut self) -> Option<M::Action> {
        let given = std::mem::take(&mut self.ui.given);
        let at = match self.ui.keys_say() {
            Some(Some(says)) => Some(says),
            other => self.app.keys_go(other.is_some()),
        };
        let news = given || at != self.keys;
        self.keys.clone_from(&at);
        at.filter(|_| news)
    }

    fn show(&mut self, now: Time) {
        let around = self.ui.how_it_stands();
        self.ui.show(self.app.screen(&around), now);
        self.ui.menus(self.app.menus());
        self.stands_until = self.app.stands_until(now);
    }
}

/// What can be asked at any moment.
struct Finished<A> {
    geometry: Rc<Geometry<A>>,
    scale: f32,
    frame: Rc<Frame>,
    wants: Wants,
    typing: Option<Rc<dyn Typing>>,
    focus: Option<Id>,
}

/// A window nothing was given yet.
struct NoWindow;

impl Window for NoWindow {
    fn ask(&self, _: Ask) {}
}

impl<M: App> Turns<M> {
    pub fn new(app: M, theme: Theme<M::Action>) -> Self {
        let mut inside = Inside {
            app,
            ui: Ui::new(theme),
            stands_until: None,
            keys: None,
        };
        inside.show(Time::ZERO);
        let finished = Finished {
            geometry: inside.ui.level(Time::ZERO),
            scale: 1.0,
            frame: Rc::default(),
            wants: Wants::default(),
            typing: None,
            focus: None,
        };
        Self {
            waiting: RefCell::default(),
            busy: Cell::new(false),
            last: Cell::new(Time::ZERO),
            inside: RefCell::new(inside),
            window: RefCell::new(Weak::<NoWindow>::new()),
            finished: RefCell::new(finished),
        }
    }

    /// The window its effects and asks go to.
    pub fn in_window(&self, window: &Rc<dyn Window>) {
        self.window.replace(Rc::downgrade(window));
    }

    /// Something no press asked for: news from elsewhere, or what came of an
    /// effect. `step` takes it to the app when its turn comes, and says what
    /// the app wants done for it.
    pub fn raise(&self, step: impl FnOnce(&mut M) -> Vec<M::Effect> + 'static, now: Time) {
        self.take(Turn::News(Box::new(step)), now);
    }

    /// All of it goes off screen, and may never be back: takes to the app
    /// where its lists had come to, though they still move.
    pub fn leave(&self, now: Time) {
        self.inside.borrow_mut().ui.leave();
        self.take(Turn::Typed, now);
    }

    fn take(&self, turn: Turn<M>, now: Time) {
        self.waiting.borrow_mut().push_back((turn, now));
        if self.busy.replace(true) {
            return;
        }
        loop {
            let next = self.waiting.borrow_mut().pop_front();
            let Some((turn, now)) = next else { break };
            self.turn(turn, now);
        }
        self.busy.set(false);
    }

    fn turn(&self, turn: Turn<M>, now: Time) {
        self.last.set(now);
        // Typed before this happened.
        self.hear(now);
        let came = match turn {
            Turn::Around(around) => {
                let other = {
                    let ui = &mut self.inside.borrow_mut().ui;
                    let other = ui.how_it_stands() != around;
                    ui.around(around);
                    other
                };
                if other {
                    self.step(|_| Vec::new(), now);
                }
                Came::default()
            }
            Turn::Input(input) => self.inside.borrow_mut().ui.input(input, now),
            Turn::News(step) => {
                self.step(step, now);
                Came::default()
            }
            Turn::Typed => Came::default(),
        };
        self.finish(now);
        for action in came.actions {
            self.step(|app| app.step(action), now);
        }
        for ask in came.asks {
            self.with_window(|window| window.ask(ask));
        }
        // A field left the screen with half a word in it, or the window
        // typed while it was asked for something.
        self.hear(now);
    }

    /// Takes to the app what was typed into its fields by somebody else than
    /// its turns, and where the keyboard has gone once all that is over.
    fn hear(&self, now: Time) {
        loop {
            let (said, typed_into) = {
                let inside = &mut *self.inside.borrow_mut();
                let typed_into = inside.ui.typed_into();
                let mut said = inside.ui.drain();
                if said.is_empty() {
                    said.extend(inside.keys_news());
                }
                (said, typed_into)
            };
            for action in said.iter().cloned() {
                self.step(|app| app.step(action), now);
            }
            if said.is_empty() {
                if typed_into {
                    self.finish(now);
                }
                return;
            }
        }
    }

    /// An input method types into a field whenever it likes. What it did is
    /// taken in as soon as the window looks at how things stand.
    fn catch_up(&self) {
        let typed = !self.busy.get() && self.inside.borrow().ui.typed_into();
        if typed {
            self.take(Turn::Typed, self.last.get());
        }
    }

    fn step(&self, step: impl FnOnce(&mut M) -> Vec<M::Effect>, now: Time) {
        let effects = {
            let inside = &mut *self.inside.borrow_mut();
            let mut effects = step(&mut inside.app);
            let around = inside.ui.how_it_stands();
            effects.extend(inside.app.stands_in(&around));
            // What was pressed is answered by the next screen, however long
            // that is in coming.
            if !inside.app.stays() {
                inside.show(now);
            }
            effects
        };
        self.finish(now);
        for effect in effects {
            self.with_window(|window| self.inside.borrow_mut().app.carry_out(effect, window));
        }
    }

    fn with_window(&self, tell: impl FnOnce(&dyn Window)) {
        let window = self.window.borrow().upgrade();
        tell(window.as_deref().unwrap_or(&NoWindow));
    }

    /// Lays the screen out, for what is asked from here on.
    fn finish(&self, now: Time) {
        let Inside {
            app,
            ui,
            stands_until,
            ..
        } = &mut *self.inside.borrow_mut();
        let over_words = ui.over_words(now);
        let grips = ui.grips();
        let under_finger = ui.under_finger();
        let geometry = ui.level(now);
        let scale = ui.how_it_stands().scale;
        let least = app.least();
        let mut finished = self.finished.borrow_mut();
        finished.geometry = geometry;
        finished.scale = scale;
        finished.typing = ui.typing();
        finished.focus = ui.focused();
        finished.wants = Wants {
            frame: ui.next().into_iter().chain(*stands_until).min(),
            cursor: ui.cursor(),
            keyboard: ui.keyboard(),
            menus: ui.menu_items(),
            over_words,
            grips,
            under_finger,
            ticks: ui.ticks,
            announced: ui.announced.clone(),
            scrolled: ui.is_scrolled(),
            title: app.title(),
            least: Size {
                width: least.width * scale,
                height: least.height * scale,
            },
        };
    }

    /// Where what has this [`Id`] stood as the screen was last finished, in
    /// points. It may be asked at any time, also by what a turn has done.
    pub fn stood(&self, id: Id) -> Option<Rect> {
        let finished = self.finished.borrow();
        finished.geometry.find(id).map(|place| place.at)
    }

    /// Reads the app or its screen, between turns.
    pub fn look<R>(&self, look: impl FnOnce(&M, &mut Ui<M::Action>) -> R) -> R {
        let Inside { app, ui, .. } = &mut *self.inside.borrow_mut();
        look(app, ui)
    }
}

impl<M: App> Content for Turns<M> {
    fn around(&self, around: Around, now: Time) {
        self.take(Turn::Around(around), now);
    }

    fn input(&self, input: Input, now: Time) {
        self.take(Turn::Input(input), now);
    }

    fn frame(&self, now: Time) -> Rc<Frame> {
        self.catch_up();
        // Asked for in the middle of a turn, as a system does while a window
        // is being resized, it is the last one.
        if !self.busy.get() {
            let frame = {
                let mut inside = self.inside.borrow_mut();
                if inside.stands_until.is_some_and(|until| until <= now) {
                    inside.show(now);
                }
                inside.ui.frame(now)
            };
            self.finish(now);
            self.finished.borrow_mut().frame = frame;
        }
        self.finished.borrow().frame.clone()
    }

    fn wants(&self) -> Wants {
        self.catch_up();
        self.finished.borrow().wants.clone()
    }

    fn under(&self, at: Point) -> Under {
        let finished = self.finished.borrow();
        finished.geometry.under(at * (1.0 / finished.scale))
    }

    fn menu(&self, at: Point) -> Option<MenuOf> {
        // In the middle of a turn there is no finger that just came down.
        let ui = &mut self.inside.try_borrow_mut().ok()?.ui;
        ui.menu_held(ui.in_points(at))
    }

    fn sideways(&self, at: Point) -> [bool; 2] {
        let inside = self.inside.try_borrow_mut();
        inside.map_or([false; 2], |mut inside| {
            let ui = &mut inside.ui;
            ui.goes_sideways(ui.in_points(at))
        })
    }

    fn gone_under(&self, at: Point) -> Option<[f32; 2]> {
        let inside = self.inside.try_borrow().ok()?;
        inside.ui.gone_under(inside.ui.in_points(at))
    }

    fn moves_with_its_room(&self, at: Point, by: f32) -> bool {
        let inside = self.inside.try_borrow();
        inside.is_ok_and(|inside| inside.ui.moves_with_its_room(inside.ui.in_points(at), by))
    }

    fn tall(&self) -> f32 {
        let inside = self.inside.try_borrow_mut();
        inside.map_or(0.0, |mut inside| {
            inside.ui.tall() * inside.ui.how_it_stands().scale
        })
    }

    fn takes_drag(&self) -> bool {
        let inside = self.inside.try_borrow();
        inside.is_ok_and(|inside| inside.ui.takes_drag())
    }

    fn typing(&self) -> Option<Rc<dyn Typing>> {
        self.finished.borrow().typing.clone()
    }

    fn access(&self) -> TreeUpdate {
        let finished = self.finished.borrow();
        finished.geometry.access(finished.focus, finished.scale)
    }
}
