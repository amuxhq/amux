//! Writing to an agent.

use app_core::composer::{ComposerAct, Dictation, Notice, SendOrStop};
use app_core::fleet::{AgentQuestion, FleetAct};
use app_core::kit::{Effect, FileBytes, FileId, Hearing, HostNews, Input, Kind, Offer, Words};
use app_core::message::{MessageAct, NotAttached, NotAttachedWhy, Picked};
use app_core::{Act, Gone, Page, RowKind, Why};
use app_desk::DeskIntent;
use app_world::{Step, World};
use serde_json::json;
use ui_state::{Composer as Mode, Waiting};
use wire::{
    AgentCapabilities, ByteKey, Catalogue, OfferedCommand, OfferedModel, OfferedSkill, SignIn,
    SignInState, Snapshot,
};

use crate::support::{Desk, at_the_desk, far_away, row, while_it_works};

/// A chat open with an agent that refuses a command it does not have, where
/// the others pass it on.
fn with_codex() -> Desk {
    let mut w = World::new(1);
    let studio = w.machine("studio");
    let agent = studio.agent_of("codex", "fix-login", "~");
    Desk::open_at(w, studio, studio, agent)
}

/// What most agents can do, for a test that takes something away.
fn able() -> AgentCapabilities {
    AgentCapabilities {
        resumable: true,
        sends_now: true,
        images: true,
        passes_unknown_commands: true,
        ..Default::default()
    }
}

impl Desk {
    fn agent_can(&mut self, capabilities: AgentCapabilities) {
        self.agent_stands(Snapshot {
            capabilities: Some(Box::new(capabilities)),
            ..Default::default()
        });
    }

    fn agent_stands(&mut self, stands: Snapshot) {
        self.studio.agent_stands(&self.agent, &stands);
        self.w.settle();
    }

    /// The agent has two models to choose from, which work two ways, and
    /// commands of its own.
    fn agent_offers_settings(&mut self) {
        let model = |value: &str| OfferedModel {
            value: value.to_owned(),
            display_name: value.to_owned(),
            efforts: vec!["low".to_owned(), "high".to_owned()],
            ..Default::default()
        };
        let command = |name: &str| OfferedCommand {
            name: name.to_owned(),
            ..Default::default()
        };
        let offers = Catalogue {
            models: vec![model("opus"), model("sonnet")],
            commands: ["clear", "compact", "cost", "init"].map(command).to_vec(),
            skills: vec![OfferedSkill {
                name: "review".to_owned(),
                ..Default::default()
            }],
            ..Default::default()
        };
        self.studio.agent_offers(&self.agent, &offers);
        self.studio
            .says(&self.agent, json!({ "type": "model", "model": "opus" }));
        self.w.settle();
    }
}

// --- keeping what was written -------------------------------------------------

#[test]
fn what_was_written_waits_in_its_own_chat_and_no_other() {
    let mut desk = at_the_desk();
    let other = desk.studio.agent("write-docs");
    let (here, there) = (desk.chat.clone(), desk.studio.chat(&other));
    desk.type_words("check the timeout");

    desk.chat = there.clone();
    desk.open(&there);
    assert_eq!(desk.written(), "");
    desk.chat = here.clone();
    desk.open(&here);
    assert_eq!(desk.written(), "check the timeout");
}

#[test]
fn what_was_written_is_there_after_quitting() {
    let mut desk = at_the_desk();
    desk.type_words("check the timeout");
    desk.w.advance(500);

    let mut desk = desk.quit_and_open();
    assert_eq!(desk.written(), "check the timeout");
    desk.type_words(" first");
    assert_eq!(desk.written(), "check the timeout first");
}

#[test]
fn quitting_keeps_the_last_words_first() {
    let mut desk = at_the_desk();
    desk.type_words("check the timeout");
    let save = desk.hold_request(Kind::UpdateDraft);
    desk.app.host(HostNews::Quitting);
    assert!(!desk.app.saved(), "it waits for them");
    desk.w.until_held(&save);
    desk.w.release(save);
    desk.w.settle();
    assert!(desk.app.saved());
    let desk = desk.quit_and_open();
    assert_eq!(desk.written(), "check the timeout");
}

#[test]
fn an_app_with_nothing_unsaved_quits_at_once() {
    let mut desk = at_the_desk();
    desk.app.host(HostNews::Quitting);
    assert!(desk.app.saved());
    // Words for an agent that is gone have nowhere to go, and hold nothing up.
    let mut desk = at_the_desk();
    desk.type_words("hello");
    desk.studio.delete(&desk.agent);
    desk.w.settle();
    desk.app.host(HostNews::Quitting);
    assert!(desk.app.saved());
}

#[test]
fn leaving_the_chat_keeps_what_was_written_at_once() {
    let mut desk = at_the_desk();
    desk.type_words("check the timeout");
    desk.leave();
    let desk = desk.quit_and_open();
    assert_eq!(desk.written(), "check the timeout");
}

#[test]
fn what_was_cleared_stays_cleared() {
    let mut desk = at_the_desk();
    desk.type_words("check the timeout");
    desk.w.advance(1_000);
    let field = desk.field();
    desk.app.write_over(&field, "");
    desk.leave();
    let desk = desk.quit_and_open();
    assert_eq!(desk.written(), "");
}

#[test]
fn words_typed_before_the_kept_draft_was_read_go_after_it() {
    let mut desk = at_the_desk();
    desk.type_words("kept");
    desk.leave();
    let mut desk = desk.quit();
    let read = desk.hold_reply(Kind::GetDraft);
    let chat = desk.chat.clone();
    desk.open(&chat);
    desk.type_words("typed");
    assert_eq!(desk.written(), "typed");
    desk.w.release(read);
    desk.w.settle();
    assert_eq!(desk.written(), "kept\ntyped");
}

#[test]
fn a_draft_this_device_could_not_store_is_stored_at_the_next_try() {
    let mut desk = at_the_desk();
    let save = desk.hold_request(Kind::UpdateDraft);
    desk.type_words("check the timeout");
    desk.w.advance(500);
    desk.w.lose(save);
    desk.w.settle();
    desk.w.advance(5_000);
    let desk = desk.quit_and_open();
    assert_eq!(desk.written(), "check the timeout");
}

#[test]
fn a_chat_that_only_read_a_draft_never_puts_an_older_copy_back() {
    let mut desk = at_the_desk();
    desk.type_words("old");
    desk.leave();
    let chat = desk.chat.clone();
    desk.open(&chat);
    // Another window on the same device reads it, and is left alone.
    let mut other = desk.another();
    let field = desk.field();
    desk.app.write_over(&field, "new");
    desk.w.advance(1_000);
    other.press_stale(app_desk::DeskIntent::OpenPage(app_core::Page::NewAgent));
    desk.w.settle();
    let desk = desk.quit_and_open();
    assert_eq!(desk.written(), "new");
}

#[test]
fn a_draft_this_device_could_not_store_says_so_until_it_is() {
    let mut desk = at_the_desk();
    let save = desk.hold_request(Kind::UpdateDraft);
    desk.type_words("check the timeout");
    desk.w.advance(500);
    assert!(!desk.composer().at_risk);
    desk.w.lose(save);
    desk.w.settle();
    assert!(desk.composer().at_risk);
    desk.w.advance(5_000);
    assert!(!desk.composer().at_risk);
}

#[test]
fn an_app_put_in_the_background_keeps_what_was_written_at_once() {
    let mut desk = at_the_desk();
    desk.type_words("check the timeout");
    desk.app.host(HostNews::Foreground(false));
    desk.w.settle();
    let desk = desk.quit_and_open();
    assert_eq!(desk.written(), "check the timeout");
}

#[test]
fn the_files_of_a_draft_are_where_they_stood_after_quitting() {
    let mut desk = at_the_desk();
    desk.type_words("see  and fix it");
    desk.pick("notes.txt", 5, Some(4));
    desk.file_is(Ok(b"hello"));
    desk.leave();
    let mut desk = desk.quit_and_open();
    assert_eq!(desk.written(), "see \u{fffc} and fix it");
    assert_eq!(desk.files(), ["notes.txt"]);
    desk.press_send();
    desk.w.settle();
    assert_eq!(desk.heard(), ["see \u{fffc} and fix it"]);
}

