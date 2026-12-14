//! How amux behaves on this device.

use crate::kit::{Cx, Told};

/// What a person does to it.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum SettingsAct {
    /// Holds the place of the first.
    Nothing,
}

#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct SettingsView {}

#[derive(Debug, Default)]
pub struct Settings {}

impl Settings {
    pub fn act(&mut self, _act: SettingsAct, _cx: &mut Cx<'_>) {}

    pub fn settle(&mut self, _shown: bool, _cx: &mut Cx<'_>) {}

    pub fn view(&self, _told: &Told) -> SettingsView {
        SettingsView {}
    }
}
