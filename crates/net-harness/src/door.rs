//! The served door: a running net behind a loopback control socket, for a
//! driver in another process (the terminal journeys, the simulator).
//!
//! [`serve`] starts the topology and returns once it is ready: every
//! daemon's front door answers, every declared link carries traffic and
//! every declared agent has said hello. Only then is the [`Readiness`]
//! published, as one JSON line on the binary's standard output. A driver
//! then sends [`Control`] requests, one JSON value per line, and reads one
//! [`Reply`] line per request, in order.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Mutex, watch};
use tokio::task::JoinHandle;
use uuid::Uuid;

use crate::gate::Faults;
use crate::net::{ClockMode, JournalCut, Net, NetError, NetOptions};
use crate::observe;
use crate::topology::{AccountDecl, AgentDecl, FakeKind, HostDecl, Provider, TierDecl, Topology};

/// A request to the door.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Control {
    Sever {
        a: String,
        b: String,
    },
    Restore {
        a: String,
        b: String,
    },
    Link {
        a: String,
        b: String,
    },
    Trust {
        a: String,
        b: String,
    },
    SetTier {
        account: String,
        tier: TierDecl,
    },
    SignIn {
        host: String,
        account: String,
    },
    /// The host as one set up long ago: setting up dismissed, for its
    /// default profile or the one with this label.
    SetUp {
        host: String,
        #[serde(default)]
        profile: Option<String>,
    },
    /// Approves the browser sign-in showing `code` as `account`, as the
    /// person on the approval page does.
    ApproveSignIn {
        code: String,
        account: String,
    },
    /// Waits for a paired host to offer `host`'s profile its account, and
    /// accepts or declines it.
    AnswerOffer {
        host: String,
        accept: bool,
    },
    /// Waits for a device to ask to pair with `host`, and answers the ask
    /// as the person there does: the device's name and the number both show.
    /// A yes answers once the two are paired, so the other side's person
    /// says yes first.
    AnswerAsk {
        host: String,
        pair: bool,
    },
    /// A person on `host`, signed in, offers its account to the device
    /// paired with it as `to`: a host of the net, or a device outside it by
    /// the name it paired with; without `to`, the one device outside the
    /// net it trusts (the phone). Answers the device's host id.
    OfferSignIn {
        host: String,
        #[serde(default)]
        to: Option<String>,
    },
    /// A person on `from` starts an agent named `name` on `host`, as that
    /// host's client does; answers its id. In-process hosts only.
    Create {
        from: String,
        host: String,
        name: String,
    },
    /// The host's setting up, step by step, and the repositories it keeps.
    Onboarding {
        host: String,
    },
    KillDaemon {
        host: String,
    },
    StopDaemon {
        host: String,
    },
    RestartDaemon {
        host: String,
    },
    Checkpoint {
        host: String,
    },
    Rewind {
        host: String,
        #[serde(default)]
        cuts: Vec<JournalCut>,
    },
    Spawn {
        agent: Box<AgentDecl>,
    },
    Resume {
        agent: String,
        #[serde(default)]
        text: Option<String>,
    },
    Send {
        agent: String,
        text: String,
    },
    SettleAgent {
        agent: String,
    },
    Freeze {
        agent: String,
    },
    Thaw {
        agent: String,
    },
    OpenGate {
        name: String,
    },
    /// A gate in front of the host's LAN listener, for a client to dial in
    /// place of the host; answers its address.
    LanGate {
        host: String,
    },
    /// What that gate does to every datagram from now on.
    LanFaults {
        host: String,
        #[serde(default)]
        delay_ms: u64,
        #[serde(default)]
        loss_percent: u32,
        #[serde(default)]
        jitter_ms: u64,
        #[serde(default)]
        reorder_percent: u32,
        #[serde(default)]
        rate_bytes_per_sec: u64,
    },
    /// A gate in front of the relay's QUIC carrier, for a client outside
    /// the net to dial in the relay's place; answers its address.
    RelayGate {},
    /// The account service turns reports down with `reason` from now on;
    /// none takes them again.
    RefuseReports {
        #[serde(default)]
        reason: Option<String>,
    },
    /// Every report handed to the account service: whose, whether it was
    /// refused, its `report.json`, its files and the files packed in its
    /// dump. Each one's files are written under `dir/<n>/` when given.
    Reports {
        #[serde(default)]
        dir: Option<PathBuf>,
    },
    /// Makes a host's network, or the relay's, bad: every gate its
    /// datagrams cross.
    NetFaults {
        target: String,
        #[serde(default)]
        delay_ms: u64,
        #[serde(default)]
        loss_percent: u32,
        #[serde(default)]
        jitter_ms: u64,
        #[serde(default)]
        reorder_percent: u32,
        #[serde(default)]
        rate_bytes_per_sec: u64,
    },
    /// Drops every datagram on the host's way to the relay, or stops.
    BlockUdp {
        host: String,
        blocked: bool,
    },
    /// Severs a link and restores it on a period until stopped.
    Flap {
        a: String,
        b: String,
        down_ms: u64,
        up_ms: u64,
    },
    /// Stops every flapping link, leaving each restored.
    FlapStop {},
    /// The gate `from` dials to reach `to`'s LAN listener: give it to a
    /// pairing in place of `to`'s address; answers its address.
    PairGate {
        from: String,
        to: String,
    },
    /// Adds a host to the running net.
    AddHost {
        host: Box<HostDecl>,
    },
    RemoveHost {
        host: String,
    },
    /// Two hosts trust each other and link, as a declared link.
    AddLink {
        a: String,
        b: String,
    },
    /// Two hosts forget each other.
    RemoveLink {
        a: String,
        b: String,
    },
    /// An account the relay's cloud knows, starting the relay if none runs.
    AddAccount {
        account: AccountDecl,
    },
    /// Waits until an agent rests: idle or needing the person, nothing
    /// queued; after the input named, when one is.
    Settle {
        agent: String,
        #[serde(default)]
        input: Option<String>,
        #[serde(default)]
        timeout_ms: Option<u64>,
    },
    /// Publishes the build under test on the release feed and has every
    /// supervised host check for it.
    Release {
        version: String,
        #[serde(default)]
        channel: Option<String>,
        #[serde(default)]
        rollout: Option<u8>,
        #[serde(default)]
        broken: bool,
    },
    /// The net as it stands: hosts, agents, links, and the topology that
    /// would start it again.
    Status {},
    Inventory {
        host: String,
    },
    Block {
        host: String,
        agent: String,
    },
    Chat {
        host: String,
        agent: String,
    },
    /// The agent's review as its host holds it: its rounds and its
    /// comments, each with the round it was sent in. In-process hosts only.
    Review {
        host: String,
        agent: String,
    },
    ProviderInput {
        agent: String,
    },
    /// Plays the benchmark chat in the JSON file `chat` into `agent`, whose
    /// script holds its turns with gates named for the agent, the first of
    /// them numbered `first` (`test_chats::Chat::steps_from`). Answers once
    /// its last turn has ended.
    PlayChat {
        agent: String,
        chat: PathBuf,
        #[serde(default)]
        first: usize,
    },
    /// The bytes the in-process link between `a` and `b` has carried, both
    /// ways, since it last came up: what a network between them would.
    LinkCarried {
        a: String,
        b: String,
    },
    Shutdown,
}

