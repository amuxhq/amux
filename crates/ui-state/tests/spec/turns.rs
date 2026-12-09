//! The outline: finished turns held by their record and what they draw,
//! the running turn as one entry from its first item to the head, a turn's
//! work read when the reader opens it, and the window counted and trimmed
//! in entries.

use ui_state::{ActivityKind, Connection, Entry, Msg, SessionState, Unread, Work};
use wire::{Kind, Phase, ToolState, TurnOutcome};

use crate::spec::harness::*;

/// The outline's entries, each as its turn's id or its item's key.
fn outline(state: &SessionState) -> Vec<String> {
    state
        .transcript()
        .entries()
        .map(|entry| match entry {
            Entry::Item(held) => held.item.key.clone(),
            Entry::Turn(turn) => format!("turn {}", turn.id()),
            Entry::Running { turn, .. } => format!("running {}", turn.id()),
        })
        .collect()
}

fn held_keys(state: &SessionState) -> Vec<String> {
    state.transcript().keys().cloned().collect()
}

/// Two finished turns (orders 1–4 and 5–8), then a running third whose
/// prompt and a running command are held: an outline opening's tail.
fn opened(kind: Kind, cap: usize) -> SessionState {
    let mut state = SessionState::new(agent(kind), cap);
    apply_block(
        &mut state,
        ev_snapshot(snapshot(kind, 1, Phase::Working, &[], &[])),
    );
    apply_block(
        &mut state,
        ev_turn(
            &Record::done(1, 2, (1, 4), "k1", "k3"),
            vec![
                of_turn(prompt(kind, 1, 1, "first", b"p1"), 1),
                of_turn(text(kind, 3, 1, "first answer"), 1),
            ],
        ),
    );
    apply_block(
        &mut state,
        ev_turn(
            &Record::done(2, 4, (5, 8), "k5", "k7"),
            vec![
                of_turn(prompt(kind, 5, 3, "second", b"p2"), 2),
                of_turn(text(kind, 7, 3, "second answer"), 2),
            ],
        ),
    );
    apply_block(&mut state, ev_turn(&Record::open(3, 5, 9_000), vec![]));
    apply_block(
        &mut state,
        ev_item(of_turn(prompt(kind, 9, 6, "third", b"p3"), 3)),
    );
    apply_block(
        &mut state,
        ev_item(of_turn(command(kind, 10, 7, ToolState::Running), 3)),
    );
    apply_block(&mut state, caught_up(7));
    state
}

#[test]
fn an_outline_opening_holds_folded_turns_and_the_running_turns_items() {
    for kind in KINDS {
        let state = opened(kind, CAP);
        let transcript = state.transcript();
        assert_eq!(outline(&state), ["turn 1", "turn 2", "running 3"]);
        assert_eq!(held_keys(&state), ["k1", "k3", "k5", "k7", "k9", "k10"]);
        assert_eq!(transcript.entries_len(), 4);
        assert_eq!(
            (transcript.oldest_held(), transcript.head()),
            (Some(1), Some(10))
        );
        assert!(!transcript.has_older(), "the outline reaches order one");
        // A folded turn holds what it draws, read from its top through its
        // opener.
        assert_eq!(transcript.work(1), Some(Work::Folded { through: 1 }));
        assert_eq!(transcript.work(2), Some(Work::Folded { through: 5 }));
        assert_eq!(
            transcript.work(3),
            Some(Work::Whole),
            "the running turn is held from its first item"
        );
        assert_eq!(transcript.running_gap(), None);
        assert_eq!(transcript.running_turn().map(|turn| turn.id()), Some(3));
        assert_eq!(transcript.finished_at(6).map(|turn| turn.id()), Some(2));
        assert_eq!(transcript.finished_at(9).map(|turn| turn.id()), None);
        assert!(transcript.turn_ended(3), "an item of a finished turn");
        assert!(!transcript.turn_ended(10), "a step of the running turn");
    }
}

#[test]
fn a_turn_end_folds_the_running_turn() {
    for kind in KINDS {
        let mut state = opened(kind, CAP);
        apply_block(
            &mut state,
            ev_item(of_turn(command(kind, 10, 8, ToolState::Succeeded), 3)),
        );
        apply_block(
            &mut state,
            ev_item(of_turn(text(kind, 11, 9, "third answer"), 3)),
        );
        let mut end = Record::done(3, 11, (9, 11), "k9", "k11");
        end.started = 9_000;
        let outcome = apply_block(
            &mut state,
            ev_turn(
                &end,
                vec![
                    of_turn(prompt(kind, 9, 6, "third", b"p3"), 3),
                    of_turn(text(kind, 11, 9, "third answer"), 3),
                ],
            ),
        );
        assert_eq!(outline(&state), ["turn 1", "turn 2", "turn 3"]);
        assert_eq!(outcome.turns, [3]);
        // Every row of the turn may read differently now that it ended.
        assert_eq!(outcome.changed, ["k9", "k10", "k11"]);
        assert_eq!(state.transcript().work(3), Some(Work::Whole));
        assert!(state.transcript().running_turn().is_none());
        assert!(state.transcript().turn_ended(10));

        // The record again, as a catch-up resends it, changes nothing.
        let again = apply_block(&mut state, ev_turn(&end, vec![]));
        assert!(
            again.changed.is_empty() && again.turns.is_empty(),
            "{again:?}"
        );
    }
}

