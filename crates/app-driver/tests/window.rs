//! The desktop app's core over a real daemon, run on two threads as an app
//! with its own copy of the screen runs it: the test's own thread is the
//! main thread, and another waits for the daemon and steps what it says.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::thread::JoinHandle;

use app_core::kit::{Effect, Handed as _};
use app_core::{ChatPane, Offer, ScreenMoved};
use app_desk::{DeskConfig, DeskCore, DeskFrame, DeskIntent, DeskPart, DeskScreen};
use app_driver::{Changes, Driver, Runner, Wake, Woken};
use client::{Installation, Surface, SystemClock};
use net_harness::PATIENCE;
use tokio::runtime::Runtime;

pub struct Window {
    pub app: Arc<Runner<DeskCore>>,
    pub copy: Option<DeskScreen>,
    pub effects: Vec<Effect>,
    kept: HashMap<String, Option<Vec<u8>>>,
    /// Says there is something to take.
    moved: Receiver<()>,
    core: Option<JoinHandle<()>>,
}

impl Window {
    /// Over the daemon answering at `door`, its calls made on `tokio`.
    pub fn open(tokio: &Runtime, door: &Path) -> Self {
        let installation = tokio
            .block_on(Installation::connect(door, Surface::Mac))
            .unwrap();
        let driver = Driver::new(
            installation,
            tokio.handle().clone(),
            Arc::new(SystemClock),
            Wake::new(),
        );
        let app = Arc::new(Runner::start([7; 32], DeskConfig::default(), driver));
        let (say, moved) = channel();
        let stepped = app.clone();
        let core = std::thread::spawn(move || {
            while stepped.wait_wake(-1) != Woken::Stopped {
                if stepped.pump() && say.send(()).is_err() {
                    return;
                }
            }
        });
        let mut window = Self {
            app,
            copy: None,
            effects: Vec::new(),
            kept: HashMap::new(),
            moved,
            core: Some(core),
        };
        window.apply(window.app.take());
        window
    }

    /// What the app keeps on this device is kept as the platform would, and
    /// the rest is for the test to look at.
    pub fn apply(&mut self, changes: Changes<ScreenMoved<DeskFrame, DeskPart>>) {
        self.copy = DeskScreen::apply(self.copy.take(), changes.screen);
        for effect in changes.effects {
            match effect {
                Effect::Keep { name, bytes } => {
                    self.kept.insert(name, bytes);
                }
                Effect::ReadKept { name } => {
                    let bytes = self.kept.get(&name).cloned().flatten();
                    self.app.kept(name, bytes);
                }
                effect => self.effects.push(effect),
            }
        }
    }

    pub fn send(&mut self, intent: impl Into<DeskIntent>) {
        self.apply(self.app.send(intent.into()));
    }

    pub fn press(&mut self, offer: &Offer) {
        let act = offer
            .ready()
            .unwrap_or_else(|| panic!("expected ready offer, got {offer:?}"))
            .clone();
        self.send(act);
    }

    pub fn screen(&self) -> &DeskScreen {
        self.copy.as_ref().expect("screen has been taken")
    }

    pub fn pane(&self) -> Option<&ChatPane> {
        let screen = self.copy.as_ref()?;
        screen.chats.get(screen.frame.chat.as_ref()?)
    }

    pub fn until_screen(&mut self, what: &str, shows: impl Fn(&DeskScreen) -> bool) {
        while !self.copy.as_ref().is_some_and(&shows) {
            self.hear(what);
        }
    }

    pub fn until_pane(&mut self, what: &str, shows: impl Fn(&ChatPane) -> bool) {
        while !self.pane().is_some_and(&shows) {
            self.hear(what);
        }
    }

    fn hear(&mut self, what: &str) {
        let said = self.moved.recv_timeout(PATIENCE);
        assert!(
            said.is_ok(),
            "timed out waiting for {what}: {:?}",
            self.copy
        );
        self.apply(self.app.take());
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        self.app.stop();
        if let Some(core) = self.core.take() {
            let _ = core.join();
        }
    }
}
