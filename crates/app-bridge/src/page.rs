//! Pages of the phone drawn by our own toolkit, in views the app puts where
//! its own would be.
//!
//! A page draws from the core's screen as it is, so nothing of it is copied
//! for the native side; what the person does goes to the app, which sends it
//! as it does what its own pages say. All of it is for the main thread.

use std::sync::Arc;

use app_core::kit::ChatId;
use app_phone::{PhoneIntent, PhoneScreen};

use crate::PhoneApp;

/// What a page has the app around it do. Called on the main thread.
#[uniffi::export(with_foreign)]
pub trait PageHost: Send + Sync {
    /// The person did something.
    fn does(&self, intent: PhoneIntent);
    /// Shows a page of the web in the person's browser.
    fn opens(&self, url: String);
    /// Asks the person which photos, or else which files, go with what they
    /// write.
    fn picks(&self, photos: bool);
    /// What is half written in the field is taken as it is: something is
    /// about to be done with its words.
    fn finishes_writing(&self);
    /// Puts the keyboard away.
    fn leaves_field(&self);
}

/// A page, for as long as the app holds it.
#[derive(uniffi::Object)]
pub struct DrawnPage {
    #[cfg(target_os = "ios")]
    held: dispatch2::MainThreadBound<ios::Held>,
}

/// Every page there is takes in a newer screen.
pub(crate) fn moved(screen: &Arc<PhoneScreen>) {
    #[cfg(target_os = "ios")]
    ios::moved(screen);
    #[cfg(not(target_os = "ios"))]
    let _ = screen;
}

impl DrawnPage {
    pub(crate) fn chat(
        chat: ChatId,
        screen: Arc<PhoneScreen>,
        app: &Arc<PhoneApp>,
        host: Arc<dyn PageHost>,
    ) -> Option<Self> {
        #[cfg(target_os = "ios")]
        return ios::chat(chat, screen, app, host).map(|held| Self { held });
        #[cfg(not(target_os = "ios"))]
        {
            let _ = (chat, screen, app, host);
            None
        }
    }
}

// Views cross as the numbers their pointers are: UniFFI knows nothing of the
// system's objects.
#[uniffi::export]
impl DrawnPage {
    /// The page's `UIScrollView`, which the page holds.
    pub fn view(&self) -> u64 {
        #[cfg(target_os = "ios")]
        return self.held.get_on_main(|it| it.pointer());
        #[cfg(not(target_os = "ios"))]
        0
    }

    /// Has the `UIView` the person writes in stand where the page has room for
    /// it. The page holds it.
    pub fn has_field(&self, view: u64) {
        #[cfg(target_os = "ios")]
        self.held.get_on_main(|it| it.has_field(view));
        #[cfg(not(target_os = "ios"))]
        let _ = view;
    }

    /// How tall that view wants to be, in points, at the width it has.
    pub fn field_tall(&self, height: f64) {
        #[cfg(target_os = "ios")]
        self.held.get_on_main(|it| it.field_tall(height));
        #[cfg(not(target_os = "ios"))]
        let _ = height;
    }

    /// That view took the keyboard, or let it go.
    pub fn field_has_keyboard(&self, has: bool) {
        #[cfg(target_os = "ios")]
        self.held.get_on_main(|it| it.field_has_keyboard(has));
        #[cfg(not(target_os = "ios"))]
        let _ = has;
    }
}

#[cfg(target_os = "ios")]
mod ios {
    use std::cell::{Cell, RefCell};
    use std::rc::{Rc, Weak};
    use std::sync::Arc;

    use app_core::{Act, FieldId};
    use app_core::composer::ComposerAct;
    use app_core::kit::ChatId;
    use app_core::review::ReviewAct;
    use app_phone::{PhoneIntent, PhoneScreen};
    use dispatch2::{DispatchQoS, DispatchQueue, GlobalQueueIdentifier, MainThreadBound};
    use gui::el::El;
    use gui::turns::{App, Turns};
    use gui::window::{Around, Ask, Clip, Time, Window};
    use gui_ios::{Scroll, View};
    use jiff::Zoned;
    use objc2::MainThreadMarker;
    use objc2::rc::Retained;
    use objc2_foundation::{NSDateFormatter, NSLocale, ns_string};
    use objc2_ui_kit::UIView;
    use phone_ui::{Do, Drawn, FromApp, Look, Made, Now};

    use super::PageHost;
    use crate::PhoneApp;

