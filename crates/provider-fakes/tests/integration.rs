//! Every integration suite of the `provider-fakes` crate, one module each, in one
//! test binary: one link per crate instead of one per suite.

mod support;

mod acp;
mod claude;
mod codex;
mod conformance;
mod scripted;
mod scripts;
