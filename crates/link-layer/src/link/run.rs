//! Carrier-independent link control runtime.
//!
//! The connector opens the control stream and sends `Hello`; the acceptor
//! answers with `HelloAck`. The handshake carries the current adjacency
//! snapshot, and registry deltas, reauthentication, and orderly shutdown all
//! continue on that same length-prefixed protobuf stream.

use std::future::{self, Future};
use std::pin::Pin;
use std::sync::{Arc, RwLock as StdRwLock};
use std::time::{Duration, SystemTime};

use agent_dir::{Clock, SystemClock};
use bytes::Bytes;
use core_ring::CarrierKind;
use tokio::sync::{mpsc, oneshot, watch};
use uuid::Uuid;

use super::link_log::{EarlyData, LinkEvent, LinkTransition};
use super::{QuicCarrier, read_message, write_message};
use crate::HostId;
use crate::net_error::{self, status as protocol_status};
use crate::routing::{
    Host, LinkAdmission, LinkCloseRequest, LinkId, LinkProperties, LinkRegistry, LinkRole,
    LiveLocalHost, Registration, RuntimeInstance, core_host, host_from_wire, host_to_wire,
};

const LINK_CONNECT_HELLO_TIMEOUT: Duration = Duration::from_secs(10);

/// How often a relay looks again at where a paid host's packets come from,
/// to tell it when that moved. quinn says nothing when a connection's
/// address changes, so the relay reads it; a host it moved for learns
/// within this long.
const OBSERVE_EVERY: Duration = Duration::from_secs(2);

#[derive(Debug, thiserror::Error)]
pub enum LinkError {
    #[error("link control I/O failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("link rejected: {0}")]
    Status(#[from] tonic::Status),
}

#[derive(Debug, Clone)]
pub struct AuthenticatedLinkUser {
    pub user_id: Uuid,
    pub client_id: String,
    pub expires_at: SystemTime,
    pub tier: crate::Tier,
    /// The one host the token admits: a sandbox, whose agent can read the
    /// token and could present it from anywhere. None admits any host of the
    /// account.
    pub only_host: Option<HostId>,
}

impl AuthenticatedLinkUser {
    fn admits(&self, host: HostId) -> bool {
        self.only_host.is_none_or(|only| only == host)
    }
}

#[tonic::async_trait]
pub trait LinkTokenAuthenticator: Send + Sync + 'static {
    async fn authenticate_token(&self, token: &str)
    -> Result<AuthenticatedLinkUser, tonic::Status>;
}

#[tonic::async_trait]
impl<T> LinkTokenAuthenticator for Arc<T>
where
    T: LinkTokenAuthenticator + ?Sized,
{
    async fn authenticate_token(
        &self,
        token: &str,
    ) -> Result<AuthenticatedLinkUser, tonic::Status> {
        (**self).authenticate_token(token).await
    }
}

#[derive(Clone)]
pub struct LinkAuthSession {
    user: Arc<StdRwLock<AuthenticatedLinkUser>>,
    authenticator: Arc<dyn LinkTokenAuthenticator>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReauthError {
    pub original_user_id: Uuid,
    pub reauth_user_id: Uuid,
}

impl LinkAuthSession {
    pub fn new<T>(user: AuthenticatedLinkUser, authenticator: T) -> Self
    where
        T: LinkTokenAuthenticator,
    {
        Self {
            user: Arc::new(StdRwLock::new(user)),
            authenticator: Arc::new(authenticator),
        }
    }

    pub fn tier(&self) -> crate::Tier {
        self.user().tier
    }

    pub fn apply_reauth(&self, user: AuthenticatedLinkUser) -> Result<(), ReauthError> {
        let mut current = self
            .user
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if current.user_id != user.user_id {
            return Err(ReauthError {
                original_user_id: current.user_id,
                reauth_user_id: user.user_id,
            });
        }
        *current = user;
        Ok(())
    }

    fn user(&self) -> AuthenticatedLinkUser {
        self.user
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}

#[derive(Debug, Clone)]
pub struct LinkConnectorToken {
    pub token: String,
    pub expires_at: SystemTime,
    /// When the account service issued it, on the link's clock.
    pub fetched_at: SystemTime,
    pub tier: crate::Tier,
}

type TokenFetch = Pin<Box<dyn Future<Output = Result<LinkConnectorToken, tonic::Status>> + Send>>;

pub struct LinkConnectorRefreshRequest {
    pub response: oneshot::Sender<Result<crate::Tier, tonic::Status>>,
}

pub type LinkConnectorRefreshReceiver =
    Arc<tokio::sync::Mutex<mpsc::Receiver<LinkConnectorRefreshRequest>>>;

#[tonic::async_trait]
pub trait LinkConnectorTokenRefresher: Send + Sync + 'static {
    async fn refresh_routing_token(&self) -> Result<LinkConnectorToken, tonic::Status>;
}

/// The credential a connector presents to the relay, and what refreshes it.
/// When it is refreshed is the profile core's to decide: the link reports
/// each credential it presents, and refreshes when the core asks.
#[derive(Clone)]
pub struct LinkConnectorAuth {
    token: LinkConnectorToken,
    refresher: Arc<dyn LinkConnectorTokenRefresher>,
    on_refreshed: Option<Arc<dyn Fn(crate::Tier) + Send + Sync>>,
}

impl LinkConnectorAuth {
    pub fn new(token: LinkConnectorToken, refresher: Arc<dyn LinkConnectorTokenRefresher>) -> Self {
        Self {
            token,
            refresher,
            on_refreshed: None,
        }
    }

    pub fn with_refresh_observer(
        mut self,
        observer: impl Fn(crate::Tier) + Send + Sync + 'static,
    ) -> Self {
        self.on_refreshed = Some(Arc::new(observer));
        self
    }

    /// The credential presented on `link`, as the profile's core hears it.
    fn credential(&self, link: LinkId) -> crate::LinkEvent {
        crate::LinkEvent::Credential {
            link: link.core(),
            expires_at_ms: system_time_ms(self.token.expires_at).max(0) as u64,
            fetched_at_ms: system_time_ms(self.token.fetched_at).max(0) as u64,
        }
    }

    fn fetch(&self) -> TokenFetch {
        let refresher = self.refresher.clone();
        Box::pin(async move { refresher.refresh_routing_token().await })
    }

    /// Takes `token` as the link's, and gives the message that presents it.
    fn renew(&mut self, token: LinkConnectorToken) -> wire::LinkMessage {
        let message = wire::LinkMessage {
            body: Some(wire::link_message::Body::Reauth(wire::Reauth {
                auth_token: token.token.clone(),
            })),
        };
        self.token = token;
        message
    }

    /// The fresh credential is on its way to the relay: only now is the
    /// plan it carries the link's, so a call made on hearing of it finds
    /// the relay already judging by it.
    fn presented(&self, link: LinkId, ctx: &LinkCtx) {
        if let Some(observer) = &self.on_refreshed {
            observer(self.token.tier);
        }
        ctx.report(self.credential(link));
    }
}

pub fn system_time_ms(time: SystemTime) -> i64 {
    time.duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as i64)
}

/// Everything the control runtime needs from its owner.
#[derive(Clone)]
pub struct LinkCtx {
    local_host: LiveLocalHost,
    links: Arc<LinkRegistry>,
    incoming_streams_tx: Option<mpsc::Sender<super::InboundStream>>,
    expected_peer: Option<HostId>,
    authenticated_peer: Option<HostId>,
    /// The session a resumed handshake picked up, whose key the core
    /// decides before the link answers.
    resumed: Option<Resumed>,
    link_role: LinkRole,
    acceptor_session: Option<LinkAuthSession>,
    authenticator: Option<Arc<dyn LinkTokenAuthenticator>>,
    /// On a relay: the accounts whose registry a link joins once its
    /// token names its account.
    accounts: Option<Arc<super::accounts::Accounts>>,
    clock: Arc<dyn Clock>,
    connector_auth: Option<LinkConnectorAuth>,
    established_tx: Option<Arc<StdRwLock<Option<EstablishmentSender>>>>,
    shutdown_rx: Option<watch::Receiver<bool>>,
    refresh_rx: Option<LinkConnectorRefreshReceiver>,
    /// On a relay: the socket whose senders' addresses a paid host is told
    /// it is seen at.
    observes: Option<Arc<super::socket::LinkSocket>>,
    /// The attempt this link's handshake spent of its source's limit,
    /// given back once the link is accepted.
    refund: Option<crate::resource_limits::Spent>,
    /// A copy of what the link tells its core, for a test: a link under
    /// test has no profile behind it.
    #[cfg(test)]
    told_core: Option<mpsc::UnboundedSender<crate::LinkEvent>>,
}

/// A link resuming a session, served before its handshake has finished.
#[derive(Clone)]
struct Resumed {
    /// The key the session's ticket names, which no certificate proved
    /// this time.
    key: Vec<u8>,
    /// Whether the connection's handshake is over.
    handshaken: watch::Receiver<bool>,
}

type ConnectorTask = tokio::task::JoinHandle<Result<(), tonic::Status>>;
type EstablishmentSender = oneshot::Sender<Result<Host, tonic::Status>>;
pub type EstablishmentReceiver = oneshot::Receiver<Result<Host, tonic::Status>>;

impl LinkCtx {
    pub fn new_live(local_host: LiveLocalHost, links: Arc<LinkRegistry>) -> Self {
        Self {
            local_host,
            links,
            incoming_streams_tx: None,
            expected_peer: None,
            authenticated_peer: None,
            resumed: None,
            link_role: LinkRole::Peer,
            acceptor_session: None,
            authenticator: None,
            accounts: None,
            clock: Arc::new(SystemClock),
            connector_auth: None,
            established_tx: None,
            shutdown_rx: None,
            refresh_rx: None,
            observes: None,
            refund: None,
            #[cfg(test)]
            told_core: None,
        }
    }

    /// Tells the profile's core, when the links are a profile's, what a
    /// link did or what its peer said it reaches.
    fn report(&self, input: crate::LinkEvent) {
        #[cfg(test)]
        if let Some(told) = &self.told_core {
            told.send(input.clone()).ok();
        }
        if let Some(core) = self.links.core() {
            core.report(input);
        }
    }

    /// Hands a control frame from the peer to the core.
    fn report_frame(&self, link: LinkId, body: wire::link_message::Body) {
        self.report(crate::LinkEvent::LinkControl {
            link: link.core(),
            frame: wire::LinkMessage { body: Some(body) },
        });
    }

    pub fn with_expected_peer(mut self, peer: HostId) -> Self {
        self.expected_peer = Some(peer);
        self
    }

    pub fn with_authenticated_peer(mut self, peer: HostId) -> Self {
        self.authenticated_peer = Some(peer);
        self
    }

    /// The link resumed a session whose ticket names `key`. Its peer is the
    /// host its Hello names, and the core decides whether that host's pin
    /// is `key` before the link answers the Hello or serves a stream.
    /// `handshaken` turns true once the connection's handshake is over.
    pub fn with_resumed(mut self, key: Vec<u8>, handshaken: watch::Receiver<bool>) -> Self {
        self.resumed = Some(Resumed { key, handshaken });
        self
    }