/// One reply line: the verb's result or a typed error.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reply {
    Ok(Value),
    Error { kind: ErrorKind, message: String },
}

/// What went wrong, so a driver can tell its own mistake from the net's
/// refusal and from a wait that ran out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    /// The request did not parse or named nothing the net has.
    Invalid,
    /// The net refused: a host down or running, no checkpoint.
    Refused,
    /// An observation did not see its consequence in time.
    Stuck,
    /// The replica block invariant does not hold.
    Violation,
    /// The door is shutting down.
    Closed,
}

/// What a driver needs to reach the net, published once it is ready.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Readiness {
    pub control: SocketAddr,
    pub root: PathBuf,
    pub gates: PathBuf,
    pub hosts: Vec<ReadyHost>,
    pub agents: Vec<ReadyAgent>,
    /// The account service a client signs in to, when the topology has a
    /// relay: an opaque session token `amux_session-<account>` is its login.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cloud_url: Option<String>,
    /// The relay's plaintext TCP carrier, for a client outside the net.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relay_tcp: Option<SocketAddr>,
    /// The relay's QUIC carrier, for a client outside the net, which trusts
    /// it by `relay_root`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relay_quic: Option<SocketAddr>,
    /// The relay's self-signed certificate, DER as hex.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relay_root: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReadyHost {
    pub name: String,
    pub host_id: Uuid,
    pub profile: Uuid,
    pub front_door: PathBuf,
    pub config: PathBuf,
    /// The host's own directory: its installation, provider commands and,
    /// for a process host, its logs.
    #[serde(default)]
    pub dir: PathBuf,
    #[serde(default)]
    pub process: bool,
    #[serde(default)]
    pub supervised: bool,
    #[serde(default)]
    pub provider: Provider,
    #[serde(default)]
    pub up: bool,
    /// The port its LAN listener answers on, when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lan_port: Option<u16>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReadyAgent {
    pub name: String,
    pub host: String,
    pub id: Uuid,
    pub kind: FakeKind,
    #[serde(default)]
    pub provider: Provider,
}

