//! Answering what an agent asks: permissions, questions, plans and sign-ins.

use std::collections::BTreeSet;

use crate::Tool;
use crate::kit::{ChatId, Cx, Told};

/// What a person does to it.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum AsksAct {
    /// Holds the place of the first.
    Nothing,
}

#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct AsksView {}

#[derive(Debug, Default)]
pub struct Asks {}

impl Asks {
    pub fn act(&mut self, _chat: &ChatId, _act: AsksAct, _cx: &mut Cx<'_>) {}

    pub fn settle(&mut self, _chat: &ChatId, _tools: &BTreeSet<Tool>, _cx: &mut Cx<'_>) {}

    /// Whether one stands where the message would be written.
    pub fn covers(&self, _chat: &ChatId, _told: &Told) -> bool {
        false
    }

    pub fn view(&self, _chat: &ChatId, _told: &Told) -> Option<AsksView> {
        None
    }
}
