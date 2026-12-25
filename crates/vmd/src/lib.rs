//! The root service that holds a Linux server's virtual machines for
//! sandboxes. See the crate's README.

#![cfg(unix)]

mod firecracker;
mod guest;
mod host;
mod image;
mod machine;
mod serve;
mod service;
mod setup;
mod tools;

pub use serve::{SOCKET, serve};
pub use setup::{Choices, Found, ROOT, check, turn_off, turn_on};
