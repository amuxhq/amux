//! Starting an agent: its first message, where it runs, which agent it is
//! and with what settings.
//!
//! - There is one page a profile, and what is written on it stays until it
//!   has gone to an agent: while another page, chat or profile is in front,
//!   and when the app is closed. Its choices stay for as long as its words
//!   do; a page left with nothing written is fresh the next time.
//! - An agent is started once. The app names it, so its chat opens and takes
//!   messages from the press, and a start whose answer was lost is looked
//!   for by that name.
//! - A start that came to nothing brings everything written for it back to
//!   the page, with why. Where other words are being written there, it waits
//!   behind them.
//! - What is started is what the page showed when it was pressed.
//!
//! `rules` is the page, `place` where it runs and what it starts from,
//! `repositories` what a sandbox is of, `needs` what it has to have first, `starts` the agents on their way, `folders` the
//! chooser of a folder, `offers` what each agent can be started with, `keep`
//! what outlives the app, and `view` what is shown.

mod folders;
mod keep;
mod needs;
mod offers;
mod place;
mod repositories;
mod rules;
mod starts;
mod view;

use std::collections::{BTreeMap, VecDeque};

use folders::{Choosing, FolderChange};
pub use folders::{
    FolderGroup, FolderGroupOf, FolderPlace, FoldersAct, FoldersView, PlaceRow, TakeFolder,
};
use keep::Keeping;
use needs::Looked;
pub use needs::{Need, NeedOf, NeedState, NeedsCard, NeedsFiles};
pub use offers::Offered;
use offers::Offers;
use place::Points;
pub use place::{
    NewSandboxView, PlaceChoice, PlaceMark, RunsIn, SandboxPlace, SandboxPlaces, StartFromView,
    StartPoint, StartRow, clones, runs_in_sandboxes,
};
use repositories::ChoosingRepository;
pub use repositories::{RepositoriesView, RepositoryChoice};
use starts::Start;
pub use starts::UnsureStart;
use ui_state::AgentKey;
pub use view::{AgentChoice, ChosenFolder, DeviceChoice, NewAgentView};
use wire::ByteKey;

use crate::NewAgentChoices;
use crate::kit::{ChatId, Edit, Failure, Field, NotSent};
use crate::message::{Message, MessageAct, NotAttached};
use crate::sandboxes::files::{RepositoryFiles, Turned};
use crate::sandboxes::personal::Importing;
pub use crate::{FolderChoice, NewAgentPick};

/// What differs between apps in how an agent is started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manner {
    /// Nothing starts until something is written: a stray Return is easy
    /// where there is a keyboard, and a button on a phone is pressed on
    /// purpose.
    pub needs_words: bool,
    /// What is written on the page is sent to the agent as it starts. An app
    /// whose page has no message has the person write to the agent in its
    /// chat: words the page holds there wait in the chat's message box,
    /// unsent.
    pub first_message: bool,
    /// The agent to start with is the one most recently at work, rather
    /// than always the first its device offers.
    pub last_at_work: bool,
    /// The folder the app itself was started in, for an app that is started
    /// in one.
    pub folder: Option<String>,
}

impl Default for Manner {
    fn default() -> Self {
        Self {
            needs_words: true,
            first_message: true,
            last_at_work: true,
            folder: None,
        }
    }
}

