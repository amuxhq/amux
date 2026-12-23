//! Pages of the phone drawn by our own toolkit, in views the app puts where
//! its own would be.
//!
//! A page draws from the core's screen as it is, so nothing of it is copied
//! for the native side; what the person does goes to the app, which sends it
//! as it does what its own pages say. All of it is for the main thread.

use std::sync::Arc;

use app_core::kit::ChatId;
use app_phone::{PhoneIntent, PhoneScreen};

/// What a page has the app around it do.
#[uniffi::export(with_foreign)]
pub trait PageHost: Send + Sync {
    /// The person did something. Called on the main thread.
    fn does(&self, intent: PhoneIntent);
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
        host: Arc<dyn PageHost>,
    ) -> Option<Self> {
        #[cfg(target_os = "ios")]
        return ios::chat(chat, screen, host).map(|held| Self { held });
        #[cfg(not(target_os = "ios"))]
        {
            let _ = (chat, screen, host);
            None
        }
    }
}

// Views cross as the numbers their pointers are: UniFFI knows nothing of the
// system's objects.
#[uniffi::export]
impl DrawnPage {
    /// The page's `UIView`, which the page holds.
    pub fn view(&self) -> u64 {
        #[cfg(target_os = "ios")]
        return self.held.get_on_main(|it| it.pointer());
        #[cfg(not(target_os = "ios"))]
        0
    }

    /// Has a `UIView` of the app's stand at the foot of the page. The page
    /// holds it.
    pub fn stand_at_foot(&self, view: u64) {
        #[cfg(target_os = "ios")]
        self.held.get_on_main(|it| it.stand_at_foot(view));
        #[cfg(not(target_os = "ios"))]
        let _ = view;
    }

    /// How tall that view wants to be, in points, at the width it has.
    pub fn foot_tall(&self, height: f64) {
        #[cfg(target_os = "ios")]
        self.held.get_on_main(|it| it.foot_tall(height));
        #[cfg(not(target_os = "ios"))]
        let _ = height;
    }
}

#[cfg(target_os = "ios")]
mod ios {
    use std::cell::RefCell;
    use std::rc::{Rc, Weak};
    use std::sync::Arc;

    use app_core::kit::{ChatId, Shared};
    use app_core::{Row, RowKind};
    use app_phone::PhoneScreen;
    use dispatch2::MainThreadBound;
    use gui::color::Shade;
    use gui::el::{El, column, hosted, row, space, words};
    use gui::list::{RowId, list};
    use gui::text::{Type, span};
    use gui::turns::{App, Turns};
    use gui::ui::Theme;
    use gui::window::{Around, Window};
    use gui_ios::View;
    use objc2::MainThreadMarker;
    use objc2::rc::Retained;
    use objc2_ui_kit::UIView;

    use super::PageHost;

    const FOOT: u64 = 1;
    const GROUND: Shade = Shade::hex(0xFFFFFF, 0x000000);
    const TEXT: Shade = Shade::hex(0x18181B, 0xF5F5F5);
    const QUIET: Shade = Shade::hex(0x71717B, 0xA1A1A1);
    const WELL: Shade = Shade::hex(0xEBEBED, 0x1E1E1E);

    pub struct Held {
        turns: Rc<Turns<Chat>>,
        view: Retained<View>,
        /// The view's end of what the page asks of it.
        _window: Rc<dyn Window>,
    }

    thread_local! {
        /// Every page there is, with the view it shows in.
        static PAGES: RefCell<Vec<(Weak<Turns<Chat>>, objc2::rc::Weak<View>)>> =
            RefCell::default();
    }

    pub fn moved(screen: &Arc<PhoneScreen>) {
        let pages = PAGES.with_borrow_mut(|pages| {
            pages.retain(|(turns, _)| turns.strong_count() > 0);
            let there = pages
                .iter()
                .filter_map(|(turns, view)| Some((turns.upgrade()?, view.load()?)));
            there.collect::<Vec<_>>()
        });
        for (turns, view) in pages {
            let screen = screen.clone();
            turns.raise(move |chat| chat.moved(screen), gui_ios::now());
            view.look();
        }
    }

