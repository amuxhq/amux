//! What a person does to a profile's edge through its socket: the paired
//! hosts, and the account the profile signs in with. Every trust change is
//! the profile's core's; what is left here is reading the request and what
//! follows on the connections. Asking and inviting a device to pair are
//! `asking`.

use std::sync::Arc;

use daemon_core::pairing::{OverSsh, PairFailure};
use daemon_core::payload::{CallError, ClientRequest, Response};
use daemon_core::trust::{TrustChange, TrustChanged, TrustError};
use link_layer::trust::{TrustEntry, TrustStore};
use tonic::Status;
use uuid::Uuid;
use wire::DeviceIdentity;

use super::account::Login;
use super::{Edge, own_listed};
use crate::HostId;
use crate::account_service::OverHttps;
use crate::driver::pairing::status as pairing_status;
use crate::runtime::ProfileRuntime;
use crate::services::LocalPairingIdentity;

/// A call the core refused, as the front door says it.
pub(super) fn core_status(error: CallError) -> Status {
    match error {
        CallError::Pairing(failure) => pairing_status(&failure),
        CallError::Trust(TrustError::NotTrusted(host)) => {
            Status::not_found(format!("peer {host} is not trusted"))
        }
        CallError::Trust(TrustError::DuplicatePubkey(_)) => {
            Status::invalid_argument("PROTOCOL_VIOLATION: pubkey is already trusted")
        }
        CallError::Trust(error) => Status::internal(error.to_string()),
        CallError::Store(_) => Status::failed_precondition("profile is unavailable"),
        other => Status::internal(format!("{other:?}")),
    }
}

pub(super) fn host_from_bytes(field: &str, bytes: &[u8]) -> Result<HostId, Status> {
    Uuid::from_slice(bytes)
        .map_err(|error| Status::invalid_argument(format!("{field} is invalid: {error}")))
}

pub(crate) fn peer_entry_to_wire(host_id: HostId, entry: &TrustEntry) -> wire::Peer {
    wire::Peer {
        host_id: host_id.as_bytes().to_vec(),
        name: entry.name.clone(),
        pubkey: entry.pubkey.clone(),
        ssh_target: entry.ssh.clone().map(|target| wire::SshTarget { target }),
    }
}

