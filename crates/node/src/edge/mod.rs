//! A profile's network edge: its identity and trust, the links it holds to
//! paired hosts and to the relay, the LAN listener those hosts dial,
//! discovery, pairing, and the account binding the cloud link signs in with.
//!
//! Every link carries the same thing whichever carrier it rides: a control
//! stream (Hello, HelloAck, NeighborUp/Down, Reauth, LinkClose) and native
//! application streams. Links are peer-authenticated via TLS/QUIC pinned to
//! the device keys exchanged during pairing; a trusted caller reaches the
//! profile's host and peer services with its host id authenticated by the
//! link, and an unauthenticated pairing stream reaches only PairingService
//! when pairing is open.

pub(crate) mod account;
mod admin;
pub(crate) mod asking;
mod cloud;
pub(crate) mod first_flight;
mod peer;
mod relay_server;
pub(crate) mod sign_in_offers;
mod status;
pub mod token;

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::task::{Context, Poll};
use std::time::Duration;

pub(crate) use account::Account;
pub use cloud::UDP_BLOCKED_MEMORY;
use futures_util::stream;
use link_layer::discovery::{Advertisement, Discovery, FoundHosts, local_pairing_addrs};
use link_layer::dispatcher::TunnelDispatcher;
use link_layer::identity::{DeviceIdentity, IdentityError};
use link_layer::link::framed::{FramedKind, StreamEndpoint};
use link_layer::link::paths::PathDriver;
use link_layer::link::quic::DEVICE_SERVER_NAME;
use link_layer::link::resumption::{HOST_TICKETS, SessionTickets, TICKETS_DIR};
use link_layer::link::socket::{Datagrams, LinkSocket};
use link_layer::link::{
    ChannelPool, LinkCtx, LinkEndpoint, QuicCarrier, run_link, serve_inbound_streams,
};
use link_layer::routing::{Capabilities, LinkRegistry, LiveLocalHost, LiveRoute, local_host};
use link_layer::transport::BoxedGrpcIo;
use link_layer::trust::SharedTrustStore;
pub use relay_server::{CloudLinkServer, JwtCloudLinkAuthenticator, RelayIdentity, RelayServing};
pub use status::{Cloud, Relay, RelayCarrier};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;

use self::cloud::{CloudLink, CloudTransport, establish_cloud_link};
use self::status::RuntimeStatus;
use crate::account_service::{CloudServiceId, SandboxTokenError};
use crate::connection::ConnectionManager;
use crate::daemon::stop_step;
use crate::driver::CoreLinks;
use crate::runtime::ProfileRuntime;
use crate::services::{
    ConnectorParts, LocalPairingIdentity, PairingService, ReachabilityLinkConnector,
};
use crate::{Clock, HostId};

/// How long a peer has to finish its TLS handshake inside a stream.
const DEVICE_TLS_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
/// The file a profile keeps its last LAN port in, so peers holding its
/// address find it again after a restart.
pub const LAN_PORT_FILE: &str = "lan_port";
/// The local socket an SSH relay hands a peer's link to.
pub const LINK_SOCKET: &str = "link.sock";
/// How long a link handed over on the link socket has for its handshake.
const LINK_SOCKET_HANDSHAKE: Duration = Duration::from_secs(10);
/// Whether anything dials the link socket on this OS, so it is served:
/// not on Windows, where SSH with a Windows machine at the far end is out
/// of scope and `amux internal ssh-link` relays nothing in.
const LINK_SOCKET_DIALLED: bool = !cfg!(windows);
/// How long links get to carry their LinkClose before the edge stops.
const LINK_CLOSE_FLUSH: Duration = Duration::from_millis(200);

/// Hands the profile with this host id what its socket sends and receives
/// on; see [`EdgeOptions::substrate`].
pub type SubstrateFor = Arc<dyn Fn(HostId) -> std::io::Result<Arc<dyn Datagrams>> + Send + Sync>;

/// What an installation's edges share. The default serves nothing on the
/// network: identity, trust and pairing state exist, and a caller links
/// profiles in process.
#[derive(Clone)]
pub struct EdgeOptions {
    /// What this machine calls itself to its peers.
    pub host_name: String,
    /// Whether this host runs agents: a phone runs none.
    pub runs_agents: bool,
    /// Whether this is a server, with nobody at it to answer a question: a
    /// Linux computer, as far as amux can tell.
    pub server: bool,
    /// Listen for direct links on the LAN.
    pub lan: Option<LanOptions>,
    /// Advertise and browse the local network. Each profile gets its own
    /// advertisement from this factory; the browsing behind them is shared.
    pub discovery: Option<DiscoveryFactory>,
    /// Discovery candidates are listed and dialled only when their scope
    /// equals this one.
    pub discovery_scope: String,
    /// Dial trusted peers at their known addresses and when discovery finds
    /// them.
    pub dial: bool,
    /// Serve the local socket SSH relays hand a peer's link to, where
    /// anything dials it (not on Windows).
    pub link_socket: bool,
    /// What a profile's one socket sends and receives on, when something
    /// stands in for the network under it (a test's imitation of a router);
    /// unset, a UDP socket is bound. A profile handed one starts on it, so
    /// nothing it sends as it starts leaves from anywhere else, and lists
    /// the LAN address it would have bound. Each profile's edge asks for
    /// its own, by the profile's host id: two sockets on one substrate
    /// would take each other's packets.
    pub substrate: Option<SubstrateFor>,
    /// Where the cloud link dials, when a test stands in for the cloud.
    pub cloud: CloudOptions,
    /// The machine's interface addresses, when a test stands in for them;
    /// unset, the system's are read.
    pub interfaces: Option<Vec<std::net::IpAddr>>,
    /// How this host's links notice a silent peer.
    pub liveness: link_layer::identity::LinkLiveness,
    /// The client kind a sign-in ticket a paired host hands this device is
    /// redeemed as: the daemon's own, or the phone's.
    pub sign_in_client: String,
    /// The account service of a sign-in that names none. `None` on a test
    /// network with no service of its own, whose hosts must not reach the
    /// real one.
    pub account_service: Option<String>,
}

pub type DiscoveryFactory = Arc<dyn Fn() -> Result<Arc<dyn Discovery>, String> + Send + Sync>;

/// The desktop's local-network discovery: mDNS, with one browser for every
/// profile the factory serves. (The phone has none; only the system may
/// browse there, and the app hands its results over.) A test build can
/// swap in a scripted stand-in with `AMUX_TEST_DISCOVERY_MODE`.
#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub fn mdns_discovery() -> DiscoveryFactory {
    let shared = link_layer::discovery::MdnsShared::default();
    Arc::new(move || {
        #[cfg(any(test, feature = "testing"))]
        match std::env::var("AMUX_TEST_DISCOVERY_MODE").as_deref() {
            Ok("scripted" | "disabled") => {
                return Ok(
                    Arc::new(link_layer::discovery::ScriptedDiscovery::new()) as Arc<dyn Discovery>
                );
            }
            Ok("mdns") | Err(std::env::VarError::NotPresent) => {}
            Ok(mode) => return Err(format!("unknown test discovery mode {mode:?}")),
            Err(error) => return Err(format!("invalid test discovery mode: {error}")),
        }
        shared
            .handle()
            .map(|discovery| Arc::new(discovery) as Arc<dyn Discovery>)
            .map_err(|error| error.to_string())
    })
}

