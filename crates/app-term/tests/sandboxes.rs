//! Sandboxes from the keyboard: where a new agent runs, their page, what is
//! asked about them, and the things to press over the message box.

use app_core::kit::{Kind, Request};
use app_core::new_agent::{NewAgentView, RunsIn};
use app_core::sandboxes::{SandboxSheet, SandboxesAct};
use app_core::{Act, FieldId, Page};
use app_term::{At, Code, Go, Key, Keys, SANDBOXES_KEY, Setting, TermIntent, What};
use app_world::shown::{self, SHOP};
use app_world::{Machine, Sandboxes, World};
use wire::{SandboxPower, SandboxTrouble};

use crate::support::{Term, at_home};

/// A device that runs sandboxes, as an app is told when it starts.
fn boxed(change: impl FnOnce(&mut Sandboxes)) -> Term {
    let term = at_home();
    term.here.sandboxes(change);
    term.again()
}

/// Ctrl+S, then a setting's letter.
fn set(term: &mut Term, letter: char) {
    term.ctrl('s');
    term.press(letter);
}

fn page(term: &Term) -> &NewAgentView {
    let page = term.app.screen().pages.new_agent.as_ref();
    page.expect("the page is on screen")
}

fn sheet(term: &Term) -> Option<&SandboxSheet> {
    term.app.screen().pages.sandboxes_around.sheet.as_ref()
}

fn choices(term: &Term) -> Vec<String> {
    let flyover = term.frame().flyover.as_ref().expect("a flyover is open");
    let named = flyover.choices.iter().map(|choice| match &choice.what {
        What::Named { name, .. } | What::PullRequest { name, .. } => name.clone(),
        What::Sandbox { name, .. } => name.clone(),
        other => format!("{other:?}"),
    });
    named.collect()
}

fn pick(term: &mut Term, name: &str) {
    let at = choices(term).iter().position(|one| one == name);
    let at = at.unwrap_or_else(|| panic!("{name} is not among {:?}", choices(term)));
    term.press(char::from_digit(at as u32 + 1, 10).unwrap());
}

/// A new agent that is to run in a sandbox of the shop.
fn new_sandbox(term: &mut Term) {
    term.press('n');
    set(term, 'w');
    pick(term, "boat");
    set(term, 'd');
    assert_eq!(
        term.frame().flyover.as_ref().map(|at| at.of),
        Some(Setting::Repository)
    );
    for letter in "shop".chars() {
        term.press(letter);
    }
    assert_eq!(choices(term), ["shop"]);
    term.code(Code::Enter);
}

#[test]
fn a_sandbox_is_picked_and_started_from_the_keyboard() {
    let mut term = boxed(Sandboxes::all_well);
    new_sandbox(&mut term);
    assert_eq!(page(&term).place, RunsIn::NewSandbox);
    // The device's own letter names nothing of a sandbox.
    set(&mut term, 'h');
    assert_eq!(term.frame().flyover, None);
    set(&mut term, 'w');
    let on = choices(&term);
    assert_eq!(on[on.len() - 2..], ["boat", "Add a Provider…"]);
    term.code(Code::Esc);
    term.type_words("Fix the flaky cart spec");
    term.code(Code::Enter);
    let asked = term.here.of_sandboxes(|at| {
        let tasks = at.asked.iter().filter_map(|asked| match asked {
            Request::StartTask(task) => Some(task.repository.clone()),
            _ => None,
        });
        tasks.collect::<Vec<_>>()
    });
    assert_eq!(asked, [SHOP]);
    assert!(term.chat().is_some(), "its chat is open");
}

#[test]
fn with_no_sandboxes_nothing_is_said_of_them() {
    let mut term = at_home();
    assert!(!term.frame().sandboxes);
    term.press(SANDBOXES_KEY);
    assert!(term.at_home());
}

