//! What a server does next with one virtual machine, and whether another
//! fits. See the crate's README for the rules both keep.

#![forbid(unsafe_code)]

/// Where the root service that holds a server's machines answers, on every
/// server that has one.
pub const SOCKET: &str = "/run/amux-vmd.sock";
/// Says, with each call the server's amux passes on, where the profile it is
/// for takes links: what a machine it makes or starts reaches over its line.
pub const LINK_SOCKET: &str = "amux-link-socket-bin";

mod limits;
mod machine;

pub use limits::{
    Admission, Asleep, Full, Limits, OLD_ENOUGH_TO_DROP, admit, is_running_out, suggest,
};
pub use machine::{Answer, Memory, Process, Seen, Step, Want, next};
