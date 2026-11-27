//! The pairing window as the handshakes read it.

use daemon_core::pairing::WindowStatus;

/// The pairing window as the core last said: what the pre-trust handshake
/// reads before a stream reaches the core, what the discovery advertisement
/// follows, and what people watching the window are told.
#[derive(Debug)]
pub struct PairWindow {
    status: tokio::sync::watch::Sender<WindowStatus>,
}

impl Default for PairWindow {
    fn default() -> Self {
        PairWindow {
            status: tokio::sync::watch::Sender::new(WindowStatus::default()),
        }
    }
}

impl PairWindow {
    pub fn is_active(&self) -> bool {
        self.status.borrow().active
    }

    pub fn is_locked_out(&self) -> bool {
        self.status.borrow().locked_out
    }

    /// The window now and on every change.
    pub fn watch(&self) -> tokio::sync::watch::Receiver<WindowStatus> {
        self.status.subscribe()
    }

    /// Takes the core's word on the window: whether it opened or closed.
    pub fn publish(&self, status: WindowStatus) -> bool {
        let mut moved = false;
        self.status.send_if_modified(|current| {
            moved = current.active != status.active;
            let changed = *current != status;
            *current = status;
            changed
        });
        moved
    }
}
