//! Everything a person does that means the same in every app, addressed to
//! what it is done to. An app adds its own ways of getting about.

use ui_state::Waiting;
use wire::ByteKey;

use crate::accounts::AccountsAct;
use crate::asks::AsksAct;
use crate::card::CardAct;
use crate::composer::ComposerAct;
use crate::crashes::CrashesAct;
use crate::devices::DevicesAct;
use crate::feed::FeedAct;
use crate::files::FilesAct;
use crate::fleet::FleetAct;
use crate::kit::{self, ChatId, Words};
use crate::message::MessageAct;
use crate::new_agent::{FoldersAct, NewAgentAct};
use crate::previews::PreviewsAct;
use crate::review::ReviewAct;
use crate::settings::SettingsAct;
use crate::setup::SetupAct;
use crate::terminals::TerminalsAct;
use crate::usage::UsageAct;

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum Act {
    // In one chat.
    Composer(ChatId, ComposerAct),
    Feed(ChatId, FeedAct),
    Asks(ChatId, AsksAct),
    Card(ChatId, CardAct),
    Review(ChatId, ReviewAct),
    Files(ChatId, FilesAct),
    Terminals(ChatId, TerminalsAct),
    Previews(ChatId, PreviewsAct),
    // In one profile, by its id.
    Fleet(ByteKey, FleetAct),
    NewAgent(ByteKey, NewAgentAct),
    Devices(ByteKey, DevicesAct),
    Setup(ByteKey, SetupAct),
    Usage(ByteKey, UsageAct),
    // Above them.
    Accounts(AccountsAct),
    Settings(SettingsAct),
    Crashes(CrashesAct),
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
    // Starting an agent.
    NoDevice,
    /// The device cannot be reached just now.
    OutOfReach,
    NoFolder,
    /// The device has not said which agents it runs.
    NoAgent,
    BadName,
    /// The agent takes no images, and the message has one.
    NoImages,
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
    /// In one profile, by its id: the first message to an agent being set
    /// up, its name, and what a folder for it is looked for by.
    NewAgent(ByteKey),
    NewAgentName(ByteKey),
    NewAgentFolder(ByteKey),
}

impl FieldId {
    /// What the native field says after each edit.
    pub fn typed(&self, words: Words, rev: u64) -> Act {
        match self {
            FieldId::Message(chat) => {
                let typed = MessageAct::Typed { words, rev };
                Act::Composer(chat.clone(), ComposerAct::Write(typed))
            }
            FieldId::NewAgent(profile) => {
                let typed = MessageAct::Typed { words, rev };
                Act::NewAgent(profile.clone(), NewAgentAct::Write(typed))
            }
            FieldId::NewAgentName(profile) => {
                Act::NewAgent(profile.clone(), NewAgentAct::Name { words, rev })
            }
            FieldId::NewAgentFolder(profile) => {
                let typed = FoldersAct::Typed { words, rev };
                Act::NewAgent(profile.clone(), NewAgentAct::Folders(typed))
            }
        }
    }
}

pub type Offer = kit::Offer<Act, Why>;
pub type Control = kit::Control<Act, Why>;
