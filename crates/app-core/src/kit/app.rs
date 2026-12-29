//! The contract between an app's core and whatever runs it.

use std::sync::Arc;

use jiff::tz::TimeZone;
use wire::ByteKey;

use super::ProfileId;
use super::calls::{Request, Response};
use super::device::{
    CloudCall, CloudWent, LocalNetwork, NotificationKey, Notifying, PushDevice, SignedPurchase,
    StoreNews, SystemPage, UsageEvent,
};
use super::failure::Failure;
use super::flight::{Address, CallId};
use crate::accounts::AccountNews;
use crate::reports::Area;

/// Milliseconds since 1970. Only what runs a core reads a clock.
pub type Ms = i64;

/// The only source of ids: a test that gives the same seed and the same
/// inputs sees the same run.
pub type Seed = [u8; 32];

/// An app: everything it decides, with no way to wait or to look outside.
pub trait App: Sized {
    type Config;
    /// Everything a person can do in it.
    type Intent;
    /// Everything it shows.
    type Screen: PartialEq;

    fn new(seed: Seed, config: Self::Config) -> Self;

    /// The only way its state changes.
    fn step(&mut self, now: Ms, input: Input<Self::Intent>, out: &mut Vec<Output>);

    fn screen(&self) -> Self::Screen;

    /// What is true after every step of every app. A test checks it each
    /// time; a shipped app does not.
    fn check(&self) -> Result<(), Broken>;

    /// Whether everything a person wrote is where it outlives the app. It is
    /// waited for after [`HostNews::Quitting`] and [`HostNews::Suspending`].
    fn saved(&self) -> bool {
        true
    }
}

/// What happened.
#[derive(Clone, Debug, PartialEq)]
pub enum Input<I> {
    /// The app has started. Comes first, once.
    Start,
    /// The person did something.
    Intent(I),
    /// A call ended.
    Answer {
        call: CallId,
        result: Result<Response, Failure>,
    },
    /// A stream said something.
    Event { call: CallId, event: Response },
    /// A stream ended, on its own (`None`) or for a reason.
    Ended { call: CallId, why: Option<Failure> },
    /// The time [`Output::Wake`] named has come.
    Due,
    /// The platform said something only it knows.
    Host(HostNews),
    /// The platform read a file it was asked for with [`Effect::ReadFile`],
    /// or says why it could not.
    FileRead {
        source: u64,
        read: Result<FileBytes, String>,
    },
    /// What was last kept under this name, as [`Effect::ReadKept`] asked:
    /// none when nothing is, or when it can no longer be read.
    Kept {
        name: String,
        bytes: Option<Vec<u8>>,
    },
    /// How a preview's proxy goes, after [`Effect::OpenProxy`].
    Proxy { proxy: u64, said: ProxySaid },
}

/// What a preview's proxy says: a listener on this device's loopback whose
/// every connection is opened on another device, to the host and port it
/// names.
#[derive(Clone, Debug, PartialEq)]
pub enum ProxySaid {
    /// It listens on this port, and keeps it until it is closed.
    Listening(u16),
    /// It could not listen, in the system's words.
    NotOpened(String),
    /// A connection to this host and port failed: refused by the device
    /// for this reason, or not carried to it at all (`None`).
    Failed {
        host: String,
        port: u16,
        refused: Option<wire::Error>,
    },
    /// A connection opened after one failed.
    Opened,
    /// The app was put away while connections were open, long enough for
    /// them to end.
    Cut,
}

/// What the outside must do, in this order.
#[derive(Clone, Debug, PartialEq)]
pub enum Output {
    /// One answer comes back.
    Call {
        call: CallId,
        to: Address,
        request: Request,
    },
    /// Messages come back until it ends or is cancelled.
    Open {
        call: CallId,
        to: Address,
        request: Request,
    },
    /// One more message on a stream that goes both ways. Carried in order;
    /// one written before the stream is open goes once it is.
    Write { call: CallId, request: Request },
    /// Nothing more of this call is wanted. A change already sent may still
    /// happen.
    Cancel { call: CallId },
    /// Step with [`Input::Due`] at this time, in place of the time named
    /// before; none clears it.
    Wake(Option<Ms>),
    /// Something only this app sees, recorded for product analytics on
    /// `profile` (or every profile when none is named) when the app hosts
    /// its own installation.
    Record {
        profile: Option<ProfileId>,
        event: UsageEvent,
    },
    /// Something only the platform can do.
    Effect(Effect),
}

