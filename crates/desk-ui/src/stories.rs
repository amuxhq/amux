//! Every story's screen, described and laid out as a window would have it at
//! its smallest and as people have it, for what is wrong in any screen: that
//! it panics, that two things in it share what is kept for them, or that it
//! has a control nobody could tell from its name.

use std::any::Any;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use app_desk::Window;
use gui::el::{El, Offer};
use gui::geom::{Size, size};
use gui::ui::Ui;
use gui::window::{Around, Bounce, ScrollBars, Time};
use jiff::Timestamp;
use jiff::tz::TimeZone;

use crate::drawn::Drawn;
use crate::launch::app_icon;
use crate::theme::theme;
use crate::words::Now;
use crate::{Do, FromApp, Launch, OpensIn, Pages, Widths, launch, least, screen};

const USUAL: Size = size(1280.0, 820.0);

/// What is wrong with a screen, each with the lines of source it is from.
fn faults(of: Size, describe: impl Fn(&Around) -> El<Do>) -> Vec<String> {
    let around = Around {
        width: of.width as u32,
        height: of.height as u32,
        scale: 1.0,
        buttons: [80.0, 0.0],
        dark: false,
        more_contrast: false,
        reduced_motion: true,
        scroll_bars: ScrollBars::Overlay,
        bounce: Bounce::default(),
        active: true,
        command: true,
    };
    let laid_out = AssertUnwindSafe(|| {
        let mut ui = Ui::new(theme());
        ui.around(around);
        ui.show(describe(&around), Time::ZERO);
        ui.faults()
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
    let to = found.clone();
    desk_stories::each(move |story, _, app| {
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
        // The shortcuts are listed over any of them, and no story has that.
        let shown = [(least, false), (USUAL, false), (least, true), (USUAL, true)];
        for (of, shortcuts) in shown {
            let faults = faults(of, |around| {
                let from_app = FromApp {
                    around,
                    widths: Widths::default(),
                    now: &now,
                    drawn: &drawn,
                    pages: &Pages::new(),
                    opens: &OpensIn {
                        editors: Rc::new([]),
                        picked: None,
                        mac: true,
                    },
                    frozen: frozen.as_ref(),
                    nearby: crate::Nearby::LetIn,
                    shortcuts,
                };
                screen(desk, which, &from_app)
            });
            let faults = faults.iter().map(|fault| format!("{story} at {fault}"));
            to.lock().unwrap().extend(faults);
        }
    });
    let mut found = found.lock().unwrap();
    // Before amux answers there is no core to make a story.
    for state in [
        Launch::Installing,
        Launch::Attaching,
        Launch::Failed("It is not there.".to_owned()),
    ] {
        let again = || Do::Copy(String::new());
        let faults = faults(USUAL, |_| launch(&state, again(), Offer::Ready(again())));
        found.extend(faults.iter().map(|fault| format!("{state:?} at {fault}")));
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
}
