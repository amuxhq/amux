//! The messages waiting under the feed while the agent works, reached
//! from the message with the arrows.

use app_term::{Code, Keys};

use crate::support::{Term, in_a_chat};

/// A chat whose agent works on its first message, with `waiting` sent
/// after it.
fn with_waiting(waiting: &[&str]) -> (Term, ui_state::AgentKey) {
    let (mut term, agent) = in_a_chat();
    for words in ["start"].iter().chain(waiting) {
        term.type_words(words);
        term.code(Code::Enter);
    }
    assert_eq!(term.pane().composer.queue.len(), waiting.len());
    (term, agent)
}

fn picked(term: &Term) -> Option<usize> {
    term.chat_at().waiting_picked
}

#[test]
fn up_from_an_empty_message_picks_the_newest_waiting_and_the_arrows_move_among_them() {
    let (mut term, _) = with_waiting(&["then the docs", "and the tests"]);
    term.code(Code::Up);
    assert_eq!(picked(&term), Some(1));
    assert!(matches!(term.keys(), Keys::Waiting(_)));
    term.code(Code::Up);
    assert_eq!(picked(&term), Some(0));
    term.code(Code::Down);
    term.code(Code::Down);
    assert_eq!(
        picked(&term),
        None,
        "down past the newest is the message again"
    );
    assert_eq!(term.typing(), Some(term.message()));
}

#[test]
fn backspace_takes_the_picked_message_back_into_the_message() {
    let (mut term, _) = with_waiting(&["then the docs"]);
    term.code(Code::Up);
    term.code(Code::Backspace);
    assert_eq!(picked(&term), None);
    assert_eq!(term.written(&term.message()), "then the docs");
    assert!(term.pane().composer.queue.is_empty());
}

#[test]
fn enter_sends_the_picked_message_into_the_turn_now() {
    let (mut term, agent) = with_waiting(&["then the docs"]);
    let able = wire::AgentCapabilities {
        sends_now: true,
        ..Default::default()
    };
    let stands = wire::Snapshot {
        capabilities: Some(Box::new(able)),
        ..Default::default()
    };
    term.here.agent_stands(&agent, &stands);
    term.w.settle();
    term.code(Code::Up);
    term.code(Code::Enter);
    assert_eq!(picked(&term), None);
    assert_eq!(term.here.prompts_of(&agent), ["start", "then the docs"]);
}

#[test]
fn typing_while_a_message_is_picked_goes_back_to_the_message() {
    let (mut term, _) = with_waiting(&["then the docs"]);
    term.code(Code::Up);
    term.app.type_into(&term.message(), "a");
    term.w.settle();
    assert_eq!(picked(&term), None);
    assert_eq!(term.typing(), Some(term.message()));
}
