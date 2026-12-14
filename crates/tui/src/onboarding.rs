//! First-run setup: the daemon's steps drawn full-screen before home, one
//! screen a step, each with "Later", in four parts. Which step opens and
//! which comes next is the shared view's to say ([`ui_view::next_step`]),
//! including whether the phone or the account comes first; this module
//! words each step, takes its keys and says what the app should do about
//! them as [`SetupEffect`]s, and is told what came back. The first agent is
//! home's card, not a screen.
//!
//! An account is never needed to pair a phone on the same network, and the
//! words never say it is: signing in is for reaching the machine from
//! anywhere else, through amux's relay, which carries connections only on
//! Pro.
//!
//! The pairing step shows a code for as long as it is on screen. A phone
//! that has amux can ask instead, and its number takes the code's place
//! until it is answered. After [`ui_view::CANT_FIND_AFTER`] with no phone it offers the way
//! round: the likely causes, and pairing through the account. Pairing ends on
//! the next step still to do, or home when there is none; a phone that is signed out is first offered this machine's account
//! when it has one. A step the daemon sees happen elsewhere (a phone
//! paired from another client, a sign-in from the phone) moves the screen
//! on by itself.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::Frame as Paint;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ui_state::FleetState;
use ui_view::SetupStep;
use wire::answer_onboarding_request::Answer;

use crate::editor::Editor;
use crate::pair::{Offer, PairAct, PairNews, peer_name};
use crate::qr::Code;
use crate::text::{self, push};
use crate::theme::Theme;

const MARGIN: usize = 2;
/// The text column beside the QR code is never narrower than this.
const TEXT_LEAST: usize = 34;
/// Columns between the steps and the QR code beside them.
const GAP: usize = 4;
/// How long a run that could offer a phone this machine's account waits for
/// the phone just paired to say whether it is signed in. It says so as it
/// connects, right after pairing; past this it is asked about anyway, and
/// the daemon lets the offer go if the phone turns out to be signed in.
const PHONE_WAIT_MS: i64 = 3_000;

/// Text runs no wider than this, however wide the window.
const MEASURE: usize = 84;
/// A window this tall gets more air between its parts.
const TALL: usize = 30;
/// The keys' row and the blank above it.
const FOOT: usize = 2;
/// What the app does for the onboarding screen.
#[derive(Clone, Debug, PartialEq)]
pub enum SetupEffect {
    /// Answer the daemon: a step shown, done or skipped.
    Answer(Answer),
    /// Change settings, then confirm the step when one is named; the
    /// screen moves on once both are taken.
    Confirm {
        settings: Box<wire::UpdateSettingsRequest>,
        step: Option<SetupStep>,
    },
    /// Pin these folders among this machine's repositories, then confirm
    /// Repositories, bringing in the recent outside chats when asked.
    Pin {
        paths: Vec<String>,
        bring_in_recent_chats: bool,
    },
    /// Rename this machine.
    Rename(String),
    /// Show the code, put it away, or answer a phone's ask.
    Pair(PairAct),
    /// Start the browser sign-in.
    SignIn,
    /// Abandon a browser sign-in in progress.
    CancelSignIn,
    /// A phone was paired and nothing is left to set up; `will` says who
    /// else it is paired with.
    Paired { phone: String, will: Option<String> },
    /// Offer the paired host this account.
    OfferSignIn(Vec<u8>),
    /// Accept or dismiss a paired host's offer of its account.
    AnswerOffer { host_id: Vec<u8>, accept: bool },
    /// Open a link in the browser.
    OpenUrl(String),
    /// Onboarding is over: home.
    Home,
}

/// The pairing step as this screen holds it.
#[derive(Debug)]
struct Pairing {
    /// The codes the link makes: the whole link, which pairs a phone that
    /// scans it, and the page alone, which still sends a phone to the App
    /// Store when the whole code does not fit (it takes 41 columns by 21
    /// rows, more than a usual 80 by 24 terminal has room for beside the
    /// steps).
    codes: Option<(Code, Option<Code>)>,
    /// Who else the code pairs a phone with.
    offer: Offer,
    /// A phone scanned the code and is not paired yet.
    joining: bool,
    /// The phone asking to pair, in the code's place, and who else a yes
    /// pairs it with.
    ask: Option<wire::WaitingAsk>,
    ask_offer: Offer,
    /// The person here said yes to it.
    said_yes: bool,
    /// Why no code shows, or why the last ask came to nothing.
    failed: Option<String>,
}

impl Default for Pairing {
    fn default() -> Self {
        Pairing {
            codes: None,
            offer: Offer::pair(None),
            joining: false,
            ask: None,
            ask_offer: Offer::pair(None),
            said_yes: false,
            failed: None,
        }
    }
}

#[derive(Debug, Default)]
struct SignIn {
    /// The phone just paired here, still signed out, to offer the account
    /// too; ticked until the person unticks it.
    also: Option<(Vec<u8>, String)>,
    also_ticked: bool,
    /// This machine is signed in already: the screen only asks whether to
    /// offer `also` its account.
    offering: bool,
    code: Option<wire::SignInCode>,
    /// The browser could not be opened: the link is shown instead.
    unopened: bool,
    /// The browser sign-in is running.
    waiting: bool,
    /// Offers paired hosts made this profile of their account.
    offers: Vec<wire::SignInOffer>,
    /// The offer a "shown" was reported for.
    offer_counted: Option<Vec<u8>>,
    /// An offer is being accepted.
    accepting: bool,
    /// An offer was accepted.
    accepted: bool,
}

/// A folder offered as a repository.
#[derive(Debug)]
struct Row {
    path: String,
    /// Its last component, as the list names it.
    name: String,
    /// The path with the home directory as `~`.
    shown: String,
    ticked: bool,
}

impl Row {
    fn new(path: String) -> Row {
        let name = std::path::Path::new(&path)
            .file_name()
            .map_or_else(|| path.clone(), |name| name.to_string_lossy().into_owned());
        Row {
            name,
            shown: text::tilde(&path),
            ticked: true,
            path,
        }
    }
}

#[derive(Debug)]
struct Repositories {
    rows: Vec<Row>,
    adding: Option<Editor>,
    /// The folders already pinned, which are not asked about again.
    pinned: Vec<String>,
    /// Claude or Codex ran in some folder listed, rather than every one
    /// having been typed here.
    found: bool,
    /// "Bring in 7 recent chats", ticked until unticked; shown while the
    /// repositories kept have some.
    bring_in: bool,
}

impl Default for Repositories {
    fn default() -> Self {
        Repositories {
            rows: Vec::new(),
            adding: None,
            pinned: Vec::new(),
            found: false,
            bring_in: true,
        }
    }
}

/// The onboarding screen.
#[derive(Debug)]
pub struct Onboarding {
    pub step: SetupStep,
    /// Opened from "Finish setting up": skipped steps are walked too.
    finishing: bool,
    steps: wire::Onboarding,
    /// Steps this run finished, ticked along the top before the daemon's
    /// word of them arrives.
    done: Vec<SetupStep>,
    settings: wire::Settings,
    /// What this machine is: "Mac" or "device".
    machine: String,
    local_host: Vec<u8>,
    rename: Option<Editor>,
    pairing: Pairing,
    /// The phone this run paired, for the screens after.
    paired: Option<wire::Peer>,
    /// Who else it is paired with, when the person said to.
    will: Option<String>,
    /// The phone paired and has yet to say whether it is signed in: when to
    /// stop waiting for it, in Unix milliseconds.
    phone_wait: Option<i64>,
    /// The account this machine is signed in to, as people know it.
    account: String,
    /// That account is on the free plan, whose relay connects no phone.
    free: bool,
    start_at_login: bool,
    keep_awake: bool,
    sign_in: SignIn,
    repositories: Repositories,
    auto_reports: bool,
    /// Claude Code's and Codex's readiness on this machine, for Welcome:
    /// name, state in words, and whether an agent can start with it.
    readiness: Vec<Readiness>,
    /// Which comes first, the phone or the account.
    order: ui_view::SetupOrder,
    /// The person turned to their account from the pairing screen.
    through_account: bool,
    /// The client runs over SSH: no browser opens here, so sign-in shows
    /// its link as a code the phone's camera can open.
    over_ssh: bool,
    /// When the pairing screen first showed, for the way round after
    /// [`ui_view::CANT_FIND_AFTER`], in Unix milliseconds.
    pair_since_ms: Option<i64>,
    /// The pairing screen says why a phone may not find this machine.
    way_round_shown: bool,
    /// The focused row on a screen of choices.
    focus: usize,
    /// Why the last confirmation did not go through.
    error: Option<String>,
    /// A confirmation is on its way.
    busy: bool,
    /// Click targets on the last frame: (row, columns, what it does).
    spots: Vec<(u16, (u16, u16), Hit)>,
}

#[derive(Clone, Debug, PartialEq)]
enum Hit {
    Key(KeyEvent),
    Row(usize),
}

