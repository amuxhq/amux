//! The app's life: starting, its messages, when frames are due, and quitting.

use std::cell::{Cell, OnceCell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

use gui::window::{Life, Time};
use windows::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, LRESULT, WPARAM,
};
use windows::Win32::Graphics::Direct3D11::ID3D11Device4;
use windows::Win32::Graphics::DirectComposition::DCompositionWaitForCompositorClock;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, INFINITE, WaitForSingleObject,
};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, Interface, Result, w};

use crate::gpu::Gpu;
use crate::stage::Stage;
use crate::typing::TextServices;
use crate::window::{Inner, Window};
use crate::{look, page};

const WAKE: u32 = WM_APP;
const REFRESH: u32 = WM_APP + 1;
const REOPEN: u32 = WM_APP + 2;
const PAGES: u32 = WM_APP + 3;
const LOST: u32 = WM_APP + 4;
const SETTLE: u32 = WM_APP + 5;
const LEAVE: u32 = WM_APP + 6;
const NEXT_FRAME: usize = 1;
const WAKE_LATER: usize = 2;

/// The window that is never seen, which messages for the app go to.
static HUB: AtomicIsize = AtomicIsize::new(0);
static WAKING: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// Never let go of. What a thread keeps is dropped as the process ends,
    /// after its other threads are gone, and an app that waits for one of
    /// its own there waits for good.
    static HERE: OnceCell<&'static Here> = const { OnceCell::new() };
}

/// What the app's thread keeps.
pub struct Here {
    app: Rc<dyn Life>,
    /// Where pages keep what they remember.
    keeps: PathBuf,
    pub stage: Rc<Stage>,
    pub text: TextServices,
    windows: RefCell<Vec<Rc<Inner>>>,
    started: Instant,
    /// Asks for one message at the display's next refresh.
    refreshes: Sender<()>,
    /// One was asked for and has not come.
    refreshing: Cell<bool>,
}

/// Tells the app's own thread something, from any thread.
fn post(message: u32) {
    let hub = HUB.load(Ordering::Acquire);
    if hub != 0 {
        // SAFETY: a message to our own window; one that is gone is an error.
        let _ = unsafe { PostMessageW(Some(HWND(hub as _)), message, WPARAM(0), LPARAM(0)) };
    }
}

/// Has [`Life::woken`] called on the app's own thread. From any thread.
pub fn wake() {
    if HUB.load(Ordering::Acquire) != 0 && !WAKING.swap(true, Ordering::AcqRel) {
        post(WAKE);
    }
}

/// The same once this long has gone, on the app's own thread, in place of the
/// one asked for before. The system may ring a little early, so whoever waits
/// for a time looks at the clock and asks again.
pub fn wake_in(time: Duration) {
    let hub = HWND(HUB.load(Ordering::Acquire) as _);
    let time = time.as_micros().div_ceil(1000) as u32;
    // SAFETY: our own timer; it replaces the one before.
    unsafe { SetTimer(Some(hub), WAKE_LATER, time, None) };
}

/// Has [`page::news`] looked at, from any thread.
pub(crate) fn wake_pages() {
    post(PAGES);
}

/// Has [`settle`] called once the call under way is over, for what changed
/// in one that may not.
pub(crate) fn settle_soon() {
    post(SETTLE);
}

/// Ends the app, once what is under way is done. Says whether it is ending,
/// which nothing here refuses.
pub fn quit() -> bool {
    // SAFETY: posts a message to this thread.
    unsafe { PostQuitMessage(0) };
    true
}

fn hub_class(name: &str) -> HSTRING {
    HSTRING::from(format!("{name} hub"))
}

/// The window for messages of an app of this name that runs, and its process.
fn running(name: &str) -> Option<(HWND, u32)> {
    let mut process = 0;
    // SAFETY: only looks.
    let hub = unsafe {
        let hub = FindWindowExW(Some(HWND_MESSAGE), None, &hub_class(name), None).ok()?;
        GetWindowThreadProcessId(hub, Some(&mut process));
        hub
    };
    Some((hub, process))
}

/// Has the app of this name quit, if it runs, as its person would. Says which
/// process that is, which takes a moment to end.
pub fn quit_running(name: &str) -> Option<u32> {
    let (hub, process) = running(name)?;
    // SAFETY: a message with nothing in it.
    let _ = unsafe { PostMessageW(Some(hub), LEAVE, WPARAM(0), LPARAM(0)) };
    Some(process)
}

