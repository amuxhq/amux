//! Which row shows that the agent is at work.
//!
//! A chat shows one live line while its agent works. Where the newest row is
//! a step of that work, the row itself carries it: the step at work, or the
//! newest step while the agent gets to its next, so the mark moves down the
//! stream of steps instead of a second line standing under it saying the
//! same. Every client asks this one rule, so no two draw the live work in
//! different places.

use std::borrow::Borrow;

use serde::Serialize;
use ui_state::{Activity, ActivityKind, Key};

use crate::feed::rows::{Placement, Row, RowKind};
use crate::feed::subagents::GroupState;

/// The row that carries the live mark.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct LiveRow {
    pub row: Key,
    /// Whether the row counts the activity's time. False where the row's
    /// own work is over and only its mark says the agent goes on.
    pub timed: bool,
}

/// The row that carries `activity`, or None when the activity takes a line
/// of its own under the rows: where the newest thing is no step (the
/// person's message, the agent's words, a prompt still on its way), or the
/// activity says something no row does.
///
/// `newest` is the last row drawn, not counting the open ask's (its card
/// stands apart), and None while a prompt on its way stands under it.
/// `subagents` is how the agents the rows open stand: one waiting on the
/// person is said in words of its own.
pub fn live_row(
    activity: Option<&Activity>,
    newest: Option<&Row>,
    subagents: &GroupState,
) -> Option<LiveRow> {
    let activity = activity?;
    if let ActivityKind::Running { key } = &activity.kind {
        return Some(LiveRow {
            row: key.clone(),
            timed: true,
        });
    }
    let newest = newest.filter(|row| row.closing.is_none())?;
    let (carries, timed) = match activity.kind {
        ActivityKind::Thinking => (
            matches!(newest.kind, RowKind::Thinking { open: true, .. }) && draws_own_line(newest),
            true,
        ),
        ActivityKind::Working => (is_step(newest), false),
        ActivityKind::Subagents { .. } => (opens_agent(newest) && subagents.needs_you == 0, false),
        _ => (false, false),
    };
    carries.then(|| LiveRow {
        row: newest.id.clone(),
        timed,
    })
}

/// The newest of `rows` that [`live_row`] reads: the last, passing over the
/// open ask's own, and None while `landing` (a prompt on its way stands
/// under the rows).
pub fn newest_row<'a, R: Borrow<Row>>(
    rows: &'a [R],
    asked: Option<&str>,
    landing: bool,
) -> Option<&'a Row> {
    if landing {
        return None;
    }
    let mut rows = rows.iter().rev().map(Borrow::borrow);
    rows.find(|row| Some(row.id.as_str()) != asked)
}

/// Whether the row is drawn itself, not counted in a folded run's line.
fn draws_own_line(row: &Row) -> bool {
    !matches!(row.placement, Placement::Folded { kept: false, .. })
}

fn opens_agent(row: &Row) -> bool {
    row.group.is_some() || matches!(row.kind, RowKind::Subagent { .. } | RowKind::Child { .. })
}