#[test]
fn opening_a_turn_fills_it_page_by_page() {
    for kind in KINDS {
        let mut state = opened(kind, CAP);
        let outcome = apply_turn_items(
            &mut state,
            1,
            vec![
                of_turn(prompt(kind, 1, 1, "first", b"p1"), 1),
                of_turn(read(kind, 2, 1), 1),
            ],
            false,
        );
        assert_eq!(outcome.changed, ["k2"]);
        assert_eq!(outcome.turns, [1]);
        assert_eq!(
            state.transcript().work(1),
            Some(Work::Folded { through: 3 })
        );
        apply_turn_items(
            &mut state,
            1,
            vec![
                of_turn(text(kind, 3, 1, "first answer"), 1),
                of_turn(read(kind, 4, 1), 1),
                // Nothing outside the turn's orders lands from its page.
                of_turn(text(kind, 5, 9, "not this turn's"), 2),
            ],
            true,
        );
        assert_eq!(state.transcript().work(1), Some(Work::Whole));
        assert_eq!(state.transcript().get("k5").unwrap().item.text, "second");
        assert_eq!(outline(&state), ["turn 1", "turn 2", "running 3"]);

        // With the owner out of reach a turn reads unreachable until the
        // reader closes it, and a page for a turn not held is dropped.
        let epoch = state.epoch();
        let outcome = apply_block(
            &mut state,
            Msg::TurnUnread {
                turn: 2,
                epoch,
                why: Unread::Unreachable,
            },
        );
        assert_eq!(outcome.turns, [2]);
        assert_eq!(
            state.transcript().turn(2).unwrap().unread,
            Some(Unread::Unreachable)
        );
        apply_block(&mut state, Msg::TurnClosed { turn: 2 });
        assert_eq!(state.transcript().turn(2).unwrap().unread, None);
        // Any other failure reads as such, and closing clears it as well.
        apply_block(
            &mut state,
            Msg::TurnUnread {
                turn: 2,
                epoch,
                why: Unread::Failed,
            },
        );
        assert_eq!(
            state.transcript().turn(2).unwrap().unread,
            Some(Unread::Failed)
        );
        apply_block(&mut state, Msg::TurnClosed { turn: 2 });
        assert_eq!(state.transcript().turn(2).unwrap().unread, None);
        let outcome = apply_turn_items(&mut state, 7, vec![of_turn(read(kind, 2, 1), 7)], true);
        assert!(outcome.changed.is_empty() && outcome.turns.is_empty());
    }
}

/// Which turns are open is the reader's to know, and a reader who leaves
/// the chat takes that with them: the work read for the turns they opened
/// is held for no one, so it goes, each turn back to what it draws folded.
#[test]
fn leaving_the_chat_lets_go_of_the_work_its_reader_opened() {
    for kind in KINDS {
        let mut state = opened(kind, CAP);
        let before = held_keys(&state);
        apply_turn_items(
            &mut state,
            1,
            vec![
                of_turn(prompt(kind, 1, 1, "first", b"p1"), 1),
                of_turn(read(kind, 2, 1), 1),
                of_turn(text(kind, 3, 1, "first answer"), 1),
                of_turn(read(kind, 4, 1), 1),
            ],
            true,
        );
        assert_eq!(state.transcript().work(1), Some(Work::Whole));
        // Closed with the reader still there, it keeps its work: opening
        // it again is instant.
        apply_block(&mut state, Msg::TurnClosed { turn: 1 });
        assert_eq!(state.transcript().work(1), Some(Work::Whole));

        let outcome = apply_block(&mut state, Msg::Left);
        assert!(outcome.turns.contains(&1), "{:?}", outcome.turns);
        assert_eq!(held_keys(&state), before);
        assert_ne!(state.transcript().work(1), Some(Work::Whole));
        assert_eq!(outline(&state), ["turn 1", "turn 2", "running 3"]);
        // A chat nobody opened anything in loses nothing.
        apply_block(&mut state, Msg::Left);
        assert_eq!(held_keys(&state), before);
    }
}

#[test]
fn a_page_older_extends_the_outline_at_its_low_edge() {
    for kind in KINDS {
        let mut state = SessionState::new(agent(kind), CAP);
        apply_block(
            &mut state,
            ev_snapshot(snapshot(kind, 1, Phase::Idle, &[], &[])),
        );
        apply_block(
            &mut state,
            ev_turn(
                &Record::done(2, 4, (5, 8), "k5", "k7"),
                vec![
                    of_turn(prompt(kind, 5, 3, "second", b"p2"), 2),
                    of_turn(text(kind, 7, 3, "second answer"), 2),
                ],
            ),
        );
        apply_block(&mut state, ev_item(text(kind, 9, 5, "a loose note")));
        apply_block(&mut state, caught_up(5));
        assert!(state.transcript().has_older());
        assert_eq!(state.oldest_entry(), Some(5));

        // Newest first, wholly below the oldest entry held, and nothing
        // above the head lands from a page.
        let outcome = apply_entries(
            &mut state,
            vec![
                turn_entry(
                    &Record::done(1, 2, (2, 4), "k2", "k3"),
                    vec![
                        of_turn(prompt(kind, 2, 1, "first", b"p1"), 1),
                        of_turn(text(kind, 3, 1, "first answer"), 1),
                    ],
                ),
                item_entry(text(kind, 1, 1, "before any turn")),
                item_entry(text(kind, 10, 1, "above the head")),
            ],
            true,
        );
        assert_eq!(outline(&state), ["k1", "turn 1", "turn 2", "k9"]);
        assert_eq!(outcome.turns, [1]);
        assert_eq!(outcome.changed, ["k2", "k3", "k1"]);
        assert!(!state.transcript().has_older());
    }
}

