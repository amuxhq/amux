//! What takes a key that whoever asks for it must not see: an agent asks its
//! host, and its person allows it, from any of their devices.
//!
//! The two sides never meet: nothing an agent can call allows anything.

mod push;
mod using;
mod websites;

pub(crate) use using::Approvals;
pub use websites::{Websites, client};
use wire::ErrorCode;

use crate::HostId;
use crate::api::Caller;
use crate::grpc::wire_error;
use crate::runtime::AgentId;

/// The agent of `host` that asks, as nobody else does.
pub fn asking(host: HostId, caller: &Caller) -> Result<AgentId, wire::Error> {
    match caller {
        Caller::Agent { agent, .. } if agent.host == host => Ok(agent.agent),
        Caller::Agent { .. } => Err(wire_error(
            ErrorCode::PermissionDenied,
            "an agent asks for a key on its own host",
        )),
        Caller::Person { .. } => Err(wire_error(
            ErrorCode::PermissionDenied,
            "only an agent asks its person for a key",
        )),
    }
}

/// Refuses all but a person, who alone allows a key, refuses one, or stops
/// one being used.
pub fn decides(caller: &Caller) -> Result<(), wire::Error> {
    match caller {
        Caller::Person { .. } => Ok(()),
        Caller::Agent { .. } => Err(wire_error(
            ErrorCode::PermissionDenied,
            "only a person decides about their keys",
        )),
    }
}
