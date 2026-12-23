//! The steps after amux is first opened on a computer: naming it, pairing
//! a phone, keeping it reachable, signing in and choosing repositories,
//! with whatever was put off offered again on home.
//!
//! The daemon keeps how far each step is, derived where it can be from what
//! is so (a phone paired, the account signed in), so every client agrees
//! and a step done anywhere is not asked again. Which step comes next is
//! the shared rule's ([`crate::next_step`]). Here is the run through the
//! steps: what the person chose on the step on show, and what it is
//! waiting for.

pub mod onboarding;
mod view;

pub use view::*;
use wire::answer_onboarding_request::Answer;
use wire::{
    AnswerOnboardingResponse, GetSettingsResponse, OnboardingStepId, PinFolderResponse, StepState,
    UpdateSettingsResponse,
};

use crate::body::News;
use crate::devices::code::Code;
use crate::kit::{
    Asked, Cx, Edit, Failure, Field, Follow, Ms, NotSent, Outcome, ProfileId, Told, Words,
};
use crate::{CANT_FIND_AFTER, NotTaken, SetupOrder, SetupRun, SetupStep};

/// How long a run that could offer the phone just paired this computer's
/// account waits for the phone to say whether it is signed in. It says so
/// as it links, right after pairing; past this it goes on as if it were
/// not.
const PHONE_WAIT_MS: Ms = 3_000;

/// What a person does to it.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum SetupAct {
    /// Puts the step on show off, or goes on from one already done.
    Later,
    /// Takes the choices on the step and goes on.
    Next,
    /// The computer's name as it is typed.
    NameTyped(Edit),
    /// The name as it was, in place of what is typed.
    KeepName,
    Reports(bool),
    StartAtLogin(bool),
    KeepAwake(bool),
    /// Pairs the phone through the account, signing in first if need be.
    ThroughAccount,
    /// Says what usually keeps a phone from finding this computer, or not.
    WayRound(bool),
    /// Offers the phone just paired the account once signed in, or not.
    Also(bool),
    Tick {
        path: String,
        on: bool,
    },
    /// A folder the person picked, by its true path.
    AddFolder(String),
    BringIn(bool),
    PutAwayProblem,
    /// Walks what was put off, on home.
    Finish,
    /// No more offers to finish what was put off.
    Dismiss,
    DismissPhoneCard,
    DismissTrial,
}

#[derive(Debug, Default)]
pub struct Setup {
    /// Whether setting up opens by itself was decided, on the first steps
    /// heard.
    decided: bool,
    run: Option<Run>,
    /// The first agent a paired device started here, once it was heard
    /// what it is: one that comes while the app runs opens.
    first_agent: Option<Option<Vec<u8>>>,
    /// That agent came while the app ran, so home says where it came from.
    arrived: bool,
}

#[derive(Debug)]
struct Run {
    /// Opened from home to finish: what was put off is walked too.
    finishing: bool,
    step: SetupStep,
    /// The person is done with the step on show.
    left: bool,
    /// When the step on show opened.
    since: Ms,
    /// The devices paired with the profile, as the pairing step last saw
    /// them.
    trusted: Option<Vec<Vec<u8>>>,
    /// When the pairing step on show was seen done.
    done_at: Option<Ms>,
    /// The phone this run paired.
    paired: Option<Paired>,
    /// A computer that paired on the phone's step, which is not the phone.
    other: Option<String>,
    through_account: bool,
    way_round: bool,
    code: Option<Code>,
    asking: Option<Asked<GetSettingsResponse>>,
    read: Option<wire::Settings>,
    name: Field,
    /// The person's choices on the step on show; none is the suggestion.
    reports: Option<bool>,
    start_at_login: Option<bool>,
    keep_awake: Option<bool>,
    /// Whether to offer the phone this run paired the account once signed
    /// in; absent where there is no such phone.
    also: Option<bool>,
    /// The folders offered as repositories, ticked or not.
    rows: Vec<(String, bool)>,
    bring_in: bool,
    confirming: Option<Confirming>,
    problem: Option<NotTaken>,
}

#[derive(Debug)]
struct Paired {
    host: Vec<u8>,
    name: String,
    at: Ms,
}

