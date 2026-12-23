//! The device's own settings, which its daemon keeps and every app on it
//! shares.
//!
//! What a person picks shows at once and is sent on its own: two picks for
//! one setting are the later one, and only what was picked is changed. A
//! pick that did not take goes back to what is in force, with the reason.

mod change;
pub mod choices;
mod view;

use change::Choice;
use sha2::{Digest, Sha256};
pub use view::{
    AppearanceChoice, AppearanceView, ExperimentLine, NightlyQuestion, RepositoryLine,
    SettingLines, SettingProblem, SettingsPage, SwitchLine,
};
use wire::{
    GetDeviceIdentityRequest, GetDeviceIdentityResponse, GetSettingsResponse, PinFolderResponse,
    UpdateSettingsResponse,
};

use crate::kit::{
    Asked, Cx, Edit, Effect, Failure, Field, KeysTarget, Ms, NotSent, Outcome, ProfileId, Words,
};
use crate::{FieldId, NotTaken};

/// How often an open page looks at what is in force, which another app or
/// an editor may change.
const READ_EVERY_MS: Ms = 1_000;
/// How long a change whose answer was lost is asked about: the daemon may be
/// starting again.
const FIND_OUT_WITHIN_MS: Ms = 10_000;

/// What a person does to it.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum SettingsAct {
    /// The device's name as it is typed.
    NameTyped(Edit),
    /// Return, or the person went elsewhere.
    TakeName,
    LeaveName,
    /// To this, whatever it was as the person pressed.
    Set {
        switch: Switch,
        on: bool,
    },
    ConfirmNightly,
    CancelNightly,
    SetExperiment {
        name: String,
        on: bool,
    },
    /// The folder of a repository to add as it is typed.
    RepositoryTyped(Edit),
    AddRepository,
    /// Folders picked in the system's own dialog.
    AddFolders(Vec<String>),
    RemoveRepository(String),
    PutAwayProblem,
    /// How the app is drawn on this device.
    Wear(Appearance),
}

/// How an app is drawn: as the system is, or always light or dark. Each
/// device keeps its own, as the person picked it there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, uniffi::Enum)]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

/// Kept on the device under this name.
const APPEARANCE: &str = "appearance";

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Switch {
    StartAtLogin,
    KeepAwake,
    /// Usage counts.
    Telemetry,
    AutoReports,
    /// Nightly builds, which need both of the above.
    Nightly,
}

/// Which setting something is about.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Setting {
    Name,
    Switch(Switch),
    Experiment(String),
    Repository(String),
}

#[derive(Debug, Default)]
pub struct Settings {
    /// What is in force, as last read.
    read: Option<wire::Settings>,
    asking: Option<Asked<GetSettingsResponse>>,
    ask_at: Ms,
    /// The last reading failed.
    unread: bool,
    /// Picked and not sent, oldest first, one for a setting.
    waiting: Vec<Choice>,
    sending: Option<Sending>,
    problem: Option<(Setting, NotTaken)>,
    /// Whether to turn on nightly builds is being asked.
    nightly: bool,
    name: Field,
    /// The keyboard is in its field, as last settled.
    on_name: bool,
    /// The person is writing another name.
    naming: bool,
    repository: Field,
    /// What an installation the app hosts was last told of the sharing
    /// switches: usage counts, then automatic reports.
    shared: Option<(bool, bool)>,
    /// None until what the device keeps is read.
    appearance: Option<Appearance>,
    appearance_asked: bool,
    /// Hex SHA-256 of this device's public key, read once per profile while
    /// Settings is shown.
    identity: Option<(ProfileId, String)>,
    identity_profile: Option<ProfileId>,
    identity_ask: Option<Asked<GetDeviceIdentityResponse>>,
}

#[derive(Debug)]
struct Sending {
    choice: Choice,
    stage: Stage,
}

#[derive(Debug)]
enum Stage {
    /// Experiments are sent as a whole list, so the list is read first: one
    /// switched elsewhere meanwhile stays as it is there.
    Reading(Option<Asked<GetSettingsResponse>>),
    Updating(Option<Outcome<UpdateSettingsResponse>>),
    Pinning(Option<Outcome<PinFolderResponse>>),
    /// What is in force is read, as the answer did not say it.
    Checking {
        call: Option<Asked<GetSettingsResponse>>,
        again_at: Ms,
        until: Ms,
        /// Whether the change took is not known.
        lost: bool,
    },
}

