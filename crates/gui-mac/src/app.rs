//! The process as an app: its life, its menu bar, and one look round at every
//! window after anything happens.

use std::cell::{Cell, RefCell};
use std::ffi::CString;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use dispatch2::{DispatchQueue, DispatchTime};
use gui::window::{Input, Life, MenuItem, Time};
use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate,
    NSEventTrackingRunLoopMode, NSMenuItem, NSMenuItemValidation, NSWindow,
};
use objc2_foundation::{NSNotification, NSObject, NSRunLoop};
use objc2_quartz_core::CACurrentMediaTime;

use crate::menus;
use crate::window::Window;

/// Runs the app until it quits, which ends the process.
pub fn run(app: Rc<dyn Life>) -> ! {
    let mtm = MainThreadMarker::new().expect("AppKit runs on the first thread");
    let application = prepare(app, mtm);
    application.setActivationPolicy(NSApplicationActivationPolicy::Regular);
    application.run();
    std::process::exit(0)
}

/// Ends the app, as its menu's Quit does. Says whether it is ending: the
/// system ends no app that has a sheet up, and only then does this return.
pub fn quit() -> bool {
    if let Some(mtm) = MainThreadMarker::new() {
        NSApplication::sharedApplication(mtm).terminate(None);
    }
    false
}

/// Has [`Life::woken`] called soon on the first thread. From any thread; many
/// calls before it runs make one.
pub fn wake() {
    static ASKED: AtomicBool = AtomicBool::new(false);
    if !ASKED.swap(true, Ordering::AcqRel) {
        DispatchQueue::main().exec_async(|| {
            ASKED.store(false, Ordering::Release);
            if let Some(app) = app() {
                app.woken();
            }
            look_round();
        });
    }
}

/// The same once this long has gone, unless one asked for before is still to
/// come.
pub fn wake_in(time: Duration) {
    static WAITS: AtomicBool = AtomicBool::new(false);
    if WAITS.swap(true, Ordering::AcqRel) {
        return;
    }
    let at = DispatchTime::try_from(time).unwrap_or(DispatchTime::NOW);
    let _ = DispatchQueue::main().after(at, || {
        WAITS.store(false, Ordering::Release);
        wake();
    });
}

#[derive(Default)]
struct Running {
    app: RefCell<Option<Rc<dyn Life>>>,
    /// AppKit holds its delegate only weakly.
    delegate: RefCell<Option<Retained<Delegate>>>,
    windows: RefCell<Vec<Window>>,
    /// The window whose menus are up: the last one to have the keyboard.
    front: RefCell<Option<Window>>,
    menus: RefCell<Option<Rc<Vec<MenuItem>>>>,
    latest: Cell<f64>,
}

thread_local!(static RUNNING: Running = Running::default());

pub(crate) fn prepare(app: Rc<dyn Life>, mtm: MainThreadMarker) -> Retained<NSApplication> {
    let application = NSApplication::sharedApplication(mtm);
    let delegate: Retained<Delegate> = unsafe { msg_send![Delegate::alloc(mtm), init] };
    application.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    // Every window here is one of its own; tabs would only be a second way
    // to have two.
    NSWindow::setAllowsAutomaticWindowTabbing(false, mtm);
    RUNNING.with(|running| {
        running.app.replace(Some(app));
        running.delegate.replace(Some(delegate));
    });
    follow_menus(mtm);
    application
}

/// The time now, on the clock every content is told the time by: the one the
/// display's refreshes are told in, counted from when the Mac started.
pub fn now() -> Time {
    at(CACurrentMediaTime())
}

/// The time to tell a content for a moment on that clock. A frame is told the
/// moment it will show, a little ahead, so time is held from going back for
/// what happens before then.
pub(crate) fn at(moment: f64) -> Time {
    RUNNING.with(|running| {
        let latest = running.latest.get().max(moment);
        running.latest.set(latest);
        Duration::from_secs_f64(latest)
    })
}

/// Has every window do what its content now wants. After anything told to
/// one, since what happens in one may change another.
pub(crate) fn look_round() {
    let windows = RUNNING.with(|running| running.windows.borrow().clone());
    for window in &windows {
        window.view.follow();
    }
    if let Some(mtm) = MainThreadMarker::new() {
        follow_menus(mtm);
    }
}