/// A step's choices on their way, then the step answered.
#[derive(Debug)]
enum Confirming {
    Settings(Option<Outcome<UpdateSettingsResponse>>),
    Pinning(Vec<Option<Outcome<PinFolderResponse>>>, Option<Failure>),
    Answer(Option<Outcome<AnswerOnboardingResponse>>),
}

impl Setup {
    /// Whether the step on show is the one that names this computer.
    pub fn naming(&self) -> bool {
        let run = self.run.as_ref();
        run.is_some_and(|run| run.step == SetupStep::Welcome)
    }

    pub fn act(&mut self, profile: &ProfileId, act: SetupAct, cx: &mut Cx<'_>) {
        let told = cx.told().setup(profile).newest();
        let Some(onboarding) = told.and_then(|told| told.onboarding.clone()) else {
            return;
        };
        match act {
            SetupAct::Finish => {
                if self.run.is_none() {
                    let run = SetupRun {
                        finishing: true,
                        order: order(&onboarding),
                        ..SetupRun::default()
                    };
                    if let Some(step) = crate::next_step(&onboarding, None, run) {
                        self.run = Some(Run::open(profile, step, true, &onboarding, cx));
                    }
                }
            }
            SetupAct::Dismiss => answer(profile, Answer::Dismiss(wire::Empty {}), cx),
            SetupAct::DismissPhoneCard => {
                let done = Answer::Done(OnboardingStepId::FirstAgent as i32);
                answer(profile, done, cx);
            }
            SetupAct::DismissTrial => {
                answer(profile, Answer::DismissTrialOffer(wire::Empty {}), cx);
            }
            act => {
                if let Some(run) = &mut self.run {
                    run.act(profile, act, &onboarding, cx);
                }
            }
        }
    }

    /// Whether setting up takes the window.
    pub fn running(&self) -> bool {
        self.run.is_some()
    }

    /// `offerable`: this profile may offer its account to a device just
    /// paired.
    pub fn settle(
        &mut self,
        profile: &ProfileId,
        shown: bool,
        offerable: bool,
        cx: &mut Cx<'_>,
    ) -> Vec<News> {
        let mut news = Vec::new();
        if let Some(run) = &mut self.run {
            run.hear(profile, cx);
        }
        if !shown {
            if let Some(run) = &mut self.run {
                run.code = None;
            }
            return news;
        }
        cx.follow(Follow::Setup(profile.clone()));
        let told = cx.told().setup(profile).newest();
        let Some(onboarding) = told.and_then(|told| told.onboarding.clone()) else {
            return news;
        };
        news.extend(self.announce(profile, &onboarding, cx));
        if !std::mem::replace(&mut self.decided, true) {
            let run = SetupRun {
                order: order(&onboarding),
                ..SetupRun::default()
            };
            if let Some(step) = crate::next_step(&onboarding, None, run) {
                self.run = Some(Run::open(profile, step, false, &onboarding, cx));
            }
        }
        if let Some(run) = &mut self.run {
            if run.walk(profile, &onboarding, offerable, &mut news, cx) {
                news.extend(run.keep_up(profile, &onboarding, cx));
            } else {
                self.run = None;
            }
        }
        news
    }

    /// The first agent a paired device started opens, when it comes while
    /// the app runs; one from before is not announced.
    fn announce(
        &mut self,
        profile: &ProfileId,
        onboarding: &wire::Onboarding,
        cx: &mut Cx<'_>,
    ) -> Option<News> {
        let first = onboarding.first_agent.as_ref();
        let now = first.map(|first| first.agent_id.clone());
        let was = self.first_agent.replace(now.clone());
        let agent = now.filter(|_| was == Some(None))?;
        self.arrived = true;
        let fleet = cx.told().fleet(profile).newest();
        let here = fleet.and_then(|fleet| fleet.here())?;
        Some(News::OpenChat(crate::kit::ChatId {
            profile: profile.clone(),
            agent: crate::AgentKey {
                host: here.host_id().to_vec(),
                agent,
            },
        }))
    }
}

