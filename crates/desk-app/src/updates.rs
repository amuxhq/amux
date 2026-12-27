//! A newer app than this one: looked for as this one starts and every hour
//! after, downloaded, checked and unpacked, and put in this one's place as it
//! quits. One that waits gives way to a newer one still.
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
    /// The one that waits from then on, or that none does any more.
    found: (Sender<Option<Staged>>, Receiver<Option<Staged>>),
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

    /// Looks for as long as the app runs.
    pub fn look(&self, config: Option<PathBuf>, runtime: &Handle) {
        let options = Options {
            config,
            current: system::version(),
            dir: system::app_folder().join("Updates"),
        };
        let found = self.found.0.clone();
        runtime.spawn(async move {
            let say = |checked| match checked {
                Ok(staged) => {
                    let _ = found.send(staged);
                    system::wake();
                }
                Err(error) => {
                    system::log(&format!("could not look for a newer app: {error}"));
                }
            };
            update::follow(&options, EVERY, say).await;
        });
    }

    /// The version of the one that waits now, or that none does, when that
    /// changed since this was last asked.
    pub fn changed(&self) -> Option<Option<String>> {
        let staged = self.found.1.try_iter().last()?;
        let version = staged.as_ref().map(|staged| staged.version.clone());
        self.staged.replace(staged);
        Some(version)
    }

    /// As the app quits, whoever made it: it goes on from what it has open
    /// until it is gone.
    pub fn put_in_place(&self) {
        // One found just now has already replaced the one before it on disk.
        self.changed();
        if let Some(staged) = self.staged.take()
            && let Err(error) = system::put_in_place(&staged.app)
        {
            system::log(&format!("could not become {}: {error}", staged.version));
        }
    }
}
