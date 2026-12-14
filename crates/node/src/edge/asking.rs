//! The edge as [`pairing`](crate::pairing) asks for it: a connection to a
//! device that is not paired yet, over QUIC at its address or through a
//! host that reaches it, and what is let go of once one is unpaired.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use daemon_core::pairing::{Asking, INVITATION_SECRET_LEN, PairFailure};
use daemon_core::payload::{CallError, ClientRequest, Response, Status as Ended};
use daemon_core::trust::TrustStore;
use daemon_core::{CallId, HostId};
use futures_util::stream::{self, BoxStream, StreamExt as _};
use link_layer::link::ChannelError;
use link_layer::transport::{PairingQuic, TransportError, pairing_quic_channel};
use uuid::Uuid;
use wire::pairing_error::Reason;

use super::{Edge, own_listed};
use crate::driver::{Ask, Delivered};
use crate::pairing::{Known, Pairs, Reached};
use crate::runtime::ProfileRuntime;
use crate::services::LocalPairingIdentity;

/// Answers a client has not yet read: an ask tells it a handful of things.
const ROOM: usize = 16;

impl Edge {
    fn runtime(&self) -> Result<Arc<ProfileRuntime>, CallError> {
        let gone = || CallError::Store("the profile is no longer running".to_owned());
        self.runtime.upgrade().ok_or_else(gone)
    }
}

impl Pairs for Edge {
    type Answers = BoxStream<'static, Result<Response, CallError>>;
    type Line = PairingQuic;

    async fn calls(&self, request: ClientRequest) -> (CallId, Self::Answers) {
        let runtime = match self.runtime() {
            Ok(runtime) => runtime,
            Err(gone) => return (CallId(0), stream::iter([Err(gone)]).boxed()),
        };
        let answers = runtime.driver().call(Ask::Ready(request), ROOM).await;
        let call = answers.call();
        let said = stream::unfold(answers, |mut answers| async move {
            let said = match answers.next().await {
                Some(Delivered::Answer(response)) => Ok(response),
                Some(Delivered::End(Ended::Ok)) => return None,
                Some(Delivered::End(Ended::Failed(error))) => Err(error),
                None => Err(CallError::Store(
                    "the profile is no longer running".to_owned(),
                )),
            };
            Some((said, answers))
        });
        (call, said.boxed())
    }

    fn trusted<R>(&self, read: impl FnOnce(&TrustStore) -> R) -> R {
        read(&self.trust.read().unwrap())
    }

    fn shown(&self) -> wire::PairingIdentity {
        LocalPairingIdentity::from_device_identity(&self.identity).named(&self.host_name())
    }

    fn listed(&self) -> Vec<SocketAddr> {
        own_listed(self.lan_addr, self.interfaces.as_deref())
    }

    fn reached(&self) -> Reached {
        self.reachability.requery();
        let (port, addrs) = self.invitation_reach();
        // The cloud whose pairing page a link opens: the profile's, signed
        // in or not, else amux.sh.
        let page = self.account.service().map_or_else(
            || settings::DEFAULT_CLOUD_URL.to_owned(),
            |service| service.as_str().to_owned(),
        );
        Reached {
            page,
            port,
            addrs,
            typed: self.pairing_addrs(),
        }
    }

    fn secret(&self) -> [u8; INVITATION_SECRET_LEN] {
        crate::driver::entropy()
    }

    async fn dial(&self, addr: SocketAddr, within_ms: u64) -> Result<PairingQuic, PairFailure> {
        let dial = pairing_quic_channel(&self.quic_endpoint, addr);
        match tokio::time::timeout(Duration::from_millis(within_ms), dial).await {
            Ok(Ok(line)) => Ok(line),
            Ok(Err(error)) => Err(dial_failure(&error)),
            Err(_) => Err(PairFailure::new(
                Reason::Unreachable,
                format!("nothing answered at {addr}"),
            )),
        }
    }

    async fn dial_through(
        &self,
        host: HostId,
        forwarder: HostId,
        within_ms: u64,
    ) -> Result<PairingQuic, PairFailure> {
        let host = link_layer::routing::host_from_core(host);
        let forwarder = link_layer::routing::host_from_core(forwarder);
        let deadline = Duration::from_millis(within_ms);
        let dialled = (self.connections)
            .pairing_channel_through(host, forwarder, deadline)
            .await;
        dialled.map_err(|error| match error {
            ChannelError::Refused(wire::ForwardRefusal::PaymentRequired) => PairFailure::new(
                Reason::NeedsPro,
                "only the relay reaches the device, and this account's free plan \
                 carries no connection between devices",
            ),
            error => PairFailure::new(Reason::Unreachable, error.to_string()),
        })
    }

    async fn ask_over(&self, line: PairingQuic, asking: Asking) -> PairFailure {
        let Ok(runtime) = self.runtime() else {
            return PairFailure::new(Reason::Unspecified, "the profile is no longer running");
        };
        let failure = runtime
            .driver()
            .ask_peer(line.channel.clone(), asking)
            .await;
        line.refusal().as_ref().map_or(failure, dial_failure)
    }

    async fn over_ssh(&self, mut known: Known) -> Vec<wire::SshMachine> {
        known.addrs.extend(super::interface_addrs());
        crate::ssh_machines::list(&known).await
    }

    async fn sleep(&self, ms: u64) {
        tokio::time::sleep(Duration::from_millis(ms)).await;
    }

    async fn let_go(&self, host: HostId) {
        let host = Uuid::from_bytes(host.0);
        self.connections.close_host_access(host).await;
        self.forget_sign_in_offers(host);
        if let Ok(runtime) = self.runtime() {
            forget_tickets_and_tokens(runtime.dir(), host);
        }
    }

    fn count(&self, event: analytics::Event) {
        self.analytics.record(event);
    }
}

/// What a dial that the device refused, or that failed, says of it.
fn dial_failure(error: &TransportError) -> PairFailure {
    let reason = match error {
        TransportError::AsksNotTakenHere => Reason::NotAdmitted,
        TransportError::TooOldToAsk => Reason::TooOld,
        TransportError::Io(_) | TransportError::Config(_) => Reason::Unreachable,
    };
    PairFailure::new(reason, error.to_string())
}

/// Deletes the tickets and tokens `host` gave this profile's dials, which
/// nothing would dial it with again. Only once its links are closed: a link
/// still up takes a token whenever the host sends one, and writes the file
/// again.
fn forget_tickets_and_tokens(profile: &std::path::Path, host: Uuid) {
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
