//! What tells the thread that steps the core there is something to step.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// A bell one thread waits at and any thread rings. Made apart from the
/// driver because a phone hosts the daemon too and steps it on the same
/// thread: both ring the one bell.
#[derive(Debug, Default)]
pub struct Wake {
    state: Mutex<State>,
    rang: Condvar,
}

#[derive(Debug, Default)]
struct State {
    rung: bool,
    stopped: bool,
}

/// Why a wait at the bell ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Woken {
    /// It rang, once or many times, since the last wait.
    Rung,
    /// The time ran out.
    Late,
    /// Nothing will ring again.
    Stopped,
}

impl Wake {
    pub fn new() -> Arc<Self> {
        Arc::default()
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn ring(&self) {
        self.state().rung = true;
        self.rang.notify_all();
    }

    pub(crate) fn stop(&self) {
        self.state().stopped = true;
        self.rang.notify_all();
    }

    /// Waits for a ring since the last wait, for at most `timeout_ms`, or
    /// for as long as it takes when that is negative.
    pub fn wait(&self, timeout_ms: i32) -> Woken {
        let quiet = |state: &mut State| !state.rung && !state.stopped;
        let state = self.state();
        let mut state = match u64::try_from(timeout_ms) {
            Ok(ms) => {
                self.rang
                    .wait_timeout_while(state, Duration::from_millis(ms), quiet)
                    .unwrap_or_else(PoisonError::into_inner)
                    .0
            }
            Err(_) => self
                .rang
                .wait_while(state, quiet)
                .unwrap_or_else(PoisonError::into_inner),
        };
        if state.stopped {
            Woken::Stopped
        } else if std::mem::take(&mut state.rung) {
            Woken::Rung
        } else {
            Woken::Late
        }
    }
}
