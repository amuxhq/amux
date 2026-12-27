//! An app of a person's, running over the installation of one of a net's
//! devices as it does over a device's own.

use std::sync::Arc;

use app_core::kit::{App, ChatId, Effect, Handed};
use app_driver::{Changes, Driver, Runner, Wake, Woken};
use client::{Installation, Surface, SystemClock};
use net_harness::Net;
use ui_state::AgentKey;

pub(crate) struct Running<A: App>
where
    A::Screen: Handed,
{
    pub(crate) profile: Vec<u8>,
    pub(crate) runner: Arc<Runner<A>>,
    core: std::thread::JoinHandle<()>,
}

impl<A> Running<A>
where
    A: App + Send + 'static,
    A::Intent: Send + 'static,
    A::Screen: Handed + Send + Sync,
    <A::Screen as Handed>::Change: Send,
{
    /// Opens it on `host`, its driver finished by `with`.
    pub(crate) async fn open(
        net: &Net,
        host: &str,
        config: A::Config,
        with: impl FnOnce(Driver<A::Intent>) -> Driver<A::Intent>,
    ) -> Self {
        let info = net.host(host).unwrap();
        let installation = Installation::connect(&info.front_door, Surface::Ios);
        let driver = Driver::new(
            installation.await.unwrap(),
            tokio::runtime::Handle::current(),
            Arc::new(SystemClock),
            Wake::new(),
        );
        // Another for each, since what an app sends is named by it.
        let seed = std::array::from_fn(|at| uuid::Uuid::new_v4().as_bytes()[at % 16]);
        let runner = Arc::new(Runner::<A>::start(seed, config, with(driver)));
        let steps = runner.clone();
        let core = std::thread::spawn(move || {
            while steps.wait_wake(-1) != Woken::Stopped {
                steps.pump();
            }
        });
        Self {
            profile: info.profile.as_bytes().to_vec(),
            runner,
            core,
        }
    }

    pub(crate) fn chat(&self, agent: &AgentKey) -> ChatId {
        ChatId {
            profile: self.profile.clone(),
            agent: agent.clone(),
        }
    }

    /// Nothing is kept on the platform of a test.
    fn hears(&self, changes: Changes<<A::Screen as Handed>::Change>) {
        for effect in changes.effects {
            if let Effect::ReadKept { name } = effect {
                self.runner.kept(name, None);
            }
        }
    }

    pub(crate) fn does(&self, intent: impl Into<A::Intent>) {
        self.hears(self.runner.send(intent.into()));
    }

    /// What it shows now.
    pub(crate) fn screen(&self) -> Option<Arc<A::Screen>> {
        self.hears(self.runner.take());
        self.runner.shown()
    }

    pub(crate) fn ends(self) {
        self.runner.stop();
        self.core.join().unwrap();
    }
}
