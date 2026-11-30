//! A running topology: one production daemon per host, in this process,
//! each on its own temporary installation, with real agent processes on
//! the fake providers.
//!
//! Verbs change the world and acknowledge that the change is installed;
//! observations wait for consequences and return what they saw. The net
//! distinguishes the three ways a daemon comes back: [`Net::stop_daemon`]
//! then [`Net::restart_daemon`] is a clean restart; [`Net::kill_daemon`]
//! then [`Net::restart_daemon`] is a crash with the agents still running;
//! [`Net::rewind_host`] is power loss, the store and journals back to what
//! reached the drive and the machine up under a new boot id.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::time::Duration;

use agent_dir::Clock;
use node::harness::{LiveRoute, ScriptedDiscovery, scripted_discovery};
use node::{
    Daemon, Edge, EdgeOptions, LanOptions, Launch, LoopbackLink, ProfileId, ProfileRuntime,
};
use provider_fakes::script::{INPUT_LOG_ENV, SCRIPT_ENV, Script, Step};
use serde::{Deserialize, Serialize};
use store::AgentKey;
use tokio::sync::mpsc;
use tracing::Instrument as _;
use uuid::Uuid;
use wire::installation_service_client::InstallationServiceClient;
use wire::profile_admin_service_client::ProfileAdminServiceClient;
use wire::{
    AgentRef, ClaudePtyInput, ClaudeSdkInput, CodexInput, CreateAgentRequest, Input, Interrupt,
    PromptInput, SendQueuedNow, WithdrawQueued, claude_pty_input, claude_sdk_input, codex_input,
};

use crate::binaries::Binaries;
use crate::clock::DrivenClock;
use crate::feed::Feed;
use crate::gate::{Faults, UdpGate};
use crate::invariant::{self, BlockViolation};
use crate::lan::{FrontAdvert, Gated, Lan};
use crate::observe::{self, InventoryObserver, Observer, ObserverOf, PATIENCE, Stuck};
use crate::probes;
use crate::process::ProcessHost;
use crate::providers::{self, Commands, RealTools, SMALL_CLAUDE, SMALL_CODEX};
use crate::relay::Relay;
use crate::router::{Router, RouterKind};
use crate::topology::{
    AccountDecl, AgentDecl, FakeKind, HostDecl, LinkDecl, Provider, RelayDecl, TierDecl, Topology,
    TopologyError, link_key,
};

/// The extension of the file beside an agent's script that its provider
/// logs every line it reads to.
const INPUT_LOG: &str = "input";
/// The relay's certificate in the net's root, for process hosts to trust.
const RELAY_CA: &str = "relay-ca.pem";
/// How long an imitated router keeps a mapping nothing uses: longer than a
/// link's keep-alive, so a quiet link keeps its port, as a home router's
/// half-minute or more does.
const ROUTER_IDLE: Duration = Duration::from_secs(30);

/// The version a supervised host starts on: older than anything a test
/// publishes.
pub const SUPERVISED_VERSION: &str = "0.0.1";

/// Lets a caller adjust a host's edge beyond what the topology declares,
/// such as pointing its cloud link at a stand-in relay.
pub type EdgeHook = Arc<dyn Fn(&str, &mut EdgeOptions) + Send + Sync>;

/// Lets a caller change a host's parameters, such as the tail size K or a
/// retention budget, on everything the host starts with.
pub type LaunchHook = Arc<dyn Fn(&str, &mut Launch) + Send + Sync>;

/// Which clock the daemons' policy timers run on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ClockMode {
    /// A [`DrivenClock`] the specification advances.
    #[default]
    Driven,
    /// Wall time, for a net served to a person or a journey.
    Wall,
}

#[derive(Clone, Default)]
pub struct NetOptions {
    pub clock: ClockMode,
    /// The driven clock to use, when something outside the net, such as a
    /// stand-in relay, must share it; a fresh one otherwise.
    pub driven: Option<DrivenClock>,
    pub edge: Option<EdgeHook>,
    pub launch: Option<LaunchHook>,
    /// Put the net's root at `<dir>/net` rather than at a fresh random
    /// temporary directory, so a client that draws the net's paths draws the
    /// same ones on every run. The directory must not already hold a `net`.
    pub root_in: Option<PathBuf>,
    /// What every host does with product analytics: nothing, unless a
    /// test hands a sink to record into.
    pub analytics: Option<node::Telemetry>,
    /// Whether every host sends the dumps a check asks for to the account
    /// its profile is signed in to.
    pub auto_reports: bool,
    /// The size of each agent's facts ring, where it differs from the
    /// product's: a ring large enough not to rotate holds an agent's whole
    /// life for a dump.
    pub facts_ring_mib: Option<u64>,
    /// Where real providers' traffic is recorded, a folder per host and
    /// agent; under the net's root when none is given, which goes with it.
    pub recordings: Option<PathBuf>,
    /// Route the LAN between hosts, and from a client outside the net,
    /// through gates the net holds, so any pair of hosts can be cut and any
    /// host's network degraded however the hosts came to trust each other.
    /// Hosts then find each other at gate addresses rather than at their
    /// listeners'.
    pub gated_lan: bool,
    /// Where what a client outside this Mac dials listens: the gates in
    /// front of the hosts' LAN listeners and the relay, and the account
    /// service. A phone over its USB link names the Mac's address on that
    /// link; loopback when none is named.
    pub client_ip: Option<std::net::IpAddr>,
}

/// How long a wait on a real provider's agent may take: a real turn on a
/// small model is seconds, a slow one minutes.
pub const REAL_PATIENCE: Duration = Duration::from_secs(240);

/// How long a restart waits for its host's LAN port: past the two minutes
/// a client's idle connection to the dead listener may last.
pub const LAN_PORT_PATIENCE: Duration = Duration::from_secs(150);

/// How long a net's agents outlive their daemon: long enough to ride out a
/// daemon restart, short enough that an agent a failed run leaves behind
/// goes away on its own. A host down for longer ends every agent on it,
/// where a real installation waits five minutes.
pub const AGENT_GRACE_SECS: u64 = 20;

/// A verb's acknowledgement: what was installed, at what policy time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ack {
    pub installed: String,
    pub at_ms: i64,
}

/// Where a host's journal is cut when it loses power.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JournalCut {
    pub agent: String,
    /// The journal's global byte offset the drive kept up to.
    pub byte: u64,
}

/// An agent the net knows by name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetAgent {
    pub name: String,
    pub host: String,
    pub host_id: Uuid,
    pub id: Uuid,
    pub kind: FakeKind,
    #[serde(default)]
    pub provider: Provider,
}

impl NetAgent {
    pub fn key(&self) -> AgentKey {
        AgentKey::new(
            self.host_id.as_bytes().to_vec(),
            self.id.as_bytes().to_vec(),
        )
    }

    pub fn parent(&self) -> AgentRef {
        AgentRef {
            host_id: self.host_id.as_bytes().to_vec(),
            agent_id: self.id.as_bytes().to_vec(),
        }
    }
}

/// An agent the net knows is addressed where it lives, as its row is.
impl client::AgentAddress for NetAgent {
    fn host_id(&self) -> &[u8] {
        self.host_id.as_bytes()
    }

    fn agent_id(&self) -> &[u8] {
        self.id.as_bytes()
    }
}

/// Where a host's declared repositories are made, in its directory; each
/// is one of the host's repositories.
const REPOSITORIES: &str = "repositories";
/// The home below a host's directory: where its repository suggestions read
/// Claude Code's and Codex's session logs.
pub const HOME: &str = "home";
/// The installation below a host's directory: its `data_dir`.
const DATA: &str = "data";

