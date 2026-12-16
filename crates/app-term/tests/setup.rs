//! Setting up, the first time amux runs on a machine: it takes the window
//! over home and has every key but Ctrl+C.

use app_core::SetupStep;
use app_core::setup::{SetupScreen, SetupStepView};
use app_term::{Code, Keys, TermConfig};
use app_world::World;

use crate::support::Term;

fn first_run() -> Term {
    let mut w = World::new(1);
    let here = w.machine("studio");
    here.first_run();
    Term::start(w, here)
}

fn step(term: &Term) -> Option<&SetupStepView> {
    let setup = term.app.screen().pages.setup.as_ref()?;
    setup.step.as_ref()
}

fn at(term: &Term) -> Option<SetupStep> {
    step(term).map(|step| step.step)
}

#[test]
fn a_first_run_opens_setup_over_home_with_every_key() {
    let mut term = first_run();
    assert_eq!(at(&term), Some(SetupStep::Welcome));
    assert_eq!(term.keys(), &Keys::Setup);
    // The leader is no leader here: what follows it stays on the step.
    term.ctrl('a');
    term.press('s');
    assert_eq!(at(&term), Some(SetupStep::Welcome));
    assert!(term.app.screen().pages.settings.is_none());
}

#[test]
fn esc_goes_on_from_welcome_then_puts_each_step_off_and_the_last_goes_home() {
    let mut term = first_run();
    let mut seen = Vec::new();
    while let Some(step) = at(&term) {
        assert!(!seen.contains(&step), "{step:?} came round again");
        seen.push(step);
        term.code(Code::Esc);
    }
    assert_eq!(seen.first(), Some(&SetupStep::Welcome));
    assert!(seen.len() > 1, "more than Welcome was walked: {seen:?}");
    assert_eq!(term.keys(), &Keys::List);
}

#[test]
fn enter_takes_the_step_and_goes_on() {
    let mut term = first_run();
    term.code(Code::Enter);
    assert_ne!(at(&term), Some(SetupStep::Welcome));
}

#[test]
fn esc_calls_off_a_sign_in_before_it_puts_the_step_off() {
    let mut term = first_run();
    while at(&term).is_some_and(|step| step != SetupStep::SignIn) {
        term.code(Code::Esc);
    }
    assert_eq!(at(&term), Some(SetupStep::SignIn));
    let sign_in = match &step(&term).expect("on show").screen {
        SetupScreen::SignIn(sign_in) => sign_in.sign_in.clone(),
        other => panic!("the sign-in step is on show: {other:?}"),
    };
    term.offer(&sign_in);
    let signing = |term: &Term| {
        let account = term.app.screen().pages.account.as_ref();
        account.is_some_and(|account| account.signing_in.is_some())
    };
    assert!(signing(&term), "a sign-in is under way");
    term.code(Code::Esc);
    assert!(!signing(&term), "Esc called the sign-in off");
    assert_eq!(at(&term), Some(SetupStep::SignIn));
    term.code(Code::Esc);
    assert_ne!(at(&term), Some(SetupStep::SignIn));
}

#[test]
fn a_chat_asked_for_as_amux_starts_has_no_setup_in_its_way() {
    let mut w = World::new(1);
    let here = w.machine("studio");
    here.first_run();
    let agent = here.agent("fix-login");
    let config = TermConfig {
        open: Some(agent.agent.clone()),
        ..TermConfig::default()
    };
    let term = Term::with(w, here, config);
    assert_eq!(term.chat(), Some(term.chat_of(&agent)));
    assert_eq!(at(&term), None);
    assert_ne!(term.keys(), &Keys::Setup);
}
