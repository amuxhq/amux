//! Sandboxes: machines of a provider's, each running a real daemon that
//! only the relay reaches, made and woken by a person's devices.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use net_harness::pairing::{YES, YES_OTHERS_TOO};
use net_harness::{
    ClockMode, FakeKind, HostDecl, Net, NetOptions, Observer, Stuck, Topology, prompt, until_within,
};
use node::held_here::{Account, Paths};
use node::shared::sandboxes::{Sandbox, SetUpAt, sandbox};
use node::{Push, Pushed};
use prost::Message as _;
use provider_fakes::script::{AcpAgent, Ask, Question, Script, Step, TurnTokens};
use provider_fakes::sign_in::{
    DEVICE_CODE, NEW_GITHUB_TOKEN, PASTED_CODE, claude_token, codex_pass,
};
use sandbox_core::provider::{Facts, Machine, Power, ProviderError};
use sandbox_fakes::pretend_computer::PretendComputer;
use sandbox_fakes::rules::{Fault, Traits, Verb};
use sandbox_providers::SandboxProvider;
use support::ground::{Ground, OnReal, Real};
use support::*;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use uuid::Uuid;
use vm_core::{Amounts, Stage, State};
use wire::connect_sandbox_provider_request::Step as Connect;
use wire::host_service_client::HostServiceClient;
use wire::program_sign_in_card::State as Card;
use wire::sandbox_service_client::SandboxServiceClient;
use wire::shared_sign_in::SignIn;
use wire::sign_in_program_request::{Begin, Step as SignInStep};

use crate::support;

pub(crate) const SHOP: &str = "example.com/acme/shop";
/// At the root of the machine's disk, which a pretend one's is a folder.
pub(crate) const IN_SHOP: &str = "cd \"${PRETEND_MACHINE:-}/work/shop\"";
/// A device of the same person's that never met the others, and is connected
/// to the same account.
const STRANGER: &str = "stranger";
pub(crate) const OPENED: &str = "The shop is open.";
/// A device that runs no programs itself.
pub(crate) const PHONE: &str = "phone";
/// A computer of the person's own.
pub(crate) const COMPUTER: &str = "computer";

/// Where Antigravity keeps its sign-in, below its home.
const ANTIGRAVITY_AUTH: &str = ".gemini/antigravity-cli/antigravity-oauth-token-unified";

/// A device on a network of its own, signed in, whose script is what the
/// agents in its sandboxes play.
fn device(name: &str, steps: Vec<Step>) -> HostDecl {
    HostDecl {
        name: name.to_owned(),
        account: Some("ada".to_owned()),
        router: Some(net_harness::RouterKind::Strict),
        script: Some(plays(steps)),
        ..HostDecl::default()
    }
}

/// What an agent in a sandbox plays, using something in each turn.
pub(crate) fn plays(steps: Vec<Step>) -> Script {
    let mut script = Script {
        steps,
        acp: AcpAgent {
            signed_in_at: Some(format!("~/{ANTIGRAVITY_AUTH}").into()),
            ..AcpAgent::default()
        },
        ..Script::default()
    };
    script.account.tokens = Some(TurnTokens {
        input: 100,
        output: 10,
        cost: 0.01,
        ..TurnTokens::default()
    });
    script
}

/// Where a world's machines are, and what reaches them.
#[derive(Clone, Copy, PartialEq)]
enum On {
    /// A provider's, which only the relay reaches: every device pays.
    Provider,
    /// The first device, which the others are on one network with, on an
    /// account of this kind or on none.
    OwnComputer(Option<net_harness::TierDecl>),
}

/// What a story's computer gives to sandboxes.
pub(crate) const AMOUNTS: Amounts = Amounts {
    memory_gb: 40,
    disk_gb: 150,
};

/// `computer` as a daemon finds the one it runs on.
fn paths(computer: &PretendComputer) -> Paths {
    let account = computer.account();
    let facts = computer.clone();
    Paths {
        root: computer.root(),
        socket: computer.socket(),
        sudo: computer.sudo_program().to_str().unwrap().to_owned(),
        channel: "stable".to_owned(),
        look_every: Duration::from_millis(100),
        account: Account {
            uid: account.uid,
            name: account.name.clone(),
            groups: account.groups.clone(),
        },
        facts: Arc::new(move || facts.facts()),
        own: None,
    }
}

/// `socket` as a daemon finds it on a computer whose sandboxes are on: the real
/// computer it leads to may be another than the one the daemon runs on. `root`
/// is an empty folder.
fn paths_of_real(root: &Path, socket: String) -> Paths {
    let account = Account {
        uid: 1000,
        name: "ada".to_owned(),
        groups: Vec::new(),
    };
    let state = State {
        owner: account.uid,
        account: account.name.clone(),
        by_administrator: false,
        amounts: AMOUNTS,
        stage: Stage::On,
    };
    let state = serde_json::to_vec(&state).unwrap();
    std::fs::write(root.join(vm_core::STATE), state).unwrap();
    Paths {
        root: root.to_owned(),
        socket: socket.into(),
        account,
        ..paths(&PretendComputer::new())
    }
}

/// boat's ways, hurried, with its memory there after any sleep.
pub(crate) fn quick() -> Traits {
    let boat = sandbox_fakes::like_boat();
    Traits {
        facts: Facts {
            idle: Duration::from_secs(2),
            memory: None,
            ..boat.facts
        },
        stopping: Duration::from_millis(600),
        starting: Duration::from_millis(400),
        ..boat
    }
}

/// With no memory after a sleep, and awake as a stock machine until its
/// disk is back.
fn forgetful() -> Traits {
    let quick = quick();
    Traits {
        facts: Facts {
            memory: Some(Duration::ZERO),
            ..quick.facts
        },
        starting: Duration::from_millis(1_500),
        runs_early: true,
        ..quick
    }
}

/// Starts what answers in GitHub's place, and says where it is. It knows one
/// account, by its token, and nothing else.
async fn github() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        // More than any story asks.
        for _ in 0..100 {
            let Ok((mut stream, _)) = listener.accept().await else {
                return;
            };
            let mut asked = Vec::new();
            while !asked.ends_with(b"\r\n\r\n") && asked.len() < 1 << 16 {
                if stream.read_buf(&mut asked).await.unwrap_or(0) == 0 {
                    break;
                }
            }
            let asked = String::from_utf8_lossy(&asked).to_lowercase();
            let known = format!("authorization: bearer {NEW_GITHUB_TOKEN}\r\n");
            let (status, body) =
                match asked.starts_with("get /user ") && asked.contains(&known.to_lowercase()) {
                    true => ("200 OK", r#"{"login":"ada-shops","id":4217,"name":"Ada"}"#),
                    false => ("404 Not Found", "{}"),
                };
            let length = body.len();
            let answer = format!(
                "HTTP/1.1 {status}\r\ncontent-length: {length}\r\nconnection: close\r\n\r\n{body}"
            );
            let _ = stream.write_all(answer.as_bytes()).await;
        }
    });
    at
}

type Slot = Arc<Mutex<Option<Arc<dyn SandboxProvider>>>>;

/// How long a real machine has nothing to do before it sleeps.
const REAL_IDLE: Duration = Duration::from_secs(20);

/// Signs `device` in to an account service on the internet, and waits for
/// its relay.
async fn sign_in(net: &Net, device: &str, real: &Real) {
    let Some(cloud_url) = &real.cloud_url else {
        return;
    };
    let asked = wire::BindProfileRequest {
        profile_id: Some(profile(net, device)),
        cloud_url: cloud_url.clone(),
        session_token: real.session_token.clone(),
        adopt_non_pristine: true,
    };
    door(net, device).await.bind_profile(asked).await.unwrap();
    until_within(
        "the relay on the internet",
        Duration::from_secs(60),
        || async {
            let relay = edge(net, device).relay();
            matches!(relay, Some(node::Relay::Connected { .. }))
                .then_some(())
                .ok_or_else(|| format!("{relay:?}"))
        },
    )
    .await
    .unwrap();
}

/// Some of a person's devices, a provider they are connected to, and one
/// task's sandbox.
pub(crate) struct World {
    pub(crate) ground: Ground,
    /// What the phones were sent.
    pushes: Arc<Pushes>,
    ends: Ends,
    pub(crate) net: Net,
    pub(crate) account: Uuid,
    pub(crate) sandbox: Uuid,
    pub(crate) agent: Uuid,
}

/// Ends the provider's machines however a story ends: the devices hold the
/// provider too.
struct Ends(Ground);

impl Drop for Ends {
    fn drop(&mut self) {
        self.0.end();
    }
}

impl World {
    /// The first of `devices` is connected to the provider, and shares it.
    /// The shop says itself how it is set up, which its tasks do each on
    /// their own machine: no copy is made of it.
    pub(crate) async fn new(devices: &[&str], traits: Traits, steps: Vec<Step>) -> Self {
        let files = [(".agents/setup", "echo ready > node_modules\n")];
        let world = Self::with(devices, traits, steps, &files).await;
        for device in [devices[0], STRANGER] {
            if devices.contains(&device) {
                world.makes_no_copy(device, SHOP);
            }
        }
        world
    }

    /// `device` has the setup of `address` made into a copy no more today.
    pub(crate) fn makes_no_copy(&self, device: &str, address: &str) {
        let runtime = self.net.runtime(device).unwrap();
        let known = wire::SharedSetUp {
            run: Some(wire::SetUpRun {
                carried_by_host_id: runtime.host().as_bytes().to_vec(),
                began_at_ms: jiff::Timestamp::now().as_millisecond(),
                standing: wire::SetUpStanding::Failed as i32,
                ..wire::SetUpRun::default()
            }),
            ..wire::SharedSetUp::default()
        };
        let name = self.set_up_at(address).name();
        runtime.shared().set(&name, known.encode_to_vec()).unwrap();
    }

    pub(crate) fn set_up_at(&self, address: &str) -> SetUpAt {
        SetUpAt {
            address: address.into(),
            sandbox_provider_id: self.account.as_bytes().to_vec(),
        }
    }

    /// The same with nobody having set the shop up, which has `files` in it.
    pub(crate) async fn with(
        devices: &[&str],
        traits: Traits,
        steps: Vec<Step>,
        files: &[(&str, &str)],
    ) -> Self {
        Self::on(On::Provider, devices, traits, steps, files).await
    }

    async fn on(
        on: On,
        devices: &[&str],
        traits: Traits,
        steps: Vec<Step>,
        files: &[(&str, &str)],
    ) -> Self {
        let real = Real::asked_for();
        if let (On::OwnComputer(tier), None) = (on, &real) {
            let computer = PretendComputer::new();
            let world = Self::on_computer(computer.clone(), devices, tier, steps, files).await;
            computer.turn_on(AMOUNTS);
            for other in devices[1..].iter().filter(|name| **name != STRANGER) {
                for (one, other) in [(devices[0], *other), (*other, devices[0])] {
                    let runtime = world.net.runtime(one).unwrap();
                    runtime.say_yours(host_id(&world.net, other), true).unwrap();
                    world.has_a_computer(one).await;
                }
            }
            return world;
        }
        let slot = Slot::default();
        let open = slot.clone();
        let asked = real.clone();
        let accounts = node::shared::providers::Accounts::new(move |_, key| match &asked {
            // One a person mistyped is the provider's to refuse.
            Some(real) if key != "key" && key != real.provider_key() => Some(real.opened_with(key)),
            _ => open.lock().unwrap().clone(),
        });
        let holds = match (on, &real) {
            (On::OwnComputer(_), Some(real)) => {
                let root = tempfile::tempdir().unwrap();
                let paths = paths_of_real(root.path(), real.provider_key());
                Some((devices[0].to_owned(), paths, root))
            }
            _ => None,
        };
        let mut topology = Topology::new();
        if real.is_none() {
            topology = topology.relay(&["ada"]);
        }
        for name in devices {
            let mut device = device(name, steps.clone());
            if let On::OwnComputer(_) = on {
                (device.lan, device.discovery) = (true, true);
            }
            if let Some(real) = &real {
                (device.account, device.router) = (None, None);
                if real.real_devices {
                    device.provider = net_harness::Provider::Real;
                    // As long as an installation's agents wait for it.
                    device.agent_grace_secs = Some(300);
                }
                if real.cloud_url.is_some() {
                    let trusted = std::env::var_os("AMUX_CLOUD_TLS_CA");
                    assert_eq!(trusted, Some(real.relay_ca.clone().into_os_string()));
                }
            }
            topology = topology.host_decl(device);
        }
        let github = match &real {
            // Its phone has a made-up sign-in.
            Some(real) if real.record.is_none() => None,
            _ => Some(github().await),
        };
        let pushes = Arc::new(Pushes::default());
        let by_hand = real.as_ref().is_some_and(|real| real.by_hand);
        let options = NetOptions {
            clock: ClockMode::Wall,
            push: Some(pushes.clone()),
            launch: Some(Arc::new(move |name, launch| {
                launch.accounts = accounts.clone();
                if !by_hand {
                    let accounts = launch.accounts.clone();
                    launch.accounts = accounts.idle_on_computers(REAL_IDLE);
                }
                if let Some((_, paths, _)) = holds.as_ref().filter(|(holder, ..)| holder == name) {
                    launch.held_here = Some(paths.clone());
                }
                launch.core.notify_delay_ms = 1_000;
                launch.runs_programs = name != PHONE;
                if let Some(github) = &github {
                    launch.github_api.clone_from(github);
                }
            })),
            ..NetOptions::default()
        };
        let mut net = Net::start_with(topology, options).await.unwrap();
        if let Some(real) = &real {
            for name in devices {
                sign_in(&net, name, real).await;
            }
        }
        for other in devices[1..].iter().filter(|name| **name != STRANGER) {
            for (one, other) in [(devices[0], *other), (*other, devices[0])] {
                net.trust(one, other).await.unwrap();
                let runtime = net.runtime(one).unwrap();
                runtime.say_yours(host_id(&net, other), true).unwrap();
            }
        }
        let ground = match &real {
            None => {
                let files = [&[(".gitignore", "node_modules\n")], files].concat();
                net.repository("acme/shop", &files).unwrap();
                Ground::Pretend(Arc::new(net.pretend_provider(devices[0], traits).unwrap()))
            }
            Some(real) => {
                let script = plays(steps);
                let forgets = traits.facts.memory.is_some();
                let machines = OnReal::new(real, script, REAL_IDLE, forgets);
                Ground::Real(Arc::new(machines))
            }
        };
        *slot.lock().unwrap() = Some(ground.provider());
        let (account, account_id) = match on {
            On::Provider => {
                let account = wire::SharedSandboxProvider {
                    kind: wire::SandboxProviderKind::Boat as i32,
                    key: "key".into(),
                    // As the pretend provider names it.
                    label: "pretend".into(),
                    mark: ground.mark(),
                };
                (account, Uuid::new_v4())
            }
            // It puts itself on the list too, and keeps the mark.
            On::OwnComputer(_) => {
                let account = wire::SharedSandboxProvider {
                    kind: wire::SandboxProviderKind::Device as i32,
                    mark: ground.mark(),
                    ..Default::default()
                };
                (account, host_id(&net, devices[0]))
            }
        };
        let name = format!("sandbox-provider/{account_id}");
        for device in [devices[0], STRANGER] {
            if devices.contains(&device) {
                let runtime = net.runtime(device).unwrap();
                let account = account.encode_to_vec();
                runtime.shared().set(&name, account).unwrap();
            }
        }
        Self {
            ends: Ends(ground.clone()),
            ground,
            pushes,
            net,
            account: account_id,
            sandbox: Uuid::new_v4(),
            agent: Uuid::new_v4(),
        }
    }

    /// `desk` alone, on no account, which holds the real machines on this
    /// computer.
    #[cfg(feature = "live")]
    pub(crate) async fn on_this_computer(steps: Vec<Step>) -> Self {
        let on = On::OwnComputer(None);
        Self::on(on, &["desk"], quick(), steps, &[]).await
    }

