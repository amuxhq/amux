//! The phone app's core, as its native side reaches it, over the
//! installation the app hosts.
//!
//! The main thread does what the person does ([`PhoneApp::send`]) and has
//! what that changed in the same turn. One other thread, the native side's
//! own, waits ([`PhoneApp::wait_wake`]) and steps what the daemon says
//! ([`PhoneApp::pump`]); when that says there is something to show, the main
//! thread takes it ([`PhoneApp::take`]). Nothing here calls into the app.
//!
//! [`app_driver::Runner`] holds the two threads apart. UniFFI exports no
//! generic type, so [`PhoneApp`] is an object of the same few calls.

use std::sync::Arc;

use app_core::files::FileContent;
use app_core::kit::{FileBytes, Seed};
use app_driver::Woken;
use ui_format::{CodeScope, FoundInFile, HighlightedCode, Markdown};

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

/// What was read of a file, as a screen names it. Holding it costs nothing;
/// colouring it or reading its prose takes time, so the app does those off
/// the main thread.
#[derive(uniffi::Object)]
pub struct ReadFile(Arc<FileContent>);

#[uniffi::export]
impl ReadFile {
    /// Empty for a picture.
    pub fn text(&self) -> String {
        self.0.text().to_owned()
    }

    pub fn bytes(&self) -> Vec<u8> {
        self.0.bytes().to_vec()
    }

    pub fn code(&self) -> HighlightedCode {
        self.0.code()
    }

    pub fn prose(&self) -> Markdown {
        self.0.prose()
    }

    pub fn scopes(&self) -> Vec<CodeScope> {
        self.0.scopes()
    }

    /// Where its text holds what its search was given.
    pub fn find(&self, words: String) -> FoundInFile {
        self.0.find(&words)
    }
}

/// Whether a page's web view may go to `url` by itself, asked before each
/// navigation of the whole page; one it may not make is cancelled and told
/// to the core as `PreviewsAct::Went`.
#[uniffi::export]
pub fn page_may_go(url: String) -> bool {
    app_core::previews::page_may_go(&url)
}

fn seed() -> Result<Seed, String> {
    let mut seed = Seed::default();
    aws_lc_rs::rand::fill(&mut seed).map_err(|_| "this device gives no random numbers")?;
    Ok(seed)
}

/// The phone's half is Unix's alone, as the iPhone and Android are: the
/// installation's cores wait on a descriptor beside a stop latch.
#[cfg(unix)]
mod phone {
    use std::path::Path;
    use std::sync::{Arc, Mutex};
    use std::thread::JoinHandle;
    use std::time::Duration;

    use app_core::ScreenMoved;
    use app_core::kit::HostNews;
    use app_driver::{Changes, Chip, Driver, Runner, Wake, Woken};
    use app_embedded::{Phone, SourcePolicy, StartConfig};
    #[cfg(any(target_os = "ios", target_os = "android"))]
    use app_phone::PhoneScreen;
    use app_phone::{
        PhoneChanges, PhoneConfig, PhoneCore, PhoneFrame, PhoneIntent, PhonePart, PhonePlace,
    };
    use app_values::{BridgeError, Found, Lifecycle};
    use client::SystemClock;
    use futures_util::StreamExt as _;
    use wire::ByteKey;

    use super::{FileRead, ReadFile, seed};
    use crate::guard::{Phones, SecretLock};
    use crate::installed::Installed;
    use crate::page::{self, DrawnPage, DrawnSheet, PageHost};
    use crate::unix::StopLatch;

    /// The phone app, over the installation it hosts.
    #[derive(uniffi::Object)]
    pub struct PhoneApp {
        runner: Runner<PhoneCore>,
        /// Taken by [`PhoneApp::stop`], which ends it.
        phone: Mutex<Option<Arc<Phone>>>,
        latch: Arc<StopLatch>,
        /// The thread the installation's own cores step on: nothing native has
        /// to see them.
        cores: Mutex<Option<JoinHandle<()>>>,
    }

    impl Drop for PhoneApp {
        fn drop(&mut self) {
            self.stop();
        }
    }

    /// Starts the installation under `config` and the phone app over it.
    /// Blocks until every profile's store is open. `lock` is what Android
    /// locks the person's secrets with; an iPhone's is reached without it.
    #[uniffi::export(default(lock = None))]
    pub fn phone_start(
        config: StartConfig,
        phone: PhoneConfig,
        lock: Option<Arc<dyn SecretLock>>,
    ) -> Result<Arc<PhoneApp>, BridgeError> {
        start_phone(&config, phone, lock)
            .map(Arc::new)
            .map_err(BridgeError::from)
    }

