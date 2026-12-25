//! VoiceOver, through AccessKit. The tree is made only once something asks
//! for it, and again after each frame from then on.

use std::cell::{OnceCell, RefCell};
use std::collections::HashSet;
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::OnceLock;

use accesskit_ios::{Adapter, CGPoint as Place};
use block2::RcBlock;
use gui::window::accesskit::{
    Action, ActionData, ActionHandler, ActionRequest, ActivationHandler, DeactivationHandler, Node,
    NodeId, Role, TreeId, TreeUpdate,
};
use gui::window::{Content, Fingers, Input, for_fingers, page_name};
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, Sel};
use objc2::{MainThreadMarker, MainThreadOnly, ffi, msg_send, sel};
use objc2_core_foundation::CGPoint;
use objc2_foundation::{NSArray, NSString};
use objc2_ui_kit::UIAccessibilityCustomAction;

use crate::stack::Stack;
use crate::view::View;

#[derive(Default)]
pub struct Access {
    adapter: OnceCell<Adapter>,
    /// The names of the places for native views that the page was told with.
    places: Rc<RefCell<HashSet<String>>>,
    /// It was not told of what was drawn while a driver measured.
    #[cfg(feature = "debug-tools")]
    missed: std::cell::Cell<bool>,
}

/// The page for VoiceOver, on a screen this many pixels to the point. What
/// has actions says its number, for [`actions`] to know it by.
fn told(content: &Rc<dyn Content>, scale: f32, places: &RefCell<HashSet<String>>) -> TreeUpdate {
    let mut told = content.access();
    for_fingers(&mut told, Fingers::Apple, scale);
    let mut places = places.borrow_mut();
    places.clear();
    for (id, node) in &mut told.nodes {
        fingers_scroll(node);
        if let Some(name) = node.author_id().filter(|_| node.role() == Role::WebView) {
            places.insert(name.to_owned());
            // What it is in would else count as having nothing in it.
            node.add_action(Action::Focus);
            continue;
        }
        if !node.custom_actions().is_empty() {
            node.set_author_id(id.0.to_string());
        }
    }
    told
}

/// AccessKit's iOS side takes a scroll for the way a finger moves, and a page
/// for the way the reader goes: a finger moving up goes down the page.
fn other_way(scroll: Action) -> Action {
    match scroll {
        Action::ScrollUp => Action::ScrollDown,
        Action::ScrollDown => Action::ScrollUp,
        Action::ScrollLeft => Action::ScrollRight,
        Action::ScrollRight => Action::ScrollLeft,
        other => other,
    }
}

fn fingers_scroll(node: &mut Node) {
    let ways = [
        Action::ScrollUp,
        Action::ScrollDown,
        Action::ScrollLeft,
        Action::ScrollRight,
    ];
    let offered = ways.map(|way| node.supports_action(way));
    for way in ways {
        node.remove_action(way);
    }
    for (way, _) in ways.iter().zip(offered).filter(|(_, offered)| *offered) {
        node.add_action(other_way(*way));
    }
}

/// How AccessKit's elements list what is in them.
static LISTS: OnceLock<Imp> = OnceLock::new();

/// AccessKit's elements do not tell VoiceOver of the actions they are given,
/// nor of the native views that stand among them, so their class is taught to.
fn teach() {
    let Some(elements) = AnyClass::get(c"AccessKitNode") else {
        return;
    };
    LISTS.get_or_init(|| {
        let does: extern "C-unwind" fn(&AnyObject, Sel) -> *mut NSArray<_> = actions;
        // SAFETY: a function of an object and a selector that gives an
        // object, as the types say, in place of the one all objects have.
        unsafe {
            let does: Imp = std::mem::transmute(does);
            let named = sel!(accessibilityCustomActions);
            let elements = std::ptr::from_ref(elements).cast_mut();
            ffi::class_addMethod(elements, named, does, c"@@:".as_ptr());
        }
        let lists: extern "C-unwind" fn(&AnyObject, Sel) -> *mut NSArray = lists;
        let method = elements.instance_method(sel!(accessibilityElements));
        let method = method.expect("a container lists its elements");
        // SAFETY: the same function in its place, which calls it.
        unsafe { method.set_implementation(std::mem::transmute::<_, Imp>(lists)) }
    });
}

