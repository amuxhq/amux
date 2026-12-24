//! VoiceOver, through AccessKit. The tree is made only once something asks
//! for it, and again after each frame from then on.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use accesskit_macos::Adapter;
use gui::window::accesskit::{ActionHandler, ActionRequest, ActivationHandler, TreeUpdate};
use gui::window::{Content, Input};
use objc2::rc::{Retained, Weak};
use objc2::runtime::AnyObject;
use objc2_foundation::{NSArray, NSPoint};

use crate::surfaces::Clip;
use crate::view::View;

#[derive(Default)]
pub struct Access {
    adapter: RefCell<Option<Adapter>>,
    focused: Cell<bool>,
}

/// AccessKit tells a Mac whether something is on, and not whether it is open.
/// The one is what AppKit's own triangle says for the other.
fn told(content: &Rc<dyn Content>) -> TreeUpdate {
    let mut told = content.access();
    for (_, node) in &mut told.nodes {
        if let Some(open) = node.is_expanded() {
            node.set_toggled(open.into());
        }
    }
    told
}

struct First<'a>(&'a Rc<dyn Content>);

impl ActivationHandler for First<'_> {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        Some(told(self.0))
    }
}

struct Acts(Weak<View>);

impl ActionHandler for Acts {
    fn do_action(&mut self, request: ActionRequest) {
        if let Some(view) = self.0.load() {
            view.tell(Input::Access(request));
        }
    }
}

impl Access {
    fn with<T>(&self, view: &View, ask: impl FnOnce(&mut Adapter) -> T) -> T {
        let mut adapter = self.adapter.borrow_mut();
        let adapter = adapter.get_or_insert_with(|| {
            let acts = Acts(Weak::new(view));
            let view: *const View = view;
            unsafe { Adapter::new(view.cast_mut().cast(), self.focused.get(), acts) }
        });
        ask(adapter)
    }

    /// What the content drew, then the pages in it, which speak for
    /// themselves.
    pub fn children(
        &self,
        view: &View,
        content: &Rc<dyn Content>,
        pages: Vec<Retained<Clip>>,
    ) -> Retained<NSArray> {
        let drawn = self.with(view, |it| it.view_children(&mut First(content)));
        let drawn: Option<Retained<NSArray>> = unsafe { Retained::retain(drawn.cast()) };
        let mut all = drawn.map(|it| it.to_vec()).unwrap_or_default();
        all.extend(pages.into_iter().map(|it| it.into()));
        NSArray::from_retained_slice(&all)
    }

    pub fn focused(&self, view: &View, content: &Rc<dyn Content>) -> Option<Retained<AnyObject>> {
        let found = self.with(view, |it| it.focus(&mut First(content)));
        unsafe { Retained::retain(found.cast()) }
    }

    pub fn at(
        &self,
        view: &View,
        content: &Rc<dyn Content>,
        at: NSPoint,
    ) -> Option<Retained<AnyObject>> {
        let at = accesskit_macos::NSPoint::new(at.x, at.y);
        let found = self.with(view, |it| it.hit_test(at, &mut First(content)));
        unsafe { Retained::retain(found.cast()) }
    }

    pub fn update(&self, content: &Rc<dyn Content>) {
        let events = match self.adapter.borrow_mut().as_mut() {
            Some(adapter) => adapter.update_if_active(|| told(content)),
            None => None,
        };
        // Not while the adapter is held: whoever hears of a change may ask
        // about it at once.
        if let Some(events) = events {
            events.raise();
        }
    }

    pub fn focus(&self, focused: bool) {
        self.focused.set(focused);
        let events = match self.adapter.borrow_mut().as_mut() {
            Some(adapter) => adapter.update_view_focus_state(focused),
            None => None,
        };
        if let Some(events) = events {
            events.raise();
        }
    }
}
