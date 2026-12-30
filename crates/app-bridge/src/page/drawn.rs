//! A page: what [`phone_ui`] makes of the core's screen, and what a press on
//! it does. The same on every phone; what is the system's own is asked of
//! `system`.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use app_core::composer::ComposerAct;
use app_core::feed::FeedAct;
use app_core::kit::HostNews;
use app_core::review::ReviewAct;
use app_core::{Act, Tool};
use app_phone::{PhoneIntent, PhonePage, PhonePlace, PhoneScreen};
use gui::el::{El, Offer, nothing};
use gui::geom::Rect;
use gui::turns::{App, Turns};
use gui::window::{Around, Ask, Clip, Time, Window};
use jiff::Timestamp;
use phone_ui::bar::{Bar, Button, Choice, Does, On, Shows as Seen, bar};
use phone_ui::{Do, Drawn, FromApp, Hosts, Kept, Look, Made, Now, WebNow, Written};

use super::newest::Newest;
use super::workers::Workers;
use super::{
    BarAct, BarButton, BarChanged, BarChoice, BarParent, BarPull, BarShows, DrawnBar, DrawnField,
    DrawnHosts, DrawnSheet, PageHost, WebStands, system,
};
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
    /// And the bar.
    bar: RefCell<Option<Bar>>,
    /// The page's own number.
    number: u64,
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
    attached: Cell<bool>,
    /// How large code was as two fingers came down to size it.
    pinched_from: Cell<Option<f32>>,
    web: RefCell<WebNow>,
    /// What goes with the message is being picked.
    attaching: Cell<bool>,
}

impl From {
    fn now(&self) -> Now {
        Now {
            at: Timestamp::now().to_zoned(system::zone()),
            halves: self.halves.get(),
        }
    }

    fn describe(&self) -> Option<El<Do>> {
        self.changed.set(false);
        let around = self.around.get()?;
        let described = DRAWN.with_borrow(|drawn| {
            let app = FromApp {
                around: &around,
                ground: phone_ui::ground(&self.place),
                look: &self.look.borrow(),
                now: &self.now(),
                drawn,
                kept: &self.kept,
                searching: self.searching.get(),
                attaching: self.attaching.get(),
                unfolded: &self.unfolded.borrow(),
                attached: self.attached.get(),
                pinching: self.pinched_from.get().is_some(),
                web: self.web.borrow().clone(),
            };
            phone_ui::page(&self.screen.borrow(), &self.place, &app)
        });
        let (page, fields) = described?;
        self.described.replace(Some(fields));
        Some(page)
    }

    /// Takes in a newer screen, and says whether it is another to look at:
    /// much of what the core is told changes nothing on it, such as each row
    /// a reader scrolls past. The core drops a page or a sheet before the
    /// phone has slid it away: until then it shows what it last did.
    fn takes(&self, screen: &Arc<PhoneScreen>) -> bool {
        if !phone_ui::has(screen, &self.place) {
            return false;
        }
        let was = self.screen.replace(screen.clone());
        !Arc::ptr_eq(&was, screen) && *was != **screen
    }

    /// Tells the app what is its to draw, if that is not what it was.
    fn tell(&self) {
        let Some(fields) = self.described.take() else {
            return;
        };
        self.tell_bar();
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
            web: self.web.borrow().clone(),
        };
        let bar = bar(&self.screen.borrow(), &self.place, &phone);
        if self.bar.borrow().as_ref() != Some(&bar) {
            self.bar.replace(Some(bar.clone()));
            self.host.bar(DrawnBar::of(bar, self.number));
        }
    }

    fn stands_in(&self, around: &Around) {
        if self.around.replace(Some(*around)) == Some(*around) {
            return;
        }
        self.changed.set(true);
        self.halves.set(system::halves());
        if self.look.borrow().text != around.phone.text {
            self.look.replace(look(around.phone.text));
        }
    }
}