#[test]
fn a_draft_goes_with_its_agent() {
    let mut desk = at_the_desk();
    desk.type_words("half a thought");
    desk.leave();
    let left = |desk: &Desk| {
        let agent = desk.agent.agent.clone();
        desk.here.store(move |store| store.draft(&agent).unwrap())
    };
    assert!(left(&desk).is_some());
    desk.studio.delete(&desk.agent);
    desk.w.settle();
    assert_eq!(left(&desk), None);
}

/// Whether the list marks the agent as having something unsent.
fn marked(desk: &mut Desk) -> bool {
    desk.app.press_stale(DeskIntent::OpenPage(Page::Fleet));
    desk.w.settle();
    row(&desk.app, &desk.agent).row.card.draft
}

#[test]
fn the_list_marks_an_unsent_message_unless_its_chat_is_open() {
    let mut desk = at_the_desk();
    assert!(!marked(&mut desk));
    desk.type_words("check the timeout");
    assert!(!marked(&mut desk), "it is read in the chat");
    desk.leave();
    assert!(marked(&mut desk));
    // Long enough that the app has let the chat go.
    desk.w.advance(6 * 60_000);
    assert!(marked(&mut desk));

    let chat = desk.chat.clone();
    desk.open(&chat);
    assert!(!marked(&mut desk));
    desk.press_send();
    desk.leave();
    assert!(!marked(&mut desk));
}

#[test]
fn the_list_marks_what_was_left_unsent_before_quitting() {
    let mut desk = at_the_desk();
    desk.type_words("check the timeout");
    desk.leave();
    let mut desk = desk.quit();
    assert!(marked(&mut desk));
}

#[test]
fn the_list_hears_of_another_apps_drafts_as_the_person_comes_back() {
    let mut desk = at_the_desk();
    let mut other = desk.another();
    desk.leave();
    // The app let the chat go, so only the daemon knows of its draft.
    desk.w.advance(6 * 60_000);
    let field = desk.field();
    other.type_into(&field, "check the timeout");
    desk.w.advance(1_000);
    assert!(!marked(&mut desk));
    desk.app.host(HostNews::Active(false));
    desk.app.host(HostNews::Active(true));
    desk.w.settle();
    assert!(marked(&mut desk));
}

#[test]
fn a_delete_that_failed_leaves_the_draft() {
    let mut desk = at_the_desk();
    desk.type_words("half a thought");
    desk.w.advance(500);
    let profile = ByteKey(desk.chat.profile.clone());
    let settle = FleetAct::Settle(desk.agent.clone());
    desk.app.press_stale(Act::Fleet(profile, settle));
    desk.w.settle();
    let delete = desk.hold_request(Kind::DeleteAgent);
    let (profile, agent) = (ByteKey(desk.chat.profile.clone()), desk.agent.clone());
    let now = FleetAct::DeleteNow {
        agent: agent.clone(),
        discard: false,
    };
    desk.app
        .press_stale(Act::Fleet(profile.clone(), FleetAct::Delete(agent)));
    desk.w.settle();
    desk.app.press_stale(Act::Fleet(profile, now));
    desk.w.until_held(&delete);
    desk.w.lose(delete);
    desk.w.settle();
    let desk = desk.quit_and_open();
    assert_eq!(desk.written(), "half a thought");
}

// --- sending -------------------------------------------------------------------

#[test]
fn a_message_shows_at_once_and_is_answered_there() {
    let mut desk = at_the_desk();
    desk.type_words("hello");
    desk.press_send();
    assert_eq!(desk.landing(), ["hello"], "before anything has answered");
    assert_eq!(desk.written(), "");
    desk.w.settle();
    assert_eq!(desk.landing(), [""; 0]);
    assert_eq!(desk.read(), ["> hello"]);

    desk.agent_says("hi there");
    assert_eq!(desk.read(), ["> hello", "hi there"]);
    assert_eq!(desk.heard(), ["hello"]);
}

#[test]
fn nothing_but_spaces_is_not_a_message() {
    let mut desk = at_the_desk();
    assert_eq!(desk.composer().send, Offer::Disabled(Why::NothingWritten));
    desk.type_words("  \n ");
    assert_eq!(desk.composer().send, Offer::Disabled(Why::NothingWritten));
    desk.act(ComposerAct::Send);
    assert_eq!(desk.heard(), [""; 0]);
}

#[test]
fn a_second_press_of_send_sends_nothing() {
    let mut desk = at_the_desk();
    desk.type_words("hello");
    desk.press_send();
    desk.act(ComposerAct::Send);
    assert_eq!(desk.heard(), ["hello"]);
}

#[test]
fn nothing_goes_to_a_device_that_is_away_then_or_later() {
    let mut desk = far_away();
    desk.type_words("hello");
    let (a, b) = (desk.studio, desk.here);
    desk.w.cut(a, b);
    desk.w.advance(60_000);
    let send = desk.composer().send.clone();
    assert_eq!(send, Offer::Disabled(Why::NotCurrent(Waiting::Detached)));
    desk.act(ComposerAct::Send);
    assert_eq!(desk.written(), "hello");

    desk.w.mend(a, b);
    desk.w.advance(60_000);
    assert_eq!(desk.heard(), [""; 0]);
    assert_eq!(desk.written(), "hello");
    desk.press_send();
    desk.w.settle();
    assert_eq!(desk.heard(), ["hello"]);
}

#[test]
fn a_message_whose_answer_was_lost_is_found_when_it_arrived() {
    let mut desk = at_the_desk();
    let sent = desk.hold_reply(Kind::SendInput);
    desk.type_words("hello");
    desk.press_send();
    desk.w.until_held(&sent);
    desk.w.lose(sent);
    desk.w.settle();
    assert_eq!(desk.read(), ["> hello"]);
    assert_eq!(desk.landing(), [""; 0]);
    assert_eq!(desk.written(), "", "and it is not given back");
    assert_eq!(desk.heard(), ["hello"]);
}

#[test]
fn a_message_that_may_not_have_arrived_goes_again_only_when_asked() {
    let mut desk = at_the_desk();
    let sent = desk.hold_request(Kind::SendInput);
    desk.type_words("hello");
    desk.press_send();
    desk.w.until_held(&sent);
    desk.w.lose(sent);
    desk.w.advance(60_000);
    assert_eq!(desk.heard(), [""; 0]);
    let one = desk.underway().remove(0);
    assert_eq!(one.words(), "hello");

    desk.app.press(&one.resend);
    desk.w.settle();
    assert_eq!(desk.heard(), ["hello"]);
    assert_eq!(desk.landing(), [""; 0]);
}

#[test]
fn a_message_that_may_not_have_arrived_can_be_given_up() {
    let mut desk = at_the_desk();
    let sent = desk.hold_request(Kind::SendInput);
    desk.type_words("hello");
    desk.press_send();
    desk.w.until_held(&sent);
    desk.w.lose(sent);
    desk.w.settle();
    let one = desk.underway().remove(0);
    desk.app.press(&one.discard);
    desk.w.settle();
    assert_eq!(desk.landing(), [""; 0]);
    assert_eq!(desk.heard(), [""; 0]);
}

#[test]
fn words_to_an_agent_that_just_exited_come_back_ahead_of_new_ones() {
    let mut desk = at_the_desk();
    let sent = desk.hold_request(Kind::SendInput);
    desk.type_words("first");
    desk.press_send();
    desk.type_words("second");
    desk.agent_does(&[Step::Exit { code: 0 }]);
    desk.w.release(sent);
    desk.w.settle();
    assert_eq!(desk.written(), "first\nsecond");
    assert_eq!(desk.landing(), [""; 0]);
    let notice = desk.composer().notice.clone();
    assert!(matches!(notice, Some(Notice::NotSent(_))), "{notice:?}");
}