    /// What locks secrets on this phone, and the folder for what it locks.
    fn guard(lock: Option<Arc<dyn SecretLock>>) -> Option<(Arc<dyn Chip>, &'static str)> {
        #[cfg(target_os = "ios")]
        if lock.is_none() {
            let enclave = guard_apple::Enclave::of_this_app();
            let folder = enclave.folder();
            return Some((Arc::new(enclave), folder));
        }
        Some((Arc::new(Phones(lock?)), "secrets"))
    }

    fn start_phone(
        config: &StartConfig,
        mut shape: PhoneConfig,
        lock: Option<Arc<dyn SecretLock>>,
    ) -> Result<PhoneApp, String> {
        #[cfg(target_os = "android")]
        let surface = client::Surface::Android;
        #[cfg(not(target_os = "android"))]
        let surface = client::Surface::Ios;
        let overrides = crate::overrides(config)?;
        let phone = Phone::start(config, overrides, Arc::new(SystemClock), surface)
            .map_err(|error| error.to_string())?;
        let installation = phone
            .embedded()
            .installation()
            .map_err(|error| error.to_string())?;
        let phone = Arc::new(phone);
        let latch = Arc::new(StopLatch::new()?);
        let cores = {
            let (phone, latch) = (phone.clone(), latch.clone());
            std::thread::Builder::new()
                .name("amux-installation".to_owned())
                .spawn(move || {
                    while latch.wait(phone.wake_fd(), -1) >= 0 {
                        phone.step();
                    }
                })
                .map_err(|error| error.to_string())?
        };
        let mut driver = Driver::new(
            installation,
            phone.handle().clone(),
            Arc::new(SystemClock),
            Wake::new(),
        )
        .hosting(Arc::new(Installed(Arc::downgrade(phone.embedded()))));
        let guard = guard(lock);
        shape.guards_secrets = guard.is_some();
        if let Some((chip, folder)) = guard {
            driver = driver.guarding(chip, Path::new(&config.data_dir).join(folder));
        }
        Ok(PhoneApp {
            runner: Runner::start(seed()?, shape, driver),
            phone: Mutex::new(Some(phone)),
            latch,
            cores: Mutex::new(Some(cores)),
        })
    }

    impl PhoneApp {
        fn handed(changes: Changes<ScreenMoved<PhoneFrame, PhonePart>>) -> PhoneChanges {
            PhoneChanges::new(changes.screen, changes.effects)
        }

        /// Reads what a page drawn here needs beside the screen. The core
        /// waits meanwhile.
        #[cfg(any(target_os = "ios", target_os = "android"))]
        pub(crate) fn drawing<T>(&self, read: impl FnOnce(&PhoneCore) -> T) -> T {
            self.runner.with(read)
        }

        #[cfg(any(target_os = "ios", target_os = "android"))]
        pub(crate) fn shown(&self) -> Option<Arc<PhoneScreen>> {
            self.runner.shown()
        }
    }

    #[uniffi::export]
    impl PhoneApp {
        // --- the main thread ---------------------------------------------------

        /// The person did something. Everything that changed and was not handed
        /// over yet comes back, to be shown in the same turn.
        pub fn send(&self, intent: PhoneIntent) -> PhoneChanges {
            Self::handed(self.runner.send(intent))
        }

        /// The platform said something only it knows.
        pub fn host(&self, news: HostNews) -> PhoneChanges {
            Self::handed(self.runner.host(news))
        }

        /// What [`PhoneApp::pump`] made ready. The first has the whole screen.
        pub fn take(&self) -> PhoneChanges {
            Self::handed(self.runner.take())
        }

        /// Has the pages drawn here show the screen as it is now. Called once
        /// what changed was taken in natively, and not before: a page answers
        /// a new screen at once, as when it says which rows it shows, and what
        /// that changes in turn has to be taken in after.
        pub fn level_pages(&self) {
            page::moved(|| self.runner.shown());
        }

        /// The sheet there is to be over everything, if there is one and it is
        /// drawn by us.
        pub fn sheet(&self) -> Option<DrawnSheet> {
            DrawnSheet::now(&*self.runner.shown()?)
        }

