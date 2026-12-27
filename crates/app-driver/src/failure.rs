//! What a failed call says, in the core's terms.

use app_core::kit::{Address, Failure, NotSent};
use client::RpcError;
use client::secrets::{GuardFailed, NotDone};

/// How a call to `to` that failed with `error` is to be read.
pub fn of_call(error: RpcError, to: &Address) -> Failure {
    if matches!(error, RpcError::NoConnection(_)) {
        return Failure::NotSent(NotSent::Unreachable);
    }
    // How a pairing ended is what the person waits to hear, and its reason
    // is in the error's details. It shares the codes of a call that was not
    // carried, as it too is about a device that may not be reached.
    if error.pairing().is_some() {
        return refused(error);
    }
    match error.not_sent() {
        // Only a host a call was carried to can have stopped trusting this
        // one. From this device's own daemon the code is an account's: a
        // sign-in that was turned down.
        Some(client::NotSent::Revoked) if !matches!(to, Address::Host(..)) => refused(error),
        Some(client::NotSent::Revoked) => Failure::NotSent(NotSent::Revoked(error.to_string())),
        Some(client::NotSent::Lapsed) => Failure::NotSent(NotSent::Lapsed(error.to_string())),
        Some(client::NotSent::Unreachable) => Failure::NotSent(NotSent::Unreachable),
        None if error.uncertain() => Failure::Unsure(match error {
            RpcError::Refused(error) => error.message,
            RpcError::Transport(words) | RpcError::NoConnection(words) => words,
        }),
        None => refused(error),
    }
}

/// How a secret that was not saved is to be read.
pub(crate) fn of_secret(why: NotDone, to: &Address) -> Failure {
    let code = match why {
        NotDone::Rpc(error) => return of_call(error, to),
        NotDone::Guard(GuardFailed::SaidNo) => wire::ErrorCode::Cancelled,
        _ => wire::ErrorCode::Internal,
    };
    Failure::Refused(wire::Error::new(code, why.to_string()))
}

/// How a call is to be read whose profile could not be opened to make it.
pub(crate) fn of_opening(error: RpcError) -> Failure {
    match error {
        RpcError::Transport(_) | RpcError::NoConnection(_) => {
            Failure::NotSent(NotSent::Unreachable)
        }
        error => refused(error),
    }
}

fn refused(error: RpcError) -> Failure {
    match error {
        RpcError::Refused(error) => Failure::Refused(error),
        RpcError::Transport(words) => Failure::Unsure(words),
        RpcError::NoConnection(_) => Failure::NotSent(NotSent::Unreachable),
    }
}
