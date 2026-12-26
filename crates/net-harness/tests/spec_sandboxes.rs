//! Sandboxes: machines of a provider's, each running a real daemon that
//! only the relay reaches, made and woken by a person's devices.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use net_harness::{
    ClockMode, FakeKind, HostDecl, Net, NetOptions, Observer, PATIENCE, Topology, prompt, until,
};
use prost::Message as _;
use provider_fakes::script::{Ask, Question, Script, Step};
use sandbox_core::provider::{Facts, Machine, Power};
use sandbox_fakes::folders::Folders;
use sandbox_fakes::rules::{Fault, Traits, Verb};
use sandbox_providers::SandboxProvider;
use support::*;
use uuid::Uuid;
use wire::sandbox_service_client::SandboxServiceClient;

use crate::support;

const SHOP: &str = "example.com/acme/shop";
const OPENED: &str = "The shop is open.";

/// A device on a network of its own, signed in, whose script is what the
/// agents in its sandboxes play.
fn device(name: &str, steps: Vec<Step>) -> HostDecl {
    HostDecl {
        name: name.to_owned(),
        account: Some("ada".to_owned()),
        router: Some(net_harness::RouterKind::Strict),
        script: Some(Script {
            steps,
            ..Script::default()
        }),
        ..HostDecl::default()
    }
}

/// boat's ways, hurried, with its memory there after any sleep.
fn quick() -> Traits {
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
        starting: Duration::from_secs(3),
        runs_early: true,
        ..quick
    }
}

type Slot = Arc<Mutex<Option<Arc<Folders>>>>;

/// Some of a person's devices, a provider they are connected to, and one
/// task's sandbox.
struct World {
    provider: Arc<Folders>,
    ends: Ends,
    net: Net,
    sandbox: Uuid,
    agent: Uuid,
}

/// Ends the provider's machines however a story ends: the devices hold the
/// provider too.
struct Ends(Arc<Folders>);

impl Drop for Ends {
    fn drop(&mut self) {
        self.0.end();
    }
}

impl World {
    /// The first of `devices` is connected to the provider, and shares it.
    async fn new(devices: &[&str], traits: Traits, steps: Vec<Step>) -> Self {
        let slot = Slot::default();
        let open = slot.clone();
        let accounts = node::shared::providers::Accounts::new(move |_, _| {
            let provider = open.lock().unwrap().clone()?;
            Some(provider as Arc<dyn SandboxProvider>)
        });
        let mut topology = Topology::new().relay(&["ada"]);
        for name in devices {
            topology = topology.host_decl(device(name, steps.clone()));
        }
        let options = NetOptions {
            clock: ClockMode::Wall,
            launch: Some(Arc::new(move |_, launch| {
                launch.accounts = accounts.clone();
            })),
            ..NetOptions::default()
        };
        let mut net = Net::start_with(topology, options).await.unwrap();
        for other in &devices[1..] {
            for (one, other) in [(devices[0], *other), (*other, devices[0])] {
                net.trust(one, other).await.unwrap();
                let runtime = net.runtime(one).unwrap();
                runtime.say_yours(host_id(&net, other), true).unwrap();
            }
        }
        net.repository(
            "acme/shop",
            &[
                (".agents/setup", "echo ready > node_modules\n"),
                (".gitignore", "node_modules\n"),
            ],
        )
        .unwrap();
        let provider = Arc::new(net.pretend_provider(devices[0], traits).unwrap());
        *slot.lock().unwrap() = Some(provider.clone());
        let account = wire::SharedSandboxProvider {
            kind: wire::SandboxProviderKind::Boat as i32,
            key: "key".into(),
            label: "ada".into(),
            mark: "abc123".into(),
            ..wire::SharedSandboxProvider::default()
        };
        let name = format!("sandbox-provider/{}", Uuid::new_v4());
        let runtime = net.runtime(devices[0]).unwrap();
        runtime
            .shared()
            .set(&name, account.encode_to_vec())
            .unwrap();
        Self {
            ends: Ends(provider.clone()),
            provider,
            net,
            sandbox: Uuid::new_v4(),
            agent: Uuid::new_v4(),
        }
    }

    async fn service(&self, device: &str) -> SandboxServiceClient<client::Conn> {
        let node = self.net.person(device).await.unwrap().node();
        let origin = node.origin();
        SandboxServiceClient::with_origin(node, origin)
    }

    async fn start(&self, device: &str) {
        let agent = wire::CreateAgentRequest {
            agent_id: self.agent.as_bytes().to_vec(),
            name: Some("open-the-shop".into()),
            provider: "claude".into(),
            initial_prompt: Some(net_harness::submission(
                b"open-the-shop-01",
                "Open the shop.",
            )),
            ..wire::CreateAgentRequest::default()
        };
        let asked = wire::StartTaskRequest {
            sandbox_id: self.sandbox.as_bytes().to_vec(),
            repository: SHOP.into(),
            agent: Some(agent),
            ..wire::StartTaskRequest::default()
        };
        self.service(device).await.start_task(asked).await.unwrap();
    }

