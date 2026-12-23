//! Starting again as a newer amux: the platform says one is in place of
//! this one, and the app restarts into it once nobody is using it and
//! nothing is half written.

use ui_state::FleetState;

use crate::kit::{Cx, Ms};
use crate::{Act, Offer};

/// How long untouched before it restarts by itself.
pub const IDLE_MS: Ms = 10 * 60 * 1000;

/// What a person does to it.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum UpdatesAct {
    Restart,
}

/// A newer amux than this app is.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct UpdateView {
    pub version: String,
    /// Hidden where only the person can start the app again.
    pub restart: Offer,
}

#[derive(Debug)]
pub struct Updates {
    /// How long untouched before it restarts by itself.
    idle: Ms,
    /// It is a terminal's: it may restart in front of the person, and is
    /// updated with the amux that runs.
    terminal: bool,
    /// When it last restarted by itself: an app that is still here waits its
    /// whole turn again.
    tried: Ms,
    /// A restart decided on, and whether it is a quiet one.
    due: Option<bool>,
}

impl Default for Updates {
    fn default() -> Self {
        Self::new(IDLE_MS, false)
    }
}

impl Updates {
    pub fn new(idle: Ms, terminal: bool) -> Self {
        Self {
            idle,
            terminal,
            tried: 0,
            due: None,
        }
    }

    pub fn act(&mut self, act: UpdatesAct, cx: &mut Cx<'_>) {
        match act {
            UpdatesAct::Restart => {
                if cx.facts().update.is_some() {
                    self.due = Some(false);
                }
            }
        }
    }

    pub fn settle(&mut self, half_written: bool, cx: &mut Cx<'_>) {
        let facts = cx.facts();
        let seen = facts.active && !facts.locked;
        if facts.update.is_none() || half_written || (seen && !self.terminal) {
            return;
        }
        let (quietly, at) = (!facts.active, facts.touched.max(self.tried) + self.idle);
        if cx.now < at {
            cx.wake(at);
            return;
        }
        self.tried = cx.now;
        self.due = Some(quietly);
    }

    /// The restart decided on, once: the app restarts once it has kept what
    /// it is to come back to.
    pub fn due(&mut self) -> Option<bool> {
        self.due.take()
    }

    /// `fleet` is the profile's in front, whose own device says which amux
    /// runs on it.
    pub fn view(
        &self,
        about: &crate::kit::HostFacts,
        fleet: Option<&FleetState>,
    ) -> Option<UpdateView> {
        if let Some(version) = about.update.clone() {
            return Some(UpdateView {
                version,
                restart: Offer::Ready(Act::Updates(UpdatesAct::Restart)),
            });
        }
        // Any other app is updated apart from the amux that runs, so starting
        // it again would bring back the very same one.
        if !self.terminal {
            return None;
        }
        let running = fleet?.here()?.version()?;
        let other = !running.is_empty() && !about.version.is_empty() && running != about.version;
        other.then(|| UpdateView {
            version: running.to_owned(),
            restart: Offer::Hidden,
        })
    }
}
