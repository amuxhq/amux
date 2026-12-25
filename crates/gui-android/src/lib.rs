//! What stands behind a view in an Android app for what the [`gui`] toolkit
//! makes. The view itself is Kotlin's `PageView` (`apps/android/drawn`): it
//! replays each frame on the system's own canvas, and tells fingers, the
//! keyboard and TalkBack to [`View`] here.
//!
//! Everything here is for the main thread.
//!
//! Android calls a view while the view is calling Android, so nothing here
//! holds a borrow across a call to either it or the content.

#![cfg(target_os = "android")]

mod installed;
mod main_thread;
mod pack;
mod still;
mod view;

pub use installed::Installed;
pub use main_thread::{OnMain, on_main};
pub use still::still;
pub use view::{View, halves, now};