/// How sending one change goes on.
enum Next {
    Wait,
    Go(Stage),
    Done(Result<(), Failure>),
}

impl Settings {
    pub fn act(&mut self, act: SettingsAct, cx: &mut Cx<'_>) {
        match act {
            SettingsAct::NameTyped(edit) => {
                self.name.edit(edit);
                let shown = self.now().map(|now| now.host_name);
                self.naming = shown.as_ref() != Some(&self.name.words().text);
            }
            SettingsAct::TakeName => self.take_name(),
            SettingsAct::LeaveName => self.naming = false,
            SettingsAct::Set { switch, on } => self.set(switch, on),
            SettingsAct::ConfirmNightly => {
                if std::mem::take(&mut self.nightly) {
                    self.choose(Choice::Switch(Switch::Nightly, true));
                }
            }
            SettingsAct::CancelNightly => self.nightly = false,
            SettingsAct::SetExperiment { name, on } => {
                let now = self.now();
                let mut listed = now.iter().flat_map(|now| &now.experiments);
                if listed.any(|one| one.name == name && one.enabled != on) {
                    self.choose(Choice::Experiment(name, on));
                }
            }
            SettingsAct::RepositoryTyped(edit) => self.repository.edit(edit),
            SettingsAct::AddRepository => {
                let path = self.repository.words().trimmed().text;
                if !path.is_empty() {
                    self.repository.clear();
                    self.choose(Choice::Repository(path, true));
                }
            }
            SettingsAct::AddFolders(paths) => {
                for path in paths {
                    self.choose(Choice::Repository(path, true));
                }
            }
            SettingsAct::RemoveRepository(path) => self.choose(Choice::Repository(path, false)),
            SettingsAct::PutAwayProblem => self.problem = None,
            SettingsAct::Wear(appearance) => {
                self.appearance = Some(appearance);
                cx.effect(Effect::Keep {
                    name: APPEARANCE.to_owned(),
                    bytes: Some(vec![appearance as u8]),
                });
            }
        }
    }

    /// Turns a switch, for whoever offers it: nightly builds ask first when
    /// they would turn on what the person has off, and what they need cannot
    /// be turned off under them.
    pub fn set(&mut self, switch: Switch, on: bool) {
        if let Some(now) = self.now() {
            if change::is_on(&now, switch) == Some(on) {
                return;
            }
            match switch {
                Switch::Telemetry | Switch::AutoReports if now.nightly => return,
                Switch::Nightly if on && !(now.telemetry && now.auto_reports) => {
                    self.nightly = true;
                    return;
                }
                _ => {}
            }
        }
        self.choose(Choice::Switch(switch, on));
    }

    /// Something typed here that a restart would lose.
    pub fn half_written(&self) -> bool {
        self.naming || !self.repository.words().is_blank()
    }

    fn take_name(&mut self) {
        if !std::mem::take(&mut self.naming) {
            return;
        }
        let name = self.name.words().trimmed().text;
        if self.now().is_none_or(|now| now.host_name != name) {
            self.choose(Choice::Name(name));
        }
    }

    /// The person's latest word on a setting takes the place of any before
    /// it that has not gone.
    fn choose(&mut self, choice: Choice) {
        let setting = choice.setting();
        self.problem.take_if(|(of, _)| *of == setting);
        self.waiting.retain(|other| !choice.decides(other));
        self.waiting.push(choice);
    }

    /// The settings as they will be once everything picked has taken.
    fn now(&self) -> Option<wire::Settings> {
        let mut now = self.read.clone()?;
        let sending = self.sending.iter().map(|sending| &sending.choice);
        for choice in sending.chain(&self.waiting) {
            choice.lay_over(&mut now);
        }
        Some(now)
    }