    pub fn with_incoming_streams(mut self, sender: mpsc::Sender<super::InboundStream>) -> Self {
        self.incoming_streams_tx = Some(sender);
        self
    }

    /// Tells each paid host linked on `socket` the address its packets
    /// come from: what a relay does, so its hosts can punch.
    pub fn observing(mut self, socket: Arc<super::socket::LinkSocket>) -> Self {
        self.observes = Some(socket);
        self
    }

    /// The address a host linked over `carrier` is told its packets come
    /// from: only on a relay, only for a paid host, and only where one
    /// address carries it, which a byte stream's packets do not.
    fn observed(
        &self,
        carrier: &QuicCarrier,
        session: Option<&LinkAuthSession>,
    ) -> Option<std::net::SocketAddr> {
        let socket = self.observes.as_ref()?;
        if session?.tier() != crate::Tier::Pro {
            return None;
        }
        socket.address_of(carrier.remote_address())
    }

    /// Gives `spent` back to its source's handshake limit once the link is
    /// accepted: the link proves the dialler a peer, not a stranger.
    pub fn refunding(mut self, spent: Option<crate::resource_limits::Spent>) -> Self {
        self.refund = spent;
        self
    }

    /// Gives this link's handshake back to its source's limit, before the
    /// peer hears it was accepted and may dial again.
    fn refund(&mut self) {
        if let Some(spent) = self.refund.take() {
            spent.refund();
        }
    }

    /// Presents `auth` to the relay this connector dials, refreshing it
    /// when `refresh_rx` asks.
    pub fn with_connector_auth(
        mut self,
        auth: LinkConnectorAuth,
        refresh_rx: Option<LinkConnectorRefreshReceiver>,
    ) -> Self {
        self.connector_auth = Some(auth);
        self.refresh_rx = refresh_rx;
        self
    }

    pub fn with_shutdown(mut self, shutdown_rx: watch::Receiver<bool>) -> Self {
        self.shutdown_rx = Some(shutdown_rx);
        self
    }

    pub fn with_token_authenticator(
        mut self,
        authenticator: Arc<dyn LinkTokenAuthenticator>,
    ) -> Self {
        self.authenticator = Some(authenticator);
        self
    }

    /// The policy clock an acceptor measures a caller's credential against.
    pub fn with_clock(mut self, clock: Arc<dyn Clock>) -> Self {
        self.clock = clock;
        self
    }

    /// A relay's link, which joins the account its token names.
    pub fn joining(mut self, accounts: Arc<super::accounts::Accounts>) -> Self {
        self.accounts = Some(accounts);
        self
    }

    fn take_established_tx(&self) -> Option<EstablishmentSender> {
        self.established_tx
            .as_ref()
            .and_then(|slot| slot.write().ok()?.take())
    }
}

/// Runs one complete link for either side of a QUIC connection: the side
/// that dialled says Hello, the side that accepted answers it.
pub async fn run_link(mut ctx: LinkCtx, carrier: Arc<QuicCarrier>) -> Result<(), LinkError> {
    let (mut sink, mut source) = carrier.control();
    // A host lists where it can be reached to its peers, and to the relay
    // nothing: punching needs only what the relay sees.
    let mut addresses = ctx
        .connector_auth
        .is_none()
        .then(|| ctx.local_host.addresses());
    let own = addresses
        .as_mut()
        .map(|addresses| addresses.borrow_and_update().clone())
        .unwrap_or_default();
    let mut observed = None;
    // The peer's hello or its answer to ours, as the core is told it.
    let peer_frame;
    let mut held_ack = None;
    let dialled = !carrier.accepted();
    let ((peer_host, peer_instance), snapshot) = if dialled {
        // A dial to the relay wrote its Hello itself, as it started.
        let opened = carrier.take_opened();
        let wrote = opened.is_some();
        let snapshot = match opened {
            Some(neighbors) => neighbors,
            None => neighbor_snapshot(&ctx, carrier.as_ref()).await,
        };
        let answered = async {
            if !wrote {
                write_message(&mut sink, &connector_hello(&ctx, &snapshot, &own)).await?;
            }
            tracing::debug!(path = %carrier.path_stats(), "sent Hello");
            let first = read_first(&mut source, "HelloAck").await?;
            tracing::debug!(path = %carrier.path_stats(), "received the first message after Hello");
            if let Some(wire::link_message::Body::LinkClose(close)) = first.body.as_ref() {
                let status = link_close_status(close).unwrap_or_else(|| {
                    // The host refused the identity a resumed handshake's
                    // ticket named: it no longer trusts this one.
                    if close.reason == wire::LinkCloseReason::UserRevoked as i32 {
                        return super::ChannelError::Revoked.status();
                    }
                    tonic::Status::unavailable("link closed during authentication")
                });
                return Err(status.into());
            }
            let Some(wire::link_message::Body::HelloAck(wire::HelloAck {
                accepted: Some(mut accepted),
            })) = first.body
            else {
                return Err(tonic::Status::invalid_argument("expected hello_ack").into());
            };
            keep_neighbors_in_limits(&mut accepted.neighbors);
            let frame = wire::link_message::Body::HelloAck(wire::HelloAck {
                accepted: Some(accepted.clone()),
            });
            let peer =
                accept_peer_hello(&ctx, accepted, ctx.expected_peer).map_err(protocol_status)?;
            Ok((frame, peer))
        };
        match answered.await {
            Ok((frame, peer)) => {
                peer_frame = frame;
                (peer, snapshot)
            }
            // A relay's refusal of the credential can outrun its LinkClose too.
            Err(_) if carrier.close_reason() == Some(wire::LinkCloseReason::AuthExpired) => {
                return Err(
                    tonic::Status::unauthenticated("the relay refused the credential").into(),
                );
            }
            // A host that no longer trusts this one can say so by its
            // connection's end rather than a LinkClose: refusing this
            // host's certificate after a handshake that seemed done (as
            // TLS 1.3 lets a server), or closing a resumed link whose
            // close outran its LinkClose. Either way the end carries the
            // revocation, and every dial reads it here.
            Err(_) if carrier.close_reason() == Some(wire::LinkCloseReason::UserRevoked) => {
                return Err(super::ChannelError::Revoked.status().into());
            }
            Err(error) => return Err(error),
        }
    } else {
        let first =
            match tokio::time::timeout(LINK_CONNECT_HELLO_TIMEOUT, read_message(&mut source)).await
            {
                Ok(Ok(Some(first))) => first,
                Ok(Ok(None)) => return Ok(()),
                Ok(Err(error)) => {
                    write_message(&mut sink, &protocol_error_link_close(error.to_string())).await?;
                    carrier.close(wire::LinkCloseReason::ProtocolError);
                    return Ok(());
                }
                Err(_) => {
                    carrier.close(wire::LinkCloseReason::ProtocolError);
                    return Ok(());
                }
            };
        let hello_bytes = prost::Message::encoded_len(&first);
        let Some(wire::link_message::Body::Hello(mut hello)) = first.body else {
            write_message(&mut sink, &protocol_error_link_close("expected hello")).await?;
            carrier.close(wire::LinkCloseReason::ProtocolError);
            return Ok(());
        };
        // How close real Hellos come to their bound, as a relay sees them.
        if ctx.accounts.is_some() {
            tracing::info!(
                bytes = hello_bytes,
                neighbors = hello.neighbors.len(),
                limit = wire::HELLO_SIZE_LIMIT,
                "a link's hello arrived"
            );
        }
        keep_neighbors_in_limits(&mut hello.neighbors);
        // The core records its inputs on the drive, so the credential
        // stays here.
        peer_frame = wire::link_message::Body::Hello(wire::Hello {
            auth_token: None,
            ..hello.clone()
        });
        let session = match authenticate_hello(&ctx, &hello).await {
            Ok(session) => session,
            Err(status) => {
                tracing::warn!(%status, "the link's hello was refused");
                write_message(&mut sink, &auth_expired_link_close()).await?;
                carrier.close(wire::LinkCloseReason::AuthExpired);
                return Ok(());
            }
        };
        if let (Some(accounts), Some(session)) = (ctx.accounts.clone(), session.as_ref()) {
            let (links, incoming) = accounts.account(session.user().user_id).await;
            ctx.links = links;
            ctx.incoming_streams_tx = Some(incoming);
            ctx.link_role = LinkRole::CloudRelay;
        }
        let snapshot = neighbor_snapshot(&ctx, carrier.as_ref()).await;
        let mut peer = match accept_peer_hello(&ctx, hello, ctx.authenticated_peer) {
            Ok(peer) => peer,
            Err(error) => {
                write_message(&mut sink, &refused_link_close(error)).await?;
                carrier.close(wire::LinkCloseReason::ProtocolError);
                return Ok(());
            }
        };
        if let Some(user) = session.as_ref().map(LinkAuthSession::user) {
            if !user.admits(peer.0.id) {
                tracing::warn!(host = %peer.0.id, only = ?user.only_host, "a sandbox's token came from another host");
                write_message(&mut sink, &auth_expired_link_close()).await?;
                carrier.close(wire::LinkCloseReason::AuthExpired);
                return Ok(());
            }
            peer.0.capabilities.sandbox = user.only_host.is_some();
        }
        tracing::debug!(
            peer = %peer.0.id,
            runtime_instance = ?peer.1,
            "accepted a link from a peer"
        );
        observed = ctx.observed(carrier.as_ref(), session.as_ref());
        let ack = accepted_hello_ack(&ctx, &snapshot, peer.0.id, &own, observed);
        // A resumed link's answer waits for the core to take the
        // identity its ticket names.
        if ctx.resumed.is_some() {
            held_ack = Some(ack);
        } else {
            ctx.refund();
            write_message(&mut sink, &ack).await?;
        }
        ctx.acceptor_session = session;
        (peer, snapshot)
    };

    run_established(
        ctx,
        carrier,
        sink,
        source,
        held_ack,
        (peer_host, peer_instance, dialled, peer_frame),
        Told {
            neighbors: snapshot.into_iter().map(|host| host.id).collect(),
            addresses,
            observed,
        },
    )
    .await
}

/// What this end told its peer in the handshake, so it tells it again
/// only of a change.
struct Told {
    /// The neighbor snapshot.
    neighbors: Vec<HostId>,
    /// Where this host can be reached, watched while the link lists it.
    addresses: Option<watch::Receiver<crate::routing::OwnAddresses>>,
    /// On a relay, the address the peer was told its packets come from.
    observed: Option<std::net::SocketAddr>,
}

/// Where this host can be reached, once that changes from what the link
/// last told its peer; never, on a link that lists nothing.
async fn addresses_changed(
    addresses: &mut Option<watch::Receiver<crate::routing::OwnAddresses>>,
) -> crate::routing::OwnAddresses {
    let Some(addresses) = addresses else {
        return future::pending().await;
    };
    if addresses.changed().await.is_err() {
        return future::pending().await;
    }
    addresses.borrow_and_update().clone()
}

