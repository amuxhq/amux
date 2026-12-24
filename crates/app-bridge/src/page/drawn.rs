//! A page: what [`phone_ui`] makes of the core's screen, and what a press on
//! it does. The same on every phone; what is the system's own is asked of
//! `system`.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use app_core::Act;
use app_core::composer::ComposerAct;
use app_core::review::ReviewAct;
use app_phone::{PhoneIntent, PhonePlace, PhoneScreen};
use gui::el::{El, nothing};
use gui::turns::{App, Turns};
use gui::window::{Around, Ask, Clip, Time, Window};
use jiff::Zoned;
use phone_ui::{Do, Drawn, FromApp, Look, Made, Now, WebNow, Written};

use super::{DrawnField, PageHost, system};
use crate::PhoneApp;

/// What a page is drawn from. It lives beside the page's turns, since a
/// newer screen can come in the middle of one: a press goes to the core
/// and the core answers at once.
struct From {
    place: PhonePlace,
    screen: RefCell<Arc<PhoneScreen>>,
    drawn: RefCell<Drawn>,
    /// How it stands on the phone, once it is in a window.
    around: Cell<Option<Around>>,
    look: RefCell<Rc<Look>>,
    halves: Cell<bool>,
    /// What the person has unfolded on it.
    unfolded: RefCell<BTreeSet<String>>,
    /// They look for something in what it lists.
    searching: Cell<bool>,
}

impl From {
    fn now(&self) -> Now {
        Now {
            at: Zoned::now(),
            halves: self.halves.get(),
        }
    }

    fn page(&self) -> Option<(El<Do>, Vec<Written>)> {
        let app = FromApp {
            around: &self.around.get()?,
            look: &self.look.borrow(),
            now: &self.now(),
            drawn: &self.drawn.borrow(),
            searching: self.searching.get(),
            unfolded: &self.unfolded.borrow(),
            attached: false,
            web: WebNow::default(),
        };
        phone_ui::page(&self.screen.borrow(), &self.place, &app)
    }

    fn stands_in(&self, around: &Around) {
        self.around.set(Some(*around));
        self.halves.set(system::halves());
        if self.look.borrow().text != around.phone.text {
            self.look.replace(Rc::new(system::look(around.phone.text)));
        }
    }
}

/// A page and the view it shows in.
pub struct Page {
    /// Tells it from others in what comes back to the main thread for it.
    number: u64,
    turns: Rc<Turns<Shows>>,
    pub view: system::Shown,
    from: Rc<From>,
    host: Arc<dyn PageHost>,
    /// The fields the app was last told of.
    fields: RefCell<Vec<DrawnField>>,
    app: std::sync::Weak<PhoneApp>,
    /// The view's end of what the page asks of it.
    _window: Rc<dyn Window>,
}

thread_local! {
    /// Every page there is.
    static PAGES: RefCell<Vec<Weak<Page>>> = RefCell::default();
    static MADE: Cell<u64> = const { Cell::new(0) };
}

fn pages() -> Vec<Rc<Page>> {
    PAGES.with_borrow_mut(|pages| {
        pages.retain(|page| page.strong_count() > 0);
        pages.iter().filter_map(Weak::upgrade).collect()
    })
}

pub fn moved(screen: &Arc<PhoneScreen>) {
    for page in pages() {
        // The core drops a page or a sheet before the phone has slid it away:
        // until then it shows what it last did.
        if !phone_ui::draws(screen, &page.from.place) {
            continue;
        }
        let was = page.from.screen.replace(screen.clone());
        if !Arc::ptr_eq(&was, screen) {
            page.news();
        }
    }
}

impl Page {
    /// `shows` puts it in a view, and says where what it asks goes.
    pub fn new(
        place: PhonePlace,
        screen: Arc<PhoneScreen>,
        app: &Arc<PhoneApp>,
        host: Arc<dyn PageHost>,
        shows: impl FnOnce(Rc<Turns<Shows>>) -> (system::Shown, Rc<dyn Window>),
    ) -> Rc<Self> {
        let from = Rc::new(From {
            place,
            screen: RefCell::new(screen),
            drawn: RefCell::default(),
            around: Cell::default(),
            look: RefCell::new(Rc::new(system::look(1.0))),
            halves: Cell::new(system::halves()),
            unfolded: RefCell::default(),
            searching: Cell::default(),
        });
        let page = Shows {
            host: host.clone(),
            from: from.clone(),
        };
        let turns = Rc::new(Turns::new(page, phone_ui::theme()));
        turns.look(|_, ui| {
            ui.fonts().from_system(system::Installed);
            from.stands_in(&ui.how_it_stands());
        });
        let (view, _window) = shows(turns.clone());
        turns.in_window(&_window);
        let page = Rc::new(Self {
            number: MADE.replace(MADE.get() + 1),
            turns,
            view,
            from,
            host,
            fields: RefCell::default(),
            app: Arc::downgrade(app),
            _window,
        });
        PAGES.with_borrow_mut(|pages| pages.push(Rc::downgrade(&page)));
        page.tell_fields();
        page.make();
        page
    }

