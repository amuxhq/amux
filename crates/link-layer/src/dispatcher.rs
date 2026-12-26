use std::time::Duration;

use rustls::pki_types::CertificateDer;
use thiserror::Error;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;

use crate::HostId;
use crate::identity::{self, IdentityError};
use crate::link::framed::{FramedKind, WaitingStream, WaitingStreams};
use crate::link::link_log::PathKind;
use crate::link::quic::stream_path;
use crate::link::socket::{LinkSocket, Path};
use crate::link::{InboundStream, LinkCtx, QuicCarrier, accepted_quic_bidi_stream, run_link};
use crate::resource_limits::{Admitted, HandshakeAdmission};
use crate::transport::{BoxedGrpcIo, Compressed, PreTrustPairingReachability};
use crate::trust::SharedTrustStore;

#[derive(Debug, Error)]
pub enum DispatchError {
    #[error("the pairing connection opened no stream in time")]
    Timeout,
    #[error("dispatcher output channel is closed")]
    ChannelClosed,
    #[error("native link failed: {0}")]
    Link(String),
    /// A link that ran and then ended, which is how every link finishes: the
    /// peer closed it, this side superseded it, or the connection went away.
    /// Held apart from a link that failed so that an ordinary ending is not
    /// reported as a connection this host refused.
    #[error("native link ended: {0}")]
    LinkEnded(String),
    #[error(transparent)]
    Identity(#[from] IdentityError),
}

/// How a link that ran here finished.
///
/// A link is unavailable when it ends the ordinary way: the peer closed it,
/// this side superseded it with a newer one, or the connection went away.
/// Anything else is a link this host would not serve, which is worth a
/// warning.
fn link_outcome(error: crate::link::LinkError) -> DispatchError {
    match &error {
        crate::link::LinkError::Status(status) if status.code() == tonic::Code::Unavailable => {
            DispatchError::LinkEnded(error.to_string())
        }
        _ => DispatchError::Link(error.to_string()),
    }
}

#[derive(Clone)]
pub struct TunnelDispatcher {
    trust_store: SharedTrustStore,
    /// Whether a code or link is on show, as the core last said.
    pairing: watch::Receiver<core_ring::PairingStatus>,
    trusted_tx: mpsc::Sender<BoxedGrpcIo>,
    pairing_tx: mpsc::Sender<BoxedGrpcIo>,
    handshake_timeout: Duration,
    admission: std::sync::Arc<HandshakeAdmission>,
    streams: WaitingStreams,
    link_ctx: Option<LinkCtx>,
    /// No connection is taken while true: the app is suspended, or the host
    /// is stopping.
    refusing: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

/// What the dispatcher says, as a QUIC close reason, to a connection that
/// presents no certificate from an address asks are not taken from. Nothing
/// on this host reads a message of it, so this refusal is its whole answer.
pub const ASKS_NOT_TAKEN_HERE: &[u8] = b"this host takes no asks to pair from this address";

/// A connection as far as the dispatcher takes it before serving it.
enum Arrival {
    /// Resuming a session whose ticket names this key, its handshake
    /// still finishing until the watch turns true.
    Resumed(quinn::Connection, Vec<u8>, watch::Receiver<bool>),
    /// Through a full handshake.
    Full(quinn::Connection),
}

impl Arrival {
    fn connection(&self) -> &quinn::Connection {
        match self {
            Self::Resumed(connection, ..) | Self::Full(connection) => connection,
        }
    }
}

/// How a connection reached this host.
struct Came {
    addr: std::net::SocketAddr,
    path: PathKind,
    /// The forwarding link it came through, where one brought it.
    through: Option<core_ring::LinkId>,
    /// The byte stream it came on, where one brought it.
    stream: Option<WaitingStream>,
}

/// The key of the certificate a resuming connection's ticket carries, read
/// before its handshake has finished; none for a full handshake, whose
/// certificate is proved only at its end.
fn resumed_key(connection: &quinn::Connection) -> Option<Vec<u8>> {
    let certificates = connection
        .peer_identity()?
        .downcast::<Vec<CertificateDer<'static>>>()
        .ok()?;
    identity::device_key_from_certificate(certificates.first()?).ok()
}

/// Logs how a connection this host served ended.
fn report_outcome(addr: std::net::SocketAddr, error: DispatchError) {
    match error {
        DispatchError::LinkEnded(reason) => {
            tracing::debug!(peer = %addr, %reason, "link from this peer ended");
        }
        error => {
            tracing::warn!(peer = %addr, error = %error, "dispatcher rejected QUIC connection");
        }
    }
}

enum DispatchTarget {
    Trusted(HostId),
    /// A device that may ask to pair; `admitted` as
    /// [`BoxedGrpcAuth::PreTrustPairing`](crate::transport::BoxedGrpcAuth)
    /// holds it.
    Pairing {
        admitted: bool,
    },
    NotAdmitted,
    /// A certificate this host does not pin. The verifier refuses one in
    /// the handshake; this is one whose pin went as the handshake ended.
    Revoked,
}

impl TunnelDispatcher {
    pub fn new(
        trust_store: SharedTrustStore,
        pairing: watch::Receiver<core_ring::PairingStatus>,
        trusted_tx: mpsc::Sender<BoxedGrpcIo>,
        pairing_tx: mpsc::Sender<BoxedGrpcIo>,
        handshake_timeout: Duration,
    ) -> Self {
        Self {
            trust_store,
            pairing,
            trusted_tx,
            pairing_tx,
            handshake_timeout,
            admission: std::sync::Arc::default(),
            streams: WaitingStreams::default(),
            link_ctx: None,
            refusing: std::sync::Arc::default(),
        }
    }

