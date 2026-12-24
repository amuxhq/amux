//! VoiceOver, through AccessKit. The tree is made only once something asks
//! for it, and again after each frame from then on.

use std::cell::OnceCell;
use std::rc::Rc;

use accesskit_ios::{Adapter, CGPoint as Place};
use gui::window::accesskit::{
    ActionHandler, ActionRequest, ActivationHandler, DeactivationHandler, TreeUpdate,
};
use gui::window::{Content, Input};
use objc2::rc::{Retained, Weak};
use objc2::runtime::AnyObject;
use objc2_core_foundation::CGPoint;
use objc2_foundation::NSArray;

use crate::stack::Clip;
use crate::view::View;

#[derive(Default)]
pub struct Access {
    adapter: OnceCell<Adapter>,
}

struct First(Rc<dyn Content>);

impl ActivationHandler for First {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        Some(self.0.access())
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

struct Ends;

impl DeactivationHandler for Ends {
    fn deactivate_accessibility(&mut self) {}
}

impl Access {
    fn adapter(&self, view: &View) -> &Adapter {
        self.adapter.get_or_init(|| {
            let (first, acts) = (First(view.content().clone()), Acts(Weak::new(view)));
            let view: *const View = view;
            // SAFETY: the view holds this, so it is there for as long.
            unsafe { Adapter::new(view.cast_mut().cast(), first, acts, Ends) }
        })
    }

    /// What the content drew, then the native views in it, which speak for
    /// themselves.
    pub fn elements(&self, view: &View, hosted: Vec<Retained<Clip>>) -> Retained<NSArray> {
        let drawn = self.adapter(view).accessibility_elements();
        // SAFETY: an array of objects, autoreleased.
        let drawn: Option<Retained<NSArray>> = unsafe { Retained::retain(drawn.cast()) };
        let mut all = drawn.map(|it| it.to_vec()).unwrap_or_default();
        all.extend(hosted.into_iter().map(|it| it.into()));
        NSArray::from_retained_slice(&all)
    }

    pub fn at(&self, view: &View, at: CGPoint) -> Option<Retained<AnyObject>> {
        let found = self.adapter(view).hit_test(Place::new(at.x, at.y));
        // SAFETY: an object, autoreleased, or none.
        unsafe { Retained::retain(found.cast()) }
    }

    pub fn update(&self, content: &Rc<dyn Content>) {
        let adapter = self.adapter.get();
        let events = adapter.and_then(|it| it.update_if_active(|| content.access()));
        if let Some(events) = events {
            events.raise();
        }
    }
}