    /// The person asked, outside the page, to look for something in it.
    pub fn searches(&self) {
        self.from.searching.set(true);
        self.news();
    }

    fn news(&self) {
        self.tell_fields();
        self.turns.raise(|_| Vec::new(), system::now());
        self.make();
        self.view.look();
    }

    /// Before the page is drawn, so that a field is there as its place is.
    fn tell_fields(&self) {
        let Some((_, fields)) = self.from.page() else {
            return;
        };
        let fields: Vec<_> = fields.into_iter().map(DrawnField::from).collect();
        if *self.fields.borrow() != fields {
            self.fields.replace(fields.clone());
            self.host.writes_in(fields);
        }
    }

    /// Has what takes a while made elsewhere: pictures read, code coloured.
    fn make(&self) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        let screen = self.from.screen.borrow().clone();
        let work = app.drawing(|core| self.from.drawn.borrow_mut().work(&screen, core));
        for work in work {
            let number = self.number;
            system::elsewhere(move || {
                let made = work.run(|_, _, _| None);
                system::on_main(move || take(number, made));
            });
        }
    }
}

fn take(number: u64, made: Made) {
    if let Some(page) = pages().into_iter().find(|it| it.number == number) {
        let screen = page.from.screen.borrow().clone();
        page.from.drawn.borrow_mut().take(made, &screen);
        page.news();
    }
}

impl std::convert::From<phone_ui::Written> for DrawnField {
    fn from(written: phone_ui::Written) -> Self {
        Self {
            number: written.number,
            field: written.field,
            given: written.given,
            hint: written.hint,
            secret: written.secret,
            number_wanted: written.number_wanted,
        }
    }
}

/// One page, as the core last had it.
pub struct Shows {
    host: Arc<dyn PageHost>,
    from: Rc<From>,
}

impl App for Shows {
    type Action = Do;
    type Effect = Do;

    fn step(&mut self, action: Do) -> Vec<Do> {
        match action {
            Do::EndSearch(then) => {
                self.from.searching.set(false);
                then.map_or_else(Vec::new, |then| self.step(*then))
            }
            Do::Fold(name) => {
                let mut unfolded = self.from.unfolded.borrow_mut();
                if !unfolded.remove(&name) {
                    unfolded.insert(name);
                }
                Vec::new()
            }
            action => vec![action],
        }
    }

    fn stands_in(&mut self, around: &Around) -> Vec<Do> {
        self.from.stands_in(around);
        Vec::new()
    }

    fn screen(&self, _: &Around) -> El<Do> {
        self.from.page().map_or_else(nothing, |(page, _)| page)
    }

    fn stands_until(&self, now: Time) -> Option<Time> {
        let (from, clock) = (&self.from, self.from.now());
        let more = phone_ui::stands_for(&from.screen.borrow(), &from.place, clock.ms())?;
        Some(now + more)
    }

    fn carry_out(&mut self, does: Do, window: &dyn Window) {
        match does {
            Do::Core(intent) => {
                if uses_words(&intent) {
                    self.host.finishes_writing();
                }
                let leaves = leaves_field(&intent);
                self.host.does(intent);
                if leaves {
                    self.host.leaves_field();
                }
            }
            Do::Open(url) => self.host.opens(url),
            Do::Copy(text) => window.ask(Ask::Copy(Clip {
                text: Some(text),
                ..Clip::default()
            })),
            Do::PickPhotos(_) => self.host.picks(true),
            Do::PickFiles(_) => self.host.picks(false),
            Do::Report => self.host.reports(),
            Do::Clear(field) => self.host.empties(phone_ui::number(&field)),
            Do::Web { .. } | Do::Fold(_) | Do::EndSearch(_) => {}
        }
    }
}

fn uses_words(intent: &PhoneIntent) -> bool {
    matches!(intent, PhoneIntent::Act(Act::Composer(..)))
}

/// A message went, or something else than the chat is to be looked at.
fn leaves_field(intent: &PhoneIntent) -> bool {
    matches!(
        intent,
        PhoneIntent::Act(Act::Composer(_, ComposerAct::Send) | Act::Review(_, ReviewAct::Open(_)))
    )
}