    /// Takes no connection while `refusing` is true: one arriving then is
    /// refused, and one whose handshake ends then is closed.
    pub fn refusing_while(
        mut self,
        refusing: std::sync::Arc<std::sync::atomic::AtomicBool>,
    ) -> Self {
        self.refusing = refusing;
        self
    }

    fn refusing(&self) -> bool {
        self.refusing.load(std::sync::atomic::Ordering::SeqCst)
    }

    pub fn with_link_ctx(mut self, link_ctx: LinkCtx) -> Self {
        self.link_ctx = Some(link_ctx);
        self
    }

    /// Takes connections on `io` too, a byte stream made one more path of
    /// `socket`, the one served. Only a paired host's link is taken there:
    /// whoever can hand this host a stream is not thereby someone who may
    /// ask to pair, even while a code is on show.
    pub fn take_stream<IO>(&self, socket: &std::sync::Arc<LinkSocket>, io: IO, kind: FramedKind)
    where
        IO: tokio::io::AsyncRead + tokio::io::AsyncWrite + Send + 'static,
    {
        self.streams
            .attach(socket, io, kind, self.handshake_timeout);
    }

    pub fn serve_quic_endpoint(
        &self,
        endpoint: crate::link::LinkEndpoint,
        mut shutdown_rx: watch::Receiver<bool>,
    ) -> JoinHandle<()> {
        let dispatcher = self.clone();
        tokio::spawn(async move {
            let mut connection_tasks = tokio::task::JoinSet::new();
            loop {
                let incoming = tokio::select! {
                    incoming = endpoint.endpoint.accept() => incoming,
                    completed = connection_tasks.join_next(), if !connection_tasks.is_empty() => {
                        if let Some(Err(error)) = completed
                            && !error.is_cancelled()
                        {
                            tracing::warn!(error = %error, "external QUIC connection task failed");
                        }
                        continue;
                    }
                    _ = wait_for_shutdown(&mut shutdown_rx) => {
                        connection_tasks.detach_all();
                        break;
                    }
                };
                let Some(incoming) = incoming else { break };
                // A suspended app is about to lose its sockets with the
                // links it closed. A peer that redials it meanwhile, on a
                // path of its own that still reaches it, would be given a
                // link the app then sleeps holding: dead at the peer within
                // its idle timeout, and no host the app dials as it returns.
                // A host that is stopping would likewise leave its peer a
                // link that ends with no goodbye.
                if dispatcher.refusing() {
                    incoming.refuse();
                    continue;
                }
                // Admission counts by the sender's real address, not the
                // stand-in the link socket shows quinn; a host dialled through
                // a forwarder has none of its own here.
                let addr = endpoint.address_of(incoming.remote_address());
                let forwarded = endpoint.arrived_forwarded(incoming.remote_address());
                let stream = match endpoint.socket.path_of(incoming.remote_address()) {
                    Some(Path::Framed(path)) => match dispatcher.streams.take(path) {
                        Some(stream) => Some(stream),
                        // A second connection on a stream, which carries one.
                        None => {
                            incoming.refuse();
                            continue;
                        }
                    },
                    _ => None,
                };
                let came = Came {
                    addr,
                    path: match (&stream, forwarded) {
                        (Some(stream), _) => stream_path(stream.kind),
                        (None, Some((_, kind))) => kind,
                        (None, None) => PathKind::of_addr(addr),
                    },
                    through: forwarded.map(|(through, _)| through),
                    stream,
                };

                // Admission happens before accepting the Incoming, so quinn
                // has not yet allocated connection or TLS handshake state. A
                // host dialled through a forwarder needs no Retry and counts
                // against no source's limit: the forwarder names the sender,
                // and carries only hosts it admitted. Nor does one on a byte
                // stream, which has no address to prove.
                let Some(Admitted {
                    incoming,
                    permit,
                    spent,
                }) = dispatcher.admission.admit(
                    incoming,
                    addr,
                    forwarded.is_some() || came.stream.is_some(),
                )
                else {
                    continue;
                };
                let dispatcher = dispatcher.clone();
                let connection_shutdown = shutdown_rx.clone();
                let socket = endpoint.socket.clone();
                connection_tasks.spawn(async move {
                    let connecting = match incoming.accept() {
                        Ok(connecting) => connecting,
                        Err(error) => {
                            tracing::warn!(peer = %addr, error = %error, "QUIC handshake failed");
                            return;
                        }
                    };
                    // Held as long as the permit: to the end of the handshake.
                    let handshake = socket.hold_handshake(connecting.remote_address());
                    let held = (permit, handshake);
                    let Some(arrival) = dispatcher.arrive(connecting, addr, held).await else {
                        return;
                    };
                    // One taken as the app was suspending or the host
                    // stopping, its handshake ending after, is let go too:
                    // dropped here, it closes.
                    if dispatcher.refusing() {
                        return;
                    }
                    if let Err(error) = dispatcher
                        .dispatch_quic(arrival, came, spent, &socket, connection_shutdown)
                        .await
                    {
                        report_outcome(addr, error);
                    }
                });
            }
        })
    }

