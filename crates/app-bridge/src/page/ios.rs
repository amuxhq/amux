//! A page on an iPhone.

use std::rc::Rc;
use std::sync::Arc;

use app_phone::{PhonePlace, PhoneScreen};
pub use dispatch2::MainThreadBound as OnMain;
use dispatch2::{DispatchQoS, DispatchQueue, GlobalQueueIdentifier};
pub use gui_ios::{Installed, now};
use gui_ios::{Scroll, View};
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_foundation::{NSDateFormatter, NSLocale, ns_string};
use objc2_ui_kit::UIView;
use phone_ui::{Look, Still};

use super::PageHost;
use super::drawn::Page;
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
        let page = Page::new(place, screen, app, host, |turns| {
            let view = View::new(turns, mtm);
            let window = View::window(&view);
            let scroll = Scroll::around(&view);
            (Shown { view, scroll }, window)
        })?;
        Some(OnMain::new(Self { page }, mtm))
    }

    pub fn pointer(&self) -> u64 {
        Retained::as_ptr(&self.page.view.scroll) as u64
    }

    pub fn has_field(&self, number: u64, view: u64) {
        // SAFETY: the app hands over a view it holds meanwhile.
        if let Some(view) = unsafe { Retained::retain(view as *mut UIView) } {
            self.page.view.view.host(number, view);
        }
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

/// None of a video's frames is read here yet: it stands as a file.
pub fn still(_: &[u8], _: &str, _: u32) -> Option<Still> {
    None
}

/// Whether the person has the time written as "3:04 PM" rather than "15:04".
pub fn halves() -> bool {
    let locale = NSLocale::currentLocale();
    let written =
        NSDateFormatter::dateFormatFromTemplate_options_locale(ns_string!("j"), 0, Some(&locale));
    written.is_some_and(|written| written.to_string().contains('a'))
}
