//! What every decoder in this crate reports when a line is not readable or,
//! in a strict decode, not fully known.

use std::fmt;

/// A line that is not a JSON object.
#[derive(Debug)]
pub struct DecodeError(serde_json::Error);

impl DecodeError {
    pub(crate) fn new(error: serde_json::Error) -> Self {
        Self(error)
    }
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "not a JSON object: {}", self.0)
    }
}

impl std::error::Error for DecodeError {}

/// What a strict decode refuses: a line some part of which this crate does
/// not know.
#[derive(Debug)]
pub enum Drift {
    NotAnObject(DecodeError),
    Unknown {
        kind: Option<String>,
        reasons: Vec<String>,
    },
}

impl fmt::Display for Drift {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAnObject(error) => error.fmt(f),
            Self::Unknown { kind, reasons } => write!(
                f,
                "{}: {}",
                kind.as_deref().unwrap_or("a line with no type"),
                reasons.join("; ")
            ),
        }
    }
}

impl std::error::Error for Drift {}