    /// The same with a computer of the person's, the first of `devices`, which
    /// the others are on one network with, on an account of this `tier` or on
    /// none. Nobody has turned sandboxes on there, or said that the computer is
    /// theirs; `device` is what root is on it.
    async fn on_computer(
        computer: PretendComputer,
        devices: &[&str],
        tier: Option<net_harness::TierDecl>,
        steps: Vec<Step>,
        files: &[(&str, &str)],
    ) -> Self {
        let mut topology = Topology::new();
        if tier.is_some() {
            topology = topology.relay(&["ada"]);
        }
        for name in devices {
            let device = device(name, steps.clone());
            topology = topology.host_decl(HostDecl {
                account: device.account.filter(|_| tier.is_some()),
                router: None,
                lan: true,
                discovery: true,
                ..device
            });
        }
        let (paths, holder) = (paths(&computer), devices[0].to_owned());
        let options = NetOptions {
            clock: ClockMode::Wall,
            launch: Some(Arc::new(move |name, launch| {
                launch.held_here = (name == holder).then(|| paths.clone());
                launch.runs_programs = name != PHONE;
                let accounts = launch.accounts.clone();
                launch.accounts = accounts.idle_on_computers(Duration::from_secs(2));
            })),
            ..NetOptions::default()
        };
        let mut net = Net::start_with(topology, options).await.unwrap();
        for other in devices[1..].iter().filter(|name| **name != STRANGER) {
            for (one, other) in [(devices[0], *other), (*other, devices[0])] {
                net.trust(one, other).await.unwrap();
            }
        }
        if let Some(tier) = tier {
            net.set_tier("ada", tier).await.unwrap();
        }
        let files = [&[(".gitignore", "node_modules\n")], files].concat();
        net.repository("acme/shop", &files).unwrap();
        net.machines_of(&computer, devices[0]).unwrap();
        let ground = Ground::Computer(computer);
        Self {
            ends: Ends(ground.clone()),
            ground,
            pushes: Arc::default(),
            account: host_id(&net, devices[0]),
            net,
            sandbox: Uuid::new_v4(),
            agent: Uuid::new_v4(),
        }
    }

    /// Waits until sandboxes can run on the computer as `device` has it.
    async fn has_a_computer(&self, device: &str) {
        let name = format!("sandbox-provider/{}", self.account);
        let runtime = self.net.runtime(device).unwrap();
        let known = self.until("the computer to be a place for sandboxes", || async {
            let known = runtime.shared().read(|list| list.get(&name).is_some());
            known.then_some(()).ok_or("not yet")
        });
        known.await.unwrap();
    }

    /// Such a computer and their phone, on no account.
    pub(crate) async fn beside(computer: &PretendComputer, steps: Vec<Step>) -> Self {
        Self::on_computer(computer.clone(), &[COMPUTER, PHONE], None, steps, &[]).await
    }

    /// Waits for as long as the machines may take.
    pub(crate) async fn until<T, E, F>(
        &self,
        what: &str,
        probe: impl FnMut() -> F,
    ) -> Result<T, Stuck>
    where
        F: Future<Output = Result<T, E>>,
        E: std::fmt::Display,
    {
        until_within(what, self.ground.patience(), probe).await
    }

    /// What `script` prints, run on the machine as its owner.
    pub(crate) async fn on_machine(&self, script: &str) -> String {
        let machine = self.machines().await.remove(0);
        let ran = self.ground.provider().run(&machine.id, script, b"").await;
        let ran = ran.unwrap();
        let failed = String::from_utf8_lossy(&ran.stderr);
        assert_eq!(ran.exit_code, 0, "{script}: {failed}");
        String::from_utf8(ran.stdout).unwrap()
    }

    pub(crate) async fn service(&self, device: &str) -> SandboxServiceClient<client::Conn> {
        let node = self.net.person(device).await.unwrap().node();
        let origin = node.origin();
        SandboxServiceClient::with_origin(node, origin)
    }

    /// How `device` shows every sandbox, from now on.
    pub(crate) async fn sandboxes(
        &self,
        device: &str,
    ) -> tonic::Streaming<wire::SubscribeSandboxesResponse> {
        let asked = wire::SubscribeSandboxesRequest {};
        let mut service = self.service(device).await;
        service
            .subscribe_sandboxes(asked)
            .await
            .unwrap()
            .into_inner()
    }

    pub(crate) async fn start(&self, device: &str) {
        let first = net_harness::submission(b"open-the-shop-01", "Open the shop.");
        self.start_with(device, Some(first)).await;
    }

    pub(crate) async fn start_with(&self, device: &str, first: Option<wire::PromptSubmission>) {
        let asked = self.task("open-the-shop", first);
        self.service(device).await.start_task(asked).await.unwrap();
    }

    /// The world's sandbox, for an agent called `name`.
    pub(crate) fn task(
        &self,
        name: &str,
        first: Option<wire::PromptSubmission>,
    ) -> wire::StartTaskRequest {
        let agent = wire::CreateAgentRequest {
            agent_id: self.agent.as_bytes().to_vec(),
            name: Some(name.into()),
            provider: "claude".into(),
            initial_prompt: first,
            ..wire::CreateAgentRequest::default()
        };
        wire::StartTaskRequest {
            sandbox_id: self.sandbox.as_bytes().to_vec(),
            repository: SHOP.into(),
            agent: Some(agent),
            ..wire::StartTaskRequest::default()
        }
    }

    pub(crate) fn chat(&self) -> wire::AgentRef {
        wire::AgentRef {
            host_id: self.sandbox.as_bytes().to_vec(),
            agent_id: self.agent.as_bytes().to_vec(),
        }
    }

    pub(crate) async fn send(&self, device: &str, text: &str) -> Result<(), client::RpcError> {
        let answer = self.sends(device, text).await?;
        let taken = matches!(answer.of, Some(wire::send_input_response::Of::Accepted(_)));
        assert!(taken, "{text:?} was not taken: {answer:?}");
        Ok(())
    }

    /// Sends a message, and answers whether the agent takes it.
    pub(crate) async fn sends(
        &self,
        device: &str,
        text: &str,
    ) -> Result<wire::SendInputResponse, client::RpcError> {
        let person = self.net.person(device).await.unwrap();
        let input = prompt(FakeKind::Claude, Uuid::new_v4().as_bytes(), text);
        let chat = person.agent(&self.chat());
        // It is held for as long as the sandbox takes, so the story says how
        // long that may be.
        let sent = tokio::time::timeout(self.ground.patience(), chat.send_input(input)).await;
        sent.expect("the message is held no longer")
    }

    pub(crate) async fn observe(&self, device: &str) -> Observer {
        // Another device hears of it once it has linked.
        self.until("the chat to be there", || async {
            let observed = self.net.observe_id(device, "the agent", self.agent, 50);
            observed.await
        })
        .await
        .unwrap()
    }

    /// The chat on `device` to where it has `text` in it.
    pub(crate) async fn until_says(&self, device: &str, text: &str) {
        let mut chat = self.observe(device).await;
        chat.observe_until(|events| says(events, text), self.ground.patience())
            .await
            .unwrap();
    }

    /// The rows `device` keeps of the chat, without opening it: that would ask
    /// for its sandbox again.
    async fn rows(&self, device: &str) -> Vec<String> {
        let chat = store::AgentKey {
            host: self.sandbox.as_bytes().to_vec(),
            agent: self.agent.as_bytes().to_vec(),
        };
        let runtime = self.net.runtime(device).unwrap();
        let rows = runtime.read_store(move |store| store.last_n(&chat, 50).unwrap_or_default());
        rows.await
            .unwrap()
            .into_iter()
            .map(|row| row.text)
            .collect()
    }

    /// For its devices so much time goes by. What a machine has to do takes
    /// as long as it takes.
    async fn passes(&self, by: Duration) {
        match self.ground.is_real() {
            true => tokio::time::sleep(by).await,
            false => drop(self.net.advance(by).unwrap()),
        }
    }

    /// What `does` comes to, while time goes by fast for the world's devices:
    /// they are all it waits for.
    async fn hurried<T>(&self, does: impl Future<Output = T>) -> T {
        let hurries = async {
            loop {
                tokio::time::sleep(Duration::from_millis(20)).await;
                self.passes(Duration::from_secs(1)).await;
            }
        };
        tokio::select! {
            comes_to = does => comes_to,
            () = hurries => unreachable!("time goes on"),
        }
    }

    /// The phone wants notifications, and the desk knows where to send them.
    async fn phone_wants_to_be_told(&self) {
        let phone = self.net.runtime(PHONE).unwrap();
        phone.want_notifications(Some(vec![5; 32]));
        let desk = self.net.runtime("desk").unwrap();
        self.until("the desk to know where to send", || async {
            let hosts = desk.read_store(|store| store.trusted_hosts().unwrap());
            let mut hosts = hosts.await.unwrap().into_iter();
            hosts
                .any(|host| host.push_key.is_some())
                .then_some(())
                .ok_or("no phone wants them")
        })
        .await
        .unwrap();
    }

    /// The last thing the phone was sent about this chat, once that is
    /// `count`.
    async fn told(&self, count: usize) -> Push {
        self.until("the phone to be told", || async {
            let sent = self.pushes.0.lock().unwrap().len();
            (sent >= count).then_some(()).ok_or(sent)
        })
        .await
        .unwrap();
        let sent = self.pushes.0.lock().unwrap().clone();
        assert_eq!(sent.len(), count, "{sent:?}");
        let push = sent.last().unwrap().clone();
        assert_eq!(push.host_id, self.sandbox.as_bytes());
        assert_eq!(push.agent_id, self.agent.as_bytes());
        push
    }

    pub(crate) async fn machines(&self) -> Vec<Machine> {
        self.ground.provider().list().await.unwrap().machines
    }

    /// Those, which a computer where they were turned off has none of.
    async fn left(&self) -> Result<Vec<Machine>, ProviderError> {
        match &self.ground {
            Ground::Computer(computer) if !computer.holds_any() => Ok(Vec::new()),
            ground => Ok(ground.provider().list().await?.machines),
        }
    }

    pub(crate) async fn until_power(&self, wanted: Power) {
        self.until(&format!("the machine to be {wanted:?}"), || async {
            match self.machines().await.first() {
                Some(machine) if machine.power == wanted => Ok(()),
                other => Err(format!("{other:?}")),
            }
        })
        .await
        .unwrap();
    }

    /// How often `device` threw away what it had of the sandbox, once it has
    /// anything.
    async fn generation(&self, device: &str) -> u64 {
        let host = self.sandbox;
        self.until("the sandbox's generation", || async {
            let runtime = self.net.runtime(device).unwrap();
            runtime
                .read_store(move |store| store.host_generation(host.as_bytes()).unwrap())
                .await
                .unwrap()
                .ok_or("none yet")
        })
        .await
        .unwrap()
    }

    /// What `device` has of the sandbox in the shared list.
    pub(crate) fn shared(&self, device: &str) -> Option<Sandbox> {
        let runtime = self.net.runtime(device).unwrap();
        runtime.shared().read(|list| sandbox(list, self.sandbox))
    }

    pub(crate) async fn preview_delete(&self, device: &str) -> wire::PreviewDeleteSandboxResponse {
        let asked = wire::PreviewDeleteSandboxRequest {
            sandbox_id: self.sandbox.as_bytes().to_vec(),
        };
        let mut service = self.service(device).await;
        let preview = service.preview_delete_sandbox(asked).await.unwrap();
        preview.into_inner()
    }

    /// Deletes the sandbox on `device`, and waits until it is nowhere.
    async fn delete(&self, device: &str) {
        let asked = wire::DeleteSandboxRequest {
            sandbox_id: self.sandbox.as_bytes().to_vec(),
        };
        let mut service = self.service(device).await;
        service.delete_sandbox(asked).await.unwrap();
        self.until_nowhere().await;
    }

    pub(crate) async fn until_nowhere(&self) {
        self.until("the sandbox to be nowhere", || async {
            let machines = self.left().await.map_err(|error| error.to_string())?;
            let mut has_it = Vec::new();
            for device in self.net.host_names() {
                let agent = self.agent;
                let runtime = self.net.runtime(&device).unwrap();
                let row = runtime
                    .read_store(move |store| store.agent_by_id(agent.as_bytes()).unwrap())
                    .await
                    .unwrap();
                if row.is_some() {
                    has_it.push(device);
                }
            }
            (machines.is_empty() && has_it.is_empty())
                .then_some(())
                .ok_or(format!("{machines:?}, and its chat on {has_it:?}"))
        })
        .await
        .unwrap();
    }

    /// The key of the question the chat waits on.
    async fn until_asked(&self, device: &str) -> String {
        let open = |events: &[wire::SessionEvent]| {
            let snapshot = events.iter().rev().find_map(|event| match &event.of {
                Some(wire::session_event::Of::Snapshot(snapshot)) => Some(snapshot),
                _ => None,
            })?;
            let body = wire::ClaudeSnapshot::decode(&*snapshot.body).unwrap();
            body.asks.first().map(|ask| ask.key.clone())
        };
        let mut chat = self.observe(device).await;
        let events = chat
            .observe_until(|events| open(events).is_some(), self.ground.patience())
            .await
            .unwrap();
        open(events).unwrap()
    }

    async fn answer(
        &self,
        device: &str,
        ask: &str,
    ) -> Result<wire::SendInputResponse, client::RpcError> {
        let input = interpret::claude_input(
            Uuid::new_v4().as_bytes().to_vec(),
            &interpret::FixtureInput::Answer {
                ask: ask.to_owned(),
                answer: serde_json::json!({ "selected": [0] }),
            },
        )
        .unwrap();
        let person = self.net.person(device).await.unwrap();
        person.agent(&self.chat()).send_input(input).await
    }

    /// Asks again for as long as it says that it is only just starting.
    pub(crate) async fn sleep_now(&self, device: &str) {
        self.until("it to be told to sleep", || async {
            let asked = wire::SleepNowRequest {
                sandbox_id: self.sandbox.as_bytes().to_vec(),
            };
            self.service(device).await.sleep_now(asked).await
        })
        .await
        .unwrap();
    }

    pub(crate) async fn until_turns(&self, device: &str, wanted: usize) {
        let ended = |events: &[wire::SessionEvent]| {
            let turns = events.iter().filter_map(|event| match &event.of {
                Some(wire::session_event::Of::Turn(entry)) => entry
                    .turn
                    .as_ref()
                    .filter(|turn| turn.outcome() == wire::TurnOutcome::Completed),
                _ => None,
            });
            let ids: std::collections::BTreeSet<u64> = turns.map(|turn| turn.id).collect();
            ids.len() >= wanted
        };
        let mut chat = self.observe(device).await;
        chat.observe_until(ended, self.ground.patience())
            .await
            .unwrap();
    }

    pub(crate) async fn end(self) {
        drop(self.ends);
        self.net.shutdown().await.unwrap();
    }
}

fn two_turns() -> Vec<Step> {
    vec![
        text(OPENED),
        Step::TurnEnd,
        text("It is closed."),
        Step::TurnEnd,
    ]
}

#[tokio::test(flavor = "multi_thread")]
async fn a_task_is_done_in_a_sandbox_which_sleeps_and_wakes_for_the_next_message() {
    let world = World::new(&["desk"], quick(), many_turns()).await;
    let asked = Instant::now();
    world.start("desk").await;
    world.until_says("desk", "Reply 1.").await;
    world.ground.took("a start", asked);
    // Nobody picked one, and nobody may be there to ask. The pretend Claude
    // has no model that takes auto.
    let runtime = world.net.runtime("desk").unwrap();
    let agent = world.agent;
    let row = runtime.read_store(move |store| store.agent_by_id(agent.as_bytes()).unwrap());
    let status = row.await.unwrap().unwrap().status;
    let permission = status.settings().permission.as_deref();
    assert_eq!(permission, Some("bypassPermissions"));
    drop(runtime);
    let generation = world.generation("desk").await;
    for (sleep, turns) in world.ground.sleeps().into_iter().zip(2..) {
        world.until_power(Power::Asleep).await;
        tokio::time::sleep(sleep).await;
        let asked = Instant::now();
        world.send("desk", "Again.").await.unwrap();
        // Its words start over where a long sleep lost the machine's memory.
        world.until_turns("desk", turns).await;
        world.ground.took(&format!("a wake after {sleep:?}"), asked);
        assert_eq!(world.generation("desk").await, generation);
    }
    assert_eq!(world.machines().await.len(), 1);
    world.end().await;
}