    pub fn chat(
        chat: ChatId,
        screen: Arc<PhoneScreen>,
        host: Arc<dyn PageHost>,
    ) -> Option<MainThreadBound<Held>> {
        let mtm = MainThreadMarker::new()?;
        let page = Chat { chat, screen, host };
        let turns = Rc::new(Turns::new(page, theme()));
        turns.look(|_, ui| ui.fonts().from_system(gui_ios::Installed));
        let view = View::new(turns.clone(), mtm);
        let window = View::window(&view);
        turns.in_window(&window);
        PAGES.with_borrow_mut(|pages| {
            pages.push((Rc::downgrade(&turns), objc2::rc::Weak::from_retained(&view)));
        });
        let _window = window;
        Some(MainThreadBound::new(
            Held {
                turns,
                view,
                _window,
            },
            mtm,
        ))
    }

    impl Held {
        pub fn pointer(&self) -> u64 {
            let _ = &self.turns;
            Retained::as_ptr(&self.view) as u64
        }

        pub fn stand_at_foot(&self, view: u64) {
            // SAFETY: the app hands over a view it holds meanwhile.
            if let Some(view) = unsafe { Retained::retain(view as *mut UIView) } {
                self.view.host(FOOT, view);
            }
        }

        pub fn foot_tall(&self, height: f64) {
            self.view.tall(FOOT, height);
        }
    }

    /// One chat, as the core last had it.
    pub struct Chat {
        chat: ChatId,
        screen: Arc<PhoneScreen>,
        host: Arc<dyn PageHost>,
    }

    impl Chat {
        fn moved(&mut self, screen: Arc<PhoneScreen>) -> Vec<app_phone::PhoneIntent> {
            self.screen = screen;
            Vec::new()
        }
    }

    impl App for Chat {
        type Action = app_phone::PhoneIntent;
        type Effect = app_phone::PhoneIntent;

        fn step(&mut self, action: Self::Action) -> Vec<Self::Effect> {
            vec![action]
        }

        fn screen(&self, around: &Around) -> El<Self::Action> {
            let [top, right, bottom, left] = around.clear();
            let Some(chat) = self.screen.chats.get(&self.chat) else {
                return column([]);
            };
            let rows = list("rows", chat.rows.clone(), |it| RowId::of(&it.id), line)
                .follows()
                .el()
                .pads([top + 8.0, right + 16.0, 12.0, left + 16.0]);
            let foot = hosted(FOOT).id("foot");
            column([
                rows,
                column([foot]).pads([0.0, right + 12.0, bottom + 10.0, left + 12.0]),
            ])
            .fill(GROUND)
        }

        fn carry_out(&mut self, intent: Self::Effect, _: &dyn Window) {
            self.host.does(intent);
        }
    }

    fn line(it: &Shared<Row>) -> El<app_phone::PhoneIntent> {
        let said = |parts: &[ui_format::ProsePart]| {
            let parts = parts.iter().filter_map(|it| it.source());
            parts.collect::<Vec<_>>().join("\n")
        };
        let reading = Type::words(16.0);
        let what = match &it.kind {
            RowKind::Prompt { text, .. } => row([
                space(),
                column([words(span(said(text), reading, TEXT))])
                    .pad_xy(14.0, 10.0)
                    .fill(WELL)
                    .round(18.0)
                    .most_width(300.0),
            ]),
            RowKind::Prose { text, .. } => words(span(said(text), reading, TEXT)),
            RowKind::Command { command, .. } => {
                words(span(command.clone(), Type::code(13.0), QUIET)).lines(1)
            }
            _ => words(span("A step", Type::words(14.0), QUIET)),
        };
        column([what]).pad_xy(0.0, 8.0)
    }

    fn theme<A: 'static>() -> Theme<A> {
        Theme {
            ground: GROUND,
            ring: TEXT,
            dim: TEXT.alpha(51, 115),
            scroll_bar: TEXT.alpha(64, 72),
            wash: TEXT.alpha(40, 60),
            idle_wash: TEXT.alpha(28, 40),
            help: |_| column([]),
        }
    }
}
