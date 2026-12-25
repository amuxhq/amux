//! The main thread, from others: what is to be done there waits in a queue
//! that its looper is woken for.

use std::ffi::{c_int, c_void};
use std::mem::ManuallyDrop;
use std::sync::{Mutex, OnceLock};

type Job = Box<dyn FnOnce() + Send>;

static JOBS: Mutex<Vec<Job>> = Mutex::new(Vec::new());
/// Written to as there is something to do.
static BELL: OnceLock<c_int> = OnceLock::new();

const INPUT: c_int = 1;
const CALLBACK: c_int = -2;

#[link(name = "android")]
unsafe extern "C" {
    fn ALooper_forThread() -> *mut c_void;
    fn ALooper_addFd(
        looper: *mut c_void,
        fd: c_int,
        ident: c_int,
        events: c_int,
        callback: extern "C" fn(c_int, c_int, *mut c_void) -> c_int,
        data: *mut c_void,
    ) -> c_int;
}

/// The first thread of the process, which on Android has the views.
fn is_main() -> bool {
    unsafe { libc::gettid() == libc::getpid() }
}

/// Has `does` done on the main thread, soon, or once the first [`OnMain`] is
/// made.
pub fn on_main(does: impl FnOnce() + Send + 'static) {
    let mut jobs = JOBS.lock().expect("no job runs under the lock");
    jobs.push(Box::new(does));
    if jobs.len() == 1 {
        ring();
    }
}

fn ring() {
    if let Some(bell) = BELL.get() {
        unsafe { libc::eventfd_write(*bell, 1) };
    }
}

extern "C" fn rang(bell: c_int, _: c_int, _: *mut c_void) -> c_int {
    let mut times = 0;
    unsafe { libc::eventfd_read(bell, &mut times) };
    let jobs = std::mem::take(&mut *JOBS.lock().expect("no job runs under the lock"));
    for job in jobs {
        job();
    }
    // Goes on listening.
    1
}

/// Something of the main thread's that others may hold: it is looked at, and
/// let go, only there.
pub struct OnMain<T: 'static>(ManuallyDrop<T>);

// SAFETY: only the main thread reaches what is in it.
unsafe impl<T> Send for OnMain<T> {}
unsafe impl<T> Sync for OnMain<T> {}

impl<T> OnMain<T> {
    /// None anywhere but on the main thread.
    pub fn new(it: T) -> Option<Self> {
        if !is_main() {
            return None;
        }
        BELL.get_or_init(|| unsafe {
            let bell = libc::eventfd(0, libc::EFD_NONBLOCK | libc::EFD_CLOEXEC);
            let looper = ALooper_forThread();
            ALooper_addFd(looper, bell, CALLBACK, INPUT, rang, std::ptr::null_mut());
            bell
        });
        // What was asked for before there was a bell rang none, and nor does
        // what is asked for while it waits.
        if !JOBS.lock().expect("no job runs under the lock").is_empty() {
            ring();
        }
        Some(Self(ManuallyDrop::new(it)))
    }

    pub fn get_on_main<R>(&self, look: impl FnOnce(&T) -> R) -> R {
        assert!(is_main(), "a page is for the main thread");
        look(&self.0)
    }
}

impl<T> Drop for OnMain<T> {
    fn drop(&mut self) {
        // Kotlin lets go of things on a thread of its own.
        let last = OnMain(ManuallyDrop::new(unsafe {
            ManuallyDrop::take(&mut self.0)
        }));
        if is_main() {
            last.end();
        } else {
            on_main(move || last.end());
        }
    }
}

impl<T> OnMain<T> {
    fn end(self) {
        let mut whole = ManuallyDrop::new(self);
        unsafe { ManuallyDrop::drop(&mut whole.0) };
    }
}
