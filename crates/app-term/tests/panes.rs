//! A chat's panes, and who has the keys.

use app_core::composer::ComposerAct;
use app_core::files::{FilesAct, FilesOf};
use app_core::message::MessageAct;
use app_core::{Act, Tool};
use app_term::{Code, Go, Keys, TermIntent};
use ui_format::FileLink;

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
    term.act(Act::Files(
        FilesOf::Agent(chat),
        FilesAct::Open { link, aside: true },
    ));
    let tool = term.chat_at().tool.clone().map(|at| at.tool);
    assert!(matches!(tool, Some(Tool::File(_))), "{tool:?}");
    term.code(Code::Esc);
    assert_eq!(term.chat_at().tool, None);
    assert_eq!(term.typing(), Some(term.message()));
}

#[test]
fn the_review_opens_at_full_size_with_the_keys() {
    let (mut term, _) = in_a_chat();
    term.chord('r');
    let tool = term.chat_at().tool.clone().unwrap();
    assert_eq!((tool.tool, tool.full), (Tool::Review, true));
    assert!(matches!(term.keys(), app_term::Keys::Tool(_, Tool::Review)));
}

#[test]
fn a_quote_written_from_a_full_tool_is_written_beside_the_chat() {
    let (mut term, agent) = in_a_chat();
    term.chord('r');
    let chat = term.chat_of(&agent);
    let quote = MessageAct::Quote {
        words: "rotates it at 64 MB".into(),
        at: None,
    };
    term.act(Act::Composer(chat, ComposerAct::Write(quote)));
    let tool = term.chat_at().tool.clone().unwrap();
    assert_eq!((tool.tool, tool.full), (Tool::Review, false));
    assert_eq!(term.typing(), Some(term.message()));
}

#[test]
fn ctrl_x_in_a_subagents_chat_asks_before_stopping_it() {
    let (mut term, parent) = in_a_chat();
    let inside = term.here.starts_inside(&parent, "look-around");
    let own = wire::BackgroundJob {
        key: "look-around".to_owned(),
        command: "look around".to_owned(),
        kind: wire::BackgroundKind::Subagent as i32,
        started_at_ms: 1,
        ..Default::default()
    };
    let stands = wire::Snapshot {
        jobs: Some(wire::BackgroundJobs {
            known: true,
            jobs: vec![own],
        }),
        capabilities: Some(Box::new(wire::AgentCapabilities {
            stops_job: true,
            ..Default::default()
        })),
        ..Default::default()
    };
    term.here.stands_inside(&parent, "look-around", &stands);
    // A subagent is not listed on home; its chat opens from its parent's.
    term.fleet(app_core::fleet::FleetAct::Open(inside.clone()));
    assert_eq!(term.chat(), Some(term.chat_of(&inside)));
    term.ctrl('x');
    assert_eq!(term.here.asked_of(&parent), []);
    term.code(Code::Esc);
    assert!(term.pane().card.as_ref().unwrap().stopping.is_none());
    term.ctrl('x');
    term.code(Code::Enter);
    let stop = wire::claude_input::Of::StopJob(wire::StopJob {
        key: "look-around".to_owned(),
    });
    assert_eq!(term.here.asked_of(&parent), [stop]);
}

#[test]
fn files_search_takes_typing_and_esc_closes_it_cleanly() {
    use app_core::FieldId;
    use app_core::files::{Finder, Listing};
    let mut term = crate::support::at_home();
    term.here.write("relay/README.md", "# relay\n");
    term.here.write("relay/src/link.rs", "fn dial() {}\n");
    let agent = term.here.agent_in("fix-login", "~/relay");
    term.w.settle();
    term.open(&agent);
    term.chord('f');
    assert_eq!(term.keys(), &Keys::Tool(term.chat_of(&agent), Tool::Files));
    term.press('/');
    let expected = FieldId::FindFiles(
        FilesOf::Agent(term.chat_of(&agent)),
        Finder::In(Listing::Tree),
    );
    assert_eq!(term.typing(), Some(expected.clone()));
    term.type_words("link");
    assert_eq!(term.written(&expected), "link");
    term.code(Code::Esc);
    assert_eq!(
        term.keys(),
        &Keys::Tool(term.chat_of(&agent), Tool::Files),
        "Esc closes search without closing the Files tool"
    );
    term.code(Code::Esc);
    assert_eq!(term.chat_at().tool, None);
    assert_eq!(term.typing(), Some(term.message()));
}