/// What a person does on the page, or to an agent they are starting.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum NewAgentAct {
    Write(MessageAct),
    Name(Edit),
    /// Starts it on this device, with a folder of that device.
    OnDevice(ByteKey),
    /// Starts it in this folder: one asked for elsewhere in the app, or
    /// dropped on the page. Whether it is in a repository may not be known.
    InFolder {
        device: ByteKey,
        path: String,
        in_repository: Option<bool>,
    },
    Folders(FoldersAct),
    /// Which agent, by its id.
    Agent(String),
    /// A setting, of the agent it was offered for.
    Pick {
        agent: String,
        pick: NewAgentPick,
    },
    /// In the folder, a new worktree of it, or a sandbox.
    RunIn(RunsIn),
    /// In a sandbox on something that isn't connected yet: shows what there is.
    RunElsewhere,
    StartFrom(StartPoint),
    /// Opens the menu of branches and pull requests, or closes it.
    ChoosingFrom(bool),
    StartFromTyped(Edit),
    /// Its code was written outside, and may run beside the person's
    /// sign-ins.
    AllowOutside(u32),
    /// The repository a sandbox is of, by its address.
    Repository(String),
    /// Opens the list of repositories, or closes it.
    ChoosingRepository(bool),
    RepositoryTyped(Edit),
    /// In a sandbox on this, by the provider's id.
    RunOn(ByteKey),
    /// Copies the person's instructions and skills with the first sandbox, or
    /// leaves them out.
    TakePersonal(bool),
    /// Whether the repository's sandboxes get this file.
    TurnFile {
        path: String,
        on: bool,
    },
    /// Shows the files Git does not have again.
    LookAtFiles,
    /// Files of its checkout picked by hand, wherever each is on this device.
    AddFiles(Vec<String>),
    /// Opens the list of agents and their settings to pick from, or closes
    /// it.
    Picking(bool),
    /// Another agent like this one: its device, folder, agent and settings.
    Like(AgentKey),
    /// Starts what the page shows, which the offer names.
    Start(Target),
    PutAwayNotices,
    /// Asks again for an agent nobody knows was started, as the same one.
    TryAgain(AgentKey),
    /// Gives up waiting to know, and takes what was written back.
    TakeBack(AgentKey),
}

/// What a press starts.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Target {
    pub place: RunsIn,
    /// The device; what a sandbox runs on, by its provider's id.
    pub on: ByteKey,
    /// The folder; the address of a sandbox's repository.
    pub of: String,
    pub from: StartPoint,
    pub agent: String,
}

/// What happened here that the rest of the app follows.
#[derive(Clone, Debug, PartialEq)]
pub enum NewAgentNews {
    /// The chat of an agent being started is there.
    Started(ChatId),
    NotMade(NotMade),
}

/// An agent that was not started.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct NotMade {
    /// Its chat, which is gone.
    pub chat: ChatId,
    /// How its first message begins.
    pub begins: String,
    pub why: WhyNot,
    /// What was written is on the page. It waits behind what is being
    /// written there otherwise.
    pub on_page: bool,
}

/// Why something asked of a device did not happen. Each client words it.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum WhyNot {
    /// In the device's own words.
    Refused(String),
    /// The device could not be reached, with the node's words for why when
    /// it has any.
    OutOfReach(Option<String>),
    /// The connection broke, and the device has heard nothing of it.
    Lost,
    /// The connection broke, and it may have happened.
    NotKnown,
}

impl From<&Failure> for WhyNot {
    fn from(failure: &Failure) -> Self {
        match failure {
            Failure::NotSent(NotSent::Unreachable) => Self::OutOfReach(None),
            Failure::NotSent(NotSent::Lapsed(words) | NotSent::Revoked(words)) => {
                Self::OutOfReach(Some(words.clone()))
            }
            Failure::Refused(error) => Self::Refused(error.message.clone()),
            Failure::Unsure(_) => Self::NotKnown,
        }
    }
}

#[derive(Debug, Default)]
pub struct NewAgent {
    page: Page,
    shown: bool,
    /// Oldest first.
    starts: Vec<Start>,
    /// Starts that came to nothing while the page held other words, oldest
    /// first, each as a page of its own.
    returned: VecDeque<Page>,
    /// Where the last agent was started and what it was: the next page
    /// begins there.
    last: Option<Place>,
    offers: Offers,
    points: Points,
    /// The files Git does not have of a repository that has had no sandbox.
    files: Option<RepositoryFiles>,
    /// What this computer has of the person's instructions and skills, before
    /// their first sandbox.
    personal: Option<Importing>,
    looked: Looked,
    choosing_from: bool,
    /// What a branch or a pull request is looked for by.
    searching: Field,
    choosing_repository: Option<ChoosingRepository>,
    choosing: Option<Choosing>,
    /// Folders being kept or taken off a device's list.
    changes: Vec<FolderChange>,
    /// Why the last of those was not done.
    not_changed: Option<WhyNot>,
    keeping: Keeping,
}

