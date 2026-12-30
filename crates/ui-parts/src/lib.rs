//! What the desktop app and the phones draw alike, for each to put on its own
//! screens: prose, code, pictures and icons, and what a chat's rows are. A
//! part is given the [`Look`] it is drawn in and says what a press does in the
//! app's own terms ([`Does`]). Nothing here knows how large a window is or
//! which app it is in.

pub mod ansi;
pub mod around;
pub mod asking;
pub mod card;
pub mod chart;
pub mod code;
pub mod contents;
pub mod devices;
mod does;
pub mod feed;
pub mod file;
pub mod files;
pub mod fleet;
pub mod found;
pub mod grid;
#[rustfmt::skip]
pub mod icons;
pub mod lines;
pub mod look;
pub mod map;
pub mod marking;
pub mod marks;
pub mod message;
pub mod new_agent;
pub mod notices;
pub mod page;
pub mod patch;
pub mod pictures;
pub mod prose;
pub mod review;
pub mod said;
pub mod shades;
pub mod step;
pub mod terminal;
pub mod tile;
pub mod usage;
pub mod writing;

pub use does::Does;
use gui::el::{Align, El, layers};
pub use look::Look;

/// In the middle of the room it is given.
#[track_caller]
pub fn middle<A>(what: El<A>) -> El<A> {
    layers([what.side(Align::Middle).level(Align::Middle)])
}