/// Settling a chat leaves its sandbox asleep, and a message to it later, from
/// whichever device, wakes the sandbox and has the agent go on.
#[tokio::test(flavor = "multi_thread")]
async fn a_settled_chat_goes_on_when_it_is_written_to() {
    let world = World::new(&["desk", "laptop"], quick(), many_turns()).await;
    world.start("desk").await;
    world.until_says("desk", "Reply 1.").await;
    let desk = world.net.person("desk").await.unwrap();
    let chat = desk.agent(&world.chat());
    chat.set_filing(wire::Filing::Closed).await.unwrap();
    world.until_power(Power::Asleep).await;
    let laptop = world.net.person("laptop").await.unwrap();
    let again = net_harness::submission(b"open-the-shop-02", "Again.");
    let resumed = laptop.agent(&world.chat()).resume(Some(again)).await;
    resumed.unwrap();
    world.until_turns("laptop", 2).await;
    let agent = world.agent;
    let runtime = world.net.runtime("desk").unwrap();
    let row = runtime.read_store(move |store| store.agent_by_id(agent.as_bytes()).unwrap());
    let row = row.await.unwrap().unwrap();
    assert!(!row.is_closed(), "{row:?}");
    drop((desk, laptop, runtime));
    world.end().await;
}

/// A chat whose sandbox can't be started is settled all the same, on every
/// device. The sandbox hears so once it is up, and a message has the chat go
/// on instead.
#[tokio::test(flavor = "multi_thread")]
async fn a_chat_whose_sandbox_cannot_start_is_settled_without_it() {
    let world = World::new(&["desk", "laptop"], quick(), many_turns()).await;
    let Ground::Pretend(folders) = world.ground.clone() else {
        return world.end().await;
    };
    world.start("desk").await;
    world.until_says("desk", "Reply 1.").await;
    world.until_says("laptop", "Reply 1.").await;
    let is_filed = async |device: &str, closed: bool| {
        let agent = world.agent;
        world
            .until(
                &format!("{device} to have it settled: {closed}"),
                || async {
                    let runtime = world.net.runtime(device).unwrap();
                    let row = runtime
                        .read_store(move |store| store.agent_by_id(agent.as_bytes()).unwrap())
                        .await;
                    let row = row.unwrap().unwrap();
                    (row.is_closed() == closed).then_some(()).ok_or(row.filing)
                },
            )
            .await
            .unwrap();
    };
    let desk = world.net.person("desk").await.unwrap();
    let chat = desk.agent(&world.chat());
    let settle_unheard = async || {
        world.until_power(Power::Asleep).await;
        folders.rules().refuse(Some(ProviderError::Plan {
            said: "Your credit is used up.".into(),
        }));
        let settled = chat.set_filing(wire::Filing::Closed).await.unwrap();
        assert_eq!(settled.filing(), wire::Filing::Closed);
        for device in ["desk", "laptop"] {
            is_filed(device, true).await;
        }
        folders.rules().refuse(None);
        assert_eq!(world.machines().await[0].power, Power::Asleep);
    };

    settle_unheard().await;
    let want = wire::WantAwakeRequest {
        sandbox_id: world.sandbox.as_bytes().to_vec(),
    };
    let mut service = world.service("desk").await;
    let wanted = service.want_awake(want).await.unwrap();
    world
        .until("the sandbox to hear of it", || async {
            let unheard = world.shared("desk").unwrap().filing_is_unheard();
            (!unheard).then_some(()).ok_or("it has not")
        })
        .await
        .unwrap();
    is_filed("desk", true).await;
    drop(wanted);
    chat.set_filing(wire::Filing::Open).await.unwrap();

    settle_unheard().await;
    let again = net_harness::submission(b"open-the-shop-02", "Again.");
    chat.resume(Some(again)).await.unwrap();
    world.until_turns("desk", 2).await;
    for device in ["desk", "laptop"] {
        is_filed(device, false).await;
    }
    drop(desk);
    world.end().await;
}

/// A message from the phone to a sandbox on the person's own computer, asleep
/// and awake, by way of the computer.
async fn is_reached_through_its_computer(world: &World) {
    world.start(PHONE).await;
    world.until_says(PHONE, "Reply 1.").await;
    let sandbox = world.sandbox;
    for turns in 2..4 {
        world.until_power(Power::Asleep).await;
        let asked = Instant::now();
        world.send(PHONE, "Again.").await.unwrap();
        world.until_turns(PHONE, turns).await;
        world.ground.took("a wake through the computer", asked);
        for (device, via) in [
            ("computer", wire::RouteKind::Local),
            (PHONE, wire::RouteKind::Relay),
        ] {
            let online = wire::trusted::Reach::Online(wire::Online::via(via));
            let reads = |events: &[wire::InventoryEvent]| {
                let hosts = net_harness::observe::inventory_hosts(events);
                let host = hosts
                    .iter()
                    .find(|host| host.host_id() == sandbox.as_bytes());
                host.is_some_and(|host| host.reach() == Some(&online))
            };
            let mut inventory = world.net.observe_inventory(device).await.unwrap();
            inventory
                .observe_until(reads, world.ground.patience())
                .await
                .unwrap();
        }
    }
}

/// Nothing of it needs amux.sh: neither the person's devices nor the sandbox
/// have an account.
#[tokio::test(flavor = "multi_thread")]
async fn a_sandbox_on_ones_own_computer_needs_no_account() {
    let on = On::OwnComputer(None);
    let world = World::on(on, &["computer", PHONE], quick(), many_turns(), &[]).await;
    is_reached_through_its_computer(&world).await;
    assert_eq!(world.shared(PHONE).unwrap().machine.cloud, None);
    world.end().await;
}

/// The same on a free account, which gets a sandbox no token. Once it pays,
/// the sandbox is told one, in the middle of a turn too, and is on the relay
/// from then on.
#[tokio::test(flavor = "multi_thread")]
async fn a_sandbox_on_ones_own_computer_uses_the_relay_once_the_account_pays() {
    let mut steps = vec![
        text("On my way."),
        Step::TurnEnd,
        text("The paint has to dry."),
        Step::WaitFor { path: "go".into() },
        text(OPENED),
        Step::TurnEnd,
    ];
    steps.extend(many_turns());
    let on = On::OwnComputer(Some(net_harness::TierDecl::Free));
    let mut world = World::on(on, &["computer", PHONE], quick(), steps, &[]).await;
    world.start(PHONE).await;
    world.until_says(PHONE, "On my way.").await;
    assert_eq!(world.shared(PHONE).unwrap().machine.cloud, None);

    world.send(PHONE, "Paint it.").await.unwrap();
    world.until_says(PHONE, "The paint has to dry.").await;
    let pro = net_harness::TierDecl::Pro;
    world.net.set_tier("ada", pro).await.unwrap();
    let told = world.until("the sandbox to have a token", || async {
        let cloud = world.shared(PHONE).unwrap().machine.cloud;
        cloud.is_some().then_some(()).ok_or("none yet")
    });
    told.await.unwrap();
    let linked = world.until("the sandbox to be on the relay", || async {
        let links = world.net.relay().unwrap().links("ada").await;
        let is = links.iter().any(|(host, _)| *host == world.sandbox);
        is.then_some(()).ok_or(format!("{links:?}"))
    });
    linked.await.unwrap();
    // With the computer's amux gone, nothing else reaches it.
    world.net.kill_daemon("computer").await.unwrap();
    // It sleeps soon after its turn, and nothing could wake it then for a
    // phone that had not come back to it.
    let back = world.until("the phone to reach it without the computer", || async {
        let phone = world.net.edge(PHONE).unwrap();
        let mut its = phone
            .peer(world.sandbox)
            .await
            .map_err(|error| error.to_string())?;
        let answered = its.peer.follow_agents(wire::FollowAgentsRequest {}).await;
        answered.map_err(|status| status.to_string())
    });
    back.await.unwrap();
    world.net.open_gate("go").unwrap();
    world.until_says(PHONE, OPENED).await;
    world.until_power(Power::Asleep).await;
    // It alone can have the machine wake.
    world.net.restart_daemon("computer").await.unwrap();
    world.send(PHONE, "Again.").await.unwrap();
    world.until_turns(PHONE, 3).await;
    world.end().await;
}

/// On an account that does not pay, nothing would reach a machine at a
/// provider's: none is made, however long a task waits, and it is once the
/// account pays.
#[tokio::test(flavor = "multi_thread")]
async fn no_machine_is_made_until_the_account_pays() {
    let mut world = World::new(&["desk"], quick(), two_turns()).await;
    let free = net_harness::TierDecl::Free;
    world.net.set_tier("ada", free).await.unwrap();
    world.start("desk").await;
    let mut service = world.service("desk").await;
    let asked = wire::SubscribeSandboxesRequest {};
    let said = service.subscribe_sandboxes(asked).await.unwrap();
    until_said(&mut said.into_inner(), "that it needs Pro", |said| {
        let sandbox = said.sandboxes.first()?;
        (sandbox.trouble() == wire::SandboxTrouble::NeedsPro).then_some(())
    })
    .await;
    // However long it goes on. That a device did nothing has no sign of its
    // own, and one that would make it does so in the same moment.
    world.passes(Duration::from_secs(5 * 60)).await;
    let none = async || world.machines().await.is_empty();
    let window = Duration::from_millis(500);
    net_harness::holds_for("no machine is made", window, none)
        .await
        .unwrap();

    let pro = net_harness::TierDecl::Pro;
    world.net.set_tier("ada", pro).await.unwrap();
    world.until_says("desk", OPENED).await;
    world.end().await;
}

/// A sandbox stays when its account is disconnected, and cannot be used until
/// that is connected again. It is the same one then, with its chat.
#[tokio::test(flavor = "multi_thread")]
async fn a_sandbox_is_there_again_once_its_account_is_connected_again() {
    let world = World::new(&["desk"], quick(), many_turns()).await;
    world.start("desk").await;
    world.until_says("desk", "Reply 1.").await;
    world.until_power(Power::Asleep).await;
    let before = world.machines().await;
    let mut service = world.service("desk").await;
    let disconnect = wire::DisconnectSandboxProviderRequest {
        sandbox_provider_id: world.account.as_bytes().to_vec(),
    };
    service
        .disconnect_sandbox_provider(disconnect)
        .await
        .unwrap();
    let refused = world.send("desk", "Again.").await.unwrap_err();
    assert!(
        refused.to_string().contains("no longer connected"),
        "{refused}"
    );
    assert_eq!(world.machines().await, before);

    let steps = [
        Connect::Kind(wire::SandboxProviderKind::Boat as i32),
        Connect::Key("another-key".into()),
    ]
    .map(|step| wire::ConnectSandboxProviderRequest { step: Some(step) });
    let events = service.connect_sandbox_provider(futures_util::stream::iter(steps));
    let mut events = events.await.unwrap().into_inner();
    while events.message().await.unwrap().is_some() {}
    world.send("desk", "Again.").await.unwrap();
    world.until_turns("desk", 2).await;
    assert_eq!(world.machines().await.len(), 1);
    world.end().await;
}

/// Work that is about no repository is done in the machine's home.
#[tokio::test(flavor = "multi_thread")]
async fn a_task_with_no_repository_is_done_in_the_home_folder() {
    let world = World::new(&["desk"], quick(), two_turns()).await;
    let agent = wire::CreateAgentRequest {
        agent_id: world.agent.as_bytes().to_vec(),
        provider: "claude".into(),
        initial_prompt: Some(net_harness::submission(b"open-the-shop-01", "Open it.")),
        ..wire::CreateAgentRequest::default()
    };
    let asked = wire::StartTaskRequest {
        sandbox_id: world.sandbox.as_bytes().to_vec(),
        agent: Some(agent),
        ..wire::StartTaskRequest::default()
    };
    let mut service = world.service("desk").await;
    service.start_task(asked).await.unwrap();
    world.until_says("desk", OPENED).await;
    world.end().await;
}

/// Started with nothing written yet, as from a phone: the agent is up and
/// waits, for as long as any that has nothing to do, and takes its first
/// message then or from its sleep.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_started_with_no_message_waits_for_its_first() {
    let world = World::new(&["desk"], quick(), two_turns()).await;
    world.start_with("desk", None).await;
    let waits = world.until("the agent to wait", || async {
        let runtime = world.net.runtime("desk").unwrap();
        let agent = world.agent;
        let row = runtime.read_store(move |store| store.agent_by_id(agent.as_bytes()).unwrap());
        let phase = row.await.unwrap().map(|row| row.status.phase());
        (phase == Some(wire::Phase::Idle))
            .then_some(())
            .ok_or(format!("{phase:?}"))
    });
    waits.await.unwrap();
    let from = std::time::Instant::now();
    world.until_power(Power::Asleep).await;
    assert!(
        from.elapsed() >= Duration::from_millis(1_500),
        "{:?}",
        from.elapsed()
    );
    world.send("desk", "Open the shop.").await.unwrap();
    world.until_says("desk", OPENED).await;
    world.end().await;
}

/// The provider stops a machine at its limit whatever it is doing. A device
/// moves the limit on while a turn runs, and starts the machine again where
/// the provider does not let it.
#[cfg(feature = "live")]
#[tokio::test(flavor = "multi_thread")]
async fn a_turn_longer_than_a_machine_may_run_is_finished() {
    let real = Real::asked_for().expect("a real provider");
    let works = Duration::from_secs(real.works_secs);
    let steps = vec![
        text("The paint has to dry."),
        Step::Pause {
            ms: works.as_millis() as u64,
        },
        text(OPENED),
        Step::TurnEnd,
    ];
    let world = World::new(&["desk"], quick(), steps).await;
    world.start("desk").await;
    world.until_says("desk", "The paint has to dry.").await;
    tokio::time::sleep(works).await;
    world.until_says("desk", OPENED).await;
    assert_eq!(world.machines().await.len(), 1);
    world.end().await;
}

/// One that a device stopped had its links open, and they are dead as it
/// wakes. It dials afresh at once, not once each is found out.
#[tokio::test(flavor = "multi_thread")]
async fn a_sandbox_stopped_from_outside_dials_as_it_wakes() {
    let quick = quick();
    let traits = Traits {
        facts: Facts {
            sleeps_itself: None,
            stays_awake: None,
            ..quick.facts
        },
        ..quick
    };
    let world = World::new(&["desk"], traits, many_turns()).await;
    world.start("desk").await;
    world.until_says("desk", "Reply 1.").await;
    // A device lets one rest for half a minute before it stops it.
    world.hurried(world.until_power(Power::Asleep)).await;
    // By its own clock, longer than between two looks at that: a shorter
    // sleep leaves its links as they are.
    tokio::time::sleep(Duration::from_secs(6)).await;
    world.send("desk", "Again.").await.unwrap();
    world.until_says("desk", "Reply 2.").await;
    let dialled = "grep -ch 'resuming: dialling every host' $(find \"${PRETEND_MACHINE:-$HOME}\" -name daemon.log)";
    assert_eq!(world.on_machine(dialled).await.trim(), "1");
    world.end().await;
}

