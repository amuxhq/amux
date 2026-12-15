//! Dragging over words in a chat: what that copies, what the keys then do,
//! and the click a drag is not. Each test presses where a word is drawn, so
//! what it asserts is what a person gets.

use app_core::FieldId;
use app_core::kit::Effect;
use app_term::{Go, TermIntent};
use crossterm::event::{KeyCode, MouseButton, MouseEventKind};
use shot::seen::Seen;
use ui_state::AgentKey;

const PARAGRAPH: &str = "alpha bravo charlie delta echo foxtrot golf hotel india juliet kilo lima";

/// A chat at 44 by 24, where the agent said `words`.
fn saying(words: &str) -> (Box<Seen>, AgentKey) {
    let (seen, agent) = Seen::in_a_chat();
    let mut seen = Box::new(seen);
    seen.here.agent_says(&agent, words);
    seen.w.settle();
    seen.resize(44, 24);
    (seen, agent)
}

fn at(seen: &mut Seen, words: &str) -> (u16, u16) {
    seen.find(words)
        .unwrap_or_else(|| panic!("{words:?} is not on screen:\n{}", seen.text()))
}

/// Presses at `from`, drags to `to`, and lets go; what was copied.
fn drag(seen: &mut Seen, from: (u16, u16), to: (u16, u16)) -> Vec<String> {
    seen.effects.clear();
    seen.mouse(MouseEventKind::Down(MouseButton::Left), from.0, from.1);
    seen.mouse(MouseEventKind::Drag(MouseButton::Left), to.0, to.1);
    seen.mouse(MouseEventKind::Up(MouseButton::Left), to.0, to.1);
    seen.draw();
    copied(seen)
}

fn copied(seen: &mut Seen) -> Vec<String> {
    seen.effects
        .drain(..)
        .filter_map(|effect| match effect {
            Effect::Copy(words) => Some(words),
            _ => None,
        })
        .collect()
}

/// The keys along the bottom.
fn keys(seen: &mut Seen) -> String {
    let text = seen.text();
    text.lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .unwrap_or_default()
        .to_owned()
}

fn message(seen: &Seen, agent: &AgentKey) -> String {
    let chat = seen.chat_of(agent);
    seen.app.written(&FieldId::Message(chat)).text
}

#[test]
fn a_drag_over_wrapped_words_copies_them_as_one_line_without_the_margin() {
    let (mut seen, _) = saying(PARAGRAPH);
    let start = at(&mut seen, "alpha");
    let end = at(&mut seen, "lima");
    assert_ne!(start.1, end.1, "the paragraph wraps:\n{}", seen.text());
    assert_eq!(
        drag(&mut seen, (0, start.1), (end.0 + 3, end.1)),
        [PARAGRAPH]
    );
    let keys = keys(&mut seen);
    assert!(keys.contains("copied"), "{keys}");
    assert!(
        keys.contains("r reply") && keys.contains("esc clear"),
        "{keys}"
    );
}

#[test]
fn a_drag_inside_a_line_copies_just_the_cells_it_covers() {
    let (mut seen, _) = saying(PARAGRAPH);
    let start = at(&mut seen, "bravo");
    assert_eq!(drag(&mut seen, start, (start.0 + 4, start.1)), ["bravo"]);
}

#[test]
fn a_code_block_keeps_its_indentation_and_paragraphs_keep_a_blank_between() {
    let (mut seen, _) = saying("first\n\n```\n    indented\nplain\n```");
    let start = at(&mut seen, "first");
    let end = at(&mut seen, "plain");
    assert_eq!(
        drag(&mut seen, start, (end.0 + 4, end.1)),
        ["first\n\n    indented\nplain"]
    );
}

#[test]
fn your_message_is_copied_without_its_time() {
    let (mut seen, agent) = Seen::in_a_chat();
    seen.here.say(&agent, "what did the build say");
    seen.w.settle();
    let start = at(&mut seen, "what did");
    let right = seen.draw().area.width - 1;
    assert_eq!(
        drag(&mut seen, (0, start.1), (right, start.1)),
        ["what did the build say"]
    );
}

