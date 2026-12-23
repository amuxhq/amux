//! A window on Windows for the [`gui`] toolkit, drawn with Direct3D.
//!
//! [`run`] is the app's life; [`Window`] a window with a toolkit's content in
//! it; [`page`] the web pages it can have among what it draws. All of it but
//! [`wake`] belongs to the thread that called [`run`].
#![cfg(windows)]

mod access;
mod app;
mod caption;
mod clip;
mod drop;
mod glyphs;
mod gpu;
mod installed;
mod keys;
mod look;
mod menu;
mod pad;
pub mod page;
mod painter;
mod photograph;
mod stage;
mod typing;
#[cfg(feature = "unseen")]
pub mod unseen;
pub mod video;
mod window;

pub use app::{now, quit, quit_running, run, wake, wake_in};
pub use installed::Installed;
pub use window::Window;