#[test]
fn the_window_cap_trims_whole_entries() {
    for kind in KINDS {
        // Four entries under a cap of three: the oldest turn goes with
        // every item of it held.
        let state = opened(kind, 3);
        assert_eq!(outline(&state), ["turn 2", "running 3"]);
        assert_eq!(held_keys(&state), ["k5", "k7", "k9", "k10"]);
        assert!(state.transcript().turn(1).is_none());
        assert!(state.transcript().has_older());
        assert_eq!(state.page_room(), Some(0));

        // A running turn longer than the cap loses its oldest work while it
        // runs, keeping its first item; its end covers every order of it
        // again, as one entry.
        let mut state = SessionState::new(agent(kind), 2);
        apply_block(
            &mut state,
            ev_snapshot(snapshot(kind, 1, Phase::Working, &[], &[])),
        );
        apply_block(&mut state, ev_turn(&Record::open(1, 1, 1_000), vec![]));
        apply_block(
            &mut state,
            ev_item(of_turn(prompt(kind, 1, 2, "go", b"p1"), 1)),
        );
        for order in 2..=5 {
            apply_block(
                &mut state,
                ev_item(of_turn(read(kind, order, order + 1), 1)),
            );
        }
        apply_block(&mut state, ev_item(of_turn(text(kind, 6, 7, "done"), 1)));
        assert_eq!(held_keys(&state), ["k1", "k6"]);
        assert_eq!(state.transcript().running_gap(), Some(2..=5));
        apply_block(
            &mut state,
            ev_turn(
                &Record::done(1, 9, (1, 6), "k1", "k6"),
                vec![
                    of_turn(prompt(kind, 1, 2, "go", b"p1"), 1),
                    of_turn(text(kind, 6, 7, "done"), 1),
                ],
            ),
        );
        assert_eq!(outline(&state), ["turn 1"]);
        assert_eq!(held_keys(&state), ["k1", "k6"]);
        assert_eq!(
            state.transcript().work(1),
            Some(Work::Folded { through: 1 })
        );
    }
}

/// Closing the running turn's earlier work while the window holds fewer of
/// its items than an opening's tail (the cap trimmed it, as a page's byte
/// budget may) lets go of nothing more: the gap stays as it was.
#[test]
fn closing_earlier_work_short_of_a_tail_keeps_what_is_held() {
    for kind in KINDS {
        let mut state = SessionState::new(agent(kind), 2);
        apply_block(
            &mut state,
            ev_snapshot(snapshot(kind, 1, Phase::Working, &[], &[])),
        );
        apply_block(&mut state, ev_turn(&Record::open(1, 1, 1_000), vec![]));
        apply_block(
            &mut state,
            ev_item(of_turn(prompt(kind, 1, 2, "go", b"p1"), 1)),
        );
        for order in 2..=5 {
            apply_block(
                &mut state,
                ev_item(of_turn(read(kind, order, order + 1), 1)),
            );
        }
        apply_block(&mut state, ev_item(of_turn(text(kind, 6, 7, "done"), 1)));
        assert_eq!(state.transcript().running_gap(), Some(2..=5));
        apply_block(&mut state, Msg::TurnClosed { turn: 1 });
        assert_eq!(held_keys(&state), ["k1", "k6"]);
        assert_eq!(state.transcript().running_gap(), Some(2..=5));
        assert_eq!(state.transcript().check(), Ok(()));
    }
}

/// A re-tail after a reconnect brings the running turn as an opening does:
/// its record with its prompt, then its newest items. Whether they meet the
/// window or lie past a gap, the work held below them is let go but for the
/// prompt: the tail does not bring it again, and it may have changed
/// meanwhile. The window then holds what a chat opening now would.
#[test]
fn a_re_tail_of_the_running_turn_keeps_it_one_unit() {
    for kind in KINDS {
        for (from, gap) in [(20, Some(10..=19)), (40, Some(10..=39))] {
            let mut state = opened(kind, CAP);
            for order in 11..=30 {
                apply_block(
                    &mut state,
                    ev_item(of_turn(text(kind, order, 10 + order, "more"), 3)),
                );
            }
            apply_block(&mut state, Msg::Connection(Connection::Reconnecting));
            let mut record = Record::open(3, 100, 9_000);
            record.orders = Some((9, from + 23));
            record.opened_by = vec!["k9"];
            apply_block(
                &mut state,
                ev_turn(
                    &record,
                    vec![of_turn(prompt(kind, 9, 6, "third", b"p3"), 3)],
                ),
            );
            for order in from..from + 24 {
                apply_block(
                    &mut state,
                    ev_item(of_turn(text(kind, order, 200 + order, "newer"), 3)),
                );
            }
            apply_block(&mut state, caught_up(300));
            let transcript = state.transcript();
            assert_eq!(transcript.check(), Ok(()));
            assert_eq!(transcript.running_gap(), gap, "re-tailed from {from}");
            assert_eq!(outline(&state), ["turn 1", "turn 2", "running 3"]);
            assert!(transcript.get("k9").is_some(), "the prompt stays");
        }
    }
}