/// Runs an app until it quits, and the process with it. What its pages remember
/// is kept in the folder `keeps`.
pub fn run(app: Rc<dyn Life>, keeps: &Path) -> ! {
    // SAFETY: looks for another of this app, and tells it.
    unsafe {
        let one = CreateMutexW(None, false, &HSTRING::from(format!("{} runs", app.name())));
        if one.is_ok() && GetLastError() == ERROR_ALREADY_EXISTS {
            if let Some((hub, process)) = running(app.name()) {
                // Only the app a person just started may bring a window to
                // the front; that right goes to the one that runs.
                let _ = AllowSetForegroundWindow(process);
                let _ = PostMessageW(Some(hub), REOPEN, WPARAM(0), LPARAM(0));
            }
            std::process::exit(0);
        }
    }
    prepare(app, keeps);
    let mut message = MSG::default();
    // SAFETY: the loop every window's messages come through.
    unsafe {
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            pass_on(&message);
        }
    }
    end()
}

/// Has a message seen to by the window it is for. Keys are translated by our
/// windows themselves, which have to know what they typed.
pub(crate) fn pass_on(message: &MSG) {
    // SAFETY: a message as it came.
    unsafe {
        if !here_do(|here| here.ours(message.hwnd)) {
            let _ = TranslateMessage(message);
        }
        DispatchMessageW(message);
    }
}

pub(crate) fn end() -> ! {
    for window in all_windows() {
        window.remember();
    }
    here_do(|here| here.app.clone()).quitting();
    page::close_all();
    std::process::exit(0)
}

/// Makes the process one that has windows, and starts the app.
pub(crate) fn prepare(app: Rc<dyn Life>, keeps: &Path) {
    // WebView2 adds these to what the app itself says, and the last one wins,
    // so whoever sets them could send a page's requests past its proxy.
    // SAFETY: no other thread of ours runs yet.
    unsafe { std::env::remove_var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS") };
    let class = hub_class(app.name());
    // SAFETY: start-up calls, in the order the system wants them: scaling
    // before any window, COM before anything that uses it.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        // Drag and drop wants this over plain COM.
        let _ = OleInitialize(None);
        look::allow_dark_menus();
        let module = GetModuleHandleW(None).expect("a program has a module");
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(hub),
            hInstance: module.into(),
            lpszClassName: windows::core::PCWSTR(class.as_ptr()),
            ..Default::default()
        });
        let hub = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            &class,
            None,
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(module.into()),
            None,
        )
        .expect("a window for messages can always be made");
        HUB.store(hub.0 as isize, Ordering::Release);
    }
    let here = Here {
        stage: Rc::new(Stage::new().expect("the desktop is composed")),
        text: TextServices::new(),
        windows: RefCell::default(),
        started: Instant::now(),
        refreshes: refreshes(),
        refreshing: Cell::new(false),
        app: app.clone(),
        keeps: keeps.to_owned(),
    };
    HERE.with(|it| {
        it.set(Box::leak(Box::new(here)))
            .ok()
            .expect("an app is run once")
    });
    app.started();
    settle();
}

/// A thread that waits for the display, so the app's own can wait for
/// messages. It sleeps while no frame is wanted.
fn refreshes() -> Sender<()> {
    let (ask, asked) = channel();
    std::thread::Builder::new()
        .name("refresh".into())
        .spawn(move || {
            while asked.recv().is_ok() {
                // SAFETY: only waits.
                unsafe { DCompositionWaitForCompositorClock(None, INFINITE) };
                post(REFRESH);
            }
        })
        .expect("a thread can be started");
    ask
}

/// Has it noticed when a graphics device goes. Its pictures go with it, and
/// a window nothing happens in would not find out by drawing.
///
/// One event and one thread see to every device there ever is: a device that
/// is let go of never signals.
pub(crate) fn watch(gpu: &Gpu) -> Result<()> {
    static GONE: OnceLock<isize> = OnceLock::new();
    let gone = GONE.get_or_init(|| {
        // SAFETY: the event is never closed.
        let gone = unsafe { CreateEventW(None, false, false, None) };
        let gone = gone.expect("an event can be made").0 as isize;
        std::thread::Builder::new()
            .name("graphics lost".into())
            .spawn(move || {
                loop {
                    // SAFETY: only waits.
                    unsafe { WaitForSingleObject(HANDLE(gone as _), INFINITE) };
                    post(LOST);
                }
            })
            .expect("a thread can be started");
        gone
    });
    let device: ID3D11Device4 = gpu.device.cast()?;
    // SAFETY: the event outlives every device.
    unsafe { device.RegisterDeviceRemovedEvent(HANDLE(*gone as _)) }?;
    Ok(())
}

pub fn here_do<R>(with: impl FnOnce(&Here) -> R) -> R {
    HERE.with(|here| with(here.get().expect("this is the thread that runs the app")))
}

/// Whether the app runs on this thread, for a window told something as the
/// process ends.
fn is_app() -> bool {
    HERE.with(|here| here.get().is_some())
}

