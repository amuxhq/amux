//! A view in an iPhone app for what the [`gui`] toolkit makes: touches, the
//! keyboard's coming and going, VoiceOver and the display's refresh through
//! UIKit, drawing through [`gui_apple`], and the app's own native views placed
//! where the page has room for them.
//!
//! [`View::new`] makes one around a [`gui::window::Content`], for the app to
//! put where it would any other. Everything here is for the main thread.
//!
//! UIKit calls a view while the view is calling UIKit, so nothing here holds
//! a borrow across a call to either it or the content.

#![cfg(target_os = "ios")]

mod access;
mod keyboard;
mod menu;
#[cfg(feature = "debug-tools")]
mod meter;
mod scroll;
mod stack;
mod view;

pub use gui_apple::{Installed, video};
pub use scroll::Scroll;
pub use view::{Bar, View, now};
