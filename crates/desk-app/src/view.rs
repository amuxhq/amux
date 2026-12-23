//! The core and its screen, and each window's view of them.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use app_core::ByteKey;
use app_desk::{DeskCore, DeskScreen, Rail, Window as Which};
use app_driver::Owned;
use desk_ui::Do;
use desk_ui::pictures::{Pictures, Read};
use gui::el::{El, Item};
use gui::geom::{Size, size};
use gui::turns::App;
use gui::window::{Around, Time, Window};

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
    pub fn step(&mut self, step: impl FnOnce(&mut Owned<DeskCore>)) -> Vec<Job> {
        step(&mut self.owned);
        if let Some(screen) = self.owned.screen() {
            self.screen = Rc::new(screen);
            self.made += 1;
        }
        let mut jobs: Vec<Job> = self.owned.effects().into_iter().map(Job::Core).collect();
        for key in self.pictures.unread(&self.screen) {
            if let Some(bytes) = self.app().blob(&key.0) {
                jobs.push(Job::ReadPicture(key, bytes));
            }
        }
        jobs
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
}

impl View {
    pub fn new(core: Rc<RefCell<Core>>, outside: Rc<Outside>, which: Which) -> Self {
        Self {
            core,
            outside,
            which,
        }
    }

    fn desk(&self) -> Rc<DeskScreen> {
        self.core.borrow().screen.clone()
    }

    pub fn step(&mut self, step: impl FnOnce(&mut Owned<DeskCore>)) -> Vec<Job> {
        self.core.borrow_mut().step(step)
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
            other => vec![Job::Do(other)],
        }
    }

    fn screen(&self, around: &Around, _: Time) -> El<Do> {
        match self.which {
            Which::Main => {
                let core = self.core.borrow();
                desk_ui::screen(&core.screen, around, now_ms(), &core.pictures)
            }
            Which::Settings => desk_ui::settings(&self.desk()),
        }
    }

    fn stands_until(&self, now: Time) -> Option<Time> {
        let more: Option<Duration> = match self.which {
            Which::Main => desk_ui::stands_for(&self.desk(), now_ms()),
            Which::Settings => None,
        };
        Some(now + more?)
    }

    fn menus(&self) -> Vec<Item<Do>> {
        desk_ui::menus(&self.desk(), NAME, cfg!(target_os = "macos"))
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
