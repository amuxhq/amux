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

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use client::tunnels::{Observer, Tunnels, Watch};
use tokio::net::TcpListener;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

/// Every preview connection open in this process, whichever profile's: a
/// phone holds its links through the background grace period while any is
/// ([`previews_live`]).
static LIVE: LazyLock<Arc<AtomicUsize>> = LazyLock::new(Arc::default);

/// Whether any preview in this process has a connection open now.
pub fn previews_live() -> bool {
    LIVE.load(Ordering::SeqCst) > 0
}

/// Whether the app runs: previews' listeners are bound only while it does.
static AWAKE: LazyLock<watch::Sender<bool>> = LazyLock::new(|| watch::Sender::new(true));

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

/// A port of this device's loopback the system picks, for a proxy to
/// serve on.
pub async fn bind() -> std::io::Result<(TcpListener, u16)> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let port = listener.local_addr()?.port();
    Ok((listener, port))
}

/// A preview's proxy, serving until it is dropped; the connections it
/// carries end with it.
pub struct Proxy {
    task: JoinHandle<()>,
    ends: CancellationToken,
}

impl Drop for Proxy {
    fn drop(&mut self) {
        self.task.abort();
        self.ends.cancel();
    }
}

impl Proxy {
    /// Serves SOCKS5 on `listener`, which listens on `port`, opening each
    /// connection through `tunnels`. `observe` is told of every connection
    /// as it opens; `cut` when a suspension finds connections still open,
    /// whose page needs loading again.
    pub fn serve(
        listener: TcpListener,
        port: u16,
        tunnels: Tunnels,
        observe: Observer,
        cut: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        let live = Arc::<AtomicUsize>::default();
        let watch = Watch {
            observe,
            live: vec![live.clone(), LIVE.clone()],
            ends: CancellationToken::new(),
        };
        let ends = watch.ends.clone();
        let task = tokio::spawn(serve(listener, port, tunnels, watch, live, cut));
        Self { task, ends }
    }
}

/// Serves on `listener`, and on `port` again whenever its socket fails or
/// the app resumes from suspension, until the proxy is dropped. A port
/// something else took meanwhile is tried again until it is free: another
/// port would not reach a web view holding this one. A suspension that
/// finds connections still open (`live`) says they were `cut`: the links
/// close under them.
async fn serve(
    listener: TcpListener,
    port: u16,
    tunnels: Tunnels,
    watch: Watch,
    live: Arc<AtomicUsize>,
    cut: Arc<dyn Fn() + Send + Sync>,
) {
    let mut awake = AWAKE.subscribe();
    let mut listener = Some(listener);
    let mut was_cut = false;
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
        if std::mem::take(&mut was_cut) {
            cut();
        }
        let suspended = async { awake.wait_for(|awake| !*awake).await.map(|_| ()) };
        tokio::select! {
            // Answers only when the listening socket failed.
            _failed = client::tunnels::socks(bound, tunnels.clone(), watch.clone()) => {
                tokio::time::sleep(REBIND).await;
            }
            // Dropping the accept loop closes the listening socket. Tell the
            // core the connections were cut once the proxy is bound again on
            // wake so a reload does not hit a closed port.
            _suspended = suspended => {
                if live.load(Ordering::SeqCst) > 0 {
                    was_cut = true;
                }
            }
        }
    }
}
