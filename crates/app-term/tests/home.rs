//! The list of agents.

use app_core::SectionKind;
use app_core::fleet::{AgentQuestion, FleetAct};
use app_term::Code;

use crate::support::at_home;

#[test]
fn ctrl_with_a_letter_on_home_does_nothing() {
    let mut term = at_home();
    let agent = term.agent("fix-login");
    term.fleet(FleetAct::Highlight(Some(agent.clone())));
    for c in ['x', 'p', 'h', 'n', 'r'] {
        term.ctrl(c);
    }
    assert!(term.at_home() && term.question().is_none());
    assert_eq!(term.rows()[0].section, SectionKind::Live);
}

#[test]
fn x_settles_and_on_a_settled_agent_asks_to_delete() {
    let mut term = at_home();
    let agent = term.agent("fix-login");
    term.fleet(FleetAct::Highlight(Some(agent.clone())));
    term.press('x');
    assert!(term.settled(&agent));
    term.unfold_settled();
    term.fleet(FleetAct::Highlight(Some(agent.clone())));
    term.press('x');
    assert!(matches!(
        term.question(),
        Some(AgentQuestion::Delete { .. })
    ));
}

#[test]
fn a_sentence_typed_on_home_by_mistake_stops_nothing() {
    let mut term = at_home();
    let agent = term.agent("fix-login");
    term.fleet(FleetAct::Highlight(Some(agent.clone())));
    term.press('x');
    term.unfold_settled();
    term.fleet(FleetAct::Highlight(Some(agent.clone())));
    term.press('x');
    for c in "yes delete it now".chars() {
        term.press(c);
    }
    assert!(term.question().is_some(), "only Enter answers");
    assert_eq!(term.here.agents(), [agent]);
}

#[test]
fn moving_to_cancel_in_the_window_and_pressing_enter_cancels() {
    let mut term = at_home();
    let agent = term.agent("fix-login");
    term.fleet(FleetAct::Highlight(Some(agent.clone())));
    term.press('x');
    term.unfold_settled();
    term.fleet(FleetAct::Highlight(Some(agent.clone())));
    term.press('x');
    term.code(Code::Tab);
    term.code(Code::Enter);
    assert!(term.question().is_none());
    assert_eq!(term.here.agents(), [agent]);
}

#[test]
fn enter_after_a_search_opens_the_agent_it_found() {
    let mut term = at_home();
    term.agent("first");
    let found = term.agent("fix-login");
    term.press('/');
    term.type_words("fix");
    term.code(Code::Enter);
    term.code(Code::Enter);
    assert_eq!(term.chat(), Some(term.chat_of(&found)));
}

#[test]
fn a_search_stays_in_sight_until_esc() {
    let mut term = at_home();
    term.agent("first");
    term.agent("fix-login");
    term.press('/');
    term.type_words("fix");
    term.code(Code::Enter);
    assert_eq!(term.names(), ["fix-login"]);
    term.code(Code::Esc);
    assert_eq!(term.names().len(), 2);
}

#[test]
fn a_delete_modal_takes_keys_over_home_search() {
    let mut term = at_home();
    let agent = term.agent("fix-login");
    term.fleet(FleetAct::Highlight(Some(agent.clone())));
    term.press('x');
    term.unfold_settled();
    term.press('/');
    assert!(matches!(
        term.keys(),
        app_term::Keys::Field(app_core::FieldId::AgentSearch(_))
    ));
    let delete = term
        .rows()
        .into_iter()
        .find(|row| row.row.card.agent == agent)
        .and_then(|row| row.menu.delete.ready().cloned())
        .expect("settled agent offers delete");
    term.act(delete);
    assert!(matches!(
        term.question(),
        Some(AgentQuestion::Delete { .. })
    ));
    assert_eq!(term.keys(), &app_term::Keys::Question);
    assert_eq!(term.typing(), None);
    term.code(Code::Esc);
    assert!(term.question().is_none());
}
