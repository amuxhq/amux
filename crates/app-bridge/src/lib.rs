//! The UniFFI bridge over the embedded runtime.
//!
//! One [`AmuxRuntime`] hosts the embedded installation, with one profile
//! per account. An [`AmuxProfile`] is the fleet and chats of one of its
//! profiles, opened for as long as it is on screen; each open chat is an
//! [`AmuxChat`]. View values cross directly as typed UniFFI records and
//! enums (zero JSON on the bridge).
//!
//! A profile's fleet and each open chat open with the whole of what they
//! show (`AmuxProfile::fleet_opening`, `AmuxChat::opening`); after that a
//! step hands over what moved in each as a delta, only what moved.
//!
//! Threads: the app owns the loop. The daemon cores step on whichever queue
//! calls [`AmuxRuntime::step`]; links, channels and gRPC run on one confined
//! Rust thread, which never calls into the app. Whenever something waits for
//! a step, the descriptor [`AmuxRuntime::wake_fd`] answers becomes readable
//! (or [`AmuxRuntime::wait_wake`] returns `1`), and the app steps when it
//! sees it. Reads return at once. An act that waits on the agent returns a
//! ticket at once, and its typed [`ActResult`] comes back from a later step
//! under that ticket, after the deltas of what it moved.

uniffi::setup_scaffolding!("amux_bridge");

mod account;
mod core;
#[cfg(unix)]
mod unix;

pub use core::{DeskApp, FileRead, attach_desk, desk_start};
use std::collections::{BTreeSet, HashMap};
use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock, Weak};

pub use app_embedded::{EdgeOverrides, EmbeddedRuntime, ProfileId, StartConfig};
use app_embedded::{Phone, ProfileView, UsageEvent};
use app_runtime::{AppRuntime, Chat, FilesSession, Wake};
use app_values::{
    AccountReply, AccountRequest, ActAnswer, ActResult, AddMachine, AddProgress, AddingMoved,
    AgentAct, AppUpdate, AskAnswer, AttachConfig, BridgeError, ChatDelta, ChatMoved, Draft,
    FilesMoved, FleetDelta, FleetMoved, Found, InstallOptions, Installed, InviteMoved,
    InviteProgress, Lifecycle, MachineSettings, NewAgent, OnboardingAnswer, OnboardingMoved,
    OnboardingState, PairProgress, PairTarget, PairingMoved, PurchaseSource, ReviewChange,
    ReviewChoice, ReviewOutcome, Roster, SettingsChange, SignInAnswer, SignInCodeView,
    SignInOfferOutcome, SignInOfferView, SignInOffersMoved, SshMachines, Stepped,
    TerminalCaptureOf, TerminalCopyOf, TerminalCursorRoom, TerminalHistoryLine, TerminalKeyPress,
    TerminalOutcome, TerminalPoint, TerminalRowKey, TerminalSelection, UpdateCheck, WaitingAsk,
};
pub use client::Surface;
use node::SourcePolicy;
use tokio::runtime::Handle;
use ui_state::AgentKey;
#[cfg(unix)]
use unix::StopLatch;
use wire::ByteKey;

/// An in-flight device sign-in (`InstallationService.SignIn`), kept outside
/// [`Shared`] so the task holds no strong reference to the transport owner and
/// [`AmuxRuntime::stop`] can always cancel and drain it cleanly.
struct ActiveSignIn {
    ticket: u64,
    cancel: tokio::sync::oneshot::Sender<()>,
    task: tokio::task::JoinHandle<()>,
}

struct RuntimeInner {
    shared: Arc<Shared>,
    watches: Vec<tokio::task::JoinHandle<()>>,
    sign_in: Arc<Mutex<Option<ActiveSignIn>>>,
}

/// The embedded installation and every profile it hosts.
#[derive(uniffi::Object)]
pub struct AmuxRuntime {
    inner: RwLock<Option<RuntimeInner>>,
    #[cfg(unix)]
    stop_latch: StopLatch,
}

impl Drop for AmuxRuntime {
    fn drop(&mut self) {
        self.stop();
    }
}

/// What the runtime, its profiles and its chats share.
struct Shared {
    phone: Phone,
    /// The profiles, managed the same way whether the installation is
    /// hosted here or is a daemon this app attached to.
    installation: client::Installation,
    outbox: Arc<Outbox>,
}

/// What a phone-only call answers on an app attached to a daemon.
const ATTACHED: &str = "an app attached to amux does not host its profiles; ask the daemon";

/// What a stopped runtime answers.
const STOPPED: &str = "the runtime has stopped";

/// What a closed profile answers.
const PROFILE_CLOSED: &str = "the profile is closed";

/// What a closed chat answers.
const CHAT_CLOSED: &str = "the chat is closed";

struct ProfileInner {
    profile: ProfileId,
    fleet: u64,
    shared: Arc<Shared>,
    app: Arc<AppRuntime>,
    offers: tokio::task::JoinHandle<()>,
    onboarding: Mutex<Option<tokio::task::JoinHandle<()>>>,
    /// The asks this app made, the codes it shows and the machines it adds,
    /// by ticket. Ending one withdraws the ask, puts the code away, or stops
    /// after the step under way.
    pairings: Mutex<HashMap<u64, tokio::task::JoinHandle<()>>>,
    /// Where what ssh asks of the machine added last is answered.
    ssh_replies: Mutex<Option<tokio::sync::mpsc::UnboundedSender<String>>>,
}

impl Drop for ProfileInner {
    fn drop(&mut self) {
        self.offers.abort();
        let onboarding = self
            .onboarding
            .get_mut()
            .unwrap_or_else(|p| p.into_inner())
            .take();
        let pairings = self.pairings.get_mut().unwrap_or_else(|p| p.into_inner());
        for task in onboarding
            .into_iter()
            .chain(pairings.drain().map(|(_, task)| task))
        {
            task.abort();
        }
    }
}

/// One profile's fleet and chats.
#[derive(uniffi::Object)]
pub struct AmuxProfile {
    fleet: u64,
    inner: RwLock<Option<ProfileInner>>,
}

impl Drop for AmuxProfile {
    fn drop(&mut self) {
        self.shutdown();
    }
}

struct ChatInner {
    chat: Arc<Chat>,
    fleet: u64,
    shared: Arc<Shared>,
}

/// One open chat.
#[derive(uniffi::Object)]
pub struct AmuxChat {
    id: u64,
    inner: RwLock<Option<ChatInner>>,
}

impl Drop for AmuxChat {
    fn drop(&mut self) {
        self.shutdown();
    }
}

struct FilesInner {
    files: Arc<FilesSession>,
    fleet: u64,
    shared: Arc<Shared>,
}

/// One look through a device's files. What it shows moves in the steps'
/// `files`; only a file itself is answered under a ticket.
#[derive(uniffi::Object)]
pub struct AmuxFiles {
    id: u64,
    inner: RwLock<Option<FilesInner>>,
}

impl Drop for AmuxFiles {
    fn drop(&mut self) {
        self.shutdown();
    }
}

impl Shared {
    fn embedded(&self) -> Option<&Arc<EmbeddedRuntime>> {
        self.phone.hosted()
    }

    fn handle(&self) -> &Handle {
        self.phone.handle()
    }

    /// Starts `act` on the transport and answers the ticket its result
    /// comes back under, from a later step.
    fn act<F>(&self, act: F) -> u64
    where
        F: Future<Output = ActResult> + Send + 'static,
    {
        self.outbox.act(self.handle(), act)
    }

    /// Starts an act that changes the profile list. The list as the act
    /// left it is posted before the act's answer, so the app holds it by
    /// the time it hears the answer.
    fn act_on_profiles<F>(&self, act: F) -> u64
    where
        F: Future<Output = ActResult> + Send + 'static,
    {
        let installation = self.installation.clone();
        let outbox = self.outbox.clone();
        self.act(async move {
            let answer = act.await;
            outbox.post_profiles(&installation).await;
            answer
        })
    }
}

/// What the transport left for the app's next step: which views moved,
/// and the answers to acts it started. Nothing here calls the app; each
/// change rings the wake descriptor instead.
struct Outbox {
    tickets: AtomicU64,
    fleets: AtomicU64,
    waiting: Mutex<Waiting>,
    /// The fleets and chats open, by the numbers deltas name them by (a
    /// fleet as chat 0): nothing closed is handed over again, however many
    /// of its acts are still in flight.
    open: Mutex<HashMap<(u64, u64), View>>,
    ring: Box<dyn Fn() + Send + Sync>,
}

#[derive(Clone)]
enum View {
    Fleet(Weak<AppRuntime>),
    Chat(Weak<Chat>),
    Files(Weak<FilesSession>),
}

#[derive(Default)]
struct Waiting {
    profiles: Option<Vec<ProfileView>>,
    /// The fleets (chat 0) and chats that moved.
    moved: BTreeSet<(u64, u64)>,
    /// Each open profile's sign-in offers, by fleet, when they moved.
    offers: std::collections::BTreeMap<u64, Vec<SignInOfferView>>,
    /// Each followed profile's setting up, by fleet, when it moved.
    onboarding: std::collections::BTreeMap<u64, OnboardingState>,
    /// The devices asking to pair with any profile, when they moved.
    asks: Option<Vec<WaitingAsk>>,
    /// Each ask this app made and each code it shows, by ticket, when it
    /// moved.
    pairing: std::collections::BTreeMap<u64, PairProgress>,
    invites: std::collections::BTreeMap<u64, InviteProgress>,
    adding: std::collections::BTreeMap<u64, AddProgress>,
    /// The browser approval code emitted by an in-flight device sign-in.
    sign_in_code: Option<SignInCodeView>,
    answers: Vec<ActAnswer>,
}

impl Outbox {
    fn post(&self, post: impl FnOnce(&mut Waiting)) {
        post(&mut self.waiting.lock().unwrap_or_else(|p| p.into_inner()));
        (self.ring)();
    }

    /// Posts the profile list as it stands now; a list that cannot be read
    /// is left for the profile stream to post.
    async fn post_profiles(&self, installation: &client::Installation) {
        if let Ok(profiles) = installation.list_profiles().await {
            self.post_listed(&profiles);
        }
    }

    fn post_listed(&self, profiles: &[wire::Profile]) {
        let views = profiles.iter().map(ProfileView::from).collect();
        self.post(|waiting| waiting.profiles = Some(views));
    }

    /// What waits for the app, each view that moved as its delta. Called
    /// inside the runtime, since reading a row can start a fetch.
    fn take(&self) -> Stepped {
        let waiting = std::mem::take(&mut *self.waiting.lock().unwrap_or_else(|p| p.into_inner()));
        let mut stepped = Stepped {
            profiles: waiting.profiles,
            answers: waiting.answers,
            sign_in_offers: waiting
                .offers
                .into_iter()
                .map(|(fleet, offers)| SignInOffersMoved { fleet, offers })
                .collect(),
            onboarding: waiting
                .onboarding
                .into_iter()
                .map(|(fleet, onboarding)| OnboardingMoved { fleet, onboarding })
                .collect(),
            pairing: waiting
                .pairing
                .into_iter()
                .map(|(ticket, progress)| PairingMoved { ticket, progress })
                .collect(),
            asks: waiting.asks,
            invites: waiting
                .invites
                .into_iter()
                .map(|(ticket, progress)| InviteMoved { ticket, progress })
                .collect(),
            adding: waiting
                .adding
                .into_iter()
                .map(|(ticket, progress)| AddingMoved { ticket, progress })
                .collect(),
            sign_in_code: waiting.sign_in_code,
            ..Stepped::default()
        };
        for (fleet, chat) in waiting.moved {
            let view = self
                .open
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .get(&(fleet, chat))
                .cloned();
            match view {
                Some(View::Fleet(app)) => {
                    if let Some(delta) = app.upgrade().and_then(|app| app.fleet_delta()) {
                        stepped.fleets.push(FleetMoved { fleet, delta });
                    }
                }
                Some(View::Chat(open)) => {
                    if let Some(delta) = open.upgrade().and_then(|open| open.delta()) {
                        stepped.chats.push(ChatMoved { fleet, delta });
                    }
                }
                Some(View::Files(open)) => {
                    if let Some(open) = open.upgrade() {
                        let delta = open.files().take();
                        stepped.files.push(FilesMoved { files: chat, delta });
                    }
                }
                None => {}
            }
        }
        stepped
    }

