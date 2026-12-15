//! The amux terminal client: the fleet and the chat.
//!
//! A library the CLI invokes (bare `amux` opens it), never a second
//! executable. The terminal's own core (`app-term`) decides everything:
//! where the person is, who has their keys and what each key means. This
//! crate draws the screen the core hands over and says what the person did;
//! what it keeps is the terminal's alone: the words being typed, where a
//! list is scrolled, what the arrows are on, and the cells last drawn.

pub mod chat;
pub mod clipboard;
pub(crate) mod code;
pub mod dotted;
pub mod face;
#[cfg(feature = "testing")]
pub mod goldens;
mod host;
mod open;
pub(crate) mod markdown;
pub(crate) mod panel;
mod platform;
pub mod qr;
pub mod report;
pub mod run;
#[cfg(feature = "testing")]
pub mod seen;
pub mod terminal;
pub(crate) mod text;
pub mod theme;
pub mod update;
pub mod wheel;
mod words;

pub use run::{Client, Host, TuiConfig, run};
pub use terminal::{TerminalGuard, query_terminal_colors};
pub use theme::{ColorMode, TerminalColors, Theme, detect_color_mode};
pub use update::{Ended, SelfUpdate};
