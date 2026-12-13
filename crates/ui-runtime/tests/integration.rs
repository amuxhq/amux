//! Every integration suite of the `ui-runtime` crate, one module each, in one
//! test binary: one link per crate instead of one per suite.

mod support;

mod files;
mod fleet;
mod node;
mod review;
mod session;
mod start;
mod usage;
