//! Previews' proxies: a SOCKS5 listener on this device's loopback for each
//! open preview, opening every connection a web view sends through it on
//! the workspace's device, with the host and port it named, unchanged.
//!
//! The proxy checks no names: the device refuses what is not itself, and
//! the refusal becomes the SOCKS reply, so the proxy is never an open one
//! and "means the device" is decided in one place. It has no password and
//! no check of who connects: other software on this device can use it
//! while a preview is open, as with `ssh -L`; the guide says so.
//!
//! A preview's listener keeps its port for as long as the preview is open:
//! a web view's data store holds the proxy setting, so the port must never
//! change under it. The listener closes while the app is suspended
//! ([`previews_suspend`]) and is bound again on the same port when it runs
//! ([`previews_resume`]), alongside the links; a listening socket that fails
//! any other way is bound again on the same port too.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use client::tunnels::{Opened, Watch};
use client::{Client, RpcError};
use tokio::net::TcpListener;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use values::{PreviewProblem, PreviewProblemKind, PreviewProxy};
use wire::{ErrorCode, ErrorReason};

use crate::values;

/// Every preview connection open in this process, whichever profile's: a
/// phone holds its links through the background grace period while any is
/// ([`previews_live`]).
static LIVE: std::sync::LazyLock<Arc<AtomicUsize>> = std::sync::LazyLock::new(Arc::default);

/// Whether any preview in this process has a connection open now.
pub fn previews_live() -> bool {
    LIVE.load(Ordering::SeqCst) > 0
}

/// Whether the app runs: previews' listeners are bound only while it does.
static AWAKE: std::sync::LazyLock<watch::Sender<bool>> =
    std::sync::LazyLock::new(|| watch::Sender::new(true));

/// The app is about to be suspended: every preview's listener closes, its
/// port kept for [`previews_resume`]. Connections already open are left to
/// end with the links.
pub fn previews_suspend() {
    AWAKE.send_replace(false);
}

/// The app runs again: every preview's listener is bound on its port.
pub fn previews_resume() {
    AWAKE.send_replace(true);
}

/// How long a listener whose socket failed waits before binding again.
const REBIND: Duration = Duration::from_millis(250);

/// One profile's open previews.
#[derive(Default)]
pub(crate) struct Previews {
    next: AtomicU64,
    open: Mutex<HashMap<u64, Open>>,
}

struct Open {
    task: JoinHandle<()>,
    /// Ends the connections it carries.
    ends: CancellationToken,
    problem: Arc<Mutex<Option<PreviewProblem>>>,
    /// The app was suspended while connections were open, past the grace
    /// the links are held for: they ended, and the page needs loading again.
    cut: Arc<AtomicBool>,
}

impl Drop for Open {
    fn drop(&mut self) {
        self.task.abort();
        self.ends.cancel();
    }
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
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .await
            .map_err(|error| RpcError::Transport(format!("no port for the preview: {error}")))?;
        let port = listener
            .local_addr()
            .map_err(|error| RpcError::Transport(error.to_string()))?
            .port();
        let problem = Arc::new(Mutex::new(None));
        let telling = problem.clone();
        let observe = Arc::new(move |opened: Opened| {
            *telling.lock().unwrap() = match opened.outcome {
                Ok(()) => None,
                Err(error) => Some(problem_of(&error, &opened.host, opened.port, &device)),
            };
        });
        let live = Arc::<AtomicUsize>::default();
        let watch = Watch {
            observe,
            live: vec![live.clone(), LIVE.clone()],
            ends: CancellationToken::new(),
        };
        let ends = watch.ends.clone();
        let cut = Arc::<AtomicBool>::default();
        let task = tokio::spawn(serve(listener, port, tunnels, watch, live, cut.clone()));
        let preview = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        self.open.lock().unwrap().insert(
            preview,
            Open {
                task,
                ends,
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

/// Serves SOCKS5 on `listener`, and on `port` again whenever its socket
/// fails or the app resumes from suspension, until the preview closes. A
/// port something else took meanwhile is tried again until it is free:
/// another port would not reach a web view holding this one. A suspension
/// that finds connections still open (`live`) marks them `cut`: the links
/// close under them.
async fn serve(
    listener: TcpListener,
    port: u16,
    tunnels: client::tunnels::Tunnels,
    watch: Watch,
    live: Arc<AtomicUsize>,
    cut: Arc<AtomicBool>,
) {
    let mut awake = AWAKE.subscribe();
    let mut listener = Some(listener);
    loop {
        if awake.wait_for(|awake| *awake).await.is_err() {
            return;
        }
        let bound = match listener.take() {
            Some(listener) => listener,
            None => match TcpListener::bind(("127.0.0.1", port)).await {
                Ok(listener) => listener,
                Err(_) => {
                    tokio::time::sleep(REBIND).await;
                    continue;
                }
            },
        };
        let suspended = async { awake.wait_for(|awake| !*awake).await.map(|_| ()) };
        tokio::select! {
            // Answers only when the listening socket failed.
            _failed = client::tunnels::socks(bound, tunnels.clone(), watch.clone()) => {
                tokio::time::sleep(REBIND).await;
            }
            // Dropping the accept loop closes the listening socket.
            _suspended = suspended => {
                if live.load(Ordering::SeqCst) > 0 {
                    cut.store(true, Ordering::SeqCst);
                }
            }
        }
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