/// What only the platform can do.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum Effect {
    OpenUrl(String),
    Copy(String),
    /// Say what words are on the clipboard, as
    /// [`crate::sandboxes::SandboxesAct::Copied`] of this profile: the person went to copy a
    /// key for the app, and is back. A terminal cannot, and says nothing.
    ReadClipboard {
        profile: ByteKey,
    },
    /// Read a file the person picked, off the main thread. `source` is the
    /// platform's own number for it.
    ReadFile {
        source: u64,
    },
    /// Read one picture of the frozen screen with these areas of it blacked
    /// out, answered as [`Effect::ReadFile`] is.
    ReadPicture {
        source: u64,
        hidden: Vec<Area>,
    },
    /// Hand this file or folder of the device's to the system to share.
    Share(String),
    /// Open a file of the chat's, whose bytes the app holds by its hash.
    ShowFile(wire::BlobRef),
    /// Open a text file of this device's in an app that edits plain text,
    /// and in no other: what it holds is never run.
    EditFile(String),
    /// Show a file of this device's in its folder.
    RevealFile(String),
    /// One step of bringing a file here off another device, in order, away
    /// from the main thread.
    CopyOut {
        copy: ByteKey,
        step: CopyStep,
    },
    /// Listen and say what is heard, asking the person first if they have
    /// not allowed it.
    Listen,
    StopListening,
    /// Quit the app.
    Quit,
    /// Start again, as the version that took this one's place, on what is on
    /// screen now. `quietly` opens behind whatever else the person is in.
    Restart {
        quietly: bool,
    },
    /// Sign in to an account in the system's browser, over the app. The
    /// person is shown the account with this email first, if one is given.
    SignIn {
        hint: Option<String>,
    },
    /// Nobody here uses this sign-in to an account, so its service is to
    /// forget it.
    EndSession {
        service: String,
        session_token: String,
    },
    /// Delete this profile's account at its service, confirmed by its email.
    DeleteAccount {
        profile: wire::ByteKey,
        email: String,
    },
    /// Keep something of the app's own between its runs, off the main
    /// thread and in the order asked; no bytes forgets it. A name is the
    /// feature's own, as in `new-agent/…`, and a path of a file: none is
    /// also the folder of another. The app may be killed at any
    /// time, so what is kept replaces the whole of what was: a reader finds
    /// the one or the other, never part of either.
    Keep {
        name: String,
        bytes: Option<Vec<u8>>,
    },
    /// Say what is kept under this name, with [`Input::Kept`]. Always
    /// answered.
    ReadKept {
        name: String,
    },
    /// Listen on a port of this device's loopback for a preview, opening
    /// every connection on the device `host` through `profile`, as
    /// [`Input::Proxy`] says. The driver does this, never the platform.
    OpenProxy {
        proxy: u64,
        profile: ProfileId,
        host: Vec<u8>,
    },
    /// Stop that listener, whether or not it listens yet; its connections
    /// end. The driver does this too.
    CloseProxy {
        proxy: u64,
    },
    /// Guard what opens this profile's secrets on this device, `own`, from now
    /// on: say so to its daemon, and take what the person's other devices hand
    /// it. The driver does this, for an app that can.
    GuardSecrets {
        profile: ProfileId,
        own: Vec<u8>,
    },
    /// Say again to the daemon that is told what this app guards what opens now
    /// and what the person shows for it: both change in the system's settings.
    SayWhatOpens {
        profile: ProfileId,
    },
    /// Let the device `to` open every secret this one, `own`, can, once the
    /// person allows `why`. The driver does this, and says how it went with
    /// [`HostNews::LetIn`].
    LetIn {
        profile: ProfileId,
        own: Vec<u8>,
        to: Vec<u8>,
        why: String,
    },
    /// Answer a page's request for a file of the agent's device, from an
    /// `.html` file opened as a page.
    PageFile {
        request: u64,
        answer: PageFile,
    },
    /// Previews' web data (sign-ins, storage) is kept for these workspaces
    /// of the profile's and no others: the rest can go.
    KeepPreviewData {
        profile: Vec<u8>,
        workspaces: Vec<String>,
    },
    /// Look for devices on the local network, saying what is found, or stop.
    /// Only the system may look there, and only while somebody is in front.
    Browse(bool),
    /// Open a page of the system's settings, over the app.
    OpenSettings(SystemPage),
    /// Hand words to the system to send, as a link to the person themself.
    ShareText(String),
    /// Ask the person whether the app may notify them while they are
    /// elsewhere; the system asks only the first time. A phone hears the
    /// answer as [`HostNews::Notifying`].
    AskToNotify,
    /// Say where the push service reaches this device, with
    /// [`HostNews::PushToken`].
    ReadPushToken,
    /// The device's key for this host's notifications, made first when
    /// `make` and none is held; answered by [`HostNews::NotificationKey`].
    NotificationKey {
        host: Vec<u8>,
        make: bool,
    },
    /// Forget the key for this host's notifications.
    ForgetNotificationKey {
        host: Vec<u8>,
    },
    /// What the store sells, with [`HostNews::Store`].
    StorePlans,
    /// Buy this subscription, in the store's own sheet.
    Buy {
        product: String,
    },
    /// Ask the store again what this person bought.
    RestorePurchases,
    /// The account service has the purchase: the store may stop offering
    /// it.
    FinishPurchase {
        id: String,
    },
    // The driver carries the rest, for an app that hosts its installation,
    // with the profile's own sign-in; the platform never sees them.
    /// The usage counts and automatic reports switches, as they are now.
    Sharing {
        telemetry: bool,
        auto_reports: bool,
    },
    /// The key the profile's notifications are sealed to, or none for no
    /// notifications. The daemon forgets it at every start.
    WantNotifications {
        profile: ProfileId,
        key: Option<Vec<u8>>,
    },
    /// Where the profile's host's notifications go, at the account service.
    RegisterDevice {
        profile: ProfileId,
        host: Vec<u8>,
        device: PushDevice,
    },
    /// That they go nowhere any more.
    RemoveDevice {
        profile: ProfileId,
        host: Vec<u8>,
    },
    RecordPurchase {
        profile: ProfileId,
        purchase: SignedPurchase,
    },
    /// Ask the account service now what the account buys, rather than at
    /// the relay link's next renewal.
    RefreshEntitlement {
        profile: ProfileId,
    },
}

