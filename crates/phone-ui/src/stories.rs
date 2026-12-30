//! Every story of a page here, described and laid out as each phone would have it,
//! for what is wrong in any page: that it panics, that two things in it share
//! what is kept for them, or that it has a control nobody could tell from its
//! name.

use std::any::Any;
use std::collections::BTreeSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use app_core::reports::{FrameSize, Frozen, ReportView, ReportsAct};
use app_core::{Act, FieldId};
use app_phone::{PhonePlace, PhoneScreen};
use gui::el::El;
use gui::paint::Layer;
use gui::ui::Ui;
use gui::window::{Around, Bounce, Fingers, Input, Phone, ScrollBars, Time};
use jiff::Timestamp;
use jiff::tz::TimeZone;

use crate::bar::{Button, On, bar};
use crate::{
    Do, Drawn, FromApp, Kept, Look, Now, OVERVIEW_TAB, WebNow, Written, card_on_top, has, hosts,
    on_top, page, sheet_now, theme,
};

/// What a page can have folded, by its names there.
const FOLDS: [&str; 4] = ["done", "finished", "older models", "server sentry"];

/// How wide and tall a phone is, how large its person reads, and how much of
/// it the keyboard covers.
const PHONES: [(u32, u32, f32, f32); 3] = [
    (402, 874, 1.0, 0.0),
    (375, 667, 1.0, 260.0),
    (360, 640, 3.1, 0.0),
];

fn said(panicked: &dyn Any) -> String {
    let whole = panicked.downcast_ref::<String>().map(String::as_str);
    let whole = whole.or_else(|| panicked.downcast_ref::<&str>().copied());
    format!("it panicked: {}", whole.unwrap_or("saying nothing"))
}

/// What is wrong with a page as this phone lays it out.
fn faults(around: Around, page: El<Do>, fields: &[Written], own: Option<u64>) -> Vec<String> {
    let mut ui = Ui::new(theme());
    ui.around(around);
    ui.show(page, Time::ZERO);
    // Somebody wrote at length.
    let written = fields
        .iter()
        .filter(|it| matches!(it.field, FieldId::Message(_)));
    let written: Vec<_> = written.map(|it| it.number).collect();
    for page in &written {
        let (page, height) = (*page, 400.0);
        ui.input(Input::PageTall { page, height }, Time::ZERO);
    }
    let mut faults = ui.faults();
    let frame = ui.frame(Time::ZERO);
    let holes = frame.layers.iter().filter_map(|layer| match layer {
        Layer::Page(place) => Some(place.page),
        Layer::Paint(_) => None,
    });
    let covered = around.height as f32 - around.phone.keyboard;
    let under = frame.layers.iter().any(|layer| match layer {
        Layer::Page(place) => written.contains(&place.page) && place.at.bottom() > covered,
        Layer::Paint(_) => false,
    });
    faults.extend(under.then(|| "the message is under the keyboard".to_owned()));
    // An app would have nothing to put there.
    let holes = holes.filter(|hole| Some(*hole) != own && *hole != OVERVIEW_TAB);
    let holes = holes.filter(|hole| !fields.iter().any(|it| it.number == *hole));
    faults.extend(holes.map(|_| "a field nobody said of what is in it".to_owned()));
    // It would end a word the person is in the middle of.
    let said = ui.drain().into_iter().filter(Do::finishes_words);
    faults.extend(said.map(|does| format!("{does:?} with nothing pressed")));
    faults.extend(ui.crowded());
    faults
}

