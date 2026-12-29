//! What setting up shows: the screen of the step on show, or what home
//! offers once there is none.

use wire::{ByteKey, StepState};

use super::{Run, Setup, SetupAct};
use crate::accounts::{AccountsAct, SignInOfferView};
use crate::devices::AskView;
use crate::kit::{Given, ProfileId, Told};
use crate::{Act, HomeCard, NotTaken, Offer, SetupOrder, SetupStep, Why};

#[derive(Clone, Debug, PartialEq)]
pub struct SetupView {
    pub profile: ByteKey,
    /// The step on show, which takes the window; absent while setting up
    /// is not.
    pub step: Option<SetupStepView>,
    pub home: SetupHome,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SetupStepView {
    pub step: SetupStep,
    pub order: SetupOrder,
    /// Which of the four parts it is in, from 1.
    pub part: u8,
    /// The phone this run paired, for the steps after it to name.
    pub paired: Option<String>,
    /// A phone is paired, by this run or before it.
    pub phone: bool,
    pub screen: SetupScreen,
    pub problem: Option<SetupProblem>,
    /// Puts the step off, or goes on from one already done.
    pub later: Offer,
    /// Takes the choices on the step and goes on.
    pub next: Offer,
}

#[derive(Clone, Debug, PartialEq)]
#[expect(clippy::large_enum_variant, reason = "one on screen at a time")]
pub enum SetupScreen {
    Welcome(SetupWelcome),
    PairPhone(SetupPairing),
    KeepReachable(SetupReachable),
    SignIn(SetupSignIn),
    Repositories(SetupRepositories),
}

#[derive(Clone, Debug, PartialEq)]
pub struct SetupWelcome {
    /// What paired devices will call this computer.
    pub name: Given,
    /// The name as it was, in place of what is typed.
    pub keep_name: Offer,
    pub agents: Vec<SetupReadiness>,
    /// Reports go by themselves.
    pub reports: SetupTick,
}

/// Whether an agent can start here with one of the programs amux runs.
#[derive(Clone, Debug, PartialEq)]
pub struct SetupReadiness {
    /// Which program it is, to draw its mark: "claude", "codex".
    pub provider: String,
    pub name: String,
    /// As the program says it; empty when not known.
    pub version: String,
    pub state: SetupAgentState,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SetupAgentState {
    SignedIn,
    /// The computer has not yet said whether it is signed in.
    Checking,
    /// Installed, with what its own words say to do to sign in.
    SignedOut {
        hint: String,
    },
    /// Where to get it.
    NotInstalled {
        url: String,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct SetupTick {
    pub on: bool,
    pub turn: Offer,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SetupPairing {
    /// What this computer is called, for the phone to look for.
    pub computer: String,
    pub way: SetupPairingWay,
    /// What a phone scans, once the daemon made it.
    pub code: Option<String>,
    /// A phone scanned it and is not paired yet.
    pub joining: Option<String>,
    /// A device asking to pair, in the code's place.
    pub ask: Option<AskView>,
    /// A computer that paired just now, which is not the phone this step
    /// is for.
    pub other_paired: Option<String>,
    /// What usually keeps a phone from finding this computer is said.
    pub way_round: bool,
    pub show_way_round: Offer,
    pub through_account: Offer,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SetupPairingWay {
    /// The code, for a phone that can reach this computer.
    Code,
    /// The phone signs in to the same account. `free` says the account's
    /// plan does not carry a phone that is elsewhere. The code shows as
    /// well where a phone on the same Tailscale network can reach it.
    ThroughAccount { free: bool },
    /// The account was put off: the code, for a phone on this network.
    AccountPutOff,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SetupReachable {
    /// What this computer is called, which is what stays reachable.
    pub computer: String,
    /// Absent where amux has nothing to start at login.
    pub start_at_login: Option<SetupTick>,
    pub keep_awake: SetupTick,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SetupSignIn {
    /// The step shows for the offer to the phone just paired.
    pub signed_in: bool,
    pub sign_in: Offer,
    /// The phone this run paired, to offer the account once signed in.
    pub also: Option<SetupAlso>,
    /// A paired device's account to take, or this one's to offer it.
    pub offer: Option<SignInOfferView>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SetupAlso {
    pub name: String,
    pub tick: SetupTick,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SetupRepositories {
    pub rows: Vec<SetupRepository>,
    /// An agent has run here, so some folders are where it did.
    pub ran: bool,
    /// How many recent chats from outside amux keeping them brings in.
    pub recent_chats: u32,
    /// Absent while there are none to bring in.
    pub bring_in: Option<SetupTick>,
    /// This computer can run sandboxes, and doesn't.
    pub sandboxes: Option<crate::sandboxes::CanRun>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SetupRepository {
    pub path: String,
    /// Its tile, where the folder is in a Git checkout.
    pub mark: Option<crate::Repository>,
    pub tick: SetupTick,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SetupProblem {
    pub why: NotTaken,
    pub put_away: Offer,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SetupHome {
    pub finish: Option<SetupFinish>,
    pub cards: Vec<SetupCard>,
    /// The first agent a paired device started here, while the app ran,
    /// to say so beside it.
    pub started: Option<SetupStarted>,
}

/// What was put off, offered again.
#[derive(Clone, Debug, PartialEq)]
pub struct SetupFinish {
    /// The steps left, in setup's order.
    pub steps: Vec<SetupStep>,
    pub finish: Offer,
    pub dismiss: Offer,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SetupCard {
    pub card: HomeCard,
    pub dismiss: Offer,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SetupStarted {
    pub agent: ByteKey,
    pub device: String,
}

/// What setting up shows from other features.
#[derive(Default)]
pub struct Beside {
    /// The first device asking to pair with this profile.
    pub ask: Option<AskView>,
    /// An account a paired device offers, or this one may offer.
    pub offer: Option<SignInOfferView>,
    pub signing_in: bool,
}

impl Setup {
    pub fn view(&self, profile: &ProfileId, told: &Told, beside: Beside) -> SetupView {
        let onboarding = told.setup(profile).newest();
        let onboarding = onboarding.and_then(|told| told.onboarding.as_ref());
        let step = self.run.as_ref().zip(onboarding);
        let step = step.map(|(run, onboarding)| run.view(profile, onboarding, told, beside));
        let home = match (&self.run, onboarding) {
            (None, Some(onboarding)) => home(profile, onboarding, self.arrived),
            _ => SetupHome::default(),
        };
        SetupView {
            profile: ByteKey(profile.clone()),
            step,
            home,
        }
    }
}

fn home(profile: &ProfileId, onboarding: &wire::Onboarding, arrived: bool) -> SetupHome {
    let steps = super::onboarding::steps_left(onboarding);
    let finish = (!steps.is_empty()).then(|| SetupFinish {
        steps,
        finish: offer(SetupAct::Finish, profile),
        dismiss: offer(SetupAct::Dismiss, profile),
    });
    let cards = crate::home_cards(onboarding).into_iter();
    let cards = cards.map(|card| SetupCard {
        dismiss: offer(
            match card {
                HomeCard::TryFromPhone { .. } => SetupAct::DismissPhoneCard,
                HomeCard::Trial { .. } => SetupAct::DismissTrial,
            },
            profile,
        ),
        card,
    });
    let started = onboarding.first_agent.as_ref().filter(|_| arrived);
    let started = started.map(|first| SetupStarted {
        agent: ByteKey(first.agent_id.clone()),
        device: first.device_name.clone(),
    });
    SetupHome {
        finish,
        cards: cards.collect(),
        started,
    }
}

impl Run {
    fn view(
        &self,
        profile: &ProfileId,
        onboarding: &wire::Onboarding,
        told: &Told,
        beside: Beside,
    ) -> SetupStepView {
        let order = super::order(onboarding);
        let open = crate::step_open(onboarding, self.step);
        let working = |act: SetupAct| match self.confirming.is_some() {
            true => Offer::Disabled(Why::Working),
            false => offer(act, profile),
        };
        let tick = |on: bool, act: fn(bool) -> SetupAct| SetupTick {
            on,
            turn: working(act(!on)),
        };
        let read = self.read.as_ref();
        let screen = match self.step {
            SetupStep::Welcome => SetupScreen::Welcome(SetupWelcome {
                name: self.name.given(),
                keep_name: offer(SetupAct::KeepName, profile),
                agents: readiness(profile, told),
                reports: tick(
                    self.reports
                        .unwrap_or(read.is_some_and(|read| read.auto_reports)),
                    SetupAct::Reports,
                ),
            }),
            SetupStep::PairPhone => {
                SetupScreen::PairPhone(self.pairing(profile, onboarding, told, beside.ask))
            }
            SetupStep::KeepReachable => {
                // Both on until the person has answered; after that, what
                // they chose.
                let start = read.and_then(|read| read.start_at_login);
                let start = start.map(|was| self.start_at_login.unwrap_or(open || was));
                let awake = read.is_some_and(|read| read.keep_awake);
                SetupScreen::KeepReachable(SetupReachable {
                    computer: computer(profile, told),
                    start_at_login: start.map(|on| tick(on, SetupAct::StartAtLogin)),
                    keep_awake: tick(
                        self.keep_awake.unwrap_or(open || awake),
                        SetupAct::KeepAwake,
                    ),
                })
            }
            SetupStep::SignIn => {
                let signed_in = super::signed_in(profile, told);
                let sign_in = match (signed_in, beside.signing_in) {
                    (true, _) => Offer::Hidden,
                    (false, true) => Offer::Disabled(Why::Working),
                    (false, false) => {
                        let key = ByteKey(profile.clone());
                        Offer::Ready(Act::Accounts(AccountsAct::SignIn(Some(key))))
                    }
                };
                let also = self.also.zip(self.paired.as_ref());
                SetupScreen::SignIn(SetupSignIn {
                    signed_in,
                    sign_in,
                    also: also.map(|(on, paired)| SetupAlso {
                        name: paired.name.clone(),
                        tick: tick(on, SetupAct::Also),
                    }),
                    offer: beside.offer,
                })
            }
            SetupStep::Repositories => {
                let fleet = told.fleet(profile).newest();
                let folders = fleet
                    .and_then(|fleet| fleet.here())
                    .map(|here| &here.folders);
                let rows = self.rows.iter().map(|(path, on)| SetupRepository {
                    path: path.clone(),
                    mark: folders
                        .and_then(|folders| folders.iter().find(|at| at.path == *path))
                        .and_then(|at| at.checkout.as_ref())
                        .and_then(|at| crate::Repository::of_checkout(Some(at), path)),
                    tick: SetupTick {
                        on: *on,
                        turn: working(SetupAct::Tick {
                            path: path.clone(),
                            on: !on,
                        }),
                    },
                });
                let recent = crate::recent_chats_in(onboarding, &self.kept());
                SetupScreen::Repositories(SetupRepositories {
                    rows: rows.collect(),
                    ran: folders.is_some_and(|folders| {
                        let mut folders = folders.iter();
                        folders.any(|at| at.kind() == wire::FolderKind::History)
                    }),
                    recent_chats: recent,
                    bring_in: (recent > 0).then(|| tick(self.bring_in, SetupAct::BringIn)),
                    sandboxes: told
                        .fleet_so_far(profile)
                        .and_then(|fleet| fleet.here())
                        .and_then(|here| crate::sandboxes::can_run(profile, here.host_id(), told)),
                })
            }
            SetupStep::FirstAgent => unreachable!("the first agent is home's card"),
        };
        let confirms = matches!(
            self.step,
            SetupStep::Welcome | SetupStep::KeepReachable | SetupStep::Repositories
        );
        SetupStepView {
            step: self.step,
            order,
            part: crate::setup_part(self.step, order).unwrap_or_default(),
            paired: self.paired.as_ref().map(|paired| paired.name.clone()),
            phone: self.paired.is_some() || !onboarding.paired_phone.is_empty(),
            screen,
            problem: self.problem.as_ref().map(|why| SetupProblem {
                why: why.clone(),
                put_away: offer(SetupAct::PutAwayProblem, profile),
            }),
            // Welcome asks nothing worth coming back to: it is only gone on
            // from, with reports left off unless chosen.
            later: match self.step {
                SetupStep::Welcome => Offer::Hidden,
                _ => working(SetupAct::Later),
            },
            next: match confirms {
                true => working(SetupAct::Next),
                false => Offer::Hidden,
            },
        }
    }

    fn pairing(
        &self,
        profile: &ProfileId,
        onboarding: &wire::Onboarding,
        told: &Told,
        ask: Option<AskView>,
    ) -> SetupPairing {
        let way = self.way(profile, onboarding, told);
        let code = self.code.as_ref();
        SetupPairing {
            computer: computer(profile, told),
            through_account: match way {
                SetupPairingWay::ThroughAccount { .. } => Offer::Hidden,
                _ => offer(SetupAct::ThroughAccount, profile),
            },
            way,
            code: code.and_then(|code| code.link()),
            joining: code.and_then(|code| code.joining()),
            ask,
            other_paired: self.other.clone(),
            way_round: self.way_round,
            show_way_round: offer(SetupAct::WayRound(!self.way_round), profile),
        }
    }

    /// How the phone is to pair: through the account when the person chose
    /// it or is not near this computer, unless the account was put off.
    pub(super) fn way(
        &self,
        profile: &ProfileId,
        onboarding: &wire::Onboarding,
        told: &Told,
    ) -> SetupPairingWay {
        let account_first = super::order(onboarding) != SetupOrder::PhoneFirst;
        if !(self.through_account || account_first) {
            return SetupPairingWay::Code;
        }
        if super::signed_in(profile, told) {
            let listed = crate::accounts::profile(profile, told);
            let free = listed.is_some_and(|listed| {
                crate::accounts::Standing::of(listed) == crate::accounts::Standing::Free
            });
            return SetupPairingWay::ThroughAccount { free };
        }
        // They are past signing in and are not signed in. That it was skipped
        // the daemon says only a moment after this step shows.
        let put_off = onboarding.steps.iter().any(|step| {
            step.id() == wire::OnboardingStepId::SignIn
                && matches!(step.state(), StepState::Needed | StepState::Skipped)
        });
        match put_off {
            true => SetupPairingWay::AccountPutOff,
            false => SetupPairingWay::Code,
        }
    }
}

/// This computer's name, as its entry says.
fn computer(profile: &ProfileId, told: &Told) -> String {
    let fleet = told.fleet(profile).newest();
    let here = fleet.and_then(|fleet| fleet.here());
    here.and_then(|here| here.host.as_ref())
        .map_or_else(String::new, |host| host.name.clone())
}

/// Claude Code's and Codex's readiness on this computer, as its entry says.
fn readiness(profile: &ProfileId, told: &Told) -> Vec<SetupReadiness> {
    let fleet = told.fleet(profile).newest();
    let Some(here) = fleet.and_then(|fleet| fleet.here()) else {
        return Vec::new();
    };
    let own = here.providers.iter();
    let own = own.filter(|provider| wire::agents::own_provider(&provider.provider).is_some());
    own.map(|provider| {
        let said = provider.descriptor.as_ref();
        let state = match provider.signed_in {
            _ if !provider.installed => SetupAgentState::NotInstalled {
                url: provider.install_url.clone(),
            },
            Some(true) => SetupAgentState::SignedIn,
            Some(false) => SetupAgentState::SignedOut {
                hint: said.map_or_else(String::new, |said| said.sign_in_hint.clone()),
            },
            None => SetupAgentState::Checking,
        };
        SetupReadiness {
            provider: provider.provider.clone(),
            name: provider.name().to_owned(),
            version: said.map_or_else(String::new, |said| said.version.clone()),
            state,
        }
    })
    .collect()
}

pub(super) fn offer(act: SetupAct, profile: &ProfileId) -> Offer {
    Offer::Ready(Act::Setup(ByteKey(profile.clone()), act))
}
