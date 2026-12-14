//! Reading what an agent said and did.

use app_core::feed::{FeedAct, NotRead, Spot};
use app_core::kit::{Effect, Kind, Offer, Older};
use app_core::{Act, Gone};
use app_world::Step;
use ui_view::ChatProblem;

use crate::support::{Desk, at_the_desk, far_away};

impl Desk {
    fn feed(&mut self, act: FeedAct) {
        self.app.press_stale(Act::Feed(self.chat.clone(), act));
        self.w.settle();
    }

    /// The reader scrolls so that this row is at the line they read from.
    fn scroll_to(&mut self, words: &str, below: i32) {
        let row = self.row(words);
        let at = Some(Spot { row, below });
        self.feed(FeedAct::Reading { newest: false, at });
    }

    fn row(&self, words: &str) -> String {
        let at = self.read().iter().position(|row| row.contains(words));
        let drawn = self.pane().rows.iter().filter(|row| {
            matches!(
                row.kind,
                ui_view::RowKind::Prompt { .. } | ui_view::RowKind::Prose { .. }
            )
        });
        let ids: Vec<String> = drawn.map(|row| row.id.clone()).collect();
        ids[at.unwrap_or_else(|| panic!("no row says {words}: {:?}", self.read()))].clone()
    }

    /// The person and the agent say something to each other, `times` over.
    fn talk(&mut self, times: usize) {
        for n in 1..=times {
            self.say(&format!("question {n}"));
            self.agent_says(&format!("answer {n}"));
        }
    }

    fn landed_on(&self) -> Option<String> {
        let jump = self.pane().feed.jump.clone()?;
        let rows = self.pane().rows.iter();
        assert!(
            rows.into_iter().any(|row| row.id == jump.row),
            "it goes to a row that is there"
        );
        Some(jump.row)
    }
}

// --- opening and catching up -----------------------------------------------------

#[test]
fn a_chat_says_it_is_loading_only_after_a_moment() {
    let mut desk = at_the_desk().quit();
    let opening = desk.hold_request(Kind::Session);
    let chat = desk.chat.clone();
    desk.open(&chat);
    assert!(!desk.pane().feed.loading);
    desk.w.advance(399);
    assert!(!desk.pane().feed.loading);
    desk.w.advance(1);
    assert!(desk.pane().feed.loading);
    desk.w.release(opening);
    desk.w.settle();
    assert!(!desk.pane().feed.loading);
}

#[test]
fn rows_stay_through_a_dropped_connection_and_the_gap_is_filled_once() {
    let mut desk = far_away();
    desk.say("hello");
    desk.agent_says("one");
    let (a, b) = (desk.studio, desk.here);
    desk.w.cut(a, b);
    desk.w.advance(60_000);
    desk.agent_says("two");
    assert_eq!(desk.read(), ["> hello", "one"]);
    let away = desk.pane().feed.problem.clone();
    assert!(
        matches!(away, Some(ChatProblem::HostAway { .. })),
        "{away:?}"
    );

    desk.w.mend(a, b);
    desk.w.advance(60_000);
    assert_eq!(desk.read(), ["> hello", "one", "two"]);
    assert_eq!(desk.pane().feed.problem, None);
}

#[test]
fn this_devices_own_daemon_restarting_is_not_blamed_on_the_agents_device() {
    let mut desk = at_the_desk();
    desk.say("hello");
    let studio = desk.studio;
    desk.w.restart_daemon(studio);
    let problem = desk.pane().feed.problem.clone();
    assert!(
        !matches!(problem, Some(ChatProblem::HostAway { .. })),
        "{problem:?}"
    );
    desk.w.advance(10_000);
    assert_eq!(desk.pane().feed.problem, None);
    assert_eq!(desk.read(), ["> hello"]);
}

// --- following and reading back -------------------------------------------------------

