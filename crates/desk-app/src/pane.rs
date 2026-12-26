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
    /// Who is told of the next paste in place of what is inside.
    clip: ReadsClip,
    /// How many frames were drawn.
    #[cfg(feature = "unseen")]
    pub drawn: Cell<u64>,
    #[cfg(feature = "unseen")]
    pub film: RefCell<Option<Filming>>,
    /// How the window is to be told it stands, whatever the system says.
    #[cfg(feature = "unseen")]
    pub pretend: Cell<Pretend>,
    /// Its window would be hidden. It is off every display either way, so
    /// the system does not know to stop asking it for frames.
    #[cfg(feature = "unseen")]
    pub closed: Cell<bool>,
}

#[cfg(feature = "unseen")]
pub struct Filming {
    pub film: gui::film::Film,
    /// Says in words what is on screen.
    pub words: Box<dyn Fn() -> String>,
}

#[cfg(feature = "unseen")]
#[derive(Clone, Copy, Default)]
pub struct Pretend {
    pub scroll_bars: Option<gui::window::ScrollBars>,
    pub reduced_motion: Option<bool>,
}

impl Pane {
    pub fn new(inside: Rc<dyn Content>, clip: ReadsClip) -> Self {
        Self {
            inside: RefCell::new(inside),
            around: Cell::default(),
            touched: Cell::default(),
            clip,
            #[cfg(feature = "unseen")]
            drawn: Cell::default(),
            #[cfg(feature = "unseen")]
            film: RefCell::default(),
            #[cfg(feature = "unseen")]
            pretend: Cell::default(),
            #[cfg(feature = "unseen")]
            closed: Cell::default(),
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

    #[cfg(feature = "unseen")]
    pub fn pretend(&self, pretend: Pretend) {
        self.pretend.set(pretend);
        if let Some(around) = self.around.get() {
            self.around(around, system::now());
        }
    }

    /// Never held across a call: a system calls a window while the window
    /// is calling it.
    fn inside(&self) -> Rc<dyn Content> {
        self.inside.borrow().clone()
    }
}

/// Who takes the words on the clipboard once they come, for every window.
pub type ReadsClip = Rc<RefCell<Option<Box<dyn FnOnce(String)>>>>;

impl Content for Pane {
    fn around(&self, around: Around, now: Time) {
        #[cfg(feature = "unseen")]
        let around = {
            let pretend = self.pretend.get();
            Around {
                scroll_bars: pretend.scroll_bars.unwrap_or(around.scroll_bars),
                reduced_motion: pretend.reduced_motion.unwrap_or(around.reduced_motion),
                ..around
            }
        };
        self.around.set(Some(around));
        self.inside().around(around, now);
        system::wake();
    }

    fn input(&self, input: Input, now: Time) {
        if let Input::Pasted(clip) = &input
            && let Some(then) = self.clip.take()
        {
            if let Some(words) = clip.text.clone() {
                then(words);
            }
            return;
        }
        let theirs = matches!(input, Input::Down(_) | Input::Scroll(_) | Input::Key(_));
        self.inside().input(input, now);
        if theirs {
            self.touched.set(true);
            system::wake();
        }
    }

    fn frame(&self, now: Time) -> Rc<Frame> {
        let frame = self.inside().frame(now);
        #[cfg(feature = "unseen")]
        self.drawn.set(self.drawn.get() + 1);
        #[cfg(feature = "unseen")]
        if let Some(Filming { film, words }) = &mut *self.film.borrow_mut() {
            film.take(now, &frame, words);
        }
        frame
    }

    fn wants(&self) -> Wants {
        let wants = self.inside().wants();
        #[cfg(feature = "unseen")]
        if self.closed.get() {
            return Wants {
                frame: None,
                ..wants
            };
        }
        wants
    }

    fn under(&self, at: Point) -> Under {
        self.inside().under(at)
    }

    fn takes_drag(&self) -> bool {
        self.inside().takes_drag()
    }

    fn typing(&self) -> Option<Rc<dyn Typing>> {
        self.inside().typing()
    }

    fn access(&self) -> TreeUpdate {
        self.inside().access()
    }
}
