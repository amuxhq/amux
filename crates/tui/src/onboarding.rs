//! First-run setup: the daemon's steps drawn full-screen before home, one
//! screen a step, each with "Later", in four parts. Which step opens and
//! which comes next is the shared view's to say ([`ui_view::next_step`]),
//! including whether the phone or the account comes first; this module
//! words each step, takes its keys and says what the app should do about
//! them as [`SetupEffect`]s, and is told what came back. The first agent is
//! home's card, not a screen.
//!
//! The pairing step holds one window that takes the PIN or the QR's secret
//! while it shows, renewed before it expires and closed when the step is
//! left. After [`ui_view::CANT_FIND_AFTER`] with no phone it offers the way
//! round: the likely causes, and pairing through the account. Pairing ends on the next step still to do, or home when there is
//! none; a phone that is signed out is first offered this machine's account
//! when it has one. A step the daemon sees happen elsewhere (a phone
//! paired from another client, a sign-in from the phone) moves the screen
//! on by itself.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::Frame as Paint;
use ratatui::layout::{Position, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ui_state::FleetState;
use ui_view::SetupStep;
use wire::answer_onboarding_request::Answer;
use wire::pairing_status::Window;

use crate::editor::Editor;
use crate::qr::Code;
use crate::text::{self, push};
use crate::theme::Theme;

const MARGIN: usize = 2;
/// The text column beside the QR code is never narrower than this.
const TEXT_LEAST: usize = 34;
/// Columns between the steps and the QR code beside them.
const GAP: usize = 4;
/// How long a pairing window is asked for. Long, so the PIN does not change
/// while someone types it; the screen renews it before it ends.
pub const WINDOW_SECONDS: u64 = 10 * 60;
/// How long before a window ends the screen renews it.
const RENEW_BEFORE_MS: i64 = 30_000;
/// How long a run that could offer a phone this machine's account waits for
/// the phone just paired to say whether it is signed in. It says so as it
/// connects, right after pairing; past this it is asked about anyway, and
/// the daemon lets the offer go if the phone turns out to be signed in.
const PHONE_WAIT_MS: i64 = 3_000;

/// What automatic reports say under their switch.
const REPORTS_LINE: &str = "Never your chats, code, or file names.";
/// The one line that says usage counts are sent: they are on unless turned
/// off in Settings, and nothing waits for this line.
const USAGE_NOTICE: &str = "amux sends usage counts to help improve it, never your chats, code, or file names. You can turn this off in Settings.";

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
    /// Open the pairing window (a fresh one, closing any first) and watch it.
    OpenPairing,
    /// Close the pairing window and stop watching it.
    ClosePairing,
    /// Start the browser sign-in.
    SignIn,
    /// Abandon a browser sign-in in progress.
    CancelSignIn,
    /// A phone was paired and nothing is left to set up.
    Paired(String),
    /// Offer the paired host this account.
    OfferSignIn(Vec<u8>),
    /// Accept or dismiss a paired host's offer of its account.
    AnswerOffer { host_id: Vec<u8>, accept: bool },
    /// Open a link in the browser.
    OpenUrl(String),
    /// Onboarding is over: home.
    Home,
}

/// The pairing window as this screen holds it.
#[derive(Debug, Default)]
struct Pairing {
    window: Option<wire::PairingWindow>,
    /// When the window was opened, in Unix milliseconds.
    opened_ms: i64,
    /// The codes the window's link makes: the whole link, which pairs a
    /// phone that scans it, and the page alone, which still sends a phone
    /// to the App Store when the whole code does not fit (it takes 41
    /// columns by 21 rows, more than a usual 80 by 24 terminal has room
    /// for beside the steps).
    codes: Option<(Code, Option<Code>)>,
    status: Option<wire::PairingStatus>,
    /// A fresh window was asked for: the old one closing is not an end.
    renewing: bool,
    /// A window was seen open since the step showed. The watch's first
    /// status can be the last window's outcome, a pairing made long ago,
    /// which is not this one.
    seen_open: bool,
    /// Why no window opened.
    failed: Option<String>,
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

#[derive(Debug)]
struct Repositories {
    /// Each folder: its path, as shown, and whether it is ticked.
    rows: Vec<(String, String, bool)>,
    adding: Option<Editor>,
    /// The folders already pinned, which are not asked about again.
    pinned: Vec<String>,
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
    settings: wire::Settings,
    /// What this machine is, in "Keep this Mac awake": "Mac" or "computer".
    machine: String,
    local_host: Vec<u8>,
    rename: Option<Editor>,
    pairing: Pairing,
    /// The phone this run paired, for the screens after.
    paired: Option<wire::Peer>,
    /// The phone paired and has yet to say whether it is signed in: when to
    /// stop waiting for it, in Unix milliseconds.
    phone_wait: Option<i64>,
    /// The account this machine is signed in to, as people know it.
    account: String,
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

/// What a step is called on its screen.
pub fn title(step: SetupStep) -> &'static str {
    match step {
        SetupStep::Welcome => "Welcome to amux",
        SetupStep::PairPhone => "Connect your phone",
        SetupStep::KeepReachable => "Keep it ready",
        SetupStep::SignIn => "Reach it from anywhere",
        SetupStep::Repositories => "Repositories",
        SetupStep::FirstAgent => "Try it from your phone",
    }
}

/// One agent's line on Welcome.
#[derive(Clone, Debug)]
struct Readiness {
    name: String,
    /// What the line says of it: signed in, or what to do.
    state: String,
    /// Installed and signed in: it can start agents here.
    ready: bool,
    /// The machine has not yet said whether it is signed in.
    checking: bool,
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
            let name = provider.name().to_owned();
            let checking = provider.installed && provider.signed_in.is_none();
            let (state, ready) = if !provider.installed {
                (format!("Not installed · {}", provider.install_url), false)
            } else {
                match provider.signed_in {
                    Some(true) => ("Signed in".to_owned(), true),
                    Some(false) => {
                        let hint = provider
                            .descriptor
                            .as_ref()
                            .map(|descriptor| descriptor.sign_in_hint.as_str())
                            .unwrap_or_default();
                        (format!("Not signed in · {hint}"), false)
                    }
                    None => ("Checking…".to_owned(), false),
                }
            };
            Readiness {
                name,
                state,
                ready,
                checking,
            }
        })
        .collect()
}

