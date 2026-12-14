//! Reading what an agent changed, and writing comments on it.

use std::collections::BTreeSet;

use crate::Tool;
use crate::composer::Comments;
use crate::kit::{ChatId, Cx, Told};

/// What a person does to it.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum ReviewAct {
    /// Holds the place of the first.
    Nothing,
}

#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct ReviewView {}

#[derive(Debug, Default)]
pub struct Review {
    /// The comments that wait, still being read while they have no
    /// attachment.
    pub waiting: Option<Comments>,
}

impl Review {
    pub fn act(&mut self, _chat: &ChatId, _act: ReviewAct, _cx: &mut Cx<'_>) {}

    pub fn settle(&mut self, _chat: &ChatId, _tools: &BTreeSet<Tool>, _cx: &mut Cx<'_>) {}

    /// The comments that go with the next message.
    pub fn comments(&self) -> Option<Comments> {
        self.waiting.clone()
    }

    pub fn view(&self, _chat: &ChatId, _told: &Told) -> Option<ReviewView> {
        None
    }
}