    /// `front` is the profile in front: the folders agents start in are
    /// kept by the device through one. `hosted` is for an app that runs
    /// the installation itself, as a phone does: what it may share is read
    /// as the app starts, and the installation is told of every change.
    pub fn settle(
        &mut self,
        shown: bool,
        hosted: bool,
        front: Option<&ProfileId>,
        cx: &mut Cx<'_>,
    ) {
        if !shown {
            // As leaving the field does.
            self.take_name();
            self.nightly = false;
        }
        let at = cx.keys().at();
        let on_name = at == Some(&KeysTarget::Field(FieldId::DeviceName));
        if std::mem::replace(&mut self.on_name, on_name) && !on_name {
            self.take_name();
        }
        while self.send(front, cx) {}
        if (shown && cx.facts().foreground) || (hosted && self.read.is_none()) {
            self.follow(cx);
        } else {
            self.asking = None;
            self.ask_at = 0;
        }
        if shown && let Some(profile) = front {
            self.follow_identity(profile, cx);
        }
        if hosted {
            self.read_appearance(cx);
        }
        if hosted && let Some(read) = &self.read {
            let sharing = (read.telemetry, read.auto_reports);
            if self.shared.replace(sharing) != Some(sharing) {
                cx.effect(Effect::Sharing {
                    telemetry: sharing.0,
                    auto_reports: sharing.1,
                });
            }
        }
        if !self.naming
            && let Some(now) = self.now()
        {
            self.name.give(Words::plain(now.host_name));
        }
    }

    fn read_appearance(&mut self, cx: &mut Cx<'_>) {
        if !std::mem::replace(&mut self.appearance_asked, true) {
            cx.effect(Effect::ReadKept {
                name: APPEARANCE.to_owned(),
            });
        }
        if let Some(kept) = cx.kept(APPEARANCE) {
            self.appearance = Some(match kept.as_deref() {
                Some([1]) => Appearance::Light,
                Some([2]) => Appearance::Dark,
                _ => Appearance::System,
            });
        }
    }

    fn follow_identity(&mut self, profile: &ProfileId, cx: &mut Cx<'_>) {
        if self.identity.as_ref().is_some_and(|(p, _)| p == profile) {
            return;
        }
        if self.identity_profile.as_ref() != Some(profile) {
            self.identity_ask = None;
            self.identity_profile = None;
        }
        if let Some(landed) = cx.landed(&mut self.identity_ask) {
            self.identity_profile = None;
            if let Ok(answer) = landed
                && let Some(identity) = answer.identity
                && !identity.pubkey.is_empty()
            {
                let hex: String = Sha256::digest(&identity.pubkey)
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect();
                self.identity = Some((profile.clone(), hex));
            }
            return;
        }
        if self.identity_ask.is_some() {
            return;
        }
        self.identity_profile = Some(profile.clone());
        self.identity_ask = Some(cx.profile(profile).ask(GetDeviceIdentityRequest {}));
    }

    /// Reads what is in force, again and again, while nothing is being
    /// changed from here.
    fn follow(&mut self, cx: &mut Cx<'_>) {
        if self.sending.is_some() {
            self.asking = None;
            return;
        }
        if let Some(landed) = cx.landed(&mut self.asking) {
            self.unread = landed.is_err();
            if let Ok(answer) = landed {
                self.read = answer.settings;
            }
            self.ask_at = cx.now + READ_EVERY_MS;
        }
        if self.asking.is_some() {
            return;
        }
        if cx.now >= self.ask_at {
            self.asking = Some(read(cx));
        } else {
            cx.wake(self.ask_at);
        }
    }

