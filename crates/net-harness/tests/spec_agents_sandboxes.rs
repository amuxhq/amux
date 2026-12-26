//! Agents that start sandboxes: a subagent of an agent on a person's device,
//! working on a machine of its own. The agent asks with amux's tools, as its
//! provider calls them, and gets its subagent's report as it does anyone's.

use std::process::Command;
use std::time::Duration;

use net_harness::{AgentDecl, until_within};
use prost::Message as _;
use provider_fakes::script::{Script, Step, Tool, ToolClass};
use sandbox_core::provider::Power;
use sandbox_fakes::rules::{Fault, Verb};
use serde_json::{Value, json};
use store::AgentRow;
use support::ground::{Ground, Real};
use support::*;
use uuid::Uuid;
use wire::{Lifecycle, Phase};

use crate::spec_sandboxes::{IN_SHOP, OPENED, SHOP, World, quick};
use crate::spec_set_up::{SETS_UP, offers};
use crate::support;

/// A call of one of amux's tools.
fn calls(tool: &str, input: Value) -> Step {
    Step::Tool(Tool {
        name: Some(format!("mcp__amux__{tool}")),
        class: ToolClass::Consequential,
        input: Some(input),
        outcome: Default::default(),
        wait_for: None,
    })
}

fn starts(name: &str) -> Step {
    starts_with(name, json!({}))
}

fn starts_with(name: &str, more: Value) -> Step {
    let mut asked = json!({
        "agent": "claude", "task": "Open the shop.", "name": name, "workspace": "new_sandbox",
    });
    for (key, value) in more.as_object().unwrap() {
        asked[key] = value.clone();
    }
    calls("start_subagent", asked)
}

/// Works for `ms`, and says that the shop is open.
fn opens_after(ms: u64) -> Vec<Step> {
    vec![
        text("On it."),
        Step::Pause { ms },
        text(OPENED),
        Step::TurnEnd,
        text("It is closed."),
        Step::TurnEnd,
    ]
}

/// The agent on the desk that starts the others. It takes what they send it
/// as turns of their own.
async fn lead(world: &mut World, mut first: Vec<Step>) {
    checkout(world, SHOP);
    first.push(Step::TurnEnd);
    let lead = AgentDecl::new("lead", "desk")
        .prompt("Get the shop open.")
        .cwd("shop")
        .steps(first);
    world.net.spawn(lead).await.unwrap();
}

/// Where the lead works: a folder whose origin is `repository`.
fn checkout(world: &World, repository: &str) {
    let folder = world.net.host("desk").unwrap().work.join("shop");
    std::fs::create_dir_all(&folder).unwrap();
    let origin = format!("https://{repository}");
    for args in [
        &["init", "--quiet", "--initial-branch=main"][..],
        &["remote", "add", "origin", &origin],
    ] {
        let mut git = Command::new("git");
        let ran = git.args(args).current_dir(&folder).status().unwrap();
        assert!(ran.success());
    }
}

async fn rows(world: &World, device: &str) -> Vec<AgentRow> {
    let runtime = world.net.runtime(device).unwrap();
    let rows = runtime.read_store(|store| store.agents().unwrap()).await;
    rows.unwrap()
}

/// `name`'s row on `device` once it `is` so.
async fn until_row(
    world: &World,
    device: &str,
    name: &str,
    is: impl Fn(&AgentRow) -> bool,
) -> AgentRow {
    let what = format!("{name} on the {device}");
    let found = world.until(&what, || async {
        let rows = rows(world, device).await.into_iter();
        let row = rows.rev().find(|row| row.name == name);
        match row {
            Some(row) if is(&row) => Ok(row),
            other => Err(format!("{other:?}")),
        }
    });
    found.await.unwrap()
}

/// The subagent `name` once the desk has it from its sandbox, which the
/// world's own calls are about from here.
async fn until_works(world: &mut World, name: &str) -> AgentRow {
    let row = until_row(world, "desk", name, |row| row.incarnation > 0).await;
    world.sandbox = Uuid::from_slice(&row.agent.host).unwrap();
    world.agent = Uuid::from_slice(&row.agent.agent).unwrap();
    row
}

