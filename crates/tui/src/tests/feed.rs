use super::*;

// --- the feed -------------------------------------------------------------

pub(super) fn click(
    view: &mut ChatView,
    state: &SessionState,
    screen: &str,
    words: &str,
) -> Vec<ChatEffect> {
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    let row = screen
        .lines()
        .position(|line| line.contains(words))
        .unwrap_or_else(|| panic!("{words} is not on\n{screen}"));
    let press = |kind| MouseEvent {
        kind,
        column: 6,
        row: row as u16,
        modifiers: KeyModifiers::NONE,
    };
    view.mouse(
        state,
        press(MouseEventKind::Down(MouseButton::Left)),
        theme(),
    );
    view.mouse(state, press(MouseEventKind::Up(MouseButton::Left)), theme())
}

/// Tool steps between two replies fold to one line of counts, which opens
/// to the steps; a step opens in turn.
#[test]
fn a_run_folds_to_its_counts_and_opens_to_its_steps() {
    let mut items = replies(1, 1);
    items.extend((2..=4).map(|order| item(order, Some(&format!("src/file{order}.rs")))));
    items.extend(replies(5, 5));
    let state = chat(items);
    let mut view = ChatView::new(b"agent".to_vec(), 0);
    let (screen, _) = feed(&mut view, &state);
    assert!(screen.contains("▸ Read 3 files"), "{screen}");
    assert!(!screen.contains("src/file2.rs"), "{screen}");

    // Opened, every step has its own line under the line that folds it:
    // no merged line, which would only repeat that one.
    assert!(click(&mut view, &state, &screen, "Read 3 files").is_empty());
    let (screen, _) = feed(&mut view, &state);
    assert!(screen.contains("▾ Read 3 files"), "{screen}");
    assert_eq!(screen.matches("Read 3 files").count(), 1, "{screen}");
    for order in 2..=4 {
        assert!(screen.contains(&format!("src/file{order}.rs")), "{screen}");
    }

    // And the run folds again from its line.
    click(&mut view, &state, &screen, "Read 3 files");
    let (screen, _) = feed(&mut view, &state);
    assert!(screen.contains("▸ Read 3 files"), "{screen}");
}

/// An opened run longer than the window stays open as the reader scrolls
/// into it and its older steps page in below.
#[test]
fn an_opened_run_stays_open_as_its_older_steps_page_in() {
    let mut items: Vec<Item> = (41..=60)
        .map(|order| item(order, Some(&format!("src/file{order}.rs"))))
        .collect();
    items.extend(replies(61, 61));
    let mut state = chat(items);
    assert!(state.transcript().has_older());
    let mut view = ChatView::new(b"agent".to_vec(), 0);
    let (screen, _) = feed(&mut view, &state);
    click(&mut view, &state, &screen, "Read 20+ files");
    let (screen, _) = feed(&mut view, &state);
    assert!(screen.contains("src/file59.rs"), "{screen}");

    let epoch = state.epoch();
    state.update(Msg::Entries {
        entries: item_entries(
            (21..=40)
                .map(|order| item(order, Some(&format!("src/file{order}.rs"))))
                .collect(),
        ),
        exhausted: false,
        epoch,
    });
    let (screen, _) = feed(&mut view, &state);
    assert!(!screen.contains("▸"), "the run folded:\n{screen}");
    assert!(screen.contains("src/file59.rs"), "{screen}");
    // Scrolled up, the paged steps draw on their own lines under the
    // run's line.
    let mut screen = screen;
    for _ in 0..10 {
        if screen.contains("Read 40+ files") {
            break;
        }
        view.key(&state, key(KeyCode::PageUp), theme());
        screen = feed(&mut view, &state).0;
    }
    assert!(screen.contains("▾ Read 40+ files"), "{screen}");
    for order in 21..=25 {
        assert!(screen.contains(&format!("src/file{order}.rs")), "{screen}");
    }
}

