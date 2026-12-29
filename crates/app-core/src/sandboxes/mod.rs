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
//! person's own computers, `repository` the sandboxes of one and deleting
//! them, `files` the files a repository keeps to itself, `text` one of them or another shared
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
mod repository;
mod rules;
mod signing;
mod text;
mod view;
pub(crate) mod words;

use std::collections::{BTreeSet, VecDeque};

pub use chat::Lacks;
use connect::Connecting;
pub use device::CanRun;
use device::Choosing;
pub(crate) use device::{can_run, may_yet_say, stay_on};
use files::RepositoryFiles;
use personal::{Importing, Personal};
pub use personal::{PersonalPage, PersonalRow, SkillRow};
pub(crate) use proposal::proposed;
use repository::Deleting;
pub use repository::{MenuRow, RepositoryPage, SandboxGroup, SandboxRow};
use sandbox_core::device::Trouble;
pub use sandbox_core::settings::keys;
use signing::Signing;
pub(crate) use signing::{SignedOut, sign_in_act};
use text::Writing;
pub use text::{KeyPlace, SharedText, keys_in};
use ui_state::FleetState;
pub use view::{
    AddsFile, Amount, FileTick, ProviderGroup, ProviderRow, RepositoryRow, SandboxSheet,
    SandboxesAround, SandboxesPage, SetUpChanged, SharedFileRow, SheetText, SignInRow, SizeChoice,
    UnknownGroup, UnknownRow,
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
    /// Shows everything sandboxes could run on.
    AddProvider,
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
    /// Sets one up from nothing at this provider, for later ones to start
    /// from.
    BuildCleanCopy {
        repository: String,
        provider: ByteKey,
    },
    /// Asks first.
    ForgetSetUp(String),
    /// Asks first, once it knows what would be lost.
    DeleteSandbox(ByteKey),
    /// The same of every one at a provider, before it is disconnected.
    DeleteAllAt(ByteKey),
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
    /// Opens the page of this repository's sandboxes.
    OpenRepository(String),
    /// Back from either to the page about sandboxes.
    Back,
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
    /// Puts what is wrong with it to its agent, in the box.
    AskAgent(ByteKey),
    /// Has one that waits on the person's own computer run at a provider: the
    /// one they have, or one they connect first.
    RunInCloud(ByteKey),
    /// Another agent in the place of one whose sandbox is gone, from the
    /// branch it pushed.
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
    over: Option<Over>,
    doing: Vec<Doing>,
    trying: Vec<Trying>,
    /// What was not done, oldest first: what, and why.
    troubles: VecDeque<(String, String)>,
    /// The sandbox that is to run on what is being connected.
    moves: Option<Vec<u8>>,
    /// What the person has seen and put aside, by sandbox.
    not_now: BTreeSet<(Vec<u8>, i32)>,
    /// A key that was copied is taken from the clipboard as the person comes
    /// back.
    takes_copied: bool,
}

/// A page over the one about sandboxes, in its place.
#[derive(Debug)]
enum Over {
    Personal,
    /// The sandboxes of this repository.
    Repository(String),
}

