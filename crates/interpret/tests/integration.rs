//! Every integration suite of the `interpret` crate, one module each, in one
//! test binary: one link per crate instead of one per suite.

mod acp;
mod checks;
mod claude;
mod codex;
mod coverage;
mod from_person;
mod record;
mod turns;