/// A Claude slow to begin holds the sandbox's first work up for longer than a
/// machine has to stand still for it to count. It did not stand still, and its
/// links stay as they are.
#[tokio::test(flavor = "multi_thread")]
async fn a_slow_first_start_keeps_the_sandboxs_links() {
    let quick = quick();
    let stays_up = Traits {
        facts: Facts {
            idle: Duration::from_secs(60),
            ..quick.facts
        },
        ..quick
    };
    let world = World::new(&["desk"], stays_up, many_turns()).await;
    let programs = world.net.host("desk").unwrap().dir.join("bin");
    let aside = programs.join("aside");
    std::fs::create_dir(&aside).unwrap();
    for file in ["claude", "claude.plan.json"] {
        std::fs::rename(programs.join(file), aside.join(file)).unwrap();
    }
    let slow = format!(
        "#!/bin/sh\n[ -e \"$HOME/began\" ] || sleep 7\ntouch \"$HOME/began\"\nexec '{}' \"$@\"\n",
        aside.join("claude").display()
    );
    std::fs::write(programs.join("claude"), slow).unwrap();
    os::fs::make_executable(&programs.join("claude")).unwrap();

    let asked = Instant::now();
    world.start("desk").await;
    world.until_says("desk", "Reply 1.").await;
    assert!(asked.elapsed() > Duration::from_secs(7), "it was not slow");
    // It looks at itself every second.
    tokio::time::sleep(Duration::from_secs(3)).await;
    let closed = "grep -hE 'closing every link|closed the programs' $(find \"${PRETEND_MACHINE:-$HOME}\" -name daemon.log) || true";
    assert_eq!(world.on_machine(closed).await.trim(), "");
    world.end().await;
}

/// The devices a person is told of as they pair another are their devices, and
/// no sandbox, however it stands: nobody pairs one, and it has its computer's
/// name.
#[tokio::test(flavor = "multi_thread")]
async fn a_device_is_paired_beside_a_sandbox_as_if_it_were_not_there() {
    let devices = [COMPUTER, "laptop", STRANGER];
    let on = On::OwnComputer(None);
    let mut world = World::on(on, &devices, quick(), two_turns(), &[]).await;
    world.start(COMPUTER).await;
    world.until_says(COMPUTER, OPENED).await;
    for stands in [Some(Power::Running), Some(Power::Asleep), None] {
        match stands {
            Some(power) => {
                world.until_power(power).await;
            }
            None => world.ground.vanish(&world.machines().await[0].id).await,
        }
        let mut computer = pairer(&world.net, COMPUTER).await;
        let mut stranger = pairer(&world.net, STRANGER).await;
        let paired = async |of: &mut net_harness::pairing::Pairer| {
            let listed = of.admin.list_peers(wire::ListPeersRequest {}).await;
            let peers = listed.unwrap().into_inner().peers.into_iter();
            peers.map(|peer| peer.name).collect::<Vec<_>>()
        };
        assert_eq!(paired(&mut computer).await, ["laptop"], "{stands:?}");
        let asked = wire::ListSshMachinesRequest {};
        let over_ssh = computer.admin.list_ssh_machines(asked).await.unwrap();
        assert_eq!(over_ssh.into_inner().others, ["laptop"], "{stands:?}");

        let mut asking = computer.ask(row_of(&world.net, STRANGER)).await.unwrap();
        let compare = asking.compare().await.unwrap();
        assert_eq!(compare.others.unwrap().names, ["laptop"], "{stands:?}");
        let waiting = stranger.asked().await.unwrap();
        let (said, answered) = tokio::join!(
            computer.answer(&compare.token, YES_OTHERS_TOO),
            stranger.answer(&waiting.token, YES)
        );
        said.unwrap();
        answered.unwrap();
        asking.paired().await.unwrap();
        world
            .until("the laptop to be paired with it too", || async {
                let now = paired(&mut stranger.clone()).await;
                (now == [COMPUTER, "laptop"])
                    .then_some(())
                    .ok_or(now.join(", "))
            })
            .await
            .unwrap();
        for other in [COMPUTER, "laptop"] {
            // The first removal may have told all of them already.
            let _ = world.net.untrust(STRANGER, other).await;
            let _ = world.net.untrust(other, STRANGER).await;
        }
    }
    world.end().await;
}

/// Replies that tell themselves apart.
pub(crate) fn many_turns() -> Vec<Step> {
    vec![Step::Repeat {
        times: 30,
        steps: vec![text("Reply {pass}."), Step::TurnEnd],
        played: 0,
    }]
}

/// A machine that lost its memory asleep wakes as an ordinary restart, and
/// answers for a while as one nothing was ever put on. Neither has a device
/// throw away its copy of the chat, or the sandbox start one over.
#[tokio::test(flavor = "multi_thread")]
async fn a_sandbox_that_forgets_and_wakes_before_its_disk_does_keeps_its_chat() {
    let world = World::new(&["desk"], forgetful(), two_turns()).await;
    world.start("desk").await;
    world.until_says("desk", OPENED).await;
    let look = format!("{IN_SHOP} && cat .gitignore .git/HEAD");
    let set_up = world.on_machine(&look).await;
    assert_eq!(set_up, "node_modules\nref: refs/heads/open-the-shop\n");
    let generation = world.generation("desk").await;
    world.until_power(Power::Asleep).await;
    world.send("desk", "Close it.").await.unwrap();
    world.until_turns("desk", 2).await;
    assert_eq!(world.generation("desk").await, generation);
    world.end().await;
}

/// What was installed since amux started there is found as in a terminal, by
/// an agent whose process starts after it.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_in_a_sandbox_finds_what_a_terminal_there_would() {
    // One that starts again does these again.
    let looks = "echo \"$PATH\" > \"$HOME/seen\"".to_owned();
    let steps = vec![Step::Spawn { command: looks }, text(OPENED), Step::TurnEnd];
    let world = World::new(&["desk"], forgetful(), steps).await;
    world.start("desk").await;
    world.until_says("desk", OPENED).await;
    let installs = "for file in .profile .zprofile; do \
                    echo 'PATH=\"$HOME/.new-tool/bin:$PATH\"' >> \"$HOME/$file\"; done";
    world.on_machine(installs).await;
    world.until_power(Power::Asleep).await;
    world.send("desk", "Is it there?").await.unwrap();
    world.until_turns("desk", 2).await;
    let seen = world.until("the agent to look", || async {
        let seen = world.on_machine("cat \"$HOME/seen\" 2>&1 || true").await;
        match seen.contains("/.new-tool/bin:") {
            true => Ok(seen),
            false => Err(seen),
        }
    });
    let seen = seen.await.unwrap();
    assert!(seen.contains("/usr/bin"), "{seen}");
    world.end().await;
}

/// The device that starts a task is shut before the task is done.
#[tokio::test(flavor = "multi_thread")]
async fn a_task_is_done_with_every_device_off() {
    let mut world = World::new(&["desk"], quick(), two_turns()).await;
    world.start("desk").await;
    world
        .until("the sandbox to have its task", || async {
            world
                .shared("desk")
                .is_some_and(|shared| shared.machine.told)
                .then_some(())
                .ok_or("not told")
        })
        .await
        .unwrap();
    world.net.stop_daemon("desk").await.unwrap();
    match world.ground.provider().facts().sleeps_itself {
        Some(_) => world.until_power(Power::Asleep).await,
        // Only a device stops it, or its limit: that is long after the task.
        None => tokio::time::sleep(REAL_IDLE).await,
    }
    world.net.restart_daemon("desk").await.unwrap();
    world.until_says("desk", OPENED).await;
    world.until_power(Power::Asleep).await;
    world.end().await;
}