/// The time every content is told, for what an app tells one from outside a
/// call of the window's.
pub fn now() -> Time {
    here_do(|here| here.started.elapsed())
}

/// As the app is known, for what is kept under its name.
pub fn name() -> String {
    here_do(|here| here.app.name().to_owned())
}

/// Where pages keep what they remember.
pub fn keeps() -> PathBuf {
    here_do(|here| here.keeps.clone())
}

pub fn add(window: Rc<Inner>) {
    here_do(|here| here.windows.borrow_mut().push(window));
}

pub fn all_windows() -> Vec<Rc<Inner>> {
    here_do(|here| here.windows.borrow().clone())
}

/// A window for a page to be in until it is placed in one.
pub fn hub_window() -> HWND {
    HWND(HUB.load(Ordering::Acquire) as _)
}

pub fn told_closed(window: &Window) {
    let app = here_do(|here| here.app.clone());
    app.closed(window.name());
    settle();
}

pub fn told_quitting() {
    let app = here_do(|here| here.app.clone());
    app.quitting();
}

impl Here {
    fn ours(&self, window: HWND) -> bool {
        self.windows.borrow().iter().any(|it| it.hwnd == window)
    }
}

/// After the app or a window was told anything: does what the contents
/// asked, and what they now want. One window's news may change another, so
/// all of them are looked at.
pub fn settle() {
    if !is_app() {
        return;
    }
    let windows = all_windows();
    let next = || {
        let mut asked = windows.iter();
        asked.find_map(|window| window.next_ask().map(|ask| (window, ask)))
    };
    while let Some((window, ask)) = next() {
        window.carry_out(ask);
    }
    for window in &windows {
        window.look();
    }
    schedule(&windows);
}

/// Sees to it that the next frame anybody wants comes when it is due.
fn schedule(windows: &[Rc<Inner>]) {
    let now = now();
    let due = windows.iter().filter_map(|window| window.due(now)).min();
    let hub = HWND(HUB.load(Ordering::Acquire) as _);
    let Some(due) = due else {
        // SAFETY: our own timer.
        let _ = unsafe { KillTimer(Some(hub), NEXT_FRAME) };
        return;
    };
    let wait = due.saturating_sub(now).as_millis();
    if wait > 8 {
        let wait = wait.min(u128::from(u32::MAX >> 1)) as u32;
        // SAFETY: our own timer; it replaces the one before.
        unsafe { SetTimer(Some(hub), NEXT_FRAME, wait, None) };
    } else {
        here_do(|here| {
            if !here.refreshing.replace(true) {
                let _ = here.refreshes.send(());
            }
        });
    }
}

extern "system" fn hub(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let app = || here_do(|here| here.app.clone());
    match message {
        WAKE => {
            // First, so a wake while it looks is another.
            WAKING.store(false, Ordering::Release);
            app().woken();
            settle();
        }
        PAGES => {
            page::news();
            settle();
        }
        REOPEN => {
            app().reopened();
            settle();
        }
        LOST => {
            here_do(|here| here.stage.let_go_if_lost());
            settle();
        }
        SETTLE => settle(),
        LEAVE => _ = quit(),
        REFRESH => {
            here_do(|here| here.refreshing.set(false));
            let now = now();
            let windows = all_windows();
            for window in &windows {
                if window.due(now).is_some_and(|due| due <= now) {
                    window.draw();
                }
            }
            settle();
        }
        WM_TIMER if w.0 == WAKE_LATER => {
            // SAFETY: our own timer, which rings once.
            let _ = unsafe { KillTimer(Some(window), WAKE_LATER) };
            wake();
        }
        WM_TIMER => {
            // SAFETY: our own timer, which rings once.
            let _ = unsafe { KillTimer(Some(window), NEXT_FRAME) };
            here_do(|here| {
                if !here.refreshing.replace(true) {
                    let _ = here.refreshes.send(());
                }
            });
        }
        // SAFETY: what is not for us goes to the system as it came.
        _ => return unsafe { DefWindowProcW(window, message, w, l) },
    }
    LRESULT(0)
}

/// The class every window of the app is made from.
pub fn class() -> windows::core::PCWSTR {
    static MADE: OnceLock<()> = OnceLock::new();
    let class = w!("amux window");
    MADE.get_or_init(|| {
        // SAFETY: registers a class whose parts all outlive the process.
        unsafe {
            let module = GetModuleHandleW(None).expect("a program has a module");
            RegisterClassExW(&WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(crate::window::procedure),
                hInstance: module.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                // The program's own icon, where it was linked with one.
                hIcon: LoadIconW(Some(module.into()), windows::core::PCWSTR(1 as _))
                    .unwrap_or_default(),
                lpszClassName: class,
                ..Default::default()
            });
        }
    });
    class
}
