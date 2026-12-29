//! An agent's own process asks for a web request that takes a key, its
//! person allows it from another device, and it goes on with the answer. The
//! key is in nothing that either device, the agent or its provider keeps.

use std::sync::Arc;

use fake_website::{Website, ok};
use net_harness::{AgentDecl, ClockMode, HostDecl, Net, NetOptions, Topology, until};
use provider_fakes::script::{Script, Step, Tool, ToolClass};
use ui_state::ItemBody;
use wire::approval_service_client::ApprovalServiceClient;
use wire::{
    AgentApprovals, AgentRef, EnvelopeKind, Filing, Kind, Lifecycle, SessionEvent,
    answer_approval_request as answers, session_event,
};

use crate::spec_shared::files_under;
use crate::support::*;

pub(crate) const KEY: &str = "planted-51c0de-s3cret";

/// The agent asks to read `url` with a key, in a header.
fn asks(url: &str) -> Step {
    asks_to("GET", url)
}

pub(crate) fn asks_to(method: &str, url: &str) -> Step {
    let new = serde_json::json!({ "new": {
        "name": "Example",
        "description": "Read-only key for the graphs",
        "advice": "Read is enough",
    } });
    asks_with(new, method, url)
}

/// The same with the key that is saved by then.
pub(crate) fn asks_saved(method: &str, url: &str) -> Step {
    asks_with(serde_json::json!({ "saved": "Example" }), method, url)
}

pub(crate) fn asks_with(secret: serde_json::Value, method: &str, url: &str) -> Step {
    Step::Tool(Tool {
        name: Some("mcp__amux__request_with_secret".into()),
        class: ToolClass::Consequential,
        input: Some(serde_json::json!({
            "secrets": { "key": secret },
            "method": method,
            "url": url,
            "headers": { "Authorization": "Bearer {{key}}" },
            "why": "To see why the server is slow",
        })),
        outcome: Default::default(),
        wait_for: None,
    })
}

/// The agent asks to run `line` with a key.
#[cfg(unix)] // Unix only by nature: lines for sh
fn asks_to_run(line: &str) -> Step {
    Step::Tool(Tool {
        name: Some("mcp__amux__run_with_secret".into()),
        class: ToolClass::Consequential,
        input: Some(serde_json::json!({
            "secrets": { "example": {
                "new": { "name": "Example", "description": "Read-only" },
                "env": "TOKEN",
            } },
            "command": ["sh", "-c", line],
            "why": "To put the fix on the server",
        })),
        outcome: Default::default(),
        wait_for: None,
    })
}

/// A net whose agents find `site`, made up on this machine.
pub(crate) fn near(site: &Website) -> NetOptions {
    let stand_in = provider_fakes::binaries::path("examples/amux_stand_in");
    let program = site.program(&stand_in);
    NetOptions {
        clock: ClockMode::Wall,
        launch: Some(Arc::new(move |_, launch| {
            launch.install_path = program.clone();
        })),
        ..NetOptions::default()
    }
}

/// The approvals of the host of `agent`, as the person at `device` reaches
/// them.
async fn approvals(
    net: &Net,
    device: &str,
    agent: &AgentRef,
) -> ApprovalServiceClient<client::Conn> {
    let person = net.person(device).await.unwrap();
    let there = person.carried_to(&agent.host_id).unwrap();
    let origin = there.origin();
    ApprovalServiceClient::with_origin(there, origin)
}

/// What `device` shows that `agent` asked for, once it has `waiting`
/// requests.
pub(crate) async fn until_waiting(
    net: &Net,
    device: &str,
    agent: &AgentRef,
    waiting: usize,
) -> AgentApprovals {
    let asked = until("the request to be on the row", || async {
        let id = agent.agent_id.clone();
        let runtime = net.runtime(device).unwrap();
        let row = runtime.read_store(move |store| store.agent_by_id(&id).unwrap());
        let row = row.await.unwrap().ok_or("no row")?;
        let asked = row.approvals.unwrap_or_default();
        match asked.waiting.len() == waiting {
            true => Ok(asked),
            false => Err(format!("{asked:?}")),
        }
    });
    asked.await.unwrap()
}

