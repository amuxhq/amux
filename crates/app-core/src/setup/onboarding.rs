//! First-run setup as every client runs it: which screen opens, which
//! comes next, which of the four parts a screen belongs to, and which cards
//! home shows, all from what the daemon serves. Each client draws the
//! screens in its own words; the order and what counts as left are decided
//! here once.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use wire::{OnboardingStepId, StepState};

/// One step of setup, in the order the daemon lists them.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, uniffi::Enum,
)]
#[serde(rename_all = "snake_case")]
pub enum SetupStep {
    /// The machine's name, whether an agent can start here, and the usage
    /// and reports choices.
    Welcome,
    /// Connect a phone: the code it scans.
    PairPhone,
    /// Keep the machine reachable: start at login, keep awake.
    KeepReachable,
    /// Reach it from anywhere: sign in to an account.
    SignIn,
    /// Pick the folders new agents are offered.
    Repositories,
    /// Start an agent from the phone: a card on home, never a screen.
    FirstAgent,
}

impl SetupStep {
    /// The step a wire id names; none for an id this build does not know.
    pub fn of(id: OnboardingStepId) -> Option<SetupStep> {
        Some(match id {
            OnboardingStepId::Welcome => SetupStep::Welcome,
            OnboardingStepId::PairPhone => SetupStep::PairPhone,
            OnboardingStepId::KeepReachable => SetupStep::KeepReachable,
            OnboardingStepId::SignIn => SetupStep::SignIn,
            OnboardingStepId::Repositories => SetupStep::Repositories,
            OnboardingStepId::FirstAgent => SetupStep::FirstAgent,
            OnboardingStepId::Unspecified => return None,
        })
    }

    /// The step's id on the wire, for an answer.
    pub fn id(self) -> OnboardingStepId {
        match self {
            SetupStep::Welcome => OnboardingStepId::Welcome,
            SetupStep::PairPhone => OnboardingStepId::PairPhone,
            SetupStep::KeepReachable => OnboardingStepId::KeepReachable,
            SetupStep::SignIn => OnboardingStepId::SignIn,
            SetupStep::Repositories => OnboardingStepId::Repositories,
            SetupStep::FirstAgent => OnboardingStepId::FirstAgent,
        }
    }
}

/// Which comes first, the phone or the account.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum SetupOrder {
    /// The phone is probably on the same network: pair it first.
    #[default]
    PhoneFirst,
    /// The person is not at this machine, or it has no private address:
    /// sign in first, then pair through the account. `direct_qr` also
    /// offers the pairing code, for a phone on the same Tailscale network.
    AccountFirst { direct_qr: bool },
}

/// Account first when the client runs over SSH (its own `SSH_CONNECTION`,
/// which the host cannot know) or the machine has no private address.
pub fn setup_order(reach: Option<&wire::Reach>, over_ssh: bool) -> SetupOrder {
    let private = reach.is_some_and(|reach| reach.private_address);
    let tailscale = reach.is_some_and(|reach| !reach.tailscale_address.is_empty());
    if over_ssh || !private {
        SetupOrder::AccountFirst {
            direct_qr: tailscale,
        }
    } else {
        SetupOrder::PhoneFirst
    }
}

/// How long the pairing screen waits for a phone before offering the way
/// round: the causes, and pairing through the account.
pub const CANT_FIND_AFTER: Duration = Duration::from_secs(30);

/// What a client does with setup as it stands.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct OnboardingView {
    /// Setup opens before home: some screen is still needed. None once
    /// every screen is done or skipped.
    #[uniffi(default = None)]
    pub opens_at: Option<SetupStep>,
    /// How many steps home offers to finish: those still needed, and those
    /// skipped unless the person dismissed finishing them. The first agent
    /// is home's card, so it is not among them.
    pub to_finish: u32,
}

fn steps(onboarding: &wire::Onboarding) -> impl Iterator<Item = (SetupStep, StepState)> + '_ {
    onboarding
        .steps
        .iter()
        .filter_map(|step| Some((SetupStep::of(step.id())?, step.state())))
}

/// The screens, without home's card.
fn screens(onboarding: &wire::Onboarding) -> impl Iterator<Item = (SetupStep, StepState)> + '_ {
    steps(onboarding).filter(|(step, _)| *step != SetupStep::FirstAgent)
}

/// What setup calls for now.
pub fn onboarding_view(onboarding: &wire::Onboarding) -> OnboardingView {
    let opens_at = next_step(onboarding, None, SetupRun::default());
    let left = steps_left(onboarding).len();
    OnboardingView {
        opens_at,
        to_finish: u32::try_from(left).unwrap_or(u32::MAX),
    }
}