#[derive(Debug, thiserror::Error)]
pub enum ServeError {
    #[error("starting the net: {0}")]
    Net(#[from] NetError),
    #[error("binding the control socket: {0}")]
    Bind(std::io::Error),
}

/// A net being served.
pub struct Served {
    pub readiness: Readiness,
    net: Arc<Mutex<Option<Net>>>,
    flaps: Flaps,
    closed: watch::Receiver<bool>,
    accept: JoinHandle<()>,
}

/// The links being cut and restored on a period, by their ends.
type Flaps = Arc<std::sync::Mutex<std::collections::BTreeMap<(String, String), JoinHandle<()>>>>;

/// Starts `topology` on wall time and serves its door on `door`.
pub async fn serve(topology: Topology, door: SocketAddr) -> Result<Served, ServeError> {
    serve_with(
        topology,
        door,
        NetOptions {
            clock: ClockMode::Wall,
            ..NetOptions::default()
        },
    )
    .await
}

pub async fn serve_with(
    topology: Topology,
    door: SocketAddr,
    options: NetOptions,
) -> Result<Served, ServeError> {
    let listener = TcpListener::bind(door).await.map_err(ServeError::Bind)?;
    let control = listener.local_addr().map_err(ServeError::Bind)?;
    let net = Net::start_with(topology, options).await?;
    let readiness = readiness(&net, control)?;
    let net = Arc::new(Mutex::new(Some(net)));
    let flaps = Flaps::default();
    let (close, closed) = watch::channel(false);
    let close = Arc::new(close);
    let accept = tokio::spawn({
        let (net, flaps) = (net.clone(), flaps.clone());
        async move {
            let mut closing = close.subscribe();
            loop {
                tokio::select! {
                    accepted = listener.accept() => {
                        let Ok((stream, _)) = accepted else { return };
                        tokio::spawn(connection(stream, net.clone(), flaps.clone(), close.clone()));
                    }
                    _ = closing.wait_for(|closed| *closed) => return,
                }
            }
        }
    });
    Ok(Served {
        readiness,
        net,
        flaps,
        closed,
        accept,
    })
}

impl Served {
    /// Resolves once a driver has sent Shutdown.
    pub async fn closed(&mut self) {
        let _ = self.closed.wait_for(|closed| *closed).await;
    }

    /// Stops serving and shuts the net down.
    pub async fn shutdown(self) -> Result<(), NetError> {
        self.accept.abort();
        let _ = self.accept.await;
        for (_, flap) in std::mem::take(&mut *self.flaps.lock().unwrap()) {
            flap.abort();
        }
        let net = self.net.lock().await.take();
        match net {
            Some(net) => net.shutdown().await,
            None => Ok(()),
        }
    }
}

fn readiness(net: &Net, control: SocketAddr) -> Result<Readiness, NetError> {
    let mut hosts = Vec::new();
    for name in net.host_names() {
        let info = net.host(&name)?;
        let decl = net
            .topology()
            .hosts
            .iter()
            .find(|host| host.name == name)
            .cloned()
            .unwrap_or_default();
        hosts.push(ReadyHost {
            name: info.name.clone(),
            host_id: info.host_id,
            profile: info.profile,
            front_door: info.front_door.clone(),
            config: info.config.clone(),
            dir: info.dir.clone(),
            process: info.process,
            supervised: decl.supervised,
            provider: decl.provider,
            up: net.is_up(&name),
            lan_port: std::fs::read_to_string(
                node::profile_dir(&info.data_dir, info.profile).join(node::LAN_PORT_FILE),
            )
            .ok()
            .and_then(|text| text.trim().parse().ok()),
        });
    }
    Ok(Readiness {
        control,
        root: net.root().to_owned(),
        gates: net.gates(),
        hosts,
        agents: net
            .agents()
            .map(|agent| ReadyAgent {
                name: agent.name.clone(),
                host: agent.host.clone(),
                id: agent.id,
                kind: agent.kind,
                provider: agent.provider,
            })
            .collect(),
        cloud_url: net.relay().ok().map(|relay| relay.client_url().to_owned()),
        relay_tcp: net.relay().ok().map(|relay| relay.tcp()),
        relay_quic: net.relay().ok().map(|relay| relay.quic()),
        relay_root: net.relay().ok().map(|relay| {
            relay
                .quic_root()
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect()
        }),
    })
}

/// One driver's connection: requests answered one at a time, in order.
async fn connection(
    stream: TcpStream,
    net: Arc<Mutex<Option<Net>>>,
    flaps: Flaps,
    close: Arc<watch::Sender<bool>>,
) {
    let (read, mut write) = stream.into_split();
    let mut lines = BufReader::new(read).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        if line.trim().is_empty() {
            continue;
        }
        let (reply, shutting_down) = match serde_json::from_str::<Control>(&line) {
            Ok(Control::Flap {
                a,
                b,
                down_ms,
                up_ms,
            }) => (flap(&net, &flaps, a, b, down_ms, up_ms).await, false),
            Ok(Control::FlapStop {}) => (flap_stop(&net, &flaps).await, false),
            Ok(Control::Shutdown) => {
                for (_, flap) in std::mem::take(&mut *flaps.lock().unwrap()) {
                    flap.abort();
                }
                let taken = net.lock().await.take();
                let reply = match taken {
                    Some(net) => match net.shutdown().await {
                        Ok(()) => Reply::Ok(json!("shut down")),
                        Err(error) => refusal(&error),
                    },
                    None => closed(),
                };
                (reply, true)
            }
            Ok(control) => {
                let mut guard = net.lock().await;
                let reply = match guard.as_mut() {
                    Some(net) => match dispatch(net, control).await {
                        Ok(value) => Reply::Ok(value),
                        Err(error) => refusal(&error),
                    },
                    None => closed(),
                };
                (reply, false)
            }
            Err(error) => (
                Reply::Error {
                    kind: ErrorKind::Invalid,
                    message: format!("not a control request: {error}"),
                },
                false,
            ),
        };
        let mut text = serde_json::to_string(&reply).expect("a reply serializes");
        text.push('\n');
        if write.write_all(text.as_bytes()).await.is_err() {
            return;
        }
        if shutting_down {
            close.send_replace(true);
            return;
        }
    }
}

