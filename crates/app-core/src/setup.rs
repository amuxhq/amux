//! The steps after amux is first opened.

use crate::kit::{Cx, ProfileId, Told};

/// What a person does to it.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum SetupAct {
    /// Holds the place of the first.
    Nothing,
}

#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct SetupView {}

#[derive(Debug, Default)]
pub struct Setup {}

impl Setup {
    pub fn act(&mut self, _profile: &ProfileId, _act: SetupAct, _cx: &mut Cx<'_>) {}

    pub fn settle(&mut self, _profile: &ProfileId, _shown: bool, _cx: &mut Cx<'_>) {}

    pub fn view(&self, _profile: &ProfileId, _told: &Told) -> SetupView {
        SetupView {}
    }
}