/// The sandbox has closed its links and its machine is being stopped, which
/// here takes longer than a message to it.
#[tokio::test(flavor = "multi_thread")]
async fn a_message_sent_as_it_falls_asleep_is_answered() {
    let slow = Traits {
        stopping: Duration::from_secs(5),
        ..quick()
    };
    let world = World::new(&["desk"], slow, many_turns()).await;
    world.start("desk").await;
    world.until_says("desk", "Reply 1.").await;
    match world.ground.is_real() {
        false => world.until_power(Power::Stopping).await,
        // It may not say so, and takes about ten seconds.
        true => tokio::time::sleep(REAL_IDLE + Duration::from_secs(4)).await,
    }
    world.send("desk", "Again.").await.unwrap();
    world.until_says("desk", "Reply 2.").await;
    assert_eq!(world.machines().await.len(), 1);
    world.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_create_whose_answer_is_lost_makes_one_machine() {
    let world = World::new(&["desk"], quick(), two_turns()).await;
    world.ground.lose_next_create();
    world.start("desk").await;
    world.until_says("desk", OPENED).await;
    assert_eq!(world.machines().await.len(), 1);
    world.end().await;
}

/// A plan with two machines at once, which counts the starts it refuses for
/// want of a place. Those that wait for one say so, and use up no start before
/// it is there.
#[tokio::test(flavor = "multi_thread")]
async fn four_tasks_with_two_places_are_all_answered_and_use_up_few_starts() {
    let traits = Traits {
        most_awake: 2,
        ..quick()
    };
    let mut world = World::new(&["desk"], traits, two_turns()).await;
    let Ground::Pretend(folders) = world.ground.clone() else {
        return world.end().await;
    };
    let mut chats = Vec::new();
    for at in 0..4_u8 {
        (world.sandbox, world.agent) = (Uuid::new_v4(), Uuid::new_v4());
        let first = net_harness::submission(&[at; 16], "Open the shop.");
        let asked = world.task(&format!("shop-{at}"), Some(first));
        let mut service = world.service("desk").await;
        service.start_task(asked).await.unwrap();
        chats.push((world.sandbox, world.agent));
    }
    // Each says why it waits, whether it was refused or never asked.
    let mut told = world.sandboxes("desk").await;
    until_said(&mut told, "two to wait for a place", |now| {
        let trouble =
            |one: &&wire::SandboxStatus| one.trouble() == wire::SandboxTrouble::TooManyAwake;
        (now.sandboxes.iter().filter(trouble).count() == 2).then_some(())
    })
    .await;
    for (sandbox, agent) in chats {
        (world.sandbox, world.agent) = (sandbox, agent);
        // Once there is a place, the first in line is to look again: that
        // time goes by here, once for each look at what is up.
        let mut looks = None;
        world
            .until("it to be answered", || {
                let is_free = {
                    let rules = folders.rules();
                    rules.awake() < 2 && looks.replace(rules.looks) != Some(rules.looks)
                };
                let world = &world;
                async move {
                    if is_free {
                        world.passes(Duration::from_secs(5)).await;
                    }
                    let rows = world.rows("desk").await;
                    let is_answered = rows.iter().any(|row| row == OPENED);
                    is_answered.then_some(()).ok_or(format!("{rows:?}"))
                }
            })
            .await
            .unwrap();
    }
    let starts = folders.rules().starts.len();
    assert!((4..=6).contains(&starts), "{starts} starts for four tasks");
    world.end().await;
}

/// Somebody deletes the machine in the provider's console. The chat says so,
/// no other machine is made in its place, and it can be deleted.
#[tokio::test(flavor = "multi_thread")]
async fn a_machine_deleted_behind_our_back_is_said_to_be_gone() {
    let world = World::new(&["desk"], quick(), two_turns()).await;
    world.start("desk").await;
    world.until_says("desk", OPENED).await;
    world.until_power(Power::Asleep).await;
    let machine = world.machines().await.remove(0);
    world.ground.vanish(&machine.id).await;
    // Its provider may leave one out of a listing or two.
    let refused = world.hurried(world.send("desk", "Close it.")).await;
    let refused = refused.unwrap_err();
    assert!(
        refused.to_string().contains("no longer has it"),
        "{refused}"
    );
    world.until_says("desk", OPENED).await;
    let preview = world.preview_delete("desk").await;
    assert!(preview.unreachable.is_some());
    assert!(world.machines().await.is_empty());
    let amux = net_harness::Binaries::built().amux();
    let removed = tokio::process::Command::new(amux)
        .arg("--config")
        .arg(&world.net.host("desk").unwrap().config)
        .args(["rm", "open-the-shop"])
        .output();
    let removed = removed.await.unwrap();
    let said = String::from_utf8_lossy(&removed.stderr);
    assert!(removed.status.success(), "{said}");
    world.until_nowhere().await;
    world.end().await;
}

/// Its person is told on their phone, though their message is refused at once,
/// and once however often they write. A tap there opens the chat they wrote in.
#[tokio::test(flavor = "multi_thread")]
async fn a_phone_is_told_once_of_a_key_that_is_refused() {
    let world = World::new(&["desk", PHONE], quick(), many_turns()).await;
    let Ground::Pretend(folders) = world.ground.clone() else {
        return world.end().await;
    };
    world.phone_wants_to_be_told().await;
    world.start("desk").await;
    world.until_says("desk", "Reply 1.").await;
    world.until_power(Power::Asleep).await;
    folders.rules().refuse(Some(ProviderError::SignIn {
        said: "This key has ended.".into(),
    }));
    for _ in 0..2 {
        world.send("desk", "Go on.").await.unwrap_err();
        world.passes(Duration::from_secs(60)).await;
        let push = world.told(1).await;
        assert_eq!(push.name, "open-the-shop");
        let phone = host_id(&world.net, PHONE);
        assert_eq!(push.recipients[0].host_id, phone.as_bytes());
        let account = world.account;
        assert_eq!(push.what, stopped(account, wire::SandboxStop::Key));
    }
    // Its person connects it again, as the notification asks them to.
    let desk = world.net.runtime("desk").unwrap();
    let name = format!("sandbox-provider/{}", world.account);
    let account = desk.shared().read(|list| list.get(&name).unwrap().to_vec());
    let mut account = wire::SharedSandboxProvider::decode(&*account).unwrap();
    account.label = "pretend again".into();
    desk.shared().set(&name, account.encode_to_vec()).unwrap();
    drop(desk);
    folders.rules().refuse(None);
    world.send("desk", "Go on.").await.unwrap();
    world.until_turns("desk", 2).await;
    world.told(1).await;
    world.end().await;
}

fn stopped(about: Uuid, why: wire::SandboxStop) -> Pushed {
    Pushed::Sandbox {
        about: about.as_bytes().to_vec(),
        said: wire::Said::SandboxStopped {
            runs_on: "boat".into(),
            why,
        },
    }
}

/// Every sandbox is called as what it runs on, so a list tells them apart by
/// their agents. What it prints is a name anywhere, and what there is is
/// listed by names that are.
#[tokio::test(flavor = "multi_thread")]
async fn a_sandbox_is_known_by_the_name_it_is_listed_under() {
    let world = World::new(&["desk"], quick(), many_turns()).await;
    world.start("desk").await;
    let other = Uuid::new_v4();
    let task = wire::StartTaskRequest {
        sandbox_id: other.as_bytes().to_vec(),
        agent: Some(wire::CreateAgentRequest {
            agent_id: Uuid::new_v4().as_bytes().to_vec(),
            ..world.task("mend-the-till", None).agent.unwrap()
        }),
        ..world.task("mend-the-till", None)
    };
    let mut service = world.service("desk").await;
    service.start_task(task).await.unwrap();
    world.until_says("desk", "Reply 1.").await;
    let desk = world.net.runtime("desk").unwrap();
    let agent = desk.resolve_agent("boat/open-the-shop").await.unwrap();
    assert_eq!(agent.agent_id, world.agent.as_bytes());
    let agent = desk.resolve_agent("mend-the-till@boat").await.unwrap();
    assert_eq!(agent.host_id, other.as_bytes());
    assert_eq!(desk.resolve_host("boat/mend-the-till").unwrap(), other);
    assert!(desk.resolve_agent("desk/open-the-shop").await.is_err());
    let unknown = desk.resolve_host("nowhere").unwrap_err().to_string();
    let (_, known) = unknown.rsplit_once(": ").unwrap();
    let mut known: Vec<_> = known.split(", ").collect();
    known.sort_unstable();
    assert_eq!(known, ["boat/mend-the-till", "boat/open-the-shop", "desk"]);
    drop(desk);
    world.end().await;
}

/// The agent ends with why, and nothing else says it again.
#[tokio::test(flavor = "multi_thread")]
async fn a_branch_that_is_not_there_is_said_once() {
    let world = World::new(&["desk"], quick(), two_turns()).await;
    let first = net_harness::submission(b"open-the-shop-01", "Open the shop.");
    let from = wire::start_from::At::Branch("no-such-branch".into());
    let task = wire::StartTaskRequest {
        start_from: Some(wire::StartFrom { at: Some(from) }),
        ..world.task("open-the-shop", Some(first))
    };
    let mut service = world.service("desk").await;
    service.start_task(task).await.unwrap();
    let mut said = world.sandboxes("desk").await;
    let desk = world.net.runtime("desk").unwrap();
    let why = world.until("the agent to end", || async {
        let agent = desk.resolve_agent("open-the-shop").await;
        let agent = agent.map_err(|error| error.to_string())?;
        agent.exit_words().ok_or("it has not ended".to_owned())
    });
    let why = why.await.unwrap();
    assert_eq!(why, format!("There is no branch no-such-branch in {SHOP}."));
    until_said(&mut said, "nothing more to be said of it", |now| {
        let one = now.sandboxes.first()?;
        (one.step() == wire::SandboxStep::Ready).then(|| {
            assert_eq!(one.trouble(), wire::SandboxTrouble::Unspecified);
        })
    })
    .await;
    // Nothing was checked out, so there is nothing to lose.
    let would_lose = world.preview_delete("desk").await;
    assert_eq!(would_lose, wire::PreviewDeleteSandboxResponse::default());
    drop(desk);
    world.end().await;
}

/// Its agent ended with it, which a device that was off has not heard. The
/// first message starts the agent again and is answered, and is there once.
#[tokio::test(flavor = "multi_thread")]
async fn a_message_after_amux_was_killed_in_a_sandbox_is_answered() {
    let mut world = World::new(&["desk"], quick(), many_turns()).await;
    world.start("desk").await;
    world.until_says("desk", "Reply 1.").await;
    let machine = world.machines().await.remove(0);
    world.net.stop_daemon("desk").await.unwrap();
    world.ground.kill_amux(&machine.id).await;
    world.net.restart_daemon("desk").await.unwrap();
    world.send("desk", "Sweep the floor.").await.unwrap();
    world.until_turns("desk", 2).await;
    let mut chat = world.observe("desk").await;
    let caught_up = net_harness::observe::caught_up;
    let events = chat.observe_until(caught_up, world.ground.patience()).await;
    let asked = format!("{:?}", events.unwrap());
    assert_eq!(asked.matches("Sweep the floor.").count(), 1, "{asked}");
    world.end().await;
}

/// Deleting says what only the sandbox has, and leaves nothing: not the
/// machine, not the chat on any device.
#[tokio::test(flavor = "multi_thread")]
async fn a_deleted_sandbox_says_what_it_would_lose_and_leaves_nothing() {
    let world = World::new(&["desk", "laptop"], quick(), two_turns()).await;
    world.start("desk").await;
    world.until_says("desk", OPENED).await;
    world.until_says("laptop", OPENED).await;
    world.until_power(Power::Asleep).await;
    let nothing = world.preview_delete("desk").await;
    assert_eq!(nothing, wire::PreviewDeleteSandboxResponse::default());

    // Asking woke it.
    world
        .on_machine(&format!(
            "{IN_SHOP} && echo 12.40 > till.txt && echo Sold. > ~/report.md"
        ))
        .await;
    world.until_power(Power::Asleep).await;
    let preview = world.preview_delete("laptop").await;
    assert_eq!(preview.unreachable, None);
    let lost: Vec<(u32, &[String])> = preview
        .unpushed
        .iter()
        .map(|work| (work.changed_files, &*work.first_outside_git))
        .collect();
    let there = world
        .on_machine(&format!("{IN_SHOP} && ls && git status; ls ~"))
        .await;
    let report = ["report.md".to_owned()];
    assert_eq!(lost, [(1, &[][..]), (0, &report[..])], "{there}");
    // Both say so in a list from then on, without asking it.
    for device in ["desk", "laptop"] {
        let person = world.net.person(device).await.unwrap();
        let says = world.until("what isn't pushed is in the list", || async {
            let said = person.sandboxes().now().await.unwrap().unwrap();
            let folders = &said.sandboxes[0].unpushed;
            let count =
                |work: &wire::UnpushedCount| (work.changed_files, work.has_files_outside_git);
            let lost: Vec<(u32, bool)> = folders.iter().map(count).collect();
            let is_said = lost == [(1, false), (0, true)];
            is_said.then_some(()).ok_or(format!("{lost:?}"))
        });
        says.await.unwrap();
    }
    world.delete("laptop").await;
    world.end().await;
}

/// Four weeks after its chat is settled a sandbox goes by itself, once it has
/// said that everything in it is pushed. One that said it has work which isn't
/// is left asleep, until somebody was in it and it no longer has.
#[tokio::test(flavor = "multi_thread")]
async fn a_sandbox_settled_long_ago_goes_once_everything_in_it_is_pushed() {
    const DAY: Duration = Duration::from_secs(24 * 60 * 60);
    // One that clears disks left alone has each woken now and then as well.
    let quick = quick();
    let facts = Facts {
        touch_every: None,
        ..quick.facts
    };
    let keeps_disks = Traits { facts, ..quick };
    let mut world = World::new(&["desk"], keeps_disks, two_turns()).await;
    let Ground::Pretend(folders) = world.ground.clone() else {
        return world.end().await;
    };
    let mut settled = Vec::new();
    for has_work in [true, false] {
        (world.sandbox, world.agent) = (Uuid::new_v4(), Uuid::new_v4());
        settled.push((world.sandbox, world.agent));
        let first = net_harness::submission(b"open-the-shop-01", "Open the shop.");
        let task = world.task(&format!("task-{has_work}"), Some(first));
        let mut service = world.service("desk").await;
        service.start_task(task).await.unwrap();
        world.until_says("desk", OPENED).await;
        if has_work {
            world.preview_delete("desk").await;
            world
                .on_machine(&format!("{IN_SHOP} && echo 12.40 > till.txt"))
                .await;
        }
        let desk = world.net.person("desk").await.unwrap();
        let chat = desk.agent(&world.chat());
        chat.set_filing(wire::Filing::Closed).await.unwrap();
        world
            .until("it to be settled, and what it has said", || async {
                let it = world.shared("desk").ok_or("it is gone")?;
                let is_said = it.said.unpushed.is_some() && it.has_work() == has_work;
                (it.filed.settled_at_ms.is_some() && is_said)
                    .then_some(())
                    .ok_or("not yet")
            })
            .await
            .unwrap();
    }
    world
        .until("both to sleep", || async {
            let machines = world.machines().await;
            let asleep = |machine: &Machine| machine.power == Power::Asleep;
            (machines.len() == 2 && machines.iter().all(asleep))
                .then_some(())
                .ok_or(format!("{machines:?}"))
        })
        .await
        .unwrap();
    let (had_work, _) = settled[0];
    let wakes = || {
        let of = had_work.simple().to_string();
        let rules = folders.rules();
        let starts = rules.starts.iter();
        starts.filter(|(name, _)| name.0.contains(&of)).count()
    };
    let before = wakes();

    world.passes(28 * DAY).await;
    world
        .until("the one with no work to go", || async {
            let left = world.machines().await.len();
            (left == 1).then_some(()).ok_or(left)
        })
        .await
        .unwrap();
    (world.sandbox, world.agent) = settled[0];
    world.until_power(Power::Asleep).await;
    assert_eq!(wakes(), before, "it was woken to be asked again");

    world.preview_delete("desk").await;
    world.on_machine(&format!("{IN_SHOP} && rm till.txt")).await;
    world
        .until("the list to say that it has no work", || async {
            let it = world.shared("desk").ok_or("it is gone")?;
            (!it.has_work()).then_some(()).ok_or("it has")
        })
        .await
        .unwrap();
    world.until_power(Power::Asleep).await;
    world.passes(Duration::from_secs(60 * 60)).await;
    world.until_nowhere().await;
    world.end().await;
}

/// Each device keeps what a sandbox's agents used. It answers with it while the
/// sandbox sleeps, without waking it, and once it is gone.
#[tokio::test(flavor = "multi_thread")]
async fn what_a_sandbox_used_still_counts_asleep_and_deleted() {
    let world = World::new(&["desk", "laptop"], quick(), two_turns()).await;
    world.start("desk").await;
    world.until_says("desk", OPENED).await;
    let id = world.sandbox.as_bytes().to_vec();
    // What `device` answers that the sandbox used, and whether its agent is
    // gone.
    let used = async |device: &str| {
        let now = client::Clock::now_ms(&client::SystemClock);
        const QUARTER: i64 = 15 * 60_000;
        let until = (now / QUARTER + 1) * QUARTER;
        let edges = vec![until - 8 * QUARTER, until];
        let person = world.net.person(device).await.unwrap();
        let host = person.host(host_id(&world.net, device).as_bytes());
        let answer = host.activity(edges).await.unwrap();
        let agents = answer.agents.iter();
        let there = agents.filter(|agent| agent.sandbox_id == id);
        let deleted: Vec<bool> = there.map(|agent| agent.deleted).collect();
        let rows = answer.rows.iter();
        let of_it = rows.filter(|row| answer.agents[row.agent as usize].sandbox_id == id);
        (of_it.map(|row| row.tokens()).sum::<u64>(), deleted)
    };
    world.until_power(Power::Asleep).await;
    let kept = async |deleted: bool| {
        for device in ["desk", "laptop"] {
            let wanted = (110, vec![deleted]);
            world
                .until("both to have what it used", || async {
                    let has = used(device).await;
                    (has == wanted)
                        .then_some(())
                        .ok_or(format!("{device}: {has:?}"))
                })
                .await
                .unwrap();
        }
    };
    kept(false).await;
    assert_eq!(world.machines().await[0].power, Power::Asleep);
    world.delete("laptop").await;
    kept(true).await;
    world.end().await;
}

/// A sandbox goes with its last chat, however that is deleted: not with one
/// of several, and not while it has work that is nowhere else, until whoever
/// deletes it says that may go.
#[tokio::test(flavor = "multi_thread")]
async fn a_sandbox_goes_when_its_last_chat_is_deleted() {
    let world = World::new(&["desk", "laptop"], quick(), two_turns()).await;
    world.start("desk").await;
    world.until_says("desk", OPENED).await;
    let desk = world.net.person("desk").await.unwrap();
    let another = wire::CreateAgentRequest {
        folder: "/".into(),
        provider: "claude".into(),
        ..wire::CreateAgentRequest::default()
    };
    let sandbox = desk.host(world.sandbox.as_bytes());
    let another = sandbox.agents().create(another).await.unwrap();
    world
        .on_machine(&format!("{IN_SHOP} && echo 12.40 > till.txt"))
        .await;
    let another = wire::AgentRef {
        host_id: another.host_id,
        agent_id: another.agent_id,
    };
    desk.agent(&another).delete(false).await.unwrap();

    let refused = desk.agent(&world.chat()).delete(false).await.unwrap_err();
    assert!(
        refused.to_string().contains("1 changed file in "),
        "{refused}"
    );
    world.until_says("desk", OPENED).await;
    assert_eq!(world.machines().await.len(), 1);

    desk.agent(&world.chat()).delete(true).await.unwrap();
    drop(desk);
    world.until_nowhere().await;
    world.end().await;
}

/// A chat another device starts while the last one is being deleted is never
/// taken with the machine: it is refused, as the sandbox is ending. Here Git
/// takes as long as the other device needs.
#[tokio::test(flavor = "multi_thread")]
async fn a_chat_started_as_the_last_is_deleted_is_refused() {
    let world = World::new(&["desk", "laptop"], quick(), two_turns()).await;
    world.start("desk").await;
    for device in ["desk", "laptop"] {
        world.until_says(device, OPENED).await;
    }
    let slow = "printf '#!/bin/sh\ntouch ~/looking\nfor i in $(seq 200); do \
        test -e ~/go && break; sleep 0.1; done\nexit 1\n' > ~/slow && chmod +x ~/slow";
    world
        .on_machine(&format!(
            "{slow} && {IN_SHOP} && git config core.fsmonitor ~/slow"
        ))
        .await;
    let desk = world.net.person("desk").await.unwrap();
    let laptop = world.net.person("laptop").await.unwrap();
    let (chat, last) = (world.chat(), desk.clone());
    let deleting = tokio::spawn(async move { last.agent(&chat).delete(true).await });
    let looks = world.until("Git to be asked", || async {
        let said = world.on_machine("ls ~").await;
        said.contains("looking").then_some(()).ok_or(said)
    });
    looks.await.unwrap();

    let sandbox = world.sandbox;
    let mut starting = tokio::spawn(async move {
        let another = wire::CreateAgentRequest {
            folder: "/".into(),
            provider: "claude".into(),
            ..wire::CreateAgentRequest::default()
        };
        let sandbox = laptop.host(sandbox.as_bytes());
        sandbox.agents().create(another).await
    });
    // That it waits has no sign of its own.
    let early = tokio::time::timeout(Duration::from_secs(1), &mut starting).await;
    assert!(early.is_err(), "it was started: {early:?}");
    world.on_machine("touch ~/go").await;
    deleting.await.unwrap().unwrap();
    let refused = starting.await.unwrap().unwrap_err().to_string();
    assert!(refused.contains("last chat was deleted"), "{refused}");
    drop(desk);
    world.until_nowhere().await;
    world.end().await;
}

/// Two chats deleted at once, each by its own device, leave no machine with
/// none.
#[tokio::test(flavor = "multi_thread")]
async fn a_sandbox_goes_when_its_last_two_chats_are_deleted_at_once() {
    let world = World::new(&["desk", "laptop"], quick(), two_turns()).await;
    world.start("desk").await;
    world.until_says("laptop", OPENED).await;
    let desk = world.net.person("desk").await.unwrap();
    let laptop = world.net.person("laptop").await.unwrap();
    let another = wire::CreateAgentRequest {
        folder: "/".into(),
        provider: "claude".into(),
        ..wire::CreateAgentRequest::default()
    };
    let sandbox = desk.host(world.sandbox.as_bytes());
    let another = sandbox.agents().create(another).await.unwrap();
    let another = wire::AgentRef {
        host_id: another.host_id,
        agent_id: another.agent_id,
    };
    let chat = world.chat();
    let (one, other) = (desk.agent(&chat), laptop.agent(&another));
    let (one, other) = tokio::join!(one.delete(true), other.delete(true));
    one.unwrap();
    other.unwrap();
    world.until_nowhere().await;
    world.end().await;
}

/// What the first chat left in the repository is asked about when the last
/// one goes, wherever that one works, and so is a clone an agent made
/// somewhere of its own.
#[tokio::test(flavor = "multi_thread")]
async fn a_sandbox_is_not_deleted_over_work_of_a_chat_that_went_before() {
    let world = World::new(&["desk"], quick(), two_turns()).await;
    world.start("desk").await;
    world.until_says("desk", OPENED).await;
    let desk = world.net.person("desk").await.unwrap();
    let another = wire::CreateAgentRequest {
        folder: "/".into(),
        provider: "claude".into(),
        ..wire::CreateAgentRequest::default()
    };
    let sandbox = desk.host(world.sandbox.as_bytes());
    let another = sandbox.agents().create(another).await.unwrap();
    let another = wire::AgentRef {
        host_id: another.host_id,
        agent_id: another.agent_id,
    };
    let own = "git init -q ~/notes && echo 1 > ~/notes/a && echo 2 > ~/notes/b";
    world
        .on_machine(&format!("{IN_SHOP} && echo 12.40 > till.txt && {own}"))
        .await;
    desk.agent(&world.chat()).delete(false).await.unwrap();

    let refused = desk.agent(&another).delete(false).await.unwrap_err();
    let refused = refused.to_string();
    for left in ["1 changed file in ", "2 changed files in "] {
        assert!(refused.contains(left), "{refused}");
    }
    assert_eq!(world.machines().await.len(), 1);

    desk.agent(&another).delete(true).await.unwrap();
    drop(desk);
    world.until_nowhere().await;
    world.end().await;
}

/// Each of two devices has what the sandbox has after every sleep, whichever
/// of them woke it.
#[tokio::test(flavor = "multi_thread")]
async fn two_devices_each_keep_the_chat_through_its_sleeps() {
    let world = World::new(&["desk", "laptop"], quick(), many_turns()).await;
    world.start("desk").await;
    for device in ["desk", "laptop"] {
        world.until_says(device, "Reply 1.").await;
    }
    let generation = world.generation("desk").await;
    for (round, device) in [(2, "laptop"), (3, "desk")] {
        world.until_power(Power::Asleep).await;
        world.send(device, "Again.").await.unwrap();
        for device in ["desk", "laptop"] {
            world.until_says(device, &format!("Reply {round}.")).await;
            assert_eq!(world.generation(device).await, generation, "{device}");
        }
    }
    assert_eq!(world.machines().await.len(), 1);
    world.end().await;
}

/// A device that was off all the while lists the chat as its person last
/// named it, idle, and starts no machine for that. It does when the chat is
/// opened, and then has it whole.
#[tokio::test(flavor = "multi_thread")]
async fn a_device_that_never_heard_of_a_sandbox_lists_its_chat_and_leaves_it_asleep() {
    let mut world = World::new(&["desk", "laptop"], quick(), two_turns()).await;
    world.net.stop_daemon("laptop").await.unwrap();
    world.start("desk").await;
    world.until_says("desk", OPENED).await;
    let desk = world.net.person("desk").await.unwrap();
    desk.agent(&world.chat()).rename("the-shop").await.unwrap();
    drop(desk);
    world
        .until("the other devices to be told its name", || async {
            let chat = world.shared("desk").unwrap().said.chat.unwrap();
            (chat.name == "the-shop").then_some(()).ok_or(chat.name)
        })
        .await
        .unwrap();
    world.until_power(Power::Asleep).await;
    world.net.restart_daemon("laptop").await.unwrap();
    let listed = world
        .until("the laptop to list it", || async {
            let runtime = world.net.runtime("laptop").unwrap();
            let agent = world.agent;
            let row = runtime.read_store(move |store| store.agent_by_id(agent.as_bytes()).unwrap());
            row.await.unwrap().ok_or("no row")
        })
        .await
        .unwrap();
    assert_eq!(listed.name, "the-shop");
    assert_eq!(listed.status.phase(), wire::Phase::Idle);
    // However long it goes on. That a device did nothing has no sign of its
    // own, and one that would wake it does so in the same moment.
    world.passes(Duration::from_secs(5 * 60)).await;
    let sleeps = async || world.machines().await[0].power == Power::Asleep;
    let window = Duration::from_millis(500);
    net_harness::holds_for("it is left asleep", window, sleeps)
        .await
        .unwrap();
    world.until_says("laptop", OPENED).await;
    world.end().await;
}

/// The first thing said that `is` so.
pub(crate) async fn until_said<T>(
    said: &mut tonic::Streaming<wire::SubscribeSandboxesResponse>,
    what: &str,
    is: impl Fn(&wire::SubscribeSandboxesResponse) -> Option<T>,
) -> T {
    let mut last = None;
    let waits = async {
        while let Some(now) = said.message().await.unwrap() {
            if let Some(is) = is(&now) {
                return is;
            }
            last = Some(now);
        }
        panic!("it ended before {what}");
    };
    let waited = tokio::time::timeout(Duration::from_secs(60), waits).await;
    waited.unwrap_or_else(|_| panic!("never {what}: {last:?}"))
}

/// What the page about sandboxes draws: the account and what stands in its
/// way, each repository, each sign-in as long as it works, and each sandbox
/// as it stands.
#[tokio::test(flavor = "multi_thread")]
async fn a_client_is_told_how_everything_about_sandboxes_stands() {
    let world = World::new(&["desk"], quick(), two_turns()).await;
    let Ground::Pretend(folders) = world.ground.clone() else {
        // No real account is refused when asked.
        return world.end().await;
    };
    let mut service = world.service("desk").await;
    let asked = wire::SubscribeSandboxesRequest {};
    let mut said = service
        .subscribe_sandboxes(asked)
        .await
        .unwrap()
        .into_inner();
    let first = until_said(&mut said, "anything", |now| Some(now.clone())).await;
    let [account] = &*first.providers else {
        panic!("{first:?}");
    };
    let facts = folders.facts();
    assert_eq!(account.sandbox_provider_id, world.account.as_bytes());
    assert_eq!((&*account.label, account.trouble), ("pretend", 0));
    assert_eq!(account.sizes.len(), facts.sizes.len());
    assert_eq!(account.resizes, facts.resizes);
    assert_eq!(first.sandboxes, []);

    let desk = world.net.runtime("desk").unwrap();
    let sign_in = wire::SharedSignIn {
        sign_in: Some(SignIn::Token("sk-ant-oat01-pretend".into())),
        ends_at_ms: Some(world.net.now_ms() + 1_000),
        ..wire::SharedSignIn::default()
    };
    desk.shared()
        .set("sign-in/claude", sign_in.encode_to_vec())
        .unwrap();
    desk.shared()
        .set(
            &format!("file/{SHOP}//.env"),
            wire::SharedFile::default().encode_to_vec(),
        )
        .unwrap();
    drop(desk);
    for works in [true, false] {
        until_said(&mut said, "the sign-in to work, and then to end", |now| {
            (now.sign_ins.first()?.works == works).then_some(())
        })
        .await;
    }

    world.start("desk").await;
    let of = |now: &wire::SubscribeSandboxesResponse, power| {
        now.sandboxes
            .iter()
            .find(|one| one.power() == power)
            .cloned()
    };
    use wire::SandboxPower::{Asleep, Awake, Starting};
    until_said(&mut said, "it to start", |now| of(now, Starting)).await;
    let awake = until_said(&mut said, "its repository to be ready", |now| {
        of(now, Awake).filter(|one| one.step() == wire::SandboxStep::Ready)
    })
    .await;
    assert_eq!(awake.sandbox_id, world.sandbox.as_bytes());
    assert_eq!(awake.repository, SHOP);
    assert_eq!(awake.trouble(), wire::SandboxTrouble::Unspecified);
    let size = awake.size.unwrap();
    let default = facts.default_size;
    assert_eq!(
        (size.cpus, size.memory_gb),
        (default.cpus, default.memory_gb)
    );
    let known = until_said(&mut said, "it to sleep", |now| {
        of(now, Asleep).map(|_| now.repositories.clone())
    })
    .await;
    let [shop] = &*known else { panic!("{known:?}") };
    assert_eq!(
        (&*shop.address, &*shop.files[0].path, shop.files.len()),
        (SHOP, ".env", 1)
    );

    // Its plan's starts are used up for half an hour.
    folders.rules().refuse(Some(ProviderError::StartsUsed {
        retry_after: Duration::from_secs(30 * 60),
        said: "you used all 60 starts".into(),
    }));
    let from = world.net.now_ms();
    let want = wire::WantAwakeRequest {
        sandbox_id: world.sandbox.as_bytes().to_vec(),
    };
    let wanted = service.want_awake(want).await.unwrap();
    let since = until_said(&mut said, "it to start again", |now| {
        of(now, Starting)?.starting_since_ms
    })
    .await;
    let (starts_from, words) = until_said(&mut said, "no start to be left", |now| {
        let account = now.providers.first()?;
        let sandbox = of(now, Starting)?;
        let used = wire::SandboxTrouble::StartsUsed;
        ((account.trouble(), sandbox.trouble()) == (used, used)).then(|| {
            assert_eq!(account.starts_from_ms, sandbox.starts_from_ms);
            assert_eq!(
                sandbox.starting_since_ms, None,
                "it is known what it waits for"
            );
            (sandbox.starts_from_ms.unwrap(), sandbox.said)
        })
    })
    .await;
    let now = world.net.now_ms();
    assert!((from..=now).contains(&since));
    let half_an_hour = 30 * 60_000;
    assert!((from + half_an_hour..=now + half_an_hour).contains(&starts_from));
    assert_eq!(words, "you used all 60 starts");
    drop(wanted);
    until_said(&mut said, "it to wait for nothing", |now| {
        let sandbox = of(now, Asleep)?;
        (sandbox.trouble() == wire::SandboxTrouble::Unspecified).then_some(())
    })
    .await;

    let refused = "that key was revoked";
    folders.rules().refuse(Some(ProviderError::SignIn {
        said: refused.into(),
    }));
    world.send("desk", "Close it.").await.unwrap_err();
    until_said(&mut said, "the account to be refused", |now| {
        let account = now.providers.first()?;
        (account.trouble() == wire::SandboxTrouble::SignIn && account.said == refused).then_some(())
    })
    .await;
    world.end().await;
}

/// A repository's new sandboxes are as big as its person chose. One that is
/// too small restarts at the next size where its provider can do that, and
/// goes on with its chat; elsewhere only the next ones are bigger.
#[tokio::test(flavor = "multi_thread")]
async fn a_sandbox_too_small_for_its_work_gets_a_bigger_machine() {
    for resizes in [true, false] {
        let quick = quick();
        let facts = Facts {
            resizes,
            ..quick.facts.clone()
        };
        let world = World::new(&["desk"], Traits { facts, ..quick }, two_turns()).await;
        let Ground::Pretend(folders) = world.ground.clone() else {
            // What a real provider does with a size its own checks say.
            return world.end().await;
        };
        let mut service = world.service("desk").await;
        let [small, usual, _] = &*folders.facts().sizes else {
            panic!("three sizes");
        };
        let asked = wire::SetRepositorySizeRequest {
            repository: SHOP.into(),
            size: Some(wire::SandboxSize {
                cpus: small.cpus,
                memory_gb: small.memory_gb,
            }),
        };
        service.set_repository_size(asked).await.unwrap();
        world.start("desk").await;
        world.until_says("desk", OPENED).await;
        let machine = world.machines().await.remove(0).name;
        assert_eq!(folders.rules().size(&machine), Some(*small));

        let asked = wire::UseBiggerMachineRequest {
            sandbox_id: world.sandbox.as_bytes().to_vec(),
        };
        service.use_bigger_machine(asked).await.unwrap();
        let runs_at = if resizes { usual } else { small };
        world
            .until("the machine to run at its size", || async {
                let power = world.machines().await.remove(0).power;
                let size = folders.rules().size(&machine);
                (size == Some(*runs_at) && power == Power::Running)
                    .then_some(())
                    .ok_or(format!("{power:?} at {size:?}"))
            })
            .await
            .unwrap();
        let desk = world.net.runtime("desk").unwrap();
        let name = format!("repository-size/{SHOP}");
        let kept = desk.shared().read(|list| list.get(&name).unwrap().to_vec());
        drop(desk);
        let kept = wire::SandboxSize::decode(&*kept).unwrap();
        assert_eq!(kept.memory_gb, usual.memory_gb);
        world.send("desk", "Close it.").await.unwrap();
        // One that restarted says its first line again.
        world.until_turns("desk", 2).await;
        assert_eq!(world.machines().await.len(), 1);
        world.end().await;
    }
}

/// A task asks for more memory than the account may have. That is its own
/// trouble and not the account's, and their phone says so of each. It starts
/// once its person chose less, and one they are done with before that is settled
/// or deleted with nothing woken.
#[tokio::test(flavor = "multi_thread")]
async fn a_size_its_provider_refuses_is_the_trouble_of_that_task_alone() {
    let mut world = World::new(&["desk", PHONE], quick(), two_turns()).await;
    let Ground::Pretend(folders) = world.ground.clone() else {
        // What a real provider does with a size its own checks say.
        return world.end().await;
    };
    let [_, usual, large] = *folders.facts().sizes else {
        panic!("three sizes");
    };
    folders.rules().allows_memory(usual.memory_gb);
    let mut service = world.service("desk").await;
    let mut choose = async |size: sandbox_core::provider::Size| {
        let asked = wire::SetRepositorySizeRequest {
            repository: SHOP.into(),
            size: Some(wire::SandboxSize {
                cpus: size.cpus,
                memory_gb: size.memory_gb,
            }),
        };
        service.set_repository_size(asked).await.unwrap();
    };
    let is_refused = async |world: &World| {
        let mut said = world.sandboxes("desk").await;
        until_said(&mut said, "its size to be refused", |now| {
            let one = now.sandboxes.iter();
            let one = one
                .clone()
                .find(|one| one.sandbox_id == world.sandbox.as_bytes())?;
            let account = now.providers.first()?;
            assert_eq!(account.trouble(), wire::SandboxTrouble::Unspecified);
            (one.trouble() == wire::SandboxTrouble::Refused).then(|| one.said.clone())
        })
        .await
    };
    let desk = world.net.person("desk").await.unwrap();
    world.phone_wants_to_be_told().await;

    choose(large).await;
    world.start("desk").await;
    let why = is_refused(&world).await;
    assert!(why.starts_with("memory can't be higher"), "{why}");
    // What was asked of it is in its chat, though nothing of it runs.
    world.until_says("desk", "Open the shop.").await;
    let refused = stopped(world.sandbox, wire::SandboxStop::Refused);
    assert_eq!(world.told(1).await.what, refused);
    let chat = desk.agent(&world.chat());
    let settled = chat.set_filing(wire::Filing::Closed).await.unwrap();
    assert_eq!(settled.filing(), wire::Filing::Closed);
    choose(usual).await;
    assert_eq!(folders.rules().created, []);
    chat.set_filing(wire::Filing::Open).await.unwrap();
    // What the desk kept of it until then gave way to what the sandbox has.
    world
        .until("it to be answered, and asked once", || async {
            let rows = world.rows("desk").await;
            let count = |text: &str| rows.iter().filter(|row| *row == text).count();
            (count(OPENED) == 1 && count("Open the shop.") == 1)
                .then_some(())
                .ok_or(format!("{rows:?}"))
        })
        .await
        .unwrap();
    let machine = world.machines().await.remove(0).name;
    assert_eq!(folders.rules().size(&machine), Some(usual));

    choose(large).await;
    (world.sandbox, world.agent) = (Uuid::new_v4(), Uuid::new_v4());
    let first = net_harness::submission(b"open-the-shop-02", "Open it again.");
    let task = world.task("another", Some(first));
    let mut starts = world.service("desk").await;
    starts.start_task(task).await.unwrap();
    is_refused(&world).await;
    let refused = stopped(world.sandbox, wire::SandboxStop::Refused);
    assert_eq!(world.told(2).await.what, refused);
    let chat = desk.agent(&world.chat());
    chat.delete(false).await.unwrap();
    let mut said = world.sandboxes("desk").await;
    until_said(&mut said, "it to be gone", |now| {
        let mut all = now.sandboxes.iter();
        (!all.any(|one| one.sandbox_id == world.sandbox.as_bytes())).then_some(())
    })
    .await;
    assert_eq!(folders.rules().created.len(), 1);
    world.end().await;
}

/// One whose first machine was never made starts in another account when its
/// person says so, with what it was asked. One that has a machine stays there.
#[tokio::test(flavor = "multi_thread")]
async fn a_task_that_has_no_machine_yet_is_done_in_another_account() {
    let world = World::new(&["desk"], quick(), two_turns()).await;
    let Ground::Pretend(folders) = world.ground.clone() else {
        return world.end().await;
    };
    let [small, usual, _] = *folders.facts().sizes else {
        panic!("three sizes");
    };
    let other = Uuid::new_v4();
    let account = wire::SharedSandboxProvider {
        kind: wire::SandboxProviderKind::Boat as i32,
        key: "another-key".into(),
        label: "another".into(),
        mark: world.ground.mark(),
    };
    let desk = world.net.runtime("desk").unwrap();
    let name = format!("sandbox-provider/{other}");
    desk.shared().set(&name, account.encode_to_vec()).unwrap();
    folders.rules().allows_memory(small.memory_gb);
    let mut service = world.service("desk").await;
    let first = Some(net_harness::submission(
        b"open-the-shop-01",
        "Open the shop.",
    ));
    let task = wire::StartTaskRequest {
        sandbox_provider_id: world.account.as_bytes().to_vec(),
        ..world.task("open-the-shop", first)
    };
    service.start_task(task).await.unwrap();
    let mut said = world.sandboxes("desk").await;
    until_said(&mut said, "its account to refuse it", |now| {
        let one = now.sandboxes.first()?;
        let is_refused = one.trouble() == wire::SandboxTrouble::Refused;
        is_refused.then(|| assert!(one.is_unmade))
    })
    .await;

    folders.rules().allows_memory(usual.memory_gb);
    let run = wire::RunElsewhereRequest {
        sandbox_id: world.sandbox.as_bytes().to_vec(),
        sandbox_provider_id: other.as_bytes().to_vec(),
    };
    service.run_elsewhere(run.clone()).await.unwrap();
    world.until_says("desk", OPENED).await;
    let runs_on = |world: &World| world.shared("desk").unwrap().started.sandbox_provider_id;
    assert_eq!(runs_on(&world), other.as_bytes());
    // Beside one that makes a copy for the shop's next there.
    let machines = world.machines().await;
    let its = |machine: &&Machine| machine.name.sandbox() == Some(*world.sandbox.as_bytes());
    assert_eq!(machines.iter().filter(its).count(), 1);

    let back = wire::RunElsewhereRequest {
        sandbox_provider_id: world.account.as_bytes().to_vec(),
        ..run
    };
    let refused = service.run_elsewhere(back).await.unwrap_err();
    assert!(refused.to_string().contains("its files"), "{refused}");
    assert_eq!(runs_on(&world), other.as_bytes());
    drop(desk);
    world.end().await;
}

fn asks() -> Vec<Step> {
    vec![
        Step::Ask(Ask::Question {
            questions: vec![Question {
                question: "Which door?".into(),
                header: "Door".into(),
                options: vec!["front".into(), "back".into()],
                multi_select: false,
                other: false,
                secret: false,
            }],
        }),
        text(OPENED),
        Step::TurnEnd,
    ]
}

/// Asked, asleep with its memory, answered: the same turn goes on.
#[tokio::test(flavor = "multi_thread")]
async fn a_question_answered_while_it_sleeps_wakes_it_and_the_turn_goes_on() {
    let world = World::new(&["desk"], quick(), asks()).await;
    world.start("desk").await;
    let ask = world.until_asked("desk").await;
    world.until_power(Power::Asleep).await;
    let answered = world.answer("desk", &ask).await.unwrap();
    assert!(
        matches!(
            answered.of,
            Some(wire::send_input_response::Of::Accepted(_))
        ),
        "{answered:?}"
    );
    world.until_says("desk", OPENED).await;
    world.end().await;
}

/// Asked, asleep until its memory is gone, answered. The turn that asked is
/// lost with it: the answer is refused in words, not dropped, the agent is
/// told that it was cut off, and what it asks then can be answered.
#[tokio::test(flavor = "multi_thread")]
async fn a_question_lost_with_its_memory_is_closed_and_the_agent_carries_on() {
    // It asks before the provider has answered that it was told what it is.
    let slow = Traits {
        answering: Duration::from_secs(3),
        ..forgetful()
    };
    let world = World::new(&["desk"], slow, asks()).await;
    world.start("desk").await;
    let ask = world.until_asked("desk").await;
    // Left alone it stays up for an hour, for the answer.
    world.sleep_now("desk").await;
    world.until_power(Power::Asleep).await;
    let late = world.answer("desk", &ask).await.unwrap();
    let Some(wire::send_input_response::Of::Rejected(refused)) = &late.of else {
        panic!("an answer to nothing was taken: {late:?}");
    };
    use wire::Refusal::{ClosedAsk, Exited};
    assert!([ClosedAsk, Exited].contains(&refused.refusal()), "{late:?}");
    world.until_says("desk", "The machine restarted").await;
    let again = world.until_asked("desk").await;
    assert_ne!(again, ask);
    world.answer("desk", &again).await.unwrap();
    world.until_says("desk", OPENED).await;
    world.end().await;
}

/// The provider puts back a disk from before the last turn. The sandbox has
/// less than its devices do, and says so: they take what it has now, rather
/// than keep a turn it knows nothing of beside new ones.
#[tokio::test(flavor = "multi_thread")]
async fn a_sandbox_on_an_older_disk_has_its_devices_start_over() {
    let world = World::new(&["desk"], forgetful(), many_turns()).await;
    let Ground::Pretend(folders) = world.ground.clone() else {
        // No real provider puts one back when asked.
        return world.end().await;
    };
    world.start("desk").await;
    world.until_says("desk", "Reply 1.").await;
    world.until_power(Power::Asleep).await;
    let machine = world.machines().await.remove(0).id;
    let older = folders.keep_disk(&machine);
    world.send("desk", "Sweep the floor.").await.unwrap();
    world.until_turns("desk", 2).await;
    world.until_says("desk", "Sweep the floor.").await;
    let before = world.generation("desk").await;
    world.until_power(Power::Asleep).await;
    folders.put_back(&machine, &older);
    world.send("desk", "Lock the door.").await.unwrap();
    world
        .until("the desk to have what the sandbox has", || async {
            let after = world.generation("desk").await;
            let mut chat = world.observe("desk").await;
            let caught_up = net_harness::observe::caught_up;
            let events = chat
                .observe_until(caught_up, world.ground.patience())
                .await
                .unwrap();
            let has = [
                says(events, "Open the shop."),
                says(events, "Sweep the floor."),
                says(events, "Lock the door."),
            ];
            (after > before && has == [true, false, true])
                .then_some(())
                .ok_or(format!("{before}, then {after}, {has:?}"))
        })
        .await
        .unwrap();
    world.end().await;
}

/// What a person signed in with on their computer is there for the agent in
/// the sandbox, in the environment it starts with.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_in_a_sandbox_starts_with_its_persons_sign_in() {
    let looks = "printenv CLAUDE_CODE_OAUTH_TOKEN > \"$HOME/seen\"";
    let steps = vec![
        Step::Spawn {
            command: looks.into(),
        },
        text(OPENED),
        Step::TurnEnd,
    ];
    let world = World::new(&["desk"], quick(), steps).await;
    let sign_in = wire::SharedSignIn {
        sign_in: Some(SignIn::Token("sk-ant-oat01-pretend".into())),
        ..wire::SharedSignIn::default()
    };
    let desk = world.net.runtime("desk").unwrap();
    let kept = desk.shared().set("sign-in/claude", sign_in.encode_to_vec());
    kept.unwrap();
    drop(desk);
    world.start("desk").await;
    world.until_says("desk", OPENED).await;
    world
        .until("the agent to have looked", || async {
            let seen = world.on_machine("cat ~/seen || true").await;
            (seen == "sk-ant-oat01-pretend\n").then_some(()).ok_or(seen)
        })
        .await
        .unwrap();
    world.end().await;
}