/// The interface addresses a host lists, where a test build is told to
/// stand in for the machine's with `AMUX_TEST_INTERFACES`, a comma-separated
/// list that may be empty; unset, the system's are read. A test network's
/// process hosts list none, as its in-process hosts on loopback do, so no
/// link finds a way around the network the test imitates.
pub fn test_interfaces() -> Option<Vec<std::net::IpAddr>> {
    #[cfg(all(
        any(test, feature = "testing"),
        not(any(target_os = "ios", target_os = "android"))
    ))]
    if let Ok(listed) = std::env::var("AMUX_TEST_INTERFACES") {
        return Some(
            listed
                .split(',')
                .filter_map(|ip| ip.trim().parse().ok())
                .collect(),
        );
    }
    None
}

/// The account service of a sign-in that names none: amux.sh, unless a test
/// build is told of a test network's own with `AMUX_TEST_ACCOUNT_SERVICE`,
/// empty where the network has none.
pub fn account_service() -> Option<String> {
    #[cfg(any(test, feature = "testing"))]
    if let Ok(told) = std::env::var("AMUX_TEST_ACCOUNT_SERVICE") {
        return Some(told).filter(|told| !told.is_empty());
    }
    Some(settings::DEFAULT_CLOUD_URL.to_owned())
}

impl Default for EdgeOptions {
    fn default() -> Self {
        Self {
            host_name: "amux".to_owned(),
            // A phone says it runs none.
            runs_agents: true,
            server: wire::Platform::here() == wire::Platform::Linux,
            lan: None,
            discovery: None,
            discovery_scope: String::new(),
            dial: false,
            link_socket: false,
            substrate: None,
            cloud: CloudOptions::default(),
            interfaces: None,
            liveness: Default::default(),
            sign_in_client: link_layer::auth::session::CLI_CLIENT_ID.to_owned(),
            account_service: Some(settings::DEFAULT_CLOUD_URL.to_owned()),
        }
    }
}

#[derive(Clone, Debug)]
pub struct LanOptions {
    /// Where the QUIC listener binds. Port zero reuses the profile's last
    /// port when it is free and asks for any port otherwise.
    pub bind: SocketAddr,
    /// Listen on this bound socket instead of binding one. The edge listens
    /// on a duplicate, so the port stays bound, answering nothing once the
    /// profile stops, for as long as the caller keeps its handle. Every
    /// profile's edge would share it: give it to one profile only.
    pub socket: Option<Arc<std::net::UdpSocket>>,
}

impl Default for LanOptions {
    fn default() -> Self {
        Self {
            bind: DUAL_STACK_ANY,
            socket: None,
        }
    }
}

/// Where this host tells its peers it can be reached: the LAN listener's
/// port on each of the machine's interfaces it answers on, or on
/// `interfaces` where a test stands in for them. A host with no listener
/// lists nothing.
fn own_listed(lan: Option<SocketAddr>, interfaces: Option<&[std::net::IpAddr]>) -> Vec<SocketAddr> {
    let Some(lan) = lan else {
        return Vec::new();
    };
    let ips: Vec<std::net::IpAddr> = match interfaces {
        Some(ips) => ips.to_vec(),
        None if lan.ip().is_unspecified() => local_pairing_addrs(lan.port())
            .into_iter()
            .map(|addr| addr.ip())
            .collect(),
        None => vec![lan.ip()],
    };
    // A socket bound to IPv4 alone answers on no IPv6 address.
    let ips = ips.into_iter().filter(|ip| lan.is_ipv6() || ip.is_ipv4());
    link_layer::routing::listed_addrs(ips, lan.port())
}

/// Overrides for the cloud link, for tests that stand in for the cloud.
#[derive(Clone, Default)]
pub struct CloudOptions {
    /// Dial the relay's TCP carrier here, in plaintext, instead of the host
    /// and port the cloud names.
    pub relay_tcp: Option<SocketAddr>,
    /// Dial the relay's QUIC carrier here, trusting these roots, instead of
    /// the host and port the cloud names and the public roots.
    pub relay_quic: Option<RelayQuic>,
}

/// Where a test's relay answers QUIC, and the roots that trust its
/// certificate.
#[derive(Clone)]
pub struct RelayQuic {
    pub addr: SocketAddr,
    pub roots: rustls::RootCertStore,
}

impl RelayQuic {
    /// A relay at `addr` whose certificate is `der`, and nothing else's.
    pub fn trusting(addr: SocketAddr, der: Vec<u8>) -> Result<Self, String> {
        let mut roots = rustls::RootCertStore::empty();
        roots
            .add(rustls::pki_types::CertificateDer::from(der))
            .map_err(|error| error.to_string())?;
        Ok(Self { addr, roots })
    }
}

