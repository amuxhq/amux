//! An agent's own process asks for a web request that takes a key, its
//! person allows it from another device, and it goes on with the answer. The
//! key is in nothing that either device, the agent or its provider keeps.

use std::sync::Arc;

use net_harness::{AgentDecl, ClockMode, Net, NetOptions, Topology, until};
use node::harness::{Website, ok};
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
async fn until_waiting(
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

async fn allows(net: &Net, device: &str, agent: &AgentRef, asked: &AgentApprovals) {
    let given = wire::GivenSecret {
        placeholder: "key".to_owned(),
        name: "Example".to_owned(),
        description: "Read-only".to_owned(),
        key: KEY.as_bytes().to_vec(),
    };
    let answer = wire::AnswerApprovalRequest {
        request_id: asked.waiting[0].request_id.clone(),
        answer: Some(answers::Answer::Allowed(wire::Allowed {
            given: vec![given],
        })),
    };
    let mut there = approvals(net, device, agent).await;
    there.answer_approval(answer).await.unwrap();
}

/// No file under `folder` has the key, packed or not, and `asked`, which was
/// asked for with it, is in some.
pub(crate) fn has_no_key(folder: &std::path::Path, asked: &str) {
    let mut files = Vec::new();
    files_under(folder, &mut files);
    let mut found = false;
    for path in files {
        let bytes = std::fs::read(&path).unwrap();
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
    let client = site.client();
    let options = NetOptions {
        clock: ClockMode::Wall,
        launch: Some(Arc::new(move |_, launch| launch.websites = client.clone())),
        ..NetOptions::default()
    };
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
    let mut net = Net::start_with(topology.agent(lead), options)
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

    // A subagent finishes with its turn, but not while it waits.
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
    let asked = until_waiting(&net, "phone", &helper, 1).await;
    let runtime = net.runtime("desk").unwrap();
    let id = uuid::Uuid::from_slice(&helper.agent_id).unwrap();
    let is = |lifecycle: Lifecycle, filing: Filing| {
        let runtime = runtime.clone();
        async move {
            let row = runtime.agent(id).await.unwrap();
            let is = (row.lifecycle(), row.filing());
            (is == (lifecycle, filing))
                .then_some(())
                .ok_or(format!("{is:?}"))
        }
    };
    let exited = || is(Lifecycle::Exited, Filing::Open);
    until("the helper's turn to be over", exited).await.unwrap();
    let goes_on = Script {
        steps: vec![text("The memory is fine."), Step::TurnEnd],
        ..Script::default()
    };
    net.next_start("helper", goes_on).unwrap();
    allows(&net, "phone", &helper, &asked).await;
    let settled = || is(Lifecycle::Exited, Filing::Closed);
    until("the helper to be done", settled).await.unwrap();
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
    drop(runtime);
    net.shutdown().await.unwrap();
}

/// A subagent that waits for its person ends that with their no, with their
/// Stop, or when it is settled. Its parent hears the end of each, and no
/// device goes on asking.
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
    let runtime = net.runtime("desk").unwrap();
    let mut chat = net.observe("phone", "lead", 50).await.unwrap();
    for (name, last) in [
        ("refused", EnvelopeKind::Finished),
        ("stopped", EnvelopeKind::Finished),
        ("settled", EnvelopeKind::Failed),
    ] {
        let decl = AgentDecl::new(name, "desk").prompt("Look.").steps(vec![
            asks("https://nowhere.invalid/graphs"),
            text("I asked for it."),
            Step::TurnEnd,
        ]);
        let child = net.spawn_child("lead", decl).await.unwrap();
        let id = uuid::Uuid::from_slice(&child.agent_id).unwrap();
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
        let is = |filing: Filing| {
            let runtime = runtime.clone();
            async move {
                let row = runtime.agent(id).await.unwrap();
                let is = (row.lifecycle(), row.filing());
                (is == (Lifecycle::Exited, filing))
                    .then_some(())
                    .ok_or(format!("{is:?}"))
            }
        };
        until("its turn to be over", || is(Filing::Open))
            .await
            .unwrap();
        let without = format!("{name}, so I did without.");
        let goes_on = Script {
            steps: vec![text(&without), Step::TurnEnd],
            ..Script::default()
        };
        let mut there = approvals(&net, "phone", &child).await;
        match name {
            "refused" => {
                net.next_start(name, goes_on).unwrap();
                let answer = wire::AnswerApprovalRequest {
                    request_id: asked.waiting[0].request_id.clone(),
                    answer: Some(answers::Answer::Refused(wire::Empty {})),
                };
                there.answer_approval(answer).await.unwrap();
            }
            "stopped" => {
                net.next_start(name, goes_on).unwrap();
                let agent_id = child.agent_id.clone();
                let stop = wire::StopApprovalsRequest { agent_id };
                there.stop_approvals(stop).await.unwrap();
            }
            _ => {
                net.close_agent(name).await.unwrap();
            }
        }
        until("it to be settled", || is(Filing::Closed))
            .await
            .unwrap();
        until_waiting(&net, "phone", &child, 0).await;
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
    drop((chat, runtime));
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