fn addresses_message(own: &crate::routing::OwnAddresses) -> wire::LinkMessage {
    wire::LinkMessage {
        body: Some(wire::link_message::Body::Addresses(wire::Addresses {
            addrs: own.listed.iter().map(ToString::to_string).collect(),
            public_addr: own.public.map(|addr| addr.to_string()),
        })),
    }
}

/// The neighbors a link's handshake lists: none on a link through a
/// forwarder, since forwarding is one hop.
async fn neighbor_snapshot(ctx: &LinkCtx, carrier: &QuicCarrier) -> Vec<Host> {
    if carrier.kind() == CarrierKind::Forwarded {
        return Vec::new();
    }
    ctx.links.neighbor_snapshot().await
}

async fn read_first(
    source: &mut super::ControlSource,
    expected: &'static str,
) -> Result<wire::LinkMessage, LinkError> {
    match read_message(source).await? {
        Some(message) => Ok(message),
        None => Err(tonic::Status::unavailable(format!("link closed before {expected}")).into()),
    }
}

async fn authenticate_hello(
    ctx: &LinkCtx,
    hello: &wire::Hello,
) -> Result<Option<LinkAuthSession>, tonic::Status> {
    let Some(authenticator) = &ctx.authenticator else {
        return Ok(ctx.acceptor_session.clone());
    };
    let token = hello
        .auth_token
        .as_deref()
        .filter(|token| !token.is_empty())
        .ok_or_else(|| tonic::Status::unauthenticated("missing link authorization"))?;
    let user = authenticator.authenticate_token(token).await?;
    Ok(Some(LinkAuthSession::new(user, authenticator.clone())))
}

async fn run_established(
    mut ctx: LinkCtx,
    carrier: Arc<QuicCarrier>,
    mut sink: super::ControlSink,
    mut source: super::ControlSource,
    held_ack: Option<wire::LinkMessage>,
    peer: (Host, RuntimeInstance, bool, wire::link_message::Body),
    mut told: Told,
) -> Result<(), LinkError> {
    let (peer_host, peer_instance, dialled, peer_frame) = peer;
    if ctx
        .shutdown_rx
        .as_ref()
        .is_some_and(|shutdown| *shutdown.borrow())
    {
        let status = tonic::Status::unavailable("link connector is shutting down");
        signal_establishment(ctx.take_established_tx(), Err(clone_status(&status)));
        carrier.close(wire::LinkCloseReason::UserShutdown);
        return Err(status.into());
    }
    let link = LinkId::new(peer_host.id);
    let link_role = if ctx.connector_auth.is_some() {
        LinkRole::CloudRelay
    } else {
        ctx.link_role
    };
    let admission = ctx
        .acceptor_session
        .as_ref()
        .map(|session| LinkAdmission::CloudToken {
            tier: session.tier(),
        })
        .unwrap_or(LinkAdmission::PinnedKey);
    // At the relay, a host's link to it is a direct link to that host.
    let carrier_tag = match (link_role, carrier.kind()) {
        (LinkRole::CloudRelay, _) => CarrierKind::Relay,
        (LinkRole::Peer, CarrierKind::Relay) => CarrierKind::Direct,
        (LinkRole::Peer, kind) => kind,
    };
    // A resumed link is refused before it is registered: registering one
    // displaces the peer's other links and moves its route, which a host
    // unpaired since its ticket was issued must not do by resuming.
    if let Some(resumed) = &ctx.resumed {
        let pinned = match ctx.links.core() {
            Some(core) => core.pins(peer_host.id, resumed.key.clone()).await,
            None => false,
        };
        if !pinned {
            refuse_resumed(resumed, &mut sink, peer_host.id).await;
            carrier.close(wire::LinkCloseReason::UserRevoked);
            return Ok(());
        }
    }
    let (out_tx, mut out_rx) = mpsc::channel(256);
    let registration = ctx
        .links
        .register_displacing(
            link,
            peer_host.clone(),
            out_tx.clone(),
            LinkProperties {
                role: link_role,
                admission,
                carrier: carrier_tag,
                runtime_instance: peer_instance,
                direct_order: (link_role == LinkRole::Peer && carrier_tag == CarrierKind::Direct)
                    .then(|| {
                        crate::routing::direct_order(ctx.local_host.id(), peer_host.id, dialled)
                    }),
            },
            &told.neighbors,
            Some(carrier.clone()),
        )
        .await;
    let Some(Registration {
        close_rx: mut link_close_rx,
        displaced,
    }) = registration
    else {
        signal_establishment(ctx.take_established_tx(), Ok(peer_host));
        carrier.close(wire::LinkCloseReason::UserShutdown);
        return Ok(());
    };
    let registered = Registered {
        links: Some(ctx.links.clone()),
        link,
    };
    // An unpair publishes the trust store without the host, then closes
    // the links the registry holds for it. A link whose handshake passed
    // the host's key before the unpair, and registers after the closing,
    // is not among them, and would carry on with a host this one no
    // longer trusts. Read after registering, the store still holds the
    // host only while the closing is yet to come, which then finds this
    // link; so the link is closed by the one or the other, saying
    // USER_REVOKED either way. A resumed link's key is the core's to take,
    // below.
    if link_role == LinkRole::Peer
        && admission == LinkAdmission::PinnedKey
        && ctx.resumed.is_none()
        && let Some(core) = ctx.links.core()
        && !core.trusts(peer_host.id)
    {
        let _ = write_message(&mut sink, &link_close(wire::LinkCloseReason::UserRevoked)).await;
        registered.leave(wire::LinkCloseReason::UserRevoked).await;
        carrier.close(wire::LinkCloseReason::UserRevoked);
        return Ok(());
    }
    // The core hears of the link once it is registered, so a route it
    // lists finds the link's carrier, and of the hosts its peer reaches as
    // the peer said them. Nothing picks a link to open a channel on but
    // from the routes the core lists.
    let up = crate::LinkEvent::LinkUp {
        link: link.core(),
        peer: core_host(peer_host.id),
        kind: carrier_tag,
        // Said here as well as when the path driver moves the link, since
        // the driver tells the core only of a path that changes.
        lan: carrier_tag == CarrierKind::Direct
            && carrier.path_kind() == crate::link::link_log::PathKind::Lan,
        resumed: ctx
            .resumed
            .as_ref()
            .map(|resumed| core_ring::PublicKey(resumed.key.clone())),
    };
    match held_ack {
        None => ctx.report(up),
        // Nothing the peer sent early is read until the core takes the
        // identity its ticket names: the streams wait in the carrier, and
        // the Hello's answer with them. One the core refuses is reset with
        // the revocation, as a full handshake's verifier would refuse it.
        Some(ack) => {
            let taken = match ctx.links.core() {
                Some(core) => core.resumed(up).await,
                None => false,
            };
            // The key may have been unpinned since it was checked above.
            if !taken {
                if let Some(resumed) = &ctx.resumed {
                    refuse_resumed(resumed, &mut sink, peer_host.id).await;
                }
                registered.leave(wire::LinkCloseReason::UserRevoked).await;
                carrier.close(wire::LinkCloseReason::UserRevoked);
                return Ok(());
            }
            ctx.refund();
            write_message(&mut sink, &ack).await?;
        }
    }
    // Only now do the links this one replaced go: the core has heard of
    // this one first (see `Displaced`).
    drop(displaced);
    let logged = LinkEvent {
        peer: peer_host.id,
        event: LinkTransition::Up,
        path: carrier.path_kind(),
        // The dialling end knows it resumed by its early data being taken.
        resumed: ctx.resumed.is_some() || carrier.early_data() == EarlyData::Accepted,
        early_data: carrier.early_data(),
        first_packet_to_catch_up_ms: None,
    };
    logged.write(ctx.local_host.id());
    // Hand the link to the path driver only after `Up` is written, so a
    // fast punch never writes `PathChanged` ahead of `Up` in the link log.
    ctx.links
        .path_up(&link, peer_host.id, link_role, &carrier, logged.path);
    ctx.report_frame(link, peer_frame);
    if let Some(auth) = &ctx.connector_auth {
        ctx.report(auth.credential(link));
    }

    signal_establishment(ctx.take_established_tx(), Ok(peer_host.clone()));
    if link_role == LinkRole::Peer
        && let Some(core) = ctx.links.core()
    {
        core.sign_in_link_up(
            peer_host.id,
            peer_host.signed_in == Some(true),
            out_tx.clone(),
        );
    }

    let mut acceptor_auth = ctx.acceptor_session.clone();
    let mut connector_auth = ctx.connector_auth.clone();
    // The refresh under way, and who asked for it. The account service can
    // take many seconds to answer, and the link goes on meanwhile.
    let mut refreshing: Option<(TokenFetch, oneshot::Sender<_>)> = None;
    let mut shutdown_rx = ctx.shutdown_rx.clone();
    let mut close_reason = wire::LinkCloseReason::Unspecified;
    let mut close_status = None;
    let mut peer_revoked_us = false;
    let observing = ctx.observes.is_some();
    let mut observe = tokio::time::interval(OBSERVE_EVERY);
    observe.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    loop {
        let auth_expiry = acceptor_auth.as_ref().map(|auth| {
            ctx.clock
                .sleep_until(system_time_ms(auth.user().expires_at))
        });
        tokio::select! {
            inbound = read_message(&mut source) => {
                let message = match inbound {
                    Ok(Some(message)) => message,
                    Ok(None) => break,
                    Err(error) => {
                        let _ = out_tx.send(protocol_error_link_close(error.to_string())).await;
                        close_reason = wire::LinkCloseReason::ProtocolError;
                        break;
                    }
                };
                // A message this build does not know decodes with no body.
                // It is dropped and the link carries on, so a later build
                // can add a control message without both ends updating
                // together.
                let Some(body) = message.body else {
                    tracing::debug!("ignored a control message this build does not know");
                    continue;
                };
                match handle_control_body(&ctx, link, body, acceptor_auth.as_mut()).await {
                    ControlAction::Continue => {}
                    ControlAction::Close(reason, status) => {
                        if reason == wire::LinkCloseReason::UserRevoked {
                            peer_revoked_us = true;
                        }
                        close_reason = reason;
                        close_status = status;
                        break;
                    }
                    ControlAction::ReplyAndClose(message, reason) => {
                        let _ = out_tx.send(*message).await;
                        close_reason = reason;
                        break;
                    }
                }
            }
            own = addresses_changed(&mut told.addresses) => {
                if let Err(error) = write_message(&mut sink, &addresses_message(&own)).await {
                    close_status = Some(tonic::Status::unavailable(error.to_string()));
                    break;
                }
            }
            _ = observe.tick(), if observing => {
                match ctx.observed(carrier.as_ref(), acceptor_auth.as_ref()) {
                    Some(seen) if told.observed != Some(seen) => {
                        let message = wire::LinkMessage {
                            body: Some(wire::link_message::Body::ObservedAddress(
                                wire::ObservedAddress { addr: seen.to_string() },
                            )),
                        };
                        if let Err(error) = write_message(&mut sink, &message).await {
                            close_status = Some(tonic::Status::unavailable(error.to_string()));
                            break;
                        }
                        told.observed = Some(seen);
                    }
                    Some(_) => {}
                    // A host that went free is told nothing, and is told
                    // afresh once it pays again.
                    None => told.observed = None,
                }
            }
            outbound = out_rx.recv() => {
                let Some(message) = outbound else { break };
                if let Err(error) = write_message(&mut sink, &message).await {
                    close_status = Some(tonic::Status::unavailable(error.to_string()));
                    break;
                }
            }
            stream = carrier.accept_stream() => {
                let Some(stream) = stream else {
                    if let Some((reason, status)) =
                        last_word(&ctx, link, &mut source).await
                    {
                        if reason == wire::LinkCloseReason::UserRevoked {
                            peer_revoked_us = true;
                        }
                        close_reason = reason;
                        close_status = status;
                    }
                    break;
                };
                spawn_inbound_dispatch(ctx.clone(), peer_host.id, stream);
            }
            _ = maybe_policy_sleep(auth_expiry), if acceptor_auth.is_some() => {
                tracing::warn!("the link's authorization expired");
                // The pairs through the link end and both ends are told
                // before the link itself goes.
                ctx.links.expire(&link).await;
                let _ = write_message(&mut sink, &auth_expired_link_close()).await;
                close_reason = wire::LinkCloseReason::AuthExpired;
                break;
            }
            request = receive_refresh_request(ctx.refresh_rx.as_ref()), if connector_auth.is_some() && refreshing.is_none() => {
                let Some(request) = request else { continue };
                let Some(auth) = connector_auth.as_ref() else { continue };
                refreshing = Some((auth.fetch(), request.response));
            }
            fetched = fetched_token(refreshing.as_mut().map(|(fetch, _)| fetch)) => {
                let Some((_, response)) = refreshing.take() else { continue };
                let Some(auth) = connector_auth.as_mut() else { continue };
                match fetched {
                    Ok(token) => {
                        let tier = token.tier;
                        let message = auth.renew(token);
                        if let Err(error) = write_message(&mut sink, &message).await {
                            let _ = response.send(Err(tonic::Status::unavailable(error.to_string())));
                            break;
                        }
                        auth.presented(link, &ctx);
                        let _ = response.send(Ok(tier));
                    }
                    Err(status) => {
                        if refresh_refusal_is_worth_a_line(&status) {
                            tracing::warn!(%status, "the link's credential refresh was refused");
                        }
                        let _ = response.send(Err(clone_status(&status)));
                        // Nobody answered. The credential presented last
                        // still stands, and the core asks again.
                        if status.code() == tonic::Code::Unavailable { continue; }
                        close_status = Some(status);
                        break;
                    }
                }
            }
            request = link_close_rx.recv() => {
                close_status = Some(match request {
                    Some(LinkCloseRequest::OutgoingQueueFull) => tonic::Status::resource_exhausted("link outgoing queue full"),
                    Some(LinkCloseRequest::Released) => tonic::Status::permission_denied("this host released its peer links"),
                    Some(LinkCloseRequest::Superseded) => tonic::Status::unavailable("direct link superseded"),
                    Some(LinkCloseRequest::CallsFailed) => tonic::Status::unavailable("no call channel opened on the link"),
                    Some(LinkCloseRequest::ForwarderGone) => tonic::Status::unavailable("the link to the forwarder carrying it went"),
                    Some(LinkCloseRequest::PeerRevoked) => tonic::Status::permission_denied("the peer no longer trusts this host"),
                    Some(LinkCloseRequest::Revoked) => {
                        let _ = write_message(&mut sink, &link_close(wire::LinkCloseReason::UserRevoked)).await;
                        close_reason = wire::LinkCloseReason::UserRevoked;
                        tonic::Status::permission_denied("peer trust was revoked")
                    }
                    None => tonic::Status::unavailable("link closed"),
                });
                break;
            }
            _ = wait_for_connector_shutdown(&mut shutdown_rx) => {
                let message = link_close(wire::LinkCloseReason::UserShutdown);
                let _ = write_message(&mut sink, &message).await;
                close_reason = wire::LinkCloseReason::UserShutdown;
                break;
            }
            reason = carrier.closed() => {
                close_reason = reason;
                if let Some((reason, status)) =
                    last_word(&ctx, link, &mut source).await
                {
                    if reason == wire::LinkCloseReason::UserRevoked {
                        peer_revoked_us = true;
                    }
                    close_reason = reason;
                    close_status = status;
                }
                break;
            }
        }
    }

    // A connection the peer closed saying USER_REVOKED is its word, whether
    // its close message was read first, the connection's end was seen
    // first, or the control stream simply ended with it. This side has not
    // closed the carrier yet, so any reason it gives is the peer's.
    if carrier.close_reason() == Some(wire::LinkCloseReason::UserRevoked) {
        peer_revoked_us = true;
    }
    // Drain control messages already queued before closing, most importantly
    // the protocol close emitted for an invalid inbound frame.
    while let Ok(message) = out_rx.try_recv() {
        let _ = write_message(&mut sink, &message).await;
    }
    if peer_revoked_us {
        // Evict this link and close its carrier and sibling links before
        // telling the core `PeerRevoked`, then report `LinkDown` after
        // `PeerRevoked`: callers woken by the revoked mark find no lingering
        // carrier, and `reach` already sees `revoked` on `LinkDown` so it
        // does not start a spurious redial.
        ctx.links.remove(&link).await;
        carrier.close(close_reason);
        peer_revoked(&ctx, link, peer_host.id).await;
        registered.leave(close_reason).await;
    } else {
        registered.leave(close_reason).await;
        carrier.close(close_reason);
    }
    LinkEvent {
        event: LinkTransition::Down,
        first_packet_to_catch_up_ms: None,
        ..logged
    }
    .write(ctx.local_host.id());
    match close_status {
        Some(status) => Err(status.into()),
        None => Ok(()),
    }
}