/// The footer's dots: one a part, the current one filled.
fn dots(part: u8) -> String {
    (1..=4u8)
        .map(|at| if at == part { "●" } else { "○" })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A PIN as people read it aloud: two groups of three.
fn spaced(pin: &str) -> String {
    if pin.len() == 6 && pin.is_ascii() {
        format!("{} {}", &pin[..3], &pin[3..])
    } else {
        pin.to_owned()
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
            auto_reports: settings.auto_reports,
            settings,
            machine: machine.to_owned(),
            local_host: local_host.to_vec(),
            rename: None,
            pairing: Pairing::default(),
            paired: None,
            phone_wait: None,
            account: String::new(),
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
            SetupStep::PairPhone => effects.push(SetupEffect::OpenPairing),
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
            // Closed even when the window already ended with a pairing:
            // the watch on it stops too.
            SetupStep::PairPhone => {
                self.pairing = Pairing::default();
                self.phone_wait = None;
                effects.push(SetupEffect::ClosePairing);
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
                    effects.push(SetupEffect::Paired(phone.name.clone()));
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

    /// Whether a pairing window is open for this screen, which opening
    /// another replaces.
    pub fn holds_window(&self) -> bool {
        self.pairing.window.is_some()
    }

    pub fn paste(&mut self, pasted: &str) {
        if let Some(editor) = self.rename.as_mut().or(self.repositories.adding.as_mut()) {
            editor.insert_str(pasted.trim());
        }
    }

    /// Closes what the screen holds open, as the client quits.
    pub fn close(&mut self) -> Vec<SetupEffect> {
        self.leave()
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
    pub fn fleet_changed(&mut self, fleet: &FleetState) -> Vec<SetupEffect> {
        // The phone just paired said whether it is signed in; or, offered
        // the account, it signed in by itself meanwhile.
        let phone = self.phone_signed_in(fleet);
        if (self.phone_wait.is_some() && phone.is_some())
            || (self.step == SetupStep::SignIn && self.sign_in.offering && phone == Some(true))
        {
            return self.advance(fleet);
        }
        self.readiness = readiness(fleet, &self.local_host);
        if self.step == SetupStep::Repositories
            && let Some(entry) = fleet.host(&self.local_host)
        {
            self.suggestions(entry.folders.clone());
        }
        Vec::new()
    }

    /// A window opened for the pairing screen; one that answers after the
    /// screen was left is closed by the close queued after it, and is not
    /// this screen's to show or renew.
    pub fn pairing_opened(&mut self, window: wire::PairingWindow, now_ms: i64) {
        if self.step != SetupStep::PairPhone {
            return;
        }
        self.pair_since_ms.get_or_insert(now_ms);
        let codes = Code::encode(&window.qr_link).map(|whole| {
            let page = page_of(&window.qr_link).and_then(Code::encode);
            (whole, page)
        });
        self.pairing = Pairing {
            window: Some(window),
            opened_ms: now_ms,
            codes,
            status: None,
            renewing: false,
            failed: None,
            seen_open: self.pairing.seen_open,
        };
    }

    pub fn pairing_failed(&mut self, why: String) {
        self.pairing.failed = Some(why);
        self.pairing.renewing = false;
    }

    /// The pairing window's status moved: a phone proving the code, then
    /// paired, which ends the step.
    pub fn pairing_status(
        &mut self,
        status: wire::PairingStatus,
        fleet: &FleetState,
        now_ms: i64,
    ) -> Vec<SetupEffect> {
        if self.step != SetupStep::PairPhone || self.phone_wait.is_some() {
            return Vec::new();
        }
        let open = status.window() == Window::Open;
        if open {
            self.pairing.seen_open = true;
        } else if !self.pairing.seen_open {
            return Vec::new();
        }
        if !open && let Some(peer) = status.paired.clone() {
            self.paired = Some(peer);
            // Signed in here, what follows depends on whether the phone is:
            // the screen goes on saying it is pairing until the phone says.
            if !ui_view::step_open(&self.steps, SetupStep::SignIn)
                && self.phone_signed_in(fleet).is_none()
            {
                self.phone_wait = Some(now_ms + PHONE_WAIT_MS);
                self.pairing.status = Some(wire::PairingStatus {
                    joining: true,
                    ..Default::default()
                });
                return Vec::new();
            }
            return self.advance(fleet);
        }
        if self.pairing.renewing && !open {
            return Vec::new();
        }
        self.pairing.status = Some(status);
        Vec::new()
    }

    /// When the window wants renewing, in Unix milliseconds.
    pub fn renew_at(&self) -> Option<i64> {
        let window = self.pairing.window.as_ref()?;
        if self.step != SetupStep::PairPhone || self.joining() || self.pairing.renewing {
            return None;
        }
        let ttl = i64::try_from(window.ttl_seconds.saturating_mul(1000)).unwrap_or(i64::MAX);
        Some(self.pairing.opened_ms + (ttl - RENEW_BEFORE_MS).max(ttl / 2))
    }

    /// When [`tick`](Self::tick) next has something to do, in Unix
    /// milliseconds.
    pub fn due_at(&self) -> Option<i64> {
        let way_round = self.way_round_at().filter(|_| !self.way_round_shown);
        [self.phone_wait, self.renew_at(), way_round]
            .into_iter()
            .flatten()
            .min()
    }

    /// When the pairing screen offers the way round: once no phone has
    /// answered for [`ui_view::CANT_FIND_AFTER`].
    fn way_round_at(&self) -> Option<i64> {
        if self.step != SetupStep::PairPhone || self.joining() || self.through_account {
            return None;
        }
        let after = i64::try_from(ui_view::CANT_FIND_AFTER.as_millis()).unwrap_or(i64::MAX);
        self.pair_since_ms.map(|since| since + after)
    }

    /// Renews the window when it is due, and stops waiting for a phone that
    /// never said whether it is signed in.
    pub fn tick(&mut self, now_ms: i64, fleet: &FleetState) -> Vec<SetupEffect> {
        if self.way_round_at().is_some_and(|at| now_ms >= at) {
            self.way_round_shown = true;
        }
        if let Some(until) = self.phone_wait {
            return if now_ms >= until {
                self.advance(fleet)
            } else {
                Vec::new()
            };
        }
        match self.renew_at() {
            Some(at) if now_ms >= at => {
                self.pairing.renewing = true;
                vec![SetupEffect::OpenPairing]
            }
            _ => Vec::new(),
        }
    }

    fn joining(&self) -> bool {
        self.pairing
            .status
            .as_ref()
            .is_some_and(|status| status.joining)
    }

    fn locked_out(&self) -> bool {
        self.pairing
            .status
            .as_ref()
            .is_some_and(|status| status.window() == Window::LockedOut)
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
        if self.step == SetupStep::SignIn {
            self.advance(fleet)
        } else {
            Vec::new()
        }
    }

    /// The folders this machine's entry offers: those Claude Code and Codex
    /// ran in lately are suggested, ticked; those already pinned stay and
    /// are not asked about again. A folder already listed keeps its place
    /// and its tick, so the list only grows as the entry offers more.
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
                .any(|(path, ..)| *path == folder.path);
            if folder.kind() == wire::FolderKind::History && !listed {
                let shown = text::tilde(&folder.path);
                self.repositories.rows.push((folder.path, shown, true));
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
        let ticked = self.repositories.rows.iter().filter(|(.., ticked)| *ticked);
        let kept: Vec<String> = ticked
            .map(|(path, ..)| path)
            .chain(&self.repositories.pinned)
            .cloned()
            .collect();
        ui_view::recent_chats_in(&self.steps, &kept)
    }

    /// The row of "Bring in 7 recent chats", below "Add a repository".
    fn bring_in_row(&self) -> usize {
        self.repositories.rows.len() + 1
    }

    /// The pairing screen pairs through the account: the order put the
    /// account first, or the person turned to it.
    fn through_account(&self) -> bool {
        self.through_account || matches!(self.order, ui_view::SetupOrder::AccountFirst { .. })
    }

    /// The pairing screen shows the code: nearby, or on Tailscale.
    fn shows_code(&self) -> bool {
        match self.order {
            ui_view::SetupOrder::PhoneFirst => !self.through_account,
            ui_view::SetupOrder::AccountFirst { direct_qr } => direct_qr,
        }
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
                        self.focus = match rows.iter().position(|(at, ..)| *at == path) {
                            Some(at) => {
                                rows[at].2 = true;
                                at
                            }
                            None => {
                                let shown = text::tilde(&path);
                                rows.push((path, shown, true));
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
        let rows = self.rows();
        match key.code {
            KeyCode::Esc => return self.later(fleet),
            KeyCode::Up | KeyCode::Char('k') if rows > 0 => {
                self.focus = self.focus.saturating_sub(1);
            }
            KeyCode::Down | KeyCode::Char('j') if rows > 0 => {
                self.focus = (self.focus + 1).min(rows - 1);
            }
            KeyCode::Char(' ') => self.toggle(self.focus),
            KeyCode::Enter => return self.primary(fleet),
            KeyCode::Char('r') if self.step == SetupStep::Welcome => {
                let mut editor = Editor::default();
                editor.set(&self.settings.host_name, Vec::new());
                self.rename = Some(editor);
            }
            KeyCode::Char('a')
                if self.step == SetupStep::PairPhone
                    && self.way_round_shown
                    && !self.through_account() =>
            {
                self.through_account = true;
                // Signed in already, the same screen pairs through the
                // account; otherwise signing in comes first.
                if ui_view::step_open(&self.steps, SetupStep::SignIn) {
                    return self.advance(fleet);
                }
            }
            KeyCode::Char('n') if self.step == SetupStep::PairPhone && self.locked_out() => {
                self.pairing.renewing = true;
                return vec![SetupEffect::OpenPairing];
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
                Some((.., ticked)) => *ticked = !*ticked,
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
                if self.focus == self.bring_in_row() && self.recent_chats() > 0 {
                    self.toggle(self.focus);
                    return Vec::new();
                }
                let mut paths: Vec<String> = Vec::new();
                for (path, _, ticked) in &self.repositories.rows {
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
        let key = plain;
        if self.rename.is_some() || self.repositories.adding.is_some() {
            let what = if self.rename.is_some() { "save" } else { "add" };
            return vec![
                ("enter", what, key(KeyCode::Enter)),
                ("esc", "cancel", key(KeyCode::Esc)),
            ];
        }
        let later = ("esc", "later", key(KeyCode::Esc));
        let change = ("space", "change", key(KeyCode::Char(' ')));
        let next = ("enter", "continue", key(KeyCode::Enter));
        match self.step {
            SetupStep::Welcome => vec![
                next,
                change,
                ("r", "rename", key(KeyCode::Char('r'))),
                later,
            ],
            SetupStep::PairPhone if self.locked_out() => {
                vec![("n", "new code", key(KeyCode::Char('n'))), later]
            }
            SetupStep::PairPhone if self.way_round_shown && !self.through_account() => vec![
                ("a", "pair through my account", key(KeyCode::Char('a'))),
                later,
            ],
            SetupStep::PairPhone => vec![later],
            SetupStep::KeepReachable => vec![next, change, later],
            SetupStep::SignIn if self.sign_in.offering => {
                vec![("enter", "sign it in", key(KeyCode::Enter)), later]
            }
            SetupStep::SignIn if !self.sign_in.offers.is_empty() => vec![
                ("enter", "continue", key(KeyCode::Enter)),
                ("n", "use another account", key(KeyCode::Char('n'))),
                later,
            ],
            SetupStep::SignIn if self.sign_in.waiting || self.sign_in.accepting => vec![later],
            SetupStep::SignIn if self.sign_in.also.is_some() => {
                vec![("enter", "sign in", key(KeyCode::Enter)), change, later]
            }
            SetupStep::SignIn => vec![("enter", "sign in", key(KeyCode::Enter)), later],
            SetupStep::Repositories
                if self.focus == self.bring_in_row() && self.recent_chats() > 0 =>
            {
                vec![("enter", "change", key(KeyCode::Enter)), later]
            }
            SetupStep::Repositories if self.focus == self.repositories.rows.len() => vec![
                ("enter", "add a repository", key(KeyCode::Enter)),
                ("↑↓", "move", key(KeyCode::Up)),
                later,
            ],
            SetupStep::Repositories => {
                vec![next, ("space", "tick", key(KeyCode::Char(' '))), later]
            }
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
        let room = width - 2 * MARGIN;
        let mut screen = Screen::new(width, theme);
        // A blank, the title, a blank.
        screen.blank();
        let mut top = Line::from(Span::raw(" ".repeat(MARGIN)));
        let title = match self.step {
            SetupStep::SignIn if self.sign_in.offering => "Sign in your phone too".to_owned(),
            SetupStep::KeepReachable => format!("Keep {} ready", self.settings.host_name),
            step => title(step).to_owned(),
        };
        push(&mut top, title, theme.emphasis(), width);
        if let Some(part) = ui_view::setup_part(self.step, self.order) {
            let right = dots(part);
            if text::line_width(&top) + 4 + text::str_width(&right) + MARGIN <= width {
                text::push_right(&mut top, &right, theme.faint(), width - MARGIN);
            }
        }
        screen.line(top);
        screen.blank();

        // The keys below the body, a blank above them.
        let below = 2;
        let body_rows = height.saturating_sub(screen.lines.len() + below);
        let cursor = match self.step {
            SetupStep::Welcome => self.welcome_body(&mut screen),
            SetupStep::PairPhone => self.pair_body(&mut screen, body_rows),
            SetupStep::KeepReachable => {
                self.keep_body(&mut screen);
                None
            }
            SetupStep::SignIn => {
                self.sign_in_body(&mut screen, body_rows);
                None
            }
            SetupStep::Repositories => self.repositories_body(&mut screen),
            SetupStep::FirstAgent => None,
        };
        if let Some(error) = &self.error {
            screen.blank();
            screen.words(error, theme.warning());
        }
        let keep = height.saturating_sub(below);
        screen.lines.truncate(keep);
        screen.spots.retain(|(row, ..)| usize::from(*row) < keep);
        screen.lines.resize(keep, Line::default());
        screen.blank();
        // The key line, or the app's notice in its place.
        let mut keys = Line::from(Span::raw(" ".repeat(MARGIN)));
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
                for (at, (from, to)) in text::push_hints(&mut keys, &pairs, room, theme) {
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

    /// A field with its text and cursor: (line, cursor column).
    fn field(editor: &Editor, label: &str, width: usize, theme: Theme) -> (Line<'static>, usize) {
        let mut line = Line::from(Span::raw(" ".repeat(MARGIN)));
        push(&mut line, label, theme.muted(), width);
        push(&mut line, "▎ ", theme.attention(), width);
        let at = text::line_width(&line);
        push(&mut line, editor.text(), theme.text(), width);
        let before: String = editor.text().chars().take(editor.cursor_chars()).collect();
        (line, at + text::str_width(&before))
    }

    fn pair_body(&self, screen: &mut Screen, rows: usize) -> Option<(usize, usize)> {
        let theme = screen.theme;
        let width = screen.width;
        let cursor = None;
        let pin = self
            .pairing
            .window
            .as_ref()
            .and_then(|window| window.pin.clone());
        if self.through_account() {
            // The phone finds this machine through the account: sign in to
            // the same one there, pick it, and enter the PIN.
            let account = match self.account.as_str() {
                "" => "with the same account".to_owned(),
                account => format!("as {account}"),
            };
            for step in [
                format!("1. Open amux on your phone, signed in {account}."),
                format!(
                    "2. {} appears under Devices. Tap it.",
                    self.settings.host_name
                ),
                "3. Enter".to_owned(),
            ] {
                screen.words(&step, theme.text());
            }
            screen.blank();
            let mut line = Line::from(Span::raw(" ".repeat(MARGIN + 3)));
            match &pin {
                Some(pin) => push(&mut line, spaced(pin), theme.emphasis(), width),
                None => push(&mut line, "…", theme.faint(), width),
            }
            screen.line(line);
            screen.blank();
            screen.words(
                "No amux on your phone yet? Get it from the App Store or Google Play.",
                theme.muted(),
            );
            if !self.shows_code() {
                screen.blank();
                let (status, style) = self.pair_status(theme);
                screen.words(&status, style);
                return cursor;
            }
            screen.blank();
            screen.words(
                "On the same Tailscale network, scanning the code pairs directly:",
                theme.muted(),
            );
            screen.blank();
        }
        let rows = rows.saturating_sub(screen.lines.len().saturating_sub(3));

        // The steps, then what the window is doing. Beside the whole code,
        // scanning pairs and the PIN is the other way; beside the page's
        // code or none, scanning only gets the app and the PIN pairs.
        let (status, style) = self.pair_status(theme);
        let way_round = self.way_round_shown && !self.through_account();
        let steps = |scan_pairs: bool| {
            let words = |text: &str, style| Line::from(Span::styled(text.to_owned(), style));
            let (scan, enter, then, warning) = if scan_pairs {
                (
                    "Scan with your phone's camera to pair. No amux yet? It opens the App Store \
                     or Google Play.",
                    "Or enter ",
                    " in the amux app.",
                    "Whoever scans this code or enters the PIN can run agents on this device \
                     as you.",
                )
            } else {
                (
                    "1. Scan to get amux from the App Store or Google Play",
                    "2. Enter ",
                    " in the app",
                    "Whoever enters this code can run agents on this device as you.",
                )
            };
            let mut steps: Vec<Line<'static>> = vec![words(scan, theme.text()), Line::default()];
            steps.push(Line::from(vec![
                Span::styled(enter, theme.text()),
                match &pin {
                    Some(pin) => Span::styled(spaced(pin), theme.emphasis()),
                    None => Span::styled("the code", theme.text()),
                },
                Span::styled(then, theme.text()),
            ]));
            steps.push(Line::default());
            steps.push(words(&status, style));
            if way_round {
                steps.push(Line::default());
                steps.push(words(
                    &format!("Phone can't find this {}?", self.machine),
                    theme.bright(),
                ));
                steps.push(words(
                    "It may be on a different Wi-Fi, a guest or office network that keeps \
                     devices apart, or a VPN. The code keeps working; or pair through your \
                     account instead.",
                    theme.muted(),
                ));
            }
            steps.push(Line::default());
            steps.push(words(warning, theme.faint()));
            steps
        };

        let room = width - 2 * MARGIN;
        let codes = self.pairing.codes.as_ref();
        let candidates = codes.into_iter().flat_map(|(whole, page)| {
            std::iter::once((whole, true)).chain(page.as_ref().map(|page| (page, false)))
        });
        for (code, scan_pairs) in candidates {
            if screen.with_code(&steps(scan_pairs), code, rows) {
                return cursor;
            }
        }
        // Too small for any code: the steps, and how to make room.
        screen.indented(rewrap(&steps(false), room));
        if let Some((_, Some(page))) = codes {
            let (columns, height) = page.cells();
            screen.blank();
            screen.words(
                &format!(
                    "Make this window at least {} columns wide and {} rows tall to show the code.",
                    columns + TEXT_LEAST + GAP + 2 * MARGIN,
                    height + 9
                ),
                theme.muted(),
            );
        }
        cursor
    }

    /// What the pairing window is doing, in words.
    fn pair_status(&self, theme: Theme) -> (String, ratatui::style::Style) {
        if let Some(why) = &self.pairing.failed {
            (format!("Pairing could not open: {why}"), theme.warning())
        } else if self.locked_out() {
            (
                "Closed after too many wrong codes.".to_owned(),
                theme.warning(),
            )
        } else if self.joining() {
            ("Your phone is pairing…".to_owned(), theme.attention())
        } else if self.pairing.window.is_some() {
            ("Waiting for your phone…".to_owned(), theme.faint())
        } else {
            ("Opening pairing…".to_owned(), theme.faint())
        }
    }

    fn welcome_body(&self, screen: &mut Screen) -> Option<(usize, usize)> {
        let theme = screen.theme;
        let width = screen.width;
        let mut cursor = None;
        let host = &self.settings.host_name;
        screen.words(
            &format!("Agents run on {host}. Follow, answer and start them from your phone."),
            theme.text(),
        );
        screen.blank();
        // What is ready, in a column of checks: amux itself, then each
        // agent.
        const AMUX: &str = "amux";
        const SEEN_AS: &str = "Your phone will see it as ";
        let names = self.readiness.iter().map(|agent| agent.name.as_str());
        let widest = names.chain([AMUX]).map(text::str_width).max().unwrap_or(0);
        let check = |name: &str, ready: bool| {
            let mut line = Line::from(Span::raw(" ".repeat(MARGIN)));
            let (mark, ink) = if ready {
                ("✓ ", theme.ok())
            } else {
                ("· ", theme.faint())
            };
            push(&mut line, mark, ink, width);
            push(&mut line, name, theme.bright(), width);
            text::pad_to(&mut line, MARGIN + 2 + widest + 3);
            line
        };
        let mut line = check(AMUX, true);
        match &self.rename {
            Some(editor) => {
                let label = text::line_width(&line) - MARGIN;
                let (field, at) = Self::field(editor, SEEN_AS, width, theme);
                cursor = Some((label + at, screen.lines.len()));
                line.spans.extend(field.spans.into_iter().skip(1));
            }
            None => {
                push(&mut line, SEEN_AS, theme.muted(), width);
                push(&mut line, host, theme.bright(), width);
            }
        }
        screen.line(line);
        for agent in &self.readiness {
            let mut line = check(&agent.name, agent.ready);
            push(&mut line, &agent.state, theme.muted(), width - MARGIN);
            screen.line(line);
        }
        // Only once every check is in: an agent still being checked may be
        // ready.
        if !self
            .readiness
            .iter()
            .any(|agent| agent.ready || agent.checking)
        {
            screen.blank();
            screen.words(
                "Install and sign in to one of them, then come back; this list updates by itself.",
                theme.muted(),
            );
        }
        // The account comes first here, and this says why.
        if let ui_view::SetupOrder::AccountFirst { .. } = self.order {
            let why = if self.over_ssh {
                format!(
                    "You're connected to {host} over SSH, so your phone probably isn't on its network."
                )
            } else {
                format!("{host} isn't on a local network your phone could share.")
            };
            screen.blank();
            screen.words(
                &format!(
                    "{why} You'll sign in first, and your phone finds {host} through your account."
                ),
                theme.text(),
            );
        }
        screen.blank();
        self.check_row(
            screen,
            0,
            self.auto_reports,
            "Send a report automatically when something goes wrong",
        );
        // Under the switch's words, past its focus mark and box.
        let indent = MARGIN + 6;
        for part in text::wrap(REPORTS_LINE, width.saturating_sub(indent + MARGIN)) {
            let mut line = Line::from(Span::raw(" ".repeat(indent)));
            push(&mut line, part, theme.muted(), width);
            screen.line(line);
        }
        screen.blank();
        screen.words(USAGE_NOTICE, theme.faint());
        cursor
    }

    fn check_row(&self, screen: &mut Screen, row: usize, on: bool, words: &str) {
        let theme = screen.theme;
        let focused = self.focus == row;
        let mut line = Line::from(Span::raw(" ".repeat(MARGIN)));
        let lead = if focused { "› " } else { "  " };
        push(&mut line, lead, theme.attention(), screen.width);
        push(
            &mut line,
            if on { "[x] " } else { "[ ] " },
            if focused {
                theme.bright()
            } else {
                theme.muted()
            },
            screen.width,
        );
        push(
            &mut line,
            words,
            if focused {
                theme.bright()
            } else {
                theme.text()
            },
            screen.width,
        );
        screen.row(line, row);
    }

    fn keep_body(&self, screen: &mut Screen) {
        let theme = screen.theme;
        if let Some(peer) = &self.paired {
            let mut line = Line::from(Span::raw(" ".repeat(MARGIN)));
            push(&mut line, "✓ ", theme.ok(), screen.width);
            push(
                &mut line,
                format!("Paired with {}", peer.name),
                theme.bright(),
                screen.width,
            );
            screen.line(line);
            screen.blank();
        }
        screen.words(
            &format!(
                "So your phone can reach {} whenever you need it.",
                self.settings.host_name
            ),
            theme.text(),
        );
        screen.blank();
        let mut row = 0;
        if self.settings.start_at_login.is_some() {
            self.check_row(
                screen,
                row,
                self.start_at_login,
                "Start amux when you log in",
            );
            row += 1;
        }
        self.check_row(
            screen,
            row,
            self.keep_awake,
            &format!("Keep this {} awake while it's plugged in", self.machine),
        );
        screen.blank();
        screen.words(
            "On battery it stays awake only while an agent works.",
            theme.faint(),
        );
    }

    fn sign_in_body(&self, screen: &mut Screen, rows: usize) {
        let theme = screen.theme;
        if self.sign_in.offering
            && let Some((_, phone)) = &self.sign_in.also
        {
            let ask = if self.account.is_empty() {
                format!("Sign in {phone} to this device's account?")
            } else {
                format!("Sign in {phone} as {}?", self.account)
            };
            screen.words(&ask, theme.bright());
            screen.blank();
            screen.words(
                &format!(
                    "Signed in, it reaches {} from any network. It asks you to confirm there.",
                    self.settings.host_name
                ),
                theme.muted(),
            );
            return;
        }
        if let Some(offer) = self.sign_in.offers.first() {
            let who = if offer.email.is_empty() {
                &offer.account_name
            } else {
                &offer.email
            };
            screen.words(&format!("Continue as {who}"), theme.bright());
            screen.blank();
            screen.words(
                &format!(
                    "{} is signed in to this account. Signing in here too lets your phone reach {} from any network.",
                    offer.host_name, self.settings.host_name
                ),
                theme.muted(),
            );
            if self.sign_in.accepting {
                screen.blank();
                screen.words("Signing in…", theme.faint());
            }
            return;
        }
        screen.words(
            &format!(
                "Sign in to reach {} from your phone on any network, not just this one.",
                self.settings.host_name
            ),
            theme.text(),
        );
        screen.blank();
        if let Some((_, name)) = &self.sign_in.also {
            self.check_row(
                screen,
                0,
                self.sign_in.also_ticked,
                &format!("Also sign in {name}"),
            );
            screen.blank();
        }
        if self.sign_in.waiting {
            match &self.sign_in.code {
                Some(code) if self.over_ssh || self.sign_in.unopened => {
                    self.elsewhere_body(screen, code, rows);
                }
                Some(code) => {
                    let mut line = Line::from(Span::raw(" ".repeat(MARGIN)));
                    push(
                        &mut line,
                        "Approve amux in your browser. It should show ",
                        theme.text(),
                        screen.width,
                    );
                    push(&mut line, &code.user_code, theme.emphasis(), screen.width);
                    push(&mut line, ".", theme.text(), screen.width);
                    screen.line(line);
                    screen.blank();
                    screen.words("Waiting for you to sign in…", theme.faint());
                }
                None => screen.words("Starting sign-in…", theme.faint()),
            }
        }
    }

    /// Signing in on another device, since no browser opened here: where to
    /// go and the code to enter, beside a QR code that does both. Without
    /// room for the QR code, the address and the code alone.
    fn elsewhere_body(&self, screen: &mut Screen, code: &wire::SignInCode, rows: usize) {
        let theme = screen.theme;
        let words = |text: &str, style| Line::from(Span::styled(text.to_owned(), style));
        let steps = |scan: bool| {
            let lead = if self.over_ssh {
                "No browser opens over SSH, so sign in on another device."
            } else {
                "The browser did not open, so sign in on another device."
            };
            let mut steps = vec![words(lead, theme.text()), Line::default()];
            let go = if scan {
                "Scan the code with your phone's camera, or go to"
            } else {
                "On your phone or laptop, go to"
            };
            steps.extend([
                words(go, theme.text()),
                words(&code.verification_uri, theme.code()),
                words("and enter", theme.text()),
                Line::default(),
                words(&format!("   {}", code.user_code), theme.emphasis()),
                Line::default(),
                words("Waiting for you to sign in…", theme.faint()),
            ]);
            steps
        };
        let room = screen.width - 2 * MARGIN;
        // What the title and the lines above leave of the body.
        let rows = rows.saturating_sub(screen.lines.len().saturating_sub(3));
        let drawn = Code::encode(&code.verification_uri_complete)
            .is_some_and(|qr| screen.with_code(&steps(true), &qr, rows));
        if !drawn {
            screen.indented(rewrap(&steps(false), room));
        }
    }

    fn repositories_body(&self, screen: &mut Screen) -> Option<(usize, usize)> {
        let theme = screen.theme;
        let mut cursor = None;
        screen.words(
            "New agents start in a repository. These are where Claude Code and Codex ran lately:",
            theme.text(),
        );
        screen.blank();
        if self.repositories.rows.is_empty() {
            screen.words("No recent repositories found.", theme.faint());
            screen.blank();
        }
        for (row, (_, shown, ticked)) in self.repositories.rows.iter().enumerate() {
            self.check_row(screen, row, *ticked, shown);
        }
        let add = self.repositories.rows.len();
        match &self.repositories.adding {
            Some(editor) => {
                let (mut line, at) = Self::field(editor, "    Folder ", screen.width, theme);
                if editor.is_empty() {
                    push(
                        &mut line,
                        "a path, such as ~/src/app",
                        theme.faint(),
                        screen.width,
                    );
                }
                cursor = Some((at, screen.lines.len()));
                screen.line(line);
            }
            None => {
                let focused = self.focus == add;
                let mut line = Line::from(Span::raw(" ".repeat(MARGIN)));
                push(
                    &mut line,
                    if focused { "› " } else { "  " },
                    theme.attention(),
                    screen.width,
                );
                push(
                    &mut line,
                    "+ Add a repository…",
                    if focused {
                        theme.bright()
                    } else {
                        theme.muted()
                    },
                    screen.width,
                );
                screen.row(line, add);
            }
        }
        let recent = self.recent_chats();
        if recent > 0 {
            screen.blank();
            self.check_row(
                screen,
                self.bring_in_row(),
                self.repositories.bring_in,
                &match recent {
                    1 => "Bring in 1 recent chat".to_owned(),
                    many => format!("Bring in {many} recent chats"),
                },
            );
            let indent = MARGIN + 6;
            let found = "From Claude Code and Codex in these repositories, over the last two \
                         weeks. The originals stay as they are; writing to one continues a copy.";
            for part in text::wrap(found, screen.width.saturating_sub(indent + MARGIN)) {
                let mut line = Line::from(Span::raw(" ".repeat(indent)));
                push(&mut line, part, theme.muted(), screen.width);
                screen.line(line);
            }
        }
        cursor
    }
}

/// Lines `rewrap`ped to `room`: each line's words wrapped in its first
/// span's style.
fn rewrap(lines: &[Line<'static>], room: usize) -> Vec<Line<'static>> {
    let mut out = Vec::new();
    for line in lines {
        if text::line_width(line) <= room || line.spans.is_empty() {
            out.push(line.clone());
            continue;
        }
        let words: String = line
            .spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect();
        let style = line.spans[0].style;
        out.extend(
            text::wrap(&words, room)
                .into_iter()
                .map(|part| Line::from(Span::styled(part, style))),
        );
    }
    out
}

/// A screen's lines as they are laid, with what each row does when
/// clicked.
struct Screen {
    lines: Vec<Line<'static>>,
    spots: Vec<(u16, (u16, u16), Hit)>,
    width: usize,
    theme: Theme,
}

impl Screen {
    fn new(width: usize, theme: Theme) -> Screen {
        Screen {
            lines: Vec::new(),
            spots: Vec::new(),
            width,
            theme,
        }
    }

    fn blank(&mut self) {
        self.lines.push(Line::default());
    }

    fn line(&mut self, line: Line<'static>) {
        self.lines.push(line);
    }

    /// A line that focuses and changes row `row` when clicked.
    fn row(&mut self, line: Line<'static>, row: usize) {
        let to = text::line_width(&line) as u16;
        self.spots
            .push((self.lines.len() as u16, (MARGIN as u16, to), Hit::Row(row)));
        self.lines.push(line);
    }

    /// Words wrapped to the margins, in one style.
    fn words(&mut self, words: &str, style: ratatui::style::Style) {
        for part in text::wrap(words, self.width - 2 * MARGIN) {
            let mut line = Line::from(Span::raw(" ".repeat(MARGIN)));
            push(&mut line, part, style, self.width);
            self.lines.push(line);
        }
    }

    /// `words` with a QR code beside them, or below them when the window is
    /// tall rather than wide; false, with nothing drawn, when `rows` and the
    /// width have room for neither.
    fn with_code(&mut self, words: &[Line<'static>], code: &Code, rows: usize) -> bool {
        let dark_ground = crate::theme::luminance(self.theme.tokens.background.rgb) < 0.18;
        let ink = self.theme.text();
        let room = self.width - 2 * MARGIN;
        let (columns, height) = code.cells();
        if room >= TEXT_LEAST + GAP + columns && rows >= height {
            let text_room = room - GAP - columns;
            let left = rewrap(words, text_room);
            // The code sits by the words it belongs to, not across the
            // screen from them.
            let widest = left.iter().map(text::line_width).max().unwrap_or(0);
            let at_column = MARGIN + widest.min(text_room) + GAP;
            let qr = code.lines(dark_ground, ink);
            for at in 0..height.max(left.len()) {
                let mut line = Line::from(Span::raw(" ".repeat(MARGIN)));
                if let Some(words) = left.get(at) {
                    line.spans.extend(words.spans.iter().cloned());
                }
                text::pad_to(&mut line, at_column);
                if let Some(code) = qr.get(at) {
                    line.spans.extend(code.spans.iter().cloned());
                }
                self.line(line);
            }
            return true;
        }
        let left = rewrap(words, room);
        if room >= columns && rows > height + left.len() {
            self.indented(left);
            self.blank();
            self.indented(code.lines(dark_ground, ink));
            return true;
        }
        false
    }

    fn indented(&mut self, lines: Vec<Line<'static>>) {
        for line in lines {
            let mut indented = Line::from(Span::raw(" ".repeat(MARGIN)));
            indented.spans.extend(line.spans);
            self.lines.push(indented);
        }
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
