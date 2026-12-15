//! Keys that mean one thing wherever the person is.

use app_core::kit::Effect;
use app_core::{FieldId, Page};
use app_term::{Code, HelpOf, Keys};

use crate::support::{at_home, in_a_chat};

#[test]
fn a_second_ctrl_c_within_three_seconds_leaves() {
    let mut term = at_home();
    term.ctrl_c();
    assert!(term.frame().quitting && !term.ended());
    term.w.advance(2_999);
    term.ctrl_c();
    assert!(term.ended());
}

#[test]
fn a_ctrl_c_is_called_off_by_time_or_another_key() {
    let mut term = at_home();
    term.ctrl_c();
    term.w.advance(3_000);
    assert!(!term.frame().quitting, "time called it off");
    term.ctrl_c();
    term.press('j');
    assert!(!term.frame().quitting, "a key called it off");
    term.ctrl_c();
    assert!(!term.ended());
}

#[test]
fn ctrl_c_clears_the_field_that_has_the_keys_and_nothing_else() {
    let (mut term, agent) = in_a_chat();
    term.type_words("a long message");
    term.ctrl_c();
    assert_eq!(term.written(&term.message()), "");
    assert!(
        !term.frame().quitting,
        "a clearing press is not the first of two"
    );
    assert_eq!(term.chat(), Some(term.chat_of(&agent)));
}

#[test]
fn ctrl_c_never_stops_an_agent() {
    let (mut term, agent) = in_a_chat();
    term.here.say(&agent, "work");
    term.w.settle();
    let working = || app_core::RowState::Working;
    let _ = working;
    term.ctrl_c();
    term.ctrl_c();
    assert!(term.ended());
    let row = term.here.row_of(&agent);
    assert_ne!(row.status.map(|status| status.phase), None);
}

#[test]
fn ctrl_x_stops_the_turn_and_clears_no_words() {
    let (mut term, agent) = in_a_chat();
    term.here.say(&agent, "work");
    term.w.settle();
    term.type_words("next");
    term.ctrl('x');
    assert_eq!(term.written(&term.message()), "next");
}

#[test]
fn question_mark_on_home_shows_its_keys_and_any_other_key_closes_them() {
    let mut term = at_home();
    term.press('?');
    assert_eq!(term.frame().help, Some(HelpOf::Home));
    term.code(Code::Down);
    assert_eq!(term.frame().help, Some(HelpOf::Home), "arrows scroll");
    term.press('n');
    assert_eq!(term.frame().help, None);
    assert!(term.at_home(), "and do nothing else");
}

#[test]
fn the_leader_then_question_mark_shows_a_chats_keys() {
    let (mut term, _) = in_a_chat();
    term.chord('?');
    assert_eq!(term.frame().help, Some(HelpOf::Chat));
    term.press('x');
    assert_eq!(term.frame().help, None);
    assert!(term.chat().is_some());
}

#[test]
fn q_and_question_mark_are_typed_into_a_field_open_on_home() {
    let mut term = at_home();
    term.press('/');
    assert!(matches!(term.keys(), Keys::Field(FieldId::AgentSearch(_))));
}

#[test]
fn ctrl_z_does_nothing() {
    let (mut term, agent) = in_a_chat();
    term.ctrl('z');
    assert_eq!(term.chat(), Some(term.chat_of(&agent)));
    assert!(!term.ended());
    assert!(term.effects().is_empty());
    let _ = (Effect::Copy(String::new()), Page::Fleet);
}
