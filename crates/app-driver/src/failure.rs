//! What a failed call says, in the core's terms.

use app_core::kit::{Address, Failure, NotSent};
use client::RpcError;
use tonic::Status;

/// How a call to `to` that ended in `status` is to be read.
pub(crate) fn of_call(status: Status, to: &Address) -> Failure {
    // The socket could not be dialled, so there was nothing for the call to
    // leave on. The client library reads this as a lost connection, which
    // may have carried the call.
    if never_connected(&status) {
        return Failure::NotSent(NotSent::Unreachable);
    }
    let error = RpcError::from(status);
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
            RpcError::Transport(words) => words,
            RpcError::Refused(error) => error.message,
        }),
        None => refused(error),
    }
}

/// How a call is to be read whose profile could not be opened to make it.
pub(crate) fn of_opening(error: RpcError) -> Failure {
    match error {
        RpcError::Transport(_) => Failure::NotSent(NotSent::Unreachable),
        error => refused(error),
    }
}

fn refused(error: RpcError) -> Failure {
    match error {
        RpcError::Refused(error) => Failure::Refused(error),
        RpcError::Transport(words) => Failure::Unsure(words),
    }
}

fn never_connected(status: &Status) -> bool {
    let mut cause = std::error::Error::source(status);
    while let Some(error) = cause {
        if error.is::<tonic::ConnectError>() {
            return true;
        }
        cause = error.source();
    }
    false
}
