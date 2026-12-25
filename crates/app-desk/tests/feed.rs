//! Reading what an agent said and did.

use app_core::feed::{FeedAct, NotRead, Spot};
use app_core::fleet::FleetAct;
use app_core::kit::{Effect, Kind, Offer, Older};
use app_core::{
    Act, AgentExit, AwayReason, ChatProblem, ComposerWait, Gone, RowKind, RowState, TurnLine,
};
use app_desk::{DeskCore, DeskIntent};
use app_world::Step;
use ui_format::{AttachmentView, ProsePart};
use wire::{BlobRef, ByteKey};

use crate::support::{
    Desk, at_a_long_chat, at_the_desk, far_away, far_away_after_a_long_chat, text, tool,
    while_it_works,
};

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
        let rows = self.pane().rows.iter();
        let drawn =
            rows.filter(|row| matches!(row.kind, RowKind::Prompt { .. } | RowKind::Prose { .. }));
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

    /// The line each finished turn has, oldest first.
    fn turns(&self) -> Vec<TurnLine> {
        let rows = self.pane().rows.iter();
        rows.filter_map(|row| match &row.kind {
            RowKind::TurnLine(line) => Some(line.clone()),
            _ => None,
        })
        .collect()
    }

    /// The file their message holds, as it is drawn.
    fn sent_file(&self) -> BlobRef {
        let rows = self.pane().rows.iter();
        let mut parts = rows.flat_map(|row| match &row.kind {
            RowKind::Prompt { text, .. } => &text[..],
            _ => &[],
        });
        let file = parts.find_map(|part| match part {
            ProsePart::Attachment(AttachmentView::File(file)) => Some(file.clone()),
            _ => None,
        });
        file.expect("a message holds a file")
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
    let mut desk = at_the_desk();
    desk.app = desk.w.relaunch(desk.app);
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
fn an_empty_chat_says_it_has_nothing_yet_once_it_has_caught_up() {
    let mut desk = at_the_desk();
    desk.app = desk.w.relaunch(desk.app);
    let opening = desk.hold_request(Kind::Session);
    let chat = desk.chat.clone();
    desk.open(&chat);
    assert!(!desk.pane().feed.nothing_yet, "not yet told");
    desk.w.release(opening);
    desk.w.settle();
    assert!(desk.pane().feed.nothing_yet);
    desk.say("hello");
    assert!(!desk.pane().feed.nothing_yet);
}

#[test]
fn sending_a_first_message_hides_nothing_yet_and_loading_while_underway() {
    let mut desk = at_the_desk();
    assert!(desk.pane().feed.nothing_yet);
    let sending = desk.hold_request(Kind::SendInput);
    desk.type_words("hello");
    let send = desk.composer().send.clone();
    desk.press(&send);
    assert!(
        !desk.pane().feed.nothing_yet,
        "optimistic prompt hides nothing_yet immediately"
    );
    assert!(
        !desk.pane().feed.loading,
        "optimistic prompt never shows loading interstitial"
    );
    desk.w.advance(1_000);
    assert!(!desk.pane().feed.loading);
    assert!(!desk.pane().feed.nothing_yet);
    desk.w.release(sending);
    desk.w.settle();
    assert!(!desk.pane().feed.nothing_yet);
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
    let wait = desk.composer().wait.clone();
    let host = Some("studio".to_owned());
    let away = AwayReason::Offline;
    assert_eq!(wait, Some(ComposerWait::HostAway { host, away }));

    desk.w.mend(a, b);
    desk.w.advance(60_000);
    assert_eq!(desk.read(), ["> hello", "one", "two"]);
    assert_eq!(desk.pane().feed.problem, None);
    assert_eq!(desk.composer().wait, None);
}

#[test]
fn a_chat_held_here_opens_at_once_while_its_device_is_away_and_says_so() {
    let mut desk = far_away();
    desk.talk(1);
    let mut desk = desk.quit();
    let (a, b) = (desk.studio, desk.here);
    desk.w.cut(a, b);
    desk.w.advance(60_000);
    let chat = desk.chat.clone();
    desk.open(&chat);
    assert_eq!(desk.read(), ["> question 1", "answer 1"]);
    let problem = desk.pane().feed.problem.clone();
    assert!(
        matches!(&problem, Some(ChatProblem::HostAway { host, .. }) if host.as_deref() == Some("studio")),
        "{problem:?}"
    );
}

#[test]
fn a_chat_opened_again_as_it_closes_goes_on_hearing_of_changes() {
    let mut desk = at_the_desk();
    let chat = desk.chat.clone();
    desk.app
        .press_stale(DeskIntent::OpenPage(app_core::Page::NewAgent));
    desk.app.press_stale(DeskIntent::OpenChat(chat));
    desk.agent_says("still here");
    assert_eq!(desk.read(), ["still here"]);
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
    let chunks = ["by ", "the ", "way"].map(str::to_owned).to_vec();
    desk.agent_does(&[Step::Text { chunks }, Step::TurnEnd]);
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
fn reading_on_within_a_message_leaves_the_screen_as_it_is() {
    let mut desk = at_the_desk();
    desk.talk(3);
    desk.scroll_to("question 1", 0);
    let before = desk.pane().clone();
    desk.scroll_to("answer 1", -12);
    assert!(*desk.pane() == before, "nothing on screen shows where");
    desk.scroll_to("question 2", 0);
    assert_ne!(desk.pane().ruler.at, before.ruler.at);
    assert!(*desk.pane() != before, "the ruler shows which message");
}

#[test]
fn a_chat_left_while_reading_back_opens_where_it_was_left() {
    let mut desk = at_the_desk();
    desk.talk(3);
    desk.scroll_to("question 2", -12);
    let left = desk.pane().feed.left_at.spot.clone();
    assert_eq!(left.as_ref().map(|spot| spot.below), Some(-12));
    let chat = desk.chat.clone();
    desk.leave();
    desk.w.advance(4 * 60_000);
    desk.open(&chat);
    assert_eq!(desk.pane().feed.left_at.spot, left);

    desk.leave();
    desk.w.advance(5 * 60_000);
    desk.open(&chat);
    assert_eq!(
        desk.pane().feed.left_at.spot,
        None,
        "long after, the newest"
    );
    assert!(desk.pane().feed.following);
}

#[test]
fn older_rows_come_above_until_the_start_of_the_chat() {
    let mut desk = at_a_long_chat();
    desk.scroll_to("question 60", 4);
    let mut held = desk.read();
    // The 70 exchanges above come in three pages.
    for _ in 0..3 {
        assert!(desk.pane().feed.has_older);
        desk.feed(FeedAct::Older);
        let read = desk.read();
        assert!(
            read.len() > held.len() && read.ends_with(&held),
            "nothing below moves"
        );
        held = read;
    }
    assert_eq!(held[0], "> the first thing");
    assert!(!desk.pane().feed.has_older);
    desk.feed(FeedAct::Older);
    assert_eq!(desk.read(), held, "there is nothing older");
    assert!(!desk.pane().feed.following);
}

#[test]
fn a_short_chat_has_nothing_older() {
    let mut desk = at_the_desk();
    desk.talk(2);
    assert!(!desk.pane().feed.has_older);
}

#[test]
fn older_messages_on_a_device_that_is_away_are_not_the_start_of_the_chat() {
    let mut desk = far_away_after_a_long_chat();
    let (a, b) = (desk.studio, desk.here);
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

// --- the agent at work ------------------------------------------------------------------

#[test]
fn the_newest_step_carries_the_mark_while_the_agent_goes_on() {
    let mut desk = while_it_works();
    assert_eq!(
        desk.pane().feed.live,
        None,
        "the person's message carries none"
    );
    desk.agent_does(&[tool()]);
    let live = desk.pane().feed.live.clone().expect("the step carries it");
    let newest = desk.pane().rows.last().expect("there are rows");
    assert_eq!(live.row, newest.id);
    assert!(!live.timed, "the step itself is over");
    desk.agent_does(&[text("done"), Step::TurnEnd]);
    assert_eq!(desk.pane().feed.live, None, "a finished turn has none");
}

#[test]
fn a_row_that_opened_an_agent_leads_to_its_chat() {
    let mut desk = while_it_works();
    let scout = desk.studio.calls_inside(&desk.agent, "scout");
    desk.w.settle();
    let feed = &desk.pane().feed;
    let [opened] = &feed.agents.agents[..] else {
        panic!("one agent was opened: {:?}", feed.agents.agents);
    };
    let [go] = &feed.go_to[..] else {
        panic!("one way to it: {:?}", feed.go_to);
    };
    assert_eq!((&go.agent, &opened.agent), (&scout, &scout));
    let (chat, go) = (desk.here.chat(&opened.agent), go.go.clone());
    desk.press(&go);
    assert_eq!(desk.app.screen().frame.chat.as_ref(), Some(&chat));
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
    let mut desk = at_a_long_chat();
    let first = desk.pane().ruler.marks[0].clone();
    assert_eq!(first.row, None, "it is not loaded");
    desk.feed(FeedAct::Message(first.order));
    let row = desk.landed_on().expect("it lands");
    assert_eq!(row, desk.row("the first thing"));
    assert!(!desk.pane().feed.following);
}

#[test]
fn a_mark_whose_device_is_away_names_it_and_moves_nobody() {
    let mut desk = far_away_after_a_long_chat();
    let (a, b) = (desk.studio, desk.here);
    desk.w.cut(a, b);
    desk.w.advance(60_000);
    let first = desk.pane().ruler.marks[0].order;
    desk.feed(FeedAct::Message(first));
    let not_read = desk.pane().feed.not_read.clone();
    assert_eq!(not_read, Some(NotRead::Unreachable("studio".to_owned())));
    assert!(desk.pane().feed.following, "they were at the newest row");
    assert_eq!(desk.pane().feed.jump, None);
}

#[test]
fn a_mark_is_given_up_once_they_go_elsewhere() {
    let mut desk = at_a_long_chat();
    let first = desk.pane().ruler.marks[0].order;
    let page = desk.hold_reply(Kind::ListEntries);
    desk.feed(FeedAct::Message(first));
    desk.feed(FeedAct::ToNewest);
    desk.w.release(page);
    desk.w.settle();
    assert_eq!(desk.pane().feed.jump, None);
    assert!(desk.pane().feed.following);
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
fn a_message_gone_to_is_the_one_being_read_wherever_the_list_can_put_it() {
    let mut desk = at_the_desk();
    desk.talk(4);
    // A short chat stays at its end, with the first question at the top.
    let shows = FeedAct::Shows {
        newest: true,
        at: Some(Spot {
            row: desk.row("question 1"),
            below: 10,
        }),
    };
    desk.feed(shows.clone());
    for (asked, at) in [
        (FeedAct::PreviousMessage, "question 3"),
        (FeedAct::PreviousMessage, "question 2"),
        (FeedAct::NextMessage, "question 3"),
        (FeedAct::NextMessage, "question 4"),
    ] {
        desk.feed(asked);
        assert_eq!(desk.landed_on().unwrap(), desk.row(at), "{at}");
        desk.feed(shows.clone());
        assert!(desk.pane().feed.following);
    }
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
        desk.agent_does(&[text("working on it"), text("nearly"), tool()]);
        if reading {
            desk.scroll_to("nearly", 0);
        }
        desk.agent_does(&[text("all done"), Step::TurnEnd]);
        let read = desk.read();
        let folded = !read.iter().any(|row| row == "nearly");
        assert_eq!(folded, !reading, "{read:?}");
    }
}

#[test]
fn a_turn_whose_device_is_away_stays_folded_says_so_and_can_be_tried_again() {
    let mut desk = far_away_after_a_long_chat();
    let (a, b) = (desk.studio, desk.here);
    let first = desk.pane().ruler.marks[0].order;
    desk.feed(FeedAct::Message(first));
    let turn = desk.turns()[0].clone();
    assert!(turn.work && !turn.open);
    desk.w.cut(a, b);
    desk.w.advance(60_000);
    desk.feed(FeedAct::Turn(turn.turn));
    let turn = desk.turns()[0].clone();
    assert!(turn.unreachable && !turn.open, "{turn:?}");
    desk.w.mend(a, b);
    desk.w.advance(60_000);
    desk.feed(FeedAct::Turn(turn.turn));
    let turn = desk.turns()[0].clone();
    assert!(turn.open && !turn.unreachable, "{turn:?}");
    assert!(desk.read().contains(&"having a look".to_owned()));
}

#[test]
fn opening_a_turn_line_while_following_stops_following() {
    let mut desk = at_the_desk();
    desk.say("go");
    desk.agent_does(&[
        text("working on it"),
        tool(),
        text("all done"),
        Step::TurnEnd,
    ]);
    assert!(desk.pane().feed.following);
    let turn = desk.turns()[0].turn;
    desk.feed(FeedAct::Turn(turn));
    assert!(desk.turns()[0].open);
    assert!(!desk.pane().feed.following, "what opened stays where it is");
}

#[test]
fn a_turn_closed_before_its_steps_came_stays_closed() {
    let mut desk = far_away_after_a_long_chat();
    let first = desk.pane().ruler.marks[0].order;
    desk.feed(FeedAct::Message(first));
    let turn = desk.turns()[0].turn;
    let steps = desk.hold_reply(Kind::ListItems);
    desk.feed(FeedAct::Turn(turn));
    assert!(desk.turns()[0].loading);
    desk.feed(FeedAct::Turn(turn));
    desk.w.release(steps);
    desk.w.settle();
    assert!(!desk.turns()[0].open);
    assert!(!desk.read().contains(&"having a look".to_owned()));
}

#[test]
fn a_turn_opened_stays_open_through_a_dropped_connection() {
    let mut desk = far_away();
    desk.say("go");
    desk.agent_does(&[
        text("working on it"),
        tool(),
        text("all done"),
        Step::TurnEnd,
    ]);
    let turn = desk.turns()[0].turn;
    desk.feed(FeedAct::Turn(turn));
    let (a, b) = (desk.studio, desk.here);
    desk.w.cut(a, b);
    desk.w.advance(60_000);
    desk.w.mend(a, b);
    desk.w.advance(60_000);
    assert!(desk.turns()[0].open);
    assert!(desk.read().contains(&"working on it".to_owned()));
}

// --- pictures and files ------------------------------------------------------------------

/// At a device whose chat holds a file that was sent from another, which
/// this one has not fetched.
fn a_file_sent_from_elsewhere() -> Desk {
    let mut desk = far_away();
    desk.pick("notes.txt", 5, None);
    desk.file_is(Ok(b"notes"));
    desk.say("read this");
    desk.app = desk.w.attach::<DeskCore>(desk.studio);
    let chat = desk.studio.chat(&desk.agent);
    desk.open(&chat);
    desk.chat = chat;
    desk.app.effects();
    desk
}

#[test]
fn a_file_pressed_while_it_is_on_its_way_opens_once_when_it_is_here() {
    let mut desk = a_file_sent_from_elsewhere();
    let file = desk.sent_file();
    let fetch = desk.hold_reply(Kind::GetBlob);
    desk.feed(FeedAct::Open(file.clone()));
    desk.app.effects();
    desk.w.release(fetch);
    desk.w.settle();
    assert_eq!(desk.app.effects(), [Effect::ShowFile(file)]);
}

#[test]
fn a_file_that_could_not_be_fetched_is_fetched_again_when_pressed() {
    let mut desk = a_file_sent_from_elsewhere();
    let file = desk.sent_file();
    let fetch = desk.hold_request(Kind::GetBlob);
    desk.feed(FeedAct::Open(file.clone()));
    desk.w.lose(fetch);
    desk.w.settle();
    assert_eq!(desk.app.effects(), []);
    desk.feed(FeedAct::Open(file.clone()));
    assert_eq!(desk.app.effects(), [Effect::ShowFile(file)]);
}

/// At a device whose chat holds a picture another sent, and then the same
/// one from an amux whose references say no width and height. `size` is how
/// many bytes that one says it has.
fn a_picture_of_no_known_size(file: &'static [u8], size: u64) -> Desk {
    let mut desk = far_away();
    desk.pick_as("shot.png", "image/png", file.len() as u64, None);
    desk.file_is(Ok(file));
    desk.say("look at this");
    desk.agent_says("nice");
    let picture = BlobRef {
        width: 0,
        height: 0,
        size,
        ..desk.pictures()[0].clone()
    };
    let attachment = wire::Attachment {
        of: Some(wire::attachment::Of::Image(picture)),
        ..Default::default()
    };
    desk.studio
        .say_with(&desk.agent, "\u{fffc} once more", vec![attachment]);
    desk.w.settle();
    desk.app = desk.w.attach::<DeskCore>(desk.studio);
    desk.chat = desk.studio.chat(&desk.agent);
    desk
}

/// The start of a picture 1280 by 800.
const PICTURE: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\x05\0\0\0\x03\x20";

impl Desk {
    /// The pictures its messages hold, as they are drawn.
    fn pictures(&self) -> Vec<BlobRef> {
        let rows = self.pane().rows.iter();
        let parts = rows.flat_map(|row| match &row.kind {
            RowKind::Prompt { text, .. } | RowKind::Prose { text, .. } => &text[..],
            _ => &[],
        });
        let pictures = parts.filter_map(|part| match part {
            ProsePart::Attachment(AttachmentView::Image(file)) => Some(file.clone()),
            _ => None,
        });
        pictures.collect()
    }

    fn sizes(&self) -> Vec<(u32, u32)> {
        let pictures = self.pictures().into_iter();
        pictures.map(|file| (file.width, file.height)).collect()
    }
}

#[test]
fn a_picture_sent_without_its_size_has_it_once_its_file_is_read() {
    let mut desk = a_picture_of_no_known_size(PICTURE, 24);
    let fetch = desk.hold_reply(Kind::GetBlob);
    let chat = desk.chat.clone();
    desk.open(&chat);
    assert_eq!(desk.sizes(), [(1280, 800), (0, 0)]);
    desk.w.release(fetch);
    desk.w.settle();
    assert_eq!(desk.sizes(), [(1280, 800); 2]);
    // It keeps it as the chat goes on.
    desk.agent_says("done");
    assert_eq!(desk.sizes(), [(1280, 800); 2]);
}

#[test]
fn a_picture_whose_file_does_not_say_its_size_is_read_once() {
    let mut desk = a_picture_of_no_known_size(b"\x89PNG\r\n\x1a\n", 8);
    let chat = desk.chat.clone();
    desk.open(&chat);
    assert_eq!(desk.sizes(), [(0, 0); 2]);
    let _again = desk.hold_request(Kind::GetBlob);
    desk.agent_says("done");
    assert_eq!(desk.sizes(), [(0, 0); 2]);
}

#[test]
fn a_picture_too_large_to_fetch_unasked_waits_to_be_opened() {
    let large = ui_format::THUMBNAIL_SIZE_LIMIT + 1;
    let mut desk = a_picture_of_no_known_size(PICTURE, large);
    let chat = desk.chat.clone();
    desk.open(&chat);
    assert_eq!(desk.sizes(), [(1280, 800), (0, 0)]);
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

#[test]
fn a_chat_of_an_agent_that_exited_stays_up_and_says_once_why_it_ended() {
    let why = "Claude exited: exit code 3";
    // Under a turn, the answer it broke off closes with why.
    let mut desk = at_the_desk();
    desk.say("hello");
    desk.agent_does(&[text("hi"), Step::Exit { code: 3 }]);
    assert_eq!(desk.read(), ["> hello", "hi"]);
    let closes = desk.pane().rows.iter().find_map(|row| row.closing.clone());
    assert_eq!(closes.map(|it| it.words).as_deref(), Some(why));
    let failed = |detail| Some(ChatProblem::Exited(AgentExit::Failed { detail }));
    assert_eq!(desk.pane().feed.problem, failed(None));
    assert!(matches!(desk.composer().restart, Offer::Ready(_)));

    // At rest no turn has it to say.
    let mut desk = at_the_desk();
    desk.say("hello");
    desk.agent_says("hi");
    desk.agent_does(&[Step::Exit { code: 3 }]);
    assert!(desk.pane().rows.iter().all(|row| row.closing.is_none()));
    assert_eq!(desk.pane().feed.problem, failed(Some(why.to_owned())));
}

#[test]
fn a_chat_whose_agent_was_settled_does_not_say_so() {
    let mut desk = at_the_desk();
    desk.say("hello");
    desk.agent_says("hi");
    let profile = ByteKey(desk.chat.profile.clone());
    let settle = FleetAct::Settle(desk.agent.clone());
    desk.app.press_stale(Act::Fleet(profile, settle));
    desk.w.settle();
    let chat = desk.chat.clone();
    desk.open(&chat);
    let card = desk.pane().agent.card.clone();
    assert_eq!(card.map(|card| card.state), Some(RowState::Settled));
    assert_eq!(desk.pane().feed.problem, None);
}

#[test]
fn a_chat_whose_device_was_unpaired_does_not_say_its_agent_was_deleted() {
    let mut desk = far_away();
    desk.say("hello");
    assert!(desk.pane().feed.activity.is_some());
    desk.here.unpair(desk.studio);
    desk.w.settle();
    let pane = desk.pane();
    assert_eq!(pane.gone, Some(Gone::Unlinked));
    assert_eq!((&pane.feed.problem, &pane.feed.activity), (&None, &None));
    assert_eq!(desk.composer().wait, None);
    assert_eq!(desk.read(), ["> hello"]);
}

#[test]
fn a_chat_left_open_goes_on_once_its_device_is_paired_again() {
    let mut desk = far_away();
    desk.say("hello");
    let (studio, here) = (desk.studio, desk.here);
    here.unpair(studio);
    desk.w.settle();
    desk.w.pair(studio, here);
    desk.w.advance(60_000);
    assert_eq!(desk.pane().gone, None);
    desk.agent_says("hi");
    desk.say("and again");
    assert_eq!(desk.read(), ["> hello", "hi", "> and again"]);
}

#[test]
fn what_was_being_written_is_there_once_its_device_is_paired_again() {
    let mut desk = far_away();
    desk.type_words("half a message");
    desk.w.advance(10_000);
    let (studio, here, chat) = (desk.studio, desk.here, desk.chat.clone());
    here.unpair(studio);
    desk.w.settle();
    desk.leave();
    desk.w.pair(studio, here);
    desk.w.advance(60_000);
    desk.open(&chat);
    assert_eq!(desk.written(), "half a message");
}

#[test]
fn a_rows_detail_opened_is_said_to_be_open_until_it_is_folded_again() {
    let mut desk = at_the_desk();
    desk.say("look into the crash");
    desk.agent_does(&[tool()]);
    let step = desk
        .pane()
        .rows
        .iter()
        .find(|row| matches!(row.kind, RowKind::ToolCall { .. }));
    let id = step.expect("the step is a row").id.clone();
    assert!(desk.pane().feed.expanded.is_empty());
    desk.feed(FeedAct::Detail(id.clone()));
    assert_eq!(desk.pane().feed.expanded, std::slice::from_ref(&id));
    desk.feed(FeedAct::Detail(id));
    assert!(desk.pane().feed.expanded.is_empty());
}