#[test]
fn a_message_that_could_not_leave_comes_back_with_its_file() {
    let mut desk = far_away();
    desk.type_words("see ");
    desk.pick("notes.txt", 5, None);
    desk.file_is(Ok(b"hello"));
    let sent = desk.hold_request(Kind::SendInput);
    desk.press_send();
    let (a, b) = (desk.studio, desk.here);
    desk.w.cut(a, b);
    desk.w.release(sent);
    desk.w.settle();
    assert_eq!(desk.written(), "see \u{fffc}");
    assert_eq!(desk.files(), ["notes.txt"]);
    assert_eq!(desk.landing(), [""; 0]);
    let notice = desk.composer().notice.clone();
    assert!(matches!(notice, Some(Notice::NotSent(_))), "{notice:?}");

    desk.w.mend(a, b);
    desk.w.advance(60_000);
    assert_eq!(desk.heard(), [""; 0], "and nothing goes by itself");
    desk.press_send();
    desk.w.settle();
    assert_eq!(desk.heard(), ["see \u{fffc}"]);
}

#[test]
fn a_message_refused_after_they_left_is_in_the_draft_later() {
    let mut desk = at_the_desk();
    let sent = desk.hold_request(Kind::SendInput);
    desk.type_words("hello");
    desk.press_send();
    desk.leave();
    desk.agent_does(&[Step::Exit { code: 0 }]);
    desk.w.release(sent);
    desk.w.settle();
    let desk = desk.quit_and_open();
    assert_eq!(desk.written(), "hello");
}

#[test]
fn a_second_press_of_resend_sends_nothing() {
    let mut desk = at_the_desk();
    let sent = desk.hold_request(Kind::SendInput);
    desk.type_words("hello");
    desk.press_send();
    desk.w.until_held(&sent);
    desk.w.lose(sent);
    desk.w.settle();
    let resend = desk.underway().remove(0).resend;
    desk.type_words("and this");
    desk.app.press(&resend);
    desk.w.settle();
    let Offer::Ready(again) = resend else {
        panic!("{resend:?}");
    };
    desk.app.press_stale(again);
    desk.w.settle();
    assert_eq!(desk.heard(), ["hello"]);
    assert_eq!(desk.written(), "and this");
}

#[test]
fn a_message_that_may_not_have_arrived_starts_an_agent_that_exited_since() {
    let mut desk = at_the_desk();
    let sent = desk.hold_request(Kind::SendInput);
    desk.type_words("hello");
    desk.press_send();
    desk.w.until_held(&sent);
    desk.w.lose(sent);
    desk.agent_does(&[Step::Exit { code: 0 }]);
    desk.type_words("and this");
    let one = desk.underway().remove(0);
    desk.app.press(&one.resend);
    desk.w.settle();
    assert_eq!(desk.heard(), ["hello"]);
    assert_eq!(desk.written(), "and this");
}

// --- the messages that wait ----------------------------------------------------

#[test]
fn a_message_to_a_working_agent_shows_as_waiting_from_the_moment_it_is_sent() {
    let mut desk = while_it_works();
    desk.type_words("then the docs");
    desk.press_send();
    let shown = [desk.waiting(), desk.landing()].concat();
    assert_eq!(shown, ["then the docs"]);
    desk.w.settle();
    assert_eq!(desk.waiting(), ["then the docs"]);
    assert_eq!(desk.heard(), ["start"]);

    desk.agent_says("done");
    assert_eq!(desk.waiting(), [""; 0]);
    assert_eq!(desk.heard(), ["start", "then the docs"]);
}

#[test]
fn a_waiting_message_taken_back_returns_once_the_agent_let_it_go() {
    let mut desk = while_it_works();
    desk.say("then the docs");
    desk.type_words("also");
    let back = desk.queued().remove(0).withdraw;
    let answer = desk.hold_reply(Kind::SendInput);
    desk.app.press(&back);
    desk.w.until_held(&answer);
    assert_eq!(desk.written(), "also");
    desk.w.release(answer);
    desk.w.settle();
    assert_eq!(desk.written(), "then the docs\nalso");
    assert_eq!(desk.waiting(), [""; 0]);
    desk.agent_says("done");
    assert_eq!(desk.heard(), ["start"]);
}

#[test]
fn a_message_taken_back_too_late_is_not_given_back() {
    let mut desk = while_it_works();
    desk.say("then the docs");
    let back = desk.queued().remove(0).withdraw;
    let request = desk.hold_request(Kind::SendInput);
    desk.app.press(&back);
    desk.w.until_held(&request);
    desk.agent_says("done");
    desk.w.release(request);
    desk.w.settle();
    assert_eq!(desk.heard(), ["start", "then the docs"]);
    assert_eq!(desk.written(), "");
    assert_eq!(desk.composer().notice, Some(Notice::NoLongerWaiting));
}

#[test]
fn what_another_device_sent_waits_here_and_can_be_taken_back_here() {
    let mut desk = while_it_works();
    let mut other = desk.another();
    other.type_into(&desk.field(), "from over there");
    let send = other.screen().chats[&desk.chat].composer.send.clone();
    other.press(&send);
    desk.w.settle();
    assert_eq!(desk.waiting(), ["from over there"]);
    let back = desk.queued().remove(0).withdraw;
    desk.app.press(&back);
    desk.w.settle();
    assert_eq!(desk.written(), "from over there");
}

#[test]
fn a_message_taken_back_after_they_left_is_in_the_draft_later() {
    let mut desk = while_it_works();
    desk.say("then the docs");
    let back = desk.queued().remove(0).withdraw;
    let answer = desk.hold_reply(Kind::SendInput);
    desk.app.press(&back);
    desk.w.until_held(&answer);
    desk.leave();
    desk.w.release(answer);
    desk.w.settle();
    let desk = desk.quit_and_open();
    assert_eq!(desk.written(), "then the docs");
}

#[test]
fn a_waiting_message_comes_back_with_its_file() {
    let mut desk = while_it_works();
    desk.type_words("see ");
    desk.pick("notes.txt", 5, None);
    desk.file_is(Ok(b"hello"));
    desk.press_send();
    desk.w.settle();
    let back = desk.queued().remove(0).withdraw;
    desk.app.press(&back);
    desk.w.settle();
    assert_eq!(desk.written(), "see \u{fffc}");
    assert_eq!(desk.files(), ["notes.txt"]);
}

#[test]
fn a_message_whose_taking_back_was_lost_goes_on_waiting() {
    let mut desk = while_it_works();
    desk.say("then the docs");
    let back = desk.queued().remove(0).withdraw;
    let request = desk.hold_request(Kind::SendInput);
    desk.app.press(&back);
    desk.w.until_held(&request);
    desk.w.lose(request);
    desk.w.settle();
    assert_eq!(desk.waiting(), ["then the docs"]);
    assert_eq!(desk.written(), "");
    assert_eq!(desk.composer().notice, Some(Notice::NotConfirmed));

    let back = desk.queued().remove(0).withdraw;
    desk.app.press(&back);
    desk.w.settle();
    assert_eq!(desk.waiting(), [""; 0]);
    assert_eq!(desk.written(), "then the docs");
}

#[test]
fn a_message_taken_back_though_the_answer_was_lost_is_given_back() {
    let mut desk = while_it_works();
    desk.say("then the docs");
    let back = desk.queued().remove(0).withdraw;
    let answer = desk.hold_reply(Kind::SendInput);
    desk.app.press(&back);
    desk.w.until_held(&answer);
    desk.w.lose(answer);
    desk.w.settle();
    assert_eq!(desk.waiting(), [""; 0]);
    assert_eq!(desk.written(), "then the docs");
    assert_eq!(desk.composer().notice, None);
    desk.agent_says("done");
    assert_eq!(desk.heard(), ["start"]);
}

#[test]
fn messages_waiting_at_a_device_that_is_away_are_read_and_not_acted_on() {
    let mut desk = far_away();
    desk.say("start");
    desk.say("then the docs");
    let back = desk.queued().remove(0).withdraw;
    let (a, b) = (desk.studio, desk.here);
    desk.w.cut(a, b);
    desk.w.advance(60_000);
    assert_eq!(desk.waiting(), ["then the docs"]);
    let waiting = desk.queued().remove(0);
    assert_eq!(
        (waiting.withdraw, waiting.send_now),
        (Offer::Hidden, Offer::Hidden)
    );
    let Offer::Ready(back) = back else {
        panic!("{back:?}");
    };
    desk.app.press_stale(back);
    desk.w.mend(a, b);
    desk.w.advance(60_000);
    assert_eq!(desk.waiting(), ["then the docs"]);
}

