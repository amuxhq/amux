//! What the host was last handed of a chat, so the next delta carries only
//! what moved.

use std::collections::HashSet;

use ui_state::Key;
use ui_view::{AskCard, ChatAgents, Feed, Overview, Row, SettingsView};

use crate::values::{ChatFrame, KeysMoved};

/// Each field is None until it was first handed over.
#[derive(Default)]
pub(crate) struct Sent {
    /// The feed the host holds.
    feed: Option<Feed>,
    /// With the clock taken out: see [`drawn`].
    frame: Option<ChatFrame>,
    ask: Option<Option<AskCard>>,
    overview: Option<Overview>,
    settings: Option<SettingsView>,
    agents: Option<ChatAgents>,
}

impl Sent {
    /// How the chat's rows moved since the feed was last handed over,
    /// and the rows that go with the move: every row new to the host, and
    /// every row it holds whose content moved. Nothing moved is None and no
    /// rows; a reload, or the first feed, hands every row over.
    pub(crate) fn feed_moved(
        &mut self,
        feed: Feed,
        reloaded: bool,
    ) -> (Option<KeysMoved>, Vec<Row>) {
        let held = match self.feed.take() {
            Some(held) if !reloaded => held,
            _ => {
                let ids = feed.rows.iter().map(|row| row.id.clone()).collect();
                let rows = feed.rows.clone();
                self.feed = Some(feed);
                return (Some(KeysMoved::Reload(ids)), rows);
            }
        };
        let changes = ui_view::feed_changes(&held, &feed);
        let wanted: HashSet<&Key> = changes
            .splices
            .iter()
            .flat_map(|splice| &splice.inserted)
            .chain(&changes.changed)
            .collect();
        let rows = feed
            .rows
            .iter()
            .filter(|row| wanted.contains(&row.id))
            .cloned()
            .collect();
        let moved = (!changes.splices.is_empty()).then_some(KeysMoved::Splices(changes.splices));
        self.feed = Some(feed);
        (moved, rows)
    }

    /// The frame when it moved other than with the clock.
    pub(crate) fn frame(&mut self, frame: ChatFrame) -> Option<ChatFrame> {
        moved(&mut self.frame, drawn(&frame)).then_some(frame)
    }

    pub(crate) fn ask(&mut self, card: Option<AskCard>) -> Option<Option<AskCard>> {
        moved(&mut self.ask, card.clone()).then_some(card)
    }

    pub(crate) fn overview(&mut self, overview: Overview) -> Option<Overview> {
        moved(&mut self.overview, overview.clone()).then_some(overview)
    }

    pub(crate) fn settings(&mut self, settings: SettingsView) -> Option<SettingsView> {
        moved(&mut self.settings, settings.clone()).then_some(settings)
    }

    pub(crate) fn agents(&mut self, agents: ChatAgents) -> Option<ChatAgents> {
        moved(&mut self.agents, agents.clone()).then_some(agents)
    }
}

/// Holds `now` and says whether it differs from what was held.
fn moved<T: PartialEq>(held: &mut Option<T>, now: T) -> bool {
    if held.as_ref() == Some(&now) {
        return false;
    }
    *held = Some(now);
    true
}

/// The frame as the screen draws it. A running activity's elapsed times
/// are read off the clock with every frame, so every frame differs; the
/// activity line counts from when the activity began, and the phone draws
/// no turn time, so a frame that moved only with the clock is not handed
/// over.
fn drawn(frame: &ChatFrame) -> ChatFrame {
    let mut frame = frame.clone();
    if let Some(activity) = frame.composer.activity.as_mut()
        && activity.since_ms > 0
    {
        activity.elapsed_ms = 0;
        activity.turn_elapsed_ms = 0;
    }
    frame
}

#[cfg(test)]
mod tests {
    use ui_state::SessionState;
    use wire::Kind;

    use super::*;

    /// A running activity's elapsed time moves with every frame; a frame
    /// that moved only with it is not handed over, unless the activity has
    /// no start to count from.
    #[test]
    fn a_frame_moved_only_by_the_clock_is_not_handed_over() {
        let agent = wire::Agent {
            agent_id: b"agent".to_vec(),
            kind: Kind::Codex as i32,
            ..wire::Agent::default()
        };
        let state = SessionState::new(agent, 3);
        let mut frame = crate::chat::frame(&state, 0, None);
        let activity = |since_ms, elapsed_ms| ui_state::Activity {
            kind: ui_state::ActivityKind::Working,
            since_ms,
            elapsed_ms,
            turn_elapsed_ms: elapsed_ms,
        };
        let mut sent = Sent::default();
        frame.composer.activity = Some(activity(1_000, 500));
        assert!(
            sent.frame(frame.clone()).is_some(),
            "the first frame is handed over"
        );
        frame.composer.activity = Some(activity(1_000, 900));
        assert!(sent.frame(frame.clone()).is_none(), "only the clock moved");
        frame.composer.activity = Some(activity(0, 1_200));
        assert!(sent.frame(frame.clone()).is_some());
        frame.composer.activity = Some(activity(0, 1_400));
        assert!(
            sent.frame(frame).is_some(),
            "without a start, the elapsed time is all there is"
        );
    }
}
