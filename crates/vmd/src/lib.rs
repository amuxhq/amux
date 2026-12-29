//! The root service that holds a Linux computer's virtual machines for
//! sandboxes. See the crate's README.

#![cfg(unix)] // out of scope on Windows: holding sandboxes

mod firecracker;
pub mod guest;
mod host;
mod image;
pub mod mac;
mod machine;
mod serve;
#[cfg(test)]
mod served;
mod service;
mod setup;
mod tools;
mod update;

pub use image::make_disk;
pub use machine::{First, Host, Machine, Made, Size};
pub use serve::{answer_on, listen_on, serve};
pub use service::{Config, Done, Failed, Service, Watched};
pub use setup::{Choices, PROGRAMS, amounts, is_root, sandboxes, turn_off, turn_on, update};
pub use update::Parts;
