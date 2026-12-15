//! The leader key: a chord in a chat.

use app_core::FieldId;
use app_term::{Code, Key, Keys, Leader, Notice, TermIntent};

use crate::support::{at_home, in_a_chat};

#[test]
fn the_leader_waits_for_its_next_key_however_long_it_takes() {
    let (mut term, _) = in_a_chat();
    term.ctrl('a');
    assert_eq!(*term.keys(), Keys::Leader, "the next key is not typed");
    term.w.advance(60_000);
    term.press('s');
    assert!(term.at_home());
}

#[test]
fn a_quick_chord_never_shows_what_can_follow() {
    let (mut term, _) = in_a_chat();
    term.ctrl('a');
    assert_eq!(term.leader(), Leader::Waiting);
    term.w.advance(399);
    assert_eq!(term.leader(), Leader::Waiting);
    term.w.advance(1);
    assert_eq!(term.leader(), Leader::Panel);
    term.press('?');
    assert_eq!(term.leader(), Leader::Off);
    assert_eq!(*term.keys(), Keys::Help, "and the panel changed no key");
}

#[test]
fn the_leaders_hint_shows_what_can_follow_at_once() {
    let (mut term, _) = in_a_chat();
    term.go(app_term::Go::LeaderPanel);
    assert_eq!(term.leader(), Leader::Panel);
    term.press('s');
    assert!(term.at_home());
}

#[test]
fn a_key_after_the_leader_that_is_no_command_does_nothing() {
    let (mut term, agent) = in_a_chat();
    term.ctrl('a');
    term.press('z');
    assert_eq!(term.chat(), Some(term.chat_of(&agent)));
    assert_eq!(term.written(&term.message()), "");
    assert_eq!(
        term.typing(),
        Some(term.message()),
        "typing goes on as before"
    );
}

#[test]
fn ctrl_x_after_the_leader_never_settles() {
    let (mut term, agent) = in_a_chat();
    term.ctrl('a');
    term.ctrl('x');
    assert_eq!(term.chat(), Some(term.chat_of(&agent)));
    assert!(term.question().is_none());
}

#[test]
fn ctrl_o_after_the_leader_opens_the_overview_as_o_does() {
    let (mut term, _) = in_a_chat();
    term.ctrl('a');
    term.ctrl('o');
    assert!(term.chat_at().overview);
}

#[test]
fn the_leader_on_home_answers_only_the_report() {
    let mut term = at_home();
    term.agent("fix-login");
    term.ctrl('a');
    assert_eq!(term.leader(), Leader::Waiting);
    term.press('s');
    term.ctrl('a');
    term.press('d');
    assert!(term.at_home() && !term.ended());
    let froze = term.frame().freeze;
    term.chord(app_term::REPORT_KEY);
    assert_eq!(term.frame().freeze, froze + 1, "the next frame is reported");
}

#[test]
fn settings_and_usage_have_no_leader() {
    let mut term = at_home();
    term.press(app_term::SETTINGS_KEY);
    term.ctrl('a');
    assert_eq!(term.leader(), Leader::Off);
}

#[test]
fn ctrl_c_after_the_leader_does_its_own_job() {
    let (mut term, _) = in_a_chat();
    term.type_words("words");
    term.ctrl('a');
    assert_eq!(
        term.frame().field,
        Some(term.message()),
        "Ctrl+C would clear the message"
    );
    term.ctrl_c();
    assert_eq!(term.written(&term.message()), "");
    term.ctrl('a');
    term.ctrl_c();
    assert!(term.frame().quitting && term.leader() == Leader::Off);
}

#[test]
fn a_paste_calls_off_a_leader_left_waiting() {
    let (mut term, _) = in_a_chat();
    term.ctrl('a');
    term.app.press_stale(TermIntent::Paste("pasted".into()));
    term.w.settle();
    assert_eq!(term.leader(), Leader::Off);
    assert_eq!(
        term.typing(),
        Some(term.message()),
        "the next letter is typed"
    );
}

#[test]
fn the_leader_then_x_settles_the_chats_agent_and_goes_home() {
    let (mut term, agent) = in_a_chat();
    term.chord('x');
    assert!(term.at_home());
    assert!(term.settled(&agent));
}

#[test]
fn the_leader_then_x_on_a_settled_agent_stays_and_says_so() {
    let (mut term, agent) = in_a_chat();
    term.chord('x');
    term.open(&agent);
    term.chord('x');
    assert_eq!(term.chat(), Some(term.chat_of(&agent)));
    assert_eq!(term.frame().notice, Some(Notice::AlreadySettled));
}

#[test]
fn the_leader_then_f_opens_files_beside_the_chat_with_the_keys() {
    let (mut term, _) = in_a_chat();
    term.chord('f');
    let tool = term.chat_at().tool.clone().expect("a tool is open");
    assert_eq!(tool.tool, app_core::Tool::Files);
    assert!(!tool.full);
    assert!(matches!(term.keys(), Keys::Tool(..)));
    let _ = (Key::char('x'), Code::Esc, FieldId::DeviceName);
}

#[test]
fn a_click_calls_off_a_leader_left_waiting() {
    let (mut term, _) = in_a_chat();
    term.ctrl('a');
    let chat = term.chat().unwrap();
    term.act(app_core::Act::Feed(chat, app_core::feed::FeedAct::ToNewest));
    assert_eq!(term.leader(), Leader::Off);
}
