//! What a server does next with one virtual machine, whether another fits,
//! and whether the server can hold any. See the crate's README for the rules
//! they keep.

#![forbid(unsafe_code)]

/// Where the root service that holds a server's machines answers, on every
/// server that has one.
pub const SOCKET: &str = "/run/amux-vmd.sock";
/// Says, with each call the server's amux passes on, where the profile it is
/// for takes links: what a machine it makes or starts reaches over its line.
pub const LINK_SOCKET: &str = "amux-link-socket-bin";

mod limits;
mod machine;
mod server;

pub use limits::{
    Admission, Asleep, Awake, DiskRelief, Full, Paused, Pressure, Relief, Room, admit, could_take,
    disk_relief, first_pool, is_tight, next_to_go_on, pool, relief, short_of_disk,
};
pub use machine::{Answer, Memory, Process, Seen, Step, Want, next};
pub use server::{
    AT_WORK, Amounts, LEAST_DISK_GB, LEAST_MEMORY_GB, Mac, ROOT, Root, STATE, Server, Stage, State,
    administrators_command, may_sudo, sizes,
};

/// The sandbox image this amux starts machines from, named by its digest so
/// that it never changes. None until one is published.
pub fn image() -> Option<&'static str> {
    let name = include_str!("../../../sandbox/image.txt").trim();
    (!name.is_empty()).then_some(name)
}