impl NewAgent {
    /// Bytes of an attachment currently held in the new-agent draft, an
    /// in-flight start, or a returned draft, by hash.
    pub fn blob(&self, hash: &[u8]) -> Option<std::sync::Arc<[u8]>> {
        self.page
            .message
            .blob(hash)
            .or_else(|| self.starts.iter().find_map(|s| s.page.message.blob(hash)))
            .or_else(|| self.returned.iter().find_map(|p| p.message.blob(hash)))
    }
}

/// What the next page keeps of this one.
#[derive(Clone, Debug)]
struct Place {
    device: Device,
    folder: Option<Folder>,
    agent: Option<Agent>,
    place: RunsIn,
    repository: Option<String>,
}

/// What is asked for.
#[derive(Debug, Default)]
struct Page {
    message: Message,
    name: Field,
    device: Device,
    folder: Option<Folder>,
    agent: Option<Agent>,
    /// The agent the person picked, by name, that its device stopped
    /// offering.
    gave_way: Option<String>,
    /// What was picked of its settings. The rest is the device's to say.
    chosen: NewAgentChoices,
    /// The model, effort and permission that came with another agent's
    /// settings: nobody picked them, so no later agent starts on them.
    copied: (Option<String>, Option<String>, Option<String>),
    place: RunsIn,
    from: StartPoint,
    /// The repository picked for a sandbox, by its address.
    repository: Option<String>,
    /// What a sandbox was picked to run on.
    provider: Option<Vec<u8>>,
    /// The pull request from outside the person said may be used.
    allowed: Option<u32>,
    /// What the person changed of the files picked for a repository's first
    /// sandbox, by its address.
    turned: BTreeMap<String, Turned>,
    /// Their instructions and skills are not copied with their first sandbox.
    leaves_personal: bool,
    /// The list of agents and their settings is open.
    picking: bool,
    unattached: Option<NotAttached>,
    /// Why this page is back.
    why: Option<WhyNot>,
    /// What was asked for, when it may have been done after all. Asked
    /// again just so, it is the same agent.
    again: Option<Request>,
}

/// What was asked for: an agent of a device, or a sandbox of this one.
#[derive(Clone, Debug, PartialEq)]
enum Request {
    Agent(Box<wire::CreateAgentRequest>),
    Task(Box<wire::StartTaskRequest>),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum Device {
    /// None yet: the first that suits is taken.
    #[default]
    Any,
    On(Vec<u8>),
    /// The one chosen is no longer paired. The person says which instead.
    Gone,
}

impl Device {
    fn id(&self) -> Option<&Vec<u8>> {
        match self {
            Device::On(id) => Some(id),
            Device::Any | Device::Gone => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Folder {
    path: String,
    /// What whoever chose it said. Otherwise its device's list says.
    in_repository: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Agent {
    id: String,
    /// As its device last named it.
    name: String,
    picked: bool,
}

impl NewAgent {
    /// Whether this app is starting the agent, or does not know that it did.
    pub fn is_starting(&self, agent: &AgentKey) -> bool {
        self.starts.iter().any(|start| start.agent == *agent)
    }

    /// Something is written on the page.
    pub fn half_written(&self) -> bool {
        !self.page.message.is_blank()
    }

    /// How the message waiting on the page begins, for the list of agents.
    pub fn begins(&self) -> Option<String> {
        let message = &self.page.message;
        (!message.is_blank()).then(|| message.begins())
    }
}