/// What a page asked for, or why it cannot have it.
#[derive(Clone, PartialEq, uniffi::Enum)]
pub enum PageFile {
    Read { mime: String, bytes: Vec<u8> },
    Not(crate::FilesProblem),
}

impl std::fmt::Debug for PageFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PageFile::Read { mime, bytes } => write!(f, "{mime}, {} bytes", bytes.len()),
            PageFile::Not(problem) => write!(f, "Not({problem:?})"),
        }
    }
}

/// A step of bringing a file here. Its bytes go in a file of their own,
/// beside where it is to be, until all of them are there: a file it is to
/// replace is whole until then, and stays if this comes to nothing.
#[derive(Clone, PartialEq, uniffi::Enum)]
pub enum CopyStep {
    /// Ask the person where it is to go.
    Ask { name: String },
    /// The next of its bytes.
    Bytes(Vec<u8>),
    /// All of its bytes, which the app holds under this id.
    Held(ByteKey),
    /// All of it has come: put it at this path, in place of what is there.
    Save { to: String },
    /// All of it has come: hand it to the system to share, called this.
    Share { name: String },
    /// It comes to nothing: leave nothing of it.
    Drop,
}

impl std::fmt::Debug for CopyStep {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CopyStep::Ask { name } => write!(f, "Ask({name})"),
            CopyStep::Bytes(bytes) => write!(f, "{} bytes", bytes.len()),
            CopyStep::Held(id) => write!(f, "Held({id:?})"),
            CopyStep::Save { to } => write!(f, "Save({to})"),
            CopyStep::Share { name } => write!(f, "Share({name})"),
            CopyStep::Drop => f.write_str("Drop"),
        }
    }
}

/// What the platform says of a file being brought here.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum CopySaid {
    /// Where the person wants it. One there already they agreed to replace.
    To(String),
    /// They want it nowhere.
    Nowhere,
    /// It is where it was to go.
    Done,
    /// Why it could not be written, in the system's words. Nothing of it is
    /// left.
    Failed(String),
}