/// A failed command its turn left unresolved stays in view where it ran
/// when its run folds; one the agent redid folds with the rest.
#[test]
fn a_folded_run_keeps_a_failure_its_turn_left_unresolved() {
    use wire::claude_item::Kind as K;
    let command = |order: u64, line: &str, exit: i32| {
        let mut item = item(order, Some("unused"));
        item.body = wire::ClaudeItem {
            kind: Some(K::Tool(wire::ClaudeToolCall {
                name: "Bash".into(),
                // Claude ends a command that exited non-zero as failed.
                state: if exit == 0 {
                    ToolState::Succeeded
                } else {
                    ToolState::Failed
                } as i32,
                class: ToolClass::Consequential as i32,
                input: Some(interpret::tool_input(
                    "Bash",
                    "",
                    &serde_json::json!({ "command": line }),
                    "",
                )),
                ..Default::default()
            })),
        }
        .encode_to_vec();
        item
    };
    let mut items = replies(1, 1);
    items.push(command(2, "just lint", 1));
    items.push(command(3, "just lint", 0));
    items.push(command(4, "just docs-check", 1));
    items.push(item(5, Some("docs/a.md")));
    items.extend(replies(6, 6));
    let state = chat(items.clone());
    let mut view = ChatView::new(b"agent".to_vec(), 0);
    let (screen, _) = feed(&mut view, &state);
    assert!(screen.contains("▸ Read 1 file, ran 3 commands"), "{screen}");
    assert!(
        !screen.contains("just docs-check"),
        "until the turn ends the agent may fix it\n{screen}"
    );

    // The turn ended there: opened, its folded run keeps the failure.
    let state = turned_chat(vec![Turned::new(1, items, wire::TurnOutcome::Completed)]);
    let mut view = ChatView::new(b"agent".to_vec(), 0);
    let (screen, _) = feed(&mut view, &state);
    click(&mut view, &state, &screen, "Worked for");
    // The line holds its place; at the bottom the whole turn shows.
    view.key(
        &state,
        KeyEvent::new(KeyCode::End, KeyModifiers::CONTROL),
        theme(),
    );
    let (screen, _) = feed(&mut view, &state);
    assert!(
        screen.contains("✗ Ran just docs-check · failed"),
        "{screen}"
    );
    assert!(!screen.contains("just lint"), "{screen}");
    let failure = row_of(&screen, "just docs-check");
    assert!(failure < row_of(&screen, "3 commands"), "{screen}");
}

/// Items filed under turn `turn`, and the turn's record as the daemon
/// commits it when it ends: `opened_by`, `steers` and `answer` name items
/// by order.
pub(super) struct Turned {
    pub(super) turn: u64,
    pub(super) items: Vec<Item>,
    pub(super) outcome: wire::TurnOutcome,
    pub(super) detail: &'static str,
    pub(super) exit: Option<wire::IncarnationEnd>,
    pub(super) ran_ms: i64,
    pub(super) opened_by: Vec<u64>,
    pub(super) steers: Vec<u64>,
    pub(super) answer: Vec<u64>,
    /// Its work came live and is held; otherwise only what its fold
    /// shows is, as when the chat opened after it ended.
    pub(super) held: bool,
}

impl Turned {
    pub(super) fn new(turn: u64, items: Vec<Item>, outcome: wire::TurnOutcome) -> Turned {
        let first = items.first().map_or(0, |item| item.order);
        let last = items.last().map_or(0, |item| item.order);
        Turned {
            turn,
            items,
            outcome,
            detail: "",
            exit: None,
            ran_ms: 91_000,
            opened_by: vec![first],
            steers: Vec::new(),
            answer: vec![last],
            held: true,
        }
    }
}

