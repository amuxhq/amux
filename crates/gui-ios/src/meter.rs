//! What each frame cost, kept for a driver that measures the app.

use std::cell::{Cell, RefCell};

/// More frames than a minute has at the display's fastest.
const KEPT: usize = 8_192;
const CLOCK_THREAD_CPUTIME_ID: u32 = 16;

unsafe extern "C" {
    fn clock_gettime_nsec_np(clock: u32) -> u64;
}

/// One frame, in milliseconds.
pub struct Cost {
    /// Until the content had it described, laid out and painted.
    pub make: f64,
    /// Until its surfaces were handed to Core Animation, any wait for one
    /// among it.
    pub show: f64,
    /// What the main thread worked over both, which leaves the waits out.
    pub work: f64,
}

thread_local! {
    static COSTS: RefCell<Vec<Cost>> = RefCell::default();
    static UNHEARD: Cell<bool> = const { Cell::new(false) };
}

/// A driver finds its way by what VoiceOver is told, which has every page
/// told again as it moves from then on. While it measures nothing is: hardly
/// anyone's phone does that.
pub fn is_unheard() -> bool {
    UNHEARD.get()
}

pub fn unheard(on: bool) {
    UNHEARD.set(on);
}

pub fn worked() -> f64 {
    // SAFETY: it only reads a clock.
    unsafe { clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID) as f64 / 1e6 }
}

pub fn drew(cost: Cost) {
    COSTS.with_borrow_mut(|costs| {
        if costs.len() < KEPT {
            costs.push(cost);
        }
    });
}

/// Those since it was last asked.
pub fn take() -> Vec<Cost> {
    COSTS.take()
}