async fn lead_items(world: &World) -> Vec<wire::Item> {
    items(world, world.net.agent("lead").unwrap().key()).await
}

/// What the desk has of an agent's chat.
async fn items(world: &World, key: store::AgentKey) -> Vec<wire::Item> {
    let runtime = world.net.runtime("desk").unwrap();
    let items = runtime.read_store(move |store| store.last_n(&key, u32::MAX).unwrap());
    items.await.unwrap()
}

/// Everything the lead has said, been sent and been answered.
async fn heard(world: &World) -> String {
    let items = lead_items(world).await;
    items
        .iter()
        .map(|item| format!("{} {}\n", item.text, String::from_utf8_lossy(&item.body)))
        .collect()
}

async fn until_heard(world: &World, wanted: &str) {
    let what = format!("the lead to hear {wanted:?}");
    let heard = world.until(&what, || async {
        let heard = heard(world).await;
        heard.contains(wanted).then_some(()).ok_or(heard)
    });
    heard.await.unwrap();
}

/// How many reports of its subagent the lead was sent that say `wanted`.
async fn reports(world: &World, wanted: &str) -> usize {
    let items = lead_items(world).await;
    items
        .iter()
        .filter(|item| !item.input_id.is_empty() && item.text.contains(wanted))
        .count()
}

/// Has the lead start another subagent, as its tool server asks.
async fn starts_now(world: &World, name: &str) -> wire::StartTaskResponse {
    let folder = world.net.host("desk").unwrap().work.join("shop");
    let task = wire::StartTaskRequest {
        sandbox_id: Uuid::new_v4().as_bytes().to_vec(),
        agent: Some(wire::CreateAgentRequest {
            agent_id: Uuid::new_v4().as_bytes().to_vec(),
            name: Some(name.to_owned()),
            provider: "claude".into(),
            folder: folder.display().to_string(),
            initial_prompt: Some(net_harness::submission(
                Uuid::new_v4().as_bytes(),
                "Open the shop.",
            )),
            ..wire::CreateAgentRequest::default()
        }),
        ..wire::StartTaskRequest::default()
    };
    let ask = wire::SpawnAsk {
        of: Some(wire::spawn_ask::Of::Task(task)),
        host_id: Vec::new(),
    };
    let lead = world.net.agent_dir("lead").unwrap();
    match agent_dir::agent_sock::spawn(&lead, ask).await {
        Ok(agent_dir::agent_sock::Spawned::Started(made)) => *made,
        other => panic!("{name} was not started: {other:?}"),
    }
}

/// It works on a machine of its own with more freedom than the agent that
/// started it, reports, and sleeps. A message from that agent wakes it. Every
/// one of the person's devices shows whose it is.
#[tokio::test(flavor = "multi_thread")]
async fn a_subagent_in_a_sandbox_works_reports_and_wakes_for_its_parents_message() {
    let mut world = World::new(&["desk", "laptop"], quick(), opens_after(0)).await;
    let steps = vec![starts_with(
        "scout",
        json!({ "permission": "bypassPermissions" }),
    )];
    lead(&mut world, steps).await;
    let scout = until_works(&mut world, "scout").await;
    until_heard(&world, OPENED).await;
    let lead = world.net.agent("lead").unwrap().clone();
    assert_eq!(scout.parent, Some(lead.key()));
    let settled = until_row(&world, "desk", "scout", |row| {
        row.status.settings().permission.is_some()
    });
    let settled = settled.await;
    let permission = settled.status.settings().permission.clone();
    assert_eq!(permission.as_deref(), Some("bypassPermissions"));

    let shared = world.shared("desk").unwrap();
    let parent = shared.parent.unwrap();
    assert_eq!(parent.host_id, lead.host_id.as_bytes());
    assert_eq!(parent.agent_id, lead.id.as_bytes());
    assert_eq!(shared.repository, SHOP);
    let elsewhere = until_row(&world, "laptop", "scout", |row| row.parent.is_some()).await;
    assert_eq!(elsewhere.parent, Some(lead.key()));

    world.until_power(Power::Asleep).await;
    assert_eq!(reports(&world, OPENED).await, 1);
    let words = wire::MessageBody {
        text: "Close it.".into(),
        ..wire::MessageBody::default()
    };
    let to = wire::AgentRef {
        host_id: scout.agent.host.clone(),
        agent_id: scout.agent.agent.clone(),
    };
    let tools = world.net.tools("lead").await.unwrap();
    let scout = tools.agent(&to);
    let id = Uuid::new_v4().as_bytes().to_vec();
    let sent = scout.send_message(id, words);
    tokio::time::timeout(world.ground.patience(), sent)
        .await
        .expect("the message is held no longer")
        .unwrap();
    let again = world.until("its report on that", || async {
        // It ended with its first report, so it plays its part from the start.
        let reports = reports(&world, OPENED).await;
        (reports == 2).then_some(()).ok_or(reports)
    });
    again.await.unwrap();
    assert_eq!(world.machines().await.len(), 1);
    world.end().await;
}

