//! A newer app than this one: looked for as this one starts and every hour
//! after, downloaded, checked and unpacked, and put in this one's place as it
//! quits.
//!
//! When to start again as the newer one is the core's to say. Whether this
//! copy can be replaced, and how, is the system's (`system::replaceable`,
//! `system::put_in_place`).

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use installer::update::{self, Options, Staged};
use tokio::runtime::Handle;

use crate::system;

/// As often as amux itself looks for a newer amux.
const EVERY: Duration = Duration::from_secs(60 * 60);

pub struct Updates {
    found: (Sender<Staged>, Receiver<Staged>),
    /// Ready to be put in place of this app.
    staged: RefCell<Option<Staged>>,
}

impl Updates {
    pub fn new() -> Self {
        Self {
            found: channel(),
            staged: RefCell::default(),
        }
    }

    /// Looks until one is found, which waits from then on.
    pub fn look(&self, config: Option<PathBuf>, runtime: &Handle) {
        let options = Options {
            config,
            current: system::version(),
            dir: system::app_folder().join("Updates"),
        };
        let found = self.found.0.clone();
        runtime.spawn(async move {
            loop {
                match update::check(&options).await {
                    Ok(Some(staged)) => {
                        let _ = found.send(staged);
                        return system::wake();
                    }
                    Ok(None) => {}
                    Err(error) => {
                        system::log(&format!("could not look for a newer app: {error}"));
                    }
                }
                tokio::time::sleep(EVERY).await;
            }
        });
    }

    /// The version of the one found, once.
    pub fn found(&self) -> Option<String> {
        let staged = self.found.1.try_recv().ok()?;
        let version = staged.version.clone();
        self.staged.replace(Some(staged));
        Some(version)
    }

    /// As the app quits, whoever made it: it goes on from what it has open
    /// until it is gone.
    pub fn put_in_place(&self) {
        if let Some(staged) = self.staged.take()
            && let Err(error) = system::put_in_place(&staged.app)
        {
            system::log(&format!("could not become {}: {error}", staged.version));
        }
    }
}
