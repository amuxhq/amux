//! Every integration suite of the `store` crate, one module each, in one
//! test binary: one link per crate instead of one per suite.

mod conformance;
mod explore;
mod marks;
mod outline;
mod retention;
mod reviews;
mod sqlite;
mod turns;
mod usage;