impl Run {
    fn open(
        profile: &ProfileId,
        step: SetupStep,
        finishing: bool,
        onboarding: &wire::Onboarding,
        cx: &mut Cx<'_>,
    ) -> Run {
        let mut run = Run {
            finishing,
            step,
            left: false,
            since: cx.now,
            trusted: None,
            done_at: None,
            paired: None,
            other: None,
            through_account: false,
            way_round: false,
            code: None,
            asking: Some(cx.installation().ask(wire::GetSettingsRequest {})),
            read: None,
            name: Field::default(),
            reports: None,
            start_at_login: None,
            keep_awake: None,
            also: None,
            rows: Vec::new(),
            bring_in: true,
            confirming: None,
            problem: None,
        };
        run.enter(profile, step, onboarding, cx);
        run
    }

    fn act(
        &mut self,
        profile: &ProfileId,
        act: SetupAct,
        onboarding: &wire::Onboarding,
        cx: &mut Cx<'_>,
    ) {
        if self.confirming.is_some() {
            return;
        }
        match act {
            SetupAct::Later if self.step == SetupStep::Welcome => {}
            SetupAct::Later => {
                // A phone just paired here has done the step, though the
                // daemon's word of it may still be on its way.
                let paired = self.step == SetupStep::PairPhone && self.paired.is_some();
                if crate::step_open(onboarding, self.step) && !paired {
                    answer(profile, Answer::Skip(self.step.id() as i32), cx);
                }
                self.left = true;
            }
            SetupAct::Next => self.confirm(profile, cx),
            SetupAct::NameTyped(edit) => self.name.edit(edit),
            SetupAct::KeepName => {
                if let Some(read) = &self.read {
                    self.name.give(Words::plain(read.host_name.clone()));
                }
            }
            SetupAct::Reports(on) => self.reports = Some(on),
            SetupAct::StartAtLogin(on) => self.start_at_login = Some(on),
            SetupAct::KeepAwake(on) => self.keep_awake = Some(on),
            SetupAct::ThroughAccount => {
                if self.step != SetupStep::PairPhone {
                    return;
                }
                self.through_account = true;
                // Signing in comes next, whether it was put off or not: it
                // is what the person just asked for. Pairing comes after
                // it, through the account.
                if crate::step_open(onboarding, SetupStep::SignIn) && !signed_in(profile, cx.told())
                {
                    self.enter(profile, SetupStep::SignIn, onboarding, cx);
                }
            }
            SetupAct::WayRound(on) => self.way_round = on,
            SetupAct::Also(on) => {
                if self.also.is_some() {
                    self.also = Some(on);
                }
            }
            SetupAct::Tick { path, on } => {
                if let Some(row) = self.rows.iter_mut().find(|(at, _)| *at == path) {
                    row.1 = on;
                }
            }
            SetupAct::AddFolder(path) => {
                let path = path.trim().trim_end_matches('/').to_owned();
                // One kept already stays kept, and is not asked about.
                if path.is_empty() || self.pinned().contains(&path) {
                    return;
                }
                match self.rows.iter_mut().find(|(at, _)| *at == path) {
                    Some(row) => row.1 = true,
                    None => self.rows.push((path, true)),
                }
            }
            SetupAct::BringIn(on) => self.bring_in = on,
            SetupAct::PutAwayProblem => self.problem = None,
            SetupAct::Finish
            | SetupAct::Dismiss
            | SetupAct::DismissPhoneCard
            | SetupAct::DismissTrial => {}
        }
    }

    fn row(&self, path: &str) -> Option<&(String, bool)> {
        self.rows.iter().find(|(at, _)| at == path)
    }

