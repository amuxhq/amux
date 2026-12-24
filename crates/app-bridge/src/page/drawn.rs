//! A page: what [`phone_ui`] makes of the core's screen, and what a press on
//! it does. The same on every phone; what is the system's own is asked of
//! `system`.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use app_core::Act;
use app_core::composer::ComposerAct;
use app_core::feed::FeedAct;
use app_core::review::ReviewAct;
use app_phone::{PhoneIntent, PhonePlace, PhoneScreen};
use gui::el::{El, nothing};
use gui::turns::{App, Turns};
use gui::window::{Around, Ask, Clip, Time, Window};
use jiff::Zoned;
use phone_ui::{Do, Drawn, FromApp, Kept, Look, Made, Now, WebNow, Written};

use super::newest::Newest;
use super::workers::Workers;
use super::{DrawnField, DrawnSheet, PageHost, system};
use crate::PhoneApp;

/// What a page is drawn from. It lives beside the page's turns, since a
/// newer screen can come in the middle of one: a press goes to the core
/// and the core answers at once.
struct From {
    place: PhonePlace,
    host: Arc<dyn PageHost>,
    /// The fields on the page as it was last described, until the app is
    /// told of them.
    described: RefCell<Option<Vec<Written>>>,
    /// Those the app was last told of.
    fields: RefCell<Vec<DrawnField>>,
    screen: RefCell<Arc<PhoneScreen>>,
    kept: Kept,
    /// It is not as it was described any more.
    changed: Cell<bool>,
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

    fn describe(&self) -> Option<El<Do>> {
        self.changed.set(false);
        let around = self.around.get()?;
        let described = DRAWN.with_borrow(|drawn| {
            let app = FromApp {
                around: &around,
                look: &self.look.borrow(),
                now: &self.now(),
                drawn,
                kept: &self.kept,
                searching: self.searching.get(),
                unfolded: &self.unfolded.borrow(),
                attached: false,
                web: WebNow::default(),
            };
            phone_ui::page(&self.screen.borrow(), &self.place, &app)
        });
        let (page, fields) = described?;
        self.described.replace(Some(fields));
        Some(page)
    }

    /// Takes in a newer screen, and says whether it did. The core drops a page
    /// or a sheet before the phone has slid it away: until then it shows what
    /// it last did.
    fn takes(&self, screen: &Arc<PhoneScreen>) -> bool {
        phone_ui::has(screen, &self.place)
            && !Arc::ptr_eq(&self.screen.replace(screen.clone()), screen)
    }

    /// Tells the app what is its to draw, if that is not what it was.
    fn tell(&self) {
        let Some(fields) = self.described.take() else {
            return;
        };
        let fields: Vec<_> = fields.into_iter().map(DrawnField::from).collect();
        if *self.fields.borrow() != fields {
            self.fields.replace(fields.clone());
            self.host.writes_in(fields);
        }
    }

    fn stands_in(&self, around: &Around) {
        if self.around.replace(Some(*around)) == Some(*around) {
            return;
        }
        self.changed.set(true);
        self.halves.set(system::halves());
        if self.look.borrow().text != around.phone.text {
            self.look.replace(Rc::new(system::look(around.phone.text)));
        }
    }
}

pub fn sheet(screen: &PhoneScreen) -> Option<DrawnSheet> {
    let sheet = phone_ui::sheet_now(screen)?;
    let shuts = match sheet.shuts.ready() {
        Some(Do::Core(intent)) => Some(intent.clone()),
        _ => None,
    };
    Some(DrawnSheet {
        id: sheet.id,
        shuts,
        whole: sheet.whole,
    })
}

/// A page and the view it shows in.
pub struct Page {
    /// Tells it from others in what comes back to the main thread for it.
    number: u64,
    turns: Rc<Turns<Shows>>,
    pub view: system::Shown,
    from: Rc<From>,
    app: std::sync::Weak<PhoneApp>,
    on_screen: Cell<bool>,
    /// There was a newer screen while it was not.
    behind: Cell<bool>,
    /// The view's end of what the page asks of it.
    _window: Rc<dyn Window>,
}

thread_local! {
    /// Every page there is.
    static PAGES: RefCell<Vec<Weak<Page>>> = RefCell::default();
    static MADE: Cell<u64> = const { Cell::new(0) };
    /// What was made for them all: two that show one picture have it once.
    static DRAWN: RefCell<Drawn> = RefCell::default();
    static NEWEST: Newest<Arc<PhoneScreen>> = Newest::default();
}

static WORKERS: Workers = Workers::new();

fn pages() -> Vec<Rc<Page>> {
    PAGES.with_borrow_mut(|pages| {
        pages.retain(|page| page.strong_count() > 0);
        pages.iter().filter_map(Weak::upgrade).collect()
    })
}

pub fn moved(screen: impl FnOnce() -> Option<Arc<PhoneScreen>>) {
    if pages().is_empty() {
        return;
    }
    let Some(screen) = screen() else { return };
    let to = |page: &Rc<Page>, screen: &_| {
        if page.from.takes(screen) {
            page.news();
        }
    };
    if NEWEST.with(|newest| newest.give(screen, pages, to)) {
        make();
    }
}

fn elsewhere(does: impl FnOnce() + Send + 'static) {
    WORKERS.has_done(does, system::elsewhere);
}

/// Has what takes a while made elsewhere: pictures read, code coloured.
fn make() {
    let app = pages().iter().find_map(|page| page.app.upgrade());
    let Some(app) = app else { return };
    let Some(screen) = app.shown() else { return };
    let work = app.drawing(|core| DRAWN.with_borrow_mut(|drawn| drawn.work(&screen, core)));
    for work in work {
        elsewhere(move || {
            let made = work.run(system::still);
            system::on_main(move || take(made));
        });
    }
}