/// The trusted host `host_id` names.
fn resolve_peer(store: &TrustStore, host_id: &[u8]) -> Result<(HostId, TrustEntry), Status> {
    let host = host_from_bytes("host_id", host_id)?;
    let entry = store
        .entry(host)
        .cloned()
        .ok_or_else(|| Status::not_found(format!("peer {host} is not trusted")))?;
    Ok((host, entry))
}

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

    /// Hands a call to the profile's core and waits for its answer.
    async fn ask(&self, request: ClientRequest) -> Result<Option<Response>, Status> {
        self.profile()?
            .driver()
            .ask(request)
            .await
            .map_err(core_status)
    }

    pub fn device_identity(&self) -> DeviceIdentity {
        DeviceIdentity {
            host_id: self.host_id().as_bytes().to_vec(),
            name: self.host_name(),
            pubkey: self.public_key().to_vec(),
            addrs: own_listed(self.lan_addr, self.interfaces.as_deref())
                .iter()
                .map(ToString::to_string)
                .collect(),
        }
    }

    /// What a device that is being paired with is shown of this one.
    pub(crate) fn pairing_identity(&self) -> wire::PairingIdentity {
        LocalPairingIdentity::from_device_identity(&self.identity).named(&self.host_name())
    }

    /// The cloud whose pairing page a QR link opens: the profile's, signed
    /// in or not, else amux.sh.
    pub(super) fn pairing_page_cloud(&self) -> String {
        self.account.service().map_or_else(
            || settings::DEFAULT_CLOUD_URL.to_owned(),
            |service| service.as_str().to_owned(),
        )
    }

    /// The ask waiting here and whether a code is on show, now and on every
    /// change.
    pub(crate) fn pairing_status(
        &self,
    ) -> tokio::sync::watch::Receiver<daemon_core::pairing::PairingStatus> {
        self.pairing_status.clone()
    }

    /// Trusts a peer whose identity an SSH session carried: SSH already
    /// authenticated both machines, so no number is compared.
    pub async fn pair_over_ssh(
        &self,
        peer: wire::PairingIdentity,
        over: OverSsh,
    ) -> Result<(), Status> {
        self.ask(ClientRequest::PairOverSsh {
            local: self.pairing_identity(),
            peer,
            over,
        })
        .await?;
        Ok(())
    }

    /// The machines its person reaches over SSH that this profile is not
    /// paired with, and the devices one would be introduced to.
    pub(crate) async fn ssh_machines(&self) -> Result<wire::ListSshMachinesResponse, Status> {
        let mut known = crate::ssh_machines::Known {
            names: vec![self.host_name()],
            addrs: super::interface_addrs(),
        };
        let others = {
            let store = self
                .trust
                .read()
                .map_err(|_| Status::internal("trust store lock is poisoned"))?;
            for (_, entry) in store.entries() {
                known.names.push(entry.name.clone());
                known.names.extend(entry.ssh.clone());
                known.addrs.extend(entry.direct.iter().map(|at| at.ip()));
                known
                    .addrs
                    .extend(entry.listed.iter().map(|at| at.addr.ip()));
            }
            let mut names: Vec<_> = store.entries().map(|(_, at)| at.name.clone()).collect();
            names.sort_unstable();
            names
        };
        Ok(wire::ListSshMachinesResponse {
            machines: crate::ssh_machines::list(&known).await,
            others,
        })
    }

    /// Trusts another edge directly, as a finished pairing would, without
    /// the secret exchange: for harnesses that build topologies of hosts
    /// that are already paired.
    #[doc(hidden)]
    pub async fn trust(&self, peer: &Edge) -> Result<(), Status> {
        if peer.host_id() == self.host_id() || peer.public_key() == self.public_key() {
            return Err(pairing_status(&PairFailure::self_pairing()));
        }
        self.ask(ClientRequest::ChangeTrust(TrustChange::Pair {
            host: peer.host_id(),
            pubkey: peer.public_key().to_vec(),
            name: peer.host_name().to_owned(),
            platform: wire::Platform::Unspecified,
            reachability: None,
            introduced_by: None,
        }))
        .await?;
        Ok(())
    }

    /// Paired hosts, by name.
    pub fn list_peers(&self) -> Result<Vec<wire::Peer>, Status> {
        let store = self
            .trust
            .read()
            .map_err(|_| Status::internal("trust store lock is poisoned"))?;
        let mut entries = store
            .entries()
            .map(|(host, entry)| (host, entry.clone()))
            .collect::<Vec<_>>();
        entries.sort_unstable_by(|(left_id, left), (right_id, right)| {
            left.name
                .cmp(&right.name)
                .then_with(|| left_id.cmp(right_id))
        });
        Ok(entries
            .iter()
            .map(|(host, entry)| peer_entry_to_wire(*host, entry))
            .collect())
    }

    pub fn peer_entry(&self, host_id: &[u8]) -> Result<wire::Peer, Status> {
        let store = self
            .trust
            .read()
            .map_err(|_| Status::internal("trust store lock is poisoned"))?;
        let (host, entry) = resolve_peer(&store, host_id)?;
        Ok(peer_entry_to_wire(host, &entry))
    }

    /// Forgets a paired host: its key leaves the trust store, its links
    /// close with USER_REVOKED, and every connection it holds here ends.
    /// With `others_too`, every other paired host is told to forget it as
    /// well, each when it is next linked.
    pub async fn unpair(&self, host_id: &[u8], others_too: bool) -> Result<wire::Peer, Status> {
        let host = {
            let store = self
                .trust
                .read()
                .map_err(|_| Status::internal("trust store lock is poisoned"))?;
            resolve_peer(&store, host_id)?.0
        };
        let removed = self
            .remove(host, TrustChange::Remove { host, others_too })
            .await?
            .ok_or_else(|| Status::internal("the core unpaired nothing"))?;
        Ok(peer_entry_to_wire(host, &removed))
    }

    /// Has the core make `change`, and lets go of everything `host` had here
    /// when that unpaired it.
    async fn remove(&self, host: Uuid, change: TrustChange) -> Result<Option<TrustEntry>, Status> {
        let Some(Response::Trust(TrustChanged::Removed(entry))) =
            self.ask(ClientRequest::ChangeTrust(change)).await?
        else {
            return Ok(None);
        };
        self.connections.close_host_access(host).await;
        self.offers().forget(host);
        if let Some(runtime) = self.runtime.upgrade() {
            forget_tickets_and_tokens(runtime.dir(), host);
        }
        Ok(Some(entry))
    }

    /// Unpairs a host the paired host `from` says to forget, when its
    /// pairing here is the one meant.
    pub(crate) async fn forget(
        &self,
        from: Uuid,
        host_id: &[u8],
        unpaired_at_ms: Option<i64>,
    ) -> Result<(), Status> {
        let host = host_from_bytes("host_id", host_id)?;
        let by = daemon_core::HostId(*from.as_bytes());
        let change = TrustChange::Forget {
            host,
            by,
            unpaired_at_ms,
        };
        self.remove(host, change).await.map(drop)
    }

    /// Keeps a device this profile is not paired with out of what its
    /// device list offers, or offers it again.
    pub async fn set_ignored(&self, host_id: &[u8], ignored: bool) -> Result<(), Status> {
        let host = daemon_core::HostId(*host_from_bytes("host_id", host_id)?.as_bytes());
        self.ask(ClientRequest::SetIgnored { host, ignored })
            .await?;
        Ok(())
    }

    /// The person looked at the device list: nothing on it is new now.
    pub async fn devices_seen(&self) -> Result<(), Status> {
        self.ask(ClientRequest::DevicesSeen).await?;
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

/// Deletes the tickets and tokens `host` gave this profile's dials, which
/// nothing would dial it with again. Only once its links are closed: a link
/// still up takes a token whenever the host sends one, and writes the file
/// again.
fn forget_tickets_and_tokens(profile: &std::path::Path, host: HostId) {
    for kept in [crate::CLIENT_TICKETS_DIR, crate::CLIENT_TOKENS_DIR] {
        let path = profile.join(kept).join(host.to_string());
        let removed = match std::fs::metadata(&path) {
            Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(&path),
            Ok(_) => std::fs::remove_file(&path),
            Err(_) => Ok(()),
        };
        if let Err(error) = removed {
            tracing::warn!(%error, path = %path.display(), "cannot remove a forgotten host's file");
        }
    }
}
