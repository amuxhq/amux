//! What stands between a window and what is in it: it can be given another
//! content, and it notes what the app has to know of the person.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gui::geom::Point;
use gui::paint::Frame;
use gui::window::accesskit::TreeUpdate;
use gui::window::{Around, Content, Input, Time, Typing, Under, Wants};

use crate::system;

pub struct Pane {
    inside: RefCell<Rc<dyn Content>>,
    around: Cell<Option<Around>>,
    /// The person pressed, typed or scrolled here since this was taken.
    pub touched: Cell<bool>,
    /// How many frames were drawn.
    #[cfg(feature = "unseen")]
    pub drawn: Cell<u64>,
}

impl Pane {
    pub fn new(inside: Rc<dyn Content>) -> Self {
        Self {
            inside: RefCell::new(inside),
            around: Cell::default(),
            touched: Cell::default(),
            #[cfg(feature = "unseen")]
            drawn: Cell::default(),
        }
    }

    pub fn put(&self, inside: Rc<dyn Content>, now: Time) {
        if let Some(around) = self.around.get() {
            inside.around(around, now);
        }
        self.inside.replace(inside);
    }

    /// Its window is the one the person is using.
    pub fn active(&self) -> bool {
        self.around.get().is_some_and(|around| around.active)
    }

    /// Pixels to a point.
    #[cfg(feature = "unseen")]
    pub fn scale(&self) -> f32 {
        self.around.get().map_or(1.0, |around| around.scale)
    }

    /// Never held across a call: a system calls a window while the window
    /// is calling it.
    fn inside(&self) -> Rc<dyn Content> {
        self.inside.borrow().clone()
    }
}

impl Content for Pane {
    fn around(&self, around: Around, now: Time) {
        self.around.set(Some(around));
        self.inside().around(around, now);
        system::wake();
    }

    fn input(&self, input: Input, now: Time) {
        let theirs = matches!(input, Input::Down(_) | Input::Scroll(_) | Input::Key(_));
        self.inside().input(input, now);
        if theirs {
            self.touched.set(true);
            system::wake();
        }
    }

    fn frame(&self, now: Time) -> Rc<Frame> {
        #[cfg(feature = "unseen")]
        self.drawn.set(self.drawn.get() + 1);
        self.inside().frame(now)
    }

    fn wants(&self) -> Wants {
        self.inside().wants()
    }

    fn under(&self, at: Point) -> Under {
        self.inside().under(at)
    }

    fn typing(&self) -> Option<Rc<dyn Typing>> {
        self.inside().typing()
    }

    fn access(&self) -> TreeUpdate {
        self.inside().access()
    }
}
