//! A real window past the edge of every display, drawn as the window in
//! front, for tools that take pictures. It never takes the keyboard from whoever is at the device.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use gui::geom::point;
use gui::seen::{Took, Used};
use gui::window::{Content, Life, Opening, Under};
use windows::Win32::Foundation::{FILETIME, LPARAM, RECT, WPARAM};
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
use windows::Win32::System::Threading::{GetCurrentProcess, GetCurrentThread, GetProcessTimes};
use windows::Win32::System::WindowsProgramming::QueryThreadCycleTime;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::look::WORN;
use crate::window::Window;
use crate::{app, page};

/// Starts the app without running it: [`turn`] does that a little at a time.
/// It is none that a second start would find.
pub fn start(app: Rc<dyn Life>) {
    let keeps = std::env::temp_dir().join(format!("{} unseen", app.name()));
    app::prepare(app, &keeps);
}

/// Dark or light, whatever the system is in.
pub fn wear(dark: bool) {
    WORN.set(Some(dark));
    for window in app::all_windows() {
        window.system_changed();
    }
    app::settle();
}

/// Runs the app for this long.
pub fn turn(time: Duration) {
    let until = Instant::now() + time;
    let mut message = MSG::default();
    // SAFETY: the loop every window's messages come through.
    unsafe {
        loop {
            if PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE).as_bool() {
                event(|| {
                    while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                        if message.message == WM_QUIT {
                            app::end();
                        }
                        app::pass_on(&message);
                    }
                });
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            // Rounded up, or the last of it would be spent spinning.
            let left = left.as_millis() as u32 + 1;
            MsgWaitForMultipleObjects(None, false, left, QS_ALLINPUT);
        }
    }
}

thread_local! {
    static TOOK: RefCell<Vec<Took>> = const { RefCell::new(Vec::new()) };
}

/// Does what an event would have the app do, as a stretch of its work.
pub fn event(work: impl FnOnce()) {
    let (cycles, wall) = (thread_cycles(), Instant::now());
    work();
    let cycles = thread_cycles() - cycles;
    let took = Took {
        cpu: Duration::from_secs_f64(cycles as f64 / *CYCLES),
        wall: wall.elapsed(),
    };
    TOOK.with_borrow_mut(|all| all.push(took));
}

/// The stretches of work since this was last asked.
pub fn took() -> Vec<Took> {
    TOOK.take()
}

/// The thread's times are told in steps of 16 ms, its cycles exactly.
fn thread_cycles() -> u64 {
    let mut cycles = 0;
    // SAFETY: it writes the one number it is given.
    let _ = unsafe { QueryThreadCycleTime(GetCurrentThread(), &mut cycles) };
    cycles
}

/// Cycles a second, as the thread's are counted: the most seen in a few short
/// spins, since the thread may lose the processor in any of them.
static CYCLES: LazyLock<f64> = LazyLock::new(|| {
    let spin = |_| {
        let (cycles, wall) = (thread_cycles(), Instant::now());
        while wall.elapsed() < Duration::from_millis(5) {}
        (thread_cycles() - cycles) as f64 / wall.elapsed().as_secs_f64()
    };
    (0..8).map(spin).fold(1.0, f64::max)
});

/// What this process has used so far.
pub fn used() -> Used {
    let [mut made, mut ended, mut system, mut own] = [FILETIME::default(); 4];
    let mut held = PROCESS_MEMORY_COUNTERS_EX::default();
    let size = size_of_val(&held) as u32;
    // SAFETY: each writes the structs it is given, of the size it is told.
    unsafe {
        let this = GetCurrentProcess();
        let _ = GetProcessTimes(this, &mut made, &mut ended, &mut system, &mut own);
        let _ = GetProcessMemoryInfo(this, (&raw mut held).cast(), size);
    }
    let time = |it: FILETIME| {
        let steps = u64::from(it.dwHighDateTime) << 32 | u64::from(it.dwLowDateTime);
        Duration::from_nanos(steps * 100)
    };
    Used {
        cpu: time(system) + time(own),
        memory: held.PrivateUsage as u64,
    }
}

impl Window {
    /// Opens a window nobody sees.
    pub fn unseen(how: Opening, content: Rc<dyn Content>) -> Self {
        let window = Self::with(how, content, true);
        // SAFETY: our own window.
        unsafe {
            let _ = ShowWindow(window.0.hwnd, SW_SHOWNOACTIVATE);
            // The system's own title bar, drawn as the front window's.
            DefWindowProcW(window.0.hwnd, WM_NCACTIVATE, WPARAM(1), LPARAM(0));
        }
        app::settle();
        window
    }

    /// Presses a web page of its, at a place in points from the top left.
    pub fn press_page(&self, x: f64, y: f64) {
        let scale = f64::from(self.0.scale());
        let at = point((x * scale) as f32, (y * scale) as f32);
        if let Under::Page(number) = self.0.content.under(at) {
            page::pointer(number, WM_LBUTTONDOWN, WPARAM(1), at);
            page::pointer(number, WM_LBUTTONUP, WPARAM(0), at);
        }
    }

    /// Gives it a size in points, as dragging its corner would.
    pub fn resize(&self, width: f64, height: f64) {
        let hwnd = self.0.hwnd;
        let scale = f64::from(self.0.scale());
        let [width, height] = [width, height].map(|it| (it * scale).round() as i32);
        let (mut whole, mut inside) = (RECT::default(), RECT::default());
        // SAFETY: our own window.
        unsafe {
            let _ = GetWindowRect(hwnd, &mut whole);
            let _ = GetClientRect(hwnd, &mut inside);
            let wide = whole.right - whole.left - inside.right + width;
            let tall = whole.bottom - whole.top - inside.bottom + height;
            let how = SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE;
            let _ = SetWindowPos(hwnd, None, 0, 0, wide, tall, how);
        }
    }
}
