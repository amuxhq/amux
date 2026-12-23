//! A window's frame, as today's Mac apps have it: the content reaches up
//! under a title bar that draws nothing but the system's three buttons.

use std::cell::RefCell;
use std::rc::Rc;

use gui::geom::Size;
use gui::window::{Ask, Content};
use objc2::rc::{Allocated, Retained};
use objc2::runtime::ProtocolObject;
use objc2::{ClassType, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send};
use objc2_app_kit::{
    NSApplication, NSBackingStoreType, NSResponder, NSTitlebarSeparatorStyle, NSView, NSWindow,
    NSWindowButton, NSWindowCollectionBehavior, NSWindowStyleMask, NSWindowTabbingMode,
    NSWindowTitleVisibility,
};
use objc2_foundation::{NSObjectProtocol, NSPoint, NSRect, NSSize, NSString};

use crate::app;
use crate::view::View;

/// How a window is first put up.
#[derive(Clone, Copy, Debug)]
pub struct Opening {
    /// Tells the app's windows apart, and is what the system remembers the
    /// window's place and size under.
    pub name: &'static str,
    /// The content's size in points, the first time.
    pub size: Size,
    /// How tall in points the content draws its own title row, with the
    /// system's buttons in the middle of it. Without one the window has the
    /// system's title bar.
    pub title_row: Option<f32>,
}

/// How far in the first of the system's buttons stands, how far apart they
/// are, and the room all three take.
const BUTTONS_IN: f64 = 17.0;
const BUTTONS_APART: f64 = 20.0;
pub(crate) const BUTTONS_ROOM: f64 = 80.0;

/// A window's frame, and the name its place is remembered under.
type Was = (NSRect, Retained<NSString>);

/// A window with its content. Copies are the same window.
#[derive(Clone)]
pub struct Window {
    window: Retained<NSWindow>,
    pub(crate) view: Retained<View>,
    name: &'static str,
    /// Where it was before it was made compact, and the name its place was
    /// remembered under.
    was: Rc<RefCell<Option<Was>>>,
}

impl Window {
    /// Makes a window, drawn but not yet on screen: [`Self::show`] is next.
    pub fn open(how: Opening, content: Rc<dyn Content>) -> Self {
        let mtm = MainThreadMarker::new().expect("windows are opened on the first thread");
        let window = Self::with(Panel::alloc(mtm), how, content, false);
        window.window.center();
        let name = NSString::from_str(how.name);
        window.window.setFrameAutosaveName(&name);
        window
    }

    /// `unseen` draws it as the window in front though nobody sees it.
    pub(crate) fn with<T: ClassType + Message + AsRef<NSWindow>>(
        made: Allocated<T>,
        how: Opening,
        content: Rc<dyn Content>,
        unseen: bool,
    ) -> Self {
        let mtm = MainThreadMarker::new().expect("windows are opened on the first thread");
        let mut style = NSWindowStyleMask::Titled
            | NSWindowStyleMask::Closable
            | NSWindowStyleMask::Miniaturizable
            | NSWindowStyleMask::Resizable;
        if how.title_row.is_some() {
            style |= NSWindowStyleMask::FullSizeContentView;
        }
        let size = NSSize::new(how.size.width.into(), how.size.height.into());
        let window: Retained<T> = unsafe {
            msg_send![
                made,
                initWithContentRect: NSRect::new(NSPoint::ZERO, size),
                styleMask: style,
                backing: NSBackingStoreType::Buffered,
                defer: false,
            ]
        };
        let window: Retained<NSWindow> = (*window).as_ref().retain();
        unsafe { window.setReleasedWhenClosed(false) };
        window.setTabbingMode(NSWindowTabbingMode::Disallowed);
        window.setCollectionBehavior(NSWindowCollectionBehavior::FullScreenPrimary);
        if how.title_row.is_some() {
            window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
            window.setTitlebarAppearsTransparent(true);
            window.setTitlebarSeparatorStyle(NSTitlebarSeparatorStyle::None);
            // A movable window takes every press over its title bar as the
            // start of a move, and the row's buttons would never see one.
            // The view moves it, by the row's empty ground.
            window.setMovable(false);
        }
        let view = View::new(content, how.title_row.map(f64::from), unseen, size, mtm);
        window.setContentView(Some(&view));
        window.setDelegate(Some(ProtocolObject::from_ref(&*view)));
        window.makeFirstResponder(Some(&view));
        let opened = Self {
            window,
            view,
            name: how.name,
            was: Rc::default(),
        };
        app::opened(&opened);
        opened.view.keep_buttons();
        opened.view.stand();
        opened
    }

