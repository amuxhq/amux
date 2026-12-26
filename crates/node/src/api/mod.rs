//! The services as each entry serves them, sorted by who answers.
//!
//! Local services (inventory, sessions, drafts) are answered by this node
//! from what it holds, for clients attached to it: never on a link. Host
//! services (agents, what the host offers, reviews, files) are answered by
//! this host for what it owns, on every entry. The peer
//! service is answered to a paired daemon asking for itself, on links only.

mod caller;
mod entry;
mod host {
    pub(super) mod agents;
    #[cfg(test)]
    pub(super) mod changes;
    pub(super) mod files;
    pub(super) mod offers;
    pub(super) mod reviews;
    pub(super) mod sandbox_control;
    pub(super) mod sandboxes;
    pub(super) mod terminals;
    pub(super) mod tunnels;
}
mod local;
#[cfg(unix)] // out of scope on Windows: holding sandboxes
mod machines;
#[cfg(unix)] // out of scope on Windows: holding sandboxes
pub(crate) use machines::machines_here;
mod peer;
#[cfg(any(test, feature = "testing"))]
pub(crate) mod testing;

use std::sync::Weak;

pub(crate) use caller::surface_named;
pub use caller::{AgentRef as CallingAgent, At, Caller, Surface};
#[cfg(test)]
pub(crate) use entry::client_entrance;
pub(crate) use entry::{Entrance, Entry, entrance, layer, uses};
pub use local::Owner;
use tonic::service::RoutesBuilder;

use crate::runtime::ProfileRuntime;

/// The services `entry` serves, for the profile `runtime` runs.
pub(crate) fn routes(runtime: &Weak<ProfileRuntime>, entry: Entry) -> RoutesBuilder {
    let mut routes = RoutesBuilder::default();
    if entry != Entry::Link {
        local::mount(&mut routes, runtime, entry);
        host::sandboxes::mount(&mut routes, runtime);
    }
    host::agents::mount(&mut routes, runtime, entry);
    host::offers::mount(&mut routes, runtime, entry);
    host::files::mount(&mut routes, runtime);
    host::reviews::mount(&mut routes, runtime);
    host::terminals::mount(&mut routes, runtime, entry);
    host::tunnels::mount(&mut routes, runtime, entry);
    if entry == Entry::Link {
        peer::mount(&mut routes, runtime);
        host::sandbox_control::mount(&mut routes, runtime);
        #[cfg(unix)] // out of scope on Windows: holding sandboxes
        machines::mount(&mut routes, runtime);
    }
    routes
}
