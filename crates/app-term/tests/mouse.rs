//! Words selected, the size of the terminal, and whether it has the
//! keyboard.

use app_core::kit::Effect;
use app_term::{Go, TermCore, TermIntent};
use app_test::TestApp;

use crate::support::{Term, in_a_chat};

fn select(term: &mut Term, words: Option<&str>) {
    term.app
        .press_stale(TermIntent::Selected(words.map(str::to_owned)));
    term.w.settle();
}

#[test]
fn words_let_go_of_are_copied_at_once_as_they_read() {
    let (mut term, _) = in_a_chat();
    select(&mut term, Some("the words as written"));
    assert_eq!(
        term.effects(),
        [Effect::Copy("the words as written".into())]
    );
}

#[test]
fn with_copying_off_the_clipboard_waits_for_c() {
    let (mut term, _) = in_a_chat();
    term.go(Go::CopyOnSelect(false));
    select(&mut term, Some("the words"));
    assert_eq!(term.effects(), []);
    let copy = term
        .frame()
        .selected
        .clone()
        .expect("words are selected")
        .copy;
    term.offer(&copy);
    assert_eq!(term.effects(), [Effect::Copy("the words".into())]);
}

#[test]
fn copying_off_is_kept_for_the_next_run() {
    let (mut term, _) = in_a_chat();
    term.go(Go::CopyOnSelect(false));
    let term = term.again();
    assert!(!term.frame().copy_on_select);
}

#[test]
fn r_quotes_the_selection_in_the_message_and_leaves_the_reply_to_you() {
    let (mut term, _) = in_a_chat();
    term.type_words("about this:");
    select(&mut term, Some("the agent's words"));
    term.press('r');
    let written = term.written(&term.message());
    assert!(written.starts_with("about this:") && written.contains("the agent's words"));
    assert_eq!(term.frame().selected, None, "the selection goes");
    assert_eq!(term.typing(), Some(term.message()));
}

#[test]
fn another_key_lets_the_selection_go() {
    let (mut term, _) = in_a_chat();
    select(&mut term, Some("words"));
    term.code(app_term::Code::Up);
    assert_eq!(term.frame().selected, None);
}

fn unseen(app: &TestApp<TermCore>, agent: &ui_state::AgentKey) -> Option<bool> {
    let rows = app.screen().agents.iter();
    rows.map(|row| &row.row.card)
        .find(|card| card.agent == *agent)
        .map(|card| card.unseen)
}

#[test]
fn a_chat_is_read_only_in_a_terminal_that_has_the_keyboard() {
    let (mut term, agent) = in_a_chat();
    let mut other = term.w.attach::<TermCore>(term.here);
    term.w.settle();
    term.focus(false);
    term.here.say(&agent, "go");
    term.here.agent_says(&agent, "done");
    term.w.advance(10_000);
    assert_eq!(unseen(&other, &agent), Some(true));
    term.focus(true);
    term.w.advance(1_000);
    assert_eq!(unseen(&other, &agent), Some(false));
    other.host(app_core::kit::HostNews::Active(true));
}

#[test]
fn a_chat_under_its_keys_or_a_tool_at_full_size_is_not_read() {
    let (mut term, agent) = in_a_chat();
    let other = term.w.attach::<TermCore>(term.here);
    term.w.settle();
    term.chord('?');
    term.here.say(&agent, "go");
    term.here.agent_says(&agent, "done");
    term.w.advance(10_000);
    assert_eq!(unseen(&other, &agent), Some(true), "under its keys");
    term.press('q');
    term.chord('f');
    term.press('f');
    term.w.advance(10_000);
    assert_eq!(unseen(&other, &agent), Some(true), "under a tool");
    term.press('q');
    term.w.advance(1_000);
    assert_eq!(unseen(&other, &agent), Some(false));
}