/// The peer's close, saying why, from what it sent before its connection
/// ended. The close arrives just ahead of the end, and the end can be
/// noticed first, with the close still unread; the connection is gone, so
/// what is left to read runs out at once.
async fn last_word(
    ctx: &LinkCtx,
    link: LinkId,
    source: &mut super::ControlSource,
) -> Option<(wire::LinkCloseReason, Option<tonic::Status>)> {
    while let Ok(Some(message)) = read_message(source).await {
        if let Some(body @ wire::link_message::Body::LinkClose(_)) = message.body
            && let ControlAction::Close(reason, status) =
                handle_control_body(ctx, link, body, None).await
        {
            return Some((reason, status));
        }
    }
    None
}

/// Hands a stream the peer opened to this host's server. A stream is its
/// opener's own: the link's handshake authenticated the host at its other
/// end, and nothing on a link reaches any other host. A context with no
/// server, a relay's, resets it.
fn spawn_inbound_dispatch(ctx: LinkCtx, peer: HostId, mut stream: super::ByteStream) {
    tokio::spawn(async move {
        let Some(sender) = &ctx.incoming_streams_tx else {
            stream.reset();
            return;
        };
        let inbound = super::InboundStream {
            adjacent_peer: peer,
            stream,
        };
        if let Err(mut error) = sender.send(inbound).await {
            error.0.stream.reset();
        }
    });
}

enum ControlAction {
    Continue,
    Close(wire::LinkCloseReason, Option<tonic::Status>),
    /// Boxed: the control message dwarfs every other variant, and this one
    /// is the rare terminal path.
    ReplyAndClose(Box<wire::LinkMessage>, wire::LinkCloseReason),
}

async fn handle_control_body(
    ctx: &LinkCtx,
    link: LinkId,
    body: wire::link_message::Body,
    acceptor_auth: Option<&mut LinkAuthSession>,
) -> ControlAction {
    match body {
        body @ (wire::link_message::Body::NeighborUp(_)
        | wire::link_message::Body::NeighborDown(_)) => {
            // A neighbor announced is held to what a handshake's host is,
            // but the link stays: a later build may widen those limits, and
            // one such host must not cut this one off from all the others.
            if let wire::link_message::Body::NeighborUp(up) = &body
                && let Err(error) = up
                    .host
                    .clone()
                    .ok_or_else(|| "NeighborUp.host is required".to_string())
                    .and_then(host_from_wire)
            {
                tracing::warn!(%error, "skipping a neighbor outside this build's limits");
                return ControlAction::Continue;
            }
            ctx.report_frame(link, body);
            ControlAction::Continue
        }
        wire::link_message::Body::Reauth(reauth) => {
            let Some(auth) = acceptor_auth else {
                return ControlAction::ReplyAndClose(
                    Box::new(protocol_error_link_close(
                        "reauth received on unauthenticated link",
                    )),
                    wire::LinkCloseReason::ProtocolError,
                );
            };
            match auth
                .authenticator
                .authenticate_token(&reauth.auth_token)
                .await
            {
                Ok(user) if !user.admits(link.peer()) => {
                    tracing::warn!(host = %link.peer(), only = ?user.only_host, "a sandbox's token came from another host");
                    ControlAction::ReplyAndClose(
                        Box::new(auth_expired_link_close()),
                        wire::LinkCloseReason::AuthExpired,
                    )
                }
                Ok(user) => match auth.apply_reauth(user) {
                    Ok(()) => {
                        // A lapse to free stops the streams through the link
                        // too: the forwarding core cuts them as it hears.
                        ctx.links.update_cloud_tier(&link, auth.tier()).await;
                        ControlAction::Continue
                    }
                    Err(error) => {
                        tracing::warn!(
                            original_user_id = %error.original_user_id,
                            reauth_user_id = %error.reauth_user_id,
                            "link reauth user mismatch"
                        );
                        ControlAction::ReplyAndClose(
                            Box::new(auth_expired_link_close()),
                            wire::LinkCloseReason::AuthExpired,
                        )
                    }
                },
                Err(status) => {
                    tracing::warn!(%status, "the link's reauthentication was refused");
                    ControlAction::ReplyAndClose(
                        Box::new(auth_expired_link_close()),
                        wire::LinkCloseReason::AuthExpired,
                    )
                }
            }
        }
        wire::link_message::Body::LinkClose(close) => {
            let reason = wire::LinkCloseReason::try_from(close.reason)
                .unwrap_or(wire::LinkCloseReason::Unspecified);
            ControlAction::Close(reason, link_close_status(&close))
        }
        // The relay saw another link of this account present a paid plan:
        // the core refreshes this link's credential as its timer would.
        body @ wire::link_message::Body::RefreshCredential(_) => {
            ctx.report_frame(link, body);
            ControlAction::Continue
        }
        // The links the forwarder no longer carries go before the core
        // hears why, so it reads the host by the refusal and not by a
        // link that merely went.
        wire::link_message::Body::ForwardRefused(refused) => {
            if let Ok(host) = HostId::from_slice(&refused.dst) {
                let reason = wire::ForwardRefusal::try_from(refused.reason)
                    .unwrap_or(wire::ForwardRefusal::Unspecified);
                ctx.links.close_forwarded(host, link.core(), reason).await;
                if let Some(paths) = ctx.links.paths() {
                    paths.forward_refused(host, link.core(), reason);
                }
            }
            ctx.report_frame(link, wire::link_message::Body::ForwardRefused(refused));
            ControlAction::Continue
        }
        // The core keeps what a peer lists and what the relay sees.
        body @ (wire::link_message::Body::Addresses(_)
        | wire::link_message::Body::ObservedAddress(_)) => {
            ctx.report_frame(link, body);
            ControlAction::Continue
        }
        // The profile's edge keeps the sign-in offers paired peers make
        // each other: they move accounts, not routes.
        body @ (wire::link_message::Body::SignInOffer(_)
        | wire::link_message::Body::SignInAnswer(_)
        | wire::link_message::Body::SignInTicket(_)) => {
            if ctx.link_role == LinkRole::Peer
                && let Some(core) = ctx.links.core()
            {
                core.sign_in_frame(link.peer(), body);
            }
            ControlAction::Continue
        }
        // The handshake is one exchange; a repeat is a protocol error.
        wire::link_message::Body::Hello(_) | wire::link_message::Body::HelloAck(_) => {
            ControlAction::ReplyAndClose(
                Box::new(protocol_error_link_close("illegal post-handshake message")),
                wire::LinkCloseReason::ProtocolError,
            )
        }
    }
}

