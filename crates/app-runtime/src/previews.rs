//! Previews' proxies as the old runtime opens them: each a proxy of
//! [`app_driver::proxies`], with what its last connection ran into in words.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use app_driver::proxies::{Proxy, bind};
use client::tunnels::Opened;
use client::{Client, RpcError};
use values::{PreviewProblem, PreviewProblemKind, PreviewProxy};
use wire::{ErrorCode, ErrorReason};

use crate::values;

/// One profile's open previews.
#[derive(Default)]
pub(crate) struct Previews {
    next: AtomicU64,
    open: Mutex<HashMap<u64, Open>>,
}

struct Open {
    _proxy: Proxy,
    problem: Arc<Mutex<Option<PreviewProblem>>>,
    /// The app was suspended while connections were open, past the grace
    /// the links are held for: they ended, and the page needs loading again.
    cut: Arc<AtomicBool>,
}

impl Previews {
    /// Opens a preview of pages on `host_id`, known to the person as
    /// `device`: its proxy listens on a port the system picks.
    pub(crate) async fn open(
        &self,
        client: &Client,
        host_id: &[u8],
        device: String,
    ) -> Result<PreviewProxy, RpcError> {
        let tunnels = client.tunnels(host_id)?;
        let (listener, port) = bind()
            .await
            .map_err(|error| RpcError::Transport(format!("no port for the preview: {error}")))?;
        let problem = Arc::new(Mutex::new(None));
        let telling = problem.clone();
        let observe = Arc::new(move |opened: Opened| {
            *telling.lock().unwrap() = match opened.outcome {
                Ok(()) => None,
                Err(error) => Some(problem_of(&error, &opened.host, opened.port, &device)),
            };
        });
        let cut = Arc::<AtomicBool>::default();
        let cutting = cut.clone();
        let on_cut = Arc::new(move || cutting.store(true, Ordering::SeqCst));
        let proxy = Proxy::serve(listener, port, tunnels, observe, on_cut);
        let preview = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        self.open.lock().unwrap().insert(
            preview,
            Open {
                _proxy: proxy,
                problem,
                cut,
            },
        );
        Ok(PreviewProxy { preview, port })
    }

    /// Stops a preview's proxy; the connections it carries end.
    pub(crate) fn close(&self, preview: u64) {
        self.open.lock().unwrap().remove(&preview);
    }

    /// Whether the preview's connections were cut by a suspension since
    /// it was last asked; asking clears it.
    pub(crate) fn cut(&self, preview: u64) -> bool {
        self.open
            .lock()
            .unwrap()
            .get(&preview)
            .is_some_and(|open| open.cut.swap(false, Ordering::SeqCst))
    }

    /// What the preview's last connection ran into, when it failed: none
    /// once a later one opened.
    pub(crate) fn problem(&self, preview: u64) -> Option<PreviewProblem> {
        self.open
            .lock()
            .unwrap()
            .get(&preview)
            .and_then(|open| open.problem.lock().unwrap().clone())
    }
}

/// The words for a connection to `host:port` on `device` that failed with
/// `error`.
fn problem_of(error: &RpcError, host: &str, port: u16, device: &str) -> PreviewProblem {
    let address = if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };
    let (kind, title, detail) = match (error.code(), error.reason()) {
        (Some(ErrorCode::FailedPrecondition), None) => (
            PreviewProblemKind::NothingListening,
            format!("Nothing is running on port {port}"),
            format!(
                "Nothing on {device} is listening on localhost:{port}. Start the server there, \
                 or ask the agent to, then reload."
            ),
        ),
        (Some(ErrorCode::PermissionDenied), Some(ErrorReason::PaymentRequired)) => (
            PreviewProblemKind::PlanLapsed,
            format!("{device} is reachable only through the relay"),
            format!(
                "Previews through the relay need a subscription. On the same network as {device}, \
                 they connect directly."
            ),
        ),
        (Some(ErrorCode::PermissionDenied), None) => (
            PreviewProblemKind::NotTheDevice,
            format!("{address} isn't on {device}"),
            format!("A preview reaches only {device}'s own localhost and names under .localhost."),
        ),
        (Some(ErrorCode::Unimplemented), _) => (
            PreviewProblemKind::TunnelsOff,
            format!("Previews are off on {device}"),
            format!(
                "Switch on the Tunnels experiment in {device}'s settings to preview its pages."
            ),
        ),
        (None, _)
        | (Some(ErrorCode::FailedPrecondition | ErrorCode::Unavailable), Some(_))
        | (Some(ErrorCode::Unavailable | ErrorCode::Unauthenticated), None) => (
            PreviewProblemKind::Unreachable,
            format!("{device} can't be reached"),
            format!("The preview loads again once {device} is back online."),
        ),
        _ => (
            PreviewProblemKind::Failed,
            format!("{address} didn't load"),
            error.to_string(),
        ),
    };
    PreviewProblem {
        kind,
        host: host.to_owned(),
        port,
        title,
        detail,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refused(code: ErrorCode, reason: Option<ErrorReason>) -> RpcError {
        RpcError::Refused(match reason {
            Some(reason) => wire::Error::because(reason, "said"),
            None => wire::Error::new(code, "said"),
        })
    }

    #[test]
    fn each_refusal_reads_as_what_a_developer_can_act_on() {
        let kind = |error: RpcError| problem_of(&error, "site-7c2e.localhost", 5173, "desk").kind;
        assert_eq!(
            kind(refused(ErrorCode::FailedPrecondition, None)),
            PreviewProblemKind::NothingListening
        );
        assert_eq!(
            kind(refused(
                ErrorCode::FailedPrecondition,
                Some(ErrorReason::HostUnreachable)
            )),
            PreviewProblemKind::Unreachable
        );
        assert_eq!(
            kind(refused(
                ErrorCode::PermissionDenied,
                Some(ErrorReason::PaymentRequired)
            )),
            PreviewProblemKind::PlanLapsed
        );
        assert_eq!(
            kind(refused(ErrorCode::PermissionDenied, None)),
            PreviewProblemKind::NotTheDevice
        );
        assert_eq!(
            kind(refused(ErrorCode::Unimplemented, None)),
            PreviewProblemKind::TunnelsOff
        );
        assert_eq!(
            kind(RpcError::Transport("gone".into())),
            PreviewProblemKind::Unreachable
        );
        let nothing = problem_of(
            &refused(ErrorCode::FailedPrecondition, None),
            "site-7c2e.localhost",
            5173,
            "desk",
        );
        assert_eq!(nothing.title, "Nothing is running on port 5173");
        assert!(nothing.detail.contains("desk"), "{nothing:?}");
    }
}
