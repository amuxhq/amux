//! Starting an agent.

use crate::kit::{Cx, ProfileId, Told};

/// What a person does to it.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum NewAgentAct {
    /// Holds the place of the first.
    Nothing,
}

#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct NewAgentView {}

#[derive(Debug, Default)]
pub struct NewAgent {}

impl NewAgent {
    pub fn act(&mut self, _profile: &ProfileId, _act: NewAgentAct, _cx: &mut Cx<'_>) {}

    pub fn settle(&mut self, _profile: &ProfileId, _shown: bool, _cx: &mut Cx<'_>) {}

    pub fn view(&self, _profile: &ProfileId, _told: &Told) -> NewAgentView {
        NewAgentView {}
    }
}
