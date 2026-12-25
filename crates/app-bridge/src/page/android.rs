//! A page on Android.

use std::rc::Rc;
use std::sync::Arc;

use app_phone::{PhonePlace, PhoneScreen};
use gui_android::View;
pub use gui_android::{Installed, OnMain, halves, now, on_main};
use jiff::tz::TimeZone;
use phone_ui::{Look, Still};

use super::PageHost;
use super::drawn::Page;
use crate::PhoneApp;

pub const LEAVES_FIELD_ON_SEND: bool = false;

pub fn zone() -> TimeZone {
    TimeZone::system()
}

/// What a page's view is made of.
pub struct Shown(Rc<View>);

impl Shown {
    /// Has the page's news be seen.
    pub fn look(&self) {
        self.0.look();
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
        let page = Page::new(place, screen, app, host, |turns| {
            let view = View::new(turns);
            let window = View::window(&view);
            (Shown(view), window)
        })?;
        OnMain::new(Self { page })
    }

    /// What a `PageView` is made of.
    pub fn pointer(&self) -> u64 {
        self.page.view.0.number
    }
}

pub fn look(text: f32) -> Look {
    Look::android(text)
}

pub fn still(bytes: &[u8], _: &str, longest: u32) -> Option<Still> {
    let (pixels, seconds) = gui_android::still(bytes, longest)?;
    Some(Still { pixels, seconds })
}

pub fn elsewhere(does: impl FnOnce() + Send + 'static) {
    std::thread::spawn(does);
}
