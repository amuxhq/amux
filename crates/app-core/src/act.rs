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
use crate::new_agent::NewAgentAct;
use crate::previews::PreviewsAct;
use crate::review::ReviewAct;
use crate::settings::SettingsAct;
use crate::setup::SetupAct;
use crate::terminals::TerminalsAct;
use crate::updates::UpdatesAct;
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
    Updates(UpdatesAct),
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
    /// No device in reach is signed in to the account.
    NoDeviceSignedIn,
    /// Nightly builds need it on.
    NightlyNeedsIt,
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
    /// What other devices call this one.
    DeviceName,
    /// The folder of a repository to add.
    NewRepository,
}

impl FieldId {
    /// What the native field says after each edit.
    pub fn typed(&self, words: Words, rev: u64) -> Act {
        match self {
            FieldId::Message(chat) => {
                let typed = MessageAct::Typed { words, rev };
                Act::Composer(chat.clone(), ComposerAct::Write(typed))
            }
            FieldId::DeviceName => Act::Settings(SettingsAct::NameTyped { words, rev }),
            FieldId::NewRepository => Act::Settings(SettingsAct::RepositoryTyped { words, rev }),
        }
    }
}

pub type Offer = kit::Offer<Act, Why>;
pub type Control = kit::Control<Act, Why>;