/// The device is shut while the subagent works. Its report keeps no machine
/// awake, and is collected once the device is back, with nobody opening the
/// chat.
#[tokio::test(flavor = "multi_thread")]
async fn a_report_waits_for_a_device_that_was_off() {
    let mut world = World::new(&["desk"], quick(), opens_after(4_000)).await;
    lead(&mut world, vec![starts("scout")]).await;
    until_works(&mut world, "scout").await;
    until_row(&world, "desk", "scout", |row| {
        row.status.phase() == Phase::Working
    })
    .await;
    world.net.stop_daemon("desk").await.unwrap();
    world.until_power(Power::Asleep).await;
    world.net.restart_daemon("desk").await.unwrap();
    until_heard(&world, OPENED).await;
    world.until_power(Power::Asleep).await;
    assert_eq!(reports(&world, OPENED).await, 1);
    world.end().await;
}

/// The same where a machine has no way to stop itself: its provider stopped
/// it at its limit, long after the work was done, and says for a moment after
/// that it runs. The device that is back waits for no link that never comes.
#[tokio::test(flavor = "multi_thread")]
async fn a_report_waits_on_a_machine_its_provider_stopped() {
    let mut kept_up = quick();
    kept_up.facts.sleeps_itself = None;
    kept_up.facts.stays_awake = None;
    let mut world = World::new(&["desk"], kept_up, opens_after(4_000)).await;
    lead(&mut world, vec![starts("scout")]).await;
    until_works(&mut world, "scout").await;
    until_row(&world, "desk", "scout", |row| {
        row.status.phase() == Phase::Working
    })
    .await;
    world.net.stop_daemon("desk").await.unwrap();
    tokio::time::sleep(Duration::from_secs(8)).await;
    let machine = world.machines().await.remove(0);
    let provider = world.ground.provider();
    provider.stop(&machine.id).await.unwrap();
    world.until_power(Power::Asleep).await;
    if let Ground::Pretend(folders) = &world.ground {
        // The device looks at all of them as it starts, and at each.
        for _ in 0..2 {
            folders.rules().go_wrong(Verb::List, Fault::Behind);
        }
    }
    world.net.restart_daemon("desk").await.unwrap();
    // It looks again twice, ten seconds apart.
    let heard = until_within("the report", Duration::from_secs(60), || async {
        let reports = reports(&world, OPENED).await;
        (reports == 1).then_some(()).ok_or(reports)
    });
    heard.await.unwrap();
    world.end().await;
}

/// The computer itself is shut down while the subagent works, which ends its
/// parent's process too. The parent is only suspended by that, so the report
/// is still for it, and has it carry on.
#[tokio::test(flavor = "multi_thread")]
async fn a_report_waits_for_a_computer_that_was_shut_down() {
    let mut world = World::new(&["desk"], quick(), opens_after(4_000)).await;
    lead(&mut world, vec![starts("scout")]).await;
    until_works(&mut world, "scout").await;
    until_row(&world, "desk", "scout", |row| {
        row.status.phase() == Phase::Working
    })
    .await;
    until_row(&world, "desk", "lead", |row| {
        row.status.phase() == Phase::Idle
    })
    .await;
    world.net.checkpoint_host("desk").await.unwrap();
    world.net.stop_daemon("desk").await.unwrap();
    world.until_power(Power::Asleep).await;
    world.net.rewind_host("desk", &[]).await.unwrap();
    until_heard(&world, OPENED).await;
    world.until_power(Power::Asleep).await;
    assert_eq!(reports(&world, OPENED).await, 1);
    world.end().await;
}

