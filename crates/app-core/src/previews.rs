//! Pages an agent serves, opened from here.

use std::collections::BTreeSet;

use crate::Tool;
use crate::kit::{ChatId, Cx, Told};

/// What a person does to it.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum PreviewsAct {
    /// Holds the place of the first.
    Nothing,
}

#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct PreviewsView {}

#[derive(Debug, Default)]
pub struct Previews {}

impl Previews {
    pub fn act(&mut self, _chat: &ChatId, _act: PreviewsAct, _cx: &mut Cx<'_>) {}

    pub fn settle(&mut self, _chat: &ChatId, _tools: &BTreeSet<Tool>, _cx: &mut Cx<'_>) {}

    pub fn view(&self, _chat: &ChatId, _told: &Told) -> Option<PreviewsView> {
        None
    }
}
