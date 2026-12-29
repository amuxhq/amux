//! What this computer has that sandboxes need, found out without root.

#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod imp;
#[cfg(not(target_os = "macos"))]
#[path = "other.rs"]
mod imp;

pub use imp::facts;
