//! Provider subagents across daemons and clients: the agents Claude's Agent
//! tool and Codex's child threads start inside an agent on one host, read,
//! answered and stopped from clients of that host and of a paired one.
//!
//! The clients are the phone's own app core (`app-phone` + `app-driver`), each
//! on one host's daemon: its fleet, the chats it opens and the rows and cards
//! those draw. A client of the laptop reads the desk's agents through the
//! laptop's replicas and addresses every answer and stop to the desk, which the
//! laptop carries there unread for the desk to answer as a person's on the
//! laptop.
//!
//! Each story reads top to bottom as the promises it holds, each printed as
//! it is shown, so a run's output is the evidence.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use app_core::feed::FeedAct;
use app_core::kit::{ChatId, Effect, Handed as _};
use app_core::{
    Act, AskCard, ChatAgents, ChatPane, ChoiceOutcome, FleetCard, Placement, Row, RowKind,
    ScreenMoved, SectionKind,
};
use app_driver::{Changes, Driver, Runner, Wake, Woken};
use app_phone::{
    PhoneConfig, PhoneCore, PhoneFrame, PhoneIntent, PhonePage, PhonePart, PhoneScreen,
};
use client::{Installation, Surface, SystemClock};
use futures_util::StreamExt as _;
use net_harness::{AgentDecl, FakeKind, HostDecl, Net, PATIENCE, Topology};
use provider_fakes::script::{Ask, Step, Subagent, Tool, ToolClass};
use tokio::sync::mpsc;
use ui_state::{AgentKey, Attention, Composer, Connection, FleetMsg, FleetState, JobStop};
use wire::{ExitCause, Lifecycle};

/// Matches `app_core::kit::session::WIDE_CAP`, the most outline entries an open
/// chat window keeps while following the newest.
const CHAT_CAP: u32 = 200;

/// How many steps each subagent plays before and after what the story
/// needs of it: together their rows are more than a client's window holds,
/// as four parallel subagents' steps were when they blanked their parent's
/// history.
const STEPS: usize = 30;

fn text(text: &str) -> Step {
    Step::Text {
        chunks: vec![text.to_owned()],
    }
}

fn explore() -> Step {
    Step::Tool(tool(ToolClass::Exploration))
}

fn tool(class: ToolClass) -> Tool {
    Tool {
        name: None,
        class,
        input: None,
        outcome: Default::default(),
        wait_for: None,
    }
}

/// `n` of a subagent's steps, each a word and a call: "alpha step 3".
fn steps(name: &str, from: usize, n: usize) -> Vec<Step> {
    (from..from + n)
        .flat_map(|at| [text(&format!("{name} step {at}")), explore()])
        .collect()
}

/// The task a subagent is given, which its provider makes its title.
fn task(name: &str) -> String {
    format!("Check {name}.")
}

/// A subagent named for its task. Codex gives a child the nickname amux
/// reads as its title once the child's thread is read, so its turn waits
/// for that read, as Codex answers it before the child's first word.
fn subagent(kind: FakeKind, name: &str, steps: Vec<Step>) -> Subagent {
    Subagent {
        task: task(name),
        nickname: Some(task(name)),
        await_read: kind == FakeKind::Codex,
        background: false,
        steps,
    }
}

/// The lead's script: two long turns of its own, then one that starts four
/// subagents together and carries on once they have finished or stopped.
/// `bravo` asks for a command mid-way, and `delta` waits on a gate no one
/// opens until it is stopped. The fake plays the subagents' steps in turn,
/// one each, so an ask or a wait holds them all until it is over.
fn lead_steps(kind: FakeKind) -> Vec<Step> {
    let mut bravo = steps("bravo", 1, 10);
    bravo.push(Step::Ask(Ask::Permission(tool(ToolClass::Consequential))));
    bravo.extend(steps("bravo", 11, STEPS - 10));
    let mut delta = steps("delta", 1, 15);
    delta.push(text("delta waits on the long build"));
    delta.push(Step::WaitFor {
        path: "delta-never".into(),
    });
    delta.extend(steps("delta", 16, STEPS - 15));
    vec![
        Step::Repeat {
            times: 40,
            steps: vec![text("Early turn, finding {pass}."), explore()],
            played: 0,
        },
        text("The first survey is done."),
        Step::TurnEnd,
        Step::Repeat {
            times: 20,
            steps: vec![text("Second turn, note {pass}."), explore()],
            played: 0,
        },
        Step::TurnEnd,
        Step::Subagents {
            agents: vec![
                subagent(kind, "alpha", steps("alpha", 1, STEPS)),
                subagent(kind, "bravo", bravo),
                subagent(kind, "charlie", steps("charlie", 1, STEPS)),
                subagent(kind, "delta", delta),
            ],
        },
        text("All four have reported."),
        Step::TurnEnd,
    ]
}

/// One client: the phone's core over one host's daemon, its screen copy, and
/// its fleet mirror.
struct Client {
    name: &'static str,
    profile: Vec<u8>,
    local_host: Vec<u8>,
    runner: Arc<Runner<PhoneCore>>,
    screen: Option<PhoneScreen>,
    kept: HashMap<String, Option<Vec<u8>>>,
    wakes: mpsc::UnboundedReceiver<()>,
    core: Option<std::thread::JoinHandle<()>>,
    fleet: Arc<Mutex<FleetState>>,
    fleet_task: tokio::task::JoinHandle<()>,
}

