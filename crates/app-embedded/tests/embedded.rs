//! The embedded runtime against served hosts: it pairs with a desk by the
//! code the desk shows, holds the desk's agents as replica rows a chat reads
//! in process, switches its source policy, and signs in to an account whose
//! relay links it to the account's hosts. Every account is a profile of the
//! one installation, which the daemon's registry creates, binds and
//! deletes.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Condvar, Mutex};

use app_core::composer::ComposerAct;
use app_core::kit::{ChatId, Effect, Handed as _, HostNews, Words};
use app_core::message::MessageAct;
use app_core::{
    Act, ChatPane, ChatProblem, ComposerWait, DevicePlace, FleetCard, PairEnd, RowKind, ScreenMoved,
};
use app_driver::{Changes, Driver, Runner, Wake, Woken};
use app_embedded::{Cores, EdgeOverrides, EmbeddedRuntime, ProfileId, StartConfig};
use app_phone::{
    PhoneConfig, PhoneCore, PhoneFrame, PhoneIntent, PhonePage, PhonePart, PhoneScreen,
};
use app_values::{
    AccountBinding, BillingInterval, Found, HostProvider, HostView, PaywallFrom, ProfileView,
    RelayLink, UsageEvent,
};
use client::{Surface, SystemClock};
use futures_util::StreamExt as _;
use net_harness::pairing::{Shown, YES, link_at};
use net_harness::{AgentDecl, FakeKind, HostDecl, Net, Relay, Topology};
use node::SourcePolicy;
use patience::{PATIENCE, until};
use provider_fakes::script::Step;
use tokio::sync::mpsc;
use ui_state::{AgentKey, Composer, Connection, FleetMsg, FleetState};

fn text(text: &str) -> Step {
    Step::Text {
        chunks: vec![text.to_owned()],
    }
}

fn worker() -> AgentDecl {
    AgentDecl::new("worker", "desk")
        .kind(FakeKind::Claude)
        .steps(vec![
            text("turn one"),
            Step::TurnEnd,
            text("answered from the phone"),
            Step::TurnEnd,
            text("answered after the phone came back"),
            Step::TurnEnd,
        ])
        .prompt("go")
}

fn config(dir: &std::path::Path) -> StartConfig {
    StartConfig {
        data_dir: dir.join("data").to_string_lossy().into_owned(),
        device_name: "phone".into(),
        log_path: None,
        discovery_scope: String::new(),
        lan: true,
        lan_bind: None,
        relay_tcp: None,
        relay_quic: None,
        relay_root: None,
        telemetry: true,
        auto_reports: false,
    }
}

/// The app's queue, as a thread of the test's: the cores step there,
/// whenever they ring, and nowhere else.
fn queue() -> Cores {
    let rang = Arc::new((Mutex::new(false), Condvar::new()));
    let ringing = rang.clone();
    let cores = Cores::new(move || {
        *ringing.0.lock().unwrap() = true;
        ringing.1.notify_all();
    });
    let stepping = cores.clone();
    std::thread::Builder::new()
        .name("app-queue".to_owned())
        .spawn(move || {
            loop {
                let mut rung = rang
                    .1
                    .wait_while(rang.0.lock().unwrap(), |rung| !*rung)
                    .unwrap();
                *rung = false;
                drop(rung);
                stepping.step();
            }
        })
        .unwrap();
    cores
}

fn loopback() -> EdgeOverrides {
    EdgeOverrides {
        lan_bind: ([127, 0, 0, 1], 0).into(),
        ..EdgeOverrides::default()
    }
}

struct App {
    profile: ProfileId,
    local_host: Vec<u8>,
    client: client::Client,
    runner: Arc<Runner<PhoneCore>>,
    screen: Option<PhoneScreen>,
    kept: HashMap<String, Option<Vec<u8>>>,
    moved: mpsc::UnboundedReceiver<()>,
    core: Option<std::thread::JoinHandle<()>>,
    fleet: Arc<Mutex<FleetState>>,
    fleet_task: tokio::task::JoinHandle<()>,
}

impl App {
    async fn open(embedded: &EmbeddedRuntime, profile: ProfileId) -> App {
        let client = embedded.node(profile).unwrap();
        let local_host = embedded.host_id(profile).unwrap();
        let installation = embedded.installation().unwrap();
        let driver = Driver::new(
            installation,
            tokio::runtime::Handle::current(),
            Arc::new(SystemClock),
            Wake::new(),
        );
        let runner = Arc::new(Runner::<PhoneCore>::start(
            [0; 32],
            PhoneConfig::iphone(),
            driver,
        ));
        let (say, moved) = mpsc::unbounded_channel();
        let say_core = say.clone();
        let stepped = runner.clone();
        let core = std::thread::Builder::new()
            .name("phone-core".to_owned())
            .spawn(move || {
                while stepped.wait_wake(-1) != Woken::Stopped {
                    if stepped.pump() && say_core.send(()).is_err() {
                        return;
                    }
                }
            })
            .unwrap();
        let fleet = Arc::new(Mutex::new(FleetState::new()));
        let fleet_state = fleet.clone();
        let fleet_client = client.clone();
        let fleet_task = tokio::spawn(async move {
            let Ok(mut stream) = fleet_client.inventory().subscribe().await else {
                return;
            };
            fleet_state
                .lock()
                .unwrap()
                .update(FleetMsg::Connection(Connection::Live));
            while let Some(Ok(event)) = stream.next().await {
                fleet_state
                    .lock()
                    .unwrap()
                    .update(FleetMsg::Event(Box::new(event)));
                if say.send(()).is_err() {
                    return;
                }
            }
        });
        let mut app = App {
            profile,
            local_host,
            client,
            runner,
            screen: None,
            kept: HashMap::new(),
            moved,
            core: Some(core),
            fleet,
            fleet_task,
        };
        let initial = app.runner.take();
        app.apply(initial);
        app.eventually("the profile's fleet loaded", |app| {
            app.screen
                .as_ref()
                .and_then(|screen| screen.pages.fleet.as_ref())
                .is_some_and(|list| list.profile.0 == profile.as_bytes())
        })
        .await;
        app
    }

