//! The root service that holds a Linux server's virtual machines for
//! sandboxes. See the crate's README.

#![cfg(unix)] // out of scope on Windows: holding sandboxes

mod firecracker;
mod guest;
mod host;
mod image;
mod machine;
mod serve;
mod service;
mod setup;
mod tools;
mod update;

pub use image::{Network, fit_out, make_disk};
pub use serve::serve;
pub use service::free_space;
pub use setup::{Choices, amounts, is_root, sandboxes, turn_off, turn_on, update};
