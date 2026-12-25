//! What a server does next with one virtual machine, and whether another
//! fits. See the crate's README for the rules both keep.

#![forbid(unsafe_code)]

mod limits;
mod machine;

pub use limits::{Admission, Asleep, Full, Limits, OLD_ENOUGH_TO_DROP, admit, suggest};
pub use machine::{Answer, Memory, Process, Seen, Step, Want, next};
