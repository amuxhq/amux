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

pub mod accounts;
pub mod act;
pub mod asks;
pub mod body;
pub mod buying;
pub mod card;
pub mod composer;
pub mod crashes;
pub mod devices;
pub mod feed;
pub mod files;
pub mod fleet;
pub mod kit;
pub mod message;
pub mod network;
pub mod new_agent;
pub mod notifications;
pub mod pane;
pub mod previews;
pub mod reports;
pub mod review;
pub mod seen;
pub mod settings;
pub mod setup;
pub mod terminals;
pub mod updates;
pub mod usage;

mod export;
mod web_page;

pub use act::{Act, Control, FieldId, Gone, NotTaken, Offer, Why};
pub use body::{Body, Chat, Core, News, Profile, Shape, Wanted};
pub use pane::{
    ChatPane, ChatPart, ChatParts, Page, PagePart, Pages, Screen, ScreenMoved, SharedMoved, Tool,
};
/// What an agent is known by, and how to know it from its row, for an app
/// that names agents without reading the wire itself.
pub use ui_state::{AgentKey, Attention, agent_key, attention};
pub use ui_view::SectionKind;
pub use wire::{ByteKey, Filing};