impl Client {
    /// Opens the phone's core on `host`'s daemon, on home.
    async fn connect(net: &Net, host: &str, name: &'static str) -> Client {
        let info = net.host(host).unwrap();
        let profile = info.profile.as_bytes().to_vec();
        let local_host = info.host_id.as_bytes().to_vec();
        let installation = Installation::connect(&info.front_door, Surface::Ios)
            .await
            .unwrap();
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
        let (say, wakes) = mpsc::unbounded_channel();
        let say_core = say.clone();
        let stepped = runner.clone();
        let core = std::thread::Builder::new()
            .name(format!("phone-core-{host}"))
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
        let node = client::Client::in_memory(net.entrance(host).unwrap(), Surface::Ios);
        let fleet_task = tokio::spawn(async move {
            let Ok(mut stream) = node.inventory().subscribe().await else {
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
        let mut client = Client {
            name,
            profile: profile.clone(),
            local_host,
            runner,
            screen: None,
            kept: HashMap::new(),
            wakes,
            core: Some(core),
            fleet,
            fleet_task,
        };
        let initial = client.runner.take();
        client.apply(initial);
        client
            .until("the profile's fleet loaded", |client| {
                client
                    .screen
                    .as_ref()
                    .and_then(|screen| screen.pages.fleet.as_ref())
                    .filter(|list| list.profile.0 == profile)
                    .map(|_| ())
                    .ok_or_else(|| "waiting for profile".to_owned())
            })
            .await;
        client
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
        while self.wakes.try_recv().is_ok() {}
        let changes = self.runner.take();
        self.apply(changes);
    }

    fn send(&mut self, intent: impl Into<PhoneIntent>) {
        let changes = self.runner.send(intent.into());
        self.apply(changes);
    }

    fn chat_id(&self, agent: &AgentKey) -> ChatId {
        ChatId {
            profile: self.profile.clone(),
            agent: agent.clone(),
        }
    }

    fn pane(&self, chat: &ChatId) -> Option<&ChatPane> {
        self.screen.as_ref()?.chats.get(chat)
    }

    fn rows(&self, chat: &ChatId) -> Vec<Row> {
        self.pane(chat)
            .map(|pane| pane.rows.iter().map(|row| (**row).clone()).collect())
            .unwrap_or_default()
    }

    fn says(&self, chat: &ChatId, wanted: &str) -> bool {
        self.rows(chat)
            .iter()
            .any(|row| shown(row).contains(wanted))
    }

    fn calls(&self, chat: &ChatId) -> Vec<Row> {
        self.rows(chat)
            .into_iter()
            .filter(|row| row.opens.is_some())
            .collect()
    }

    fn ask_card(&self, chat: &ChatId) -> Option<AskCard> {
        self.pane(chat)?
            .asks
            .as_ref()
            .map(|asks| (*asks.card).clone())
    }

    fn chat_agents(&self, chat: &ChatId) -> ChatAgents {
        self.pane(chat)
            .map(|pane| (*pane.feed.agents).clone())
            .unwrap_or_default()
    }

    fn answer_allow_once(&mut self, chat: &ChatId) {
        let act = self
            .pane(chat)
            .and_then(|pane| pane.asks.as_ref())
            .and_then(|asks| {
                asks.main
                    .iter()
                    .chain(&asks.others)
                    .find(|offer| offer.outcome == ChoiceOutcome::AllowOnce)
            })
            .and_then(|offer| offer.press.ready().cloned())
            .expect("an allow-once offer");
        self.send(act);
    }

    fn stop_job(&mut self, chat: &ChatId) {
        let act = self
            .pane(chat)
            .and_then(|pane| pane.composer.stop.ready().cloned())
            .expect("a stop offer");
        self.send(act);
        let act = self
            .pane(chat)
            .and_then(|pane| pane.card.as_ref()?.stopping.as_ref())
            .and_then(|asked| asked.stop.ready().cloned())
            .expect("it asks first");
        self.send(act);
    }

    fn fleet_card(&self, agent: &AgentKey) -> Option<FleetCard> {
        app_core::fleet_card(&self.fleet.lock().unwrap(), &self.local_host, &agent.agent)
    }

    fn need_you(&self) -> u32 {
        self.screen
            .as_ref()
            .and_then(|screen| screen.pages.fleet.as_ref())
            .map_or(0, |fleet| fleet.need_you)
    }

    /// Opens `agent`'s chat as the phone does, with the window a chat opens
    /// with, once its fleet lists the agent: a person opens a chat from a row
    /// they see.
    async fn open(&mut self, agent: &AgentKey) -> ChatId {
        let id = agent.agent.clone();
        self.until("the agent's row in the fleet", |client| {
            self::agent(client, &id)
                .map(|_| ())
                .ok_or_else(|| "not listed".to_owned())
        })
        .await;
        let chat = self.chat_id(agent);
        self.until("the chat pane opened", |client| {
            if client.pane(&chat).is_some() {
                return Ok(());
            }
            let on_stack = client.screen.as_ref().is_some_and(|screen| {
                screen
                    .frame
                    .stack
                    .iter()
                    .any(|at| at.page == PhonePage::Chat(chat.clone()))
            });
            if !on_stack {
                client.send(PhoneIntent::Open(PhonePage::Chat(chat.clone())));
            }
            if client.pane(&chat).is_some() {
                return Ok(());
            }
            Err("pane not open yet".to_owned())
        })
        .await;
        chat
    }

    /// Opens every finished turn with work that the chat holds, as a reader
    /// opens its line, and waits for each turn's work to finish loading.
    async fn open_turns(&mut self, chat: &ChatId) {
        self.until("the chat's turns opened and loaded", |client| {
            let rows = client.rows(chat);
            let unopened: Vec<u64> = rows
                .iter()
                .filter_map(|row| match &row.kind {
                    RowKind::TurnLine(line) if line.work && !line.open => Some(line.turn),
                    RowKind::EarlierWork {
                        turn, open: false, ..
                    } => Some(*turn),
                    _ => None,
                })
                .collect();
            for turn in &unopened {
                client.send(Act::Feed(chat.clone(), FeedAct::Turn(*turn)));
            }
            let rows = client.rows(chat);
            let loading = rows.iter().any(|row| {
                matches!(&row.kind, RowKind::TurnLine(line) if line.loading)
                    || matches!(&row.kind, RowKind::EarlierWork { loading: true, .. })
            });
            let still_closed = rows.iter().any(|row| {
                matches!(&row.kind, RowKind::TurnLine(line) if line.work && !line.open)
                    || matches!(&row.kind, RowKind::EarlierWork { open: false, .. })
            });
            (!loading && !still_closed)
                .then_some(())
                .ok_or_else(|| format!("loading {loading}, closed {still_closed}"))
        })
        .await;
    }

    /// The subagent `name`'s chat with every turn and run opened, once it
    /// holds its `said`th step: a finished turn folds to its answer, and the
    /// steps before it are read when the turn opens; a run folds to its
    /// newest step.
    async fn whole(&mut self, chat: &ChatId, name: &str, said: usize) -> Vec<Row> {
        // Quoted, so step 1 is not found in step 10.
        let first = format!("\"{name} step 1\"");
        let last = format!("\"{name} step {said}\"");
        self.until(&format!("{name}'s whole chat"), |client| {
            let folded_turns: Vec<u64> = client
                .rows(chat)
                .iter()
                .filter_map(|row| match &row.kind {
                    RowKind::TurnLine(line) if line.work && !line.open => Some(line.turn),
                    RowKind::EarlierWork {
                        turn, open: false, ..
                    } => Some(*turn),
                    _ => None,
                })
                .collect();
            for turn in &folded_turns {
                client.send(Act::Feed(chat.clone(), FeedAct::Turn(*turn)));
            }
            while let Some(id) = client.rows(chat).iter().find_map(|row| {
                matches!(
                    row.placement,
                    Placement::Folded { .. } | Placement::Under { open: false, .. }
                )
                .then(|| row.id.clone())
            }) {
                client.send(Act::Feed(chat.clone(), FeedAct::Run(id)));
            }
            let rows = client.rows(chat);
            let reading = rows.iter().any(|row| {
                matches!(&row.kind, RowKind::TurnLine(line) if line.loading)
                    || matches!(row.kind, RowKind::EarlierWork { .. })
            });
            let still_folded_turns = rows
                .iter()
                .filter(|row| {
                    matches!(&row.kind, RowKind::TurnLine(line) if line.work && !line.open)
                        || matches!(&row.kind, RowKind::EarlierWork { open: false, .. })
                })
                .count();
            let still_folded_runs = rows
                .iter()
                .filter(|row| {
                    matches!(
                        row.placement,
                        Placement::Folded { .. } | Placement::Under { open: false, .. }
                    )
                })
                .count();
            let whole = !reading
                && still_folded_turns == 0
                && still_folded_runs == 0
                && client.says(chat, &first)
                && client.says(chat, &last);
            whole.then(|| rows.clone()).ok_or_else(|| {
                format!(
                    "{} rows, {} turns and {} runs folded",
                    rows.len(),
                    still_folded_turns,
                    still_folded_runs
                )
            })
        })
        .await
    }

    /// Waits until `check` passes over what this client holds, taking every
    /// change on each wake as the phone's host does, so each change wakes it
    /// again. Fails with what `check` last said once `PATIENCE` is out.
    async fn until<T>(
        &mut self,
        what: &str,
        mut check: impl FnMut(&mut Client) -> Result<T, String>,
    ) -> T {
        let deadline = tokio::time::Instant::now() + PATIENCE;
        loop {
            self.drain();
            let last = match check(self) {
                Ok(value) => return value,
                Err(last) => last,
            };
            if tokio::time::timeout_at(deadline, self.wakes.recv())
                .await
                .is_err()
            {
                panic!("{}: never saw {what}; last: {last}", self.name);
            }
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.fleet_task.abort();
        self.runner.stop();
        if let Some(core) = self.core.take() {
            let _ = core.join();
        }
    }
}

/// The lead's calls once its turns and the group of them are open: one row
/// per subagent.
async fn opened_calls(client: &mut Client, chat: &ChatId) -> Vec<Row> {
    client.open_turns(chat).await;
    let first = client
        .until("the group's first call", |client| {
            client
                .calls(chat)
                .into_iter()
                .next()
                .ok_or_else(|| "no call drawn".to_owned())
        })
        .await;
    if first.group.as_ref().is_some_and(|group| !group.open) {
        client.send(Act::Feed(chat.clone(), FeedAct::Group(first.id)));
    }
    client
        .until("the lead's call rows", |client| {
            let found = client.calls(chat);
            (found.len() == 4)
                .then_some(found.clone())
                .ok_or_else(|| format!("{} calls", found.len()))
        })
        .await
}

/// The fleet's row for the agent `id`, as `wire` carries it.
fn agent(client: &Client, id: &[u8]) -> Option<wire::Agent> {
    client.fleet.lock().unwrap().find(id).cloned()
}

/// The provider subagents the fleet lists under `parent`, by title.
fn subagents(client: &Client, parent: &[u8]) -> Vec<wire::Agent> {
    let fleet = client.fleet.lock().unwrap();
    let mut found: Vec<wire::Agent> = fleet
        .agents()
        .filter(|agent| agent.native.is_some())
        .filter(|agent| {
            agent
                .parent
                .as_ref()
                .is_some_and(|at| at.agent_id == parent)
        })
        .cloned()
        .collect();
    found.sort_by(|a, b| a.title().cmp(&b.title()));
    found
}

fn key_of(agent: &wire::Agent) -> AgentKey {
    ui_state::agent_key(agent)
}

fn lead_key(net: &Net) -> AgentKey {
    let lead = net.agent("lead").unwrap();
    AgentKey {
        host: lead.host_id.as_bytes().to_vec(),
        agent: lead.id.as_bytes().to_vec(),
    }
}

fn shown(row: &Row) -> String {
    format!("{:?}", row.kind)
}

/// Every message the lead's provider read from its agent process.
fn read_by_provider(net: &Net) -> Vec<serde_json::Value> {
    net.provider_input("lead")
        .unwrap()
        .iter()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

/// The one answer the provider read, which must be to the request `key`
/// names: Claude's control response, or Codex's reply to its
/// approval request.
fn answer_read(net: &Net, kind: FakeKind, key: &str) -> serde_json::Value {
    let read = read_by_provider(net);
    match kind {
        FakeKind::Claude => {
            let answers: Vec<&serde_json::Value> = read
                .iter()
                .filter(|line| line["type"] == "control_response")
                .filter(|line| line["response"]["response"].get("behavior").is_some())
                .collect();
            assert_eq!(answers.len(), 1, "Claude read one answer: {answers:?}");
            assert_eq!(answers[0]["response"]["request_id"], key, "bravo's request");
            answers[0]["response"]["response"].clone()
        }
        FakeKind::Codex => {
            let id: serde_json::Value = serde_json::from_str(key).unwrap();
            let answers: Vec<&serde_json::Value> = read
                .iter()
                .filter(|line| line.get("method").is_none())
                .filter(|line| line["result"].get("decision").is_some())
                .collect();
            assert_eq!(answers.len(), 1, "Codex read one answer: {answers:?}");
            assert_eq!(answers[0]["id"], id, "bravo's request");
            answers[0]["result"].clone()
        }
    }
}

/// What the provider read to stop the subagent its own id `child` names,
/// which must be its one stop: Claude's `stop_task` for its task, or
/// Codex's three steps, an interrupt on the child's turn, its background
/// terminals ended, and a steer into the parent's turn.
fn stop_read(net: &Net, kind: FakeKind, child: &str) -> Vec<String> {
    let read = read_by_provider(net);
    let method = |line: &serde_json::Value| -> String {
        line["method"]
            .as_str()
            .or(line["request"]["subtype"].as_str())
            .unwrap_or_default()
            .to_owned()
    };
    match kind {
        FakeKind::Claude => {
            let stops: Vec<&serde_json::Value> = read
                .iter()
                .filter(|line| line["request"]["subtype"] == "stop_task")
                .collect();
            assert_eq!(stops.len(), 1, "one stop reached Claude: {stops:?}");
            assert_eq!(stops[0]["request"]["task_id"], child, "delta's task");
            vec![stops[0].to_string()]
        }
        FakeKind::Codex => {
            let at = read
                .iter()
                .position(|line| line["method"] == "turn/interrupt")
                .expect("an interrupt reached Codex");
            let after: Vec<&serde_json::Value> = read[at..]
                .iter()
                .filter(|line| line.get("method").is_some())
                .collect();
            let interrupts: Vec<&&serde_json::Value> = after
                .iter()
                .filter(|line| line["method"] == "turn/interrupt")
                .collect();
            assert_eq!(interrupts.len(), 1, "one interrupt: {interrupts:?}");
            assert_eq!(
                interrupts[0]["params"]["threadId"], child,
                "on delta's thread"
            );
            let steps: Vec<String> = after.iter().map(|line| method(line)).collect();
            assert_eq!(
                steps,
                [
                    "turn/interrupt",
                    "thread/backgroundTerminals/list",
                    "turn/steer"
                ],
                "Codex's three steps, once each"
            );
            assert_eq!(after[1]["params"]["threadId"], child, "delta's terminals");
            assert_ne!(
                after[2]["params"]["threadId"], child,
                "the steer goes to the parent"
            );
            after
                .iter()
                .map(|line| format!("{} {}", method(line), line["params"]))
                .collect()
        }
    }
}

fn ended(agent: &wire::Agent) -> Option<ExitCause> {
    (agent.lifecycle() == Lifecycle::Exited).then(|| agent.exit_cause())
}

/// Four parallel Claude subagents on the desk, read from clients
/// of the desk and of the laptop, one answered and one stopped from the
/// laptop's, and a client of a third host that joins once it is all over.
#[tokio::test(flavor = "multi_thread")]
async fn four_parallel_claude_subagents_across_two_hosts_and_three_clients() {
    four_parallel_subagents(FakeKind::Claude).await;
}

/// The same story with Codex child threads: the ask is a command's
/// approval, and the stop is Codex's three steps.
#[tokio::test(flavor = "multi_thread")]
async fn four_parallel_codex_subagents_across_two_hosts_and_three_clients() {
    four_parallel_subagents(FakeKind::Codex).await;
}

async fn four_parallel_subagents(kind: FakeKind) {
    println!("-- {kind:?}: four parallel subagents --");
    let mut net = Net::start(
        Topology::new()
            .host("desk")
            .host("laptop")
            .link("desk", "laptop")
            .agent(
                AgentDecl::new("lead", "desk")
                    .kind(kind)
                    .prompt("Survey the repository.")
                    .steps(lead_steps(kind)),
            ),
    )
    .await
    .unwrap();
    let lead = lead_key(&net);

    // The lead's long history, before any subagent.
    net.turn_ended("lead", 1).await.unwrap();
    net.send("lead", "Take notes on the second pass.")
        .await
        .unwrap();
    net.turn_ended("lead", 2).await.unwrap();

    // A client of each host has the lead's chat open while its subagents
    // run, with the window a chat opens with.
    let mut desk = Client::connect(&net, "desk", "desk's client").await;
    let mut laptop = Client::connect(&net, "laptop", "laptop's client").await;
    let desk_lead = desk.open(&lead).await;
    let laptop_lead = laptop.open(&lead).await;
    for (client, chat) in [(&mut desk, &desk_lead), (&mut laptop, &laptop_lead)] {
        client
            .until("the lead's first turn", |client| {
                // A finished turn folds to its answer.
                (client.says(chat, "The first survey is done.")
                    && client.says(chat, "Second turn, note 20."))
                .then_some(())
                .ok_or_else(|| format!("{} rows", client.rows(chat).len()))
            })
            .await;
        println!(
            "{} opens the lead's chat: {} rows, its first turn in view",
            client.name,
            client.rows(chat).len()
        );
    }

    net.send("lead", "Have four subagents check the modules.")
        .await
        .unwrap();

    // Each subagent is a fleet row of its own under the lead, on both
    // clients, its title the provider's.
    let titles = [
        "Check alpha.",
        "Check bravo.",
        "Check charlie.",
        "Check delta.",
    ];
    let mut subs = Vec::new();
    for client in [&mut desk, &mut laptop] {
        subs = client
            .until("four subagents under the lead", |runtime| {
                let found = subagents(runtime, &lead.agent);
                (found.len() == 4)
                    .then(|| found.clone())
                    .ok_or_else(|| format!("{} so far", found.len()))
            })
            .await;
        let seen: Vec<String> = subs
            .iter()
            .map(|sub| sub.title().unwrap_or_default().to_owned())
            .collect();
        assert_eq!(seen, titles);
        for sub in &subs {
            assert!(sub.name.starts_with("sub-"), "{}", sub.name);
            assert_eq!(
                sub.host_id, lead.host,
                "a subagent lives on its host's host"
            );
        }
        println!(
            "{}: the lead's fleet row has four subagents under it: {:?}",
            client.name,
            subs.iter()
                .map(|sub| format!("{} \"{}\"", sub.name, sub.title().unwrap_or_default()))
                .collect::<Vec<_>>()
        );
    }
    let [alpha, bravo, charlie, delta] = <[wire::Agent; 4]>::try_from(subs).unwrap();

    // Bravo asks, and the lead's row reads waiting on you on both clients,
    // from the fleet: the family sits among those that need the person,
    // its head speaking for its member.
    for client in [&mut desk, &mut laptop] {
        client
            .until("the lead's row waiting on you for bravo", |client| {
                let row = client
                    .screen
                    .as_ref()
                    .and_then(|screen| {
                        screen.agents.iter().find(|row| {
                            row.section == SectionKind::NeedsYou && row.row.card.agent == lead
                        })
                    })
                    .ok_or_else(|| {
                        format!(
                            "the lead is not in need-you: {:?}",
                            client.fleet_card(&lead).map(|card| card.attention)
                        )
                    })?;
                (row.row.card.family_attention == Attention::NeedsYou && row.row.member_asks)
                    .then_some(())
                    .ok_or_else(|| {
                        format!(
                            "{:?}, member asks {}",
                            row.row.card.family_attention, row.row.member_asks
                        )
                    })
            })
            .await;
        let bravo_card = client.fleet_card(&key_of(&bravo)).unwrap();
        assert_eq!(bravo_card.attention, Attention::NeedsYou);
        assert!(bravo_card.native);
        println!(
            "{}: the lead's row reads waiting on you, for \"{}\"; need-you counts {}",
            client.name,
            bravo_card.name,
            client.need_you()
        );
    }

    // The ask is in bravo's own chat, on both clients, opened from its call
    // row in the lead's chat, and nowhere in the lead's.
    let desk_bravo = desk.open(&key_of(&bravo)).await;
    let laptop_bravo = laptop.open(&key_of(&bravo)).await;
    let mut ask_key = String::new();
    for (client, chat) in [(&mut desk, &desk_bravo), (&mut laptop, &laptop_bravo)] {
        let card = client
            .until("bravo's ask in its own chat", |client| {
                client.ask_card(chat).ok_or_else(|| "no ask".to_owned())
            })
            .await;
        ask_key = card.key.clone();
        println!(
            "{}: bravo's chat holds its ask {}; the lead's holds none",
            client.name, card.key
        );
    }
    assert!(desk.ask_card(&desk_lead).is_none() && laptop.ask_card(&laptop_lead).is_none());

    // Answered from the laptop's client: it reaches Claude once, keyed to
    // bravo's request, and the ask closes on both clients.
    laptop.answer_allow_once(&laptop_bravo);
    println!("laptop's client allows bravo's command");
    for (client, chat) in [(&mut desk, &desk_bravo), (&mut laptop, &laptop_bravo)] {
        let bravo_id = bravo.agent_id.clone();
        client
            .until("bravo's ask to close", |client| {
                let waiting = agent(client, &bravo_id)
                    .is_some_and(|row| row.phase() == wire::Phase::NeedsYou);
                (client.ask_card(chat).is_none() && !waiting)
                    .then_some(())
                    .ok_or_else(|| {
                        format!(
                            "ask {:?}, waiting {waiting}",
                            client.ask_card(chat).map(|c| c.key)
                        )
                    })
            })
            .await;
        println!(
            "{}: bravo's ask is closed, and its row no longer waits",
            client.name
        );
    }
    // Delta is running, so its own chat offers Stop; the laptop's client
    // stops it. Claude hears one stop_task for delta's task, delta ends
    // stopped, and the lead carries on.
    let laptop_delta = laptop.open(&key_of(&delta)).await;
    let stop_key = laptop
        .until("delta waiting, its chat offering Stop", |client| {
            if !client.says(&laptop_delta, "delta waits on the long build") {
                return Err("delta has not reached its wait".to_owned());
            }
            let Some(pane) = client.pane(&laptop_delta) else {
                return Err("no pane".to_owned());
            };
            match &pane.composer.mode {
                Composer::Native {
                    stop: JobStop::Offered { key },
                } if pane.composer.stop.ready().is_some() => Ok(key.clone()),
                other => Err(format!("{other:?}")),
            }
        })
        .await;
    assert_eq!(
        Some(stop_key.as_str()),
        delta
            .native
            .as_ref()
            .map(|native| native.provider_child_id.as_str()),
        "the stop names the provider's task for delta"
    );
    laptop.stop_job(&laptop_delta);
    println!("laptop's client stops delta ({stop_key})");
    for client in [&mut desk, &mut laptop] {
        let delta_id = delta.agent_id.clone();
        let cause = client
            .until("delta to end", |client| {
                agent(client, &delta_id)
                    .and_then(|row| ended(&row))
                    .ok_or_else(|| "delta still live".to_owned())
            })
            .await;
        assert_eq!(cause, ExitCause::Stopped);
        println!("{}: delta ended {cause:?}", client.name);
    }
    // The lead carries on: the other three finish, and its turn ends on
    // its own last words.
    net.turn_ended("lead", 3).await.unwrap();
    let finished = [&alpha, &bravo, &charlie].map(|sub| sub.agent_id.clone());
    for (client, chat) in [(&mut desk, &desk_lead), (&mut laptop, &laptop_lead)] {
        client
            .until(
                "alpha, bravo and charlie to finish and the lead to sum up",
                |client| {
                    let causes: Vec<Option<ExitCause>> = finished
                        .iter()
                        .map(|id| agent(client, id).and_then(|row| ended(&row)))
                        .collect();
                    (causes
                        .iter()
                        .all(|cause| *cause == Some(ExitCause::Finished))
                        && client.says(chat, "All four have reported."))
                    .then_some(())
                    .ok_or_else(|| format!("{causes:?}"))
                },
            )
            .await;
        println!(
            "{}: alpha, bravo and charlie finished; the lead says \"All four have reported.\"",
            client.name
        );
    }

    // With the lead's turn over, the provider has read all it will of the
    // answer and the stop: each once.
    let answer = answer_read(&net, kind, &ask_key);
    println!("the provider read one answer, to bravo's request {ask_key}: {answer}");
    for line in stop_read(&net, kind, &stop_key) {
        println!("the provider read, for delta's stop: {line}");
    }

    // The parent's history stays in view: the window each client held open
    // while the subagents ran still holds the lead's first turn, and none
    // of their steps; so does a window opened now.
    let mut fresh = Client::connect(&net, "laptop", "laptop's fresh client").await;
    let fresh_lead = fresh.open(&lead).await;
    fresh
        .until("a fresh window on the lead", |client| {
            let ready = client
                .pane(&fresh_lead)
                .is_some_and(|pane| pane.composer.mode == Composer::Send)
                && client.says(&fresh_lead, "All four have reported.");
            ready.then_some(()).ok_or_else(|| "catching up".to_owned())
        })
        .await;
    for (name, client, chat) in [
        ("desk's client, open throughout", &desk, &desk_lead),
        ("laptop's client, open throughout", &laptop, &laptop_lead),
        ("laptop's client, opened after", &fresh, &fresh_lead),
    ] {
        assert!(
            client.says(chat, "The first survey is done."),
            "{name}: the lead's first turn left the window"
        );
        for sub in ["alpha", "bravo", "charlie", "delta"] {
            assert!(
                !client.says(chat, &format!("{sub} step 1")),
                "{name}: {sub}'s steps are in the lead's chat"
            );
        }
        println!(
            "{name}: the lead's window holds {} rows, its first turn among them, and no subagent's steps",
            client.rows(chat).len()
        );
    }
    drop(fresh);

    // The lead's chat holds one row per subagent, folded into one group of
    // four: the group draws at its first call, its state read from the
    // fleet, and opened draws every call.
    desk.open_turns(&desk_lead).await;
    let ids = [&alpha, &bravo, &charlie, &delta].map(|sub| sub.agent_id.clone());
    let folded = desk
        .until("the lead's folded group", |client| {
            let found = client.calls(&desk_lead);
            (found.len() == 1)
                .then(|| found[0].clone())
                .ok_or_else(|| format!("{} calls", found.len()))
        })
        .await;
    let group = folded.group.as_ref().expect("the calls are grouped");
    assert_eq!(group.agents, ids);
    assert!(!group.open, "the group draws at its first call");
    let rows_opening = opened_calls(&mut desk, &desk_lead).await;
    let opened: Vec<Vec<u8>> = rows_opening
        .iter()
        .map(|row| row.opens.clone().unwrap().into_vec())
        .collect();
    assert_eq!(
        opened, ids,
        "one call row for each subagent, in the order started"
    );
    let groups = desk.chat_agents(&desk_lead).groups;
    assert_eq!(groups.len(), 1);
    let state = &groups[0].state;
    assert_eq!(
        (state.agents, state.finished, state.ended, state.running),
        (4, 3, 1, 0)
    );
    println!(
        "the lead's chat: 4 call rows, one group drawn at the first: {} agents, {} finished, {} ended",
        state.agents, state.finished, state.ended
    );

    // Each subagent opens from its row, on the laptop's client, as the
    // phone opens one: its own chat holds its prompt and every step it
    // played, and nobody else's.
    let played = [
        ("alpha", STEPS, STEPS),
        ("bravo", STEPS, STEPS + 1),
        ("charlie", STEPS, STEPS),
        ("delta", 15, 15),
    ];
    let mut held_by_subagents = 0;
    for (row, (name, said, calls_made)) in opened_calls(&mut laptop, &laptop_lead)
        .await
        .iter()
        .zip(played)
    {
        let opened = laptop
            .chat_agents(&laptop_lead)
            .agents
            .into_iter()
            .find(|agent| row.opens.as_deref() == Some(agent.agent.agent.as_slice()))
            .expect("the fleet holds the agent the row opens");
        // The laptop's client reads the subagent through the laptop's
        // replica, which follows the desk on a stream of its own: the
        // fleet can list the subagent finished, and the lead's chat show
        // its turn over, while that replica still lacks the subagent's
        // last call. So the laptop is held to all the desk has of it
        // first, and the chat then shows what the laptop holds.
        let listed = [&alpha, &bravo, &charlie, &delta]
            .into_iter()
            .find(|sub| row.opens.as_deref() == Some(sub.agent_id.as_slice()))
            .expect("the row opens one of the four");
        net.current_listed("laptop", listed).await.unwrap();
        let chat = laptop.open(&opened.agent).await;
        let held = laptop.whole(&chat, name, said).await;
        check_own_steps(kind, name, &held, said, calls_made);
        held_by_subagents += held.len();
        println!(
            "laptop's client opens \"{}\" from its row: {} rows, {}{name} step 1 to {said} and {calls_made} calls",
            opened.name,
            held.len(),
            if kind == FakeKind::Claude {
                "its prompt, "
            } else {
                ""
            },
        );
    }
    // Kept in the lead's chat, as they were before subagents were agents of
    // their own, these rows would have pushed its first turn out of every
    // window.
    let lead_rows = desk.rows(&desk_lead).len();
    assert!(
        lead_rows + held_by_subagents > CHAT_CAP as usize,
        "the story is too small to show the window held: {lead_rows} + {held_by_subagents}"
    );
    println!(
        "the lead's {lead_rows} rows and its subagents' {held_by_subagents} are more than the {CHAT_CAP} a window holds"
    );

    // A client that comes late, on a host that joins now, catches up on a
    // subagent's whole chat from its row.
    net.add_host(HostDecl {
        name: "tablet".into(),
        ..HostDecl::default()
    })
    .await
    .unwrap();
    net.add_link("desk", "tablet").await.unwrap();
    let mut tablet = Client::connect(&net, "tablet", "tablet's late client").await;
    let tablet_lead = tablet.open(&lead).await;
    // Its turns are over: the calls are in their work.
    tablet
        .until("the lead's turns", |client| {
            let ready = client
                .pane(&tablet_lead)
                .is_some_and(|pane| pane.composer.mode == Composer::Send)
                && client.says(&tablet_lead, "All four have reported.");
            ready.then_some(()).ok_or_else(|| "catching up".to_owned())
        })
        .await;
    let alpha_row = opened_calls(&mut tablet, &tablet_lead).await[0].clone();
    let opened = tablet
        .until("alpha in the tablet's fleet", |client| {
            client
                .chat_agents(&tablet_lead)
                .agents
                .into_iter()
                .find(|agent| alpha_row.opens.as_deref() == Some(agent.agent.agent.as_slice()))
                .ok_or_else(|| "not yet".to_owned())
        })
        .await;
    net.current_listed("tablet", &alpha).await.unwrap();
    let late_alpha = tablet.open(&opened.agent).await;
    let held = tablet.whole(&late_alpha, "alpha", STEPS).await;
    check_own_steps(kind, "alpha", &held, STEPS, STEPS);
    println!(
        "tablet's late client opens alpha from its row: {} rows, all of them",
        held.len()
    );

    drop((desk, laptop, tablet));
    net.shutdown().await.unwrap();
}

/// A subagent's chat holds its prompt first, then each of its `said`
/// words in order and `calls` calls, and no other subagent's words. Codex
/// never shows a client what a parent asked its child, so a Codex child's
/// chat opens on its first step.
fn check_own_steps(kind: FakeKind, name: &str, rows: &[Row], said: usize, calls: usize) {
    let prompt = rows.first().expect("a row");
    let prompted =
        matches!(prompt.kind, RowKind::Prompt { .. }) && shown(prompt).contains(&task(name));
    assert_eq!(
        prompted,
        kind == FakeKind::Claude,
        "{name} opens on its prompt: {}",
        shown(prompt)
    );
    let words: Vec<String> = rows
        .iter()
        .filter(|row| matches!(row.kind, RowKind::Prose { .. }))
        .map(shown)
        .collect();
    let expected: Vec<String> = (1..=said).map(|at| format!("{name} step {at}")).collect();
    let mut found = words
        .iter()
        .filter(|word| word.contains(&format!("{name} step ")));
    for want in &expected {
        assert!(
            found.any(|word| word.contains(&format!("\"{want}\""))),
            "{name}'s chat lacks {want:?}, in order: {words:?}"
        );
    }
    for other in ["alpha", "bravo", "charlie", "delta"]
        .iter()
        .filter(|other| **other != name)
    {
        assert!(
            !words
                .iter()
                .any(|word| word.contains(&format!("{other} step"))),
            "{name}'s chat holds {other}'s words"
        );
    }
    let made = rows
        .iter()
        .filter(|row| {
            !matches!(
                row.kind,
                RowKind::Prompt { .. } | RowKind::Prose { .. } | RowKind::TurnLine(_)
            )
        })
        .count();
    assert_eq!(
        made,
        calls,
        "{name}'s calls: {:?}",
        rows.iter().map(shown).collect::<Vec<_>>()
    );
}

/// The turns `agent`'s own host holds for it that have ended, oldest first.
async fn ended_turns(net: &Net, agent: &str) -> Vec<wire::Turn> {
    let at = net.agent(agent).unwrap().clone();
    let key = at.key();
    net.runtime(&at.host)
        .unwrap()
        .read_store(move |store| net_harness::probes::ended_turns(store, &key).unwrap())
        .await
        .unwrap()
}

/// Everything `agent`'s own host holds for it, oldest first.
async fn items(net: &Net, agent: &str) -> Vec<wire::Item> {
    let at = net.agent(agent).unwrap().clone();
    let key = at.key();
    net.runtime(&at.host)
        .unwrap()
        .read_store(move |store| store.last_n(&key, u32::MAX).unwrap())
        .await
        .unwrap()
}

/// A one-shot host stays for its background subagent: an amux-spawned
/// child on the laptop starts one, and its turn ends while the subagent
/// still works. It does not leave then, which would kill the subagent and
/// report "it is counting" as its answer; it stays until the subagent has
/// ended and Claude's follow-up turn on its notification has finished, and
/// reports that.
#[tokio::test(flavor = "multi_thread")]
async fn a_one_shot_host_stays_until_its_background_subagent_and_follow_up_turn_end() {
    println!("-- a one-shot host with a background subagent --");
    let mut net = Net::start(
        Topology::new()
            .host("desk")
            .host("laptop")
            .link("desk", "laptop")
            .agent(
                AgentDecl::new("lead", "desk")
                    .prompt("Plan the count.")
                    .steps(vec![
                        text("A helper on the laptop will count."),
                        Step::TurnEnd,
                    ]),
            ),
    )
    .await
    .unwrap();
    net.turn_ended("lead", 1).await.unwrap();
    let counter = Subagent {
        task: "Count the files.".into(),
        nickname: None,
        await_read: false,
        background: true,
        steps: vec![
            Step::WaitFor {
                path: "count-go".into(),
            },
            explore(),
            text("There are 3 files."),
        ],
    };
    net.spawn_child(
        "lead",
        AgentDecl::new("helper", "laptop")
            .kind(FakeKind::Claude)
            .prompt("Count the files with a subagent.")
            .steps(vec![
                Step::Subagents {
                    agents: vec![counter],
                },
                text("The subagent is counting in the background."),
                Step::TurnEnd,
                text("Done: there are 3 files."),
                Step::TurnEnd,
            ]),
    )
    .await
    .unwrap();
    let helper = net.agent("helper").unwrap().clone();
    println!("lead@desk spawns helper on the laptop, a one-shot child");

    // Its turn ends with the subagent still at work, and it stays.
    net.turn_ended("helper", 1).await.unwrap();
    let mut desk = Client::connect(&net, "desk", "desk's client").await;
    let helper_id = helper.id.as_bytes().to_vec();
    let counter = desk
        .until("helper's subagent at work after helper's turn", |runtime| {
            let found = subagents(runtime, &helper_id);
            let live =
                agent(runtime, &helper_id).is_some_and(|row| row.lifecycle() == Lifecycle::Live);
            match found.as_slice() {
                [sub] if live && sub.lifecycle() == Lifecycle::Live => Ok(sub.clone()),
                _ => Err(format!("{} subagents, helper live {live}", found.len())),
            }
        })
        .await;
    println!(
        "helper's turn ended on \"The subagent is counting in the background.\"; helper is live, its subagent {} \"{}\" works on",
        counter.name,
        counter.title().unwrap_or_default()
    );

    // The subagent finishes; Claude's follow-up turn on its notification
    // ends; only then does helper finish, reporting that turn's answer.
    net.open_gate("count-go").unwrap();
    net.turn_ended("helper", 2).await.unwrap();
    let counter_id = counter.agent_id.clone();
    let (helper_end, counter_end) = desk
        .until("helper and its subagent to end", |runtime| {
            let helper = agent(runtime, &helper_id).and_then(|row| ended(&row));
            let counter = agent(runtime, &counter_id).and_then(|row| ended(&row));
            match (helper, counter) {
                (Some(helper), Some(counter)) => Ok((helper, counter)),
                other => Err(format!("{other:?}")),
            }
        })
        .await;
    assert_eq!(
        counter_end,
        ExitCause::Finished,
        "the subagent was not cut short"
    );
    assert_eq!(helper_end, ExitCause::Finished);
    let counter_chat = desk.open(&key_of(&counter)).await;
    desk.until("the subagent's answer", |client| {
        client
            .says(&counter_chat, "There are 3 files.")
            .then_some(())
            .ok_or_else(|| format!("{} rows", client.rows(&counter_chat).len()))
    })
    .await;
    let row = agent(&desk, &helper_id).unwrap();
    assert_eq!(row.incarnation, 1, "helper ran in one process throughout");
    drop(desk);
    let said: Vec<u64> = ended_turns(&net, "helper")
        .await
        .iter()
        .map(|turn| turn.id)
        .collect();
    assert_eq!(said.len(), 2, "helper's two turns ended: {said:?}");
    println!(
        "the subagent said \"There are 3 files.\" and ended {counter_end:?}; helper's follow-up turn ended; helper then ended {helper_end:?}, in its first process"
    );

    // The lead hears the follow-up turn's answer as helper's last report.
    let reports = net_harness::until("the lead to hear helper's answer", || {
        let net = &net;
        async move {
            let got: Vec<String> = items(net, "lead")
                .await
                .into_iter()
                .filter(|item| !item.input_id.is_empty() && item.input_id != b"testnet-first")
                .map(|item| item.text)
                .collect();
            got.iter()
                .any(|text| text.contains("Done: there are 3 files."))
                .then(|| got.clone())
                .ok_or_else(|| format!("{got:?}"))
        }
    })
    .await
    .unwrap();
    assert_eq!(
        reports,
        [
            "The subagent is counting in the background.",
            "Done: there are 3 files."
        ],
        "a report for each of helper's turns, the follow-up turn's last"
    );
    println!("lead hears from helper: {reports:?}");
    net.shutdown().await.unwrap();
}