    fn chat(&self) -> wire::AgentRef {
        wire::AgentRef {
            host_id: self.sandbox.as_bytes().to_vec(),
            agent_id: self.agent.as_bytes().to_vec(),
        }
    }

    async fn send(&self, device: &str, text: &str) -> Result<(), client::RpcError> {
        let person = self.net.person(device).await.unwrap();
        let input = prompt(FakeKind::Claude, Uuid::new_v4().as_bytes(), text);
        let chat = person.agent(&self.chat());
        // It is held for as long as the sandbox takes, so the story says how
        // long that may be.
        let sent = tokio::time::timeout(PATIENCE, chat.send_input(input)).await;
        sent.expect("the message is held no longer").map(drop)
    }

    async fn observe(&self, device: &str) -> Observer {
        // Another device hears of it once it has linked.
        until("the chat to be there", || async {
            let observed = self.net.observe_id(device, "the agent", self.agent, 50);
            observed.await
        })
        .await
        .unwrap()
    }

    /// The chat on `device` to where it has `text` in it.
    async fn until_says(&self, device: &str, text: &str) {
        let mut chat = self.observe(device).await;
        chat.observe_until(|events| says(events, text), PATIENCE)
            .await
            .unwrap();
    }

    async fn machines(&self) -> Vec<Machine> {
        self.provider.list().await.unwrap().machines
    }

    async fn until_power(&self, wanted: Power) {
        until(&format!("the machine to be {wanted:?}"), || async {
            match self.machines().await.first() {
                Some(machine) if machine.power == wanted => Ok(()),
                other => Err(format!("{other:?}")),
            }
        })
        .await
        .unwrap();
    }

    /// How often `device` threw away what it had of the sandbox.
    async fn generation(&self, device: &str) -> Option<u64> {
        let host = self.sandbox;
        let runtime = self.net.runtime(device).unwrap();
        runtime
            .read_store(move |store| store.host_generation(host.as_bytes()).unwrap())
            .await
            .unwrap()
    }

    /// The repository's folder on the machine.
    async fn shop(&self) -> std::path::PathBuf {
        let machine = self.machines().await.remove(0);
        self.provider.folder(&machine.id).join("home/work/shop")
    }

    /// What `device` has of the sandbox in the shared list.
    fn shared(&self, device: &str) -> Option<wire::SharedSandbox> {
        let runtime = self.net.runtime(device).unwrap();
        let name = format!("sandbox/{}", self.sandbox);
        let held = runtime
            .shared()
            .read(|list| list.get(&name).map(<[u8]>::to_vec))?;
        Some(wire::SharedSandbox::decode(&*held).unwrap())
    }

