//! A pretend provider whose machines are real daemons, as awkward as the
//! real providers are. [`rules`] says what it does; a keeper of machines
//! carries that out. A computer of a person's own is pretended too
//! ([`pretend_computer`]), and what holds its machines is the real service.

#![forbid(unsafe_code)]

#[cfg(all(test, unix))] // out of scope on Windows: holding sandboxes
mod boat_tests;
pub mod checks;
#[cfg(test)]
mod deciding_tests;
#[cfg(all(test, unix))] // out of scope on Windows: holding sandboxes
mod e2b_tests;
pub mod folders;
#[cfg(unix)] // out of scope on Windows: holding sandboxes
pub mod own_computer;
#[cfg(unix)] // out of scope on Windows: holding sandboxes
pub mod pretend_computer;
#[cfg(unix)] // out of scope on Windows: holding sandboxes
pub mod pretend_host;
mod programs;
pub mod rules;
pub mod serve;
#[cfg(all(test, unix))] // out of scope on Windows: holding sandboxes
mod sprites_tests;
#[cfg(all(test, unix))] // out of scope on Windows: holding sandboxes
mod stand_in;
pub mod tape;

use std::time::Duration;

use sandbox_core::provider::{Facts, Size};

/// Sleeps by itself, slowly, and forgets its memory after ten minutes.
pub fn like_boat() -> rules::Traits {
    rules::Traits {
        facts: Facts {
            deadline: Some(Duration::from_secs(2 * 60 * 60)),
            sleeps_itself: Some(folders::SLEEP.into()),
            stays_awake: Some(folders::STAY_AWAKE.into()),
            links_with: None,
            idle: Duration::from_secs(2 * 60),
            memory: Some(Duration::from_secs(10 * 60)),
            touch_every: Some(Duration::from_secs(10 * 24 * 60 * 60)),
            counts_refused: true,
            default_size: Size {
                cpus: 4,
                memory_gb: 8,
            },
            sizes: vec![
                Size {
                    cpus: 2,
                    memory_gb: 4,
                },
                Size {
                    cpus: 4,
                    memory_gb: 8,
                },
                Size {
                    cpus: 8,
                    memory_gb: 16,
                },
            ],
            resizes: true,
            base: None,
            updates: None,
        },
        stopping: Duration::from_secs(20),
        starting: Duration::from_secs(10),
        runs_early: false,
        answering: Duration::ZERO,
        most_awake: 10,
        starts_within: None,
    }
}

/// Has to be stopped from outside, keeps its memory, and is one size for
/// good.
pub fn like_e2b() -> rules::Traits {
    let boat = like_boat();
    rules::Traits {
        facts: Facts {
            deadline: Some(Duration::from_secs(60 * 60)),
            sleeps_itself: None,
            stays_awake: None,
            links_with: None,
            memory: None,
            touch_every: None,
            counts_refused: false,
            resizes: false,
            base: None,
            updates: None,
            ..boat.facts
        },
        stopping: Duration::from_millis(400),
        starting: Duration::ZERO,
        runs_early: false,
        answering: Duration::ZERO,
        most_awake: 20,
        starts_within: None,
    }
}
