//! Ctrl+S, then the letter of a setting: a short list that changes it.

use app_core::FieldId;
use app_term::{Code, Go, Keys, Setting, What};

use crate::support::{Term, at_home, in_a_chat};

fn new_agent() -> Term {
    let mut term = at_home();
    term.go(Go::NewAgent);
    term
}

fn labels(term: &Term) -> Vec<String> {
    let flyover = term.frame().flyover.as_ref().expect("a flyover is open");
    flyover
        .choices
        .iter()
        .map(|choice| match &choice.what {
            What::Device { name, .. }
            | What::Agent { name, .. }
            | What::Named { name, .. }
            | What::PullRequest { name, .. }
            | What::Connect { name, .. } => name.clone(),
            What::Model(model) => model.value.clone(),
            What::Effort(effort) => effort.value.clone(),
            What::Permission(permission) => permission.value.clone(),
            What::Mode(mode) => mode.value.clone(),
            What::Folder(folder) => folder.path.clone(),
        })
        .collect()
}

fn chosen_model(term: &Term) -> String {
    let page = term
        .app
        .screen()
        .pages
        .new_agent
        .as_ref()
        .expect("the page");
    let agent = page
        .agents
        .iter()
        .find(|agent| agent.chosen)
        .expect("an agent");
    let settings = agent.settings.as_deref().expect("its settings");
    let model = settings.models.iter().find(|model| model.current);
    model.map(|model| model.value.clone()).unwrap_or_default()
}

#[test]
fn ctrl_s_then_m_lists_the_new_agents_models_and_a_number_picks_one() {
    let mut term = new_agent();
    term.ctrl('s');
    term.press('m');
    assert_eq!(*term.keys(), Keys::Flyover);
    let models = labels(&term);
    let sonnet = models
        .iter()
        .position(|model| model == "sonnet")
        .expect("sonnet is offered");
    term.press(char::from_digit(sonnet as u32 + 1, 10).unwrap());
    assert_eq!(term.frame().flyover, None);
    assert_eq!(chosen_model(&term), "sonnet");
    assert!(matches!(term.typing(), Some(FieldId::NewAgent(_))));
}

#[test]
fn the_arrows_move_in_the_list_and_enter_picks_where_they_stopped() {
    let mut term = new_agent();
    let was = chosen_model(&term);
    term.ctrl('s');
    term.press('m');
    let models = labels(&term);
    let at = models.iter().position(|model| *model == was).unwrap();
    let next = if at + 1 < models.len() {
        Code::Down
    } else {
        Code::Up
    };
    term.code(next);
    term.code(Code::Enter);
    assert_ne!(chosen_model(&term), was);
}

#[test]
fn esc_closes_the_flyover_and_changes_nothing() {
    let mut term = new_agent();
    let was = chosen_model(&term);
    term.ctrl('s');
    term.press('m');
    term.code(Code::Down);
    term.code(Code::Esc);
    assert_eq!(term.frame().flyover, None);
    assert_eq!(chosen_model(&term), was);
    assert!(
        term.frame().at == app_term::At::NewAgent,
        "Esc went no further"
    );
}

#[test]
fn the_list_of_agents_narrows_to_what_is_typed() {
    let mut term = new_agent();
    term.ctrl('s');
    term.press('a');
    assert!(labels(&term).len() > 1);
    for c in "cod".chars() {
        term.press(c);
    }
    assert_eq!(labels(&term), ["Codex"]);
    term.code(Code::Enter);
    let page = term.app.screen().pages.new_agent.as_ref().unwrap();
    let agent = page.agents.iter().find(|agent| agent.chosen).unwrap();
    assert_eq!(agent.name, "Codex");
}

#[test]
fn a_name_written_in_its_flyover_names_the_new_agent() {
    let mut term = new_agent();
    term.ctrl('s');
    term.press('n');
    let field = term.typing().expect("the name's field has the keys");
    assert!(matches!(field, FieldId::NewAgentName(_)));
    term.type_words("site-redesign");
    term.code(Code::Enter);
    assert_eq!(term.frame().flyover, None);
    assert_eq!(term.written(&field), "site-redesign");
    assert!(matches!(term.typing(), Some(FieldId::NewAgent(_))));
}

#[test]
fn a_key_after_the_settings_key_that_is_no_setting_reaches_the_draft() {
    let (mut term, _) = in_a_chat();
    term.ctrl('s');
    assert!(term.frame().setting_keys.contains(&'m'));
    term.type_words("z");
    assert_eq!(term.frame().setting_keys, Vec::<char>::new());
    assert_eq!(term.written(&term.message()), "z");
    term.press('m');
    assert_eq!(
        term.frame().flyover,
        None,
        "the settings key waits one key only"
    );
}

#[test]
fn ctrl_s_then_m_in_a_chat_lists_its_agents_models_and_a_number_asks_for_one() {
    let (mut term, agent) = in_a_chat();
    let model = |value: &str| wire::OfferedModel {
        value: value.to_owned(),
        display_name: value.to_uppercase(),
        ..Default::default()
    };
    let offers = wire::Catalogue {
        models: vec![model("opus"), model("haiku")],
        ..Default::default()
    };
    term.here.agent_offers(&agent, &offers);
    term.here.agent_runs_on(&agent, "opus");
    term.w.settle();
    term.ctrl('s');
    term.press('m');
    assert_eq!(
        term.frame().flyover.as_ref().map(|at| at.of),
        Some(Setting::Model)
    );
    assert_eq!(labels(&term), ["opus", "haiku"]);
    term.press('2');
    assert_eq!(term.frame().flyover, None);
    assert!(
        !term.here.asked_of(&agent).is_empty(),
        "the agent was asked"
    );
}

#[test]
fn shift_tab_steps_the_new_agents_permission_as_in_a_chat() {
    let mut term = new_agent();
    let permission = |term: &Term| {
        let page = term.app.screen().pages.new_agent.as_ref().unwrap();
        let agent = page.agents.iter().find(|agent| agent.chosen).unwrap();
        let settings = agent.settings.as_deref().unwrap();
        let current = settings.permissions.iter().find(|one| one.current);
        let mode = settings.modes.iter().find(|one| one.current);
        (
            current.map(|one| one.value.clone()),
            mode.map(|one| one.value.clone()),
        )
    };
    let was = permission(&term);
    term.code(Code::BackTab);
    assert_ne!(permission(&term), was);
}