#[test]
fn a_waiting_message_sent_now_joins_the_turn_under_way() {
    let mut desk = while_it_works();
    desk.say("then the docs");
    desk.agent_can(AgentCapabilities {
        sends_now: false,
        ..able()
    });
    assert_eq!(desk.queued().remove(0).send_now, Offer::Hidden);
    desk.agent_can(able());
    let now = desk.queued().remove(0).send_now;
    desk.app.press(&now);
    desk.w.settle();
    assert_eq!(desk.heard(), ["start", "then the docs"]);
    assert_eq!(desk.waiting(), [""; 0]);
    let last = desk.pane().rows.last().unwrap().kind.clone();
    assert!(
        matches!(last, RowKind::Prompt { steered: true, .. }),
        "{last:?}"
    );
    assert!(matches!(desk.composer().stop, Offer::Ready(_)));
}

#[test]
fn a_message_sent_now_too_late_says_so_and_goes_once() {
    let mut desk = while_it_works();
    desk.agent_can(able());
    desk.say("then the docs");
    let now = desk.queued().remove(0).send_now;
    let request = desk.hold_request(Kind::SendInput);
    desk.app.press(&now);
    desk.w.until_held(&request);
    desk.agent_says("done");
    desk.w.release(request);
    desk.w.settle();
    assert_eq!(desk.composer().notice, Some(Notice::NoLongerWaiting));
    assert_eq!(desk.heard(), ["start", "then the docs"]);
    assert_eq!(desk.written(), "");
}

// --- stopped agents --------------------------------------------------------------

#[test]
fn a_message_to_an_exited_agent_starts_it_again_and_is_its_first() {
    let mut desk = at_the_desk();
    desk.agent_does(&[Step::Exit { code: 0 }]);
    desk.type_words("carry on");
    let started = desk.hold_reply(Kind::ResumeAgent);
    desk.press_send();
    desk.w.until_held(&started);
    assert_eq!(desk.written(), "carry on", "until that has worked");
    assert_eq!(desk.composer().send, Offer::Disabled(Why::Starting));
    desk.w.release(started);
    desk.w.settle();
    assert_eq!(desk.written(), "");
    assert_eq!(desk.heard(), ["carry on"]);
}

#[test]
fn an_agent_whose_start_was_never_confirmed_is_not_sent_the_words_twice() {
    let mut desk = at_the_desk();
    desk.agent_does(&[Step::Exit { code: 0 }]);
    desk.type_words("carry on");
    let started = desk.hold_reply(Kind::ResumeAgent);
    desk.press_send();
    desk.w.until_held(&started);
    desk.w.lose(started);
    desk.w.settle();
    assert_eq!(desk.heard(), ["carry on"]);
    assert_eq!(desk.written(), "");
    assert_eq!(desk.landing(), [""; 0]);
}

#[test]
fn an_exited_agent_starts_again_with_nothing_said() {
    let mut desk = at_the_desk();
    assert_eq!(desk.composer().restart, Offer::Hidden);
    desk.agent_does(&[Step::Exit { code: 0 }]);
    let restart = desk.composer().restart.clone();
    desk.app.press(&restart);
    desk.w.settle();
    assert_eq!(desk.composer().restart, Offer::Hidden);
    assert_eq!(desk.heard(), [""; 0]);
}

#[test]
fn an_agent_that_could_not_be_started_again_leaves_the_words() {
    let mut desk = at_the_desk();
    desk.agent_does(&[Step::Exit { code: 0 }]);
    desk.type_words("carry on");
    let start = desk.hold_request(Kind::ResumeAgent);
    desk.press_send();
    desk.w.until_held(&start);
    // Somebody else starts it first, so this one is refused.
    let mut other = desk.another();
    let restart = other.screen().chats[&desk.chat].composer.restart.clone();
    other.press(&restart);
    desk.w.settle();
    desk.w.release(start);
    desk.w.settle();
    assert_eq!(desk.written(), "carry on");
    assert_eq!(desk.landing(), [""; 0]);
    let notice = desk.composer().notice.clone();
    assert!(
        matches!(notice, Some(Notice::NotRestarted(_))),
        "{notice:?}"
    );
    assert_eq!(desk.heard(), [""; 0]);
    desk.press_send();
    desk.w.settle();
    assert_eq!(desk.heard(), ["carry on"]);
}

#[test]
fn a_message_resent_to_an_agent_that_did_not_start_comes_back() {
    let mut desk = at_the_desk();
    let sent = desk.hold_request(Kind::SendInput);
    desk.type_words("hello");
    desk.press_send();
    desk.w.until_held(&sent);
    desk.w.lose(sent);
    desk.agent_does(&[Step::Exit { code: 0 }]);
    let one = desk.underway().remove(0);
    let start = desk.hold_request(Kind::ResumeAgent);
    desk.app.press(&one.resend);
    desk.w.until_held(&start);
    let mut other = desk.another();
    let restart = other.screen().chats[&desk.chat].composer.restart.clone();
    other.press(&restart);
    desk.w.settle();
    desk.w.release(start);
    desk.w.settle();
    assert_eq!(desk.written(), "hello");
    assert_eq!(desk.landing(), [""; 0]);
}

#[test]
fn words_written_while_the_agent_starts_again_stay() {
    let mut desk = at_the_desk();
    desk.agent_does(&[Step::Exit { code: 0 }]);
    desk.type_words("carry on");
    let started = desk.hold_reply(Kind::ResumeAgent);
    desk.press_send();
    desk.w.until_held(&started);
    let field = desk.field();
    desk.app.write_over(&field, "and the docs");
    desk.w.release(started);
    desk.w.settle();
    assert_eq!(desk.heard(), ["carry on"]);
    assert_eq!(desk.written(), "and the docs");
}

#[test]
fn a_start_that_never_arrived_offers_its_message_again() {
    let mut desk = at_the_desk();
    desk.agent_does(&[Step::Exit { code: 0 }]);
    desk.type_words("carry on");
    let start = desk.hold_request(Kind::ResumeAgent);
    desk.press_send();
    desk.w.until_held(&start);
    desk.w.lose(start);
    desk.w.settle();
    assert_eq!(desk.landing(), ["carry on"]);
    assert_eq!(desk.heard(), [""; 0]);
    let one = desk.underway().remove(0);
    desk.app.press(&one.resend);
    desk.w.settle();
    assert_eq!(desk.heard(), ["carry on"]);
    assert_eq!(desk.landing(), [""; 0]);
}

#[test]
fn a_message_wakes_a_suspended_agent_which_never_reads_as_stopped() {
    let mut w = World::new(1);
    let studio = w.machine("studio");
    let mut desk = Desk::start(w, studio, studio);
    desk.say("hello");
    desk.agent_says("hi");
    desk.w.advance(24 * 60 * 60 * 1000);
    let rows = desk.studio.store(|store| store.agents().unwrap());
    let cause = rows[0].exit_cause;
    assert_eq!(cause, wire::ExitCause::Suspended as i32);

    assert_eq!(desk.composer().mode, Mode::Send);
    assert_eq!(desk.composer().restart, Offer::Hidden);
    desk.say("one more thing");
    assert_eq!(desk.heard(), ["hello", "one more thing"]);
}

#[test]
fn there_is_nowhere_to_write_to_an_agent_that_cannot_be_reopened() {
    let mut desk = at_the_desk();
    desk.agent_can(AgentCapabilities {
        resumable: false,
        ..able()
    });
    desk.agent_does(&[Step::Exit { code: 0 }]);
    assert_eq!(desk.composer().mode, Mode::Ended);
    assert_eq!(desk.composer().field, None);
    assert_eq!(desk.composer().send, Offer::Hidden);
    assert_eq!(desk.composer().restart, Offer::Hidden);
}