/// The screens home offers to finish: those still needed, and those skipped
/// unless the person dismissed finishing them.
pub(crate) fn steps_left(onboarding: &wire::Onboarding) -> Vec<SetupStep> {
    let left = screens(onboarding).filter(|(_, state)| match state {
        StepState::Needed => true,
        StepState::Skipped => !onboarding.dismissed,
        _ => false,
    });
    left.map(|(step, _)| step).collect()
}

/// One run through setup's screens, as far as it decides which come next.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct SetupRun {
    /// The person came back to finish: the steps they skipped are shown
    /// again.
    pub finishing: bool,
    /// The run paired a phone.
    pub paired: bool,
    /// The phone it paired is not signed in, as far as this machine knows.
    pub phone_signed_out: bool,
    pub order: SetupOrder,
    /// The person chose "Pair Through My Account" on the pairing screen:
    /// signing in comes next, then pairing through the account.
    pub through_account: bool,
}

/// The screens in the order a run shows them.
fn sequence(run: SetupRun) -> [SetupStep; 5] {
    use SetupStep::*;
    match (run.order, run.through_account) {
        (SetupOrder::PhoneFirst, false) => {
            [Welcome, PairPhone, KeepReachable, SignIn, Repositories]
        }
        _ => [Welcome, SignIn, PairPhone, KeepReachable, Repositories],
    }
}

/// The screen a run of setup shows after `after` (from the start when
/// none). None ends the run at home; the first agent is home's card, never
/// a screen.
///
/// A step already done is not shown again, with one exception: a run that
/// paired a signed-out phone shows signing in on a machine that is signed
/// in, to offer the phone its account. A first run that paired a phone asks
/// about staying reachable even where the install has nothing to start at
/// login, since keeping awake is still a choice there. A person who turns
/// to their account from the pairing screen signs in next and comes back
/// to pairing.
pub fn next_step(
    onboarding: &wire::Onboarding,
    after: Option<SetupStep>,
    run: SetupRun,
) -> Option<SetupStep> {
    let state = |wanted: SetupStep| {
        screens(onboarding)
            .find(|(step, _)| *step == wanted)
            .map(|(_, state)| state)
    };
    let shows = |step: SetupStep| match state(step) {
        Some(StepState::Needed) => true,
        Some(StepState::Skipped) => run.finishing,
        Some(StepState::Done) => step == SetupStep::SignIn && run.paired && run.phone_signed_out,
        Some(StepState::NotNeeded) => {
            step == SetupStep::KeepReachable && run.paired && !run.finishing
        }
        Some(StepState::Unspecified) | None => false,
    };
    if run.through_account
        && after == Some(SetupStep::PairPhone)
        && state(SetupStep::SignIn) == Some(StepState::Needed)
    {
        return Some(SetupStep::SignIn);
    }
    let order = sequence(run);
    let from = match after {
        None => 0,
        Some(after) => order
            .iter()
            .position(|step| *step == after)
            .map_or(0, |at| at + 1),
    };
    order[from..].iter().copied().find(|step| shows(*step))
}

/// Which of setup's four parts a screen belongs to, for the footer's dots:
/// the part's number from 1, in the run's order. None for home's card.
pub fn setup_part(step: SetupStep, order: SetupOrder) -> Option<u8> {
    use SetupStep::*;
    let phone_first = order == SetupOrder::PhoneFirst;
    Some(match step {
        Welcome => 1,
        PairPhone | KeepReachable if phone_first => 2,
        SignIn if phone_first => 3,
        SignIn => 2,
        PairPhone | KeepReachable => 3,
        Repositories => 4,
        FirstAgent => return None,
    })
}

/// Whether `step` is still to do: needed, or skipped.
pub fn step_open(onboarding: &wire::Onboarding, step: SetupStep) -> bool {
    steps(onboarding)
        .any(|(at, state)| at == step && matches!(state, StepState::Needed | StepState::Skipped))
}

/// Something home offers next: a row in the terminal, a card in the Mac app.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum HomeCard {
    /// Start an agent from the paired phone.
    /// Dismissing it says the first-agent step is done.
    TryFromPhone { phone: String },
    /// Pro free for `days`, after the first agent has finished a turn on
    /// the free plan. Dismissed for good.
    Trial { days: u32 },
}

/// Home's cards, in order. No phone card without a paired phone, nor once
/// a device has started an agent or the card was dismissed.
pub fn home_cards(onboarding: &wire::Onboarding) -> Vec<HomeCard> {
    let mut cards = Vec::new();
    let first_agent_needed = steps(onboarding)
        .any(|(step, state)| step == SetupStep::FirstAgent && state == StepState::Needed);
    if first_agent_needed && !onboarding.paired_phone.is_empty() {
        cards.push(HomeCard::TryFromPhone {
            phone: onboarding.paired_phone.clone(),
        });
    }
    if onboarding.trial_days > 0 {
        cards.push(HomeCard::Trial {
            days: onboarding.trial_days,
        });
    }
    cards
}

