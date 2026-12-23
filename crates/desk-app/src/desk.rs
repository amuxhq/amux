//! The app as it runs: reaching amux, then the core with its windows.
//!
//! What the app does is the core's to say. This hands the core what the
//! person did and what came back, has the windows show its screen, and tells
//! it what only this device knows.

use std::cell::{Cell, OnceCell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use app_core::kit::{HostNews, Input, KeysTarget, Seed, Zone};
use app_core::reports::ReportsAct;
use app_core::{Act, ByteKey};
use app_desk::{DeskConfig, DeskCore, DeskIntent, DeskNotice, Window as Which, WindowAct};
use app_driver::{Driver, Owned, Wake};
use client::{Installation, SystemClock};
use desk_ui::{Do, Launch};
use gui::el::{El, Offer};
use gui::geom::{Size, size};
use gui::turns::{App, Turns};
use gui::window::{Around, Content, Input as Given, Time};

use crate::NAME;
use crate::attach::attach;
use crate::outside::{Leaving, Outside, Ready, Unseen};
use crate::pane::Pane;
use crate::system::{self, Opening, Window};
use crate::view::{Core, View};

/// The most of a frame that goes on what came back, at 120 a second. The
/// person's own presses and the drawing have the rest.
const PART: Duration = Duration::from_millis(3);

/// The person is said to be going on this often, not at every key.
const TOUCHED: Duration = Duration::from_secs(1);

pub struct Start {
    /// The installation's config, where it is not the usual one.
    pub config: Option<PathBuf>,
    pub kept: PathBuf,
    /// Opened only to tell of a device asking to pair: with no window.
    pub for_ask: bool,
    pub unseen: Option<Rc<Unseen>>,
}

pub struct Desk {
    start: Start,
    /// It was opened only for an ask, and the person has not opened it since.
    for_ask: Cell<bool>,
    runtime: tokio::runtime::Runtime,
    pub main: Rc<Pane>,
    pub settings: Rc<Pane>,
    windows: OnceCell<[Window; 2]>,
    launch: Rc<Turns<Starting>>,
    asked: Rc<Cell<Option<Starts>>>,
    /// The newer app that is in place of this one.
    newer: RefCell<Option<String>>,
    attached: (Sender<Attached>, Receiver<Attached>),
    pub running: OnceCell<Running>,
}

type Attached = Result<Installation, String>;

impl Desk {
    pub fn new(start: Start) -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("amux-desk")
            .enable_all()
            .build()
            .expect("threads can be started");
        let asked = Rc::new(Cell::new(None));
        let starting = || {
            let starting = Starting {
                state: Launch::Attaching,
                asked: asked.clone(),
                newer: false,
            };
            turns(starting)
        };
        let launch = starting();
        let (main, settings) = (Pane::new(launch.clone()), Pane::new(starting()));
        Self {
            for_ask: Cell::new(start.for_ask),
            start,
            runtime,
            main: Rc::new(main),
            settings: Rc::new(settings),
            windows: OnceCell::new(),
            launch,
            asked,
            newer: RefCell::default(),
            attached: channel(),
            running: OnceCell::new(),
        }
    }

    /// The window the person is in, if it is one of these.
    fn front(&self) -> Option<Which> {
        if let Some(unseen) = &self.start.unseen {
            return unseen.front.get();
        }
        match (self.main.active(), self.settings.active()) {
            (_, true) => Some(Which::Settings),
            (true, _) => Some(Which::Main),
            _ => None,
        }
    }

    /// The main window, then the settings'.
    pub fn windows(&self) -> &[Window; 2] {
        self.windows.get().expect("they are made as the app starts")
    }

    fn attach(&self) {
        let state = match self.start.config {
            Some(_) => Launch::Attaching,
            None => Launch::Installing,
        };
        self.launch_says(state);
        let (config, done) = (self.start.config.clone(), self.attached.0.clone());
        self.runtime.spawn(async move {
            let _ = done.send(attach(config.as_deref()).await);
            system::wake();
        });
    }

    /// A newer app is in place of this one: starting again starts that.
    pub fn newer(&self, version: String) {
        self.newer.replace(Some(version.clone()));
        let says = |it: &mut Starting| {
            it.newer = true;
            Vec::new()
        };
        self.launch.raise(says, system::now());
        if let Some(running) = self.running.get() {
            running.tell(|core| core.host(HostNews::Update(Some(version))));
        }
        system::wake();
    }

    fn launch_says(&self, state: Launch) {
        let says = |it: &mut Starting| {
            it.state = state;
            Vec::new()
        };
        self.launch.raise(says, system::now());
    }

    /// Amux is reached: the core starts, and its screens are in the windows.
    fn run(&self, installation: Installation) {
        let driver = Driver::new(
            installation,
            self.runtime.handle().clone(),
            Arc::new(SystemClock),
            Wake::calling(system::wake),
        );
        let config = DeskConfig {
            opened_for_ask: self.for_ask.get(),
            ..DeskConfig::default()
        };
        let owned = Owned::<DeskCore>::start(seed(), config, driver);
        if self.start.unseen.is_none() {
            let core = owned.poster();
            system::follow_crashes(move |crash| core.post(Input::Host(HostNews::Crashed(crash))));
        }
        let outside = Rc::new(Outside::new(
            owned.poster(),
            self.runtime.handle().clone(),
            self.start.kept.clone(),
            self.start.unseen.clone(),
        ));
        let core = Rc::new(RefCell::new(Core::new(owned)));
        let view = |which, pane: &Rc<Pane>, window: &Window| {
            let view = View::new(core.clone(), outside.clone(), which);
            let turns = turns(view);
            let window: Rc<dyn gui::window::Window> = match &self.start.unseen {
                #[cfg(feature = "unseen")]
                Some(unseen) => Rc::new(crate::unseen::Quiet {
                    unseen: unseen.clone(),
                    pane: pane.clone(),
                }),
                _ => Rc::new(window.clone()),
            };
            turns.in_window(&window);
            pane.put(turns.clone(), system::now());
            (turns, window)
        };
        let [main, settings] = self.windows();
        let running = Running {
            main: view(Which::Main, &self.main, main),
            settings: view(Which::Settings, &self.settings, settings),
            settings_show: Cell::new(1),
            core,
            outside,
            told: RefCell::default(),
            notices: self.start.unseen.is_none().then(system::Notices::new),
        };
        let newer = self.newer.borrow().clone();
        running.tell(|core| {
            core.host(HostNews::Version(system::version()));
            core.host(HostNews::Update(newer));
        });
        if self.running.set(running).is_err() {
            unreachable!("amux is reached once");
        }
    }

    /// Everything there is to do after anything happened.
    fn round(&self) {
        match self.asked.take() {
            Some(Starts::Again) => self.attach(),
            Some(Starts::Newer) => self.leave("start it again", || system::restart(false)),
            None => {}
        }
        while let Ok(came) = self.attached.1.try_recv() {
            match came {
                Ok(installation) => {
                    self.run(installation);
                    // One that was named may be another amux than the usual.
                    if let (None, Some(running)) = (&self.start.config, self.running.get()) {
                        running.outside.look_for_nearby(false);
                    }
                }
                // Opened with no window, it has nothing to say so in.
                Err(_) if self.for_ask.get() => system::quit(),
                Err(why) => self.launch_says(Launch::Failed(why)),
            }
        }
        let Some(running) = self.running.get() else {
            return;
        };
        running.tell_facts(self);
        while let Some(does) = running.outside.answered() {
            running.answer(does);
        }
        while let Some(ready) = running.outside.ready() {
            running.take(ready);
        }
        if running.work() {
            system::wake();
        }
        running.report(self);
        running.show_drawn();
        running.show_pages();
        running.level_settings();
        running.tell_keys(self);
        self.follow_windows(running);
        running.follow_notices(self);
        match running.outside.leaving.take() {
            Some(Leaving::Quit) => self.leave("quit", system::quit),
            Some(Leaving::Restart { quietly }) => self.leave("start it again", || {
                running.outside.files.finish();
                system::restart(quietly);
            }),
            None => {}
        }
    }

    fn leave(&self, what: &str, leave: impl FnOnce()) {
        match &self.start.unseen {
            Some(unseen) => unseen.says(format_args!("{what}")),
            None => leave(),
        }
    }

    /// Shows and hides the windows as the core says they are.
    fn follow_windows(&self, running: &Running) {
        // Setting up has a small window of its own size.
        let setting_up = {
            let screen = &running.core.borrow().screen;
            let setup = screen.pages.setup.as_ref();
            setup.is_some_and(|setup| setup.step.is_some())
        };
        self.windows()[0].compact(setting_up.then_some(SETTING_UP));
        let wanted = {
            let screen = &running.core.borrow().screen;
            let windows = &screen.frame.windows;
            [windows.main, windows.settings]
        };
        // Shown again only for the person asking: it comes in front of
        // whatever they are at.
        let asked = [false, running.outside.settings.take()];
        let unseen = self.start.unseen.as_ref();
        for (at, window) in self.windows().iter().enumerate() {
            let shown = unseen.map_or_else(|| window.shown(), |it| it.shown.get()[at]);
            match wanted[at] {
                true if asked[at] || !shown => self.show(at, true),
                false if shown => self.show(at, false),
                _ => {}
            }
        }
    }

    /// Brings one of the windows up in front of the person, or hides it.
    fn show(&self, at: usize, show: bool) {
        let window = &self.windows()[at];
        match (&self.start.unseen, show) {
            (Some(unseen), _) => unseen.show(at, window.name(), show),
            (None, true) => window.show(),
            (None, false) => window.hide(),
        }
    }
}

