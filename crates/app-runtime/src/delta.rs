//! What the host was last handed of a chat, so the next delta carries only
//! what moved.

use std::collections::HashSet;

use ui_state::Key;
use ui_view::{AskCard, ChatAgents, Feed, LiveRow, Overview, Row, SettingsView};

use crate::values::{ChatFrame, KeysMoved, MessageMark};

/// Each field is None until it was first handed over.
#[derive(Default)]
pub(crate) struct Sent {
    /// The feed the host holds.
    feed: Option<Feed>,
    frame: Option<ChatFrame>,
    ask: Option<Option<AskCard>>,
    live: Option<Option<LiveRow>>,
    overview: Option<Overview>,
    settings: Option<SettingsView>,
    agents: Option<ChatAgents>,
    marks: Vec<MessageMark>,
}

impl Sent {
    /// How the chat's rows moved since the feed was last handed over,
    /// and the rows that go with the move: every row new to the host, and
    /// every row it holds whose content moved. Nothing moved is None and no
    /// rows; a reload, or the first feed, hands every row over.
    ///
    /// A row in `touched` with an attachment goes too, though it reads as it
    /// did: an attachment's bytes landing, or failing to, changes nothing a
    /// row says, and being handed the row again is how the host hears of it.
    pub(crate) fn feed_moved(
        &mut self,
        feed: Feed,
        reloaded: bool,
        touched: &[Key],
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
        let mut changes = ui_view::feed_changes(&held, &feed);
        if !touched.is_empty() {
            let touched: HashSet<&Key> = touched.iter().collect();
            let attached = feed
                .rows
                .iter()
                .filter(|row| touched.contains(&row.id) && row.holds_attachment())
                .map(|row| row.id.clone());
            changes.changed.extend(attached);
            let mut seen = HashSet::new();
            changes.changed.retain(|key| seen.insert(key.clone()));
        }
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

    pub(crate) fn live(&mut self, live: Option<LiveRow>) -> Option<Option<LiveRow>> {
        moved(&mut self.live, live.clone()).then_some(live)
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

    /// The marks when they moved. A chat that has not said where its
    /// messages are has none, as it starts: the host draws the two alike.
    pub(crate) fn marks(&mut self, marks: Vec<MessageMark>) -> Option<Vec<MessageMark>> {
        if self.marks == marks {
            return None;
        }
        self.marks.clone_from(&marks);
        Some(marks)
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

#[cfg(test)]
mod tests {
    use ui_view::{AttachmentView, Placement, ProsePart, RowKind};

    use super::*;

    fn prompt(id: &str, text: Vec<ProsePart>) -> Row {
        Row {
            id: id.to_owned(),
            order: 0,
            at_ms: 0,
            kind: RowKind::Prompt {
                text,
                steered: false,
            },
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

    /// A picture's bytes landing leaves its row as it was, and the host,
    /// which drew a blank in the picture's place, must still hear of it.
    #[test]
    fn a_touched_row_with_an_attachment_is_handed_over_again() {
        let picture = ProsePart::Attachment(AttachmentView::Image(wire::BlobRef::default()));
        let feed = Feed {
            rows: vec![prompt("picture", vec![picture]), prompt("words", vec![])],
        };
        let touched = ["picture".to_owned(), "words".to_owned()];
        let mut sent = Sent::default();
        sent.feed_moved(feed.clone(), true, &[]);

        let (moved, rows) = sent.feed_moved(feed.clone(), false, &touched);
        assert!(moved.is_none());
        let ids: Vec<&str> = rows.iter().map(|row| row.id.as_str()).collect();
        assert_eq!(ids, ["picture"]);

        assert!(sent.feed_moved(feed, false, &[]).1.is_empty());
    }
}