#[derive(Debug, thiserror::Error)]
pub enum EdgeError {
    #[error(transparent)]
    Identity(#[from] IdentityError),
    #[error("the account file: {0}")]
    Account(std::io::Error),
    #[error("the LAN listener: {0}")]
    Lan(std::io::Error),
    /// Without a LAN listener the edge still needs a socket to dial from.
    #[error("the dialing socket: {0}")]
    Dialing(std::io::Error),
    #[error("discovery: {0}")]
    Discovery(String),
    #[error("the link socket: {0}")]
    LinkSocket(std::io::Error),
    #[error("the session ticket store: {0}")]
    Tickets(std::io::Error),
}

/// One profile's network edge.
pub struct Edge {
    dir: PathBuf,
    /// Nobody is at this device to answer a question.
    server: bool,
    identity: DeviceIdentity,
    trust: SharedTrustStore,
    /// The session tickets this profile issues, kept across restarts.
    tickets: Arc<SessionTickets>,
    runtime: Weak<ProfileRuntime>,
    local_host: LiveLocalHost,
    channels: Arc<ChannelPool>,
    connections: Arc<ConnectionManager>,
    incoming_streams_tx: mpsc::Sender<link_layer::link::InboundStream>,
    /// The ask waiting here and whether a code is on show.
    pairing_status: watch::Receiver<daemon_core::pairing::PairingStatus>,
    reachability: ReachabilityLinkConnector,
    discovery: Arc<dyn Discovery>,
    /// What this host advertises on the local network, when it does: said
    /// again when its name changes.
    advert: Arc<Mutex<Option<Advertisement>>>,
    /// The one-tap sign-in offers this profile made and was made.
    sign_in_offers: sign_in_offers::SignInOffers,
    /// The client kind this device signs in as when it redeems a ticket a
    /// paired host offered it.
    sign_in_client: String,
    found: Arc<FoundHosts>,
    scope: String,
    lan_addr: Option<SocketAddr>,
    quic_endpoint: LinkEndpoint,
    account: Arc<Account>,
    cloud_options: CloudOptions,
    cloud: tokio::sync::Mutex<Option<CloudLink>>,
    status: RuntimeStatus,
    clock: Arc<dyn Clock>,
    shutdown: watch::Sender<bool>,
    tasks: Mutex<Vec<JoinHandle<()>>>,
    analytics: analytics::Analytics,
    first_flights: Arc<first_flight::FirstFlights>,
    /// The path machine of every peer, choosing the path its link takes.
    paths: Arc<PathDriver>,
    /// The machine's interface addresses, where a test stands in for them.
    interfaces: Option<Vec<std::net::IpAddr>>,
    /// Whether the core dials hosts' own addresses, and whether this host
    /// listens for direct links, as the edge started: what dialling starts
    /// again with after a suspension.
    dial: bool,
    listening: bool,
    /// Whether this host runs agents.
    runs_agents: bool,
    /// The app is suspended: its links are closed and nothing is dialled.
    suspended: tokio::sync::Mutex<bool>,
    /// True while the app is suspended, and once the edge is stopping, for
    /// the dispatcher, which takes no connection meanwhile.
    refusing_links: Arc<AtomicBool>,
}

impl Edge {
    /// Loads the profile's identity, trust and account, and serves what the
    /// options ask for. `live` is what trusted peers reach; the edge holds
    /// it weakly.
    pub(crate) async fn start(
        live: &Arc<ProfileRuntime>,
        options: &EdgeOptions,
    ) -> Result<Arc<Self>, EdgeError> {
        let runtime = Arc::downgrade(live);
        let (dir, clock, analytics) = (live.dir(), live.clock().clone(), live.analytics().clone());
        // An embedder's name (a phone's, the system's) is made a host name
        // here rather than refused, so a host always starts.
        let host_name = wire::HostName::lossy(&options.host_name).into_string();
        let mut identity =
            link_layer::identity::load_or_create_device_identity_in(dir, live.profile())?;
        identity.liveness = options.liveness;
        // The core holds the trust store; the edge reads it as the core
        // publishes it.
        let trust = live.driver().trust();
        let pairing_status = live.driver().pairing_status();
        let account = Account::open(dir).map_err(EdgeError::Account)?;
        let own = runtime.clone();
        account.on_change(Box::new(move || {
            if let Some(runtime) = own.upgrade() {
                runtime.tell_own_host();
            }
        }));
        let signed_in = account.wants_cloud();
        let local_host = LiveLocalHost::new(local_host(
            identity.host_id,
            &host_name,
            crate::version(),
            Capabilities {
                sandbox: live.sandboxed().is_some(),
                ..Capabilities::default()
            },
            signed_in,
        ));
        let core = CoreLinks::new(runtime.clone());
        let links = Arc::new(LinkRegistry::for_core(
            local_host.id(),
            Arc::new(core.clone()),
        ));
        // The daemon forwards between its own links with a relay core of
        // its own, whose dumps go where the profile's do.
        links.relaying().report_to(crate::window::relay_reports(
            live.reports.clone(),
            live.analytics().clone(),
        ));
        let channels = Arc::new(ChannelPool::new(links));
        let connections =
            ConnectionManager::new(channels.clone(), analytics.clone(), Some(core.clone()));
        let (incoming_streams_tx, incoming_streams_rx) = mpsc::channel(64);
        let (trusted_tx, trusted_rx) = mpsc::channel(64);
        let (pairing_tx, pairing_rx) = mpsc::channel(64);
        let (shutdown, _) = watch::channel(false);

        let link_ctx = LinkCtx::new_live(local_host.clone(), channels.link_registry())
            .with_incoming_streams(incoming_streams_tx.clone())
            .with_clock(clock.clone());
        let refusing_links = Arc::new(AtomicBool::new(false));
        let dispatcher = TunnelDispatcher::new(
            trust.clone(),
            pairing_status.clone(),
            trusted_tx,
            pairing_tx,
            DEVICE_TLS_HANDSHAKE_TIMEOUT,
        )
        .with_link_ctx(link_ctx.clone())
        .refusing_while(refusing_links.clone());

        let mut tasks = vec![
            serve_inbound_streams(Arc::new(dispatcher.clone()), incoming_streams_rx),
            peer::serve(runtime.clone(), trusted_rx, shutdown.subscribe()),
            serve_pairing(
                PairingService::new(
                    runtime.clone(),
                    LocalPairingIdentity::from_device_identity(&identity),
                    local_host.clone(),
                ),
                pairing_rx,
                shutdown.subscribe(),
            ),
        ];

        // Every profile answers on its one socket: hosts on its network
        // dial it there, and hosts anywhere reach it through the relay or a
        // paired daemon, whose forwarded packets arrive on the same socket.
        let tickets = SessionTickets::open(&dir.join(TICKETS_DIR), HOST_TICKETS)
            .map_err(EdgeError::Tickets)?;
        let quic_server = Some(identity.quic_server_config(trust.clone(), &tickets)?);
        let (quic_endpoint, lan_addr) = match &options.lan {
            Some(lan) => {
                // A profile handed its substrate still takes its LAN port
                // for a moment: the address it lists and remembers is its
                // own, whatever stands between it and the network.
                let own = bind_lan(dir, lan).map_err(EdgeError::Lan)?;
                let addr = own.local_addr().map_err(EdgeError::Lan)?;
                let substrate = match &options.substrate {
                    Some(handed) => handed(identity.host_id).map_err(EdgeError::Lan)?,
                    None => own,
                };
                let endpoint = LinkEndpoint::new(substrate, identity.host_id, quic_server)
                    .map_err(EdgeError::Lan)?
                    .keeping(dir);
                let _ = crate::install::write_cache(
                    &dir.join(LAN_PORT_FILE),
                    addr.port().to_string().as_bytes(),
                );
                tracing::info!(%addr, host = %identity.host_id, "listening for direct links");
                (endpoint, Some(addr))
            }
            // Listening on no known port, the profile still dials and is
            // reached through forwarders from one socket of both families.
            None => (
                options
                    .substrate
                    .as_ref()
                    .map_or_else(
                        || LinkSocket::bind_dual_stack(DUAL_STACK_ANY, None),
                        |handed| handed(identity.host_id),
                    )
                    .and_then(|substrate| {
                        LinkEndpoint::new(substrate, identity.host_id, quic_server)
                    })
                    .map(|endpoint| endpoint.keeping(dir))
                    .map_err(EdgeError::Dialing)?,
                None,
            ),
        };
        local_host.set_listed(own_listed(lan_addr, options.interfaces.as_deref()));
        tasks.push(dispatcher.serve_quic_endpoint(quic_endpoint.clone(), shutdown.subscribe()));
        // The daemon forwards packets between its paired hosts on the same
        // socket, and sends its own through the relay and its peers.
        channels
            .link_registry()
            .relaying()
            .forward_on(quic_endpoint.socket.clone());
        // Every peer link on the socket is carried on the path its machine
        // chooses.
        let (paths, driving) = PathDriver::start(
            quic_endpoint.socket.clone(),
            channels.link_registry().core().cloned(),
            analytics.clone(),
        );
        channels.link_registry().drive_paths(&paths);
        tasks.push(driving);
        tasks.push(seed_addresses(core.clone(), &paths));

        let platform = options
            .discovery
            .as_ref()
            .map(|factory| factory())
            .transpose()
            .map_err(EdgeError::Discovery)?;
        // Without a browser of its own the edge is handed what one outside
        // it found (the phone's system browses for the app). The handed set
        // plays as discovery events, so a trusted host that comes back is
        // dialled as one this edge found itself would be.
        let handed = platform.is_none();
        let discovery: Arc<dyn Discovery> =
            platform.unwrap_or_else(|| Arc::new(link_layer::discovery::NoopDiscovery));
        let found = Arc::new(FoundHosts::default());
        let first_flights = Arc::new(first_flight::FirstFlights::default());
        let reachability = ReachabilityLinkConnector::new(ConnectorParts {
            identity: identity.clone(),
            trust_store: trust.clone(),
            local_host: local_host.clone(),
            channels: channels.clone(),
            connections: connections.clone(),
            incoming_streams_tx: incoming_streams_tx.clone(),
            endpoint: quic_endpoint.clone(),
            discovery: discovery.clone(),
            found_hosts: found.clone(),
            scope: options.discovery_scope.clone(),
            first_flights: first_flights.clone(),
        });
        // A handed set is advertised nowhere: this edge has no advertiser.
        let mut advert = None;
        if let Some(addr) = lan_addr.filter(|_| !handed) {
            let addrs = if addr.ip().is_unspecified() {
                local_pairing_addrs(addr.port())
            } else {
                vec![addr]
            };
            let advertised = Advertisement {
                host_id: identity.host_id,
                name: host_name.clone(),
                addrs,
                scope: options.discovery_scope.clone(),
                platform: wire::Platform::here(),
            };
            discovery
                .advertise(advertised.clone())
                .map_err(|error| EdgeError::Discovery(error.to_string()))?;
            advert = Some(advertised);
        }
        tasks.push(reachability.spawn_dial_on_found(discovery.browse()));
        discovery.requery();
        if options.link_socket && LINK_SOCKET_DIALLED {
            tasks.push(serve_link_socket(
                dir,
                link_ctx,
                identity.quic_server_config(trust.clone(), &tickets)?,
                trust.clone(),
                shutdown.subscribe(),
            )?);
        }

        let edge = Arc::new(Self {
            dir: dir.to_owned(),
            identity,
            trust,
            tickets,
            runtime: runtime.clone(),
            local_host,
            channels,
            connections,
            incoming_streams_tx,
            pairing_status,
            reachability,
            discovery,
            advert: Arc::new(Mutex::new(advert)),
            sign_in_offers: sign_in_offers::SignInOffers::new(account.clone()),
            server: options.server,
            sign_in_client: options.sign_in_client.clone(),
            found,
            scope: options.discovery_scope.clone(),
            lan_addr,
            quic_endpoint,
            account,
            cloud_options: options.cloud.clone(),
            cloud: tokio::sync::Mutex::new(None),
            status: RuntimeStatus::default(),
            clock,
            shutdown,
            tasks: Mutex::new(tasks),
            analytics,
            first_flights,
            paths,
            interfaces: options.interfaces.clone(),
            dial: options.dial,
            listening: options.lan.is_some(),
            runs_agents: options.runs_agents,
            suspended: tokio::sync::Mutex::new(false),
            refusing_links,
        });
        Ok(edge)
    }