/// The peer a handshake's Hello names, with its runtime instance.
/// `expected` is the peer the carrier already proved or the dial was made
/// to, when there is one.
fn accept_peer_hello(
    ctx: &LinkCtx,
    hello: wire::Hello,
    expected: Option<HostId>,
) -> Result<(Host, RuntimeInstance), wire::Error> {
    let host = hello
        .host
        .ok_or_else(|| "Hello.host is required".to_string())
        .and_then(|host| host_from_wire(host).map_err(|error| error.to_string()))
        .map_err(invalid_argument_error)?;
    if let Some(expected) = expected
        && host.id != expected
    {
        return Err(invalid_argument_error(format!(
            "Hello.host_id {} does not match expected peer {}",
            host.id, expected
        )));
    }
    if host.id == ctx.local_host.id() {
        return Err(host_id_collision_error(format!(
            "peer host_id {} matches local host_id",
            host.id
        )));
    }
    let runtime_instance =
        RuntimeInstance::from_wire(&hello.runtime_instance_id).map_err(invalid_argument_error)?;
    Ok((host, runtime_instance))
}

/// What a host's link to the relay opens with, for its dial to write the
/// moment it starts: the Hello presenting `token`, listing no addresses
/// (punching needs only what the relay sees), and the neighbors it lists.
pub async fn relay_opening(
    ctx: &LinkCtx,
    token: &str,
    forwarding: Option<super::quic::EarlyForwarding>,
) -> super::quic::Opening {
    let neighbors = ctx.links.neighbor_snapshot().await;
    let mut hello = own_hello(ctx, &neighbors, &crate::routing::OwnAddresses::default());
    hello.auth_token = Some(token.to_owned());
    super::quic::Opening {
        hello: wire::LinkMessage {
            body: Some(wire::link_message::Body::Hello(hello)),
        },
        neighbors,
        forwarding,
    }
}

/// This host's Hello, listing `neighbors` and the addresses in `own`.
fn own_hello(ctx: &LinkCtx, neighbors: &[Host], own: &crate::routing::OwnAddresses) -> wire::Hello {
    wire::Hello {
        host: Some(host_to_wire(&ctx.local_host.snapshot())),
        neighbors: neighbors.iter().map(host_to_wire).collect(),
        auth_token: None,
        runtime_instance_id: ctx.local_host.runtime_instance().to_wire(),
        addrs: own.listed.iter().map(ToString::to_string).collect(),
        public_addr: own.public.map(|addr| addr.to_string()),
        observed_addr: None,
    }
}

fn connector_hello(
    ctx: &LinkCtx,
    snapshot: &[Host],
    own: &crate::routing::OwnAddresses,
) -> wire::LinkMessage {
    let mut hello = own_hello(ctx, snapshot, own);
    hello.auth_token = ctx
        .connector_auth
        .as_ref()
        .map(|auth| auth.token.token.clone());
    wire::LinkMessage {
        body: Some(wire::link_message::Body::Hello(hello)),
    }
}

fn accepted_hello_ack(
    ctx: &LinkCtx,
    snapshot: &[Host],
    peer: HostId,
    own: &crate::routing::OwnAddresses,
    observed: Option<std::net::SocketAddr>,
) -> wire::LinkMessage {
    let neighbors = snapshot
        .iter()
        .filter(|host| host.id != peer)
        .cloned()
        .collect::<Vec<_>>();
    let mut hello = own_hello(ctx, &neighbors, own);
    hello.observed_addr = observed.map(|addr| addr.to_string());
    wire::LinkMessage {
        body: Some(wire::link_message::Body::HelloAck(wire::HelloAck {
            accepted: Some(hello),
        })),
    }
}

/// Leaves out of a handshake's list, before the core reads it, a neighbor
/// outside this build's limits. It is skipped, not refused: a later build
/// may widen them, and refusing would keep this host off the link until
/// that neighbor went away.
fn keep_neighbors_in_limits(neighbors: &mut Vec<wire::Host>) {
    neighbors.retain(|host| {
        host_from_wire(host.clone())
            .inspect_err(|error| {
                tracing::warn!(%error, "skipping a neighbor outside this build's limits");
            })
            .is_ok()
    });
}

fn invalid_argument_error(message: impl Into<String>) -> wire::Error {
    net_error::invalid_argument(message)
}

fn host_id_collision_error(message: impl Into<String>) -> wire::Error {
    net_error::error(wire::ErrorCode::AlreadyExists, message)
}

fn auth_expired_link_close() -> wire::LinkMessage {
    wire::LinkMessage {
        body: Some(wire::link_message::Body::LinkClose(wire::LinkClose {
            reason: wire::LinkCloseReason::AuthExpired as i32,
            error: Some(wire::Error {
                code: wire::ErrorCode::Unauthenticated as i32,
                message: "link authorization expired".to_string(),
                details: Vec::new(),
            }),
        })),
    }
}

fn link_close(reason: wire::LinkCloseReason) -> wire::LinkMessage {
    wire::LinkMessage {
        body: Some(wire::link_message::Body::LinkClose(wire::LinkClose {
            reason: reason as i32,
            error: None,
        })),
    }
}

fn link_close_status(close: &wire::LinkClose) -> Option<tonic::Status> {
    let reason =
        wire::LinkCloseReason::try_from(close.reason).unwrap_or(wire::LinkCloseReason::Unspecified);
    if let Some(error) = close.error.clone() {
        return Some(protocol_status(error));
    }
    (reason == wire::LinkCloseReason::VersionMismatch)
        .then(|| protocol_status(net_error::version_mismatch()))
}

/// A refresh refused for want of payment is the plan's word, not a fault.
fn refresh_refusal_is_worth_a_line(status: &tonic::Status) -> bool {
    net_error::from_status(status).and_then(|error| error.reason())
        != Some(wire::ErrorReason::PaymentRequired)
}

/// `peer` said on `link` that it no longer trusts this host. Its other
/// links go first, so no call that hears of it picks one of them.
async fn peer_revoked(ctx: &LinkCtx, link: LinkId, peer: HostId) {
    ctx.links.forsake(peer, link).await;
    ctx.report(crate::LinkEvent::PeerRevoked {
        host: core_host(peer),
    });
}

/// Tells the peer of a resumed link whose ticket names a key not pinned
/// for it that this host no longer trusts it, as a full handshake's
/// verifier would refuse its certificate. The caller closes the link.
async fn refuse_resumed(resumed: &Resumed, sink: &mut super::ControlSink, peer: HostId) {
    tracing::info!(
        %peer,
        "refused a resumed link: its ticket names a key not pinned for its peer"
    );
    // A close sent while the handshake is finishing goes out in handshake
    // packets too, where QUIC strips its reason, and the peer reads that
    // one first: it would hear only that its connection was lost, perhaps
    // before the LinkClose. Once the handshake is over the close says why.
    let _ = resumed.handshaken.clone().wait_for(|over| *over).await;
    let _ = write_message(sink, &link_close(wire::LinkCloseReason::UserRevoked)).await;
}

/// A registered link, taken out of the registry, with the core told it
/// went, however the link's task ends. A task aborted once its link is
/// registered (a dial whose caller stopped waiting for it) runs nothing
/// past the await it was parked at, and a link left registered with no
/// task serving it stays up to every reader and is waited on by every
/// close.
struct Registered {
    links: Option<Arc<LinkRegistry>>,
    link: LinkId,
}

impl Registered {
    async fn leave(mut self, reason: wire::LinkCloseReason) {
        if let Some(links) = self.links.take() {
            leave(&links, self.link, reason).await;
        }
    }
}

impl Drop for Registered {
    fn drop(&mut self) {
        let (Some(links), Ok(runtime)) = (self.links.take(), tokio::runtime::Handle::try_current())
        else {
            return;
        };
        let link = self.link;
        runtime.spawn(async move {
            leave(&links, link, wire::LinkCloseReason::Unspecified).await;
        });
    }
}

async fn leave(links: &LinkRegistry, link: LinkId, reason: wire::LinkCloseReason) {
    if let Some(core) = links.core() {
        core.report(crate::LinkEvent::LinkDown {
            link: link.core(),
            reason,
        });
    }
    links.remove(&link).await;
}

async fn receive_refresh_request(
    refresh_rx: Option<&LinkConnectorRefreshReceiver>,
) -> Option<LinkConnectorRefreshRequest> {
    match refresh_rx {
        Some(rx) => match rx.lock().await.recv().await {
            Some(request) => Some(request),
            None => future::pending().await,
        },
        None => future::pending().await,
    }
}

async fn fetched_token(
    fetch: Option<&mut TokenFetch>,
) -> Result<LinkConnectorToken, tonic::Status> {
    match fetch {
        Some(fetch) => fetch.await,
        None => future::pending().await,
    }
}

async fn wait_for_connector_shutdown(shutdown_rx: &mut Option<watch::Receiver<bool>>) {
    let Some(shutdown_rx) = shutdown_rx else {
        future::pending::<()>().await;
        return;
    };
    loop {
        if *shutdown_rx.borrow() {
            return;
        }
        if shutdown_rx.changed().await.is_err() {
            future::pending::<()>().await;
        }
    }
}

async fn maybe_policy_sleep(sleep: Option<Pin<Box<dyn Future<Output = ()> + Send + 'static>>>) {
    match sleep {
        Some(sleep) => sleep.await,
        None => future::pending().await,
    }
}

fn clone_status(status: &tonic::Status) -> tonic::Status {
    let mut cloned = tonic::Status::with_details(
        status.code(),
        status.message().to_string(),
        Bytes::copy_from_slice(status.details()),
    );
    *cloned.metadata_mut() = status.metadata().clone();
    cloned
}

fn signal_establishment(sender: Option<EstablishmentSender>, result: Result<Host, tonic::Status>) {
    if let Some(sender) = sender {
        let _ = sender.send(result);
    }
}

