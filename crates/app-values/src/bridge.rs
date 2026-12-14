//! Step outputs, lifecycle events, async act results, and errors crossing the UniFFI bridge.

use ui_state::DeleteWarning;
use ui_view::{
    ActivityView, FilePage, FilesDelta, FilesProblem, PairEnd, ResetRedeemed, ReviewPage,
};
use wire::{BlobRef, ByteKey, Catalogue};

use crate::{
    ActOutcome, AddProgress, Bearer, ChatDelta, CommandOutcome, CrashKept, Directories, FleetDelta,
    InviteProgress, MachineSettings, OnboardingState, PageFile, PageOutcome, PairProgress,
    PreviewProxy, ProfileView, ReportSent, ReviewOutcome, Roster, SendOutcome, SignInCodeView,
    SignInOfferOutcome, SignInOfferView, SshMachines, StartOutcome, WaitingAsk,
};

/// Error returned by fallible bridge operations.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error, uniffi::Error)]
pub enum BridgeError {
    #[error("{detail}")]
    Message { detail: String },
}

impl BridgeError {
    pub fn new(detail: impl Into<String>) -> Self {
        Self::Message {
            detail: detail.into(),
        }
    }
}

impl From<String> for BridgeError {
    fn from(detail: String) -> Self {
        Self::Message { detail }
    }
}

impl From<&str> for BridgeError {
    fn from(detail: &str) -> Self {
        Self::Message {
            detail: detail.to_owned(),
        }
    }
}

/// What the app's life feeds the runtime.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Lifecycle {
    /// The app came to the front: counted at most once an hour, and every
    /// profile suspended dials its hosts and the relay again.
    Foreground,
    /// The system woke the app in the background, for a push: every profile
    /// suspended dials its hosts and the relay again, until the next
    /// `Suspending`.
    Woken,
    /// The app is leaving the screen: the analytics waiting are sent.
    Background,
    /// The app is about to be suspended: every profile closes its links
    /// and dials nothing until the app runs again, the analytics waiting
    /// are sent, and every profile's core is checkpointed.
    Suspending,
    /// The phone's network changed: every profile's link socket is bound
    /// afresh and every path machine probes its paths again, which the
    /// link log's rebind line records.
    NetworkChanged,
}

/// What a step hands the app.
#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct Stepped {
    /// Every profile, oldest first, when the list moved since the last step.
    #[uniffi(default = None)]
    pub profiles: Option<Vec<ProfileView>>,
    #[uniffi(default = [])]
    pub fleets: Vec<FleetMoved>,
    #[uniffi(default = [])]
    pub chats: Vec<ChatMoved>,
    #[uniffi(default = [])]
    pub files: Vec<FilesMoved>,
    /// The open profiles whose sign-in offers moved, each with every offer
    /// it holds now: an offer gone is missing from its list.
    #[uniffi(default = [])]
    pub sign_in_offers: Vec<SignInOffersMoved>,
    /// The followed profiles whose setting up moved, each as it is now.
    #[uniffi(default = [])]
    pub onboarding: Vec<OnboardingMoved>,
    /// The devices asking to pair with any profile here, when they moved.
    #[uniffi(default = None)]
    pub asks: Option<Vec<WaitingAsk>>,
    /// The asks this app made that moved, each as it stands now.
    #[uniffi(default = [])]
    pub pairing: Vec<PairingMoved>,
    /// The codes this app shows that moved, each as it stands now.
    #[uniffi(default = [])]
    pub invites: Vec<InviteMoved>,
    /// The machines this app adds over SSH that moved, each as it stands now.
    #[uniffi(default = [])]
    pub adding: Vec<AddingMoved>,
    /// The browser approval code emitted by an in-flight device sign-in.
    #[uniffi(default = None)]
    pub sign_in_code: Option<SignInCodeView>,
    /// The acts that ended since the last step, after what they moved.
    #[uniffi(default = [])]
    pub answers: Vec<ActAnswer>,
}

impl Stepped {
    pub fn is_empty(&self) -> bool {
        self.profiles.is_none()
            && self.fleets.is_empty()
            && self.chats.is_empty()
            && self.files.is_empty()
            && self.sign_in_offers.is_empty()
            && self.onboarding.is_empty()
            && self.asks.is_none()
            && self.pairing.is_empty()
            && self.invites.is_empty()
            && self.adding.is_empty()
            && self.sign_in_code.is_none()
            && self.answers.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SignInOffersMoved {
    pub fleet: u64,
    pub offers: Vec<SignInOfferView>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct OnboardingMoved {
    pub fleet: u64,
    pub onboarding: OnboardingState,
}

/// An ask, by the ticket `AmuxProfile::pair` answered.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PairingMoved {
    pub ticket: u64,
    pub progress: PairProgress,
}

/// A code on show, by the ticket `AmuxProfile::show_code` answered.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct InviteMoved {
    pub ticket: u64,
    pub progress: InviteProgress,
}

/// A machine being added, by the ticket `AmuxProfile::add_over_ssh` answered.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct AddingMoved {
    pub ticket: u64,
    pub progress: AddProgress,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct FleetMoved {
    pub fleet: u64,
    pub delta: FleetDelta,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ChatMoved {
    pub fleet: u64,
    pub delta: ChatDelta,
}

/// A look through a device's files, by the number `AmuxFiles::id` answers.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct FilesMoved {
    pub files: u64,
    pub delta: FilesDelta,
}

/// One completed asynchronous act, keyed by the ticket its start returned.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ActAnswer {
    pub ticket: u64,
    pub result: ActResult,
}

/// Typed result of any asynchronous runtime, profile, or chat act.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum ActResult {
    Unit,
    Text(String),
    Bytes(ByteKey),
    Strings(Vec<String>),
    Profile(ProfileView),
    Bearer(Bearer),
    Settings(MachineSettings),
    /// The ask answered yes to came to nothing, and why.
    PairEnded(PairEnd),
    SignInOfferOutcome(SignInOfferOutcome),
    Onboarding(OnboardingState),
    Roster(Roster),
    SshMachines(SshMachines),
    Started(StartOutcome),
    Directories(Directories),
    DeleteWarning(Option<DeleteWarning>),
    Catalogue(Catalogue),
    Activity(ActivityView),
    ResetRedeemed(ResetRedeemed),
    ReportSent(ReportSent),
    CrashKept(CrashKept),
    SendOutcome(SendOutcome),
    OptionalSendOutcome(Option<SendOutcome>),
    CommandOutcome(CommandOutcome),
    ActOutcome(ActOutcome),
    PageOutcome(PageOutcome),
    Messages(Vec<crate::MessageCard>),
    File(FilePage),
    /// A file could not be read, or saved.
    FileProblem(FilesProblem),
    ReviewOutcome(ReviewOutcome),
    ReviewPage(Option<ReviewPage>),
    BlobRef(BlobRef),
    Preview(PreviewProxy),
    PageFile(PageFile),
    TerminalOutcome(crate::TerminalOutcome),
    Err(String),
}