impl system::App for Desk {
    fn name(&self) -> &str {
        NAME
    }

    fn started(&self) {
        let open = |how: Opening, pane: &Rc<Pane>| -> Window {
            let content: Rc<dyn Content> = pane.clone();
            match self.start.unseen {
                #[cfg(feature = "unseen")]
                Some(_) => Window::unseen(how, content),
                _ => Window::open(how, content),
            }
        };
        let main = Opening {
            name: "main",
            size: size(1280.0, 820.0),
            title_row: Some(desk_ui::theme::TITLE_ROW),
        };
        let settings = Opening {
            name: "settings",
            size: size(540.0, 720.0),
            title_row: None,
        };
        let windows = [open(main, &self.main), open(settings, &self.settings)];
        if self.windows.set(windows).is_err() {
            unreachable!("an app starts once");
        }
        if !self.start.for_ask {
            self.show(0, true);
        }
        self.attach();
    }

    fn reopened(&self) {
        match self.running.get() {
            Some(running) => {
                running.tell(|core| core.send(DeskIntent::Window(WindowAct::Show)));
                // The core may have thought it open, though it was covered or
                // in the Dock.
                self.show(0, true);
            }
            // Whatever it was opened for, the person is in it now.
            None => {
                self.for_ask.set(false);
                self.show(0, true);
            }
        }
    }