/// Runs the dialling side of a link over `carrier`, answering once the
/// link is established or has failed to be.
pub fn spawn_connector(
    mut ctx: LinkCtx,
    carrier: Arc<QuicCarrier>,
) -> (ConnectorTask, EstablishmentReceiver) {
    let (established_tx, established_rx) = oneshot::channel();
    let established = Arc::new(StdRwLock::new(Some(established_tx)));
    ctx.established_tx = Some(established.clone());
    let task = tokio::spawn(async move {
        let result = run_link(ctx, carrier).await.map_err(link_error_status);
        if let Some(sender) = established
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
        {
            let status =
                result.as_ref().err().map(clone_status).unwrap_or_else(|| {
                    tonic::Status::unavailable("link closed before establishment")
                });
            let _ = sender.send(Err(status));
        }
        result
    });
    (task, established_rx)
}

fn link_error_status(error: LinkError) -> tonic::Status {
    match error {
        LinkError::Status(status) => status,
        LinkError::Io(error) => tonic::Status::unavailable(error.to_string()),
    }
}

/// A link closed for a message the protocol does not allow.
fn protocol_error_link_close(message: impl Into<String>) -> wire::LinkMessage {
    refused_link_close(protocol_error(message))
}

/// A link closed for the reason `error` gives: every handshake refusal.
fn refused_link_close(error: wire::Error) -> wire::LinkMessage {
    wire::LinkMessage {
        body: Some(wire::link_message::Body::LinkClose(wire::LinkClose {
            reason: wire::LinkCloseReason::ProtocolError as i32,
            error: Some(error),
        })),
    }
}