fn plain(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

/// One agent's line on Welcome.
#[derive(Clone, Debug)]
struct Readiness {
    name: String,
    /// The program's version as its host asked it; empty when not known.
    version: String,
    state: AgentState,
}

#[derive(Clone, Debug, PartialEq)]
enum AgentState {
    /// Installed and signed in: it can start agents here.
    SignedIn,
    /// The machine has not yet said whether it is signed in.
    Checking,
    /// Installed only, with what to do to sign in.
    SignedOut(String),
    /// Missing, with where to get it.
    NotInstalled(String),
}

/// Claude Code's and Codex's readiness on the machine `host`, as its entry
/// says: installed, signed in, or what to do.
fn readiness(fleet: &FleetState, host: &[u8]) -> Vec<Readiness> {
    let Some(entry) = fleet.host(host) else {
        return Vec::new();
    };
    entry
        .providers
        .iter()
        .filter(|provider| wire::agents::own_provider(&provider.provider).is_some())
        .map(|provider| {
            let descriptor = provider.descriptor.as_ref();
            let state = match provider.signed_in {
                _ if !provider.installed => {
                    let site = provider.install_url.trim_start_matches("https://");
                    AgentState::NotInstalled(site.to_owned())
                }
                Some(true) => AgentState::SignedIn,
                Some(false) => AgentState::SignedOut(
                    descriptor.map_or_else(String::new, |said| said.sign_in_hint.clone()),
                ),
                None => AgentState::Checking,
            };
            Readiness {
                name: provider.name().to_owned(),
                version: descriptor
                    .map_or("", |said| number_of(&said.version))
                    .to_owned(),
                state,
            }
        })
        .collect()
}

/// The number in what a program says its version is: "2.1.300" of "2.1.300
/// (Claude Code)", "0.166.0" of "codex-cli 0.166.0".
fn number_of(version: &str) -> &str {
    version
        .split_whitespace()
        .find(|word| word.starts_with(|c: char| c.is_ascii_digit()))
        .unwrap_or_default()
}

fn peer_of(ask: &wire::WaitingAsk) -> wire::Peer {
    let peer = ask.peer.clone().unwrap_or_default();
    wire::Peer {
        host_id: peer.host_id,
        name: peer.name,
        ..Default::default()
    }
}

/// The page a pairing link opens, without the invitation after `#`.
fn page_of(link: &str) -> Option<&str> {
    link.split_once('#').map(|(page, _)| page)
}

impl Onboarding {
    /// Onboarding opened at `step`, with what to do as it shows.
    #[allow(clippy::too_many_arguments)]
    pub fn open(
        step: SetupStep,
        finishing: bool,
        steps: wire::Onboarding,
        settings: wire::Settings,
        machine: &str,
        local_host: &[u8],
        over_ssh: bool,
        fleet: &FleetState,
    ) -> (Onboarding, Vec<SetupEffect>) {
        let order = ui_view::setup_order(steps.reach.as_ref(), over_ssh);
        let mut onboarding = Onboarding {
            readiness: readiness(fleet, local_host),
            order,
            through_account: false,
            over_ssh,
            pair_since_ms: None,
            way_round_shown: false,
            step,
            finishing,
            steps,
            done: Vec::new(),
            auto_reports: settings.auto_reports,
            settings,
            machine: machine.to_owned(),
            local_host: local_host.to_vec(),
            rename: None,
            pairing: Pairing::default(),
            paired: None,
            will: None,
            phone_wait: None,
            account: String::new(),
            free: false,
            start_at_login: true,
            keep_awake: true,
            sign_in: SignIn::default(),
            repositories: Repositories::default(),
            focus: 0,
            error: None,
            busy: false,
            spots: Vec::new(),
        };
        let effects = onboarding.enter(step, fleet);
        (onboarding, effects)
    }

    /// What this run shows: the step on screen, then what follows.
    fn enter(&mut self, step: SetupStep, fleet: &FleetState) -> Vec<SetupEffect> {
        self.step = step;
        self.focus = 0;
        self.error = None;
        self.busy = false;
        self.rename = None;
        let mut effects = vec![SetupEffect::Answer(Answer::Shown(step.id() as i32))];
        match step {
            SetupStep::Welcome => self.auto_reports = self.settings.auto_reports,
            SetupStep::PairPhone => {
                effects.push(SetupEffect::Pair(PairAct::ShowCode { introduce: true }));
            }
            SetupStep::KeepReachable => {
                // Both on until the person has answered; after that, what
                // they chose.
                let confirmed = !ui_view::step_open(&self.steps, step);
                self.start_at_login = !confirmed || self.settings.start_at_login == Some(true);
                self.keep_awake = !confirmed || self.settings.keep_awake;
            }
            SetupStep::SignIn => {
                self.sign_in.also = self
                    .paired
                    .as_ref()
                    .filter(|_| self.phone_signed_in(fleet) != Some(true))
                    .map(|peer| (peer.host_id.clone(), peer.name.clone()));
                self.sign_in.also_ticked = self.sign_in.also.is_some();
                self.sign_in.offering =
                    self.sign_in.also.is_some() && !ui_view::step_open(&self.steps, step);
                effects.extend(self.count_offer());
            }
            SetupStep::Repositories => {
                let folders = fleet
                    .host(&self.local_host)
                    .map(|entry| entry.folders.clone())
                    .unwrap_or_default();
                self.suggestions(folders);
            }
            SetupStep::FirstAgent => {}
        }
        effects
    }

    /// Where the run stands, for the shared rules.
    fn run(&self, fleet: &FleetState) -> ui_view::SetupRun {
        ui_view::SetupRun {
            finishing: self.finishing,
            paired: self.paired.is_some(),
            phone_signed_out: self.paired.is_some() && self.phone_signed_in(fleet) != Some(true),
            order: self.order,
            through_account: self.through_account,
        }
    }

    /// What leaving the step on screen undoes.
    fn leave(&mut self) -> Vec<SetupEffect> {
        let mut effects = Vec::new();
        match self.step {
            SetupStep::PairPhone => {
                self.pairing = Pairing::default();
                self.phone_wait = None;
                effects.push(SetupEffect::Pair(PairAct::Stop));
            }
            SetupStep::SignIn if self.sign_in.waiting => {
                self.sign_in.waiting = false;
                self.sign_in.code = None;
                effects.push(SetupEffect::CancelSignIn);
            }
            _ => {}
        }
        effects
    }

    /// On to the step after the one on screen, or home after the last.
    fn advance(&mut self, fleet: &FleetState) -> Vec<SetupEffect> {
        let mut effects = self.leave();
        let run = self.run(fleet);
        match ui_view::next_step(&self.steps, Some(self.step), run) {
            Some(step) => effects.extend(self.enter(step, fleet)),
            None => {
                effects.push(SetupEffect::Home);
                if self.step == SetupStep::PairPhone
                    && let Some(phone) = &self.paired
                {
                    effects.push(SetupEffect::Paired {
                        phone: phone.name.clone(),
                        will: self.will.clone(),
                    });
                }
            }
        }
        effects
    }

    /// Whether the phone this run paired is signed in; None until it says,
    /// and when the run paired none.
    fn phone_signed_in(&self, fleet: &FleetState) -> Option<bool> {
        fleet
            .host(&self.paired.as_ref()?.host_id)
            .and_then(wire::HostEntry::account_signed_in)
    }

    /// The account this machine is signed in to, to name when offering it.
    pub fn account_changed(&mut self, profile: &wire::Profile) {
        self.account = if profile.email.is_empty() {
            profile.account_name.clone()
        } else {
            profile.email.clone()
        };
        self.free = profile.tier() == Some(wire::Tier::Free);
    }

    /// "Later": the step is skipped and the next one shows.
    fn later(&mut self, fleet: &FleetState) -> Vec<SetupEffect> {
        let mut effects = Vec::new();
        // A step just done by pairing is not put off, though the daemon's
        // word of it may still be on its way.
        if self.phone_wait.is_none() && ui_view::step_open(&self.steps, self.step) {
            effects.push(SetupEffect::Answer(Answer::Skip(self.step.id() as i32)));
        }
        effects.extend(self.advance(fleet));
        effects
    }

    pub fn paste(&mut self, pasted: &str) {
        if let Some(editor) = self.rename.as_mut().or(self.repositories.adding.as_mut()) {
            editor.insert_str(pasted.trim());
        }
    }

    /// Whether a field with text has the keys, for Ctrl+C to clear.
    pub fn field_text(&self) -> bool {
        self.rename
            .as_ref()
            .or(self.repositories.adding.as_ref())
            .is_some_and(|editor| !editor.is_empty())
    }

    pub fn kill_field(&mut self) {
        if let Some(editor) = self.rename.as_mut().or(self.repositories.adding.as_mut()) {
            editor.kill_all();
        }
    }

    // --- what comes back -------------------------------------------------

    /// The daemon's steps changed. A step it saw happen elsewhere moves
    /// the screen on.
    pub fn steps_changed(
        &mut self,
        steps: wire::Onboarding,
        fleet: &FleetState,
    ) -> Vec<SetupEffect> {
        self.steps = steps;
        let done = !ui_view::step_open(&self.steps, self.step);
        match self.step {
            SetupStep::SignIn
                if done
                    && !self.sign_in.waiting
                    && !self.sign_in.accepting
                    && !self.sign_in.offering =>
            {
                self.advance(fleet)
            }
            _ => Vec::new(),
        }
    }

    pub fn settings_changed(&mut self, settings: wire::Settings) {
        if self.rename.is_none() {
            self.settings.host_name = settings.host_name.clone();
        }
        self.settings = settings;
    }

    /// Folders this machine's entry offers after the repositories step
    /// opened join it, as the daemon finds them.
    pub fn fleet_changed(&mut self, fleet: &FleetState, now_ms: i64) -> Vec<SetupEffect> {
        // The phone just paired said whether it is signed in; or, offered
        // the account, it signed in by itself meanwhile.
        let phone = self.phone_signed_in(fleet);
        if (self.phone_wait.is_some() && phone.is_some())
            || (self.step == SetupStep::SignIn && self.sign_in.offering && phone == Some(true))
        {
            return self.advance(fleet);
        }
        if let Some(peer) = self.paired_elsewhere(fleet) {
            return self.paired_with(peer, None, fleet, now_ms);
        }
        self.readiness = readiness(fleet, &self.local_host);
        if self.step == SetupStep::Repositories
            && let Some(entry) = fleet.host(&self.local_host)
        {
            self.suggestions(entry.folders.clone());
        }
        Vec::new()
    }

    /// The code this screen shows, and who scanned it.
    pub fn pair_news(
        &mut self,
        news: PairNews,
        fleet: &FleetState,
        now_ms: i64,
    ) -> Vec<SetupEffect> {
        if self.step != SetupStep::PairPhone || self.phone_wait.is_some() {
            return Vec::new();
        }
        match news {
            PairNews::Code(link, offer) => {
                self.pairing.offer = offer;
                self.pair_since_ms.get_or_insert(now_ms);
                self.pairing.codes =
                    Code::encode(&link).map(|whole| (whole, page_of(&link).and_then(Code::encode)));
                self.pairing.joining = false;
                self.pairing.failed = None;
            }
            PairNews::Joining(_) => self.pairing.joining = true,
            PairNews::Paired(peer) => {
                let will = self.pairing.offer.will();
                return self.paired_with(peer, will, fleet, now_ms);
            }
            PairNews::Ended(end) => {
                self.pairing.failed = Some(end.words("your phone"));
            }
            PairNews::Compare { .. } => {}
        }
        Vec::new()
    }

    /// The asks to pair waiting on this machine changed: the first one to
    /// this profile takes the code's place.
    pub fn asks_changed(
        &mut self,
        asks: Vec<wire::WaitingAsk>,
        fleet: &FleetState,
        now_ms: i64,
    ) -> Vec<SetupEffect> {
        // Said yes here, the answer says how it ended, and the ask leaves
        // the list before it does.
        if self.step != SetupStep::PairPhone || self.pairing.said_yes || self.phone_wait.is_some() {
            return Vec::new();
        }
        let next = asks
            .into_iter()
            .find(|ask| ask.profile_id == self.steps.profile_id);
        if next.is_none()
            && let Some(peer) = self.paired_elsewhere(fleet)
        {
            return self.paired_with(peer, None, fleet, now_ms);
        }
        if let Some(next) = &next {
            self.pairing.failed = None;
            let held = self.pairing.ask.as_ref().map(|ask| &ask.token);
            if held != Some(&next.token) {
                self.pairing.ask_offer = Offer::pair(next.others.clone());
            }
        }
        self.pairing.ask = next;
        Vec::new()
    }

    /// The phone asking, once another client here has said yes to it.
    fn paired_elsewhere(&self, fleet: &FleetState) -> Option<wire::Peer> {
        let ask = self.pairing.ask.as_ref()?;
        let peer = ask.peer.as_ref()?;
        let trusted = fleet
            .host(&peer.host_id)
            .is_some_and(|host| host.trusted().is_some());
        (trusted && !self.pairing.said_yes).then(|| peer_of(ask))
    }

    /// A yes said here ended: the two are paired, or why they are not.
    pub fn answered(
        &mut self,
        token: &[u8],
        ended: Option<ui_view::PairEnd>,
        fleet: &FleetState,
        now_ms: i64,
    ) -> Vec<SetupEffect> {
        let Some(ask) = self.pairing.ask.take_if(|ask| ask.token == token) else {
            return Vec::new();
        };
        self.pairing.said_yes = false;
        match ended {
            None => {
                let will = self.pairing.ask_offer.will();
                self.paired_with(peer_of(&ask), will, fleet, now_ms)
            }
            Some(end) => {
                self.pairing.failed = Some(end.words(peer_name(&ask)));
                Vec::new()
            }
        }
    }

    /// The phone is paired, which ends the step; `will` says who else it is
    /// paired with.
    fn paired_with(
        &mut self,
        peer: wire::Peer,
        will: Option<String>,
        fleet: &FleetState,
        now_ms: i64,
    ) -> Vec<SetupEffect> {
        self.paired = Some(peer);
        self.will = will;
        self.pairing.ask = None;
        self.done.push(SetupStep::PairPhone);
        // Signed in here, what follows depends on whether the phone is:
        // the screen goes on saying it is pairing until the phone says.
        if !ui_view::step_open(&self.steps, SetupStep::SignIn)
            && self.phone_signed_in(fleet).is_none()
        {
            self.phone_wait = Some(now_ms + PHONE_WAIT_MS);
            self.pairing.joining = true;
            return Vec::new();
        }
        self.advance(fleet)
    }

    /// When [`tick`](Self::tick) next has something to do, in Unix
    /// milliseconds.
    pub fn due_at(&self) -> Option<i64> {
        let way_round = self.way_round_at().filter(|_| !self.way_round_shown);
        self.phone_wait.into_iter().chain(way_round).min()
    }

    /// When the pairing screen offers the way round: once no phone has
    /// answered for [`ui_view::CANT_FIND_AFTER`].
    fn way_round_at(&self) -> Option<i64> {
        // Where the account comes first, the screen says so from the start.
        let nearby = self.order == ui_view::SetupOrder::PhoneFirst && !self.through_account();
        if self.step != SetupStep::PairPhone || self.pairing.joining || !nearby {
            return None;
        }
        let after = i64::try_from(ui_view::CANT_FIND_AFTER.as_millis()).unwrap_or(i64::MAX);
        self.pair_since_ms.map(|since| since + after)
    }

    /// Offers the way round when it is due, and stops waiting for a phone
    /// that never said whether it is signed in.
    pub fn tick(&mut self, now_ms: i64, fleet: &FleetState) -> Vec<SetupEffect> {
        if self.way_round_at().is_some_and(|at| now_ms >= at) {
            self.way_round_shown = true;
        }
        match self.phone_wait {
            Some(until) if now_ms >= until => self.advance(fleet),
            _ => Vec::new(),
        }
    }

    /// The ask on screen, until it is answered here.
    fn asking(&self) -> Option<&wire::WaitingAsk> {
        let here = self.step == SetupStep::PairPhone && !self.pairing.said_yes;
        self.pairing.ask.as_ref().filter(|_| here)
    }

    pub fn sign_in_code(&mut self, code: wire::SignInCode, opened: bool) {
        self.sign_in.code = Some(code);
        self.sign_in.unopened = !opened;
    }

    /// Signed in: the phone ticked is offered the account, and the screen
    /// moves on.
    pub fn signed_in(&mut self, fleet: &FleetState) -> Vec<SetupEffect> {
        self.sign_in.waiting = false;
        self.sign_in.code = None;
        self.done.push(SetupStep::SignIn);
        let mut effects = Vec::new();
        if self.sign_in.also_ticked
            && let Some((host, _)) = &self.sign_in.also
        {
            effects.push(SetupEffect::OfferSignIn(host.clone()));
        }
        if self.step == SetupStep::SignIn {
            effects.extend(self.advance(fleet));
        }
        effects
    }

    pub fn sign_in_failed(&mut self, why: String) {
        self.sign_in.waiting = false;
        self.sign_in.accepting = false;
        self.sign_in.code = None;
        self.error = Some(why);
    }

    /// The offers paired hosts made this profile changed.
    pub fn offers_changed(&mut self, offers: Vec<wire::SignInOffer>) -> Vec<SetupEffect> {
        self.sign_in.offers = offers;
        if self.step == SetupStep::SignIn {
            self.count_offer()
        } else {
            Vec::new()
        }
    }

    /// The offer on screen, counted once as shown; or, with none, the
    /// choice to offer the paired phone, counted the same way.
    fn count_offer(&mut self) -> Vec<SetupEffect> {
        let (key, role) = match (self.sign_in.offers.first(), &self.sign_in.also) {
            (Some(offer), _) => (offer.host_id.clone(), wire::OfferRole::Receiver),
            (None, Some((host, _))) => (host.clone(), wire::OfferRole::Offerer),
            (None, None) => return Vec::new(),
        };
        if self.sign_in.offer_counted.as_ref() == Some(&key) {
            return Vec::new();
        }
        self.sign_in.offer_counted = Some(key);
        vec![SetupEffect::Answer(Answer::SignInOfferShown(role as i32))]
    }

    /// An offer was answered: accepted, this profile is signed in and the
    /// screen moves on; dismissed, the browser sign-in is offered.
    pub fn offer_answered(&mut self, accepted: bool, fleet: &FleetState) -> Vec<SetupEffect> {
        self.sign_in.accepting = false;
        if !accepted {
            return Vec::new();
        }
        self.sign_in.accepted = true;
        self.done.push(SetupStep::SignIn);
        if self.step == SetupStep::SignIn {
            self.advance(fleet)
        } else {
            Vec::new()
        }
    }

    /// The folders this machine's entry offers: those the person's chats
    /// outside amux ran in lately are suggested, ticked; those already
    /// pinned stay and are not asked about again. A folder already listed
    /// keeps its place and its tick, so the list only grows as the entry
    /// offers more.
    pub fn suggestions(&mut self, folders: Vec<wire::Folder>) {
        let (pinned, others): (Vec<_>, Vec<_>) = folders
            .into_iter()
            .partition(|folder| folder.kind() == wire::FolderKind::Pinned);
        self.repositories.pinned = pinned.into_iter().map(|folder| folder.path).collect();
        // A person on "Add a repository" stays there as rows join above it.
        let on_add = self.step == SetupStep::Repositories
            && !self.repositories.rows.is_empty()
            && self.focus == self.repositories.rows.len();
        for folder in others {
            let listed = self
                .repositories
                .rows
                .iter()
                .any(|row| row.path == folder.path);
            if folder.kind() == wire::FolderKind::History && !listed {
                self.repositories.rows.push(Row::new(folder.path));
                self.repositories.found = true;
            }
        }
        if on_add {
            self.focus = self.repositories.rows.len();
        }
    }

    /// The step's settings were taken and it is confirmed.
    pub fn confirmed(&mut self, step: SetupStep, fleet: &FleetState) -> Vec<SetupEffect> {
        self.busy = false;
        if step != self.step {
            return Vec::new();
        }
        self.done.push(step);
        self.advance(fleet)
    }

    pub fn confirm_failed(&mut self, why: String) {
        self.busy = false;
        self.error = Some(why);
    }

    // --- keys ------------------------------------------------------------

    /// The choices on the screen, for the focus to move over.
    fn rows(&self) -> usize {
        match self.step {
            SetupStep::Welcome => 1,
            SetupStep::KeepReachable => 1 + usize::from(self.settings.start_at_login.is_some()),
            SetupStep::SignIn if self.sign_in.offers.is_empty() && !self.sign_in.offering => {
                usize::from(self.sign_in.also.is_some())
            }
            SetupStep::Repositories => {
                self.repositories.rows.len() + 1 + usize::from(self.recent_chats() > 0)
            }
            _ => 0,
        }
    }

    /// How many recent chats there are to bring in from the repositories
    /// ticked and those pinned already.
    fn recent_chats(&self) -> u32 {
        let ticked = self.repositories.rows.iter().filter(|row| row.ticked);
        let kept: Vec<String> = ticked
            .map(|row| &row.path)
            .chain(&self.repositories.pinned)
            .cloned()
            .collect();
        ui_view::recent_chats_in(&self.steps, &kept)
    }

    /// The recent chats started in `path`.
    fn chats_in(&self, path: &str) -> u32 {
        let recent = self.steps.recent_chats.iter();
        recent
            .filter(|recent| recent.folder == path)
            .map(|recent| recent.chats)
            .sum()
    }

    /// The row of "Bring in 7 recent chats", below "Add a repository".
    fn bring_in_row(&self) -> usize {
        self.repositories.rows.len() + 1
    }

    /// The account leads: the order puts it first, or the person turned to
    /// it from the pairing screen.
    fn account_first(&self) -> bool {
        self.through_account || self.order != ui_view::SetupOrder::PhoneFirst
    }

    /// Whether this machine is signed in, by the daemon's word or this
    /// run's.
    fn signed_in_here(&self) -> bool {
        self.is_done(SetupStep::SignIn)
    }

    fn is_done(&self, step: SetupStep) -> bool {
        self.done.contains(&step)
            || self.steps.steps.iter().any(|at| {
                SetupStep::of(at.id()) == Some(step) && at.state() == wire::StepState::Done
            })
    }

    /// The pairing screen pairs through the account. It leads only once
    /// this machine is signed in; with the account put off, a phone on this
    /// machine's network still pairs with the code.
    fn through_account(&self) -> bool {
        self.account_first() && self.signed_in_here()
    }

    /// The pairing screen offers `a`, pairing through the account.
    fn offers_account(&self) -> bool {
        !self.through_account()
            && (self.way_round_shown || self.order != ui_view::SetupOrder::PhoneFirst)
    }

    /// A code the phone can scan to reach this machine over Tailscale works
    /// beside pairing through the account.
    fn on_tailscale(&self) -> bool {
        self.order == ui_view::SetupOrder::AccountFirst { direct_qr: true }
    }

    pub fn key(&mut self, key: KeyEvent, fleet: &FleetState) -> Vec<SetupEffect> {
        if let Some(editor) = &mut self.rename {
            match key.code {
                KeyCode::Esc => self.rename = None,
                KeyCode::Enter => {
                    let name = editor.text().trim().to_owned();
                    self.rename = None;
                    self.settings.host_name = name.clone();
                    return vec![SetupEffect::Rename(name)];
                }
                _ => {
                    editor.key(key);
                }
            }
            return Vec::new();
        }
        if let Some(editor) = &mut self.repositories.adding {
            match key.code {
                KeyCode::Esc => self.repositories.adding = None,
                KeyCode::Enter => {
                    let typed = editor.text().trim().to_owned();
                    self.repositories.adding = None;
                    if !typed.is_empty() {
                        let path = typed_folder(&typed);
                        let rows = &mut self.repositories.rows;
                        self.focus = match rows.iter().position(|row| row.path == path) {
                            Some(at) => {
                                rows[at].ticked = true;
                                at
                            }
                            None => {
                                rows.push(Row::new(path));
                                rows.len() - 1
                            }
                        };
                    }
                }
                _ => {
                    editor.key(key);
                }
            }
            return Vec::new();
        }
        if self.busy {
            return Vec::new();
        }
        if let Some(ask) = self.asking() {
            let (profile, token) = (ask.profile_id.clone(), ask.token.clone());
            match key.code {
                KeyCode::Char('y') => {
                    let yes = PairAct::yes(profile, token, &self.pairing.ask_offer);
                    self.pairing.said_yes = true;
                    return vec![SetupEffect::Pair(yes)];
                }
                KeyCode::Char('n') => {
                    self.pairing.ask = None;
                    return vec![SetupEffect::Pair(PairAct::no(profile, token, false))];
                }
                KeyCode::Char(' ') => {
                    self.pairing.ask_offer.toggle();
                    return Vec::new();
                }
                _ => {}
            }
        }
        let rows = self.rows();
        match key.code {
            KeyCode::Esc if self.step == SetupStep::SignIn && self.sign_in.waiting => {
                return self.leave();
            }
            KeyCode::Esc => return self.later(fleet),
            KeyCode::Up | KeyCode::Char('k') if rows > 0 => {
                self.focus = self.focus.saturating_sub(1);
            }
            KeyCode::Down | KeyCode::Char('j') if rows > 0 => {
                self.focus = (self.focus + 1).min(rows - 1);
            }
            // What a code does is fixed as it is made, so the other way
            // round is another code.
            KeyCode::Char(' ')
                if self.step == SetupStep::PairPhone && !self.pairing.offer.is_empty() =>
            {
                self.pairing.offer.toggle();
                return vec![SetupEffect::Pair(PairAct::ShowCode {
                    introduce: self.pairing.offer.taken(),
                })];
            }
            KeyCode::Char(' ') => self.toggle(self.focus),
            KeyCode::Enter => return self.primary(fleet),
            KeyCode::Char('r') if self.step == SetupStep::Welcome => {
                let mut editor = Editor::default();
                editor.set(&self.settings.host_name, Vec::new());
                self.rename = Some(editor);
            }
            KeyCode::Char('a') if self.step == SetupStep::PairPhone && self.offers_account() => {
                self.through_account = true;
                // Signed in already, the same screen pairs through the
                // account; otherwise signing in comes first, though it may
                // have been put off before.
                if !self.signed_in_here() {
                    let mut effects = self.leave();
                    effects.extend(self.enter(SetupStep::SignIn, fleet));
                    return effects;
                }
            }
            KeyCode::Char('n') if self.step == SetupStep::SignIn => {
                if let Some(offer) = self.sign_in.offers.first() {
                    let host_id = offer.host_id.clone();
                    self.sign_in.offers.remove(0);
                    return vec![SetupEffect::AnswerOffer {
                        host_id,
                        accept: false,
                    }];
                }
            }
            _ => {}
        }
        Vec::new()
    }

    fn toggle(&mut self, row: usize) {
        match self.step {
            SetupStep::Welcome => self.auto_reports = !self.auto_reports,
            SetupStep::KeepReachable => {
                if self.settings.start_at_login.is_some() && row == 0 {
                    self.start_at_login = !self.start_at_login;
                } else {
                    self.keep_awake = !self.keep_awake;
                }
            }
            SetupStep::SignIn if !self.sign_in.offering => {
                self.sign_in.also_ticked = !self.sign_in.also_ticked;
            }
            SetupStep::Repositories if row == self.bring_in_row() => {
                self.repositories.bring_in = !self.repositories.bring_in;
            }
            SetupStep::Repositories => match self.repositories.rows.get_mut(row) {
                Some(row) => row.ticked = !row.ticked,
                None => self.repositories.adding = Some(Editor::default()),
            },
            _ => {}
        }
    }

    /// Enter: the step's own action.
    fn primary(&mut self, fleet: &FleetState) -> Vec<SetupEffect> {
        match self.step {
            SetupStep::Welcome => self.confirm(wire::UpdateSettingsRequest {
                auto_reports: Some(self.auto_reports),
                ..Default::default()
            }),
            SetupStep::PairPhone => Vec::new(),
            SetupStep::KeepReachable => {
                let settings = wire::UpdateSettingsRequest {
                    start_at_login: self
                        .settings
                        .start_at_login
                        .is_some()
                        .then_some(self.start_at_login),
                    keep_awake: Some(self.keep_awake),
                    ..Default::default()
                };
                self.confirm(settings)
            }
            SetupStep::SignIn => {
                if self.sign_in.waiting || self.sign_in.accepting {
                    return Vec::new();
                }
                self.error = None;
                if self.sign_in.offering {
                    let mut effects = Vec::new();
                    if let Some((host, _)) = &self.sign_in.also {
                        effects.push(SetupEffect::OfferSignIn(host.clone()));
                    }
                    effects.extend(self.advance(fleet));
                    return effects;
                }
                if let Some(offer) = self.sign_in.offers.first() {
                    self.sign_in.accepting = true;
                    return vec![SetupEffect::AnswerOffer {
                        host_id: offer.host_id.clone(),
                        accept: true,
                    }];
                }
                self.sign_in.waiting = true;
                vec![SetupEffect::SignIn]
            }
            SetupStep::Repositories => {
                if self.focus == self.repositories.rows.len() {
                    self.repositories.adding = Some(Editor::default());
                    return Vec::new();
                }
                let mut paths: Vec<String> = Vec::new();
                for Row { path, ticked, .. } in &self.repositories.rows {
                    if *ticked && !self.repositories.pinned.contains(path) && !paths.contains(path)
                    {
                        paths.push(path.clone());
                    }
                }
                self.busy = true;
                self.error = None;
                vec![SetupEffect::Pin {
                    paths,
                    bring_in_recent_chats: self.recent_chats() > 0 && self.repositories.bring_in,
                }]
            }
            SetupStep::FirstAgent => self.advance(fleet),
        }
    }

    /// Applies the screen's choices; the step is confirmed with them while
    /// it is still to do.
    fn confirm(&mut self, settings: wire::UpdateSettingsRequest) -> Vec<SetupEffect> {
        self.busy = true;
        self.error = None;
        vec![SetupEffect::Confirm {
            settings: Box::new(settings),
            step: Some(self.step),
        }]
    }

    pub fn mouse(&mut self, mouse: MouseEvent, fleet: &FleetState) -> Vec<SetupEffect> {
        if mouse.kind != MouseEventKind::Down(MouseButton::Left) {
            return Vec::new();
        }
        let hit = self
            .spots
            .iter()
            .find(|(row, (from, to), _)| *row == mouse.row && (*from..*to).contains(&mouse.column))
            .map(|(.., hit)| hit.clone());
        match hit {
            Some(Hit::Key(key)) => self.key(key, fleet),
            Some(Hit::Row(row)) => {
                self.focus = row;
                self.toggle(row);
                Vec::new()
            }
            None => Vec::new(),
        }
    }

    // --- drawing ---------------------------------------------------------

    /// The keys the screen's bottom line offers, most needed first.
    fn hints(&self) -> Vec<(&'static str, &'static str, KeyEvent)> {
        let enter = |word| ("enter", word, plain(KeyCode::Enter));
        let escape = |word| ("esc", word, plain(KeyCode::Esc));
        let letter = |name: &'static str, word, letter| (name, word, plain(KeyCode::Char(letter)));
        if self.rename.is_some() {
            return vec![enter("save"), escape("cancel")];
        }
        if self.repositories.adding.is_some() {
            return vec![enter("add"), escape("cancel")];
        }
        let later = escape("later");
        let toggle = letter("space", "toggle", ' ');
        match self.step {
            SetupStep::Welcome => {
                vec![enter("continue"), toggle, letter("r", "rename", 'r'), later]
            }
            SetupStep::PairPhone => {
                let mut keys = Vec::new();
                let offer = if self.asking().is_some() {
                    keys.push(letter("y", "they match", 'y'));
                    keys.push(letter("n", "not now", 'n'));
                    &self.pairing.ask_offer
                } else {
                    if self.offers_account() {
                        keys.push(letter("a", "pair through my account", 'a'));
                    }
                    &self.pairing.offer
                };
                if !offer.is_empty() {
                    keys.push(toggle);
                }
                keys.push(later);
                keys
            }
            SetupStep::KeepReachable => vec![enter("continue"), toggle, later],
            SetupStep::SignIn if self.sign_in.offering => vec![enter("sign it in"), later],
            SetupStep::SignIn if self.sign_in.waiting => vec![escape("cancel")],
            SetupStep::SignIn if self.sign_in.accepting => vec![later],
            SetupStep::SignIn if !self.sign_in.offers.is_empty() => vec![
                enter("sign in"),
                letter("n", "use another account", 'n'),
                later,
            ],
            SetupStep::SignIn if self.sign_in.also.is_some() => {
                vec![enter("sign in"), toggle, later]
            }
            SetupStep::SignIn => vec![enter("sign in"), later],
            SetupStep::Repositories if self.focus == self.repositories.rows.len() => {
                vec![enter("add a repository"), later]
            }
            SetupStep::Repositories => vec![enter("finish"), toggle, later],
            SetupStep::FirstAgent => vec![later],
        }
    }

    pub fn draw(
        &mut self,
        paint: &mut Paint<'_>,
        area: Rect,
        footer: Option<Line<'static>>,
        theme: Theme,
    ) {
        let width = usize::from(area.width);
        let height = usize::from(area.height);
        self.spots.clear();
        if height < 4 || width < 2 * MARGIN + 8 {
            return;
        }
        let mut screen = Screen::new(width, height, theme);
        // The app's name and the steps, where home has its name.
        screen.gap(1);
        screen.line(self.steps_line(width, theme));
        screen.space();

        let cursor = match self.step {
            SetupStep::Welcome => self.welcome_body(&mut screen),
            SetupStep::PairPhone => {
                self.pair_body(&mut screen);
                None
            }
            SetupStep::KeepReachable => {
                self.keep_body(&mut screen);
                None
            }
            SetupStep::SignIn => {
                self.sign_in_body(&mut screen);
                None
            }
            SetupStep::Repositories => self.repositories_body(&mut screen),
            SetupStep::FirstAgent => None,
        };
        if let Some(error) = &self.error {
            screen.gap(1);
            screen.words(error, theme.warning());
        }
        let keep = screen.keep;
        screen.lines.truncate(keep);
        screen.spots.retain(|(row, ..)| usize::from(*row) < keep);
        screen.lines.resize(keep, Line::default());
        screen.gap(1);
        // The key line, or the app's notice in its place.
        let mut keys = screen.start(0);
        match footer {
            Some(footer) => {
                let spans = footer
                    .spans
                    .into_iter()
                    .skip_while(|span| span.content.trim().is_empty());
                keys.spans.extend(spans);
            }
            None => {
                let hints = self.hints();
                let pairs: Vec<(&str, &str)> =
                    hints.iter().map(|(key, word, _)| (*key, *word)).collect();
                let row = screen.lines.len() as u16;
                for (at, (from, to)) in
                    text::push_hints(&mut keys, &pairs, width - 2 * MARGIN, theme)
                {
                    screen
                        .spots
                        .push((row, (from as u16, to as u16), Hit::Key(hints[at].2)));
                }
            }
        }
        screen.line(keys);
        screen.lines.truncate(height);
        self.spots = screen
            .spots
            .into_iter()
            .map(|(row, (from, to), hit)| (area.y + row, (area.x + from, area.x + to), hit))
            .collect();
        paint.render_widget(Paragraph::new(screen.lines), area);
        if let Some((x, y)) = cursor {
            paint.set_cursor_position(Position::new(
                area.x + x.min(width.saturating_sub(1)) as u16,
                area.y + y as u16,
            ));
        }
    }

    /// `amux` on the left and the steps by name on the right: those done
    /// ticked, the one on screen dotted. A narrow window names the one on
    /// screen alone.
    fn steps_line(&self, width: usize, theme: Theme) -> Line<'static> {
        let mut line = Line::from(Span::raw(" ".repeat(MARGIN)));
        push(&mut line, "amux", theme.emphasis(), width);
        let phone = (SetupStep::PairPhone, "Phone");
        let account = (SetupStep::SignIn, "Account");
        let (order, [second, third]) = if self.account_first() {
            (
                ui_view::SetupOrder::AccountFirst { direct_qr: false },
                [account, phone],
            )
        } else {
            (ui_view::SetupOrder::PhoneFirst, [phone, account])
        };
        let Some(now) = ui_view::setup_part(self.step, order).map(usize::from) else {
            return line;
        };
        let parts = [
            (SetupStep::Welcome, "Welcome"),
            second,
            third,
            (SetupStep::Repositories, "Repositories"),
        ];
        let mut named = Line::default();
        for (at, (step, name)) in parts.into_iter().enumerate() {
            let (mark, mark_ink, ink) = if at + 1 == now {
                ("● ", theme.attention(), theme.emphasis())
            } else if self.is_done(step) {
                ("✓ ", theme.ok(), theme.muted())
            } else {
                ("○ ", theme.faint(), theme.faint())
            };
            let gap = if at == 0 { "" } else { "   " };
            named.spans.extend([
                Span::raw(gap),
                Span::styled(mark, mark_ink),
                Span::styled(name, ink),
            ]);
        }
        let room = width - 2 * MARGIN - "amux".len() - GAP;
        if text::line_width(&named) > room {
            named = Line::from(vec![
                Span::styled("● ", theme.attention()),
                Span::styled(parts[now - 1].1, theme.emphasis()),
                Span::styled(format!("   {now} of {}", parts.len()), theme.faint()),
            ]);
        }
        if text::line_width(&named) <= room {
            let at = width - MARGIN - text::line_width(&named);
            text::pad_to(&mut line, at);
            line.spans.extend(named.spans);
        }
        line
    }

    /// This machine in a sentence: "this Mac" at its own keyboard, and its
    /// name over SSH, where "this" would be the one typed on.
    fn this(&self) -> String {
        if self.over_ssh {
            self.settings.host_name.clone()
        } else {
            format!("this {}", self.machine)
        }
    }

    /// The network a phone has to share with this machine.
    fn network(&self) -> String {
        if self.over_ssh {
            format!("On {}'s network", self.settings.host_name)
        } else {
            "On this network".to_owned()
        }
    }

    fn welcome_body(&self, screen: &mut Screen) -> Option<(usize, usize)> {
        let theme = screen.theme;
        let mut cursor = None;
        screen.title(
            "Welcome to amux",
            &format!(
                "Agents run on {}. Follow them, answer them and start new ones from your phone.",
                self.this()
            ),
        );
        screen.space();

        let names = self.readiness.iter().map(|agent| agent.name.as_str());
        let widest = names.map(text::str_width).max().unwrap_or(0);
        let label = (widest + 3).max(10);
        let kind = if self.over_ssh {
            "device"
        } else {
            &self.machine
        };
        screen.rule(&format!("This {kind}"));
        let mut line = screen.start(2);
        push(&mut line, "Name", theme.muted(), screen.width);
        text::pad_to(&mut line, MARGIN + 2 + label);
        match &self.rename {
            Some(editor) => {
                let at = Self::field(&mut line, editor, screen.width, theme);
                cursor = Some((at, screen.lines.len()));
            }
            None => {
                push(
                    &mut line,
                    &self.settings.host_name,
                    theme.bright(),
                    screen.width,
                );
                let seen = "   as your phone will see it";
                if text::line_width(&line) + seen.len() + MARGIN <= screen.width {
                    push(&mut line, seen, theme.faint(), screen.width);
                }
            }
        }
        screen.line(line);
        screen.space();

        screen.rule("Agents");
        let versions = self.readiness.iter().map(|agent| agent.version.as_str());
        let version = (versions.map(text::str_width).max().unwrap_or(0) + 3).max(10);
        for agent in &self.readiness {
            let mut line = screen.start(2);
            push(&mut line, &agent.name, theme.text(), screen.width);
            text::pad_to(&mut line, MARGIN + 2 + label);
            let number = match agent.version.as_str() {
                "" => "—",
                number => number,
            };
            push(&mut line, number, theme.faint(), screen.width);
            text::pad_to(&mut line, MARGIN + 2 + label + version);
            let (mark, mark_ink, words, then) = match &agent.state {
                AgentState::SignedIn => ("✓ ", theme.ok(), "signed in", ""),
                AgentState::Checking => ("○ ", theme.faint(), "checking…", ""),
                AgentState::SignedOut(hint) => {
                    ("○ ", theme.warning(), "not signed in", hint.as_str())
                }
                AgentState::NotInstalled(site) => {
                    ("○ ", theme.faint(), "not installed", site.as_str())
                }
            };
            let ink = match agent.state {
                AgentState::NotInstalled(_) | AgentState::Checking => theme.faint(),
                _ => theme.muted(),
            };
            let edge = screen.width - MARGIN;
            push(&mut line, mark, mark_ink, edge);
            push(&mut line, words, ink, edge);
            if !then.is_empty() {
                push(&mut line, format!("   {then}"), theme.faint(), edge);
            }
            screen.line(line);
        }
        // Only once every check is in: an agent still being checked may be
        // ready.
        if !self
            .readiness
            .iter()
            .any(|agent| matches!(agent.state, AgentState::SignedIn | AgentState::Checking))
        {
            screen.words_at(
                2,
                "Install and sign in to one of them, then come back; this list updates by itself.",
                theme.muted(),
            );
        }
        screen.space();

        screen.rule("Privacy");
        self.check_row(
            screen,
            0,
            self.auto_reports,
            "Send a report automatically when something goes wrong",
            "It never includes your chats, code or file names.",
        );
        screen.gap(1);
        screen.words_at(
            2,
            "amux counts how it's used, never what you write. Settings turns it off.",
            theme.faint(),
        );
        cursor
    }

    /// A field with its text at the end of `line`: where its cursor is.
    fn field(line: &mut Line<'static>, editor: &Editor, width: usize, theme: Theme) -> usize {
        push(line, "▎ ", theme.attention(), width);
        let at = text::line_width(line);
        push(line, editor.text(), theme.text(), width);
        let before: String = editor.text().chars().take(editor.cursor_chars()).collect();
        at + text::str_width(&before)
    }

    /// A choice: its box, its words and, under them, what more there is to
    /// say.
    fn check_row(&self, screen: &mut Screen, row: usize, on: bool, words: &str, detail: &str) {
        let theme = screen.theme;
        let focused = self.focus == row;
        let ink = if focused {
            theme.emphasis()
        } else {
            theme.text()
        };
        for (at, part) in text::wrap(words, screen.room.saturating_sub(6).max(1))
            .into_iter()
            .enumerate()
        {
            let mut line = screen.start(if at == 0 { 0 } else { 6 });
            if at == 0 {
                self.check_box(&mut line, row, on, screen.width, theme);
            }
            push(&mut line, part, ink, screen.width);
            screen.row(line, row);
        }
        if !detail.is_empty() {
            screen.words_at(6, detail, theme.muted());
        }
    }

    /// The focus mark and a ticked or empty box.
    fn check_box(
        &self,
        line: &mut Line<'static>,
        row: usize,
        on: bool,
        width: usize,
        theme: Theme,
    ) {
        let focused = self.focus == row;
        push(
            line,
            if focused { "› " } else { "  " },
            theme.attention(),
            width,
        );
        let ink = match (focused, on) {
            (true, _) => theme.bright(),
            (false, true) => theme.text(),
            (false, false) => theme.muted(),
        };
        push(line, if on { "[x] " } else { "[ ] " }, ink, width);
    }

    /// A phone asks: its number, in the place of the code.
    fn ask_body(&self, ask: &wire::WaitingAsk, screen: &mut Screen) {
        let name = peer_name(ask);
        let theme = screen.theme;
        screen.title(
            &format!("{name} wants to pair"),
            "Does your phone show the same number? Confirm on both.",
        );
        screen.space();
        screen.digits(0, &ui_view::pairing_digits(ask.number));
        screen.space();
        if self.pairing.said_yes || ask.answered {
            screen.waiting(0, &format!("Waiting for {name}…"));
        } else {
            let grants = format!("Paired, it can run agents on {} as you.", self.this());
            screen.words(&grants, theme.muted());
            screen.offer(0, &self.pairing.ask_offer);
        }
    }

    fn pair_body(&self, screen: &mut Screen) {
        if let Some(ask) = &self.pairing.ask {
            return self.ask_body(ask, screen);
        }
        if self.through_account() {
            return self.account_pair_body(screen);
        }
        let theme = screen.theme;
        screen.title(
            "Connect your phone",
            &format!(
                "Pair once, and only your own phone: it can run agents on {} as you.",
                self.this()
            ),
        );
        screen.space();

        // Beside the whole code, scanning pairs; beside the page's code,
        // scanning only gets the app, which then asks.
        let name = &self.settings.host_name;
        let whole = |side: &mut Screen| {
            side.words("Scan the QR code", theme.emphasis());
            side.words(
                "With your phone's camera. No app yet? It opens the App Store or Google Play.",
                theme.muted(),
            );
            side.gap(2);
            side.words("Or ask from the app", theme.emphasis());
            side.words(&format!("Press Pair next to {name}."), theme.muted());
            side.gap(1);
            self.pair_status(side, 0);
            self.pair_help(side);
        };
        let asks = |side: &mut Screen| {
            side.gap(1);
            side.words("Pair from the app", theme.emphasis());
            side.words(
                &format!("Open it and press Pair next to {name}."),
                theme.muted(),
            );
            side.gap(1);
            self.pair_status(side, 0);
            self.pair_help(side);
        };
        if let Some((code, page)) = &self.pairing.codes {
            if screen.beside(code, true, whole) {
                return;
            }
            if let Some(page) = page
                && screen.beside(page, false, |side| {
                    side.words("Get the app", theme.emphasis());
                    side.words(
                        "Scan the QR code, or search the App Store or Google Play.",
                        theme.muted(),
                    );
                    asks(side);
                })
            {
                return;
            }
        }
        // Too small for any code: the words, and how to make room.
        screen.words("Get the app", theme.emphasis());
        screen.words(
            "Search for amux in the App Store or Google Play.",
            theme.muted(),
        );
        asks(screen);
        if let Some((_, Some(page))) = &self.pairing.codes {
            screen.gap(1);
            screen.room_for(page, "to show a QR code");
        }
    }

    /// What to do when the phone can't reach this machine: after a while
    /// where it probably shares a network, from the start where it probably
    /// doesn't.
    fn pair_help(&self, side: &mut Screen) {
        let theme = side.theme;
        if let ui_view::SetupOrder::AccountFirst { direct_qr } = self.order {
            side.gap(1);
            let name = self.this();
            let reach = match (self.over_ssh, direct_qr) {
                (_, true) => {
                    format!(
                        "Your phone has to be on {name}'s network, or on its Tailscale network."
                    )
                }
                (true, false) => format!("Your phone has to be on {name}'s network."),
                (false, false) => format!("Your phone can't share a network with {name}."),
            };
            let away = if self.over_ssh || direct_qr {
                " From anywhere else, pair through your account."
            } else {
                " Pair through your account instead."
            };
            side.words(&format!("{reach}{away}"), theme.muted());
        } else if self.way_round_shown {
            side.space();
            side.words(
                &format!("Phone can't find {}?", self.this()),
                theme.emphasis(),
            );
            side.words(
                "They need to be on the same network. Guest or office Wi-Fi, or a VPN, can keep \
                 them apart.",
                theme.muted(),
            );
            if side.tall {
                side.gap(1);
            }
            side.words(
                "Or pair through your account, from any network. That needs Pro.",
                theme.muted(),
            );
        }
    }

    /// Pairing a phone signed in to the same account: it lists this machine,
    /// and asks it.
    fn account_pair_body(&self, screen: &mut Screen) {
        let theme = screen.theme;
        let name = &self.settings.host_name;
        let sub = match (self.account.as_str(), self.free) {
            ("", false) => "You're signed in to amux.".to_owned(),
            (account, false) => format!("You're signed in as {account}."),
            ("", true) => "You're on the free plan, so amux's relay can't connect your phone \
                           yet."
                .to_owned(),
            (account, true) => format!(
                "{account} is on the free plan, so amux's relay can't connect your phone yet."
            ),
        };
        screen.title("Connect your phone", &sub);
        screen.space();

        let steps = [
            "Open amux on your phone, signed in to the same account".to_owned(),
            format!("Under Devices, press Pair on {name}"),
            "Compare the number both show".to_owned(),
        ];
        let numbered = |screen: &mut Screen, left: usize| {
            for (at, step) in steps.iter().enumerate() {
                let parts = text::wrap(step, screen.room.saturating_sub(left + 3));
                for (row, part) in parts.into_iter().enumerate() {
                    let mut line = screen.start(left);
                    let number = if row == 0 {
                        format!("{}  ", at + 1)
                    } else {
                        "   ".to_owned()
                    };
                    push(&mut line, number, theme.faint(), screen.width);
                    push(&mut line, part, theme.text(), screen.width);
                    screen.line(line);
                }
            }
        };
        let whole = self
            .pairing
            .codes
            .as_ref()
            .filter(|_| self.on_tailscale())
            .map(|(whole, _)| whole);
        if let Some(code) = whole
            && screen.beside(code, true, |side| {
                side.words("Scan the QR code", theme.emphasis());
                side.words(
                    "If your phone is on the same Tailscale network.",
                    theme.muted(),
                );
                side.gap(2);
                if self.free {
                    side.words("Or ask from the app", theme.emphasis());
                    side.words(
                    &format!(
                        "{}, press Pair on {name} under Devices. From anywhere else, get Pro at \
                             amux.sh/offer first.",
                        self.network()
                    ),
                    theme.muted(),
                );
                } else {
                    side.words("Or pair from anywhere", theme.emphasis());
                    numbered(side, 0);
                }
                side.gap(1);
                self.pair_status(side, 0);
            })
        {
            return;
        }

        let left = if self.free {
            screen.table(
                ["Your phone", "What to do"],
                &[
                    [
                        self.network(),
                        format!("Press Pair on {name} under Devices"),
                    ],
                    [
                        "Anywhere else".to_owned(),
                        "Get Pro at amux.sh/offer, then do the same".to_owned(),
                    ],
                ],
            );
            2
        } else {
            numbered(screen, 2);
            5
        };
        screen.gap(1);
        self.pair_status(screen, left);
        screen.gap(1);
        screen.words_at(
            left,
            "No amux on your phone yet? It's in the App Store and on Google Play.",
            theme.faint(),
        );
        if let Some(code) = whole {
            screen.gap(1);
            screen.room_for(
                code,
                "to show a QR code for a phone on the same Tailscale network",
            );
        }
    }

    /// What pairing is waiting on, in words.
    fn pair_status(&self, screen: &mut Screen, indent: usize) {
        if self.pairing.codes.is_some() && !self.pairing.joining {
            screen.offer(indent, &self.pairing.offer);
        }
        if let Some(why) = &self.pairing.failed {
            let warning = screen.theme.warning();
            screen.words_at(indent, why, warning);
        } else if self.pairing.joining {
            screen.waiting(indent, "Your phone is pairing…");
        } else if self.pairing.codes.is_some() {
            screen.waiting(indent, "Waiting for your phone…");
        } else {
            screen.waiting(indent, "Making a code…");
        }
    }

    fn keep_body(&self, screen: &mut Screen) {
        let theme = screen.theme;
        let this = self.this();
        let why = format!("Your phone can reach {this} only while it's awake and amux is running.");
        match &self.paired {
            Some(peer) => {
                let mut line = screen.start(0);
                push(&mut line, "✓ ", theme.ok(), screen.width);
                let paired = format!("Paired with {}", peer.name);
                push(&mut line, paired, theme.emphasis(), screen.width);
                screen.line(line);
                screen.words(
                    &format!("It can now follow, answer and start agents on {this}."),
                    theme.muted(),
                );
                if let Some(will) = &self.will {
                    screen.words(will, theme.muted());
                }
                screen.space();
                screen.rule("Keep it reachable");
                screen.words_at(2, &why, theme.muted());
                screen.gap(1);
            }
            None => {
                screen.title(&format!("Keep {this} reachable"), &why);
                screen.space();
            }
        }
        let mut row = 0;
        if self.settings.start_at_login.is_some() {
            self.check_row(
                screen,
                row,
                self.start_at_login,
                "Start amux when you log in",
                "",
            );
            row += 1;
        }
        self.check_row(
            screen,
            row,
            self.keep_awake,
            &format!("Keep {this} awake while it's plugged in"),
            "On battery, only while an agent is working.",
        );
    }

    fn sign_in_body(&self, screen: &mut Screen) {
        let theme = screen.theme;
        let this = self.this();
        if self.sign_in.waiting {
            return self.waiting_body(screen);
        }
        if self.sign_in.offering
            && let Some((_, phone)) = &self.sign_in.also
        {
            let account = match self.account.as_str() {
                "" => "an account".to_owned(),
                account => account.to_owned(),
            };
            let sentence = format!(
                "{this} is signed in as {account}. On the same account, {phone} can connect from \
                 anywhere, not only on this network."
            );
            screen.title(&format!("Sign in {phone} too?"), &capital(&sentence));
            screen.space();
            self.account_table(screen);
            screen.gap(1);
            screen.words_at(2, "Your phone will ask you to confirm.", theme.muted());
            return;
        }
        if let Some(offer) = self.sign_in.offers.first() {
            let who = if offer.email.is_empty() {
                &offer.account_name
            } else {
                &offer.email
            };
            screen.title(
                &format!("Sign in as {who}?"),
                &format!(
                    "{} is signed in to this account and offers it here, so your phone can \
                     reach {this} from anywhere.",
                    offer.host_name
                ),
            );
            screen.space();
            self.account_table(screen);
            if self.sign_in.accepting {
                screen.gap(1);
                screen.waiting(0, "Signing in…");
            }
            return;
        }
        let (title, why) = if self.through_account {
            (
                "Pair from anywhere".to_owned(),
                "Sign in to amux here and on your phone, and they can find each other on any \
                 network."
                    .to_owned(),
            )
        } else {
            let why = match (&self.paired, self.order) {
                (_, ui_view::SetupOrder::AccountFirst { .. }) if self.over_ssh => format!(
                    "You're connected over SSH, so your phone may be on a different network \
                     from {this}. Signing in to amux lets it connect anyway."
                ),
                (_, ui_view::SetupOrder::AccountFirst { .. }) => format!(
                    "{} isn't on a local network your phone could share. Signing in to amux \
                     lets it connect anyway.",
                    capital(&this)
                ),
                (Some(phone), _) => format!(
                    "{} already connects on this network. Signing in to amux lets it connect \
                     from anywhere else too.",
                    phone.name
                ),
                (None, _) => "On this network your phone connects without an account. Signing \
                              in to amux lets it connect from anywhere else too."
                    .to_owned(),
            };
            (
                format!("Reach {this} from anywhere"),
                format!("Optional. {why}"),
            )
        };
        screen.title(&title, &why);
        screen.space();
        self.account_table(screen);
        if let Some((_, phone)) = &self.sign_in.also {
            screen.space();
            self.check_row(
                screen,
                0,
                self.sign_in.also_ticked,
                &format!("Also sign in {phone}"),
                "Your phone will ask you to confirm.",
            );
        }
    }

    /// What works without an account, what one adds, and what that costs.
    fn account_table(&self, screen: &mut Screen) {
        let faint = screen.theme.faint();
        screen.table(
            ["Your phone", "Connects", "Needs"],
            &[
                [self.network(), "directly".to_owned(), "nothing".to_owned()],
                [
                    "Anywhere else".to_owned(),
                    "through amux's relay".to_owned(),
                    "Pro, same account on both".to_owned(),
                ],
            ],
        );
        screen.gap(1);
        screen.words_at(
            2,
            "The relay carries encrypted traffic. It can't read your chats or code.",
            faint,
        );
    }

    /// The sign-in under way: approved in the browser that opened here, or
    /// on any device when none did.
    fn waiting_body(&self, screen: &mut Screen) {
        let theme = screen.theme;
        let Some(code) = &self.sign_in.code else {
            screen.title("Sign in", "");
            screen.space();
            screen.waiting(0, "Starting sign-in…");
            return;
        };
        if !self.over_ssh && !self.sign_in.unopened {
            screen.title(
                "Sign in with your browser",
                "Check that your browser shows this code, then approve it there.",
            );
            screen.space();
            screen.digits(0, &code.user_code);
            screen.gap(1);
            screen.waiting(0, "Waiting for your browser…");
            return;
        }
        if self.over_ssh {
            screen.title(
                "Sign in on another device",
                "There's no browser over SSH, so use your phone or laptop.",
            );
        } else {
            screen.title(
                "Sign in with any browser",
                "The browser didn't open here, so use your phone or another browser.",
            );
        }
        // In a usual 80 by 24 window the code fits only right under the
        // title.
        if screen.tall {
            screen.space();
        }
        let address = |side: &mut Screen, go: &str| {
            side.words(go, theme.emphasis());
            side.words(&code.verification_uri, theme.code());
            side.words("and enter", theme.muted());
            side.gap(1);
            side.digits(0, &code.user_code);
            side.gap(1);
            side.waiting(0, "Waiting for you to sign in…");
        };
        let tall = screen.tall;
        let drawn = Code::encode(&code.verification_uri_complete).is_some_and(|qr| {
            screen.beside(&qr, tall, |side| {
                side.words("Scan the QR code", theme.emphasis());
                side.words("With your phone's camera.", theme.muted());
                side.space();
                address(side, "Or go to");
            })
        });
        if !drawn {
            if !screen.tall {
                screen.space();
            }
            address(screen, "On your phone or laptop, go to");
        }
    }

    fn repositories_body(&self, screen: &mut Screen) -> Option<(usize, usize)> {
        let theme = screen.theme;
        let width = screen.width;
        let mut cursor = None;
        let rows = &self.repositories.rows;
        screen.title(
            "Where should agents work?",
            if self.repositories.found {
                "Your agents ran here lately. New agents offer the ticked ones first."
            } else {
                "New agents start in a repository. Add the ones you work in."
            },
        );
        screen.space();

        // Under the list: adding one, and the recent chats to bring in.
        let recent = self.recent_chats();
        let found = "From the last 30 days. Writing to one continues a copy, and the original \
                     stays as it is.";
        let mut under = 1;
        if recent > 0 {
            let detail = text::wrap(found, screen.room.saturating_sub(6)).len();
            under += if screen.tall { 2 } else { 1 } + 1 + detail;
        }
        if self.error.is_some() {
            under += 2;
        }

        if !rows.is_empty() {
            let counted = rows.iter().any(|row| self.chats_in(&row.path) > 0);
            const COUNT: &str = "Recent chats";
            let first = MARGIN + 6;
            let names = rows.iter().map(|row| text::str_width(&row.name)).max();
            let name = names.unwrap_or(0).clamp(10, (width / 3).max(10));
            let folder = first + name + 4;
            let count = if counted { COUNT.len() + 2 } else { 0 };
            let edge = width - MARGIN;
            let shown = rows.iter().map(|row| text::str_width(&row.shown)).max();
            let place = (shown.unwrap_or(0) + 4)
                .max(28)
                .min(edge.saturating_sub(folder + COUNT.len() * usize::from(counted)));
            let end = folder + place + if counted { COUNT.len() } else { 0 };
            let mut head = screen.start(6);
            push(&mut head, "Repository", theme.faint(), width);
            text::pad_to(&mut head, folder);
            push(&mut head, "Folder", theme.faint(), width);
            if count > 0 {
                text::pad_to(&mut head, folder + place);
                push(&mut head, COUNT, theme.faint(), width);
            }
            screen.line(head);
            let mut rule = screen.start(2);
            push(
                &mut rule,
                "─".repeat(end - MARGIN - 2),
                theme.hairline(),
                width,
            );
            screen.line(rule);

            // A list longer than the window shows the part around the focus.
            let room = screen.left().saturating_sub(under).max(3);
            let (from, to) = around(self.focus, rows.len(), room);
            if from > 0 {
                screen.words_at(6, &format!("↑ {from} more"), theme.faint());
            }
            for (at, row) in rows.iter().enumerate().take(to).skip(from) {
                let focused = self.focus == at;
                let mut line = screen.start(0);
                self.check_box(&mut line, at, row.ticked, width, theme);
                let (ink, path, chats) = match (focused, row.ticked) {
                    (true, true) => (theme.emphasis(), theme.muted(), theme.text()),
                    (true, false) => (theme.emphasis(), theme.faint(), theme.faint()),
                    (false, true) => (theme.text(), theme.muted(), theme.text()),
                    (false, false) => (theme.muted(), theme.faint(), theme.faint()),
                };
                push(&mut line, text::ellipsize(&row.name, name), ink, width);
                text::pad_to(&mut line, folder);
                let path_room = place.saturating_sub(usize::from(counted) * 2);
                push(
                    &mut line,
                    text::ellipsize_middle(&row.shown, path_room),
                    path,
                    width,
                );
                if counted {
                    let many = self.chats_in(&row.path);
                    let many = if many > 0 {
                        many.to_string()
                    } else {
                        String::new()
                    };
                    text::pad_to(&mut line, end - many.len());
                    push(&mut line, many, chats, width);
                }
                screen.row(line, at);
            }
            if to < rows.len() {
                let more = rows.len() - to;
                screen.words_at(6, &format!("↓ {more} more"), theme.faint());
            }
        }

        let add = rows.len();
        let focused = self.focus == add;
        let mut line = screen.start(0);
        push(
            &mut line,
            if focused { "› " } else { "  " },
            theme.attention(),
            width,
        );
        let ink = if focused {
            theme.bright()
        } else {
            theme.muted()
        };
        match &self.repositories.adding {
            Some(editor) => {
                push(&mut line, "+ ", ink, width);
                let at = Self::field(&mut line, editor, width, theme);
                if editor.is_empty() {
                    push(&mut line, "a path, such as ~/src/app", theme.faint(), width);
                }
                cursor = Some((at, screen.lines.len()));
                screen.line(line);
            }
            None => {
                push(&mut line, "+   Add a repository…", ink, width);
                screen.row(line, add);
            }
        }

        if recent > 0 {
            screen.space();
            let kept = rows.iter().filter(|row| row.ticked).map(|row| &row.path);
            let all: u32 = kept
                .chain(&self.repositories.pinned)
                .map(|path| self.chats_in(path))
                .sum();
            let words = match recent {
                1 => "Bring in 1 recent chat".to_owned(),
                // The daemon brings in no more than that many.
                many if all > many => format!("Bring in the {many} most recent chats"),
                many => format!("Bring in {many} recent chats"),
            };
            self.check_row(
                screen,
                self.bring_in_row(),
                self.repositories.bring_in,
                &words,
                found,
            );
        }
        cursor
    }
}