/// The device is back while the machine is still up: once with the subagent
/// done and its report waiting, and once with it still at work.
#[tokio::test(flavor = "multi_thread")]
async fn a_report_is_collected_from_a_machine_that_is_still_up() {
    let mut patient = quick();
    patient.facts.idle = Duration::from_secs(20);
    for away in [Duration::from_secs(8), Duration::from_secs(1)] {
        let mut world = World::new(&["desk"], patient.clone(), opens_after(5_000)).await;
        lead(&mut world, vec![starts("scout")]).await;
        until_works(&mut world, "scout").await;
        until_row(&world, "desk", "scout", |row| {
            row.status.phase() == Phase::Working
        })
        .await;
        world.net.stop_daemon("desk").await.unwrap();
        tokio::time::sleep(away).await;
        assert_eq!(world.machines().await[0].power, Power::Running);
        world.net.restart_daemon("desk").await.unwrap();
        until_heard(&world, OPENED).await;
        assert_eq!(world.machines().await[0].power, Power::Running);
        assert_eq!(reports(&world, OPENED).await, 1);
        world.end().await;
    }
}

/// In a sandbox an agent starts its subagents beside it, and no more
/// sandboxes. It writes to the agent that started it by its name.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_in_a_sandbox_starts_subagents_there_and_no_sandbox() {
    let steps = vec![
        starts("deeper"),
        calls(
            "start_subagent",
            json!({ "agent": "claude", "task": "Sweep.", "name": "sweeper" }),
        ),
        calls(
            "message_agent",
            json!({ "to": "lead", "text": "The key is under the mat." }),
        ),
        text(OPENED),
        Step::TurnEnd,
        Step::TurnEnd,
    ];
    let mut world = World::new(&["desk"], quick(), steps).await;
    lead(&mut world, vec![starts("scout")]).await;
    until_works(&mut world, "scout").await;
    until_heard(&world, "The key is under the mat.").await;
    let sweeper = until_row(&world, "desk", "sweeper", |_| true).await;
    assert_eq!(sweeper.agent.host, world.sandbox.as_bytes());
    assert_eq!(world.machines().await.len(), 1);
    let names: Vec<String> = rows(&world, "desk")
        .await
        .into_iter()
        .map(|row| row.name)
        .collect();
    assert!(!names.contains(&"deeper".to_owned()), "{names:?}");
    world.end().await;
}

/// Five may be at work for an agent and its subagents. The next is refused
/// with what to do about it, and those that finished make room.
#[tokio::test(flavor = "multi_thread")]
async fn a_sixth_sandbox_waits_for_one_of_five_to_finish() {
    let mut world = World::new(&["desk"], quick(), opens_after(12_000)).await;
    if world.ground.is_real() {
        // Nobody pays for six machines to see a number.
        return world.end().await;
    }
    let mut first: Vec<Step> = (1..=6).map(|at| starts(&format!("scout-{at}"))).collect();
    first.push(Step::TurnEnd);
    lead(&mut world, first).await;
    until_heard(&world, "5 sandboxes at work").await;
    let heard_now = heard(&world).await;
    assert!(heard_now.contains("stop_subagent"), "{heard_now}");
    assert_eq!(world.machines().await.len(), 5);
    assert!(
        !rows(&world, "desk")
            .await
            .iter()
            .any(|row| row.name == "scout-6")
    );

    until_works(&mut world, "scout-1").await;
    until_row(&world, "desk", "scout-1", |row| {
        row.status.phase() == Phase::Idle || row.lifecycle == Lifecycle::Exited as i32
    })
    .await;
    let made = starts_now(&world, "scout-7").await;
    assert_eq!(made.agent.unwrap().name, "scout-7");
    world.end().await;
}

