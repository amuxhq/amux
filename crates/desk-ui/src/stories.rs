//! Every story's screen, described and laid out as a window would have it at
//! its smallest and as people have it, for what is wrong in any screen: that
//! it panics, that two things in it share what is kept for them, or that it
//! has a control nobody could tell from its name.

use std::any::Any;
use std::collections::BTreeSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use app_desk::{DeskScreen, Window};
use gui::el::{El, Offer};
use gui::geom::{Size, size};
use gui::ui::Ui;
use gui::window::{Around, Bounce, Phone, ScrollBars, Time};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use ui_parts::pictures::app_icon;

use crate::drawn::Drawn;
use crate::theme::{TITLE_ROW, theme};
use crate::words::Now;
use crate::{Do, FromApp, Launch, OpensIn, Pages, Widths, launch, least, screen};

/// The storybook the clients are held to.
const LIST: &str = include_str!("../../../tests/stories.json");

/// The list's stories the desktop app is to draw.
fn listed() -> BTreeSet<String> {
    let list: serde_json::Value = serde_json::from_str(LIST).expect("the list is JSON");
    let stories = list["stories"].as_array().expect("it has stories").iter();
    let ours = stories.filter(|it| {
        it["clients"]
            .as_array()
            .unwrap()
            .contains(&"desktop".into())
    });
    ours.map(|it| it["name"].as_str().unwrap().to_owned())
        .collect()
}

const USUAL: Size = size(1280.0, 820.0);

/// What is wrong with a screen, each with the lines of source it is from.
fn faults(of: Size, describe: impl Fn(&Around) -> El<Do>) -> Vec<String> {
    laid_out(of, [80.0, 0.0], true, describe, Ui::faults)
}

/// What of a screen is under the window's own buttons where they are at the
/// right.
fn covered(of: Size, describe: impl Fn(&Around) -> El<Do>) -> Vec<String> {
    const BUTTONS: f32 = 138.0;
    laid_out(of, [0.0, BUTTONS], false, describe, |ui| {
        let seen = ui.all_seen().into_iter();
        let covered = seen.filter(|it| it.at.y < TITLE_ROW && it.at.right() > of.width - BUTTONS);
        let covered = covered.filter(|it| it.offer.is_some());
        covered
            .map(|it| format!("{:?} is under the window's buttons", it.name))
            .collect()
    })
}

fn laid_out(
    of: Size,
    buttons: [f32; 2],
    command: bool,
    describe: impl Fn(&Around) -> El<Do>,
    look: impl Fn(&mut Ui<Do>) -> Vec<String>,
) -> Vec<String> {
    let around = Around {
        width: of.width as u32,
        height: of.height as u32,
        scale: 1.0,
        buttons,
        dark: false,
        more_contrast: false,
        reduced_motion: true,
        scroll_bars: ScrollBars::Overlay,
        bounce: Bounce::default(),
        active: true,
        command,
        phone: Phone::NONE,
    };
    let laid_out = AssertUnwindSafe(|| {
        let mut ui = Ui::new(theme());
        ui.around(around);
        ui.show(describe(&around), Time::ZERO);
        look(&mut ui)
    });
    let faults = catch_unwind(laid_out).unwrap_or_else(|why| vec![said(&*why)]);
    let at = |fault| format!("{}x{}: {fault}", of.width, of.height);
    faults.into_iter().map(at).collect()
}

fn said(panicked: &dyn Any) -> String {
    let whole = panicked.downcast_ref::<String>().map(String::as_str);
    let whole = whole.or_else(|| panicked.downcast_ref::<&str>().copied());
    format!("it panicked: {}", whole.unwrap_or("saying nothing"))
}

#[test]
fn every_story_can_be_shown_and_pressed() {
    let found = Arc::new(Mutex::new(Vec::new()));
    let drew = Arc::new(Mutex::new(BTreeSet::new()));
    let (to, draws) = (found.clone(), drew.clone());
    desk_stories::each(move |story, _, app| {
        draws.lock().unwrap().insert(story.to_owned());
        let desk = app.screen();
        let which = match desk.frame.windows.settings {
            true => Window::Settings,
            false => Window::Main,
        };
        let mut drawn = Drawn::default();
        app.beside(|core| drawn.make_all(desk, core));
        let at = Timestamp::from_millisecond(app.now()).expect("a story has a time");
        let now = Now {
            at: at.to_zoned(TimeZone::UTC),
            halves: false,
        };
        let frozen = desk.pages.report.as_ref().map(|_| app_icon());
        let least = least(desk, which);
        let pages = Pages::new();
        let opens = |mac| OpensIn {
            editors: Rc::new([]),
            picked: None,
            mac,
        };
        let draw = |desk: &DeskScreen, around: &Around, shortcuts| {
            let from_app = FromApp {
                around,
                widths: Widths::default(),
                now: &now,
                drawn: &drawn,
                pages: &pages,
                opens: &opens(around.command),
                frozen: frozen.as_ref(),
                nearby: crate::Nearby::LetIn,
                shortcuts,
            };
            screen(desk, which, &from_app)
        };
        // The shortcuts are listed over any of them, and no story has that.
        let shown = [(least, false), (USUAL, false), (least, true), (USUAL, true)];
        for (of, shortcuts) in shown {
            let faults = faults(of, |around| draw(desk, around, shortcuts));
            let faults = faults.iter().map(|fault| format!("{story} at {fault}"));
            to.lock().unwrap().extend(faults);
        }
        if story == "chat.subagent" {
            let around = |around: &Around| draw(desk, around, false);
            let words = laid_out(USUAL, [80.0, 0.0], true, around, |ui| vec![ui.in_words()]);
            if !words.concat().contains("Claude runs this subagent") {
                let fault = format!("{story} does not say why it has no field");
                to.lock().unwrap().push(fault);
            }
        }
        if desk.frame.tools.as_ref().is_none_or(|tools| !tools.open) {
            return;
        }
        // The title row is at its fullest with the tools' tabs in it. A small
        // screen has less room than the least.
        let mut named = desk.clone();
        for chat in named.chats.values_mut() {
            chat.parts.agent.name = "Tell why the orders page shows last week".to_owned();
        }
        for of in [least, size(640.0, 420.0)] {
            let covered = covered(of, |around| draw(&named, around, false));
            let covered = covered.iter().map(|fault| format!("{story} at {fault}"));
            to.lock().unwrap().extend(covered);
        }
    });
    let mut found = found.lock().unwrap();
    // Before amux answers there is no core to make a story.
    let mut drew = drew.lock().unwrap();
    for (story, state) in [
        ("app.installing", Launch::Installing),
        ("app.connecting", Launch::Attaching),
        (
            "app.not-running",
            Launch::Failed("It is not there.".to_owned()),
        ),
    ] {
        drew.insert(story.to_owned());
        let again = || Do::Copy(String::new());
        let faults = faults(USUAL, |_| launch(&state, again(), Offer::Ready(again())));
        found.extend(faults.iter().map(|fault| format!("{story} at {fault}")));
    }
    let listed = listed();
    let unlisted = drew.difference(&listed);
    found.extend(unlisted.map(|it| format!("{it} is drawn and not listed for the desktop app")));
    let missing = listed.difference(&drew);
    found.extend(missing.map(|it| format!("{it} is listed for the desktop app and not drawn")));
    assert!(found.is_empty(), "{}", found.join("\n"));
}
