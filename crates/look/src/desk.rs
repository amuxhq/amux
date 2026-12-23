//! The desktop app's screens.

use std::rc::Rc;
use std::sync::Arc;

use app_core::kit::KeysTarget;
use app_desk::{DeskCore, Window as Which};
use app_test::TestApp;
use app_world::World;
use desk_ui::drawn::Drawn;
use desk_ui::words::Now;
use desk_ui::{Do, Editor, FromApp, Launch, Nearby, OpensIn, Pages, Widths};
use gui::el::{El, Item, Offer};
use gui::geom::size;
use gui::paint::{Data, Pixels};
use gui::steps::Player as _;
use gui::turns::{App, Turns};
use gui::window::{Around, Bounce, Phone, ScrollBars, Time, Window};
use jiff::Timestamp;
use jiff::tz::TimeZone;

use crate::Args;
use crate::play::{Shown, Shows};

/// The desktop app as its window sees it.
pub struct Desk<'a> {
    w: &'a mut World,
    app: &'a mut TestApp<DeskCore>,
    widths: Widths,
    /// Times are written as "3:04 PM".
    halves: bool,
    /// Stands for the picture of a screen that a report is about.
    frozen: Arc<Pixels>,
    drawn: Drawn,
    /// The window before amux answers, shown in place of any story's screen.
    launch: Option<Launch>,
    /// There with a newer app in place of this one.
    newer: bool,
    opens: OpensIn,
    /// The shortcuts are listed over it.
    shortcuts: bool,
    /// Its screen is only drawn: the scene it is from goes on after, and may
    /// find nothing changed.
    still: bool,
}

impl Desk<'_> {
    /// The window a story is of: the settings', where it opened them.
    fn which(&self) -> Which {
        match self.app.screen().frame.windows.settings {
            true => Which::Settings,
            false => Which::Main,
        }
    }

    /// Makes all there is to make for the screen, at once.
    fn draw_all(&mut self) {
        let screen = self.app.screen();
        self.app.beside(|core| self.drawn.make_all(screen, core));
    }
}

impl App for Desk<'_> {
    type Action = Do;
    type Effect = String;

    fn step(&mut self, action: Do) -> Vec<String> {
        if self.still {
            return Vec::new();
        }
        if let Do::KeysAt(at) = action {
            let news = desk_ui::keys_news(self.app.screen(), at);
            self.app.host(news);
            self.w.settle();
            self.draw_all();
            return Vec::new();
        }
        println!("does {action:?}");
        let action = match action {
            Do::Core(action) => action,
            Do::Widths(widths) => {
                self.widths = widths;
                return Vec::new();
            }
            Do::Shortcuts => {
                self.shortcuts = !self.shortcuts;
                return Vec::new();
            }
            Do::OpenIn(editor, then) => {
                self.opens.picked = Some(editor);
                return self.step(*then);
            }
            // The rest is the app's to do with its system, and there is none.
            other => return vec![format!("{other:?}")],
        };
        self.app.press_stale(action);
        self.w.settle();
        self.draw_all();
        let effects = self.app.effects();
        effects.iter().map(|effect| format!("{effect:?}")).collect()
    }

    fn screen(&self, around: &Around) -> El<Do> {
        if let Some(state) = &self.launch {
            // Trying again has nobody to reach here.
            let nothing = Do::Widths(self.widths);
            let restart = match self.newer {
                true => Offer::Ready(nothing.clone()),
                false => Offer::Hidden,
            };
            return desk_ui::launch(state, nothing, restart);
        }
        // The day is told as somebody in one place reads it, wherever this runs.
        let now = Timestamp::from_millisecond(self.app.now()).expect("a story has a time");
        let now = now.to_zoned(TimeZone::UTC);
        let screen = self.app.screen();
        let app = FromApp {
            around,
            widths: self.widths,
            now: &Now {
                at: now,
                halves: self.halves,
            },
            drawn: &self.drawn,
            // Nothing here draws a web page.
            pages: &Pages::new(),
            opens: &self.opens,
            frozen: screen.pages.report.as_ref().map(|_| &self.frozen),
            nearby: Nearby::LetIn,
            shortcuts: self.shortcuts,
        };
        desk_ui::screen(screen, self.which(), &app)
    }

    fn stands_until(&self, now: Time) -> Option<Time> {
        let more = desk_ui::stands_for(self.app.screen(), self.which(), self.app.now())?;
        Some(now + more)
    }

    fn stands_in(&mut self, around: &Around) -> Vec<String> {
        match desk_ui::news(self.app.screen(), self.which(), around, self.widths) {
            Some(news) => self.step(news),
            None => Vec::new(),
        }
    }

    fn menus(&self) -> Vec<Item<Do>> {
        if self.launch.is_some() {
            return Vec::new();
        }
        let screen = self.app.screen();
        desk_ui::menus(screen, self.which(), "amux", &self.opens, self.shortcuts)
    }

    fn keys_go(&self, somewhere: bool) -> Option<Do> {
        Some(Do::KeysAt(somewhere.then_some(KeysTarget::Other)))
    }

    fn carry_out(&mut self, effect: String, _: &dyn Window) {
        println!("asks its system: {effect}");
    }
}

