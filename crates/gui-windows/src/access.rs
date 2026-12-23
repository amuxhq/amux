//! Tells Narrator, and anything else that asks through UI Automation, what is
//! on screen.

use std::cell::RefCell;
use std::sync::{Arc, Mutex};

use accesskit_windows::Adapter;
use gui::window::Content;
use gui::window::accesskit::{ActionHandler, ActionRequest, ActivationHandler, TreeUpdate};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

/// Posted when a reader asked for something to be done.
pub const ASKED: u32 = WM_APP + 16;

pub struct Access {
    adapter: RefCell<Adapter>,
    asked: Arc<Mutex<Vec<ActionRequest>>>,
}

/// Readers call from threads of the system's; what they ask is brought to
/// the window's own.
struct Asks {
    window: isize,
    asked: Arc<Mutex<Vec<ActionRequest>>>,
}

impl ActionHandler for Asks {
    fn do_action(&mut self, request: ActionRequest) {
        self.asked
            .lock()
            .expect("nobody panics with it")
            .push(request);
        // SAFETY: a message to our own window; one that is gone is an error.
        let _ = unsafe { PostMessageW(Some(HWND(self.window as _)), ASKED, WPARAM(0), LPARAM(0)) };
    }
}

/// What a reader gets when it first asks.
struct First<'a>(&'a dyn Content);

impl ActivationHandler for First<'_> {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        Some(self.0.access())
    }
}

impl Access {
    pub fn new(window: HWND) -> Self {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let asks = Asks {
            window: window.0 as isize,
            asked: asked.clone(),
        };
        Self {
            adapter: RefCell::new(Adapter::new(window, false, asks)),
            asked,
        }
    }

    pub fn asked(&self) -> Vec<ActionRequest> {
        std::mem::take(&mut *self.asked.lock().expect("nobody panics with it"))
    }

    /// The screen, or where the keyboard is, changed.
    pub fn update(&self, content: &dyn Content) {
        let news = self
            .adapter
            .borrow_mut()
            .update_if_active(|| content.access());
        // Readers ask for more from within, so the adapter is free by then.
        if let Some(news) = news {
            news.raise();
        }
    }

    pub fn focused(&self, focused: bool) {
        let news = self.adapter.borrow_mut().update_window_focus_state(focused);
        if let Some(news) = news {
            news.raise();
        }
    }

    pub fn answer(&self, w: WPARAM, l: LPARAM, content: &dyn Content) -> Option<LRESULT> {
        let answer = self
            .adapter
            .borrow_mut()
            .handle_wm_getobject(w, l, &mut First(content));
        answer.map(Into::into)
    }
}
