//! A chat: its header, its feed and its composer.

use crossterm::event::{KeyCode, KeyModifiers};
use shot::seen::Seen;

#[test]
fn the_chat_header_names_the_agent_and_home_takes_you_back() {
    let (mut seen, _) = Seen::in_a_chat();
    let text = seen.text();
    let header = text
        .lines()
        .find(|line| line.contains("fix-login"))
        .unwrap_or_default();
    assert!(header.contains("[Home]"), "{text}");
    seen.click_on("[Home]");
    assert_eq!(seen.chat(), None, "{}", seen.text());
}

#[test]
fn an_empty_caught_up_chat_says_to_write_to_the_agent() {
    let (mut seen, _) = Seen::in_a_chat();
    assert!(
        seen.shows("Nothing here yet. Write to the agent below to start."),
        "{}",
        seen.text()
    );
}

#[test]
fn the_composer_draws_a_combining_accent() {
    let (mut seen, _) = Seen::in_a_chat();
    seen.typed("cafe\u{301}");
    assert!(seen.shows("cafe\u{301}"), "{}", seen.text());
}

#[test]
fn the_feed_follows_the_newest_row() {
    let (mut seen, agent) = Seen::in_a_chat();
    for n in 1..=40 {
        seen.here.agent_says(&agent, &format!("line {n}"));
    }
    seen.w.settle();
    assert!(seen.shows("line 40"), "{}", seen.text());
}

#[test]
fn a_scrolled_reader_keeps_its_place_as_rows_arrive_and_follows_again_at_the_bottom() {
    let (mut seen, agent) = Seen::in_a_chat();
    for n in 1..=40 {
        seen.here.agent_says(&agent, &format!("line {n}"));
    }
    seen.w.settle();
    seen.code(KeyCode::PageUp);
    let read = seen.text();
    assert!(!read.contains("line 40"), "{read}");
    seen.here.agent_says(&agent, "line 41");
    seen.w.settle();
    let feed = |text: &str| {
        text.lines()
            .filter(|line| line.contains("line "))
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    assert_eq!(feed(&seen.text()), feed(&read), "the place is kept");
    for _ in 0..4 {
        seen.code(KeyCode::PageDown);
    }
    seen.here.agent_says(&agent, "line 42");
    seen.w.settle();
    assert!(seen.shows("line 42"), "following again:\n{}", seen.text());
}

#[test]
fn paging_down_a_long_answer_skips_no_line() {
    let (mut seen, agent) = Seen::in_a_chat();
    let lines: Vec<String> = (1..=120).map(|n| format!("row-{n:03}")).collect();
    seen.here.agent_says(&agent, &lines.join("\n\n"));
    seen.w.settle();
    for _ in 0..30 {
        seen.code(KeyCode::PageUp);
    }
    let mut read = std::collections::BTreeSet::new();
    for _ in 0..30 {
        for line in seen.text().lines() {
            if let Some(at) = line.find("row-") {
                read.insert(line[at..at + 7].to_owned());
            }
        }
        seen.code(KeyCode::PageDown);
    }
    let missed: Vec<_> = lines.iter().filter(|line| !read.contains(*line)).collect();
    assert!(missed.is_empty(), "{missed:?}");
}

#[test]
fn ctrl_home_goes_to_the_oldest_row_and_ctrl_end_back_to_the_newest() {
    let (mut seen, agent) = Seen::in_a_chat();
    let lines: Vec<String> = (1..=120).map(|n| format!("row-{n:03}")).collect();
    seen.here.agent_says(&agent, &lines.join("\n\n"));
    seen.w.settle();
    assert!(!seen.shows("row-001"), "{}", seen.text());
    seen.key(KeyCode::Home, KeyModifiers::CONTROL);
    assert!(seen.shows("row-001"), "{}", seen.text());
    seen.key(KeyCode::End, KeyModifiers::CONTROL);
    assert!(
        seen.shows("row-120") && !seen.shows("row-001"),
        "{}",
        seen.text()
    );
}

#[test]
fn work_clicked_open_shows_from_its_start_under_its_line() {
    use app_world::{Step, Tool, ToolClass};
    let text = |words: &str| Step::Text {
        chunks: vec![words.to_owned()],
    };
    let (mut seen, agent) = Seen::in_a_chat();
    seen.here.say(&agent, "go");
    let mut steps: Vec<Step> = (1..=30).map(|n| text(&format!("step {n}"))).collect();
    steps.push(Step::Tool(Tool {
        name: None,
        class: ToolClass::Consequential,
        input: None,
        outcome: Default::default(),
        wait_for: None,
    }));
    steps.extend([text("all done"), Step::TurnEnd]);
    seen.here.agent_does(&agent, &steps);
    seen.w.settle();
    let line_of = |text: &str, words: &str| text.lines().position(|line| line.contains(words));
    seen.click_on("Worked ›");
    seen.w.settle();
    let after = seen.text();
    let first = after.lines().position(|line| line.trim() == "step 1");
    let opened = line_of(&after, "Worked").zip(first);
    assert!(opened.is_some_and(|(line, first)| line < first), "{after}");
}

#[test]
fn a_tool_opening_beside_the_feed_wraps_its_newest_words_into_the_room_left() {
    let (mut seen, agent) = Seen::in_a_chat();
    seen.here.agent_says(
        &agent,
        "The relay retries now, backing off up to five seconds.",
    );
    seen.w.settle();
    assert!(seen.shows("five seconds."), "{}", seen.text());
    seen.chord('f');
    assert!(seen.shows("seconds."), "{}", seen.text());
}

#[test]
fn a_click_in_the_message_puts_the_caret_where_it_lands() {
    let (mut seen, agent) = Seen::in_a_chat();
    seen.typed("hello world");
    seen.click_on("world");
    seen.typed("big ");
    let chat = seen.chat_of(&agent);
    assert_eq!(
        seen.app.written(&app_core::FieldId::Message(chat)).text,
        "hello big world"
    );
}

#[test]
fn a_sent_quote_draws_on_a_rail() {
    let (mut seen, agent) = Seen::in_a_chat();
    seen.here.say(&agent, "> what you said\n\nOh really?");
    seen.w.settle();
    let text = seen.text();
    assert!(text.contains("│ what you said"), "{text}");
    assert!(!text.contains("> what"), "{text}");
}

#[test]
fn a_sent_message_reads_as_markdown_and_opens_its_links() {
    let (mut seen, agent) = Seen::in_a_chat();
    seen.here
        .say(&agent, "a **bold** word, [docs](https://example.com)");
    seen.w.settle();
    assert!(!seen.text().contains("**"), "{}", seen.text());
    let (x, y) = seen.find("bold").expect("drawn");
    let bold = seen.draw()[(x, y)].modifier;
    assert!(bold.contains(ratatui::style::Modifier::BOLD));
    seen.effects.clear();
    seen.click_on("docs");
    assert!(
        seen.effects
            .iter()
            .any(|effect| matches!(effect, app_core::kit::Effect::OpenUrl(_))),
        "{:?}",
        seen.effects
    );
}

#[test]
fn a_long_paste_becomes_one_file_in_the_message() {
    let (mut seen, agent) = Seen::in_a_chat();
    seen.paste(&"line\n".repeat(ui_format::PASTE_LINES));
    let chat = seen.chat_of(&agent);
    let written = seen.app.written(&app_core::FieldId::Message(chat));
    assert_eq!(written.files.len(), 1, "{written:?}");
}
