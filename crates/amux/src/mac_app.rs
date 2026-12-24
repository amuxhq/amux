//! Having macOS open the Mac app when a device asks this Mac to pair.
//!
//! The daemon does the pairing and shows nothing itself. A person who has
//! quit the app would never hear that a device is asking, so the daemon has
//! macOS open the app in the background with no window, and the app posts a
//! notification and quits again once nobody is waiting (docs/DESKTOP_UI.md).
//!
//! An app already running hears of the ask over its own stream. Opening it
//! again would put back a window the person closed, so it is left alone.
//!
//! Only the installed `~/.amux/bin/amux` on the default installation does
//! this: the app opens that installation, and a test's or a checkout's
//! daemon must never open a person's app.

use std::collections::HashSet;
use std::path::Path;
use std::process::{Output, Stdio};

use futures_util::{Stream, StreamExt as _};
use settings::InstallationConfig;
use tonic::Request;
use wire::installation_service_server::InstallationService as _;

/// The released app's bundle identifier.
const APP: &str = "sh.amux.desktop";

/// Tells the app it was opened for a device asking to pair, so it shows no
/// window (`opened_for_ask` in crates/desk-app).
const FOR_ASK: &str = "AMUX_OPENED_FOR_ASK=1";

/// Opens the Mac app each time a device asks one of the daemon's profiles
/// to pair. Never ends.
pub async fn follow_asks(named: Option<&Path>, door: node::FrontDoor) {
    let own = named.is_none_or(|path| path == InstallationConfig::default_path());
    if own
        && crate::setup::running_installed().is_some()
        && let Ok(asks) = door
            .subscribe_asks(Request::new(wire::SubscribeAsksRequest {}))
            .await
    {
        let tokens = asks.into_inner().filter_map(async |said| {
            let asks = said.ok()?.asks;
            Some(asks.into_iter().map(|ask| ask.token).collect())
        });
        each_new(tokens, open).await;
    }
    std::future::pending::<()>().await;
}

/// Calls `new` as an ask arrives that the one before did not hold.
async fn each_new(asks: impl Stream<Item = HashSet<Vec<u8>>>, new: impl AsyncFn()) {
    let mut asks = std::pin::pin!(asks);
    let mut known = HashSet::new();
    while let Some(waiting) = asks.next().await {
        if !waiting.is_subset(&known) {
            new().await;
        }
        known = waiting;
    }
}

/// Opens the app in the background, unless it is running already.
async fn open() {
    // Only macOS has this, as only macOS has the app.
    let Ok(running) = run("/usr/bin/lsappinfo", &["find", &format!("bundleID={APP}")]).await else {
        return;
    };
    if !running.stdout.trim_ascii().is_empty() {
        return;
    }
    // Fresh (`-F`), or macOS puts back the window of an app that last ended
    // without quitting, whatever the app asks for.
    match run("/usr/bin/open", &["-g", "-F", "--env", FOR_ASK, "-b", APP]).await {
        Ok(opened) if opened.status.success() => {
            tracing::info!("opened the Mac app for a device asking to pair");
        }
        // Without the app there is the terminal, which shows the ask too.
        Ok(_) => tracing::debug!("no Mac app to open for a device asking to pair"),
        Err(error) => tracing::warn!(%error, "opening the Mac app"),
    }
}

async fn run(program: &str, arguments: &[&str]) -> std::io::Result<Output> {
    tokio::process::Command::new(program)
        .args(arguments)
        .stdin(Stdio::null())
        .output()
        .await
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    #[tokio::test]
    async fn the_app_is_opened_once_for_each_ask() {
        let opened = Cell::new(0);
        let held = |tokens: &[&[u8]]| tokens.iter().map(|token| token.to_vec()).collect();
        let asks = [
            held(&[]),
            held(&[b"phone"]),
            // Answered here, and waiting for the phone's own person.
            held(&[b"phone"]),
            held(&[b"phone", b"studio"]),
            held(&[b"studio"]),
            held(&[]),
            held(&[b"phone again"]),
        ];
        let count = async || opened.set(opened.get() + 1);
        each_new(futures_util::stream::iter(asks), count).await;
        assert_eq!(opened.get(), 3);
    }
}
