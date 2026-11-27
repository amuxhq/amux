//! Pairing as a person runs it: the SSH identity exchange and the QR
//! code's payload. The secret exchange is the profile's core's
//! (`daemon_core::pairing`), which also decides the pairing window; what it
//! last said of the window is [`PairWindow`], for the handshakes to read.

pub mod qr;
pub mod ssh;
mod window;

use std::time::Duration;

pub use window::PairWindow;

/// How long a pairing window stays open unless asked otherwise.
pub const PAIR_MODE_TTL: Duration = Duration::from_secs(5 * 60);
