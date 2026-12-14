//! Shells in an agent's folder.

use std::collections::BTreeSet;

use crate::Tool;
use crate::kit::{ChatId, Cx, Told};

/// What a person does to it.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum TerminalsAct {
    /// Holds the place of the first.
    Nothing,
}

#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct TerminalsView {}

#[derive(Debug, Default)]
pub struct Terminals {}

impl Terminals {
    pub fn act(&mut self, _chat: &ChatId, _act: TerminalsAct, _cx: &mut Cx<'_>) {}

    pub fn settle(&mut self, _chat: &ChatId, _tools: &BTreeSet<Tool>, _cx: &mut Cx<'_>) {}

    pub fn view(&self, _chat: &ChatId, _told: &Told) -> Option<TerminalsView> {
        None
    }
}
