//! What stands around a web page and in its place, and typing where it goes.

use std::cell::RefCell;
use std::rc::Rc;

use app_core::kit::{Field, Words};
use app_core::previews::{PageGo, PageTo, ServedPage};
use app_core::{Act, Offer as Offered};
use app_desk::DeskIntent;
use gui::turns::{App, Turns};
use gui::window::{
    Around, Bounce, Content, Input, KeyPress, Modifiers, Phone, ScrollBars, Time, Under, Window,
};
use ui_state::AgentKey;

use super::*;
use crate::theme::theme;

const ID: u64 = 4;
/// The window's number for the same page.
const NUMBER: u64 = 9;

fn chat() -> ChatId {
    ChatId {
        profile: vec![1],
        agent: AgentKey {
            host: vec![2],
            agent: vec![3],
        },
    }
}

fn ready(act: PreviewsAct) -> Offered {
    Offered::Ready(Act::Previews(chat(), act))
}

/// A page of the workspace "site" on build-box that loaded.
fn orders() -> PageView {
    let mut typed = Field::default();
    typed.give(Words::plain("localhost:5173/orders".to_owned()));
    PageView {
        id: ID,
        kind: PageKind::Preview {
            device: "build-box".to_owned(),
            workspace_id: "w".to_owned(),
            label: "site".to_owned(),
            port: Some(50_000),
            names: Vec::new(),
        },
        go: Some(PageGo {
            number: 1,
            to: PageTo::Again,
        }),
        address: "localhost:5173/orders".to_owned(),
        typed: typed.given(),
        visit: ready(PreviewsAct::Go {
            page: ID,
            typed: "localhost:5173/orders".to_owned(),
        }),
        mistyped: None,
        failure: None,
        loads_first: false,
        notice: None,
        reloaded: false,
        served: Vec::new(),
        here: false,
        reload: ready(PreviewsAct::Reload { page: ID }),
        copy_address: ready(PreviewsAct::CopyAddress { page: ID }),
        dismiss: ready(PreviewsAct::Dismiss { page: ID }),
        close: ready(PreviewsAct::Close { page: ID }),
    }
}

struct Beside {
    page: PageView,
    now: PageNow,
    mac: bool,
    heard: Rc<RefCell<Vec<Do>>>,
}

impl App for Beside {
    type Action = Do;
    type Effect = ();

    fn step(&mut self, action: Do) -> Vec<()> {
        self.heard.borrow_mut().push(action);
        Vec::new()
    }

    fn screen(&self, _: &Around) -> El<Do> {
        pane(&Look {
            chat: &chat(),
            page: &self.page,
            now: Some(&self.now),
            device: Some("build-box"),
            keys: None,
            width: 500.0,
            mac: self.mac,
        })
    }

    fn carry_out(&mut self, (): (), _: &dyn Window) {}
}

struct Shown {
    turns: Turns<Beside>,
    heard: Rc<RefCell<Vec<Do>>>,
}

fn show(page: PageView, now: PageNow, mac: bool) -> Shown {
    let heard = Rc::new(RefCell::default());
    let beside = Beside {
        page,
        now,
        mac,
        heard: heard.clone(),
    };
    let turns = Turns::new(beside, theme());
    let around = Around {
        width: 500,
        height: 600,
        scale: 1.0,
        dark: false,
        active: true,
        command: mac,
        buttons: [0.0; 2],
        more_contrast: false,
        reduced_motion: false,
        scroll_bars: ScrollBars::Overlay,
        bounce: Bounce::default(),
        phone: Phone::NONE,
    };
    turns.around(around, Time::ZERO);
    turns.frame(Time::ZERO);
    Shown { turns, heard }
}

fn on(page: PageView) -> Shown {
    let now = PageNow {
        number: NUMBER,
        ..PageNow::default()
    };
    show(page, now, true)
}

impl Shown {
    fn words(&self) -> String {
        self.turns.look(|_, ui| ui.in_words())
    }

    fn has(&self, wanted: &[&str]) {
        let words = self.words();
        for wanted in wanted {
            assert!(words.contains(wanted), "no {wanted:?} in:\n{words}");
        }
    }

    fn press(&self, name: &str) {
        let at = self.turns.look(|_, ui| ui.named(name)).expect(name).at;
        let press = gui::window::Press {
            at: at.centre(),
            button: gui::window::Button::Main,
            clicks: 1,
            modifiers: Modifiers::default(),
        };
        self.turns.input(Input::Moved(press.at), Time::ZERO);
        self.turns.input(Input::Down(press), Time::ZERO);
        self.turns.input(Input::Up(press), Time::ZERO);
        self.turns.frame(Time::ZERO);
    }

    fn heard(&self) -> Vec<Do> {
        self.heard.take()
    }

    fn page_is_there(&self) -> bool {
        self.turns.under(gui::geom::point(250.0, 400.0)) == Under::Page(NUMBER)
    }
}

fn act(act: PreviewsAct) -> Do {
    Do::Core(DeskIntent::Act(Act::Previews(chat(), act)))
}

