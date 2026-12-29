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
use support::ground::Ground;
#[cfg(feature = "live")]
use support::ground::Real;
use support::*;
use uuid::Uuid;
use wire::{Lifecycle, Phase};

use crate::spec_sandboxes::{IN_SHOP, OPENED, SHOP, World, quick};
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

pub(crate) fn starts(name: &str) -> Step {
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
pub(crate) fn opens_after(ms: u64) -> Vec<Step> {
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
pub(crate) async fn lead(world: &mut World, mut first: Vec<Step>) {
    checkout(world, SHOP);
    first.push(Step::TurnEnd);
    let lead = AgentDecl::new("lead", "desk")
        .prompt("Get the shop open.")
        .cwd("shop")
        .steps(first);
    world.net.spawn(lead).await.unwrap();
}

/// Where the lead works: a folder whose origin is `repository`.
pub(crate) fn checkout(world: &World, repository: &str) {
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

pub(crate) async fn rows(world: &World, device: &str) -> Vec<AgentRow> {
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

/// Waits for the subagent's report to lie in its sandbox, for when no device is
/// on to say so.
async fn until_report_waits(world: &World) {
    let look = r#"python3 -I -c '
import sqlite3, sys
owed = sqlite3.connect(sys.argv[1]).execute("SELECT count(*) FROM deliveries")
print(owed.fetchone()[0])' "$(find "${PRETEND_MACHINE:-$HOME}" -name store.sqlite)""#;
    let waits = world.until("the report to wait", || async {
        let owed = world.on_machine(look).await;
        (owed.trim() == "1").then_some(()).ok_or(owed)
    });
    waits.await.unwrap();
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
pub(crate) async fn heard(world: &World) -> String {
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
        task: Some(task),
        ..wire::SpawnAsk::default()
    };
    let lead = world.net.agent_dir("lead").unwrap();
    match agent_dir::agent_sock::spawn(&lead, ask).await {
        Ok(agent_dir::agent_sock::Spawned::Started(made)) => *made,
        other => panic!("{name} was not started: {other:?}"),
    }
}

/// It works on a machine of its own with more freedom than the agent that
/// started it and on a model that agent's device does not list, reports, and
/// sleeps. A message from that agent wakes it. Every one of the person's devices
/// shows whose it is.
#[tokio::test(flavor = "multi_thread")]
async fn a_subagent_in_a_sandbox_works_reports_and_wakes_for_its_parents_message() {
    let mut world = World::new(&["desk", "laptop"], quick(), opens_after(0)).await;
    let steps = vec![starts_with(
        "scout",
        json!({ "permission": "bypassPermissions", "model": "claude-newer" }),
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
    let settings = settled.status.settings();
    assert_eq!(settings.permission.as_deref(), Some("bypassPermissions"));
    assert_eq!(settings.model.as_deref(), Some("claude-newer"));

    let shared = world.shared("desk").unwrap().started;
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

/// Two agents on the desk write to a subagent in a sandbox: the one that started
/// it, which it can answer, and another, which it can't. All three are told
/// which it is.
#[tokio::test(flavor = "multi_thread")]
async fn a_message_that_a_sandbox_cannot_answer_says_so_to_both() {
    // At work throughout: one that is done is written to by its parent alone.
    let mut world = World::new(&["desk"], quick(), opens_after(600_000)).await;
    let tells = |words: &str| calls("message_agent", json!({ "to": "scout", "text": words }));
    lead(&mut world, vec![starts("scout"), tells("Close it.")]).await;
    let scout = until_works(&mut world, "scout").await;
    until_message(&world, "lead", "Close it.", false).await;
    let other = AgentDecl::new("other", "desk")
        .prompt("Tell the scout about the floor.")
        .steps(vec![tells("Sweep it."), text("I told it."), Step::TurnEnd]);
    world.net.spawn(other).await.unwrap();
    until_message(&world, "other", "Sweep it.", true).await;

    world.until_says("desk", "Sweep it.").await;
    let items = items(&world, scout.agent).await;
    let mut got = items.iter().filter_map(|item| {
        let message = agent_message(item)?;
        Some((item.text.as_str(), message.cannot_answer))
    });
    assert_eq!(got.next(), Some(("Close it.", false)));
    assert_eq!(got.next(), Some(("Sweep it.", true)));
    world.end().await;
}

fn agent_message(item: &wire::Item) -> Option<wire::AgentMessage> {
    match wire::ClaudeItem::decode(&*item.body).unwrap().kind {
        Some(wire::claude_item::Kind::AgentMessage(message)) => Some(message),
        _ => None,
    }
}

/// Waits until `name`'s chat has the message it sent, and reads there whether
/// an answer can come.
async fn until_message(world: &World, name: &str, words: &str, cannot_answer: bool) {
    let key = world.net.agent(name).unwrap().key();
    let what = format!("{name} to send {words:?}");
    let sent = world.until(&what, || async {
        let items = items(world, key.clone()).await;
        let sent = items.iter().filter(|item| item.text == words);
        let sent = sent.filter_map(agent_message).next_back();
        let is_sent = |message: &wire::AgentMessage| message.send_state() == wire::SendState::Sent;
        sent.filter(is_sent).ok_or(format!("{items:?}"))
    });
    assert_eq!(sent.await.unwrap().cannot_answer, cannot_answer);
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
    until_report_waits(&world).await;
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
    for is_done in [true, false] {
        let mut world = World::new(&["desk"], patient.clone(), opens_after(5_000)).await;
        lead(&mut world, vec![starts("scout")]).await;
        until_works(&mut world, "scout").await;
        until_row(&world, "desk", "scout", |row| {
            row.status.phase() == Phase::Working
        })
        .await;
        world.net.stop_daemon("desk").await.unwrap();
        if is_done {
            until_report_waits(&world).await;
        }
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

/// Starts the shop's app, which does not run without its `.env`, and has a
/// subagent do the same in a worktree of its own. There it is on another port,
/// as two can't be on one.
fn runs_the_app() -> Vec<Step> {
    let app = "[ -f .git ] && echo PORT=8413 > .env; \
               . ./.env && echo \"open on $PORT\" > open.txt";
    let painter = json!({
        "agent": "claude", "task": "Start the app.", "name": "painter",
        "workspace": "new_worktree",
    });
    vec![
        Step::Spawn {
            command: app.into(),
        },
        calls("start_subagent", painter),
        text(OPENED),
        Step::TurnEnd,
    ]
}

/// A worktree starts with the files its project needs and Git does not have,
/// from the main checkout of the machine it is made on: here a device's. What
/// its agent makes of them is in no other.
#[tokio::test(flavor = "multi_thread")]
async fn an_app_starts_in_a_new_worktree_on_a_device() {
    let mut desk = net_harness::HostDecl {
        name: "desk".to_owned(),
        repositories: vec!["shop".to_owned()],
        script: Some(Script {
            steps: runs_the_app(),
            ..Script::default()
        }),
        ..net_harness::HostDecl::default()
    };
    let ignores = "open.txt\n.env\n".to_owned();
    desk.files.insert("shop/.gitignore".to_owned(), ignores);
    let topology = net_harness::Topology::new().host_decl(desk);
    let mut net = net_harness::Net::start(topology).await.unwrap();
    let work = net.host("desk").unwrap().work.clone();
    let shop = work.with_file_name("repositories").join("shop");
    std::fs::write(shop.join(".env"), "PORT=8412\n").unwrap();
    let mut lead = AgentDecl::new("lead", "desk")
        .prompt("Get the shop open.")
        .steps(runs_the_app());
    lead.repository = Some("shop".to_owned());
    net.spawn(lead).await.unwrap();

    let runtime = net.runtime("desk").unwrap();
    let painted = net_harness::until("the app in the worktree", || async {
        let rows = runtime.read_store(|store| store.agents().unwrap()).await;
        let mut rows = rows.unwrap().into_iter();
        let row = rows.find(|row| row.name == "painter").ok_or("no painter")?;
        let open = std::path::Path::new(&row.folder).join("open.txt");
        let said = std::fs::read_to_string(open).map_err(|error| error.to_string())?;
        // The app makes the file before it writes to it.
        let said = Some(said).filter(|said| !said.is_empty());
        Ok::<_, String>((row, said.ok_or("nothing is in it")?))
    });
    let (painter, said) = painted.await.unwrap();
    assert_eq!(said, "open on 8413\n");
    let painted = std::path::Path::new(&painter.folder);
    assert_ne!(painted, shop);
    let env = |folder: &std::path::Path| std::fs::read_to_string(folder.join(".env")).unwrap();
    assert_eq!(
        (&*env(painted), &*env(&shop)),
        ("PORT=8413\n", "PORT=8412\n")
    );
    let open = std::fs::read_to_string(shop.join("open.txt")).unwrap();
    assert_eq!(open, "open on 8412\n", "the person's own goes on");
    let changed = std::process::Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(&shop)
        .output();
    assert_eq!(String::from_utf8_lossy(&changed.unwrap().stdout), "");
    assert_eq!(painter.worktree.unwrap().copied, [".env"]);
    drop(runtime);
    net.shutdown().await.unwrap();
}

/// The same in a sandbox, whose own checkout has the file from what sets the
/// shop up there.
#[tokio::test(flavor = "multi_thread")]
async fn an_app_starts_in_a_new_worktree_in_a_sandbox() {
    let files = [
        (".gitignore", "open.txt\n.env\n"),
        (".agents/setup", "echo PORT=8412 > .env\n"),
    ];
    let mut world = World::with(&["desk"], quick(), runs_the_app(), &files).await;
    world.makes_no_copy("desk", SHOP);
    lead(&mut world, vec![starts("scout")]).await;
    let scout = until_works(&mut world, "scout").await;
    let painter = until_row(&world, "desk", "painter", |row| row.worktree.is_some()).await;
    assert_eq!(painter.agent.host, scout.agent.host);
    assert_ne!(painter.folder, scout.folder);
    assert_eq!(painter.worktree.unwrap().copied, [".env"]);
    let look = format!(
        "{IN_SHOP} && cat '{}/open.txt' .env 2>&1 || true",
        painter.folder
    );
    let opened = world.until("the app in the worktree", || async {
        let said = world.on_machine(&look).await;
        let wanted = "open on 8413\nPORT=8412\n";
        (said == wanted).then_some(()).ok_or(said)
    });
    opened.await.unwrap();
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

    // Its report, since a chat is idle before its first turn too.
    until_heard(&world, OPENED).await;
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
        let shared = world.shared("desk").ok_or("it is deleted")?.started;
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
    let shared = world.shared("desk").unwrap().started;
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
#[cfg(feature = "live")]
pub(crate) const LONG: Duration = Duration::from_secs(400);

/// A desk with this computer's Claude, connected to a real provider, and a
/// checkout of the test's repository. No copy is made of how that is set up,
/// which another story is about.
#[cfg(feature = "live")]
pub(crate) async fn real_desk() -> World {
    let real = Real::with_real_agents().filter(|real| real.real_devices);
    real.expect("a provider, for real agents here and there");
    signed_in_desk().await
}

/// The same, where nothing real need run on the desk itself.
#[cfg(feature = "live")]
pub(crate) async fn signed_in_desk() -> World {
    let real = Real::with_real_agents().expect("a provider, for real agents");
    let world = World::new(&["desk"], quick(), Vec::new()).await;
    world.makes_no_copy("desk", &real.repository);
    let sign_in = wire::SharedSignIn {
        sign_in: Some(wire::shared_sign_in::SignIn::Token(real.key("claude"))),
        ..wire::SharedSignIn::default()
    };
    let desk = world.net.runtime("desk").unwrap();
    let sign_in = sign_in.encode_to_vec();
    desk.shared().set("sign-in/claude", sign_in).unwrap();
    drop(desk);
    checkout(&world, &real.repository);
    world
}

/// A real Claude, asked for `task` of a subagent in a sandbox. The subagent
/// is the world's once it is up.
#[cfg(feature = "live")]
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
#[cfg(feature = "live")]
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
#[cfg(feature = "live")]
#[tokio::test(flavor = "multi_thread")]
async fn a_real_claude_has_a_subagent_work_in_a_sandbox() {
    let mut world = real_desk().await;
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
#[cfg(feature = "live")]
#[tokio::test(flavor = "multi_thread")]
async fn a_real_report_waits_for_a_computer_that_was_off() {
    let mut world = real_desk().await;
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