/// Starts cutting the link between `a` and `b` for `down_ms` and restoring
/// it for `up_ms`, over and over, until stopped: a connection that keeps
/// dropping. The first cut happens before this answers.
async fn flap(
    net: &Arc<Mutex<Option<Net>>>,
    flaps: &Flaps,
    a: String,
    b: String,
    down_ms: u64,
    up_ms: u64,
) -> Reply {
    if down_ms == 0 || up_ms == 0 {
        return Reply::Error {
            kind: ErrorKind::Invalid,
            message: "a flap needs a down and an up period".to_owned(),
        };
    }
    // The net is held only to cut the link and take what flips it: a
    // request holding the net for minutes (a wait on a real agent) must not
    // hold a two-second cut for as long.
    let mut flip = {
        let mut guard = net.lock().await;
        let Some(held) = guard.as_mut() else {
            return closed();
        };
        match held.flap_link(&a, &b) {
            Ok(flip) => flip,
            Err(error) => return refusal(&error),
        }
    };
    let task = tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_millis(down_ms)).await;
            flip.restore().await;
            tokio::time::sleep(Duration::from_millis(up_ms)).await;
            flip.cut();
        }
    });
    if let Some(earlier) = flaps
        .lock()
        .unwrap()
        .insert(crate::topology::link_key(&a, &b), task)
    {
        earlier.abort();
    }
    Reply::Ok(json!({
        "installed": format!("link {a} - {b} flapping: {down_ms} ms down, {up_ms} ms up"),
    }))
}