/// A subagent stops with the agent that started it, and goes with it.
#[tokio::test(flavor = "multi_thread")]
async fn a_subagent_in_a_sandbox_follows_its_parent() {
    let mut world = World::new(&["desk"], quick(), opens_after(0)).await;
    lead(&mut world, vec![starts("scout")]).await;
    let scout = until_works(&mut world, "scout").await;
    until_heard(&world, OPENED).await;
    world.until_power(Power::Asleep).await;
    world.net.close_agent("lead").await.unwrap();
    until_row(&world, "desk", "scout", |row| {
        row.is_closed() && row.lifecycle == Lifecycle::Exited as i32
    })
    .await;
    world.until_power(Power::Asleep).await;
    world.net.delete("lead").await.unwrap();
    let gone = world.until("the subagent to be deleted", || async {
        let rows = rows(&world, "desk").await;
        let there = rows.iter().find(|row| row.agent == scout.agent);
        there.is_none().then_some(()).ok_or("it is there")
    });
    gone.await.unwrap();
    world.end().await;
}

/// The agent that started it is deleted, and the subagent's work is nowhere
/// else. Nobody said it may go, so its chat stays, as one of the person's own.
#[tokio::test(flavor = "multi_thread")]
async fn a_subagent_with_work_that_is_nowhere_else_outlives_its_parent() {
    let mut world = World::new(&["desk"], quick(), opens_after(0)).await;
    lead(&mut world, vec![starts("scout")]).await;
    let scout = until_works(&mut world, "scout").await;
    until_heard(&world, OPENED).await;
    world
        .on_machine(&format!("{IN_SHOP} && echo 12.40 > till.txt"))
        .await;
    world.until_power(Power::Asleep).await;
    world.net.delete("lead").await.unwrap();
    let let_go = world.until("it to be nobody's subagent", || async {
        let shared = world.shared("desk").ok_or("it is deleted")?;
        shared.parent.is_none().then_some(()).ok_or("it is one yet")
    });
    let_go.await.unwrap();
    world.until_power(Power::Asleep).await;
    let rows = rows(&world, "desk").await;
    assert!(rows.iter().any(|row| row.agent == scout.agent), "{rows:?}");
    world.end().await;
}

/// An agent of the person's own that an agent started for them is nobody's
/// subagent on any device, and says who started it.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_started_for_the_person_stands_by_itself() {
    let mut world = World::new(&["desk", "laptop"], quick(), opens_after(0)).await;
    let asked = json!({
        "agent": "claude", "task": "Open the shop.", "name": "planner",
        "workspace": "new_sandbox",
    });
    lead(&mut world, vec![calls("start_agent", asked)]).await;
    until_works(&mut world, "planner").await;
    world.until_says("desk", OPENED).await;
    let lead = world.net.agent("lead").unwrap().clone();
    let shared = world.shared("desk").unwrap();
    assert_eq!(shared.parent, None);
    assert_eq!(shared.started_by.unwrap().agent_id, lead.id.as_bytes());
    for device in ["desk", "laptop"] {
        let row = until_row(&world, device, "planner", |row| row.started_by.is_some()).await;
        assert_eq!(row.parent, None, "{device}");
        assert_eq!(row.started_by, Some(lead.key()), "{device}");
    }
    assert_eq!(reports(&world, OPENED).await, 0);
    world.end().await;
}

/// The repository was never set up. The agent hears as it starts its subagent
/// that this comes first, and once it is given up that its subagent goes on
/// without, and why. The setup is the person's, so what the agent picked for
/// its subagent is not what works that out.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_hears_of_the_setup_its_subagent_waits_for() {
    let mut world = World::with(&["desk"], quick(), opens_after(0), &[]).await;
    let tries = ["first", "second", "third"].map(|which| offers(&format!("echo {which}; false")));
    let script = Script {
        steps: [tries.concat(), vec![text("It cannot be."), Step::TurnEnd]].concat(),
        ..Script::default()
    };
    world.net.script_named(SETS_UP, &script).unwrap();
    lead(
        &mut world,
        vec![starts_with("scout", json!({ "effort": "high" }))],
    )
    .await;
    until_heard(&world, "is being set up first").await;
    let carried = world.until("the setup to begin", || async {
        let runtime = world.net.runtime("desk").unwrap();
        let known = runtime
            .shared()
            .read(|list| node::shared::sandboxes::set_up(list, SHOP));
        known.and_then(|known| known.run).ok_or("none yet")
    });
    let settings = carried.await.unwrap().agent_settings.unwrap();
    assert_eq!(settings.effort.as_deref(), Some("medium"), "{settings:?}");

    until_heard(&world, "It starts on a plain clone").await;
    until_heard(&world, OPENED).await;
    let told: Vec<String> = lead_items(&world)
        .await
        .into_iter()
        .map(|item| item.text)
        .filter(|text| text.contains("a plain clone"))
        .collect();
    let [told] = &*told else {
        panic!("told more than once: {told:?}");
    };
    assert!(
        told.contains("given up") && told.contains("third"),
        "{told}"
    );

    // The next is told as it is started.
    let known = starts_now(&world, "scout-2").await.set_up.unwrap();
    assert!(
        known.contains("given up") && known.contains("third"),
        "{known}"
    );
    world.end().await;
}

