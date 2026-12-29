//! The UniFFI bridge over the phone apps' core (`PhoneApp`) and the few
//! platform/stateless calls that sit beside it.

uniffi::setup_scaffolding!("amux_bridge");

mod account;
mod core;
mod guard;
#[cfg(unix)]
mod installed;
#[cfg(unix)]
mod page;
#[cfg(unix)]
mod unix;

pub use core::{FileRead, ReadFile};
#[cfg(unix)]
pub use core::{PhoneApp, phone_start};
use std::sync::OnceLock;

use app_embedded::Phone;
pub use app_embedded::{EdgeOverrides, EmbeddedRuntime, ProfileId, StartConfig};
use app_values::{AccountReply, AccountRequest, BridgeError, Lifecycle};
pub use guard::{LockShown, LockWent, SecretLock};
#[cfg(unix)]
pub use page::{
    BarAct, BarButton, BarChanged, BarChoice, BarParent, BarPull, BarShows, DrawnBar, DrawnField,
    DrawnPage, DrawnSheet, PageHost,
};

/// What a stopped runtime answers.
const STOPPED: &str = "the runtime has stopped";

/// Shared Tokio runtime for stateless blocking calls (the account service's),
/// avoiding per-call runtime creation.
pub(crate) fn shared_runtime() -> Result<&'static tokio::runtime::Runtime, String> {
    static RUNTIME: OnceLock<Result<tokio::runtime::Runtime, String>> = OnceLock::new();
    RUNTIME
        .get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .thread_name("amux-bridge-stateless")
                .enable_all()
                .build()
                .map_err(|error| error.to_string())
        })
        .as_ref()
        .map_err(Clone::clone)
}

// --- stateless free functions ----------------------------------------------

/// This build's version string, with a suffix when the build carries the
/// driving tools.
#[uniffi::export]
pub fn version() -> String {
    // The release audits refuse a library that contains the suffix, and
    // UniFFI writes doc comments into it, so the one above can't quote it.
    let mut version = node::version().to_owned();
    if cfg!(feature = "debug-tools") {
        version.push_str("+debug-tools");
    }
    version
}

/// Every byte this process has received from the hosts it reaches.
#[uniffi::export]
pub fn bytes_received() -> u64 {
    client::received_bytes() + node::socket::received_bytes()
}

/// Whether any preview has a connection open, which a phone put away waits
/// on for a while before it suspends the runtime. The app does the waiting:
/// a [`Lifecycle`] input holds the runtime's one queue until it is carried
/// out, and a person back within the wait needs that queue.
#[uniffi::export]
pub fn previews_live() -> bool {
    app_driver::proxies::previews_live()
}

/// The address an `.html` file at `path`, absolute on the agent's device,
/// opens at under `base` (the app's own scheme and host).
#[uniffi::export]
pub fn page_url(base: String, path: String) -> String {
    app_core::page_url(&base, &path)
}

/// The absolute path a page's request names, from its URL's path.
#[uniffi::export]
pub fn page_path(url_path: String) -> Option<String> {
    app_core::page_path(&url_path)
}

#[uniffi::export]
pub fn account_request(request: AccountRequest) -> AccountReply {
    account::answer(request)
}

// --- embedded helpers ------------------------------------------------------

/// Has the installation hosted on `phone` follow the app's life; blocks,
/// stepping the cores, until carried out.
#[cfg(unix)]
pub(crate) fn feed(phone: &Phone, input: Lifecycle) -> Result<(), BridgeError> {
    let Some(embedded) = phone.hosted().cloned() else {
        return Ok(());
    };
    match input {
        Lifecycle::Foreground | Lifecycle::Woken => {
            if input == Lifecycle::Foreground {
                let _entered = phone.handle().enter();
                embedded.client_opened();
            }
            phone
                .wait(async move {
                    embedded.resume().await;
                    app_driver::proxies::previews_resume();
                })
                .ok_or_else(|| BridgeError::from(STOPPED))?;
        }
        Lifecycle::Background => {
            phone
                .wait(async move { embedded.flush_analytics().await })
                .ok_or_else(|| BridgeError::from(STOPPED))?;
        }
        Lifecycle::Suspending => {
            phone
                .wait(async move {
                    app_driver::proxies::previews_suspend();
                    embedded.suspend().await;
                    embedded.flush_analytics().await;
                    embedded.checkpoint().await
                })
                .ok_or_else(|| BridgeError::from(STOPPED))?
                .map_err(|error| BridgeError::from(error.to_string()))?;
        }
        Lifecycle::NetworkChanged => {
            phone
                .wait(async move { embedded.network_changed().await })
                .ok_or_else(|| BridgeError::from(STOPPED))?
                .map_err(|error| BridgeError::from(error.to_string()))?;
        }
    }
    Ok(())
}

#[cfg(unix)]
fn overrides(config: &StartConfig) -> Result<EdgeOverrides, String> {
    let mut overrides = EdgeOverrides {
        published: !cfg!(debug_assertions) && !cfg!(feature = "debug-tools"),
        ..EdgeOverrides::default()
    };
    if cfg!(feature = "debug-tools")
        && let Some(bind) = config.lan_bind_addr()?
    {
        overrides.lan_bind = bind;
    }
    if cfg!(feature = "debug-tools") {
        overrides.cloud.relay_tcp = config.relay_tcp_addr()?;
        if let (Some(addr), Some(root)) = (config.relay_quic_addr()?, &config.relay_root)
            && let Some(der) = from_hex(root)
        {
            overrides.cloud.relay_quic = node::RelayQuic::trusting(addr, der).ok();
        }
    }
    Ok(overrides)
}

#[allow(dead_code)]
fn from_hex(hex: &str) -> Option<Vec<u8>> {
    (0..hex.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(hex.get(at..at + 2)?, 16).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_and_helpers_match_shared_rules() {
        let v = version();
        assert!(v.starts_with(node::version()));
        assert_eq!(v.ends_with("+debug-tools"), cfg!(feature = "debug-tools"));
        assert_eq!(from_hex("0a1bff"), Some(vec![0x0a, 0x1b, 0xff]));
        assert_eq!(from_hex("zz"), None);
    }
}
