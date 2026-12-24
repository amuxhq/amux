//! Windows on the Mac for what the [`gui`] toolkit makes: the frame, the
//! keyboard, the pointer, menus, the clipboard and VoiceOver through AppKit,
//! drawing through [`gui_apple`], and web pages with WebKit.
//!
//! [`run`] starts the process as an app; [`Window::open`] puts up a window
//! around a [`gui::window::Content`]. Everything here is for the first
//! thread, but for [`wake`].
//!
//! AppKit calls a view while the view is calling AppKit, so nothing here
//! holds a borrow across a call to either it or the content.

#![cfg(target_os = "macos")]

mod access;
mod app;
mod clipboard;
mod keys;
mod menus;
pub mod page;
mod photograph;
mod surfaces;
mod typing;
#[cfg(feature = "unseen")]
pub mod unseen;
pub mod video;
mod view;
mod window;

pub use app::{now, quit, run, wake, wake_in};
pub use gui_apple::Installed;
pub use window::Window;
