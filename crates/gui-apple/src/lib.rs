//! What the Mac and the iPhone draw the [`gui`] toolkit's frames with: the
//! painter over Metal, letters by Core Text, and the system's own fonts for
//! what the app's have no sign for, and the still a video is shown by. Where a frame goes, and what else is on
//! screen beside it, is the window crate's.

#![cfg(target_vendor = "apple")]

mod glyphs;
mod installed;
mod metal;
mod painted;
mod pixels;
pub mod video;

pub use installed::Installed;
pub use metal::Gpu;
pub use painted::{Painted, Shows};
pub use pixels::pixels_of;