/// A live chat of finished turns, each committed as the daemon commits it:
/// its items, then its record with the items its fold draws.
pub(super) fn turned_chat(turns: Vec<Turned>) -> SessionState {
    let mut state = chat(Vec::new());
    for turned in turns {
        let first = turned.items.first().map_or(0, |item| item.order);
        let last = turned.items.last().map_or(0, |item| item.order);
        let started = first as i64 * 1_000;
        if turned.held {
            state.update(event(session_event::Of::Turn(wire::TurnEntry {
                turn: Some(wire::Turn {
                    id: turned.turn,
                    revision: 1,
                    started_at_ms: started,
                    ..wire::Turn::default()
                }),
                shown: Vec::new(),
            })));
            for mut item in turned.items.clone() {
                item.turn = turned.turn;
                state.update(event(session_event::Of::Item(item)));
            }
        }
        let keys = |orders: &[u64]| orders.iter().map(|order| format!("k{order}")).collect();
        let record = wire::Turn {
            id: turned.turn,
            revision: 2,
            first_order: first,
            last_order: last,
            started_at_ms: started,
            ended_at_ms: Some(started + turned.ran_ms),
            outcome: turned.outcome as i32,
            opened_by: keys(&turned.opened_by),
            steers: keys(&turned.steers),
            answer: keys(&turned.answer),
            body: if turned.detail.is_empty() {
                Vec::new()
            } else {
                wire::TurnBody {
                    detail: turned.detail.into(),
                    duration_ms: None,
                }
                .encode_to_vec()
            },
            exit: turned.exit.clone(),
        };
        let shown = turned
            .items
            .iter()
            .filter(|item| {
                let order = &item.order;
                turned.opened_by.contains(order)
                    || turned.steers.contains(order)
                    || turned.answer.contains(order)
            })
            .map(|item| Item {
                turn: turned.turn,
                ..item.clone()
            })
            .collect();
        state.update(event(session_event::Of::Turn(wire::TurnEntry {
            turn: Some(record),
            shown,
        })));
    }
    state
}

/// The opened line stays on its screen row: its work goes in between it
/// and its answer as each page lands, and closing collapses the work into
/// it. Following the newest row with the screen full, and in a chat too
/// short to fill it.
#[test]
fn an_opened_turns_line_holds_its_row_through_every_page_and_the_close() {
    for earlier in [5, 0] {
        let mut turns: Vec<Turned> = (0..earlier)
            .map(|at| {
                let from = at * 4 + 1;
                let mut items = vec![prompt_item(from, &format!("prompt {at}"))];
                items.extend(replies(from + 1, from + 3));
                Turned::new(at + 1, items, wire::TurnOutcome::Completed)
            })
            .collect();
        let from = earlier * 4 + 1;
        let mut work = vec![prompt_item(from, "the last prompt")];
        work.extend(replies(from + 1, from + 2));
        work.push(item(from + 3, Some("src/journal.rs")));
        work.push(item(from + 4, Some("src/writer.rs")));
        work.extend(replies(from + 5, from + 8));
        let opened = earlier + 1;
        turns.push(Turned {
            ran_ms: 5_000,
            held: false,
            ..Turned::new(opened, work.clone(), wire::TurnOutcome::Completed)
        });
        let mut state = turned_chat(turns);
        let mut view = ChatView::new(b"agent".to_vec(), 0);
        let (screen, _) = feed(&mut view, &state);
        let first_work = format!("reply number {}", from + 1);
        assert!(!screen.contains(&first_work), "{screen}");
        let row = row_of(&screen, "Worked for 5s ›");
        let held = |screen: &str, what: &str| {
            assert_eq!(
                row_of(screen, "Worked for 5s ⌄"),
                row,
                "{what}, with {earlier} turns before:\n{screen}"
            );
        };

        let effects = click(&mut view, &state, &screen, "Worked for 5s");
        assert_eq!(effects, vec![ChatEffect::OpenTurn(opened)]);
        let (screen, _) = feed(&mut view, &state);
        held(&screen, "opened");
        assert!(screen.contains("loading"), "{screen}");

        let page = |state: &mut SessionState, items: &[Item], done: bool| {
            let epoch = state.epoch();
            state.update(Msg::TurnItems {
                turn: opened,
                items: items
                    .iter()
                    .map(|item| Item {
                        turn: opened,
                        ..item.clone()
                    })
                    .collect(),
                done,
                epoch,
            });
        };
        page(&mut state, &work[..3], false);
        let (screen, _) = feed(&mut view, &state);
        held(&screen, "its first page landed");
        assert!(row < row_of(&screen, &first_work), "{screen}");
        page(&mut state, &work[3..], true);
        let (screen, _) = feed(&mut view, &state);
        held(&screen, "its last page landed");
        assert!(!screen.contains("loading"), "{screen}");

        let effects = click(&mut view, &state, &screen, "Worked for 5s");
        assert_eq!(effects, vec![ChatEffect::CloseTurn(opened)]);
        let (screen, _) = feed(&mut view, &state);
        assert_eq!(
            row_of(&screen, "Worked for 5s ›"),
            row,
            "closed, with {earlier} turns before:\n{screen}"
        );
    }
}