    async fn preview_delete(&self, device: &str) -> wire::PreviewDeleteSandboxResponse {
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
        until("the sandbox to be nowhere", || async {
            let machines = self.machines().await;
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
            .observe_until(|events| open(events).is_some(), PATIENCE)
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

    async fn sleep_now(&self, device: &str) {
        let asked = wire::SleepNowRequest {
            sandbox_id: self.sandbox.as_bytes().to_vec(),
        };
        self.service(device).await.sleep_now(asked).await.unwrap();
    }

    async fn until_turns(&self, device: &str, wanted: usize) {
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
        chat.observe_until(ended, PATIENCE).await.unwrap();
    }

    async fn end(self) {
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
    let world = World::new(&["desk"], quick(), two_turns()).await;
    world.start("desk").await;
    world.until_says("desk", OPENED).await;
    let generation = world.generation("desk").await;
    world.until_power(Power::Asleep).await;
    world.send("desk", "Close it.").await.unwrap();
    world.until_says("desk", "It is closed.").await;
    assert_eq!(world.generation("desk").await, generation);
    assert_eq!(world.machines().await.len(), 1);
    world.end().await;
}

/// Replies that tell themselves apart.
fn many_turns() -> Vec<Step> {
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
    let shop = world.shop().await;
    assert!(shop.join("node_modules").exists(), "it was not set up");
    let branch = std::fs::read_to_string(shop.join(".git/HEAD")).unwrap();
    assert_eq!(branch, "ref: refs/heads/open-the-shop\n");
    let generation = world.generation("desk").await;
    world.until_power(Power::Asleep).await;
    world.send("desk", "Close it.").await.unwrap();
    world.until_turns("desk", 2).await;
    assert_eq!(world.generation("desk").await, generation);
    world.end().await;
}

/// The device that starts a task is shut before the task is done.
#[tokio::test(flavor = "multi_thread")]
async fn a_task_is_done_with_every_device_off() {
    let mut world = World::new(&["desk"], quick(), two_turns()).await;
    world.start("desk").await;
    until("the sandbox to have its task", || async {
        world
            .shared("desk")
            .is_some_and(|shared| shared.told)
            .then_some(())
            .ok_or("not told")
    })
    .await
    .unwrap();
    world.net.stop_daemon("desk").await.unwrap();
    world.until_power(Power::Asleep).await;
    world.net.restart_daemon("desk").await.unwrap();
    world.until_says("desk", OPENED).await;
    world.end().await;
}

/// Sent at every point of a sandbox's way to sleep, each message is answered
/// once.
#[tokio::test(flavor = "multi_thread")]
async fn a_message_sent_as_it_falls_asleep_is_answered() {
    let world = World::new(&["desk"], quick(), many_turns()).await;
    world.start("desk").await;
    world.until_says("desk", "Reply 1.").await;
    for round in 2..=9 {
        // Two seconds with nothing to do, up to one more until it looks, and
        // under one to stop.
        tokio::time::sleep(Duration::from_millis(1_900 + 200 * round)).await;
        world.send("desk", "Again.").await.unwrap();
        world.until_says("desk", &format!("Reply {round}.")).await;
    }
    assert_eq!(world.machines().await.len(), 1);
    world.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_create_whose_answer_is_lost_makes_one_machine() {
    let world = World::new(&["desk"], quick(), two_turns()).await;
    world
        .provider
        .rules()
        .go_wrong(Verb::Create, Fault::AnswerLost);
    world.start("desk").await;
    world.until_says("desk", OPENED).await;
    assert_eq!(world.machines().await.len(), 1);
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
    world.provider.vanish(&machine.id);
    let refused = world.send("desk", "Close it.").await.unwrap_err();
    assert!(
        refused.to_string().contains("no longer has it"),
        "{refused}"
    );
    world.until_says("desk", OPENED).await;
    let preview = world.preview_delete("desk").await;
    assert!(preview.unreachable.is_some());
    assert!(world.machines().await.is_empty());
    world.delete("desk").await;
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

    let shop = world.shop().await;
    std::fs::write(shop.join("till.txt"), "12.40").unwrap();
    world.until_power(Power::Asleep).await;
    let preview = world.preview_delete("laptop").await;
    assert_eq!(preview.unreachable, None);
    let changed: Vec<u32> = preview
        .unpushed
        .iter()
        .map(|work| work.changed_files)
        .collect();
    assert_eq!(changed, [1]);
    world.delete("laptop").await;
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
    until("the other devices to be told its name", || async {
        let chat = world.shared("desk").unwrap().chat.unwrap();
        (chat.name == "the-shop").then_some(()).ok_or(chat.name)
    })
    .await
    .unwrap();
    world.until_power(Power::Asleep).await;
    world.net.restart_daemon("laptop").await.unwrap();
    let listed = until("the laptop to list it", || async {
        let runtime = world.net.runtime("laptop").unwrap();
        let agent = world.agent;
        let row = runtime.read_store(move |store| store.agent_by_id(agent.as_bytes()).unwrap());
        row.await.unwrap().ok_or("no row")
    })
    .await
    .unwrap();
    assert_eq!(listed.name, "the-shop");
    assert_eq!(listed.status.phase(), wire::Phase::Idle);
    // It would be on its way up within a second.
    for _ in 0..12 {
        tokio::time::sleep(Duration::from_millis(250)).await;
        assert_eq!(world.machines().await[0].power, Power::Asleep);
    }
    assert_eq!(world.generation("laptop").await, None);
    world.until_says("laptop", OPENED).await;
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
    let world = World::new(&["desk"], forgetful(), asks()).await;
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
    world.start("desk").await;
    world.until_says("desk", "Reply 1.").await;
    world.until_power(Power::Asleep).await;
    let machine = world.machines().await.remove(0).id;
    let older = world.provider.keep_disk(&machine);
    world.send("desk", "Sweep the floor.").await.unwrap();
    world.until_turns("desk", 2).await;
    world.until_says("desk", "Sweep the floor.").await;
    let before = world.generation("desk").await.unwrap();
    world.until_power(Power::Asleep).await;
    world.provider.put_back(&machine, &older);
    world.send("desk", "Lock the door.").await.unwrap();
    until("the desk to have what the sandbox has", || async {
        let after = world.generation("desk").await.unwrap_or_default();
        let mut chat = world.observe("desk").await;
        let caught_up = net_harness::observe::caught_up;
        let events = chat.observe_until(caught_up, PATIENCE).await.unwrap();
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
        secret: "sk-ant-oat01-pretend".into(),
        ..wire::SharedSignIn::default()
    };
    let desk = world.net.runtime("desk").unwrap();
    let kept = desk.shared().set("sign-in/claude", sign_in.encode_to_vec());
    kept.unwrap();
    drop(desk);
    world.start("desk").await;
    world.until_says("desk", OPENED).await;
    let machine = world.machines().await.remove(0).id;
    let seen = world.provider.folder(&machine).join("home/seen");
    until("the agent to have looked", || async {
        let seen = std::fs::read_to_string(&seen).unwrap_or_default();
        (seen == "sk-ant-oat01-pretend\n").then_some(()).ok_or(seen)
    })
    .await
    .unwrap();
    world.end().await;
}
