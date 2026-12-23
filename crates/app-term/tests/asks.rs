//! Who has the keys while a chat's agent asks something.

use app_core::FieldId;
use app_term::{Code, Keys};
use wire::ClaudePermissionAsk;
use wire::claude_ask::Body as Ask;

use crate::support::{Term, in_a_chat};

fn to_run(command: &str) -> Ask {
    Ask::Permission(ClaudePermissionAsk {
        tool_name: "Bash".to_owned(),
        description: command.to_owned(),
        ..Default::default()
    })
}

/// A chat whose agent is at work.
fn at_work() -> (Term, ui_state::AgentKey) {
    let (mut term, agent) = in_a_chat();
    term.here.say(&agent, "go on");
    term.w.settle();
    (term, agent)
}

fn asks(term: &mut Term, agent: &ui_state::AgentKey) {
    term.here.agent_asks(agent, "one", to_run("rm -r build"));
    term.w.settle();
}

fn answered(term: &Term, agent: &ui_state::AgentKey) -> bool {
    !term.here.asked_of(agent).is_empty()
}

#[test]
fn what_is_typed_as_a_question_appears_stays_in_the_message_until_tab_turns_to_it() {
    let (mut term, agent) = at_work();
    term.type_words("and then");
    asks(&mut term, &agent);
    for word in [" the", " tests"] {
        term.w.advance(10_000);
        term.type_words(word);
        assert_eq!(term.typing(), Some(term.message()));
    }
    term.code(Code::Tab);
    assert!(matches!(term.keys(), Keys::Ask(_)));
    term.code(Code::Enter);
    assert!(answered(&term, &agent));
    assert_eq!(term.typing(), Some(term.message()));
    assert_eq!(
        term.written(&term.message()),
        "and then the tests",
        "the message is back"
    );
}

#[test]
fn the_return_that_ends_a_message_sends_it_and_answers_nothing() {
    let (mut term, agent) = at_work();
    term.type_words("and then the tests");
    asks(&mut term, &agent);
    term.w.advance(10_000);
    term.code(Code::Enter);
    assert!(!answered(&term, &agent));
    assert_eq!(term.written(&term.message()), "");
}

#[test]
fn ctrl_x_stops_the_turn_while_a_question_waits() {
    let (mut term, agent) = at_work();
    asks(&mut term, &agent);
    term.w.advance(500);
    assert!(term.pane().composer.stop.ready().is_some());
    term.ctrl('x');
    assert_eq!(
        term.pane().asks,
        None,
        "the turn stopped, and its question with it"
    );
    assert!(!answered(&term, &agent));
    assert_eq!(term.typing(), Some(FieldId::Message(term.chat().unwrap())));
}

#[test]
fn the_settings_key_under_an_ask_opens_no_hidden_picker() {
    let (mut term, agent) = at_work();
    asks(&mut term, &agent);
    term.w.advance(500);
    term.ctrl('s');
    term.press('m');
    assert_eq!(term.frame().flyover, None);
    assert!(matches!(term.keys(), Keys::Ask(_)));
}
