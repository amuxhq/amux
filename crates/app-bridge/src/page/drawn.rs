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
use gui::el::{El, Offer, nothing};
use gui::turns::{App, Turns};
use gui::window::{Around, Ask, Clip, Time, Window};
use jiff::Zoned;
use phone_ui::bar::{Bar, Button, Choice, Does, On, Shows as Seen, bar};
use phone_ui::{Do, Drawn, FromApp, Look, Made, Now, WebNow, Written};

use super::{
    BarAct, BarButton, BarChanged, BarChoice, BarShows, DrawnBar, DrawnField, DrawnSheet, PageHost,
    system,
};
use crate::PhoneApp;

/// What a page is drawn from. It lives beside the page's turns, since a
/// newer screen can come in the middle of one: a press goes to the core
/// and the core answers at once.
struct From {
    place: PhonePlace,
    host: Arc<dyn PageHost>,
    /// The fields the app was last told of.
    fields: RefCell<Vec<DrawnField>>,
    /// And the bar.
    bar: RefCell<Option<Bar>>,
    /// The page's own number.
    number: u64,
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
            attached: false,
            web: WebNow::default(),
        };
        phone_ui::page(&self.screen.borrow(), &self.place, &app)
    }

    /// Takes in a newer screen, and says whether it did. The core drops a page
    /// or a sheet before the phone has slid it away: until then it shows what
    /// it last did.
    fn takes(&self, screen: &Arc<PhoneScreen>) -> bool {
        phone_ui::has(screen, &self.place)
            && !Arc::ptr_eq(&self.screen.replace(screen.clone()), screen)
    }

    /// Tells the app what is its to draw, before the page is drawn, so that a
    /// field is there as its place is.
    fn tell(&self) {
        self.tell_bar();
        let Some((_, fields)) = self.page() else {
            return;
        };
        let fields: Vec<_> = fields.into_iter().map(DrawnField::from).collect();
        if *self.fields.borrow() != fields {
            self.fields.replace(fields.clone());
            self.host.writes_in(fields);
        }
    }

    fn tell_bar(&self) {
        let phone = On {
            look: &self.look.borrow(),
            now: &self.now(),
            searching: self.searching.get(),
        };
        let bar = bar(&self.screen.borrow(), &self.place, &phone);
        if self.bar.borrow().as_ref() != Some(&bar) {
            self.bar.replace(Some(bar.clone()));
            self.host.bar(DrawnBar::of(bar, self.number));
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
        let number = MADE.replace(MADE.get() + 1);
        let from = Rc::new(From {
            number,
            bar: RefCell::default(),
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
        let (view, _window) = shows(turns.clone());
        turns.in_window(&_window);
        let page = Rc::new(Self {
            number,
            turns,
            view,
            from,
            app: Arc::downgrade(app),
            on_screen: Cell::new(true),
            behind: Cell::default(),
            _window,
        });
        PAGES.with_borrow_mut(|pages| pages.push(Rc::downgrade(&page)));
        page.from.tell();
        page.make();
        Some(page)
    }

    pub fn on_screen(&self, on: bool) {
        self.on_screen.set(on);
        if !on {
            self.turns.leave(system::now());
        } else if self.behind.take() {
            self.news();
        }
    }

    pub fn froze(&self, picture: Vec<u8>) {
        let number = self.number;
        system::elsewhere(move || {
            let read = phone_ui::read_picture(&picture, 2000);
            system::on_main(move || {
                if let Some(page) = numbered(number) {
                    page.from.drawn.borrow_mut().freeze(read);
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
        self.from.tell();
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
                let made = work.run(system::still);
                system::on_main(move || take(number, made));
            });
        }
    }
}

fn numbered(number: u64) -> Option<Rc<Page>> {
    pages().into_iter().find(|page| page.number == number)
}

pub fn does(number: u64, does: Do) {
    if let Some(page) = numbered(number) {
        page.turns.raise(move |it| it.step(does), system::now());
        page.view.look();
    }
}

fn take(number: u64, made: Made) {
    if let Some(page) = numbered(number) {
        let screen = page.from.screen.borrow().clone();
        page.from.drawn.borrow_mut().take(made, &screen);
        page.news();
    }
}

impl DrawnBar {
    pub fn of(bar: Bar, page: u64) -> Self {
        let act = |does| Arc::new(BarAct { does: (page, does) });
        let offered = |does| match does {
            Offer::Ready(does) => Some(act(does)),
            Offer::Hidden | Offer::Off(_) => None,
        };
        let choice = |it: Choice| BarChoice {
            shows: it.shows.into(),
            name: it.name,
            more: it.more,
            ticked: it.ticked,
            warns: it.warns,
            act: offered(it.does),
        };
        let button = |it: Button| {
            let (act, choices) = match it.does {
                Does::Press(does) => (offered(does), Vec::new()),
                Does::Menu(parts) => {
                    let parts = parts.into_iter();
                    let parts = parts.map(|part| part.into_iter().map(choice).collect());
                    (None, parts.collect())
                }
            };
            BarButton {
                shows: it.shows.into(),
                name: it.name,
                act,
                choices,
            }
        };
        Self {
            title: bar.title,
            under: bar.under,
            changed: bar.changed.map(BarChanged::from),
            large: bar.large,
            opens: bar.opens.map(act),
            start: bar.start.into_iter().map(button).collect(),
            end: bar.end.into_iter().map(button).collect(),
        }
    }
}

impl std::convert::From<[u32; 2]> for BarChanged {
    fn from([added, removed]: [u32; 2]) -> Self {
        Self { added, removed }
    }
}

impl std::convert::From<Seen> for BarShows {
    fn from(shows: Seen) -> Self {
        match shows {
            Seen::Icon(name) => Self::Icon {
                name: name.to_owned(),
            },
            Seen::Account(who) => Self::Account {
                name: who.name,
                picture: who.picture,
                signed_in: who.signed_in,
            },
            Seen::Changed(of) => Self::Changed { of: of.into() },
        }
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
            Do::Search => self.0.searching.set(true),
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
        let clock = self.0.now().ms();
        let more = phone_ui::stands_for(&self.0.screen.borrow(), &self.0.place, clock)?;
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
            Do::Report => host.reports(),
            Do::Clear(field) => host.clears(field),
            // There may be a field in what was folded.
            Do::Fold(_) | Do::Search => self.0.tell(),
            Do::ReviewMap => host.shows_review_map(),
            Do::EndSearch(then) => {
                self.0.tell();
                if let Some(then) = then {
                    self.carry_out(*then, window);
                }
            }
            Do::Web { .. } => {}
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