fn protocol_error(message: impl Into<String>) -> wire::Error {
    wire::Error {
        code: wire::ErrorCode::InvalidArgument as i32,
        message: message.into(),
        details: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link::{ControlSink, ControlSource, QuicCarrier};
    use crate::routing::Capabilities;

    #[derive(Clone)]
    struct FixedAuthenticator(AuthenticatedLinkUser);

    #[tonic::async_trait]
    impl LinkTokenAuthenticator for FixedAuthenticator {
        async fn authenticate_token(
            &self,
            _token: &str,
        ) -> Result<AuthenticatedLinkUser, tonic::Status> {
            Ok(self.0.clone())
        }
    }

    /// Whether the registry holds a link to `peer`.
    async fn linked(links: &LinkRegistry, peer: HostId) -> bool {
        links
            .links_per_peer()
            .await
            .iter()
            .any(|(host, _)| *host == peer)
    }

    fn host(id: u128) -> Host {
        Host {
            id: HostId::from_u128(id),
            name: format!("host-{id}"),
            version: "test".to_string(),
            capabilities: Capabilities::default(),
            signed_in: Some(false),
            platform: wire::Platform::Unspecified,
        }
    }

    async fn carrier_pair() -> (Arc<QuicCarrier>, Arc<QuicCarrier>) {
        crate::link::quic::stream_pair(crate::link::framed::FramedKind::RelayTcp).await
    }

    fn authenticated_user(
        user_id: Uuid,
        expires_at: SystemTime,
        tier: crate::Tier,
    ) -> AuthenticatedLinkUser {
        AuthenticatedLinkUser {
            user_id,
            client_id: "test-client".to_string(),
            only_host: None,
            expires_at,
            tier,
        }
    }

    fn hello(peer: &Host, auth_token: Option<&str>) -> wire::Hello {
        wire::Hello {
            host: Some(host_to_wire(peer)),
            neighbors: Vec::new(),
            auth_token: auth_token.map(str::to_string),
            runtime_instance_id: crate::routing::RuntimeInstance::random().to_wire(),
            addrs: Vec::new(),
            public_addr: None,
            observed_addr: None,
        }
    }

    async fn send_hello(sink: &mut ControlSink, peer: &Host, auth_token: Option<&str>) {
        write_message(
            sink,
            &wire::LinkMessage {
                body: Some(wire::link_message::Body::Hello(hello(peer, auth_token))),
            },
        )
        .await
        .unwrap();
    }

    async fn expect_accepted(source: &mut ControlSource) {
        let ack = read_message(source).await.unwrap().unwrap();
        assert!(matches!(
            ack.body,
            Some(wire::link_message::Body::HelloAck(wire::HelloAck {
                accepted: Some(_),
            }))
        ));
    }

    async fn expect_link_close(
        source: &mut ControlSource,
        expected: wire::LinkCloseReason,
    ) -> wire::LinkClose {
        let message = read_message(source).await.unwrap().unwrap();
        let Some(wire::link_message::Body::LinkClose(close)) = message.body else {
            panic!("expected LinkClose, got {message:?}");
        };
        assert_eq!(
            wire::LinkCloseReason::try_from(close.reason).unwrap(),
            expected
        );
        close
    }

    /// An account service that takes its time over a refresh does not hold
    /// the link up: told to stop meanwhile, it says goodbye at once.
    #[tokio::test]
    async fn a_link_waiting_for_a_fresh_credential_still_stops() {
        struct Silent(mpsc::Sender<()>);

        #[tonic::async_trait]
        impl LinkConnectorTokenRefresher for Silent {
            async fn refresh_routing_token(&self) -> Result<LinkConnectorToken, tonic::Status> {
                self.0.send(()).await.unwrap();
                future::pending().await
            }
        }

        let (dialled, accepted) = carrier_pair().await;
        assert!(accepted.accepted());
        let now = SystemTime::now();
        let expires_at = now + Duration::from_secs(3600);
        let user = authenticated_user(Uuid::new_v4(), expires_at, crate::Tier::Pro);
        let ctx = |id| {
            LinkCtx::new_live(
                LiveLocalHost::new(host(id)),
                Arc::new(LinkRegistry::new(HostId::from_u128(id))),
            )
        };
        let relay = ctx(1).with_token_authenticator(Arc::new(FixedAuthenticator(user)));
        let relay = tokio::spawn(run_link(relay, accepted));

        let (asked_tx, mut asked) = mpsc::channel(1);
        let (refresh, refresh_rx) = mpsc::channel(1);
        let (stop, stop_rx) = watch::channel(false);
        let token = LinkConnectorToken {
            token: "token".to_string(),
            expires_at,
            fetched_at: now,
            tier: crate::Tier::Pro,
        };
        let connector = ctx(2)
            .with_connector_auth(
                LinkConnectorAuth::new(token, Arc::new(Silent(asked_tx))),
                Some(Arc::new(tokio::sync::Mutex::new(refresh_rx))),
            )
            .with_shutdown(stop_rx);
        let connector = tokio::spawn(run_link(connector, dialled));

        let (response, _response) = oneshot::channel();
        refresh
            .send(LinkConnectorRefreshRequest { response })
            .await
            .unwrap();
        asked.recv().await.unwrap();
        stop.send(true).unwrap();
        for end in [connector, relay] {
            let _ = tokio::time::timeout(Duration::from_secs(5), end)
                .await
                .expect("the link stops while its refresh waits")
                .unwrap();
        }
    }

    /// A direct link over UDP writes its link log line when it comes up
    /// and again when it goes down, and the log reads both back.
    #[tokio::test]
    async fn link_log_names_a_direct_link_up_and_down() {
        use crate::identity::DeviceIdentity;
        use crate::link::LinkEndpoint;
        use crate::link::link_log::{EarlyData, LinkEvent, LinkTransition, PathKind};

        let traces = crate::link::link_log::captured::log();
        let dialler = DeviceIdentity::for_test(HostId::new_v4());
        let listener = DeviceIdentity::for_test(HostId::new_v4());
        let server = LinkEndpoint::bind_as(
            "127.0.0.1:0".parse().unwrap(),
            listener.host_id,
            Some(
                listener
                    .quic_server_config(
                        trust_for(&dialler),
                        &crate::link::resumption::SessionTickets::in_memory(16),
                    )
                    .unwrap(),
            ),
        )
        .unwrap();
        let client =
            LinkEndpoint::bind_as("127.0.0.1:0".parse().unwrap(), dialler.host_id, None).unwrap();
        let accept = async {
            let connection = server.endpoint.accept().await.unwrap().await.unwrap();
            let from = server.address_of(connection.remote_address());
            QuicCarrier::from_accepted(connection).with_path(PathKind::of_addr(from))
        };
        let dial = QuicCarrier::first_flight(
            &client,
            vec![crate::link::socket::Path::Direct(
                server.local_addr().unwrap(),
            )],
            false,
            &dialler,
            trust_for(&listener),
            listener.host_id,
            Duration::from_secs(5),
        );
        let (accepted, dialled) = tokio::join!(accept, dial);
        let dialled = dialled.unwrap();

        let (local, peer) = (host_for(&listener), host_for(&dialler));
        let links = Arc::new(LinkRegistry::new(local.id));
        let ctx = LinkCtx::new_live(LiveLocalHost::new(local.clone()), links.clone())
            .with_authenticated_peer(peer.id);
        let task = tokio::spawn(run_link(ctx, Arc::new(accepted)));
        let (mut sink, mut source) = dialled.control();
        send_hello(&mut sink, &peer, None).await;
        expect_accepted(&mut source).await;
        dialled.close(wire::LinkCloseReason::UserShutdown);
        let _ = task.await.unwrap();

        let up = LinkEvent {
            peer: peer.id,
            event: LinkTransition::Up,
            path: PathKind::Lan,
            resumed: false,
            early_data: EarlyData::None,
            first_packet_to_catch_up_ms: None,
        };
        let down = LinkEvent {
            event: LinkTransition::Down,
            ..up
        };
        assert_eq!(traces.link_log(local.id), [up, down]);
    }

    /// A link's task aborted once its link is registered, as a dial whose
    /// caller stops waiting aborts it, still takes the link out of the
    /// registry: closing every link waits for nothing.
    #[tokio::test]
    async fn an_aborted_link_task_leaves_the_registry() {
        use crate::identity::DeviceIdentity;
        use crate::link::LinkEndpoint;
        use crate::link::link_log::PathKind;

        let dialler = DeviceIdentity::for_test(HostId::new_v4());
        let listener = DeviceIdentity::for_test(HostId::new_v4());
        let server = LinkEndpoint::bind_as(
            "127.0.0.1:0".parse().unwrap(),
            listener.host_id,
            Some(
                listener
                    .quic_server_config(
                        trust_for(&dialler),
                        &crate::link::resumption::SessionTickets::in_memory(16),
                    )
                    .unwrap(),
            ),
        )
        .unwrap();
        let client =
            LinkEndpoint::bind_as("127.0.0.1:0".parse().unwrap(), dialler.host_id, None).unwrap();
        let accept = async {
            let connection = server.endpoint.accept().await.unwrap().await.unwrap();
            let from = server.address_of(connection.remote_address());
            QuicCarrier::from_accepted(connection).with_path(PathKind::of_addr(from))
        };
        let dial = QuicCarrier::first_flight(
            &client,
            vec![crate::link::socket::Path::Direct(
                server.local_addr().unwrap(),
            )],
            false,
            &dialler,
            trust_for(&listener),
            listener.host_id,
            Duration::from_secs(5),
        );
        let (accepted, dialled) = tokio::join!(accept, dial);
        let dialled = dialled.unwrap();

        let (local, peer) = (host_for(&listener), host_for(&dialler));
        let links = Arc::new(LinkRegistry::new(local.id));
        let ctx = LinkCtx::new_live(LiveLocalHost::new(local.clone()), links.clone())
            .with_authenticated_peer(peer.id);
        let task = tokio::spawn(run_link(ctx, Arc::new(accepted)));
        let (mut sink, mut source) = dialled.control();
        send_hello(&mut sink, &peer, None).await;
        expect_accepted(&mut source).await;
        assert!(links.native_carrier_to_peer(peer.id).await.is_some());

        task.abort();
        let _ = task.await;
        let closed = tokio::time::timeout(Duration::from_secs(5), links.close_peer_links()).await;
        assert!(
            closed.is_ok(),
            "closing every link waited on the aborted one"
        );
        assert!(links.native_carrier_to_peer(peer.id).await.is_none());
    }

    fn host_for(identity: &crate::identity::DeviceIdentity) -> Host {
        Host {
            id: identity.host_id,
            ..host(0)
        }
    }

    fn trust_for(peer: &crate::identity::DeviceIdentity) -> crate::trust::SharedTrustStore {
        let mut trust = crate::trust::TrustStore::default();
        trust
            .upsert_paired_peer(
                peer.host_id,
                peer.public_key().to_vec(),
                "peer".to_string(),
                None,
            )
            .unwrap();
        Arc::new(std::sync::RwLock::new(trust))
    }

    #[tokio::test(start_paused = true)]
    async fn authenticated_link_expires_without_reauthentication() {
        let local = host(1);
        let peer = host(2);
        let links = Arc::new(LinkRegistry::new(crate::HostId::nil()));
        let user = authenticated_user(
            Uuid::new_v4(),
            SystemTime::now() + Duration::from_secs(60),
            crate::Tier::Free,
        );
        let (connector_carrier, acceptor_carrier) = carrier_pair().await;
        let ctx = LinkCtx::new_live(LiveLocalHost::new(local), links.clone())
            .with_authenticated_peer(peer.id)
            .with_token_authenticator(Arc::new(FixedAuthenticator(user)));
        let task = tokio::spawn(run_link(ctx, acceptor_carrier.clone()));
        let (mut sink, mut source) = connector_carrier.control();

        send_hello(&mut sink, &peer, Some("initial-token")).await;
        expect_accepted(&mut source).await;
        assert!(linked(&links, peer.id).await);

        tokio::time::advance(Duration::from_secs(61)).await;
        let close = expect_link_close(&mut source, wire::LinkCloseReason::AuthExpired).await;
        assert_eq!(
            close.error.as_ref().map(|error| error.code),
            Some(wire::ErrorCode::Unauthenticated as i32)
        );
        assert_eq!(
            acceptor_carrier.closed().await,
            wire::LinkCloseReason::AuthExpired
        );
        task.await.unwrap().unwrap();
        assert!(!linked(&links, peer.id).await);
    }

    #[tokio::test]
    async fn reauthentication_for_another_user_expires_without_changing_tier() {
        let local = host(1);
        let peer = host(2);
        let user_id = Uuid::new_v4();
        let initial = authenticated_user(
            user_id,
            SystemTime::now() + Duration::from_secs(3600),
            crate::Tier::Free,
        );
        let other_user = authenticated_user(
            Uuid::new_v4(),
            SystemTime::now() + Duration::from_secs(3600),
            crate::Tier::Pro,
        );
        let session = LinkAuthSession::new(initial, FixedAuthenticator(other_user));
        let links = Arc::new(LinkRegistry::new(crate::HostId::nil()));
        let (connector_carrier, acceptor_carrier) = carrier_pair().await;
        let mut ctx =
            LinkCtx::new_live(LiveLocalHost::new(local), links).with_authenticated_peer(peer.id);
        ctx.acceptor_session = Some(session.clone());
        let task = tokio::spawn(run_link(ctx, acceptor_carrier.clone()));
        let (mut sink, mut source) = connector_carrier.control();

        send_hello(&mut sink, &peer, None).await;
        expect_accepted(&mut source).await;
        write_message(
            &mut sink,
            &wire::LinkMessage {
                body: Some(wire::link_message::Body::Reauth(wire::Reauth {
                    auth_token: "another-user-token".to_string(),
                })),
            },
        )
        .await
        .unwrap();

        expect_link_close(&mut source, wire::LinkCloseReason::AuthExpired).await;
        assert_eq!(session.tier(), crate::Tier::Free);
        assert_eq!(session.user().user_id, user_id);
        assert_eq!(
            acceptor_carrier.closed().await,
            wire::LinkCloseReason::AuthExpired
        );
        task.await.unwrap().unwrap();
    }

    /// A link resuming with a ticket whose key is not pinned for the host
    /// its Hello names is refused before it is registered, so the host's
    /// own link is not displaced by it.
    #[tokio::test]
    async fn a_refused_resumption_leaves_the_hosts_own_link_up() {
        let local = host(1);
        let peer = host(2);
        let links = Arc::new(LinkRegistry::new(crate::HostId::nil()));
        let (own_connector, own_acceptor) = carrier_pair().await;
        let ctx = LinkCtx::new_live(LiveLocalHost::new(local.clone()), links.clone())
            .with_authenticated_peer(peer.id);
        let own = tokio::spawn(run_link(ctx, own_acceptor));
        let (mut sink, mut source) = own_connector.control();
        send_hello(&mut sink, &peer, None).await;
        expect_accepted(&mut source).await;

        let (resuming_connector, resuming_acceptor) = carrier_pair().await;
        let (_, handshaken) = watch::channel(true);
        let ctx = LinkCtx::new_live(LiveLocalHost::new(local), links.clone())
            .with_resumed(vec![7; 32], handshaken);
        let refused = tokio::spawn(run_link(ctx, resuming_acceptor.clone()));
        let (mut resuming_sink, mut resuming_source) = resuming_connector.control();
        send_hello(&mut resuming_sink, &peer, None).await;
        expect_link_close(&mut resuming_source, wire::LinkCloseReason::UserRevoked).await;
        assert_eq!(
            resuming_acceptor.closed().await,
            wire::LinkCloseReason::UserRevoked
        );
        refused.await.unwrap().unwrap();

        assert!(linked(&links, peer.id).await, "the host's own link stays");
        assert!(!own.is_finished());
        own.abort();
    }

    /// A neighbor list from a later build, which lets a host carry more
    /// than this one allows, with the id of the one neighbor this build
    /// can take.
    fn neighbors_past_this_builds_limits() -> (Vec<wire::Host>, Vec<u8>) {
        let mut wide = host_to_wire(&host(3));
        wide.version = "1".repeat(1024);
        let good = host_to_wire(&host(4));
        let id = good.host_id.clone();
        (vec![wide, good], id)
    }

    /// The ids of the neighbors the core is told of by the handshake.
    async fn neighbors_the_core_hears(
        heard: &mut mpsc::UnboundedReceiver<crate::LinkEvent>,
    ) -> Vec<Vec<u8>> {
        loop {
            let input = heard.recv().await.expect("a frame for the core");
            let crate::LinkEvent::LinkControl { frame, .. } = input else {
                continue;
            };
            let neighbors = match frame.body {
                Some(wire::link_message::Body::Hello(hello)) => hello.neighbors,
                Some(wire::link_message::Body::HelloAck(wire::HelloAck {
                    accepted: Some(accepted),
                })) => accepted.neighbors,
                _ => continue,
            };
            return neighbors.into_iter().map(|host| host.host_id).collect();
        }
    }

    /// The core lists what a handshake names, so a neighbor this build
    /// would not take has to be gone before the frame reaches it.
    #[tokio::test]
    async fn an_accepted_link_keeps_a_neighbor_past_its_limits_from_the_core() {
        let peer = host(2);
        let links = Arc::new(LinkRegistry::new(crate::HostId::nil()));
        let (dialled, accepted) = carrier_pair().await;
        let (told, mut heard) = mpsc::unbounded_channel();
        let mut ctx = LinkCtx::new_live(LiveLocalHost::new(host(1)), links.clone());
        ctx.told_core = Some(told);
        let task = tokio::spawn(run_link(ctx, accepted));
        let (mut sink, mut source) = dialled.control();
        let (neighbors, good) = neighbors_past_this_builds_limits();

        write_message(
            &mut sink,
            &wire::LinkMessage {
                body: Some(wire::link_message::Body::Hello(wire::Hello {
                    neighbors,
                    ..hello(&peer, None)
                })),
            },
        )
        .await
        .unwrap();

        expect_accepted(&mut source).await;
        assert!(linked(&links, peer.id).await, "the link stands");
        assert_eq!(neighbors_the_core_hears(&mut heard).await, [good]);
        task.abort();
    }

    #[tokio::test]
    async fn a_dialled_link_keeps_a_neighbor_past_its_limits_from_the_core() {
        let peer = host(2);
        let links = Arc::new(LinkRegistry::new(crate::HostId::nil()));
        let (dialled, accepted) = carrier_pair().await;
        let (told, mut heard) = mpsc::unbounded_channel();
        let mut ctx = LinkCtx::new_live(LiveLocalHost::new(host(1)), links.clone());
        ctx.told_core = Some(told);
        let task = tokio::spawn(run_link(ctx, dialled));
        let (mut sink, mut source) = accepted.control();
        let (neighbors, good) = neighbors_past_this_builds_limits();

        let said = read_message(&mut source).await.unwrap().unwrap();
        assert!(matches!(
            said.body,
            Some(wire::link_message::Body::Hello(_))
        ));
        write_message(
            &mut sink,
            &wire::LinkMessage {
                body: Some(wire::link_message::Body::HelloAck(wire::HelloAck {
                    accepted: Some(wire::Hello {
                        neighbors,
                        ..hello(&peer, None)
                    }),
                })),
            },
        )
        .await
        .unwrap();

        assert_eq!(neighbors_the_core_hears(&mut heard).await, [good]);
        assert!(linked(&links, peer.id).await, "the link stands");
        task.abort();
    }

    /// No build refuses another this way yet. A later relay may refuse a
    /// build too old for it, and this build must word that as an update.
    #[test]
    fn a_far_end_that_refuses_this_build_as_too_old_reads_as_needing_an_update() {
        let close = wire::LinkClose {
            reason: wire::LinkCloseReason::VersionMismatch as i32,
            error: None,
        };
        assert_eq!(
            link_close_status(&close).map(|status| status.message().to_owned()),
            Some("the other machine needs updating".to_owned())
        );
    }

    #[tokio::test(start_paused = true)]
    async fn acceptor_without_hello_times_out_without_registering_a_link() {
        let local = host(1);
        let peer = host(2);
        let links = Arc::new(LinkRegistry::new(crate::HostId::nil()));
        let (connector_carrier, acceptor_carrier) = carrier_pair().await;
        let ctx = LinkCtx::new_live(LiveLocalHost::new(local), links.clone())
            .with_authenticated_peer(peer.id);
        let task = tokio::spawn(run_link(ctx, acceptor_carrier.clone()));
        let (_sink, _source) = connector_carrier.control();

        tokio::task::yield_now().await;
        assert!(!linked(&links, peer.id).await);
        tokio::time::advance(LINK_CONNECT_HELLO_TIMEOUT + Duration::from_millis(1)).await;

        assert_eq!(
            acceptor_carrier.closed().await,
            wire::LinkCloseReason::ProtocolError
        );
        task.await.unwrap().unwrap();
        assert!(!linked(&links, peer.id).await);
    }

    /// Writes `bytes` to the control stream as one frame, as a build that
    /// knows messages this one does not would.
    async fn write_raw(sink: &mut ControlSink, bytes: Vec<u8>) {
        let (result, written) = tokio::sync::oneshot::channel();
        sink.tx
            .send(crate::link::carrier::ControlWrite {
                bytes,
                declared_len: None,
                result,
            })
            .await
            .unwrap();
        written.await.unwrap().unwrap();
    }

    /// A control message a later build adds, in a field number this build's
    /// `Message.body` does not have.
    fn unknown_control_message() -> Vec<u8> {
        use prost::Message as _;
        let mut bytes = Vec::new();
        prost::encoding::encode_key(99, prost::encoding::WireType::LengthDelimited, &mut bytes);
        prost::encoding::encode_varint(0, &mut bytes);
        assert_eq!(
            wire::LinkMessage::decode(bytes.as_slice()).unwrap().body,
            None,
            "this build reads it as a message with no body"
        );
        bytes
    }

    /// After the handshake a control message this build does not know is
    /// dropped and the link carries on both ways, so a peer on a later
    /// build can add one without this host updating first.
    #[tokio::test]
    async fn an_unknown_control_message_after_the_handshake_is_ignored() {
        let local = crate::routing::LiveLocalHost::new(host(1));
        let peer = host(2);
        let links = Arc::new(LinkRegistry::new(local.id()));
        let (connector_carrier, acceptor_carrier) = carrier_pair().await;
        let ctx = LinkCtx::new_live(local.clone(), links.clone()).with_authenticated_peer(peer.id);
        let task = tokio::spawn(run_link(ctx, acceptor_carrier.clone()));
        let (mut sink, mut source) = connector_carrier.control();
        send_hello(&mut sink, &peer, None).await;
        expect_accepted(&mut source).await;

        write_raw(&mut sink, unknown_control_message()).await;

        // The host still tells its peer where it is.
        local.set_public("203.0.113.9:41000".parse().unwrap());
        let next = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                match read_message(&mut source).await.unwrap().unwrap().body {
                    Some(wire::link_message::Body::Addresses(addresses)) => return addresses,
                    Some(wire::link_message::Body::LinkClose(close)) => {
                        panic!("the link closed over the unknown message: {close:?}")
                    }
                    _ => {}
                }
            }
        })
        .await
        .expect("the change is sent");
        assert_eq!(next.public_addr.as_deref(), Some("203.0.113.9:41000"));
        assert!(linked(&links, peer.id).await, "the link is still up");

        // And it still reads what the peer sends after the unknown message:
        // the peer's close is taken with the peer's reason.
        write_message(&mut sink, &link_close(wire::LinkCloseReason::UserShutdown))
            .await
            .unwrap();
        assert_eq!(
            acceptor_carrier.closed().await,
            wire::LinkCloseReason::UserShutdown
        );
        task.await.unwrap().unwrap();
        assert!(!linked(&links, peer.id).await);
    }

    /// The handshake is one exchange: a second Hello once it is done
    /// closes the link as a protocol error.
    #[tokio::test]
    async fn a_hello_after_the_handshake_closes_the_link_as_a_protocol_error() {
        let local = host(1);
        let peer = host(2);
        let links = Arc::new(LinkRegistry::new(crate::HostId::nil()));
        let (connector_carrier, acceptor_carrier) = carrier_pair().await;
        let ctx = LinkCtx::new_live(LiveLocalHost::new(local), links.clone())
            .with_authenticated_peer(peer.id);
        let task = tokio::spawn(run_link(ctx, acceptor_carrier.clone()));
        let (mut sink, mut source) = connector_carrier.control();
        send_hello(&mut sink, &peer, None).await;
        expect_accepted(&mut source).await;
        assert!(linked(&links, peer.id).await);

        send_hello(&mut sink, &peer, None).await;
        expect_link_close(&mut source, wire::LinkCloseReason::ProtocolError).await;
        assert_eq!(
            acceptor_carrier.closed().await,
            wire::LinkCloseReason::ProtocolError
        );
        task.await.unwrap().unwrap();
        assert!(!linked(&links, peer.id).await);
    }

    /// What a link tells its peer of where this host can be reached.
    mod addresses {
        use super::*;

        #[tokio::test]
        async fn a_link_tells_its_peer_where_this_host_is_and_again_when_that_changes() {
            let local = crate::routing::LiveLocalHost::new(host(1));
            let listed: Vec<std::net::SocketAddr> = vec![
                "192.0.2.7:4100".parse().unwrap(),
                "[2001:db8::7]:4100".parse().unwrap(),
            ];
            local.set_listed(listed.clone());
            let peer = host(2);
            let links = Arc::new(LinkRegistry::new(local.id()));
            let (connector_carrier, acceptor_carrier) = carrier_pair().await;
            let ctx = LinkCtx::new_live(local.clone(), links).with_authenticated_peer(peer.id);
            let task = tokio::spawn(run_link(ctx, acceptor_carrier.clone()));
            let (mut sink, mut source) = connector_carrier.control();
            send_hello(&mut sink, &peer, None).await;
            let Some(wire::link_message::Body::HelloAck(wire::HelloAck {
                accepted: Some(accepted),
            })) = read_message(&mut source).await.unwrap().unwrap().body
            else {
                panic!("the host accepts its peer");
            };
            assert_eq!(accepted.addrs, ["192.0.2.7:4100", "[2001:db8::7]:4100"]);
            assert_eq!(accepted.public_addr, None, "nothing told it one");
            assert_eq!(accepted.observed_addr, None, "only a relay observes");

            // The relay told the host where it sees it.
            let public: std::net::SocketAddr = "203.0.113.9:41000".parse().unwrap();
            local.set_public(public);
            let next = tokio::time::timeout(Duration::from_secs(5), async {
                loop {
                    if let Some(wire::link_message::Body::Addresses(addresses)) =
                        read_message(&mut source).await.unwrap().unwrap().body
                    {
                        return addresses;
                    }
                }
            })
            .await
            .expect("the change is sent");
            assert_eq!(next.addrs, accepted.addrs);
            assert_eq!(next.public_addr.as_deref(), Some("203.0.113.9:41000"));

            // The same again changes nothing, so says nothing.
            local.set_public(public);
            local.set_listed(listed);
            assert!(
                tokio::time::timeout(Duration::from_millis(300), read_message(&mut source))
                    .await
                    .is_err(),
                "nothing more is sent"
            );
            connector_carrier.close(wire::LinkCloseReason::UserShutdown);
            let _ = task.await;
        }
    }

    /// A core that keeps what its links report, in order, and is slow to
    /// say it trusts a peer, as long as a link may take between registering
    /// and telling the core it is up: it says so once a link has gone, or
    /// after a while if none does.
    struct SlowToTrust(std::sync::Mutex<Vec<crate::LinkEvent>>);

    impl SlowToTrust {
        fn heard_down(&self) -> bool {
            self.0
                .lock()
                .unwrap()
                .iter()
                .any(|event| matches!(event, crate::LinkEvent::LinkDown { .. }))
        }
    }

    #[async_trait::async_trait]
    impl crate::ProfileCore for SlowToTrust {
        fn report(&self, event: crate::LinkEvent) {
            self.0.lock().unwrap().push(event);
        }

        async fn resumed(&self, _: crate::LinkEvent) -> bool {
            unreachable!()
        }

        fn trusts(&self, _: HostId) -> bool {
            // The worker's other tasks move to another thread meanwhile, so
            // a link told to close goes while this one waits.
            tokio::task::block_in_place(|| {
                let until = std::time::Instant::now() + Duration::from_millis(300);
                while !self.heard_down() && std::time::Instant::now() < until {
                    std::thread::sleep(Duration::from_millis(5));
                }
            });
            true
        }

        async fn pins(&self, _: HostId, _: Vec<u8>) -> bool {
            unreachable!()
        }

        async fn want_channel(
            &self,
            _: crate::routing::LinkId,
            _: HostId,
        ) -> Result<core_ring::ChannelId, core_ring::ChannelError> {
            unreachable!()
        }

        fn sign_in_link_up(&self, _: HostId, _: bool, _: mpsc::Sender<wire::LinkMessage>) {}

        fn sign_in_frame(&self, _: HostId, _: wire::link_message::Body) {}
    }

    /// A peer that comes back as a new process links again while its last
    /// process's link is still held, as a phone killed and opened again
    /// does: the new link replaces the old, and the core hears it come up
    /// before it hears the old one go. Heard the other way round, the core
    /// reads the peer as unlinked for a moment and dials it, and that dial
    /// crosses the link just accepted.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_core_hears_a_replacing_link_come_up_before_the_old_one_goes() {
        let (local, peer) = (host(1), host(2));
        let core = Arc::new(SlowToTrust(std::sync::Mutex::default()));
        let links = Arc::new(LinkRegistry::for_core(local.id, core.clone()));
        let accept = |carrier| {
            let ctx = LinkCtx::new_live(LiveLocalHost::new(local.clone()), links.clone());
            tokio::spawn(run_link(ctx, carrier))
        };

        let heard = || -> Vec<&'static str> {
            core.0
                .lock()
                .unwrap()
                .iter()
                .filter_map(|event| match event {
                    crate::LinkEvent::LinkUp { .. } => Some("up"),
                    crate::LinkEvent::LinkDown { .. } => Some("down"),
                    _ => None,
                })
                .collect()
        };
        let until_heard = |count: usize| {
            tokio::time::timeout(Duration::from_secs(5), async move {
                while heard().len() < count {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
        };

        let (old_dialled, old_accepted) = carrier_pair().await;
        let old = accept(old_accepted);
        let (mut sink, mut source) = old_dialled.control();
        send_hello(&mut sink, &peer, None).await;
        expect_accepted(&mut source).await;
        until_heard(1)
            .await
            .expect("the core hears the old link come up");

        // `hello` names a fresh runtime instance each time: a later life.
        let (new_dialled, new_accepted) = carrier_pair().await;
        let new = accept(new_accepted);
        let (mut sink, mut source) = new_dialled.control();
        send_hello(&mut sink, &peer, None).await;
        expect_accepted(&mut source).await;
        let _ = old.await.unwrap();
        until_heard(3)
            .await
            .expect("the core hears the new link come up and the old one go");
        assert_eq!(heard(), ["up", "up", "down"], "the old link went first");
        new.abort();
    }
}
