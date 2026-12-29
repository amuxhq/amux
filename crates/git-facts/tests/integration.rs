//! Every integration suite of the `git-facts` crate, one module each, in one
//! test binary: one link per crate instead of one per suite.

mod against_main;
mod branches;
mod browse;
mod compare;
mod facts;
mod snapshot;
mod start;
