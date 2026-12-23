//! The desktop app's screens: functions from what the core shows to a
//! description of a window. They hold nothing and decide nothing; a press
//! returns the very action the core offered.

pub mod composer;
#[rustfmt::skip]
pub mod icons;
mod screen;
pub mod step;
pub mod theme;
pub mod title;
pub mod words;

use app_core::ChatPane;
use app_core::kit::ChatId;
use app_desk::{DeskIntent, DeskScreen};
use gui::el::{Align, El, layers};
pub use screen::{screen, stands_for};

/// The chat in the middle of the window.
fn open_chat(desk: &DeskScreen) -> Option<(&ChatId, &ChatPane)> {
    let id = desk.frame.chat.as_ref()?;
    Some((id, desk.chats.get(id)?))
}

/// In the middle of the room it is given.
#[track_caller]
fn middle(what: El<DeskIntent>) -> El<DeskIntent> {
    layers([what.side(Align::Middle).level(Align::Middle)])
}
