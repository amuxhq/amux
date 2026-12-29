//! Where this computer's sandboxes are, where it is one that can have any: a
//! server's are root's, and a Mac's are held by the daemon.

#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod imp;
#[cfg(not(target_os = "macos"))]
#[path = "other.rs"]
mod imp;

pub use imp::places;
