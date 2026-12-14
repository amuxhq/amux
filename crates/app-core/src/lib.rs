//! Everything amux's apps decide, as plain state stepped by inputs.
//!
//! An app is a [`kit::App`]: an input goes in with the time, what the
//! outside must do comes out, and what is on screen is read from the state.
//! Nothing here waits, reads a clock or knows a toolkit, so a test runs the
//! whole of an app in memory and cannot be told from a shipped one.
//!
//! [`kit`] is what every feature is written against, and [`body`] holds the
//! features together. Each other module is one feature: its state, its
//! rules and what it shows.

uniffi::setup_scaffolding!("amux_app_core");

pub mod act;
pub mod body;
pub mod composer;
pub mod feed;
pub mod kit;
pub mod message;

mod export;

pub use act::{Act, Control, FieldId, Gone, Offer, Why};
pub use body::{Body, Chat, Core, News, Shape};
