//! Sandboxes: the accounts and computers they run on, the repositories they
//! are of, what they are signed in to, and what there is to do about one.
//!
//! - A sandbox is never listed as a device, and nothing is said of it
//!   sleeping or waking: a call to one wakes it.
//! - What went wrong is said once, where the person can do something about
//!   it, with the button that does it. A sign-in that stopped is one thing
//!   wrong however many chats it is wrong in.
//! - A provider's key and a sign-in's code go straight to the daemon. None
//!   is kept here once it was taken.
//! - Where the daemon runs none, nothing of any of this shows.
//!
//! `words` is every sentence, `rules` what a person does and what comes of
//! it, `connect` and `signing` the two that take several steps, `device` the
//! person's own computers, `files` the
//! files a repository keeps to itself, `text` one of them or another shared
//! text being changed, `personal` what the person tells every agent and their
//! skills, `proposal` the setup an agent
//! proposes for one, `chat` what is said in one sandbox's
//! chat, `view` what is shown, and `once` what a command says.

pub(crate) mod chat;
mod connect;
mod device;
pub(crate) mod files;
pub mod once;
pub(crate) mod personal;
pub(crate) mod proposal;
mod rules;
mod signing;
mod text;
mod view;
pub(crate) mod words;

use std::collections::{BTreeSet, VecDeque};

use connect::Connecting;
use device::Choosing;
pub(crate) use device::{may_yet_say, set_up_on, stay_on};
use files::RepositoryFiles;
use personal::{Importing, Personal};
pub use personal::{PersonalPage, PersonalRow, SkillRow};
pub(crate) use proposal::proposed;
pub use sandbox_core::settings::keys;
use signing::Signing;
pub(crate) use signing::{SignedOut, sign_in_act};
use text::Writing;
pub use text::{KeyPlace, SharedText, keys_in};
use ui_state::FleetState;
pub use view::{
    AddsFile, Amount, FileTick, ProviderOffer, ProviderRow, RepositoryRow, SandboxSheet,
    SandboxesAround, SandboxesPage, SetUpChanged, SharedFileRow, SheetText, SignInRow, SizeChoice,
    UnknownRow,
};
use wire::{ByteKey, SandboxPower, SandboxStatus, SubscribeSandboxesResponse as Said};

use crate::kit::{Edit, Failure, Listening, Outcome, ProfileId, Told};
use crate::{ActivityNotice, Button, Notice, Offer, Why};

/// What stands where a terminal, files, changes or a page would be, while the
/// sandbox they are in is not up. One of the two is there, or both.
#[derive(Clone, Debug, PartialEq)]
pub struct SandboxWait {
    /// That it is on its way, as the chat says it of a message that waits.
    pub starting: Option<ActivityNotice>,
    pub notice: Option<Notice>,
}

/// Where sandboxes run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, uniffi::Enum)]
pub enum ProviderKind {
    Boat,
    Sprites,
    E2b,
    /// A paired device of the person's own.
    Device,
}

