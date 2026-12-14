//! What stands beside a chat: how its agent runs, its jobs, its subagents and its tool servers.

use std::collections::BTreeSet;

use crate::Tool;
use crate::kit::{ChatId, Cx, Told};

/// What a person does to it.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum CardAct {
    /// Holds the place of the first.
    Nothing,
}

#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct CardView {}

#[derive(Debug, Default)]
pub struct Card {}

impl Card {
    pub fn act(&mut self, _chat: &ChatId, _act: CardAct, _cx: &mut Cx<'_>) {}

    pub fn settle(&mut self, _chat: &ChatId, _tools: &BTreeSet<Tool>, _cx: &mut Cx<'_>) {}

    pub fn view(&self, _chat: &ChatId, _told: &Told) -> Option<CardView> {
        None
    }
}
