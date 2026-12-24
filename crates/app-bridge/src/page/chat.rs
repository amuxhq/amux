//! A chat's page: the core's screen drawn by [`phone_ui`], and what a press
//! on it does. The same on every phone; what is the system's own is asked of
//! `system`.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;

use app_core::composer::ComposerAct;
use app_core::kit::ChatId;
use app_core::review::ReviewAct;
use app_core::{Act, FieldId};
use app_phone::{PhoneIntent, PhoneScreen};
use gui::el::El;
use gui::turns::{App, Turns};
use gui::window::{Around, Ask, Clip, Time, Window};
use jiff::Zoned;
use phone_ui::{Do, Drawn, FromApp, Look, Made, Now};

use super::{DrawnField, PageHost, system};
use crate::PhoneApp;

/// What a page is drawn from. It lives beside the page's turns, since a
/// newer screen can come in the middle of one: a press goes to the core
/// and the core answers at once.
struct From {
    screen: RefCell<Arc<PhoneScreen>>,
    drawn: RefCell<Drawn>,
}

/// A page and the view it shows in.
pub struct Page {
    /// Tells it from others in what comes back to the main thread for it.
    number: u64,
    /// The number of the place the message is written in.
    pub field: u64,
    turns: Rc<Turns<Chat>>,
    pub view: system::Shown,
    from: Rc<From>,
    chat: ChatId,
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
        let was = page.from.screen.replace(screen.clone());
        if !Arc::ptr_eq(&was, screen) {
            page.news();
        }
    }
}

impl Page {
    /// `shows` puts it in a view, and says where what it asks goes.
    pub fn new(
        chat: ChatId,
        screen: Arc<PhoneScreen>,
        app: &Arc<PhoneApp>,
        host: Arc<dyn PageHost>,
        shows: impl FnOnce(Rc<Turns<Chat>>) -> (system::Shown, Rc<dyn Window>),
    ) -> Rc<Self> {
        let from = Rc::new(From {
            screen: RefCell::new(screen),
            drawn: RefCell::default(),
        });
        let field = phone_ui::number(&FieldId::Message(chat.clone()));
        let page = Chat {
            chat: chat.clone(),
            host: host.clone(),
            from: from.clone(),
            look: Rc::new(system::look(1.0)),
            halves: system::halves(),
        };
        let turns = Rc::new(Turns::new(page, phone_ui::theme()));
        turns.look(|_, ui| ui.fonts().from_system(system::Installed));
        let (view, _window) = shows(turns.clone());
        turns.in_window(&_window);
        let page = Rc::new(Self {
            number: MADE.replace(MADE.get() + 1),
            field,
            turns,
            view,
            from,
            chat,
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

    fn news(&self) {
        self.tell_fields();
        self.turns.raise(|_| Vec::new(), system::now());
        self.make();
        self.view.look();
    }

    /// Before the page is drawn, so that a field is there as its place is.
    fn tell_fields(&self) {
        let now = Now {
            at: Zoned::now(),
            halves: system::halves(),
        };
        let fields = phone_ui::written(&self.from.screen.borrow(), &self.chat, &now);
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

/// One chat, as the core last had it.
pub struct Chat {
    chat: ChatId,
    host: Arc<dyn PageHost>,
    from: Rc<From>,
    look: Rc<Look>,
    halves: bool,
}

impl App for Chat {
    type Action = Do;
    type Effect = Do;

    fn step(&mut self, action: Do) -> Vec<Do> {
        vec![action]
    }

    fn stands_in(&mut self, around: &Around) -> Vec<Do> {
        if self.look.text != around.phone.text {
            self.look = Rc::new(system::look(around.phone.text));
        }
        self.halves = system::halves();
        Vec::new()
    }

    fn screen(&self, around: &Around) -> El<Do> {
        let app = FromApp {
            around,
            look: &self.look,
            now: &self.now(),
            drawn: &self.from.drawn.borrow(),
        };
        phone_ui::chat(&self.from.screen.borrow(), &self.chat, &app)
    }

    fn stands_until(&self, now: Time) -> Option<Time> {
        let screen = self.from.screen.borrow();
        let more = phone_ui::stands_for(&screen, &self.chat, self.now().ms())?;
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
        }
    }
}

impl Chat {
    fn now(&self) -> Now {
        Now {
            at: Zoned::now(),
            halves: self.halves,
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