#[test]
fn what_it_starts_from_is_looked_for_or_typed() {
    let mut term = boxed(Sandboxes::all_well);
    new_sandbox(&mut term);
    set(&mut term, 'f');
    assert!(matches!(term.typing(), Some(FieldId::StartFrom(_))));
    let listed = choices(&term).len();
    term.code(Code::Down);
    term.code(Code::Down);
    assert_eq!(term.frame().flyover.as_ref().unwrap().walk, Some(1));
    term.type_words("482");
    assert!(choices(&term).len() < listed);
    assert_eq!(term.frame().flyover.as_ref().unwrap().walk, Some(0));
    term.code(Code::Enter);
    assert_eq!(term.frame().flyover, None);
    let from = page(&term).start_from.as_ref().unwrap();
    assert_eq!((from.name.as_str(), from.open), ("#482", false));
    // Esc closes it and changes nothing.
    set(&mut term, 'f');
    term.code(Code::Down);
    term.code(Code::Esc);
    let from = page(&term).start_from.as_ref().unwrap();
    assert_eq!((from.name.as_str(), from.open), ("#482", false));
    assert!(matches!(term.typing(), Some(FieldId::NewAgent(_))));
}

#[test]
fn enter_goes_to_what_is_needed_first_and_only_another_does_it() {
    let mut term = boxed(|at| {
        at.signs_in();
        at.said.sign_ins[0].works = false;
    });
    new_sandbox(&mut term);
    term.type_words("Fix the flaky cart spec");
    term.code(Code::Enter);
    assert_eq!((term.keys(), sheet(&term)), (&Keys::Needs, None));
    assert_eq!(term.frame().needs.on, Some(0));
    // Back to the message, which is as it was.
    term.code(Code::Esc);
    let field = term.typing().expect("the message has the keys");
    assert_eq!(term.written(&field), "Fix the flaky cart spec");
    term.code(Code::Tab);
    term.code(Code::Enter);
    assert_eq!(term.keys(), &Keys::Sheet);
    let title = &sheet(&term).unwrap().title;
    assert_eq!(title, "Sign In to Claude for Sandboxes");
    // No letter of a code is taken as one of amux's.
    term.press('q');
    term.ctrl('a');
    assert_eq!(term.keys(), &Keys::Sheet);
    term.code(Code::Esc);
    assert_eq!(sheet(&term), None);
    assert!(term.frame().at == At::NewAgent);
}

#[test]
fn a_pull_request_from_outside_is_confirmed_by_a_key_of_its_own() {
    let mut term = boxed(Sandboxes::all_well);
    new_sandbox(&mut term);
    set(&mut term, 'f');
    term.type_words("490");
    term.code(Code::Enter);
    term.type_words("Review this");
    term.code(Code::Enter);
    assert_eq!(term.keys(), &Keys::Needs);
    assert!(page(&term).start.ready().is_none(), "nothing was confirmed");
    term.code(Code::Enter);
    assert!(page(&term).start.ready().is_some());
    assert_eq!(term.chat(), None);
}

#[test]
fn their_page_opens_from_home_and_from_a_chat_and_goes_back_there() {
    let mut term = boxed(Sandboxes::in_use);
    term.press(SANDBOXES_KEY);
    assert_eq!(term.on_page(), Some(Page::Sandboxes));
    assert!(term.app.screen().pages.sandboxes.is_some());
    term.code(Code::Esc);
    assert!(term.at_home());
    let agent = term.agent("fix-login");
    term.open(&agent);
    term.chord(SANDBOXES_KEY);
    assert_eq!(term.on_page(), Some(Page::Sandboxes));
    term.code(Code::Esc);
    assert_eq!(term.chat(), Some(term.chat_of(&agent)));
    // And from a new agent, whose message is kept.
    term.go(Go::NewAgent);
    term.type_words("Fix it");
    let profile = term.here.profile().into();
    term.act(Act::Sandboxes(profile, SandboxesAct::Open));
    assert_eq!(term.on_page(), Some(Page::Sandboxes));
    term.code(Code::Esc);
    assert!(term.frame().at == At::NewAgent);
}