#[test]
fn a_reader_in_the_history_is_told_of_new_rows_and_moved_by_none() {
    let mut desk = at_the_desk();
    desk.talk(3);
    desk.scroll_to("question 2", 0);
    assert!(!desk.pane().feed.following);
    assert!(!desk.pane().feed.new_activity);
    let before = desk.read();
    desk.agent_says("by the way");
    assert_eq!(desk.read(), before);
    assert!(desk.pane().feed.new_activity);

    let newest = desk.pane().feed.to_newest;
    desk.feed(FeedAct::ToNewest);
    assert!(desk.pane().feed.to_newest > newest);
    assert!(desk.pane().feed.following);
    assert!(!desk.pane().feed.new_activity);
    assert_eq!(desk.read().last().unwrap(), "by the way");
}

#[test]
fn sending_takes_a_reader_to_the_newest_row() {
    let mut desk = at_the_desk();
    desk.talk(3);
    desk.scroll_to("question 1", 0);
    let newest = desk.pane().feed.to_newest;
    desk.say("one more thing");
    assert!(desk.pane().feed.following);
    assert!(desk.pane().feed.to_newest > newest);
    assert_eq!(desk.read().last().unwrap(), "> one more thing");
}

#[test]
fn a_chat_left_while_reading_back_opens_where_it_was_left() {
    let mut desk = at_the_desk();
    desk.talk(3);
    desk.scroll_to("question 2", -12);
    let left = desk.pane().feed.left_at.clone();
    assert_eq!(left.as_ref().map(|spot| spot.below), Some(-12));
    let chat = desk.chat.clone();
    desk.leave();
    desk.w.advance(4 * 60_000);
    desk.open(&chat);
    assert_eq!(desk.pane().feed.left_at, left);

    desk.leave();
    desk.w.advance(5 * 60_000);
    desk.open(&chat);
    assert_eq!(desk.pane().feed.left_at, None, "long after, the newest");
    assert!(desk.pane().feed.following);
}

#[test]
fn older_messages_on_a_device_that_is_away_are_not_the_start_of_the_chat() {
    let mut desk = far_away();
    desk.long_chat();
    let (a, b) = (desk.studio, desk.here);
    let mut desk = desk.quit_and_open();
    desk.w.cut(a, b);
    desk.w.advance(60_000);
    desk.feed(FeedAct::Reading {
        newest: false,
        at: None,
    });
    for _ in 0..50 {
        desk.feed(FeedAct::Older);
        if desk.pane().feed.older != Older::Idle {
            break;
        }
    }
    assert_eq!(desk.pane().feed.older, Older::Unreachable);
    desk.w.mend(a, b);
    desk.w.advance(60_000);
    let held = desk.read().len();
    desk.feed(FeedAct::Older);
    assert!(desk.read().len() > held, "it can be tried again");
}

// --- going back to something they said ----------------------------------------------------

#[test]
fn there_are_marks_for_three_messages_and_not_for_two() {
    let mut desk = at_the_desk();
    desk.talk(2);
    assert!(!desk.pane().ruler.shown);
    desk.talk(1);
    assert!(desk.pane().ruler.shown);
    assert_eq!(desk.pane().ruler.marks.len(), 3);
}

#[test]
fn a_mark_far_above_what_is_loaded_is_reached() {
    let mut desk = at_the_desk();
    desk.say("the first thing");
    desk.long_chat();
    let mut desk = desk.quit_and_open();
    let first = desk.pane().ruler.marks[0].clone();
    assert_eq!(first.row, None, "it is not loaded");
    desk.feed(FeedAct::Message(first.order));
    let row = desk.landed_on().expect("it lands");
    assert_eq!(row, desk.row("the first thing"));
    assert!(!desk.pane().feed.following);
}