    /// The choices on the step go to the daemon, then the step is answered.
    fn confirm(&mut self, profile: &ProfileId, cx: &mut Cx<'_>) {
        self.problem = None;
        let read = self.read.as_ref();
        let change = match self.step {
            SetupStep::Welcome => {
                let name = self.name.words().trimmed().text;
                let named = read.map(|read| &read.host_name);
                wire::UpdateSettingsRequest {
                    host_name: (!name.is_empty() && named != Some(&name)).then_some(name),
                    auto_reports: Some(
                        self.reports
                            .unwrap_or(read.is_some_and(|read| read.auto_reports)),
                    ),
                    ..wire::UpdateSettingsRequest::default()
                }
            }
            SetupStep::KeepReachable => wire::UpdateSettingsRequest {
                start_at_login: read
                    .and_then(|read| read.start_at_login)
                    .map(|_| self.start_at_login.unwrap_or(true)),
                keep_awake: Some(self.keep_awake.unwrap_or(true)),
                ..wire::UpdateSettingsRequest::default()
            },
            SetupStep::Repositories => {
                let fleet = cx.told().fleet(profile).newest();
                let here = fleet.and_then(|fleet| fleet.here());
                let here = here.map(|here| here.host_id().to_vec());
                let ticked = self.rows.iter().filter(|(_, on)| *on);
                let ticked: Vec<String> = ticked.map(|(path, _)| path.clone()).collect();
                let Some(here) = here else {
                    self.problem = Some(Failure::NotSent(NotSent::Unreachable).into());
                    return;
                };
                let pins = ticked.into_iter().map(|path| {
                    let pin = wire::PinFolderRequest { path, pinned: true };
                    Some(cx.host(profile, &here).change(pin))
                });
                self.confirming = Some(Confirming::Pinning(pins.collect(), None));
                return;
            }
            SetupStep::PairPhone | SetupStep::SignIn | SetupStep::FirstAgent => return,
        };
        let call = cx.installation().change(change);
        self.confirming = Some(Confirming::Settings(Some(call)));
    }

    /// Hears what came of what the run asked, on show or not.
    fn hear(&mut self, profile: &ProfileId, cx: &mut Cx<'_>) {
        if let Some(landed) = cx.landed(&mut self.asking)
            && let Ok(read) = landed
            && let Some(read) = read.settings
        {
            self.name.give(Words::plain(read.host_name.clone()));
            self.read = Some(read);
        }
        let failed = |problem: &mut Option<NotTaken>, why: Failure| {
            *problem = Some(why.into());
            None
        };
        self.confirming = match self.confirming.take() {
            Some(Confirming::Settings(mut call)) => match cx.landed(&mut call) {
                None => Some(Confirming::Settings(call)),
                Some(Err(why)) => failed(&mut self.problem, why),
                Some(Ok(changed)) => {
                    self.read = changed.settings.or(self.read.take());
                    Some(self.answer_step(profile, cx))
                }
            },
            Some(Confirming::Pinning(mut pins, mut why)) => {
                pins.retain_mut(|pin| match cx.landed(pin) {
                    None => true,
                    Some(landed) => {
                        why = why.take().or(landed.err());
                        false
                    }
                });
                match (pins.is_empty(), why) {
                    (false, why) => Some(Confirming::Pinning(pins, why)),
                    (true, Some(why)) => failed(&mut self.problem, why),
                    (true, None) => Some(self.answer_step(profile, cx)),
                }
            }
            Some(Confirming::Answer(mut call)) => match cx.landed(&mut call) {
                None => Some(Confirming::Answer(call)),
                Some(Err(why)) => failed(&mut self.problem, why),
                Some(Ok(_)) => {
                    self.left = true;
                    None
                }
            },
            None => None,
        };
    }

    fn answer_step(&mut self, profile: &ProfileId, cx: &mut Cx<'_>) -> Confirming {
        let answer = match self.step {
            SetupStep::Repositories => Answer::RepositoriesKept(wire::RepositoriesKept {
                bring_in_recent_chats: self.bring_in,
            }),
            step => Answer::Done(step.id() as i32),
        };
        let request = wire::AnswerOnboardingRequest {
            profile_id: profile.clone(),
            answer: Some(answer),
        };
        Confirming::Answer(Some(cx.installation().change(request)))
    }