    fn closed(&self, window: &Window) {
        let main = window.name() == self.windows()[0].name();
        if main && !system::STAYS {
            system::quit();
        } else if let Some(running) = self.running.get() {
            let closed = match main {
                true => WindowAct::Close,
                false => WindowAct::CloseSettings,
            };
            running.tell(move |core| core.send(DeskIntent::Window(closed)));
        }
    }

    fn quitting(&self) {
        if let Some(running) = self.running.get() {
            running.tell(Owned::quit);
            running.follow_notices(self);
            running.outside.files.finish();
        }
    }

    fn woken(&self) {
        self.round();
    }
}

pub type Shown = (Rc<Turns<View>>, Rc<dyn gui::window::Window>);

pub struct Running {
    pub main: Shown,
    pub settings: Shown,
    /// The screen the settings last showed.
    settings_show: Cell<u64>,
    pub core: Rc<RefCell<Core>>,
    outside: Rc<Outside>,
    told: RefCell<Told>,
    /// None where nobody is to be notified.
    notices: Option<system::Notices>,
}

/// What the core was last told of this device.
#[derive(Default)]
struct Told {
    active: Option<bool>,
    front: Option<Which>,
    /// How times are written on the screens.
    halves: Option<bool>,
    locked: bool,
    zone: Option<Zone>,
    touched: Option<Time>,
    keys: Option<KeysTarget>,
    /// The notices put up, by their asks' tokens.
    notices: Vec<DeskNotice>,
}

impl Running {
    /// A step of the core that no press made. What the core wants done for it
    /// is done with the main window.
    pub fn tell(&self, step: impl FnOnce(&mut Owned<DeskCore>) + 'static) {
        let now = system::now();
        self.main.0.raise(move |view| view.step(step), now);
    }