fn take(made: Made) {
    DRAWN.with_borrow_mut(|drawn| drawn.take(made));
    for page in pages() {
        // One on its way out stays as it is: what was made for it may be gone.
        let screen = page.app.upgrade().and_then(|app| app.shown());
        if screen.is_some_and(|screen| phone_ui::has(&screen, &page.from.place)) {
            page.news();
        }
    }
    make();
}

impl Page {
    /// `shows` puts it in a view, and says where what it asks goes. None where
    /// nothing is drawn here for that place.
    pub fn new(
        place: PhonePlace,
        screen: Arc<PhoneScreen>,
        app: &Arc<PhoneApp>,
        host: Arc<dyn PageHost>,
        shows: impl FnOnce(Rc<Turns<Shows>>) -> (system::Shown, Rc<dyn Window>),
    ) -> Option<Rc<Self>> {
        // No app gives a page a view to put in it yet: a terminal could not be
        // typed at, and a web page would be blank.
        if phone_ui::hosts(&place).is_some() || !phone_ui::draws(&screen, &place) {
            return None;
        }
        let from = Rc::new(From {
            place,
            host,
            described: RefCell::default(),
            fields: RefCell::default(),
            screen: RefCell::new(screen),
            kept: Kept::default(),
            changed: Cell::new(true),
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
        let (view, _window) = shows(turns.clone());
        turns.in_window(&_window);
        let page = Rc::new(Self {
            number: MADE.replace(MADE.get() + 1),
            turns,
            view,
            from,
            app: Arc::downgrade(app),
            on_screen: Cell::new(true),
            behind: Cell::default(),
            _window,
        });
        PAGES.with_borrow_mut(|pages| pages.push(Rc::downgrade(&page)));
        // It has no size to be laid out in yet, but its fields can be made.
        page.from.describe();
        page.from.changed.set(true);
        page.from.tell();
        make();
        Some(page)
    }

    pub fn searches(&self, on: bool) {
        if self.from.searching.replace(on) != on {
            self.news();
        }
    }

    pub fn on_screen(&self, on: bool) {
        self.on_screen.set(on);
        if on && self.behind.take() {
            self.news();
        }
    }

    pub fn froze(&self, picture: Vec<u8>) {
        let number = self.number;
        elsewhere(move || {
            let read = phone_ui::read_picture(&picture, 2000);
            system::on_main(move || {
                DRAWN.with_borrow_mut(|drawn| drawn.freeze(read));
                if let Some(page) = numbered(number) {
                    page.news();
                }
            });
        });
    }

    fn news(&self) {
        if !self.on_screen.get() {
            self.behind.set(true);
            return;
        }
        self.from.changed.set(true);
        self.from.halves.set(system::halves());
        self.turns.raise(|_| Vec::new(), system::now());
        self.view.look();
    }
}

fn numbered(number: u64) -> Option<Rc<Page>> {
    pages().into_iter().find(|page| page.number == number)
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
    type Effect = Then;

    fn step(&mut self, action: Do) -> Vec<Then> {
        match &action {
            Do::Fold(name) => {
                let mut unfolded = self.0.unfolded.borrow_mut();
                if !unfolded.remove(name) {
                    unfolded.insert(name.clone());
                }
                self.0.changed.set(true);
            }
            Do::EndSearch(_) => {
                self.0.searching.set(false);
                self.0.changed.set(true);
            }
            _ => {}
        }
        vec![Then::Does(action)]
    }

    fn stands_in(&mut self, around: &Around) -> Vec<Then> {
        self.0.stands_in(around);
        vec![Then::Tells]
    }

    /// What only the core hears changes the page with the screen that comes
    /// of it, if at all.
    fn stays(&mut self) -> bool {
        !self.0.changed.get()
    }

    fn screen(&self, _: &Around) -> El<Do> {
        self.0.describe().unwrap_or_else(nothing)
    }

    fn stands_until(&self, now: Time) -> Option<Time> {
        let clock = self.0.now().ms();
        let more = phone_ui::stands_for(&self.0.screen.borrow(), &self.0.place, clock)?;
        Some(now + more)
    }

    fn carry_out(&mut self, then: Then, window: &dyn Window) {
        self.0.tell();
        if let Then::Does(does) = then {
            self.does(does, window);
        }
    }
}

/// What a page has done once it is described anew.
pub enum Then {
    /// The app is told what is its to draw.
    Tells,
    /// That first, and then this.
    Does(Do),
}

impl Shows {
    fn does(&self, does: Do, window: &dyn Window) {
        let host = &self.0.host;
        if does.finishes_words() {
            host.finishes_writing();
        }
        match does {
            Do::Core(intent) => {
                let leaves = leaves_field(&intent);
                let picture = match &intent {
                    PhoneIntent::Act(Act::Feed(_, FeedAct::Fetch(key))) => Some(key.clone()),
                    _ => None,
                };
                host.does(intent);
                if leaves {
                    host.leaves_field();
                }
                if let Some(key) = picture {
                    DRAWN.with_borrow_mut(|drawn| drawn.wants(key));
                    make();
                }
            }
            Do::Open(url) => host.opens(url),
            Do::Copy(text) => window.ask(Ask::Copy(Clip {
                text: Some(text),
                ..Clip::default()
            })),
            Do::PickPhotos(field) => host.picks(true, field),
            Do::PickFiles(field) => host.picks(false, field),
            Do::Report => host.reports(),
            Do::Clear(field) => host.clears(field),
            Do::EndSearch(then) => {
                host.search_ended();
                if let Some(then) = then {
                    self.does(*then, window);
                }
            }
            Do::Fold(_) | Do::Web { .. } => {}
        }
    }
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
