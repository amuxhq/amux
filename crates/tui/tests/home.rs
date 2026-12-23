//! Home: the agents, what needs the person first.

use crossterm::event::{KeyCode, MouseEventKind};
use shot::seen::Seen;
use wire::claude_ask::Body as Ask;

#[test]
fn home_leads_with_what_needs_you_and_folds_the_settled() {
    let mut seen = Seen::at_home();
    let idle = seen.agent("tidy-docs");
    let asking = seen.agent("fix-login");
    let settled = seen.agent("old-work");
    seen.here.say(&asking, "go on");
    let ask = wire::ClaudePermissionAsk {
        tool_name: "Bash".to_owned(),
        ..Default::default()
    };
    seen.here.agent_asks(&asking, "one", Ask::Permission(ask));
    seen.w.settle();
    seen.open(&settled);
    seen.chord('x');
    seen.w.settle();
    seen.code(KeyCode::Esc);
    let text = seen.text();
    let at = |words: &str| {
        text.find(words)
            .unwrap_or_else(|| panic!("{words:?}:\n{text}"))
    };
    assert!(at("Needs you") < at("fix-login"), "{text}");
    assert!(at("fix-login") < at("tidy-docs"), "{text}");
    assert!(text.contains("Settled 1"), "{text}");
    assert!(!text.contains("old-work"), "folded:\n{text}");
    let _ = idle;
}

#[test]
fn the_filter_lives_in_the_top_line_and_narrows_the_list() {
    let mut seen = Seen::at_home();
    seen.agent("fix-login");
    seen.agent("tidy-docs");
    seen.press('/');
    seen.typed("tidy");
    let text = seen.text();
    let top = text
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or_default();
    assert!(top.contains("tidy"), "{text}");
    assert!(!text.contains("fix-login"), "{text}");
    seen.code(KeyCode::Enter);
    let text = seen.text();
    assert!(
        text.lines()
            .find(|line| !line.trim().is_empty())
            .unwrap_or_default()
            .contains("tidy"),
        "the filter stays in sight:\n{text}"
    );
    seen.code(KeyCode::Enter);
    assert!(seen.chat().is_some(), "enter again opens the one it found");
}

#[test]
fn an_agent_with_an_unsent_message_is_marked_and_each_keeps_its_own() {
    let mut seen = Seen::at_home();
    let begun = [
        (seen.agent("fix-login"), "check the timeout"),
        (seen.agent("tidy-docs"), "start with the guide"),
    ];
    seen.agent("old-work");
    for (agent, words) in &begun {
        seen.open(agent);
        seen.typed(words);
        seen.chord('s');
    }
    let text = seen.text();
    let marked = |name: &str| text.contains(&format!("~ {name}"));
    assert!(marked("fix-login") && marked("tidy-docs"), "{text}");
    assert!(text.contains("old-work") && !marked("old-work"), "{text}");
    for (agent, words) in &begun {
        seen.open(agent);
        let text = seen.text();
        let shown = begun.iter().filter(|(_, words)| text.contains(words));
        assert_eq!(shown.count(), 1, "{text}");
        assert!(text.contains(words), "{text}");
        seen.chord('s');
    }
}

#[test]
fn the_pointer_highlights_a_row_and_a_click_opens_it() {
    let mut seen = Seen::at_home();
    seen.agent("fix-login");
    let tidy = seen.agent("tidy-docs");
    let (x, y) = seen.find("tidy-docs").expect("drawn");
    seen.mouse(MouseEventKind::Moved, x, y);
    let list = seen.app.screen().pages.fleet.clone().expect("the list");
    assert_eq!(list.highlighted, Some(tidy.clone()));
    seen.click(x, y);
    assert_eq!(seen.chat(), Some(seen.chat_of(&tidy)));
}

#[test]
fn home_says_restart_to_update_when_the_daemon_runs_another_build() {
    let mut seen = Seen::at_home();
    assert!(!seen.shows("restart to update"));
    seen.app
        .host(app_core::kit::HostNews::Version("0.0.9".into()));
    assert!(seen.shows("restart to update"), "{}", seen.text());
}
