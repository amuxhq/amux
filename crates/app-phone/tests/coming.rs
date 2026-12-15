//! Put away, brought back, killed.

use app_core::Tool;
use app_core::kit::HostNews;
use app_phone::{PhonePage, Tab};
use app_core::RowKind;
use ui_format::ProsePart;

use crate::support::{Pocket, on_each_phone};

/// What the chat reads, one line a row.
fn read(p: &Pocket, chat: &app_core::kit::ChatId) -> Vec<String> {
    let rows = p.app.screen().chats[chat].rows.iter();
    let lines = rows.filter_map(|row| match &row.kind {
        RowKind::Prose { text, .. } => Some(text.iter().filter_map(ProsePart::source).collect()),
        _ => None,
    });
    lines.collect()
}

#[test]
fn coming_back_soon_finds_the_same_pages_and_the_chat_caught_up() {
    on_each_phone(|mut p| {
        let agent = p.agent("fix-login");
        let chat = p.chat(&agent);
        p.open(&agent);
        p.open_over(PhonePage::Tool(chat.clone(), Tool::Review));
        p.back();
        let pages = p.ids();
        p.host(HostNews::Foreground(false));
        p.studio.say(&agent, "go on");
        p.studio.agent_says(&agent, "done while you were away");
        p.w.settle();
        assert!(
            !read(&p, &chat).contains(&"done while you were away".to_owned()),
            "nothing streams while put away"
        );
        p.host(HostNews::Foreground(true));
        assert_eq!(p.ids(), pages);
        assert!(read(&p, &chat).contains(&"done while you were away".to_owned()));
    });
}

#[test]
fn opened_after_the_system_killed_it_the_phone_is_on_the_list() {
    on_each_phone(|mut p| {
        let agent = p.agent("fix-login");
        p.open(&agent);
        p.go(app_phone::PhoneIntent::Tab(Tab::Devices));
        let p = p.killed();
        assert_eq!((p.frame().tab, p.stack()), (Tab::Agents, vec![]));
        assert!(p.app.screen().pages.fleet.is_some());
        assert_eq!(p.app.screen().agents.len(), 1);
        assert!(p.app.screen().chats.is_empty());
    });
}
