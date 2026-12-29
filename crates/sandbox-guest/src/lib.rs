//! What runs only inside a sandbox.

#![forbid(unsafe_code)]

pub mod checkout;
pub mod clean;
pub mod clock;
pub mod connections;
pub mod disk;
pub mod files;
pub mod instructions;
pub mod memory;
pub mod personal;
pub mod programs;
pub mod scripts;
pub mod secrets;
pub mod sign_ins;
pub mod told;
