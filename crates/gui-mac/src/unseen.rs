//! A real window past the edge of every display, drawn as the window in
//! front, for tests and for tools that take pictures. It never takes the keyboard from whoever is at the Mac.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use block2::RcBlock;
use dispatch2::{
    _dispatch_source_type_timer, DispatchObject as _, DispatchQueue, DispatchRetained,
    DispatchSource, DispatchTime, dispatch_source_timer_flags_t,
};
use gui::seen::{Took, Used};
use gui::window::{Content, Life, Opening, Time};
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::NSObjectProtocol;
use objc2::{ClassType as _, MainThreadMarker, MainThreadOnly, define_class};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSEvent, NSEventMask, NSEventModifierFlags,
    NSEventType, NSScreen, NSView, NSWindow, NSWindowOcclusionState,
};
use objc2_core_foundation::{
    CFRunLoop, CFRunLoopActivity, CFRunLoopObserver, kCFRunLoopCommonModes,
};
use objc2_foundation::{
    NSActivityOptions, NSDate, NSDefaultRunLoopMode, NSPoint, NSProcessInfo, NSRect, NSSize,
    ns_string,
};

use crate::app;
use crate::window::{Panel, Window};

/// Starts the process as an app with nothing in the Dock, without running it:
/// [`turn`] does that a little at a time.
pub fn start(app: Rc<dyn Life>) {
    let mtm = MainThreadMarker::new().expect("AppKit runs on the first thread");
    let application = app::prepare(app, mtm);
    application.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    application.finishLaunching();
    // macOS lets an app with nothing in sight sleep between its timers.
    let awake = NSProcessInfo::processInfo().beginActivityWithOptions_reason(
        NSActivityOptions::UserInitiated | NSActivityOptions::LatencyCritical,
        ns_string!("Drawing windows nobody sees"),
    );
    std::mem::forget(awake);
    watch();
}

thread_local! {
    static TIMER: DispatchRetained<DispatchSource> = timer();
    /// What the timer is set for.
    static RINGS: Cell<Time> = const { Cell::new(Time::MAX) };
    /// When the stretch of work now going on began, by both clocks.
    static BEGAN: Cell<Option<(Duration, Instant)>> = const { Cell::new(None) };
    static TOOK: RefCell<Vec<Took>> = const { RefCell::new(Vec::new()) };
}

/// Notes each stretch between the run loop's waits. It is told last of all as
/// a wait begins, so what Core Animation does then is part of the stretch.
fn watch() {
    let told = RcBlock::new(|_: *mut CFRunLoopObserver, doing: CFRunLoopActivity| {
        match doing == CFRunLoopActivity::AfterWaiting {
            true => begins(),
            false => ends(),
        }
    });
    let waits = CFRunLoopActivity::AfterWaiting | CFRunLoopActivity::BeforeWaiting;
    // SAFETY: the block takes what the observer gives, on this thread.
    unsafe {
        let watching =
            CFRunLoopObserver::with_handler(None, waits.0, true, isize::MAX, Some(&told));
        let run_loop = CFRunLoop::current().expect("every thread has one");
        run_loop.add_observer(watching.as_deref(), kCFRunLoopCommonModes);
    }
}

fn begins() {
    if BEGAN.get().is_none() {
        BEGAN.set(Some((thread_time(), Instant::now())));
    }
}

fn ends() {
    if let Some((cpu, wall)) = BEGAN.take() {
        let took = Took {
            cpu: thread_time().saturating_sub(cpu),
            wall: wall.elapsed(),
        };
        TOOK.with_borrow_mut(|all| all.push(took));
    }
}

/// Does what an event would have the app do, as a stretch of its work.
pub fn event(work: impl FnOnce()) {
    begins();
    work();
    ends();
}

/// The stretches of work since this was last asked.
pub fn took() -> Vec<Took> {
    TOOK.take()
}

fn thread_time() -> Duration {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: it writes the one struct it is given.
    unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut time) };
    Duration::new(time.tv_sec as u64, time.tv_nsec as u32)
}

/// What this process has used so far.
pub fn used() -> Used {
    // SAFETY: each writes the one struct it is given, of the kind it is told.
    let (times, held) = unsafe {
        let mut times: libc::rusage = std::mem::zeroed();
        libc::getrusage(libc::RUSAGE_SELF, &mut times);
        let mut held: libc::rusage_info_v4 = std::mem::zeroed();
        let to = (&raw mut held).cast();
        libc::proc_pid_rusage(libc::getpid(), libc::RUSAGE_INFO_V4, to);
        (times, held)
    };
    let time = |it: libc::timeval| Duration::new(it.tv_sec as u64, it.tv_usec as u32 * 1000);
    Used {
        cpu: time(times.ru_utime) + time(times.ru_stime),
        memory: held.ri_phys_footprint,
    }
}

/// Has [`turn`] look at the windows at this moment, as a display's refresh
/// would, or sooner.
pub(crate) fn wake_by(at: Time) {
    if at < RINGS.get() {
        RINGS.set(at);
        let wait = at.saturating_sub(app::now());
        let at = DispatchTime::try_from(wait).unwrap_or(DispatchTime::NOW);
        TIMER.with(|timer| timer.set_timer(at, DispatchTime::FOREVER.0, 0));
    }
}

