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

/// A channel the driver opened over a link at the core's request.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ChannelId(pub u64);

/// How this host reaches another: over a link of its own, or through one
/// adjacent host that claims to reach it. There are no longer routes than
/// this: forwarding is not recursive.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Route {
    Direct(LinkId),
    Via(HostId),
}

impl Route {
    pub fn is_direct(&self) -> bool {
        matches!(self, Route::Direct(_))
    }
}

/// What a host's dial error says of one that refused this host's
/// certificate.
pub const TRUST_REVOKED: &str = "the host no longer trusts this machine";

/// How a link reaches its peer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CarrierKind {
    /// The peer's own connection, over the network.
    Direct,
    /// The peer's own connection, carried over SSH.
    Ssh,
    /// A connection to a relay, which reaches the hosts it claims.
    Relay,
    /// The peer's own connection, its packets forwarded by the relay or by
    /// a paired daemon.
    Forwarded,
}

/// An address a peer can be reached at, and where it came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PeerAddress {
    pub addr: std::net::SocketAddr,
    pub source: Source,
}

/// Why the core would not open a channel.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ChannelError {
    /// The link it was asked on is not up.
    NoLink,
    /// No key is pinned for the peer: it is not paired.
    Unpinned,
}

/// A peer's identity key, as a resumed link's ticket names it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PublicKey(pub Vec<u8>);

/// An ask to pair that waits for this host's person, as its clients show
/// it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct WaitingAsk {
    /// What answers it.
    pub token: Vec<u8>,
    pub host: HostId,
    pub name: String,
    /// The `Platform` it said, as the wire numbers it.
    pub platform: i32,
    /// The number both screens show.
    pub number: u32,
    /// This host's person said yes; the other has not yet.
    pub answered: bool,
    pub until_ms: u64,
    pub others: PairOthers,
}

/// This host's other paired hosts, which a person pairing a device is
/// offered to pair it with too.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PairOthers {
    /// By name; empty when there is none to offer.
    pub names: Vec<String>,
    /// Whether the offer starts switched on.
    pub on: bool,
}

/// Where this host's pairing stands, for what decides who may ask and for
/// the clients that show an ask.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PairingStatus {
    /// A code or link is on show, so its holder may ask from anywhere.
    pub inviting: bool,
    pub ask: Option<WaitingAsk>,
}
