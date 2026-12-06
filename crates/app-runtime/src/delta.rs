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
        let rows = if changes.splices.is_empty() {
            match changes.changed.as_slice() {
                [] => Vec::new(),
                [only] => feed
                    .rows
                    .iter()
                    .find(|row| row.id == *only)
                    .cloned()
                    .into_iter()
                    .collect(),
                changed => {
                    let wanted: HashSet<&Key> = changed.iter().collect();
                    feed.rows
                        .iter()
                        .filter(|row| wanted.contains(&row.id))
                        .cloned()
                        .collect()
                }
            }
        } else {
            let wanted: HashSet<&Key> = changes
                .splices
                .iter()
                .flat_map(|splice| &splice.inserted)
                .chain(&changes.changed)
                .collect();
            feed.rows
                .iter()
                .filter(|row| wanted.contains(&row.id))
                .cloned()
                .collect()
        };
        let moved = (!changes.splices.is_empty()).then_some(KeysMoved::Splices(changes.splices));
        self.feed = Some(feed);
        (moved, rows)
    }

    pub(crate) fn frame(&mut self, frame: ChatFrame) -> Option<ChatFrame> {
        moved(&mut self.frame, frame.clone()).then_some(frame)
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