#[test]
fn a_selection_stays_on_its_words_while_the_feed_moves() {
    let (mut seen, agent) = saying("keep this sentence");
    let start = at(&mut seen, "keep");
    let end = at(&mut seen, "sentence");
    drag(&mut seen, start, (end.0 + 7, end.1));
    for n in 1..=8 {
        seen.here.agent_says(&agent, &format!("reply {n}"));
    }
    seen.w.settle();
    seen.draw();
    seen.press('r');
    let written = message(&seen, &agent);
    assert!(written.starts_with("> keep this sentence"), "{written:?}");
}

#[test]
fn r_quotes_the_selection_at_the_cursor_and_leaves_the_reply_to_you() {
    let (mut seen, agent) = saying(PARAGRAPH);
    let start = at(&mut seen, "bravo");
    drag(&mut seen, start, (start.0 + 4, start.1));
    seen.press('r');
    seen.typed("Oh really?");
    assert_eq!(message(&seen, &agent), "> bravo\n\nOh really?");
    assert!(!keys(&mut seen).contains("r reply"));
}

#[test]
fn another_key_lets_the_selection_go_and_reaches_the_draft() {
    let (mut seen, agent) = saying(PARAGRAPH);
    let start = at(&mut seen, "bravo");
    drag(&mut seen, start, (start.0 + 4, start.1));
    seen.typed("x");
    assert_eq!(message(&seen, &agent), "x");
    seen.press('r');
    assert_eq!(
        message(&seen, &agent),
        "xr",
        "the selection is gone, so r is typed"
    );
}

#[test]
fn with_copying_off_the_clipboard_waits_for_c() {
    let (mut seen, _) = saying(PARAGRAPH);
    seen.send(TermIntent::Go(Go::CopyOnSelect(false)));
    let start = at(&mut seen, "bravo");
    assert!(drag(&mut seen, start, (start.0 + 4, start.1)).is_empty());
    let keys = keys(&mut seen);
    assert!(
        keys.contains("c copy") && !keys.contains("copied"),
        "{keys}"
    );
    seen.press('c');
    assert_eq!(copied(&mut seen), ["bravo"]);
}

#[test]
fn a_click_acts_on_the_release_and_a_drag_from_the_same_place_does_not() {
    let (mut seen, _) = saying("see [the docs](https://example.com/docs) now");
    let link = at(&mut seen, "docs");
    seen.effects.clear();
    seen.mouse(MouseEventKind::Down(MouseButton::Left), link.0, link.1);
    assert!(seen.effects.is_empty(), "nothing on the press");
    seen.mouse(MouseEventKind::Up(MouseButton::Left), link.0, link.1);
    assert!(
        seen.effects
            .iter()
            .any(|effect| matches!(effect, Effect::OpenUrl(_))),
        "{:?}",
        seen.effects
    );
    seen.code(KeyCode::Esc);
    assert_eq!(drag(&mut seen, link, (link.0 + 3, link.1)), ["docs"]);
}

#[test]
fn a_drag_held_past_the_top_of_the_feed_reaches_rows_scrolled_in() {
    let (mut seen, agent) = Seen::in_a_chat();
    for n in 1..=60 {
        seen.here.agent_says(&agent, &format!("reply {n}"));
    }
    seen.w.settle();
    let height = seen.draw().area.height;
    let start = (6, height - 8);
    seen.mouse(MouseEventKind::Down(MouseButton::Left), start.0, start.1);
    seen.mouse(MouseEventKind::Drag(MouseButton::Left), 6, 0);
    assert!(seen.face.edging());
    for _ in 0..30 {
        seen.w.advance(60);
        seen.draw();
    }
    seen.effects.clear();
    seen.mouse(MouseEventKind::Up(MouseButton::Left), 6, 0);
    assert!(!seen.face.edging());
    seen.draw();
    let copied = copied(&mut seen);
    let lines = copied.first().map_or(0, |words| words.lines().count());
    assert!(
        lines > usize::from(height),
        "only {lines} lines were copied"
    );
}