    fn apply(&mut self, changes: Changes<ScreenMoved<PhoneFrame, PhonePart>>) {
        self.screen = PhoneScreen::apply(self.screen.take(), changes.screen);
        for effect in changes.effects {
            match effect {
                Effect::Keep { name, bytes } => {
                    self.kept.insert(name, bytes);
                }
                Effect::ReadKept { name } => {
                    let bytes = self.kept.get(&name).cloned().flatten();
                    self.runner.kept(name, bytes);
                }
                _ => {}
            }
        }
    }

    fn drain(&mut self) {
        while self.moved.try_recv().is_ok() {}
        let changes = self.runner.take();
        self.apply(changes);
    }

    fn send(&mut self, intent: impl Into<PhoneIntent>) {
        let changes = self.runner.send(intent.into());
        self.apply(changes);
    }

    fn set_foreground(&mut self, foreground: bool) {
        let changes = self.runner.host(HostNews::Foreground(foreground));
        self.apply(changes);
    }

    fn client(&self) -> &client::Client {
        &self.client
    }

    fn chat_id(&self, agent: &AgentKey) -> ChatId {
        ChatId {
            profile: self.profile.as_bytes().to_vec(),
            agent: agent.clone(),
        }
    }

    fn open_chat(&mut self, agent: &AgentKey) -> ChatId {
        let chat = self.chat_id(agent);
        self.send(PhoneIntent::Open(PhonePage::Chat(chat.clone())));
        chat
    }

    fn pane(&self, chat: &ChatId) -> Option<&ChatPane> {
        self.screen.as_ref()?.chats.get(chat)
    }

