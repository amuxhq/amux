//! Setup's one line drawing: a computer with an agent at work on its screen,
//! and the phone that comes to it.

use app_core::setup::{SetupPairingWay, SetupScreen, SetupStepView};
use gui::el::{El, column};

use crate::Do;

/// A moment of the run, as the drawing shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scene {
    Welcome,
    Pair,
    PairHelp,
    Paired,
    SignIn,
    PairAccount,
    Repositories,
}

impl Scene {
    pub fn of(step: &SetupStepView) -> Self {
        match &step.screen {
            SetupScreen::Welcome(_) => Self::Welcome,
            SetupScreen::PairPhone(pairing) => match (&step.paired, &pairing.ask, &pairing.way) {
                (Some(_), ..) => Self::Paired,
                (None, Some(_), _) => Self::Pair,
                (None, None, SetupPairingWay::ThroughAccount { .. }) => Self::PairAccount,
                _ if pairing.way_round => Self::PairHelp,
                _ => Self::Pair,
            },
            SetupScreen::KeepReachable(_) => Self::Paired,
            SetupScreen::SignIn(_) => Self::SignIn,
            SetupScreen::Repositories(_) => Self::Repositories,
        }
    }
}

pub fn drawing(scene: Scene) -> El<Do> {
    let _ = scene;
    column([]).grow_down()
}
