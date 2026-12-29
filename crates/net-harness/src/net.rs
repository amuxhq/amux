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
    AgentRef, ClaudeInput, CodexInput, CreateAgentRequest, Input, Interrupt, PromptInput,
    SendQueuedNow, WithdrawQueued, claude_input, codex_input,
};

use crate::binaries::Binaries;
use crate::clock::{DrivenClock, WallClock};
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

/// How a daemon goes down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Down {
    Crash,
    /// Shut down for another to take its place.
    Restart,
    /// Shut down for good, by somebody.
    Stop,
}

/// Which clock the daemons' policy timers run on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ClockMode {
    /// A [`DrivenClock`] the specification advances.
    #[default]
    Driven,
    /// Wall time, for a net served to a person or a journey, or beside
    /// machines that keep their own. A specification may put it forward.
    Wall,
}

/// The clock the net's daemons and relay share.
#[derive(Clone)]
enum NetClock {
    Driven(DrivenClock),
    Wall(WallClock),
}

impl NetClock {
    fn shared(&self) -> Arc<dyn Clock> {
        match self {
            NetClock::Driven(clock) => Arc::new(clock.clone()),
            NetClock::Wall(clock) => Arc::new(clock.clone()),
        }
    }

    fn advance(&self, by: Duration) {
        match self {
            NetClock::Driven(clock) => clock.advance(by),
            NetClock::Wall(clock) => clock.advance(by),
        }
    }

    fn now_ms(&self) -> i64 {
        match self {
            NetClock::Driven(clock) => clock.now_ms(),
            NetClock::Wall(clock) => clock.now_ms(),
        }
    }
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
    /// What every host hands its pushes to: nobody, unless a test records
    /// them.
    pub push: Option<Arc<dyn node::PushSender>>,
    /// Whether every host sends the reports amux makes by itself.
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

/// How long a restart waits for its host's last daemon to let go of its
/// front door: a task's cancelling, on however busy a machine.
const FRONT_DOOR_PATIENCE: Duration = Duration::from_secs(30);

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
/// The home below a host's directory, which its repository suggestions
/// leave out.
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
    clock: NetClock,
    binaries: Binaries,
    bus: ScriptedDiscovery,
    edge_hook: Option<EdgeHook>,
    launch_hook: Option<LaunchHook>,
    analytics: Option<node::Telemetry>,
    push: Option<Arc<dyn node::PushSender>>,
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
        let clock = match options.clock {
            ClockMode::Driven => NetClock::Driven(options.driven.unwrap_or_default()),
            ClockMode::Wall => NetClock::Wall(WallClock::default()),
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
            binaries: Binaries::built(),
            bus: ScriptedDiscovery::new(),
            edge_hook: options.edge,
            launch_hook: options.launch,
            analytics: options.analytics,
            push: options.push,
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
            net.relay = Some(Relay::start(relay, net.clock.shared(), net.client_ip).await?);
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
                None => self.take_down(name, Down::Crash).await?,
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

    /// Pairs `a` with `b` the way their people do, through their sockets:
    /// `b` shows a code and `a` scans it, dialling the gate the net keeps
    /// for the pair, so the link they make can be cut there.
    async fn pair_for_real(&mut self, a: &str, b: &str) -> Result<(), NetError> {
        let gate = self.pair_gate(a, b)?;
        let refused = |status: tonic::Status| NetError::Refused(Box::new(status));
        let shown = self
            .pairer(b)
            .await?
            .invite(wire::InviteRequest::default())
            .await
            .map_err(refused)?;
        self.pairer(a)
            .await?
            .scan(&crate::pairing::link_at(&shown.link, gate))
            .await
            .map_err(refused)?;
        self.wait_paired(a, b).await
    }

    /// `host`'s person, for pairing it.
    pub async fn pairer(&self, host: &str) -> Result<crate::pairing::Pairer, NetError> {
        Ok(crate::pairing::Pairer {
            door: self.front_door(host).await?,
            admin: self.admin(host).await?,
            profile: self.host(host)?.profile,
        })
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
                Relay::start(&RelayDecl::default(), self.clock.shared(), self.client_ip).await?;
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
}

mod accessors;
mod agents;
#[cfg(test)]
mod config_agent_tests;
mod faults;
mod helpers;
mod hosts;
mod observation;
mod sandboxes;
mod setup;
#[cfg(test)]
mod teardown_tests;

pub use helpers::*;

impl Drop for Net {
    fn drop(&mut self) {
        for host in self.hosts.values_mut() {
            drop(host.daemon.take());
        }
        // A panicking test's net: its agents killed, without waiting, so
        // none outlives it.
        kill_holders(&agent_dirs(&self.agents_folders()), &mut Vec::new());
        // Then whatever else names the net's root, which no pid of the
        // net's leads to any more.
        provider_fakes::processes::kill_mentioning(&self.root.path().to_string_lossy());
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
