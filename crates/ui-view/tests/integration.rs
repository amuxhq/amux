//! Every integration suite of the `ui-view` crate, one module each, in one
//! test binary: one link per crate instead of one per suite.

mod support;

mod acp;
mod answers;
mod feed;
mod goldens;
mod reviews;
mod runs;
mod subagents;
mod turns;
mod views;
