//! How a host reaches its peers.
//!
//! A link is one authenticated connection between two hosts ([`link`]),
//! carried by a transport ([`transport`]) on a path the hosts found by
//! discovery ([`discovery`]) or through a relay, between identities pinned
//! at pairing ([`pairing`], [`identity`], [`trust`]). The registry of a
//! host's links and the routes they give is [`routing`]; the connection
//! tokens a relay checks are [`auth`].
//!
//! Nothing here knows a profile or an agent. The daemon that runs the links
//! gives them its core as a [`ProfileCore`], spoken to through [`LinkEvent`]
//! and the shared value types from `core-ring`, so `link-layer` compiles
//! independently of `daemon-core` and `store`.

pub mod auth;
pub mod discovery;
pub mod dispatcher;
pub mod identity;
pub mod link;
pub mod net_error;
pub mod pairing;
#[cfg(test)]
mod pinned;
pub mod platform;
mod profile_core;
pub mod resource_limits;
pub mod routing;
pub mod transport;
pub mod trust;

pub use auth::claims::Tier;
pub use profile_core::{LinkEvent, ProfileCore};

/// A host's id: one per profile, the identity its peers pin.
pub type HostId = uuid::Uuid;
