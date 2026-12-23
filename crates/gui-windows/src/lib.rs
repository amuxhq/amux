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
mod front;
mod glyphs;
mod gpu;
mod installed;
mod keys;
mod look;
mod menu;
mod pad;
pub mod page;
mod painter;
mod stage;
#[cfg(test)]
mod tests;
mod typing;
#[cfg(feature = "unseen")]
pub mod unseen;
mod window;

pub use app::{App, now, quit, run, wake};
pub use installed::Installed;
pub use window::{Opening, Window};
