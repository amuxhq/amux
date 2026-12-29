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
use crate::kit::{self, ChatId, Edit, Failure, Given, NotSent, Words};
use crate::message::MessageAct;
use crate::network::NetworkAct;
use crate::new_agent::{FoldersAct, NewAgentAct};
use crate::notifications::NotificationsAct;
use crate::previews::PreviewsAct;
use crate::reports::ReportsAct;
use crate::review::ReviewAct;
use crate::sandboxes::SandboxesAct;
use crate::secrets::{SecretLine, SecretsAct};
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
    Sandboxes(ByteKey, SandboxesAct),
    /// In one profile, by its id.
    Secrets(ByteKey, SecretsAct),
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
    /// Several saved keys fit, and the person has not said which.
    NoKeyChosen,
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
    /// No device has made anything to lock a secret with yet, and this one
    /// can't.
    NoVault,
    /// No provider or server is connected for sandboxes to run on.
    NoProvider,
    /// The repository a sandbox is to be of is not chosen, or has no remote
    /// to clone it from.
    NoRepository,
    /// The branch is only on this device, and a sandbox clones what was
    /// pushed.
    NotPushed,
    /// The repository has no branch of that name.
    NoSuchBranch,
    /// What goes with a first sandbox is still being looked for.
    StillLooking,
    /// The provider cannot start one just now, as said beside it.
    ProviderInTrouble,
    /// The computer sandboxes run on is still being set up for them.
    GettingReady,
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
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, uniffi::Enum)]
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
    /// The new name of one of the terminals beside a chat.
    TerminalName(ChatId),
    /// A comment on an agent's changes.
    ReviewComment(ChatId),
    /// Where one of the web pages beside a chat, by its id, is to go.
    Address(ChatId, u64),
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
    /// In one profile, by its id: a provider's key, which is not shown, and
    /// what a sign-in's page gave to bring back.
    SandboxKey(ByteKey),
    SandboxCode(ByteKey),
    /// In one profile, by its id: the path of a file to share with a
    /// repository's sandboxes.
    SandboxFile(ByteKey),
    /// In one profile, by its id: a text amux keeps for sandboxes, of many
    /// lines.
    SandboxText(ByteKey),
    /// In one profile, by its id: what every agent in a sandbox is told, on
    /// the page about it.
    SandboxInstructions(ByteKey),
    /// In one profile, by its id: one line of a secret as it is written.
    Secret(ByteKey, SecretLine),
    /// In one profile, by its id: what a branch or a pull request to start
    /// from is looked for by.
    StartFrom(ByteKey),
    /// In one profile, by its id: what a repository for a sandbox is looked
    /// for by.
    FindRepository(ByteKey),
    /// The computer's name, on the first step of setting up in one profile.
    SetupName(ByteKey),
    /// On the ask this names, which a chat's agent has open.
    Ask(ChatId, String, AskField),
}

/// What a client's field says as the person edits it.
#[uniffi::export]
pub fn field_typed(field: FieldId, edit: Edit) -> Act {
    field.typed(edit)
}

/// The edit that made what a client's field holds into `now`, for one that
/// sees only its text before and after. `held` is what the field last sent or
/// took, under the count it last took.
#[uniffi::export]
pub fn edit_between(held: Given, now: Words) -> Edit {
    held.edit(&now)
}