#[test]
fn the_selected_words_are_lit_and_nothing_else_is() {
    let (mut seen, _) = saying(PARAGRAPH);
    let (x, y) = at(&mut seen, "bravo");
    seen.mouse(MouseEventKind::Down(MouseButton::Left), x, y);
    seen.mouse(MouseEventKind::Drag(MouseButton::Left), x + 4, y);
    let buffer = seen.draw().clone();
    let lit = buffer[(x, y)].bg;
    assert_eq!(buffer[(x + 4, y)].bg, lit);
    assert_ne!(buffer[(x + 5, y)].bg, lit);
    assert_ne!(buffer[(x - 1, y)].bg, lit);
}

/// A chat whose agent works in a repository with a file in it, with Files
/// open beside it.
fn files_open() -> Box<Seen> {
    let mut seen = Box::new(Seen::at_home());
    seen.here.write("relay/README.md", "# relay\n");
    seen.here
        .write("relay/src/link.rs", "fn dial() {\n    step(1);\n}\n");
    seen.here.repo("relay");
    let agent = seen.here.agent_in("fix-login", "~/relay");
    seen.w.settle();
    seen.open(&agent);
    seen.chord('f');
    seen
}

#[test]
fn a_click_on_a_side_pane_item_opens_it_on_release() {
    let mut seen = files_open();
    let file = at(&mut seen, "README.md");
    seen.mouse(MouseEventKind::Down(MouseButton::Left), file.0, file.1);
    assert!(seen.shows("▸ src/"), "nothing happens on the press");
    seen.mouse(MouseEventKind::Up(MouseButton::Left), file.0, file.1);
    assert!(seen.shows("# relay"), "{}", seen.text());
}

#[test]
fn a_drag_from_a_side_pane_item_selects_it_instead_of_opening_it() {
    let mut seen = files_open();
    let from = at(&mut seen, "README.md");
    assert_eq!(drag(&mut seen, from, (from.0 + 8, from.1)), ["README.md"]);
    assert!(seen.shows("▸ src/"), "{}", seen.text());
    assert!(keys(&mut seen).contains("esc clear"));
}

/// The review of a change to one file, at the terminal's full width.
fn reviewing() -> Box<Seen> {
    let mut seen = Box::new(Seen::at_home());
    seen.here
        .write("relay/src/flags.rs", "pub struct Flags {\n}\n");
    seen.here.repo("relay");
    let agent = seen.here.agent_in("fix-login", "~/relay");
    seen.here.write(
        "relay/src/flags.rs",
        "pub struct Flags {\n    pub read_only: bool,\n}\n",
    );
    seen.here.agent_says(&agent, "Added the flag.");
    seen.w.settle();
    seen.open(&agent);
    seen.chord('r');
    seen
}

#[test]
fn the_review_copies_code_without_its_gutter() {
    let mut seen = reviewing();
    let code = "pub read_only: bool,";
    let (x, y) = at(&mut seen, code);
    // The review takes the whole width, its gutter from the left edge.
    let left = 0;
    let end = x + code.len() as u16 - 1;
    assert_eq!(
        drag(&mut seen, (left, y), (end, y)),
        [format!("    {code}")]
    );
    seen.code(KeyCode::Esc);
    assert!(seen.shows(code), "esc let go of the words, not the review");
}

#[test]
fn a_shorter_terminal_lets_a_review_selection_go_without_a_crash() {
    let mut seen = reviewing();
    let code = "pub read_only: bool,";
    let (x, y) = at(&mut seen, code);
    drag(&mut seen, (x, y), (x + 4, y));
    seen.resize(100, 8);
    assert!(!keys(&mut seen).contains("esc clear"), "{}", seen.text());
    seen.press('c');
    assert!(copied(&mut seen).is_empty());
}
