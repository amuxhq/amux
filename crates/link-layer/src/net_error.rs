//! Wire errors the network edge sends and reads: link handshake refusals,
//! link-close reasons and pairing failures, carried as `wire::Error` in
//! protocol messages and in gRPC status details.

use prost::Message as _;
use wire::{Error, ErrorCode};

/// A wire error as a gRPC status: the coarse code for generic clients, and
/// the whole error, details included, in the status details for ours.
pub fn status(error: Error) -> tonic::Status {
    // The error's code is gRPC's own; the whole error rides in the details,
    // as gRPC's richer error model carries it.
    let code = match tonic::Code::from_i32(error.code) {
        // An error that names no failure is still one.
        tonic::Code::Ok => tonic::Code::Internal,
        code => code,
    };
    tonic::Status::with_details(code, error.message.clone(), error.encode_to_vec().into())
}

pub fn error(code: ErrorCode, message: impl Into<String>) -> Error {
    Error {
        code: code as i32,
        message: message.into(),
        details: Vec::new(),
    }
}

pub(crate) fn invalid_argument(message: impl Into<String>) -> Error {
    error(ErrorCode::InvalidArgument, message)
}

/// The one break-glass refusal: a far end will not serve this build.
pub(crate) fn version_mismatch() -> Error {
    Error::because(
        wire::ErrorReason::VersionMismatch,
        "the other machine needs updating",
    )
}

/// The wire error a status carries in its details, when it carries one.
pub fn from_status(status: &tonic::Status) -> Option<Error> {
    Error::decode(status.details())
        .ok()
        .filter(|error| error.code != 0)
}