#[test]
fn an_agent_that_needs_signing_in_says_so_and_is_still_sent_to() {
    let mut desk = at_the_desk();
    let sign_in = |state: SignInState| Snapshot {
        capabilities: Some(Box::new(able())),
        sign_in: Some(SignIn {
            state: state as i32,
            ..Default::default()
        }),
        ..Default::default()
    };
    desk.agent_stands(sign_in(SignInState::SignedOut));
    assert!(desk.composer().sign_in.is_some());
    desk.say("try again");
    assert_eq!(desk.heard(), ["try again"]);
    desk.agent_stands(sign_in(SignInState::SignedIn));
    assert_eq!(desk.composer().sign_in, None);
}

#[test]
fn an_agent_that_reached_a_limit_says_until_when_and_is_still_sent_to() {
    let mut desk = while_it_works();
    let spent = wire::blocked_notice::Why::Usage(wire::UsageBlock {
        resets_at_ms: Some(1_000),
    });
    desk.agent_stands(Snapshot {
        capabilities: Some(Box::new(able())),
        status: Some(Box::new(wire::AgentStatus {
            notice: Some(Box::new(wire::Notice {
                of: Some(wire::notice::Of::Blocked(wire::BlockedNotice {
                    why: Some(spent),
                })),
            })),
            ..Default::default()
        })),
        ..Default::default()
    });
    desk.agent_says("the limit is reached");
    let limit = desk.composer().limit;
    assert_eq!(limit.and_then(|limit| limit.resets_at_ms), Some(1_000));
    desk.say("try again");
    assert_eq!(desk.heard(), ["start", "try again"]);
    assert_eq!(desk.composer().limit, None);
}

#[test]
fn an_agent_another_runs_is_not_written_to_and_can_be_stopped() {
    let mut desk = while_it_works();
    desk.studio.says(
        &desk.agent,
        json!({ "type": "sub_start", "child": "c1", "title": "look around" }),
    );
    desk.w.settle();
    let agents = desk.studio.agents();
    let child = agents.into_iter().find(|one| *one != desk.agent).unwrap();
    let stands = Snapshot {
        capabilities: Some(Box::new(AgentCapabilities {
            stops_job: true,
            ..able()
        })),
        jobs: Some(wire::BackgroundJobs {
            known: true,
            jobs: vec![wire::BackgroundJob {
                kind: wire::BackgroundKind::Subagent as i32,
                key: "c1".to_owned(),
                ..Default::default()
            }],
        }),
        ..Default::default()
    };
    desk.studio.stands_inside(&desk.agent, "c1", &stands);
    desk.chat = desk.here.chat(&child);
    let chat = desk.chat.clone();
    desk.open(&chat);
    assert_eq!(desk.composer().field, None);
    assert_eq!(desk.composer().send, Offer::Hidden);
    desk.write(MessageAct::Quote {
        words: "it times out".to_owned(),
        at: None,
    });
    assert!(desk.composer().blank);

    let stop = desk.composer().stop.clone();
    desk.app.press(&stop);
    let card = desk.app.screen().chats[&chat].card.as_ref();
    let question = card.and_then(|card| card.stopping.clone());
    desk.app.press(&question.expect("it asks first").stop);
    desk.w.settle();
    let asked = desk.studio.asked_of(&desk.agent);
    let stopped = wire::claude_input::Of::StopJob(wire::StopJob {
        key: "c1".to_owned(),
    });
    assert_eq!(asked, [stopped]);
}

// --- files ------------------------------------------------------------------------

#[test]
fn a_file_stays_at_its_place_among_the_words() {
    let mut desk = at_the_desk();
    desk.type_words("see  and fix it");
    let asked = desk.pick("notes.txt", 5, Some(4));
    assert_eq!(asked, [Effect::ReadFile { source: 1 }]);
    assert!(desk.composer().chips[0].attaching);
    assert_eq!(desk.composer().send, Offer::Disabled(Why::StillAttaching));
    desk.type_words(" today");
    desk.file_is(Ok(b"hello"));
    assert!(!desk.composer().chips[0].attaching);
    assert_eq!(desk.written(), "see \u{fffc} and fix it today");
    desk.press_send();
    desk.w.settle();
    assert_eq!(desk.heard(), ["see \u{fffc} and fix it today"]);
}

#[test]
fn a_file_too_large_is_refused_before_it_is_read() {
    let mut desk = at_the_desk();
    desk.type_words("see");
    let asked = desk.pick("film.mov", 65 * 1024 * 1024, None);
    assert_eq!(asked, []);
    assert_eq!(desk.written(), "see");
    let Some(Notice::NotAttached(not)) = &desk.composer().notice else {
        panic!("{:?}", desk.composer().notice);
    };
    assert_eq!(not.name, "film.mov");
    assert_eq!(not.why, NotAttachedWhy::TooLarge { limit_mb: 64 });
}

#[test]
fn a_file_found_too_large_as_it_is_read_is_refused_as_one() {
    let mut desk = at_the_desk();
    desk.type_words("see");
    desk.pick("film.mov", 0, None);
    desk.file_is(Ok(&vec![0; 64 * 1024 * 1024 + 1]));
    assert_eq!(desk.written(), "see");
    let Some(Notice::NotAttached(not)) = &desk.composer().notice else {
        panic!("{:?}", desk.composer().notice);
    };
    assert_eq!(not.why, NotAttachedWhy::TooLarge { limit_mb: 64 });
}

#[test]
fn a_file_that_could_not_be_read_leaves_the_words() {
    let mut desk = at_the_desk();
    desk.type_words("see");
    desk.pick("notes.txt", 5, None);
    desk.file_is(Err("permission denied"));
    assert_eq!(desk.written(), "see");
    assert!(desk.composer().chips.is_empty());
    let notice = desk.composer().notice.clone();
    assert!(matches!(notice, Some(Notice::NotAttached(_))), "{notice:?}");
}

#[test]
fn a_file_taken_out_comes_back_with_undo() {
    let mut desk = at_the_desk();
    desk.pick("notes.txt", 5, None);
    desk.file_is(Ok(b"hello"));
    let with = desk.words();
    let field = desk.field();
    desk.app.write_over(&field, "");
    assert!(desk.composer().chips.is_empty());
    desk.app.edit_field(&field, with);
    assert_eq!(desk.composer().chips.len(), 1);
    desk.press_send();
    desk.w.settle();
    assert_eq!(desk.heard(), ["\u{fffc}"]);
}

#[test]
fn a_chips_cross_takes_it_out_of_the_field_too_and_undo_puts_it_back() {
    let mut desk = at_the_desk();
    desk.type_words("see ");
    desk.pick("notes.txt", 5, None);
    desk.file_is(Ok(b"hello"));
    let field = desk.field();
    let with = desk.app.given(&field);
    let chip = desk.composer().chips[0].file;
    desk.write(MessageAct::TakeOut(chip));
    assert!(desk.composer().chips.is_empty());
    let without = desk.app.given(&field);
    assert_eq!(without.words.text, "see ");
    assert_ne!(without.rev, with.rev, "the field is told");
    desk.app.edit_field(&field, (*with.words).clone());
    assert_eq!(desk.composer().chips.len(), 1);
}

#[test]
fn a_long_paste_is_one_chip_with_all_its_words() {
    let mut desk = at_the_desk();
    let long = "a line\n".repeat(20);
    desk.write(MessageAct::AttachText {
        text: long,
        at: None,
        over: 0,
    });
    assert_eq!(desk.composer().chips.len(), 1);
    assert_eq!(desk.written(), "\u{fffc}");
    assert!(matches!(desk.composer().send, Offer::Ready(_)));
}

#[test]
fn a_file_being_attached_as_they_leave_is_in_the_draft_later() {
    let mut desk = at_the_desk();
    desk.type_words("see ");
    desk.pick("notes.txt", 5, None);
    desk.leave();
    desk.file_is(Ok(b"hello"));
    let desk = desk.quit_and_open();
    assert_eq!(desk.written(), "see \u{fffc}");
    assert_eq!(desk.composer().chips.len(), 1);
}