/// A shell says what the page of a new agent would have asked about, and the
/// folder is one whose files amux offers from then on.
#[tokio::test(flavor = "multi_thread")]
async fn a_sandbox_started_from_a_shell_has_its_folder_known() {
    let world = World::new(&["desk"], quick(), two_turns()).await;
    let sign_in = wire::SharedSignIn {
        sign_in: Some(SignIn::Token("sk-ant-oat01-pretend".into())),
        ..wire::SharedSignIn::default()
    };
    let desk = world.net.runtime("desk").unwrap();
    let kept = desk.shared().set("sign-in/claude", sign_in.encode_to_vec());
    kept.unwrap();
    drop(desk);
    let shop = tempfile::tempdir().unwrap();
    let origin = format!("https://{SHOP}.git");
    for args in [&["init", "-q"][..], &["remote", "add", "origin", &origin]] {
        let mut git = std::process::Command::new("git");
        let ran = git.args(args).current_dir(&shop).status().unwrap();
        assert!(ran.success());
    }
    std::fs::write(shop.path().join(".env"), "KEY=1\n").unwrap();
    let started = tokio::process::Command::new(net_harness::Binaries::built().amux())
        .arg("--config")
        .arg(&world.net.host("desk").unwrap().config)
        .args(["new", "claude", "--sandbox", "--prompt", "Open the shop."])
        .current_dir(&shop)
        .output();
    let started = started.await.unwrap();
    let words = String::from_utf8_lossy(&started.stdout);
    let failed = String::from_utf8_lossy(&started.stderr);
    assert!(started.status.success(), "{failed}");
    assert!(words.contains("amux has no .env for shop."), "{words}");
    let shop = os::fs::canonical(shop.path()).unwrap();
    let desk = world.net.runtime("desk").unwrap();
    world
        .until("the folder to be known", || async {
            let host = desk
                .host_entry_of(desk.host())
                .ok_or("no entry".to_owned())?;
            let known = host.folders.iter().any(|at| Path::new(&at.path) == shop);
            known.then_some(()).ok_or(format!("{:?}", host.folders))
        })
        .await
        .unwrap();
    drop(desk);
    world.end().await;
}