    fn post_offers(&self, fleet: u64, offers: Vec<SignInOfferView>) {
        self.post(|waiting| {
            waiting.offers.insert(fleet, offers);
        });
    }

    fn post_onboarding(&self, fleet: u64, onboarding: OnboardingState) {
        self.post(|waiting| {
            waiting.onboarding.insert(fleet, onboarding);
        });
    }

    fn post_pairing(&self, ticket: u64, progress: PairProgress) {
        self.post(|waiting| {
            waiting.pairing.insert(ticket, progress);
        });
    }

    fn post_invite(&self, ticket: u64, progress: InviteProgress) {
        self.post(|waiting| {
            waiting.invites.insert(ticket, progress);
        });
    }

    fn post_adding(&self, ticket: u64, progress: AddProgress) {
        self.post(|waiting| {
            waiting.adding.insert(ticket, progress);
        });
    }

    fn post_sign_in_code(&self, code: SignInCodeView) {
        self.post(|waiting| {
            waiting.sign_in_code = Some(code);
        });
    }

    fn redraw(&self, fleet: u64, chat: u64) {
        self.post(|waiting| {
            waiting.moved.insert((fleet, chat));
        });
    }

    fn opened(&self, fleet: u64, chat: u64, view: View) {
        self.open
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert((fleet, chat), view);
    }

    /// Closes a fleet with every chat of it, or one chat.
    fn close(&self, fleet: u64, chat: Option<u64>) {
        self.open
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .retain(|(of, open), _| *of != fleet || chat.is_some_and(|chat| *open != chat));
    }

    fn act<F>(self: &Arc<Self>, handle: &Handle, act: F) -> u64
    where
        F: Future<Output = ActResult> + Send + 'static,
    {
        let ticket = self.tickets.fetch_add(1, Ordering::SeqCst) + 1;
        let owed = Owed {
            outbox: self.clone(),
            ticket,
            answered: false,
        };
        handle.spawn(async move {
            let result = act.await;
            owed.answer(result);
        });
        ticket
    }
}

/// An act's one answer, owed from the moment the act is started. A stop
/// drops the acts still running; the drop answers for them, so whoever
/// waits on the app's side hears that the runtime has stopped rather than
/// nothing, ever.
struct Owed {
    outbox: Arc<Outbox>,
    ticket: u64,
    answered: bool,
}

impl Owed {
    fn answer(mut self, result: ActResult) {
        self.answered = true;
        let ticket = self.ticket;
        self.outbox
            .post(|waiting| waiting.answers.push(ActAnswer { ticket, result }));
    }
}

impl Drop for Owed {
    fn drop(&mut self) {
        if !self.answered {
            let ticket = self.ticket;
            self.outbox.post(|waiting| {
                waiting.answers.push(ActAnswer {
                    ticket,
                    result: ActResult::Err(STOPPED.to_owned()),
                })
            });
        }
    }
}

fn profile_id(profile: Option<&str>) -> Option<ProfileId> {
    profile?.parse().ok()
}

fn profile_result(profile: Result<wire::Profile, client::RpcError>) -> ActResult {
    match profile {
        Ok(profile) => ActResult::Profile(ProfileView::from(&profile)),
        Err(error) => ActResult::Err(error.to_string()),
    }
}

fn unit_result<E: std::fmt::Display>(result: Result<(), E>) -> ActResult {
    match result {
        Ok(()) => ActResult::Unit,
        Err(error) => ActResult::Err(error.to_string()),
    }
}

fn map_result<T, E: std::fmt::Display>(
    result: Result<T, E>,
    wrap: impl FnOnce(T) -> ActResult,
) -> ActResult {
    match result {
        Ok(value) => wrap(value),
        Err(error) => ActResult::Err(error.to_string()),
    }
}

/// Shared Tokio runtime for stateless blocking calls (account service,
/// desktop install, desktop update check), avoiding per-call runtime
/// creation.
pub(crate) fn shared_runtime() -> Result<&'static tokio::runtime::Runtime, String> {
    static RUNTIME: std::sync::OnceLock<Result<tokio::runtime::Runtime, String>> =
        std::sync::OnceLock::new();
    RUNTIME
        .get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .thread_name("amux-bridge-stateless")
                .enable_all()
                .build()
                .map_err(|error| error.to_string())
        })
        .as_ref()
        .map_err(Clone::clone)
}

// --- stateless free functions ----------------------------------------------

/// This build's version string, with a suffix when the build carries the
/// driving tools.
#[uniffi::export]
pub fn version() -> String {
    // The release audits refuse a library that contains the suffix, and
    // UniFFI writes doc comments into it, so the one above can't quote it.
    let mut version = node::version().to_owned();
    if cfg!(feature = "debug-tools") {
        version.push_str("+debug-tools");
    }
    version
}

/// Every byte this process has received from the hosts it reaches.
#[uniffi::export]
pub fn bytes_received() -> u64 {
    client::received_bytes() + node::socket::received_bytes()
}

/// How many recent chats setup would bring in with these repositories kept.
#[uniffi::export]
pub fn recent_chats_in(onboarding: app_values::OnboardingState, kept: Vec<String>) -> u32 {
    ui_view::recent_chats_in(&(&onboarding).into(), &kept)
}

#[uniffi::export]
pub fn agent_name_problem(name: String) -> Option<wire::AgentNameProblem> {
    ui_view::agent_name_problem(&name)
}

#[uniffi::export]
pub fn new_agent_settings(
    catalogue: wire::Catalogue,
    chosen: ui_view::NewAgentChoices,
) -> ui_view::SettingsView {
    ui_view::new_agent_settings(&catalogue, &chosen)
}

#[uniffi::export]
pub fn new_agent_pick(
    catalogue: wire::Catalogue,
    chosen: ui_view::NewAgentChoices,
    pick: ui_view::NewAgentPick,
) -> ui_view::NewAgentChoices {
    ui_view::new_agent_pick(&catalogue, &chosen, &pick)
}

#[uniffi::export]
pub fn onboarding_next(
    onboarding: OnboardingState,
    after: Option<ui_view::SetupStep>,
    run: ui_view::SetupRun,
) -> Option<ui_view::SetupStep> {
    ui_view::next_step(&wire::Onboarding::from(&onboarding), after, run)
}

#[uniffi::export]
pub fn form_problems(
    fields: Vec<ui_view::FormField>,
    values: Vec<ui_view::FormValue>,
) -> Vec<ui_view::FormProblem> {
    ui_view::form_problems(&fields, &values)
}

#[uniffi::export]
pub fn ask_init(
    spec: ui_view::AskSpec,
    kept: Option<ui_view::AskDraft>,
    preselect_recommended: bool,
) -> ui_view::AskTransition {
    ui_view::ask_draft_init(&spec, kept, preselect_recommended)
}

#[uniffi::export]
pub fn ask_reduce(
    spec: ui_view::AskSpec,
    draft: ui_view::AskDraft,
    event: ui_view::AskEvent,
) -> ui_view::AskTransition {
    ui_view::ask_reduce(&spec, &draft, event)
}

#[uniffi::export]
pub fn command_matches(
    commands: Vec<ui_view::CommandView>,
    draft: String,
) -> Vec<ui_view::CommandMatch> {
    ui_view::command_matches(&commands, &draft)
}

/// Whether any preview has a connection open, which a phone put away waits
/// on for a while before it suspends the runtime. The app does the waiting:
/// a [`Lifecycle`] input holds the runtime's one queue until it is carried
/// out, and a person back within the wait needs that queue.
#[uniffi::export]
pub fn previews_live() -> bool {
    app_runtime::previews_live()
}

/// The address a chat link opens at in the preview named `name`, when it
/// means the agent's machine.
#[uniffi::export]
pub fn preview_link(url: String, name: String) -> Option<String> {
    ui_view::preview_link(&url, &name)
}

/// The address an `.html` file at `path`, absolute on the agent's device,
/// opens at under `base` (the app's own scheme and host).
#[uniffi::export]
pub fn page_url(base: String, path: String) -> String {
    ui_view::page_url(&base, &path)
}

/// The absolute path a page's request names, from its URL's path.
#[uniffi::export]
pub fn page_path(url_path: String) -> Option<String> {
    ui_view::page_path(&url_path)
}

/// Whether a file link opens as a page rather than as source: an `.html`
/// file with no line named.
#[uniffi::export]
pub fn opens_as_page(link: ui_view::FileLink) -> bool {
    ui_view::opens_as_page(&link)
}

/// What a person typed into a preview's address field; none when it was
/// nothing.
#[uniffi::export]
pub fn typed_address(typed: String, name: String) -> Option<ui_view::TypedAddress> {
    ui_view::typed_address(&typed, &name)
}

/// A preview's address as its address bar shows it.
#[uniffi::export]
pub fn shown_address(url: String, name: String) -> String {
    ui_view::shown_address(&url, &name)
}

#[uniffi::export]
pub fn pastes_as_attachment(pasted: String) -> bool {
    ui_view::pastes_as_attachment(&pasted)
}

/// `draft` with `words` quoted at its end as every client quotes a reply:
/// `> ` lines between blank lines, the reply to be typed after them.
#[uniffi::export]
pub fn quote_reply(draft: String, words: String) -> String {
    ui_view::quoted(&draft, &words)
}

#[uniffi::export]
pub fn attachment_limit() -> u64 {
    ui_view::ATTACHMENT_SIZE_LIMIT as u64
}

#[uniffi::export]
pub fn install(options: InstallOptions) -> Result<Installed, BridgeError> {
    install_impl(options).map_err(BridgeError::from)
}

#[uniffi::export]
pub fn check_for_update(check: UpdateCheck) -> Result<Option<AppUpdate>, BridgeError> {
    check_for_update_impl(check).map_err(BridgeError::from)
}

#[uniffi::export]
pub fn account_request(request: AccountRequest) -> AccountReply {
    account::answer(request)
}

#[uniffi::export]
pub fn subscriptions_page(source: PurchaseSource) -> Option<String> {
    account::subscriptions_page(source).map(str::to_owned)
}

// --- startup and helpers ---------------------------------------------------

/// Starts the installation with its transport on a thread of its own and
/// its cores on the calling thread's queue; blocks, stepping them, until
/// every profile's store is open.
#[doc(hidden)]
pub fn start(
    config: &StartConfig,
    overrides: EdgeOverrides,
    surface: Surface,
) -> Result<AmuxRuntime, String> {
    let phone = Phone::start(config, overrides, Arc::new(client::SystemClock), surface)
        .map_err(|error| error.to_string())?;
    let installation = phone
        .embedded()
        .installation()
        .map_err(|error| error.to_string())?;
    serve(phone, installation)
}

/// Starts the installation from a [`StartConfig`], hosted by this app.
#[uniffi::export]
pub fn runtime_start(config: StartConfig) -> Result<Arc<AmuxRuntime>, BridgeError> {
    let overrides = overrides(&config).map_err(BridgeError::from)?;
    #[cfg(target_os = "android")]
    let surface = Surface::Android;
    #[cfg(not(target_os = "android"))]
    let surface = Surface::Ios;
    start(&config, overrides, surface)
        .map(Arc::new)
        .map_err(BridgeError::from)
}

/// Attaches to the daemon answering on `front_door` (`<root>/amux.sock`).
pub fn attach(front_door: &std::path::Path) -> Result<AmuxRuntime, String> {
    let phone = Phone::attached().map_err(|error| error.to_string())?;
    let door = front_door.to_owned();
    let installation = phone
        .wait(async move { client::Installation::connect(&door, Surface::Mac).await })
        .ok_or(STOPPED)?
        .map_err(|error| format!("amux is not answering on {}: {error}", front_door.display()))?;
    serve(phone, installation)
}

/// Attaches to amux on this machine from an [`AttachConfig`].
#[uniffi::export]
pub fn runtime_attach(config: AttachConfig) -> Result<Arc<AmuxRuntime>, BridgeError> {
    attach_impl(config).map(Arc::new).map_err(BridgeError::from)
}

