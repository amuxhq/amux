//! Every integration suite of the `replay-support` crate, one module each, in one
//! test binary: one link per crate instead of one per suite.

mod bundle;
mod core_replay;
mod crash;
mod dump_show;
mod record;
mod repro;
mod support;
mod synthetic;