    /// Lets the core dial: every trusted host (a launch's first flights)
    /// and, signed in, the relay. The core reaches the edge through its
    /// runtime, so this follows the runtime holding it.
    pub(crate) async fn begin(&self, options: &EdgeOptions) {
        self.reachability
            .start_dialling(options.dial, options.lan.is_some());
        self.tasks
            .lock()
            .unwrap()
            .push(follow_plan(&self.status, &self.connections, &self.paths));
        self.start_cloud().await;
    }

    /// What dials the hosts the core says to.
    pub(crate) fn reachability(&self) -> &ReachabilityLinkConnector {
        &self.reachability
    }

    /// What carries calls on the links the core lists.
    pub(crate) fn connections(&self) -> &Arc<ConnectionManager> {
        &self.connections
    }

    pub fn host_id(&self) -> HostId {
        self.identity.host_id
    }

    pub fn public_key(&self) -> &[u8] {
        self.identity.public_key()
    }

    pub fn host_name(&self) -> String {
        self.local_host.name()
    }

    /// The person renamed this machine: discovery, new links and pairings
    /// say the new name from now on. A host already paired keeps the name
    /// it paired with until it pairs again.
    pub(crate) fn rename(&self, name: &str) {
        let name = wire::HostName::lossy(name).into_string();
        self.local_host.set_name(&name);
        let advertisement = {
            let mut advert = self.advert.lock().unwrap();
            let Some(advertisement) = advert.as_mut() else {
                return;
            };
            advertisement.name = name;
            advertisement.clone()
        };
        if let Err(error) = self.discovery.advertise(advertisement) {
            tracing::warn!(%error, "advertising the new name");
        }
    }

    /// What this host's handshake says it can do.
    pub fn capabilities(&self) -> wire::HostCapabilities {
        self.local_host.snapshot().capabilities
    }