    /// Works through a part of what came back, and says whether more waits.
    fn work(&self) -> bool {
        let more = Rc::new(Cell::new(false));
        let says = more.clone();
        self.tell(move |core| says.set(core.work(PART)));
        more.get()
    }

    /// Begins a report where one was asked for, with the window as it is, and
    /// lets go of that picture once the report is gone.
    fn report(&self, desk: &Desk) {
        let writing = self.core.borrow().screen.pages.report.is_some();
        let Some(which) = self.outside.report.take() else {
            if !writing {
                self.outside.thaw();
            }
            return;
        };
        let [main, settings] = desk.windows();
        let taken = match which {
            Which::Main => main.photograph(),
            Which::Settings => settings.photograph(),
        };
        // One being written is only shown again.
        let begin = taken.filter(|_| !writing).map(|taken| {
            let frozen = self.outside.freeze(taken.pixels(), taken.scale);
            Act::Reports(ReportsAct::Begin(frozen))
        });
        self.tell(move |core| {
            core.send(DeskIntent::Window(WindowAct::Show));
            if let Some(begin) = begin {
                core.send(begin.into());
            }
        });
        // It is written over the main window.
        if which == Which::Settings {
            desk.show(0, true);
        }
        system::wake();
    }

    fn show_drawn(&self) {
        while let Ok(made) = self.outside.drawn.1.try_recv() {
            let put = move |view: &mut View| view.drawn(made);
            self.main.0.raise(put, system::now());
        }
    }

    /// Has the web pages be as the core has them, and shows what they told of
    /// themselves.
    fn show_pages(&self) {
        let screen = self.core.borrow().screen.clone();
        let open = {
            let core = self.core.borrow();
            let pages = core.app().pages();
            pages.map(|(chat, page)| (chat.clone(), page)).collect()
        };
        self.outside.pages.follow(&open, &screen);
        if self.outside.pages.moved.take() {
            self.main.0.raise(|_| Vec::new(), system::now());
        }
    }

    /// The settings show the same core, and are behind once anything else
    /// stepped it.
    fn level_settings(&self) {
        let made = self.core.borrow().made;
        if self.settings_show.replace(made) != made {
            self.settings.0.raise(|_| Vec::new(), system::now());
        }
    }

    fn tell_facts(&self, desk: &Desk) {
        let now = system::now();
        let mut told = self.told.borrow_mut();
        let front = desk.front();
        if told.active.replace(front.is_some()) != Some(front.is_some()) {
            let active = front.is_some();
            self.tell(move |core| core.host(HostNews::Active(active)));
            if active {
                self.outside.look_for_editors();
            }
        }
        // Read from the system once in a while, however often it is asked.
        let zone = Zone(jiff::tz::TimeZone::system());
        if told.zone.as_ref() != Some(&zone) {
            told.zone = Some(zone.clone());
            self.tell(|core| core.host(HostNews::Zone(zone)));
        }
        if let Some(which) = front
            && told.front.replace(which) != Some(which)
        {
            self.tell(move |core| core.send(DeskIntent::Window(WindowAct::Front(which))));
        }
        let halves = system::halves();
        if told.halves.replace(halves).is_some_and(|was| was != halves) {
            for turns in [&self.main.0, &self.settings.0] {
                turns.raise(|_| Vec::new(), now);
            }
        }
        let locked = system::locked();
        if std::mem::replace(&mut told.locked, locked) != locked {
            self.tell(move |core| core.host(HostNews::Locked(locked)));
        }
        let touched = desk.main.touched.take() | desk.settings.touched.take();
        if touched && told.touched.is_none_or(|last| now >= last + TOUCHED) {
            told.touched = Some(now);
            self.tell(|core| core.host(HostNews::Touched));
        }
    }

    /// Does what a dialog was answered with. Files picked for the message
    /// with the keyboard go where its caret is, as if they were pasted.
    fn answer(&self, does: Do) {
        let (main, now) = (&self.main.0, system::now());
        if let Do::Attach {
            to,
            over: None,
            clip,
        } = &does
        {
            let at = main.look(|_, ui| ui.keyboard_at());
            let field = KeysTarget::Field(to.field());
            if matches!(at, Some(Some(Do::KeysAt(at, _))) if at == field) {
                return main.input(Given::Pasted(clip.clone()), now);
            }
        }
        main.raise(move |view| App::step(view, does, now), now);
    }