/// A step that was running when the stream dropped and ended while it was
/// down, by then below the turn's newest items: the re-tail does not bring
/// it, so the window lets it go rather than draw it running for good. It
/// is earlier work now, read from its owner when the reader opens it.
#[test]
fn a_step_that_ended_while_the_stream_was_down_is_not_left_running() {
    for kind in KINDS {
        let mut state = opened(kind, CAP);
        for order in 11..=30 {
            apply_block(
                &mut state,
                ev_item(of_turn(text(kind, order, 10 + order, "more"), 3)),
            );
        }
        assert!(state.transcript().get("k10").is_some(), "held, running");
        apply_block(&mut state, Msg::Connection(Connection::Reconnecting));
        let mut record = Record::open(3, 100, 9_000);
        record.orders = Some((9, 43));
        record.opened_by = vec!["k9"];
        apply_block(
            &mut state,
            ev_turn(
                &record,
                vec![of_turn(prompt(kind, 9, 6, "third", b"p3"), 3)],
            ),
        );
        for order in 20..44 {
            apply_block(
                &mut state,
                ev_item(of_turn(text(kind, order, 200 + order, "newer"), 3)),
            );
        }
        apply_block(&mut state, caught_up(300));
        let transcript = state.transcript();
        assert_eq!(transcript.check(), Ok(()));
        assert!(transcript.get("k10").is_none(), "let go, not left running");
        assert!(transcript.get("k9").is_some(), "the prompt stays");
        assert!(transcript.get("k20").is_some() && transcript.get("k43").is_some());
        assert_eq!(transcript.running_gap(), Some(10..=19));
    }
}

/// The same re-tail while the reader is in history, perhaps reading that
/// work: the window stays as they see it, and their return reloads it.
#[test]
fn a_re_tail_in_history_keeps_the_window_and_reloads_on_return() {
    for kind in KINDS {
        let mut state = opened(kind, CAP);
        for order in 11..=30 {
            apply_block(
                &mut state,
                ev_item(of_turn(text(kind, order, 10 + order, "more"), 3)),
            );
        }
        apply_block(&mut state, Msg::Following(false));
        apply_block(&mut state, Msg::Connection(Connection::Reconnecting));
        let mut record = Record::open(3, 100, 9_000);
        record.orders = Some((9, 43));
        record.opened_by = vec!["k9"];
        apply_block(
            &mut state,
            ev_turn(
                &record,
                vec![of_turn(prompt(kind, 9, 6, "third", b"p3"), 3)],
            ),
        );
        for order in 20..44 {
            apply_block(
                &mut state,
                ev_item(of_turn(text(kind, order, 200 + order, "newer"), 3)),
            );
        }
        apply_block(&mut state, caught_up(300));
        assert!(
            state.transcript().get("k10").is_some(),
            "as the reader sees it"
        );
        assert_eq!(state.transcript().check(), Ok(()));
        assert!(state.head_moved_on());
        let outcome = apply_block(&mut state, Msg::Following(true));
        assert!(outcome.reload, "the return asks for a fresh tail");
    }
}

/// A running turn re-tailed past a gap whose earlier work has a step still
/// running: that step's end lands inside the gap, which holds nothing but
/// the turn's steers, so it waits there for the reader to ask for the
/// earlier work; a revision of a step the window holds still applies.
#[test]
fn a_revision_of_earlier_work_the_window_lacks_stays_out_of_the_gap() {
    for kind in KINDS {
        let mut state = opened(kind, CAP);
        for order in 11..=30 {
            apply_block(
                &mut state,
                ev_item(of_turn(text(kind, order, 10 + order, "more"), 3)),
            );
        }
        apply_block(&mut state, Msg::Connection(Connection::Reconnecting));
        let mut record = Record::open(3, 100, 9_000);
        record.orders = Some((9, 63));
        record.opened_by = vec!["k9"];
        apply_block(
            &mut state,
            ev_turn(
                &record,
                vec![of_turn(prompt(kind, 9, 6, "third", b"p3"), 3)],
            ),
        );
        for order in 40..64 {
            apply_block(
                &mut state,
                ev_item(of_turn(text(kind, order, 200 + order, "newer"), 3)),
            );
        }
        apply_block(&mut state, caught_up(300));
        assert_eq!(state.transcript().running_gap(), Some(10..=39));

        // The command at order 10 began before the tail and ends now.
        let outcome = apply_block(
            &mut state,
            ev_item(of_turn(command(kind, 10, 400, ToolState::Succeeded), 3)),
        );
        assert!(state.transcript().get("k10").is_none(), "held apart");
        assert!(outcome.changed.is_empty(), "{:?}", outcome.changed);
        assert_eq!(state.transcript().running_gap(), Some(10..=39));

        let outcome = apply_block(
            &mut state,
            ev_item(of_turn(text(kind, 45, 401, "revised"), 3)),
        );
        assert_eq!(outcome.changed, ["k45"]);
    }
}