        /// What stands in a place, drawn by us, for the app to put where its own
        /// would be. None where we draw no such thing.
        pub fn page(
            self: Arc<Self>,
            place: PhonePlace,
            host: Arc<dyn PageHost>,
        ) -> Option<Arc<DrawnPage>> {
            DrawnPage::new(place, self.runner.shown()?, &self, host).map(Arc::new)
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

        /// The installation follows the app's life: in front, woken for a push,
        /// put away, about to be suspended, on another network. Blocks until it
        /// is carried out.
        pub fn lifecycle(&self, input: Lifecycle) -> Result<(), BridgeError> {
            let phone = self.phone.lock().unwrap_or_else(|p| p.into_inner()).clone();
            let phone = phone.ok_or_else(|| BridgeError::from(crate::STOPPED))?;
            if input == Lifecycle::Foreground {
                let _entered = phone.handle().enter();
                phone.embedded().set_source_policy(SourcePolicy::Listed);
            }
            if input == Lifecycle::Suspending {
                self.runner.suspend();
            }
            crate::feed(&phone, input)
        }

        /// Whether something the person sent has yet to leave this phone: a
        /// message is not answered or waits for its sandbox to wake, or a
        /// sandbox started here is not handed its work. A phone put away waits
        /// for it as it does for a preview ([`crate::previews_live`]).
        pub fn still_sends(&self) -> bool {
            if self.runner.with(PhoneCore::sends) {
                return true;
            }
            let phone = self.phone.lock().unwrap_or_else(|p| p.into_inner()).clone();
            phone.is_some_and(|phone| phone.embedded().starts_a_sandbox())
        }

        /// Brings one agent's replica current for a push notification without
        /// pulling any other agent. Blocks until the stream reports caught up
        /// or `timeout_ms` elapses.
        pub fn warm(
            &self,
            host: ByteKey,
            agent: ByteKey,
            in_background: bool,
            timeout_ms: u32,
        ) -> bool {
            let Some(phone) = self.phone.lock().unwrap_or_else(|p| p.into_inner()).clone() else {
                return false;
            };
            let embedded = phone.embedded().clone();
            let profiles = {
                let _entered = phone.handle().enter();
                embedded.trusting(&host).unwrap_or_default()
            };
            let Some(profile) = profiles.into_iter().next() else {
                return false;
            };
            if in_background {
                {
                    let _entered = phone.handle().enter();
                    embedded.set_source_policy(SourcePolicy::OnDemand);
                }
                if crate::feed(&phone, Lifecycle::Woken).is_err() {
                    return false;
                }
            }
            let Ok(client) = embedded.node(profile) else {
                return false;
            };
            let limit = Duration::from_millis(u64::from(timeout_ms));
            let (done, rx) = tokio::sync::oneshot::channel();
            phone.handle().spawn(async move {
                let caught_up = tokio::time::timeout(limit, async {
                    let Ok(mut stream) = client.sessions().subscribe(&agent, 1).await else {
                        return false;
                    };
                    while let Some(item) = stream.next().await {
                        if let Ok(event) = item
                            && matches!(event.of, Some(wire::session_event::Of::CaughtUp(_)))
                        {
                            return true;
                        }
                    }
                    false
                })
                .await
                .unwrap_or(false);
                let _ = done.send(caught_up);
            });
            rx.blocking_recv().unwrap_or(false)
        }

        /// Everything the phone's own browser finds on the local network, the
        /// whole set each time it changes: only the system may browse there.
        pub fn discovered(&self, found: Vec<Found>) {
            let phone = self.phone.lock().unwrap_or_else(|p| p.into_inner()).clone();
            if let Some(phone) = phone {
                let _entered = phone.handle().enter();
                phone.embedded().discovered(found);
            }
        }

        /// What became of the file asked for as `source`. Its bytes are hashed
        /// here, so call it off the main thread.
        pub fn file_read(&self, source: u64, read: FileRead) {
            self.runner.file_read(source, read.into());
        }

        /// What is kept under a name the app asked after, if anything is.
        pub fn kept(&self, name: String, bytes: Option<Vec<u8>>) {
            self.runner.kept(name, bytes);
        }

        /// A picture's or an attachment's bytes, once they are here.
        pub fn blob(&self, hash: ByteKey) -> Option<Vec<u8>> {
            let bytes = self.runner.with(|core| core.blob(&hash))?;
            Some(bytes.to_vec())
        }

        /// What was read of a file a screen names by `content`.
        pub fn file(&self, content: ByteKey) -> Option<Arc<ReadFile>> {
            let file = self.runner.with(|core| core.file(&content))?;
            Some(Arc::new(ReadFile(file)))
        }

        /// Lets every call go, ends the core thread's wait and stops stepping
        /// the installation.
        pub fn stop(&self) {
            self.runner.stop();
            self.latch.set();
            let cores = self.cores.lock().unwrap_or_else(|p| p.into_inner()).take();
            if let Some(cores) = cores {
                let _ = cores.join();
            }
            let phone = self.phone.lock().unwrap_or_else(|p| p.into_inner()).take();
            if let Some(phone) = phone {
                phone.stop();
            }
        }
    }
}

#[cfg(unix)]
pub use phone::{PhoneApp, phone_start};
