//! Every story of a page here, described and laid out as each phone would have it,
//! for what is wrong in any page: that it panics, that two things in it share
//! what is kept for them, or that it has a control nobody could tell from its
//! name.

use std::any::Any;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use gui::paint::Layer;
use gui::ui::Ui;
use gui::window::{Around, Bounce, Fingers, Phone, ScrollBars, Time};
use jiff::Timestamp;
use jiff::tz::TimeZone;

use crate::{Drawn, FromApp, Look, Now, draws, on_show, theme};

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
                        keyboard,
                        text,
                        fingers,
                    },
                };
                let look = Rc::new(look);
                let laid_out = AssertUnwindSafe(|| {
                    let from_app = FromApp {
                        around: &around,
                        look: &look,
                        now: &now,
                        drawn: &drawn,
                    };
                    let Some((page, fields)) = on_show(screen, &from_app) else {
                        return Vec::new();
                    };
                    let top = screen.frame.stack.last();
                    assert!(top.is_some_and(|top| draws(&top.page)), "the app is told");
                    let mut ui = Ui::new(theme());
                    ui.around(around);
                    ui.show(page, Time::ZERO);
                    let mut faults = ui.faults();
                    let frame = ui.frame(Time::ZERO);
                    let holes = frame.layers.iter().filter_map(|layer| match layer {
                        Layer::Page(place) => Some(place.page),
                        Layer::Paint(_) => None,
                    });
                    // An app would have nothing to put there.
                    let holes = holes.filter(|hole| !fields.iter().any(|it| it.number == *hole));
                    faults.extend(holes.map(|_| "a field nobody said of what is in it".to_owned()));
                    faults
                });
                let faults = catch_unwind(laid_out).unwrap_or_else(|why| vec![said(&*why)]);
                let system = look.system;
                let faults = faults
                    .iter()
                    .map(|fault| format!("{story} on {system:?} {width}x{height}: {fault}"));
                to.lock().unwrap().extend(faults);
            }
        }
    });
    let found = found.lock().unwrap();
    assert!(found.is_empty(), "{}", found.join("\n"));
}