    /// Whether this host runs agents: a phone runs none.
    pub fn runs_agents(&self) -> bool {
        self.runs_agents
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The relay sees this host's packets come from `addr`: every link
    /// tells its peer, the public address punching starts from.
    pub(crate) fn seen_at(&self, addr: SocketAddr) {
        self.local_host.set_public(addr);
    }

    /// Where the LAN listener answers, when there is one.
    pub fn lan_addr(&self) -> Option<SocketAddr> {
        self.lan_addr
    }

    /// The addresses a pairing invitation names: the LAN listener on every
    /// interface it is reachable on.
    pub fn pairing_addrs(&self) -> Vec<SocketAddr> {
        match self.lan_addr {
            Some(addr) if addr.ip().is_unspecified() => local_pairing_addrs(addr.port()),
            Some(addr) => vec![addr],
            None => Vec::new(),
        }
    }

    /// What a QR invitation names to dial: the LAN listener's port and, for
    /// a listener on every interface, at most one home and one Tailscale
    /// address of the machine's (see
    /// [`link_layer::pairing::qr::invitation_addrs`]). A listener bound to one
    /// IPv4 address answers there alone, so that address is named whatever
    /// it is: a test network's hosts and a driven phone listen on loopback,
    /// and two of them pair by the link. Port 0 without a listener.
    pub fn invitation_reach(&self) -> (u16, Vec<std::net::Ipv4Addr>) {
        let Some(lan) = self.lan_addr else {
            return (0, Vec::new());
        };
        let addrs = match lan.ip() {
            ip if ip.is_unspecified() => link_layer::pairing::qr::invitation_addrs(
                &local_pairing_addrs(lan.port()),
                link_layer::discovery::default_route_ipv4(),
            ),
            std::net::IpAddr::V4(ip) => vec![ip],
            std::net::IpAddr::V6(_) => Vec::new(),
        };
        (lan.port(), addrs)
    }

    pub fn discovery_scope(&self) -> &str {
        &self.scope
    }

    /// Machines discovery has found in this profile's scope, newest first.
    pub fn candidates(&self) -> Vec<Advertisement> {
        self.found
            .candidates()
            .into_iter()
            .filter(|advert| advert.host_id != self.identity.host_id)
            .collect()
    }

    /// Hands this profile what an outside browser resolved: the phone,
    /// where only the system may browse the local network.
    pub fn hand_over_discovered(&self, found: Vec<Advertisement>) {
        let found = found
            .into_iter()
            .filter(|advert| advert.scope == self.scope)
            .collect::<Vec<_>>();
        self.reachability.hand_over_found(found);
    }

    /// The hosts this profile trusts: host id, name and key.
    pub fn trusted(&self) -> Vec<(HostId, String, Vec<u8>)> {
        self.trust
            .read()
            .map(|store| {
                store
                    .entries()
                    .map(|(host, entry)| (host, entry.name.clone(), entry.pubkey.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn is_trusted(&self, host: HostId) -> bool {
        self.trust
            .read()
            .is_ok_and(|store| store.entry(host).is_some())
    }

    /// Whether the paired `host` is on this profile's account, as far as the
    /// relay ever said, and what it runs; none for one that is not paired as
    /// an ordinary device, which a sandbox never is.
    pub(crate) fn on_account(&self, host: HostId) -> Option<(bool, wire::Platform)> {
        let store = self.trust.read().unwrap();
        let entry = store.entry(host)?;
        let device = entry.role == daemon_core::trust::Role::Peer;
        device.then_some((entry.on_account, entry.platform))
    }

    /// Whether nobody is at this device to say whose it is: a server signed
    /// in to no account.
    pub(crate) fn unattended(&self) -> bool {
        self.server && !self.account.wants_cloud()
    }

    /// How new calls to a host go now.
    pub async fn via(&self, host: HostId) -> LiveRoute {
        self.connections.via_for(host).await
    }

    /// Clients of a trusted host's agent and session services, over whichever route
    /// reaches it: a direct link, or the relay.
    pub async fn peer(
        &self,
        host: HostId,
    ) -> Result<crate::PeerClient, link_layer::link::ChannelError> {
        Ok(link_layer::link::peer_client(self.channel(host).await?))
    }

    /// The answers the first flights brought, for the calls the core makes
    /// once each host's link is up.
    pub(crate) fn first_flights(&self) -> &first_flight::FirstFlights {
        &self.first_flights
    }

    /// A call to `host`, begun when the next link would be `since`, found
    /// no channel within its patience: the links it had close.
    pub(crate) fn calls_timed_out(&self, host: HostId, since: u64) {
        self.connections.calls_timed_out(host, since);
    }

    /// The channel calls to a trusted host ride, for a caller that speaks
    /// some other service on it.
    pub async fn channel(
        &self,
        host: HostId,
    ) -> Result<tonic::transport::Channel, link_layer::link::ChannelError> {
        self.connections.channel_to(host).await
    }

    /// The channel of `class` to a trusted host, for the calls a carrier
    /// sends on it.
    pub(crate) async fn channel_of(
        &self,
        host: HostId,
        class: link_layer::link::ChannelClass,
    ) -> Result<tonic::transport::Channel, link_layer::link::ChannelError> {
        self.connections.channel_to_class(host, class).await
    }

    /// Clients of a trusted host's services for its sessions, on a channel of their
    /// own so that their subscriptions neither wait behind nor hold up the
    /// host's other calls.
    pub async fn session_peer(
        &self,
        host: HostId,
    ) -> Result<crate::PeerClient, link_layer::link::ChannelError> {
        let channel = self.connections.session_channel_to(host).await?;
        Ok(link_layer::link::peer_client(channel))
    }

    /// Why the last dial to a host failed, until a route to it comes up.
    pub async fn last_dial_error(&self, host: HostId) -> Option<String> {
        self.connections.stored_reachability_error(host).await
    }

    /// The refusals forwarders send this profile from now on: the host each
    /// names, and why the forwarder will not carry links to it.
    pub fn forward_refusals(
        &self,
    ) -> tokio::sync::broadcast::Receiver<(HostId, wire::ForwardRefusal)> {
        self.channels.link_registry().forward_refusals()
    }

    /// Moves the profile's link socket onto a new substrate, for a device
    /// whose network changed under it: links migrate with their QUIC
    /// connections, and peers see them arrive from the new address.
    pub fn rebind(&self, substrate: Arc<dyn Datagrams>) -> std::io::Result<()> {
        self.quic_endpoint.rebind(substrate)
    }

    /// The path machines choosing each peer link's path.
    pub fn paths(&self) -> &Arc<PathDriver> {
        &self.paths
    }

    /// The app is about to be suspended, its sockets with it: every link
    /// says goodbye and closes, the relay link too, and nothing is dialled
    /// until [`Edge::resume`], nor taken: a peer whose own path still reaches
    /// this host may redial it at once, when the relay's word that the host
    /// left overtakes the goodbye. A link left open would be dropped by its peer
    /// at the peer's idle timeout while the phone sleeps, and the phone,
    /// whose timers do not count the time it sleeps, would find it dead only
    /// when it next wrote to it, the link through the relay not even then
    /// until the relay link came back. The goodbye says the host is going to
    /// sleep, so each peer leaves the dial to it as it wakes rather than
    /// dial a host that cannot answer, then cross its dial when it does.
    pub async fn suspend(&self) {
        let mut suspended = self.suspended.lock().await;
        if std::mem::replace(&mut *suspended, true) {
            return;
        }
        tracing::info!(host = %self.host_id(), "suspending: closing every link");
        // Before the links close, so none comes up behind them.
        self.refusing_links.store(true, Ordering::SeqCst);
        self.reachability.stop_dialling();
        // The core first, so the relay link's ending asks for no other.
        crate::driver::CoreLinks::new(self.runtime.clone())
            .feed(daemon_core::Input::RelayWanted(false))
            .await;
        self.channels
            .link_registry()
            .send_link_close_to_all(wire::LinkCloseReason::Suspended)
            .await;
        tokio::time::sleep(LINK_CLOSE_FLUSH).await;
        self.reachability.release_links().await;
        self.stop_cloud().await;
    }

    /// The app runs again after [`Edge::suspend`], on screen or woken in the
    /// background: the socket is bound afresh, in case the system reclaimed
    /// it or the network changed meanwhile, and every host and the relay
    /// are dialled at once, each with a session ticket so its first flight
    /// carries its calls.
    pub async fn resume(&self) {
        let mut suspended = self.suspended.lock().await;
        if !std::mem::take(&mut *suspended) {
            return;
        }
        tracing::info!(host = %self.host_id(), "resuming: dialling every host");
        self.refusing_links.store(false, Ordering::SeqCst);
        if let Err(error) = self.network_changed() {
            tracing::warn!(%error, "rebinding the link socket on resume failed");
        }
        self.reachability.start_dialling(self.dial, self.listening);
        self.start_cloud().await;
    }

    /// The host's network changed: the profile's socket is bound afresh
    /// where it is the edge's own, its addresses are listed again to every
    /// peer, and every path machine probes its paths again; how many were
    /// told. The link log says so in a rebind line.
    pub fn network_changed(&self) -> std::io::Result<usize> {
        let rebound = self.quic_endpoint.rebind_in_place()?;
        let addrs: Vec<std::net::IpAddr> = match &self.interfaces {
            Some(addrs) => addrs.clone(),
            None => interface_addrs(),
        };
        let lan = self
            .quic_endpoint
            .local_addr()
            .ok()
            .filter(|_| self.lan_addr.is_some());
        self.local_host.set_listed(own_listed(lan, Some(&addrs)));
        let machines_told = self.paths.network_changed();
        crate::driver::CoreLinks::new(self.runtime.clone())
            .report(daemon_core::Input::NetworkChanged);
        crate::link_log::Rebind {
            rebound,
            machines_told,
        }
        .write(self.host_id());
        Ok(machines_told)
    }

    /// Whether this profile remembers that UDP to `relay` was eaten, and so
    /// dials that relay over TCP only until the memory expires.
    pub async fn remembers_udp_blocked(&self, relay: &str) -> bool {
        let relay = relay.to_owned();
        let until = match self.runtime.upgrade() {
            Some(runtime) => {
                runtime
                    .driver()
                    .look(move |daemon| daemon.relay_reach().udp_blocked_until(&relay))
                    .await
            }
            None => None,
        };
        until
            .flatten()
            .is_some_and(|until| (self.clock.now_ms().max(0) as u64) < until)
    }

    /// The profile's standing with its cloud account. A sandbox with its
    /// token reads as signed in: it is on the account's relay.
    pub fn cloud(&self) -> Cloud {
        if self.account.wants_cloud() {
            // With no link running yet, one is about to start.
            return Cloud::SignedIn(self.status.current().unwrap_or(Relay::Connecting));
        }
        match self.account.record() {
            None => Cloud::Unbound,
            Some(_) => Cloud::SignedOut,
        }
    }

    /// A new token for the sandbox `sandbox`, on this profile's account: for
    /// its first start, and for one whose token no longer gets it onto the
    /// relay. Any it has already stay good.
    pub async fn new_sandbox_token(
        &self,
        sandbox: HostId,
    ) -> Result<wire::CloudToken, SandboxTokenError> {
        self.account.make_sandbox_token(sandbox).await
    }

    /// Ends every token the sandbox `sandbox` has.
    pub async fn end_sandbox_tokens(&self, sandbox: HostId) -> Result<(), SandboxTokenError> {
        self.account.end_sandbox_tokens(sandbox).await
    }

    /// Uses the token this sandbox was given for the relay and for pushes,
    /// from now until the daemon stops. Told again of the one it has, it
    /// tries the relay once more if it was refused there; told of another,
    /// it links afresh with that.
    pub async fn use_cloud_token(&self, given: &wire::CloudToken) -> std::io::Result<()> {
        let service =
            CloudServiceId::canonicalize(&given.service).map_err(std::io::Error::other)?;
        let had = self.account.wants_cloud();
        if self
            .account
            .take_sandbox_token(service, given.token.clone())
            && had
        {
            self.stop_cloud().await;
            self.account.forget_relay_token()?;
        }
        self.start_cloud().await;
        Ok(())
    }

    /// What the relay link is doing, none while no link runs.
    pub fn relay(&self) -> Option<Relay> {
        self.status.current()
    }

    pub fn subscribe_relay(&self) -> watch::Receiver<Option<Relay>> {
        self.status.subscribe()
    }

    /// The client kind this device signs in as.
    pub(crate) fn sign_in_client(&self) -> &str {
        &self.sign_in_client
    }

    pub(crate) fn account(&self) -> &Arc<Account> {
        &self.account
    }

    /// The account service the profile is bound to, signed in or not.
    pub(crate) fn account_service(&self) -> Option<String> {
        self.account
            .service()
            .map(|service| service.as_str().to_owned())
    }

    /// Paired hosts by the route that reaches each now; offline ones are
    /// left out.
    pub(crate) async fn routes(&self) -> analytics::Counts<analytics::Route> {
        let hosts: Vec<HostId> = match self.trust.read() {
            Ok(store) => store.entries().map(|(host, _)| host).collect(),
            Err(_) => return analytics::Counts::default(),
        };
        let mut routes = analytics::Counts::default();
        for host in hosts {
            if let Some(route) = crate::telemetry::route(self.connections.via_for(host).await) {
                routes.add(route, 1);
            }
        }
        routes
    }

    pub(crate) fn analytics(&self) -> &analytics::Analytics {
        &self.analytics
    }

    /// The bearer for the account service, for a client that calls it on the
    /// account's behalf: the profile's stored opaque session token, or none
    /// while signed out.
    pub fn session_token(&self) -> Option<String> {
        self.account.session_token()
    }

    /// The account service the profile is signed in to, and its session
    /// token there: none while it is signed in nowhere.
    pub fn account_session(&self) -> Option<(String, String)> {
        Some((
            self.account.service()?.as_str().to_owned(),
            self.account.session_token()?,
        ))
    }

    /// Who a push goes through: none for a profile that is not signed in and
    /// is no sandbox with a token.
    pub(crate) fn push_cloud(&self) -> Option<crate::outbox::PushCloud> {
        let (service, token) = self.account.bearer()?;
        Some(crate::outbox::PushCloud {
            url: service.as_str().to_owned(),
            token,
        })
    }

    /// Starts the cloud link if the profile is signed in and none runs.
    pub(crate) async fn start_cloud(&self) {
        let Some((cloud_url, _)) = self.account.bearer() else {
            return;
        };
        let cloud_url = cloud_url.as_str().to_owned();
        let mut cloud = self.cloud.lock().await;
        if cloud.as_ref().is_some_and(|link| !link.is_finished()) {
            return;
        }
        if let Some(finished) = cloud.take() {
            finished.stop().await;
        }
        let core = crate::driver::CoreLinks::new(self.runtime.clone());
        self.local_host.set_signed_in(true);
        self.status.report(Relay::Connecting);
        let connector: LinkCtx =
            LinkCtx::new_live(self.local_host.clone(), self.channels.link_registry())
                .with_incoming_streams(self.incoming_streams_tx.clone())
                .with_clock(self.clock.clone());
        *cloud = Some(establish_cloud_link(
            cloud_url,
            self.account.clone(),
            self.dir.clone(),
            self.clock.clone(),
            connector,
            self.status.clone(),
            CloudTransport::new(
                self.quic_endpoint.clone(),
                self.cloud_options.relay_tcp,
                self.cloud_options.relay_quic.clone(),
            ),
            core.clone(),
        ));
        drop(cloud);
        // The core decides each attempt from here.
        core.feed(daemon_core::Input::RelayWanted(true)).await;
    }

    /// Makes the relay attempt the core asked for, on the cloud link that
    /// is up; one asked for once the link has gone ends at once.
    pub(crate) async fn dial_relay(&self, attempt: daemon_core::AttemptId) {
        match self.cloud.lock().await.as_ref() {
            Some(link) => link.dial(attempt),
            None => crate::driver::CoreLinks::new(self.runtime.clone()).report(
                daemon_core::Input::RelayEnded {
                    attempt,
                    outcome: daemon_core::RelayOutcome::Lost("signed out".to_owned()),
                },
            ),
        }
    }

    /// Stops the cloud link; the profile works locally.
    pub(crate) async fn stop_cloud(&self) {
        // The core first, so the attempt's ending asks for no other.
        crate::driver::CoreLinks::new(self.runtime.clone())
            .feed(daemon_core::Input::RelayWanted(false))
            .await;
        if let Some(link) = self.cloud.lock().await.take() {
            link.stop().await;
        }
        self.local_host.set_signed_in(self.account.wants_cloud());
        self.status.clear();
    }

    /// Asks the cloud what the account buys now, over the live cloud link.
    pub async fn refresh_entitlement(&self) -> Result<crate::Tier, String> {
        // The link's lock is held only to take the refresher: signing out
        // and shutting down take it too, and must not wait behind the
        // relay's answer.
        let refresher = self
            .cloud
            .lock()
            .await
            .as_ref()
            .and_then(|link| link.refresher());
        match refresher {
            Some(refresher) => refresher.refresh().await.map_err(|error| error.to_string()),
            None => Err("the profile has no cloud link".to_owned()),
        }
    }

    /// Links this edge to `other` in process, as a direct link: one QUIC
    /// connection over a duplex pipe, each end pinning the other's key as
    /// a handshake over the network would. Both must already trust each
    /// other. The link lives until the returned handle is severed or
    /// dropped.
    pub fn link_in_process(self: &Arc<Self>, other: &Arc<Edge>) -> Result<LoopbackLink, String> {
        if !self.is_trusted(other.host_id()) || !other.is_trusted(self.host_id()) {
            return Err("an in-process link joins two hosts that trust each other".to_owned());
        }
        let (near, far) = tokio::io::duplex(1 << 20);
        let carried = Arc::new(AtomicU64::new(0));
        let near = Counted {
            inner: near,
            carried: carried.clone(),
        };
        let client = self
            .quic_endpoint
            .client_config(&self.identity, &self.trust, other.host_id())
            .map_err(|error| error.to_string())?;
        let server = other
            .identity
            .quic_server_config(other.trust.clone(), &other.tickets)
            .map_err(|error| error.to_string())?;
        let connecting = StreamEndpoint::new(near, FramedKind::Loopback, None)
            .map_err(|error| error.to_string())?;
        let accepting = StreamEndpoint::new(far, FramedKind::Loopback, Some(server))
            .map_err(|error| error.to_string())?;
        let endpoints = [connecting.endpoint.clone(), accepting.endpoint.clone()];
        let (accepted_tx, accepted) = watch::channel(None);
        let accept_ctx = other.link_ctx();
        let accept_trust = other.trust.clone();
        tokio::spawn(async move {
            let end = match QuicCarrier::accept_over_stream(accepting).await {
                Ok(carrier) => match carrier.pinned_peer(&accept_trust) {
                    Some(peer) => {
                        run_link(accept_ctx.with_authenticated_peer(peer), Arc::new(carrier))
                            .await
                            .err()
                            .map(|error| error.to_string())
                    }
                    None => Some("the connector presented no trusted key".to_owned()),
                },
                Err(error) => Some(error.to_string()),
            };
            accepted_tx.send_replace(Some(end));
        });
        let connect_ctx = self.link_ctx().with_expected_peer(other.host_id());
        tokio::spawn(async move {
            match QuicCarrier::connect_over_stream(connecting, client, DEVICE_SERVER_NAME).await {
                Ok(carrier) => {
                    let _ = link_layer::link::run::spawn_connector(connect_ctx, Arc::new(carrier));
                }
                Err(error) => tracing::warn!(%error, "an in-process link failed its handshake"),
            }
        });
        Ok(LoopbackLink {
            endpoints,
            carried,
            accepted,
        })
    }

    /// Opens a channel to a LAN listener without presenting a trusted key:
    /// what a stranger, or a device about to pair, reaches.
    pub async fn unpinned_channel(
        &self,
        addr: SocketAddr,
    ) -> Result<tonic::transport::Channel, String> {
        link_layer::transport::pairing_quic_channel(&self.quic_endpoint, addr)
            .await
            .map(|dial| dial.channel)
            .map_err(|error| error.to_string())
    }

    fn link_ctx(&self) -> LinkCtx {
        LinkCtx::new_live(self.local_host.clone(), self.channels.link_registry())
            .with_incoming_streams(self.incoming_streams_tx.clone())
            .with_shutdown(self.shutdown.subscribe())
            .with_clock(self.clock.clone())
    }

    /// Has a trusted peer dialled at its LAN listener: the address is
    /// remembered as where it answers, and the core dials it there.
    pub fn dial(&self, host: HostId, addr: SocketAddr) {
        self.connections.remember_direct_addr(host, addr);
    }

    /// Stops serving at once, without closing links politely: what a
    /// crash leaves behind.
    pub(crate) fn abort(&self) {
        self.shutdown.send_replace(true);
        self.quic_endpoint
            .close(quinn::VarInt::from_u32(0), b"profile stopping");
        if let Ok(mut cloud) = self.cloud.try_lock()
            && let Some(link) = cloud.take()
        {
            link.abort();
        }
        for task in std::mem::take(&mut *self.tasks.lock().unwrap()) {
            task.abort();
        }
    }

    /// Closes every link, withdraws the advertisement and stops serving. No
    /// link is taken from the start: a peer may redial while the goodbyes
    /// leave, and a link taken then would end with no goodbye of its own,
    /// leaving the peer showing this host as linked until its idle timeout.
    pub(crate) async fn stop(&self, reason: wire::LinkCloseReason) {
        self.refusing_links.store(true, Ordering::SeqCst);
        // Nothing advertises again once the record is withdrawn.
        self.advert.lock().unwrap().take();
        self.discovery.withdraw();
        self.reachability.stop_dialling();
        stop_step("saying goodbye on every link");
        self.channels
            .link_registry()
            .send_link_close_to_all(reason)
            .await;
        tokio::time::sleep(LINK_CLOSE_FLUSH).await;
        self.shutdown.send_replace(true);
        stop_step("closing direct links");
        self.reachability.close_direct_links().await;
        stop_step("stopping the relay link");
        if let Some(link) = self.cloud.lock().await.take() {
            link.stop().await;
        }
        self.quic_endpoint
            .close(quinn::VarInt::from_u32(0), b"profile stopping");
        stop_step("joining the edge's tasks");
        let tasks = std::mem::take(&mut *self.tasks.lock().unwrap());
        for task in &tasks {
            task.abort();
        }
        for task in tasks {
            let _ = task.await;
        }
    }
}

impl Drop for Edge {
    fn drop(&mut self) {
        self.advert.lock().unwrap().take();
        self.discovery.withdraw();
        self.shutdown.send_replace(true);
        for task in self.tasks.lock().unwrap().drain(..) {
            task.abort();
        }
    }
}

/// An in-process link between two edges.
pub struct LoopbackLink {
    endpoints: [quinn::Endpoint; 2],
    carried: Arc<AtomicU64>,
    /// How the accepting edge's side of the link ended, once it has: the
    /// error it ended with, or none.
    accepted: watch::Receiver<Option<Option<String>>>,
}

impl LoopbackLink {
    /// The bytes the link has carried so far, both ways, as a network
    /// between the hosts would see them: what a test reads to say what
    /// crossing from one host to the other costs.
    pub fn carried(&self) -> u64 {
        self.carried.load(Ordering::Relaxed)
    }

    /// Waits until the accepting edge's side of the link has ended, and
    /// says why that edge ended it: the error, or none for a link that
    /// simply went.
    pub async fn accepted_end(&self) -> Option<String> {
        let mut accepted = self.accepted.clone();
        let end = accepted
            .wait_for(Option::is_some)
            .await
            .expect("the accepting side reports its end")
            .clone();
        end.expect("the link has ended")
    }

    /// Cuts the link the way a dead connection would: no LinkClose, the
    /// carrier just stops, and each side's link runtime cleans up as it
    /// does for any connection that went away.
    pub fn sever(&self) {
        for endpoint in &self.endpoints {
            endpoint.close(
                quinn::VarInt::from_u32(wire::LinkCloseReason::Unspecified as u32),
                b"severed",
            );
        }
    }
}

/// One end of a loopback link's pipe, counting what passes it either way.
struct Counted<T> {
    inner: T,
    carried: Arc<AtomicU64>,
}

impl<T: AsyncRead + Unpin> AsyncRead for Counted<T> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let before = buf.filled().len();
        let result = Pin::new(&mut self.inner).poll_read(cx, buf);
        let read = buf.filled().len() - before;
        self.carried.fetch_add(read as u64, Ordering::Relaxed);
        result
    }
}

impl<T: AsyncWrite + Unpin> AsyncWrite for Counted<T> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        let result = Pin::new(&mut self.inner).poll_write(cx, buf);
        if let Poll::Ready(Ok(written)) = result {
            self.carried.fetch_add(written as u64, Ordering::Relaxed);
        }
        result
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

impl Drop for LoopbackLink {
    fn drop(&mut self) {
        self.sever();
    }
}

/// Follows the account's plan as the relay says it, telling the path
/// machines and the core each time whether it pays: a free account punches
/// no new path, and hosts the relay refused need not wait for a retry's
/// backoff to read as they now are.
fn follow_plan(
    status: &RuntimeStatus,
    connections: &Arc<ConnectionManager>,
    paths: &Arc<PathDriver>,
) -> JoinHandle<()> {
    let mut relay = status.subscribe();
    let connections = Arc::downgrade(connections);
    let paths = Arc::downgrade(paths);
    tokio::spawn(async move {
        while relay.changed().await.is_ok() {
            let Some(Relay::Connected { tier, .. }) = *relay.borrow_and_update() else {
                continue;
            };
            let (Some(connections), Some(paths)) = (connections.upgrade(), paths.upgrade()) else {
                return;
            };
            let pays = tier == crate::Tier::Pro;
            paths.plan(pays);
            connections.plan(pays);
        }
    })
}

/// The machine's interface addresses a peer could reach it at: every one
/// but loopback, unspecified and IPv6 link-local ones, sorted.
pub fn interface_addrs() -> Vec<std::net::IpAddr> {
    let mut addrs: Vec<std::net::IpAddr> = local_pairing_addrs(0)
        .into_iter()
        .map(|addr| addr.ip())
        .filter(|ip| !ip.is_loopback())
        .collect();
    addrs.dedup();
    addrs
}

/// Gives every trusted host a path machine, with the addresses the core
/// read for it from the trust file.
fn seed_addresses(core: crate::driver::CoreLinks, paths: &Arc<PathDriver>) -> JoinHandle<()> {
    let paths = Arc::downgrade(paths);
    tokio::spawn(async move {
        let looked = core
            .look(|daemon| {
                daemon
                    .trust()
                    .entries()
                    .map(|(host, _)| {
                        let id = daemon_core::HostId(*host.as_bytes());
                        (host, daemon.path_candidates(id))
                    })
                    .collect::<Vec<_>>()
            })
            .await;
        let (Some(trusted), Some(paths)) = (looked, paths.upgrade()) else {
            return;
        };
        for (host, addrs) in trusted {
            paths.addresses(host, &addrs);
        }
    })
}

/// Every address of both families, port chosen by the OS: where a
/// profile's socket binds unless told otherwise.
pub const DUAL_STACK_ANY: SocketAddr =
    SocketAddr::new(std::net::IpAddr::V6(std::net::Ipv6Addr::UNSPECIFIED), 0);

/// Binds the LAN listener's socket, preferring the profile's last port.
fn bind_lan(dir: &Path, lan: &LanOptions) -> std::io::Result<Arc<dyn Datagrams>> {
    if let Some(socket) = &lan.socket {
        return LinkSocket::on_udp(socket.try_clone()?);
    }
    let remembered = std::fs::read_to_string(dir.join(LAN_PORT_FILE))
        .ok()
        .and_then(|text| text.trim().parse::<u16>().ok());
    LinkSocket::bind_dual_stack(lan.bind, remembered)
}

/// Serves PairingService to callers that presented no trusted key.
fn serve_pairing(
    service: PairingService,
    incoming: mpsc::Receiver<BoxedGrpcIo>,
    shutdown: watch::Receiver<bool>,
) -> JoinHandle<()> {
    let incoming = stream::unfold(incoming, |mut incoming| async move {
        incoming
            .recv()
            .await
            .map(|io| (Ok::<_, std::io::Error>(io), incoming))
    });
    tokio::spawn(async move {
        let served = tonic::transport::Server::builder()
            .add_service(wire::pairing_service_server::PairingServiceServer::new(
                service,
            ))
            .serve_with_incoming_shutdown(incoming, wait_for(shutdown))
            .await;
        if let Err(error) = served {
            tracing::warn!(%error, "the pairing service stopped");
        }
    })
}

pub(crate) async fn wait_for(mut shutdown: watch::Receiver<bool>) {
    let _ = shutdown.wait_for(|stop| *stop).await;
}

/// Accepts links SSH relays hand over on the profile's link socket.
fn serve_link_socket(
    dir: &Path,
    ctx: LinkCtx,
    server: quinn::ServerConfig,
    trust: SharedTrustStore,
    shutdown: watch::Receiver<bool>,
) -> Result<JoinHandle<()>, EdgeError> {
    let path = dir.join(LINK_SOCKET);
    let mut listener =
        agent_dir::local_socket::LocalListener::bind(&path).map_err(EdgeError::LinkSocket)?;
    let ctx = ctx.with_shutdown(shutdown);
    Ok(tokio::spawn(async move {
        loop {
            match listener.accept().await {
                Ok(stream) => {
                    let stream =
                        match StreamEndpoint::new(stream, FramedKind::Ssh, Some(server.clone())) {
                            Ok(stream) => stream,
                            Err(error) => {
                                tracing::warn!(%error, "an SSH link could not get an endpoint");
                                continue;
                            }
                        };
                    let ctx = ctx.clone();
                    let trust = trust.clone();
                    tokio::spawn(async move {
                        let carrier = match tokio::time::timeout(
                            LINK_SOCKET_HANDSHAKE,
                            QuicCarrier::accept_over_stream(stream),
                        )
                        .await
                        {
                            Ok(Ok(carrier)) => carrier,
                            Ok(Err(error)) => {
                                tracing::warn!(%error, "an SSH link failed its handshake");
                                return;
                            }
                            Err(_) => {
                                tracing::warn!("an SSH link's handshake timed out");
                                return;
                            }
                        };
                        // Only a paired host's key opens a link here; the
                        // far end of SSH is no more trusted than the LAN.
                        // A key it does not pin is refused as revoked, as
                        // the verifier refuses one in a full handshake.
                        let Some(peer) = carrier.pinned_peer(&trust) else {
                            tracing::warn!("an SSH link presented no trusted key");
                            carrier.close(wire::LinkCloseReason::UserRevoked);
                            return;
                        };
                        let ctx = ctx.with_authenticated_peer(peer);
                        if let Err(error) = run_link(ctx, Arc::new(carrier)).await {
                            tracing::warn!(%error, "an SSH link ended with an error");
                        }
                    });
                }
                Err(error) => {
                    tracing::warn!(%error, "accepting on the link socket failed");
                    tokio::time::sleep(crate::grpc::ACCEPT_RETRY).await;
                }
            }
        }
    }))
}