/// It rings by an event of our own that [`turn`] meets. macOS holds back every
/// timer of a process started in the background, by a tenth of a second and
/// more, but for those that are strict.
fn timer() -> DispatchRetained<DispatchSource> {
    let timer = unsafe {
        DispatchSource::new(
            &raw const _dispatch_source_type_timer as *mut _,
            0,
            dispatch_source_timer_flags_t::DISPATCH_TIMER_STRICT.0 as _,
            Some(DispatchQueue::main()),
        )
    };
    let post = RcBlock::new(|| {
        RINGS.set(Time::MAX);
        let event = NSEvent::otherEventWithType_location_modifierFlags_timestamp_windowNumber_context_subtype_data1_data2(
            NSEventType::ApplicationDefined,
            NSPoint::ZERO,
            NSEventModifierFlags::empty(),
            0.0,
            0,
            None,
            0,
            0,
            0,
        );
        let mtm = MainThreadMarker::new().expect("on the main queue");
        if let Some(event) = event {
            NSApplication::sharedApplication(mtm).postEvent_atStart(&event, false);
        }
    });
    unsafe { timer.set_event_handler_with_block(RcBlock::as_ptr(&post)) };
    timer.activate();
    timer
}

/// Whether it is a window nobody sees.
pub(crate) fn is(window: &NSWindow) -> bool {
    window.isKindOfClass(OffDisplay::class())
}

thread_local!(static ASKED: RefCell<Vec<String>> = RefCell::default());

/// A page asks something here, which nobody answers.
pub(crate) fn asks(what: &str) {
    println!("a page asks, and nobody answers: {what:?}");
    ASKED.with(|asked| asked.borrow_mut().push(what.to_owned()));
}

/// What pages asked since this was last asked.
pub fn asked() -> Vec<String> {
    ASKED.take()
}

/// Runs the app for this long.
pub fn turn(time: Duration) {
    let mtm = MainThreadMarker::new().expect("AppKit runs on the first thread");
    let application = NSApplication::sharedApplication(mtm);
    let until = app::now() + time;
    begins();
    // What the system leaves for later goes after each, as when it runs the app.
    while app::now() < until {
        autoreleasepool(|_| {
            wake_by(app::unseen_due().map_or(until, |due| due.min(until)));
            let event = application.nextEventMatchingMask_untilDate_inMode_dequeue(
                NSEventMask::Any,
                Some(&NSDate::distantFuture()),
                unsafe { NSDefaultRunLoopMode },
                true,
            );
            match event {
                Some(event) if event.r#type() == NSEventType::ApplicationDefined => {
                    app::refresh_unseen();
                }
                Some(event) => application.sendEvent(&event),
                None => {}
            }
        });
    }
    ends();
}

impl Window {
    /// Opens a window nobody sees.
    pub fn unseen(how: Opening, content: Rc<dyn Content>) -> Self {
        let mtm = MainThreadMarker::new().expect("windows are opened on the first thread");
        let window = Self::with(OffDisplay::alloc(mtm), how, content, true);
        window
            .system()
            .setFrameOrigin(NSPoint::new(-20000.0, -20000.0));
        window.system().orderBack(None);
        app::in_front(window.system());
        app::look_round();
        window
    }

    /// Gives it a size in points, as dragging its corner would.
    pub fn resize(&self, width: f64, height: f64) {
        self.system().setContentSize(NSSize::new(width, height));
    }

    /// Hands it an event as the system would.
    pub fn send(&self, event: &NSEvent) {
        self.system().sendEvent(event);
    }

    /// Presses a web page of its, at a place in points from the top left. A
    /// page in an app that is not in front takes its first press only as a
    /// call to come forward, so the window's own part is done here: it finds
    /// the view, gives it the keyboard and hands it the press.
    pub fn press_page(&self, x: f64, y: f64) {
        let inside = self.content_view();
        let at = NSPoint::new(x, inside.frame().size.height - y);
        let view = inside.hitTest(at).filter(|view| **view != *inside);
        let Some(view) = view else { return };
        self.system().makeFirstResponder(Some(&view));
        let event = |what| {
            NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                what,
                at,
                NSEventModifierFlags::empty(),
                NSProcessInfo::processInfo().systemUptime(),
                self.system().windowNumber(),
                None,
                0,
                1,
                1.0,
            )
            .expect("the system makes events")
        };
        view.mouseDown(&event(NSEventType::LeftMouseDown));
        view.mouseUp(&event(NSEventType::LeftMouseUp));
    }

    pub fn content_view(&self) -> Retained<NSView> {
        self.system().contentView().expect("made with one")
    }

    pub fn ns_window(&self) -> &NSWindow {
        self.system()
    }
}

define_class!(
    // The app drawing it is never in front, so AppKit would draw the window
    // as one in the background, with grey buttons. These are what it asks
    // before drawing one as active; the last three have no public name.
    #[unsafe(super(Panel, NSWindow))]
    #[thread_kind = MainThreadOnly]
    #[name = "AmuxUnseenWindow"]
    struct OffDisplay;

    impl OffDisplay {
        // AppKit otherwise pulls a titled window back onto a display.
        #[unsafe(method(constrainFrameRect:toScreen:))]
        fn constrain(&self, frame: NSRect, _: Option<&NSScreen>) -> NSRect {
            frame
        }

        #[unsafe(method(isKeyWindow))]
        fn is_key(&self) -> bool {
            true
        }

        #[unsafe(method(isMainWindow))]
        fn is_main(&self) -> bool {
            true
        }

        // WebKit asks this one, and a few seconds after a page's window goes
        // out of sight paints the page no more.
        #[unsafe(method(occlusionState))]
        fn occlusion_state(&self) -> NSWindowOcclusionState {
            NSWindowOcclusionState::Visible
        }

        #[unsafe(method(hasKeyAppearance))]
        fn has_key_appearance(&self) -> bool {
            true
        }

        #[unsafe(method(_hasActiveAppearance))]
        fn has_active_appearance(&self) -> bool {
            true
        }

        #[unsafe(method(_hasActiveControls))]
        fn has_active_controls(&self) -> bool {
            true
        }
    }

    unsafe impl NSObjectProtocol for OffDisplay {}
);
