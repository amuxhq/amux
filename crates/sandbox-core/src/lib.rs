//! Every decision about sandboxes, as functions of what is known and the
//! time. Nothing here reads a clock, a network or a file, and nothing knows
//! a provider by name: what differs between providers is data
//! ([`provider::Facts`]).

#![forbid(unsafe_code)]

pub mod chores;
pub mod device;
pub mod limit;
pub mod news;
pub mod places;
pub mod provider;
pub mod rest;
pub mod settings;
pub mod setup;
pub mod tell;