impl Shows for Desk<'_> {
    fn passes(&mut self, ms: i64) {
        self.w.advance(ms);
    }
}

/// The windows before amux answers, which no core makes.
pub const LAUNCHES: [&str; 4] = [
    "app.installing",
    "app.connecting",
    "app.not-running",
    "app.newer",
];

fn launching(story: &str) -> Option<Launch> {
    match story {
        "app.installing" => Some(Launch::Installing),
        "app.connecting" => Some(Launch::Attaching),
        "app.not-running" | "app.newer" => Some(Launch::Failed(
            "Could not reach the amux daemon at ~/.amux/amux.sock.".to_owned(),
        )),
        _ => None,
    }
}

/// The story whose app stands behind this one: a window before amux answers has
/// no screen of the core's, so any does.
pub fn made(story: &str) -> &str {
    match launching(story) {
        Some(_) => "onboarding.welcome",
        None => story,
    }
}

/// The screen of a story, drawn once.
pub fn show<'a>(
    args: &Args,
    story: &str,
    w: &'a mut World,
    app: &'a mut TestApp<DeskCore>,
) -> Shown<Desk<'a>> {
    let scale = args.scale.unwrap_or(2.0);
    let around = Around {
        width: 0,
        height: 0,
        scale,
        buttons: match args.windows {
            true => [0.0, 138.0 * scale],
            false => [80.0 * scale, 0.0],
        },
        dark: args.dark,
        more_contrast: false,
        reduced_motion: false,
        scroll_bars: ScrollBars::Overlay,
        bounce: match args.windows {
            true => Bounce::Short,
            false => Bounce::Long,
        },
        active: true,
        command: !args.windows,
        phone: Phone::NONE,
    };
    if !args.all {
        app.fields_elsewhere();
    }
    // Grey, in bands to tell its parts by.
    let bands = (0..820 * 1280).flat_map(|at| {
        let grey = 170 + (at / 1280 / 82 % 2 * 40) as u8;
        [grey, grey, grey, 255]
    });
    let mut desk = Desk {
        w,
        app,
        widths: Widths::default(),
        halves: args.halves,
        frozen: Pixels::new(1280, 820, Data::Colour(bands.collect())),
        drawn: Drawn::default(),
        launch: launching(story),
        newer: story == "app.newer",
        opens: OpensIn {
            editors: Rc::new([Editor {
                id: "zed".into(),
                name: "Zed".into(),
                files: false,
            }]),
            picked: None,
            mac: !args.windows,
        },
        shortcuts: false,
        still: args.all,
    };
    desk.draw_all();
    let mut shown = Shown::new(Turns::new(desk, desk_ui::theme::theme()), around);
    shown.resize(args.size.unwrap_or(size(900.0, 640.0)));
    shown
}
