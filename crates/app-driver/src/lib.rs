//! Runs an app's core against a daemon.
//!
//! An app decides in plain state and waits for nothing
//! ([`app_core::kit::App`]). [`Driver`] is the part that waits: it makes the
//! calls the core asks for and posts what comes back. Two things hold them
//! together: [`Owned`] on one thread, for a client in Rust, which reads the
//! core's screen where it is; and [`Runner`] behind one lock, for a native
//! app that keeps a copy of the screen, whose main thread does what the
//! person does and whose other thread steps what the daemon says.
//!
//! Neither decides anything. A call that failed is not tried again and a
//! stream that broke is not opened again unless the core asks, so those
//! rules are the core's, where a test can step them.

mod carry;
mod driver;
mod failure;
mod hosted;
mod owned;
mod places;
pub mod proxies;
mod runner;
mod vaults;
mod wake;

pub use client::secrets::GuardFailed;
pub use driver::{Driver, Poster, SAVES_WITHIN};
pub use failure::of_call as failure_of;
pub use hosted::{AccountCall, Hosted, Session};
pub use owned::Owned;
pub use runner::{Changes, Runner};
pub use vaults::{Chip, Plain};
pub use wake::{Wake, Woken};
