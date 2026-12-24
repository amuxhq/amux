//! A terminal and a web page beside a chat on the phone, as they stand when
//! all is not well, or something else than the shell is on the screen.

use app_core::feed::FeedAct;
use app_core::kit::{Input, ProxySaid};
use app_core::previews::{NotLoaded, PageTo, PageView, PreviewsAct};
use app_core::terminals::{TerminalScreenView, TerminalState, TerminalsAct};
use app_core::{Act, Offer, Tool};
use app_phone::{PhoneIntent, PhonePage};
use app_world::World;
use wire::{ErrorCode, ErrorReason};

use crate::pocket::{ChatPocket, PHONE, Scene, Screens};

pub const SCENES: &[Scene] = &[program, ended, lost, pages];

fn at_a_chat() -> ChatPocket {
    let mut w = World::new(1);
    let studio = w.machine("Studio");
    let phone = w.phone(PHONE);
    w.pair(phone, studio);
    studio.write("relay/README.md", "# Relay\n");
    studio.repo("relay");
    let agent = studio.agent_in("relay-link", "~/relay");
    let mut cp = ChatPocket::with(w, studio, phone, agent);
    cp.go(PhoneIntent::Open(PhonePage::Chat(cp.chat.clone())));
    cp
}

/// The same with a terminal open over the chat, drawn at its size.
fn at_a_terminal() -> (ChatPocket, u64) {
    opens(at_a_chat())
}

fn opens(mut cp: ChatPocket) -> (ChatPocket, u64) {
    let chat = &cp.p.app.screen().chats[&cp.chat];
    let open = chat.terminals.as_ref().expect("they are offered");
    let open = open.open.clone();
    cp.p.press(&open);
    let view = screen(&cp).view;
    let (cols, rows) = (40, 30);
    cp.go(act(&cp, TerminalsAct::Sized { view, cols, rows }));
    (cp, view)
}

fn act(cp: &ChatPocket, act: TerminalsAct) -> Act {
    Act::Terminals(cp.chat.clone(), act)
}

fn screen(cp: &ChatPocket) -> &TerminalScreenView {
    let chat = &cp.p.app.screen().chats[&cp.chat];
    let screen = chat.terminals.as_ref().and_then(|it| it.screen.as_ref());
    screen.expect("a terminal is on screen")
}

fn prints(cp: &mut ChatPocket, text: &str) {
    cp.studio.terminals()[0].prints(text);
    cp.p.w.settle();
    cp.p.w.advance(20);
}

const TESTS: &str = "cargo test -p relay\r\n\
    \x1b[32m   Compiling\x1b[0m relay v0.10.18\r\n\
    running 3 tests\r\n\
    test hello_is_acknowledged ... \x1b[32mok\x1b[0m\r\n\
    test link_settles ... \x1b[32mok\x1b[0m\r\n\
    test reconnect_after_cut ... \x1b[31mFAILED\x1b[0m\r\n\
    \r\n\
    See http://localhost:5173/report\r\n";

/// A program with the whole screen, and Control locked for it.
fn program(screens: &Screens) {
    let (mut cp, view) = at_a_terminal();
    prints(
        &mut cp,
        "\x1b[?1049h\x1b[H\x1b[7m  relay.log                               \x1b[0m\r\n\
         12:01:04 hello from build-box\r\n\
         12:01:05 link settled\r\n\x1b[30;1H:",
    );
    assert!(screen(&cp).alt_screen);
    cp.go(act(&cp, TerminalsAct::Control { view, double: true }));
    cp.write(screens, "terminal.program");
}

/// A shell that never came to its prompt: only its screen says why.
fn ended(screens: &Screens) {
    let cp = at_a_chat();
    cp.studio.terminals_start_silent();
    let (mut cp, _) = opens(cp);
    prints(&mut cp, "zsh: can't open /etc/zshrc: permission denied\r\n");
    cp.studio.terminals()[0].exits(101);
    cp.p.w.settle();
    let state = &screen(&cp).state;
    assert!(matches!(state, TerminalState::Ended { .. }), "{state:?}");
    cp.write(screens, "terminal.ended");
}

fn lost(screens: &Screens) {
    let (mut cp, _) = at_a_terminal();
    prints(&mut cp, TESTS);
    cp.write(screens, "terminal.tests");
    let (studio, phone) = (cp.studio, cp.p.phone);
    cp.p.w.cut(studio, phone);
    cp.p.w.advance(60_000);
    assert_eq!(screen(&cp).state, TerminalState::Lost);
    cp.write(screens, "terminal.lost");
}

fn page(cp: &ChatPocket) -> &PageView {
    let screen = cp.p.app.screen();
    let top = screen.frame.stack.last().map(|it| &it.page);
    let Some(PhonePage::Tool(_, Tool::Page(id))) = top else {
        panic!("a web page is on show: {top:?}");
    };
    let previews = screen.chats[&cp.chat].previews.as_ref();
    let mut pages = previews.expect("pages are shown").pages.iter();
    pages.find(|it| it.id == *id).expect("it is there")
}

fn pages(screens: &Screens) {
    let mut cp = at_a_chat();
    let web = |cp: &ChatPocket, act| Act::Previews(cp.chat.clone(), act);
    let link = FeedAct::Link("http://localhost:5173/orders".to_owned());
    cp.go(Act::Feed(cp.chat.clone(), link));
    let listens = ProxySaid::Listening(49152);
    let said = |cp: &mut ChatPocket, said| {
        cp.p.app.step(Input::Proxy { proxy: 1, said });
        cp.p.w.settle();
    };
    said(&mut cp, listens);
    let id = page(&cp).id;
    let Some(PageTo::Address(url)) = page(&cp).go.as_ref().map(|go| go.to.clone()) else {
        panic!("it goes to an address");
    };
    let host = url.split("://").nth(1);
    let host = host.and_then(|rest| rest.split(':').next());
    let host = host.expect("it names the workspace").to_owned();
    for act in [
        PreviewsAct::Started { page: id },
        PreviewsAct::At {
            page: id,
            url: url.clone(),
        },
        PreviewsAct::Loaded { page: id },
        PreviewsAct::Called {
            page: id,
            address: "127.0.0.1:8000".to_owned(),
        },
    ] {
        cp.go(web(&cp, act));
    }
    assert!(page(&cp).notice.is_some());
    cp.write(screens, "browser.notice");
    assert!(matches!(page(&cp).dismiss, Offer::Ready(_)));
    cp.go(web(&cp, PreviewsAct::Dismiss { page: id }));

    let refused = [
        (
            "browser.nothing-listening",
            wire::Error::new(ErrorCode::FailedPrecondition, "connection refused"),
        ),
        (
            "browser.plan-lapsed",
            wire::Error::because(ErrorReason::PaymentRequired, "a plan is needed"),
        ),
    ];
    for (name, refused) in refused {
        let failed = ProxySaid::Failed {
            host: host.clone(),
            port: 5173,
            refused: Some(refused),
        };
        cp.go(web(&cp, PreviewsAct::Reload { page: id }));
        said(&mut cp, failed);
        cp.go(web(&cp, PreviewsAct::Started { page: id }));
        let why = NotLoaded::Failed("Could not connect to the server.".to_owned());
        let gave_up = PreviewsAct::NotLoaded {
            page: id,
            url: Some(url.clone()),
            why,
        };
        cp.go(web(&cp, gave_up));
        assert!(page(&cp).failure.is_some(), "{name}");
        cp.write(screens, name);
    }
}