    fn take(&self, ready: Ready) {
        match ready {
            Ready::Share(file) => self.outside.share(&file),
            Ready::Open(file) => self.outside.open_file(&file),
            Ready::Attach {
                to,
                over,
                clip,
                folder,
            } => {
                let attach = move |view: &mut View| view.attach(&to, over, clip, folder);
                self.main.0.raise(attach, system::now());
            }
        }
    }

    /// Where the keyboard is in the window in front.
    fn tell_keys(&self, desk: &Desk) {
        let open = self.core.borrow().screen.frame.windows.settings;
        let shown = match desk.front() {
            Some(Which::Settings) if open => &self.settings,
            _ => &self.main,
        };
        let (at, asked) = match shown.0.look(|_, ui| ui.keyboard_at()) {
            Some(Some(Do::KeysAt(at, asked))) => (Some(at), asked),
            Some(_) => (Some(KeysTarget::Other), None),
            None => (None, None),
        };
        let was = std::mem::replace(&mut self.told.borrow_mut().keys, at.clone());
        if was != at || asked.is_some() {
            self.tell(move |core| core.host(HostNews::Keys { at, asked }));
        }
    }

    /// The system's notices of devices asking to pair: exactly those the core
    /// lists. A notice takes no answer of its own, since pairing takes looking
    /// at the number on the other device: clicking it opens the ask.
    fn follow_notices(&self, desk: &Desk) {
        let Some(notices) = &self.notices else {
            return;
        };
        let wanted = self.core.borrow().screen.frame.notices.clone();
        let mut told = self.told.borrow_mut();
        let id = |notice: &DeskNotice| hex(&notice.ask.token);
        let is_in = |all: &[DeskNotice], one: &DeskNotice| {
            all.iter().any(|it| it.ask.token == one.ask.token)
        };
        for over in told.notices.iter().filter(|one| !is_in(&wanted, one)) {
            notices.take_back(&id(over));
        }
        for new in wanted.iter().filter(|one| !is_in(&told.notices, one)) {
            let (heading, line) = desk_ui::words::asks_to_pair(&new.ask);
            notices.post(&id(new), &heading, &line);
        }
        told.notices = wanted;
        while let Some(clicked) = notices.clicked() {
            let notice = told.notices.iter().find(|one| id(one) == clicked);
            if let Some(open) = notice.and_then(|it| it.open.ready().cloned()) {
                self.tell(|core| core.send(open));
                desk.show(0, true);
                system::wake();
            }
        }
    }
}

/// An app in the look every window here has.
fn turns<M: App>(app: M) -> Rc<Turns<M>> {
    let turns = Turns::new(app, desk_ui::theme::theme());
    turns.look(|_, ui| system::fill_in(ui.fonts()));
    Rc::new(turns)
}

fn hex(key: &ByteKey) -> String {
    key.0.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The size of the main window while setting up.
const SETTING_UP: Size = size(960.0, 580.0);

fn seed() -> Seed {
    let mut seed = Seed::default();
    aws_lc_rs::rand::fill(&mut seed).expect("this device gives random numbers");
    seed
}

/// The window before amux answers.
struct Starting {
    state: Launch,
    asked: Rc<Cell<Option<Starts>>>,
    /// A newer app is in place of this one.
    newer: bool,
}

/// What the person can do before amux answers.
#[derive(Clone, Copy, PartialEq)]
enum Starts {
    Again,
    Newer,
}

impl App for Starting {
    type Action = Starts;
    type Effect = ();

    fn step(&mut self, asked: Starts, _: Time) -> Vec<()> {
        self.asked.set(Some(asked));
        system::wake();
        Vec::new()
    }

    fn screen(&self, _: &Around, _: Time) -> El<Starts> {
        let newer = match self.newer {
            true => Offer::Ready(Starts::Newer),
            false => Offer::Hidden,
        };
        desk_ui::launch(&self.state, Starts::Again, newer)
    }

    fn title(&self) -> String {
        NAME.to_owned()
    }

    fn carry_out(&mut self, (): (), _: &dyn gui::window::Window) {}
}
