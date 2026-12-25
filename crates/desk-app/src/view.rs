//! The core and its screen, and each window's view of them.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use app_core::kit::{Effect, KeysTarget};
use app_core::message::MessageAct;
use app_core::new_agent::NewAgentAct;
use app_core::{Act, ByteKey, Page};
use app_desk::{DeskCore, DeskIntent, DeskScreen, Rail, Window as Which};
use app_driver::Owned;
use desk_ui::drawn::{Drawn, Made};
use desk_ui::words::Now;
use desk_ui::words::fleet::called;
use desk_ui::{Do, FromApp, Message, Nearby, OpensIn, Widths};
use gui::el::{El, Item};
use gui::geom::Size;
use gui::turns::App;
use gui::window::{Around, Clip, Time, Window};

use crate::outside::{Job, Outside};
use crate::system;

/// The core and the screen it last built, which both windows show.
pub struct Core {
    owned: Owned<DeskCore>,
    pub screen: Rc<DeskScreen>,
    drawn: Drawn,
    /// Moves with the screen and with what is made for it.
    pub made: u64,
}

impl Core {
    pub fn new(mut owned: Owned<DeskCore>) -> Self {
        let screen = owned.screen().expect("starting is a step");
        Self {
            owned,
            screen: Rc::new(screen),
            drawn: Drawn::default(),
            made: 1,
        }
    }

    /// Says what the core wants done for it.
    pub fn step(&mut self, step: impl FnOnce(&mut Owned<DeskCore>)) -> Vec<Effect> {
        step(&mut self.owned);
        // Much of what the core is told changes nothing on screen: where the
        // reader is, and what an agent they do not follow goes on to say. The
        // place they read at is kept all the same, for a list made anew.
        if let Some(screen) = self.owned.screen() {
            let same = screen == *self.screen;
            self.screen = Rc::new(screen);
            self.made += u64::from(!same);
        }
        self.owned.effects()
    }

    /// What is still to be made for the screen.
    fn work(&mut self) -> Vec<Job> {
        let work = self.drawn.work(&self.screen, self.owned.app());
        let faces = self.drawn.faces.wanted(&self.screen);
        let faces = faces.into_iter().map(Job::Face);
        work.into_iter().map(Job::Draw).chain(faces).collect()
    }

    /// The core, to read what is too large to be on its screen.
    pub fn app(&self) -> &DeskCore {
        self.owned.app()
    }
}

/// The core's screen, by its number, and what is known of this device.
#[derive(PartialEq)]
struct MadeFrom(u64, Nearby, OpensIn);

/// What one window shows of it.
pub struct View {
    core: Rc<RefCell<Core>>,
    outside: Rc<Outside>,
    which: Which,
    widths: Widths,
    /// The shortcuts are listed over it.
    shortcuts: bool,
    /// What has the keyboard in its window.
    pub keys: Option<KeysTarget>,
    /// What its screen was last made from, besides how the window stands and
    /// what it keeps itself.
    from: RefCell<Option<MadeFrom>>,
    /// All it was told since was for the core.
    only_core: bool,
}

impl View {
    pub fn new(core: Rc<RefCell<Core>>, outside: Rc<Outside>, which: Which) -> Self {
        Self {
            widths: outside.widths(),
            core,
            outside,
            which,
            shortcuts: false,
            keys: None,
            from: RefCell::default(),
            only_core: false,
        }
    }

    fn made_from(&self) -> MadeFrom {
        let (made, outside) = (self.core.borrow().made, &self.outside);
        MadeFrom(made, outside.nearby(), outside.opens.borrow().clone())
    }

    fn desk(&self) -> Rc<DeskScreen> {
        self.core.borrow().screen.clone()
    }

    pub fn step(&mut self, step: impl FnOnce(&mut Owned<DeskCore>)) -> Vec<Job> {
        self.only_core = true;
        let effects = self.core.borrow_mut().step(step);
        self.jobs(effects)
    }

    fn jobs(&self, effects: Vec<Effect>) -> Vec<Job> {
        let effects = effects.into_iter().map(Job::Core);
        effects.chain(self.core.borrow_mut().work()).collect()
    }

    /// Has the profile's next agent start in a folder of this device.
    fn start_in(&self, profile: &ByteKey, folder: String) -> Vec<Effect> {
        let desk = self.desk();
        let page = desk.pages.new_agent.as_ref();
        let Some(here) = page.and_then(|page| page.devices.iter().find(|it| it.here)) else {
            return Vec::new();
        };
        let start = NewAgentAct::InFolder {
            device: here.device.clone(),
            path: folder,
            in_repository: None,
        };
        let start = Act::NewAgent(profile.clone(), start);
        self.core.borrow_mut().step(|core| core.send(start.into()))
    }

    /// Tells the core where the keyboard is in its window.
    pub fn tell_keys(&mut self) -> Vec<Job> {
        let news = desk_ui::keys_news(&self.desk(), self.keys.clone());
        self.step(|core| core.host(news))
    }

