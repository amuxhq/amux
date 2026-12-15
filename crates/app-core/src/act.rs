//! Everything a person does that means the same in every app, addressed to
//! what it is done to. An app adds its own ways of getting about.

use ui_state::Waiting;
use wire::{AgentNameProblem, ByteKey};

use crate::accounts::AccountsAct;
use crate::asks::{AskField, AsksAct};
use crate::buying::BuyingAct;
use crate::card::CardAct;
use crate::composer::ComposerAct;
use crate::crashes::CrashesAct;
use crate::devices::DevicesAct;
use crate::feed::FeedAct;
use crate::files::{FileAct, FileFind, FilesAct, FilesOf, FindAct, Finder};
use crate::fleet::FleetAct;
use crate::kit::{self, ChatId, Failure, NotSent, Words};
use crate::message::MessageAct;
use crate::network::NetworkAct;
use crate::new_agent::{FoldersAct, NewAgentAct};
use crate::notifications::NotificationsAct;
use crate::previews::PreviewsAct;
use crate::reports::ReportsAct;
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
    Terminals(ChatId, TerminalsAct),
    Previews(ChatId, PreviewsAct),
    /// In the files of a chat, or of a device.
    Files(FilesOf, FilesAct),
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
    Reports(ReportsAct),
    /// What the phone can see of the network it is on.
    Network(NetworkAct),
    /// Whether the phone may notify the person.
    Notifications(NotificationsAct),
    /// Buying Pro in the phone's own store, for the account in front.
    Buying(BuyingAct),
}

/// Why something on screen cannot be done just now. Each client words it.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Why {
    NothingWritten,
    /// No line is among the rows picked.
    NoLine,
    StillAttaching,
    /// The chat is not current, so nothing can be sent from it.
    NotCurrent(Waiting),
    /// The agent is being started.
    Starting,
    /// What was asked for before is still on its way.
    Working,
    /// What was asked for before may or may not have been done.
    NotConfirmed,
    NothingAnswered,
    /// A form with something missing, or that cannot be right.
    NotFilledIn,
    Gone(Gone),
    /// No device in reach is signed in to the account.
    NoDeviceSignedIn,
    /// Nightly builds need it on.
    NightlyNeedsIt,
    /// amux is not running on this device.
    NotRunning,
    // Starting an agent.
    NoDevice,
    /// The device cannot be reached just now.
    OutOfReach,
    /// The agent's device does not run terminals.
    NoTerminals,
    /// None was chosen to start in; or the agent has none of its own, as a
    /// provider's subagent works in its parent's.
    NoFolder,
    /// The device has not said which agents it runs.
    NoAgent,
    /// The agent takes no images, and the message has one.
    NoImages,
    /// The agent is of a kind this version cannot show.
    NeedsUpdate,
    /// It was started again since it was asked about.
    StartedAgain,
    NotAName(AgentNameProblem),
    /// Nothing can be written to the agent.
    TakesNoMessage,
    /// The window it would act in is shut.
    WindowShut,
    /// Setting up comes first.
    SettingUp,
    /// What it acts on is not in front: no chat, review or tool is.
    NothingInFront,
    /// There is no place before, or after, this one.
    NowhereToGo,
    /// The agent works in no workspace whose device shows its pages.
    NoPreview,
}

/// Why this device's amux did not do what was asked of it.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum NotTaken {
    /// It is not running.
    NotRunning,
    /// It stopped as it was told, and nobody knows whether it did it.
    Lost,
    /// In the words of whoever said no.
    Said(String),
}

