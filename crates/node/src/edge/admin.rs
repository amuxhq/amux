//! What a person does to a profile's edge through its socket: the account
//! the profile signs in with, and what the crate's tests and harnesses ask
//! of its pairing in process. Pairing itself is [`pairing`].

use std::sync::Arc;

use daemon_core::pairing::{OverSsh, PairFailure};
use daemon_core::payload::ClientRequest;
use daemon_core::trust::{Role, TrustChange};
use tonic::Status;

use super::Edge;
use super::account::Login;
use crate::account_service::OverHttps;
use crate::grpc::status;
use crate::runtime::ProfileRuntime;
use crate::{HostId, pairing};

impl Edge {
    /// The profile's runtime, whose core pairs and holds trust.
    pub(super) fn profile(&self) -> Result<Arc<ProfileRuntime>, Status> {
        self.runtime
            .upgrade()
            .ok_or_else(|| Status::failed_precondition("profile is unavailable"))
    }

    /// The amux this profile's agents and helpers run.
    pub(crate) fn amux_program(&self) -> Result<std::path::PathBuf, Status> {
        Ok(self.profile()?.launch().install_path)
    }

    /// The ask waiting here and whether a code is on show, now and on every
    /// change.
    pub(crate) fn pairing_status(
        &self,
    ) -> tokio::sync::watch::Receiver<daemon_core::pairing::PairingStatus> {
        self.pairing_status.clone()
    }

    /// Trusts a peer whose identity an SSH session carried.
    pub async fn pair_over_ssh(
        &self,
        peer: wire::PairingIdentity,
        over: OverSsh,
    ) -> Result<(), Status> {
        let paired = pairing::pair_over_ssh(self, peer, over).await;
        paired.map_err(status)
    }

    /// Forgets a paired host, and with `others_too` has every other paired
    /// host forget it as well.
    pub async fn unpair(&self, host_id: &[u8], others_too: bool) -> Result<(), Status> {
        let host_id = host_id.to_vec();
        let request = wire::UnpairRequest {
            host_id,
            others_too,
        };
        pairing::unpair(self, request).await.map_err(status)?;
        Ok(())
    }

    /// Trusts another edge directly, as a finished pairing would, without
    /// the secret exchange: for harnesses that build topologies of hosts
    /// that are already paired.
    #[doc(hidden)]
    pub async fn trust(&self, peer: &Edge) -> Result<(), Status> {
        if peer.host_id() == self.host_id() || peer.public_key() == self.public_key() {
            return Err(status(pairing::error(&PairFailure::self_pairing())));
        }
        let trust = ClientRequest::ChangeTrust(TrustChange::Pair {
            host: peer.host_id(),
            pubkey: peer.public_key().to_vec(),
            name: peer.host_name().to_owned(),
            platform: wire::Platform::Unspecified,
            reachability: None,
            introduced_by: None,
        });
        pairing::ask(self, trust).await.map_err(status)?;
        Ok(())
    }

    /// Trusts `host` as what `role` says it is, by what an authenticated
    /// source gave for it: what its provider said of a sandbox, or what a
    /// sandbox was told of the devices that control it.
    pub async fn assign(
        &self,
        host: HostId,
        device: wire::SharedDevice,
        role: Role,
    ) -> Result<(), Status> {
        let assign = ClientRequest::ChangeTrust(TrustChange::Assign {
            host,
            platform: device.platform(),
            pubkey: device.pubkey,
            name: device.name,
            push_key: device.push_key,
            role,
        });
        pairing::ask(self, assign).await.map_err(status)?;
        Ok(())
    }

    /// Binds the profile to an account, or signs a bound profile back in,
    /// and starts its cloud link.
    pub(crate) async fn bind_account(&self, login: Login) -> std::io::Result<()> {
        self.stop_cloud().await;
        self.account.sign_in(login, self.clock.now_ms()).await?;
        self.offers().account_moved();
        self.start_cloud().await;
        Ok(())
    }

    pub(crate) async fn sign_out(&self) -> std::io::Result<()> {
        self.account.sign_out(&OverHttps).await?;
        self.offers().account_moved();
        self.stop_cloud().await;
        Ok(())
    }

    /// Whether the profile has nothing an account would adopt: no paired
    /// hosts. Agents are counted by the caller, who holds the registry.
    pub(crate) fn has_no_peers(&self) -> bool {
        self.trust
            .read()
            .is_ok_and(|store| store.entries().next().is_none())
    }
}
