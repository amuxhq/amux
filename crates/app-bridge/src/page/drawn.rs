//! A page: what [`phone_ui`] makes of the core's screen, and what a press on
//! it does. The same on every phone; what is the system's own is asked of
//! `system`.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use app_core::composer::ComposerAct;
use app_core::review::ReviewAct;
use app_core::Act;
use app_phone::{PhoneIntent, PhoneScreen};
use gui::el::{El, nothing};
use gui::turns::{App, Turns};
use gui::window::{Around, Ask, Clip, Time, Window};
use jiff::Zoned;
use phone_ui::{Do, Drawn, FromApp, Look, Made, Now, Written};

use super::{DrawnField, DrawnPlace, PageHost, system};
use crate::PhoneApp;

/// What a page is drawn from. It lives beside the page's turns, since a
/// newer screen can come in the middle of one: a press goes to the core
/// and the core answers at once.
struct From {
    place: DrawnPlace,
    host: Arc<dyn PageHost>,
    /// The fields the app was last told of.
    fields: RefCell<Vec<DrawnField>>,
    screen: RefCell<Arc<PhoneScreen>>,
    drawn: RefCell<Drawn>,
    /// How it stands on the phone, once it is in a window.
    around: Cell<Option<Around>>,
    look: RefCell<Rc<Look>>,
    halves: Cell<bool>,
    /// What the person has unfolded on it.
    unfolded: RefCell<BTreeSet<String>>,
    /// The person looks for something on it.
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
        };
        let screen = self.screen.borrow();
        match &self.place {
            DrawnPlace::Tab(tab) if screen.frame.tab != *tab => None,
            DrawnPlace::Tab(_) => phone_ui::root(&screen, &app),
            DrawnPlace::Page(page) => phone_ui::page(&screen, page, &app),
            DrawnPlace::Sheet => phone_ui::on_sheet(&screen, &app),
        }
    }

    /// Takes in a newer screen, and says whether it did. The core drops a page
    /// before the phone has slid it away: until then it shows what it last did.
    fn takes(&self, screen: &Arc<PhoneScreen>) -> bool {
        let was = self.screen.replace(screen.clone());
        if Arc::ptr_eq(&was, screen) {
            return false;
        }
        let there = match &self.place {
            DrawnPlace::Page(page) => screen.frame.stack.iter().any(|it| it.page == *page),
            DrawnPlace::Tab(_) | DrawnPlace::Sheet => self.page().is_some(),
        };
        if !there {
            self.screen.replace(was);
        }
        there
    }

    /// Before the page is drawn, so that a field is there as its place is.
    fn tell_fields(&self) {
        let Some((_, fields)) = self.page() else {
            return;
        };
        let fields: Vec<_> = fields.into_iter().map(DrawnField::from).collect();
        if *self.fields.borrow() != fields {
            self.fields.replace(fields.clone());
            self.host.writes_in(fields);
        }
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
        if page.from.takes(screen) {
            page.news();
        }
    }
}

impl Page {
    /// `shows` puts it in a view, and says where what it asks goes. None where
    /// nothing is drawn here for that place.
    pub fn new(
        place: DrawnPlace,
        screen: Arc<PhoneScreen>,
        app: &Arc<PhoneApp>,
        host: Arc<dyn PageHost>,
        shows: impl FnOnce(Rc<Turns<Shows>>) -> (system::Shown, Rc<dyn Window>),
    ) -> Option<Rc<Self>> {
        let from = Rc::new(From {
            place,
            host,
            fields: RefCell::default(),
            screen: RefCell::new(screen),
            drawn: RefCell::default(),
            around: Cell::default(),
            look: RefCell::new(Rc::new(system::look(1.0))),
            halves: Cell::new(system::halves()),
            unfolded: RefCell::default(),
            searching: Cell::default(),
        });
        let turns = Rc::new(Turns::new(Shows(from.clone()), phone_ui::theme()));
        turns.look(|_, ui| {
            ui.fonts().from_system(system::Installed);
            from.stands_in(&ui.how_it_stands());
        });
        from.page()?;
        let (view, _window) = shows(turns.clone());
        turns.in_window(&_window);
        let page = Rc::new(Self {
            number: MADE.replace(MADE.get() + 1),
            turns,
            view,
            from,
            app: Arc::downgrade(app),
            _window,
        });
        PAGES.with_borrow_mut(|pages| pages.push(Rc::downgrade(&page)));
        page.from.tell_fields();
        page.make();
        Some(page)
    }

    pub fn searches(&self, on: bool) {
        if self.from.searching.replace(on) != on {
            self.news();
        }
    }

    fn news(&self) {
        self.from.tell_fields();
        self.turns.raise(|_| Vec::new(), system::now());
        self.make();
        self.view.look();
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
pub struct Shows(Rc<From>);

impl App for Shows {
    type Action = Do;
    type Effect = Do;

    fn step(&mut self, action: Do) -> Vec<Do> {
        match &action {
            Do::Fold(name) => {
                let mut unfolded = self.0.unfolded.borrow_mut();
                if !unfolded.remove(name) {
                    unfolded.insert(name.clone());
                }
            }
            Do::EndSearch(_) => self.0.searching.set(false),
            _ => {}
        }
        vec![action]
    }

    fn stands_in(&mut self, around: &Around) -> Vec<Do> {
        self.0.stands_in(around);
        Vec::new()
    }

    fn screen(&self, _: &Around) -> El<Do> {
        self.0.page().map_or_else(nothing, |(page, _)| page)
    }

    fn stands_until(&self, now: Time) -> Option<Time> {
        let DrawnPlace::Page(page) = &self.0.place else {
            return None;
        };
        let clock = self.0.now().ms();
        let more = phone_ui::stands_for(&self.0.screen.borrow(), page, clock)?;
        Some(now + more)
    }

    fn carry_out(&mut self, does: Do, window: &dyn Window) {
        let host = &self.0.host;
        match does {
            Do::Core(intent) => {
                if uses_words(&intent) {
                    host.finishes_writing();
                }
                let leaves = leaves_field(&intent);
                host.does(intent);
                if leaves {
                    host.leaves_field();
                }
            }
            Do::Open(url) => host.opens(url),
            Do::Copy(text) => window.ask(Ask::Copy(Clip {
                text: Some(text),
                ..Clip::default()
            })),
            Do::PickPhotos(field) => host.picks(true, field),
            Do::PickFiles(field) => host.picks(false, field),
            Do::Clear(field) => host.clears(field),
            // There may be a field in what was folded.
            Do::Fold(_) => self.0.tell_fields(),
            Do::EndSearch(then) => {
                self.0.tell_fields();
                host.search_ended();
                if let Some(then) = then {
                    self.carry_out(*then, window);
                }
            }
        }
    }
}

fn uses_words(intent: &PhoneIntent) -> bool {
    matches!(intent, PhoneIntent::Act(Act::Composer(..)))
}

/// Something else than the chat is to be looked at, or a message went, where
/// the phone's own way is to put the keyboard away then.
fn leaves_field(intent: &PhoneIntent) -> bool {
    match intent {
        PhoneIntent::Act(Act::Composer(_, ComposerAct::Send)) => system::LEAVES_FIELD_ON_SEND,
        PhoneIntent::Act(Act::Review(_, ReviewAct::Open(_))) => true,
        _ => false,
    }
}
