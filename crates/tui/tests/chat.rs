//! A chat: its header, its feed and its composer.

use crossterm::event::KeyCode;
use tui::seen::Seen;

#[test]
fn the_chat_header_names_the_agent_and_home_takes_you_back() {
    let (mut seen, _) = Seen::in_a_chat();
    let text = seen.text();
    let header = text.lines().find(|line| line.contains("fix-login")).unwrap_or_default();
    assert!(header.contains("[Home]"), "{text}");
    seen.click_on("[Home]");
    assert_eq!(seen.chat(), None, "{}", seen.text());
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
    let feed = |text: &str| text.lines().filter(|line| line.contains("line ")).map(str::to_owned).collect::<Vec<_>>();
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