    pub fn name(&self) -> &'static str {
        self.name
    }

    /// Brings it in front of the person, wherever it was, with the keyboard.
    pub fn show(&self) {
        let application = NSApplication::sharedApplication(self.view.mtm());
        if self.window.isMiniaturized() {
            self.window.deminiaturize(None);
        }
        self.window.makeKeyAndOrderFront(None);
        application.activate();
    }

    /// Holds it at `size` points of content, about the same middle, where
    /// nobody can size it; and with none, gives it back the place and size it
    /// had. The held size is not remembered for the next launch.
    pub fn compact(&self, size: Option<Size>) {
        let held = self.was.borrow().is_some();
        match size {
            Some(size) if !held => {
                let frame = self.window.frame();
                let named = self.window.frameAutosaveName();
                *self.was.borrow_mut() = Some((frame, named));
                self.window.setFrameAutosaveName(&NSString::new());
                let style = self.window.styleMask() & !NSWindowStyleMask::Resizable;
                self.window.setStyleMask(style);
                let size = NSSize::new(size.width.into(), size.height.into());
                self.window.setContentSize(size);
                let new = self.window.frame().size;
                let x = frame.origin.x + (frame.size.width - new.width) / 2.0;
                let y = frame.origin.y + (frame.size.height - new.height) / 2.0;
                self.window.setFrameOrigin(NSPoint::new(x, y));
            }
            None if held => {
                let Some((frame, named)) = self.was.borrow_mut().take() else {
                    return;
                };
                let style = self.window.styleMask() | NSWindowStyleMask::Resizable;
                self.window.setStyleMask(style);
                self.window.setFrame_display(frame, true);
                if !named.is_empty() {
                    self.window.setFrameAutosaveName(&named);
                }
            }
            _ => return,
        }
        self.view.place_buttons();
    }

    /// As its close button does, but for telling the app.
    pub fn hide(&self) {
        self.window.orderOut(None);
    }

    pub fn shown(&self) -> bool {
        self.window.isVisible() || self.window.isMiniaturized()
    }

    pub(crate) fn is(&self, window: &NSWindow) -> bool {
        std::ptr::eq(&*self.window, window)
    }

    #[cfg(feature = "unseen")]
    pub(crate) fn system(&self) -> &NSWindow {
        &self.window
    }
}

impl gui::window::Window for Window {
    fn ask(&self, ask: Ask) {
        self.view.ask(ask);
    }
}

define_class!(
    #[unsafe(super(NSWindow))]
    #[thread_kind = MainThreadOnly]
    #[name = "AmuxWindow"]
    pub struct Panel;

    impl Panel {
        // A press in a page gives it the keyboard with no word to the view.
        #[unsafe(method(makeFirstResponder:))]
        fn make_first_responder(&self, responder: Option<&NSResponder>) -> bool {
            let done: bool = unsafe { msg_send![super(self), makeFirstResponder: responder] };
            if let Some(view) = self.contentView().and_then(|it| it.downcast::<View>().ok()) {
                view.keyboard_moved();
            }
            done
        }
    }

    unsafe impl NSObjectProtocol for Panel {}
);

/// The view the system's buttons are in, and what holds that at the top.
pub(crate) fn title_bar(window: &NSWindow) -> Option<(Retained<NSView>, Retained<NSView>)> {
    let close = window.standardWindowButton(NSWindowButton::CloseButton)?;
    let bar = unsafe { close.superview() }?;
    let holder = unsafe { bar.superview() }?;
    Some((bar, holder))
}

/// Puts the system's buttons in the middle of a title row this tall. The
/// system lays them out anew, against the top edge, whenever the window
/// changes size, front or title.
pub(crate) fn place_buttons(window: &NSWindow, row: f64) {
    let button = |kind| window.standardWindowButton(kind);
    let Some((bar, holder)) = title_bar(window) else {
        return;
    };
    let Some(frame) = (unsafe { holder.superview() }) else {
        return;
    };
    let whole = frame.bounds().size;
    let placed = NSRect::new(
        NSPoint::new(0.0, whole.height - row),
        NSSize::new(whole.width, row),
    );
    if holder.frame() != placed {
        holder.setFrame(placed);
    }
    if bar.frame() != holder.bounds() {
        bar.setFrame(holder.bounds());
    }
    let kinds = [
        NSWindowButton::CloseButton,
        NSWindowButton::MiniaturizeButton,
        NSWindowButton::ZoomButton,
    ];
    for (at, kind) in kinds.into_iter().enumerate() {
        let Some(button) = button(kind) else { continue };
        let origin = NSPoint::new(
            BUTTONS_IN + at as f64 * BUTTONS_APART,
            ((row - button.frame().size.height) / 2.0).round(),
        );
        if button.frame().origin != origin {
            button.setFrameOrigin(origin);
        }
    }
}