/// A chat opened mid-way through a running turn draws the turn's prompt,
/// one "Earlier work" row and its newest items. Opened by a click, Enter or
/// the leader's o, the row holds its screen row while the earlier work
/// lands under it a page at a time, above the newest items, and closing
/// collapses the work back into it. With the screen full, and in a chat
/// too short to fill it.
#[test]
fn the_earlier_work_row_holds_its_row_through_every_page_and_the_close() {
    const TALL: u16 = 64;
    for earlier in [5, 0] {
        let turns: Vec<Turned> = (0..earlier)
            .map(|at| {
                let from = at * 4 + 1;
                let mut items = vec![prompt_item(from, &format!("prompt {at}"))];
                items.extend(replies(from + 1, from + 3));
                Turned::new(at + 1, items, wire::TurnOutcome::Completed)
            })
            .collect();
        let mut state = turned_chat(turns);
        // The running turn: its prompt, then work the opening left out,
        // then its newest items.
        let from = earlier * 4 + 1;
        let running = earlier + 1;
        let mut work = replies(from + 1, from + 2);
        work.push(item(from + 3, Some("src/journal.rs")));
        work.push(item(from + 4, Some("src/writer.rs")));
        work.extend(replies(from + 5, from + 6));
        // As an opening sends it: the newest items, a tail's worth.
        let last = from + 6 + u64::from(wire::RUNNING_TURN_TAIL);
        let newest = replies(from + 7, last);
        let prompt = Item {
            turn: running,
            ..prompt_item(from, "the running prompt")
        };
        state.update(event(session_event::Of::Turn(wire::TurnEntry {
            turn: Some(wire::Turn {
                id: running,
                revision: last,
                first_order: from,
                last_order: last,
                started_at_ms: from as i64 * 1_000,
                opened_by: vec![prompt.key.clone()],
                ..wire::Turn::default()
            }),
            shown: vec![prompt],
        })));
        for item in &newest {
            state.update(event(session_event::Of::Item(Item {
                turn: running,
                ..item.clone()
            })));
        }
        let mut view = ChatView::new(b"agent".to_vec(), 0);
        // Tall enough for the row to show above a tail of newest items.
        let feed = |view: &mut ChatView, state: &SessionState| {
            text(&draw(view, state, 0, W, TALL, theme()).0)
        };
        let screen = feed(&mut view, &state);
        let first_work = format!("reply number {}", from + 1);
        let newest_work = format!("reply number {}", from + 7);
        let shows = |screen: &str, words: &str| screen.lines().any(|line| line.trim() == words);
        assert!(!shows(&screen, &first_work), "{screen}");
        assert!(
            row_of(&screen, "the running prompt") < row_of(&screen, "Earlier work ›")
                && row_of(&screen, "Earlier work ›") < row_of(&screen, &newest_work),
            "{screen}"
        );
        let row = row_of(&screen, "Earlier work ›");
        let held = |screen: &str, what: &str| {
            assert_eq!(
                row_of(screen, "Earlier work ⌄"),
                row,
                "{what}, with {earlier} turns before:\n{screen}"
            );
        };

        // Enter on the focused row and the leader's o open it as a click
        // does.
        let id = ui_view::earlier_work_id(running);
        view.focus = Some(id.clone());
        let effects = view.key(&state, key(KeyCode::Enter), theme());
        assert_eq!(effects, vec![ChatEffect::OpenTurn(running)]);
        let effects = view.toggle_expanded(&state);
        assert_eq!(effects, vec![ChatEffect::CloseTurn(running)]);
        state.update(Msg::TurnClosed { turn: running });
        view.focus = None;
        let screen = feed(&mut view, &state);
        assert_eq!(row_of(&screen, "Earlier work ›"), row, "{screen}");

        let effects = click(&mut view, &state, &screen, "Earlier work");
        assert_eq!(effects, vec![ChatEffect::OpenTurn(running)]);
        let screen = feed(&mut view, &state);
        held(&screen, "opened");
        assert!(screen.contains("loading"), "{screen}");

        let page = |state: &mut SessionState, items: &[Item], done: bool| {
            let epoch = state.epoch();
            state.update(Msg::TurnItems {
                turn: running,
                items: items
                    .iter()
                    .map(|item| Item {
                        turn: running,
                        ..item.clone()
                    })
                    .collect(),
                done,
                epoch,
            });
        };
        page(&mut state, &work[..3], false);
        let screen = feed(&mut view, &state);
        held(&screen, "its first page landed");
        assert!(row < row_of(&screen, &first_work), "{screen}");
        page(&mut state, &work[3..], true);
        let screen = feed(&mut view, &state);
        held(&screen, "its last page landed");
        assert!(!screen.contains("loading"), "{screen}");

        let effects = click(&mut view, &state, &screen, "Earlier work");
        assert_eq!(effects, vec![ChatEffect::CloseTurn(running)]);
        state.update(Msg::TurnClosed { turn: running });
        let screen = feed(&mut view, &state);
        assert_eq!(
            row_of(&screen, "Earlier work ›"),
            row,
            "closed, with {earlier} turns before:\n{screen}"
        );
    }
}

