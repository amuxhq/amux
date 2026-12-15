//! Runs an app's core against a daemon.
//!
//! An app decides in plain state and waits for nothing
//! ([`app_core::kit::App`]). [`Driver`] is the part that waits: it makes the
//! calls the core asks for and posts what comes back. [`Runner`] holds the
//! two together behind one lock, for a program whose main thread does what
//! the person does and whose other thread steps what the daemon says.
//!
//! Neither decides anything. A call that failed is not tried again and a
//! stream that broke is not opened again unless the core asks, so those
//! rules are the core's, where a test can step them.

mod carry;
mod driver;
mod failure;
mod hosted;
mod places;
pub mod proxies;
mod runner;
mod wake;

pub use driver::Driver;
pub use failure::of_call as failure_of;
pub use hosted::{AccountCall, Hosted, Session};
pub use runner::{Changes, Runner};
pub use wake::{Wake, Woken};