/// What a person does about sandboxes. Providers, sandboxes and devices are
/// named by their ids.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum SandboxesAct {
    /// Opens the page about them.
    Open,
    /// Connects an account, or again one whose key ended.
    Connect(ProviderKind),
    /// Opens the page a key is made on again.
    OpenKeyPage,
    KeyTyped(Edit),
    SendKey,
    /// What is on the clipboard as the person comes back. Taken only for
    /// what it is: a key.
    Copied(String),
    /// Asks first.
    Disconnect(ByteKey),
    /// Signs a program in for every sandbox: an agent's, by its provider's
    /// id, or `github`.
    SignIn(String),
    /// Gives every sandbox the API key this device has for that agent.
    ShareKey(String),
    /// Signs a program in on one device, which keeps the sign-in.
    SignInOn {
        device: ByteKey,
        program: String,
    },
    /// Opens the page again, its code copied where it asks for one.
    OpenSignInPage,
    AnswerTyped(Edit),
    SendAnswer,
    SetSize {
        repository: String,
        size: MachineSize,
    },
    /// Shows what its new sandboxes are set up with.
    ViewScript(String),
    /// Looks for the files this device's checkout has and Git does not.
    FindFiles(String),
    TurnFile {
        path: String,
        on: bool,
    },
    /// Files of that checkout picked by hand, wherever each is on this device.
    AddFiles(Vec<String>),
    FileTyped(Edit),
    AddTyped,
    ShareFiles,
    /// Opens a text amux keeps for sandboxes to be changed.
    EditText(SharedText),
    TextTyped(Edit),
    SaveText,
    /// Asks first.
    RemoveText(SharedText),
    /// Opens the page about what every agent is told, and their skills.
    OpenPersonal,
    ClosePersonal,
    /// The instructions, changed where they stand on that page.
    InstructionsTyped(Edit),
    SaveInstructions,
    /// Lets go of what was typed.
    UndoInstructions,
    /// Looks for what the computer in hand has of them, to copy.
    FindPersonal,
    /// The text to copy, by its place; empty for none.
    PickText(String),
    TurnSkill {
        name: String,
        on: bool,
    },
    ImportPersonal,
    /// Goes to the chat a sandbox is for.
    OpenChat(ByteKey),
    UseBigger(ByteKey),
    /// Has one that never answered started once more.
    TryAgain(ByteKey),
    /// Says no more of what is wrong with it, here.
    NotNow(ByteKey),
    /// Another agent in the place of one whose sandbox is gone.
    StartAnother(ByteKey),
    /// Puts to sleep the one longest idle at this provider.
    SleepOne(ByteKey),
    /// Asks how much of a computer sandboxes may have, and turns them on.
    SetUpOnDevice(ByteKey),
    /// Asks for other amounts, on one they are on.
    ChangeOnDevice(ByteKey),
    GiveMemory(u32),
    GiveDisk(u32),
    SendOnDevice,
    /// Asks first: every sandbox there goes.
    TurnOffOnDevice(ByteKey),
    CopyCommand,
    Recover {
        provider: ByteKey,
        name: String,
    },
    /// Asks first.
    DeleteUnknownMachine {
        provider: ByteKey,
        name: String,
    },
    /// Whether a paired device is this person's.
    Yours {
        device: ByteKey,
        yours: bool,
    },
    /// One of the pages amux sends people to.
    GoTo(String),
    Confirm,
    PutAwaySheet,
    PutAwayTrouble,
}

/// How large a machine is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, uniffi::Record)]
pub struct MachineSize {
    pub memory_gb: u32,
    pub cpus: u32,
}

impl From<&wire::SandboxSize> for MachineSize {
    fn from(size: &wire::SandboxSize) -> Self {
        let wire::SandboxSize { cpus, memory_gb } = *size;
        Self { memory_gb, cpus }
    }
}

impl From<MachineSize> for wire::SandboxSize {
    fn from(MachineSize { memory_gb, cpus }: MachineSize) -> Self {
        Self { cpus, memory_gb }
    }
}

#[derive(Debug, Default)]
pub struct Sandboxes {
    sheet: Option<Sheet>,
    /// The page about what every agent is told: while it is open, and for as
    /// long as something written there is not kept.
    personal: Option<Personal>,
    personal_open: bool,
    doing: Vec<Doing>,
    trying: Vec<Trying>,
    /// What was not done, oldest first: what, and why.
    troubles: VecDeque<(String, String)>,
    /// What the person has seen and put aside, by sandbox.
    not_now: BTreeSet<(Vec<u8>, i32)>,
}

/// What is asked over whatever is on screen, one at a time.
#[derive(Debug)]
enum Sheet {
    Connect(Box<Connecting>),
    SignIn(Box<Signing>),
    Files(RepositoryFiles),
    Disconnect(Vec<u8>),
    DeleteUnknownMachine {
        provider: Vec<u8>,
        name: String,
    },
    Device(Box<Choosing>),
    TurnOff(Vec<u8>),
    /// What this repository's new sandboxes are set up with.
    Script(String),
    Text(Box<Writing>),
    RemoveText(SharedText),
    Import(Box<Importing>),
}

/// A sandbox that is wanted once more, for as long as it takes to come up.
#[derive(Debug)]
struct Trying {
    sandbox: Vec<u8>,
    wanted: Listening<wire::WantAwakeResponse>,
    /// The daemon said what came of it. It is wanted all the same where that
    /// is to wait.
    answered: bool,
}

/// A change on its way.
#[derive(Debug)]
struct Doing {
    act: SandboxesAct,
    /// Said when it is not done.
    not_done: String,
    /// Said when it is, where nothing on screen shows that by itself.
    done: Option<String>,
    sent: Sent,
}

macro_rules! sent {
    ($($name:ident($answer:ty)),* $(,)?) => {
        #[derive(Debug)]
        enum Sent { $($name(Outcome<$answer>)),* }

        impl Sent {
            fn heard(&mut self, cx: &mut crate::kit::Cx<'_>) -> Option<Result<(), Failure>> {
                match self { $(Sent::$name(sent) => cx.heard(sent).map(|came| came.map(drop))),* }
            }
        }
    };
}
sent!(
    Disconnect(wire::DisconnectSandboxProviderResponse),
    Size(wire::SetRepositorySizeResponse),
    ShareFiles(wire::ShareFilesResponse),
    RemoveText(wire::ForgetSharedFileResponse),
    Bigger(wire::UseBiggerMachineResponse),
    Sleep(wire::SleepNowResponse),
    Recover(wire::RecoverUnknownMachineResponse),
    DeleteUnknownMachine(wire::DeleteUnknownMachineResponse),
    Yours(wire::SetDeviceYoursResponse),
    TurnOff(wire::TurnOffSandboxesResponse),
);