/// The running turn's earlier work, opened and read whole, then dropped by
/// a reconnect whose re-tail does not meet it (no Reset, so the chat's
/// epoch stays): the next frame asks for it to be read again, rather than
/// leaving the row on "loading" until the reader closes and opens it.
#[test]
fn an_open_earlier_work_dropped_by_a_reconnect_is_read_again() {
    let mut state = turned_chat(Vec::new());
    let running = 1;
    let tail = u64::from(wire::RUNNING_TURN_TAIL);
    let record = |revision: u64, last: u64| {
        event(session_event::Of::Turn(wire::TurnEntry {
            turn: Some(wire::Turn {
                id: running,
                revision,
                first_order: 1,
                last_order: last,
                started_at_ms: 1_000,
                opened_by: vec!["k1".into()],
                ..wire::Turn::default()
            }),
            shown: vec![Item {
                turn: running,
                ..prompt_item(1, "the running prompt")
            }],
        }))
    };
    let newest = |state: &mut SessionState, from: u64| {
        for item in replies(from, from + tail - 1) {
            state.update(event(session_event::Of::Item(Item {
                turn: running,
                ..item
            })));
        }
    };
    // Opened on the turn past its first six items of work.
    state.update(record(1, 7 + tail - 1));
    newest(&mut state, 8);
    let mut view = ChatView::new(b"agent".to_vec(), 0);
    // Tall enough for the row to show above a tail of newest items.
    let feed =
        |view: &mut ChatView, state: &SessionState| text(&draw(view, state, 0, W, 64, theme()).0);
    let screen = feed(&mut view, &state);
    let effects = click(&mut view, &state, &screen, "Earlier work");
    assert_eq!(effects, vec![ChatEffect::OpenTurn(running)]);
    let epoch = state.epoch();
    state.update(Msg::TurnItems {
        turn: running,
        items: replies(2, 7)
            .into_iter()
            .map(|item| Item {
                turn: running,
                ..item
            })
            .collect(),
        done: true,
        epoch,
    });
    feed(&mut view, &state);
    assert_eq!(view.owed_reads(), Vec::<u64>::new());

    // The stream drops and comes back far past what the window holds.
    state.update(Msg::Connection(ui_state::Connection::Reconnecting));
    state.update(record(2, 100 + tail - 1));
    newest(&mut state, 100);
    state.update(event(session_event::Of::CaughtUp(wire::CaughtUp {
        revision: 2,
    })));
    assert_eq!(state.epoch(), epoch, "no Reset swapped the transcript");
    let screen = feed(&mut view, &state);
    assert!(screen.contains("loading"), "{screen}");
    assert_eq!(view.owed_reads(), vec![running]);
}

