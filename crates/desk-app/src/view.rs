//! The core and its screen, and each window's view of them.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use app_core::ByteKey;
use app_core::kit::Effect;
use app_core::message::MessageAct;
use app_desk::{DeskCore, DeskScreen, Rail, Window as Which};
use app_driver::Owned;
use desk_ui::pictures::{Pictures, Read};
use desk_ui::words::Now;
use desk_ui::{Do, FromApp, OpensIn, Widths};
use gui::el::{El, Item};
use gui::geom::{Size, size};
use gui::turns::App;
use gui::window::{Around, Time, Window};
use jiff::Zoned;

use crate::outside::{Job, Outside};
use crate::{NAME, system};

/// The core and the screen it last built, which both windows show.
pub struct Core {
    owned: Owned<DeskCore>,
    pub screen: Rc<DeskScreen>,
    pictures: Pictures,
    /// Moves with the screen and the pictures.
    pub made: u64,
}

impl Core {
    pub fn new(mut owned: Owned<DeskCore>) -> Self {
        let screen = owned.screen().expect("starting is a step");
        Self {
            owned,
            screen: Rc::new(screen),
            pictures: Pictures::default(),
            made: 1,
        }
    }

    /// Says what the core wants done for it.
    pub fn step(&mut self, step: impl FnOnce(&mut Owned<DeskCore>)) -> Vec<Effect> {
        step(&mut self.owned);
        if let Some(screen) = self.owned.screen() {
            self.screen = Rc::new(screen);
            self.made += 1;
        }
        self.owned.effects()
    }

    /// The pictures that came and are still to be read.
    fn unread(&mut self) -> Vec<Job> {
        let keys = self.pictures.unread(&self.screen).into_iter();
        let read = |key: ByteKey| Some(Job::ReadPicture(key.clone(), self.app().blob(&key.0)?));
        keys.filter_map(read).collect()
    }

    pub fn picture(&mut self, key: ByteKey, read: Read) {
        self.pictures.put(key, read, &self.screen);
        self.made += 1;
    }

    /// The core, to read what is too large to be on its screen.
    pub fn app(&self) -> &DeskCore {
        self.owned.app()
    }
}

/// What one window shows of it.
pub struct View {
    core: Rc<RefCell<Core>>,
    outside: Rc<Outside>,
    which: Which,
    widths: Widths,
    opens: OpensIn,
}

impl View {
    pub fn new(core: Rc<RefCell<Core>>, outside: Rc<Outside>, which: Which) -> Self {
        Self {
            widths: outside.widths(),
            opens: OpensIn {
                editor: system::editor(),
                mac: cfg!(target_os = "macos"),
            },
            core,
            outside,
            which,
        }
    }

    fn desk(&self) -> Rc<DeskScreen> {
        self.core.borrow().screen.clone()
    }

    pub fn step(&mut self, step: impl FnOnce(&mut Owned<DeskCore>)) -> Vec<Job> {
        let effects = self.core.borrow_mut().step(step);
        self.jobs(effects)
    }

    fn jobs(&self, effects: Vec<Effect>) -> Vec<Job> {
        let effects = effects.into_iter().map(Job::Core);
        effects.chain(self.core.borrow_mut().unread()).collect()
    }

    pub fn picture(&mut self, key: ByteKey, read: Read) {
        self.core.borrow_mut().picture(key, read);
    }
}

fn now_ms() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| since.as_millis() as i64)
}

impl App for View {
    type Action = Do;
    type Effect = Job;

    fn step(&mut self, action: Do, _: Time) -> Vec<Job> {
        // The other window and all that follows the core look at it again.
        system::wake();
        match action {
            Do::Core(intent) => View::step(self, |core| core.send(intent)),
            Do::Attach { to, over, clip } => {
                let at = over.as_ref().map(|over| over.start);
                let over = over.map_or(0, |over| over.end - over.start);
                let give = |files| {
                    let attach = to.write(MessageAct::Attach { files, at, over });
                    self.core.borrow_mut().step(|core| core.send(attach))
                };
                let effects = self.outside.picked.borrow_mut().attach(clip, give);
                self.jobs(effects)
            }
            // Once the turn is over, and the menu it was chosen from is gone.
            Do::Report => {
                self.outside.report.set(Some(self.which));
                Vec::new()
            }
            Do::Widths(widths) => {
                self.widths = widths;
                vec![Job::Do(action)]
            }
            other => vec![Job::Do(other)],
        }
    }

    fn screen(&self, around: &Around, _: Time) -> El<Do> {
        match self.which {
            Which::Main => {
                let (core, frozen) = (self.core.borrow(), self.outside.frozen());
                let app = FromApp {
                    around,
                    widths: self.widths,
                    now: &Now {
                        at: Zoned::now(),
                        halves: system::halves(),
                    },
                    pictures: &core.pictures,
                    opens: &self.opens,
                    frozen: frozen.as_ref(),
                };
                desk_ui::screen(&core.screen, &app)
            }
            Which::Settings => desk_ui::settings(&self.desk(), around.command),
        }
    }

    fn stands_until(&self, now: Time) -> Option<Time> {
        let more: Option<Duration> = match self.which {
            Which::Main => desk_ui::stands_for(&self.desk(), now_ms()),
            Which::Settings => None,
        };
        Some(now + more?)
    }

    fn stands_in(&mut self, around: &Around, now: Time) -> Vec<Job> {
        let news = match self.which {
            Which::Main => desk_ui::news(&self.desk(), around, self.widths),
            Which::Settings => None,
        };
        news.map_or_else(Vec::new, |news| App::step(self, news, now))
    }

    fn menus(&self) -> Vec<Item<Do>> {
        desk_ui::menus(&self.desk(), self.which, NAME, &self.opens)
    }

    fn title(&self) -> String {
        let desk = self.desk();
        let chat = desk.frame.chat.as_ref().and_then(|id| desk.chats.get(id));
        match self.which {
            Which::Settings => "Settings".to_owned(),
            Which::Main => match chat.filter(|_| desk.frame.rail == Rail::Agents) {
                Some(chat) => chat.agent.name.clone(),
                None => NAME.to_owned(),
            },
        }
    }

    fn least(&self) -> Size {
        match self.which {
            Which::Main => desk_ui::least(&self.desk()),
            Which::Settings => size(480.0, 240.0),
        }
    }

    fn carry_out(&mut self, job: Job, window: &dyn Window) {
        self.outside.carry_out(job, window, &self.core.borrow());
    }
}