/// The machine is deleted in the provider's console with the subagent at
/// work on it and the device shut. No report is coming, and the agent that
/// waits is told so once the device is back.
#[tokio::test(flavor = "multi_thread")]
async fn a_parent_is_told_that_its_subagents_machine_is_gone() {
    let mut world = World::new(&["desk"], quick(), opens_after(60_000)).await;
    lead(&mut world, vec![starts("scout")]).await;
    until_works(&mut world, "scout").await;
    until_row(&world, "desk", "scout", |row| {
        row.status.phase() == Phase::Working
    })
    .await;
    world.net.stop_daemon("desk").await.unwrap();
    let machine = world.machines().await.remove(0);
    world.ground.vanish(&machine.id).await;
    world.net.restart_daemon("desk").await.unwrap();
    until_heard(&world, "no longer has its sandbox").await;
    world.end().await;
}

/// How long a story of real agents waits for anything of theirs.
const LONG: Duration = Duration::from_secs(400);

/// A desk with this computer's Claude, connected to a real provider, and a
/// checkout of the test's repository. As if how to set that up had been given
/// up, which another story is about.
async fn real_desk() -> Option<World> {
    let real = Real::with_real_agents().filter(|real| real.real_devices)?;
    let world = World::new(&["desk"], quick(), Vec::new()).await;
    let given_up = wire::SharedSetUp {
        run: Some(wire::SetUpRun {
            carried_by_host_id: host_id(&world.net, "desk").as_bytes().to_vec(),
            standing: wire::SetUpStanding::Failed as i32,
            ..wire::SetUpRun::default()
        }),
        ..wire::SharedSetUp::default()
    };
    let sign_in = wire::SharedSignIn {
        secret: real.key("claude"),
        ..wire::SharedSignIn::default()
    };
    let desk = world.net.runtime("desk").unwrap();
    for (name, value) in [
        (
            format!("set-up/{}", real.repository),
            given_up.encode_to_vec(),
        ),
        ("sign-in/claude".to_owned(), sign_in.encode_to_vec()),
    ] {
        desk.shared().set(&name, value).unwrap();
    }
    drop(desk);
    checkout(&world, &real.repository);
    Some(world)
}

/// A real Claude, asked for `task` of a subagent in a sandbox. The subagent
/// is the world's once it is up.
async fn real_lead(world: &mut World, name: &str, task: &str) -> AgentRow {
    let lead = AgentDecl {
        permission: Some("default".into()),
        ..AgentDecl::new("lead", "desk").cwd("shop").prompt(&format!(
            "Start one claude subagent named {name}, with model haiku, in a new sandbox. Have it \
             {task} Then end your turn. Do nothing else yourself."
        ))
    };
    world.net.spawn(lead).await.unwrap();
    let seen = until_within("the subagent's row", LONG, || async {
        let row = rows(world, "desk").await.into_iter();
        let mut row = row.filter(|row| row.name == name && row.incarnation > 0);
        match row.next_back() {
            Some(row) if row.status.settings().permission.is_some() => Ok(row),
            other => Err(format!("{other:?}; the lead: {}", heard(world).await)),
        }
    });
    let scout = seen.await.unwrap();
    world.sandbox = Uuid::from_slice(&scout.agent.host).unwrap();
    world.agent = Uuid::from_slice(&scout.agent.agent).unwrap();
    scout
}

