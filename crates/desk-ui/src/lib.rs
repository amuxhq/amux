//! The desktop app's screens: functions from what the core shows to a
//! description of a window. They keep nothing from one moment to the next and
//! decide nothing; a press returns the very action the core offered ([`Do`]).

mod add_device;
mod agent_row;
mod ansi;
mod asks;
mod card;
mod chat;
pub mod code;
mod columns;
pub mod composer;
mod contents;
pub mod controls;
mod device_page;
mod devices;
mod does;
mod drawing;
pub mod drawn;
pub mod faces;
mod feed;
pub mod fields;
pub mod forms;
#[rustfmt::skip]
pub mod icons;
mod launch;
pub mod marks;
mod menus;
mod message;
mod new_agent;
mod offers;
mod over;
mod pairing;
mod patch;
mod picker;
mod pictures;
mod places;
pub mod prose;
mod qr;
mod rail;
mod report;
mod ruler;
mod screen;
mod settings;
mod setup;
mod shortcuts;
mod sidebar;
pub mod step;
#[cfg(test)]
mod stories;
pub mod theme;
pub mod tile;
pub mod title;
#[cfg(test)]
mod told;
mod tools;
mod usage;
pub mod words;

use app_core::ChatPane;
use app_core::kit::ChatId;
use app_desk::DeskScreen;
pub use columns::{Columns, Widths};
pub use devices::Nearby;
pub use does::{Do, Folders, Message, keys_news};
use gui::el::{Align, El, layers};
pub use launch::{ICON_FILE, Launch, launch};
pub use menus::menus;
pub use pictures::Still;
pub use screen::{FromApp, least, news, screen, stands_for};
pub use title::{Editor, OpensIn};
pub use tools::{PageNow, Pages};

/// The chat in the middle of the window.
fn open_chat(desk: &DeskScreen) -> Option<(&ChatId, &ChatPane)> {
    let id = desk.frame.chat.as_ref()?;
    Some((id, desk.chats.get(id)?))
}

/// In the middle of the room it is given.
#[track_caller]
fn middle(what: El<Do>) -> El<Do> {
    layers([what.side(Align::Middle).level(Align::Middle)])
}
