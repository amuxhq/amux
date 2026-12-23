//! A page on Android.

use std::rc::Rc;
use std::sync::Arc;

use app_core::kit::ChatId;
use app_phone::PhoneScreen;
use gui_android::View;
pub use gui_android::{Installed, OnMain, halves, now, on_main};
use phone_ui::Look;

use super::PageHost;
use super::chat::Page;
use crate::PhoneApp;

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
        chat: ChatId,
        screen: Arc<PhoneScreen>,
        app: &Arc<PhoneApp>,
        host: Arc<dyn PageHost>,
    ) -> Option<OnMain<Self>> {
        let page = Page::new(chat, screen, app, host, |turns| {
            let view = View::new(turns);
            let window = View::window(&view);
            (Shown(view), window)
        });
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

pub fn elsewhere(does: impl FnOnce() + Send + 'static) {
    std::thread::spawn(does);
}
