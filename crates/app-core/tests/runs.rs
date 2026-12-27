//! Runs: tool steps between two pieces of the agent's text, stated on every
//! row of the run, counted by what they did, live while the agent is still
//! at them, keeping in view the failures a finished turn left unresolved,
//! and folded or shown whole as the reader chooses, each row placed.

use std::collections::HashSet;

use app_core::{FoldState, Placement, Row, Run, RunCounts, run_is_open, settle_fold, toggle_run};
use prost::Message;
use ui_state::{Key, Msg, SessionState};
use wire::{Item, Kind, Phase, SessionEvent, ToolClass, ToolState, session_event};

pub(crate) fn event(of: session_event::Of) -> Msg {
    Msg::Event(SessionEvent { of: Some(of) })
}

/// What one authored item is.
pub(crate) enum It {
    /// The mark a session begins with.
    Started,
    Prompt(&'static str),
    Say(&'static str),
    Think,
    Read(&'static str),
    Run(&'static str, i32),
    /// A command and what the agent said it is for.
    Described(&'static str, &'static str),
    Running(&'static str),
    /// A command the person refused.
    Refused(&'static str),
    Edit(&'static str),
    Subagent(&'static str),
    /// Not an item: the turn the items before it make ends here, as its
    /// record says.
    Turn,
}

pub(crate) fn item(order: u64, it: &It) -> Item {
    use wire::claude_item::Kind as K;
    let tool = |name: &str, input: String, state: ToolState, reads: bool| {
        K::Tool(wire::ClaudeToolCall {
            name: name.into(),
            input: Some(interpret::tool_input(
                name,
                "",
                &serde_json::from_str(&input).unwrap(),
                "",
            )),
            state: state as i32,
            class: if reads {
                ToolClass::Read
            } else {
                ToolClass::Consequential
            } as i32,
            ..Default::default()
        })
    };
    let (kind, text) = match it {
        It::Started => {
            let mut started = wire::Boundary::default();
            started.set_kind(wire::BoundaryKind::Started);
            (K::Boundary(started), "")
        }
        It::Prompt(words) => (K::Prompt(wire::Prompt::default()), *words),
        It::Say(words) => (K::Message(wire::Text { complete: true }), *words),
        It::Think => (K::Thinking(wire::Thinking { complete: true }), "hm"),
        It::Read(path) => (
            tool(
                "Read",
                format!(r#"{{"file_path":"{path}"}}"#),
                ToolState::Succeeded,
                true,
            ),
            "",
        ),
        It::Run(command, exit) => (
            tool(
                "Bash",
                format!(r#"{{"command":"{command}"}}"#),
                // Claude ends a command that exited non-zero as failed.
                if *exit == 0 {
                    ToolState::Succeeded
                } else {
                    ToolState::Failed
                },
                false,
            ),
            "",
        ),
        It::Described(command, description) => (
            tool(
                "Bash",
                format!(r#"{{"command":"{command}","description":"{description}"}}"#),
                ToolState::Succeeded,
                false,
            ),
            "",
        ),
        It::Running(command) => (
            tool(
                "Bash",
                format!(r#"{{"command":"{command}"}}"#),
                ToolState::Running,
                false,
            ),
            "",
        ),
        It::Refused(command) => (
            tool(
                "Bash",
                format!(r#"{{"command":"{command}"}}"#),
                ToolState::Denied,
                false,
            ),
            "",
        ),
        It::Edit(path) => (
            tool(
                "Edit",
                format!(r#"{{"file_path":"{path}","old_string":"a","new_string":"b"}}"#),
                ToolState::Succeeded,
                false,
            ),
            "",
        ),
        It::Subagent(description) => (
            tool(
                "Agent",
                format!(r#"{{"description":"{description}","prompt":"go"}}"#),
                ToolState::Succeeded,
                false,
            ),
            "",
        ),
        It::Turn => panic!("a turn's end is its record, not an item"),
    };
    Item {
        key: format!("k{order}"),
        order,
        revision: order,
        text: text.into(),
        kind: Kind::Claude as i32,
        body: wire::ClaudeItem { kind: Some(kind) }.encode_to_vec(),
        at_ms: order as i64 * 1_000,
        ..Item::default()
    }
}

pub(crate) fn session(items: &[It]) -> SessionState {
    session_from(1, 200, items)
}

/// A session whose window holds `items` from order `first`, under `cap`:
/// from past order one, older history exists below it.
pub(crate) fn session_from(first: u64, cap: usize, items: &[It]) -> SessionState {
    let agent = wire::Agent {
        agent_id: b"agent".to_vec(),
        host_id: b"host".to_vec(),
        kind: Kind::Claude as i32,
        lifecycle: wire::Lifecycle::Live as i32,
        status: wire::AgentStatus::in_phase(Phase::Working),
        incarnation: 1,
        ..wire::Agent::default()
    };
    let mut state = SessionState::new(agent, cap);
    state.update(Msg::Connection(ui_state::Connection::Live));
    state.update(event(
        session_event::Of::Snapshot(wire::Snapshot::default()),
    ));
    // Every item is the one turn's; It::Turn ends it.
    let mut order = first;
    for it in items {
        if matches!(it, It::Turn) {
            state.update(event(session_event::Of::Turn(wire::TurnEntry {
                turn: Some(wire::Turn {
                    id: 1,
                    first_order: first,
                    last_order: order - 1,
                    started_at_ms: first as i64 * 1_000,
                    ended_at_ms: Some(order as i64 * 1_000),
                    outcome: wire::TurnOutcome::Completed as i32,
                    ..wire::Turn::default()
                }),
                shown: Vec::new(),
            })));
            continue;
        }
        let mut item = item(order, it);
        item.turn = 1;
        state.update(event(session_event::Of::Item(item)));
        order += 1;
    }
    state.update(event(session_event::Of::CaughtUp(wire::CaughtUp {
        revision: 0,
    })));
    state
}

/// The rows the feed draws with the runs `open` holds a step of opened.
fn rows(state: &SessionState, open: &HashSet<Key>) -> Vec<Row> {
    crate::support::rows_with(state, open)
}

fn run_at(state: &SessionState, order: u64) -> Option<Run> {
    crate::support::all_rows(state)
        .into_iter()
        .find(|row| row.order == order)
        .and_then(|row| row.run)
}

fn at(state: &SessionState, order: u64) -> Run {
    run_at(state, order).unwrap_or_else(|| panic!("no run at {order}"))
}

/// Where the item at `order` draws with no run opened; None when its run
/// folds it away.
fn placed(state: &SessionState, order: u64) -> Option<Placement> {
    rows(state, &HashSet::new())
        .into_iter()
        .find(|row| row.order == order)
        .map(|row| row.placement)
}

/// The step at `order` stays in view as a failure its turn left unfixed.
fn kept(state: &SessionState, order: u64) -> bool {
    matches!(
        placed(state, order),
        Some(Placement::Kept | Placement::Folded { kept: true, .. })
    )
}

/// The orders of the items that draw with the runs `open` holds a step of
/// opened: a turn's line is no item's.
fn shown(state: &SessionState, open: &HashSet<Key>) -> Vec<u64> {
    rows(state, open)
        .into_iter()
        .filter(|row| !matches!(row.kind, app_core::RowKind::TurnLine(_)))
        .map(|row| row.order)
        .collect()
}

#[test]
fn text_splits_a_turn_into_runs_stated_on_every_row() {
    let state = session(&[
        It::Prompt("fix it"),
        It::Read("a.rs"),
        It::Think,
        It::Read("b.rs"),
        It::Say("found it"),
        It::Edit("a.rs"),
        It::Run("just test", 0),
        It::Say("done"),
        It::Turn,
    ]);
    // Thinking passes through the first run without ending it.
    for order in 2..=4 {
        let run = at(&state, order);
        assert_eq!((run.last.as_str(), run.steps), ("k4", 2));
        assert!(!run.live);
    }
    assert_eq!(placed(&state, 2), None, "the run folds to its newest step");
    assert_eq!(
        placed(&state, 4),
        Some(Placement::Folded {
            counts: RunCounts {
                reads: 2,
                ..RunCounts::default()
            },
            clauses: vec![app_core::RunClause {
                kind: app_core::RunClauseKind::Reads,
                count: app_core::RunCount::Exact(2),
                of: None,
            }],
            kept: false,
        })
    );
    assert!(at(&state, 4).is_last());
    assert_eq!(at(&state, 2).recent, Some(1));

    assert_eq!(
        (at(&state, 6).last.as_str(), at(&state, 6).steps),
        ("k7", 2)
    );
    let Some(Placement::Folded { counts, .. }) = placed(&state, 7) else {
        panic!("{:?}", placed(&state, 7));
    };
    assert_eq!((counts.edits, counts.commands), (1, 1));

    // Text and prompts are in no run.
    for order in [1, 5, 8] {
        assert_eq!(run_at(&state, order), None, "order {order}");
    }
}

#[test]
fn a_run_at_the_head_is_live_and_shows_its_newest_step_under_what_the_rest_did() {
    let state = session(&[
        It::Prompt("go"),
        It::Say("on it"),
        It::Read("a.rs"),
        It::Read("b.rs"),
        It::Think,
        It::Read("a.rs"),
        It::Run("just lint", 0),
    ]);
    assert!(at(&state, 7).live);
    assert_eq!(
        (
            at(&state, 3).recent,
            at(&state, 6).recent,
            at(&state, 7).recent
        ),
        (None, Some(1), Some(0))
    );
    let none = HashSet::new();
    assert_eq!(
        shown(&state, &none),
        vec![1, 2, 7],
        "only the newest step shows while it runs"
    );
    assert_eq!(
        placed(&state, 7),
        Some(Placement::Under {
            counts: RunCounts {
                reads: 2,
                ..RunCounts::default()
            },
            clauses: vec![app_core::RunClause {
                kind: app_core::RunClauseKind::Reads,
                count: app_core::RunCount::Exact(2),
                of: None,
            }],
            open: false,
        }),
        "the line above it says what the rest did, a file read twice once"
    );
}

#[test]
fn a_live_run_shows_every_step_still_running() {
    let state = session(&[
        It::Prompt("go"),
        It::Running("just test"),
        It::Read("a.rs"),
        It::Running("just lint"),
        It::Read("b.rs"),
    ]);
    let none = HashSet::new();
    assert_eq!(
        shown(&state, &none),
        vec![1, 2, 4, 5],
        "calls running side by side all show, and the newest"
    );
    assert_eq!(
        placed(&state, 2),
        Some(Placement::Under {
            counts: RunCounts {
                reads: 1,
                ..RunCounts::default()
            },
            clauses: vec![app_core::RunClause {
                kind: app_core::RunClauseKind::Reads,
                count: app_core::RunCount::Exact(1),
                of: None,
            }],
            open: false,
        }),
        "the oldest step shown carries what the hidden ones did"
    );
    assert_eq!(placed(&state, 4), Some(Placement::Own));
}

#[test]
fn a_live_run_showing_every_step_has_no_line_above_it() {
    let state = session(&[It::Prompt("go"), It::Run("just lint", 0)]);
    assert_eq!(placed(&state, 2), Some(Placement::Own));
}

#[test]
fn a_finished_run_shows_nothing_live() {
    let state = session(&[
        It::Prompt("go"),
        It::Read("a.rs"),
        It::Running("just lint"),
        It::Say("waiting on lint"),
    ]);
    assert!(!at(&state, 3).live, "text ended the run");
    assert!(matches!(
        placed(&state, 3),
        Some(Placement::Folded { kept: false, .. })
    ));
}

#[test]
fn a_run_counts_each_file_once() {
    let state = session(&[
        It::Prompt("go"),
        It::Edit("a.rs"),
        It::Edit("a.rs"),
        It::Edit("b.rs"),
        It::Read("a.rs"),
        It::Say("done"),
    ]);
    assert_eq!(
        placed(&state, 5),
        Some(Placement::Folded {
            counts: RunCounts {
                edits: 2,
                reads: 1,
                ..RunCounts::default()
            },
            clauses: vec![
                app_core::RunClause {
                    kind: app_core::RunClauseKind::Reads,
                    count: app_core::RunCount::Exact(1),
                    of: None,
                },
                app_core::RunClause {
                    kind: app_core::RunClauseKind::Edits,
                    count: app_core::RunCount::Exact(2),
                    of: None,
                },
            ],
            kept: false,
        })
    );
}

#[test]
fn a_folded_run_keeps_its_newest_step_and_a_failure_left_unresolved() {
    let state = session(&[
        It::Prompt("check"),
        It::Read("docs/a.md"),
        It::Run("just docs-check", 1),
        It::Read("docs/b.md"),
        It::Say("one broken link"),
        It::Turn,
    ]);
    assert_eq!(placed(&state, 3), Some(Placement::Kept));
    assert_eq!(placed(&state, 2), None);
    let none = HashSet::new();
    assert_eq!(shown(&state, &none), vec![1, 3, 4, 5]);
    // Opened by any step of it, every step shows.
    let open: HashSet<Key> = ["k3".to_owned()].into();
    assert_eq!(shown(&state, &open), vec![1, 2, 3, 4, 5]);
}

#[test]
fn a_failure_redone_in_the_turn_is_resolved_and_one_left_is_not() {
    // The lint fails, the edit fixes it, the rerun passes.
    let fixed = session(&[
        It::Prompt("tidy"),
        It::Run("just lint", 1),
        It::Edit("a.rs"),
        It::Run("just lint", 0),
        It::Say("clean"),
        It::Turn,
    ]);
    assert!(!kept(&fixed, 2));

    // The check fails and the agent says so and stops; until the turn
    // ends, the agent may still fix it.
    let left = [
        It::Prompt("check"),
        It::Run("just docs-check", 1),
        It::Say("one broken link"),
        It::Turn,
    ];
    assert!(!kept(&session(&left[..3]), 2));
    // The newest step of its run, it stays under the run's line.
    assert!(matches!(
        placed(&session(&left), 2),
        Some(Placement::Folded { kept: true, .. })
    ));

    // A rerun in a later run of the same turn still resolves it.
    let later = session(&[
        It::Prompt("check"),
        It::Run("just docs-check", 1),
        It::Say("fixing the link"),
        It::Edit("docs/a.md"),
        It::Run("just docs-check", 0),
        It::Say("fixed"),
        It::Turn,
    ]);
    assert!(!kept(&later, 2));
}

/// The held orders that draw with the runs `open` holds opened.
fn shown_open(state: &SessionState, open: &HashSet<Key>) -> Vec<u64> {
    shown(state, open)
}

#[test]
fn an_opened_run_stays_open_as_older_steps_page_in_below_it() {
    let mut steps: Vec<It> = (0..10).map(|_| It::Read("a.rs")).collect();
    steps.extend([It::Say("found it"), It::Turn]);
    let mut state = session_from(50, 200, &steps);
    assert!(at(&state, 55).open_below);
    let mut open = HashSet::new();
    toggle_run(&state, &"k55".to_owned(), &mut open);
    assert_eq!(
        open,
        ["k59".to_owned()].into(),
        "opening holds the newest step"
    );
    assert_eq!(shown_open(&state, &open), (50..=60).collect::<Vec<_>>());

    // Older steps of the same run page in below: its oldest step moves,
    // and the run stays open with every step drawn.
    let epoch = state.epoch();
    state.update(Msg::Entries {
        entries: crate::support::item_entries(
            (40..50)
                .rev()
                .map(|order| item(order, &It::Read("b.rs")))
                .collect(),
        ),
        exhausted: false,
        epoch,
    });
    assert_eq!(at(&state, 59).steps, 20);
    assert!(run_is_open(&state, 45, &open));
    assert_eq!(shown_open(&state, &open), (40..=60).collect::<Vec<_>>());

    // Closing forgets the hold, whichever step it is closed from.
    toggle_run(&state, &"k40".to_owned(), &mut open);
    assert!(open.is_empty());
    assert_eq!(shown_open(&state, &open), vec![59, 60]);
}

/// A run's placement says whether the reader opened it, so a client draws
/// the run's line open or folded from the row alone.
#[test]
fn a_runs_placement_says_whether_it_is_open() {
    let state = session(&[
        It::Prompt("fix it"),
        It::Read("a.rs"),
        It::Read("b.rs"),
        It::Say("done"),
        It::Read("c.rs"),
        It::Turn,
    ]);
    let placements = |open: &HashSet<Key>| -> Vec<(u64, Placement)> {
        rows(&state, open)
            .into_iter()
            .filter(|row| row.run.is_some())
            .map(|row| (row.order, row.placement))
            .collect()
    };
    let folded = |reads: u32| Placement::Folded {
        counts: RunCounts {
            reads,
            ..RunCounts::default()
        },
        clauses: vec![app_core::RunClause {
            kind: app_core::RunClauseKind::Reads,
            count: app_core::RunCount::Exact(reads),
            of: None,
        }],
        kept: false,
    };
    let mut open = HashSet::new();
    assert_eq!(placements(&open), vec![(3, folded(2)), (5, folded(1))]);
    toggle_run(&state, &"k2".to_owned(), &mut open);
    assert_eq!(
        placements(&open),
        vec![
            (
                2,
                Placement::Under {
                    counts: RunCounts {
                        reads: 2,
                        ..RunCounts::default()
                    },
                    clauses: vec![app_core::RunClause {
                        kind: app_core::RunClauseKind::Reads,
                        count: app_core::RunCount::Exact(2),
                        of: None,
                    }],
                    open: true,
                }
            ),
            (3, Placement::Own),
            (5, folded(1)),
        ]
    );
}

#[test]
fn an_opened_run_stays_open_while_the_window_trims_its_oldest_steps() {
    const CAP: usize = 20;
    let mut items = vec![It::Prompt("go")];
    items.extend((0..10).map(|_| It::Read("a.rs")));
    let mut state = session_from(1, CAP, &items);
    let mut fold = FoldState::default();
    toggle_run(&state, &"k2".to_owned(), &mut fold.runs);
    for order in 12..=80 {
        state.update(event(session_event::Of::Item(item(
            order,
            &It::Read("a.rs"),
        ))));
        settle_fold(&state, &mut fold);
        assert!(run_is_open(&state, order, &fold.runs), "after step {order}");
        let oldest = state.transcript().oldest_held().unwrap();
        assert_eq!(
            shown_open(&state, &fold.runs),
            (oldest..=order).collect::<Vec<_>>(),
            "every held step draws after step {order}"
        );
    }
    let oldest = state.transcript().oldest_held().unwrap();
    assert!(oldest > 60, "the window trimmed the run's oldest steps");
    assert_eq!(
        fold.runs,
        ["k80".to_owned()].into(),
        "held by its newest step"
    );
}

#[test]
fn a_command_carries_what_the_agent_said_it_is_for() {
    let state = session(&[
        It::Prompt("go"),
        It::Described("just premerge", "Run the quick checks"),
        It::Run("just lint", 0),
    ]);
    let descriptions: Vec<String> = crate::support::all_rows(&state)
        .into_iter()
        .filter_map(|row| match row.kind {
            app_core::RowKind::Command { description, .. } => Some(description),
            _ => None,
        })
        .collect();
    assert_eq!(descriptions, ["Run the quick checks", ""]);
}

/// The prompt an agent was resumed with after the machine restarted under
/// its turn is nobody's message: it draws as the line saying the agent
/// carried on, and a prompt the person sent still draws as theirs.
#[test]
fn a_continuation_after_a_restart_draws_as_its_line_not_as_a_prompt() {
    let mut state = session(&[It::Prompt("fix it"), It::Say("on it")]);
    let mut continued = item(3, &It::Prompt("carry on"));
    continued.body = wire::ClaudeItem {
        kind: Some(wire::claude_item::Kind::Prompt(wire::Prompt {
            continuation: true,
            ..Default::default()
        })),
    }
    .encode_to_vec();
    state.update(event(session_event::Of::Item(continued)));
    let kinds: Vec<app_core::RowKind> = crate::support::all_rows(&state)
        .into_iter()
        .map(|row| row.kind)
        .collect();
    assert!(
        matches!(&kinds[0], app_core::RowKind::Prompt { .. }),
        "{kinds:?}"
    );
    assert!(
        matches!(
            kinds.last(),
            Some(app_core::RowKind::Boundary { kind: wire::BoundaryKind::Resumed, cause })
                if cause == app_core::CONTINUED_WORDS
        ),
        "{kinds:?}"
    );
}

#[test]
fn a_refused_command_is_counted_as_denied_and_not_as_run() {
    let state = session(&[
        It::Run("ls", 0),
        It::Refused("rm -rf out"),
        It::Say("kept it"),
    ]);
    let Some(Placement::Folded { counts, .. }) = placed(&state, 2) else {
        panic!("{:?}", placed(&state, 2));
    };
    assert_eq!((counts.commands, counts.denied), (1, 1), "{counts:?}");
}
