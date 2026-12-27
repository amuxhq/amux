//! The desktop app: the core, the screens and the system's windows, joined.
//!
//! One thread holds it all (`desk`): it steps the core, describes the
//! screens and draws. What takes time is done elsewhere and comes back as
//! something for the core. `mac.rs` and `windows.rs` have what differs by
//! system.

#![cfg(any(target_os = "macos", windows))]

mod attach;
mod copies;
mod desk;
mod faces;
mod film;
mod kept;
mod outside;
mod pages;
mod pane;
mod picked;
mod reach;
#[cfg(target_os = "macos")]
#[path = "mac.rs"]
mod system;
#[cfg(windows)]
#[path = "windows.rs"]
mod system;
#[cfg(feature = "unseen")]
pub mod unseen;
mod updates;
mod view;

use std::path::PathBuf;
use std::rc::Rc;

use desk::{Desk, Start};
use reach::Real;

/// Runs the app until the person quits.
pub fn main() -> ! {
    system::begin();
    let config = given("AMUX_CONFIG").map(PathBuf::from);
    let start = Start {
        kept: kept_in(config.as_deref()),
        config,
        for_ask: system::opened_for_ask(),
        reach: Rc::new(Real),
    };
    system::run(Rc::new(Desk::new(start)))
}

/// The version this build of the app is.
#[cfg(target_os = "macos")]
pub fn version() -> String {
    system::version()
}

fn given(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

/// What the core keeps between runs: beside the config of an installation
/// that was named, so a checkout's or a test's stays apart from the
/// person's own.
fn kept_in(config: Option<&std::path::Path>) -> PathBuf {
    match config.and_then(|config| config.parent()) {
        Some(beside) => beside.join("desk-kept"),
        None => system::app_folder().join("Kept"),
    }
}