extern "C-unwind" fn lists(element: &AnyObject, named: Sel) -> *mut NSArray {
    let own = LISTS.get().expect("this is in its place");
    // SAFETY: the method this one took the place of.
    let own: extern "C-unwind" fn(&AnyObject, Sel) -> *mut NSArray =
        unsafe { std::mem::transmute(*own) };
    // SAFETY: an array of objects, autoreleased, or none.
    let Some(all) = (unsafe { Retained::retain(own(element, named)) }) else {
        return std::ptr::null_mut();
    };
    let placed = view_of(element).map(|view| placed(view.stack(), Some(element), &all));
    Retained::autorelease_return(placed.map_or(all, |it| NSArray::from_retained_slice(&it)))
}

/// These elements of `container`, the native views in their places.
fn placed(stack: &Stack, container: Option<&AnyObject>, all: &NSArray) -> Vec<Retained<AnyObject>> {
    let clips = stack.clips();
    if clips.is_empty() {
        return all.to_vec();
    }
    let clip = |element: &AnyObject| {
        let name = name_of(element)?.to_string();
        let found = clips.iter().find(|(page, _)| page_name(*page) == name);
        let (_, clip) = found?;
        clip.listed_in(container);
        Some(clip.clone().into())
    };
    let all = all.to_vec().into_iter();
    all.map(|it| clip(&it).unwrap_or(it)).collect()
}

fn name_of(element: &AnyObject) -> Option<Retained<NSString>> {
    // SAFETY: what every accessibility element answers.
    unsafe { msg_send![element, accessibilityIdentifier] }
}

fn view_of(element: &AnyObject) -> Option<Retained<View>> {
    let around = |of: &AnyObject| -> Option<Retained<AnyObject>> {
        // SAFETY: the same, and only elements stand between one and its view.
        unsafe { msg_send![of, accessibilityContainer] }
    };
    let mut up = around(element)?;
    loop {
        match up.downcast::<View>() {
            Ok(view) => return Some(view),
            Err(element) => up = around(&element)?,
        }
    }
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
    let target = NodeId(name_of(element)?.to_string().parse().ok()?);
    let view = view_of(element)?;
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

struct First(Rc<dyn Content>, f32, Rc<RefCell<HashSet<String>>>);

impl ActivationHandler for First {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        Some(told(&self.0, self.1, &self.2))
    }
}

struct Acts(Weak<View>);

impl ActionHandler for Acts {
    fn do_action(&mut self, mut request: ActionRequest) {
        request.action = other_way(request.action);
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
        #[cfg(feature = "debug-tools")]
        if !crate::meter::is_unheard() && self.missed.take() {
            self.update(view.content(), view.scale() as f32);
        }
        self.adapter.get_or_init(|| {
            let first = First(
                view.content().clone(),
                view.scale() as f32,
                self.places.clone(),
            );
            let acts = Acts(Weak::new(view));
            let view: *const View = view;
            // SAFETY: the view holds this, so it is there for as long.
            unsafe { Adapter::new(view.cast_mut().cast(), first, acts, Ends) }
        })
    }

    /// What the content drew, with the native views in it, which speak for
    /// themselves. One the page does not tell of comes last.
    pub fn elements(&self, view: &View, stack: &Stack) -> Retained<NSArray> {
        let drawn = self.adapter(view).accessibility_elements();
        teach();
        // SAFETY: an array of objects, autoreleased.
        let drawn: Option<Retained<NSArray>> = unsafe { Retained::retain(drawn.cast()) };
        let mut all = drawn.map_or_else(Vec::new, |it| placed(stack, None, &it));
        let places = self.places.borrow();
        for (page, clip) in stack.clips() {
            if !places.contains(&page_name(page)) {
                clip.listed_in(None);
                all.push(clip.into());
            }
        }
        NSArray::from_retained_slice(&all)
    }

    pub fn at(&self, view: &View, at: CGPoint) -> Option<Retained<AnyObject>> {
        let found = self.adapter(view).hit_test(Place::new(at.x, at.y));
        teach();
        // SAFETY: an object, autoreleased, or none.
        unsafe { Retained::retain(found.cast()) }
    }

    pub fn update(&self, content: &Rc<dyn Content>, scale: f32) {
        #[cfg(feature = "debug-tools")]
        if crate::meter::is_unheard() {
            return self.missed.set(true);
        }
        let adapter = self.adapter.get();
        let events =
            adapter.and_then(|it| it.update_if_active(|| told(content, scale, &self.places)));
        if let Some(events) = events {
            events.raise();
        }
    }
}
