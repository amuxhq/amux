//! VoiceOver, through AccessKit. The tree is made only once something asks
//! for it, and again after each frame from then on.

use std::cell::OnceCell;
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::Once;

use accesskit_ios::{Adapter, CGPoint as Place};
use block2::RcBlock;
use gui::window::accesskit::{
    Action, ActionData, ActionHandler, ActionRequest, ActivationHandler, DeactivationHandler,
    NodeId, TreeId, TreeUpdate,
};
use gui::window::{Content, Fingers, Input, for_fingers};
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, Sel};
use objc2::{MainThreadMarker, MainThreadOnly, ffi, msg_send, sel};
use objc2_core_foundation::CGPoint;
use objc2_foundation::{NSArray, NSString};
use objc2_ui_kit::UIAccessibilityCustomAction;

use crate::stack::Clip;
use crate::view::View;

#[derive(Default)]
pub struct Access {
    adapter: OnceCell<Adapter>,
}

/// The page for VoiceOver, on a screen this many pixels to the point. What
/// has actions says its number, for [`actions`] to know it by.
fn told(content: &Rc<dyn Content>, scale: f32) -> TreeUpdate {
    let mut told = content.access();
    for_fingers(&mut told, Fingers::Apple, scale);
    for (id, node) in &mut told.nodes {
        if !node.custom_actions().is_empty() {
            node.set_author_id(id.0.to_string());
        }
    }
    told
}

/// AccessKit's elements do not tell VoiceOver of the actions they are given,
/// so their class is taught to.
fn teach_actions() {
    static TAUGHT: Once = Once::new();
    let Some(elements) = AnyClass::get(c"AccessKitNode") else {
        return;
    };
    TAUGHT.call_once(|| {
        let does: extern "C-unwind" fn(&AnyObject, Sel) -> *mut NSArray<_> = actions;
        // SAFETY: a function of an object and a selector that gives an
        // object, as the types say, in place of the one all objects have.
        unsafe {
            let does: Imp = std::mem::transmute(does);
            let named = sel!(accessibilityCustomActions);
            let elements = std::ptr::from_ref(elements).cast_mut();
            ffi::class_addMethod(elements, named, does, c"@@:".as_ptr());
        }
    });
}

extern "C-unwind" fn actions(
    element: &AnyObject,
    _: Sel,
) -> *mut NSArray<UIAccessibilityCustomAction> {
    let made = make_actions(element).unwrap_or_default();
    Retained::autorelease_return(NSArray::from_retained_slice(&made))
}

fn make_actions(element: &AnyObject) -> Option<Vec<Retained<UIAccessibilityCustomAction>>> {
    let main = MainThreadMarker::new()?;
    // SAFETY: what every accessibility element answers.
    let number: Option<Retained<NSString>> = unsafe { msg_send![element, accessibilityIdentifier] };
    let target = NodeId(number?.to_string().parse().ok()?);
    let around = |of: &AnyObject| -> Option<Retained<AnyObject>> {
        // SAFETY: the same, and only elements stand between one and its view.
        unsafe { msg_send![of, accessibilityContainer] }
    };
    let mut up = around(element)?;
    let view = loop {
        match up.downcast::<View>() {
            Ok(view) => break view,
            Err(element) => up = around(&element)?,
        }
    };
    let told = view.content().access();
    let (_, node) = told.nodes.iter().find(|(id, _)| *id == target)?;
    let made = node.custom_actions().iter().map(|action| {
        let (view, number) = (Weak::new(&*view), action.id);
        let does = RcBlock::new(move |_: NonNull<_>| {
            let view = view.load();
            if let Some(view) = &view {
                view.tell(Input::Access(ActionRequest {
                    action: Action::CustomAction,
                    target_tree: TreeId::ROOT,
                    target_node: target,
                    data: Some(ActionData::CustomAction(number)),
                }));
            }
            Bool::new(view.is_some())
        });
        // SAFETY: a block that is copied, and takes what it is given.
        unsafe {
            UIAccessibilityCustomAction::initWithName_actionHandler(
                UIAccessibilityCustomAction::alloc(main),
                &NSString::from_str(&action.description),
                RcBlock::as_ptr(&does),
            )
        }
    });
    Some(made.collect())
}

struct First(Rc<dyn Content>, f32);

impl ActivationHandler for First {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        Some(told(&self.0, self.1))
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
            let first = First(view.content().clone(), view.scale() as f32);
            let acts = Acts(Weak::new(view));
            let view: *const View = view;
            // SAFETY: the view holds this, so it is there for as long.
            unsafe { Adapter::new(view.cast_mut().cast(), first, acts, Ends) }
        })
    }

    /// What the content drew, then the native views in it, which speak for
    /// themselves.
    pub fn elements(&self, view: &View, hosted: Vec<Retained<Clip>>) -> Retained<NSArray> {
        let drawn = self.adapter(view).accessibility_elements();
        teach_actions();
        // SAFETY: an array of objects, autoreleased.
        let drawn: Option<Retained<NSArray>> = unsafe { Retained::retain(drawn.cast()) };
        let mut all = drawn.map(|it| it.to_vec()).unwrap_or_default();
        all.extend(hosted.into_iter().map(|it| it.into()));
        NSArray::from_retained_slice(&all)
    }

    pub fn at(&self, view: &View, at: CGPoint) -> Option<Retained<AnyObject>> {
        let found = self.adapter(view).hit_test(Place::new(at.x, at.y));
        teach_actions();
        // SAFETY: an object, autoreleased, or none.
        unsafe { Retained::retain(found.cast()) }
    }

    pub fn update(&self, content: &Rc<dyn Content>, scale: f32) {
        let adapter = self.adapter.get();
        let events = adapter.and_then(|it| it.update_if_active(|| told(content, scale)));
        if let Some(events) = events {
            events.raise();
        }
    }
}
