//! An app's core, as its native side reaches it.
//!
//! The main thread does what the person does ([`DeskApp::send`]) and has
//! what that changed in the same turn. One other thread, the native side's
//! own, waits ([`DeskApp::wait_wake`]) and steps what the daemon says
//! ([`DeskApp::pump`]); when that says there is something to show, the main
//! thread takes it ([`DeskApp::take`]). Nothing here calls into the app.
//!
//! [`app_driver::Runner`] holds the two threads apart, and is the same for
//! every app. UniFFI exports no generic type, so each app has its own object
//! of the same few calls.

use std::path::Path;
use std::sync::Arc;

use app_core::ScreenMoved;
use app_core::kit::{FileBytes, HostNews, Seed};
use app_desk::{DeskChanges, DeskConfig, DeskCore, DeskFrame, DeskIntent, DeskPart};
use app_driver::{Changes, Driver, Runner, Wake, Woken};
use app_values::{AttachConfig, BridgeError};
use client::{Installation, Surface, SystemClock};
use wire::ByteKey;

use crate::{front_door, shared_runtime};

/// Why a wait for the daemon ended.
#[uniffi::remote(Enum)]
pub enum Woken {
    Rung,
    Late,
    Stopped,
}

/// What became of a file the platform was asked to read.
#[derive(uniffi::Enum)]
pub enum FileRead {
    Read(Vec<u8>),
    /// It could not be read, and why, as the platform words it.
    Failed(String),
}

impl From<FileRead> for Result<FileBytes, String> {
    fn from(read: FileRead) -> Self {
        match read {
            FileRead::Read(bytes) => Ok(FileBytes::of(bytes)),
            FileRead::Failed(why) => Err(why),
        }
    }
}

fn seed() -> Result<Seed, String> {
    let mut seed = Seed::default();
    aws_lc_rs::rand::fill(&mut seed).map_err(|_| "this device gives no random numbers")?;
    Ok(seed)
}

/// The desktop app, running against amux on this machine.
#[derive(uniffi::Object)]
pub struct DeskApp {
    runner: Runner<DeskCore>,
}

impl Drop for DeskApp {
    fn drop(&mut self) {
        self.runner.stop();
    }
}

/// Starts the desktop app on amux on this machine.
#[uniffi::export]
pub fn desk_start(config: AttachConfig) -> Result<Arc<DeskApp>, BridgeError> {
    let started = front_door(config).and_then(|door| attach_desk(&door));
    started.map(Arc::new).map_err(BridgeError::from)
}

/// Starts the desktop app on the daemon answering at `door`.
pub fn attach_desk(door: &Path) -> Result<DeskApp, String> {
    let runtime = shared_runtime()?;
    let installation = runtime
        .block_on(Installation::connect(door, Surface::Mac))
        .map_err(|error| format!("amux is not answering on {}: {error}", door.display()))?;
    let driver = Driver::new(
        installation,
        runtime.handle().clone(),
        Arc::new(SystemClock),
        Wake::new(),
    );
    Ok(DeskApp {
        runner: Runner::start(seed()?, DeskConfig::default(), driver),
    })
}

fn desk_changes(changes: Changes<ScreenMoved<DeskFrame, DeskPart>>) -> DeskChanges {
    DeskChanges::new(changes.screen, changes.effects)
}

#[uniffi::export]
impl DeskApp {
    // --- the main thread ---------------------------------------------------

    /// The person did something. Everything that changed and was not handed
    /// over yet comes back, to be shown in the same turn.
    pub fn send(&self, intent: DeskIntent) -> DeskChanges {
        desk_changes(self.runner.send(intent))
    }

    /// The platform said something only it knows.
    pub fn host(&self, news: HostNews) -> DeskChanges {
        desk_changes(self.runner.host(news))
    }

    /// What [`DeskApp::pump`] made ready. The first has the whole screen.
    pub fn take(&self) -> DeskChanges {
        desk_changes(self.runner.take())
    }

    // --- the core thread ---------------------------------------------------

    /// Steps the app with everything that came back. Says whether there is
    /// something to take.
    pub fn pump(&self) -> bool {
        self.runner.pump()
    }

    /// Waits until there is something to pump, for at most `timeout_ms`, or
    /// for as long as it takes when that is negative.
    pub fn wait_wake(&self, timeout_ms: i32) -> Woken {
        self.runner.wait_wake(timeout_ms)
    }

    // --- any thread --------------------------------------------------------

    /// What became of the file asked for as `source`. Its bytes are hashed
    /// here, so call it off the main thread.
    pub fn file_read(&self, source: u64, read: FileRead) {
        self.runner.file_read(source, read.into());
    }

    /// What is kept under a name the app asked after, if anything is.
    pub fn kept(&self, name: String, bytes: Option<Vec<u8>>) {
        self.runner.kept(name, bytes);
    }

    /// A picture's or a file's bytes, once they are here.
    pub fn blob(&self, hash: ByteKey) -> Option<Vec<u8>> {
        let bytes = self.runner.with(|core| core.blob(&hash))?;
        Some(bytes.to_vec())
    }

    /// Lets every call go, and ends the core thread's wait.
    pub fn stop(&self) {
        self.runner.stop();
    }
}