/// The report the real lead is sent, once there are `wanted`.
async fn real_report(world: &World, wanted: usize) -> String {
    let sent = until_within("its report", Duration::from_secs(180), || async {
        let items = lead_items(world).await;
        let reports = items.iter().filter(|item| {
            let ours = ["Start one", "Ask your"];
            !item.input_id.is_empty() && !ours.iter().any(|ours| item.text.starts_with(ours))
        });
        let reports: Vec<_> = reports.collect();
        match reports.len() >= wanted {
            true => Ok(reports.last().unwrap().text.clone()),
            false => Err(heard(world).await),
        }
    });
    match sent.await {
        Ok(report) => report,
        Err(stuck) => {
            let its = |row: &AgentRow| row.agent.agent == world.agent.as_bytes();
            let row = rows(world, "desk").await.into_iter().find(its).unwrap();
            println!("the subagent: {:?}", row.status);
            for item in items(world, row.agent.clone()).await {
                let body = String::from_utf8_lossy(&item.body);
                println!("in its chat: {} {}", item.text, body.escape_debug());
            }
            if world.machines().await[0].power == Power::Running {
                println!(
                    "on its machine: {}",
                    world.on_machine("ps axo etime,args").await
                );
            }
            panic!("{stuck}")
        }
    }
}

/// By hand alone, as it spends its owner's plan: a real Claude on this
/// computer gives a subagent of its own a real machine, by its own reading of
/// the tools. The subagent changes the repository and pushes, reports, and
/// does more once it is written to.
#[tokio::test(flavor = "multi_thread")]
async fn a_real_claude_has_a_subagent_work_in_a_sandbox() {
    let Some(mut world) = real_desk().await else {
        return;
    };
    let name = format!("amux-test-{:x}", world.net.now_ms());
    let from = std::time::Instant::now();
    let told = |what: &str| println!("{:>5.1} s {what}", from.elapsed().as_secs_f32());
    let task = format!(
        "write the one line \"{name}\" to a new file {name}.txt, commit that, push its branch to \
         origin, and report the commit's hash."
    );
    let scout = real_lead(&mut world, &name, &task).await;
    told("the subagent is up");
    let permission = &scout.status.settings().permission;
    println!("permission: {permission:?}, the lead's is default");
    assert_eq!(scout.parent, Some(world.net.agent("lead").unwrap().key()));
    println!("reported: {}", real_report(&world, 1).await);
    told("the first report is here");
    world.until_power(Power::Asleep).await;
    told("the machine is asleep");
    let again = format!(
        "Ask your subagent {name}, with message_agent, how many lines {name}.txt has. Then end \
         your turn."
    );
    world.net.send("lead", &again).await.unwrap();
    println!("reported: {}", real_report(&world, 2).await);
    told("the second report is here");
    assert_eq!(world.machines().await.len(), 1);
    println!("pushed as the branch {name}");
    world.end().await;
}

/// By hand alone, as it spends its owner's plan: the computer is off while a
/// real subagent finishes and its machine goes to sleep, and its real parent
/// gets the report once it is back.
#[tokio::test(flavor = "multi_thread")]
async fn a_real_report_waits_for_a_computer_that_was_off() {
    let Some(mut world) = real_desk().await else {
        return;
    };
    let name = format!("amux-test-{:x}", world.net.now_ms());
    let task = "run the command `sleep 45`, wait for it, and then report the one word walnut.";
    real_lead(&mut world, &name, task).await;
    until_row(&world, "desk", &name, |row| {
        row.status.phase() == Phase::Working
    })
    .await;
    world.net.stop_daemon("desk").await.unwrap();
    let provider = world.ground.provider();
    if provider.facts().sleeps_itself.is_none() {
        // Only a device stops it, or its limit: that is long after the task,
        // and is hurried here.
        tokio::time::sleep(Duration::from_secs(90)).await;
        let machine = world.machines().await.remove(0);
        provider.stop(&machine.id).await.unwrap();
    }
    world.until_power(Power::Asleep).await;
    println!("its machine is asleep");
    let from = std::time::Instant::now();
    world.net.restart_daemon("desk").await.unwrap();
    let report = real_report(&world, 1).await;
    println!("{:.1} s later: {report}", from.elapsed().as_secs_f32());
    assert!(report.to_lowercase().contains("walnut"), "{report}");
    world.end().await;
}
