//! Claude Code's protocols as types, and nothing else.
//!
//! [`stream`] is the headless stream amux drives Claude through. Decoding
//! is tolerant in production and strict in the recording checks, the same
//! rule as Codex's protocol crate. The crate is pure: no process, socket or
//! async code, so the interpreter the phone links can depend on it.

mod absent;
mod decoding;
mod probe;
mod strictness;

pub mod session_log;
pub mod stream;

pub use decoding::{DecodeError, Drift};
pub use probe::{Fields, is_map};

/// The subtrees of a frame, by path from its root (`[]` an array's
/// element), whose fields are the data's rather than this protocol's: a
/// tool's input and result, a server's schema, per-model tallies. What they
/// hold is whatever the tool, server or person
/// put there, so nothing in them is read as this protocol's field.
pub const DATA_SUBTREES: &[&str] = &[
    "message.content[].input",
    "message.content[].content",
    "tool_use_result",
    "modelUsage",
    "model_usage_since_last_result",
    "wire_tool_inputs",
    "request.input",
    "request.requested_schema",
    "request.permission_suggestions",
    "response.response",
    "permission_denials[].tool_input",
    "event.content_block.input",
];

/// The maps of a frame keyed by the data, whose values this protocol
/// types: a rate limit's windows, by a window's or a model's name.
pub const DATA_MAPS: &[&str] = &["rate_limit_info.unifiedWindows"];
