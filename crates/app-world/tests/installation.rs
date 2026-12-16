//! A device with more than one profile, and how it is set up.

use app_core::kit::calls::Carried;
use app_core::kit::{Address, CallId, Failure, NotSent};
use app_test::TestApp;
use app_world::{Machine, World};
use wire::answer_onboarding_request::Answer;
use wire::{OnboardingStepId as Id, StepState};

use crate::agents::refused;
use crate::probe::{Heard, Probe, ask, ended, events, follow};

const TOP: Address = Address::Installation;

/// One device, and an app on it that watches its profiles.
struct One {
    w: World,
    desk: Machine,
    app: TestApp<Probe>,
    profiles: CallId,
}

fn one() -> One {
    let mut w = World::new(1);
    let desk = w.machine("desk");
    let mut app = w.attach::<Probe>(desk);
    let profiles = follow(&mut w, &mut app, TOP, wire::SubscribeProfilesRequest {});
    One {
        w,
        desk,
        app,
        profiles,
    }
}

impl One {
    fn ask<R: Carried>(&mut self, request: R) -> Result<R::Answer, Failure> {
        ask(&mut self.w, &mut self.app, TOP, request)
    }

    /// What the profiles were called, each time the app heard.
    fn heard(&self) -> Vec<Vec<String>> {
        let said = events::<wire::SubscribeProfilesRequest>(&self.app, self.profiles);
        let labels = |said: wire::SubscribeProfilesResponse| {
            let labels = said.profiles.into_iter().map(|profile| profile.label);
            labels.collect()
        };
        said.into_iter().map(labels).collect()
    }
}

fn create(label: &str) -> wire::CreateProfileRequest {
    wire::CreateProfileRequest {
        label: Some(label.to_owned()),
    }
}

fn rename(profile: &[u8], name: &str) -> wire::RenameProfileRequest {
    wire::RenameProfileRequest {
        profile_id: profile.to_vec(),
        name: name.to_owned(),
    }
}

fn delete(profile: &[u8]) -> wire::DeleteProfileRequest {
    wire::DeleteProfileRequest {
        profile_id: profile.to_vec(),
    }
}

#[test]
fn profiles_are_made_renamed_and_deleted_and_an_app_hears_of_each() {
    let mut one = one();
    let first = one.desk.profile();
    let work = one.ask(create("work")).unwrap().profile.unwrap();
    assert_eq!(work.label, "work");
    // Another of the same name is told apart.
    let again = one.ask(create("work")).unwrap().profile.unwrap();
    assert_eq!(again.label, "work-2");
    one.ask(rename(&again.id, "spare")).unwrap();
    let taken = refused(one.ask(rename(&again.id, "work")));
    assert_eq!(taken.code(), wire::ErrorCode::AlreadyExists);

    one.ask(delete(&again.id)).unwrap();
    one.ask(delete(&first)).unwrap();
    assert_eq!(
        one.heard(),
        [
            vec!["default"],
            vec!["default", "work"],
            vec!["default", "work", "work-2"],
            vec!["default", "work", "spare"],
            vec!["default", "work"],
            vec!["work"],
        ]
    );
    let last = refused(one.ask(delete(&work.id)));
    assert_eq!(last.code(), wire::ErrorCode::FailedPrecondition);
}

#[test]
fn each_profile_has_its_own_agents_and_pairings() {
    let mut one = one();
    let work = one.desk.add_profile("work");
    let pocket = one.w.machine("pocket");
    one.w.pair(work, pocket);
    let agent = work.agent("fix-login");
    assert_eq!(one.desk.agents(), []);
    assert_eq!(work.agents(), std::slice::from_ref(&agent));
    assert_eq!(pocket.name_of(&agent), "fix-login");

    // A profile with an agent running stays.
    let busy = refused(one.ask(delete(&work.profile())));
    assert_eq!(busy.code(), wire::ErrorCode::FailedPrecondition);
}

#[test]
fn what_is_under_way_with_a_deleted_profile_ends_and_nothing_more_reaches_it() {
    let mut one = one();
    let work = one.desk.add_profile("work");
    let there = Address::Profile(work.profile());
    let fleet = wire::SubscribeInventoryRequest {};
    let fleet = follow(&mut one.w, &mut one.app, there.clone(), fleet);
    one.ask(delete(&work.profile())).unwrap();
    let Some(Heard::Ended(Some(Failure::Unsure(_)))) = ended(&one.app, fleet) else {
        panic!("the fleet's stream broke");
    };
    let identity = wire::ListItemsRequest::default();
    let late = ask(&mut one.w, &mut one.app, there, identity);
    assert_eq!(late, Err(Failure::NotSent(NotSent::Unreachable)));
    // The installation itself still answers.
    let there = one.ask(wire::GetInstallationRequest {}).unwrap();
    assert!(!there.installation.unwrap().version.is_empty());
}