/// The part of a list of `len` rows shown in `room` lines around `focus`,
/// leaving a line for what is cut at each end.
fn around(focus: usize, len: usize, room: usize) -> (usize, usize) {
    if len <= room {
        return (0, len);
    }
    let focus = focus.min(len - 1);
    // From the top, only the end is cut.
    if focus < room - 1 {
        return (0, room - 1);
    }
    if focus > len - room {
        return (len + 1 - room, len);
    }
    let shown = room.saturating_sub(2).max(1);
    let from = focus + 1 - shown;
    (from, from + shown)
}

/// `words` with a capital first letter.
fn capital(words: &str) -> String {
    let mut chars = words.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// A screen's lines as they are laid, with what each row does when clicked:
/// the whole window, or the words beside a QR code.
struct Screen {
    lines: Vec<Line<'static>>,
    spots: Vec<(u16, (u16, u16), Hit)>,
    width: usize,
    /// Columns before the text.
    margin: usize,
    /// The widest a line of words runs.
    room: usize,
    /// Rows there are for lines.
    keep: usize,
    /// Two blanks between parts rather than one.
    tall: bool,
    theme: Theme,
}

impl Screen {
    fn new(width: usize, height: usize, theme: Theme) -> Screen {
        Screen {
            lines: Vec::new(),
            spots: Vec::new(),
            width,
            margin: MARGIN,
            room: (width - 2 * MARGIN).min(MEASURE),
            keep: height.saturating_sub(FOOT),
            tall: height >= TALL,
            theme,
        }
    }

    /// Rows still free.
    fn left(&self) -> usize {
        self.keep.saturating_sub(self.lines.len())
    }

    /// A line to push to, `indent` columns past the margin.
    fn start(&self, indent: usize) -> Line<'static> {
        Line::from(Span::raw(" ".repeat(self.margin + indent)))
    }

    fn gap(&mut self, rows: usize) {
        self.lines
            .extend(std::iter::repeat_n(Line::default(), rows));
    }

    /// The room between two parts of the screen.
    fn space(&mut self) {
        self.gap(if self.tall { 2 } else { 1 });
    }

    fn line(&mut self, line: Line<'static>) {
        self.lines.push(line);
    }

    /// A line that focuses and changes row `row` when clicked.
    fn row(&mut self, line: Line<'static>, row: usize) {
        let to = text::line_width(&line) as u16;
        self.spots.push((
            self.lines.len() as u16,
            (self.margin as u16, to),
            Hit::Row(row),
        ));
        self.lines.push(line);
    }

    /// Words wrapped to the room, in one style.
    fn words(&mut self, words: &str, style: Style) {
        self.words_at(0, words, style);
    }

    fn words_at(&mut self, indent: usize, words: &str, style: Style) {
        for part in text::wrap(words, self.room.saturating_sub(indent).max(1)) {
            let mut line = self.start(indent);
            push(&mut line, part, style, self.width);
            self.lines.push(line);
        }
    }

    /// The tick that brings the person's other devices along, where they
    /// have any.
    fn offer(&mut self, indent: usize, offer: &Offer) {
        if offer.is_empty() {
            return;
        }
        self.gap(1);
        for row in offer.rows(self.room.saturating_sub(indent).max(1), self.theme) {
            let mut line = self.start(indent);
            line.spans.extend(row.spans);
            self.lines.push(line);
        }
        self.gap(1);
    }

    /// What the screen is, and the sentence under it.
    fn title(&mut self, title: &str, sub: &str) {
        self.words(title, self.theme.emphasis());
        if !sub.is_empty() {
            self.words(sub, self.theme.muted());
        }
    }

    /// A section's name and a rule to the margin, as home heads its lists.
    fn rule(&mut self, name: &str) {
        let mut line = self.start(0);
        let bold = self.theme.muted().add_modifier(Modifier::BOLD);
        push(&mut line, name, bold, self.width);
        push(&mut line, " ", bold, self.width);
        let rest = (self.width - self.margin).saturating_sub(text::line_width(&line));
        push(
            &mut line,
            "─".repeat(rest),
            self.theme.hairline(),
            self.width,
        );
        self.lines.push(line);
        if self.tall {
            self.gap(1);
        }
    }

    /// Something the screen waits on.
    fn waiting(&mut self, indent: usize, words: &str) {
        let mut line = self.start(indent);
        push(&mut line, "● ", self.theme.attention(), self.width);
        push(&mut line, words, self.theme.muted(), self.width);
        self.lines.push(line);
    }

    /// Digits or a code to type elsewhere, in a block of their own.
    fn digits(&mut self, indent: usize, digits: &str) {
        for row in crate::pair::digits(digits, self.theme) {
            let mut line = self.start(indent);
            line.spans.extend(row.spans);
            self.lines.push(line);
        }
    }

    /// A small table: a faint head, a hairline, the first column in the
    /// text's ink. Where the window is too narrow for it, each row is its
    /// first cell with the others listed under it.
    fn table<const N: usize>(&mut self, head: [&str; N], rows: &[[String; N]]) {
        let theme = self.theme;
        let widths: [usize; N] = std::array::from_fn(|at| {
            let cells = rows.iter().map(|row| text::str_width(&row[at]));
            cells.chain([head[at].len()]).max().unwrap_or(0)
        });
        let whole = widths.iter().sum::<usize>() + GAP * (N - 1);
        let ink = |at: usize| if at == 0 { theme.text() } else { theme.muted() };
        if self.margin + 2 + whole + self.margin > self.width {
            // One other column needs no name beside it.
            let label = match head[1..].iter().map(|head| head.len()).max() {
                Some(longest) if N > 2 => longest + 2,
                _ => 0,
            };
            for row in rows {
                self.words_at(2, &row[0], ink(0));
                for at in 1..N {
                    let room = self.room.saturating_sub(4 + label).max(1);
                    for (line_at, part) in text::wrap(&row[at], room).into_iter().enumerate() {
                        let mut line = self.start(4);
                        if line_at == 0 && label > 0 {
                            push(&mut line, head[at], theme.faint(), self.width);
                        }
                        text::pad_to(&mut line, self.margin + 4 + label);
                        push(&mut line, part, ink(at), self.width);
                        self.lines.push(line);
                    }
                }
            }
            return;
        }
        let columns = |line: &mut Line<'static>, at: usize| {
            let before: usize = widths[..at].iter().map(|width| width + GAP).sum();
            text::pad_to(line, MARGIN + 2 + before);
        };
        let mut line = self.start(2);
        for (at, name) in head.iter().enumerate() {
            columns(&mut line, at);
            push(&mut line, name, theme.faint(), self.width);
        }
        self.lines.push(line);
        let mut line = self.start(2);
        push(&mut line, "─".repeat(whole), theme.hairline(), self.width);
        self.lines.push(line);
        for row in rows {
            let mut line = self.start(2);
            for (at, cell) in row.iter().enumerate() {
                columns(&mut line, at);
                push(&mut line, cell, ink(at), self.width);
            }
            self.lines.push(line);
        }
    }

    /// A QR code with `words` to its right, or under them in a window tall
    /// rather than wide; false, with nothing drawn, when there is room for
    /// neither.
    fn beside(&mut self, code: &Code, tall: bool, words: impl Fn(&mut Screen)) -> bool {
        let dark_ground = crate::theme::luminance(self.theme.tokens.background.rgb) < 0.18;
        let (columns, height) = code.cells();
        let side = |room: usize| {
            let mut side = Screen {
                lines: Vec::new(),
                spots: Vec::new(),
                width: room,
                margin: 0,
                room,
                keep: self.left(),
                tall,
                theme: self.theme,
            };
            words(&mut side);
            side.lines
        };
        let room = self.width - 2 * MARGIN;
        let drawn = code.lines(dark_ground, self.theme.text());
        if room >= columns + GAP + TEXT_LEAST && self.left() >= height {
            let words = side(room - columns - GAP);
            for at in 0..height.max(words.len()) {
                let mut line = self.start(0);
                if let Some(code) = drawn.get(at) {
                    line.spans.extend(code.spans.iter().cloned());
                }
                if let Some(words) = words.get(at).filter(|words| !words.spans.is_empty()) {
                    text::pad_to(&mut line, MARGIN + columns + GAP);
                    line.spans.extend(words.spans.iter().cloned());
                }
                self.line(line);
            }
            return true;
        }
        let words = side(room);
        if room >= columns && self.left() > height + words.len() {
            for line in words {
                let mut indented = self.start(0);
                indented.spans.extend(line.spans);
                self.line(indented);
            }
            self.gap(1);
            for line in drawn {
                let mut indented = self.start(0);
                indented.spans.extend(line.spans);
                self.line(indented);
            }
            return true;
        }
        false
    }

    /// How large the window has to be for `code` to show beside its words.
    fn room_for(&mut self, code: &Code, what: &str) {
        let (columns, height) = code.cells();
        let columns = columns + GAP + TEXT_LEAST + 2 * MARGIN;
        // The steps' names, the title and its sentence, their gaps and the
        // keys.
        let rows = height + if height + 10 >= TALL { 10 } else { 9 };
        self.words(
            &format!(
                "Make this window at least {columns} columns wide and {rows} rows tall {what}."
            ),
            self.theme.muted(),
        );
    }
}

/// The folder a person typed, as the daemon names it when it counts recent
/// chats: `~` is their home, and a folder that exists is in its canonical
/// form, whatever links or trailing slash it was typed with.
fn typed_folder(typed: &str) -> String {
    let path = match (typed.strip_prefix('~'), os::paths::home_dir()) {
        (Some(rest), Some(home))
            if rest.is_empty() || rest.starts_with(std::path::is_separator) =>
        {
            home.join(rest.trim_start_matches(std::path::is_separator))
        }
        _ => typed.into(),
    };
    let path = os::fs::canonical(&path).unwrap_or(path);
    path.to_string_lossy().into_owned()
}