impl FieldId {
    /// What its field says as the person edits it.
    pub fn typed(&self, edit: Edit) -> Act {
        match self {
            FieldId::Message(chat) => {
                let typed = MessageAct::Typed(edit);
                Act::Composer(chat.clone(), ComposerAct::Write(typed))
            }
            FieldId::DeviceName => Act::Settings(SettingsAct::NameTyped(edit)),
            FieldId::NewRepository => Act::Settings(SettingsAct::RepositoryTyped(edit)),
            FieldId::AccountEmail => Act::Accounts(AccountsAct::EmailTyped(edit)),
            FieldId::SshReply(profile) => {
                Act::Devices(profile.clone(), DevicesAct::ReplyTyped(edit))
            }
            FieldId::SshTarget(profile) => {
                Act::Devices(profile.clone(), DevicesAct::TargetTyped(edit))
            }
            FieldId::SshConnectsAs(profile) => {
                Act::Devices(profile.clone(), DevicesAct::ConnectsAsTyped(edit))
            }
            FieldId::SshName(profile) => {
                Act::Devices(profile.clone(), DevicesAct::AddNameTyped(edit))
            }
            FieldId::SandboxKey(profile) => {
                Act::Sandboxes(profile.clone(), SandboxesAct::KeyTyped(edit))
            }
            FieldId::SandboxCode(profile) => {
                Act::Sandboxes(profile.clone(), SandboxesAct::AnswerTyped(edit))
            }
            FieldId::SandboxFile(profile) => {
                Act::Sandboxes(profile.clone(), SandboxesAct::FileTyped(edit))
            }
            FieldId::SandboxText(profile) => {
                Act::Sandboxes(profile.clone(), SandboxesAct::TextTyped(edit))
            }
            FieldId::SandboxInstructions(profile) => {
                Act::Sandboxes(profile.clone(), SandboxesAct::InstructionsTyped(edit))
            }
            FieldId::Secret(profile, line) => {
                let line = *line;
                Act::Secrets(profile.clone(), SecretsAct::Typed { line, edit })
            }
            FieldId::StartFrom(profile) => {
                Act::NewAgent(profile.clone(), NewAgentAct::StartFromTyped(edit))
            }
            FieldId::FindRepository(profile) => {
                Act::NewAgent(profile.clone(), NewAgentAct::RepositoryTyped(edit))
            }
            FieldId::SetupName(profile) => Act::Setup(profile.clone(), SetupAct::NameTyped(edit)),
            FieldId::ReportNote => Act::Reports(ReportsAct::NoteTyped(edit)),
            FieldId::ReportMark(mark) => Act::Reports(ReportsAct::MarkTyped { mark: *mark, edit }),
            FieldId::NewAgent(profile) => {
                let typed = MessageAct::Typed(edit);
                Act::NewAgent(profile.clone(), NewAgentAct::Write(typed))
            }
            FieldId::NewAgentName(profile) => {
                Act::NewAgent(profile.clone(), NewAgentAct::Name(edit))
            }
            FieldId::NewAgentFolder(profile) => {
                let typed = FoldersAct::Typed(edit);
                Act::NewAgent(profile.clone(), NewAgentAct::Folders(typed))
            }
            FieldId::AgentSearch(profile) => Act::Fleet(profile.clone(), FleetAct::Search(edit)),
            FieldId::AgentName(agent) => {
                let profile = ByteKey(agent.profile.clone());
                Act::Fleet(profile, FleetAct::Name(edit))
            }
            FieldId::Address(chat, page) => {
                Act::Previews(chat.clone(), PreviewsAct::Type { page: *page, edit })
            }
            FieldId::TerminalName(chat) => Act::Terminals(chat.clone(), TerminalsAct::Name(edit)),
            FieldId::ReviewComment(chat) => Act::Review(chat.clone(), ReviewAct::Typed(edit)),
            FieldId::ReviewSearch(chat) => Act::Review(chat.clone(), ReviewAct::Search(edit)),
            FieldId::FindFiles(of, at) => {
                let typed = FindAct::Typed(edit);
                Act::Files(of.clone(), FilesAct::Find(at.clone(), typed))
            }
            FieldId::FileSearch(of, id) => {
                let typed = FileAct::Find(FileFind::Typed(edit));
                Act::Files(of.clone(), FilesAct::File(*id, typed))
            }
            FieldId::Ask(chat, ask, field) => Act::Asks(
                chat.clone(),
                AsksAct::Typed {
                    ask: ask.clone(),
                    field: *field,
                    edit,
                },
            ),
        }
    }
}

pub type Offer = kit::Offer<Act, Why>;
pub type Control = kit::Control<Act, Why>;
