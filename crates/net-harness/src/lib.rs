//! The many-daemons harness.
//!
//! A [`Topology`] declares hosts, the links between them and the agents
//! each runs; [`Net`] starts it as production daemons inside this process,
//! each on its own temporary installation with its own identity, trust
//! store, profile store and front door, running real `amux agent`
//! processes on the scripted fake providers. Policy timers on every daemon
//! run on one [`DrivenClock`] the specification advances; transports stay
//! on real time.
//!
//! The harness owns resources, verbs and observations, never scenarios:
//!
//! - **Verbs** change the world and return an [`Ack`] once the change is
//!   installed: sever and restore a link, kill, stop and restart a daemon,
//!   checkpoint a host and rewind it to that checkpoint under a new boot
//!   id, spawn and resume agents, advance policy time.
//! - **Observations** wait for consequences and return what they saw:
//!   [`Observer`] and [`InventoryObserver`] record Subscribe and
//!   SubscribeInventory streams exactly as a client receives them, and
//!   [`ObserverOf::observe_until`] fails on a stuck predicate, at its
//!   deadline or as soon as the stream ends, never passing by timing out.
//!   [`Net::assert_block_invariant`] checks a replica's rows against the
//!   origin's.
//! - **The door** ([`door::serve`]) serves a topology to a real client in
//!   another process with the same verbs, and publishes readiness only once
//!   the net is ready.
//!
//! Scenarios live in the tests that use these pieces.
//!
//! The verbs, fences and observations a net offers are the [`World`] trait,
//! so a story written against it also runs on the simulated net (the
//! `simnet` crate, which holds every core as a value in one process).
//!
//! This crate is the harness alone, so the tests of a client or a bridge
//! that only need a net to talk to link none of what drives one from
//! outside: the control commands and journeys (the `testnet` crate) and the
//! simulated net are crates above it.

mod binaries;
mod bonjour;
mod chats;
mod clock;
pub mod door;
mod feed;
mod gate;
pub mod invariant;
mod lan;
pub mod link_log;
mod net;
pub mod observe;
pub mod pairing;
pub mod probes;
mod process;
mod providers;
mod relay;
mod router;
pub mod served;
mod ssh;
mod topology;
mod world;

pub use binaries::{Binaries, PREBUILT_ENV};
pub use clock::DrivenClock;
pub use gate::{Faults, UdpGate};
pub use invariant::BlockViolation;
// What the crates above the harness share with it: the control commands
// and journeys (`testnet`) read a served net's folders and settings as the
// net wrote them, and the simulated net (`simnet`) submits and names
// messages as the real one does.
pub use net::{
    AGENT_GRACE_SECS, LAN_PORT_PATIENCE, agent_dirs_of_net, configured_script, message_id,
    submission, with_settings,
};
pub use net::{
    Ack, ClockMode, EdgeHook, HostInfo, JournalCut, LaunchHook, Net, NetAgent, NetError,
    NetOptions, REAL_PATIENCE, SUPERVISED_VERSION, local_channel, prompt, withdraw,
};
pub use observe::{
    InventoryObserver, Observer, ObserverOf, PATIENCE, Stuck, holds_for, until, until_within,
};
pub use providers::FAKE_ACP_AGENT;
pub use relay::{CREDENTIAL_TTL, RELAY_HOST, Received, Relay, Ticket};
pub use router::{Router, RouterKind};
pub use topology::{
    AccountDecl, AgentDecl, ConfiguredAgent, FakeKind, HostDecl, LinkDecl, Provider, RelayDecl,
    TierDecl, Topology, TopologyError, link_key,
};
pub use world::World;