    /// Serves a stream a paired host opened on its link: the link's
    /// handshake authenticated the host, and the stream is its own. A host
    /// this one no longer trusts has its link closed, so a stream from one
    /// is a stream from a link on its way out.
    pub async fn dispatch_link_stream(&self, inbound: InboundStream) -> Result<(), DispatchError> {
        let InboundStream {
            adjacent_peer,
            stream,
        } = inbound;
        let paired = self
            .trust_store
            .read()
            .map_err(|_| IdentityError::TrustStorePoisoned)?
            .entry(adjacent_peer)
            .is_some();
        if !paired {
            return Err(DispatchError::Link(format!(
                "a stream from {adjacent_peer}, which is not paired"
            )));
        }
        // Compressed as the opener's end is (`ChannelPool::channel_over`).
        // Whether the stream carries tunnels the acceptor learns only from
        // the calls on it, so the service answering them lowers it.
        let lower = stream.lower_priority();
        self.trusted_tx
            .send(BoxedGrpcIo::trusted_on_link(
                Compressed::new(stream),
                adjacent_peer,
                lower,
            ))
            .await
            .map_err(|_| DispatchError::ChannelClosed)
    }

    /// Takes `connecting` as far as this host must before reading from it.
    /// A connection resuming a session is usable at once, the identity its
    /// ticket names still to be decided, and what it sent early is held
    /// until then; `permit` stays held until its handshake finishes. Any
    /// other is taken through its whole handshake, which proves the
    /// certificate it presents.
    async fn arrive(
        &self,
        mut connecting: quinn::Connecting,
        addr: std::net::SocketAddr,
        permit: impl Send + 'static,
    ) -> Option<Arrival> {
        // The ClientHello says whether a session is resumed, and its
        // post-quantum key share makes it more than one packet: the first
        // brings the connection here and the rest may still be on its way.
        let hello = tokio::time::timeout(self.handshake_timeout, connecting.handshake_data());
        match hello.await {
            Ok(Ok(_)) => {}
            Ok(Err(error)) => {
                tracing::warn!(peer = %addr, error = %error, "QUIC handshake failed");
                return None;
            }
            Err(_) => {
                tracing::warn!(peer = %addr, "QUIC handshake timed out");
                return None;
            }
        }
        let (connection, handshaken) = match connecting.into_0rtt() {
            Ok(usable) => usable,
            Err(connecting) => {
                let connection = self.finish_handshake(connecting, addr).await;
                drop(permit);
                return connection.map(Arrival::Full);
            }
        };
        // rustls restores the client's certificate from the ticket as it
        // reads the ClientHello; a full handshake proves one only at its end.
        if let Some(key) = resumed_key(&connection) {
            let timeout = self.handshake_timeout;
            let handshaking = connection.clone();
            let (over, handshake) = watch::channel(false);
            tokio::spawn(async move {
                let _permit = permit;
                if tokio::time::timeout(timeout, handshaken).await.is_err() {
                    tracing::warn!(peer = %addr, "resumed QUIC handshake timed out");
                    handshaking.close(0_u32.into(), b"handshake timed out");
                }
                over.send_replace(true);
            });
            return Some(Arrival::Resumed(connection, key, handshake));
        }
        let finished = self.finish_handshake(
            async {
                handshaken.await;
                match connection.close_reason() {
                    None => Ok(connection),
                    Some(error) => Err(error),
                }
            },
            addr,
        );
        let connection = finished.await;
        drop(permit);
        connection.map(Arrival::Full)
    }