#[test]
fn a_restarted_device_comes_back_with_its_profiles() {
    let mut one = one();
    let work = one.desk.add_profile("work");
    let agent = work.agent("fix-login");
    one.w.restart_daemon(one.desk);
    let labels = one.desk.profiles().into_iter().map(|profile| profile.label);
    assert_eq!(labels.collect::<Vec<_>>(), ["default", "work"]);
    work.say(&agent, "hello");
    one.w.settle();
    assert_eq!(work.prompts_of(&agent), ["hello"]);
}

#[test]
fn setup_is_answered_a_step_at_a_time_and_an_agent_from_a_device_finishes_it() {
    let mut one = one();
    one.desk.first_run();
    let setup = wire::SubscribeOnboardingRequest::default();
    let setup = follow(&mut one.w, &mut one.app, TOP, setup);
    let answer = |answer| wire::AnswerOnboardingRequest {
        answer: Some(answer),
        ..wire::AnswerOnboardingRequest::default()
    };
    let state = |one: &One, id: Id| {
        let said = events::<wire::SubscribeOnboardingRequest>(&one.app, setup);
        let steps = said.last().unwrap().onboarding.clone().unwrap().steps;
        steps
            .into_iter()
            .find(|step| step.id() == id)
            .unwrap()
            .state()
    };
    assert_eq!(state(&one, Id::Welcome), StepState::Needed);
    one.ask(answer(Answer::Done(Id::Welcome as i32))).unwrap();
    one.ask(answer(Answer::Skip(Id::PairPhone as i32))).unwrap();
    assert_eq!(state(&one, Id::Welcome), StepState::Done);
    assert_eq!(state(&one, Id::PairPhone), StepState::Skipped);
    // Signing in is done when it happens.
    let said = refused(one.ask(answer(Answer::Done(Id::SignIn as i32))));
    assert_eq!(said.code(), wire::ErrorCode::InvalidArgument);

    let pocket = one.w.machine("pocket");
    one.w.pair(one.desk, pocket);
    let mut theirs = one.w.attach::<Probe>(pocket);
    let desk = Address::Host(pocket.profile(), one.desk.host_id());
    one.desk.agent("started-here");
    assert_eq!(state(&one, Id::FirstAgent), StepState::Needed);
    let made = wire::CreateAgentRequest {
        folder: "~".to_owned(),
        provider: "claude".to_owned(),
        ..wire::CreateAgentRequest::default()
    };
    ask(&mut one.w, &mut theirs, desk, made).unwrap();
    assert_eq!(state(&one, Id::FirstAgent), StepState::Done);
}

#[test]
fn a_trial_is_offered_once_an_agent_has_done_something_for_a_free_account() {
    let mut one = one();
    one.w.at_account("ada@example.com", |account| {
        account.trial_days = Some(7);
    });
    one.desk.sign_in("ada@example.com");
    let setup = wire::SubscribeOnboardingRequest::default();
    let setup = follow(&mut one.w, &mut one.app, TOP, setup);
    let offered = |one: &One| {
        let said = events::<wire::SubscribeOnboardingRequest>(&one.app, setup);
        said.last().unwrap().onboarding.clone().unwrap().trial_days
    };
    assert_eq!(offered(&one), 0);
    let agent = one.desk.agent("fix-login");
    one.desk.say(&agent, "hello");
    one.desk.agent_says(&agent, "hello yourself");
    one.w.settle();
    assert_eq!(offered(&one), 7);
    one.w
        .at_account("ada@example.com", |account| account.pays = true);
    assert_eq!(offered(&one), 0);
}

#[test]
fn a_device_told_to_shut_down_answers_and_stops_until_it_is_started() {
    let mut one = one();
    one.ask(wire::ShutdownRequest {}).unwrap();
    assert!(matches!(
        ended(&one.app, one.profiles),
        Some(Heard::Ended(Some(_)))
    ));
    let late = one.ask(wire::GetInstallationRequest {});
    assert_eq!(late, Err(Failure::NotSent(NotSent::Unreachable)));
    one.w.restart_daemon(one.desk);
    one.ask(wire::GetInstallationRequest {}).unwrap();
}
