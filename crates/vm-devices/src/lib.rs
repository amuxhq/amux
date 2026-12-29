//! What the devices of a virtual machine on a Mac do. See the crate's
//! README.

#![forbid(unsafe_code)]

mod disk;
mod memory;
pub mod network;
pub mod plan;
mod power;
mod queue;
mod saved;
mod small;
mod socket;
mod tree;
mod window;

pub use disk::{AT_ONCE, BLOCK, Disk, SECTOR, Segments, Ticket, Work};
pub use memory::{Memory, Segment};
pub use power::{Called, PROCESSORS, Power};
pub use queue::SEGMENTS;
pub use saved::{Reader, VERSION, Writer, Wrong};
pub use small::{Console, Random, Returned};
pub use socket::{CONNECTIONS, Got, HELD, Line, Socket, Stands};
pub use window::{WINDOW, Wrote};
