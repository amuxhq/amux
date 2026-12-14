//! Everything amux's apps decide, as plain state stepped by inputs.
//!
//! An app is a [`kit::App`]: an input goes in with the time, what the
//! outside must do comes out, and what is on screen is read from the state.
//! Nothing here waits, reads a clock or knows a toolkit, so a test runs the
//! whole of an app in memory and cannot be told from a shipped one.
//!
//! [`kit`] is what every feature is written against; each other module is
//! one feature, holding its state, its rules and what it shows.

pub mod kit;