impl From<Failure> for NotTaken {
    fn from(why: Failure) -> Self {
        match why {
            Failure::NotSent(NotSent::Unreachable) => Self::NotRunning,
            Failure::Unsure(_) => Self::Lost,
            why => Self::Said(why.to_string()),
        }
    }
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
    /// What went wrong, in a report of a problem.
    ReportNote,
    /// What is wrong with what one mark of it is round.
    ReportMark(u32),
    /// In one profile, by its id: the first message to an agent being set
    /// up, its name, and what a folder for it is looked for by.
    NewAgent(ByteKey),
    NewAgentName(ByteKey),
    NewAgentFolder(ByteKey),
    /// What a profile's list of agents is searched for.
    AgentSearch(ByteKey),
    /// The new name of an agent, in the question that asks for it.
    AgentName(ChatId),
    /// A comment on an agent's changes.
    ReviewComment(ChatId),
    /// What an agent's changes are searched for.
    ReviewSearch(ChatId),
    /// What files are searched for.
    FindFiles(FilesOf, Finder),
    /// What one open file, by its id, is searched for.
    FileSearch(FilesOf, u64),
    /// The email of an account, typed to delete it.
    AccountEmail,
    /// In one profile, by its id: what ssh asked as a machine is added.
    SshReply(ByteKey),
    /// In one profile, by its id: a machine to add typed by hand, and what
    /// ssh is given and the name it is to have once it is chosen.
    SshTarget(ByteKey),
    SshConnectsAs(ByteKey),
    SshName(ByteKey),
    /// The computer's name, on the first step of setting up in one profile.
    SetupName(ByteKey),
    /// On the ask this names, which a chat's agent has open.
    Ask(ChatId, String, AskField),
}

/// What a native field says after each edit: the whole of its words, and
/// the number of the words it was given that the edit was made to.
#[uniffi::export]
pub fn field_typed(field: FieldId, words: Words, rev: u64) -> Act {
    field.typed(words, rev)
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
            FieldId::AccountEmail => Act::Accounts(AccountsAct::EmailTyped { words, rev }),
            FieldId::SshReply(profile) => {
                Act::Devices(profile.clone(), DevicesAct::ReplyTyped { words, rev })
            }
            FieldId::SshTarget(profile) => {
                Act::Devices(profile.clone(), DevicesAct::TargetTyped { words, rev })
            }
            FieldId::SshConnectsAs(profile) => {
                Act::Devices(profile.clone(), DevicesAct::ConnectsAsTyped { words, rev })
            }
            FieldId::SshName(profile) => {
                Act::Devices(profile.clone(), DevicesAct::AddNameTyped { words, rev })
            }
            FieldId::SetupName(profile) => {
                Act::Setup(profile.clone(), SetupAct::NameTyped { words, rev })
            }
            FieldId::ReportNote => Act::Reports(ReportsAct::NoteTyped { words, rev }),
            FieldId::ReportMark(mark) => Act::Reports(ReportsAct::MarkTyped {
                mark: *mark,
                words,
                rev,
            }),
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
            FieldId::AgentSearch(profile) => {
                Act::Fleet(profile.clone(), FleetAct::Search { words, rev })
            }
            FieldId::AgentName(agent) => {
                let profile = ByteKey(agent.profile.clone());
                Act::Fleet(profile, FleetAct::Name { words, rev })
            }
            FieldId::ReviewComment(chat) => {
                Act::Review(chat.clone(), ReviewAct::Typed { words, rev })
            }
            FieldId::ReviewSearch(chat) => {
                Act::Review(chat.clone(), ReviewAct::Search { words, rev })
            }
            FieldId::FindFiles(of, at) => {
                let typed = FindAct::Typed { words, rev };
                Act::Files(of.clone(), FilesAct::Find(at.clone(), typed))
            }
            FieldId::FileSearch(of, id) => {
                let typed = FileAct::Find(FileFind::Typed { words, rev });
                Act::Files(of.clone(), FilesAct::File(*id, typed))
            }
            FieldId::Ask(chat, ask, field) => Act::Asks(
                chat.clone(),
                AsksAct::Typed {
                    ask: ask.clone(),
                    field: *field,
                    words,
                    rev,
                },
            ),
        }
    }
}

pub type Offer = kit::Offer<Act, Why>;
pub type Control = kit::Control<Act, Why>;