#[test]
fn a_message_pressed_while_a_file_is_attaching_goes_by_itself_with_it() {
    let mut desk = at_the_desk();
    desk.type_words("see ");
    desk.pick("notes.txt", 5, None);
    let send = desk.composer().send_once_attached.clone();
    desk.app.press(&send);
    desk.w.settle();
    assert_eq!(desk.heard(), [""; 0]);
    desk.file_is(Ok(b"hello"));
    assert_eq!(desk.heard(), ["see \u{fffc}"]);
}

#[test]
fn a_file_the_agent_could_not_be_given_leaves_the_words() {
    let mut desk = at_the_desk();
    desk.type_words("see ");
    desk.pick("notes.txt", 5, None);
    let put = desk.hold_request(Kind::PutBlob);
    desk.app.step(Input::FileRead {
        source: 1,
        read: Ok(FileBytes::of(b"hello".to_vec())),
    });
    desk.w.until_held(&put);
    desk.w.lose(put);
    desk.w.settle();
    assert_eq!(desk.written(), "see ");
    assert!(desk.composer().chips.is_empty());
    let notice = desk.composer().notice.clone();
    let Some(Notice::NotAttached(not)) = notice else {
        panic!("{notice:?}");
    };
    assert_eq!(not.name, "notes.txt");
}

#[test]
fn a_message_that_waits_for_a_file_does_not_go_without_it() {
    let mut desk = at_the_desk();
    desk.type_words("see ");
    desk.pick("notes.txt", 5, None);
    let send = desk.composer().send_once_attached.clone();
    desk.app.press(&send);
    assert_eq!(
        desk.composer().send_once_attached,
        Offer::Disabled(Why::StillAttaching)
    );
    desk.file_is(Err("permission denied"));
    assert_eq!(desk.heard(), [""; 0]);
    assert_eq!(desk.written(), "see ");
}

#[test]
fn a_message_that_waits_for_a_file_as_they_leave_stays_a_draft() {
    let mut desk = at_the_desk();
    desk.type_words("see ");
    desk.pick("notes.txt", 5, None);
    let send = desk.composer().send_once_attached.clone();
    desk.app.press(&send);
    desk.leave();
    desk.file_is(Ok(b"hello"));
    assert_eq!(desk.heard(), [""; 0]);
    let desk = desk.quit_and_open();
    assert_eq!(desk.written(), "see \u{fffc}");
}

#[test]
fn a_chip_that_is_no_file_of_this_message_is_not_in_it() {
    let mut desk = at_the_desk();
    let field = desk.field();
    let strange = Words::placed("see \u{fffc}", [FileId(9)]);
    desk.app.edit_field(&field, strange);
    assert_eq!(desk.written(), "see ");
}

#[test]
fn a_picture_for_an_agent_that_takes_none_is_refused_before_it_is_read() {
    let mut desk = at_the_desk();
    desk.agent_can(AgentCapabilities {
        images: false,
        ..able()
    });
    desk.type_words("see ");
    let asked = desk.pick_as("shot.png", "image/png", 5, None);
    assert_eq!(asked, []);
    assert_eq!(desk.written(), "see ");
    assert_eq!(desk.composer().notice, Some(no_images("shot.png")));
}

#[test]
fn a_paste_over_words_takes_their_place_only_if_it_is_taken() {
    let mut desk = at_the_desk();
    desk.type_words("see this now");
    let paste = |name: &str, size: u64| MessageAct::Attach {
        files: vec![Picked {
            source: 1,
            name: name.to_owned(),
            mime: "text/plain".to_owned(),
            size,
        }],
        at: Some(4),
        over: 4,
    };
    desk.write(paste("film.mov", 1 << 40));
    assert_eq!(desk.written(), "see this now");
    desk.write(paste("notes.txt", 5));
    assert_eq!(desk.written(), "see \u{fffc} now");
}

/// Files pasted over so many units from a place on.
fn paste_over(sources: &[u64], at: u32, over: u32) -> MessageAct {
    let picked = |source: &u64| Picked {
        source: *source,
        name: format!("{source}.txt"),
        mime: "text/plain".to_owned(),
        size: 5,
    };
    MessageAct::Attach {
        files: sources.iter().map(picked).collect(),
        at: Some(at),
        over,
    }
}

fn unread(source: u64) -> Input<DeskIntent> {
    Input::FileRead {
        source,
        read: Err("it is gone".to_owned()),
    }
}

#[test]
fn words_a_paste_took_the_place_of_come_back_if_it_cannot_be_read() {
    let mut desk = at_the_desk();
    desk.type_words("see this now");
    desk.write(paste_over(&[1], 4, 4));
    desk.type_words(", please");
    desk.app.step(unread(1));
    assert_eq!(desk.written(), "see this now, please");
    assert_eq!(desk.files(), [""; 0]);
}

#[test]
fn words_come_back_only_if_none_of_the_files_pasted_over_them_is_there() {
    let mut desk = at_the_desk();
    desk.type_words("see this now");
    desk.write(paste_over(&[1, 2], 4, 4));
    desk.app.step(unread(1));
    assert_eq!(desk.written(), "see \u{fffc} now");
    desk.app.step(unread(2));
    assert_eq!(desk.written(), "see this now");

    desk.write(paste_over(&[3, 4], 4, 4));
    let read = Ok(FileBytes::of(b"three".to_vec()));
    desk.app.step(Input::FileRead { source: 3, read });
    desk.w.settle();
    desk.app.step(unread(4));
    assert_eq!(desk.written(), "see \u{fffc} now");
    assert_eq!(desk.files(), ["3.txt"]);
}

#[test]
fn a_paste_over_a_paste_gives_back_what_the_first_took_the_place_of() {
    let mut desk = at_the_desk();
    desk.type_words("see this now");
    desk.write(paste_over(&[1], 4, 4));
    desk.write(paste_over(&[2], 0, 6));
    desk.app.step(unread(1));
    desk.app.step(unread(2));
    assert_eq!(desk.written(), "see this now");
}

#[test]
fn a_draft_left_before_what_was_pasted_is_read_has_the_words_it_was_pasted_over() {
    let mut desk = at_the_desk();
    desk.type_words("see this now");
    desk.write(paste_over(&[1], 4, 4));
    desk.leave();
    let desk = desk.quit_and_open();
    assert_eq!(desk.written(), "see this now");
}

#[test]
fn a_picture_with_another_name_is_refused_once_it_is_read() {
    let mut desk = at_the_desk();
    desk.agent_can(AgentCapabilities {
        images: false,
        ..able()
    });
    desk.type_words("see ");
    desk.pick("notes.txt", 5, None);
    desk.file_is(Ok(PNG));
    assert_eq!(desk.written(), "see ");
    assert_eq!(desk.composer().notice, Some(no_images("notes.txt")));
}

#[test]
fn a_picture_already_there_is_not_sent_to_an_agent_that_takes_none() {
    let mut desk = at_the_desk();
    desk.agent_can(able());
    desk.type_words("see ");
    desk.pick("shot.png", 5, None);
    desk.file_is(Ok(PNG));
    desk.agent_can(AgentCapabilities {
        images: false,
        ..able()
    });
    desk.press_send();
    desk.w.settle();
    assert_eq!(desk.heard(), [""; 0]);
    assert_eq!(desk.files(), ["shot.png"]);
    let notice = desk.composer().notice.clone();
    assert!(matches!(notice, Some(Notice::NotSent(_))), "{notice:?}");
}

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

fn no_images(name: &str) -> Notice {
    Notice::NotAttached(NotAttached {
        name: name.to_owned(),
        why: NotAttachedWhy::NoImages,
    })
}

// --- quoting, commands and dictation ------------------------------------------------

#[test]
fn a_quote_is_added_without_touching_what_is_written() {
    let mut desk = at_the_desk();
    desk.type_words("about this:");
    desk.write(MessageAct::Quote {
        words: "it times out".to_owned(),
        at: None,
    });
    let written = desk.written();
    assert!(written.starts_with("about this:"), "{written}");
    assert!(written.contains("> it times out"), "{written}");
}