    async fn finish_handshake(
        &self,
        handshake: impl std::future::IntoFuture<
            Output = Result<quinn::Connection, quinn::ConnectionError>,
        >,
        addr: std::net::SocketAddr,
    ) -> Option<quinn::Connection> {
        match tokio::time::timeout(self.handshake_timeout, handshake).await {
            Ok(Ok(connection)) => {
                let stats = connection.stats();
                tracing::debug!(
                    peer = %addr,
                    rtt_ms = stats.path.rtt.as_millis(),
                    sent = stats.path.sent_packets,
                    lost = stats.path.lost_packets,
                    "QUIC connection accepted"
                );
                Some(connection)
            }
            Ok(Err(error)) => {
                tracing::warn!(peer = %addr, error = %error, "QUIC handshake failed");
                None
            }
            Err(_) => {
                tracing::warn!(peer = %addr, "QUIC handshake timed out");
                None
            }
        }
    }

    async fn dispatch_quic(
        &self,
        arrival: Arrival,
        came: Came,
        spent: Option<crate::resource_limits::Spent>,
        socket: &std::sync::Arc<LinkSocket>,
        shutdown_rx: watch::Receiver<bool>,
    ) -> Result<(), DispatchError> {
        let Came {
            addr,
            path,
            through,
            stream,
        } = came;
        let on_stream = stream.is_some();
        if let Some(stream) = stream {
            stream.carries(arrival.connection().clone());
        }
        let serve = |ctx: LinkCtx, connection| {
            run_link(
                ctx.with_shutdown(shutdown_rx).refunding(spent),
                std::sync::Arc::new(
                    QuicCarrier::from_accepted(connection)
                        .with_path(path)
                        .carried_through(through)
                        .following(socket.clone()),
                ),
            )
        };
        let link_ctx = || {
            self.link_ctx
                .clone()
                .ok_or_else(|| DispatchError::Link("native link context is not configured".into()))
        };
        let connection = match arrival {
            // The core decides the identity the ticket names, with the
            // host the Hello names, before anything on the link is served.
            Arrival::Resumed(connection, key, handshake) => {
                return serve(link_ctx()?.with_resumed(key, handshake), connection)
                    .await
                    .map_err(link_outcome);
            }
            Arrival::Full(connection) => connection,
        };
        // The relay joins the devices of one account, and a paired host
        // forwards for hosts it trusts.
        let admitted = matches!(
            path,
            PathKind::RelayUdp | PathKind::RelayTcp | PathKind::ViaDaemon
        ) || crate::pairing::may_ask_from(addr.ip());
        match self.classify_quic(&connection, admitted)? {
            DispatchTarget::Trusted(peer) => {
                serve(link_ctx()?.with_authenticated_peer(peer), connection)
                    .await
                    .map_err(link_outcome)
            }
            DispatchTarget::Pairing { .. } if on_stream => {
                connection.close(0_u32.into(), ASKS_NOT_TAKEN_HERE);
                Ok(())
            }
            DispatchTarget::Pairing { admitted } => {
                let (send, recv) =
                    tokio::time::timeout(self.handshake_timeout, connection.accept_bi())
                        .await
                        .map_err(|_| DispatchError::Timeout)?
                        .map_err(|error| DispatchError::Link(error.to_string()))?;
                self.pairing_tx
                    .send(BoxedGrpcIo::pre_trust_pairing(
                        accepted_quic_bidi_stream(send, recv),
                        // A host dialled through the relay or a paired host is
                        // reached through it again; one dialled direct, at its
                        // address.
                        match path {
                            PathKind::RelayUdp | PathKind::RelayTcp => {
                                PreTrustPairingReachability::Cloud
                            }
                            PathKind::ViaDaemon => PreTrustPairingReachability::Forwarded,
                            _ => PreTrustPairingReachability::Direct(addr),
                        },
                        admitted,
                    ))
                    .await
                    .map_err(|_| DispatchError::ChannelClosed)
            }
            DispatchTarget::NotAdmitted => {
                connection.close(0_u32.into(), ASKS_NOT_TAKEN_HERE);
                Ok(())
            }
            DispatchTarget::Revoked => {
                connection.close(
                    (wire::LinkCloseReason::UserRevoked as u32).into(),
                    b"this host no longer trusts the connecting one",
                );
                Ok(())
            }
        }
    }