    /// Takes one step with the change under way, or begins the next. False
    /// once there is nothing to do but wait.
    fn send(&mut self, front: Option<&ProfileId>, cx: &mut Cx<'_>) -> bool {
        let Some(sending) = &mut self.sending else {
            if self.waiting.is_empty() {
                return false;
            }
            let choice = self.waiting.remove(0);
            match begin(&choice, front, cx) {
                Ok(stage) => self.sending = Some(Sending { choice, stage }),
                Err(why) => self.taken(&choice, Err(why)),
            }
            return true;
        };
        let choice = &sending.choice;
        let read = &mut self.read;
        let next = match &mut sending.stage {
            Stage::Reading(call) => match cx.landed(call) {
                None => Next::Wait,
                Some(Err(why)) => Next::Done(Err(why)),
                Some(Ok(answer)) => {
                    *read = answer.settings;
                    let change = read.as_ref().and_then(|read| choice.change(read));
                    match change {
                        None => Next::Done(Ok(())),
                        Some(change) => {
                            Next::Go(Stage::Updating(Some(cx.installation().change(change))))
                        }
                    }
                }
            },
            Stage::Updating(call) => match cx.landed(call) {
                None => Next::Wait,
                Some(Ok(answer)) => {
                    *read = answer.settings;
                    Next::Done(Ok(()))
                }
                Some(Err(Failure::Unsure(_))) => Next::Go(checking(true, cx)),
                Some(Err(why)) => Next::Done(Err(why)),
            },
            Stage::Pinning(call) => match cx.landed(call) {
                None => Next::Wait,
                Some(Ok(_)) => Next::Go(checking(false, cx)),
                Some(Err(Failure::Unsure(_))) => Next::Go(checking(true, cx)),
                Some(Err(why)) => Next::Done(Err(why)),
            },
            Stage::Checking {
                call,
                again_at,
                until,
                lost,
            } => match cx.landed(call) {
                Some(Ok(answer)) => {
                    *read = answer.settings;
                    let took = read.as_ref().is_some_and(|read| choice.holds(read));
                    let why = Failure::Unsure(String::new());
                    Next::Done(if *lost && !took { Err(why) } else { Ok(()) })
                }
                Some(Err(_)) if cx.now < *until => {
                    *again_at = cx.now + READ_EVERY_MS;
                    cx.wake(*again_at);
                    Next::Wait
                }
                Some(Err(why)) => Next::Done(if *lost { Err(why) } else { Ok(()) }),
                None => {
                    if call.is_none() {
                        if cx.now >= *again_at {
                            *call = Some(self::read(cx));
                        } else {
                            cx.wake(*again_at);
                        }
                    }
                    Next::Wait
                }
            },
        };
        match next {
            Next::Wait => return false,
            Next::Go(stage) => sending.stage = stage,
            Next::Done(how) => {
                let done = self.sending.take().expect("it is under way");
                self.taken(&done.choice, how);
                self.ask_at = cx.now;
            }
        }
        true
    }

    /// A change has come to an end. One the person has since picked again is
    /// no longer theirs to hear of.
    fn taken(&mut self, choice: &Choice, how: Result<(), Failure>) {
        let Err(why) = how else { return };
        if self.waiting.iter().any(|later| later.decides(choice)) {
            return;
        }
        if let Choice::Repository(path, true) = choice
            && self.repository.words().is_blank()
        {
            self.repository.give(Words::plain(path.clone()));
        }
        self.problem = Some((choice.setting(), why.into()));
    }
}

fn read(cx: &mut Cx<'_>) -> Asked<GetSettingsResponse> {
    cx.installation().ask(wire::GetSettingsRequest {})
}

fn checking(lost: bool, cx: &mut Cx<'_>) -> Stage {
    Stage::Checking {
        call: Some(read(cx)),
        again_at: cx.now,
        until: cx.now + FIND_OUT_WITHIN_MS,
        lost,
    }
}

fn begin(choice: &Choice, front: Option<&ProfileId>, cx: &mut Cx<'_>) -> Result<Stage, Failure> {
    Ok(match choice {
        Choice::Experiment(..) => Stage::Reading(Some(read(cx))),
        Choice::Repository(path, pinned) => {
            let fleet =
                front.and_then(|profile| Some((profile, cx.told().fleet(profile).newest()?)));
            let here = fleet.and_then(|(profile, fleet)| Some((profile, fleet.here()?.host_id())));
            let Some((profile, host)) = here.map(|(profile, host)| (profile, host.to_vec())) else {
                return Err(Failure::NotSent(NotSent::Unreachable));
            };
            let pin = wire::PinFolderRequest {
                path: path.clone(),
                pinned: *pinned,
            };
            Stage::Pinning(Some(cx.host(profile, &host).change(pin)))
        }
        Choice::Name(_) | Choice::Switch(..) => {
            Stage::Updating(Some(cx.installation().change(choice.alone())))
        }
    })
}
