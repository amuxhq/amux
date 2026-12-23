//! The phone app's pages, for the iPhone and Android: functions from what the
//! core shows to a description of a page. They keep nothing from one moment
//! to the next and decide nothing; a press returns the very action the core
//! offered ([`Do`]).
//!
//! The system's own bars, menus, sheets and pickers are not here, nor is the
//! field one types in: a page leaves room for them.

mod asks;
mod chat;
mod composer;
pub mod controls;
mod does;
mod drawn;
mod feed;
mod fields;
mod look;
mod step;
#[cfg(test)]
mod stories;

use std::rc::Rc;

pub use chat::chat;
pub use does::Do;
pub use drawn::{Drawn, Made, Work};
pub use fields::{Written, written};
use gui::window::Around;
pub use look::{Look, System, theme};
pub use ui_parts::said::Now;

/// What the app gives a page beside the core's value.
pub struct FromApp<'a> {
    pub around: &'a Around,
    pub look: &'a Rc<Look>,
    pub now: &'a Now,
    pub drawn: &'a Drawn,
}

/// What the device the person holds is called.
const HERE: &str = "this phone";