#[test]
fn the_bar_goes_back_on_and_again_or_says_why_not() {
    let shown = on(orders());
    assert!(shown.page_is_there());
    shown.has(&["\"site\""]);
    shown.has(&[say::NO_BACK, say::NO_FORWARD]);
    shown.press("Reload");
    assert_eq!(shown.heard(), [act(PreviewsAct::Reload { page: ID })]);

    let now = PageNow {
        number: NUMBER,
        back: true,
        forward: true,
        title: String::new(),
        loading: None,
    };
    let shown = show(orders(), now, true);
    shown.press("Back");
    shown.press("Forward");
    assert_eq!(shown.heard(), [Do::Back(NUMBER), Do::Forward(NUMBER)]);
}

#[test]
fn return_goes_where_the_field_says() {
    let shown = on(orders());
    shown.press("Address");
    assert!(shown.heard().iter().all(|it| matches!(it, Do::KeysAt(..))));
    let enter = KeyPress {
        key: Key::Enter,
        modifiers: Modifiers::default(),
        repeat: false,
    };
    shown.turns.input(Input::Key(enter), Time::ZERO);
    let typed = "localhost:5173/orders".to_owned();
    assert_eq!(shown.heard(), [act(PreviewsAct::Go { page: ID, typed })]);
}

#[test]
fn a_load_moves_nothing_and_shows_from_its_start() {
    let place = |loading: Option<f32>| {
        let now = PageNow {
            number: NUMBER,
            loading,
            ..PageNow::default()
        };
        let shown = show(orders(), now, true);
        let at = |name: &str| shown.turns.look(|_, ui| ui.named(name)).map(|it| it.at);
        (at("Loading"), at("Page").expect("it is there"))
    };
    let (none, page) = place(None);
    assert!(none.is_err());
    for loading in [0.0, 0.5, 1.0] {
        assert_eq!(place(Some(loading)).1, page);
    }
}

#[test]
fn a_page_with_nowhere_to_go_yet_says_what_to_type() {
    let open = PreviewsAct::Go {
        page: ID,
        typed: "localhost:8123".to_owned(),
    };
    let served = ServedPage {
        address: "localhost:8123".to_owned(),
        open: ready(open.clone()),
    };
    let blank = PageView {
        go: None,
        served: vec![served],
        address: String::new(),
        typed: Field::default().given(),
        visit: Offered::Hidden,
        reload: Offered::Hidden,
        copy_address: Offered::Hidden,
        ..orders()
    };
    let shown = on(blank);
    assert!(!shown.page_is_there());
    shown.has(&[
        "Open a page on build-box",
        "Type a port like 5173, or an address.",
        "Here, localhost means build-box.",
        say::NOTHING_TO_RELOAD,
        "Open localhost:8123",
    ]);
    shown.press("Open localhost:8123");
    assert_eq!(shown.heard(), [act(open)]);
}

#[test]
fn a_page_that_did_not_load_says_why_in_its_place() {
    let address = "site.localhost:5173".to_owned();
    for (why, title, detail) in [
        (
            PageProblem::NothingListening { port: 5173 },
            "Nothing is running on port 5173",
            "is listening on localhost:5173. Start the server there",
        ),
        (
            PageProblem::PlanLapsed,
            "build-box is reachable only through the relay",
            "need a subscription",
        ),
        (
            PageProblem::NotTheDevice {
                address: address.clone(),
            },
            "site.localhost:5173 isn’t on build-box",
            "build-box’s own localhost",
        ),
        (
            PageProblem::Unreachable,
            "build-box can’t be reached",
            "once build-box is back online",
        ),
        (
            PageProblem::Refused {
                address,
                said: "connection reset".to_owned(),
            },
            "site.localhost:5173 didn’t load",
            "Connection reset",
        ),
        (
            PageProblem::NotLoaded {
                said: "The certificate has expired.".to_owned(),
            },
            "This page didn’t load",
            "The certificate has expired.",
        ),
        (
            PageProblem::Stopped,
            "This page stopped",
            "twice in a row. Reload to try it again.",
        ),
        (
            PageProblem::NoProxy {
                said: "too many open files".to_owned(),
            },
            "Pages can’t open on this Mac",
            "Too many open files",
        ),
    ] {
        let shown = on(PageView {
            failure: Some(why),
            ..orders()
        });
        assert!(!shown.page_is_there());
        shown.has(&[title, detail]);
        shown.press("Try Again");
        assert_eq!(shown.heard(), [act(PreviewsAct::Reload { page: ID })]);
    }
}

#[test]
fn a_page_that_calls_this_device_or_was_loaded_again_says_so_over_itself() {
    let calls = PageView {
        notice: Some("127.0.0.1:8000".to_owned()),
        ..orders()
    };
    let shown = on(calls.clone());
    assert!(shown.page_is_there());
    shown.has(&["which means this Mac, not build-box, so amux blocked it."]);
    shown.press("Learn more");
    assert_eq!(shown.heard(), [Do::Open(say::GUIDE.to_owned())]);
    shown.press("Dismiss");
    assert_eq!(shown.heard(), [act(PreviewsAct::Dismiss { page: ID })]);
    let now = PageNow::default();
    show(calls, now, false).has(&["which means this PC, not build-box"]);

    let mistyped = on(PageView {
        mistyped: Some("99999/pop".to_owned()),
        ..orders()
    });
    assert!(mistyped.page_is_there());
    mistyped.has(&["“99999/pop” isn’t a port or an address."]);

    let again = on(PageView {
        reloaded: true,
        ..orders()
    });
    again.has(&["The connection to build-box closed while amux was in the background"]);
}
