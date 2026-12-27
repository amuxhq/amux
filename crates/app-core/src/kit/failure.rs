//! Why a call did not return its answer.

use super::Ms;

/// How long what a person asked of a device out of reach waits for it:
/// long enough for a phone back from another app to connect again.
pub const RECONNECT_MS: Ms = 10_000;
/// How often it is asked again meanwhile.
pub const AGAIN_MS: Ms = 250;

/// Three readings, which a feature must treat differently: whether the
/// person's work can go again is the whole question.
#[derive(Clone, Debug, PartialEq)]
pub enum Failure {
    /// It never left for the host it was for. Nothing happened there, so
    /// trying again is safe.
    NotSent(NotSent),
    /// The host answered no. Final.
    Refused(wire::Error),
    /// It left and the answer was lost: it may have happened. The words are
    /// what the connection said.
    Unsure(String),
}

/// Why a call never left.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotSent {
    /// No link to the host, or none came up in time.
    Unreachable,
    /// Only the relay reaches the host, and the account's plan carries no
    /// calls between hosts. The words are the node's.
    Lapsed(String),
    /// The host no longer trusts this one. The words are the node's.
    Revoked(String),
}

impl Failure {
    /// The same call may succeed later without anything else changing: the
    /// link came back, or the daemon did.
    pub fn may_pass(&self) -> bool {
        match self {
            Failure::NotSent(NotSent::Revoked(_)) | Failure::Refused(_) => false,
            Failure::NotSent(_) | Failure::Unsure(_) => true,
        }
    }

    /// The host is a version that does not know the call.
    pub fn unknown_there(&self) -> bool {
        matches!(self, Failure::Refused(error) if error.code() == wire::ErrorCode::Unimplemented)
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Failure::NotSent(NotSent::Unreachable) => f.write_str("the device cannot be reached"),
            Failure::NotSent(NotSent::Lapsed(words) | NotSent::Revoked(words))
            | Failure::Unsure(words) => f.write_str(words),
            Failure::Refused(error) => f.write_str(&error.message),
        }
    }
}