#[test]
fn a_mark_whose_device_is_away_names_it_and_moves_nobody() {
    let mut desk = far_away();
    desk.say("the first thing");
    desk.long_chat();
    let (a, b) = (desk.studio, desk.here);
    let mut desk = desk.quit_and_open();
    desk.w.cut(a, b);
    desk.w.advance(60_000);
    let first = desk.pane().ruler.marks[0].order;
    desk.feed(FeedAct::Message(first));
    if let Some(not_read) = desk.pane().feed.not_read.clone() {
        assert_eq!(not_read, NotRead::Unreachable("studio".to_owned()));
        assert!(desk.pane().feed.following, "they were at the newest row");
        assert_eq!(desk.pane().feed.jump, None);
    } else {
        panic!("this device holds the whole chat");
    }
}

#[test]
fn going_back_is_first_to_the_question_being_answered_then_one_by_one() {
    let mut desk = at_the_desk();
    desk.talk(3);
    desk.scroll_to("answer 3", -40);
    for (asked, at) in [
        (FeedAct::PreviousMessage, "question 3"),
        (FeedAct::PreviousMessage, "question 2"),
        (FeedAct::PreviousMessage, "question 1"),
        (FeedAct::PreviousMessage, "question 1"),
        (FeedAct::NextMessage, "question 2"),
        (FeedAct::NextMessage, "question 3"),
    ] {
        desk.feed(asked);
        assert_eq!(desk.landed_on().unwrap(), desk.row(at), "{at}");
    }
    let newest = desk.pane().feed.to_newest;
    desk.feed(FeedAct::NextMessage);
    assert!(desk.pane().feed.to_newest > newest, "the end of its answer");
    assert!(desk.pane().feed.following);
}

#[test]
fn a_chat_with_nothing_said_has_no_message_to_go_to() {
    let desk = at_the_desk();
    assert_eq!(desk.pane().ruler.previous, Offer::Hidden);
    assert_eq!(desk.pane().ruler.next, Offer::Hidden);
}

#[test]
fn a_card_says_what_was_asked_and_how_the_answer_began() {
    let mut desk = at_the_desk();
    desk.talk(3);
    let second = desk.pane().ruler.marks[1].order;
    desk.feed(FeedAct::LookAt(second));
    let cards = &desk.pane().ruler.cards;
    let card = cards.iter().find(|card| card.order == second).unwrap();
    assert_eq!((&*card.text, &*card.answer), ("question 2", "answer 2"));
}

// --- folds ---------------------------------------------------------------------------------

#[test]
fn a_turn_folds_for_one_who_watched_it_end_and_not_for_one_reading_it() {
    for reading in [false, true] {
        let mut desk = at_the_desk();
        desk.say("go");
        desk.agent_does(&[text("working on it"), text("nearly"), text("more")]);
        if reading {
            desk.scroll_to("nearly", 0);
        }
        desk.agent_does(&[text("all done"), Step::TurnEnd]);
        let read = desk.read();
        let folded = !read.iter().any(|row| row == "nearly");
        assert_eq!(folded, !reading, "{read:?}");
    }
}

fn text(words: &str) -> Step {
    Step::Text {
        chunks: vec![words.to_owned()],
    }
}

// --- links and what is gone ----------------------------------------------------------------

#[test]
fn only_a_web_or_mail_link_opens() {
    let mut desk = at_the_desk();
    desk.app.effects();
    for link in [
        "amux://sign-in?code=1",
        "file:///etc/passwd",
        "javascript:1",
    ] {
        desk.feed(FeedAct::Link(link.to_owned()));
    }
    assert_eq!(desk.app.effects(), []);
    desk.feed(FeedAct::Link("HTTPS://example.com".to_owned()));
    assert_eq!(
        desk.app.effects(),
        [Effect::OpenUrl("HTTPS://example.com".to_owned())]
    );
}

#[test]
fn what_was_read_stays_up_when_its_agent_is_deleted() {
    let mut desk = far_away();
    desk.say("hello");
    desk.agent_says("hi");
    desk.studio.delete(&desk.agent);
    desk.w.settle();
    assert_eq!(desk.read(), ["> hello", "hi"]);
    assert_eq!(desk.pane().gone, Some(Gone::Deleted));
}
