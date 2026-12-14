//! What the person's provider accounts have left, and what was used.

use crate::kit::{Cx, ProfileId, Told};

/// What a person does to it.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum UsageAct {
    /// Holds the place of the first.
    Nothing,
}

#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct UsageView {}

#[derive(Debug, Default)]
pub struct Usage {}

impl Usage {
    pub fn act(&mut self, _profile: &ProfileId, _act: UsageAct, _cx: &mut Cx<'_>) {}

    pub fn settle(&mut self, _profile: &ProfileId, _shown: bool, _cx: &mut Cx<'_>) {}

    pub fn view(&self, _profile: &ProfileId, _told: &Told) -> UsageView {
        UsageView {}
    }
}
