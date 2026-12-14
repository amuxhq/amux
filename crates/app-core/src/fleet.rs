//! The list of agents, and what is done to one from it.

use crate::kit::{Cx, ProfileId, Told};

/// What a person does to it.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum FleetAct {
    /// Holds the place of the first.
    Nothing,
}

#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct FleetView {}

#[derive(Debug, Default)]
pub struct Fleet {}

impl Fleet {
    pub fn act(&mut self, _profile: &ProfileId, _act: FleetAct, _cx: &mut Cx<'_>) {}

    pub fn settle(&mut self, _profile: &ProfileId, _shown: bool, _cx: &mut Cx<'_>) {}

    pub fn view(&self, _profile: &ProfileId, _told: &Told) -> FleetView {
        FleetView {}
    }
}
