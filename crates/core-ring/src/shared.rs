//! What more than one core names the same way: a host, a link, and where a
//! candidate address came from. They live here, below every core, so the
//! link cores (`path-core`, `relay-core`) share them with the daemon's
//! core without depending on it.

use serde::{Deserialize, Serialize};

/// A host, by the id its identity key was minted with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct HostId(pub [u8; 16]);

impl HostId {
    /// The host an id's bytes name, when they are an id.
    pub fn from_slice(bytes: &[u8]) -> Option<HostId> {
        bytes.try_into().ok().map(HostId)
    }
}

/// One link to a peer: the driver's connection, which the driver names as
/// it reports it up, since it holds the connection first. Two links to one
/// peer have different ids.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct LinkId(pub u64);

/// Where a candidate address for a peer came from, which decides whether a
/// free account may probe it: a candidate learned only through the relay's
/// observation is paid.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// Local discovery found the peer at it.
    Discovery,
    /// The peer listed it in its `Hello` or `Addresses` over a direct link.
    Listed,
    /// It carried an earlier link to the peer.
    LastWorked,
    /// The relay saw the peer's packets come from it: the public address
    /// the peer passed on as the relay told it.
    Observed,
    /// The peer listed it over a forwarded link.
    Forwarding,
}