    /// Moves on from the step on show once the person is done with it, or
    /// it is done elsewhere. Says whether the run goes on.
    fn walk(
        &mut self,
        profile: &ProfileId,
        onboarding: &wire::Onboarding,
        offerable: bool,
        news: &mut Vec<News>,
        cx: &mut Cx<'_>,
    ) -> bool {
        // What the step's answer says is heard before anything moves.
        if self.confirming.is_some() {
            return true;
        }
        // Signed in on the step: the phone just paired is offered the
        // account, as the tick says, before the step moves on.
        if self.step == SetupStep::SignIn
            && !crate::step_open(onboarding, SetupStep::SignIn)
            && let Some(make) = self.also.take()
            && let Some(paired) = &self.paired
        {
            news.push(News::OfferAccount {
                profile: profile.clone(),
                device: paired.host.clone(),
                make,
            });
        }
        if self.step == SetupStep::PairPhone {
            self.tell_apart(profile, cx);
        }
        let run = SetupRun {
            finishing: self.finishing,
            paired: self.paired.is_some(),
            phone_signed_out: offerable,
            order: order(onboarding),
            through_account: self.through_account,
        };
        if self.stays(onboarding, run) || self.waits(profile, cx) {
            return true;
        }
        match crate::next_step(onboarding, Some(self.step), run) {
            Some(step) => {
                self.enter(profile, step, onboarding, cx);
                true
            }
            None => false,
        }
    }

    /// Whether the step on show still shows, as the shared rule shows a
    /// step: one put off stays until the person moves on from it.
    fn stays(&self, onboarding: &wire::Onboarding, run: SetupRun) -> bool {
        if self.left {
            return false;
        }
        let state = onboarding
            .steps
            .iter()
            .find(|step| step.id() == self.step.id());
        match state.map(wire::OnboardingStep::state) {
            Some(StepState::Needed | StepState::Skipped) => true,
            Some(StepState::Done) => {
                self.step == SetupStep::SignIn && run.paired && run.phone_signed_out
            }
            Some(StepState::NotNeeded) => {
                self.step == SetupStep::KeepReachable && run.paired && !run.finishing
            }
            Some(StepState::Unspecified) | None => false,
        }
    }

    /// A phone just paired is given a moment: for the list to show which
    /// device it is and the code to say it paired, and on a signed-in computer for the phone to say
    /// whether it is signed in, which decides whether it is offered the
    /// account next.
    fn waits(&mut self, profile: &ProfileId, cx: &mut Cx<'_>) -> bool {
        if self.step != SetupStep::PairPhone || self.left {
            return false;
        }
        // The code's word that it paired, which comes after the daemon's,
        // is what tells the rest of the app the phone was paired from here.
        let finishing = self.code.as_ref().is_some_and(Code::finishing);
        let since = match &self.paired {
            None => *self.done_at.get_or_insert(cx.now),
            Some(_) if finishing => *self.done_at.get_or_insert(cx.now),
            Some(paired)
                if signed_in(profile, cx.told())
                    && phone_signed_in(profile, &paired.host, cx.told()).is_none() =>
            {
                paired.at
            }
            Some(_) => return false,
        };
        let until = since + PHONE_WAIT_MS;
        let waits = cx.now < until;
        if waits {
            cx.wake(until);
        }
        waits
    }

    /// Devices trusted while the pairing step shows: a phone is the one
    /// this run paired, whichever client said yes to it. A computer does
    /// not do the step, and the code it used is replaced, as a code pairs
    /// once.
    fn tell_apart(&mut self, profile: &ProfileId, cx: &mut Cx<'_>) {
        let Some(fleet) = cx.told().fleet(profile).newest() else {
            return;
        };
        let here = fleet.here().map(wire::HostEntry::host_id);
        let trusted = fleet.hosts().filter(|entry| entry.trusted().is_some());
        let trusted = trusted.filter(|entry| Some(entry.host_id()) != here);
        let Some(known) = &mut self.trusted else {
            self.trusted = Some(trusted.map(|entry| entry.host_id().to_vec()).collect());
            return;
        };
        for entry in trusted {
            if known.iter().any(|host| host == entry.host_id()) {
                continue;
            }
            known.push(entry.host_id().to_vec());
            let Some(device) = entry.host.as_ref() else {
                continue;
            };
            if !device.platform().is_phone() {
                self.other = Some(device.name.clone());
                if self.paired.is_none() {
                    self.code = None;
                }
            } else if self.paired.is_none() {
                self.paired = Some(Paired {
                    host: device.host_id.clone(),
                    name: device.name.clone(),
                    at: cx.now,
                });
            }
        }
    }

