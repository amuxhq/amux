//! A page on an iPhone.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use app_phone::{PhonePlace, PhoneScreen};
pub use dispatch2::MainThreadBound as OnMain;
use dispatch2::{DispatchQoS, DispatchQueue, GlobalQueueIdentifier};
use gui_ios::{Bar, Scroll, View, video};
pub use gui_ios::{Installed, now};
use jiff::tz::TimeZone;
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_foundation::{NSDateFormatter, NSLocale, NSTimeZone, ns_string};
use phone_ui::{Look, OVERVIEW_TAB, Still};

use super::drawn::Page;
use super::{FoldingBar, PageHost, PageRect};
use crate::PhoneApp;

pub const LEAVES_FIELD_ON_SEND: bool = true;

/// A page's view.
pub struct Shown {
    view: Retained<View>,
    /// Around it, and what the app is given.
    scroll: Retained<Scroll>,
}

impl Shown {
    /// Has the page's news be seen.
    pub fn look(&self) {
        self.view.look();
    }
}

pub struct Held {
    pub page: Rc<Page>,
}

impl Held {
    pub fn new(
        place: PhonePlace,
        screen: Arc<PhoneScreen>,
        app: &Arc<PhoneApp>,
        host: Arc<dyn PageHost>,
    ) -> Option<OnMain<Self>> {
        let mtm = MainThreadMarker::new()?;
        let two = phone_ui::takes_pinch(&place);
        let hugs = matches!(place, PhonePlace::Sheet(_) | PhonePlace::Card(_));
        let page = Page::new(place, screen, app, host, |turns| {
            let view = View::new(turns, mtm);
            view.setMultipleTouchEnabled(two);
            let window = View::window(&view);
            let scroll = Scroll::around(&view);
            if hugs {
                scroll.hugs();
            }
            (Shown { view, scroll }, window)
        })?;
        Some(OnMain::new(Self { page }, mtm))
    }

    pub fn pointer(&self) -> u64 {
        Retained::as_ptr(&self.page.view.scroll) as u64
    }

    pub fn field_place(&self, number: u64) -> u64 {
        Retained::as_ptr(&self.page.view.view.host(number)) as u64
    }

    pub fn overview_place(&self) -> u64 {
        self.field_place(OVERVIEW_TAB)
    }

    pub fn message_box(&self) -> Option<PageRect> {
        let at = self.page.message_box()?;
        let [x, y, width, height] = [at.x, at.y, at.width, at.height].map(f64::from);
        Some(PageRect {
            x,
            y,
            width,
            height,
        })
    }

    pub fn bar_tried(&self, offset: Option<f64>) {
        self.page.view.scroll.tries(offset);
    }

    pub fn under_bar(&self, bar: Option<FoldingBar>) {
        self.page.view.view.under(bar.map(|bar| Bar {
            foot: bar.foot,
            title: bar.title,
            above: bar.above,
        }));
    }

    pub fn field_gone(&self, number: u64) {
        self.page.view.view.unhost(number);
    }

    pub fn field_tall(&self, number: u64, height: f64) {
        self.page.view.view.tall(number, height);
    }

    pub fn field_has_keyboard(&self, number: u64, has: bool) {
        self.page.view.view.has_keys(number, has);
    }
}

pub fn look(text: f32) -> Look {
    Look::iphone(text)
}

pub fn elsewhere(does: impl FnOnce() + Send + 'static) {
    let how = GlobalQueueIdentifier::QualityOfService(DispatchQoS::UserInitiated);
    DispatchQueue::global_queue(how).exec_async(does);
}

pub fn on_main(does: impl FnOnce() + Send + 'static) {
    DispatchQueue::main().exec_async(does);
}

/// The system reads one from a file only, so it is put in one for as long.
pub fn still(bytes: &[u8], ending: &str, longest: u32) -> Option<Still> {
    static NUMBERS: AtomicU32 = AtomicU32::new(0);
    let number = NUMBERS.fetch_add(1, Ordering::Relaxed);
    let file = std::env::temp_dir().join(format!("amux-video-{number}.{ending}"));
    let read = std::fs::write(&file, bytes).ok();
    let read = read.and_then(|()| video::still(&file, longest));
    let _ = std::fs::remove_file(&file);
    let (pixels, seconds) = read?;
    Some(Still { pixels, seconds })
}

/// Where the phone is. What `jiff` would read that from the system keeps from
/// an app.
pub fn zone() -> TimeZone {
    thread_local!(static LAST: RefCell<Option<(String, TimeZone)>> = const { RefCell::new(None) });
    let here = NSTimeZone::localTimeZone();
    let name = here.name().to_string();
    LAST.with_borrow_mut(|last| match last {
        Some((was, zone)) if *was == name => zone.clone(),
        _ => {
            let zone = TimeZone::tzif(&name, &here.data().to_vec());
            let zone = zone.unwrap_or(TimeZone::UTC);
            *last = Some((name, zone.clone()));
            zone
        }
    })
}

/// Whether the person has the time written as "3:04 PM" rather than "15:04".
pub fn halves() -> bool {
    let locale = NSLocale::currentLocale();
    let written =
        NSDateFormatter::dateFormatFromTemplate_options_locale(ns_string!("j"), 0, Some(&locale));
    written.is_some_and(|written| written.to_string().contains('a'))
}