/// Everything a host is on disk and in process.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HostInfo {
    pub name: String,
    pub host_id: Uuid,
    pub profile: ProfileId,
    pub data_dir: PathBuf,
    /// The installation front door a client dials.
    pub front_door: PathBuf,
    /// An installation config naming the front door, for `amux --config`.
    pub config: PathBuf,
    /// Where this host's agents work.
    pub work: PathBuf,
    /// The host's own directory: its installation, its provider commands,
    /// and for a process host its logs.
    pub dir: PathBuf,
    /// Whether the host is a real `amux` process rather than a runtime in
    /// the net's.
    #[serde(default)]
    pub process: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum NetError {
    #[error(transparent)]
    Topology(#[from] TopologyError),
    #[error("no host {0:?}")]
    NoHost(String),
    #[error("no agent {0:?}")]
    NoAgent(String),
    #[error("agent {0:?} exists")]
    AgentExists(String),
    #[error("hosts {0:?} and {1:?} are not linked in this topology")]
    NoLink(String, String),
    #[error("host {0:?} is down")]
    Down(String),
    #[error("host {0:?} is running")]
    Running(String),
    #[error("host {0:?} has no checkpoint to lose power back to; take one first")]
    NoCheckpoint(String),
    #[error("the net runs on wall time; only a driven net advances its clock")]
    WallClock,
    #[error("host {host:?} failed to start: {error}")]
    Start { host: String, error: String },
    #[error("host {host:?}: {error}")]
    Host { host: String, error: String },
    #[error(transparent)]
    Registry(#[from] node::RegistryError),
    #[error(transparent)]
    Serve(#[from] node::ServeError),
    #[error("refused: {}", .0.message())]
    Refused(Box<tonic::Status>),
    /// A call made through the client library failed: refused by the
    /// host that answered it, or lost on the way.
    #[error("refused: {0}")]
    Call(#[from] client::RpcError),
    /// A spawn an agent asked its own process for got no child: the words
    /// its model would read.
    #[error("refused: {0}")]
    SpawnRefused(String),
    #[error(transparent)]
    Stuck(#[from] Stuck),
    #[error(transparent)]
    Block(#[from] BlockViolation),
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("{0} is not supported on this platform")]
    Unsupported(&'static str),
    #[error("the topology declares no relay")]
    NoRelay,
    #[error("host {host:?} runs as a process: {why}")]
    Process { host: String, why: String },
    /// The simulated net broke a rule: a core asked for a dump or an
    /// invariant failed after a store write. The seed reproduces it.
    #[error("the simulated net failed under seed {seed}: {failure}")]
    Simulated { seed: u64, failure: String },
}

struct Host {
    decl: HostDecl,
    info: HostInfo,
    dir: PathBuf,
    /// Behind a lock only so the net can be shared across tasks: a daemon
    /// holding its supervisor pipe is not Sync.
    daemon: Option<std::sync::Mutex<Daemon>>,
    /// The running daemon's profile runtime, held weakly so a killed
    /// daemon's run can be seen to end.
    runtime: Weak<ProfileRuntime>,
    boot: u64,
    /// The store file as of the last checkpoint: what reached the drive.
    checkpoint: Option<Vec<u8>>,
    /// The running daemon listens on a LAN socket a test handed it, which
    /// stays bound for as long as the test holds it.
    lan_handed: bool,
    /// The imitated router in front of the host's link socket, kept across
    /// the daemon's restarts, and the running daemon's socket on it.
    router: Option<Arc<Router>>,
    attached: Option<Arc<crate::router::Attached>>,
    /// The same for each further profile the host's installation serves,
    /// by the profile's host id: a profile's link socket is its own, so
    /// behind the host's router it has mappings of its own.
    others: Arc<std::sync::Mutex<BTreeMap<Uuid, Behind>>>,
    /// How a process host runs; none for one in the net's process.
    process: Option<ProcessHost>,
    /// A process host's daemon is up as far as the net's verbs know.
    running: bool,
    /// How many of the host's link log lines its daemons that are gone
    /// wrote: a link of a run that ended is down, said or not, since a
    /// crash writes nothing and a clean stop ends its links' tasks.
    ended_runs_logged: usize,
    /// The host's `claude` and `codex` commands.
    commands: Commands,
}

/// One link socket's place behind a router: the mappings it has there, and
/// the running daemon's socket on them.
struct Behind {
    router: Arc<Router>,
    attached: Arc<crate::router::Attached>,
}

struct Link {
    /// Cut by a fault verb, as opposed to down because an end is.
    severed: bool,
    /// Behind a lock only so the net can be shared across tasks: a
    /// loopback carrier is not Sync.
    live: Option<std::sync::Mutex<LoopbackLink>>,
}

/// One link a flap cuts and restores on its own, holding no lock of the
/// net's.
pub(crate) enum LinkFlip {
    // Weak, so a host killed or removed mid-flap still drops its edge,
    // which withdraws it from discovery.
    Loopback {
        a: Weak<Edge>,
        b: Weak<Edge>,
        id_a: Uuid,
        id_b: Uuid,
        live: Option<LoopbackLink>,
    },
    Lan {
        lan: Arc<Lan>,
        a: String,
        b: String,
    },
}

impl LinkFlip {
    pub(crate) fn cut(&mut self) {
        match self {
            // Dropping the link severs it.
            Self::Loopback { live, .. } => *live = None,
            Self::Lan { lan, a, b } => {
                lan.cut(a, b, true);
            }
        }
    }

    /// Lets traffic through again. An in-process link is dialled anew
    /// once both ends have seen the old one go, as a restore does; if they
    /// have not within a few seconds, it stays cut until the next period.
    pub(crate) async fn restore(&mut self) {
        match self {
            Self::Loopback {
                a,
                b,
                id_a,
                id_b,
                live,
            } => {
                let (Some(a), Some(b)) = (a.upgrade(), b.upgrade()) else {
                    return;
                };
                let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
                while a.via(*id_b).await == LiveRoute::Direct
                    || b.via(*id_a).await == LiveRoute::Direct
                {
                    if tokio::time::Instant::now() > deadline {
                        return;
                    }
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                *live = a.link_in_process(&b).ok();
            }
            Self::Lan { lan, a, b } => {
                lan.cut(a, b, false);
            }
        }
    }
}

pub struct Net {
    root: tempfile::TempDir,
    topology: Topology,
    clock: Arc<dyn Clock>,
    driven: Option<DrivenClock>,
    binaries: Binaries,
    bus: ScriptedDiscovery,
    edge_hook: Option<EdgeHook>,
    launch_hook: Option<LaunchHook>,
    analytics: Option<node::Telemetry>,
    auto_reports: bool,
    hosts: BTreeMap<String, Host>,
    links: BTreeMap<(String, String), Link>,
    agents: BTreeMap<String, NetAgent>,
    relay: Option<Relay>,
    /// Each host's way to the relay's QUIC carrier, kept across restarts.
    udp: BTreeMap<String, UdpGate>,
    /// A gate in front of the relay's QUIC carrier, for a client outside
    /// the net, once one has asked for it.
    relay_gate: Option<UdpGate>,
    /// The gates on the LAN between hosts, and in front of each.
    lan: Arc<Lan>,
    facts_ring_mib: Option<u64>,
    recordings: PathBuf,
    /// The real providers, found the first time a host or agent needs one.
    real: Option<RealTools>,
    /// The release feed supervised hosts take updates from, started with
    /// the first of them.
    feed: Option<Feed>,
    /// Faults set on the relay path as a whole, beside each host's own.
    relay_faults: Faults,
    gated_lan: bool,
    client_ip: Option<std::net::IpAddr>,
}

impl Net {
    /// Starts `topology` on a driven clock: the tests' net.
    ///
    /// On Windows, refuses outside Buck's test runner
    /// ([`os::testing::require_test_runner`]): a test run by hand there
    /// would open the net's processes' windows on the desktop. The shared
    /// start ([`Net::start_with`]) leaves that to its callers, so
    /// `testnet serve` and `testnet ctl up`, which a person drives by hand,
    /// run anywhere.
    pub async fn start(topology: Topology) -> Result<Self, NetError> {
        os::testing::require_test_runner("starting a net");
        Self::start_with(topology, NetOptions::default()).await
    }

    /// Starts every host, trusts and links the declared pairs, waits for
    /// each link to carry traffic both ways, and spawns the declared agents
    /// in order, each returning once its process has said hello. When this
    /// returns the net is ready.
    pub async fn start_with(topology: Topology, options: NetOptions) -> Result<Self, NetError> {
        // Before any host starts a child: on Windows a child otherwise
        // inherits this process's standard handles, whatever its `Stdio`
        // says. Every amux `main` does this first, testnet's among them;
        // a test that starts a net has no `main` of its own.
        os::process::harden_start();
        topology.check()?;
        crate::link_log::install();
        crate::ssh::install();
        let driven = match options.clock {
            ClockMode::Driven => Some(options.driven.unwrap_or_default()),
            ClockMode::Wall => None,
        };
        let clock: Arc<dyn Clock> = match &driven {
            Some(driven) => Arc::new(driven.clone()),
            None => Arc::new(agent_dir::SystemClock),
        };
        let root = match &options.root_in {
            Some(dir) => tempfile::Builder::new()
                .prefix("net")
                .rand_bytes(0)
                .tempdir_in(dir)?,
            None => tempfile::Builder::new().prefix("testnet").tempdir()?,
        };
        std::fs::create_dir_all(root.path().join("gates"))?;
        std::fs::create_dir_all(root.path().join("scripts"))?;
        let recordings = options
            .recordings
            .clone()
            .unwrap_or_else(|| root.path().join("providers"));
        let mut net = Self {
            root,
            topology: Topology {
                hosts: Vec::new(),
                links: Vec::new(),
                agents: Vec::new(),
                ..topology.clone()
            },
            clock,
            driven,
            binaries: Binaries::built(),
            bus: ScriptedDiscovery::new(),
            edge_hook: options.edge,
            launch_hook: options.launch,
            analytics: options.analytics,
            auto_reports: options.auto_reports,
            hosts: BTreeMap::new(),
            links: BTreeMap::new(),
            agents: BTreeMap::new(),
            relay: None,
            udp: BTreeMap::new(),
            relay_gate: None,
            lan: Arc::new(Lan::default()),
            facts_ring_mib: options.facts_ring_mib,
            recordings,
            real: None,
            feed: None,
            relay_faults: Faults::default(),
            gated_lan: options.gated_lan,
            client_ip: options.client_ip,
        };
        if let Some(relay) = &topology.relay {
            net.relay = Some(Relay::start(relay, net.clock.clone(), net.client_ip).await?);
            net.write_relay_ca()?;
        }
        for decl in &topology.hosts {
            net.create_host(decl)?;
            net.start_host(&decl.name).await?;
        }
        for decl in &topology.hosts {
            if let Some(account) = &decl.account {
                net.sign_in(&decl.name, account).await?;
            }
        }
        for link in &topology.links {
            net.link_hosts(&link.a, &link.b).await?;
        }
        for agent in &topology.agents {
            net.spawn(agent.clone()).await?;
            if topology.settle {
                net.settle(&agent.name).await?;
            }
        }
        Ok(net)
    }

    // --- growing the net ---------------------------------------------------

    /// Adds a host to the running net, as a declared one starts: its
    /// installation made, its daemon started, signed in to its account.
    pub async fn add_host(&mut self, decl: HostDecl) -> Result<Ack, NetError> {
        let mut grown = self.topology.clone();
        grown.hosts.push(decl.clone());
        grown.check()?;
        if decl.account.is_some() && self.relay.is_none() {
            return Err(TopologyError::NoRelay {
                host: decl.name.clone(),
                account: decl.account.clone().unwrap_or_default(),
            }
            .into());
        }
        self.create_host(&decl)?;
        if let Err(error) = self.start_host(&decl.name).await {
            self.forget_host(&decl.name);
            return Err(error);
        }
        if let Some(account) = &decl.account {
            self.sign_in(&decl.name, account).await?;
        }
        let kind = if decl.supervised {
            "supervised process"
        } else if decl.process {
            "process"
        } else {
            "in-process"
        };
        Ok(self.ack(format!(
            "host {} ({kind}, {} providers) started",
            decl.name,
            match decl.provider {
                Provider::Real => "real",
                Provider::Fake => "fake",
            }
        )))
    }

    /// Takes a host out of the net: its agents killed, its daemon gone,
    /// every link and gate it had removed. Its peers still trust it, as
    /// they would a machine that was switched off for good.
    pub async fn remove_host(&mut self, name: &str) -> Result<Ack, NetError> {
        self.host(name)?;
        let links: Vec<(String, String)> = self
            .links
            .keys()
            .filter(|(a, b)| a == name || b == name)
            .cloned()
            .collect();
        for (a, b) in &links {
            self.links.remove(&(a.clone(), b.clone()));
        }
        let process = self.hosts[name].process.clone();
        let mut said = format!("host {name} removed");
        if self.is_up(name) {
            match &process {
                Some(process) => {
                    self.withdraw_process(name);
                    if let Err(why) = process.stop().await {
                        said = format!("{said}; it would not stop ({why}), so it was killed");
                    }
                }
                None => self.take_down(name, false).await?,
            }
        }
        if let Some(process) = &process {
            // A daemon or supervisor that outlived its stop, or a daemon its
            // supervisor started as the stop came, dies here, found by the
            // locks it holds. Nothing of the host's may run on once the net
            // has forgotten it.
            process.kill_all().await.map_err(|why| NetError::Process {
                host: name.to_owned(),
                why,
            })?;
        }
        kill_agents_in(&agents_folders(&self.hosts[name].info.data_dir)).await?;
        self.forget_host(name);
        Ok(self.ack(said))
    }

    fn forget_host(&mut self, name: &str) {
        self.hosts.remove(name);
        self.agents.retain(|_, agent| agent.host != name);
        self.topology.hosts.retain(|host| host.name != name);
        self.topology
            .links
            .retain(|link| link.a != name && link.b != name);
        self.topology.agents.retain(|agent| agent.host != name);
        self.udp.remove(name);
        self.lan.forget(name);
    }

    /// Makes two hosts trust each other and links them, as a declared
    /// link does: in process when both run in the net's process, otherwise
    /// by real pairing over the LAN through the net's gates. Returns once
    /// the link carries traffic both ways.
    pub async fn add_link(&mut self, a: &str, b: &str) -> Result<Ack, NetError> {
        let mut grown = self.topology.clone();
        grown.links.push(LinkDecl {
            a: a.to_owned(),
            b: b.to_owned(),
        });
        grown.check()?;
        self.link_hosts(a, b).await?;
        Ok(self.ack(format!("link {a} - {b} up")))
    }

    async fn link_hosts(&mut self, a: &str, b: &str) -> Result<(), NetError> {
        self.host(a)?;
        self.host(b)?;
        if self.hosts[a].process.is_some() || self.hosts[b].process.is_some() {
            self.pair_for_real(a, b).await?;
        } else {
            let edge_a = self.edge(a)?;
            let edge_b = self.edge(b)?;
            let trust = |error: tonic::Status| NetError::Host {
                host: a.to_owned(),
                error: error.message().to_owned(),
            };
            edge_a.trust(&edge_b).await.map_err(trust)?;
            edge_b.trust(&edge_a).await.map_err(trust)?;
            self.links.insert(
                link_key(a, b),
                Link {
                    severed: false,
                    live: None,
                },
            );
            self.link_all()?;
            self.wait_link(a, b, true).await?;
        }
        self.topology.links.push(LinkDecl {
            a: a.to_owned(),
            b: b.to_owned(),
        });
        Ok(())
    }

    /// Pairs `a` with `b` the way a person does, through their profiles'
    /// sockets:
    /// `b` opens a pairing window, `a` dials it with the PIN at the gate the
    /// net keeps for the pair, so the link they make can be cut there.
    async fn pair_for_real(&mut self, a: &str, b: &str) -> Result<(), NetError> {
        let gate = self.pair_gate(a, b)?;
        let id_b = self.host(b)?.host_id;
        let refused = |status: tonic::Status| NetError::Refused(Box::new(status));
        let window = self
            .admin(b)
            .await?
            .start_pairing(wire::StartPairingRequest {
                method: Some(wire::start_pairing_request::Method::Pin(wire::Empty {})),
                ..wire::StartPairingRequest::default()
            })
            .await
            .map_err(refused)?
            .into_inner()
            .window;
        let Some(pin) = window.and_then(|window| window.pin) else {
            return Err(NetError::Host {
                host: b.to_owned(),
                error: "its pairing window has no PIN".to_owned(),
            });
        };
        let mut admin_a = self.admin(a).await?;
        let pending = admin_a
            .begin_pair(wire::BeginPairRequest {
                host_id: id_b.as_bytes().to_vec(),
                secret: Some(wire::begin_pair_request::Secret::Pin(pin)),
                addrs: vec![gate.to_string()],
            })
            .await
            .map_err(refused)?
            .into_inner()
            .pending
            .expect("a begun pairing is answered");
        admin_a
            .confirm_pair(wire::ConfirmPairRequest {
                token: pending.token,
            })
            .await
            .map_err(refused)?;
        self.wait_paired(a, b).await
    }

    /// Waits until each of two hosts lists the other as online in its
    /// inventory, which a process host's peers show only once a link to it
    /// is up.
    async fn wait_paired(&self, a: &str, b: &str) -> Result<(), NetError> {
        for (near, far) in [(a, b), (b, a)] {
            let far_id = self.host(far)?.host_id;
            let mut inventory = self.observe_inventory(near).await?;
            inventory
                .observe_until(
                    |events| {
                        observe::inventory_hosts(events).iter().any(|host| {
                            host.host_id() == far_id.as_bytes() && observe::host_online(host)
                        })
                    },
                    PATIENCE,
                )
                .await?;
        }
        Ok(())
    }

    /// Takes a link out: the two hosts forget each other, as unpairing
    /// does, and the net stops linking them.
    pub async fn remove_link(&mut self, a: &str, b: &str) -> Result<Ack, NetError> {
        let declared = self.links.remove(&link_key(a, b));
        let listed = self
            .topology
            .links
            .iter()
            .any(|link| link_key(&link.a, &link.b) == link_key(a, b));
        if declared.is_none() && !listed {
            return Err(NetError::NoLink(a.to_owned(), b.to_owned()));
        }
        drop(declared);
        self.untrust(a, b).await?;
        self.untrust(b, a).await?;
        self.topology
            .links
            .retain(|link| link_key(&link.a, &link.b) != link_key(a, b));
        Ok(self.ack(format!("link {a} - {b} removed; each forgot the other")))
    }

    /// Adds an account to the relay's cloud, starting the relay when none
    /// runs yet. A host that was already up when the relay started has no
    /// way to it until it restarts; declare a relay up front to avoid that.
    pub async fn add_account(&mut self, account: AccountDecl) -> Result<Ack, NetError> {
        if self.relay.is_none() {
            let relay =
                Relay::start(&RelayDecl::default(), self.clock.clone(), self.client_ip).await?;
            self.relay = Some(relay);
            self.topology.relay = Some(RelayDecl::default());
            self.write_relay_ca()?;
        }
        let relay = self.relay.as_ref().expect("the relay");
        if relay.user(&account.name).is_some() {
            return Err(TopologyError::DuplicateAccount(account.name).into());
        }
        relay.add_account(&account.name, account.tier.into());
        if let Some(declared) = self.topology.relay.as_mut() {
            declared.accounts.push(account.clone());
        }
        Ok(self.ack(format!("account {} on {:?}", account.name, account.tier)))
    }

    // --- resources ---------------------------------------------------------

    pub fn topology(&self) -> &Topology {
        &self.topology
    }

    /// The directory everything in the net lives under.
    pub fn root(&self) -> &Path {
        self.root.path()
    }

    /// The directory a script's relative wait paths resolve into.
    pub fn gates(&self) -> PathBuf {
        self.root.path().join("gates")
    }

    /// Creates the gate file `name`, releasing every step waiting on it.
    pub fn open_gate(&self, name: &str) -> Result<Ack, NetError> {
        std::fs::write(self.gates().join(name), b"")?;
        Ok(self.ack(format!("gate {name} open")))
    }

    /// Writes the relay's certificate where a process host's daemon is
    /// told to find it, so it can reach the relay as an in-process host
    /// does.
    fn write_relay_ca(&self) -> Result<(), NetError> {
        let relay = self.relay()?;
        std::fs::write(self.root.path().join(RELAY_CA), relay.quic_root_pem())?;
        Ok(())
    }

    /// The relay the topology declares.
    pub fn relay(&self) -> Result<&Relay, NetError> {
        self.relay.as_ref().ok_or(NetError::NoRelay)
    }

    /// The scripted local network the hosts with discovery advertise and
    /// browse on, for announcing what no host would.
    pub fn discovery(&self) -> &ScriptedDiscovery {
        &self.bus
    }

    pub fn binaries(&self) -> &Binaries {
        &self.binaries
    }

    /// The policy clock, when the net is driven.
    pub fn clock(&self) -> Option<&DrivenClock> {
        self.driven.as_ref()
    }

    /// Moves policy time on every host.
    pub fn advance(&self, by: Duration) -> Result<Ack, NetError> {
        let driven = self.driven.as_ref().ok_or(NetError::WallClock)?;
        driven.advance(by);
        Ok(self.ack(format!("policy time +{}ms", by.as_millis())))
    }

    pub fn now_ms(&self) -> i64 {
        self.clock.now_ms()
    }

    pub fn host_names(&self) -> Vec<String> {
        self.hosts.keys().cloned().collect()
    }

    pub fn host(&self, name: &str) -> Result<&HostInfo, NetError> {
        self.hosts
            .get(name)
            .map(|host| &host.info)
            .ok_or_else(|| NetError::NoHost(name.to_owned()))
    }

    /// What `host` has written to the link log, oldest first: each of its
    /// links coming up, going down or changing path, across restarts.
    pub fn link_log(&self, host: &str) -> Result<Vec<node::link_log::LinkEvent>, NetError> {
        let id = self.host(host)?.host_id;
        Ok(match self.process(host)? {
            Some(process) => crate::link_log::read(
                &std::fs::read_to_string(process.data_dir.join(node::DAEMON_LOG))
                    .unwrap_or_default(),
                id,
            ),
            None => crate::link_log::captured(id),
        })
    }

    pub fn is_up(&self, name: &str) -> bool {
        self.hosts
            .get(name)
            .is_some_and(|host| host.daemon.is_some() || host.running)
    }

    /// How a process host runs, or why `name` is not one.
    fn process(&self, name: &str) -> Result<Option<&ProcessHost>, NetError> {
        Ok(self
            .hosts
            .get(name)
            .ok_or_else(|| NetError::NoHost(name.to_owned()))?
            .process
            .as_ref())
    }

    /// A process host's running supervisor and daemon, pinned, so a test can
    /// see each exit even once its pid is another's: each found as the net
    /// finds it to kill it, by the lock it holds and, for the daemon, by the
    /// front door it serves.
    pub async fn host_processes(
        &self,
        name: &str,
    ) -> Result<Vec<os::process::ProcessRef>, NetError> {
        let process = self.process(name)?.ok_or(NetError::Unsupported(
            "pinning the processes of a host that runs in the net's process",
        ))?;
        let error = |why| NetError::Process {
            host: name.to_owned(),
            why,
        };
        let supervisor = process.supervisor().map_err(error)?;
        let daemon = process.daemon().await.map_err(error)?;
        Ok(supervisor.into_iter().chain(daemon).collect())
    }

    /// Refuses a verb that reaches into a daemon's runtime, which a process
    /// host's daemon keeps to itself.
    fn in_process(&self, name: &str, verb: &str) -> Result<(), NetError> {
        match self.process(name)? {
            Some(_) => Err(NetError::Process {
                host: name.to_owned(),
                why: format!("{verb} reaches into a daemon in the net's own process"),
            }),
            None => Ok(()),
        }
    }

    /// The host's profile runtime. Hold it only as long as a call needs:
    /// a held runtime outlives a killed daemon.
    pub fn runtime(&self, name: &str) -> Result<Arc<ProfileRuntime>, NetError> {
        self.in_process(name, "this")?;
        let host = self
            .hosts
            .get(name)
            .ok_or_else(|| NetError::NoHost(name.to_owned()))?;
        if host.daemon.is_none() {
            return Err(NetError::Down(name.to_owned()));
        }
        host.runtime
            .upgrade()
            .ok_or_else(|| NetError::Down(name.to_owned()))
    }

    /// The host's generation as of its daemon's start.
    pub fn generation(&self, name: &str) -> Result<u64, NetError> {
        Ok(self.runtime(name)?.generation())
    }

    pub fn edge(&self, name: &str) -> Result<Arc<Edge>, NetError> {
        self.runtime(name)?.edge().ok_or_else(|| NetError::Host {
            host: name.to_owned(),
            error: "its edge is not running".to_owned(),
        })
    }

    /// Another profile the host's installation serves, such as one
    /// [`Net::create_profile`] made.
    pub fn profile_runtime(
        &self,
        name: &str,
        profile: ProfileId,
    ) -> Result<Arc<ProfileRuntime>, NetError> {
        let host = self
            .hosts
            .get(name)
            .ok_or_else(|| NetError::NoHost(name.to_owned()))?;
        let daemon = host
            .daemon
            .as_ref()
            .ok_or_else(|| NetError::Down(name.to_owned()))?;
        daemon
            .lock()
            .unwrap()
            .profile(profile)
            .ok_or_else(|| NetError::Host {
                host: name.to_owned(),
                error: format!("no profile {profile}"),
            })
    }

    pub fn profile_edge(&self, name: &str, profile: ProfileId) -> Result<Arc<Edge>, NetError> {
        self.profile_runtime(name, profile)?
            .edge()
            .ok_or_else(|| NetError::Host {
                host: name.to_owned(),
                error: format!("profile {profile}'s edge is not running"),
            })
    }

    /// The installation's front door on `name`: its profiles, as a
    /// person's client calls them.
    pub async fn front_door(
        &self,
        name: &str,
    ) -> Result<InstallationServiceClient<tonic::transport::Channel>, NetError> {
        let channel = local_channel(&self.host(name)?.front_door)
            .await
            .map_err(|error| NetError::Host {
                host: name.to_owned(),
                error: error.to_string(),
            })?;
        Ok(InstallationServiceClient::new(channel))
    }

    /// The administration of `name`'s profile on its own socket: its
    /// pairing, peers and account connection, as a person's client calls
    /// them.
    pub async fn admin(
        &self,
        name: &str,
    ) -> Result<ProfileAdminServiceClient<tonic::transport::Channel>, NetError> {
        self.admin_of(name, self.host(name)?.profile).await
    }

    /// The administration of another of `name`'s profiles.
    pub async fn admin_of(
        &self,
        name: &str,
        profile: node::ProfileId,
    ) -> Result<ProfileAdminServiceClient<tonic::transport::Channel>, NetError> {
        let host = self.host(name)?;
        let socket = node::profile_dir(&host.data_dir, profile).join(node::PROFILE_SOCKET);
        let channel = local_channel(&socket)
            .await
            .map_err(|error| NetError::Host {
                host: name.to_owned(),
                error: error.to_string(),
            })?;
        Ok(ProfileAdminServiceClient::new(channel))
    }

    pub fn agent(&self, name: &str) -> Result<&NetAgent, NetError> {
        self.agents
            .get(name)
            .ok_or_else(|| NetError::NoAgent(name.to_owned()))
    }

    pub fn agents(&self) -> impl Iterator<Item = &NetAgent> {
        self.agents.values()
    }

    /// The agent's directory on its host.
    pub fn agent_dir(&self, name: &str) -> Result<PathBuf, NetError> {
        let agent = self.agent(name)?;
        let host = self.host(&agent.host)?;
        Ok(node::profile_dir(&host.data_dir, host.profile)
            .join(node::AGENTS)
            .join(agent.id.to_string()))
    }

    /// Every line `name`'s provider has read from its agent process, over
    /// all its incarnations: what it was really sent, whatever the store
    /// made of it. Only the stdio fakes (headless Claude, Codex, ACP) log.
    /// For a host's name, what the fakes of the agents clients created on
    /// that host read, playing the host's script.
    pub fn provider_input(&self, name: &str) -> Result<Vec<String>, NetError> {
        let log = match self.agent(name) {
            Ok(_) => name.to_owned(),
            Err(_) if self.hosts.contains_key(name) => format!("{name}.host"),
            Err(error) => return Err(error),
        };
        let path = self
            .root
            .path()
            .join("scripts")
            .join(format!("{log}.{INPUT_LOG}"));
        match std::fs::read_to_string(path) {
            Ok(text) => Ok(text.lines().map(str::to_owned).collect()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(error) => Err(error.into()),
        }
    }

    /// Where the agent's journal ends now.
    pub fn journal_end(&self, name: &str) -> Result<u64, NetError> {
        Ok(journal::end(
            &self.agent_dir(name)?.join(agent_dir::JOURNAL),
        )?)
    }

    pub(crate) fn ack(&self, installed: String) -> Ack {
        Ack {
            installed,
            at_ms: self.clock.now_ms(),
        }
    }

    // --- agents ------------------------------------------------------------

    /// Spawns an agent on its host: a real `amux agent` process whose
    /// provider is the fake of its kind playing its script, or the real one
    /// when the agent or its host asks for it. Relative wait paths in the
    /// script name files in [`Net::gates`].
    pub async fn spawn(&mut self, decl: AgentDecl) -> Result<wire::Agent, NetError> {
        if self.agents.contains_key(&decl.name) {
            return Err(NetError::AgentExists(decl.name));
        }
        if decl.journal.is_some() {
            return Err(NetError::Unsupported(
                "a recorded journal on a real net, whose agents' providers write their own",
            ));
        }
        let host = self.host(&decl.host)?.clone();
        decl.check_branch()?;
        let cwd = match &decl.repository {
            Some(repository) => host
                .work
                .with_file_name(REPOSITORIES)
                .join(repository)
                .to_string_lossy()
                .into_owned(),
            None => work_dir(&host.work, decl.cwd.as_deref())?,
        };
        if let Some(branch) = &decl.branch {
            on_branch(&decl.host, Path::new(&cwd), branch)?;
        }
        // No client names a parent: only an agent that calls is one. A
        // declared child is asked of its parent's agent process, as the
        // parent's own spawn tool asks.
        if let Some(parent) = decl.parent.clone() {
            let agent = self.asked_of(&parent, decl.clone(), cwd).await?;
            self.topology.agents.push(decl);
            return Ok(agent);
        }
        let provider = self.provider_of(&decl)?;
        let script = self.write_script(&decl.name, decl.script.clone().unwrap_or_default())?;
        let id = Uuid::new_v4();
        providers::choose(&self.choices(), id, provider, decl.kind, &script)?;
        let request = wire::CreateAgentRequest {
            agent_id: id.as_bytes().to_vec(),
            name: Some(decl.name.clone()),
            cwd,
            initial_prompt: decl
                .prompt
                .as_deref()
                .map(|text| submission(b"testnet-first", text)),
            ..create_config(&decl, provider)
        };
        let person = self.person(&decl.host).await?;
        let launching = self.launching(&host, Some((decl.kind, &script, provider)))?;
        let created = person
            .host(host.host_id.as_bytes())
            .agents()
            .create(request)
            .await;
        self.launched(&host, launching);
        let agent = created?;
        self.agents.insert(
            decl.name.clone(),
            NetAgent {
                name: decl.name.clone(),
                host: host.name.clone(),
                host_id: host.host_id,
                id,
                kind: decl.kind,
                provider,
            },
        );
        self.topology.agents.push(decl);
        Ok(agent)
    }

    /// Sets the launch an in-process host starts its next agent process
    /// with, and answers its runtime for [`Net::launched`] to set the
    /// usual one back once the call that starts it returns. A process host
    /// launches as its own config says.
    fn launching(
        &self,
        host: &HostInfo,
        agent: Option<(FakeKind, &Path, Provider)>,
    ) -> Result<Option<Arc<ProfileRuntime>>, NetError> {
        if self.process(&host.name)?.is_some() {
            return Ok(None);
        }
        let runtime = self.runtime(&host.name)?;
        runtime.set_launch(self.launch(host, agent));
        Ok(Some(runtime))
    }

    fn launched(&self, host: &HostInfo, runtime: Option<Arc<ProfileRuntime>>) {
        if let Some(runtime) = runtime {
            runtime.set_launch(self.launch(host, None));
        }
    }

    /// The provider an agent runs: its own choice, else its host's; a real
    /// one needs the real tools found and the host's commands able to run
    /// them.
    fn provider_of(&mut self, decl: &AgentDecl) -> Result<Provider, NetError> {
        let host = self
            .hosts
            .get(&decl.host)
            .ok_or_else(|| NetError::NoHost(decl.host.clone()))?;
        let provider = decl.provider.unwrap_or(host.decl.provider);
        if provider == Provider::Real {
            self.ensure_real(&decl.host)?;
        }
        Ok(provider)
    }

    /// Where the agents' provider choices are recorded for the hosts'
    /// commands to read.
    fn choices(&self) -> PathBuf {
        self.root.path().join("choices")
    }

    /// The real providers, found once, and `host`'s commands rewritten to
    /// reach them if they were written without.
    fn ensure_real(&mut self, host: &str) -> Result<(), NetError> {
        if self.real.is_none() {
            let found = RealTools::find(self.binaries.dir()).map_err(|error| NetError::Host {
                host: host.to_owned(),
                error,
            })?;
            self.real = Some(found);
        }
        let has_real = self.hosts[host].dir.join("codex-home").exists();
        if !has_real {
            let commands = self.write_commands(host)?;
            self.hosts.get_mut(host).expect("the host").commands = commands;
        }
        Ok(())
    }

    /// The built-in ACP agents this machine has installed, which a real
    /// host offers beside the fake one: each runs through the ACP recording
    /// probe, so what amux wrote to it and read back is kept under the
    /// host's recordings, by agent id. An agent not on this process's PATH
    /// is left out, as a daemon leaves out one it cannot find; without the
    /// probe built, none is offered.
    fn machine_agents(&self, host: &str) -> Vec<node::agents::AgentProgram> {
        let probe = self
            .binaries
            .dir()
            .join(format!("acp-probe{}", std::env::consts::EXE_SUFFIX));
        if !probe.is_file() {
            tracing::warn!(%host, "acp-probe is not built; the real host offers no built-in ACP agents");
            return Vec::new();
        }
        let (built_ins, _) = node::agents::programs(&[]);
        built_ins
            .into_iter()
            .filter_map(|program| {
                // Looked up as a daemon looks it up: runnable, and an
                // absolute path, as the probe starts it from elsewhere.
                let real = program.find(&HashMap::new())?;
                let mut args = vec!["--".to_owned(), real.to_string_lossy().into_owned()];
                args.extend(program.args.iter().cloned());
                let capture = self.recordings.join(host).join(&program.id);
                let mut env = BTreeMap::from([(
                    "ACP_CAPTURE_DIR".to_owned(),
                    capture.to_string_lossy().into_owned(),
                )]);
                if program.id == "opencode" {
                    // OpenCode's own default runs commands and edits without
                    // asking; a net's agents ask, as its Claude does. The
                    // variable is merged over OpenCode's config files for
                    // this process only, leaving them as they are.
                    env.insert(
                        "OPENCODE_CONFIG_CONTENT".to_owned(),
                        r#"{"permission":{"bash":"ask","edit":"ask"}}"#.to_owned(),
                    );
                }
                Some(node::agents::AgentProgram {
                    command: probe.to_string_lossy().into_owned(),
                    args,
                    env,
                    ..program
                })
            })
            .collect()
    }

    fn write_commands(&self, host: &str) -> Result<Commands, NetError> {
        let own = &self.hosts[host];
        let host_script = own.decl.script.is_some().then(|| {
            self.root
                .path()
                .join("scripts")
                .join(format!("{host}.host.json"))
        });
        providers::write(&providers::Wrappers {
            host,
            dir: &own.dir,
            default: own.decl.provider,
            choices: &self.choices(),
            recordings: &self.recordings.join(host),
            real: self.real.as_ref(),
            fakes: self.binaries.dir(),
            host_script: host_script.as_deref(),
        })
        .map_err(|error| NetError::Host {
            host: host.to_owned(),
            error,
        })
    }

    /// Waits until `name` has come to rest on its host: idle or needing
    /// the person, with nothing queued, so a creation prompt's turn has
    /// run. The fleet lists agents of one standing most recently active
    /// first, so starting each once the one before has settled fixes the
    /// order they are listed in.
    pub async fn settle(&self, name: &str) -> Result<(), NetError> {
        let patience = self.patience_for(self.agent(name)?);
        self.settle_within(name, patience).await
    }

    /// [`Net::settle`] with its own deadline.
    pub async fn settle_within(&self, name: &str, patience: Duration) -> Result<(), NetError> {
        let host = self.agent(name)?.host.clone();
        let mut session = self.observe(&host, name, 0).await?;
        session
            .observe_until(
                |events| {
                    let newest = events.iter().rev().find_map(|event| match &event.of {
                        Some(wire::session_event::Of::Snapshot(snapshot)) => Some(snapshot),
                        _ => None,
                    });
                    observe::caught_up(events)
                        && newest.is_some_and(|snapshot| {
                            snapshot.queue.is_empty()
                                && matches!(
                                    snapshot.phase(),
                                    wire::Phase::Idle | wire::Phase::NeedsYou
                                )
                        })
                },
                patience,
            )
            .await?;
        Ok(())
    }

    /// Starts an exited agent's next incarnation on the same script.
    pub async fn resume(
        &mut self,
        name: &str,
        text: Option<&str>,
    ) -> Result<wire::Agent, NetError> {
        let agent = self.agent(name)?.clone();
        let host = self.host(&agent.host)?.clone();
        let script = self
            .root
            .path()
            .join("scripts")
            .join(format!("{name}.json"));
        let submission = text.map(|text| wire::PromptSubmission {
            continued: false,
            input_id: Uuid::new_v4().as_bytes().to_vec(),
            prompt: Some(PromptInput {
                text: text.to_owned(),
                attachments: Vec::new(),
            }),
        });
        let person = self.person(&agent.host).await?;
        let launching = self.launching(&host, Some((agent.kind, &script, agent.provider)))?;
        let resumed = person.agent(&agent).resume(submission, false).await;
        self.launched(&host, launching);
        Ok(resumed?)
    }

    /// Sends the agent a prompt through its own host.
    pub async fn send(&self, name: &str, text: &str) -> Result<wire::SendInputResponse, NetError> {
        let kind = self.agent(name)?.kind;
        self.input(name, prompt(kind, Uuid::new_v4().as_bytes(), text))
            .await
    }

    /// Sends the agent any input through its own host, as a person there
    /// does: an answer, a withdrawal, an interrupt.
    pub async fn input(
        &self,
        name: &str,
        input: Input,
    ) -> Result<wire::SendInputResponse, NetError> {
        let agent = self.agent(name)?;
        Ok(self
            .person(&agent.host)
            .await?
            .agent(agent)
            .send_input(input)
            .await?)
    }

    /// Settles the agent on its own host, as a person does there: it exits
    /// and can be resumed.
    pub async fn close_agent(&self, name: &str) -> Result<Ack, NetError> {
        let agent = self.agent(name)?;
        self.person(&agent.host)
            .await?
            .agent(agent)
            .set_filing(wire::Filing::Closed)
            .await?;
        Ok(self.ack(format!("{name} settled")))
    }

    /// What `name` offers now, as a person on `host` fetches it: the blob
    /// its newest snapshot there names, read through GetBlob, which goes to
    /// the agent's own host when this one holds no copy. With the hash it
    /// was fetched by.
    pub async fn catalogue(
        &self,
        host: &str,
        name: &str,
    ) -> Result<(Vec<u8>, wire::Catalogue), NetError> {
        use futures_util::StreamExt as _;
        use prost::Message as _;
        let id = self.agent(name)?.id;
        let sessions = self.person(host).await?.sessions();
        let mut subscription = sessions.subscribe(id.as_bytes(), 1).await?;
        let mut named = None;
        while let Some(event) = subscription.next().await {
            match event?.of {
                Some(wire::session_event::Of::Snapshot(snapshot)) => {
                    named = snapshot.catalogue;
                }
                Some(wire::session_event::Of::CaughtUp(_)) => break,
                _ => {}
            }
        }
        let refused =
            |message: String| NetError::Refused(Box::new(tonic::Status::not_found(message)));
        let hash = named.ok_or_else(|| refused(format!("{name} offers nothing yet at {host}")))?;
        let fetched = sessions.get_blob(id.as_bytes(), &hash).await?;
        let catalogue = wire::Catalogue::decode(fetched.as_slice())
            .map_err(|error| refused(format!("{name}'s catalogue does not decode: {error}")))?;
        Ok((hash, catalogue))
    }

    /// Deletes the agent on its own host, as a person does there. Its
    /// children follow on their own hosts by the family rule, after this
    /// returns; the net forgets only this agent.
    pub async fn delete(&mut self, name: &str) -> Result<Ack, NetError> {
        let agent = self.agent(name)?;
        self.person(&agent.host)
            .await?
            .agent(agent)
            .delete(false)
            .await?;
        self.agents.remove(name);
        Ok(self.ack(format!("{name} deleted")))
    }

    /// A person's client of `host`'s node, as the clients there are: on a
    /// host in the net's process, its services called in memory as the
    /// phone calls its own runtime; on a process host, over the profile's
    /// socket as the terminal client dials it. A call on another host's
    /// agent is carried to that host, which answers it for this person.
    pub async fn person(&self, host: &str) -> Result<client::Client, NetError> {
        match self.process(host)?.cloned() {
            Some(process) => process.client().await.map_err(|why| NetError::Process {
                host: host.to_owned(),
                why,
            }),
            None => Ok(client::Client::in_memory(
                self.entrance(host)?,
                client::Surface::Ios,
            )),
        }
    }

    /// The services `host`'s profile serves the phone in memory, behind the
    /// same router and carrier as its socket, administration included: a
    /// client built on it reaches every host `host` can, as the phone's.
    pub fn entrance(
        &self,
        host: &str,
    ) -> Result<
        tower::util::BoxCloneService<
            tonic::codegen::http::Request<tonic::body::Body>,
            tonic::codegen::http::Response<tonic::body::Body>,
            std::convert::Infallible,
        >,
        NetError,
    > {
        self.in_process(host, "this")?;
        let entry = self
            .hosts
            .get(host)
            .ok_or_else(|| NetError::NoHost(host.to_owned()))?;
        let daemon = entry
            .daemon
            .as_ref()
            .ok_or_else(|| NetError::Down(host.to_owned()))?;
        let registry = daemon.lock().unwrap().registry();
        registry
            .routes(entry.info.profile)
            .map_err(|refusal| NetError::Down(format!("{host}: {refusal}")))
    }

    /// The administration of `host`'s profile, called in process as the
    /// phone calls it.
    pub fn profile_admin(&self, host: &str) -> Result<node::ProfileAdmin, NetError> {
        self.in_process(host, "this")?;
        let entry = self
            .hosts
            .get(host)
            .ok_or_else(|| NetError::NoHost(host.to_owned()))?;
        let daemon = entry
            .daemon
            .as_ref()
            .ok_or_else(|| NetError::Down(host.to_owned()))?;
        Ok(daemon.lock().unwrap().profile_admin(entry.info.profile))
    }

    /// `name`'s own client: its tools socket, as its tool server dials it.
    /// Every call is made as that agent, and is answered by the host that
    /// owns what it acts on, which checks it against its own rows.
    pub async fn tools(&self, name: &str) -> Result<client::Client, NetError> {
        let socket = self.agent_dir(name)?.join(agent_dir::TOOLS_SOCK);
        Ok(client::Client::connect(&socket, client::Surface::Terminal).await?)
    }

    /// `from` sends `to` a message of `text` under the id `label` names, as
    /// its send tool does: on its own tools socket, addressed to the recipient's host, which takes the
    /// sender from the caller. Answers once the recipient has accepted it,
    /// resumed with it when it had exited.
    pub async fn message(
        &self,
        from: &str,
        to: &str,
        label: &str,
        text: &str,
    ) -> Result<Ack, NetError> {
        let recipient = self.agent(to)?.clone();
        self.tools(from)
            .await?
            .agent(&recipient)
            .send_message(
                message_id(label),
                None,
                wire::MessageBody {
                    text: text.to_owned(),
                    attachments: Vec::new(),
                },
            )
            .await?;
        Ok(self.ack(format!("{from}'s message to {to} accepted")))
    }

    /// `parent` spawns `decl` as its own spawn tool does: the request goes
    /// to `parent`'s agent process on its own socket, and that process
    /// makes the create, addressed to `decl.host` by its id, as the spawn
    /// tool does after resolving the name: names are never addresses. The
    /// child plays its script in that host's work directory.
    pub async fn spawn_child(
        &mut self,
        parent: &str,
        decl: AgentDecl,
    ) -> Result<wire::Agent, NetError> {
        if decl.branch.is_some() {
            return Err(NetError::Host {
                host: decl.host,
                error: format!(
                    "child {:?} names a branch; only the net's own spawns make one",
                    decl.name
                ),
            });
        }
        let host = self.host(&decl.host)?;
        let cwd = decl
            .cwd
            .clone()
            .unwrap_or_else(|| host.work.to_string_lossy().into_owned());
        self.asked_of(parent, decl, cwd).await
    }

    /// Asks `parent`'s agent process to make `decl` in `cwd`, as its spawn
    /// tool does: the process makes the create on the child's host, as
    /// itself, so the child's parent is the agent that asked.
    async fn asked_of(
        &mut self,
        parent: &str,
        decl: AgentDecl,
        cwd: String,
    ) -> Result<wire::Agent, NetError> {
        if self.agents.contains_key(&decl.name) {
            return Err(NetError::AgentExists(decl.name));
        }
        let host = self.host(&decl.host)?.clone();
        let script = self.write_script(&decl.name, decl.script.clone().unwrap_or_default())?;
        let id = Uuid::new_v4();
        let provider = self.provider_of(&decl)?;
        let request = CreateAgentRequest {
            agent_id: id.as_bytes().to_vec(),
            name: Some(decl.name.clone()),
            initial_prompt: decl
                .prompt
                .as_deref()
                .map(|text| submission(b"testnet-first", text)),
            cwd,
            ..create_config(&decl, provider)
        };
        providers::choose(&self.choices(), id, provider, decl.kind, &script)?;
        let asked = self.agent_dir(parent)?;
        let launching = self.launching(&host, Some((decl.kind, &script, provider)))?;
        let spawned = agent_dir::agent_sock::spawn(&asked, host.host_id.as_bytes(), &request).await;
        self.launched(&host, launching);
        let agent = match spawned {
            Ok(agent_dir::agent_sock::Spawned::Created(response)) => {
                response.agent.expect("a created agent is answered")
            }
            Ok(agent_dir::agent_sock::Spawned::Refused(why)) => {
                return Err(NetError::SpawnRefused(why));
            }
            Err(error) => {
                return Err(NetError::SpawnRefused(format!(
                    "{parent}'s agent process did not answer: {error:?}"
                )));
            }
        };
        self.agents.insert(
            decl.name.clone(),
            NetAgent {
                name: decl.name,
                host: host.name.clone(),
                host_id: host.host_id,
                id,
                kind: decl.kind,
                provider,
            },
        );
        Ok(agent)
    }

    /// The next process to start on `name`'s host, whoever starts it,
    /// plays `script` as `name`: for a resume the host makes on its own,
    /// such as a parent's message to its exited child.
    pub fn next_start(&self, name: &str, script: Script) -> Result<Ack, NetError> {
        let agent = self.agent(name)?.clone();
        let host = self.host(&agent.host)?.clone();
        let path = self.write_script(name, script)?;
        self.runtime(&agent.host)?
            .set_launch(self.launch(&host, Some((agent.kind, &path, agent.provider))));
        Ok(self.ack(format!("{name}'s next start plays its new script")))
    }

    /// Stops `name`'s process where it stands, as a machine too busy to
    /// schedule it would: it keeps its lock and its connection and answers
    /// nothing until thawed. Only the agent process stops; its provider
    /// runs on (SIGSTOP on Unix, `NtSuspendProcess` on Windows).
    pub fn freeze(&self, name: &str) -> Result<Ack, NetError> {
        let dir = self.agent_dir(name)?;
        let process = self.agent_process(name)?;
        process
            .suspend()
            .map_err(|error| self.process_error(name, &error.to_string()))?;
        Self::frozen().push((dir, process));
        Ok(self.ack(format!("{name} frozen")))
    }

    /// Lets a frozen process run again.
    pub fn thaw(&self, name: &str) -> Result<Ack, NetError> {
        let dir = self.agent_dir(name)?;
        let held = {
            let mut frozen = Self::frozen();
            let at = frozen.iter().position(|(frozen, _)| *frozen == dir);
            at.map(|at| frozen.swap_remove(at).1)
        };
        // One this net did not freeze is found as freeze finds one.
        let process = match held {
            Some(process) => process,
            None => self.agent_process(name)?,
        };
        process
            .resume()
            .map_err(|error| self.process_error(name, &error.to_string()))?;
        Ok(self.ack(format!("{name} thawed")))
    }

    /// `name`'s agent process, pinned: the one serving its directory's
    /// `private/agent.sock`.
    pub fn agent_process(&self, name: &str) -> Result<os::process::ProcessRef, NetError> {
        Self::agent_process_in(&self.agent_dir(name)?)
            .map_err(|error| self.process_error(name, &error.to_string()))
    }

    fn process_error(&self, name: &str, why: &str) -> NetError {
        match self.agent(name) {
            Ok(agent) => NetError::Host {
                host: agent.host.clone(),
                error: format!("no process of {name} to reach: {why}"),
            },
            Err(error) => error,
        }
    }

    /// The agent process of the agent directory `dir`, pinned: the process
    /// serving its `private/agent.sock`, as the operating system names that
    /// socket's server. The dial is one its tool server could make, closed
    /// before it asks anything, which the agent shrugs off.
    pub fn agent_process_in(dir: &Path) -> std::io::Result<os::process::ProcessRef> {
        let socket = agent_dir::agent_sock::path(dir);
        // Callers are synchronous and may hold a runtime's only thread, so the
        // dial runs on a thread and a runtime of its own.
        let pid = std::thread::scope(|scope| {
            scope
                .spawn(|| -> std::io::Result<Option<u32>> {
                    tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()?
                        .block_on(async {
                            let (stream, pid) =
                                agent_dir::local_socket::connect_to_process(&socket).await?;
                            stream.close();
                            Ok(pid)
                        })
                })
                .join()
                .unwrap_or_else(|_| Err(std::io::Error::other("the dial panicked")))
        })?
        .ok_or_else(|| std::io::Error::other("its socket does not say who serves it"))?;
        os::process::ProcessRef::open(pid)
    }

    /// The agent processes [`Net::freeze`] stopped and [`Net::thaw`] has not
    /// let go, by agent directory: a thaw then needs no dial, which on Windows
    /// a suspended process's pipe might not have an instance ready for.
    fn frozen() -> std::sync::MutexGuard<'static, Vec<(PathBuf, os::process::ProcessRef)>> {
        static FROZEN: std::sync::Mutex<Vec<(PathBuf, os::process::ProcessRef)>> =
            std::sync::Mutex::new(Vec::new());
        FROZEN.lock().unwrap_or_else(|poison| poison.into_inner())
    }

    fn write_script(&self, name: &str, mut script: Script) -> Result<PathBuf, NetError> {
        // A relative gate is one of this net's, at any depth: a subagent's
        // steps wait on gates as the turn's own do.
        fn resolve(gates: &Path, steps: &mut [Step]) {
            let gate = |path: &mut PathBuf| {
                if path.is_relative() {
                    *path = gates.join(&*path);
                }
            };
            for step in steps {
                match step {
                    Step::WaitFor { path } => gate(path),
                    Step::Tool(tool) => {
                        if let Some(path) = tool.wait_for.as_mut() {
                            gate(path);
                        }
                    }
                    Step::Subagents { agents } => {
                        for agent in agents {
                            resolve(gates, &mut agent.steps);
                        }
                    }
                    _ => {}
                }
            }
        }
        resolve(&self.gates(), &mut script.steps);
        // An ACP agent signed out until a file exists signs in when a test
        // opens that gate, as a person signing in meanwhile would.
        if let Some(path) = script.acp.signed_in_at.as_mut()
            && path.is_relative()
        {
            *path = self.gates().join(&*path);
        }
        let path = self
            .root
            .path()
            .join("scripts")
            .join(format!("{name}.json"));
        let text = serde_json::to_string_pretty(&script).map_err(std::io::Error::other)?;
        std::fs::write(&path, text)?;
        Ok(path)
    }

    /// What a host's agents start with. With an agent, its provider: the
    /// fake of its kind playing its script, or the real one. Without, the
    /// host's defaults: the host's declared script or nothing on a fake
    /// host, the real providers on a real one.
    fn launch(&self, host: &HostInfo, agent: Option<(FakeKind, &Path, Provider)>) -> Launch {
        let own = &self.hosts[&host.name];
        let mut launch = Launch {
            install_path: self.binaries.amux(),
            claude_command: self
                .binaries
                .fake(FakeKind::ClaudeSdk)
                .to_string_lossy()
                .into_owned(),
            codex_command: self
                .binaries
                .fake(FakeKind::Codex)
                .to_string_lossy()
                .into_owned(),
            // Untimed, daemon and agent cores alike: a loaded debug-build
            // run stretches ordinary steps past any budget, and a dump for
            // that overrun would land in `reports/` while a test reads it.
            step_budget: daemon_core::StepBudget::UNLIMITED,
            agent_step_budget_micros: daemon_core::StepBudget::UNLIMITED.micros,
            ..Launch::default()
        };
        let provider = agent.map_or(own.decl.provider, |(_, _, provider)| provider);
        if provider == Provider::Real {
            // The host's own commands run the real provider through its
            // probe: a client's create or an agent's spawn tool carries no
            // arguments of the net's, and terminal Claude's version check
            // runs the command bare, so the command is the one place every
            // start passes.
            launch.claude_command = own.commands.claude.to_string_lossy().into_owned();
            launch.codex_command = own.commands.codex.to_string_lossy().into_owned();
        } else {
            launch.provider_env.insert(
                "CLAUDE_CONFIG_DIR".to_owned(),
                own.dir.join("claude").to_string_lossy().into_owned(),
            );
            let host_script = own.decl.script.is_some().then(|| {
                self.root
                    .path()
                    .join("scripts")
                    .join(format!("{}.host.json", host.name))
            });
            let fake = agent.map(|(kind, script, _)| (kind, script)).or(host_script
                .as_deref()
                .map(|script| (FakeKind::ClaudeSdk, script)));
            if let Some((kind, script)) = fake {
                if kind == FakeKind::ClaudePty {
                    launch.claude_command = self.binaries.fake(kind).to_string_lossy().into_owned();
                }
                launch
                    .provider_env
                    .insert(SCRIPT_ENV.to_owned(), script.to_string_lossy().into_owned());
                launch.provider_env.insert(
                    INPUT_LOG_ENV.to_owned(),
                    script
                        .with_extension(INPUT_LOG)
                        .to_string_lossy()
                        .into_owned(),
                );
            }
        }
        // The host's agent programs are the fake one and those its config
        // adds, read from the file as a daemon reads a person's: a net
        // runs the built-in agents, which are whatever this machine has
        // installed, only on a host declared real.
        launch.agents = vec![node::agents::AgentProgram {
            id: providers::FAKE_ACP_AGENT.to_owned(),
            name: "Fake ACP Agent".to_owned(),
            command: own.commands.acp.to_string_lossy().into_owned(),
            args: vec!["acp".to_owned()],
            env: BTreeMap::new(),
            built_in: false,
        }];
        if let Ok(config) = settings::InstallationConfig::from_file(&own.info.config) {
            let read = config.agents.read();
            let declared: BTreeSet<String> =
                read.entries.iter().map(|entry| entry.id.clone()).collect();
            let (added, warnings) = node::agents::configured(&config);
            for warning in warnings {
                tracing::warn!(host = %host.name, "{warning}");
            }
            launch.agents.extend(
                added
                    .into_iter()
                    .filter(|program| offered_from_config(program, &declared)),
            );
        }
        if own.decl.provider == Provider::Real {
            // A real host's `acp` command has no real agent behind it, so
            // it offers the machine's own in the fake one's place.
            launch
                .agents
                .retain(|program| program.id != providers::FAKE_ACP_AGENT);
            // An id the topology configures stays as configured.
            let machine: Vec<_> = self
                .machine_agents(&host.name)
                .into_iter()
                .filter(|program| {
                    !launch
                        .agents
                        .iter()
                        .any(|configured| configured.id == program.id)
                })
                .collect();
            launch.agents.extend(machine);
        }
        launch.agent.grace_secs = own.decl.agent_grace_secs.unwrap_or(AGENT_GRACE_SECS);
        launch.agent.drain_secs = 5;
        if let Some(mib) = self.facts_ring_mib {
            launch.agent.facts_ring_mib = mib;
        }
        launch.core.stop_deadline_ms = 15_000;
        launch.repositories = own
            .decl
            .repositories
            .iter()
            .map(|repository| own.dir.join(REPOSITORIES).join(repository))
            .collect();
        if let Some(k) = own.decl.tail_rows {
            launch.core.tail_rows = k;
        }
        launch.experiments = own.decl.enabled_experiments();
        if let Some(hook) = &self.launch_hook {
            hook(&host.name, &mut launch);
        }
        launch
    }

    // --- hosts -------------------------------------------------------------

    fn create_host(&mut self, decl: &HostDecl) -> Result<(), NetError> {
        // A daemon in its own process keeps the machine's time, which a
        // driven clock cannot advance.
        if decl.runs_as_process() && self.driven.is_some() {
            return Err(NetError::Process {
                host: decl.name.clone(),
                why: "a process host keeps wall time: start the net with ClockMode::Wall"
                    .to_owned(),
            });
        }
        if decl.supervised && self.feed.is_none() {
            self.feed = Some(Feed::start(self.root.path().join("releases"))?);
        }
        // A host gets a directory nothing has used: a removed host's stays
        // behind with its profile, which a daemon would serve again as the
        // new host's, and names that differ only in case share a directory
        // on a case-insensitive filesystem.
        let mut dir = self.root.path().join(&decl.name);
        let mut n = 1;
        while dir.exists() {
            dir = self.root.path().join(format!("{}-{n}", decl.name));
            n += 1;
        }
        let data_dir = dir.join(DATA);
        let work = dir.join("work");
        std::fs::create_dir_all(&work)?;
        std::fs::create_dir_all(dir.join(HOME))?;
        for repository in &decl.repositories {
            let path = dir.join(REPOSITORIES).join(repository);
            std::fs::create_dir_all(&path)?;
            let git = |args: &[&str]| git(&decl.name, &path, args);
            git(&["init", "--quiet"])?;
            let mut files = false;
            for (file, text) in &decl.files {
                if decl.repository_of(file) != Some(repository.as_str()) {
                    continue;
                }
                let target = dir.join(REPOSITORIES).join(file);
                if let Some(parent) = target.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::write(&target, text)?;
                files = true;
            }
            if files {
                git(&["add", "--all"])?;
                git(&[
                    "commit",
                    "--quiet",
                    "--message",
                    "The files the topology declares",
                ])?;
            }
        }
        let profile = node::create_profile(&data_dir)?;
        let host_id = profile;
        let front_door = data_dir.join("amux.sock");
        let config = dir.join("config.toml");
        std::fs::write(&config, self.installation_toml(decl, &dir, &data_dir)?)?;
        if let Some(script) = &decl.script {
            self.write_script(&format!("{}.host", decl.name), script.clone())?;
        }
        for (id, agent) in &decl.agents {
            let mut script = agent.script.clone();
            // Signed in once a test opens that gate, as a person signing in
            // meanwhile would.
            if let Some(path) = script.acp.signed_in_at.as_mut()
                && path.is_relative()
            {
                *path = self.gates().join(&*path);
            }
            self.write_script(&configured_script(&decl.name, id), script)?;
        }
        let process = decl.runs_as_process().then(|| ProcessHost {
            amux: if decl.supervised {
                dir.join("install").join(os::paths::exe_name("amux"))
            } else {
                self.binaries.amux()
            },
            config: config.clone(),
            data_dir: data_dir.clone(),
            front_door: front_door.clone(),
            bin: dir.join("bin"),
            bonjour: decl.bonjour,
            relay_ca: self.root.path().join(RELAY_CA),
        });
        self.lan.learn(&decl.name, host_id);
        self.hosts.insert(
            decl.name.clone(),
            Host {
                decl: decl.clone(),
                info: HostInfo {
                    name: decl.name.clone(),
                    host_id,
                    profile,
                    data_dir,
                    front_door,
                    config,
                    work,
                    dir: dir.clone(),
                    process: decl.runs_as_process(),
                },
                dir,
                daemon: None,
                runtime: Weak::new(),
                boot: 1,
                checkpoint: None,
                lan_handed: false,
                router: None,
                attached: None,
                others: Arc::default(),
                process,
                running: false,
                ended_runs_logged: 0,
                commands: Commands {
                    claude: PathBuf::new(),
                    codex: PathBuf::new(),
                    acp: PathBuf::new(),
                },
            },
        );
        let made = (|| {
            let host = &self.hosts[&decl.name];
            let amux = host
                .process
                .as_ref()
                .map_or_else(|| self.binaries.amux(), |process| process.amux.clone());
            crate::ssh::write_login(&host.dir, &amux, &host.info.config)?;
            if decl.provider == Provider::Real {
                self.ensure_real(&decl.name)?;
            } else {
                let commands = self.write_commands(&decl.name)?;
                self.hosts.get_mut(&decl.name).expect("the host").commands = commands;
            }
            if decl.supervised {
                self.install_supervised(&decl.name)?;
            }
            Ok::<(), NetError>(())
        })();
        if let Err(error) = made {
            self.hosts.remove(&decl.name);
            self.lan.forget(&decl.name);
            return Err(error);
        }
        self.topology.hosts.push(decl.clone());
        Ok(())
    }

    /// The host's installation config: what the terminal client and the
    /// CLI read on any host, and what a process host's daemon runs by.
    fn installation_toml(
        &self,
        decl: &HostDecl,
        dir: &Path,
        data_dir: &Path,
    ) -> Result<String, NetError> {
        let quoted = |path: &Path| format!("{:?}", path.display().to_string());
        // Only a supervised process host runs under a supervisor; a client
        // of an in-process host must never start one.
        let supervised = decl.runs_as_process() && decl.supervised;
        let mut text = format!(
            "root = {}\nhost_name = {:?}\nsupervisor = {supervised}\n\
             updates = \"manual\"\nkeep_awake = false\ntelemetry = false\n",
            quoted(data_dir),
            decl.name,
        );
        if decl.runs_as_process() {
            text.push_str(&format!("releases_url = {:?}\n", self.feed_url()));
            if !decl.repositories.is_empty() {
                let repositories: Vec<String> = decl
                    .repositories
                    .iter()
                    .map(|repository| quoted(&dir.join(REPOSITORIES).join(repository)))
                    .collect();
                text.push_str(&format!("repositories = [{}]\n", repositories.join(", ")));
            }
            let scope = decl
                .scope
                .clone()
                .unwrap_or_else(|| self.topology.scope.clone());
            let grace = decl.agent_grace_secs.unwrap_or(AGENT_GRACE_SECS);
            text.push_str(&format!(
                "[discovery]\nscope = {scope:?}\n\
                 [agent]\ngrace_secs = {grace}\ndrain_secs = 5\n"
            ));
            if let Some(mib) = self.facts_ring_mib {
                text.push_str(&format!("facts_ring_mib = {mib}\n"));
            }
        }
        // Each agent the host's config adds runs the host's own `acp`
        // command, the fake ACP agent, on the script written for it.
        for (id, agent) in &decl.agents {
            let script = self
                .root
                .path()
                .join("scripts")
                .join(format!("{}.json", configured_script(&decl.name, id)));
            text.push_str(&format!(
                "[agents.{id}]\ncommand = {}\nargs = [\"acp\"]\nenv = {{ {} = {} }}\n",
                quoted(&provider_fakes::dispatch::program(&dir.join("bin"), "acp")),
                providers::AGENT_SCRIPT_ENV,
                quoted(&script),
            ));
            if let Some(name) = &agent.name {
                text.push_str(&format!("name = {name:?}\n"));
            }
        }
        if decl.provider == Provider::Real {
            // A person's own defaults for a new agent, so one made from the
            // terminal client starts on the small models; any client may
            // still choose another.
            text.push_str(&format!(
                "[new_agent.claude]\nmodel = \"{SMALL_CLAUDE}\"\neffort = \"medium\"\n\
                 [new_agent.codex]\nmodel = \"{SMALL_CODEX}\"\neffort = \"medium\"\n",
            ));
        }
        if !decl.experiments.is_empty() {
            // Read by a process host's daemon at start, and by an
            // in-process one as the config it runs, which matches its
            // launch, so it reports nothing waiting on a restart.
            text.push_str(&format!(
                "[experiments]\nenabled = {:?}\n",
                decl.experiments
            ));
        }
        Ok(text)
    }

    async fn start_host(&mut self, name: &str) -> Result<(), NetError> {
        if let Some(relay) = &self.relay
            && !self.udp.contains_key(name)
        {
            let gate = relay.gate().await?;
            gate.set_faults(self.relay_faults.then(self.lan.faults(name)));
            self.udp.insert(name.to_owned(), gate);
        }
        let host = self
            .hosts
            .get(name)
            .ok_or_else(|| NetError::NoHost(name.to_owned()))?;
        if host.daemon.is_some() || host.running {
            return Err(NetError::Running(name.to_owned()));
        }
        if let Some(process) = host.process.clone() {
            process.start().await.map_err(|error| NetError::Start {
                host: name.to_owned(),
                error,
            })?;
            self.hosts.get_mut(name).expect("the host").running = true;
            self.advertise_process(name);
            return Ok(());
        }
        self.wait_lan_port(name).await?;
        let host = &self.hosts[name];
        let decl = &host.decl;
        let mut edge = EdgeOptions {
            host_name: decl.name.clone(),
            kinds: node::local_kinds(),
            lan: decl.lan.then(|| LanOptions {
                bind: SocketAddr::new(loopback(decl), 0),
                socket: None,
            }),
            discovery: if decl.bonjour && !self.gated_lan {
                Some(Arc::new(|| {
                    Ok(Arc::new(crate::bonjour::SystemBonjour::new())
                        as Arc<dyn node::discovery::Discovery>)
                }))
            } else if decl.bonjour {
                // A client outside the net finds the host at its front
                // gate, so the net can degrade the client's network.
                let (lan, me, on) = (self.lan.clone(), decl.name.clone(), self.client_ip);
                Some(Arc::new(move || {
                    Ok(Arc::new(FrontAdvert::new(
                        Arc::new(crate::bonjour::SystemBonjour::new()),
                        &me,
                        lan.clone(),
                        on,
                    ))
                        as Arc<dyn node::discovery::Discovery>)
                }))
            } else if !self.gated_lan {
                decl.discovery.then(|| scripted_discovery(&self.bus))
            } else {
                decl.discovery.then(|| {
                    // Each host finds its peers at the gates the net keeps
                    // for each pair, so any pair can be cut.
                    let (lan, me, bus) = (self.lan.clone(), decl.name.clone(), self.bus.clone());
                    let factory: node::DiscoveryFactory = Arc::new(move || {
                        let inner = scripted_discovery(&bus)()?;
                        Ok(Arc::new(Gated::new(inner, &me, lan.clone()))
                            as Arc<dyn node::discovery::Discovery>)
                    });
                    factory
                })
            },
            discovery_scope: decl
                .scope
                .clone()
                .unwrap_or_else(|| self.topology.scope.clone()),
            dial: decl.lan,
            link_socket: true,
            substrate: None,
            cloud: node::CloudOptions::default(),
            // An in-process host is reached on loopback alone, which it
            // never lists, and has no interfaces of its own to list after
            // a network change either.
            interfaces: Some(Vec::new()),
            liveness: Default::default(),
            sign_in_client: node::CLI_CLIENT_ID.to_owned(),
        };
        if let Some(relay) = &self.relay {
            edge.cloud = relay.cloud_options(&self.udp[name]);
            // The relay tells a host the address it sees its packets come
            // from, which a peer punches to: behind a router that must be
            // the router's public port, not the gate's own socket.
            if host.decl.router.is_some()
                && let Some(quic) = &mut edge.cloud.relay_quic
            {
                quic.addr = relay.quic();
            }
        }
        if let Some(hook) = &self.edge_hook {
            hook(name, &mut edge);
        }
        // A host behind a router starts behind it, as a real one does. Put
        // there once it ran, its first packets would leave from a socket of
        // its own, and a handshake begun on that one is answered where the
        // host no longer listens: its dial to the relay then waits out its
        // timeout and the pause before the next.
        let behind = match host.decl.router {
            Some(kind) => {
                let router = match &host.router {
                    Some(router) if router.kind() == kind => router.clone(),
                    _ => Router::new(kind, ROUTER_IDLE)?,
                };
                let attached = crate::router::Attached::new(router.clone());
                // The host's own profile is the socket its router stands in
                // front of. Any other profile its installation serves binds
                // a socket of its own, which a router gives mappings of its
                // own: handed the host's socket, it would take the packets
                // meant for the host.
                let (own, first, others) =
                    (host.info.host_id, attached.clone(), host.others.clone());
                edge.substrate = Some(Arc::new(move |profile| {
                    if profile == own {
                        return Ok(first.clone());
                    }
                    let mut others = others.lock().unwrap_or_else(|poison| poison.into_inner());
                    let router = match others.get(&profile) {
                        Some(earlier) if earlier.router.kind() == kind => earlier.router.clone(),
                        _ => Router::new(kind, ROUTER_IDLE)?,
                    };
                    let attached = crate::router::Attached::new(router.clone());
                    let behind = Behind {
                        router,
                        attached: attached.clone(),
                    };
                    if let Some(earlier) = others.insert(profile, behind) {
                        earlier.attached.cut();
                    }
                    Ok(attached)
                }));
                Some((router, attached))
            }
            None => None,
        };
        let handed = edge.lan.as_ref().is_some_and(|lan| lan.socket.is_some());
        let options = node::StartOptions {
            // The host's config file, as on a real install: what a journey
            // lays over it is what the daemon serves its clients. Repository
            // suggestions read the host's own home, never the home of
            // whoever runs the net.
            settings: node::SettingsOptions {
                file: Some(host.info.config.clone()),
                initial: settings::InstallationConfig::from_file(&host.info.config).map_err(
                    |error| NetError::Host {
                        host: name.to_owned(),
                        error: format!("its config: {error}"),
                    },
                )?,
                login: None,
                home: Some(host.dir.join(HOME)),
            },
            data_dir: host.info.data_dir.clone(),
            boot_id: Some(format!("boot-{}", host.boot)),
            launch: self.launch(&host.info, None),
            clock: self.clock.clone(),
            push: Arc::new(node::NoopSender),
            daemon_log: None,
            supervisor_log: None,
            front_door: Some(host.info.front_door.clone()),
            edge,
            analytics: self.analytics.clone().unwrap_or(node::Telemetry::Off),
            auto_reports: if self.auto_reports {
                node::AutoReports::new(Arc::new(|| true))
            } else {
                node::AutoReports::off()
            },
        };
        let daemon = node::start(options, None)
            .await
            .map_err(|error| NetError::Start {
                host: name.to_owned(),
                error: error.to_string(),
            })?;
        let runtime = daemon
            .profile(self.hosts[name].info.profile)
            .ok_or_else(|| NetError::Start {
                host: name.to_owned(),
                error: "the daemon does not host the profile".to_owned(),
            })?;
        let host = self.hosts.get_mut(name).expect("the host");
        host.runtime = Arc::downgrade(&runtime);
        host.daemon = Some(std::sync::Mutex::new(daemon));
        host.lan_handed = handed;
        if let Some((router, attached)) = behind {
            if let Some(earlier) = host.attached.replace(attached) {
                earlier.cut();
            }
            host.router = Some(router);
        }
        Ok(())
    }

    /// Makes `a` trust `b` as pairing would, without linking them: they
    /// meet over whatever route they find.
    pub async fn trust(&mut self, a: &str, b: &str) -> Result<Ack, NetError> {
        self.in_process(a, "trusting without pairing")?;
        self.in_process(b, "trusting without pairing")?;
        let far = self.edge(b)?;
        self.edge(a)?
            .trust(&far)
            .await
            .map_err(|error| NetError::Host {
                host: a.to_owned(),
                error: error.message().to_owned(),
            })?;
        Ok(self.ack(format!("{a} trusts {b}")))
    }

    /// Signs the host's profile in to `account` on the net's relay, through
    /// the front door as a person's login does, adopting the agents and
    /// peers it holds, and returns once its relay link is up.
    pub async fn sign_in(&self, host: &str, account: &str) -> Result<Ack, NetError> {
        let relay = self.relay()?;
        let profile = self.host(host)?.profile;
        self.front_door(host)
            .await?
            .bind_profile(wire::BindProfileRequest {
                profile_id: Some(profile.as_bytes().to_vec()),
                cloud_url: relay.url().to_owned(),
                staged_refresh_token: Relay::login(account),
                // The person confirms adopting whatever the profile holds.
                adopt_non_pristine: true,
                ..wire::BindProfileRequest::default()
            })
            .await
            .map_err(|status| NetError::Refused(Box::new(status)))?;
        if self.process(host)?.is_some() {
            let what = format!("{host}'s relay link");
            observe::until(&what, || async {
                let profiles = self
                    .front_door(host)
                    .await
                    .map_err(|error| error.to_string())?
                    .list_profiles(wire::ListProfilesRequest {})
                    .await
                    .map_err(|status| status.message().to_owned())?
                    .into_inner()
                    .profiles;
                let cloud = profiles.first().map(|info| &info.cloud);
                profiles
                    .first()
                    .and_then(wire::Profile::relay_connected)
                    .map(|_| ())
                    .ok_or_else(|| format!("cloud {cloud:?}"))
            })
            .await?;
            return Ok(self.ack(format!("{host} signed in to {account}")));
        }
        let edge = self.edge(host)?;
        observe::until(&format!("{host}'s relay link"), || {
            let relay = edge.relay();
            async move {
                matches!(relay, Some(node::Relay::Connected { .. }))
                    .then_some(())
                    .ok_or_else(|| format!("relay {relay:?}"))
            }
        })
        .await?;
        Ok(self.ack(format!("{host} signed in to {account}")))
    }

    // --- setting up ----------------------------------------------------------

    /// As a host set up long ago: setting up dismissed, so a client opens
    /// on home. Its default profile, or the one labelled `profile`.
    pub async fn set_up(&self, host: &str, profile: Option<&str>) -> Result<Ack, NetError> {
        use wire::answer_onboarding_request::Answer;
        let mut door = self.front_door(host).await?;
        let profile_id = match profile {
            None => Vec::new(),
            Some(label) => door
                .list_profiles(wire::ListProfilesRequest {})
                .await
                .map_err(|status| NetError::Refused(Box::new(status)))?
                .into_inner()
                .profiles
                .into_iter()
                .find(|profile| profile.label == label)
                .map(|profile| profile.id)
                .ok_or_else(|| NetError::Host {
                    host: host.to_owned(),
                    error: format!("no profile labelled {label:?}"),
                })?,
        };
        door.answer_onboarding(wire::AnswerOnboardingRequest {
            profile_id,
            answer: Some(Answer::Dismiss(wire::Empty {})),
        })
        .await
        .map_err(|status| NetError::Refused(Box::new(status)))?;
        Ok(self.ack(format!("{host} is set up")))
    }

    /// Approves the browser sign-in showing `code` as `account`, as the
    /// person who opened the approval page and signed in does.
    pub fn approve_sign_in(&self, code: &str, account: &str) -> Result<Ack, NetError> {
        let relay = self.relay()?;
        if !relay.device_codes().iter().any(|started| started == code) {
            return Err(NetError::Host {
                host: "relay".to_owned(),
                error: format!(
                    "no sign-in shows {code}; started: {:?}",
                    relay.device_codes()
                ),
            });
        }
        if relay.user(account).is_none() {
            return Err(TopologyError::UnknownAccount {
                host: "relay".to_owned(),
                account: account.to_owned(),
            }
            .into());
        }
        relay.approve_device(code, account);
        Ok(self.ack(format!("{code} approved as {account}")))
    }

    /// Answers the account a paired host offered `host`'s profile, once
    /// one is offered: what the offer named, and the profile after.
    pub async fn answer_offer(
        &self,
        host: &str,
        accept: bool,
    ) -> Result<(wire::SignInOffer, wire::Profile), NetError> {
        let refused = |status: tonic::Status| NetError::Refused(Box::new(status));
        let mut admin = self.admin(host).await?;
        let mut offers = admin
            .subscribe_sign_in_offers(wire::SubscribeSignInOffersRequest {})
            .await
            .map_err(refused)?
            .into_inner();
        let offer = tokio::time::timeout(PATIENCE, async {
            loop {
                match offers.message().await {
                    Ok(Some(said)) => {
                        if let Some(offer) = said.offers.into_iter().next() {
                            return Ok(offer);
                        }
                    }
                    Ok(None) => return Err("the offers stream ended".to_owned()),
                    Err(status) => return Err(status.message().to_owned()),
                }
            }
        })
        .await
        .map_err(|_| NetError::Host {
            host: host.to_owned(),
            error: "no paired host offered an account".to_owned(),
        })?
        .map_err(|error| NetError::Host {
            host: host.to_owned(),
            error,
        })?;
        let profile = admin
            .answer_sign_in_offer(wire::AnswerSignInOfferRequest {
                host_id: offer.host_id.clone(),
                accept,
            })
            .await
            .map_err(refused)?
            .into_inner()
            .profile
            .expect("an answered offer names the profile");
        Ok((offer, profile))
    }

    /// The person on `host` offers its account to the device it trusts as
    /// `to`, as the "Also sign in" choice does after pairing: the device is
    /// a host of the net, or one outside it by the name it paired with;
    /// with none, the one device outside the net `host` trusts. Answers the
    /// device as `host` trusts it.
    pub async fn offer_sign_in(
        &self,
        host: &str,
        to: Option<&str>,
    ) -> Result<wire::Peer, NetError> {
        let refused = |status: tonic::Status| NetError::Refused(Box::new(status));
        let in_net = |id: &[u8]| {
            self.hosts
                .values()
                .any(|net| net.info.host_id.as_bytes() == id)
        };
        let wanted = to.and_then(|to| self.host(to).ok().map(|net| net.host_id));
        let mut admin = self.admin(host).await?;
        let peers = admin
            .list_peers(wire::ListPeersRequest {})
            .await
            .map_err(refused)?
            .into_inner()
            .peers;
        let mut matching = peers.into_iter().filter(|peer| match (to, &wanted) {
            (_, Some(id)) => peer.host_id == id.as_bytes(),
            (Some(to), None) => peer.name == to,
            (None, None) => !in_net(&peer.host_id),
        });
        let peer = match (matching.next(), matching.next()) {
            (Some(peer), None) => peer,
            (found, _) => {
                return Err(NetError::Host {
                    host: host.to_owned(),
                    error: match found {
                        Some(_) => format!("{host} trusts more than one device outside the net"),
                        None => format!("{host} trusts no device {to:?}"),
                    },
                });
            }
        };
        admin
            .offer_sign_in(wire::OfferSignInRequest {
                host_id: peer.host_id.clone(),
            })
            .await
            .map_err(refused)?;
        Ok(peer)
    }

    /// A person on `from` starts an agent named `name` on `host`, as a
    /// client there does: the host's name resolved among those `from`
    /// knows, and the create addressed to it, which `from` carries there.
    pub async fn create_from(
        &self,
        from: &str,
        host: &str,
        name: &str,
    ) -> Result<wire::Agent, NetError> {
        let work = self.host(host)?.work.to_string_lossy().into_owned();
        let person = self.person(from).await?;
        let at = person.inventory().resolve_host(host).await?;
        Ok(person
            .host(at.host_id())
            .agents()
            .create(wire::CreateAgentRequest {
                agent_id: Uuid::new_v4().as_bytes().to_vec(),
                name: Some(name.to_owned()),
                cwd: work,
                provider: "claude".into(),
                kind: wire::Kind::ClaudeSdk as i32,
                ..wire::CreateAgentRequest::default()
            })
            .await?)
    }

    /// The host's setting up as its daemon keeps it, and its settings.
    pub async fn onboarding(
        &self,
        host: &str,
    ) -> Result<(wire::Onboarding, wire::Settings), NetError> {
        let refused = |status: tonic::Status| NetError::Refused(Box::new(status));
        let mut door = self.front_door(host).await?;
        let onboarding = door
            .subscribe_onboarding(wire::SubscribeOnboardingRequest::default())
            .await
            .map_err(refused)?
            .into_inner()
            .message()
            .await
            .map_err(refused)?
            .and_then(|response| response.onboarding)
            .ok_or_else(|| NetError::Host {
                host: host.to_owned(),
                error: "the onboarding stream ended".to_owned(),
            })?;
        let settings = door
            .get_settings(wire::GetSettingsRequest {})
            .await
            .map_err(refused)?
            .into_inner()
            .settings
            .expect("settings are answered");
        Ok((onboarding, settings))
    }

    /// Changes what `account` has bought, and has each host signed in to
    /// it learn that at once, as the host where a purchase or a
    /// cancellation happened does: an in-process host asks for its
    /// entitlement over its relay link. A process host's daemon offers no
    /// socket that asks it to, so its profile is signed out and in again,
    /// which forgets the relay token it keeps between launches and dials
    /// the relay afresh for a credential of the new tier; its relay link
    /// drops for that moment.
    pub async fn set_tier(&mut self, account: &str, tier: TierDecl) -> Result<Ack, NetError> {
        self.relay()?.set_tier(account, tier.into());
        if let Some(declared) = self.topology.relay.as_mut() {
            for known in declared
                .accounts
                .iter_mut()
                .filter(|known| known.name == account)
            {
                known.tier = tier;
            }
        }
        let up: Vec<String> = self
            .hosts
            .keys()
            .filter(|name| self.is_up(name))
            .cloned()
            .collect();
        let wanted = match tier {
            TierDecl::Pro => wire::Tier::Pro,
            TierDecl::Free => wire::Tier::Free,
        };
        let mut told = Vec::new();
        for host in up {
            let profile = self.host(&host)?.profile;
            let info = self
                .front_door(&host)
                .await?
                .list_profiles(wire::ListProfilesRequest {})
                .await
                .map_err(|status| NetError::Refused(Box::new(status)))?
                .into_inner()
                .profiles
                .into_iter()
                .find(|info| info.id == profile.as_bytes());
            // Only a host whose relay link is up has anything to learn now;
            // any other learns the tier when its link comes up.
            if !info.is_some_and(|info| {
                info.account_name == account && info.relay_connected().is_some()
            }) {
                continue;
            }
            if self.process(&host)?.is_none() {
                self.edge(&host)?
                    .refresh_entitlement()
                    .await
                    .map_err(|error| NetError::Host {
                        host: host.clone(),
                        error,
                    })?;
            } else {
                self.admin(&host)
                    .await?
                    .sign_out(wire::SignOutRequest {})
                    .await
                    .map_err(|status| NetError::Refused(Box::new(status)))?;
                self.sign_in(&host, account).await?;
            }
            let what = format!("{host}'s relay link on {tier:?}");
            observe::until(&what, || async {
                let info = self
                    .front_door(&host)
                    .await
                    .map_err(|error| error.to_string())?
                    .list_profiles(wire::ListProfilesRequest {})
                    .await
                    .map_err(|status| status.message().to_owned())?
                    .into_inner()
                    .profiles
                    .into_iter()
                    .find(|info| info.id == profile.as_bytes());
                let seen = info.as_ref().map(|info| &info.cloud);
                (info
                    .as_ref()
                    .and_then(wire::Profile::relay_connected)
                    .map(wire::RelayConnected::tier)
                    == Some(wanted))
                .then_some(())
                .ok_or_else(|| format!("cloud {seen:?}"))
            })
            .await?;
            told.push(host);
        }
        Ok(self.ack(format!(
            "{account} is on {tier:?}{}",
            if told.is_empty() {
                String::new()
            } else {
                format!("; {} learned it", told.join(", "))
            }
        )))
    }

    /// The address of a gate in front of `host`'s LAN listener, started
    /// the first time it is asked for. A client that dials it instead of
    /// the host reaches the host through a network the net can slow down
    /// or make lossy with [`Net::set_lan_faults`]; the host's own address
    /// stays as it was, so a pairing link has to be rewritten to name the
    /// gate. Only a running host with a LAN listener has one.
    pub async fn lan_gate(&mut self, host: &str) -> Result<SocketAddr, NetError> {
        let port = self.lan_port(host).map_err(|_| NetError::Host {
            host: host.to_owned(),
            error: "has no LAN listener to gate".to_owned(),
        })?;
        Ok(self.lan.front(
            host,
            Some(SocketAddr::new(loopback(&self.hosts[host].decl), port)),
            self.client_ip,
        )?)
    }

    /// The SSH target that reaches `host`: give it to a peer as its way
    /// there. The stand-in on the PATH runs the far host's `amux` for it.
    pub fn ssh_target(&self, host: &str) -> Result<String, NetError> {
        Ok(self.host(host)?.dir.to_string_lossy().into_owned())
    }

    /// Puts an imitated router of `kind` in front of `host`'s link socket,
    /// now if it runs and on every start after; its links migrate onto the
    /// router's public port. In-process hosts only.
    pub fn set_router(&mut self, host: &str, kind: RouterKind) -> Result<Ack, NetError> {
        self.in_process(host, "a router in front of the link socket")?;
        self.hosts
            .get_mut(host)
            .ok_or_else(|| NetError::NoHost(host.to_owned()))?
            .decl
            .router = Some(kind);
        if self.is_up(host) {
            self.put_behind(host, Router::new(kind, ROUTER_IDLE)?)?;
        }
        Ok(self.ack(format!("{host} behind a {kind:?} router")))
    }

    /// Puts the running daemon of `host` behind `router`, cutting off the
    /// socket it had on any earlier one.
    fn put_behind(&mut self, host: &str, router: Arc<Router>) -> Result<(), NetError> {
        let attached = crate::router::Attached::new(router.clone());
        self.edge(host)?.rebind(attached.clone())?;
        let held = self.hosts.get_mut(host).expect("the host");
        if let Some(earlier) = held.attached.replace(attached) {
            earlier.cut();
        }
        held.router = Some(router);
        Ok(())
    }

    /// Moves `host` onto another network, as a phone leaving Wi-Fi does: its
    /// link socket is rebound to a fresh port, or behind a fresh router of
    /// the same kind with new public ports, its links migrate, and its path
    /// machines are told as a phone's are. In-process hosts that run only.
    pub fn change_network(&mut self, host: &str) -> Result<Ack, NetError> {
        self.in_process(host, "changing the network under the link socket")?;
        let edge = self.edge(host)?;
        let decl = self.hosts[host].decl.clone();
        let to = match decl.router {
            Some(kind) => {
                let router = Router::new(kind, ROUTER_IDLE)?;
                let to = node::socket::Datagrams::local_addr(router.as_ref())?;
                self.put_behind(host, router)?;
                to
            }
            None => {
                let substrate = node::socket::LinkSocket::bind_dual_stack(
                    SocketAddr::new(loopback(&decl), 0),
                    None,
                )?;
                let to = substrate.local_addr()?;
                edge.rebind(substrate)?;
                to
            }
        };
        // As a phone's runtime hears from its path monitor: every path
        // machine probes its paths again from the new network.
        let told = edge.network_changed()?;
        Ok(self.ack(format!(
            "{host} moved to another network, now at {to}; {told} path machines told"
        )))
    }

    /// The path carrying `host`'s link to `peer` now, by `host`'s link log:
    /// the path its last line for the peer names, or none once none of its
    /// running daemon's links to the peer is up. A host can hold several
    /// links to one peer, as a server holds the link of a phone's killed
    /// process until it times out beside the next process's, and one path
    /// carries them all; the old link going down leaves the new one up.
    pub fn carrying_path(
        &self,
        host: &str,
        peer: &str,
    ) -> Result<Option<node::link_log::PathKind>, NetError> {
        use node::link_log::LinkTransition;
        let peer = self.host(peer)?.host_id;
        let ended = self.hosts[host].ended_runs_logged;
        let (mut up, mut path) = (0usize, None);
        for event in self.link_log(host)?.iter().skip(ended) {
            if event.peer != peer {
                continue;
            }
            match event.event {
                LinkTransition::Up => {
                    up += 1;
                    path = Some(event.path);
                }
                LinkTransition::PathChanged => path = Some(event.path),
                LinkTransition::Down => up = up.saturating_sub(1),
                LinkTransition::CaughtUp => {}
            }
        }
        Ok(path.filter(|_| up > 0))
    }

    /// Notes that `host`'s daemon has ended: every line its log holds now
    /// is of a run that is gone.
    fn run_ended(&mut self, host: &str) -> Result<(), NetError> {
        let logged = self.link_log(host)?.len();
        self.hosts
            .get_mut(host)
            .ok_or_else(|| NetError::NoHost(host.to_owned()))?
            .ended_runs_logged = logged;
        Ok(())
    }

    /// What the gate in front of `host`'s LAN listener does to each
    /// datagram from now on: delay, loss, or neither.
    pub fn set_lan_faults(&self, host: &str, faults: Faults) -> Result<Ack, NetError> {
        if !self.lan.has_front(host) {
            return Err(NetError::Host {
                host: host.to_owned(),
                error: "has no LAN gate; ask for one first".to_owned(),
            });
        }
        self.lan.set_front_faults(host, faults);
        Ok(self.ack(format!("{host}'s LAN gate: {}", faults.describe())))
    }

    /// A gate in front of the relay's QUIC carrier, which a client outside
    /// the net dials in the relay's place so its packets can be delayed or
    /// lost; the same gate on every ask.
    pub async fn relay_gate(&mut self) -> Result<SocketAddr, NetError> {
        if let Some(gate) = &self.relay_gate {
            return Ok(gate.addr());
        }
        let gate = match self.client_ip {
            Some(ip) => self.relay()?.gate_on(ip)?,
            None => self.relay()?.gate().await?,
        };
        let addr = gate.addr();
        self.relay_gate = Some(gate);
        Ok(addr)
    }

    /// Takes UDP away from the host's way to the relay, or gives it back:
    /// datagrams through its gate are dropped both ways while blocked.
    pub fn block_udp(&self, host: &str, blocked: bool) -> Result<Ack, NetError> {
        let gate = self
            .udp
            .get(host)
            .ok_or_else(|| NetError::NoHost(host.to_owned()))?;
        gate.block(blocked);
        Ok(self.ack(format!(
            "UDP to the relay {} for {host}",
            if blocked { "blocked" } else { "open" }
        )))
    }

    /// Makes `a` forget `b`, as unpairing does: `b`'s key leaves `a`'s
    /// trust store and the links between them close.
    pub async fn untrust(&mut self, a: &str, b: &str) -> Result<Ack, NetError> {
        let peer = self.host(b)?.host_id;
        if self.process(a)?.is_some() {
            self.admin(a)
                .await?
                .unpair(wire::UnpairRequest {
                    host_id: peer.as_bytes().to_vec(),
                })
                .await
                .map_err(|status| NetError::Refused(Box::new(status)))?;
            return Ok(self.ack(format!("{a} no longer trusts {b}")));
        }
        self.edge(a)?
            .unpair(peer.as_bytes())
            .await
            .map_err(|error| NetError::Host {
                host: a.to_owned(),
                error: error.message().to_owned(),
            })?;
        Ok(self.ack(format!("{a} no longer trusts {b}")))
    }

    /// Takes a host's daemon down: `clean` shuts it down, otherwise it
    /// crashes. Its links drop as its sockets would, and this returns once
    /// nothing of that run is left in the process.
    async fn take_down(&mut self, name: &str, clean: bool) -> Result<(), NetError> {
        let host = self
            .hosts
            .get_mut(name)
            .ok_or_else(|| NetError::NoHost(name.to_owned()))?;
        let daemon = host
            .daemon
            .take()
            .ok_or_else(|| NetError::Down(name.to_owned()))?
            .into_inner()
            .unwrap_or_else(|poison| poison.into_inner());
        host.runtime = Weak::new();
        // Whatever of the daemon outlives it in this process hears and
        // sends nothing on its router from now on: a crash at once, a clean
        // stop once its last words are out.
        let attached: Vec<Arc<crate::router::Attached>> = host
            .attached
            .take()
            .into_iter()
            .chain(
                host.others
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner())
                    .values()
                    .map(|behind| behind.attached.clone()),
            )
            .collect();
        for ((a, b), link) in &mut self.links {
            if a == name || b == name {
                link.live = None;
            }
        }
        let runs: Vec<Weak<ProfileRuntime>> =
            daemon.profiles().iter().map(Arc::downgrade).collect();
        if clean {
            let host_id = host.info.host_id;
            let stop = daemon
                .shutdown()
                .instrument(crate::link_log::stopping(host_id));
            tokio::time::timeout(PATIENCE, stop)
                .await
                .map_err(|_| Stuck::Deadline {
                    what: format!("{name}'s clean stop"),
                    waited: PATIENCE,
                    seen: crate::link_log::stop_step(host_id)
                        .map_or("no step begun".to_owned(), |step| format!("stuck {step}")),
                })??;
            for attached in attached {
                attached.cut();
            }
        } else {
            for attached in attached {
                attached.cut();
            }
            drop(daemon);
        }
        observe::until(&format!("{name}'s runtime to be gone"), || {
            let live = runs.iter().filter(|run| run.upgrade().is_some()).count();
            async move {
                (live == 0)
                    .then_some(())
                    .ok_or_else(|| format!("{live} runtime references live"))
            }
        })
        .await?;
        self.run_ended(name)
    }

    // --- faults ------------------------------------------------------------

    /// Cuts the link between two hosts the way a dead connection goes: no
    /// LinkClose, the carrier just stops.
    pub fn sever_link(&mut self, a: &str, b: &str) -> Result<Ack, NetError> {
        if !self.links.contains_key(&link_key(a, b)) {
            return self.cut_lan(a, b, true);
        }
        let link = self
            .links
            .get_mut(&link_key(a, b))
            .ok_or_else(|| NetError::NoLink(a.to_owned(), b.to_owned()))?;
        link.severed = true;
        if let Some(live) = link.live.take() {
            live.into_inner()
                .unwrap_or_else(|poison| poison.into_inner())
                .sever();
        }
        Ok(self.ack(format!("link {a} - {b} severed")))
    }

    /// Cuts a link and hands back what flips it from then on, without the
    /// net: a flap's period must not wait on a request that holds the net
    /// for minutes. Until [`Net::restore_link`] the net leaves the link to
    /// the flap. A flap holds the hosts as they were when it began: one
    /// restarted while it runs stays cut from the other until the flap
    /// stops and the link is restored.
    pub(crate) fn flap_link(&mut self, a: &str, b: &str) -> Result<LinkFlip, NetError> {
        if !self.links.contains_key(&link_key(a, b)) {
            self.cut_lan(a, b, true)?;
            return Ok(LinkFlip::Lan {
                lan: self.lan.clone(),
                a: a.to_owned(),
                b: b.to_owned(),
            });
        }
        let ends = (
            self.edge(a)?,
            self.edge(b)?,
            self.host(a)?.host_id,
            self.host(b)?.host_id,
        );
        self.sever_link(a, b)?;
        Ok(LinkFlip::Loopback {
            a: Arc::downgrade(&ends.0),
            b: Arc::downgrade(&ends.1),
            id_a: ends.2,
            id_b: ends.3,
            live: None,
        })
    }

    /// Links the two hosts again, if both are up, once both ends have seen
    /// the severed link go. An end still holding it would refuse the new
    /// link as a second dial from the same process, and an in-process link
    /// is never dialled again.
    pub async fn restore_link(&mut self, a: &str, b: &str) -> Result<Ack, NetError> {
        if !self.links.contains_key(&link_key(a, b)) {
            return self.cut_lan(a, b, false);
        }
        let severed = self
            .links
            .get(&link_key(a, b))
            .ok_or_else(|| NetError::NoLink(a.to_owned(), b.to_owned()))?
            .live
            .is_none();
        if severed {
            self.wait_direct_gone(a, b).await?;
        }
        self.links
            .get_mut(&link_key(a, b))
            .expect("the link")
            .severed = false;
        self.link_all()?;
        Ok(self.ack(format!("link {a} - {b} restored")))
    }

    /// Cuts the LAN between two hosts that are not linked in process, or
    /// lets it through again: every gate between them, now and any made
    /// later, so a pairing however it was made goes down as a dead
    /// connection does.
    fn cut_lan(&mut self, a: &str, b: &str, cut: bool) -> Result<Ack, NetError> {
        self.host(a)?;
        self.host(b)?;
        // Only on a gated LAN does every route between two hosts run
        // through the net's gates: elsewhere a host that found its peer by
        // discovery dials the peer's own listener, which no gate stands in
        // front of.
        if a == b || !self.gated_lan {
            return Err(NetError::NoLink(a.to_owned(), b.to_owned()));
        }
        let gates = self.lan.cut(a, b, cut);
        let what = if cut { "severed" } else { "restored" };
        Ok(self.ack(if gates == 0 {
            format!(
                "LAN {a} - {b} {what}, though no route between them runs through the net's \
                 gates yet: one they find later will"
            )
        } else {
            format!("LAN {a} - {b} {what} at {gates} gates")
        }))
    }

    /// Announces a process host with a LAN listener on the net's discovery
    /// bus, as its own daemon would if it could reach the bus: the bus lives
    /// in the net's process, and the daemon in its own. A daemon on a real
    /// LAN advertises whenever it listens, so this does not wait for the
    /// host to be declared with discovery; the hosts in the net's process
    /// that browse the bus then find it, pair with it by name, and dial it
    /// again after it restarts.
    fn advertise_process(&self, name: &str) {
        let Some(host) = self.hosts.get(name) else {
            return;
        };
        if host.process.is_none() || !host.decl.lan {
            return;
        }
        let Ok(port) = self.lan_port(name) else {
            tracing::warn!(host = name, "a process host has no LAN port to announce");
            return;
        };
        self.bus.announce(node::discovery::Advertisement {
            host_id: host.info.host_id,
            name: name.to_owned(),
            addrs: vec![SocketAddr::from(([127, 0, 0, 1], port))],
            scope: host
                .decl
                .scope
                .clone()
                .unwrap_or_else(|| self.topology.scope.clone()),
            pairing_open: false,
        });
    }

    /// Withdraws what [`Net::advertise_process`] announced, as a daemon's
    /// goodbye would.
    fn withdraw_process(&self, name: &str) {
        if let Some(host) = self.hosts.get(name)
            && host.process.is_some()
            && host.decl.lan
        {
            self.bus.withdraw_host(host.info.host_id);
        }
    }

    /// The host ids the net's discovery bus advertises right now, as a
    /// browser starting now would learn them.
    pub fn advertised(&self) -> Vec<Uuid> {
        use node::discovery::{Discovery as _, DiscoveryEvent};
        let mut events = self.bus.browse();
        self.bus.requery();
        let mut ids = Vec::new();
        while let Ok(event) = events.try_recv() {
            if let DiscoveryEvent::Found(advert) = event {
                ids.push(advert.host_id);
            }
        }
        ids
    }

    /// The gate `from` dials to reach `to`'s LAN listener, made the first
    /// time it is asked for: give it to a pairing in place of `to`'s own
    /// address, and the pair can be cut and degraded there.
    pub fn pair_gate(&self, from: &str, to: &str) -> Result<SocketAddr, NetError> {
        self.host(from)?;
        let port = self.lan_port(to)?;
        Ok(self
            .lan
            .pair(from, to, SocketAddr::from(([127, 0, 0, 1], port)))?)
    }

    /// The port `host`'s LAN listener answers on, as its profile records.
    fn lan_port(&self, host: &str) -> Result<u16, NetError> {
        let info = self.host(host)?;
        std::fs::read_to_string(
            node::profile_dir(&info.data_dir, info.profile).join(node::LAN_PORT_FILE),
        )
        .ok()
        .and_then(|text| text.trim().parse::<u16>().ok())
        .ok_or_else(|| NetError::Host {
            host: host.to_owned(),
            error: "has no LAN listener".to_owned(),
        })
    }

    /// Makes `target`'s network bad, a host's or the relay's: every gate a
    /// host's datagrams cross (its way to the relay, its LAN pairings, its
    /// front gate for clients outside the net) or every way to the relay.
    /// A link made in process carries no datagrams and is untouched.
    pub fn set_net_faults(&mut self, target: &str, faults: Faults) -> Result<Ack, NetError> {
        let gates = if target == "relay" {
            self.relay()?;
            self.relay_faults = faults;
            if let Some(gate) = &self.relay_gate {
                gate.set_faults(faults);
            }
            for (host, gate) in &self.udp {
                gate.set_faults(faults.then(self.lan.faults(host)));
            }
            self.udp.len() + usize::from(self.relay_gate.is_some())
        } else {
            self.host(target)?;
            let mut gates = self.lan.set_faults(target, faults);
            if let Some(gate) = self.udp.get(target) {
                gate.set_faults(self.relay_faults.then(faults));
                gates += 1;
            }
            gates
        };
        Ok(self.ack(format!(
            "{target}'s network: {} ({gates} gates)",
            faults.describe()
        )))
    }

    /// Links every declared pair that is not severed, not live and has both
    /// ends up.
    fn link_all(&mut self) -> Result<(), NetError> {
        let wanted: Vec<(String, String)> = self
            .links
            .iter()
            .filter(|((a, b), link)| {
                !link.severed && link.live.is_none() && self.is_up(a) && self.is_up(b)
            })
            .map(|(key, _)| key.clone())
            .collect();
        for (a, b) in wanted {
            let live = self
                .edge(&a)?
                .link_in_process(&self.edge(&b)?)
                .map_err(|error| NetError::Host {
                    host: a.clone(),
                    error,
                })?;
            self.links.get_mut(&(a, b)).expect("the link").live = Some(std::sync::Mutex::new(live));
        }
        Ok(())
    }

    /// Waits until the LAN port `name`'s last daemon listened on is free
    /// again, so the next daemon listens where it did and every gate and
    /// stored address still reaches it. A dead daemon's sockets die with its
    /// process; in process, the dropped listener lets go of its port only
    /// once its last connection's task has, which a client outside the net
    /// (the phone) can hold until its connection times out. A socket a test
    /// handed in is the test's to hold or let go.
    async fn wait_lan_port(&self, name: &str) -> Result<(), NetError> {
        let host = &self.hosts[name];
        let port = std::fs::read_to_string(
            node::profile_dir(&host.info.data_dir, host.info.profile).join(node::LAN_PORT_FILE),
        )
        .ok()
        .and_then(|text| text.trim().parse::<u16>().ok())
        .filter(|_| host.decl.lan && !host.lan_handed);
        if let Some(port) = port {
            observe::until_within(
                &format!("{name}'s LAN port to be free"),
                LAN_PORT_PATIENCE,
                || {
                    let bound = std::net::UdpSocket::bind((loopback(&host.decl), port));
                    async move { bound.map(|_| ()).map_err(|error| error.to_string()) }
                },
            )
            .await?;
        }
        Ok(())
    }

    /// Crashes a host's daemon. Its agent processes keep running, in their
    /// grace, waiting for the next daemon.
    pub async fn kill_daemon(&mut self, host: &str) -> Result<Ack, NetError> {
        if let Some(process) = self.process(host)?.cloned() {
            if !self.is_up(host) {
                return Err(NetError::Down(host.to_owned()));
            }
            let pid = process.kill().await.map_err(|why| NetError::Process {
                host: host.to_owned(),
                why,
            })?;
            process.wait_down().await.map_err(|why| NetError::Process {
                host: host.to_owned(),
                why,
            })?;
            self.run_ended(host)?;
            let supervised = self.hosts[host].decl.supervised;
            // A supervisor starts its daemon again on its own, as it does
            // after any crash; a bare daemon stays down.
            self.hosts.get_mut(host).expect("the host").running = supervised;
            if !supervised {
                self.withdraw_process(host);
            }
            return Ok(self.ack(format!(
                "{host}'s daemon (pid {pid}) killed{}",
                if supervised {
                    "; its supervisor will start it again"
                } else {
                    ""
                }
            )));
        }
        self.take_down(host, false).await?;
        Ok(self.ack(format!("{host}'s daemon killed")))
    }

    /// Shuts a host's daemon down cleanly: flushed, marked clean. Its agent
    /// processes keep running.
    pub async fn stop_daemon(&mut self, host: &str) -> Result<Ack, NetError> {
        if let Some(process) = self.process(host)?.cloned() {
            if !self.is_up(host) {
                return Err(NetError::Down(host.to_owned()));
            }
            process.stop().await.map_err(|why| NetError::Process {
                host: host.to_owned(),
                why,
            })?;
            self.run_ended(host)?;
            self.hosts.get_mut(host).expect("the host").running = false;
            self.withdraw_process(host);
            return Ok(self.ack(format!("{host}'s daemon stopped with amux server stop")));
        }
        self.take_down(host, true).await?;
        Ok(self.ack(format!("{host}'s daemon stopped")))
    }

    /// Starts a host's daemon again from what its installation holds, under
    /// the same boot, and relinks its declared links.
    /// Gives a stopped host's installation a profile under `id`, another
    /// machine's, in place of its own: a machine starting under an id its
    /// peers already know, with a key of its own.
    pub fn replace_profile(&mut self, host: &str, id: ProfileId) -> Result<(), NetError> {
        let info = &mut self
            .hosts
            .get_mut(host)
            .ok_or_else(|| NetError::NoHost(host.to_owned()))?
            .info;
        std::fs::remove_dir_all(node::profile_dir(&info.data_dir, info.profile))?;
        node::create_profile_as(&info.data_dir, id)?;
        info.profile = id;
        info.host_id = id;
        Ok(())
    }

    pub async fn restart_daemon(&mut self, host: &str) -> Result<Ack, NetError> {
        if let Some(process) = self.process(host)?.cloned() {
            // A supervised host's daemon may already be back under its
            // supervisor; `amux server start` then says so and waits for it.
            process.start().await.map_err(|error| NetError::Start {
                host: host.to_owned(),
                error,
            })?;
            self.hosts.get_mut(host).expect("the host").running = true;
            self.advertise_process(host);
            return Ok(self.ack(format!("{host}'s daemon started with amux server start")));
        }
        self.start_host(host).await?;
        self.link_all()?;
        Ok(self.ack(format!("{host}'s daemon started")))
    }

    /// Records what has reached the drive now: the store flushed and its
    /// file as it stands. [`Net::rewind_host`] loses power back to here.
    pub async fn checkpoint_host(&mut self, host: &str) -> Result<Ack, NetError> {
        self.in_process(host, "a checkpoint of what reached the drive")?;
        let runtime = self.runtime(host)?;
        // Read on the core thread, so nothing commits between the flush and
        // the read.
        let path = runtime.dir().join(node::STORE);
        let bytes = runtime
            .read_store(move |store| {
                store.flush_to_drive().map_err(|error| error.to_string())?;
                std::fs::read(path).map_err(|error| error.to_string())
            })
            .await
            .map_err(|error| error.to_string())
            .flatten()
            .map_err(|error| NetError::Host {
                host: host.to_owned(),
                error,
            })?;
        drop(runtime);
        self.hosts.get_mut(host).expect("the host").checkpoint = Some(bytes);
        Ok(self.ack(format!("{host} checkpointed")))
    }

    /// Power loss without power: the daemon and every agent process on the
    /// host die at once; the store goes back to the last checkpoint with
    /// no WAL, each named journal is cut at its byte, and the machine comes
    /// back under a new boot id with the clean flag never set.
    pub async fn rewind_host(&mut self, host: &str, cuts: &[JournalCut]) -> Result<Ack, NetError> {
        self.in_process(host, "losing power back to a checkpoint")?;
        let checkpoint = self
            .hosts
            .get(host)
            .ok_or_else(|| NetError::NoHost(host.to_owned()))?
            .checkpoint
            .clone()
            .ok_or_else(|| NetError::NoCheckpoint(host.to_owned()))?;
        let mut journals = Vec::new();
        for cut in cuts {
            if self.agent(&cut.agent)?.host != host {
                return Err(NetError::Host {
                    host: host.to_owned(),
                    error: format!("agent {} runs elsewhere", cut.agent),
                });
            }
            journals.push((
                self.agent_dir(&cut.agent)?.join(agent_dir::JOURNAL),
                cut.byte,
            ));
        }
        if self.is_up(host) {
            self.take_down(host, false).await?;
        }
        let info = self.host(host)?.clone();
        let profile_dir = node::profile_dir(&info.data_dir, info.profile);
        kill_agents_in(&[profile_dir.join(node::AGENTS)]).await?;

        let db = profile_dir.join(node::STORE);
        std::fs::write(&db, checkpoint)?;
        for suffix in ["-wal", "-shm"] {
            let mut path = db.clone().into_os_string();
            path.push(suffix);
            match std::fs::remove_file(path) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                    return Err(error.into());
                }
                _ => {}
            }
        }
        for (journal, byte) in journals {
            journal::synthetic::cut(&journal, byte)?;
        }
        self.hosts.get_mut(host).expect("the host").boot += 1;
        self.start_host(host).await?;
        self.link_all()?;
        Ok(self.ack(format!("{host} lost power and came back")))
    }

    // --- observations ------------------------------------------------------

    /// Opens a Subscribe stream on `agent` at `host`, which may be its own
    /// host or one holding its replica, and records it.
    pub async fn observe(&self, host: &str, agent: &str, tail: u32) -> Result<Observer, NetError> {
        let id = self.agent(agent)?.id;
        self.observe_id(host, agent, id, tail).await
    }

    /// [`Net::observe`] for any agent the host holds, declared or not:
    /// one a client created is known only by its id.
    pub async fn observe_id(
        &self,
        host: &str,
        agent: &str,
        id: Uuid,
        tail: u32,
    ) -> Result<Observer, NetError> {
        if self.process(host)?.is_some() {
            let stream = self
                .person(host)
                .await?
                .sessions()
                .subscribe(id.as_bytes(), tail)
                .await?;
            let (incoming, reader) = forward_events(stream);
            return Ok(ObserverOf::new(
                format!("{agent} observed at {host}"),
                incoming,
                reader,
            ));
        }
        let mut subscription = self
            .runtime(host)?
            .subscribe_session(id.as_bytes(), tail, false)
            .await?;
        let (sender, incoming) = mpsc::unbounded_channel();
        let reader = tokio::spawn(async move {
            while let Some(event) = subscription.next().await {
                if sender.send((*event).clone()).is_err() {
                    return;
                }
            }
        });
        Ok(ObserverOf::new(
            format!("{agent} observed at {host}"),
            incoming,
            reader,
        ))
    }

    /// Opens a SubscribeInventory stream on `host` and records it.
    pub async fn observe_inventory(&self, host: &str) -> Result<InventoryObserver, NetError> {
        if self.process(host)?.is_some() {
            let stream = self.person(host).await?.inventory().subscribe().await?;
            let (incoming, reader) = forward_events(stream);
            return Ok(ObserverOf::new(
                format!("inventory at {host}"),
                incoming,
                reader,
            ));
        }
        let mut subscription = self.runtime(host)?.subscribe_inventory().await?;
        let (sender, incoming) = mpsc::unbounded_channel();
        let reader = tokio::spawn(async move {
            while let Some(event) = subscription.next().await {
                if sender.send((*event).clone()).is_err() {
                    return;
                }
            }
        });
        Ok(ObserverOf::new(
            format!("inventory at {host}"),
            incoming,
            reader,
        ))
    }

    /// The bytes an in-process link between `a` and `b` has carried, both
    /// ways, since it was last dialled: what crossing between the hosts
    /// costs on the wire. None while the link is down or not in process.
    pub fn link_carried(&self, a: &str, b: &str) -> Option<u64> {
        let link = self.links.get(&link_key(a, b))?;
        let live = link.live.as_ref()?;
        Some(live.lock().unwrap().carried())
    }

    /// Whether both ends of a link route to each other directly now.
    pub async fn link_up(&self, a: &str, b: &str) -> bool {
        if matches!(self.process(a), Ok(Some(_))) || matches!(self.process(b), Ok(Some(_))) {
            return self.sees_direct(a, b).await && self.sees_direct(b, a).await;
        }
        let (Ok(edge_a), Ok(edge_b), Ok(info_a), Ok(info_b)) =
            (self.edge(a), self.edge(b), self.host(a), self.host(b))
        else {
            return false;
        };
        edge_a.via(info_b.host_id).await == LiveRoute::Direct
            && edge_b.via(info_a.host_id).await == LiveRoute::Direct
    }

    /// Whether `near`'s inventory lists `far` online over a direct route,
    /// once it has caught up: what a process host's link looks like from
    /// outside it.
    async fn sees_direct(&self, near: &str, far: &str) -> bool {
        let (Ok(far_id), Ok(mut inventory)) = (
            self.host(far).map(|info| info.host_id),
            self.observe_inventory(near).await,
        ) else {
            return false;
        };
        let Ok(events) = inventory
            .observe_until(observe::inventory_caught_up, PATIENCE)
            .await
        else {
            return false;
        };
        observe::inventory_hosts(events).iter().any(|host| {
            host.host_id() == far_id.as_bytes() && host.online() == Some(wire::RouteKind::Direct)
        })
    }

    /// Waits until the link between two hosts is up, or down on both ends.
    pub async fn wait_link(&self, a: &str, b: &str, up: bool) -> Result<(), NetError> {
        let (id_a, id_b) = (self.host(a)?.host_id, self.host(b)?.host_id);
        let what = format!("link {a} - {b} {}", if up { "up" } else { "down" });
        let wanted = if up {
            LiveRoute::Direct
        } else {
            LiveRoute::Offline
        };
        observe::until(&what, || async {
            let via_ab = match self.edge(a) {
                Ok(edge) => edge.via(id_b).await,
                Err(_) => LiveRoute::Offline,
            };
            let via_ba = match self.edge(b) {
                Ok(edge) => edge.via(id_a).await,
                Err(_) => LiveRoute::Offline,
            };
            (via_ab == wanted && via_ba == wanted)
                .then_some(())
                .ok_or_else(|| format!("{a} -> {b} {via_ab:?}, {b} -> {a} {via_ba:?}"))
        })
        .await?;
        Ok(())
    }

    /// Waits until neither end of a link routes to the other over it. Unlike
    /// the link being down, this holds while a third host still reaches
    /// across.
    async fn wait_direct_gone(&self, a: &str, b: &str) -> Result<(), NetError> {
        let (id_a, id_b) = (self.host(a)?.host_id, self.host(b)?.host_id);
        let what = format!("the severed link {a} - {b} to go at both ends");
        observe::until(&what, || async {
            for (near, far, name) in [(a, id_b, a), (b, id_a, b)] {
                if let Ok(edge) = self.edge(near)
                    && edge.via(far).await == LiveRoute::Direct
                {
                    return Err(format!("{name} still routes direct"));
                }
            }
            Ok(())
        })
        .await?;
        Ok(())
    }

    /// Checks the replica block invariant for `agent` at `host` against
    /// its origin, at a settled moment: `host`'s rows for it are empty or
    /// one contiguous block ending at the origin's newest row, at the
    /// origin's revisions.
    pub async fn assert_block_invariant(&self, host: &str, agent: &str) -> Result<(), NetError> {
        let agent = self.agent(agent)?.clone();
        self.block_invariant_at(host, &agent.host, &agent.key())
            .await
    }

    async fn block_invariant_at(
        &self,
        host: &str,
        origin: &str,
        key: &AgentKey,
    ) -> Result<(), NetError> {
        self.in_process(host, "the block invariant reads both stores and")?;
        self.in_process(origin, "the block invariant reads both stores and")?;
        let block = |host: String| {
            let key = key.clone();
            async move {
                let runtime = self.runtime(&host)?;
                runtime
                    .read_store(move |store| {
                        let block = invariant::block(store, &key)?;
                        let turns = invariant::turns(store, &key, &block)?;
                        Ok((block, turns))
                    })
                    .await
                    .map_err(|error| error.to_string())
                    .flatten()
                    .map_err(|error| NetError::Host { host, error })
            }
        };
        let (replica, replica_turns) = block(host.to_owned()).await?;
        let (origin, origin_turns) = block(origin.to_owned()).await?;
        invariant::check(&replica, &invariant::as_copied(&origin, &replica_turns))?;
        invariant::check_turns(&replica_turns, &origin_turns)?;
        Ok(())
    }

    // --- fences ------------------------------------------------------------
    //
    // A test asserts about a host only after the host's own cursors say
    // the step it triggered has landed there. These waits name the
    // condition in the runtime's terms and wake on the store write that
    // satisfies it, so nothing is inferred from time or from a proxy.

    /// Waits on `host`'s store, reading it again after every write, until
    /// `probe` answers what it found. Each `Err` is what the probe saw
    /// instead, and the last one is reported if [`PATIENCE`] passes.
    async fn on_write<T>(
        &self,
        host: &str,
        what: &str,
        patience: Duration,
        probe: impl Fn(&store::Sqlite) -> Result<T, String> + Send + Sync + 'static,
    ) -> Result<T, NetError>
    where
        T: Send + 'static,
    {
        let probe = std::sync::Arc::new(probe);
        let runtime = self.runtime(host)?;
        let mut writes = runtime.committed();
        let deadline = tokio::time::Instant::now() + patience;
        loop {
            // Marked seen before the read, so a write landing between the
            // read and the wait is a change the wait returns on.
            writes.borrow_and_update();
            let probe = probe.clone();
            let read = runtime.read_store(move |store| probe(store));
            let seen = match tokio::time::timeout_at(deadline, read).await {
                Ok(Ok(Ok(found))) => return Ok(found),
                Ok(Ok(Err(seen))) => seen,
                Ok(Err(stopped)) => {
                    return Err(Stuck::Closed {
                        what: what.to_owned(),
                        seen: stopped.to_string(),
                    }
                    .into());
                }
                Err(_) => {
                    return Err(Stuck::Hung {
                        what: what.to_owned(),
                        waited: patience,
                    }
                    .into());
                }
            };
            match tokio::time::timeout_at(deadline, writes.changed()).await {
                Ok(Ok(())) => {}
                Ok(Err(_)) => {
                    return Err(Stuck::Closed {
                        what: what.to_owned(),
                        seen,
                    }
                    .into());
                }
                Err(_) => {
                    return Err(Stuck::Deadline {
                        what: what.to_owned(),
                        waited: patience,
                        seen,
                    }
                    .into());
                }
            }
        }
    }

    /// [`Net::on_write`] for a process host, whose store the net cannot
    /// read: follows the agent's outline as a client does, on a Subscribe
    /// stream, filling in what its opening tail left out with ListEntries,
    /// and asks `probe` again on every event. Each event arrives once, so
    /// this needs no polling; a stream that ends is opened again.
    /// Subscribing on a host that only holds a replica can start
    /// replicating, which the in-process wait does not.
    async fn on_rows<T>(
        &self,
        host: &str,
        agent: &NetAgent,
        what: &str,
        patience: Duration,
        mut probe: impl FnMut(&Outline) -> Result<T, String>,
    ) -> Result<T, NetError> {
        use futures_util::StreamExt as _;
        let deadline = tokio::time::Instant::now() + patience;
        let mut seen = String::from("nothing yet");
        loop {
            let sessions = self.person(host).await?.sessions();
            let mut outline = Outline::default();
            let mut stream = match tokio::time::timeout_at(
                deadline,
                sessions.subscribe_outline(agent.id.as_bytes(), 200),
            )
            .await
            {
                Ok(Ok(stream)) => stream,
                Ok(Err(refused)) => return Err(refused.into()),
                Err(_) => {
                    return Err(Stuck::Deadline {
                        what: what.to_owned(),
                        waited: patience,
                        seen,
                    }
                    .into());
                }
            };
            loop {
                let event = match tokio::time::timeout_at(deadline, stream.next()).await {
                    Ok(Some(Ok(event))) => event,
                    // The stream lagged, reset or closed: open it again and
                    // look afresh, which only moves forward.
                    Ok(_) => break,
                    Err(_) => {
                        return Err(Stuck::Deadline {
                            what: what.to_owned(),
                            waited: patience,
                            seen,
                        }
                        .into());
                    }
                };
                match event.of {
                    Some(wire::session_event::Of::Item(item)) => outline.item(item),
                    Some(wire::session_event::Of::Turn(entry)) => outline.turn(entry),
                    Some(wire::session_event::Of::CaughtUp(_)) => {
                        // The opening is capped: everything older comes
                        // page by page.
                        let mut before = outline.oldest();
                        while let Some(order) = before.filter(|order| *order > 1) {
                            let page = sessions
                                .list_entries(agent.id.as_bytes(), Some(order), 500)
                                .await?;
                            for entry in page.entries {
                                match entry.of {
                                    Some(wire::entry::Of::Item(item)) => outline.item(item),
                                    Some(wire::entry::Of::Turn(entry)) => outline.turn(entry),
                                    None => {}
                                }
                            }
                            let oldest = outline.oldest();
                            if page.exhausted || oldest >= before {
                                break;
                            }
                            before = oldest;
                        }
                    }
                    _ => continue,
                }
                match probe(&outline) {
                    Ok(found) => return Ok(found),
                    Err(now) => seen = now,
                }
            }
        }
    }

    /// How long to wait on `agent`: a real provider's turn takes far longer
    /// than a script's.
    fn patience_for(&self, agent: &NetAgent) -> Duration {
        match agent.provider {
            Provider::Real => REAL_PATIENCE,
            Provider::Fake => PATIENCE,
        }
    }

    /// Waits until `host` holds `agent`'s row at `order`: its newest row
    /// is that one or a later one. After it, what the host holds through
    /// `order` is what its store reports, on the origin and on a replica
    /// alike.
    pub async fn fence(&self, host: &str, agent: &str, order: u64) -> Result<(), NetError> {
        let at = self.agent(agent)?.clone();
        let key = at.key();
        let what = format!("{host} to hold {agent}'s row at order {order}");
        let patience = self.patience_for(&at);
        if self.process(host)?.is_some() {
            return self
                .on_rows(host, &at, &what, patience, |outline| {
                    match outline.newest() {
                        Some(held) if held >= order => Ok(()),
                        Some(held) => Err(format!("newest order {held}")),
                        None => Err("no rows".to_owned()),
                    }
                })
                .await;
        }
        self.on_write(host, &what, patience, move |store| {
            probes::holds_order(store, &key, order)
        })
        .await
    }

    /// Waits until the `k`th turn of `agent` (counting from one) has
    /// ended on its own host, and returns the order of its last row, so
    /// another host can be fenced to it. Counts the ended turn records the
    /// host holds.
    pub async fn turn_ended(&self, agent: &str, k: usize) -> Result<u64, NetError> {
        assert!(k >= 1, "turns count from one");
        let at = self.agent(agent)?.clone();
        let key = at.key();
        let what = format!("{agent}'s turn {k} to end");
        let patience = self.patience_for(&at);
        if self.process(&at.host)?.is_some() {
            return self
                .on_rows(&at.host, &at, &what, patience, |outline| {
                    let ends: Vec<u64> = outline
                        .turns
                        .values()
                        .filter(|turn| turn.ended_at_ms.is_some())
                        .map(|turn| turn.last_order)
                        .collect();
                    ends.get(k - 1)
                        .copied()
                        .ok_or_else(|| format!("{} turns ended", ends.len()))
                })
                .await;
        }
        self.on_write(&at.host, &what, patience, move |store| {
            probes::turn_end(store, &key, k)
        })
        .await
    }

    /// Waits until the input `agent` accepted under `input_id` has
    /// settled on its own host: the row that reflects it exists. Returns
    /// that row's order. A rejected input never settles; rejection is
    /// the answer `send` and `input` return.
    pub async fn input_settled(&self, agent: &str, input_id: &[u8]) -> Result<u64, NetError> {
        let patience = self.patience_of(agent)?;
        self.input_settled_within(agent, input_id, patience).await
    }

    /// How long a wait on `agent` allows by default: longer for a real
    /// provider's.
    pub fn patience_of(&self, agent: &str) -> Result<Duration, NetError> {
        Ok(self.patience_for(self.agent(agent)?))
    }

    /// [`Net::input_settled`] with its own deadline.
    pub async fn input_settled_within(
        &self,
        agent: &str,
        input_id: &[u8],
        patience: Duration,
    ) -> Result<u64, NetError> {
        let at = self.agent(agent)?.clone();
        let key = at.key();
        let what = format!("{agent}'s input {} to settle", hex(input_id));
        if self.process(&at.host)?.is_some() {
            return self
                .on_rows(&at.host, &at, &what, patience, |outline| {
                    outline
                        .items
                        .values()
                        .find(|item| item.input_id == input_id)
                        .map(|item| item.order)
                        .ok_or_else(|| "no row carries it".to_owned())
                })
                .await;
        }
        let input_id = input_id.to_vec();
        self.on_write(&at.host, &what, patience, move |store| {
            probes::settled(store, &key, &input_id)
        })
        .await
    }

    /// Waits until `host` holds what the origin holds for `agent`: caught
    /// up through the origin's newest revision, with the block intact.
    /// Reads both hosts, so it looks again every poll rather than waking
    /// on one host's writes.
    pub async fn current(&self, host: &str, agent: &str) -> Result<(), NetError> {
        let at = self.agent(agent)?.clone();
        self.current_at(host, &at.host, at.key(), agent).await
    }

    /// [`Net::current`] for an agent the net did not declare, as a fleet
    /// lists it: a provider's subagent, which its parent's provider
    /// starts.
    pub async fn current_listed(&self, host: &str, agent: &wire::Agent) -> Result<(), NetError> {
        let origin = self.host_of(&agent.host_id)?;
        let key = AgentKey::new(agent.host_id.clone(), agent.agent_id.clone());
        self.current_at(host, &origin, key, &agent.name).await
    }

    /// The name of the host whose id is `host_id`.
    fn host_of(&self, host_id: &[u8]) -> Result<String, NetError> {
        self.hosts
            .values()
            .find(|host| host.info.host_id.as_bytes() == host_id)
            .map(|host| host.info.name.clone())
            .ok_or_else(|| NetError::NoHost(hex(host_id)))
    }

    async fn current_at(
        &self,
        host: &str,
        origin: &str,
        key: AgentKey,
        agent: &str,
    ) -> Result<(), NetError> {
        let what = format!("{agent}'s replica at {host} to be current");
        observe::until(&what, || async {
            let newest = {
                let runtime = self.runtime(origin).map_err(|error| error.to_string())?;
                let key = key.clone();
                runtime
                    .read_store(move |store| probes::origin_newest(store, &key))
                    .await
                    .map_err(|error| error.to_string())??
            };
            {
                let runtime = self.runtime(host).map_err(|error| error.to_string())?;
                let key = key.clone();
                runtime
                    .read_store(move |store| probes::replica_current(store, &key, newest))
                    .await
                    .map_err(|error| error.to_string())??;
            }
            self.block_invariant_at(host, origin, &key)
                .await
                .map_err(|error| error.to_string())
        })
        .await?;
        Ok(())
    }

    // --- releases ----------------------------------------------------------

    /// The release feed's address, for a supervised host's config; a
    /// discard address when no host is supervised.
    fn feed_url(&self) -> String {
        self.feed
            .as_ref()
            .map_or_else(|| "http://127.0.0.1:9".to_owned(), Feed::url)
    }

    /// Gives a supervised host its own copy of the build under test,
    /// stamped as an old version so any release published later is newer.
    /// A copy, never a link: an update swaps files beside it.
    fn install_supervised(&self, host: &str) -> Result<(), NetError> {
        let install = self.hosts[host].dir.join("install");
        std::fs::create_dir_all(&install)?;
        let amux = install.join(os::paths::exe_name("amux"));
        node::release::restamp(&self.binaries.amux(), &amux, SUPERVISED_VERSION)?;
        crate::feed::warm(&amux);
        Ok(())
    }

    /// Publishes the build under test as `version` on `channel`'s feed, to
    /// `rollout` percent of hosts (all when none), or a build that exits at
    /// once when `broken`, and has every supervised host check now rather
    /// than at its hourly check. Answers what each host's supervisor said.
    pub async fn publish_release(
        &self,
        version: &str,
        channel: &str,
        rollout: Option<u8>,
        broken: bool,
    ) -> Result<Ack, NetError> {
        let feed = self.feed.as_ref().ok_or_else(|| NetError::Host {
            host: "feed".to_owned(),
            error: "no host is supervised, so nothing takes releases".to_owned(),
        })?;
        feed.publish(&self.binaries.amux(), version, channel, rollout, broken)
            .map_err(|error| NetError::Host {
                host: "feed".to_owned(),
                error,
            })?;
        let mut answers = Vec::new();
        for (name, host) in &self.hosts {
            if !host.decl.supervised || !host.running {
                continue;
            }
            let data_dir = host.info.data_dir.clone();
            let answer = observe::until(&format!("{name}'s supervisor to take a check"), || {
                let data_dir = data_dir.clone();
                async move {
                    let said = node::supervisor::ask(
                        &data_dir,
                        node::supervisor::Request::Check,
                        Duration::from_secs(20),
                    )
                    .await
                    .map_err(|error| error.to_string())?;
                    // Busy installing or starting: it says to try again.
                    if said.contains("try again") {
                        Err(said)
                    } else {
                        Ok(said)
                    }
                }
            })
            .await?;
            answers.push(format!("{name}: {answer}"));
        }
        Ok(self.ack(format!(
            "{} {version} published on {channel}{}; {}",
            if broken { "a broken" } else { "build" },
            rollout.map(|n| format!(" to {n}%")).unwrap_or_default(),
            if answers.is_empty() {
                "no supervised host is up to check".to_owned()
            } else {
                answers.join("; ")
            }
        )))
    }

    // --- teardown ----------------------------------------------------------

    /// Stops every agent and shuts every daemon down cleanly. The explicit
    /// end of a net; dropping one kills what it can and is for panics.
    pub async fn shutdown(mut self) -> Result<(), NetError> {
        let names: Vec<String> = self.hosts.keys().cloned().collect();
        for name in &names {
            if let Ok(runtime) = self.runtime(name) {
                for id in runtime.live() {
                    let _ = tokio::time::timeout(PATIENCE, runtime.kill_agent(id)).await;
                }
            }
        }
        for name in &names {
            if !self.is_up(name) {
                continue;
            }
            match self.hosts[name].process.clone() {
                Some(process) => {
                    let _ = process.stop().await;
                    // A supervised host whose daemon was killed may still be
                    // starting it again as the stop comes, and a stop that
                    // failed leaves its daemon running: both die here.
                    process.kill_all().await.map_err(|why| NetError::Process {
                        host: name.clone(),
                        why,
                    })?;
                }
                None => self.take_down(name, true).await?,
            }
        }
        // Agents of hosts that were down at the end have no daemon to
        // stop them, and a daemon's own kill may not have finished: every
        // agent of the net is found by its lock and ended here.
        kill_agents_in(&self.agents_folders()).await?;
        Ok(())
    }

    /// Every agents folder of the net's hosts ([`agents_folders`]): where
    /// teardown looks for the agents it ends, and nowhere else.
    fn agents_folders(&self) -> Vec<PathBuf> {
        self.hosts
            .values()
            .flat_map(|host| agents_folders(&host.info.data_dir))
            .collect()
    }
}

impl Drop for Net {
    fn drop(&mut self) {
        for host in self.hosts.values_mut() {
            drop(host.daemon.take());
        }
        // A panicking test's net: its agents killed, without waiting, so
        // none outlives it.
        kill_holders(&agent_dirs(&self.agents_folders()), &mut Vec::new());
        // Then whatever else names the net's root, where there is a
        // `pkill`. Windows has none and needs none: each agent's job ends
        // what the agent started with it.
        let _ = std::process::Command::new("pkill")
            .args(["-KILL", "-f"])
            .arg(self.root.path())
            .status();
    }
}

/// A channel to a local socket: a front door or a profile's client socket.
pub async fn local_channel(
    path: &Path,
) -> Result<tonic::transport::Channel, tonic::transport::Error> {
    let path = path.to_owned();
    tonic::transport::Endpoint::from_static("http://amux.test")
        .connect_with_connector(tower::service_fn(move |_| {
            let path = path.clone();
            async move {
                agent_dir::local_socket::connect(&path)
                    .await
                    .map(hyper_util::rt::TokioIo::new)
            }
        }))
        .await
}

/// A first prompt or a message in the kind's own input arm.
/// A first prompt for a create or a resume.
pub fn submission(id: &[u8], text: &str) -> wire::PromptSubmission {
    wire::PromptSubmission {
        continued: false,
        input_id: id.to_vec(),
        prompt: Some(PromptInput {
            text: text.to_owned(),
            attachments: Vec::new(),
        }),
    }
}

/// A message's 16-byte id, readable as `label` in what a host keeps: the
/// same label is the same message, which its recipient takes once.
pub fn message_id(label: &str) -> Vec<u8> {
    assert!(label.len() <= 16, "{label:?} is longer than an id");
    let mut id = label.as_bytes().to_vec();
    id.resize(16, b'.');
    id
}

pub fn prompt(kind: FakeKind, id: &[u8], text: &str) -> Input {
    let prompt = PromptInput {
        text: text.to_owned(),
        attachments: Vec::new(),
    };
    Input::new(
        id.to_vec(),
        match kind {
            FakeKind::ClaudePty => wire::KindInput::ClaudePty(ClaudePtyInput {
                of: Some(claude_pty_input::Of::Prompt(prompt)),
            }),
            FakeKind::ClaudeSdk => wire::KindInput::ClaudeSdk(ClaudeSdkInput {
                of: Some(claude_sdk_input::Of::Prompt(prompt)),
            }),
            FakeKind::Codex => wire::KindInput::Codex(CodexInput {
                of: Some(codex_input::Of::Prompt(prompt)),
            }),
        },
    )
}

/// Interrupts the running turn, in the kind's own input arm: what a
/// person's stop does, ending only the turn.
pub fn interrupt(kind: FakeKind, id: &[u8]) -> Input {
    Input::new(
        id.to_vec(),
        match kind {
            FakeKind::ClaudePty => wire::KindInput::ClaudePty(ClaudePtyInput {
                of: Some(claude_pty_input::Of::Interrupt(Interrupt {})),
            }),
            FakeKind::ClaudeSdk => wire::KindInput::ClaudeSdk(ClaudeSdkInput {
                of: Some(claude_sdk_input::Of::Interrupt(Interrupt {})),
            }),
            FakeKind::Codex => wire::KindInput::Codex(CodexInput {
                of: Some(codex_input::Of::Interrupt(Interrupt {})),
            }),
        },
    )
}

/// Delivers a queued prompt into the running turn, in the kind's own input
/// arm: a person's "send now", which makes the prompt a steer.
pub fn send_now(kind: FakeKind, id: &[u8], queued: &[u8]) -> Input {
    let now = SendQueuedNow {
        queued_input_id: queued.to_vec(),
    };
    Input::new(
        id.to_vec(),
        match kind {
            FakeKind::ClaudePty => wire::KindInput::ClaudePty(ClaudePtyInput {
                of: Some(claude_pty_input::Of::SendNow(now)),
            }),
            FakeKind::ClaudeSdk => wire::KindInput::ClaudeSdk(ClaudeSdkInput {
                of: Some(claude_sdk_input::Of::SendNow(now)),
            }),
            FakeKind::Codex => wire::KindInput::Codex(CodexInput {
                of: Some(codex_input::Of::SendNow(now)),
            }),
        },
    )
}

/// Withdraws a queued prompt, in the kind's own input arm.
pub fn withdraw(kind: FakeKind, id: &[u8], queued: &[u8]) -> Input {
    let withdraw = WithdrawQueued {
        queued_input_id: queued.to_vec(),
    };
    Input::new(
        id.to_vec(),
        match kind {
            FakeKind::ClaudePty => wire::KindInput::ClaudePty(ClaudePtyInput {
                of: Some(claude_pty_input::Of::Withdraw(withdraw)),
            }),
            FakeKind::ClaudeSdk => wire::KindInput::ClaudeSdk(ClaudeSdkInput {
                of: Some(claude_sdk_input::Of::Withdraw(withdraw)),
            }),
            FakeKind::Codex => wire::KindInput::Codex(CodexInput {
                of: Some(codex_input::Of::Withdraw(withdraw)),
            }),
        },
    )
}

/// Kills every agent process whose directory is in one of the agents
/// folders `agents` ([`agent_dirs`]), found by the lock it holds
/// ([`agent_dir::lock_holder`]), and waits until each has exited and every
/// lock is free. On every OS, and whether or not the agent's daemon still
/// runs: an agent of a host that was down at the end has no daemon to stop
/// it.
async fn kill_agents_in(agents: &[PathBuf]) -> Result<(), NetError> {
    let dirs = agent_dirs(agents);
    let mut killed = Vec::new();
    observe::until("the killed agents to release their locks", || {
        let held = kill_holders(&dirs, &mut killed);
        async move {
            held.is_empty()
                .then_some(())
                .ok_or_else(|| format!("locks still held: {held:?}"))
        }
    })
    .await?;
    for process in killed {
        tokio::time::timeout(PATIENCE, process.exited())
            .await
            .map_err(|_| Stuck::Deadline {
                what: format!("killed agent {} to exit", process.pid()),
                waited: PATIENCE,
                seen: "it still runs, its lock released".to_owned(),
            })??;
    }
    Ok(())
}

/// Kills the holder of each of `dirs`' locks, keeping each killed process
/// in `killed`, and answers the directories still held: a killed holder
/// until the kernel lets go of its lock, and a holder not yet confirmed
/// ([`agent_dir::Holder::Unconfirmed`]): an agent a moment into its start,
/// which a later look names and kills.
fn kill_holders(dirs: &[PathBuf], killed: &mut Vec<os::process::ProcessRef>) -> Vec<String> {
    let mut held = Vec::new();
    for dir in dirs {
        match agent_dir::lock_holder(dir) {
            Ok(agent_dir::Holder::Free) => {}
            Ok(agent_dir::Holder::Process(process)) => {
                let _ = process.kill();
                held.push(format!("{} (pid {})", dir.display(), process.pid()));
                killed.push(process);
            }
            Ok(holder) => held.push(format!("{} ({holder:?})", dir.display())),
            Err(error) => held.push(format!("{} ({error})", dir.display())),
        }
    }
    held
}

/// The agents folders of the installation in `data_dir`: `agents/` in each
/// of its profiles' folders.
fn agents_folders(data_dir: &Path) -> Vec<PathBuf> {
    real_dirs(&data_dir.join(node::PROFILES))
        .into_iter()
        .map(|profile| profile.join(node::AGENTS))
        .collect()
}

/// The agent directories of the net whose root is `root`, found from its
/// files alone, as `testnet ctl down` finds them once the net's process is
/// gone: each host's installation is the [`DATA`] folder of a folder in the
/// root, and its agents are where [`Net::shutdown`] ends them
/// ([`agents_folders`], [`agent_dirs`]), following no link. Another
/// installation kept anywhere else in the net's files, such as in a
/// workspace, is not the net's.
pub fn agent_dirs_of_net(root: &Path) -> Vec<PathBuf> {
    let agents: Vec<PathBuf> = real_dirs(root)
        .iter()
        .flat_map(|host| agents_folders(&host.join(DATA)))
        .collect();
    agent_dirs(&agents)
}

/// The agent directories in the agents folders `agents`: each entry that
/// holds a lock file.
///
/// Nothing here follows a link. A folder that is a symbolic link or (on
/// Windows) a junction, whether an agents folder or an entry in one, may
/// lead to another installation, whose agents are not the net's to end, so
/// it is skipped; so is everything outside the agents folders, such as a
/// workspace, which may hold such a link.
fn agent_dirs(agents: &[PathBuf]) -> Vec<PathBuf> {
    agents
        .iter()
        .flat_map(|folder| real_dirs(folder))
        .filter(|dir| dir.join(agent_dir::LOCK).exists())
        .collect()
}

/// The folders in `dir`, itself a folder and not a link to one, that are
/// folders themselves: a link (a symbolic link, or a junction on Windows,
/// both of which `symlink_metadata` and `DirEntry::file_type` see as one
/// rather than following) is left out.
fn real_dirs(dir: &Path) -> Vec<PathBuf> {
    if !std::fs::symlink_metadata(dir).is_ok_and(|meta| meta.is_dir()) {
        return Vec::new();
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.path())
        .collect()
}

/// Runs git in `dir` for `host`'s setup.
fn git(host: &str, dir: &Path, args: &[&str]) -> Result<String, NetError> {
    // Named here, so a machine with no git identity commits too.
    let ran = std::process::Command::new("git")
        .args([
            "-c",
            "user.name=testnet",
            "-c",
            "user.email=testnet@localhost",
        ])
        .args(args)
        .current_dir(dir)
        .output()?;
    if ran.status.success() {
        Ok(String::from_utf8_lossy(&ran.stdout).trim().to_owned())
    } else {
        Err(NetError::Host {
            host: host.to_owned(),
            error: format!(
                "git {} in {} failed: {}",
                args.join(" "),
                dir.display(),
                String::from_utf8_lossy(&ran.stderr).trim()
            ),
        })
    }
}

/// Puts an agent's start folder on `branch`: a new repository there, or
/// one another agent's declaration made, which must be on the same branch.
fn on_branch(host: &str, dir: &Path, branch: &str) -> Result<(), NetError> {
    if !dir.join(".git").exists() {
        git(host, dir, &["init", "--quiet", "--initial-branch", branch])?;
        return Ok(());
    }
    let current = git(host, dir, &["symbolic-ref", "--short", "HEAD"])?;
    if current != branch {
        return Err(NetError::Host {
            host: host.to_owned(),
            error: format!("{} is on branch {current}, not {branch}", dir.display()),
        });
    }
    Ok(())
}

/// The kind an agent is created as, with its provider settings: its
/// declared permission, nothing else.
/// Reads a client's server stream into an observer's channel, until the
/// stream ends or fails or the observer is dropped.
fn forward_events<T: Send + 'static>(
    mut stream: client::EventStream<T>,
) -> (mpsc::UnboundedReceiver<T>, tokio::task::JoinHandle<()>) {
    use futures_util::StreamExt as _;
    let (sender, incoming) = mpsc::unbounded_channel();
    let reader = tokio::spawn(async move {
        while let Some(Ok(event)) = stream.next().await {
            if sender.send(event).is_err() {
                return;
            }
        }
    });
    (incoming, reader)
}

/// The program, kind and settings a person's create asks for.
fn create_config(decl: &AgentDecl, provider: Provider) -> CreateAgentRequest {
    // A real Claude starts asking, as a person's own default on a real
    // host has it: left unset, Claude would take the operator's own
    // default permission mode from outside the agent's settings.
    let permission = decl.permission.clone().or_else(|| {
        (provider == Provider::Real && decl.kind != FakeKind::Codex).then(|| "default".to_owned())
    });
    // A real provider starts on its small model unless told otherwise, as
    // a person's own defaults on a real host do: the provider's own default
    // is a large model, and every agent a test makes would run on it. A
    // fake plays its script's model and ignores this.
    let model = decl.model.clone().or_else(|| {
        (provider == Provider::Real).then(|| match decl.kind {
            FakeKind::Codex => SMALL_CODEX.to_owned(),
            FakeKind::ClaudePty | FakeKind::ClaudeSdk => SMALL_CLAUDE.to_owned(),
        })
    });
    let (program, kind) = match decl.kind {
        FakeKind::Codex => (wire::agents::CODEX, wire::Kind::Codex),
        FakeKind::ClaudePty => (wire::agents::CLAUDE, wire::Kind::ClaudePty),
        FakeKind::ClaudeSdk => (wire::agents::CLAUDE, wire::Kind::ClaudeSdk),
    };
    let mode = decl.mode.clone();
    CreateAgentRequest {
        provider: program.to_owned(),
        kind: kind as i32,
        settings: Some(wire::AgentSettings {
            model,
            permission,
            mode,
            ..wire::AgentSettings::default()
        }),
        ..CreateAgentRequest::default()
    }
}

/// The directory an agent starts in: its host's work directory, a folder
/// below it named relatively (made when missing), or a rooted path as it
/// is (`/tmp` too, which has no drive on Windows: joined to the work
/// directory it would be the drive's `\tmp`, made outside the net).
fn work_dir(work: &Path, cwd: Option<&str>) -> Result<String, NetError> {
    let Some(cwd) = cwd else {
        return Ok(work.to_string_lossy().into_owned());
    };
    if cwd.is_empty() || Path::new(cwd).has_root() {
        return Ok(cwd.to_owned());
    }
    let dir = work.join(cwd);
    std::fs::create_dir_all(&dir)?;
    Ok(dir.to_string_lossy().into_owned())
}

/// An input id as a failure message shows it.
/// The name a configured agent's script and input log go by in the net's
/// `scripts/`: `<host>.<id>.agent`.
pub fn configured_script(host: &str, id: &str) -> String {
    format!("{host}.{id}.agent")
}

/// A host's installation config `text` with the settings in `added`, both
/// TOML, laid over it: a table in both is merged key by key, and any other
/// value in `added` replaces the one in `text`.
pub fn with_settings(text: &str, added: &str) -> Result<String, String> {
    fn lay(over: toml::Table, into: &mut toml::Table) {
        for (key, value) in over {
            match (value, into.get_mut(&key)) {
                (toml::Value::Table(over), Some(toml::Value::Table(into))) => lay(over, into),
                (value, _) => {
                    into.insert(key, value);
                }
            }
        }
    }
    let mut config: toml::Table = text
        .parse()
        .map_err(|error| format!("the config: {error}"))?;
    let added: toml::Table = added
        .parse()
        .map_err(|error| format!("the settings: {error}"))?;
    lay(added, &mut config);
    toml::to_string(&config).map_err(|error| error.to_string())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The loopback address a host's socket binds to: IPv6's for a host bound
/// IPv6 only, IPv4's otherwise.
fn loopback(decl: &HostDecl) -> std::net::IpAddr {
    if decl.ipv6_only {
        std::net::Ipv6Addr::LOCALHOST.into()
    } else {
        std::net::Ipv4Addr::LOCALHOST.into()
    }
}

/// Whether a host offers `program`, read from its config: an agent the
/// config adds, or a built-in whose id the config declares, as a topology
/// does to play its own script under a built-in's id. A built-in the config
/// leaves alone is whatever this machine has installed, which a net does
/// not run from here.
fn offered_from_config(program: &node::agents::AgentProgram, declared: &BTreeSet<String>) -> bool {
    !program.built_in || declared.contains(&program.id)
}

#[cfg(test)]
mod config_agent_tests {
    use super::*;

    #[test]
    fn a_built_in_id_the_config_declares_is_kept_and_the_rest_are_left_out() {
        let (programs, _) = node::agents::programs(&[]);
        let declared = BTreeSet::from(["opencode".to_owned()]);
        let kept: Vec<&str> = programs
            .iter()
            .filter(|program| offered_from_config(program, &declared))
            .map(|program| program.id.as_str())
            .collect();
        assert_eq!(kept, ["opencode"]);
        let added = node::agents::AgentProgram {
            id: "helper".to_owned(),
            name: "Helper".to_owned(),
            command: "/bin/true".to_owned(),
            args: Vec::new(),
            env: BTreeMap::new(),
            built_in: false,
        };
        assert!(offered_from_config(&added, &BTreeSet::new()));
    }
}

#[cfg(test)]
mod teardown_tests {
    use super::*;

    /// `name`'s agent process, pinned by its lock once it holds it.
    async fn agent_process(net: &Net, name: &str) -> os::process::ProcessRef {
        let dir = net.agent_dir(name).unwrap();
        observe::until(&format!("{name}'s agent to hold its lock"), || {
            let holder = agent_dir::lock_holder(&dir);
            async move {
                match holder {
                    Ok(agent_dir::Holder::Process(process)) => Ok(process),
                    other => Err(format!("{other:?}")),
                }
            }
        })
        .await
        .unwrap()
    }

    /// A crashed daemon's agents keep running, waiting for the next one;
    /// when the net ends first, no daemon is left to stop them, and the
    /// net ends them itself.
    #[tokio::test(flavor = "multi_thread")]
    async fn shutdown_ends_the_agents_of_a_host_whose_daemon_is_down() {
        let mut net = Net::start(
            Topology::new()
                .host("desk")
                .agent(AgentDecl::new("worker", "desk")),
        )
        .await
        .unwrap();
        let worker = agent_process(&net, "worker").await;
        net.kill_daemon("desk").await.unwrap();
        assert!(worker.alive(), "the agent outlives its daemon");
        net.shutdown().await.unwrap();
        assert!(
            !worker.alive(),
            "agent process {} outlived the net",
            worker.pid()
        );
    }

    /// Names the agent directory [`helper_holds_a_strangers_lock`] holds.
    const STRANGER_ENV: &str = "TESTNET_TEST_STRANGER_AGENT";
    /// What it prints once it holds the lock and serves the socket.
    const STRANGER_HELD: &str = "testnet-test: the stranger holds its lock";

    /// Not a test of its own: the process the test below starts, an agent
    /// of another installation as its lock and socket show it. It takes the
    /// lock of the directory [`STRANGER_ENV`] names, serves the directory's
    /// agent socket, says so, and waits for its input to close. Run without
    /// that variable, it does nothing.
    #[test]
    fn helper_holds_a_strangers_lock() {
        use std::io::Write as _;
        let Some(dir) = std::env::var_os(STRANGER_ENV) else {
            return;
        };
        let dir = Path::new(&dir);
        let _lock = agent_dir::lock(dir).unwrap().expect("the lock is free");
        let runtime = tokio::runtime::Runtime::new().unwrap();
        std::fs::create_dir_all(dir.join(agent_dir::PRIVATE)).unwrap();
        let mut listener = {
            let _entered = runtime.enter();
            agent_dir::local_socket::LocalListener::bind(&agent_dir::agent_sock::path(dir)).unwrap()
        };
        runtime.spawn(async move {
            while let Ok(stream) = listener.accept().await {
                drop(stream);
            }
        });
        println!("{STRANGER_HELD}");
        std::io::stdout().flush().unwrap();
        let _ = std::io::Read::read_to_end(&mut std::io::stdin(), &mut Vec::new());
    }

    /// A link inside the net to another installation's agents, as a
    /// workspace or an agents folder might hold, leads teardown nowhere: the
    /// net ends only the agents in its own hosts' agent folders, and
    /// follows no symbolic link or junction to find them.
    #[tokio::test(flavor = "multi_thread")]
    async fn teardown_follows_no_link_out_of_the_net() {
        use std::io::BufRead as _;
        let net = Net::start(Topology::new().host("desk")).await.unwrap();
        let stranger = tempfile::tempdir().unwrap();
        let agents = stranger.path().join(node::AGENTS);
        let theirs = agents.join("theirs");
        std::fs::create_dir_all(&theirs).unwrap();
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "net::teardown_tests::helper_holds_a_strangers_lock",
                "--nocapture",
            ])
            .env(STRANGER_ENV, &theirs)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let mut said = std::io::BufReader::new(child.stdout.take().unwrap()).lines();
        assert!(
            said.by_ref()
                .map_while(Result::ok)
                .any(|line| line.trim() == STRANGER_HELD),
            "the stranger ended without taking its lock: {:?}",
            child.wait()
        );
        std::thread::spawn(move || said.for_each(drop));
        let desk = net.host("desk").unwrap().clone();
        std::fs::create_dir_all(&desk.work).unwrap();
        os::testing::faults::link_dir(stranger.path(), &desk.work.join("elsewhere")).unwrap();
        let own = node::profile_dir(&desk.data_dir, desk.profile).join(node::AGENTS);
        std::fs::create_dir_all(&own).unwrap();
        os::testing::faults::link_dir(&theirs, &own.join("linked")).unwrap();

        net.shutdown().await.unwrap();
        let alive = child.try_wait().unwrap().is_none();
        drop(child.stdin.take());
        let _ = child.wait();
        assert!(alive, "teardown ended another installation's agent");
    }
}

/// What a host's outline of an agent showed a wait: the items it carried
/// (loose ones, the running turn's, and those a finished turn's fold draws)
/// by key, and every turn's record by id.
#[derive(Default)]
struct Outline {
    items: BTreeMap<String, wire::Item>,
    turns: BTreeMap<u64, wire::Turn>,
}

impl Outline {
    fn item(&mut self, item: wire::Item) {
        self.items.insert(item.key.clone(), item);
    }

    fn turn(&mut self, entry: wire::TurnEntry) {
        for item in entry.shown {
            self.item(item);
        }
        if let Some(turn) = entry.turn {
            self.turns.insert(turn.id, turn);
        }
    }

    /// The newest order it holds: an item's, or a turn's last.
    fn newest(&self) -> Option<u64> {
        let items = self.items.values().map(|item| item.order);
        let turns = self.turns.values().map(|turn| turn.last_order);
        items.chain(turns).max()
    }

    /// The oldest order it holds, below which older entries are paged.
    fn oldest(&self) -> Option<u64> {
        let items = self.items.values().map(|item| item.order);
        let turns = self.turns.values().map(|turn| turn.first_order);
        items.chain(turns).filter(|order| *order > 0).min()
    }
}