#[test]
fn a_place_in_a_file_is_added_as_plain_words_a_space_apart() {
    let mut desk = at_the_desk();
    desk.type_words("look at");
    desk.write(MessageAct::Refer {
        reference: "src/setup.rs:120-134".to_owned(),
        at: None,
    });
    assert_eq!(desk.written(), "look at src/setup.rs:120-134 ");
    assert_eq!(desk.heard(), [""; 0]);
}

#[test]
fn a_command_the_agent_does_not_have_is_refused_here_and_the_words_stay() {
    let mut desk = with_codex();
    desk.say("/nonsense now");
    assert_eq!(desk.heard(), [""; 0]);
    assert_eq!(desk.written(), "/nonsense now");
    let notice = desk.composer().notice.clone();
    let Some(Notice::NoSuchCommand { command, .. }) = notice else {
        panic!("{notice:?}");
    };
    assert_eq!(command.trim_start_matches('/'), "nonsense");
}

#[test]
fn a_message_that_begins_with_a_path_is_words() {
    let mut desk = at_the_desk();
    desk.say("/etc/hosts is wrong");
    assert_eq!(desk.heard(), ["/etc/hosts is wrong"]);
}

#[test]
fn renaming_by_command_never_reaches_the_agent() {
    let mut desk = at_the_desk();
    desk.say("/rename login-timeout");
    assert_eq!(desk.heard(), [""; 0]);
    assert_eq!(desk.written(), "");
    assert_eq!(desk.studio.name_of(&desk.agent), "login-timeout");
}

#[test]
fn what_is_heard_is_added_and_a_correction_replaces_only_that() {
    let mut desk = at_the_desk();
    desk.type_words("please");
    let dictate = desk.composer().dictate.clone();
    desk.app.effects();
    desk.app.press(&dictate);
    assert_eq!(desk.app.effects(), [Effect::Listen]);
    for hearing in [
        Hearing::Started,
        Hearing::Heard("fix the test".to_owned()),
        Hearing::Heard("fix the tests".to_owned()),
    ] {
        desk.app.host(HostNews::Hearing(hearing));
    }
    assert_eq!(desk.written(), "please fix the tests");

    desk.type_words("!");
    assert_eq!(desk.app.effects(), [Effect::StopListening]);
    desk.app
        .host(HostNews::Hearing(Hearing::Heard("late".to_owned())));
    assert_eq!(desk.written(), "please fix the tests!");
}

#[test]
fn leaving_the_chat_or_the_app_stops_the_microphone() {
    for away in [true, false] {
        let mut desk = at_the_desk();
        let dictate = desk.composer().dictate.clone();
        desk.app.press(&dictate);
        desk.app.effects();
        if away {
            desk.leave();
        } else {
            desk.app.host(HostNews::Foreground(false));
        }
        assert_eq!(desk.app.effects(), [Effect::StopListening], "{away}");
    }
}

#[test]
fn an_ask_stops_the_microphone_and_keeps_what_was_heard() {
    let mut desk = while_it_works();
    let dictate = desk.composer().dictate.clone();
    desk.app.press(&dictate);
    let said = "look at the log first".to_owned();
    desk.app.host(HostNews::Hearing(Hearing::Heard(said)));
    desk.app.effects();
    desk.studio.agent_asks_the_unknown(&desk.agent, "one");
    desk.w.settle();
    assert_eq!(desk.app.effects(), [Effect::StopListening]);
    assert_eq!(desk.written(), "look at the log first");
    // The ask is gone, and what was said is still there to be sent.
    desk.studio.agent_stops_asking(&desk.agent, "one");
    desk.w.settle();
    assert_eq!(desk.written(), "look at the log first");
}

#[test]
fn the_commands_offered_are_filled_in_and_nothing_is_sent() {
    let mut desk = at_the_desk();
    desk.type_words("/ren");
    let offered = desk.composer().commands.clone();
    assert_eq!(offered.len(), 1);
    assert_eq!(offered[0].command.name, "rename");
    desk.app.press(&offered[0].pick);
    desk.w.settle();
    assert_eq!(desk.written(), "/rename ");
    assert_eq!(desk.heard(), [""; 0]);
}

#[test]
fn renaming_by_command_with_no_name_asks_for_one() {
    let mut desk = at_the_desk();
    desk.say("/rename");
    assert_eq!(desk.written(), "");
    let agents = desk.app.screen().pages.agents.as_ref().unwrap();
    assert!(matches!(
        agents.question,
        Some(AgentQuestion::Rename { .. })
    ));
}

#[test]
fn a_name_refused_by_command_leaves_the_words_and_the_name() {
    let mut desk = at_the_desk();
    desk.say("/rename Not A Name");
    assert_eq!(desk.studio.name_of(&desk.agent), "fix-login");
    assert_eq!(desk.written(), "/rename Not A Name");
    let notice = desk.composer().notice.clone();
    assert!(matches!(notice, Some(Notice::NotRenamed(_))), "{notice:?}");
}

#[test]
fn an_exited_agent_is_renamed_by_command_and_stays_exited() {
    let mut desk = at_the_desk();
    desk.agent_does(&[Step::Exit { code: 0 }]);
    desk.say("/rename login-timeout");
    assert_eq!(desk.studio.name_of(&desk.agent), "login-timeout");
    assert_eq!(desk.written(), "");
    assert_eq!(desk.composer().mode, Mode::Resume);
}

#[test]
fn words_written_while_a_command_runs_stay() {
    let mut desk = at_the_desk();
    let answer = desk.hold_reply(Kind::RenameAgent);
    desk.type_words("/rename login-timeout");
    desk.press_send();
    desk.w.until_held(&answer);
    let field = desk.field();
    desk.app.write_over(&field, "and the docs");
    desk.w.release(answer);
    desk.w.settle();
    assert_eq!(desk.studio.name_of(&desk.agent), "login-timeout");
    assert_eq!(desk.written(), "and the docs");
}

#[test]
fn a_model_asked_of_an_exited_agent_is_refused_and_never_its_first_words() {
    for (command, of) in [
        ("/model", app_core::ClientCommand::Model),
        ("/model sonnet", app_core::ClientCommand::Model),
        ("/effort high", app_core::ClientCommand::Effort),
    ] {
        let mut desk = at_the_desk();
        desk.agent_offers_settings();
        desk.agent_does(&[Step::Exit { code: 0 }]);
        desk.say(command);
        assert_eq!(desk.written(), command);
        assert_eq!(desk.composer().mode, Mode::Resume);
        assert_eq!(desk.composer().notice, Some(Notice::NotRunning(of)));
    }
}

#[test]
fn a_command_after_a_space_is_still_a_command() {
    let mut desk = at_the_desk();
    desk.say(" /rename login-timeout");
    assert_eq!(desk.heard(), [""; 0]);
    assert_eq!(desk.studio.name_of(&desk.agent), "login-timeout");
}

#[test]
fn words_that_come_back_while_dictating_stand_and_end_it() {
    let mut desk = while_it_works();
    desk.say("then the docs");
    let dictate = desk.composer().dictate.clone();
    desk.app.press(&dictate);
    desk.app
        .host(HostNews::Hearing(Hearing::Heard("fix".to_owned())));
    let back = desk.queued().remove(0).withdraw;
    desk.app.press(&back);
    desk.w.settle();
    desk.app
        .host(HostNews::Hearing(Hearing::Heard("fix it".to_owned())));
    assert_eq!(desk.written(), "then the docs\nfix");
    assert_eq!(desk.composer().dictation, Dictation::Off);
}

#[test]
fn sending_ends_dictation_and_a_late_word_is_dropped() {
    let mut desk = at_the_desk();
    let dictate = desk.composer().dictate.clone();
    desk.app.press(&dictate);
    desk.app
        .host(HostNews::Hearing(Hearing::Heard("fix the test".to_owned())));
    desk.app.effects();
    desk.press_send();
    assert_eq!(desk.app.effects(), [Effect::StopListening]);
    desk.app.host(HostNews::Hearing(Hearing::Heard(
        "fix the tests".to_owned(),
    )));
    desk.w.settle();
    assert_eq!(desk.heard(), ["fix the test"]);
    assert_eq!(desk.written(), "");
}

