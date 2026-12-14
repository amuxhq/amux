//! Asking whether a crash may be reported.

use crate::kit::{Cx, Told};

/// What a person does to it.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum CrashesAct {
    /// Holds the place of the first.
    Nothing,
}

#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct CrashesView {}

#[derive(Debug, Default)]
pub struct Crashes {}

impl Crashes {
    pub fn act(&mut self, _act: CrashesAct, _cx: &mut Cx<'_>) {}

    pub fn settle(&mut self, _cx: &mut Cx<'_>) {}

    pub fn view(&self, _told: &Told) -> Option<CrashesView> {
        None
    }
}