    fn enter(
        &mut self,
        profile: &ProfileId,
        step: SetupStep,
        onboarding: &wire::Onboarding,
        cx: &mut Cx<'_>,
    ) {
        self.step = step;
        self.left = false;
        self.since = cx.now;
        self.code = None;
        self.other = None;
        (self.trusted, self.done_at) = (None, None);
        self.way_round = false;
        self.problem = None;
        (self.reports, self.start_at_login, self.keep_awake) = (None, None, None);
        self.also = None;
        if step == SetupStep::SignIn
            && crate::step_open(onboarding, step)
            && let Some(paired) = &self.paired
            && phone_signed_in(profile, &paired.host, cx.told()) != Some(true)
        {
            self.also = Some(true);
        }
        answer(profile, Answer::Shown(step.id() as i32), cx);
    }

    /// What the step on show keeps going while it shows.
    fn keep_up(
        &mut self,
        profile: &ProfileId,
        onboarding: &wire::Onboarding,
        cx: &mut Cx<'_>,
    ) -> Vec<News> {
        let mut news = Vec::new();
        match self.step {
            SetupStep::PairPhone => {
                let way = self.way(profile, onboarding, cx.told());
                let direct = matches!(
                    order(onboarding),
                    SetupOrder::AccountFirst { direct_qr: true }
                );
                let code = !matches!(way, SetupPairingWay::ThroughAccount { .. }) || direct;
                if !code {
                    self.code = None;
                } else if self.code.is_none() && self.paired.is_none() {
                    self.code = Some(Code::new(profile, true, cx));
                }
                if let Some(code) = &mut self.code {
                    news.extend(code.settle(profile, cx));
                }
                let later = self.since + CANT_FIND_AFTER.as_millis() as Ms;
                if self.paired.is_none() && !self.way_round {
                    match cx.now < later {
                        true => cx.wake(later),
                        false => self.way_round = true,
                    }
                }
            }
            SetupStep::Repositories => {
                // Folders found after the step opened join it, below those
                // there, and nothing the person ticked moves.
                let fleet = cx.told().fleet(profile).newest();
                let here = fleet.and_then(|fleet| fleet.here());
                let found = here.into_iter().flat_map(|here| &here.folders);
                let found = found.filter(|folder| folder.kind() == wire::FolderKind::History);
                for folder in found {
                    let pinned = self.pinned().contains(&folder.path);
                    if !pinned && self.row(&folder.path).is_none() {
                        self.rows.push((folder.path.clone(), true));
                    }
                }
            }
            SetupStep::Welcome
            | SetupStep::KeepReachable
            | SetupStep::SignIn
            | SetupStep::FirstAgent => {}
        }
        news
    }

    /// The folders kept as repositories already.
    fn pinned(&self) -> &[String] {
        self.read.as_ref().map_or(&[], |read| &read.repositories)
    }

    /// Those, and the ones ticked here.
    fn kept(&self) -> Vec<String> {
        let ticked = self.rows.iter().filter(|(_, on)| *on);
        let ticked = ticked.map(|(path, _)| path.clone());
        self.pinned().iter().cloned().chain(ticked).collect()
    }
}

/// Which comes first, the phone or the account. A computer's own app is
/// never over SSH, so where its addresses lead decides.
fn order(onboarding: &wire::Onboarding) -> SetupOrder {
    crate::setup_order(onboarding.reach.as_ref(), false)
}

/// Whether the profile's account gives it reach.
fn signed_in(profile: &ProfileId, told: &Told) -> bool {
    let listed = crate::accounts::profile(profile, told);
    listed.is_some_and(|listed| crate::accounts::Standing::of(listed).works())
}

/// Whether a paired device is signed in, as it said; none until it says.
fn phone_signed_in(profile: &ProfileId, host: &[u8], told: &Told) -> Option<bool> {
    let fleet = told.fleet(profile).newest()?;
    let device = fleet.host(host)?.host.as_ref()?;
    device.account_signed_in
}

/// Tells the daemon something of setting up that nothing waits on: a step
/// shown or put off, a card dismissed. One lost is as if it was not said.
fn answer(profile: &ProfileId, answer: Answer, cx: &mut Cx<'_>) {
    let request = wire::AnswerOnboardingRequest {
        profile_id: profile.clone(),
        answer: Some(answer),
    };
    let outcome = cx.installation().change(request);
    cx.let_go(outcome);
}