/// Whether this daemon runs sandboxes at all.
pub fn offered(profile: &ProfileId, told: &Told) -> bool {
    Known::of(profile, told).is_some()
}

/// Everything the daemon says of sandboxes, with the fleet beside it.
#[derive(Clone, Copy)]
pub(crate) struct Known<'a> {
    pub(crate) said: &'a Said,
    pub(crate) fleet: Option<&'a FleetState>,
}

impl<'a> Known<'a> {
    /// None where this daemon runs none, or has not said yet.
    pub(crate) fn of(profile: &ProfileId, told: &'a Told) -> Option<Self> {
        Some(Self {
            said: told.sandboxes(profile).newest()?,
            fleet: told.fleet_so_far(profile),
        })
    }

    pub(crate) fn sandbox(self, id: &[u8]) -> Option<&'a SandboxStatus> {
        self.said.sandboxes.iter().find(|one| one.sandbox_id == id)
    }

    pub(crate) fn provider(self, id: &[u8]) -> Option<&'a wire::SandboxProviderStatus> {
        self.said
            .providers
            .iter()
            .find(|one| one.sandbox_provider_id == id)
    }

    /// Those that are somebody else's, who charges for them.
    pub(crate) fn companies(self) -> impl Iterator<Item = &'a wire::SandboxProviderStatus> {
        let providers = self.said.providers.iter();
        providers.filter(|at| at.kind() != wire::SandboxProviderKind::Device)
    }

    /// Where a provider shows its bills.
    pub(crate) fn billing(self, id: &[u8]) -> Option<&'a str> {
        let url = &*self.provider(id)?.usage.as_ref()?.billing_url;
        Some(url).filter(|url| !url.is_empty())
    }

    pub(crate) fn repository(self, address: &str) -> Option<&'a wire::SandboxRepositoryStatus> {
        let mut repositories = self.said.repositories.iter();
        repositories.find(|one| one.address == address)
    }

    /// The variable this device has an API key for `program` in.
    pub(crate) fn key_here(self, program: &str) -> Option<&'a str> {
        let mut keys = self.said.keys_here.iter();
        let found = keys.find(|keys| keys.program == program)?;
        found.variables.first().map(String::as_str)
    }

    /// What sets up new sandboxes of the repository, where a person said yes to
    /// one.
    fn script_of(self, address: &str) -> Option<&'a wire::SetUpScript> {
        self.repository(address)?.set_up.as_ref()?.script.as_ref()
    }

    fn kind(self, id: &[u8]) -> Option<ProviderKind> {
        use ProviderKind::{Boat, E2b, Sprites};
        match self.provider(id) {
            Some(at) => ProviderKind::of(at.kind()),
            None => {
                let called = self.was_called(id)?;
                [Boat, Sprites, E2b]
                    .into_iter()
                    .find(|it| it.name() == called)
            }
        }
    }

    /// What a provider is called whose account is no longer connected: its
    /// sandboxes go by its name still.
    fn was_called(self, id: &[u8]) -> Option<&'a str> {
        let mut there = self
            .said
            .sandboxes
            .iter()
            .filter(|one| one.sandbox_provider_id == id);
        let name = there.find_map(|one| Some(self.fleet?.host(&one.sandbox_id)?.name()));
        name.filter(|name| !name.is_empty())
    }

    /// What a provider is called: the company, or the computer's own name;
    /// with its account where two are with one company.
    pub(crate) fn provider_name(self, id: &[u8]) -> String {
        let Some(at) = self.provider(id) else {
            return self.was_called(id).unwrap_or("The provider").to_owned();
        };
        let Some(kind) = ProviderKind::of(at.kind()) else {
            return at.label.clone();
        };
        if kind == ProviderKind::Device {
            let host = self.fleet.and_then(|fleet| fleet.host(id));
            return host
                .map(|host| host.name().to_owned())
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| at.label.clone());
        }
        let same = self.said.providers.iter();
        let several = same.filter(|one| one.kind == at.kind).count() > 1;
        match several && !at.label.is_empty() {
            true => format!("{} ({})", kind.name(), at.label),
            false => kind.name().to_owned(),
        }
    }

    /// What the computer that is `provider` goes by, where it `starts` a
    /// sentence or doesn't.
    pub(crate) fn computer(self, provider: &[u8], starts: bool) -> String {
        let here = self.fleet.and_then(FleetState::here);
        let is_here = here.is_some_and(|here| {
            here.host_id() == provider && here.platform() == wire::Platform::Macos
        });
        match (is_here, starts) {
            (true, true) => "This Mac".to_owned(),
            (true, false) => "this Mac".to_owned(),
            _ => self.provider_name(provider),
        }
    }

    /// The title of the chat a sandbox is for.
    fn chat_name(self, sandbox: &[u8]) -> Option<String> {
        let chat = self.chat_of(sandbox)?;
        let agent = self.fleet?.agent(&chat)?;
        Some(ui_state::shown_name(agent).to_owned())
    }

    /// The chat a sandbox is for: the oldest of its own.
    pub(crate) fn chat_of(self, sandbox: &[u8]) -> Option<ui_state::AgentKey> {
        let roots = self.fleet?.roots();
        let of = roots.filter(|agent| agent.host_id == sandbox);
        of.min_by_key(|agent| agent.created_at_ms)
            .map(ui_state::agent_key)
    }

    /// Since when nothing has gone on in any chat of a sandbox. None where that
    /// isn't known, as of one this device never heard from: its chats are said
    /// to be as they were made.
    fn at_rest_since(self, sandbox: &[u8]) -> Option<i64> {
        let chats = self.fleet?.agents().filter(|at| at.host_id == sandbox);
        let since = chats.map(|at| (at.status().phase_since_ms, at.created_at_ms));
        let (since, made) = since.max()?;
        (since > made).then_some(since)
    }

    /// The sandbox awake at this provider that has been idle longest.
    fn idle_longest(self, provider: &[u8]) -> Option<&'a SandboxStatus> {
        let fleet = self.fleet?;
        let awake = self.said.sandboxes.iter().filter(|one| {
            one.sandbox_provider_id == provider && one.power() == SandboxPower::Awake
        });
        // Those whose every agent waits for a message, and since when.
        let idle = awake.filter_map(|one| {
            let agents = fleet.agents();
            let mut agents = agents
                .filter(|agent| agent.host_id == one.sandbox_id)
                .peekable();
            agents.peek()?;
            let mut since = 0;
            for agent in agents {
                use ui_state::Attention::{Exited, Idle};
                let rests = matches!(ui_state::attention(agent), Idle | Exited);
                if !rests || agent.status().background_jobs > 0 {
                    return None;
                }
                since = since.max(agent.status().phase_since_ms);
            }
            Some((since, one))
        });
        idle.min_by_key(|(since, _)| *since).map(|(_, one)| one)
    }

    /// The next size up at the sandbox's provider, where there is one.
    fn next_size(self, sandbox: &SandboxStatus) -> Option<&'a wire::SandboxSize> {
        let now = sandbox.size.as_ref()?.memory_gb;
        let sizes = &self.provider(&sandbox.sandbox_provider_id)?.sizes;
        let larger = sizes.iter().filter(|size| size.memory_gb > now);
        larger.min_by_key(|size| (size.memory_gb, size.cpus))
    }

    /// The next size down, which its repository's sandboxes can be given; none
    /// for one of no repository.
    fn smaller_size(self, sandbox: &SandboxStatus) -> Option<&'a wire::SandboxSize> {
        let now = sandbox.size.as_ref()?.memory_gb;
        let sizes = &self.provider(&sandbox.sandbox_provider_id)?.sizes;
        let smaller = sizes.iter().filter(|size| size.memory_gb < now);
        let next = smaller.max_by_key(|size| (size.memory_gb, size.cpus));
        next.filter(|_| !sandbox.repository.is_empty())
    }
}

impl Sandboxes {
    /// Whether the same was asked for and is on its way.
    fn busy(&self, act: &SandboxesAct) -> bool {
        if let SandboxesAct::TryAgain(sandbox) = act {
            let mut trying = self.trying.iter();
            return trying.any(|one| one.sandbox == sandbox.0 && !one.answered);
        }
        self.doing.iter().any(|doing| doing.act == *act)
    }

    /// A button that is off while what it does is on its way.
    pub(crate) fn button(
        &self,
        profile: &ProfileId,
        label: impl Into<String>,
        act: SandboxesAct,
    ) -> Button {
        Button {
            label: label.into(),
            act: match self.busy(&act) {
                true => Offer::Disabled(Why::Working),
                false => ready(profile, act),
            },
        }
    }
}

pub(crate) fn ready(profile: &ProfileId, act: SandboxesAct) -> Offer {
    Offer::Ready(crate::Act::Sandboxes(ByteKey(profile.clone()), act))
}
