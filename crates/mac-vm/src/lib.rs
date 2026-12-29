//! Runs one Linux virtual machine in this process, and puts it to sleep and
//! wakes it. See the crate's README.

// out of scope elsewhere: Linux computers use Firecracker
#![cfg(all(target_os = "macos", target_arch = "aarch64"))]

mod board;
mod crew;
mod engine;
mod events;
mod far;
mod hv;
mod lines;
mod ram;

pub use engine::{Config, Drive, First, serve};