    fn classify_quic(
        &self,
        connection: &quinn::Connection,
        admitted: bool,
    ) -> Result<DispatchTarget, IdentityError> {
        let peer_certificates = connection
            .peer_identity()
            .map(|identity| {
                identity
                    .downcast::<Vec<CertificateDer<'static>>>()
                    .map_err(|_| {
                        IdentityError::TlsConfig(
                            "QUIC peer identity was not a certificate chain".into(),
                        )
                    })
            })
            .transpose()?;
        self.dispatch_target_for_certificate(
            peer_certificates.as_deref().and_then(|c| c.first()),
            admitted,
        )
    }

    fn dispatch_target_for_certificate(
        &self,
        peer_cert: Option<&CertificateDer<'_>>,
        admitted: bool,
    ) -> Result<DispatchTarget, IdentityError> {
        if let Some(cert) = peer_cert {
            let trust_store = self
                .trust_store
                .read()
                .map_err(|_| IdentityError::TrustStorePoisoned)?;
            return Ok(
                match identity::host_id_for_certificate(&trust_store, cert)? {
                    Some(host_id) => DispatchTarget::Trusted(host_id),
                    None => {
                        tracing::warn!(
                            "a trusted client certificate no longer maps to a trusted host"
                        );
                        DispatchTarget::Revoked
                    }
                },
            );
        }

        if admitted || self.pairing.borrow().inviting {
            Ok(DispatchTarget::Pairing { admitted })
        } else {
            tracing::info!("a device asked to pair from an address asks are not taken from");
            Ok(DispatchTarget::NotAdmitted)
        }
    }
}

async fn wait_for_shutdown(shutdown_rx: &mut watch::Receiver<bool>) {
    while !*shutdown_rx.borrow_and_update() {
        if shutdown_rx.changed().await.is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_that_ended_is_not_a_connection_this_host_refused() {
        // What every reconnect leaves behind: the link the previous process
        // opened is superseded by the new one and finishes here.
        let superseded = link_outcome(crate::link::LinkError::Status(tonic::Status::unavailable(
            "direct link superseded",
        )));
        assert!(
            matches!(superseded, DispatchError::LinkEnded(_)),
            "{superseded}"
        );

        let refused = link_outcome(crate::link::LinkError::Status(
            tonic::Status::permission_denied("the peer no longer trusts this host"),
        ));
        assert!(matches!(refused, DispatchError::Link(_)), "{refused}");
    }
}