    fn rows(&self, chat: &ChatId) -> Vec<String> {
        self.pane(chat)
            .map(|pane| {
                pane.rows
                    .iter()
                    .map(|row| format!("{:?}", row.kind))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn says(&self, chat: &ChatId, wanted: &str) -> bool {
        self.rows(chat).iter().any(|row| row.contains(wanted))
    }

    fn send_words(&mut self, chat: &ChatId, words: &str) {
        let rev = self
            .pane(chat)
            .and_then(|pane| pane.composer.field.as_ref())
            .expect("the composer field")
            .rev;
        self.send(Act::Composer(
            chat.clone(),
            ComposerAct::Write(MessageAct::Typed {
                words: Words::plain(words),
                rev,
            }),
        ));
        self.send(Act::Composer(chat.clone(), ComposerAct::Send));
    }

    fn fleet_card(&self, agent: &AgentKey) -> Option<FleetCard> {
        let screen = self.screen.as_ref()?;
        screen
            .agents
            .iter()
            .find(|row| row.row.card.agent == *agent)
            .map(|row| row.row.card.clone())
            .or_else(|| {
                screen
                    .chats
                    .get(&self.chat_id(agent))
                    .and_then(|pane| pane.agent.card.clone())
            })
    }

    fn agent_row(&self, agent: &AgentKey) -> Option<wire::Agent> {
        self.fleet.lock().unwrap().agent(agent).cloned()
    }

    async fn delete_warning(&self, agent: &AgentKey) -> Option<ui_state::DeleteWarning> {
        let address = wire::AgentRef {
            host_id: agent.host.clone(),
            agent_id: agent.agent.clone(),
        };
        let preview = self.client.agent(&address).preview_delete().await;
        ui_state::DeleteWarning::previewed(preview.as_ref().map(Option::as_ref))
    }

    fn hosts(&self) -> Vec<HostView> {
        let fleet = self.fleet.lock().unwrap();
        let dialling = HashSet::new();
        let devices = app_core::devices(&fleet, &self.local_host, &dialling);
        devices
            .iter()
            .map(|device| {
                let host = device.entry;
                let trusted = host
                    .trusted()
                    .filter(|_| device.place == DevicePlace::Paired);
                HostView {
                    host_id: wire::ByteKey(host.host_id().to_vec()),
                    name: host.name().to_owned(),
                    place: device.place,
                    line: device.line.clone(),
                    fresh: host.fresh,
                    paired_at_ms: trusted
                        .map(|trusted| trusted.paired_at_ms)
                        .filter(|at| *at > 0),
                    last_seen_ms: trusted
                        .and_then(|trusted| trusted.last_seen_ms)
                        .filter(|at| *at > 0),
                    introduced_by: trusted
                        .map(|trusted| trusted.introduced_by.clone())
                        .filter(|name| !name.is_empty()),
                    unpair_others: trusted
                        .map(|_| app_core::unpair_others(&devices, host))
                        .unwrap_or_default(),
                    reach: app_core::reach(&fleet, &self.local_host, host.host_id()),
                    link: fleet.links(host.host_id()),
                    platform: Some(host.platform())
                        .filter(|platform| *platform != wire::Platform::Unspecified),
                    version: host.version().map(str::to_owned),
                    last_dial_error: host
                        .offline()
                        .and_then(|offline| offline.last_dial_error.clone()),
                    addrs: host
                        .candidate()
                        .map(|candidate| candidate.addrs.clone())
                        .unwrap_or_default(),
                    signed_in: host.account_signed_in(),
                    current: host.current(),
                    providers: host.providers.iter().map(HostProvider::from).collect(),
                }
            })
            .collect()
    }

    /// Waits until `check` holds of the app's state; the failure names the
    /// hosts the app lists then.
    async fn eventually(&mut self, what: &str, mut check: impl FnMut(&App) -> bool) {
        let deadline = tokio::time::Instant::now() + PATIENCE;
        loop {
            self.drain();
            if check(self) {
                return;
            }
            if tokio::time::timeout_at(deadline, self.moved.recv())
                .await
                .is_err()
            {
                panic!("never saw {what}; hosts: {:?}", self.hosts());
            }
        }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        self.fleet_task.abort();
        self.runner.stop();
        if let Some(core) = self.core.take() {
            let _ = core.join();
        }
    }
}

async fn app(embedded: &EmbeddedRuntime, profile: ProfileId) -> App {
    App::open(embedded, profile).await
}

/// Scans a link and says yes to whichever device it names.
async fn scan(
    embedded: &EmbeddedRuntime,
    profile: ProfileId,
    link: &str,
) -> Result<wire::Peer, client::RpcError> {
    let admin = embedded.node(profile).unwrap().admin();
    let installation = embedded.installation().unwrap();
    installation
        .pair_by_link(profile.as_bytes(), &admin, link)
        .await
}

/// Pairs with the desk by the code it shows.
async fn pair(embedded: &EmbeddedRuntime, profile: ProfileId, net: &Net) -> wire::Peer {
    let mut code = show_code(net).await;
    let desk = scan(embedded, profile, &code.link).await.unwrap();
    code.paired().await.unwrap();
    desk
}

/// The one profile a fresh installation has.
async fn only_profile(embedded: &EmbeddedRuntime) -> ProfileId {
    let profiles = profiles(embedded).await;
    assert_eq!(profiles.len(), 1, "{profiles:?}");
    profiles[0].id.parse().unwrap()
}

fn worker_key(net: &Net) -> AgentKey {
    let agent = net.agent("worker").unwrap();
    AgentKey {
        host: agent.host_id.as_bytes().to_vec(),
        agent: agent.id.as_bytes().to_vec(),
    }
}

/// Reads a desk agent's chat from this device's replica rows and sends it a
/// prompt the desk's agent answers.
async fn converse(app: &mut App, net: &Net) {
    let agent = worker_key(net);
    app.eventually("the desk's agent in the fleet", |app| {
        app.fleet_card(&agent).is_some()
    })
    .await;
    let chat = app.open_chat(&agent);
    app.eventually("the first turn from the desk", |app| {
        app.pane(&chat)
            .is_some_and(|pane| pane.composer.mode == Composer::Send)
            && app.says(&chat, "turn one")
    })
    .await;
    app.send_words(&chat, "hello from the phone");
    app.eventually("the desk's answer", |app| {
        app.says(&chat, "answered from the phone")
    })
    .await;
}

/// Shows a code on the desk, for as long as it is held.
async fn show_code(net: &Net) -> Shown {
    let mut desk = net.pairer("desk").await.unwrap();
    desk.invite(wire::InviteRequest::default()).await.unwrap()
}

/// Where the desk listens.
async fn desk_addrs(net: &Net) -> Vec<String> {
    show_code(net).await.addrs
}

/// A code scanned for a machine the phone can't reach (one behind a VM's
/// NAT, say) says so, and not that the code was wrong.
#[tokio::test(flavor = "multi_thread")]
async fn a_phone_that_cannot_reach_the_machine_says_so_not_that_the_code_was_wrong() {
    let net = Net::start(Topology::new().host_decl(HostDecl {
        name: "desk".into(),
        lan: true,
        ..HostDecl::default()
    }))
    .await
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let embedded = EmbeddedRuntime::start_with(
        &config(dir.path()),
        loopback(),
        Arc::new(SystemClock),
        queue(),
        Surface::Ios,
    )
    .await
    .unwrap();
    let phone = only_profile(&embedded).await;
    let code = show_code(&net).await;
    let nobody = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    let silent = link_at(&code.link, nobody.local_addr().unwrap());
    let refused = scan(&embedded, phone, &silent)
        .await
        .expect_err("nobody answers there");
    let why = refused.pairing().expect("why it did not pair");
    assert_eq!(PairEnd::of(&why), PairEnd::Unreachable, "{why:?}");
    drop(nobody);
    embedded.shutdown().await.unwrap();
    net.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_pairs_by_code_and_reads_the_desks_agents_from_its_own_rows() {
    let net = Net::start(
        Topology::new()
            .host_decl(HostDecl {
                name: "desk".into(),
                lan: true,
                ..HostDecl::default()
            })
            .agent(worker()),
    )
    .await
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let embedded = EmbeddedRuntime::start_with(
        &config(dir.path()),
        loopback(),
        Arc::new(SystemClock),
        queue(),
        Surface::Ios,
    )
    .await
    .unwrap();
    let phone = only_profile(&embedded).await;

    let desk = net.host("desk").unwrap();
    let peer = pair(&embedded, phone, &net).await;
    assert_eq!(peer.name, "desk");
    // The profile that paired the desk is the one that trusts it; a
    // profile made since trusts nothing.
    let other: ProfileId = create(&embedded).await.id.parse().unwrap();
    assert_eq!(
        embedded.trusting(desk.host_id.as_bytes()).unwrap(),
        vec![phone]
    );
    assert!(embedded.trusting(&[7; 16]).unwrap().is_empty());
    assert_ne!(
        embedded.host_id(other).unwrap(),
        embedded.host_id(phone).unwrap()
    );
    let admin = embedded.node(other).unwrap().admin();
    assert!(admin.list_peers().await.unwrap().is_empty());
    // Two profiles of one installation pair like any two hosts; each
    // trusts the other and nobody else.
    let mut shown = embedded
        .node(other)
        .unwrap()
        .admin()
        .invite(wire::InviteRequest::default())
        .await
        .unwrap();
    let Some(Ok(wire::invite_response::News::Open(open))) = shown.next().await else {
        panic!("the other profile shows a code");
    };
    scan(&embedded, phone, &open.link).await.unwrap();
    let other_host = embedded.host_id(other).unwrap();
    assert_eq!(embedded.trusting(&other_host).unwrap(), vec![phone]);
    assert_eq!(
        embedded
            .trusting(&embedded.host_id(phone).unwrap())
            .unwrap(),
        vec![other]
    );
    delete(&embedded, other).await.unwrap();
    assert_eq!(profiles(&embedded).await.len(), 1);

    let mut app = app(&embedded, phone).await;
    converse(&mut app, &net).await;
    let hosts = app.hosts();
    assert!(
        hosts
            .iter()
            .any(|host| host.name == "desk" && host.place == DevicePlace::Paired),
        "{hosts:?}"
    );
    assert!(
        hosts
            .iter()
            .any(|host| host.place == DevicePlace::ThisDevice && host.name == "phone")
    );
    // The desk lists the agents it runs, each named as it names them, so
    // the phone offers what the desk would start.
    let listed = hosts.iter().find(|host| host.name == "desk").unwrap();
    assert!(
        listed
            .providers
            .iter()
            .any(|offer| offer.provider == "claude" && offer.name == "Claude"),
        "{listed:?}"
    );

    // Leaving the foreground closes every session, the open chat's
    // included; returning reopens each, and the chat carries on.
    let agent = worker_key(&net);
    let chat = app.open_chat(&agent);
    app.set_foreground(false);
    let pane = app.pane(&chat).expect("the worker's chat");
    assert_eq!(pane.feed.problem, Some(ChatProblem::Reconnecting));
    assert_eq!(pane.composer.wait, Some(ComposerWait::Reconnecting));
    app.set_foreground(true);
    app.eventually("the chat back and current", |app| {
        app.pane(&chat)
            .is_some_and(|pane| pane.feed.problem.is_none() && pane.composer.mode == Composer::Send)
    })
    .await;
    app.send_words(&chat, "still there?");
    app.eventually("the desk's answer after the return", |app| {
        app.says(&chat, "answered after the phone came back")
    })
    .await;

    // In the background only the chats asked for keep a source.
    assert_eq!(embedded.source_policy(phone).unwrap(), SourcePolicy::Listed);
    embedded.list_sources(None);
    assert_eq!(
        embedded.source_policy(phone).unwrap(),
        SourcePolicy::OnDemand
    );
    embedded.list_sources(Some(phone));
    assert_eq!(embedded.source_policy(phone).unwrap(), SourcePolicy::Listed);

    app.client()
        .admin()
        .unpair(desk.host_id.as_bytes().to_vec(), false)
        .await
        .unwrap();
    app.eventually("the desk to leave the trusted hosts", |app| {
        !app.hosts()
            .iter()
            .any(|host| host.name == "desk" && host.place == DevicePlace::Paired)
    })
    .await;

    // The installation keeps at least one profile.
    assert!(delete(&embedded, phone).await.is_err());

    drop(app);
    embedded.shutdown().await.unwrap();
    net.shutdown().await.unwrap();
}

/// The desk as the phone's browser resolves it.
fn found(desk: node::HostId, addrs: Vec<String>) -> Found {
    Found {
        host_id: desk.as_bytes().into(),
        name: "desk".into(),
        addrs,
        scope: String::new(),
        os: "linux".into(),
    }
}

/// Whether the phone reaches the desk right now.
fn desk_online(app: &App) -> bool {
    app.hosts()
        .iter()
        .any(|host| host.name == "desk" && host.reach.online())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_links_to_its_desk_again_once_its_browser_finds_the_desk_back() {
    let mut net = Net::start(
        Topology::new()
            .host_decl(HostDecl {
                name: "desk".into(),
                lan: true,
                ..HostDecl::default()
            })
            .agent(worker()),
    )
    .await
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let embedded = EmbeddedRuntime::start_with(
        &config(dir.path()),
        loopback(),
        Arc::new(SystemClock),
        queue(),
        Surface::Ios,
    )
    .await
    .unwrap();
    let phone = only_profile(&embedded).await;
    let desk = net.host("desk").unwrap().host_id;
    pair(&embedded, phone, &net).await;
    let mut app = app(&embedded, phone).await;
    app.eventually("the desk online", desk_online).await;

    net.stop_daemon("desk").await.unwrap();
    app.eventually("the desk out of reach", |app| !desk_online(app))
        .await;
    net.restart_daemon("desk").await.unwrap();
    // The phone's own browser sees the desk advertise again and hands it
    // over; nothing else tells the phone the desk is back.
    let addrs = desk_addrs(&net).await;
    embedded.discovered(vec![found(desk, addrs.clone())]);
    app.eventually("the desk online again", desk_online).await;

    // Handed over while the desk is still down, the dial fails; the phone
    // tries again while its browser lists the desk, and links once the
    // desk answers.
    net.stop_daemon("desk").await.unwrap();
    app.eventually("the desk out of reach again", |app| !desk_online(app))
        .await;
    embedded.discovered(vec![found(desk, addrs.clone())]);
    // The dial's outcome: its error on the desk's row, which the route
    // coming up earlier had cleared.
    app.eventually("the dial to the stopped desk to fail", |app| {
        app.hosts()
            .iter()
            .any(|host| host.name == "desk" && host.last_dial_error.is_some())
    })
    .await;
    net.restart_daemon("desk").await.unwrap();
    app.eventually("the desk online after a failed dial", desk_online)
        .await;

    // The desk loses power and comes back where it listened before: the
    // address the browser handed over still reaches it.
    net.checkpoint_host("desk").await.unwrap();
    net.rewind_host("desk", &[]).await.unwrap();
    app.eventually("the desk online after losing power", desk_online)
        .await;

    drop(app);
    embedded.shutdown().await.unwrap();
    net.shutdown().await.unwrap();
}

/// The phone asks the desk what a delete takes, and is told that an agent
/// the desk made a worktree for takes the worktree with it.
#[tokio::test(flavor = "multi_thread")]
async fn a_phone_asks_a_desk_what_deleting_a_workspace_agent_would_take() {
    let net = Net::start_with(
        Topology::new().host_decl(HostDecl {
            name: "desk".into(),
            lan: true,
            repositories: vec!["site".into()],
            files: [("site/README.md".to_owned(), "# The site\n".to_owned())].into(),
            ..HostDecl::default()
        }),
        net_harness::NetOptions::default(),
    )
    .await
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let embedded = EmbeddedRuntime::start_with(
        &config(dir.path()),
        loopback(),
        Arc::new(SystemClock),
        queue(),
        Surface::Ios,
    )
    .await
    .unwrap();
    let phone = only_profile(&embedded).await;
    pair(&embedded, phone, &net).await;
    let mut app = app(&embedded, phone).await;

    let desk = net.host("desk").unwrap();
    let site = desk.work.with_file_name("repositories").join("site");
    let created = net
        .person("desk")
        .await
        .unwrap()
        .host(desk.host_id.as_bytes())
        .agents()
        .create(wire::CreateAgentRequest {
            agent_id: uuid::Uuid::new_v4().as_bytes().to_vec(),
            name: Some("fix-header".into()),
            folder: site.to_string_lossy().into_owned(),
            provider: wire::agents::CLAUDE.into(),
            new_workspace: true,
            ..Default::default()
        })
        .await
        .unwrap();
    let agent = ui_state::agent_key(&created);
    let worktree = std::path::PathBuf::from(&created.folder);
    app.eventually("the desk's workspace on the phone's row", |app| {
        app.agent_row(&agent).is_some()
    })
    .await;
    // The desk answers the create before it makes the worktree, and the
    // worktree counts as the desk's own only once it is made and marked.
    let runtime = net.runtime("desk").unwrap();
    let key = store::AgentKey::new(created.host_id.clone(), created.agent_id.clone());
    until("the worktree made", || {
        let (runtime, key) = (runtime.clone(), key.clone());
        async move {
            match runtime
                .read_store(move |store| store.is_creating(&key).unwrap())
                .await
            {
                Ok(false) => Ok(()),
                Ok(true) => Err("still creating".to_owned()),
                Err(error) => Err(error.to_string()),
            }
        }
    })
    .await
    .unwrap();
    drop(runtime);
    assert!(worktree.exists());
    let warning = app.delete_warning(&agent).await;
    assert!(
        matches!(warning, Some(ui_state::DeleteWarning::Goes(_))),
        "the desk tells the phone the worktree goes: {warning:?}"
    );

    drop(app);
    embedded.shutdown().await.unwrap();
    net.shutdown().await.unwrap();
}

/// One profile as the profile list shows it.
async fn listed(embedded: &EmbeddedRuntime, profile: ProfileId) -> ProfileView {
    let id = profile.to_string();
    profiles(embedded)
        .await
        .into_iter()
        .find(|view| view.id == id)
        .expect("the profile is listed")
}

// The profile calls the app makes, through the installation's front door
// in memory, as a desktop client makes them over the daemon's socket.

async fn profiles(embedded: &EmbeddedRuntime) -> Vec<ProfileView> {
    let installation = embedded.installation().unwrap();
    let listed = installation.list_profiles().await.unwrap();
    listed.iter().map(ProfileView::from).collect()
}

async fn create(embedded: &EmbeddedRuntime) -> ProfileView {
    let installation = embedded.installation().unwrap();
    let made = installation
        .create_profile(wire::CreateProfileRequest::default())
        .await
        .unwrap();
    ProfileView::from(&made)
}

async fn delete(embedded: &EmbeddedRuntime, profile: ProfileId) -> Result<(), client::RpcError> {
    let installation = embedded.installation().unwrap();
    installation
        .delete_profile(wire::DeleteProfileRequest {
            profile_id: profile.as_bytes().to_vec(),
        })
        .await
}

/// Binds as the phone does: a profile the person named is adopted whatever
/// it holds.
async fn bind(
    embedded: &EmbeddedRuntime,
    profile: Option<ProfileId>,
    cloud_url: &str,
    session_token: &str,
) -> Result<ProfileView, client::RpcError> {
    let installation = embedded.installation().unwrap();
    let bound = installation
        .bind_profile(wire::BindProfileRequest {
            profile_id: profile.map(|profile| profile.as_bytes().to_vec()),
            cloud_url: cloud_url.to_owned(),
            session_token: session_token.to_owned(),
            adopt_non_pristine: profile.is_some(),
        })
        .await?;
    Ok(ProfileView::from(&bound))
}

async fn sign_out(embedded: &EmbeddedRuntime, profile: ProfileId) -> ProfileView {
    embedded
        .node(profile)
        .unwrap()
        .admin()
        .sign_out()
        .await
        .unwrap();
    listed(embedded, profile).await
}

/// Waits until a profile's relay link says `wanted`.
async fn relay_link(embedded: &EmbeddedRuntime, profile: ProfileId, wanted: RelayLink) {
    until(&format!("the relay link to say {wanted:?}"), || async {
        let relay = listed(embedded, profile).await.account.relay;
        (relay == wanted)
            .then_some(())
            .ok_or_else(|| format!("relay link {relay:?}"))
    })
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn each_account_is_a_profile_and_only_the_resumed_one_holds_a_relay_link() {
    let net = Net::start(Topology::new().relay(&["ada", "bob"]).host_decl(HostDecl {
        name: "desk".into(),
        account: Some("ada".into()),
        ..HostDecl::default()
    }))
    .await
    .unwrap();
    let relay = net.relay().unwrap();
    let gate = relay.gate().await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut config = config(dir.path());
    config.lan = false;
    let embedded = EmbeddedRuntime::start_with(
        &config,
        EdgeOverrides {
            cloud: relay.cloud_options(&gate),
            ..loopback()
        },
        Arc::new(SystemClock),
        queue(),
        Surface::Ios,
    )
    .await
    .unwrap();
    let mut watch = embedded
        .installation()
        .unwrap()
        .subscribe_profiles()
        .await
        .unwrap();
    let ada = only_profile(&embedded).await;
    bind(&embedded, Some(ada), relay.url(), &Relay::login("ada"))
        .await
        .unwrap();
    relay_link(&embedded, ada, RelayLink::Connected).await;

    // A second account signs in: the registry makes it a profile of its
    // own, and the watch announces it.
    let bob = bind(&embedded, None, relay.url(), &Relay::login("bob"))
        .await
        .unwrap();
    assert_eq!(bob.subject, "bob");
    let bob: ProfileId = bob.id.parse().unwrap();
    assert_ne!(bob, ada);
    tokio::time::timeout(PATIENCE, async {
        loop {
            let moved = watch
                .next()
                .await
                .expect("the stream ended")
                .expect("the stream failed");
            if moved
                .profiles
                .iter()
                .any(|profile| profile.account_subject == "bob")
            {
                break;
            }
        }
    })
    .await
    .expect("the watch announced bob's profile");
    relay_link(&embedded, bob, RelayLink::Connected).await;

    // Both accounts' relay links stay up together.
    assert_eq!(
        listed(&embedded, ada).await.account.relay,
        RelayLink::Connected
    );

    // Signing out keeps the profile tied to its account, and signing back
    // in finds it again.
    let out = sign_out(&embedded, bob).await;
    assert_eq!(out.account.binding, AccountBinding::SignedOut);
    assert_eq!(out.subject, "bob");
    assert_eq!(out.account.email, "bob@example.com");
    // A signed-out profile has no relay link.
    relay_link(&embedded, bob, RelayLink::Off).await;
    let again = bind(&embedded, None, relay.url(), &Relay::login("bob"))
        .await
        .unwrap();
    assert_eq!(again.id, bob.to_string());
    assert_eq!(profiles(&embedded).await.len(), 2);

    // Removing an account deletes its profile.
    delete(&embedded, bob).await.unwrap();
    let left = profiles(&embedded).await;
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].subject, "ada");

    embedded.shutdown().await.unwrap();
    net.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_signed_in_to_the_account_reaches_its_hosts_over_the_relay() {
    let net = Net::start(
        Topology::new()
            .relay(&["ada"])
            .host_decl(HostDecl {
                name: "desk".into(),
                account: Some("ada".into()),
                ..HostDecl::default()
            })
            .agent(worker()),
    )
    .await
    .unwrap();
    let relay = net.relay().unwrap();
    let gate = relay.gate().await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut config = config(dir.path());
    config.lan = false;
    let embedded = EmbeddedRuntime::start_with(
        &config,
        EdgeOverrides {
            cloud: relay.cloud_options(&gate),
            ..loopback()
        },
        Arc::new(SystemClock),
        queue(),
        Surface::Ios,
    )
    .await
    .unwrap();
    let phone = only_profile(&embedded).await;
    // The first sign-in names the profile the phone had before any account.
    let bound = bind(&embedded, Some(phone), relay.url(), &Relay::login("ada"))
        .await
        .unwrap();
    assert_eq!(bound.id, phone.to_string());
    assert_eq!(bound.subject, "ada");
    assert_eq!(
        bound.account.name.is_empty(),
        bound.account.email.is_empty()
    );
    let account = listed(&embedded, phone).await.account;
    assert_eq!(account.binding, AccountBinding::SignedIn);
    assert_eq!(account.email, "ada@example.com");
    assert_eq!(
        embedded.access_token(phone).await.unwrap().bearer,
        Relay::login("ada")
    );
    relay_link(&embedded, phone, RelayLink::Connected).await;
    assert_eq!(listed(&embedded, phone).await.account.pro, Some(true));
    // What the account buys changes (a purchase, or here a lapse) and the
    // phone asks at once rather than waiting for the link's next refresh.
    relay.set_tier("ada", node::Tier::Free);
    embedded.refresh_entitlement(phone).await.unwrap();
    assert_eq!(listed(&embedded, phone).await.account.pro, Some(false));
    relay.set_tier("ada", node::Tier::Pro);
    embedded.refresh_entitlement(phone).await.unwrap();
    assert_eq!(listed(&embedded, phone).await.account.pro, Some(true));
    // The account lists its hosts; pairing is what makes one trusted. The
    // desk listens on no local network: the pairing goes over the relay.
    pair(&embedded, phone, &net).await;

    let mut app = app(&embedded, phone).await;
    converse(&mut app, &net).await;

    drop(app);
    embedded.shutdown().await.unwrap();
    net.shutdown().await.unwrap();
}

/// The app's own events land on the profile they name, or on every profile
/// when they name none; coming to the front counts once an hour.
#[tokio::test(flavor = "multi_thread")]
async fn the_apps_own_events_are_recorded_on_its_profiles() {
    let dir = tempfile::tempdir().unwrap();
    let recording = analytics::Recording::new();
    let embedded = EmbeddedRuntime::start_with(
        &config(dir.path()),
        EdgeOverrides {
            recording: Some(recording.clone()),
            ..loopback()
        },
        Arc::new(SystemClock),
        queue(),
        Surface::Ios,
    )
    .await
    .unwrap();
    let profile = only_profile(&embedded).await;
    let host = uuid::Uuid::from_slice(&embedded.host_id(profile).unwrap()).unwrap();

    embedded.client_opened();
    embedded.client_opened();
    embedded.record(
        None,
        UsageEvent::PaywallViewed {
            from: PaywallFrom::Hosts,
        },
    );
    embedded.record(
        Some(profile),
        UsageEvent::PurchaseStarted {
            interval: BillingInterval::Yearly,
        },
    );
    embedded.flush_analytics().await;

    let events: Vec<_> = recording
        .events()
        .into_iter()
        .filter(|(_, event)| event.name() != "installed")
        .collect();
    assert_eq!(
        events,
        [
            (
                host,
                analytics::Event::ClientOpened {
                    client: analytics::Client::Ios
                }
            ),
            (
                host,
                analytics::Event::PaywallViewed {
                    from: analytics::PaywallFrom::Hosts
                }
            ),
            (
                host,
                analytics::Event::PurchaseStarted {
                    interval: analytics::Interval::Yearly
                }
            ),
        ]
    );
    embedded.shutdown().await.unwrap();
}

fn app_card_idle(app: &App, agent: &AgentKey) -> bool {
    app.fleet_card(agent)
        .is_some_and(|card| card.attention == ui_state::Attention::Idle)
}

/// What the phone shows of the desk's agent: its fleet card, less how
/// reachable the desk is now, and every row of its chat.
async fn shown(app: &mut App, agent: &AgentKey) -> (FleetCard, Vec<String>) {
    let chat = app.open_chat(agent);
    // The chat's rows stream apart from the card: the answering turn's
    // end can follow the card going idle, and until it lands the turn
    // draws as running, with no line.
    app.eventually("the chat's rows from the store", |app| {
        let Some(pane) = app.pane(&chat) else {
            return false;
        };
        let turn_lines = pane
            .rows
            .iter()
            .filter(|row| matches!(row.kind, RowKind::TurnLine(_)))
            .count();
        app_card_idle(app, agent)
            && turn_lines >= 2
            && pane.feed.live.is_none()
            && app.says(&chat, "answered from the phone")
    })
    .await;
    // Read once the chat has the turn's end: the card can go idle before
    // the last of the agent's status lands, which moves when its phase
    // began, and the relaunch shows the status as it last landed.
    let card = app.fleet_card(agent).expect("the worker's fleet card");
    (card, app.rows(&chat))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_relaunched_after_a_suspend_shows_the_fleet_and_chat_it_left() {
    let net = Net::start(
        Topology::new()
            .host_decl(HostDecl {
                name: "desk".into(),
                lan: true,
                ..HostDecl::default()
            })
            .agent(worker()),
    )
    .await
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let embedded = EmbeddedRuntime::start_with(
        &config(dir.path()),
        loopback(),
        Arc::new(SystemClock),
        queue(),
        Surface::Ios,
    )
    .await
    .unwrap();
    let phone = only_profile(&embedded).await;
    pair(&embedded, phone, &net).await;
    let mut first = app(&embedded, phone).await;
    converse(&mut first, &net).await;
    let agent = worker_key(&net);
    // The answer's text arrives before its turn ends; the turn's end can
    // reach the store after the card is read, and the relaunch shows it.
    first
        .eventually("the answering turn ended", |app| app_card_idle(app, &agent))
        .await;
    let before = shown(&mut first, &agent).await;

    // The app is suspended, then the system ends it: the store's main
    // file is at a checkpoint, the ring starts at it, and nothing shuts
    // the runtime down.
    embedded.checkpoint().await.unwrap();
    let ring = dir
        .path()
        .join("data")
        .join(node::PROFILES)
        .join(phone.to_string())
        .join(node::CORE_RING);
    let checkpoints = std::fs::read_dir(&ring)
        .map(|entries| {
            entries
                .flatten()
                .filter(|entry| entry.file_name().to_string_lossy().ends_with(".checkpoint"))
                .count()
        })
        .unwrap_or(0);
    assert!(
        checkpoints > 0,
        "no checkpoint heads a segment in {}",
        ring.display()
    );
    drop(first);
    drop(embedded);
    // With the desk gone too, all the relaunch can show is what the
    // phone's store holds; the checkpoint left beside it is not read.
    net.shutdown().await.unwrap();

    let embedded = EmbeddedRuntime::start_with(
        &config(dir.path()),
        loopback(),
        Arc::new(SystemClock),
        queue(),
        Surface::Ios,
    )
    .await
    .unwrap();
    assert_eq!(only_profile(&embedded).await, phone);
    let mut app = app(&embedded, phone).await;
    app.eventually("the desk's agent in the fleet again", |app| {
        app.fleet_card(&agent).is_some()
    })
    .await;
    let (card, rows) = shown(&mut app, &agent).await;
    // Only how the desk is reached, and so the row's state and whether it
    // reads as news, may differ.
    assert_eq!(
        FleetCard {
            host_reach: before.0.host_reach,
            state: before.0.state.clone(),
            unseen: before.0.unseen,
            done: before.0.done,
            ..card
        },
        before.0
    );
    assert_eq!(rows, before.1);

    drop(app);
    embedded.shutdown().await.unwrap();
}

/// The phone finds a nearby computer from what its
/// browser hands over, pairs with it, and is offered the account the
/// computer is signed in to; accepting signs the phone in to that account
/// under the phone's own client.
#[tokio::test(flavor = "multi_thread")]
async fn a_phone_paired_with_a_signed_in_desk_takes_its_offered_account() {
    let net = Net::start(Topology::new().relay(&["ada"]).host_decl(HostDecl {
        name: "desk".into(),
        lan: true,
        account: Some("ada".into()),
        ..HostDecl::default()
    }))
    .await
    .unwrap();
    let relay = net.relay().unwrap();
    let gate = relay.gate().await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let embedded = EmbeddedRuntime::start_with(
        &config(dir.path()),
        EdgeOverrides {
            cloud: relay.cloud_options(&gate),
            ..loopback()
        },
        Arc::new(SystemClock),
        queue(),
        Surface::Ios,
    )
    .await
    .unwrap();
    let phone = only_profile(&embedded).await;
    let desk = net.host("desk").unwrap().host_id;
    let mut app = app(&embedded, phone).await;

    let addrs = desk_addrs(&net).await;
    embedded.discovered(vec![found(desk, addrs)]);
    app.eventually("the desk offered", |app| {
        app.hosts()
            .iter()
            .any(|host| host.name == "desk" && host.place == DevicePlace::Ready)
    })
    .await;
    // Pair is pressed on its row: both people compare one number.
    let installation = embedded.installation().unwrap();
    let of = wire::ask_to_pair_request::Of::HostId(desk.as_bytes().to_vec());
    let mut asking = app.client().admin().ask_to_pair(of).await.unwrap();
    let Some(Ok(wire::ask_to_pair_response::News::Compare(compare))) = asking.next().await else {
        panic!("the phone shows a number");
    };
    let mut person = net.pairer("desk").await.unwrap();
    let ask = person.asked().await.unwrap();
    assert_eq!(compare.number, Some(ask.number));
    let (here, there) = tokio::join!(
        installation.answer_ask(phone.as_bytes(), compare.token, YES),
        person.answer(&ask.token, YES),
    );
    here.unwrap();
    there.unwrap();
    app.eventually("the desk online", desk_online).await;

    let admin = embedded.node(phone).unwrap().admin();
    let mut offers = admin.subscribe_sign_in_offers().await.unwrap();
    net.admin("desk")
        .await
        .unwrap()
        .offer_sign_in(wire::OfferSignInRequest {
            host_id: embedded.host_id(phone).unwrap(),
        })
        .await
        .expect("the desk offers the phone its account");
    let offer = tokio::time::timeout(PATIENCE, async {
        loop {
            let now = offers.next().await.unwrap().unwrap();
            if let Some(offer) = now.offers.first() {
                return offer.clone();
            }
        }
    })
    .await
    .expect("the offer reaches the phone");
    assert_eq!(offer.host_name, "desk");
    assert_eq!(offer.email, "ada@example.com");

    let profile = admin
        .answer_sign_in_offer(wire::AnswerSignInOfferRequest {
            host_id: offer.host_id,
            accept: true,
        })
        .await
        .expect("accepting signs the phone in");
    let view = ProfileView::from(&profile);
    assert_eq!(view.account.binding, AccountBinding::SignedIn);
    assert_eq!(view.account.email, "ada@example.com");
    assert_eq!(relay.redeemed(), vec![("mobile".to_owned(), true)]);
    relay_link(&embedded, phone, RelayLink::Connected).await;

    drop(app);
    embedded.shutdown().await.unwrap();
    net.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn what_a_phone_may_share_is_kept_for_its_next_start() {
    let dir = tempfile::tempdir().unwrap();
    let config = config(dir.path());
    let start = || {
        EmbeddedRuntime::start_with(
            &config,
            loopback(),
            Arc::new(SystemClock),
            queue(),
            Surface::Android,
        )
    };
    let embedded = start().await.unwrap();
    let installation = embedded.installation().unwrap();
    let off = wire::UpdateSettingsRequest {
        telemetry: Some(false),
        auto_reports: Some(true),
        ..Default::default()
    };
    installation.update_settings(off).await.unwrap();
    drop(installation);
    embedded.shutdown().await.unwrap();

    let embedded = start().await.unwrap();
    let settings = embedded.installation().unwrap().get_settings().await;
    let settings = settings.unwrap();
    assert!(!settings.telemetry && settings.auto_reports, "{settings:?}");
    embedded.shutdown().await.unwrap();
}