/// What is asked over whatever is on screen, one at a time.
#[derive(Debug)]
enum Sheet {
    /// Everything they could run on.
    Where,
    /// What it takes before there is any use in an account there.
    Pro(ProviderKind),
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
    ForgetSetUp(String),
    Delete(Deleting),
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
    Elsewhere(wire::RunElsewhereResponse),
    Recover(wire::RecoverUnknownMachineResponse),
    DeleteUnknownMachine(wire::DeleteUnknownMachineResponse),
    Yours(wire::SetDeviceYoursResponse),
    TurnOff(wire::TurnOffSandboxesResponse),
    Personal(wire::ImportPersonalResponse),
    CleanCopy(wire::BuildCleanCopyResponse),
    ForgetSetUp(wire::ForgetSetUpResponse),
    Delete(wire::DeleteSandboxResponse),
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

/// Whether no agent of the same sandbox started it.
fn is_a_chat(agent: &wire::Agent) -> bool {
    let parent = agent.parent.as_ref();
    parent.is_none_or(|parent| parent.host_id != agent.host_id)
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

    /// Whether it is a computer of the person's that is offline.
    pub(crate) fn is_offline(self, id: &[u8]) -> bool {
        let at = self.provider(id);
        at.is_some_and(|at| at.trouble() == wire::SandboxTrouble::DeviceOffline)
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

    /// Why nobody can sign in to `program` for sandboxes just now: a device
    /// that doesn't have the program signs in on a sandbox, and none can
    /// start.
    pub(crate) fn no_sign_in(self, program: &str) -> Option<Why> {
        if self.is_here(program) {
            return None;
        }
        // How far each is from starting one, and why.
        let all = self.said.providers.iter();
        let all = all.map(|at| match words::known(at.trouble()) {
            Some(Trouble::DeviceGettingReady) => (1, Some(Why::GettingReady)),
            Some(Trouble::DeviceOffline) => (3, Some(Why::OutOfReach)),
            Some(trouble) if trouble.only_the_person_can_fix_it() => {
                (2, Some(Why::ProviderInTrouble))
            }
            _ => (0, None),
        });
        let nearest = all.min_by_key(|(far, _)| *far);
        nearest.map_or(Some(Why::NoProvider), |(_, why)| why)
    }

    /// Whether this device has `program` itself.
    fn is_here(self, program: &str) -> bool {
        let here = self.fleet.and_then(FleetState::here);
        here.is_some_and(|here| match program {
            words::GITHUB => here.github.as_ref().is_some_and(|it| it.installed),
            _ => here.provider(program).is_some_and(|it| it.installed),
        })
    }

    /// This computer, where signing in to `program` for sandboxes gives them
    /// the sign-in it has itself, with nothing asked.
    pub(crate) fn gives_own(self, program: &str) -> Option<wire::ThisComputer> {
        let here = self.fleet?.here()?;
        let signed_in = match program {
            words::GITHUB => here.github.as_ref()?.signed_in,
            _ if program == wire::agents::codex().id => here.provider(program)?.signed_in?,
            _ => false,
        };
        let is_first = !self.said.sign_ins.iter().any(|at| at.program == program);
        (signed_in && is_first).then(|| here.platform().this())?
    }

    /// What sets up new sandboxes of the repository, where a person said yes to
    /// one.
    fn script_of(self, address: &str) -> Option<&'a wire::SetUpScript> {
        self.repository(address)?.set_up.as_ref()?.script.as_ref()
    }

    fn kind(self, id: &[u8]) -> Option<ProviderKind> {
        match self.provider(id) {
            Some(at) => ProviderKind::of(at.kind()),
            None => ProviderKind::of(wire::clouds::typed(self.was_called(id)?)?.kind),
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

    /// The words for the computer the person is at, where that is the
    /// provider.
    fn this(self, id: &[u8]) -> Option<wire::ThisComputer> {
        let here = self.fleet?.here()?;
        (here.host_id() == id).then(|| here.platform().this())?
    }

    /// What a provider is called where its name stands by itself: the
    /// company, or the computer's own name; with its account where two are
    /// with one company.
    pub(crate) fn provider_name(self, id: &[u8]) -> String {
        if let Some(this) = self.this(id) {
            return this.name.to_owned();
        }
        let Some(at) = self.provider(id) else {
            let host = self.fleet.and_then(|fleet| Some((fleet, fleet.host(id)?)));
            return match host {
                Some((fleet, host)) => fleet.device_name(host),
                None => self.was_called(id).unwrap_or("The provider").to_owned(),
            };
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

    /// The same in a sentence, which it `starts` or doesn't.
    pub(crate) fn computer(self, id: &[u8], starts: bool) -> String {
        match self.this(id) {
            Some(this) if starts => this.starts.to_owned(),
            Some(this) => this.within.to_owned(),
            None => self.provider_name(id),
        }
    }

    /// The person's own computer each sandbox is on, of those on one.
    pub(crate) fn run_on(self) -> std::collections::BTreeMap<Vec<u8>, Vec<u8>> {
        let on = self.said.sandboxes.iter().filter(|one| {
            let provider = self.provider(&one.sandbox_provider_id);
            provider.is_some_and(|it| it.kind() == wire::SandboxProviderKind::Device)
        });
        on.map(|one| (one.sandbox_id.clone(), one.sandbox_provider_id.clone()))
            .collect()
    }

    /// The title of the chat a sandbox is for.
    fn chat_name(self, sandbox: &[u8]) -> Option<String> {
        let chat = self.chat_of(sandbox)?;
        let agent = self.fleet?.agent(&chat)?;
        Some(ui_state::shown_name(agent).to_owned())
    }

    /// The sandboxes on `provider` that have work which isn't pushed, by their
    /// chats, each with what it is as far as they said.
    fn lost_with(self, provider: &[u8]) -> Vec<(String, String)> {
        let there = self.said.sandboxes.iter();
        there
            .filter(|one| one.sandbox_provider_id == provider)
            .filter_map(|one| {
                let loses = words::unpushed_in_short(&one.unpushed)?;
                let named = self.chat_name(&one.sandbox_id);
                let repository = || words::repository(&one.repository).to_owned();
                Some((named.unwrap_or_else(repository), loses))
            })
            .collect()
    }

    /// The chat a sandbox is for: the oldest of its own.
    pub(crate) fn chat_of(self, sandbox: &[u8]) -> Option<ui_state::AgentKey> {
        let chats = self.chats_in(sandbox);
        chats
            .min_by_key(|agent| agent.created_at_ms)
            .map(ui_state::agent_key)
    }

    /// The chats in a sandbox: an agent another one there started is part of
    /// that one's, and one started from elsewhere has the sandbox to itself.
    fn chats_in(self, sandbox: &[u8]) -> impl Iterator<Item = &'a wire::Agent> {
        let all = self.fleet.into_iter().flat_map(|fleet| fleet.agents());
        all.filter(move |agent| agent.host_id == sandbox && is_a_chat(agent))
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

    /// The branch the sandbox's agent pushed, as it last said.
    pub(crate) fn pushed_branch(self, sandbox: &[u8]) -> Option<&'a str> {
        let agent = self.fleet?.agent(&self.chat_of(sandbox)?)?;
        let git = agent.status().git.as_ref()?;
        let is_own = git.branch != git.base_branch;
        git.branch.as_deref().filter(|_| git.pushed && is_own)
    }

    /// A company sandboxes start at now: the one used last, where it is one.
    fn cloud_that_works(self) -> Option<Vec<u8>> {
        let works = |at: &&wire::SandboxProviderStatus| {
            let trouble = words::known(at.trouble());
            !trouble.is_some_and(Trouble::only_the_person_can_fix_it)
        };
        let usual = &self.said.usual_sandbox_provider_id;
        let last = self.companies().filter(works);
        let last = last.max_by_key(|at| at.sandbox_provider_id == *usual)?;
        Some(last.sandbox_provider_id.clone())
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

    /// Signs in to `program` for sandboxes.
    pub(crate) fn signs_in(
        &self,
        profile: &ProfileId,
        known: Known<'_>,
        label: &str,
        program: &str,
    ) -> Button {
        let button = self.button(profile, label, SandboxesAct::SignIn(program.to_owned()));
        match known.no_sign_in(program) {
            Some(why) => Button {
                act: Offer::Disabled(why),
                ..button
            },
            None => button,
        }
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