    /// Puts files into a message, and has a new agent run in the folder.
    pub fn attach(
        &mut self,
        to: &Message,
        over: Option<Range<u32>>,
        clip: Clip,
        folder: Option<String>,
    ) -> Vec<Job> {
        let mut effects = match (to, folder) {
            (Message::NewAgent(profile), Some(folder)) => self.start_in(profile, folder),
            _ => Vec::new(),
        };
        let at = over.as_ref().map(|over| over.start);
        let over = over.map_or(0, |over| over.end - over.start);
        let give = |files| {
            let attach = to.write(MessageAct::Attach { files, at, over });
            self.core.borrow_mut().step(|core| core.send(attach))
        };
        effects.extend(self.outside.picked.borrow_mut().attach(clip, give));
        self.jobs(effects)
    }

    pub fn drawn(&mut self, made: Made) -> Vec<Job> {
        let mut core = self.core.borrow_mut();
        let core = &mut *core;
        core.drawn.take(made, &core.screen);
        core.made += 1;
        core.work()
    }

    fn does(&mut self, action: Do) -> Vec<Job> {
        match action {
            Do::Core(intent) => {
                if matches!(intent, DeskIntent::OpenPage(Page::Settings)) {
                    self.outside.settings.set(true);
                }
                View::step(self, |core| core.send(intent))
            }
            // A folder among them is where the agent is to run, and telling
            // which is one takes the disk.
            Do::Attach {
                to: Message::NewAgent(_),
                ref clip,
                ..
            } if !clip.files.is_empty() => vec![Job::Do(action)],
            Do::Attach { to, over, clip } => self.attach(&to, over, clip, None),
            // Once the turn is over, and the menu it was chosen from is gone.
            Do::Report => {
                self.outside.report.set(Some(self.which));
                Vec::new()
            }
            Do::Shortcuts => {
                self.shortcuts = !self.shortcuts;
                Vec::new()
            }
            Do::KeysAt(at) => {
                self.keys = at;
                match self.outside.typed_in.get() == self.which {
                    true => self.tell_keys(),
                    false => Vec::new(),
                }
            }
            Do::OpenIn(editor, then) => {
                self.outside.open_in(editor);
                self.does(*then)
            }
            Do::Widths(widths) => {
                self.widths = widths;
                vec![Job::Do(action)]
            }
            other => vec![Job::Do(other)],
        }
    }
}

impl App for View {
    type Action = Do;
    type Effect = Job;

    fn step(&mut self, action: Do) -> Vec<Job> {
        // The other window and all that follows the core look at it again.
        system::wake();
        self.does(action)
    }

    fn stays(&mut self) -> bool {
        std::mem::take(&mut self.only_core)
            && self.from.borrow().as_ref() == Some(&self.made_from())
    }

    fn screen(&self, around: &Around) -> El<Do> {
        self.from.replace(Some(self.made_from()));
        let (core, frozen) = (self.core.borrow(), self.outside.frozen());
        let pages = self.outside.pages.now();
        let app = FromApp {
            around,
            widths: self.widths,
            now: &Now {
                at: self.outside.reach.moment(),
                halves: system::halves(),
            },
            drawn: &core.drawn,
            pages: &pages,
            opens: &self.outside.opens.borrow(),
            frozen: frozen.as_ref(),
            nearby: self.outside.nearby(),
            shortcuts: self.shortcuts,
        };
        desk_ui::screen(&core.screen, self.which, &app)
    }

    fn stands_until(&self, now: Time) -> Option<Time> {
        let moment = self.outside.reach.moment().timestamp().as_millisecond();
        let more = desk_ui::stands_for(&self.desk(), self.which, moment)?;
        Some(now + more)
    }

    fn stands_in(&mut self, around: &Around) -> Vec<Job> {
        let only_core = self.only_core;
        let news = desk_ui::news(&self.desk(), self.which, around, self.widths);
        let jobs = news.map_or_else(Vec::new, |news| App::step(self, news));
        self.only_core = only_core;
        jobs
    }

    fn menus(&self) -> Vec<Item<Do>> {
        let opens = self.outside.opens.borrow();
        desk_ui::menus(
            &self.desk(),
            self.which,
            system::name(),
            &opens,
            self.shortcuts,
        )
    }

    fn keys_go(&self, somewhere: bool) -> Option<Do> {
        Some(Do::KeysAt(somewhere.then_some(KeysTarget::Other)))
    }

    fn title(&self) -> String {
        let desk = self.desk();
        let chat = desk.frame.chat.as_ref().and_then(|id| desk.chats.get(id));
        match self.which {
            Which::Settings => "Settings".to_owned(),
            Which::Main => match chat.filter(|_| desk.frame.rail == Rail::Agents) {
                Some(chat) => called(&chat.agent.name).to_owned(),
                None => system::name().to_owned(),
            },
        }
    }

    fn least(&self) -> Size {
        desk_ui::least(&self.desk(), self.which)
    }

    fn carry_out(&mut self, job: Job, window: &dyn Window) {
        self.outside.carry_out(job, window, &self.core.borrow());
    }
}