/// The agent's chat, on a sandbox in this trouble.
fn in_trouble(trouble: SandboxTrouble) -> (Term, Machine) {
    let mut w = World::new(1);
    let here = w.machine("studio");
    let sandbox = w.machine("boat");
    w.pair(here, sandbox);
    here.sandboxes(Sandboxes::all_well);
    here.has_as_a_sandbox(sandbox, false);
    let agent = sandbox.agent("fix-cart");
    let mut term = Term::start(w, here);
    term.open(&agent);
    here.sandboxes(|at| {
        let mut said = shown::one(sandbox.host_id());
        said.trouble = trouble as i32;
        at.said.sandboxes = vec![said];
    });
    term.w.settle();
    (term, sandbox)
}

#[test]
fn tab_reaches_what_a_chat_says_of_its_sandbox_and_letters_the_message() {
    let (mut term, _) = in_trouble(SandboxTrouble::OutOfMemory);
    let buttons = term.frame().needs.presses().len();
    assert!(buttons > 1, "{:?}", term.frame().needs);
    term.type_words("Go on");
    term.code(Code::Tab);
    assert_eq!(term.keys(), &Keys::Needs);
    for _ in 1..buttons {
        term.code(Code::Tab);
    }
    assert_eq!(term.frame().needs.on, Some(buttons - 1));
    term.code(Code::Tab);
    assert_eq!(term.typing(), Some(term.message()));
    assert_eq!(term.written(&term.message()), "Go on");
    term.code(Code::Tab);
    term.code(Code::Right);
    term.code(Code::Enter);
    assert!(term.frame().needs.is_empty(), "it was put aside");
    assert_eq!(term.typing(), Some(term.message()));
}

#[test]
fn a_sandbox_that_is_gone_is_begun_again_from_its_chat() {
    let (mut term, _) = in_trouble(SandboxTrouble::Gone);
    term.code(Code::Tab);
    term.code(Code::Enter);
    assert!(term.frame().at == At::NewAgent);
    assert_eq!(page(&term).place, RunsIn::NewSandbox);
    assert!(matches!(term.typing(), Some(FieldId::NewAgent(_))));
}

/// Closing the terminal's window ends amux where it stands: nothing asks it
/// to quit, and nothing it had begun is waited for.
#[test]
fn a_message_that_waits_for_its_sandbox_outlives_the_terminal() {
    let mut w = World::new(1);
    let (here, sandbox) = (w.machine("studio"), w.machine("boat"));
    w.pair(here, sandbox);
    here.sandboxes(Sandboxes::all_well);
    here.has_its_sandbox(sandbox, SandboxPower::Asleep);
    let mut term = Term::start(w, here);
    let agent = sandbox.agent("brisk-otter");
    term.w.settle();
    term.open(&agent);
    let field = FieldId::Message(term.chat_of(&agent));

    let keeps = term.w.hold_reply(&term.app, Kind::UpdateDraft, &agent);
    term.app.type_into(&field, "Now the footer");
    let enter = TermIntent::Key(Key::plain(Code::Enter));
    term.app.press_stale(enter);
    term.w.until_held(&keeps);
    assert_eq!(term.written(&field), "");
    assert!(sandbox.prompts_of(&agent).is_empty());

    let mut term = term.again();
    term.open(&agent);
    assert_eq!(term.written(&field), "Now the footer");
    here.has_its_sandbox(sandbox, SandboxPower::Awake);
    term.w.settle();
    assert!(
        sandbox.prompts_of(&agent).is_empty(),
        "nobody sent it again"
    );
    term.code(Code::Enter);
    assert_eq!(sandbox.prompts_of(&agent), ["Now the footer"]);
    assert_eq!(term.written(&field), "");
}
