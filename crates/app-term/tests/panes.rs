//! A chat's panes, and who has the keys.

use app_core::files::{FilesAct, FilesOf};
use ui_view::FileLink;
use app_core::{Act, Tool};
use app_term::{Code, Go, Keys, TermIntent};

use crate::support::in_a_chat;

#[test]
fn ctrl_o_opens_the_overview_gives_it_the_keys_and_shuts_it() {
    let (mut term, _) = in_a_chat();
    term.ctrl('o');
    assert!(term.chat_at().overview);
    assert!(matches!(term.keys(), Keys::Overview(_)));
    term.go(Go::Composer);
    assert_eq!(term.typing(), Some(term.message()));
    term.ctrl('o');
    assert!(
        matches!(term.keys(), Keys::Overview(_)),
        "it takes the keys"
    );
    term.ctrl('o');
    assert!(!term.chat_at().overview);
    assert_eq!(term.typing(), Some(term.message()), "the composer has them");
}

#[test]
fn each_chat_keeps_its_overview_on_this_device() {
    let (mut term, agent) = in_a_chat();
    let other = term.agent("other");
    term.ctrl('o');
    term.chord('s');
    term.open(&other);
    assert!(!term.chat_at().overview);
    term.chord('s');
    term.open(&agent);
    assert!(term.chat_at().overview);
    assert_eq!(
        term.typing(),
        Some(term.message()),
        "with the composer holding the keys"
    );
    let mut term = term.again();
    term.open(&agent);
    assert!(term.chat_at().overview, "and next time amux runs");
}

#[test]
fn esc_goes_back_one_step_in_a_tool() {
    let (mut term, _) = in_a_chat();
    term.chord('f');
    term.press('f');
    assert!(term.chat_at().tool.as_ref().is_some_and(|tool| tool.full));
    term.code(Code::Esc);
    assert!(term.chat_at().tool.as_ref().is_some_and(|tool| !tool.full));
    term.code(Code::Esc);
    assert_eq!(term.chat_at().tool, None);
    assert_eq!(term.typing(), Some(term.message()));
}

#[test]
fn q_in_a_tool_closes_it_whatever_its_size() {
    let (mut term, _) = in_a_chat();
    term.chord('f');
    term.press('f');
    term.press('q');
    assert_eq!(term.chat_at().tool, None);
    assert_eq!(term.typing(), Some(term.message()));
}

#[test]
fn ctrl_o_with_a_tool_open_gives_way_to_the_overview() {
    let (mut term, _) = in_a_chat();
    term.chord('f');
    term.ctrl('o');
    assert_eq!(term.chat_at().tool, None);
    assert!(term.chat_at().overview && matches!(term.keys(), Keys::Overview(_)));
}

#[test]
fn a_tool_keeps_its_size_from_one_tool_to_the_next() {
    let (mut term, _) = in_a_chat();
    term.chord('f');
    term.press('f');
    term.chord('r');
    let tool = term.chat_at().tool.clone().unwrap();
    assert_eq!((tool.tool, tool.full), (Tool::Review, true));
}

#[test]
fn on_a_narrow_terminal_a_tool_covers_the_chat() {
    let (mut term, _) = in_a_chat();
    term.app
        .press_stale(TermIntent::Size { cols: 80, rows: 24 });
    term.w.settle();
    term.chord('f');
    assert!(term.chat_at().tool.as_ref().is_some_and(|tool| tool.full));
    assert!(term.frame().narrow);
}

#[test]
fn ctrl_x_stops_the_turn_with_a_tool_over_the_chat() {
    let (mut term, agent) = in_a_chat();
    term.here.say(&agent, "work");
    term.w.settle();
    term.chord('f');
    term.press('f');
    assert!(term.pane().composer.stop.ready().is_some());
    term.ctrl('x');
}

#[test]
fn a_file_opened_from_files_shows_beside_the_chat_and_esc_closes_it() {
    let mut term = crate::support::at_home();
    term.here.write("relay/README.md", "# relay\n");
    let agent = term.here.agent_in("fix-login", "~/relay");
    term.w.settle();
    term.open(&agent);
    term.chord('f');
    let link = FileLink {
        path: "README.md".to_owned(),
        line: None,
        last_line: None,
    };
    let chat = term.chat_of(&agent);
    term.act(Act::Files(FilesOf::Agent(chat), FilesAct::Open { link, aside: true }));
    let tool = term.chat_at().tool.clone().map(|at| at.tool);
    assert!(matches!(tool, Some(Tool::File(_))), "{tool:?}");
    term.code(Code::Esc);
    assert_eq!(term.chat_at().tool, None);
    assert_eq!(term.typing(), Some(term.message()));
}
