//! An app and an agent talk.

use app_core::FieldId;
use app_desk::{DeskCore, DeskIntent};
use app_test::TestApp;
use app_world::World;
use app_core::RowKind;
use ui_format::ProsePart;

/// What the open chat reads, one line a row, whoever said it.
pub(crate) fn read(app: &TestApp<DeskCore>) -> Vec<String> {
    let words = |text: &[ProsePart]| {
        text.iter()
            .filter_map(ProsePart::source)
            .collect::<String>()
    };
    let chat = app.screen().chats.values().next().expect("a chat is open");
    let rows = chat.rows.iter();
    rows.filter_map(|row| match &row.kind {
        RowKind::Prompt { text, .. } => Some(format!("> {}", words(text))),
        RowKind::Prose { text, .. } => Some(words(text)),
        _ => None,
    })
    .collect()
}

#[test]
fn a_message_sent_from_a_chat_is_answered_there() {
    talks_with("claude");
}

#[test]
fn an_agent_of_another_provider_is_talked_to_the_same() {
    talks_with("codex");
}

fn talks_with(provider: &str) {
    let mut w = World::new(1);
    let studio = w.machine("studio");
    let a = studio.agent_of(provider, "fix-login", "~");
    let mut desk = w.attach::<DeskCore>(studio);
    let chat = studio.chat(&a);
    desk.press_stale(DeskIntent::OpenChat(chat.clone()));
    w.settle();

    desk.type_into(&FieldId::Message(chat), "hello");
    let send = desk
        .screen()
        .chats
        .values()
        .next()
        .unwrap()
        .composer
        .send
        .clone();
    desk.press(&send);
    w.settle();
    assert_eq!(read(&desk), ["> hello"]);

    studio.agent_says(&a, "hi there");
    w.settle();
    assert_eq!(read(&desk), ["> hello", "hi there"]);
    assert_eq!(studio.prompts_of(&a), ["hello"]);
}