/// Antigravity runs in a sandbox as Claude does. Nobody signed sandboxes in to
/// it, so its first message waits, while the sandbox sleeps too; once its
/// person has, it goes by itself.
#[tokio::test(flavor = "multi_thread")]
async fn another_agent_in_a_sandbox_goes_on_once_its_person_signed_in() {
    let world = World::new(&["desk"], quick(), many_turns()).await;
    world.net.fake_acp_as("desk", "agy").unwrap();
    let first = net_harness::submission(b"open-the-shop-01", "Open the shop.");
    let mut asked = world.task("open-the-shop", Some(first));
    asked.agent.as_mut().unwrap().provider = "antigravity".into();
    world.service("desk").await.start_task(asked).await.unwrap();
    let status = || {
        let runtime = world.net.runtime("desk").unwrap();
        let agent = world.agent;
        async move {
            let row = runtime.read_store(move |store| store.agent_by_id(agent.as_bytes()));
            row.await.unwrap().unwrap().map(|row| row.status)
        }
    };
    let waits = world.until("the agent to be signed out", || async {
        let status = status().await.ok_or("no chat")?;
        let notice = status.notice.as_ref().and_then(|notice| notice.of.as_ref());
        let signed_out = matches!(
            notice,
            Some(wire::notice::Of::Blocked(blocked))
                if matches!(blocked.why, Some(wire::blocked_notice::Why::SignedOut(_)))
        );
        signed_out.then_some(()).ok_or(format!("{notice:?}"))
    });
    waits.await.unwrap();

    world.until_power(Power::Asleep).await;

    let sign_in = wire::SharedSignIn {
        sign_in: Some(SignIn::Pass(b"google's".to_vec())),
        ..wire::SharedSignIn::default()
    };
    let desk = world.net.runtime("desk").unwrap();
    let kept = (desk.shared()).set("sign-in/antigravity", sign_in.encode_to_vec());
    kept.unwrap();
    drop(desk);
    world.until_says("desk", "Reply 1.").await;
    let held = world.on_machine(&format!("cat ~/{ANTIGRAVITY_AUTH}")).await;
    assert_eq!(held, "google's");
    world.end().await;
}

/// A phone has no Git that says whose commits are, so in a sandbox it starts
/// they are by the GitHub account its person's sandboxes are signed in with.
/// Locked meanwhile, its app goes on until the sandbox has its task.
#[tokio::test(flavor = "multi_thread")]
async fn a_commit_in_a_sandbox_a_phone_started_is_by_its_persons_github_account() {
    let world = World::new(&[PHONE], quick(), two_turns()).await;
    let sign_in = wire::SharedSignIn {
        sign_in: Some(SignIn::Token(NEW_GITHUB_TOKEN.into())),
        ..wire::SharedSignIn::default()
    };
    let phone = world.net.runtime(PHONE).unwrap();
    let kept = phone
        .shared()
        .set("sign-in/github", sign_in.encode_to_vec());
    kept.unwrap();
    assert!(!phone.starts_a_sandbox());
    world.start(PHONE).await;
    assert!(phone.starts_a_sandbox());
    world.until_says(PHONE, OPENED).await;
    assert!(!phone.starts_a_sandbox());
    drop(phone);
    let commits = "git commit --quiet --allow-empty -m Dust && git log -1 --format='%an <%ae>'";
    let by = world.on_machine(&format!("{IN_SHOP}; {commits}")).await;
    assert_eq!(by, "ada-shops <4217+ada-shops@users.noreply.github.com>\n");
    world.end().await;
}

/// By hand, on a real machine: an agent runs more than fits its memory. The
/// machine answers all the while, the program is ended and its device is
/// told, with nobody having asked.
#[cfg(feature = "live")]
#[tokio::test(flavor = "multi_thread")]
async fn a_real_sandbox_that_ran_out_of_memory_says_so() {
    let real = Real::asked_for().expect("a real provider");
    assert!(!real.real_agents, "its agent fills the memory when told to");
    // A share of a gigabyte each, so that one that is ended is not all of it.
    const FILLS: &str = "for i in $(seq 60); do \
         python3 -c 'import time; held = b\"x\" * (300 << 20); time.sleep(20)' & \
         sleep 0.3; done; wait; touch ~/filled";
    let steps = vec![
        Step::Spawn {
            command: FILLS.into(),
        },
        text(OPENED),
        Step::TurnEnd,
    ];
    let world = World::new(&["desk"], quick(), steps).await;
    world.start("desk").await;
    let is_told = world.until("it to say that its memory is full", || async {
        let asked = wire::SubscribeSandboxesRequest {};
        let mut service = world.service("desk").await;
        let told = service.subscribe_sandboxes(asked).await.unwrap();
        let told = told.into_inner().message().await.unwrap().unwrap();
        let mut troubles = told.sandboxes.iter().map(|one| one.trouble());
        troubles
            .any(|one| one == wire::SandboxTrouble::OutOfMemory)
            .then_some(())
            .ok_or(format!("{:?}", told.sandboxes))
    });
    is_told.await.unwrap();
    let from = std::time::Instant::now();
    world.on_machine("true").await;
    println!("it answered after {:.1?}", from.elapsed());
    world.until_says("desk", OPENED).await;
    world.end().await;
}

/// The device that deletes a sandbox finds no machine of it, and then the
/// provider makes the one it was asked for before. The hourly look deletes
/// that, or it would run on somebody's bill.
#[tokio::test(flavor = "multi_thread")]
async fn a_machine_made_after_its_sandbox_was_deleted_goes() {
    let world = World::new(&["desk"], quick(), two_turns()).await;
    let Ground::Pretend(folders) = world.ground.clone() else {
        // No real provider is late when asked.
        return world.end().await;
    };
    let late = Fault::Late(Duration::from_secs(4));
    folders.rules().go_wrong(Verb::Create, late);
    world.start("desk").await;
    world
        .until("the machine to be asked for", || async {
            // The desk writes down that it asks before it does.
            let asked = folders.rules().went_wrong(Verb::Create);
            asked.then_some(()).ok_or("not yet")
        })
        .await
        .unwrap();
    world.delete("desk").await;
    world
        .until("the machine to be made all the same", || async {
            let made = world.machines().await.len() == 1;
            made.then_some(()).ok_or("not yet")
        })
        .await
        .unwrap();
    let desk = world.net.runtime("desk").unwrap();
    desk.tidy_sandboxes().await;
    assert_eq!(world.machines().await, []);
    assert!(desk.strange_machines().is_empty());
    drop(desk);
    world.end().await;
}