/// How many recent chats started outside amux setup would bring in with
/// these repositories kept: what "Bring in 7 recent chats" says. 0 hides
/// the line.
pub fn recent_chats_in(onboarding: &wire::Onboarding, kept: &[String]) -> u32 {
    onboarding
        .recent_chats
        .iter()
        .filter(|recent| kept.contains(&recent.folder))
        .map(|recent| recent.chats)
        .sum::<u32>()
        .min(wire::RECENT_CHATS_BROUGHT_IN)
}

/// The device that started `agent`, when it is the first agent a paired
/// device started here: what the agent says it was "Started from".
pub fn started_from(onboarding: &wire::Onboarding, agent: &[u8]) -> Option<String> {
    onboarding
        .first_agent
        .as_ref()
        .filter(|first| first.agent_id == agent && !first.device_name.is_empty())
        .map(|first| first.device_name.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn onboarding(states: [StepState; 6], dismissed: bool) -> wire::Onboarding {
        let ids = [
            OnboardingStepId::Welcome,
            OnboardingStepId::PairPhone,
            OnboardingStepId::KeepReachable,
            OnboardingStepId::SignIn,
            OnboardingStepId::Repositories,
            OnboardingStepId::FirstAgent,
        ];
        wire::Onboarding {
            steps: ids
                .iter()
                .zip(states)
                .map(|(id, state)| wire::OnboardingStep {
                    id: *id as i32,
                    state: state as i32,
                })
                .collect(),
            dismissed,
            ..Default::default()
        }
    }

    use SetupStep::*;
    use StepState::{Done, Needed, NotNeeded, Skipped};

    const FINISHING: SetupRun = SetupRun {
        finishing: true,
        paired: false,
        phone_signed_out: false,
        order: SetupOrder::PhoneFirst,
        through_account: false,
    };

    fn walk(now: &wire::Onboarding, run: SetupRun) -> Vec<SetupStep> {
        let mut walked = Vec::new();
        let mut at = None;
        while let Some(step) = next_step(now, at, run) {
            walked.push(step);
            at = Some(step);
        }
        walked
    }

    /// Nearby, the phone comes first; away from the machine, the account
    /// does; both end at home with the first agent left to its card.
    #[test]
    fn the_order_follows_where_the_person_is() {
        let fresh = onboarding([Needed; 6], false);
        assert_eq!(
            walk(&fresh, SetupRun::default()),
            [Welcome, PairPhone, KeepReachable, SignIn, Repositories]
        );
        let away = SetupRun {
            order: SetupOrder::AccountFirst { direct_qr: false },
            ..SetupRun::default()
        };
        assert_eq!(
            walk(&fresh, away),
            [Welcome, SignIn, PairPhone, KeepReachable, Repositories]
        );
        // Over SSH, or with no private address, the account comes first;
        // a Tailscale address offers the code as well.
        let home = wire::Reach {
            private_address: true,
            tailscale_address: String::new(),
        };
        let tailnet = wire::Reach {
            private_address: false,
            tailscale_address: "100.101.102.103".into(),
        };
        assert_eq!(setup_order(Some(&home), false), SetupOrder::PhoneFirst);
        assert_eq!(
            setup_order(Some(&home), true),
            SetupOrder::AccountFirst { direct_qr: false }
        );
        assert_eq!(
            setup_order(Some(&tailnet), false),
            SetupOrder::AccountFirst { direct_qr: true }
        );
        assert_eq!(
            setup_order(None, false),
            SetupOrder::AccountFirst { direct_qr: false }
        );
    }

    /// The phone could not find the machine: the person turns to their
    /// account, signs in, and comes back to pair through it.
    #[test]
    fn the_way_round_signs_in_then_pairs() {
        let fresh = onboarding([Done, Needed, Needed, Needed, Needed, Needed], false);
        let round = SetupRun {
            through_account: true,
            ..SetupRun::default()
        };
        assert_eq!(next_step(&fresh, Some(PairPhone), round), Some(SignIn));
        let signed_in = onboarding([Done, Needed, Needed, Done, Needed, Needed], false);
        assert_eq!(next_step(&signed_in, Some(SignIn), round), Some(PairPhone));
        let paired = onboarding([Done, Done, Needed, Done, Needed, Needed], false);
        assert_eq!(
            next_step(&paired, Some(PairPhone), round),
            Some(KeepReachable)
        );
    }

    /// The person set everything up but the phone, then came back to pair
    /// it: nothing they answered is asked again.
    #[test]
    fn pairing_later_shows_no_step_already_done() {
        let now = onboarding([Done, Skipped, Done, Done, Done, Needed], false);
        let paired = SetupRun {
            finishing: true,
            paired: true,
            ..SetupRun::default()
        };
        assert_eq!(next_step(&now, Some(PairPhone), paired), None);
        let offering = SetupRun {
            phone_signed_out: true,
            ..paired
        };
        assert_eq!(
            next_step(&now, Some(PairPhone), offering),
            Some(SignIn),
            "the phone is offered this machine's account"
        );
        assert_eq!(next_step(&now, Some(SignIn), offering), None);
        // No supervisor: staying reachable is asked on the first run alone.
        let unsupervised = onboarding([Done, Done, NotNeeded, Done, Done, Done], false);
        assert_eq!(next_step(&unsupervised, Some(PairPhone), paired), None);
        let first = SetupRun {
            finishing: false,
            ..paired
        };
        assert_eq!(
            next_step(&unsupervised, Some(PairPhone), first),
            Some(KeepReachable)
        );
    }

    #[test]
    fn it_opens_at_the_first_needed_screen_and_walks_the_rest() {
        let now = onboarding([Done, Done, NotNeeded, Needed, Skipped, Needed], false);
        let view = onboarding_view(&now);
        assert_eq!(view.opens_at, Some(SignIn));
        assert_eq!(view.to_finish, 2, "the first agent is home's card");
        assert_eq!(
            next_step(&now, Some(SignIn), SetupRun::default()),
            None,
            "a step skipped before is not shown again on a resume"
        );
        assert_eq!(
            next_step(&now, Some(SignIn), FINISHING),
            Some(Repositories),
            "finishing walks the skipped steps too"
        );
    }

    #[test]
    fn skipped_through_it_offers_to_finish_until_dismissed() {
        let skipped = onboarding([Done, Skipped, NotNeeded, Done, Skipped, Skipped], false);
        let view = onboarding_view(&skipped);
        assert_eq!(view.opens_at, None);
        assert_eq!(view.to_finish, 2);
        assert_eq!(next_step(&skipped, None, FINISHING), Some(PairPhone));
        let dismissed = onboarding([Done, Skipped, NotNeeded, Done, Skipped, Skipped], true);
        assert_eq!(onboarding_view(&dismissed).to_finish, 0);
        let done = onboarding([Done, Done, NotNeeded, Done, Done, Needed], false);
        assert_eq!(onboarding_view(&done), OnboardingView::default());
    }

    #[test]
    fn the_four_parts_follow_the_order() {
        let near = SetupOrder::PhoneFirst;
        let away = SetupOrder::AccountFirst { direct_qr: false };
        let parts = |order| {
            [
                Welcome,
                PairPhone,
                KeepReachable,
                SignIn,
                Repositories,
                FirstAgent,
            ]
            .map(|step| setup_part(step, order))
        };
        assert_eq!(
            parts(near),
            [Some(1), Some(2), Some(2), Some(3), Some(4), None]
        );
        assert_eq!(
            parts(away),
            [Some(1), Some(3), Some(3), Some(2), Some(4), None]
        );
    }

    /// The count follows the repositories kept, and stops at what setup
    /// brings in.
    #[test]
    fn recent_chats_are_counted_in_the_repositories_kept() {
        let recent = |folder: &str, chats| wire::RecentChats {
            folder: folder.into(),
            chats,
        };
        let now = wire::Onboarding {
            recent_chats: vec![recent("/src/app", 4), recent("/src/site", 9)],
            ..Default::default()
        };
        let count = |kept: &[&str]| {
            let kept: Vec<String> = kept.iter().map(|&path| path.to_owned()).collect();
            recent_chats_in(&now, &kept)
        };
        assert_eq!(count(&["/src/app", "/src/other"]), 4);
        assert_eq!(count(&["/src/app", "/src/site"]), 10);
        assert_eq!(count(&[]), 0);
    }

    /// Home offers the phone while it has one and no device has started an
    /// agent, and the trial once the host says so.
    #[test]
    fn home_shows_the_cards_the_host_allows() {
        let mut now = onboarding([Done, Done, Done, Done, Done, Needed], false);
        assert_eq!(home_cards(&now), [], "no phone, no card");
        now.paired_phone = "Ada's iPhone".into();
        assert_eq!(
            home_cards(&now),
            [HomeCard::TryFromPhone {
                phone: "Ada's iPhone".into()
            }]
        );
        now.trial_days = 7;
        now.steps[5].state = Done as i32;
        now.first_agent = Some(wire::FirstAgent {
            agent_id: vec![7; 16],
            device_name: "Ada's iPhone".into(),
        });
        assert_eq!(home_cards(&now), [HomeCard::Trial { days: 7 }]);
        assert_eq!(
            started_from(&now, &[7; 16]).as_deref(),
            Some("Ada's iPhone")
        );
        assert_eq!(started_from(&now, &[8; 16]), None);
    }
}