/// The running turn ending while the reader is scrolled back anywhere in
/// the chat stays open, so nothing they read folds away under them; one
/// ending while they follow the newest row folds to its line.
#[test]
fn the_running_turn_ending_while_scrolled_back_stays_open() {
    for scrolled in [false, true] {
        // Rows from before the turn to scroll back into, then the turn.
        let mut state = chat(replies(1, 60));
        let mut work = vec![prompt_item(61, "the prompt")];
        work.extend(replies(62, 70));
        let record = |ended: bool| wire::Turn {
            id: 1,
            revision: if ended { 2 } else { 1 },
            first_order: if ended { 61 } else { 0 },
            last_order: if ended { 70 } else { 0 },
            started_at_ms: 61_000,
            ended_at_ms: ended.then_some(150_000),
            outcome: wire::TurnOutcome::Completed as i32,
            opened_by: if ended {
                vec!["k61".into()]
            } else {
                Vec::new()
            },
            answer: if ended {
                vec!["k70".into()]
            } else {
                Vec::new()
            },
            ..wire::Turn::default()
        };
        state.update(event(session_event::Of::Turn(wire::TurnEntry {
            turn: Some(record(false)),
            shown: Vec::new(),
        })));
        for item in &work {
            state.update(event(session_event::Of::Item(Item {
                turn: 1,
                ..item.clone()
            })));
        }
        let mut view = ChatView::new(b"agent".to_vec(), 0);
        let (screen, _) = feed(&mut view, &state);
        if scrolled {
            for _ in 0..4 {
                view.key(&state, key(KeyCode::PageUp), theme());
            }
            assert_eq!(tell(&mut view, &mut state), Some(false));
            let (screen, _) = feed(&mut view, &state);
            assert!(
                !screen.contains("the prompt"),
                "the reader is above the turn:\n{screen}"
            );
        } else {
            assert!(screen.contains("reply number 69"), "{screen}");
        }
        let shown = [&work[0], &work[9]]
            .into_iter()
            .map(|item| Item {
                turn: 1,
                ..item.clone()
            })
            .collect();
        state.update(event(session_event::Of::Turn(wire::TurnEntry {
            turn: Some(record(true)),
            shown,
        })));
        let (screen, _) = feed(&mut view, &state);
        assert_eq!(view.fold.turns.contains(&1), scrolled, "{screen}");
        assert_eq!(view.owed_reads(), Vec::<u64>::new(), "its work is held");
        if !scrolled {
            assert!(screen.contains("Worked for 1m 29s ›"), "{screen}");
            assert!(!screen.contains("reply number 69"), "{screen}");
        }
    }
}

/// A turn the reader opened stays open when the window lets it go, and
/// when a page brings it back its work is read again and it draws open.
#[test]
fn an_opened_turn_stays_open_out_of_the_window() {
    let turns = (0..4)
        .map(|at| {
            let from = at * 4 + 1;
            let mut items = vec![prompt_item(from, &format!("prompt {at}"))];
            items.extend(replies(from + 1, from + 3));
            Turned::new(at + 1, items, wire::TurnOutcome::Completed)
        })
        .collect();
    let mut state = turned_chat(turns);
    let mut view = ChatView::new(b"agent".to_vec(), 0);
    feed(&mut view, &state);
    assert_eq!(view.toggle_turn(&state, 1), vec![ChatEffect::OpenTurn(1)]);
    let line = |view: &ChatView, state: &SessionState| {
        ui_view::feed(state, &view.fold)
            .rows
            .into_iter()
            .find_map(|row| match row.kind {
                ui_view::RowKind::TurnLine(line) if line.turn == 1 => Some(line),
                _ => None,
            })
    };
    feed(&mut view, &state);
    assert!(line(&view, &state).unwrap().open);
    let transcript = state.transcript();
    let record = transcript.turn(1).unwrap().record.clone();
    let shown: Vec<Item> = ["k1", "k4"]
        .into_iter()
        .map(|key| transcript.get(key).unwrap().item.clone())
        .collect();

    state.update(Msg::Window(2));
    assert!(state.transcript().turn(1).is_none());
    feed(&mut view, &state);
    assert!(view.fold.turns.contains(&1));

    // The reader goes back in history, and the page lands.
    state.update(Msg::Following(false));
    let epoch = state.epoch();
    state.update(Msg::Entries {
        entries: vec![wire::Entry {
            of: Some(wire::entry::Of::Turn(wire::TurnEntry {
                turn: Some(record),
                shown,
            })),
        }],
        exhausted: true,
        epoch,
    });
    feed(&mut view, &state);
    assert_eq!(view.owed_reads(), vec![1]);
    let returned = line(&view, &state).unwrap();
    assert!(returned.open && returned.loading);
}