fn attach_impl(config: AttachConfig) -> Result<AmuxRuntime, String> {
    attach(&front_door(config)?)
}

/// Where amux on this machine answers.
#[cfg(not(any(target_os = "ios", target_os = "android")))]
fn front_door(config: AttachConfig) -> Result<std::path::PathBuf, String> {
    let path = config.config.as_deref().map(std::path::Path::new);
    installer::front_door(path).map_err(|error| error.to_string())
}

#[cfg(any(target_os = "ios", target_os = "android"))]
fn front_door(_: AttachConfig) -> Result<std::path::PathBuf, String> {
    Err("only a desktop app attaches to amux".to_owned())
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
fn install_impl(options: InstallOptions) -> Result<Installed, String> {
    let runtime = shared_runtime()?;
    let options = installer::Options {
        config: options.config.map(std::path::PathBuf::from),
        ..installer::Options::default()
    };
    let outcome = runtime
        .block_on(installer::ensure(&options, |_| {}))
        .map_err(|error| error.to_string())?;
    Ok(match outcome {
        installer::Outcome::Running => Installed::Running,
        installer::Outcome::Started => Installed::Started,
        installer::Outcome::Installed { version } => Installed::Installed { version },
    })
}

#[cfg(any(target_os = "ios", target_os = "android"))]
fn install_impl(_: InstallOptions) -> Result<Installed, String> {
    Err("only a desktop app installs amux".to_owned())
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
fn check_for_update_impl(check: UpdateCheck) -> Result<Option<AppUpdate>, String> {
    let runtime = shared_runtime()?;
    let options = installer::update::Options {
        config: check.config.map(std::path::PathBuf::from),
        current: check.current,
        dir: std::path::PathBuf::from(check.dir),
    };
    let staged = runtime
        .block_on(installer::update::check(&options))
        .map_err(|error| error.to_string())?;
    Ok(staged.map(|staged| AppUpdate {
        version: staged.version,
        app: staged.app.to_string_lossy().into_owned(),
    }))
}

#[cfg(any(target_os = "ios", target_os = "android"))]
fn check_for_update_impl(_: UpdateCheck) -> Result<Option<AppUpdate>, String> {
    Err("only the Mac app updates itself".to_owned())
}

const RESUBSCRIBE_FIRST: std::time::Duration = std::time::Duration::from_millis(250);
const RESUBSCRIBE_MOST: std::time::Duration = std::time::Duration::from_secs(5);

async fn follow<T, Opened>(
    mut open: impl FnMut() -> Opened,
    mut each: impl FnMut(T),
) -> std::convert::Infallible
where
    Opened: Future<Output = Result<client::EventStream<T>, client::RpcError>>,
{
    use futures_util::StreamExt as _;
    let mut pause = RESUBSCRIBE_FIRST;
    loop {
        if let Ok(mut stream) = open().await {
            while let Some(Ok(now)) = stream.next().await {
                each(now);
                pause = RESUBSCRIBE_FIRST;
            }
        }
        tokio::time::sleep(pause).await;
        pause = (pause * 2).min(RESUBSCRIBE_MOST);
    }
}

/// Why a pairing call came to nothing.
fn pair_end(error: &client::RpcError) -> ui_view::PairEnd {
    match error.pairing() {
        Some(error) => ui_view::PairEnd::of(&error),
        None => ui_view::PairEnd::Failed {
            words: error.to_string(),
        },
    }
}

fn serve(phone: Phone, installation: client::Installation) -> Result<AmuxRuntime, String> {
    #[cfg(unix)]
    let stop_latch = StopLatch::new()?;
    let outbox = Arc::new(Outbox {
        tickets: AtomicU64::new(0),
        fleets: AtomicU64::new(0),
        waiting: Mutex::new(Waiting::default()),
        open: Mutex::new(HashMap::new()),
        ring: Box::new(phone.bell()),
    });
    let watching = installation.clone();
    let mut moves = phone
        .wait(async move { watching.subscribe_profiles().await })
        .ok_or(STOPPED)?
        .map_err(|error| error.to_string())?;
    let listing = installation.clone();
    let listed = phone
        .wait(async move { listing.list_profiles().await })
        .ok_or(STOPPED)?
        .map_err(|error| error.to_string())?;
    outbox.post_listed(&listed);
    let posting = outbox.clone();
    let resubscribing = installation.clone();
    let watch = phone.handle().spawn(async move {
        use futures_util::StreamExt as _;
        let mut pause = RESUBSCRIBE_FIRST;
        loop {
            while let Some(Ok(moved)) = moves.next().await {
                posting.post_listed(&moved.profiles);
                pause = RESUBSCRIBE_FIRST;
            }
            loop {
                tokio::time::sleep(pause).await;
                pause = (pause * 2).min(RESUBSCRIBE_MOST);
                if let Ok(again) = resubscribing.subscribe_profiles().await {
                    moves = again;
                    break;
                }
            }
        }
    });
    let (asking, posting) = (installation.clone(), outbox.clone());
    let asks = phone.handle().spawn(async move {
        follow(
            || asking.subscribe_asks(),
            |asks: Vec<wire::WaitingAsk>| {
                let asks = asks.into_iter().map(WaitingAsk::from).collect();
                posting.post(|waiting| waiting.asks = Some(asks));
            },
        )
        .await;
    });
    Ok(AmuxRuntime {
        inner: RwLock::new(Some(RuntimeInner {
            shared: Arc::new(Shared {
                phone,
                installation,
                outbox,
            }),
            watches: vec![watch, asks],
            sign_in: Arc::new(Mutex::new(None)),
        })),
        #[cfg(unix)]
        stop_latch,
    })
}

fn open_profile_inner(inner: &RuntimeInner, profile: ProfileId) -> Result<AmuxProfile, String> {
    let shared = inner.shared.clone();
    let installation = shared.installation.clone();
    let clock: Arc<dyn client::Clock> = match shared.embedded() {
        Some(embedded) => embedded.clock(),
        None => Arc::new(client::SystemClock),
    };
    let outbox = shared.outbox.clone();
    let fleet = outbox.fleets.fetch_add(1, Ordering::SeqCst) + 1;
    let app = shared
        .phone
        .wait(async move {
            let host_wake = Arc::new(move |moved: Wake| {
                let chat = match moved {
                    Wake::Fleet => 0,
                    Wake::Chat(id) | Wake::Files(id) => id,
                };
                outbox.redraw(fleet, chat)
            });
            let listed = installation
                .list_profiles()
                .await
                .map_err(|error| error.to_string())?;
            let described = listed
                .iter()
                .find(|listed| listed.id == profile.as_bytes())
                .ok_or_else(|| format!("the installation hosts no profile {profile}"))?;
            let client = installation
                .open_profile(described)
                .await
                .map_err(|error| error.to_string())?;
            let host = client
                .admin()
                .get_device_identity()
                .await
                .map_err(|error| error.to_string())?
                .host_id;
            AppRuntime::open(client, clock, host, host_wake)
                .await
                .map_err(|error| error.to_string())
        })
        .ok_or(STOPPED)??;
    let app = Arc::new(app);
    shared
        .outbox
        .opened(fleet, 0, View::Fleet(Arc::downgrade(&app)));
    let (watching, posting) = (app.client().admin(), shared.outbox.clone());
    let offers = shared.phone.handle().spawn(async move {
        follow(
            || watching.subscribe_sign_in_offers(),
            |now: wire::SubscribeSignInOffersResponse| {
                posting.post_offers(
                    fleet,
                    now.offers.iter().map(SignInOfferView::from).collect(),
                );
            },
        )
        .await;
    });
    Ok(AmuxProfile {
        fleet,
        inner: RwLock::new(Some(ProfileInner {
            profile,
            fleet,
            shared,
            app,
            offers,
            onboarding: Mutex::new(None),
            pairings: Mutex::new(HashMap::new()),
            ssh_replies: Mutex::new(None),
        })),
    })
}

fn overrides(config: &StartConfig) -> Result<EdgeOverrides, String> {
    let mut overrides = EdgeOverrides {
        published: !cfg!(debug_assertions) && !cfg!(feature = "debug-tools"),
        ..EdgeOverrides::default()
    };
    if cfg!(feature = "debug-tools")
        && let Some(bind) = config.lan_bind_addr()?
    {
        overrides.lan_bind = bind;
    }
    if cfg!(feature = "debug-tools") {
        overrides.cloud.relay_tcp = config.relay_tcp_addr()?;
        if let (Some(addr), Some(root)) = (config.relay_quic_addr()?, &config.relay_root)
            && let Some(der) = from_hex(root)
        {
            overrides.cloud.relay_quic = node::RelayQuic::trusting(addr, der).ok();
        }
    }
    Ok(overrides)
}

fn from_hex(hex: &str) -> Option<Vec<u8>> {
    (0..hex.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(hex.get(at..at + 2)?, 16).ok())
        .collect()
}

// --- AmuxRuntime -----------------------------------------------------------

impl AmuxRuntime {
    fn with_inner<T>(&self, f: impl FnOnce(&RuntimeInner) -> T) -> Option<T> {
        let guard = self.inner.read().unwrap_or_else(|p| p.into_inner());
        guard.as_ref().map(f)
    }

    /// The installation hosted in process; none when attached. For tests.
    #[doc(hidden)]
    pub fn embedded(&self) -> Option<Arc<EmbeddedRuntime>> {
        self.with_inner(|inner| inner.shared.embedded().cloned())
            .flatten()
    }

    /// The transport runtime handle. For tests.
    #[doc(hidden)]
    pub fn handle(&self) -> Option<Handle> {
        self.with_inner(|inner| inner.shared.handle().clone())
    }

    fn start_act<F>(&self, act: F) -> u64
    where
        F: Future<Output = ActResult> + Send + 'static,
    {
        self.with_inner(|inner| inner.shared.act(act)).unwrap_or(0)
    }

    fn profile_act<F, Fut>(&self, profile: &str, act: F) -> u64
    where
        F: FnOnce(Arc<EmbeddedRuntime>, ProfileId) -> Fut,
        Fut: Future<Output = ActResult> + Send + 'static,
    {
        self.with_inner(
            |inner| match (profile_id(Some(profile)), inner.shared.embedded()) {
                (Some(profile), Some(embedded)) => inner.shared.act(act(embedded.clone(), profile)),
                (None, _) => inner
                    .shared
                    .act(async { ActResult::Err("the profile is not a profile id".into()) }),
                (_, None) => inner.shared.act(async { ActResult::Err(ATTACHED.into()) }),
            },
        )
        .unwrap_or(0)
    }

    fn profile_act_on_profiles<F, Fut>(&self, profile: &str, act: F) -> u64
    where
        F: FnOnce(client::Installation, ProfileId) -> Fut,
        Fut: Future<Output = ActResult> + Send + 'static,
    {
        self.with_inner(|inner| match profile_id(Some(profile)) {
            Some(profile) => inner
                .shared
                .act_on_profiles(act(inner.shared.installation.clone(), profile)),
            None => inner
                .shared
                .act(async { ActResult::Err("the profile is not a profile id".into()) }),
        })
        .unwrap_or(0)
    }
}

#[uniffi::export]
impl AmuxRuntime {
    /// A descriptor that becomes readable whenever something waits for [`Self::step`],
    /// or `-1` once stopped.
    pub fn wake_fd(&self) -> i32 {
        self.with_inner(|inner| inner.shared.phone.wake_fd())
            .unwrap_or(-1)
    }

    /// Waits for the wake descriptor or `timeout_ms` (`-1` forever):
    /// `1` when readable, `0` on timeout/signal, `-1` once stopped or interrupted.
    pub fn wait_wake(&self, timeout_ms: i32) -> i32 {
        #[cfg(unix)]
        {
            self.with_inner(|inner| {
                let fd = inner.shared.phone.wake_fd();
                self.stop_latch.wait(fd, timeout_ms)
            })
            .unwrap_or(-1)
        }
        #[cfg(not(unix))]
        {
            let _ = timeout_ms;
            -1
        }
    }

    /// Wakes any thread blocked in [`Self::wait_wake`], returning `-1`.
    pub fn interrupt_wake(&self) {
        #[cfg(unix)]
        self.stop_latch.set();
    }

    /// Makes [`Self::wake_fd`] readable from any thread.
    pub fn ring(&self) {
        self.with_inner(|inner| inner.shared.phone.ring());
    }

    /// Steps every input waiting for the cores on the calling queue, then
    /// returns what moved. Returns `None` once stopped.
    pub fn step(&self) -> Option<Stepped> {
        self.with_inner(|inner| {
            inner.shared.phone.step();
            let _entered = inner.shared.handle().enter();
            inner.shared.outbox.take()
        })
    }

    /// Feeds a [`Lifecycle`] input; blocks, stepping the cores, until carried out.
    pub fn feed(&self, input: Lifecycle) -> Result<(), BridgeError> {
        let Some(shared) = self.with_inner(|inner| inner.shared.clone()) else {
            return Err(BridgeError::from(STOPPED));
        };
        let Some(embedded) = shared.embedded().cloned() else {
            return Ok(());
        };
        match input {
            Lifecycle::Foreground | Lifecycle::Woken => {
                if input == Lifecycle::Foreground {
                    let _entered = shared.handle().enter();
                    embedded.client_opened();
                }
                shared
                    .phone
                    .wait(async move {
                        embedded.resume().await;
                        app_runtime::previews_resume();
                    })
                    .ok_or_else(|| BridgeError::from(STOPPED))?;
            }
            Lifecycle::Background => {
                shared
                    .phone
                    .wait(async move { embedded.flush_analytics().await })
                    .ok_or_else(|| BridgeError::from(STOPPED))?;
            }
            Lifecycle::Suspending => {
                shared
                    .phone
                    .wait(async move {
                        app_runtime::previews_suspend();
                        embedded.suspend().await;
                        embedded.flush_analytics().await;
                        embedded.checkpoint().await
                    })
                    .ok_or_else(|| BridgeError::from(STOPPED))?
                    .map_err(|error| BridgeError::from(error.to_string()))?;
            }
            Lifecycle::NetworkChanged => {
                shared
                    .phone
                    .wait(async move { embedded.network_changed().await })
                    .ok_or_else(|| BridgeError::from(STOPPED))?
                    .map_err(|error| BridgeError::from(error.to_string()))?;
            }
        }
        Ok(())
    }

    /// Stops the installation: flushes every profile's store and ends its transport.
    pub fn stop(&self) {
        #[cfg(unix)]
        self.stop_latch.set();
        let Some(mut inner) = self.inner.write().unwrap_or_else(|p| p.into_inner()).take() else {
            return;
        };
        if let Some(active) = inner
            .sign_in
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take()
        {
            let _ = active.cancel.send(());
            active.task.abort();
            let _ = inner.shared.phone.wait(async move {
                let _ = active.task.await;
            });
        }
        for watch in inner.watches.drain(..) {
            watch.abort();
            let _ = inner.shared.phone.wait(async move {
                let _ = watch.await;
            });
        }
        if let Some(shared) = Arc::into_inner(inner.shared) {
            shared.phone.stop();
        }
    }

    /// Opens a profile's fleet by its id string.
    pub fn open_profile(&self, profile: String) -> Result<Arc<AmuxProfile>, BridgeError> {
        let profile = profile_id(Some(&profile))
            .ok_or_else(|| BridgeError::from("the profile is not a profile id"))?;
        self.with_inner(|inner| open_profile_inner(inner, profile))
            .ok_or_else(|| BridgeError::from(STOPPED))?
            .map(Arc::new)
            .map_err(BridgeError::from)
    }

    // --- synchronous runtime requests ---

    pub fn list_sources(&self, profile: Option<String>) {
        self.with_inner(|inner| {
            let shown = profile_id(profile.as_deref());
            let _entered = inner.shared.handle().enter();
            if let Some(embedded) = inner.shared.embedded() {
                embedded.list_sources(shown);
            }
        });
    }

    pub fn source_policy_listed(&self, profile: String) -> bool {
        self.with_inner(|inner| {
            profile_id(Some(&profile)).is_some_and(|profile| {
                inner.shared.embedded().is_some_and(|embedded| {
                    embedded.source_policy(profile).ok() == Some(SourcePolicy::Listed)
                })
            })
        })
        .unwrap_or(false)
    }

    pub fn discovered(&self, found: Vec<Found>) {
        self.with_inner(|inner| {
            let _entered = inner.shared.handle().enter();
            if let Some(embedded) = inner.shared.embedded() {
                embedded.discovered(found);
            }
        });
    }

    pub fn set_telemetry(&self, on: bool) {
        self.with_inner(|inner| {
            if let Some(embedded) = inner.shared.embedded() {
                embedded.set_telemetry(on);
            }
        });
    }

    pub fn set_auto_reports(&self, on: bool) {
        self.with_inner(|inner| {
            if let Some(embedded) = inner.shared.embedded() {
                embedded.set_auto_reports(on);
            }
        });
    }

    pub fn record(&self, profile: Option<String>, event: UsageEvent) {
        self.with_inner(|inner| {
            if let Some(embedded) = inner.shared.embedded() {
                embedded.record(profile_id(profile.as_deref()), event);
            }
        });
    }

    pub fn cancel_sign_in(&self) {
        self.with_inner(|inner| {
            if let Some(active) = inner
                .sign_in
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .take()
            {
                let _ = active.cancel.send(());
            }
        });
    }

    // --- asynchronous runtime acts ---

    pub fn create_profile(&self) -> u64 {
        self.with_inner(|inner| {
            let installation = inner.shared.installation.clone();
            inner.shared.act_on_profiles(async move {
                profile_result(
                    installation
                        .create_profile(wire::CreateProfileRequest::default())
                        .await,
                )
            })
        })
        .unwrap_or(0)
    }

    pub fn delete_profile(&self, profile: String) -> u64 {
        self.profile_act_on_profiles(&profile, |installation, profile| async move {
            unit_result(
                installation
                    .delete_profile(wire::DeleteProfileRequest {
                        profile_id: profile.as_bytes().to_vec(),
                    })
                    .await,
            )
        })
    }

    pub fn bind(&self, profile: Option<String>, cloud_url: String, session_token: String) -> u64 {
        self.with_inner(|inner| {
            let installation = inner.shared.installation.clone();
            inner.shared.act_on_profiles(async move {
                let profile = match profile.map(|named| named.parse::<ProfileId>()) {
                    None => None,
                    Some(Ok(profile)) => Some(profile),
                    Some(Err(_)) => {
                        return ActResult::Err("the profile is not a profile id".into());
                    }
                };
                profile_result(
                    installation
                        .bind_profile(wire::BindProfileRequest {
                            profile_id: profile.map(|profile| profile.as_bytes().to_vec()),
                            cloud_url,
                            session_token,
                            adopt_non_pristine: profile.is_some(),
                        })
                        .await,
                )
            })
        })
        .unwrap_or(0)
    }

    pub fn sign_in(&self, profile: Option<String>, cloud_url: Option<String>) -> u64 {
        use futures_util::{FutureExt as _, StreamExt as _};
        use wire::sign_in_event::Of;

        self.cancel_sign_in();
        self.with_inner(|inner| {
            let url = cloud_url.unwrap_or_default();
            let installation = inner.shared.installation.clone();
            let outbox = inner.shared.outbox.clone();
            let ticket = outbox.tickets.fetch_add(1, Ordering::SeqCst) + 1;
            let (cancel_tx, mut cancel_rx) = tokio::sync::oneshot::channel();

            let owed = Owed {
                outbox: outbox.clone(),
                ticket,
                answered: false,
            };
            let sign_in_slot = inner.sign_in.clone();
            let task = inner.shared.handle().spawn(async move {
                let result: ActResult = async {
                    let profile = match profile.map(|named| named.parse::<ProfileId>()) {
                        None => None,
                        Some(Ok(profile)) => Some(profile),
                        Some(Err(_)) => {
                            return ActResult::Err("the profile is not a profile id".into());
                        }
                    };
                    let request = wire::SignInRequest {
                        profile_id: profile.map(|profile| profile.as_bytes().to_vec()),
                        cloud_url: url,
                        adopt_non_pristine: profile.is_some(),
                    };
                    let mut events = tokio::select! {
                        biased;
                        _ = &mut cancel_rx => return ActResult::Err("cancelled".into()),
                        started = installation.sign_in(request) => match started {
                            Ok(events) => events,
                            Err(error) => return ActResult::Err(error.to_string()),
                        },
                    };
                    loop {
                        let next = tokio::select! {
                            biased;
                            _ = &mut cancel_rx => {
                                if let Some(Some(Ok(wire::SignInEvent {
                                    of: Some(Of::SignedIn(bound)),
                                }))) = events.next().now_or_never()
                                {
                                    outbox.post_profiles(&installation).await;
                                    return ActResult::Profile(ProfileView::from(&bound));
                                }
                                return ActResult::Err("cancelled".into());
                            }
                            item = events.next() => item,
                        };
                        match next {
                            Some(Ok(wire::SignInEvent {
                                of: Some(Of::Code(code)),
                            })) => {
                                outbox.post_sign_in_code(SignInCodeView {
                                    ticket,
                                    verification_uri: code.verification_uri,
                                    verification_uri_complete: code.verification_uri_complete,
                                    user_code: code.user_code,
                                    expires_at_ms: code.expires_at_ms,
                                });
                            }
                            Some(Ok(wire::SignInEvent {
                                of: Some(Of::Adopt(asked)),
                            })) => {
                                if let Err(error) = installation
                                    .answer_sign_in(wire::AnswerSignInRequest {
                                        sign_in_id: asked.sign_in_id,
                                        adopt: true,
                                    })
                                    .await
                                {
                                    return ActResult::Err(error.to_string());
                                }
                            }
                            Some(Ok(wire::SignInEvent {
                                of: Some(Of::SignedIn(bound)),
                            })) => {
                                outbox.post_profiles(&installation).await;
                                return ActResult::Profile(ProfileView::from(&bound));
                            }
                            Some(Ok(_)) => {}
                            Some(Err(error)) => return ActResult::Err(error.to_string()),
                            None => {
                                return ActResult::Err(
                                    "the sign-in ended before it finished".into(),
                                );
                            }
                        }
                    }
                }
                .await;
                let mut guard = sign_in_slot.lock().unwrap_or_else(|p| p.into_inner());
                if guard.as_ref().is_some_and(|active| active.ticket == ticket) {
                    guard.take();
                }
                drop(guard);
                owed.answer(result);
            });
            *inner.sign_in.lock().unwrap_or_else(|p| p.into_inner()) = Some(ActiveSignIn {
                ticket,
                cancel: cancel_tx,
                task,
            });
            ticket
        })
        .unwrap_or(0)
    }

    pub fn sign_out(&self, profile: String) -> u64 {
        self.profile_act_on_profiles(&profile, |installation, profile| async move {
            let signed_out = async {
                let listed = installation.list_profiles().await?;
                let described = listed
                    .iter()
                    .find(|listed| listed.id == profile.as_bytes())
                    .ok_or_else(|| {
                        client::RpcError::Refused(wire::Error::new(
                            wire::ErrorCode::NotFound,
                            format!("no profile {profile}"),
                        ))
                    })?;
                installation
                    .open_profile(described)
                    .await?
                    .admin()
                    .sign_out()
                    .await?;
                let listed = installation.list_profiles().await?;
                listed
                    .into_iter()
                    .find(|listed| listed.id == profile.as_bytes())
                    .ok_or_else(|| {
                        client::RpcError::Refused(wire::Error::new(
                            wire::ErrorCode::NotFound,
                            format!("no profile {profile}"),
                        ))
                    })
            };
            profile_result(signed_out.await)
        })
    }

    pub fn trusting_profiles(&self, host_id: ByteKey) -> u64 {
        let Some(embedded) = self.embedded() else {
            return self.start_act(async { ActResult::Err(ATTACHED.into()) });
        };
        self.start_act(async move {
            map_result(
                embedded.trusting(&host_id).map(|profiles| {
                    profiles
                        .iter()
                        .map(ProfileId::to_string)
                        .collect::<Vec<_>>()
                }),
                ActResult::Strings,
            )
        })
    }

    /// Answers the ask `token` names in `profile`, on either side of it. A
    /// yes is answered once the two are paired, or are not going to be.
    pub fn answer_ask(&self, profile: String, token: ByteKey, answer: AskAnswer) -> u64 {
        let Some(id) = profile_id(Some(&profile)) else {
            return self
                .start_act(async { ActResult::Err("the profile is not a profile id".into()) });
        };
        let Some(installation) = self.with_inner(|inner| inner.shared.installation.clone()) else {
            return 0;
        };
        self.start_act(async move {
            match installation
                .answer_ask(id.as_bytes(), token.0, answer.into())
                .await
            {
                Ok(()) => ActResult::Unit,
                Err(error) => ActResult::PairEnded(pair_end(&error)),
            }
        })
    }

    pub fn access_token(&self, profile: String) -> u64 {
        self.profile_act(&profile, |embedded, profile| async move {
            map_result(embedded.access_token(profile).await, ActResult::Bearer)
        })
    }

    pub fn host_id(&self, profile: String) -> u64 {
        self.profile_act(&profile, |embedded, profile| async move {
            map_result(embedded.host_id(profile).map(ByteKey), ActResult::Bytes)
        })
    }

    pub fn want_notifications(&self, profile: String, key: Option<ByteKey>) -> u64 {
        self.profile_act(&profile, |embedded, profile| async move {
            unit_result(embedded.want_notifications(profile, key.map(|k| k.0)))
        })
    }

    pub fn refresh_entitlement(&self, profile: String) -> u64 {
        self.profile_act(&profile, |embedded, profile| async move {
            unit_result(embedded.refresh_entitlement(profile).await)
        })
    }

    pub fn settings(&self) -> u64 {
        self.with_inner(|inner| {
            let installation = inner.shared.installation.clone();
            inner.shared.act(async move {
                map_result(
                    installation
                        .get_settings()
                        .await
                        .map(|settings| MachineSettings::from(&settings)),
                    ActResult::Settings,
                )
            })
        })
        .unwrap_or(0)
    }

    pub fn update_settings(&self, change: SettingsChange) -> u64 {
        self.with_inner(|inner| {
            let installation = inner.shared.installation.clone();
            inner.shared.act(async move {
                map_result(
                    installation
                        .update_settings(change.into())
                        .await
                        .map(|settings| MachineSettings::from(&settings)),
                    ActResult::Settings,
                )
            })
        })
        .unwrap_or(0)
    }

    pub fn web_sign_in_link(&self, profile: String, path: String) -> u64 {
        let profile = profile_id(Some(&profile));
        self.with_inner(|inner| {
            let installation = inner.shared.installation.clone();
            inner.shared.act(async move {
                let Some(profile) = profile else {
                    return ActResult::Err("the profile is not a profile id".into());
                };
                map_result(
                    installation
                        .web_sign_in_link(wire::WebSignInLinkRequest {
                            profile_id: profile.as_bytes().to_vec(),
                            path,
                        })
                        .await,
                    ActResult::Text,
                )
            })
        })
        .unwrap_or(0)
    }
}

// --- AmuxProfile -----------------------------------------------------------

impl AmuxProfile {
    fn with_inner<T>(&self, f: impl FnOnce(&ProfileInner) -> T) -> Option<T> {
        let guard = self.inner.read().unwrap_or_else(|p| p.into_inner());
        guard.as_ref().map(f)
    }

    /// Runs an ask or a code on show until it ends or `stop_pairing` ends
    /// it, under the ticket answered.
    fn hold_pairing<Held>(&self, hold: impl FnOnce(client::Admin, Arc<Outbox>, u64) -> Held) -> u64
    where
        Held: Future<Output = ()> + Send + 'static,
    {
        self.with_inner(|inner| {
            let outbox = inner.shared.outbox.clone();
            let ticket = outbox.tickets.fetch_add(1, Ordering::SeqCst) + 1;
            let held = hold(inner.app.client().admin(), outbox, ticket);
            let mut pairings = inner.pairings.lock().unwrap_or_else(|p| p.into_inner());
            pairings.retain(|_, task| !task.is_finished());
            pairings.insert(ticket, inner.shared.handle().spawn(held));
            ticket
        })
        .unwrap_or(0)
    }

    /// An act on the profile's administration.
    fn admin_act<F: Future<Output = ActResult> + Send + 'static>(
        &self,
        act: impl FnOnce(client::Admin) -> F,
    ) -> u64 {
        match self.with_inner(|inner| inner.app.client().admin()) {
            Some(admin) => self.start_act(act(admin)),
            None => 0,
        }
    }

    fn start_act<F>(&self, act: F) -> u64
    where
        F: Future<Output = ActResult> + Send + 'static,
    {
        self.with_inner(|inner| {
            let outbox = inner.shared.outbox.clone();
            let fleet = inner.fleet;
            inner.shared.act(async move {
                let answer = act.await;
                outbox.redraw(fleet, 0);
                answer
            })
        })
        .unwrap_or(0)
    }
}

#[uniffi::export]
impl AmuxProfile {
    /// The number deltas name this fleet by.
    pub fn fleet_id(&self) -> u64 {
        self.fleet
    }

    /// Closes the profile's fleet. Close its chats first.
    pub fn shutdown(&self) {
        let Some(inner) = self.inner.write().unwrap_or_else(|p| p.into_inner()).take() else {
            return;
        };
        inner.shared.outbox.close(inner.fleet, None);
        let shared = inner.shared.clone();
        let _entered = shared.handle().enter();
        drop(inner);
    }

    /// Opens a chat on a fleet agent.
    pub fn open_chat(&self, agent: AgentKey) -> Result<Arc<AmuxChat>, BridgeError> {
        let Some((app, shared, fleet)) =
            self.with_inner(|inner| (inner.app.clone(), inner.shared.clone(), inner.fleet))
        else {
            return Err(BridgeError::from(PROFILE_CLOSED));
        };
        let chat = shared
            .phone
            .wait(async move { app.open_chat(&agent).await })
            .ok_or_else(|| BridgeError::from(STOPPED))?
            .map_err(|error| BridgeError::from(error.to_string()))?;
        let id = chat.id();
        shared
            .outbox
            .opened(fleet, id, View::Chat(Arc::downgrade(&chat)));
        Ok(Arc::new(AmuxChat {
            id,
            inner: RwLock::new(Some(ChatInner {
                chat,
                fleet,
                shared,
            })),
        }))
    }

    /// Looks through the files of `agent`'s folder on its device, with what
    /// it changed marked; or with no agent, the device `host_id`'s own files
    /// from its home.
    pub fn open_files(
        &self,
        host_id: ByteKey,
        agent: Option<AgentKey>,
    ) -> Result<Arc<AmuxFiles>, BridgeError> {
        self.with_inner(|inner| {
            let _entered = inner.shared.handle().enter();
            let files = inner.app.open_files(&host_id, agent.as_ref());
            let id = files.id();
            let view = View::Files(Arc::downgrade(&files));
            inner.shared.outbox.opened(inner.fleet, id, view);
            Arc::new(AmuxFiles {
                id,
                inner: RwLock::new(Some(FilesInner {
                    files,
                    fleet: inner.fleet,
                    shared: inner.shared.clone(),
                })),
            })
        })
        .ok_or_else(|| BridgeError::from(PROFILE_CLOSED))
    }

    /// Writes a person's report around the dump at `dump_path` and sends it.
    pub fn submit_report(&self, dump_path: String, header: Vec<u8>, frame: Vec<u8>) -> u64 {
        let Some(app) = self.with_inner(|inner| inner.app.clone()) else {
            return 0;
        };
        self.start_act(async move {
            map_result(
                app.submit_report(dump_path, header, frame).await,
                ActResult::ReportSent,
            )
        })
    }

    /// Hands over one of MetricKit's crash diagnostics about this app.
    pub fn report_crash(&self, diagnostic: Vec<u8>) -> u64 {
        let Some(app) = self.with_inner(|inner| inner.app.clone()) else {
            return 0;
        };
        self.start_act(async move {
            map_result(app.report_crash(diagnostic).await, ActResult::CrashKept)
        })
    }

    /// Sends a crash `report_crash` kept.
    pub fn send_crash(&self, report_path: String) -> u64 {
        let Some(app) = self.with_inner(|inner| inner.app.clone()) else {
            return 0;
        };
        self.start_act(async move {
            map_result(app.send_crash(report_path).await, ActResult::ReportSent)
        })
    }

    // --- synchronous profile requests ---

    pub fn fleet_opening(&self) -> Result<FleetDelta, BridgeError> {
        self.with_inner(|inner| inner.app.fleet_opening())
            .ok_or_else(|| BridgeError::from(PROFILE_CLOSED))
    }

    pub fn card(&self, agent: AgentKey) -> Option<ui_view::FleetCard> {
        self.with_inner(|inner| inner.app.fleet_card(&agent))
            .flatten()
    }

    pub fn family(&self, agent: AgentKey) -> Option<ui_view::FamilyHeader> {
        self.with_inner(|inner| inner.app.family_header(&agent))
            .flatten()
    }

    pub fn settle_warning(&self, agent: AgentKey) -> Option<ui_view::SettleWarning> {
        self.with_inner(|inner| inner.app.settle_warning(&agent))
            .flatten()
    }

    pub fn filter(&self, filter: ui_view::FleetFilter) {
        self.with_inner(|inner| {
            inner.app.set_filter(filter);
            inner.shared.outbox.redraw(inner.fleet, 0);
        });
    }

    pub fn set_foreground(&self, foreground: bool) {
        self.with_inner(|inner| {
            let _entered = inner.shared.handle().enter();
            inner.app.set_foreground(foreground);
        });
    }

    pub fn set_front(&self, agent: Option<AgentKey>) {
        self.with_inner(|inner| {
            let _entered = inner.shared.handle().enter();
            inner.app.set_front(agent);
        });
    }

    pub fn dialling(&self, hosts: Vec<ByteKey>) {
        self.with_inner(|inner| {
            inner
                .app
                .set_dialling(hosts.into_iter().map(|h| h.0).collect());
            inner.shared.outbox.redraw(inner.fleet, 0);
        });
    }

    pub fn watch_onboarding(&self) {
        self.with_inner(|inner| {
            let mut watch = inner.onboarding.lock().unwrap_or_else(|p| p.into_inner());
            if watch.is_some() {
                return;
            }
            let installation = inner.shared.installation.clone();
            let outbox = inner.shared.outbox.clone();
            let (fleet, id) = (inner.fleet, inner.profile);
            *watch = Some(inner.shared.handle().spawn(async move {
                follow(
                    || {
                        installation.subscribe_onboarding(wire::SubscribeOnboardingRequest {
                            profile_id: id.as_bytes().to_vec(),
                        })
                    },
                    |now: wire::Onboarding| {
                        outbox.post_onboarding(fleet, OnboardingState::from(&now));
                    },
                )
                .await;
            }));
        });
    }

    // --- asynchronous profile acts ---

    pub fn dump(&self, reason: String) -> u64 {
        let Some(app) = self.with_inner(|inner| inner.app.clone()) else {
            return 0;
        };
        self.start_act(async move {
            map_result(
                app.dump(&reason)
                    .await
                    .map(|p| p.to_string_lossy().into_owned()),
                ActResult::Text,
            )
        })
    }

    /// Asks a device to pair. Where it stands comes back from later steps
    /// under the ticket answered, until it paired or ended; `stop_pairing`
    /// withdraws it.
    pub fn pair(&self, target: PairTarget) -> u64 {
        use futures_util::StreamExt as _;
        use wire::ask_to_pair_request::Of;
        let of = match target {
            PairTarget::Device(host) => Of::HostId(host.0),
            PairTarget::Link(link) => Of::Link(link),
        };
        self.hold_pairing(move |admin, outbox, ticket| async move {
            outbox.post_pairing(ticket, PairProgress::Connecting);
            let end = match admin.ask_to_pair(of).await {
                Ok(mut news) => loop {
                    match news.next().await {
                        Some(Ok(news)) => {
                            let progress = PairProgress::from(news);
                            let done = matches!(progress, PairProgress::Paired(_));
                            outbox.post_pairing(ticket, progress);
                            if done {
                                return;
                            }
                        }
                        Some(Err(error)) => break pair_end(&error),
                        None => break ui_view::PairEnd::Withdrawn,
                    }
                },
                Err(error) => pair_end(&error),
            };
            outbox.post_pairing(ticket, PairProgress::Ended(end));
        })
    }

    /// Shows a code to pair by: its link comes back from a later step under
    /// the ticket answered, then who scanned it and who paired by it. A
    /// daemon that goes away takes its code with it, so another is asked
    /// for when it is back; `stop_pairing` puts it away. With `introduce`,
    /// whoever pairs by it is paired with the others it offers too.
    pub fn show_code(&self, introduce: bool) -> u64 {
        use futures_util::StreamExt as _;
        self.hold_pairing(move |admin, outbox, ticket| async move {
            let mut pause = RESUBSCRIBE_FIRST;
            loop {
                let request = wire::InviteRequest {
                    introduce,
                    ..wire::InviteRequest::default()
                };
                if let Ok(mut news) = admin.invite(request).await {
                    while let Some(Ok(news)) = news.next().await {
                        pause = RESUBSCRIBE_FIRST;
                        let progress = InviteProgress::from(news);
                        let done = matches!(progress, InviteProgress::Paired(_));
                        outbox.post_invite(ticket, progress);
                        if done {
                            return;
                        }
                    }
                }
                tokio::time::sleep(pause).await;
                pause = (pause * 2).min(RESUBSCRIBE_MOST);
            }
        })
    }

    /// The machines SSH reaches from here that are not paired.
    pub fn ssh_machines(&self) -> u64 {
        self.admin_act(|admin| async move {
            map_result(
                admin.list_ssh_machines().await.map(|listed| SshMachines {
                    machines: listed.machines.into_iter().map(Into::into).collect(),
                    others: listed.others,
                }),
                ActResult::SshMachines,
            )
        })
    }

    /// Adds a machine over SSH. Where it stands comes back from later steps
    /// under the ticket answered; `answer_ssh` answers what ssh asks, and
    /// `stop_pairing` stops it after the step under way.
    pub fn add_over_ssh(&self, machine: AddMachine) -> u64 {
        use futures_util::StreamExt as _;
        use wire::add_over_ssh_response::News;
        let (replies, replied) = tokio::sync::mpsc::unbounded_channel();
        let shown = if machine.name.is_empty() {
            machine.target.clone()
        } else {
            machine.name.clone()
        };
        let mut adding = ui_view::Adding::new(shown, machine.user, machine.account.clone());
        let machine = wire::AddMachine {
            target: machine.target,
            name: machine.name,
            introduce: machine.introduce,
            sign_in: machine.account.is_some(),
            start_at_boot: machine.start_at_boot,
            agent_socket: std::env::var("SSH_AUTH_SOCK").ok(),
        };
        self.with_inner(|inner| {
            *inner.ssh_replies.lock().unwrap_or_else(|p| p.into_inner()) = Some(replies);
        });
        self.hold_pairing(move |admin, outbox, ticket| async move {
            outbox.post_adding(ticket, AddProgress::from(&adding));
            let mut hear = |news| {
                adding.hear(news);
                outbox.post_adding(ticket, AddProgress::from(&adding));
            };
            let failed = |error: client::RpcError| {
                News::Failed(wire::AddFailed {
                    message: error.to_string(),
                    ..Default::default()
                })
            };
            match admin.add_over_ssh(machine, replied).await {
                Ok(mut news) => {
                    while let Some(said) = news.next().await {
                        hear(said.unwrap_or_else(failed));
                    }
                }
                Err(error) => hear(failed(error)),
            }
        })
    }

    /// Answers what ssh asks of the machine being added.
    pub fn answer_ssh(&self, reply: String) {
        self.with_inner(|inner| {
            let replies = inner.ssh_replies.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(replies) = &*replies {
                let _ = replies.send(reply);
            }
        });
    }

    /// Withdraws the ask, puts away the code, or stops adding the machine
    /// `ticket` names.
    pub fn stop_pairing(&self, ticket: u64) {
        self.with_inner(|inner| {
            let mut pairings = inner.pairings.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(task) = pairings.remove(&ticket) {
                task.abort();
            }
        });
    }

    pub fn offer_sign_in(&self, host_id: ByteKey) -> u64 {
        let Some(admin) = self.with_inner(|inner| inner.app.client().admin()) else {
            return 0;
        };
        self.start_act(async move { unit_result(admin.offer_sign_in(host_id.0).await) })
    }

    pub fn answer_sign_in_offer(&self, answer: SignInAnswer) -> u64 {
        let Some(admin) = self.with_inner(|inner| inner.app.client().admin()) else {
            return 0;
        };
        self.start_act(async move {
            let answered = admin
                .answer_sign_in_offer(wire::AnswerSignInOfferRequest {
                    host_id: answer.host_id.0,
                    accept: answer.accept,
                })
                .await;
            match answered {
                Ok(profile) if answer.accept => ActResult::SignInOfferOutcome(
                    SignInOfferOutcome::SignedIn(ProfileView::from(&profile)),
                ),
                Ok(_) => ActResult::SignInOfferOutcome(SignInOfferOutcome::Declined),
                Err(error) if error.code() == Some(wire::ErrorCode::Unavailable) => {
                    ActResult::SignInOfferOutcome(SignInOfferOutcome::Unreachable)
                }
                Err(error) => ActResult::Err(error.to_string()),
            }
        })
    }

    pub fn answer_onboarding(&self, answer: OnboardingAnswer) -> u64 {
        let Some((installation, id)) =
            self.with_inner(|inner| (inner.shared.installation.clone(), inner.profile))
        else {
            return 0;
        };
        self.start_act(async move {
            map_result(
                installation
                    .answer_onboarding(answer.request(id.as_bytes().to_vec()))
                    .await
                    .map(|now| OnboardingState::from(&now)),
                ActResult::Onboarding,
            )
        })
    }

    // The devices. Each call is the profile's own administration, which the
    // daemon serves the same whether this app hosts it or attached to one.

    /// Unpairs a device here, and with `others_too` has this device's
    /// others unpair it as well, each when it is next connected.
    pub fn unpair(&self, host_id: ByteKey, others_too: bool) -> u64 {
        self.admin_act(move |admin| async move {
            unit_result(admin.unpair(host_id.0, others_too).await.map(drop))
        })
    }

    /// Keeps a device nobody paired out of what is offered, or offers it
    /// again.
    pub fn set_ignored(&self, host_id: ByteKey, ignored: bool) -> u64 {
        self.admin_act(move |admin| async move {
            unit_result(admin.set_ignored(host_id.0, ignored).await)
        })
    }

    /// The person looked at the device list: nothing on it is new now.
    pub fn devices_seen(&self) -> u64 {
        self.admin_act(|admin| async move { unit_result(admin.devices_seen().await) })
    }

    pub fn roster(&self) -> u64 {
        self.admin_act(|admin| async move {
            let roster = async {
                let identity = admin.get_device_identity().await?;
                Ok::<_, client::RpcError>(Roster::new(&identity, admin.list_peers().await?))
            };
            map_result(roster.await, ActResult::Roster)
        })
    }

    /// Starts an agent and answers the key it is made under: its chat opens
    /// on it at once with `open_chat`, its first message drawn as sent
    /// while the host makes it. `start_answer` answers what the host did.
    pub fn start_agent(&self, agent: NewAgent) -> Result<AgentKey, BridgeError> {
        let Some((app, shared)) =
            self.with_inner(|inner| (inner.app.clone(), inner.shared.clone()))
        else {
            return Err(BridgeError::from(PROFILE_CLOSED));
        };
        let _entered = shared.handle().enter();
        Ok(app.start_agent(agent))
    }

    /// What the host answered the start of `agent`, once it has.
    pub fn start_answer(&self, agent: AgentKey) -> u64 {
        let Some(app) = self.with_inner(|inner| inner.app.clone()) else {
            return 0;
        };
        self.start_act(async move {
            match app.start_answer(&agent).await {
                Some(outcome) => ActResult::Started(outcome),
                None => ActResult::Err("no start of this agent is under way".to_owned()),
            }
        })
    }

    pub fn directories(&self, host_id: ByteKey, query: String, limit: u32) -> u64 {
        let Some(app) = self.with_inner(|inner| inner.app.clone()) else {
            return 0;
        };
        self.start_act(async move {
            map_result(
                app.directories(&host_id, &query, limit).await,
                ActResult::Directories,
            )
        })
    }

    pub fn pin_folder(&self, host_id: ByteKey, path: String, pinned: bool) -> u64 {
        let Some(app) = self.with_inner(|inner| inner.app.clone()) else {
            return 0;
        };
        self.start_act(async move { unit_result(app.pin_folder(&host_id, &path, pinned).await) })
    }

    /// Every provider account with what is left of it now, and the one the
    /// glyph shows: read as the app's clock ticks, and when the hosts move.
    /// None once the profile is closed.
    pub fn usage(&self) -> Option<ui_view::UsageView> {
        self.with_inner(|inner| inner.app.usage())
    }

    /// What the agents used over `range`, by the hours and days of the zone
    /// with this IANA name ("Europe/Amsterdam").
    pub fn activity(&self, range: ui_view::ActivityRange, zone: String) -> u64 {
        let Some(app) = self.with_inner(|inner| inner.app.clone()) else {
            return 0;
        };
        self.start_act(
            async move { map_result(app.activity(range, &zone).await, ActResult::Activity) },
        )
    }

    /// Has every device in reach read its accounts' limits again; what they
    /// find shows on the fleet.
    pub fn refresh_limits(&self) -> u64 {
        let Some(app) = self.with_inner(|inner| inner.app.clone()) else {
            return 0;
        };
        self.start_act(async move {
            app.refresh_limits().await;
            ActResult::Unit
        })
    }

    /// Redeems a reset of an account, which cannot be undone.
    pub fn redeem_reset(&self, account: ByteKey, credit: String) -> u64 {
        let Some(app) = self.with_inner(|inner| inner.app.clone()) else {
            return 0;
        };
        self.start_act(async move {
            map_result(
                app.redeem_reset(&account, &credit).await,
                ActResult::ResetRedeemed,
            )
        })
    }

    pub fn remove_folder(&self, host_id: ByteKey, path: String) -> u64 {
        let Some(app) = self.with_inner(|inner| inner.app.clone()) else {
            return 0;
        };
        self.start_act(async move { unit_result(app.remove_folder(&host_id, &path).await) })
    }

    pub fn agent_act(&self, agent: AgentKey, act: AgentAct) -> u64 {
        let Some(app) = self.with_inner(|inner| inner.app.clone()) else {
            return 0;
        };
        self.start_act(async move { unit_result(app.agent_act(&agent, &act).await) })
    }

    /// Where the agent's pages are previewed, when they can be.
    pub fn preview_target(&self, agent: AgentKey) -> Option<ui_view::PreviewTarget> {
        self.with_inner(|inner| inner.app.preview_target(&agent))
            .flatten()
    }

    /// Every workspace id a fleet row carries, for removing previews' web
    /// data that belongs to none; ask only once the fleet has loaded. None
    /// once the profile has shut, when nothing is known.
    pub fn preview_workspaces(&self) -> Option<Vec<String>> {
        self.with_inner(|inner| inner.app.preview_workspaces())
    }

    /// Opens a preview's proxy to the device `host_id`, answered with its
    /// port as [`ActResult::Preview`].
    pub fn open_preview(&self, host_id: ByteKey) -> u64 {
        let Some(app) = self.with_inner(|inner| inner.app.clone()) else {
            return 0;
        };
        self.start_act(
            async move { map_result(app.open_preview(&host_id).await, ActResult::Preview) },
        )
    }

    /// Closes a preview's proxy.
    pub fn close_preview(&self, preview: u64) {
        self.with_inner(|inner| inner.app.close_preview(preview));
    }

    /// Whether a suspension cut the preview's open connections since this
    /// was last asked; asking clears it.
    pub fn preview_cut(&self, preview: u64) -> bool {
        self.with_inner(|inner| inner.app.preview_cut(preview))
            .unwrap_or(false)
    }

    /// Why the preview's last connection failed, in words for its pane.
    pub fn preview_problem(&self, preview: u64) -> Option<app_values::PreviewProblem> {
        self.with_inner(|inner| inner.app.preview_problem(preview))
            .flatten()
    }

    pub fn delete_warning(&self, agent: AgentKey) -> u64 {
        let Some(app) = self.with_inner(|inner| inner.app.clone()) else {
            return 0;
        };
        self.start_act(async move { ActResult::DeleteWarning(app.delete_warning(&agent).await) })
    }

    pub fn host_catalogue(&self, host_id: ByteKey, provider: String) -> u64 {
        let Some(app) = self.with_inner(|inner| inner.app.clone()) else {
            return 0;
        };
        self.start_act(async move {
            map_result(
                app.host_catalogue(&host_id, &provider).await,
                ActResult::Catalogue,
            )
        })
    }
}

// --- AmuxChat --------------------------------------------------------------

impl AmuxChat {
    fn with_inner<T>(&self, f: impl FnOnce(&ChatInner) -> T) -> Option<T> {
        let guard = self.inner.read().unwrap_or_else(|p| p.into_inner());
        guard.as_ref().map(f)
    }

    fn read<T>(&self, read: impl FnOnce(&Chat) -> T) -> Option<T> {
        self.with_inner(|inner| {
            let _entered = inner.shared.handle().enter();
            read(&inner.chat)
        })
    }

    fn start_act<F, Fut>(&self, act: F) -> u64
    where
        F: FnOnce(Arc<Chat>) -> Fut,
        Fut: Future<Output = ActResult> + Send + 'static,
    {
        self.with_inner(|inner| {
            let acting = act(inner.chat.clone());
            let outbox = inner.shared.outbox.clone();
            let (fleet, id) = (inner.fleet, inner.chat.id());
            inner.shared.act(async move {
                let answer = acting.await;
                outbox.redraw(fleet, id);
                answer
            })
        })
        .unwrap_or(0)
    }
}

#[uniffi::export]
impl AmuxChat {
    /// The number deltas name this chat by, within its fleet.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// Closes the chat.
    pub fn shutdown(&self) {
        let Some(inner) = self.inner.write().unwrap_or_else(|p| p.into_inner()).take() else {
            return;
        };
        inner
            .shared
            .outbox
            .close(inner.fleet, Some(inner.chat.id()));
        let shared = inner.shared.clone();
        let _entered = shared.handle().enter();
        drop(inner);
    }

    /// Stores bytes to attach to a prompt.
    pub fn put_blob(&self, bytes: Vec<u8>, name: String, mime: String) -> u64 {
        self.start_act(move |chat| async move {
            map_result(chat.put_blob(&name, &mime, bytes).await, ActResult::BlobRef)
        })
    }

    /// An attachment's bytes once fetched; asking starts the fetch.
    pub fn blob(&self, hash: ByteKey) -> Option<Vec<u8>> {
        self.read(|chat| chat.blob(&hash).map(|bytes| bytes.to_vec()))
            .flatten()
    }

    // --- synchronous chat requests ---

    pub fn opening(&self) -> Result<ChatDelta, BridgeError> {
        self.read(|chat| chat.opening())
            .ok_or_else(|| BridgeError::from(CHAT_CLOSED))
    }

    pub fn follow(&self, following: bool) {
        self.read(|chat| chat.follow(following));
    }

    pub fn kept_draft(&self) -> Option<Draft> {
        self.read(|chat| chat.kept_draft()).flatten()
    }

    pub fn keep_draft(&self, draft: Draft) {
        self.read(|chat| chat.keep_draft(&draft));
    }

    pub fn rows_for(&self, keys: Vec<String>) -> Vec<ui_view::Row> {
        self.read(|chat| chat.rows_for(&keys)).unwrap_or_default()
    }

    pub fn toggle_run(&self, member: String) {
        self.read(|chat| chat.toggle_run(&member));
    }

    pub fn toggle_group(&self, member: String) {
        self.read(|chat| chat.toggle_group(&member));
    }

    pub fn toggle_turn(&self, turn: u64) {
        self.read(|chat| chat.toggle_turn_id(turn));
    }

    pub fn draft_of(&self, input_id: ByteKey) -> Option<Draft> {
        self.read(|chat| chat.draft_of(&input_id)).flatten()
    }

    pub fn discard(&self, input_id: ByteKey) {
        self.read(|chat| chat.discard(&input_id));
    }

    pub fn attachment_refusal(&self, name: String, mime: String, size: u64) -> Option<String> {
        self.read(|chat| chat.attachment_refusal(&name, &mime, size))
            .flatten()
    }

    pub fn blob_failed(&self, hash: ByteKey) -> bool {
        self.read(|chat| chat.blob_failed(&hash)).unwrap_or(false)
    }

    pub fn fetch_blob(&self, hash: ByteKey) {
        self.read(|chat| chat.fetch_blob(&hash));
    }

    pub fn choose_in_review(&self, choice: ReviewChoice) {
        self.read(|chat| {
            if let Some(page) = chat.review_page() {
                page.choose(choice);
            }
        });
    }

    pub fn prioritize_review_files(&self, paths: Vec<String>) {
        self.read(|chat| {
            if let Some(page) = chat.review_page() {
                page.prioritize_files(paths);
            }
        });
    }

    pub fn review_page(&self) -> Option<ui_view::ReviewPage> {
        self.read(|chat| chat.review_page().map(|page| page.read()))
            .flatten()
    }

    pub fn review_anchor(&self, from: u32, to: u32) -> Option<ui_view::ReviewAnchor> {
        self.read(|chat| {
            chat.review_page()
                .and_then(|page| page.anchor(from as usize, to as usize))
        })
        .flatten()
    }

    pub fn close_review(&self) {
        self.read(|chat| chat.close_review());
    }

    // --- asynchronous chat acts ---

    pub fn send(&self, draft: Draft) -> u64 {
        self.start_act(move |chat| async move { ActResult::SendOutcome(chat.send(&draft).await) })
    }

    pub fn send_with_review(&self, draft: Draft) -> u64 {
        self.start_act(move |chat| async move {
            map_result(chat.send_with_review(&draft).await, ActResult::SendOutcome)
        })
    }

    pub fn command(&self, draft: Draft) -> u64 {
        self.start_act(
            move |chat| async move { ActResult::CommandOutcome(chat.command(&draft).await) },
        )
    }

    pub fn answer(&self, ask: String, choice: u32, note: String) -> u64 {
        self.start_act(move |chat| async move {
            ActResult::ActOutcome(chat.answer_choice(&ask, choice as usize, &note).await)
        })
    }

    pub fn answer_form(&self, ask: String, values: Vec<ui_view::FormValue>) -> u64 {
        self.start_act(move |chat| async move {
            ActResult::ActOutcome(chat.answer_form(&ask, &values).await)
        })
    }

    pub fn answer_questions(&self, ask: String, responses: Vec<ui_view::QuestionResponse>) -> u64 {
        self.start_act(move |chat| async move {
            ActResult::ActOutcome(chat.answer_questions(&ask, &responses).await)
        })
    }

    pub fn reply_instead(
        &self,
        ask: String,
        reply: String,
        so_far: Vec<ui_view::QuestionResponse>,
    ) -> u64 {
        self.start_act(move |chat| async move {
            ActResult::ActOutcome(chat.reply_instead(&ask, &reply, &so_far).await)
        })
    }

    pub fn change_setting(&self, change: ui_view::SettingChange) -> u64 {
        self.start_act(move |chat| async move {
            ActResult::ActOutcome(chat.change_setting(&change).await)
        })
    }

    pub fn withdraw(&self, input_id: ByteKey) -> u64 {
        self.start_act(
            move |chat| async move { ActResult::ActOutcome(chat.withdraw(&input_id).await) },
        )
    }

    pub fn send_now(&self, input_id: ByteKey) -> u64 {
        self.start_act(
            move |chat| async move { ActResult::ActOutcome(chat.send_now(&input_id).await) },
        )
    }

    pub fn resend(&self, input_id: ByteKey) -> u64 {
        self.start_act(move |chat| async move {
            ActResult::OptionalSendOutcome(chat.resend(&input_id).await)
        })
    }

    pub fn interrupt(&self) -> u64 {
        self.start_act(|chat| async move { ActResult::ActOutcome(chat.interrupt().await) })
    }

    pub fn stop_job(&self, key: String) -> u64 {
        self.start_act(move |chat| async move { ActResult::ActOutcome(chat.stop_job(&key).await) })
    }

    pub fn resume(&self, draft: Draft) -> u64 {
        self.start_act(
            move |chat| async move { ActResult::ActOutcome(chat.resume_with(&draft).await) },
        )
    }

    pub fn page_older(&self) -> u64 {
        self.start_act(|chat| async move { ActResult::PageOutcome(chat.page_older().await) })
    }

    /// Pages in down to the person's message at `order`, answered as
    /// [`ActResult::PageOutcome`].
    pub fn page_to(&self, order: u64) -> u64 {
        self.start_act(move |chat| async move { ActResult::PageOutcome(chat.page_to(order).await) })
    }

    /// The person's messages at `orders` as small cards, answered as
    /// [`ActResult::Messages`].
    pub fn messages(&self, orders: Vec<u64>) -> u64 {
        self.start_act(move |chat| async move { ActResult::Messages(chat.messages(&orders).await) })
    }

    /// A file a page opened from the chat asked for, by its absolute path
    /// on the agent's device, answered as [`ActResult::PageFile`].
    pub fn page_file(&self, path: String) -> u64 {
        self.start_act(move |chat| async move {
            map_result(chat.page_file(&path).await, ActResult::PageFile)
        })
    }

    pub fn open_review(&self, base_branch: Option<String>, refresh: bool) -> u64 {
        self.start_act(move |chat| async move {
            ActResult::ReviewOutcome(chat.open_review(base_branch, refresh).await)
        })
    }

    pub fn review_files(&self, paths: Vec<String>) -> u64 {
        self.start_act(move |chat| async move {
            ActResult::ReviewOutcome(match chat.review_page() {
                Some(page) => page.files(paths).await,
                None => no_review_page(),
            })
        })
    }

    /// Shows the lines of `path` one of its breaks offers.
    pub fn review_lines(&self, path: String, start: u32, end: u32) -> u64 {
        self.start_act(move |chat| async move {
            ActResult::ReviewOutcome(match chat.review_page() {
                Some(page) => page.lines(&path, start, end).await,
                None => no_review_page(),
            })
        })
    }

    /// Searches the changes the open review page shows.
    pub fn find_in_review(&self, words: String) -> ui_view::ReviewFound {
        self.read(|chat| chat.review_page().map(|page| page.find(&words)))
            .flatten()
            .unwrap_or_default()
    }

    pub fn edit_review(&self, changes: Vec<ReviewChange>) -> u64 {
        self.start_act(move |chat| async move {
            ActResult::ReviewOutcome(chat.edit_review(changes).await)
        })
    }

    pub fn review_round(&self, sent: ui_view::SentReviewRef) -> u64 {
        self.start_act(move |chat| async move {
            ActResult::ReviewPage(chat.review_round(&sent.review_id, &sent.input_id).await)
        })
    }
}

/// The terminals of the chat's workspace, and the one open on it. Every
/// call on the open terminal does nothing when none is open.
#[uniffi::export]
impl AmuxChat {
    /// Follows the workspace's terminals: the list moves in the chat's
    /// deltas until let go.
    pub fn follow_terminals(&self) {
        self.with_inner(|inner| {
            let _entered = inner.shared.handle().enter();
            inner.chat.follow_terminals();
        });
    }

    pub fn unfollow_terminals(&self) {
        self.read(|chat| chat.unfollow_terminals());
    }

    /// A terminal is about to be opened; keys typed from now on are held for
    /// it.
    pub fn expect_terminal(&self) {
        self.read(|chat| chat.expect_terminal());
    }

    /// Opens terminal `id` on the chat, or with none the one used last, or
    /// a new one when there is none or `new` asks; at the view's size.
    pub fn open_terminal(
        &self,
        id: Option<String>,
        new: bool,
        cols: u32,
        rows: u32,
        dark: bool,
    ) -> u64 {
        self.start_act(move |chat| async move {
            ActResult::TerminalOutcome(chat.open_terminal(id, new, cols, rows, dark).await)
        })
    }

    /// Leaves the open terminal; `on_purpose` (a tab closed) ends it too
    /// when it waits at its prompt and no other device views it.
    pub fn close_terminal(&self, on_purpose: bool) {
        self.read(|chat| chat.close_terminal(on_purpose));
    }

    /// Closes the tab of terminal `id`, left earlier for another tab: it
    /// ends when it waits at its prompt and no other device views it.
    pub fn close_left_terminal(&self, id: String) {
        self.read(|chat| chat.close_left_terminal(id));
    }

    pub fn end_terminal(&self, id: String) -> u64 {
        self.start_act(move |chat| async move {
            ActResult::TerminalOutcome(chat.end_terminal(&id).await)
        })
    }

    pub fn rename_terminal(&self, id: String, name: String) -> u64 {
        self.start_act(move |chat| async move {
            ActResult::TerminalOutcome(chat.rename_terminal(&id, &name).await)
        })
    }

    /// Captures a command, rows or the screen of the open terminal as an
    /// attachment for the composer.
    pub fn terminal_capture(&self, of: TerminalCaptureOf) -> u64 {
        self.start_act(move |chat| async move {
            ActResult::TerminalOutcome(match chat.terminal() {
                Some(terminal) => terminal.capture(of).await,
                None => no_terminal(),
            })
        })
    }

    /// A key typed at the open terminal, or at one on its way.
    pub fn terminal_press(&self, press: TerminalKeyPress) {
        self.read(|chat| chat.press_terminal(press));
    }

    pub fn terminal_row_key(&self, key: TerminalRowKey) {
        self.on_terminal(|terminal| terminal.row_key(key));
    }

    /// ⌃ on the key row tapped, or double-tapped to lock it.
    pub fn terminal_control(&self, twice: bool) {
        self.on_terminal(|terminal| terminal.tap_control(twice));
    }

    pub fn terminal_paste(&self, text: String) {
        self.on_terminal(|terminal| terminal.paste(text));
    }

    /// A tap on the screen: in the command being typed it moves the cursor
    /// there, and answers true.
    pub fn terminal_tap(&self, line: u32, column: u32) -> bool {
        self.on_terminal(|terminal| terminal.tap(line, column))
            .unwrap_or(false)
    }

    /// The scroll wheel, for a program that takes the mouse.
    pub fn terminal_wheel(&self, up: bool, line: u32, column: u32) {
        self.on_terminal(|terminal| terminal.wheel(up, line, column));
    }

    pub fn terminal_focus(&self, focused: bool) {
        self.on_terminal(|terminal| terminal.focus(focused));
    }

    pub fn terminal_resize(&self, cols: u32, rows: u32) {
        self.read(|chat| chat.resize_terminal(cols, rows));
    }

    /// "Use this window": the terminal takes this view's size again.
    pub fn terminal_raise(&self) {
        self.on_terminal(|terminal| terminal.raise());
    }

    pub fn terminal_appearance(&self, dark: bool) {
        self.read(|chat| chat.terminal_appearance(dark));
    }

    /// The text of a selection or a command's output, for the clipboard:
    /// the history it covers is fetched first.
    pub fn terminal_copy(&self, of: TerminalCopyOf) -> u64 {
        self.start_act(move |chat| async move {
            ActResult::TerminalOutcome(match chat.terminal() {
                Some(terminal) => terminal.copy(of).await,
                None => no_terminal(),
            })
        })
    }

    /// How far ← and → move the cursor in the command being typed; none
    /// when the shell does not say it is taking one.
    pub fn terminal_cursor_room(&self) -> Option<TerminalCursorRoom> {
        self.on_terminal(|terminal| terminal.cursor_room())
            .flatten()
    }

    /// The word a long press at `point` selects.
    pub fn terminal_word_at(&self, point: TerminalPoint) -> Option<TerminalSelection> {
        self.on_terminal(|terminal| terminal.word_at(point))
            .flatten()
            .map(|(start, end)| TerminalSelection { start, end })
    }

    /// History lines from row `first`, as far as they are held; the rest
    /// are fetched, and a delta says when they land.
    pub fn terminal_history(&self, first: u64, count: u64) -> Vec<TerminalHistoryLine> {
        self.on_terminal(|terminal| terminal.history(first, count))
            .unwrap_or_default()
    }
}

impl AmuxChat {
    fn on_terminal<T>(&self, act: impl FnOnce(&app_runtime::TerminalSession) -> T) -> Option<T> {
        self.read(|chat| chat.terminal().map(|terminal| act(&terminal)))
            .flatten()
    }
}

fn no_terminal() -> TerminalOutcome {
    TerminalOutcome::Failed {
        reason: "no terminal is open on the chat".into(),
    }
}

fn no_review_page() -> ReviewOutcome {
    ReviewOutcome::Failed("no review page is open on the chat".into())
}

impl AmuxFiles {
    /// Acts on the files inside the transport, where reading them runs.
    fn read<T>(&self, act: impl FnOnce(&Arc<app_runtime::Files>) -> T) -> Option<T> {
        let guard = self.inner.read().unwrap_or_else(|p| p.into_inner());
        let inner = guard.as_ref()?;
        let _entered = inner.shared.handle().enter();
        Some(act(inner.files.files()))
    }

    fn start_act<F>(&self, act: impl FnOnce(Arc<app_runtime::Files>) -> F) -> u64
    where
        F: Future<Output = ActResult> + Send + 'static,
    {
        let guard = self.inner.read().unwrap_or_else(|p| p.into_inner());
        (guard.as_ref()).map_or(0, |inner| {
            inner.shared.act(act(inner.files.files().clone()))
        })
    }
}

#[uniffi::export]
impl AmuxFiles {
    /// The number deltas name this look by.
    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn shutdown(&self) {
        let Some(inner) = self.inner.write().unwrap_or_else(|p| p.into_inner()).take() else {
            return;
        };
        inner.shared.outbox.close(inner.fleet, Some(self.id));
        let shared = inner.shared.clone();
        let _entered = shared.handle().enter();
        drop(inner);
    }

    /// Lists the folder the look starts at: the top of the agent's
    /// repository, or home. The tree comes in the steps.
    pub fn begin(&self) -> u64 {
        self.start_act(|files| async move {
            files.begin().await;
            ActResult::Unit
        })
    }

    /// Opens the folder at `path` in the tree, or closes it.
    pub fn toggle(&self, path: String) {
        self.read(|files| files.toggle(&path));
    }

    /// Shows the folder at `path` in the tree, opened with those around it.
    pub fn look(&self, path: String) {
        self.read(|files| files.look(&path));
    }

    /// Shows the folder at `path` on a page of its own, which the steps
    /// carry from then on.
    pub fn browse(&self, path: String) {
        self.read(|files| files.browse(&path));
    }

    /// Reads the folders, what the agent changed and the files' names
    /// again; answered once they are.
    pub fn refresh(&self) -> u64 {
        self.start_act(|files| async move {
            files.refresh().await;
            ActResult::Unit
        })
    }

    /// Searches for `words`, or with none closes the search.
    pub fn search(&self, words: Option<String>) {
        self.read(|files| files.search(words.as_deref()));
    }

    /// Searches for `words` from the folder at `path`, which a page shows:
    /// all of its repository, or outside one the rows it lists.
    pub fn search_from(&self, path: String, words: String) {
        self.read(|files| files.search_from(&path, &words));
    }

    /// Shows every line found in the file at `path`.
    pub fn show_all_found(&self, path: String) {
        self.read(|files| files.whole(&path));
    }

    /// Reads the file `link` names, answered as [`ActResult::File`] or
    /// [`ActResult::FileProblem`]. Which of its lines changed comes in a
    /// later step.
    pub fn read_file(&self, link: ui_view::FileLink) -> u64 {
        self.start_act(move |files| async move {
            match files.read(&link).await {
                Ok(page) => ActResult::File(page),
                Err(problem) => ActResult::FileProblem(problem),
            }
        })
    }

    /// [`AmuxFiles::read_file`] for a link whose path is from the top of the
    /// agent's repository, as a review names its files.
    pub fn read_from_top(&self, link: ui_view::FileLink) -> u64 {
        self.start_act(move |files| async move {
            match files.read_from_top(&link).await {
                Ok(page) => ActResult::File(page),
                Err(problem) => ActResult::FileProblem(problem),
            }
        })
    }

    /// Writes the whole file at `path` to `to` on this device.
    pub fn save_file(&self, path: String, to: String) -> u64 {
        self.start_act(move |files| async move {
            match files.save(&path, std::path::Path::new(&to)).await {
                Ok(()) => ActResult::Unit,
                Err(problem) => ActResult::FileProblem(problem),
            }
        })
    }

    /// Offers folders for a new agent: those used on the device matching
    /// `words`, those a typed path leads to, or with no words the folders
    /// in `inside`.
    pub fn choose_folder(&self, words: String, inside: Option<String>) {
        self.read(|files| files.choose(&words, inside.as_deref()));
    }

    /// Stops offering folders.
    pub fn stop_choosing(&self) {
        self.read(|files| files.chosen());
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    fn outbox() -> (Arc<Outbox>, Arc<AtomicU64>) {
        let rang = Arc::new(AtomicU64::new(0));
        let ringing = rang.clone();
        let outbox = Arc::new(Outbox {
            tickets: AtomicU64::new(0),
            fleets: AtomicU64::new(0),
            waiting: Mutex::new(Waiting::default()),
            open: Mutex::new(HashMap::new()),
            ring: Box::new(move || {
                ringing.fetch_add(1, Ordering::SeqCst);
            }),
        });
        (outbox, rang)
    }

    #[test]
    fn an_act_dropped_by_the_transports_shutdown_answers_that_the_runtime_stopped() {
        let transport = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let (outbox, rang) = outbox();
        let ticket = outbox.act(transport.handle(), std::future::pending::<ActResult>());
        std::thread::sleep(Duration::from_millis(200));
        assert!(
            outbox.take().answers.is_empty(),
            "nothing answers while it runs"
        );

        transport.shutdown_timeout(Duration::from_secs(5));

        let answers = outbox.take().answers;
        assert_eq!(answers.len(), 1, "answered once");
        assert_eq!(answers[0].ticket, ticket);
        assert_eq!(answers[0].result, ActResult::Err(STOPPED.to_owned()));
        assert_eq!(rang.load(Ordering::SeqCst), 1, "and rang for its step");
    }

    #[test]
    fn an_act_that_finishes_answers_once_with_its_result() {
        let transport = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let (outbox, rang) = outbox();
        let ticket = outbox.act(transport.handle(), async { ActResult::Text("ok".into()) });
        let deadline = Instant::now() + Duration::from_secs(5);
        while rang.load(Ordering::SeqCst) == 0 {
            assert!(Instant::now() < deadline, "the act never answered");
            std::thread::sleep(Duration::from_millis(10));
        }
        transport.shutdown_timeout(Duration::from_secs(5));
        let answers = outbox.take().answers;
        assert_eq!(answers.len(), 1, "the drop does not answer again");
        assert_eq!(answers[0].ticket, ticket);
        assert_eq!(answers[0].result, ActResult::Text("ok".into()));
    }

    #[test]
    fn version_and_stateless_functions_match_shared_rules() {
        let v = version();
        assert!(v.starts_with(node::version()));
        assert_eq!(v.ends_with("+debug-tools"), cfg!(feature = "debug-tools"));
        assert_eq!(agent_name_problem("fix-login".into()), None);
        assert_eq!(
            agent_name_problem(String::new()),
            Some(wire::AgentNameProblem::Empty)
        );
        assert_eq!(attachment_limit(), wire::ATTACHMENT_SIZE_LIMIT as u64);
        assert!(pastes_as_attachment("line\n".repeat(8)));
        assert!(!pastes_as_attachment("two\nlines".into()));
        assert_eq!(
            subscriptions_page(PurchaseSource::PlayStore).as_deref(),
            Some("https://play.google.com/store/account/subscriptions?package=sh.amux.android")
        );
        assert_eq!(subscriptions_page(PurchaseSource::Web), None);
        assert_eq!(from_hex("0a1bff"), Some(vec![0x0a, 0x1b, 0xff]));
        assert_eq!(from_hex("zz"), None);
    }
}
