//! The amux terminal client: the fleet and the chat.
//!
//! A library the CLI invokes (bare `amux` opens it), never a second
//! executable. It reads the local runtime only through ui-runtime's
//! drivers and composes ui-view's values — fleet rows, chat rows, the ask
//! card, the overview, composer tokens — inside its own layout. It
//! owns panes, the anchor, the expansion set, drafts and focus, and
//! nothing it holds outlives the process.

pub mod add_machine;
pub mod app;
pub mod chat;
pub mod clipboard;
pub(crate) mod code;
pub mod devices;
pub mod dotted;
pub mod editor;
pub mod face;
pub mod home;
mod host;
pub(crate) mod markdown;
pub mod onboarding;
mod open;
pub mod pair;
pub(crate) mod panel;
mod platform;
pub mod qr;
pub mod report;
pub mod run;
#[cfg(any(test, feature = "fixtures"))]
pub mod sessions;
pub mod settings_screen;
pub mod setup;
#[cfg(any(test, feature = "fixtures"))]
pub mod setup_scenes;
pub mod terminal;
pub(crate) mod text;
pub mod theme;
mod tool_servers;
pub mod update;
#[cfg(any(test, feature = "fixtures"))]
pub mod usage_scenes;
pub mod usage_screen;
#[cfg(feature = "fixtures")]
pub mod vocabulary;
pub mod wheel;
mod words;

#[cfg(test)]
mod fixtures;
#[cfg(test)]
mod tests;

pub use app::{App, DeskConfig};
pub use run::{Client, Host, TuiConfig, run};
pub use terminal::{TerminalGuard, query_terminal_colors};
pub use theme::{ColorMode, TerminalColors, Theme, detect_color_mode};
pub use update::{Ended, SelfUpdate};