/// The running turn of [`opened`] re-tailed after a reconnect from order
/// 40: the window holds its prompt and its newest items, 40 to 63, and its
/// earlier work, 10 to 39, is its gap.
fn re_tailed_past_its_gap(kind: Kind) -> SessionState {
    let mut state = opened(kind, CAP);
    apply_block(&mut state, Msg::Connection(Connection::Reconnecting));
    let mut record = Record::open(3, 100, 9_000);
    record.orders = Some((9, 63));
    record.opened_by = vec!["k9"];
    apply_block(
        &mut state,
        ev_turn(
            &record,
            vec![of_turn(prompt(kind, 9, 6, "third", b"p3"), 3)],
        ),
    );
    for order in 40..64 {
        apply_block(
            &mut state,
            ev_item(of_turn(text(kind, order, 200 + order, "newer"), 3)),
        );
    }
    apply_block(&mut state, caught_up(300));
    assert_eq!(state.transcript().running_gap(), Some(10..=39));
    state
}

/// A page of turn 3's earlier work as its owner held it before the
/// command at order 10 ended: the command running, then 11 to 39.
fn earlier_work_with_the_command_running(kind: Kind) -> Vec<wire::Item> {
    let mut read = vec![of_turn(command(kind, 10, 7, ToolState::Running), 3)];
    read.extend((11..40).map(|order| of_turn(text(kind, order, 10 + order, "more"), 3)));
    read
}

fn ask(state: &mut SessionState, turn: u64) {
    let epoch = state.epoch();
    apply_block(state, Msg::TurnAsked { turn, epoch });
}

/// The revisions the window keeps apart for a page on its way.
fn kept_apart(state: &SessionState) -> Vec<String> {
    let transcript = state.to_wire().transcript.unwrap_or_default();
    transcript
        .gap_revisions
        .into_iter()
        .map(|item| item.key)
        .collect()
}

/// The reader asks for the running turn's earlier work, and before the read
/// comes back the command in that work ends: the read was answered before
/// the end and carries the command running. The end, kept apart while the
/// work was not held, is what the read lands as.
#[test]
fn a_revision_of_earlier_work_during_its_read_is_what_the_read_lands() {
    for kind in KINDS {
        let mut state = re_tailed_past_its_gap(kind);
        // The read is on its way; the command's end arrives first.
        ask(&mut state, 3);
        let finished = of_turn(command(kind, 10, 400, ToolState::Succeeded), 3);
        apply_block(&mut state, ev_item(finished.clone()));
        assert!(state.transcript().get("k10").is_none(), "held apart");
        assert_eq!(state.transcript().running_gap(), Some(10..=39));

        apply_turn_items(
            &mut state,
            3,
            earlier_work_with_the_command_running(kind),
            false,
        );
        assert_eq!(state.transcript().running_gap(), None);
        assert_eq!(state.transcript().get("k10").unwrap().item, finished);
        assert!(kept_apart(&state).is_empty());
        assert_eq!(state.transcript().check(), Ok(()));
    }
}

/// The page of earlier work is answered while the command in it runs; the
/// command ends and then the turn does, both before the page lands. The
/// page lands on a finished turn, and the command reads as it ended, not as
/// the page carries it (which a finished turn would draw as cancelled).
#[test]
fn a_page_asked_for_while_the_turn_ran_lands_with_what_it_missed_after_the_turn_ends() {
    for kind in KINDS {
        let mut state = re_tailed_past_its_gap(kind);
        ask(&mut state, 3);
        let finished = of_turn(command(kind, 10, 400, ToolState::Succeeded), 3);
        apply_block(&mut state, ev_item(finished.clone()));
        apply_block(
            &mut state,
            ev_turn(
                &Record::done(3, 401, (9, 63), "k9", "k63"),
                vec![
                    of_turn(prompt(kind, 9, 6, "third", b"p3"), 3),
                    of_turn(text(kind, 63, 263, "newer"), 3),
                ],
            ),
        );
        assert!(state.transcript().running().is_none(), "the turn ended");
        assert_eq!(kept_apart(&state), ["k10"]);

        apply_turn_items(
            &mut state,
            3,
            earlier_work_with_the_command_running(kind),
            true,
        );
        assert_eq!(state.transcript().work(3), Some(Work::Whole));
        assert_eq!(state.transcript().get("k10").unwrap().item, finished);
        assert!(kept_apart(&state).is_empty());
    }
}