/// What the reports of `child` in a chat of its parent's were, oldest first.
fn reports(events: &[SessionEvent], child: &AgentRef) -> Vec<EnvelopeKind> {
    let mut all = std::collections::BTreeMap::new();
    let items = events.iter().flat_map(|event| match &event.of {
        Some(session_event::Of::Item(item)) => std::slice::from_ref(item),
        Some(session_event::Of::Turn(entry)) => &entry.shown,
        _ => &[],
    });
    for item in items {
        let body = ItemBody::decode(Kind::Claude, &item.body);
        let ItemBody::Claude(wire::claude_item::Kind::AgentMessage(message)) = body else {
            continue;
        };
        let from = message.from.as_ref().and_then(|from| from.value.as_ref());
        if let Some(wire::sender::Value::Agent(from)) = from
            && from.agent.as_ref() == Some(child)
        {
            all.insert(item.order, message.kind());
        }
    }
    all.into_values().collect()
}

/// Waits until `agent` is over and filed so.
async fn until_settled(net: &Net, host: &str, agent: &AgentRef) {
    let id = uuid::Uuid::from_slice(&agent.agent_id).unwrap();
    let runtime = net.runtime(host).unwrap();
    until("it to be settled", || async {
        let row = runtime.agent(id).await.unwrap();
        let is = (row.lifecycle(), row.filing());
        (is == (Lifecycle::Exited, Filing::Closed))
            .then_some(())
            .ok_or(format!("{is:?}"))
    })
    .await
    .unwrap();
}

fn allowed(asked: &AgentApprovals) -> wire::AnswerApprovalRequest {
    let given = wire::GivenSecret {
        placeholder: asked.waiting[0].secrets[0].placeholder.clone(),
        name: "Example".to_owned(),
        description: "Read-only".to_owned(),
        key: KEY.as_bytes().to_vec(),
        unsaved: false,
    };
    wire::AnswerApprovalRequest {
        request_id: asked.waiting[0].request_id.clone(),
        answer: Some(answers::Answer::Allowed(wire::Allowed {
            given: vec![given],
        })),
    }
}

pub(crate) async fn allows(net: &Net, device: &str, agent: &AgentRef, asked: &AgentApprovals) {
    let mut there = approvals(net, device, agent).await;
    there.answer_approval(allowed(asked)).await.unwrap();
}

