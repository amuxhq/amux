//! Writing to an agent.

use app_core::composer::{ComposerAct, Notice};
use app_core::kit::{Effect, HostNews, Kind, Offer};
use app_core::message::{MessageAct, NotAttachedWhy};
use app_core::{Gone, Why};
use app_world::Step;
use ui_state::Waiting;

use crate::support::{at_the_desk, far_away, while_it_works};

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
    assert_eq!(desk.written(), "kept\n\ntyped");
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
    other.press_stale(app_desk::DeskIntent::CloseChat);
    desk.w.settle();
    let desk = desk.quit_and_open();
    assert_eq!(desk.written(), "new");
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
    assert_eq!(desk.written(), "first\n\nsecond");
    assert_eq!(desk.landing(), [""; 0]);
    let notice = desk.composer().notice.clone();
    assert!(matches!(notice, Some(Notice::NotSent(_))), "{notice:?}");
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
    assert_eq!(desk.written(), "then the docs\n\nalso");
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
    let send = other.screen().chat.as_ref().unwrap().composer.send.clone();
    other.press(&send);
    desk.w.settle();
    assert_eq!(desk.waiting(), ["from over there"]);
    let back = desk.queued().remove(0).withdraw;
    desk.app.press(&back);
    desk.w.settle();
    assert_eq!(desk.written(), "from over there");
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
fn a_long_paste_is_one_chip_with_all_its_words() {
    let mut desk = at_the_desk();
    let long = "a line\n".repeat(20);
    desk.write(MessageAct::AttachText {
        text: long,
        at: None,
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
    let mut desk = at_the_desk();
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
    assert_eq!(desk.name(), "login-timeout");
}

#[test]
fn what_is_heard_is_added_and_a_correction_replaces_only_that() {
    use app_core::kit::Hearing;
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

// --- an agent that went -----------------------------------------------------------------

#[test]
fn words_to_a_deleted_agent_stay_readable_and_go_nowhere() {
    let mut desk = at_the_desk();
    desk.type_words("half a thought");
    desk.studio.delete(&desk.agent);
    desk.w.settle();
    assert_eq!(desk.pane().gone, Some(Gone::Deleted));
    assert_eq!(desk.written(), "half a thought");
    assert_eq!(desk.composer().send, Offer::Disabled(Why::Gone(Gone::Deleted)));
    desk.act(ComposerAct::Send);
    desk.leave();
    desk.w.settle();
    assert!(desk.app.screen().chat.is_none());
}

#[test]
fn a_picture_for_an_agent_that_takes_none_is_refused() {
    let mut desk = at_the_desk();
    desk.write(MessageAct::Attach {
        files: vec![app_core::message::Picked {
            source: 9,
            name: "screen.png".to_owned(),
            mime: "image/png".to_owned(),
            size: 10,
        }],
        at: None,
    });
    let takes = desk.takes_images();
    let refused = matches!(
        &desk.composer().notice,
        Some(Notice::NotAttached(not)) if not.why == NotAttachedWhy::NoImages
    );
    assert_eq!(refused, !takes);
    assert_eq!(desk.words().is_blank(), !takes);
}