/// The desk waits for the provider while a message is on its way to a sandbox,
/// and the laptop deletes that and forgets it before the desk looks again. The
/// message is refused then, and does not wait for what is no more.
#[tokio::test(flavor = "multi_thread")]
async fn a_message_to_a_sandbox_another_device_deleted_is_refused() {
    let world = World::new(&["desk", "laptop"], quick(), two_turns()).await;
    let Ground::Pretend(folders) = world.ground.clone() else {
        // No real provider is slow when asked.
        return world.end().await;
    };
    world.start("desk").await;
    for device in ["desk", "laptop"] {
        world.until_says(device, OPENED).await;
    }
    world.until_power(Power::Asleep).await;
    // With no amux it links to nobody until the desk has told it what it is,
    // and that is answered once the laptop has done all it does.
    folders.kill_programs(&world.machines().await.remove(0).id);
    folders.rules().answers_after(Duration::MAX);
    let deletes = async {
        world.until_power(Power::Running).await;
        world.delete("laptop").await;
        folders.rules().answers_after(Duration::ZERO);
    };
    let (sent, ()) = tokio::join!(world.sends("desk", "Are you there?"), deletes);
    let refused = sent.unwrap_err().to_string();
    assert!(refused.contains("it was deleted"), "{refused}");
    world.end().await;
}

/// A person's other device finds a machine it never heard of. It is never
/// deleted unasked; taken up, its chat is there and goes on.
#[tokio::test(flavor = "multi_thread")]
async fn a_machine_nobody_here_knows_is_found_and_taken_up() {
    let world = World::new(&["desk", STRANGER], quick(), two_turns()).await;
    world.start("desk").await;
    world.until_says("desk", OPENED).await;
    world.until_power(Power::Asleep).await;
    let machine = world.machines().await.remove(0);
    for device in ["desk", STRANGER] {
        let runtime = world.net.runtime(device).unwrap();
        runtime.tidy_sandboxes().await;
        let strange: Vec<_> = runtime.strange_machines().into_values().flatten().collect();
        // A real provider says how old it is, and it is not a day.
        let asked_about = device == STRANGER && !world.ground.is_real();
        let of: Vec<_> = strange
            .iter()
            .filter(|one| one.name == machine.name)
            .map(|one| &*one.repository)
            .collect();
        let expected = if asked_about { &[SHOP][..] } else { &[] };
        assert_eq!(of, expected, "{device}");
    }
    let account = world.account.as_bytes().to_vec();
    let asked = wire::DeleteUnknownMachineRequest {
        sandbox_provider_id: account.clone(),
        name: machine.name.0.clone(),
    };
    let mut desk = world.service("desk").await;
    let refused = desk.delete_unknown_machine(asked).await.unwrap_err();
    assert_eq!(refused.code(), tonic::Code::NotFound, "{refused}");

    let asked = wire::RecoverUnknownMachineRequest {
        sandbox_provider_id: account,
        name: machine.name.0.clone(),
    };
    let mut stranger = world.service(STRANGER).await;
    stranger.recover_unknown_machine(asked).await.unwrap();
    world.until_says(STRANGER, OPENED).await;
    world.send(STRANGER, "Close it.").await.unwrap();
    for device in [STRANGER, "desk"] {
        world.until_says(device, "It is closed.").await;
    }
    let told = world.shared(STRANGER).unwrap().chat().unwrap();
    assert_eq!(told.name, "open-the-shop");
    assert_eq!(world.machines().await.len(), 1);
    world.end().await;
}

/// One sign-in on the phone, as its app follows it.
struct SigningIn {
    says: tokio::sync::mpsc::Sender<wire::SignInProgramRequest>,
    cards: tonic::Streaming<wire::SignInProgramResponse>,
}

impl SigningIn {
    async fn begin(world: &World, program: &str) -> Self {
        let (says, mut said) = tokio::sync::mpsc::channel(4);
        let step = Some(SignInStep::Begin(Begin {
            program: program.to_owned(),
            what_for: wire::SignInFor::Sandboxes as i32,
            with_key: false,
        }));
        let first = wire::SignInProgramRequest { step };
        says.send(first).await.unwrap();
        let said = futures_util::stream::poll_fn(move |cx| said.poll_recv(cx));
        let node = world.net.person(PHONE).await.unwrap().node();
        let origin = node.origin();
        let mut service = HostServiceClient::with_origin(node, origin);
        let cards = service.sign_in_program(said).await.unwrap();
        Self {
            says,
            cards: cards.into_inner(),
        }
    }

    async fn types(&self, text: &str) {
        let step = Some(SignInStep::Typed(text.to_owned()));
        let typed = wire::SignInProgramRequest { step };
        self.says.send(typed).await.unwrap();
    }

    async fn card(&mut self) -> Card {
        let next = tokio::time::timeout(net_harness::PATIENCE, self.cards.message()).await;
        let card = next.expect("a card in time").unwrap().expect("a card");
        card.card.unwrap().state.unwrap()
    }

    /// Past the page the person has already seen, which a call that begins
    /// again says again.
    async fn card_after(&mut self, seen: &Card) -> Card {
        for _ in 0..10 {
            let card = self.card().await;
            if card != *seen {
                return card;
            }
        }
        panic!("the same card again and again: {seen:?}");
    }
}

/// With no computer at all, a phone signs programs in on a machine made for
/// it. It loses its links as its person goes to the browser, which costs the
/// sign-in nothing. What comes of it is the phone's, and the machine goes,
/// also when the person gives up.
#[tokio::test(flavor = "multi_thread")]
async fn a_phone_signs_programs_in_with_no_computer() {
    let world = World::new(&[PHONE], quick(), Vec::new()).await;
    let vendor = world.net.pretend_sign_ins(PHONE).unwrap();
    let pass = codex_pass(1_800_000_000, 1_900_000_000);
    vendor.next_codex_pass(&pass);
    let kept = |program: &str| {
        let runtime = world.net.runtime(PHONE).unwrap();
        let name = format!("sign-in/{program}");
        let shared = runtime.shared();
        let held = shared.read(|list| list.get(&name).map(<[u8]>::to_vec))?;
        Some(wire::SharedSignIn::decode(&*held).unwrap())
    };
    let gone = || {
        world.until("the machine to be gone", || async {
            let machines = world.machines().await;
            let left = format!("{machines:?}");
            machines.is_empty().then_some(()).ok_or(left)
        })
    };

    let mut codex = SigningIn::begin(&world, "codex").await;
    let page = codex.card().await;
    let Card::Page(shown) = &page else {
        panic!("{page:?}")
    };
    assert_eq!(shown.code, DEVICE_CODE);
    let mut service = world.service(PHONE).await;
    let all = service.subscribe_sandboxes(wire::SubscribeSandboxesRequest {});
    let all = all.await.unwrap().into_inner().message().await.unwrap();
    assert_eq!(all.unwrap().sandboxes, []);
    let edge = edge(&world.net, PHONE);
    edge.suspend().await;
    // Longer than a machine with nothing to do stays up.
    tokio::time::sleep(quick().facts.idle * 2).await;
    assert_eq!(world.machines().await[0].power, Power::Running);
    assert_eq!(kept("codex"), None);
    vendor.approve();
    edge.resume().await;
    assert_eq!(codex.card_after(&page).await, Card::Done(true));
    // The code they typed is the one that counted.
    assert_eq!(vendor.codes(), 1);
    let codex = kept("codex").unwrap();
    let Some(SignIn::Pass(file)) = &codex.sign_in else {
        panic!("no pass");
    };
    assert!(String::from_utf8_lossy(file).contains(&pass));
    assert!(codex.renewed_by_host_id.is_empty());
    gone().await.unwrap();

    let mut github = SigningIn::begin(&world, "github").await;
    let page = github.card().await;
    assert!(matches!(&page, Card::Page(page) if page.code == DEVICE_CODE));
    assert_eq!(github.card_after(&page).await, Card::Done(true));
    assert_eq!(
        kept("github").unwrap().sign_in,
        Some(SignIn::Token(NEW_GITHUB_TOKEN.into()))
    );
    gone().await.unwrap();

    let mut claude = SigningIn::begin(&world, "claude").await;
    let page = claude.card().await;
    claude.types(PASTED_CODE).await;
    assert_eq!(claude.card_after(&page).await, Card::Done(true));
    assert_eq!(
        kept("claude").unwrap().sign_in,
        Some(SignIn::Token(claude_token()))
    );
    gone().await.unwrap();

    let mut given_up = SigningIn::begin(&world, "claude").await;
    given_up.card().await;
    assert_eq!(world.machines().await.len(), 1);
    drop(given_up);
    gone().await.unwrap();
    drop((edge, service));
    world.end().await;
}

/// By hand alone, as it spends its owner's plan: the real Claude answers a
/// person's first message, on a machine that comes without it or with the
/// provider's own, and another after a sleep. The chat is starting until the
/// first answer, on a device that shows it from the start.
#[cfg(feature = "live")]
#[tokio::test(flavor = "multi_thread")]
async fn a_real_claude_answers_on_a_new_machine() {
    let real = Real::with_real_agents().expect("a provider, for real agents");
    let world = World::new(&["desk"], quick(), Vec::new()).await;
    let sign_in = wire::SharedSignIn {
        sign_in: Some(SignIn::Token(real.key("claude"))),
        ..wire::SharedSignIn::default()
    };
    let desk = world.net.runtime("desk").unwrap();
    let shared = desk.shared();
    shared
        .set("sign-in/claude", sign_in.encode_to_vec())
        .unwrap();
    let question = "What is 17 + 25? Answer with the number alone.";
    let agent = wire::CreateAgentRequest {
        agent_id: world.agent.as_bytes().to_vec(),
        name: Some("adds-up".into()),
        provider: "claude".into(),
        settings: Some(wire::AgentSettings {
            model: Some("haiku".into()),
            ..wire::AgentSettings::default()
        }),
        initial_prompt: Some(net_harness::submission(b"what-is-17-and-25", question)),
        ..wire::CreateAgentRequest::default()
    };
    let asked = wire::StartTaskRequest {
        sandbox_id: world.sandbox.as_bytes().to_vec(),
        agent: Some(agent),
        ..wire::StartTaskRequest::default()
    };
    let from = std::time::Instant::now();
    let mut service = world.service("desk").await;
    service.start_task(asked).await.unwrap();
    let seen = Mutex::new(Vec::new());
    let answered = until_within("Claude's answer", Duration::from_secs(300), || {
        let agent = world.agent;
        let row = desk.read_store(move |store| store.agent_by_id(agent.as_bytes()).unwrap());
        let seen = &seen;
        async move {
            let row = row.await.unwrap().ok_or("no chat")?;
            let phase = row.status.phase();
            let mut seen = seen.lock().unwrap();
            if seen.last() != Some(&phase) {
                println!("{:>5.1} s {phase:?}", from.elapsed().as_secs_f32());
                seen.push(phase);
            }
            let settings = row.status.settings();
            match phase {
                wire::Phase::Idle => Ok((settings.model.clone(), settings.permission.clone())),
                _ => Err(format!("{phase:?} {:?}", row.exit_detail)),
            }
        }
    })
    .await
    .unwrap();
    println!("model and permission: {answered:?}");
    world.until_says("desk", "42").await;
    assert_eq!(seen.into_inner().unwrap()[0], wire::Phase::Starting);
    // What runs, whatever is found by its name.
    let which = "for claude in $(pgrep -x claude); do readlink /proc/$claude/exe; done; \
        ls -l $(command -v claude codex); claude --version; codex --version 2>&1 | head -1";
    println!("{}", world.on_machine(which).await);
    for (sleep, turns) in world.ground.sleeps().into_iter().zip(2..) {
        world.until_power(Power::Asleep).await;
        tokio::time::sleep(sleep).await;
        let asked = std::time::Instant::now();
        let again = "What is 30 + 31? Answer with the number alone.";
        world.send("desk", again).await.unwrap();
        world.until_turns("desk", turns).await;
        world.until_says("desk", "61").await;
        world
            .ground
            .took(&format!("a real answer after {sleep:?}"), asked);
        println!("{}", world.on_machine(which).await);
    }
    drop((desk, service));
    world.end().await;
}

/// By hand alone, on an account whose plan has no machine of 16 GB: a task that
/// asks for one is refused in its provider's words, and another starts beside
/// it. The first starts too once its person chose less.
#[cfg(feature = "live")]
#[tokio::test(flavor = "multi_thread")]
async fn a_size_a_real_plan_lacks_is_the_trouble_of_that_task_alone() {
    Real::asked_for().expect("a provider");
    let mut world = World::new(&["desk"], quick(), two_turns()).await;
    let sizes = world.ground.provider().facts().sizes;
    let mut service = world.service("desk").await;
    let mut choose = async |memory_gb: u32| {
        let size = sizes.iter().find(|size| size.memory_gb == memory_gb);
        let size = size.expect("a size the provider has");
        let asked = wire::SetRepositorySizeRequest {
            repository: SHOP.into(),
            size: Some(wire::SandboxSize {
                cpus: size.cpus,
                memory_gb,
            }),
        };
        service.set_repository_size(asked).await.unwrap();
    };
    choose(16).await;
    world.start("desk").await;
    let (large, its_agent) = (world.sandbox, world.agent);
    let mut said = world.sandboxes("desk").await;
    let is_refused = |now: &wire::SubscribeSandboxesResponse| {
        let mut all = now.sandboxes.iter();
        let one = all.find(|one| one.sandbox_id == large.as_bytes())?;
        (one.trouble() == wire::SandboxTrouble::Refused).then(|| one.clone())
    };
    let one = until_said(&mut said, "16 GB to be refused", is_refused).await;
    println!(
        "the sandbox of 16 GB says: {:?} {:?}",
        one.trouble(),
        one.said
    );

    (world.sandbox, world.agent) = (Uuid::new_v4(), Uuid::new_v4());
    let first = net_harness::submission(b"open-the-shop-02", "Open it.");
    let mut task = world.task("beside-it", Some(first));
    task.repository.clear();
    let mut starts = world.service("desk").await;
    starts.start_task(task).await.unwrap();
    world.until_says("desk", OPENED).await;
    let mut said = world.sandboxes("desk").await;
    let (one, account) = until_said(&mut said, "both, one refused", |now| {
        Some((is_refused(now)?, now.providers.first()?.clone()))
    })
    .await;
    println!("beside it another answered; the first says {:?}", one.said);
    println!(
        "the account says: {:?} {:?}",
        account.trouble(),
        account.said
    );
    assert_eq!(account.trouble(), wire::SandboxTrouble::Unspecified);

    choose(4).await;
    (world.sandbox, world.agent) = (large, its_agent);
    world.until_says("desk", OPENED).await;
    println!("the first answered with 4 GB");
    world.end().await;
}

/// By hand alone: each of the real programs shows a phone the page to sign in
/// on, on a machine signed in to nothing. None is finished.
#[cfg(feature = "live")]
#[tokio::test(flavor = "multi_thread")]
async fn a_phone_is_shown_the_real_programs_pages() {
    Real::with_real_agents().expect("a provider, for real agents");
    let world = World::new(&[PHONE], quick(), Vec::new()).await;
    for (program, host, coded) in [
        ("claude", "claude.", false),
        ("codex", "auth.openai.com", true),
        ("github", "github.com", true),
    ] {
        let from = std::time::Instant::now();
        let mut signing = SigningIn::begin(&world, program).await;
        let card = tokio::time::timeout(Duration::from_secs(300), signing.cards.message());
        let card = card.await.expect("a card in time").unwrap().unwrap();
        // Neither the page nor the code is anybody's to read.
        let Some(Card::Page(page)) = card.card.unwrap().state else {
            panic!("{program} shows no page")
        };
        println!("{program}: a page in {:.1} s", from.elapsed().as_secs_f32());
        assert!(page.url.contains(host), "{program} shows another page");
        assert_eq!((!page.code.is_empty(), page.wants_answer), (coded, !coded));
        drop(signing);
        world
            .until("the machine to be gone", || async {
                let left = world.machines().await.len();
                (left == 0).then_some(()).ok_or(left)
            })
            .await
            .unwrap();
    }
    world.end().await;
}