fn look(text: f32) -> Rc<Look> {
    let mut look = system::look(text);
    if let Some(size) = CODE_SIZE.get() {
        look.code_size = size;
    }
    Rc::new(look)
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
        tall: sheet.tall,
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
    /// How large two fingers last left code, on every page of it.
    static CODE_SIZE: Cell<Option<f32>> = const { Cell::new(None) };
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
        if !phone_ui::draws(&screen, &place) {
            return None;
        }
        let number = MADE.replace(MADE.get() + 1);
        let from = Rc::new(From {
            number,
            bar: RefCell::default(),
            place,
            host,
            described: RefCell::default(),
            fields: RefCell::default(),
            screen: RefCell::new(screen),
            kept: Kept::default(),
            changed: Cell::new(true),
            around: Cell::default(),
            look: RefCell::new(look(1.0)),
            halves: Cell::new(system::halves()),
            unfolded: RefCell::default(),
            searching: Cell::default(),
            attached: Cell::default(),
            pinched_from: Cell::default(),
            web: RefCell::default(),
            attaching: Cell::default(),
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
        // It has no size to be laid out in yet, but its fields can be made.
        page.from.describe();
        page.from.changed.set(true);
        page.from.tell();
        make();
        Some(page)
    }

    pub fn on_screen(&self, on: bool) {
        self.on_screen.set(on);
        if !on {
            self.turns.leave(system::now());
            self.view.look();
        } else if self.behind.take() {
            self.news();
        }
    }

    pub fn hosts(&self) -> Option<DrawnHosts> {
        let hosts = phone_ui::hosts(&self.from.place)?;
        let number = hosts.number();
        Some(match hosts {
            Hosts::Keys(chat, view) => DrawnHosts::Keys { number, chat, view },
            Hosts::Web(chat, page) => DrawnHosts::Web { number, chat, page },
        })
    }

    pub fn web_stands(&self, now: WebStands) {
        let WebStands {
            title,
            back,
            forward,
            loading,
        } = now;
        let now = WebNow {
            title,
            back,
            forward,
            loading,
        };
        if *self.from.web.borrow() != now {
            self.from.web.replace(now);
            self.news();
        }
    }

    pub fn attached(&self, on: bool) {
        if self.from.attached.replace(on) != on {
            self.news();
        }
    }

    pub fn takes_pinch(&self) -> bool {
        phone_ui::takes_pinch(&self.from.place)
    }

    /// Two fingers have code `scale` times as large as it was when they came
    /// down. Says how large that is.
    pub fn pinched(&self, scale: f32, lifted: bool) -> f32 {
        let from = self.from.pinched_from.get();
        let from = from.unwrap_or_else(|| self.from.look.borrow().code_size);
        self.from.pinched_from.set((!lifted).then_some(from));
        let size = phone_ui::code_at(from * scale);
        code_is(size);
        self.news();
        size
    }

    /// What was picked from is put away.
    pub fn attach_closed(&self) {
        if self.from.attaching.replace(false) {
            self.news();
        }
    }

    /// Where the message's box stands, in points of the page.
    pub fn message_box(&self) -> Option<Rect> {
        self.turns.stood(phone_ui::message_box())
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

/// Has every page draw code this large.
pub fn code_is(size: f32) {
    if CODE_SIZE.replace(Some(size)) == Some(size) {
        return;
    }
    for page in pages() {
        let text = page.from.look.borrow().text;
        page.from.look.replace(look(text));
        page.news();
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
            pastes: it.does == Offer::Ready(Do::Paste),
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
            path: bar.path,
            changed: bar.changed.map(BarChanged::from),
            large: bar.large,
            searches: bar.searches,
            pulls: bar.pulls.map(|it| BarPull {
                act: act(it.does),
                going: it.going,
            }),
            opens: bar.opens.map(act),
            leaves: bar.leaves.map(act),
            start: bar.start.into_iter().map(button).collect(),
            end: bar.end.into_iter().map(button).collect(),
            parent: bar.parent.map(|it| BarParent {
                said: it.said,
                waits: it.waits,
                act: offered(it.does),
            }),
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
            called: written.called,
            secret: written.secret,
            hides_keys: written.hides_keys,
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
            Do::Search => {
                self.0.searching.set(true);
                self.0.changed.set(true);
            }
            Do::Attach(_) => {
                self.0.attaching.set(true);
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

    /// Only the address of a web page is asked after so far.
    fn keys_go(&self, _: bool) -> Option<Do> {
        let web = matches!(
            self.0.place,
            PhonePlace::Page(PhonePage::Tool(_, Tool::Page(_)))
        );
        web.then_some(Do::KeysAt(None))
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
            Do::Attach(field) => host.attaches(field),
            Do::Report => host.reports(),
            Do::Clear(field) => host.clears(field),
            Do::EndSearch(then) => {
                if let Some(then) = then {
                    self.does(*then, window);
                }
            }
            Do::Web { forward } => host.turns_web(forward),
            Do::Paste => host.pastes(),
            Do::KeysAt(at) => host.hears(HostNews::Keys { at, asked: None }),
            Do::Fold(_) | Do::Search => {}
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