#[cfg(feature = "unseen")]
pub(crate) fn refresh_unseen() {
    let windows = RUNNING.with(|running| running.windows.borrow().clone());
    for window in &windows {
        window.view.refresh_unseen();
    }
}

/// When a window nobody sees is next to be drawn.
#[cfg(feature = "unseen")]
pub(crate) fn unseen_due() -> Option<Time> {
    let windows = RUNNING.with(|running| running.windows.borrow().clone());
    windows.iter().filter_map(|it| it.view.unseen_due()).min()
}

pub(crate) fn opened(window: &Window) {
    RUNNING.with(|running| running.windows.borrow_mut().push(window.clone()));
}

pub(crate) fn in_front(window: &NSWindow) {
    RUNNING.with(|running| {
        let windows = running.windows.borrow();
        if let Some(found) = windows.iter().find(|it| it.is(window)) {
            running.front.replace(Some(found.clone()));
        }
    });
}

pub(crate) fn closed(window: &NSWindow) {
    let found = RUNNING.with(|running| {
        let windows = running.windows.borrow();
        windows.iter().find(|it| it.is(window)).cloned()
    });
    if let (Some(app), Some(window)) = (app(), found) {
        app.closed(window.name());
    }
    look_round();
}

fn app() -> Option<Rc<dyn Life>> {
    RUNNING.with(|running| running.app.borrow().clone())
}

fn front() -> Option<Window> {
    RUNNING.with(|running| running.front.borrow().clone())
}

fn follow_menus(mtm: MainThreadMarker) {
    let menus = front().map(|it| it.view.wanted().menus).unwrap_or_default();
    let same = RUNNING.with(|running| running.menus.borrow().as_ref() == Some(&menus));
    // Not under the person's hand: a menu that is open is let be, and the
    // next look round puts the new ones up.
    let open = NSRunLoop::currentRunLoop()
        .currentMode()
        .is_some_and(|mode| &*mode == unsafe { NSEventTrackingRunLoopMode });
    let delegate = RUNNING.with(|running| running.delegate.borrow().clone());
    if let (false, false, Some(app), Some(delegate)) = (same, open, app(), delegate) {
        RUNNING.with(|running| running.menus.replace(Some(menus.clone())));
        menus::put_up(&menus, app.name(), &delegate, mtm);
    }
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AmuxAppDelegate"]
    struct Delegate;

    impl Delegate {
        #[unsafe(method(chosen:))]
        fn chosen(&self, item: &NSMenuItem) {
            if let Some(front) = front() {
                front.view.tell(Input::Chosen(item.tag() as u32));
            }
        }
    }

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl NSMenuItemValidation for Delegate {
        #[unsafe(method(validateMenuItem:))]
        fn validate(&self, item: &NSMenuItem) -> bool {
            front().is_some_and(|it| it.view.ready(item))
        }
    }

    unsafe impl NSApplicationDelegate for Delegate {
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn finished_launching(&self, _: &NSNotification) {
            if let Some(app) = app() {
                app.started();
            }
            look_round();
        }

        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn reopen(&self, application: &NSApplication, visible: bool) -> bool {
            // A window in the Dock comes back out of it the system's way.
            let docked = application.windows().iter().any(|it| it.isMiniaturized());
            let system = visible || docked;
            if let (false, Some(app)) = (system, app()) {
                app.reopened();
                look_round();
            }
            system
        }

        #[unsafe(method(applicationWillTerminate:))]
        fn terminating(&self, _: &NSNotification) {
            // Taken out first: the system closes the windows after this,
            // which is not the person closing them.
            if let Some(app) = RUNNING.with(|running| running.app.take()) {
                app.quitting();
            }
        }
    }
);

/// Writes that something went wrong where Console shows it: an app started by
/// the system has no other place to say so.
pub fn log(line: &str) {
    eprintln!("{line}");
    if let Ok(line) = CString::new(line) {
        // SAFETY: both are strings that end, and the one says to read the
        // other.
        unsafe { libc::syslog(libc::LOG_ERR, c"%s".as_ptr(), line.as_ptr()) };
    }
}