/// No file under `folder` has the key, packed or not, and `asked`, which was
/// asked for with it, is in some.
pub(crate) fn has_no_key(folder: &std::path::Path, asked: &str) {
    let mut files = Vec::new();
    files_under(folder, &mut files);
    let mut found = false;
    for path in files {
        let bytes = match std::fs::read(&path) {
            // A running daemon's temporary files come and go.
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            read => read.unwrap(),
        };
        let bytes = zstd::stream::decode_all(&*bytes).unwrap_or(bytes);
        let has = |what: &str| {
            bytes
                .windows(what.len())
                .any(|part| part == what.as_bytes())
        };
        assert!(!has(KEY), "the key is in {path:?}");
        found |= has(asked);
    }
    assert!(found, "{asked} is nowhere in {folder:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_and_its_subagent_use_a_key_allowed_from_the_phone() {
    let site = Website::new(|request| ok("", &format!("You sent:\n{request}"))).await;
    let steps = vec![
        asks(&site.url("/graphs")),
        text("I asked for it."),
        Step::TurnEnd,
        asks(&site.url("/graphs/cpu")),
        text("The disk is full."),
        Step::TurnEnd,
        text("My helper waits."),
        Step::TurnEnd,
        text("My helper is done."),
        Step::TurnEnd,
    ];
    let lead = AgentDecl::new("lead", "desk")
        .prompt("Why is it slow?")
        .steps(steps);
    let topology = Topology::new()
        .host("desk")
        .host("phone")
        .link("desk", "phone");
    let mut net = Net::start_with(topology.agent(lead), near(&site))
        .await
        .unwrap();

    let lead = net.agent("lead").unwrap();
    let lead = AgentRef {
        host_id: lead.host_id.as_bytes().to_vec(),
        agent_id: lead.id.as_bytes().to_vec(),
    };
    let asked = until_waiting(&net, "phone", &lead, 1).await;
    assert!(site.asked().is_empty());
    allows(&net, "phone", &lead, &asked).await;
    let mut chat = net.observe("phone", "lead", 50).await.unwrap();
    chat.observe_until(
        |events| says(events, "The disk is full."),
        net_harness::PATIENCE,
    )
    .await
    .unwrap();
    assert_eq!(site.lines(), ["GET /graphs", "GET /graphs/cpu"]);
    assert!(site.asked().iter().all(|sent| sent.contains(KEY)));

    // A subagent is over with its turn, but not while it waits.
    let helper = AgentDecl::new("helper", "desk")
        .prompt("Look at the memory.")
        .steps(vec![
            asks(&site.url("/memory")),
            text("I asked for it."),
            Step::TurnEnd,
            text("The memory is fine."),
            Step::TurnEnd,
        ]);
    let helper = net.spawn_child("lead", helper).await.unwrap();
    let helper = AgentRef {
        host_id: helper.host_id,
        agent_id: helper.agent_id,
    };
    let asked = until_waiting(&net, "phone", &helper, 1).await;
    chat.observe_until(
        |events| reports(events, &helper) == [EnvelopeKind::Waits],
        net_harness::PATIENCE,
    )
    .await
    .unwrap();
    allows(&net, "phone", &helper, &asked).await;
    until_settled(&net, "desk", &helper).await;
    chat.observe_until(
        |events| says(events, "The memory is fine."),
        net_harness::PATIENCE,
    )
    .await
    .unwrap();
    chat.observe_until(
        |events| reports(events, &helper) == [EnvelopeKind::Waits, EnvelopeKind::Finished],
        net_harness::PATIENCE,
    )
    .await
    .unwrap();
    assert_eq!(site.lines().len(), 3);
    drop(chat);

    for host in ["desk", "phone"] {
        let runtime = net.runtime(host).unwrap();
        let dump = wire::DumpRequest {
            reason: "a person's".to_owned(),
            ..Default::default()
        };
        runtime.dump(dump).await.unwrap();
    }
    has_no_key(net.root(), "/graphs/cpu");
    net.shutdown().await.unwrap();
}

/// A subagent that waits for its person ends that with their no, with their
/// Stop, or when it is settled. Its parent hears the end of each, no device
/// goes on asking, and an answer that comes after is told so and starts
/// nothing.
#[tokio::test(flavor = "multi_thread")]
async fn a_subagent_that_waits_ends_with_a_no_a_stop_or_its_settling() {
    let mut steps = Vec::new();
    for _ in 0..7 {
        steps.extend([text("Noted."), Step::TurnEnd]);
    }
    let lead = AgentDecl::new("lead", "desk")
        .prompt("Look after them.")
        .steps(steps);
    let topology = Topology::new()
        .host("desk")
        .host("phone")
        .link("desk", "phone");
    let options = NetOptions {
        clock: ClockMode::Wall,
        ..NetOptions::default()
    };
    let mut net = Net::start_with(topology.agent(lead), options)
        .await
        .unwrap();
    let mut chat = net.observe("phone", "lead", 50).await.unwrap();
    for (name, last) in [
        ("refused", EnvelopeKind::Finished),
        ("stopped", EnvelopeKind::Finished),
        ("settled", EnvelopeKind::Failed),
    ] {
        let without = format!("{name}, so I did without.");
        let decl = AgentDecl::new(name, "desk").prompt("Look.").steps(vec![
            asks("https://nowhere.invalid/graphs"),
            text("I asked for it."),
            Step::TurnEnd,
            text(&without),
            Step::TurnEnd,
        ]);
        let child = net.spawn_child("lead", decl).await.unwrap();
        let child = AgentRef {
            host_id: child.host_id,
            agent_id: child.agent_id,
        };
        let asked = until_waiting(&net, "phone", &child, 1).await;
        chat.observe_until(
            |events| reports(events, &child) == [EnvelopeKind::Waits],
            net_harness::PATIENCE,
        )
        .await
        .unwrap();
        let mut there = approvals(&net, "phone", &child).await;
        match name {
            "refused" => {
                let answer = wire::AnswerApprovalRequest {
                    request_id: asked.waiting[0].request_id.clone(),
                    answer: Some(answers::Answer::Refused(wire::Empty {})),
                };
                there.answer_approval(answer).await.unwrap();
            }
            "stopped" => {
                let agent_id = child.agent_id.clone();
                let stop = wire::StopApprovalsRequest { agent_id };
                there.stop_approvals(stop).await.unwrap();
            }
            _ => {
                net.close_agent(name).await.unwrap();
            }
        }
        until_settled(&net, "desk", &child).await;
        until_waiting(&net, "phone", &child, 0).await;
        let late = there.answer_approval(allowed(&asked)).await.unwrap_err();
        assert_eq!(late.code(), tonic::Code::NotFound);
        until_settled(&net, "desk", &child).await;
        chat.observe_until(
            |events| {
                reports(events, &child) == [EnvelopeKind::Waits, last]
                    && (last == EnvelopeKind::Failed || says(events, &without))
            },
            net_harness::PATIENCE,
        )
        .await
        .unwrap();
    }
    drop(chat);
    net.shutdown().await.unwrap();
}

/// A subagent is stopped, as its parent ended, while the request its person
/// allowed is being made. The website's answer comes to nobody, and starts
/// nobody.
#[tokio::test(flavor = "multi_thread")]
async fn an_answer_that_comes_late_does_not_start_a_stopped_subagent() {
    let (lets_go, held) = std::sync::mpsc::channel::<()>();
    let held = std::sync::Mutex::new(held);
    let site = Website::new(move |_| {
        let held = held.lock().unwrap();
        // Until it is let go, or the test is over.
        let _ = tokio::task::block_in_place(|| held.recv_timeout(net_harness::PATIENCE));
        ok("", "All is well.")
    })
    .await;
    let steps = vec![
        text("I look after it."),
        Step::TurnEnd,
        // Told that its helper waits.
        text("Noted."),
        Step::TurnEnd,
        Step::Exit { code: 0 },
    ];
    let lead = AgentDecl::new("lead", "desk")
        .prompt("Look after it.")
        .steps(steps);
    let topology = Topology::new().host("desk");
    let mut net = Net::start_with(topology.agent(lead), near(&site))
        .await
        .unwrap();
    let helper = AgentDecl::new("helper", "desk")
        .prompt("Look at the memory.")
        .steps(vec![
            asks(&site.url("/memory")),
            text("I asked for it."),
            Step::TurnEnd,
        ]);
    let helper = net.spawn_child("lead", helper).await.unwrap();
    let helper = AgentRef {
        host_id: helper.host_id,
        agent_id: helper.agent_id,
    };
    let asked = until_waiting(&net, "desk", &helper, 1).await;
    net.settle("lead").await.unwrap();
    allows(&net, "desk", &helper, &asked).await;
    until("the website to be asked", || async {
        let asked = site.asked().len();
        (asked == 1).then_some(()).ok_or(format!("{asked} times"))
    })
    .await
    .unwrap();
    net.settle("lead").await.unwrap();
    net.send("lead", "That's all.").await.unwrap();
    let runtime = net.runtime("desk").unwrap();
    let id = uuid::Uuid::from_slice(&helper.agent_id).unwrap();
    let lead = net.agent("lead").unwrap().id;
    until("both to be over", || async {
        let lead = runtime.agent(lead).await.unwrap().lifecycle();
        let is = [lead, runtime.agent(id).await.unwrap().lifecycle()];
        (is == [Lifecycle::Exited; 2])
            .then_some(())
            .ok_or(format!("{is:?}"))
    })
    .await
    .unwrap();
    let incarnation = runtime.agent(id).await.unwrap().incarnation;
    lets_go.send(()).unwrap();
    // Long enough for a start that would be a mistake to show.
    let window = std::time::Duration::from_secs(2);
    net_harness::holds_for("the helper to stay stopped", window, || async {
        let row = runtime.agent(id).await.unwrap();
        (row.lifecycle(), row.incarnation) == (Lifecycle::Exited, incarnation)
    })
    .await
    .unwrap();
    drop(runtime);
    net.shutdown().await.unwrap();
}

/// The daemon is away for longer than its agents wait for it. One with nothing
/// to do but wait for its person leaves, and so does a subagent, whose parent
/// goes on waiting for it. The answer, given once the daemon is back, starts
/// each where it was.
#[tokio::test(flavor = "multi_thread")]
async fn an_answer_reaches_an_agent_that_left_while_its_daemon_was_away() {
    let site = Website::new(|_| ok("", "All is well.")).await;
    let lead = AgentDecl::new("lead", "desk")
        .prompt("Is it well?")
        .steps(vec![
            asks(&site.url("/graphs")),
            text("I asked for it."),
            Step::TurnEnd,
            text("My helper waits."),
            Step::TurnEnd,
        ]);
    let desk = HostDecl {
        name: "desk".to_owned(),
        agent_grace_secs: Some(1),
        ..HostDecl::default()
    };
    let topology = Topology::new()
        .host_decl(desk)
        .host("phone")
        .link("desk", "phone");
    let mut net = Net::start_with(topology.agent(lead), near(&site))
        .await
        .unwrap();
    let helper = AgentDecl::new("helper", "desk")
        .prompt("Look at the memory.")
        .steps(vec![
            asks(&site.url("/memory")),
            text("I asked for it."),
            Step::TurnEnd,
        ]);
    let helper = net.spawn_child("lead", helper).await.unwrap();
    let helper = AgentRef {
        host_id: helper.host_id,
        agent_id: helper.agent_id,
    };
    let lead = net.agent("lead").unwrap();
    let lead = AgentRef {
        host_id: lead.host_id.as_bytes().to_vec(),
        agent_id: lead.id.as_bytes().to_vec(),
    };
    let mut chat = net.observe("phone", "lead", 50).await.unwrap();
    chat.observe_until(
        |events| {
            says(events, "My helper waits.") && reports(events, &helper) == [EnvelopeKind::Waits]
        },
        net_harness::PATIENCE,
    )
    .await
    .unwrap();
    net.settle("lead").await.unwrap();
    let processes = ["lead", "helper"].map(|name| net.agent_process(name).unwrap());

    net.stop_daemon("desk").await.unwrap();
    until("both to leave", || async {
        let left = processes.iter().filter(|process| process.alive()).count();
        (left == 0).then_some(()).ok_or(format!("{left} run"))
    })
    .await
    .unwrap();
    net.restart_daemon("desk").await.unwrap();

    let says_well = vec![
        text("It is well."),
        Step::TurnEnd,
        text("My helper is done."),
        Step::TurnEnd,
    ];
    let says_fine = vec![text("The memory is fine."), Step::TurnEnd];
    for (name, agent, steps, words) in [
        ("lead", &lead, says_well, "It is well."),
        ("helper", &helper, says_fine, "My helper is done."),
    ] {
        let asked = until_waiting(&net, "phone", agent, 1).await;
        let script = Script {
            steps,
            ..Script::default()
        };
        net.next_start(name, script).unwrap();
        until("the answer to be taken", || async {
            let mut there = approvals(&net, "phone", agent).await;
            let answered = there.answer_approval(allowed(&asked)).await;
            // The phone may have yet to find its way back.
            answered.map(drop).map_err(|status| status.to_string())
        })
        .await
        .unwrap();
        chat.observe_until(|events| says(events, words), net_harness::PATIENCE)
            .await
            .unwrap();
    }
    assert_eq!(site.lines(), ["GET /graphs", "GET /memory"]);
    until_settled(&net, "desk", &helper).await;
    let kinds = [EnvelopeKind::Waits, EnvelopeKind::Finished];
    chat.observe_until(
        |events| reports(events, &helper) == kinds,
        net_harness::PATIENCE,
    )
    .await
    .unwrap();
    drop(chat);
    has_no_key(net.root(), "/graphs");
    net.shutdown().await.unwrap();
}

/// The daemon is killed while a command waits for its person, while it runs,
/// and once its agent has heard of it. The command runs once, and is told of
/// once.
#[cfg(unix)] // Unix only by nature: lines for sh
#[tokio::test(flavor = "multi_thread")]
async fn a_command_runs_once_and_is_told_of_once_however_often_its_daemon_dies() {
    let site = Website::new(|_| ok("", "unused")).await;
    let runs =
        "echo \"$$\" >> ../ran; until test -e ../go; do sleep 0.1; done; echo \"has $TOKEN\"";
    let steps = vec![
        asks_to_run(runs),
        text("I asked for it."),
        Step::TurnEnd,
        text("The fix is there."),
        Step::TurnEnd,
        text("I was told again."),
        Step::TurnEnd,
    ];
    let work = tempfile::tempdir().unwrap();
    let folder = work.path().join("shop");
    std::fs::create_dir(&folder).unwrap();
    let lead = AgentDecl::new("lead", "desk")
        .cwd(folder.to_str().unwrap())
        .prompt("Put the fix there.")
        .steps(steps);
    let topology = Topology::new()
        .host("desk")
        .host("phone")
        .link("desk", "phone");
    let mut net = Net::start_with(topology.agent(lead), near(&site))
        .await
        .unwrap();
    let lead = net.agent("lead").unwrap();
    let lead = AgentRef {
        host_id: lead.host_id.as_bytes().to_vec(),
        agent_id: lead.id.as_bytes().to_vec(),
    };
    until_waiting(&net, "phone", &lead, 1).await;
    net.settle("lead").await.unwrap();

    net.kill_daemon("desk").await.unwrap();
    net.restart_daemon("desk").await.unwrap();
    let asked = until_waiting(&net, "phone", &lead, 1).await;
    until("the answer to be taken", || async {
        let mut there = approvals(&net, "phone", &lead).await;
        // The phone may have yet to find its way back.
        let answered = there.answer_approval(allowed(&asked)).await;
        answered.map(drop).map_err(|status| status.to_string())
    })
    .await
    .unwrap();
    let ran = || std::fs::read_to_string(work.path().join("ran")).unwrap_or_default();
    until("the command to run", || async {
        ran().ends_with('\n').then_some(()).ok_or("it doesn't")
    })
    .await
    .unwrap();

    net.kill_daemon("desk").await.unwrap();
    std::fs::write(work.path().join("go"), "").unwrap();
    let pid = ran().trim().parse().unwrap();
    until("the command to end", || async {
        let process = os::process::ProcessRef::open(pid);
        let runs = process.is_ok_and(|process| process.alive());
        (!runs).then_some(()).ok_or("it runs")
    })
    .await
    .unwrap();
    net.restart_daemon("desk").await.unwrap();
    let hears = async |net: &Net| {
        let mut chat = net.observe("desk", "lead", 50).await.unwrap();
        let heard = |events: &[SessionEvent]| says(events, "The fix is there.");
        chat.observe_until(heard, net_harness::PATIENCE)
            .await
            .unwrap();
        chat
    };
    drop(hears(&net).await);
    net.settle("lead").await.unwrap();

    net.kill_daemon("desk").await.unwrap();
    net.restart_daemon("desk").await.unwrap();
    let mut chat = hears(&net).await;
    let window = std::time::Duration::from_secs(2);
    let again = chat.observe_until(|events| says(events, "I was told again."), window);
    assert!(again.await.is_err(), "it was told twice");
    assert_eq!(ran().lines().count(), 1);
    drop(chat);
    until_waiting(&net, "desk", &lead, 0).await;
    has_no_key(net.root(), "To put the fix on the server");
    net.shutdown().await.unwrap();
}

/// A sandbox goes to sleep on a request that waits, and wakes with the
/// answer, from whichever device it comes.
#[cfg(unix)] // out of scope on Windows: holding sandboxes
#[tokio::test(flavor = "multi_thread")]
async fn a_sandbox_sleeps_while_its_person_is_asked_and_wakes_with_the_answer() {
    use sandbox_core::provider::Power;

    use crate::spec_sandboxes::{World, quick};
    use crate::support::ground::Ground;

    // Nothing is there, which its agent is told as it is told anything.
    let nowhere = "https://nowhere.invalid/graphs";
    let steps = vec![
        asks(nowhere),
        text("I asked for it."),
        Step::TurnEnd,
        asks(nowhere),
        text("It isn't there."),
        Step::TurnEnd,
    ];
    let world = World::with(&["desk", "laptop"], quick(), steps, &[]).await;
    world.start("desk").await;
    let asked = until_waiting(&world.net, "laptop", &world.chat(), 1).await;
    world.until_power(Power::Asleep).await;
    allows(&world.net, "laptop", &world.chat(), &asked).await;
    world.until_says("laptop", "It isn't there.").await;
    until_waiting(&world.net, "laptop", &world.chat(), 0).await;
    world.until_power(Power::Asleep).await;
    has_no_key(world.net.root(), nowhere);
    if let Ground::Pretend(folders) = &world.ground {
        has_no_key(&folders.folder(&world.machines().await[0].id), nowhere);
    }
    world.end().await;
}

/// A sandbox is put to sleep while a command runs that won't be asked to end.
/// It is ended all the same, and its agent hears so, before the machine and
/// what its provider keeps of it go to sleep without the key.
#[cfg(unix)] // out of scope on Windows: holding sandboxes
#[tokio::test(flavor = "multi_thread")]
async fn a_sandbox_goes_to_sleep_without_a_command_that_will_not_end() {
    use sandbox_core::provider::Power;

    use crate::spec_sandboxes::{World, quick};
    use crate::support::ground::Ground;

    let steps = vec![
        asks_to_run("trap '' TERM; echo \"begun with $TOKEN\"; while :; do sleep 0.2; done"),
        text("I asked for it."),
        Step::TurnEnd,
        text("It was cut short."),
        Step::TurnEnd,
    ];
    let world = World::with(&["desk", "laptop"], quick(), steps, &[]).await;
    world.start("desk").await;
    let asked = until_waiting(&world.net, "laptop", &world.chat(), 1).await;
    allows(&world.net, "laptop", &world.chat(), &asked).await;
    until("the command to run", || async {
        let id = world.chat().agent_id;
        let runtime = world.net.runtime("laptop").unwrap();
        let row = runtime.read_store(move |store| store.agent_by_id(&id).unwrap());
        let row = row.await.unwrap().ok_or("no row")?;
        let jobs = row.status.background_jobs;
        (jobs == 1).then_some(()).ok_or("no job")
    })
    .await
    .unwrap();
    world.sleep_now("desk").await;
    world.until_says("laptop", "It was cut short.").await;
    world.until_power(Power::Asleep).await;
    let why = "To put the fix on the server";
    has_no_key(world.net.root(), why);
    if let Ground::Pretend(folders) = &world.ground {
        has_no_key(&folders.folder(&world.machines().await[0].id), why);
    }
    world.end().await;
}