/// Revisions of the gap are kept only while a page of it is on its way:
/// with none asked for, a revision in the gap is not kept (a page asked
/// for later is answered with it); a page that lands, a read that fails and
/// a close each let go of what was kept for it.
#[test]
fn nothing_of_the_gap_is_kept_without_a_page_on_its_way() {
    for kind in KINDS {
        let mut state = re_tailed_past_its_gap(kind);
        apply_block(
            &mut state,
            ev_item(of_turn(text(kind, 20, 400, "revised"), 3)),
        );
        assert!(kept_apart(&state).is_empty(), "no page is on its way");

        // A page that lands takes what it merges, and what lies past it
        // goes: the next page is asked for after it arrived.
        ask(&mut state, 3);
        apply_block(
            &mut state,
            ev_item(of_turn(text(kind, 12, 402, "revised"), 3)),
        );
        apply_block(
            &mut state,
            ev_item(of_turn(text(kind, 30, 403, "revised"), 3)),
        );
        assert_eq!(kept_apart(&state), ["k12", "k30"]);
        let page: Vec<wire::Item> = earlier_work_with_the_command_running(kind)
            .into_iter()
            .take(5)
            .collect();
        apply_turn_items(&mut state, 3, page, false);
        assert_eq!(state.transcript().get("k12").unwrap().item.revision, 402);
        assert!(kept_apart(&state).is_empty());

        // A read that fails, and a close, let go of what was kept.
        ask(&mut state, 3);
        apply_block(
            &mut state,
            ev_item(of_turn(text(kind, 30, 404, "again"), 3)),
        );
        assert_eq!(kept_apart(&state), ["k30"]);
        let epoch = state.epoch();
        apply_block(
            &mut state,
            Msg::TurnUnread {
                turn: 3,
                epoch,
                why: Unread::Unreachable,
            },
        );
        assert!(kept_apart(&state).is_empty());
        ask(&mut state, 3);
        apply_block(
            &mut state,
            ev_item(of_turn(text(kind, 30, 405, "again"), 3)),
        );
        assert_eq!(kept_apart(&state), ["k30"]);
        apply_block(&mut state, Msg::TurnClosed { turn: 3 });
        assert!(kept_apart(&state).is_empty());
    }
}

/// A turn that ended while the stream was down, re-tailed while the reader
/// is in history inside its work: the work stays as they see it, the turn
/// still drawn running, until they return to the newest row, which reloads
/// the chat to show the turn as its owner ended it.
#[test]
fn a_turn_that_ended_during_a_disconnect_keeps_the_readers_work_until_they_return() {
    for kind in KINDS {
        let mut state = opened(kind, CAP);
        for order in 11..=30 {
            apply_block(
                &mut state,
                ev_item(of_turn(text(kind, order, 10 + order, "more"), 3)),
            );
        }
        apply_block(&mut state, Msg::Following(false));
        apply_block(&mut state, Msg::Connection(Connection::Reconnecting));
        let end = Record::done(3, 100, (9, 50), "k9", "k50");
        let outcome = apply_block(
            &mut state,
            ev_turn(
                &end,
                vec![
                    of_turn(prompt(kind, 9, 6, "third", b"p3"), 3),
                    of_turn(text(kind, 50, 99, "third answer"), 3),
                ],
            ),
        );
        apply_block(&mut state, caught_up(300));
        assert!(outcome.changed.is_empty(), "{:?}", outcome.changed);
        let held = held_keys(&state);
        for order in 10..=30 {
            assert!(
                held.contains(&format!("k{order}")),
                "k{order} went from under the reader: {held:?}"
            );
        }
        assert_eq!(outline(&state), ["turn 1", "turn 2", "running 3"]);
        assert!(
            state.arrivals_held(),
            "the affordance says the chat moved on"
        );

        let outcome = apply_block(&mut state, Msg::Following(true));
        assert!(outcome.reload, "the return reloads the chat");
    }
}

/// A copy that lost the turn's owner mid-command catches up with the turn
/// ended: the stream to the copy stayed up, but the copy heard neither the
/// command finish nor the turn end, so its catch-up brings the turn as its
/// entry alone. The command held running goes, and opening the turn reads
/// it finished.
#[test]
fn a_turn_that_ended_while_the_stream_was_detached_is_read_again_when_opened() {
    for kind in KINDS {
        let mut state = opened(kind, CAP);
        apply_block(&mut state, detached());
        let end = Record::done(3, 20, (9, 11), "k9", "k11");
        apply_block(
            &mut state,
            ev_turn(
                &end,
                vec![
                    of_turn(prompt(kind, 9, 6, "third", b"p3"), 3),
                    of_turn(text(kind, 11, 9, "third answer"), 3),
                ],
            ),
        );
        apply_block(&mut state, caught_up(20));
        assert_eq!(outline(&state), ["turn 1", "turn 2", "turn 3"]);
        assert!(
            state.transcript().get("k10").is_none(),
            "the command held running stays: {:?}",
            held_keys(&state)
        );
        assert_eq!(
            state.transcript().work(3),
            Some(Work::Folded { through: 9 }),
            "opening the turn reads its work"
        );

        let finished = of_turn(command(kind, 10, 8, ToolState::Succeeded), 3);
        apply_turn_items(
            &mut state,
            3,
            vec![
                of_turn(prompt(kind, 9, 6, "third", b"p3"), 3),
                finished.clone(),
                of_turn(text(kind, 11, 9, "third answer"), 3),
            ],
            true,
        );
        assert_eq!(state.transcript().work(3), Some(Work::Whole));
        assert_eq!(state.transcript().get("k10").unwrap().item, finished);
    }
}

