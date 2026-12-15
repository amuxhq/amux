//! Where a call goes: the connection for each address.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use app_core::kit::{Address, Failure, ProfileId};
use client::{Client, Conn, Installation, RpcError};
use tokio::sync::OnceCell;

use crate::failure;

pub(crate) struct Places {
    installation: Installation,
    /// Each profile's client, opened by the first call to it and kept: a
    /// client redials its socket, so it outlives a restart of the daemon.
    /// One that did not open is opened again by the next call.
    profiles: Mutex<HashMap<ProfileId, Arc<OnceCell<Client>>>>,
}

impl Places {
    pub fn new(installation: Installation) -> Self {
        Self {
            installation,
            profiles: Mutex::default(),
        }
    }

    pub async fn conn(&self, to: &Address) -> Result<Conn, Failure> {
        Ok(match to {
            Address::Installation => self.installation.door(),
            Address::Profile(profile) => self.profile(profile).await?.node(),
            Address::Host(profile, host) => self
                .profile(profile)
                .await?
                .carried_to(host)
                .map_err(failure::of_opening)?,
        })
    }

    pub async fn profile(&self, id: &ProfileId) -> Result<Client, Failure> {
        let cell = self
            .profiles
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(id.clone())
            .or_default()
            .clone();
        cell.get_or_try_init(|| self.open(id))
            .await
            .cloned()
            .map_err(failure::of_opening)
    }

    async fn open(&self, id: &ProfileId) -> Result<Client, RpcError> {
        let profiles = self.installation.list_profiles().await?;
        let Some(profile) = profiles.iter().find(|profile| profile.id == *id) else {
            return Err(RpcError::Refused(wire::Error::new(
                wire::ErrorCode::NotFound,
                "there is no such profile on this device",
            )));
        };
        self.installation.open_profile(profile).await
    }
}
