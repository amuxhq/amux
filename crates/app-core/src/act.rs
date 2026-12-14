//! Everything a person does that means the same in every app, addressed to
//! what it is done to. An app adds its own ways of getting about.

use ui_state::Waiting;

use crate::composer::ComposerAct;
use crate::kit::{self, ChatId};

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Composer(ChatId, ComposerAct),
}

/// Why something on screen cannot be done just now. Each client words it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    NothingWritten,
    StillAttaching,
    /// The chat is not current, so nothing can be sent from it.
    NotCurrent(Waiting),
    /// The agent is being started.
    Starting,
    /// What was asked for before is still on its way.
    Working,
}

pub type Offer = kit::Offer<Act, Why>;
pub type Control = kit::Control<Act, Why>;