/// A finished turn folds to its prompt, its line and its answer; Enter on
/// its focused line opens it, its work drawn between the line and the
/// answer with its reads folded to a run's line, and closes it again; a
/// click on the line does the same.
#[test]
fn a_finished_turn_folds_and_opens_on_enter() {
    let mut work = vec![prompt_item(1, "How does the journal rotate?")];
    work.extend(replies(2, 2));
    work.push(item(3, Some("src/journal.rs")));
    work.push(item(4, Some("src/writer.rs")));
    work.extend(replies(5, 5));
    let state = turned_chat(vec![Turned::new(1, work, wire::TurnOutcome::Completed)]);
    let mut view = ChatView::new(b"agent".to_vec(), 0);
    let (screen, _) = feed(&mut view, &state);
    assert!(screen.contains("How does the journal rotate?"), "{screen}");
    assert!(screen.contains("Worked for 1m 31s ›"), "{screen}");
    assert!(screen.contains("reply number 5"), "{screen}");
    assert!(!screen.contains("reply number 2"), "{screen}");
    assert!(!screen.contains("Read 2 files"), "{screen}");
    assert!(
        row_of(&screen, "How does the journal") < row_of(&screen, "Worked for")
            && row_of(&screen, "Worked for") < row_of(&screen, "reply number 5"),
        "{screen}"
    );

    view.focus = Some("turn-line:1".into());
    let effects = view.key(&state, key(KeyCode::Enter), theme());
    assert_eq!(effects, vec![ChatEffect::OpenTurn(1)]);
    // The line holds its place, the answer pushed below the screen; at the
    // bottom the whole turn shows.
    let (screen, _) = feed(&mut view, &state);
    assert!(!screen.contains("reply number 5"), "{screen}");
    view.key(
        &state,
        KeyEvent::new(KeyCode::End, KeyModifiers::CONTROL),
        theme(),
    );
    let (screen, _) = feed(&mut view, &state);
    assert!(screen.contains("Worked for 1m 31s ⌄"), "{screen}");
    assert!(screen.contains("▸ Read 2 files"), "{screen}");
    assert!(
        row_of(&screen, "Worked for") < row_of(&screen, "reply number 2")
            && row_of(&screen, "reply number 2") < row_of(&screen, "Read 2 files")
            && row_of(&screen, "Read 2 files") < row_of(&screen, "reply number 5"),
        "{screen}"
    );
    let effects = view.key(&state, key(KeyCode::Enter), theme());
    assert_eq!(effects, vec![ChatEffect::CloseTurn(1)]);
    let (screen, _) = feed(&mut view, &state);
    assert!(!screen.contains("reply number 2"), "{screen}");

    view.focus = None;
    let (screen, _) = feed(&mut view, &state);
    let effects = click(&mut view, &state, &screen, "Worked for");
    assert_eq!(effects, vec![ChatEffect::OpenTurn(1)]);
    let (screen, _) = feed(&mut view, &state);
    assert!(screen.contains("reply number 2"), "{screen}");
}