    pub struct Held {
        page: Rc<Page>,
        /// The view's end of what the page asks of it.
        _window: Rc<dyn Window>,
    }

    /// What a page is drawn from. It lives beside the page's turns, since a
    /// newer screen can come in the middle of one: a press goes to the core
    /// and the core answers at once.
    struct From {
        screen: RefCell<Arc<PhoneScreen>>,
        drawn: RefCell<Drawn>,
    }

    /// A page and the view it shows in.
    struct Page {
        /// Tells it from others in what comes back to the main thread for it.
        number: u64,
        /// The number of the place the message is written in.
        field: u64,
        turns: Rc<Turns<Chat>>,
        view: Retained<View>,
        /// Around it, and what the app is given.
        scroll: Retained<Scroll>,
        from: Rc<From>,
        app: std::sync::Weak<PhoneApp>,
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
            page.from.screen.replace(screen.clone());
            page.news();
        }
    }

    pub fn chat(
        chat: ChatId,
        screen: Arc<PhoneScreen>,
        app: &Arc<PhoneApp>,
        host: Arc<dyn PageHost>,
    ) -> Option<MainThreadBound<Held>> {
        let mtm = MainThreadMarker::new()?;
        let from = Rc::new(From {
            screen: RefCell::new(screen),
            drawn: RefCell::default(),
        });
        let field = phone_ui::number(&FieldId::Message(chat.clone()));
        let page = Chat {
            chat,
            host,
            from: from.clone(),
            look: Rc::new(Look::iphone(1.0)),
            halves: halves(),
        };
        let turns = Rc::new(Turns::new(page, phone_ui::theme()));
        turns.look(|_, ui| ui.fonts().from_system(gui_ios::Installed));
        let view = View::new(turns.clone(), mtm);
        let _window = View::window(&view);
        turns.in_window(&_window);
        let number = MADE.replace(MADE.get() + 1);
        let scroll = Scroll::around(&view);
        let page = Rc::new(Page {
            number,
            field,
            turns,
            scroll,
            view,
            from,
            app: Arc::downgrade(app),
        });
        PAGES.with_borrow_mut(|pages| pages.push(Rc::downgrade(&page)));
        page.make();
        Some(MainThreadBound::new(Held { page, _window }, mtm))
    }

    impl Page {
        fn news(&self) {
            self.turns.raise(|_| Vec::new(), gui_ios::now());
            self.make();
            self.view.look();
        }

        /// Has what takes a while made elsewhere: pictures read, code
        /// coloured.
        fn make(&self) {
            let Some(app) = self.app.upgrade() else {
                return;
            };
            let screen = self.from.screen.borrow().clone();
            let work = app.drawing(|core| self.from.drawn.borrow_mut().work(&screen, core));
            for work in work {
                let number = self.number;
                let how = GlobalQueueIdentifier::QualityOfService(DispatchQoS::UserInitiated);
                DispatchQueue::global_queue(how).exec_async(move || {
                    let made = work.run();
                    DispatchQueue::main().exec_async(move || take(number, made));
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

    impl Held {
        pub fn pointer(&self) -> u64 {
            Retained::as_ptr(&self.page.scroll) as u64
        }

        pub fn has_field(&self, view: u64) {
            // SAFETY: the app hands over a view it holds meanwhile.
            if let Some(view) = unsafe { Retained::retain(view as *mut UIView) } {
                self.page.view.host(self.page.field, view);
            }
        }

        pub fn field_tall(&self, height: f64) {
            self.page.view.tall(self.page.field, height);
        }

        pub fn field_has_keyboard(&self, has: bool) {
            self.page.view.has_keys(self.page.field, has);
        }
    }

    /// One chat, as the core last had it.
    struct Chat {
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
                self.look = Rc::new(Look::iphone(around.phone.text));
            }
            self.halves = halves();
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
            PhoneIntent::Act(
                Act::Composer(_, ComposerAct::Send) | Act::Review(_, ReviewAct::Open(_))
            )
        )
    }

    /// Whether the person has the time written as "3:04 PM" rather than
    /// "15:04".
    fn halves() -> bool {
        let locale = NSLocale::currentLocale();
        let written = NSDateFormatter::dateFormatFromTemplate_options_locale(
            ns_string!("j"),
            0,
            Some(&locale),
        );
        written.is_some_and(|written| written.to_string().contains('a'))
    }
}
