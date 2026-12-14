//! The profiles on this device, and signing in to one.

use wire::ByteKey;

use crate::kit::{Cx, ProfileId, Told};

/// What a person does to it.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum AccountsAct {
    Switch(ByteKey),
}

#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct AccountsView {
    pub current: Option<ByteKey>,
}

#[derive(Debug, Default)]
pub struct Accounts {
    current: Option<ProfileId>,
}

impl Accounts {
    /// The profile whose agents and devices are in front of the person.
    pub fn current(&self) -> Option<&ProfileId> {
        self.current.as_ref()
    }

    pub fn act(&mut self, act: AccountsAct, _cx: &mut Cx<'_>) {
        match act {
            AccountsAct::Switch(profile) => self.switch(profile.0),
        }
    }

    /// Puts a profile in front.
    pub fn switch(&mut self, profile: ProfileId) {
        self.current = Some(profile);
    }

    pub fn settle(&mut self, _shown: bool, _cx: &mut Cx<'_>) {}

    pub fn view(&self, _told: &Told) -> AccountsView {
        AccountsView {
            current: self.current.clone().map(ByteKey),
        }
    }
}
