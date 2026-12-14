//! The devices this one is linked to, and linking another.

use crate::kit::{Cx, ProfileId, Told};

/// What a person does to it.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum DevicesAct {
    /// Holds the place of the first.
    Nothing,
}

#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct DevicesView {}

#[derive(Debug, Default)]
pub struct Devices {}

impl Devices {
    pub fn act(&mut self, _profile: &ProfileId, _act: DevicesAct, _cx: &mut Cx<'_>) {}

    pub fn settle(&mut self, _profile: &ProfileId, _shown: bool, _cx: &mut Cx<'_>) {}

    pub fn view(&self, _profile: &ProfileId, _told: &Told) -> DevicesView {
        DevicesView {}
    }
}