/// What only the platform knows.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum HostNews {
    /// The app's window is the one the person is using, or a phone's app is
    /// on screen.
    Active(bool),
    /// The screen is locked: nobody is looking.
    Locked(bool),
    /// A phone put the app in the background, where its streams cannot be
    /// kept. Always in the foreground on a desk.
    Foreground(bool),
    /// The app is ending. What was written is kept at once, and a message
    /// that still waits its turn is written again rather than sent. The app
    /// ends once it is all [`App::saved`], or after a short wait.
    Quitting,
    /// A phone is about to suspend the app, and may end it without another
    /// word. What has not gone is written again, as when it is [`Quitting`].
    ///
    /// [`Quitting`]: Self::Quitting
    Suspending,
    /// The person pressed, clicked or scrolled somewhere in the app, said now
    /// and then while they go on.
    Touched,
    /// This build's version, as the app starts.
    Version(String),
    /// The version of amux that is in place to restart into; none once there
    /// is none. Never said by an app that cannot be replaced.
    Update(Option<String>),
    /// Where the person's clock is: as the app starts, and when it moves.
    Zone(Zone),
    /// This app stopped the last time it ran, as the system wrote it down.
    /// Said once for each crash.
    Crashed(Vec<u8>),
    /// How listening goes, after [`Effect::Listen`].
    Hearing(Hearing),
    /// How a file being brought here goes, after [`Effect::CopyOut`].
    CopyOut {
        copy: ByteKey,
        said: CopySaid,
    },
    /// What became of an account, after [`Effect::SignIn`] or
    /// [`Effect::DeleteAccount`].
    Account(AccountNews),
    /// What the system lets the app see of the local network, as the app
    /// starts and whenever that changes.
    LocalNetwork(LocalNetwork),
    /// Whether the app may notify: as it starts, as it comes to the front
    /// (the person may have changed it in the system's settings), and after
    /// [`Effect::AskToNotify`].
    Notifying(Notifying),
    /// Where the push service reaches this device, after
    /// [`Effect::ReadPushToken`] or whenever it changes.
    PushToken(PushDevice),
    NotificationKey {
        host: Vec<u8>,
        key: NotificationKey,
    },
    Store(StoreNews),
    /// How a call the driver made to the account service went.
    Cloud {
        call: CloudCall,
        went: CloudWent,
    },
    /// How letting a device open secrets went, after [`Effect::LetIn`].
    LetIn {
        profile: ProfileId,
        to: Vec<u8>,
        went: LetInWent,
    },
    /// What has the keyboard now: taken for the request numbered `asked`,
    /// or put there by the person (`None`). Nothing having it is said too.
    Keys {
        at: Option<super::KeysTarget>,
        asked: Option<u64>,
    },
}

/// What came of letting a device open the person's secrets.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum LetInWent {
    /// It guards them now.
    Done,
    /// The person did not allow it, here where they were asked.
    SaidNo,
    Failed(String),
}

/// A time zone. It crosses from the platform by its IANA name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Zone(pub TimeZone);

impl Zone {
    /// Universal time for a name nobody knows.
    pub fn named(name: &str) -> Self {
        Self(TimeZone::get(name).unwrap_or(TimeZone::UTC))
    }
}

/// What the platform says of listening.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Hearing {
    Started,
    /// The whole of what it has heard so far, corrections included.
    Heard(String),
    Ended,
    /// The person allowed no microphone or no speech recognition.
    Denied,
    Unavailable,
}

/// A file's bytes, named by their SHA-256 as the agent's host names them.
#[derive(Clone, PartialEq, Eq)]
pub struct FileBytes {
    pub hash: Vec<u8>,
    pub bytes: Arc<[u8]>,
}

impl FileBytes {
    pub fn of(bytes: Vec<u8>) -> Self {
        use sha2::{Digest as _, Sha256};
        Self {
            hash: Sha256::digest(&bytes).to_vec(),
            bytes: bytes.into(),
        }
    }
}

impl std::fmt::Debug for FileBytes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} bytes", self.bytes.len())
    }
}

/// A rule that always holds, broken.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Broken(pub String);