#[test]
fn a_microphone_that_is_refused_or_fails_leaves_the_words() {
    for (said, stands) in [
        (Hearing::Denied, Dictation::Denied),
        (Hearing::Unavailable, Dictation::Unavailable),
        (Hearing::Ended, Dictation::Off),
    ] {
        let mut desk = at_the_desk();
        desk.type_words("please");
        let dictate = desk.composer().dictate.clone();
        desk.app.press(&dictate);
        desk.app
            .host(HostNews::Hearing(Hearing::Heard("fix it".to_owned())));
        desk.app.host(HostNews::Hearing(said));
        assert_eq!(desk.composer().dictation, stands);
        assert_eq!(desk.written(), "please fix it");
        assert!(matches!(
            desk.composer().dictate,
            Offer::Ready(Act::Composer(_, ComposerAct::Dictate))
        ));
    }
}

#[test]
fn no_more_than_five_commands_are_offered() {
    let mut desk = at_the_desk();
    desk.agent_offers_settings();
    desk.type_words("/");
    assert_eq!(desk.composer().commands.len(), 5);
    let field = desk.field();
    desk.app.write_over(&field, "/com");
    let offered = desk.composer().commands.iter();
    let offered: Vec<_> = offered.map(|one| one.command.name.clone()).collect();
    assert_eq!(offered, ["compact"]);
}

#[test]
fn while_the_caret_is_away_from_the_end_no_command_is_offered_and_return_sends() {
    let mut desk = at_the_desk();
    desk.agent_offers_settings();
    desk.type_words("/com");
    let pick = desk.composer().commands[0].pick.clone();
    assert_eq!(desk.composer().keys.enter, pick);

    desk.act(ComposerAct::CaretAway(true));
    let composer = desk.composer();
    assert_eq!(composer.commands, []);
    assert_eq!(
        composer.keys.up,
        Offer::Hidden,
        "the arrows are the field's"
    );
    assert_eq!(composer.keys.enter, composer.send);

    desk.act(ComposerAct::CaretAway(false));
    assert_eq!(desk.composer().keys.enter, pick);
}

#[test]
fn a_skill_is_offered_after_a_dollar_anywhere_in_the_words() {
    let mut desk = with_codex();
    desk.agent_offers_settings();
    desk.type_words("now $rev");
    let offered = desk.composer().commands.clone();
    assert_eq!(offered[0].command.name, "review");
    desk.app.press(&offered[0].pick);
    desk.w.settle();
    assert_eq!(desk.written(), "now $review ");
    assert_eq!(desk.heard(), [""; 0]);
}

#[test]
fn a_setting_changed_by_command_never_reaches_the_agent_as_words() {
    use wire::claude_input::Of;
    let mut desk = at_the_desk();
    desk.agent_offers_settings();
    desk.say("/model sonnet");
    assert_eq!(desk.written(), "");
    desk.say("/effort high");
    assert_eq!(desk.written(), "");
    assert_eq!(desk.heard(), [""; 0]);
    let asked = desk.studio.asked_of(&desk.agent);
    let model = Of::Model(wire::SetModel {
        model: Some("sonnet".to_owned()),
    });
    assert_eq!(asked[0], model);
    assert!(matches!(asked[1], Of::Effort(_)), "{asked:?}");
}

#[test]
fn a_setting_whose_answer_was_lost_leaves_the_command() {
    let mut desk = at_the_desk();
    desk.agent_offers_settings();
    let request = desk.hold_request(Kind::SendInput);
    desk.type_words("/model sonnet");
    desk.press_send();
    desk.w.until_held(&request);
    assert_eq!(desk.composer().send, Offer::Disabled(Why::Working));
    desk.w.lose(request);
    desk.w.settle();
    assert_eq!(desk.written(), "/model sonnet");
    assert_eq!(desk.composer().notice, Some(Notice::NotConfirmed));
}

#[test]
fn a_model_the_agent_does_not_offer_is_refused_naming_those_it_does() {
    let mut desk = at_the_desk();
    desk.agent_offers_settings();
    desk.say("/model llama");
    assert_eq!(desk.written(), "/model llama");
    assert_eq!(desk.heard(), [""; 0]);
    let not = Notice::NoSuchValue {
        command: app_core::ClientCommand::Model,
        value: "llama".to_owned(),
        offered: vec!["opus".to_owned(), "sonnet".to_owned()],
    };
    assert_eq!(desk.composer().notice, Some(not));
}

#[test]
fn a_bare_model_command_is_taken_from_the_field_and_not_sent() {
    let mut desk = at_the_desk();
    desk.agent_offers_settings();
    desk.say("/model");
    assert_eq!(desk.written(), "");
    assert_eq!(desk.heard(), [""; 0]);
    assert_eq!(desk.composer().notice, None);
}

// --- stopping -------------------------------------------------------------------------

#[test]
fn stopping_ends_the_turn_and_leaves_the_words_and_the_agent() {
    let mut desk = while_it_works();
    desk.type_words("half a thought");
    let stop = desk.composer().stop.clone();
    desk.app.press(&stop);
    desk.w.settle();
    assert_eq!(desk.composer().stop, Offer::Hidden);
    assert_eq!(desk.written(), "half a thought");
    desk.press_send();
    desk.w.settle();
    assert_eq!(desk.heard(), ["start", "half a thought"]);
}

#[test]
fn one_button_stops_an_agent_at_work_until_there_is_something_to_send() {
    let mut desk = at_the_desk();
    let nothing = Offer::Disabled(Why::NothingWritten);
    assert_eq!(desk.composer().button, SendOrStop::Send(nothing));
    desk.say("start");
    let stop = desk.composer().stop.clone();
    assert!(stop.ready().is_some());
    assert_eq!(desk.composer().button, SendOrStop::Stop(stop));
    desk.type_words("and then");
    let composer = desk.composer();
    assert_eq!(composer.button, SendOrStop::Queue(composer.send.clone()));
}

#[test]
fn a_stop_whose_answer_was_lost_says_so() {
    let mut desk = while_it_works();
    let stop = desk.composer().stop.clone();
    let request = desk.hold_request(Kind::SendInput);
    desk.app.press(&stop);
    desk.w.until_held(&request);
    desk.w.lose(request);
    desk.w.settle();
    assert_eq!(desk.composer().notice, Some(Notice::NotConfirmed));
    assert!(matches!(desk.composer().stop, Offer::Ready(_)));
}

#[test]
fn the_last_message_is_written_again_only_where_nothing_is() {
    let mut desk = at_the_desk();
    assert_eq!(desk.composer().recall, Offer::Hidden);
    desk.say("hello");
    let recall = desk.composer().recall.clone();
    desk.type_words("new");
    assert_eq!(desk.composer().recall, Offer::Hidden);
    let Offer::Ready(again) = recall else {
        panic!("{recall:?}");
    };
    desk.app.press_stale(again.clone());
    assert_eq!(desk.written(), "new");
    let field = desk.field();
    desk.app.write_over(&field, "");
    desk.app.press_stale(again);
    assert_eq!(desk.written(), "hello");
}

// --- an agent that went -----------------------------------------------------------------

#[test]
fn words_to_a_deleted_agent_stay_readable_and_go_nowhere() {
    let mut desk = at_the_desk();
    desk.type_words("half a thought ");
    desk.pick("notes.txt", 5, None);
    desk.file_is(Ok(b"hello"));
    desk.studio.delete(&desk.agent);
    desk.w.settle();
    assert_eq!(desk.pane().gone, Some(Gone::Deleted));
    assert_eq!(desk.written(), "half a thought \u{fffc}");
    assert_eq!(desk.files(), ["notes.txt"]);
    assert_eq!(
        desk.composer().send,
        Offer::Disabled(Why::Gone(Gone::Deleted))
    );
    desk.act(ComposerAct::Send);
    desk.leave();
    desk.w.settle();
    assert!(desk.app.screen().chats.is_empty());
}