#[test]
fn every_page_can_be_shown_and_pressed() {
    let found = Arc::new(Mutex::new(Vec::new()));
    let to = found.clone();
    phone_stories::each(move |story, _, app| {
        let screen = app.screen();
        let mut drawn = Drawn::default();
        app.beside(|core| drawn.make_all(screen, core));
        let at = Timestamp::from_millisecond(app.now()).expect("a story has a time");
        let now = Now {
            at: at.to_zoned(TimeZone::UTC),
            halves: false,
        };
        for (width, height, text, keyboard) in PHONES {
            let looks = [
                (Look::iphone(text), Fingers::Apple),
                (Look::android(text), Fingers::Android),
            ];
            for (look, fingers) in looks {
                let around = Around {
                    width,
                    height,
                    scale: 1.0,
                    buttons: [0.0; 2],
                    dark: false,
                    more_contrast: false,
                    reduced_motion: true,
                    scroll_bars: ScrollBars::Overlay,
                    bounce: Bounce::Long,
                    active: true,
                    command: false,
                    phone: Phone {
                        edges: [64.0, 0.0, 34.0, 0.0],
                        title: 0.0,
                        above: 0.0,
                        kept: 0.0,
                        free: 0.0,
                        keyboard,
                        text,
                        fingers,
                    },
                };
                let look = Rc::new(look);
                // On a small phone all that a page folds is unfolded.
                let folds = FOLDS.map(str::to_owned).into_iter();
                let unfolded: BTreeSet<_> = folds.filter(|_| width < 400).collect();
                let laid_out = AssertUnwindSafe(|| {
                    let from_app = FromApp {
                        around: &around,
                        ground: crate::look::GROUND,
                        look: &look,
                        now: &now,
                        drawn: &drawn,
                        kept: &Kept::default(),
                        searching: false,
                        attaching: false,
                        unfolded: &unfolded,
                        attached: false,
                        pinching: false,
                        web: WebNow::default(),
                    };
                    let phone = On {
                        look: &look,
                        now: &now,
                        searching: false,
                        web: WebNow::default(),
                    };
                    let sheet = sheet_now(screen).map(|it| PhonePlace::Sheet(it.id));
                    let shown = [Some(on_top(screen)), card_on_top(screen), sheet];
                    let shown = shown.into_iter().flatten();
                    let shown = shown.map(|place| {
                        let bar = bar(screen, &place, &phone);
                        let named = |it: &Button| !it.name.is_empty();
                        assert!(bar.start.iter().chain(&bar.end).all(named), "{bar:?}");
                        let shown = page(screen, &place, &from_app);
                        assert_eq!(shown.is_some(), has(screen, &place), "the app is told");
                        let own = hosts(&place).map(|it| it.number());
                        shown.map(|(page, fields)| (page, fields, own))
                    });
                    let shown = shown.flatten();
                    let shown =
                        shown.flat_map(|(page, fields, own)| faults(around, page, &fields, own));
                    shown.collect::<Vec<_>>()
                });
                let faults = catch_unwind(laid_out).unwrap_or_else(|why| vec![said(&*why)]);
                let system = look.system;
                let faults = faults
                    .iter()
                    .map(|fault| format!("{story} on {system:?} {width}x{height}: {fault}"));
                to.lock().unwrap().extend(faults);
            }
        }

        // A report begun over a sheet takes its place, and the page made for
        // that one does not turn into it.
        let reports =
            |screen: &PhoneScreen| matches!(screen.pages.report, Some(ReportView::Open(_)));
        let under = sheet_now(app.screen()).filter(|_| !reports(app.screen()));
        if let Some(under) = under {
            let frozen = Frozen {
                size: FrameSize::Points {
                    width: 393.0,
                    height: 852.0,
                    scale: 3,
                },
                pictures: Vec::new(),
                detail: None,
                build: String::new(),
                git_sha: String::new(),
            };
            app.press_stale(Act::Reports(ReportsAct::Begin(frozen)));
            let over = sheet_now(app.screen()).expect("the report");
            assert!(reports(app.screen()), "{story}");
            let is_there = |id| has(app.screen(), &PhonePlace::Sheet(id));
            assert!(is_there(over.id) && !is_there(under.id), "{story}");
        }
    });
    let found = found.lock().unwrap();
    assert!(found.is_empty(), "{}", found.join("\n"));
}
