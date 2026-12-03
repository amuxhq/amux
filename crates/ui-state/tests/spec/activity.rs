//! The activity line: derived from the newest items and the phase, with
//! when what it names began for a client's clock to count from.

use ui_state::{ActivityKind, SessionState};
use wire::{Kind, Phase, ToolState};

use crate::spec::harness::*;

fn working(kind: Kind) -> SessionState {
    let mut state = SessionState::new(agent(kind), CAP);
    apply_checked(
        &mut state,
        ev_snapshot(snapshot(kind, 1, Phase::Working, &[], &[])),
    );
    apply_checked(
        &mut state,
        ev_item(prompt(kind, 1, 1, "run the tests", b"p1")),
    );
    apply_checked(&mut state, caught_up(1));
    state
}

fn kind_since(state: &SessionState) -> (ActivityKind, i64) {
    let activity = state.activity().expect("an activity while working");
    (activity.kind, activity.since_ms)
}

#[test]
fn working_is_the_default_timed_from_the_turns_start() {
    for kind in KINDS {
        let state = working(kind);
        assert_eq!(kind_since(&state), (ActivityKind::Working, 1_000));
    }
}

#[test]
fn an_in_flight_tool_is_running_named_by_its_call() {
    for kind in KINDS {
        let mut state = working(kind);
        apply_checked(&mut state, ev_item(command(kind, 2, 2, ToolState::Running)));
        assert_eq!(
            kind_since(&state),
            (ActivityKind::Running { key: "k2".into() }, 2_000)
        );
        // The turn's own clock runs on under the call, from the prompt.
        assert_eq!(state.activity().unwrap().turn_since_ms, 1_000);
        apply_checked(
            &mut state,
            ev_item(command(kind, 2, 3, ToolState::Succeeded)),
        );
        assert_eq!(kind_since(&state).0, ActivityKind::Working);
    }
}

#[test]
fn an_open_thinking_block_is_thinking() {
    for kind in KINDS {
        let mut state = working(kind);
        apply_checked(
            &mut state,
            ev_item(item(kind, 2, 2, "", Body::Thinking { complete: false })),
        );
        assert_eq!(kind_since(&state).0, ActivityKind::Thinking);
        // A thinking row that lands complete stays on Working.
        apply_checked(
            &mut state,
            ev_item(item(kind, 2, 3, "", Body::Thinking { complete: true })),
        );
        assert_eq!(kind_since(&state).0, ActivityKind::Working);
    }
}

#[test]
fn a_parent_waiting_on_subagents_counts_them() {
    for kind in KINDS {
        let mut state = working(kind);
        for order in 2..=4 {
            let call = Body::Tool {
                name: "Task",
                state: ToolState::Running,
                explore: false,
                subagent: true,
            };
            apply_checked(&mut state, ev_item(item(kind, order, order, "", call)));
        }
        assert_eq!(kind_since(&state).0, ActivityKind::Subagents { count: 3 });
    }
}

#[test]
fn a_provider_retry_shows_its_attempt() {
    for kind in KINDS {
        let mut state = working(kind);
        apply_checked(
            &mut state,
            ev_item(item(
                kind,
                2,
                2,
                "",
                Body::Retry {
                    attempt: 2,
                    max: 10,
                },
            )),
        );
        assert_eq!(
            kind_since(&state).0,
            ActivityKind::Retrying {
                attempt: 2,
                max_attempts: 10,
                retry_at_ms: None
            }
        );
    }
}

#[test]
fn compacting_shows_until_the_compaction_lands() {
    let kind = Kind::Claude;
    let mut state = working(kind);
    apply_checked(&mut state, ev_item(item(kind, 2, 2, "", Body::Compacting)));
    assert_eq!(kind_since(&state).0, ActivityKind::Compacting);
}

#[test]
fn nothing_shows_unless_the_agent_works() {
    for kind in KINDS {
        for phase in [Phase::Idle, Phase::NeedsYou, Phase::Starting] {
            let mut state = SessionState::new(agent(kind), CAP);
            apply_checked(&mut state, ev_snapshot(snapshot(kind, 1, phase, &[], &[])));
            assert_eq!(state.activity(), None);
        }
        let mut state = working(kind);
        apply_checked(
            &mut state,
            ui_state::Msg::Entry(exited(agent(kind), wire::ExitCause::Killed)),
        );
        assert_eq!(state.activity(), None);
    }
}
