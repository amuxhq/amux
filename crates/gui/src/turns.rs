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

use crate::el::{El, Id, Item};
use crate::geom::{Point, Size};
use crate::paint::Frame;
use crate::ui::{Came, Geometry, Theme, Ui};
use crate::window::accesskit::TreeUpdate;
use crate::window::{Around, Ask, Content, Input, Time, Typing, Under, Wants, Window};

/// What is behind a screen.
pub trait App {
    type Action: Clone + PartialEq + 'static;
    /// Something to be done outside it, once the screen is level.
    type Effect;

    fn step(&mut self, action: Self::Action, now: Time) -> Vec<Self::Effect>;
    fn screen(&self) -> El<Self::Action>;
    fn menus(&self) -> Vec<Item<Self::Action>> {
        Vec::new()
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

enum Turn<A> {
    Around(Around),
    Input(Input),
    Action(A),
}

/// An app in a window.
pub struct Turns<M: App> {
    waiting: RefCell<VecDeque<(Turn<M::Action>, Time)>>,
    /// A turn is under way.
    busy: Cell<bool>,
    inside: RefCell<Inside<M>>,
    window: RefCell<Weak<dyn Window>>,
    finished: RefCell<Finished<M::Action>>,
}

struct Inside<M: App> {
    app: M,
    ui: Ui<M::Action>,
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
        let mut ui = Ui::new(theme);
        ui.show(app.screen(), Time::ZERO);
        ui.menus(app.menus());
        let finished = Finished {
            geometry: ui.level(Time::ZERO),
            scale: 1.0,
            frame: Rc::default(),
            wants: Wants::default(),
            typing: None,
            focus: None,
        };
        Self {
            waiting: RefCell::default(),
            busy: Cell::new(false),
            inside: RefCell::new(Inside { app, ui }),
            window: RefCell::new(Weak::<NoWindow>::new()),
            finished: RefCell::new(finished),
        }
    }

    /// The window its effects and asks go to.
    pub fn in_window(&self, window: &Rc<dyn Window>) {
        self.window.replace(Rc::downgrade(window));
    }

    /// Something for the app to do that no press asked for: news from
    /// elsewhere, or what came of an effect.
    pub fn raise(&self, action: M::Action, now: Time) {
        self.take(Turn::Action(action), now);
    }

    fn take(&self, turn: Turn<M::Action>, now: Time) {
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

    fn turn(&self, turn: Turn<M::Action>, now: Time) {
        let window = self.window.borrow().upgrade();
        let window = window.as_deref().unwrap_or(&NoWindow);
        let came = {
            let ui = &mut self.inside.borrow_mut().ui;
            match turn {
                Turn::Around(around) => {
                    ui.around(around);
                    Came::default()
                }
                Turn::Input(input) => ui.input(input, now),
                Turn::Action(action) => Came {
                    actions: vec![action],
                    asks: Vec::new(),
                },
            }
        };
        self.finish(now);
        for action in came.actions {
            let effects = {
                let Inside { app, ui } = &mut *self.inside.borrow_mut();
                let effects = app.step(action, now);
                ui.show(app.screen(), now);
                ui.menus(app.menus());
                effects
            };
            self.finish(now);
            for effect in effects {
                self.inside.borrow_mut().app.carry_out(effect, window);
            }
        }
        for ask in came.asks {
            window.ask(ask);
        }
    }

    /// Lays the screen out, for what is asked from here on.
    fn finish(&self, now: Time) {
        let Inside { app, ui } = &mut *self.inside.borrow_mut();
        let geometry = ui.level(now);
        let scale = ui.how_it_stands().scale;
        let least = app.least();
        let mut finished = self.finished.borrow_mut();
        finished.geometry = geometry;
        finished.scale = scale;
        finished.typing = ui.typing();
        finished.focus = ui.focused();
        finished.wants = Wants {
            frame: ui.next(),
            cursor: ui.cursor(),
            keyboard: ui.keyboard(),
            menus: ui.menu_items(),
            title: app.title(),
            least: Size {
                width: least.width * scale,
                height: least.height * scale,
            },
        };
    }

    /// Reads the app or its screen, between turns.
    pub fn look<R>(&self, look: impl FnOnce(&M, &mut Ui<M::Action>) -> R) -> R {
        let Inside { app, ui } = &mut *self.inside.borrow_mut();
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
        // Asked for in the middle of a turn, as a system does while a window
        // is being resized, it is the last one.
        if !self.busy.get() {
            let frame = self.inside.borrow_mut().ui.frame(now);
            self.finish(now);
            self.finished.borrow_mut().frame = frame;
        }
        self.finished.borrow().frame.clone()
    }

    fn wants(&self) -> Wants {
        self.finished.borrow().wants.clone()
    }

    fn under(&self, at: Point) -> Under {
        let finished = self.finished.borrow();
        finished.geometry.under(at * (1.0 / finished.scale))
    }

    fn typing(&self) -> Option<Rc<dyn Typing>> {
        self.finished.borrow().typing.clone()
    }

    fn access(&self) -> TreeUpdate {
        let finished = self.finished.borrow();
        finished.geometry.access(finished.focus, finished.scale)
    }
}
