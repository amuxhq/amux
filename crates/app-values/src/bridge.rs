//! Lifecycle events and errors crossing the UniFFI bridge.

/// Error returned by fallible bridge operations.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error, uniffi::Error)]
pub enum BridgeError {
    #[error("{detail}")]
    Message { detail: String },
}

impl BridgeError {
    pub fn new(detail: impl Into<String>) -> Self {
        Self::Message {
            detail: detail.into(),
        }
    }
}

impl From<String> for BridgeError {
    fn from(detail: String) -> Self {
        Self::Message { detail }
    }
}

impl From<&str> for BridgeError {
    fn from(detail: &str) -> Self {
        Self::Message {
            detail: detail.to_owned(),
        }
    }
}

/// What the app's life feeds the runtime.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Lifecycle {
    /// The app came to the front: counted at most once an hour, and every
    /// profile suspended dials its hosts and the relay again.
    Foreground,
    /// The system woke the app in the background, for a push: every profile
    /// suspended dials its hosts and the relay again, until the next
    /// `Suspending`.
    Woken,
    /// The app is leaving the screen: the analytics waiting are sent.
    Background,
    /// The app is about to be suspended: every profile closes its links
    /// and dials nothing until the app runs again, the analytics waiting
    /// are sent, and every profile's core is checkpointed.
    Suspending,
    /// The phone's network changed: every profile's link socket is bound
    /// afresh and every path machine probes its paths again, which the
    /// link log's rebind line records.
    NetworkChanged,
}
