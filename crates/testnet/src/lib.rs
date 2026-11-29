//! Driving a served net from outside.
//!
//! The harness (the `net-harness` crate) starts a topology of production
//! daemons and serves it through its door. This crate is what stands on the
//! other side of that door:
//!
//! - **The control commands** ([`ctl`]): `testnet ctl`, which starts a
//!   served net in a folder and drives it from a shell one command at a
//!   time, with the terminal client in tmux and a phone beside it, for a
//!   person or an agent exploring by hand.
//! - **The journeys** ([`journey`]): the shared stories run on the real
//!   clients, the terminal's in tmux and the phones' in their simulators,
//!   against served topologies, each screen held to its golden.
//!
//! They are a crate of their own, above the harness, because they link the
//! terminal client and its renderer: a test that only needs a net to talk
//! to takes the harness and is not rebuilt when a journey changes.

pub mod ctl;
// out of scope on Windows: the journeys, which drive the TUI in tmux and
// the phones' simulators beside a Mac or Linux host.
#[cfg(unix)]
pub mod journey;
