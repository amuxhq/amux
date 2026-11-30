//! Runs: tool steps between two pieces of the agent's text, stated on every
//! row of the run, counted by what they did, live while the agent is still
//! at them, keeping in view the failures a finished turn left unresolved,
//! and folded, hidden or shown whole as the client chooses.

use std::collections::HashSet;

use prost::Message;
use ui_state::{Key, Msg, SessionState};
use ui_view::{Row, Run, RunCounts, ToolRows, keep_open_runs, run_is_open, toggle_run};
use wire::{Item, Kind, Phase, SessionEvent, ToolClass, ToolState, session_event};

pub(crate) fn event(of: session_event::Of) -> Msg {
    Msg::Event(SessionEvent { of: Some(of) })
}

/// What one authored item is.
pub(crate) enum It {
    Prompt(&'static str),
    Say(&'static str),
    Think,
    Read(&'static str),
    Run(&'static str, i32),
    /// A command and what the agent said it is for.
    Described(&'static str, &'static str),
    Running(&'static str),
    Edit(&'static str),
    Subagent(&'static str),
    /// Not an item: the turn the items before it make ends here, as its
    /// record says.
    Turn,
}

pub(crate) fn item(order: u64, it: &It) -> Item {
    use wire::claude_item::Kind as K;
    let tool = |name: &str, input: String, state: ToolState, reads: bool, exit: Option<i32>| {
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
            exit_code: exit,
            ..Default::default()
        })
    };
    let (kind, text) = match it {
        It::Prompt(words) => (K::Prompt(wire::Prompt::default()), *words),
        It::Say(words) => (K::Message(wire::Text { complete: true }), *words),
        It::Think => (K::Thinking(wire::Thinking { complete: true }), "hm"),
        It::Read(path) => (
            tool(
                "Read",
                format!(r#"{{"file_path":"{path}"}}"#),
                ToolState::Succeeded,
                true,
                None,
            ),
            "",
        ),
        It::Run(command, exit) => (
            tool(
                "Bash",
                format!(r#"{{"command":"{command}"}}"#),
                ToolState::Succeeded,
                false,
                Some(*exit),
            ),
            "",
        ),
        It::Described(command, description) => (
            tool(
                "Bash",
                format!(r#"{{"command":"{command}","description":"{description}"}}"#),
                ToolState::Succeeded,
                false,
                Some(0),
            ),
            "",
        ),
        It::Running(command) => (
            tool(
                "Bash",
                format!(r#"{{"command":"{command}"}}"#),
                ToolState::Running,
                false,
                None,
            ),
            "",
        ),
        It::Edit(path) => (
            tool(
                "Edit",
                format!(r#"{{"file_path":"{path}","old_string":"a","new_string":"b"}}"#),
                ToolState::Succeeded,
                false,
                None,
            ),
            "",
        ),
        It::Subagent(description) => (
            tool(
                "Agent",
                format!(r#"{{"description":"{description}","prompt":"go"}}"#),
                ToolState::Succeeded,
                false,
                None,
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
        kind: Kind::ClaudeSdk as i32,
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
        kind: Kind::ClaudeSdk as i32,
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

fn rows(state: &SessionState, tools: ToolRows) -> Vec<Row> {
    crate::support::all_rows(state, tools)
}

fn run_at(state: &SessionState, order: u64) -> Option<Run> {
    rows(state, ToolRows::ShowAll)
        .into_iter()
        .find(|row| row.order == order)
        .and_then(|row| row.run)
}

fn at(state: &SessionState, order: u64) -> Run {
    run_at(state, order).unwrap_or_else(|| panic!("no run at {order}"))
}

/// The orders that draw under `tools`.
fn shown(state: &SessionState, tools: ToolRows) -> Vec<u64> {
    rows(state, tools)
        .into_iter()
        .filter(|row| !row.collapsed)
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
        assert_eq!(
            (run.first.as_str(), run.last.as_str(), run.steps),
            ("k2", "k4", 2)
        );
        assert!(!run.live);
    }
    assert_eq!(at(&state, 2).counts, None, "counts sit on the newest step");
    assert_eq!(
        at(&state, 4).counts,
        Some(RunCounts {
            reads: 2,
            ..RunCounts::default()
        })
    );
    assert!(at(&state, 4).is_last());
    assert_eq!(at(&state, 2).recent, Some(1));

    let second = at(&state, 7);
    assert_eq!((second.first.as_str(), second.steps), ("k6", 2));
    let counts = second.counts.unwrap();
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
    let run = at(&state, 7);
    assert!(run.live);
    assert!(!run.unresolved_failure, "the turn has not ended");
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
        shown(&state, ToolRows::Collapse { open: &none }),
        vec![1, 2, 7],
        "only the newest step shows while it runs"
    );
    assert!(run.live_shown && !at(&state, 6).live_shown);
    assert_eq!(
        run.hidden,
        Some(RunCounts {
            reads: 2,
            ..RunCounts::default()
        }),
        "the line above it says what the rest did, a file read twice once"
    );
    assert_eq!(at(&state, 3).hidden, None, "only on the step it heads");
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
        shown(&state, ToolRows::Collapse { open: &none }),
        vec![1, 2, 4, 5],
        "calls running side by side all show, and the newest"
    );
    assert_eq!(
        at(&state, 2).hidden,
        Some(RunCounts {
            reads: 1,
            ..RunCounts::default()
        }),
        "the oldest step shown carries what the hidden ones did"
    );
    assert_eq!(at(&state, 4).hidden, None);
}

#[test]
fn a_live_run_showing_every_step_has_no_line_above_it() {
    let state = session(&[It::Prompt("go"), It::Run("just lint", 0)]);
    let run = at(&state, 2);
    assert!(run.live_shown);
    assert_eq!(run.hidden, None);
}

#[test]
fn a_finished_run_shows_nothing_live() {
    let state = session(&[
        It::Prompt("go"),
        It::Read("a.rs"),
        It::Running("just lint"),
        It::Say("waiting on lint"),
    ]);
    assert!(!at(&state, 3).live_shown, "text ended the run");
    assert_eq!(at(&state, 3).hidden, None);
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
        at(&state, 5).counts,
        Some(RunCounts {
            edits: 2,
            reads: 1,
            ..RunCounts::default()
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
    assert!(at(&state, 3).unresolved_failure);
    assert!(!at(&state, 2).unresolved_failure);
    let none = HashSet::new();
    assert_eq!(
        shown(&state, ToolRows::Collapse { open: &none }),
        vec![1, 3, 4, 5]
    );
    // Opened by any step of it, every step shows.
    let open: HashSet<Key> = ["k3".to_owned()].into();
    assert_eq!(
        shown(&state, ToolRows::Collapse { open: &open }),
        vec![1, 2, 3, 4, 5]
    );
    // Hidden, only the failure stays.
    assert_eq!(shown(&state, ToolRows::Hide), vec![1, 3, 5]);
    assert_eq!(shown(&state, ToolRows::ShowAll), vec![1, 2, 3, 4, 5]);
}

#[test]
fn hidden_steps_include_a_subagent_call() {
    let state = session(&[
        It::Prompt("look"),
        It::Read("a.rs"),
        It::Subagent("survey the docs"),
        It::Say("done"),
        It::Turn,
    ]);
    assert_eq!(shown(&state, ToolRows::Hide), vec![1, 4]);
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
    assert!(!at(&fixed, 2).unresolved_failure);

    // The check fails and the agent says so and stops; until the turn
    // ends, the agent may still fix it.
    let left = [
        It::Prompt("check"),
        It::Run("just docs-check", 1),
        It::Say("one broken link"),
        It::Turn,
    ];
    assert!(!at(&session(&left[..3]), 2).unresolved_failure);
    assert!(at(&session(&left), 2).unresolved_failure);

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
    assert!(!at(&later, 2).unresolved_failure);
}

/// The held orders that draw with the runs `open` holds opened.
fn shown_open(state: &SessionState, open: &HashSet<Key>) -> Vec<u64> {
    shown(state, ToolRows::Collapse { open })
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
    state.update(Msg::Page {
        items: (40..50)
            .rev()
            .map(|order| item(order, &It::Read("b.rs")))
            .collect(),
        exhausted: false,
        epoch,
    });
    let run = at(&state, 59);
    assert_eq!((run.first.as_str(), run.steps), ("k40", 20));
    assert!(run_is_open(&state, 45, &open));
    assert_eq!(shown_open(&state, &open), (40..=60).collect::<Vec<_>>());

    // Closing forgets the hold, whichever step it is closed from.
    toggle_run(&state, &"k40".to_owned(), &mut open);
    assert!(open.is_empty());
    assert_eq!(shown_open(&state, &open), vec![59, 60]);
}

/// Every row of a run says whether the reader opened it, so a client
/// draws the run's header open or folded from the row alone.
#[test]
fn each_row_of_a_run_says_whether_it_is_open() {
    let state = session(&[
        It::Prompt("fix it"),
        It::Read("a.rs"),
        It::Read("b.rs"),
        It::Say("done"),
        It::Read("c.rs"),
        It::Turn,
    ]);
    let opened = |open: &HashSet<Key>| -> Vec<(u64, bool)> {
        rows(&state, ToolRows::Collapse { open })
            .into_iter()
            .filter_map(|row| Some((row.order, row.run?.open)))
            .collect()
    };
    let mut open = HashSet::new();
    assert!(opened(&open).iter().all(|(_, open)| !open));
    toggle_run(&state, &"k2".to_owned(), &mut open);
    assert_eq!(opened(&open), vec![(2, true), (3, true), (5, false)]);
    assert!(
        rows(&state, ToolRows::ShowAll)
            .iter()
            .all(|row| row.run.as_ref().is_none_or(|run| !run.open)),
        "a view that does not fold opens nothing"
    );
}

#[test]
fn an_opened_run_stays_open_while_the_window_trims_its_oldest_steps() {
    const CAP: usize = 20;
    let mut items = vec![It::Prompt("go")];
    items.extend((0..10).map(|_| It::Read("a.rs")));
    let mut state = session_from(1, CAP, &items);
    let mut open = HashSet::new();
    toggle_run(&state, &"k2".to_owned(), &mut open);
    for order in 12..=80 {
        state.update(event(session_event::Of::Item(item(
            order,
            &It::Read("a.rs"),
        ))));
        keep_open_runs(&state, &mut open);
        assert!(run_is_open(&state, order, &open), "after step {order}");
        let oldest = state.transcript().oldest_held().unwrap();
        assert_eq!(
            shown_open(&state, &open),
            (oldest..=order).collect::<Vec<_>>(),
            "every held step draws after step {order}"
        );
    }
    let oldest = state.transcript().oldest_held().unwrap();
    assert!(oldest > 60, "the window trimmed the run's oldest steps");
    assert_eq!(open, ["k80".to_owned()].into(), "held by its newest step");
}

#[test]
fn a_command_carries_what_the_agent_said_it_is_for() {
    let state = session(&[
        It::Prompt("go"),
        It::Described("just premerge", "Run the quick checks"),
        It::Run("just lint", 0),
    ]);
    let descriptions: Vec<String> = rows(&state, ToolRows::ShowAll)
        .into_iter()
        .filter_map(|row| match row.kind {
            ui_view::RowKind::Command { description, .. } => Some(description),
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
            continued: true,
        })),
    }
    .encode_to_vec();
    state.update(event(session_event::Of::Item(continued)));
    let kinds: Vec<ui_view::RowKind> = rows(&state, ToolRows::ShowAll)
        .into_iter()
        .map(|row| row.kind)
        .collect();
    assert!(
        matches!(&kinds[0], ui_view::RowKind::Prompt { .. }),
        "{kinds:?}"
    );
    assert!(
        matches!(
            kinds.last(),
            Some(ui_view::RowKind::Boundary { kind: wire::BoundaryKind::Resumed, cause })
                if cause == ui_view::CONTINUED_WORDS
        ),
        "{kinds:?}"
    );
}