/// Widening a chat held off screen during a long turn asks for as many
/// older entries as a cold opening holds: the running turn is one entry
/// of the tail, whatever number of its items the window holds.
#[test]
fn a_warm_chat_counts_the_running_turn_once_against_its_tail() {
    for kind in KINDS {
        let mut state = SessionState::new(agent(kind), CAP);
        apply_block(
            &mut state,
            ev_snapshot(snapshot(kind, 1, Phase::Working, &[], &[])),
        );
        let mut record = Record::open(5, 100, 9_000);
        record.orders = Some((40, 48));
        record.opened_by = vec!["k40"];
        apply_block(
            &mut state,
            ev_turn(&record, vec![of_turn(prompt(kind, 40, 1, "go", b"p5"), 5)]),
        );
        for order in 41..=48 {
            apply_block(&mut state, ev_item(of_turn(read(kind, order, order), 5)));
        }
        apply_block(&mut state, caught_up(100));
        let transcript = state.transcript();
        assert!(transcript.has_older());
        assert_eq!(transcript.entries_len(), 9, "the cap counts each item");
        assert_eq!(transcript.tail_wanted(24), 23);
    }
}

#[test]
fn the_running_turns_start_is_its_records() {
    for kind in KINDS {
        let mut state = SessionState::new(agent(kind), CAP);
        apply_block(
            &mut state,
            ev_snapshot(snapshot(kind, 1, Phase::Working, &[], &[])),
        );
        // The provider began the turn before the item that opened it
        // landed.
        apply_block(&mut state, ev_turn(&Record::open(1, 2, 500), vec![]));
        apply_block(
            &mut state,
            ev_item(of_turn(prompt(kind, 1, 3, "go", b"p1"), 1)),
        );
        apply_block(&mut state, caught_up(3));
        let activity = state.activity().unwrap();
        assert_eq!(activity.turn_since_ms, 500);
    }
}

#[test]
fn a_turn_ending_above_the_window_waits_with_the_rows_held_apart() {
    for kind in KINDS {
        let mut state = opened(kind, CAP);
        apply_block(&mut state, Msg::Following(false));
        apply_block(
            &mut state,
            ev_item(of_turn(text(kind, 11, 8, "third answer"), 3)),
        );
        let end = Record::done(3, 9, (9, 11), "k9", "k11");
        apply_block(&mut state, ev_turn(&end, vec![]));
        assert_eq!(outline(&state), ["turn 1", "turn 2", "running 3"]);
        assert!(state.arrivals_held());
        apply_block(&mut state, Msg::Following(true));
        assert_eq!(outline(&state), ["turn 1", "turn 2", "turn 3"]);
    }
}

#[test]
fn waiting_on_background_work_reads_as_the_jobs_running() {
    for kind in KINDS {
        let mut state = SessionState::new(agent(kind), CAP);
        let mut working = snapshot(kind, 1, Phase::Working, &[], &[]);
        working.jobs = Some(wire::BackgroundJobs {
            known: true,
            jobs: vec![wire::BackgroundJob {
                command: "cargo test".into(),
                kind: wire::BackgroundKind::Shell as i32,
                ..Default::default()
            }],
        });
        apply_block(&mut state, ev_snapshot(working));
        apply_block(&mut state, ev_item(prompt(kind, 1, 2, "go", b"p1")));
        apply_block(
            &mut state,
            ev_item(command(kind, 2, 3, ToolState::Succeeded)),
        );
        assert_eq!(
            state.activity().unwrap().kind,
            ActivityKind::Background { jobs: 1 }
        );
        // Writing to the person is work, whatever runs beside it.
        apply_block(&mut state, ev_item(streaming(kind, 3, 4, "So far")));
        assert_eq!(state.activity().unwrap().kind, ActivityKind::Working);
    }
}

#[test]
fn a_failed_turn_keeps_its_words() {
    for kind in KINDS {
        let mut state = SessionState::new(agent(kind), CAP);
        let mut failed = Record::done(1, 2, (1, 2), "k1", "k2");
        failed.ended = Some((2_000, TurnOutcome::Failed));
        failed.detail = "the model is overloaded";
        apply_block(
            &mut state,
            ev_turn(&failed, vec![of_turn(prompt(kind, 1, 1, "go", b"p1"), 1)]),
        );
        let turn = state.transcript().turn(1).unwrap();
        assert_eq!(turn.detail(), "the model is overloaded");
        assert_eq!(turn.shown().cloned().collect::<Vec<_>>(), ["k1", "k2"]);
    }
}

/// A prompt this client sent that arrives only among a finished turn's
/// shown items, as an outline catch-up carries it, settles as its own
/// item would.
#[test]
fn a_prompt_reflected_only_in_a_turn_record_settles() {
    for kind in KINDS {
        let mut state = SessionState::new(agent(kind), CAP);
        apply_block(
            &mut state,
            ev_snapshot(snapshot(kind, 1, Phase::Idle, &[], &[])),
        );
        apply_block(&mut state, caught_up(1));
        apply_checked(&mut state, Msg::Send(prompt_input(kind, b"p1", "go")));
        apply_checked(&mut state, Msg::Sent(b"p1".to_vec(), accepted(false)));
        assert_eq!(state.input_state(b"p1"), Some(ui_state::InputState::Sent));
        let outcome = apply_block(
            &mut state,
            ev_turn(
                &Record::done(1, 4, (2, 3), "k2", "k3"),
                vec![
                    of_turn(prompt(kind, 2, 2, "go", b"p1"), 1),
                    of_turn(text(kind, 3, 3, "done"), 1),
                ],
            ),
        );
        assert!(outcome.session, "the input's state moved");
        assert_eq!(
            state.input_state(b"p1"),
            Some(ui_state::InputState::Settled)
        );
        assert_eq!(state.sending().count(), 0);
    }
}

