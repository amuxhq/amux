//! Where this computer's sandboxes are, where it is one that can have any: on
//! Linux root holds them, and on a Mac the daemon does.

#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod imp;
#[cfg(not(target_os = "macos"))]
#[path = "other.rs"]
mod imp;

pub use imp::paths;