/// Whether the row is a step of the agent's work, drawn with a glyph the
/// mark can stand in for.
fn is_step(row: &Row) -> bool {
    matches!(
        row.kind,
        RowKind::Thinking { .. }
            | RowKind::ToolCall { .. }
            | RowKind::Child { .. }
            | RowKind::FileChange { .. }
            | RowKind::Command { .. }
            | RowKind::Explore { .. }
            | RowKind::Asked { .. }
            | RowKind::Subagent { .. }
            | RowKind::Task { .. }
            | RowKind::Background { .. }
            | RowKind::AutoReview { .. }
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feed::rows::CallPhase;

    fn row(id: &str, kind: RowKind) -> Row {
        Row {
            id: id.to_owned(),
            order: 0,
            at_ms: 0,
            kind,
            run: None,
            placement: Placement::Own,
            decision: None,
            attention: false,
            opens: None,
            reads: None,
            group: None,
            closing: None,
        }
    }

    fn tool(id: &str) -> Row {
        row(
            id,
            RowKind::ToolCall {
                server: String::new(),
                tool: "Read".to_owned(),
                fact: String::new(),
                state: CallPhase::Succeeded,
                result: String::new(),
            },
        )
    }

    fn words(id: &str) -> Row {
        row(
            id,
            RowKind::Prose {
                text: Vec::new(),
                streaming: false,
                working_note: false,
            },
        )
    }

    fn thinking(id: &str, open: bool) -> Row {
        row(
            id,
            RowKind::Thinking {
                text: String::new(),
                open,
                duration_ms: None,
            },
        )
    }

    fn doing(kind: ActivityKind) -> Activity {
        Activity {
            kind,
            since_ms: 1,
            turn_since_ms: 1,
        }
    }

    fn live(row: &str, timed: bool) -> Option<LiveRow> {
        Some(LiveRow {
            row: row.to_owned(),
            timed,
        })
    }

    #[test]
    fn a_call_in_flight_carries_the_mark_and_its_time() {
        let running = doing(ActivityKind::Running { key: "call".into() });
        let newest = words("words");
        let free = GroupState::default();
        assert_eq!(
            live_row(Some(&running), Some(&newest), &free),
            live("call", true)
        );
        assert_eq!(live_row(Some(&running), None, &free), live("call", true));
    }

    #[test]
    fn between_steps_the_newest_step_keeps_the_mark_untimed() {
        let working = doing(ActivityKind::Working);
        let free = GroupState::default();
        assert_eq!(
            live_row(Some(&working), Some(&tool("read")), &free),
            live("read", false)
        );
        // After the agent's words, or under a prompt on its way, the
        // activity has a line of its own.
        assert_eq!(live_row(Some(&working), Some(&words("said")), &free), None);
        assert_eq!(live_row(Some(&working), None, &free), None);
    }

    #[test]
    fn open_thinking_is_said_once_by_its_own_row() {
        let thinking_now = doing(ActivityKind::Thinking);
        let free = GroupState::default();
        assert_eq!(
            live_row(Some(&thinking_now), Some(&thinking("think", true)), &free),
            live("think", true)
        );
        assert_eq!(
            live_row(
                Some(&thinking_now),
                Some(&thinking("thought", false)),
                &free
            ),
            None
        );
        let mut folded = thinking("think", true);
        folded.placement = Placement::Folded {
            counts: Default::default(),
            clauses: Vec::new(),
            kept: false,
        };
        assert_eq!(live_row(Some(&thinking_now), Some(&folded), &free), None);
    }

    #[test]
    fn a_subagent_waiting_on_the_person_is_said_in_words() {
        let waiting = doing(ActivityKind::Subagents { count: 2 });
        let opened = row(
            "opened",
            RowKind::Subagent {
                description: String::new(),
                continued: false,
                background: false,
                state: CallPhase::Succeeded,
                answer: String::new(),
                duration_ms: None,
            },
        );
        let free = GroupState::default();
        assert_eq!(
            live_row(Some(&waiting), Some(&opened), &free),
            live("opened", false)
        );
        let asking = GroupState {
            needs_you: 1,
            ..GroupState::default()
        };
        assert_eq!(live_row(Some(&waiting), Some(&opened), &asking), None);
    }

    #[test]
    fn a_closed_turn_or_other_activity_takes_its_own_line() {
        let free = GroupState::default();
        let mut closed = tool("read");
        closed.closing = Some(crate::feed::rows::TurnClosing {
            words: String::new(),
            failed: false,
        });
        assert_eq!(
            live_row(Some(&doing(ActivityKind::Working)), Some(&closed), &free),
            None
        );
        assert_eq!(
            live_row(
                Some(&doing(ActivityKind::Compacting)),
                Some(&tool("read")),
                &free
            ),
            None
        );
        assert_eq!(live_row(None, Some(&tool("read")), &free), None);
    }

    #[test]
    fn the_newest_row_passes_over_the_ask_and_yields_to_a_landing_prompt() {
        let rows = vec![tool("read"), words("ask")];
        assert_eq!(
            newest_row(&rows, Some("ask"), false).map(|row| row.id.as_str()),
            Some("read")
        );
        assert_eq!(
            newest_row(&rows, None, false).map(|row| row.id.as_str()),
            Some("ask")
        );
        assert!(newest_row(&rows, None, true).is_none());
    }
}