/// A turn that was running when the stream dropped and ended before it
/// reopened may have changed its work meanwhile, and the outline tail
/// carries only what the turn draws folded: what the window held of its
/// work is let go of, so reading it reads what the owner holds. A turn
/// that ended while the stream was up keeps what it held.
#[test]
fn a_turn_that_ended_across_a_reconnect_lets_go_of_the_work_it_held() {
    for kind in KINDS {
        let mut state = opened(kind, CAP);
        apply_block(
            &mut state,
            Msg::Connection(ui_state::Connection::Reconnecting),
        );
        apply_block(
            &mut state,
            ev_snapshot(snapshot(kind, 12, Phase::Idle, &[], &[])),
        );
        for (record, shown) in [
            (
                Record::done(1, 2, (1, 4), "k1", "k3"),
                vec![
                    of_turn(prompt(kind, 1, 1, "first", b"p1"), 1),
                    of_turn(text(kind, 3, 1, "first answer"), 1),
                ],
            ),
            (
                Record::done(2, 4, (5, 8), "k5", "k7"),
                vec![
                    of_turn(prompt(kind, 5, 3, "second", b"p2"), 2),
                    of_turn(text(kind, 7, 3, "second answer"), 2),
                ],
            ),
            (
                Record::done(3, 12, (9, 12), "k9", "k11"),
                vec![
                    of_turn(prompt(kind, 9, 6, "third", b"p3"), 3),
                    of_turn(text(kind, 11, 10, "third answer"), 3),
                ],
            ),
        ] {
            apply_block(&mut state, ev_turn(&record, shown));
        }
        apply_block(&mut state, caught_up(12));
        assert_eq!(outline(&state), ["turn 1", "turn 2", "turn 3"]);
        assert!(
            state.transcript().get("k10").is_none(),
            "the command held from before the drop may have moved on"
        );
        assert_eq!(held_keys(&state), ["k1", "k3", "k5", "k7", "k9", "k11"]);
        assert_eq!(
            state.transcript().work(3),
            Some(Work::Folded { through: 9 }),
            "a read of it starts after its opener"
        );

        // Ended while the stream was up, its work is final: a re-tail
        // that sends its record again keeps all of it.
        let mut state = opened(kind, CAP);
        apply_block(
            &mut state,
            ev_item(of_turn(text(kind, 11, 8, "third answer"), 3)),
        );
        let end = Record::done(3, 9, (9, 11), "k9", "k11");
        let shown = || {
            vec![
                of_turn(prompt(kind, 9, 6, "third", b"p3"), 3),
                of_turn(text(kind, 11, 8, "third answer"), 3),
            ]
        };
        apply_block(&mut state, ev_turn(&end, shown()));
        assert_eq!(state.transcript().work(3), Some(Work::Whole));
        apply_block(
            &mut state,
            Msg::Connection(ui_state::Connection::Reconnecting),
        );
        apply_block(&mut state, ev_turn(&end, shown()));
        apply_block(&mut state, caught_up(12));
        assert_eq!(state.transcript().work(3), Some(Work::Whole));
    }
}

/// A long turn streaming in under the cap gives up its older work before
/// the last turns above it: those stay on screen, as a chat opens with
/// them, rather than going for steps a run under way never draws and
/// coming back with every page a client asks for to fill the screen.
#[test]
fn a_long_running_turn_gives_up_its_older_work_before_the_turns_above_it() {
    let kind = KINDS[0];
    let mut state = SessionState::new(agent(kind), 60);
    apply_block(
        &mut state,
        ev_snapshot(snapshot(kind, 1, Phase::Working, &[], &[])),
    );
    let leak = |text: String| -> &'static str { Box::leak(text.into_boxed_str()) };
    for turn in 1..=26u64 {
        let first = 4 * turn - 3;
        apply_block(
            &mut state,
            ev_turn(
                &Record::done(
                    turn,
                    turn,
                    (first, first + 3),
                    leak(format!("k{first}")),
                    leak(format!("k{}", first + 2)),
                ),
                vec![
                    of_turn(
                        prompt(kind, first, turn, "ask", format!("p{turn}").as_bytes()),
                        turn,
                    ),
                    of_turn(text(kind, first + 2, turn, "answer"), turn),
                ],
            ),
        );
    }
    apply_block(&mut state, ev_turn(&Record::open(27, 27, 200_000), vec![]));
    apply_block(
        &mut state,
        ev_item(of_turn(prompt(kind, 105, 27, "go", b"p27"), 27)),
    );
    for order in 106..=145 {
        apply_block(&mut state, ev_item(of_turn(read(kind, order, 27), 27)));
    }
    let turns = outline(&state)
        .iter()
        .filter(|entry| entry.starts_with("turn "))
        .count();
    assert_eq!(turns, 24, "the turns a chat opens with stay");
    assert_eq!(state.transcript().entries_len(), 60);
    let running: Vec<String> = held_keys(&state)
        .into_iter()
        .filter(|key| key[1..].parse::<u64>().is_ok_and(|order| order >= 105))
        .collect();
    assert_eq!(running.len(), 36, "the prompt and the newest 35 steps");
    assert_eq!(running[0], "k105");
    assert_eq!(state.transcript().running_gap(), Some(106..=110));
}