/// Stops every flap and restores each link, so none is left cut.
async fn flap_stop(net: &Arc<Mutex<Option<Net>>>, flaps: &Flaps) -> Reply {
    let stopped: Vec<(String, String)> = {
        let mut flaps = flaps.lock().unwrap();
        let stopped = flaps.keys().cloned().collect();
        for (_, flap) in std::mem::take(&mut *flaps) {
            flap.abort();
        }
        stopped
    };
    let mut guard = net.lock().await;
    let Some(held) = guard.as_mut() else {
        return closed();
    };
    for (a, b) in &stopped {
        if let Err(error) = held.restore_link(a, b).await {
            return refusal(&error);
        }
    }
    Reply::Ok(json!({
        "installed": if stopped.is_empty() {
            "nothing was flapping".to_owned()
        } else {
            format!(
                "stopped flapping and restored {}",
                stopped
                    .iter()
                    .map(|(a, b)| format!("{a} - {b}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        },
    }))
}

fn closed() -> Reply {
    Reply::Error {
        kind: ErrorKind::Closed,
        message: "the net has shut down".to_owned(),
    }
}

fn refusal(error: &NetError) -> Reply {
    let kind = match error {
        NetError::NoHost(_)
        | NetError::NoAgent(_)
        | NetError::AgentExists(_)
        | NetError::NoLink(..)
        | NetError::Topology(_) => ErrorKind::Invalid,
        NetError::Stuck(_) => ErrorKind::Stuck,
        NetError::Block(_) => ErrorKind::Violation,
        _ => ErrorKind::Refused,
    };
    Reply::Error {
        kind,
        message: error.to_string(),
    }
}

/// Runs one verb against the net.
pub async fn dispatch(net: &mut Net, control: Control) -> Result<Value, NetError> {
    let value = |ack| serde_json::to_value(ack).expect("an ack serializes");
    Ok(match control {
        Control::Sever { a, b } => value(net.sever_link(&a, &b)?),
        Control::Restore { a, b } => value(net.restore_link(&a, &b).await?),
        Control::Link { a, b } => {
            net.host(&a)?;
            net.host(&b)?;
            json!({ "up": net.link_up(&a, &b).await })
        }
        Control::Trust { a, b } => value(net.trust(&a, &b).await?),
        Control::SetTier { account, tier } => value(net.set_tier(&account, tier).await?),
        Control::SignIn { host, account } => value(net.sign_in(&host, &account).await?),
        Control::SetUp { host, profile } => value(net.set_up(&host, profile.as_deref()).await?),
        Control::ApproveSignIn { code, account } => value(net.approve_sign_in(&code, &account)?),
        Control::AnswerOffer { host, accept } => {
            let (offer, profile) = net.answer_offer(&host, accept).await?;
            json!({
                "from": offer.host_name,
                "email": offer.email,
                "signed_in_as": profile.email,
            })
        }
        Control::AnswerAsk { host, pair } => {
            let ask = net.answer_ask(&host, pair).await?;
            json!({
                "from": ask.peer.map(|peer| peer.name),
                "number": format!("{:06}", ask.number),
            })
        }
        Control::OfferSignIn { host, to } => {
            let peer = net.offer_sign_in(&host, to.as_deref()).await?;
            json!({ "host_id": Uuid::from_slice(&peer.host_id).unwrap_or_default() })
        }
        Control::Create { from, host, name } => {
            let agent = net.create_from(&from, &host, &name).await?;
            json!({ "id": Uuid::from_slice(&agent.agent_id).unwrap_or_default() })
        }
        Control::Onboarding { host } => {
            let (onboarding, settings) = net.onboarding(&host).await?;
            let steps: serde_json::Map<String, Value> = onboarding
                .steps
                .iter()
                .map(|step| {
                    (
                        step.id().as_str_name().to_owned(),
                        json!(step.state().as_str_name()),
                    )
                })
                .collect();
            json!({
                "steps": steps,
                "dismissed": onboarding.dismissed,
                // The repositories its config file pins, which PinFolder
                // writes and no setting carries.
                "repositories": settings::InstallationConfig::from_file(&net.host(&host)?.config)
                    .map(|config| config.repositories())
                    .unwrap_or_default(),
                "telemetry": settings.telemetry,
                "auto_reports": settings.auto_reports,
                "keep_awake": settings.keep_awake,
            })
        }
        Control::KillDaemon { host } => value(net.kill_daemon(&host).await?),
        Control::StopDaemon { host } => value(net.stop_daemon(&host).await?),
        Control::RestartDaemon { host } => {
            if net.is_up(&host) {
                net.kill_daemon(&host).await?;
            }
            value(net.restart_daemon(&host).await?)
        }
        Control::Checkpoint { host } => value(net.checkpoint_host(&host).await?),
        Control::Rewind { host, cuts } => value(net.rewind_host(&host, &cuts).await?),
        Control::Spawn { agent } => {
            let spawned = net.spawn(*agent).await?;
            json!({ "id": Uuid::from_slice(&spawned.agent_id).unwrap_or_default() })
        }
        Control::Resume { agent, text } => {
            let resumed = net.resume(&agent, text.as_deref()).await?;
            json!({ "incarnation": resumed.incarnation })
        }
        Control::Send { agent, text } => {
            let kind = net.agent(&agent)?.kind;
            let id = Uuid::new_v4();
            let verdict = net
                .input(&agent, crate::net::prompt(kind, id.as_bytes(), &text))
                .await?;
            json!({ "verdict": format!("{:?}", verdict.of), "input_id": hex(id.as_bytes()) })
        }
        Control::SettleAgent { agent } => value(net.close_agent(&agent).await?),
        Control::Freeze { agent } => value(net.freeze(&agent)?),
        Control::Thaw { agent } => value(net.thaw(&agent)?),
        Control::OpenGate { name } => value(net.open_gate(&name)?),
        Control::LanGate { host } => json!({ "addr": net.lan_gate(&host).await?.to_string() }),
        Control::LanFaults {
            host,
            delay_ms,
            loss_percent,
            jitter_ms,
            reorder_percent,
            rate_bytes_per_sec,
        } => value(net.set_lan_faults(
            &host,
            faults(
                delay_ms,
                loss_percent,
                jitter_ms,
                reorder_percent,
                rate_bytes_per_sec,
            ),
        )?),
        Control::RelayGate {} => json!({ "addr": net.relay_gate().await?.to_string() }),
        Control::RefuseReports { reason } => {
            net.relay()?.refuse_reports(reason);
            json!({})
        }
        Control::Reports { dir } => {
            let reports = net.relay()?.reports();
            let mut listed = Vec::new();
            for (n, report) in reports.iter().enumerate() {
                if let Some(dir) = &dir {
                    let dir = dir.join((n + 1).to_string());
                    std::fs::create_dir_all(&dir)?;
                    for (name, bytes) in &report.files {
                        std::fs::write(dir.join(name), bytes)?;
                    }
                }
                let header = report
                    .file("report.json")
                    .map(|bytes| serde_json::from_slice::<Value>(bytes).unwrap_or_default());
                listed.push(json!({
                    "account": report.account,
                    "refused": report.refused,
                    "files": report.files.iter().map(|(name, _)| name).collect::<Vec<_>>(),
                    "report_json": header,
                    "dump_files": report.file(node::DUMP_ARCHIVE).map(packed_files),
                }));
            }
            json!({ "reports": listed })
        }
        Control::NetFaults {
            target,
            delay_ms,
            loss_percent,
            jitter_ms,
            reorder_percent,
            rate_bytes_per_sec,
        } => value(net.set_net_faults(
            &target,
            faults(
                delay_ms,
                loss_percent,
                jitter_ms,
                reorder_percent,
                rate_bytes_per_sec,
            ),
        )?),
        Control::BlockUdp { host, blocked } => value(net.block_udp(&host, blocked)?),
        Control::Flap { .. } | Control::FlapStop {} => {
            unreachable!("the connection handles flaps")
        }
        Control::PairGate { from, to } => json!({ "addr": net.pair_gate(&from, &to)?.to_string() }),
        Control::AddHost { host } => value(net.add_host(*host).await?),
        Control::RemoveHost { host } => value(net.remove_host(&host).await?),
        Control::AddLink { a, b } => value(net.add_link(&a, &b).await?),
        Control::RemoveLink { a, b } => value(net.remove_link(&a, &b).await?),
        Control::AddAccount { account } => value(net.add_account(account).await?),
        Control::Settle {
            agent,
            input,
            timeout_ms,
        } => {
            let patience = match timeout_ms {
                Some(ms) => Duration::from_millis(ms),
                None => net.patience_of(&agent)?,
            };
            if let Some(input) = input {
                let bytes = unhex(&input).ok_or_else(|| NetError::Host {
                    host: agent.clone(),
                    error: format!("{input:?} is not an input id in hex"),
                })?;
                net.input_settled_within(&agent, &bytes, patience).await?;
            }
            net.settle_within(&agent, patience).await?;
            json!({ "installed": format!("{agent} is at rest") })
        }
        Control::Release {
            version,
            channel,
            rollout,
            broken,
        } => value(
            net.publish_release(
                &version,
                channel.as_deref().unwrap_or("stable"),
                rollout,
                broken,
            )
            .await?,
        ),
        Control::Status {} => {
            let control = "0.0.0.0:0".parse().expect("an address");
            let mut status =
                serde_json::to_value(readiness(net, control)?).expect("readiness serializes");
            status["topology"] = serde_json::to_value(net.topology()).expect("a topology");
            if let Some(object) = status.as_object_mut() {
                object.remove("control");
            }
            status
        }
        Control::Inventory { host } => {
            let mut inventory = net.observe_inventory(&host).await?;
            let events = inventory
                .observe_until(observe::inventory_caught_up, observe::PATIENCE)
                .await?;
            // The hosts beside the agents, with their trust: a client
            // shows only the agents of hosts it trusts, and the inventory
            // also keeps rows a host it no longer trusts left behind.
            let hosts: Vec<Value> = observe::inventory_hosts(events)
                .iter()
                .map(|host| {
                    json!({
                        "name": host.name(),
                        "id": Uuid::from_slice(host.host_id()).unwrap_or_default(),
                        "trust": if host.trusted().is_some() { "TRUSTED" } else { "CANDIDATE" },
                        "presence": match host.reach() {
                            Some(wire::trusted::Reach::Here(_) | wire::trusted::Reach::Online(_)) | None => "ONLINE",
                            Some(wire::trusted::Reach::Away(_)) => "AWAY",
                            Some(wire::trusted::Reach::Offline(_)) => "OFFLINE",
                            Some(wire::trusted::Reach::Asleep(_)) => "ASLEEP",
                        },
                        // The agents the host's entry offers to start, by
                        // provider id: a host lists each ACP agent its
                        // config adds only once it has asked it.
                        "providers": host
                            .providers
                            .iter()
                            .map(|offered| offered.provider.clone())
                            .collect::<Vec<_>>(),
                    })
                })
                .collect();
            let agents: Vec<Value> = observe::inventory_agents(events)
                .iter()
                .map(|agent| {
                    json!({
                        "name": agent.name,
                        "id": Uuid::from_slice(&agent.agent_id).unwrap_or_default(),
                        "host_id": Uuid::from_slice(&agent.host_id).unwrap_or_default(),
                        "lifecycle": agent.lifecycle,
                        "filing": agent.filing,
                        "unseenTurn": agent.unseen_turn,
                        "phase": agent.phase() as i32,
                        "folder": agent.folder,
                        "branch": agent.git().and_then(|git| git.branch.clone()),
                        "kind": agent.kind().as_str_name().trim_start_matches("KIND_"),
                        "provider": agent.provider,
                        "lifecycle_name": agent.lifecycle().as_str_name().trim_start_matches("LIFECYCLE_"),
                        "phase_name": agent.phase().as_str_name().trim_start_matches("PHASE_"),
                        "working_on": agent.working_on(),
                        "incarnation": agent.incarnation,
                        "exit_cause": (agent.lifecycle() == wire::Lifecycle::Exited)
                            .then(|| agent.exit_cause().as_str_name().trim_start_matches("EXIT_CAUSE_").to_owned()),
                        "exit_detail": agent.exit_words(),
                        "title": agent.title(),
                        // A provider subagent's own id at its provider,
                        // which a stop of it names.
                        "native_child": agent.native.as_ref().map(|native| native.provider_child_id.clone()),
                    })
                })
                .collect();
            json!({ "agents": agents, "hosts": hosts })
        }
        Control::Block { host, agent } => {
            net.assert_block_invariant(&host, &agent).await?;
            json!("holds")
        }
        Control::Chat { host, agent } => {
            // Everything the host holds of the chat: a tail long enough for
            // any journey, read to its first CaughtUp, with each turn in it
            // opened for the work its fold leaves out.
            // An agent a client created has no declared name: its id.
            let (mut chat, id) = match Uuid::parse_str(&agent) {
                Ok(id) if net.agent(&agent).is_err() => {
                    (net.observe_id(&host, &agent, id, 1_000).await?, id)
                }
                _ => (
                    net.observe(&host, &agent, 1_000).await?,
                    net.agent(&agent)?.id,
                ),
            };
            let events = chat
                .observe_until(observe::caught_up, observe::PATIENCE)
                .await?;
            let mut items: Vec<Value> = Vec::new();
            let mut phase = Value::Null;
            let mut model = Value::Null;
            let mut asks = Value::Array(Vec::new());
            let mut turns = Vec::new();
            let keep = |items: &mut Vec<Value>, item: &wire::Item| {
                items.retain(|held| held["key"] != item.key.as_str());
                items.push(json!({
                    "key": item.key,
                    "order": item.order,
                    "text": item.text,
                    "input_id": hex(&item.input_id),
                    "attachments": item.attachments.iter().map(attachment).collect::<Vec<_>>(),
                    "body": item_body(item),
                }));
            };
            for event in events {
                match &event.of {
                    Some(wire::session_event::Of::Item(item)) => keep(&mut items, item),
                    Some(wire::session_event::Of::Turn(entry)) => {
                        for item in &entry.shown {
                            keep(&mut items, item);
                        }
                        turns.extend(entry.turn.as_ref().map(|turn| turn.id));
                    }
                    Some(wire::session_event::Of::Snapshot(snapshot)) => {
                        phase = json!(snapshot.phase().as_str_name().trim_start_matches("PHASE_"));

                        model = json!(running_model(snapshot));
                        asks = json!(pending_asks(snapshot));
                    }
                    _ => {}
                }
            }
            turns.sort_unstable();
            turns.dedup();
            let sessions = net.person(&host).await?.sessions();
            for turn in turns {
                let mut after_order = 0;
                loop {
                    let page = sessions
                        .list_items(id.as_bytes(), turn, after_order, 500)
                        .await?;
                    for item in &page.items {
                        after_order = item.order;
                        keep(&mut items, item);
                    }
                    if page.done || page.items.is_empty() {
                        break;
                    }
                }
            }
            items.sort_by_key(|item| item["order"].as_u64());
            json!({ "items": items, "phase": phase, "model": model, "asks": asks })
        }
        Control::Review { host, agent } => {
            let id = net.agent(&agent)?.id;
            let stored = net
                .runtime(&host)?
                .read_store(move |store| store.review(id.as_bytes()))
                .await
                .map_err(|_| NetError::Down(host.clone()))?
                .map_err(|error| NetError::Host {
                    host: host.clone(),
                    error: error.to_string(),
                })?;
            match stored {
                None => Value::Null,
                Some(review) => json!({
                    "id": hex(&review.id),
                    "rounds": review.rounds.iter().map(|round| json!({
                        "n": round.n,
                        "snapshot": round.snapshot,
                    })).collect::<Vec<_>>(),
                    "comments": review.comments.iter().map(|comment| json!({
                        "id": hex(&comment.id),
                        "path": comment.anchor.path,
                        "commit": comment.anchor.commit,
                        "lines": [comment.anchor.start, comment.anchor.end],
                        "text": comment.text,
                        "round": comment.round,
                    })).collect::<Vec<_>>(),
                }),
            }
        }
        Control::ProviderInput { agent } => json!({ "lines": net.provider_input(&agent)? }),
        Control::PlayChat { agent, chat, first } => {
            let text = std::fs::read_to_string(&chat)?;
            let chat: test_chats::Chat =
                serde_json::from_str(&text).map_err(|error| NetError::Host {
                    host: agent.clone(),
                    error: format!("reading {}: {error}", chat.display()),
                })?;
            value(net.play_chat(&agent, &chat, &agent, first).await?)
        }
        Control::LinkCarried { a, b } => {
            json!({ "bytes": net.link_carried(&a, &b).ok_or_else(|| NetError::NoLink(a.clone(), b.clone()))? })
        }
        Control::Shutdown => unreachable!("the connection handles shutdown"),
    })
}

/// The model a snapshot says the agent runs.
fn running_model(snapshot: &wire::Snapshot) -> Option<String> {
    snapshot.settings().model.clone()
}

/// What an item is, as its per-kind body decodes, shortened: enough to
/// tell a tool call from an ask's record from a plan when comparing the
/// host's record with what a client draws.
fn item_body(item: &wire::Item) -> String {
    use prost::Message;
    let body = item.body.as_slice();
    let text = match wire::Kind::try_from(item.kind) {
        Ok(wire::Kind::Claude) => {
            wire::ClaudeItem::decode(body).map(|item| format!("{:?}", item.kind))
        }
        Ok(wire::Kind::Codex) => {
            wire::CodexItem::decode(body).map(|item| format!("{:?}", item.kind))
        }
        Ok(wire::Kind::Acp) => wire::AcpItem::decode(body).map(|item| format!("{:?}", item.kind)),
        _ => return String::new(),
    }
    .unwrap_or_else(|error| format!("undecodable: {error}"));
    shorten(text, 600)
}

/// The asks waiting on a person, each as its body decodes.
fn pending_asks(snapshot: &wire::Snapshot) -> Vec<String> {
    use prost::Message;
    let body = snapshot.body.as_slice();
    let asks: Vec<String> = match wire::Kind::try_from(snapshot.kind) {
        Ok(wire::Kind::Claude) => wire::ClaudeSnapshot::decode(body)
            .map(|snapshot| snapshot.asks.iter().map(|ask| format!("{ask:?}")).collect())
            .unwrap_or_default(),
        Ok(wire::Kind::Codex) => wire::CodexSnapshot::decode(body)
            .map(|snapshot| snapshot.asks.iter().map(|ask| format!("{ask:?}")).collect())
            .unwrap_or_default(),
        Ok(wire::Kind::Acp) => wire::AcpSnapshot::decode(body)
            .map(|snapshot| snapshot.asks.iter().map(|ask| format!("{ask:?}")).collect())
            .unwrap_or_default(),
        _ => Vec::new(),
    };
    asks.into_iter().map(|ask| shorten(ask, 1_200)).collect()
}

fn shorten(mut text: String, most: usize) -> String {
    if text.len() > most {
        let mut cut = most;
        while !text.is_char_boundary(cut) {
            cut -= 1;
        }
        text.truncate(cut);
        text.push_str(" …");
    }
    text
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    text.len()
        .is_multiple_of(2)
        .then(|| {
            (0..text.len())
                .step_by(2)
                .map(|at| u8::from_str_radix(text.get(at..at + 2)?, 16).ok())
                .collect()
        })
        .flatten()
}

fn faults(
    delay_ms: u64,
    loss_percent: u32,
    jitter_ms: u64,
    reorder_percent: u32,
    rate_bytes_per_sec: u64,
) -> Faults {
    Faults {
        loss_percent,
        delay: Duration::from_millis(delay_ms),
        jitter: Duration::from_millis(jitter_ms),
        reorder_percent,
        rate_bytes_per_sec,
    }
}

/// An attachment as a journey checks it: what it is, its name, and the
/// bytes or the hash that identify its content. A sent review is text the
/// agent reads, with the review it closes beside it: the review's id, the
/// round, the snapshot and the ids of the comments it sends.
fn attachment(attachment: &wire::Attachment) -> Value {
    use wire::attachment::Of;
    let blob = |kind: &str, blob: &wire::BlobRef| {
        json!({
            "kind": kind,
            "name": blob.name,
            "mime": blob.mime,
            "size": blob.size,
            "width": blob.width,
            "height": blob.height,
            "hash": hex(&blob.hash),
        })
    };
    match &attachment.of {
        Some(Of::Image(image)) => blob("image", image),
        Some(Of::File(file)) => blob("file", file),
        Some(Of::Text(text)) => {
            let mut observed = json!({ "kind": "text", "name": text.name, "text": text.text });
            if let Some(review) = attachment.review.clone() {
                observed["review"] = json!({
                    "id": hex(&review.review_id),
                    "round": review.round,
                    "comments": review.comments.iter().map(|comment| hex(&comment.id)).collect::<Vec<_>>(),
                });
            }
            observed
        }
        Some(Of::Page(page)) => json!({
            "kind": "page",
            "url": page.url,
            "title": page.title,
            "comments": page.comments.iter().map(|comment| {
                let element = comment.element.clone().unwrap_or_default();
                json!({
                    "text": comment.text,
                    "selector": element.selector,
                    "element": element.text,
                    "source": element.source,
                    "quote": comment.quote,
                    "image": comment.image.as_ref().map(|image| hex(&image.hash)),
                })
            }).collect::<Vec<_>>(),
        }),
        // No content, or a kind a journey does not check.
        _ => json!({ "kind": "none" }),
    }
}

/// The names of the files a report's packed dump holds.
fn packed_files(archive: &[u8]) -> Vec<String> {
    use prost::Message as _;
    zstd::stream::decode_all(archive)
        .ok()
        .and_then(|packed| wire::DumpPart::decode(packed.as_slice()).ok())
        .map(|part| part.files.into_iter().map(|file| file.name).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::topology::{HostDecl, Topology};

    /// A request can hold the net for minutes (a wait on a real agent); the
    /// flap's periods go on regardless.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_flap_flips_while_a_request_holds_the_net() {
        let mut started = Net::start_with(Topology::new(), crate::NetOptions::default())
            .await
            .unwrap();
        for name in ["desk", "laptop"] {
            started
                .add_host(HostDecl {
                    name: name.to_owned(),
                    ..HostDecl::default()
                })
                .await
                .unwrap();
        }
        started.add_link("desk", "laptop").await.unwrap();
        let net = Arc::new(Mutex::new(Some(started)));
        let flaps = Flaps::default();
        let reply = flap(&net, &flaps, "desk".into(), "laptop".into(), 300, 300).await;
        assert!(matches!(reply, Reply::Ok(_)));

        // Held as a long request holds it, and read only through that hold.
        let held = net.lock().await;
        let held = held.as_ref().unwrap();
        let mut seen = std::collections::BTreeSet::new();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
        while seen.len() < 2 && tokio::time::Instant::now() < deadline {
            seen.insert(held.link_up("desk", "laptop").await);
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(
            seen.len(),
            2,
            "the link went both down and up while the net was held"
        );
        for (_, task) in std::mem::take(&mut *flaps.lock().unwrap()) {
            task.abort();
        }
    }
}
