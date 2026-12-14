//! Everything a person does that means the same in every app, addressed to
//! what it is done to. An app adds its own ways of getting about.

use ui_state::Waiting;

use crate::composer::ComposerAct;
use crate::feed::FeedAct;
use crate::kit::{self, ChatId, Words};
use crate::message::MessageAct;

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum Act {
    Composer(ChatId, ComposerAct),
    Feed(ChatId, FeedAct),
}

/// Why something on screen cannot be done just now. Each client words it.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Why {
    NothingWritten,
    StillAttaching,
    /// The chat is not current, so nothing can be sent from it.
    NotCurrent(Waiting),
    /// The agent is being started.
    Starting,
    /// What was asked for before is still on its way.
    Working,
    Gone(Gone),
}

/// Why a chat can no longer be served.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Gone {
    /// Its agent was deleted.
    Deleted,
    /// Its device is no longer linked to this one.
    Unlinked,
}

/// A text field on screen, by what is written in it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, uniffi::Enum)]
pub enum FieldId {
    /// The message to a chat's agent.
    Message(ChatId),
}

impl FieldId {
    /// What the native field says after each edit.
    pub fn typed(&self, words: Words, rev: u64) -> Act {
        match self {
            FieldId::Message(chat) => {
                let typed = MessageAct::Typed { words, rev };
                Act::Composer(chat.clone(), ComposerAct::Write(typed))
            }
        }
    }
}

pub type Offer = kit::Offer<Act, Why>;
pub type Control = kit::Control<Act, Why>;
