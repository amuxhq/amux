//! Where the person's messages are in the whole chat: known before its
//! first row, moved with the rows they belong to, and read as previews from
//! the window.

use ui_state::{Connection, Msg, SessionState};
use wire::{Kind, Phase};

use crate::spec::harness::*;

const KIND: Kind = Kind::Claude;

fn marks(state: &SessionState) -> Option<Vec<u64>> {
    state.transcript().marks().map(<[u64]>::to_vec)
}

fn asked(order: u64) -> wire::Item {
    prompt(KIND, order, order, "asked", format!("p{order}").as_bytes())
}

/// A chat whose person's messages are at 3, 20 and 41, opened on its
/// newest two rows.
fn opened(cap: usize) -> SessionState {
    let mut state = SessionState::new(agent(KIND), cap);
    apply_checked(
        &mut state,
        ev_snapshot(snapshot(KIND, 1, Phase::Idle, &[], &[])),
    );
    let outcome = apply_checked(&mut state, ev_marks(&[3, 20, 41]));
    assert!(outcome.session, "a client hears of them before any row");
    assert_eq!(marks(&state), Some(vec![3, 20, 41]));
    assert!(state.transcript().is_empty());
    apply_checked(&mut state, ev_item(asked(41)));
    apply_checked(&mut state, ev_item(text(KIND, 42, 42, "answered")));
    apply_checked(&mut state, caught_up(42));
    state
}

#[test]
fn a_message_that_arrives_is_marked_once_wherever_the_reader_is() {
    let mut state = opened(3);
    apply_checked(&mut state, ev_item(asked(43)));
    apply_checked(&mut state, ev_item(text(KIND, 44, 44, "answered")));
    assert_eq!(marks(&state), Some(vec![3, 20, 41, 43]));
    let revised = wire::Item {
        revision: 45,
        ..asked(43)
    };
    apply_checked(&mut state, ev_item(revised));
    assert_eq!(marks(&state), Some(vec![3, 20, 41, 43]));

    // In history, what arrives is held apart and then let go of: its mark
    // is not.
    apply_checked(&mut state, Msg::Following(false));
    for order in 45..52 {
        apply_checked(&mut state, ev_item(asked(order)));
    }
    assert!(state.head_moved_on(), "more arrived than is held apart");
    assert_eq!(state.transcript().head(), Some(44));
    let all = [3, 20, 41, 43].into_iter().chain(45..52).collect();
    assert_eq!(marks(&state), Some(all));
}

/// A steer of a turn that ended while the copy serving the chat was away
/// comes only inside the turn's entry.
#[test]
fn a_message_inside_a_turns_entry_is_marked() {
    let mut state = opened(CAP);
    let shown = vec![
        of_turn(asked(43), 1),
        of_turn(text(KIND, 46, 46, "answered"), 1),
    ];
    let entry = ev_turn(&Record::done(1, 47, (43, 46), "k43", "k46"), shown);
    apply_block(&mut state, entry);
    assert_eq!(marks(&state), Some(vec![3, 20, 41, 43]));
}

/// A reset's rows are built apart while the old ones stay on screen, and so
/// are its marks: the two change together.
#[test]
fn marks_are_swapped_with_the_rows_at_a_reset() {
    let mut state = opened(CAP);
    apply_checked(&mut state, reset(2));
    apply_checked(&mut state, ev_marks(&[5, 9]));
    apply_checked(&mut state, ev_item(asked(9)));
    apply_checked(&mut state, ev_item(asked(10)));
    assert_eq!(marks(&state), Some(vec![3, 20, 41]));
    assert_eq!(state.transcript().head(), Some(42));
    apply_checked(&mut state, caught_up(10));
    assert_eq!(marks(&state), Some(vec![5, 9, 10]));
    assert_eq!(state.transcript().head(), Some(10));
}

/// A stream opened again says where the messages are now. Its tail may not
/// meet the window, and then replaces it, keeping what was just said.
#[test]
fn a_reopened_stream_says_where_the_messages_are_now() {
    for (first, meets) in [(43, true), (60, false)] {
        let mut state = opened(CAP);
        apply_checked(&mut state, Msg::Connection(Connection::Reconnecting));
        apply_checked(&mut state, Msg::Connection(Connection::Live));
        apply_checked(&mut state, Msg::Reloading);
        assert_eq!(marks(&state), Some(vec![3, 20, 41]), "kept meanwhile");
        apply_checked(&mut state, ev_marks(&[20, 41, first]));
        apply_checked(&mut state, ev_item(asked(first)));
        assert_eq!(state.reset_pending(), !meets);
        apply_checked(&mut state, ev_item(asked(first + 1)));
        apply_checked(&mut state, caught_up(first + 1));
        assert_eq!(marks(&state), Some(vec![20, 41, first, first + 1]));
        assert_eq!(state.transcript().head(), Some(first + 1));
    }
}

/// The chat's owner trims its oldest rows without telling a client that
/// has it open; the page that reaches the chat's new start does.
#[test]
fn the_page_that_reaches_the_start_lets_go_of_marks_below_it() {
    let mut state = opened(CAP);
    apply_checked(&mut state, Msg::Following(false));
    let page = |from: u64, to: u64| {
        (from..=to)
            .map(|order| text(KIND, order, 1, "older"))
            .collect()
    };
    let outcome = apply_page(&mut state, page(30, 40), false);
    assert_eq!(marks(&state), Some(vec![3, 20, 41]));
    assert!(!outcome.session);
    let outcome = apply_page(&mut state, page(10, 29), true);
    assert_eq!(marks(&state), Some(vec![20, 41]));
    assert!(outcome.session, "a client hears that one is gone");
}

#[test]
fn a_chat_never_told_has_no_marks_rather_than_a_few() {
    let mut state = SessionState::new(agent(KIND), CAP);
    apply_checked(&mut state, ev_item(asked(1)));
    apply_checked(&mut state, detached());
    assert_eq!(marks(&state), None);
}

#[test]
fn a_held_messages_preview_is_it_and_its_turns_answer() {
    let mut state = opened(CAP);
    let shown = vec![
        of_turn(asked(43), 1),
        of_turn(text(KIND, 46, 46, "All done."), 1),
    ];
    let entry = ev_turn(&Record::done(1, 47, (43, 46), "k43", "k46"), shown);
    apply_block(&mut state, entry);
    apply_block(&mut state, ev_turn(&Record::open(2, 48, 9_000), vec![]));
    apply_block(&mut state, ev_item(of_turn(asked(47), 2)));
    apply_block(
        &mut state,
        ev_item(of_turn(text(KIND, 48, 48, "On it."), 2)),
    );

    let preview = |order| state.transcript().message_preview(order);
    let done = preview(43).expect("held");
    assert_eq!(
        (done.text.as_str(), done.answer.as_str()),
        ("asked", "All done.")
    );
    let running = preview(47).expect("held");
    assert_eq!(running.answer, "", "nothing is its answer yet");
    assert_eq!(preview(20), None, "not loaded");
    assert_eq!(preview(48), None, "not the person's");
}
