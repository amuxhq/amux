//! Families across hosts: an agent on one host spawns a child on another,
//! naming it as a person does; the name is resolved to the host's id, the
//! create is addressed to that id and the parent's host carries it there,
//! and every host's fleet groups the family from the replica rows it holds.
//! Stop and send are checked against the parent edge wherever the child
//! lives. Each host enforces the family rule for its own agents from the
//! parent's row as it holds it: a parent that exited stops its children, a
//! parent gone from its host's caught-up listing deletes them, and a parent
//! merely out of reach does neither. The deliveries outbox carries a
//! child's finished and failed messages over the peer link, exactly once,
//! to the incarnation that was waiting for them.

use std::sync::Arc;

use client::RpcError;
use net_harness::{AgentDecl, Net, PATIENCE, Topology, observe, until};
use prost::Message as _;
use provider_fakes::script::{Ask, Question, Script, Step};
use store::AgentRow;
use ui_state::{Attention, FleetMsg, FleetState};
use uuid::Uuid;
use wire::{AgentRef, ClaudeInput, ErrorCode, InventoryEvent, Lifecycle, Phase, claude_input};

fn text(text: &str) -> Step {
    Step::Text {
        chunks: vec![text.to_owned()],
    }
}

fn says(label: &str) -> Vec<Step> {
    vec![text(label), Step::TurnEnd]
}

/// The lead: one turn that plans, then idle, taking what its children
/// send it as turns of their own.
fn lead() -> AgentDecl {
    AgentDecl::new("lead", "desk")
        .prompt("Plan the release survey.")
        .steps(says("I will have a helper on the server run the suite."))
}

fn child(name: &str, host: &str, steps: Vec<Step>) -> AgentDecl {
    AgentDecl::new(name, host)
        .prompt("Run the test suite and report.")
        .steps(steps)
}

/// A turn that waits on gate `name` in the net's gate directory.
fn waits(name: &str) -> Step {
    Step::WaitFor { path: name.into() }
}

fn question() -> Step {
    Step::Ask(Ask::Question {
        questions: vec![Question {
            question: "Which suite should I run?".into(),
            header: "Suite".into(),
            options: vec!["unit".into(), "full".into()],
            multi_select: false,
            other: false,
            secret: false,
        }],
    })
}

/// A message's 16-byte id, readable as `label` in what a host keeps.
fn message_id(label: &str) -> Vec<u8> {
    assert!(label.len() <= 16, "{label:?} is longer than an id");
    let mut id = label.as_bytes().to_vec();
    id.resize(16, b'.');
    id
}

/// `from`'s message `text` to `to` under the id `label` names, as its tool
/// server sends it: addressed to the recipient's host, which takes the
/// sender from the caller.
async fn send_as(
    net: &Net,
    from: &str,
    label: &str,
    to: &AgentRef,
    text: &str,
) -> Result<(), RpcError> {
    net.tools(from)
        .await
        .unwrap()
        .agent(to)
        .send_message(message_id(label), words(text))
        .await
}

fn words(text: &str) -> wire::MessageBody {
    wire::MessageBody {
        text: text.into(),
        attachments: Vec::new(),
    }
}

fn interrupt() -> wire::Input {
    wire::Input::new(
        Uuid::new_v4().as_bytes().to_vec(),
        ClaudeInput {
            of: Some(claude_input::Of::Interrupt(wire::Interrupt {})),
        },
    )
}

/// `agent`'s row as `host` holds it: its own row there, or a replica.
async fn row(net: &Net, host: &str, agent: &str) -> Option<AgentRow> {
    let key = net.agent(agent).unwrap().key();
    net.runtime(host)
        .unwrap()
        .read_store(move |store| store.agent(&key).unwrap())
        .await
        .unwrap()
}

/// What `agent`'s own host holds for it that came in as an input other
/// than its first prompt: the agent messages it accepted.
async fn received(net: &Net, agent: &str) -> Vec<wire::Item> {
    items(net, agent)
        .await
        .into_iter()
        .filter(|item| !item.input_id.is_empty() && item.input_id != b"testnet-first")
        .collect()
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

async fn with_input(net: &Net, agent: &str, input_id: &[u8]) -> usize {
    received(net, agent)
        .await
        .iter()
        .filter(|item| item.input_id == input_id)
        .count()
}

/// How many lines `agent`'s provider has read that carry `text`, once
/// everything its process had accepted when this was called has reached
/// the provider: its host has ingested the journal as far as it went then,
/// the agent is idle with nothing queued, and a turn has ended since the
/// newest accepted agent message carrying `text`. A prompt is queued until
/// it is delivered, but an agent message is not: the host hands it to the
/// provider as it accepts it (or as the provider starts, the row reading
/// starting until then), and the row reads idle with nothing queued
/// until the provider takes it and runs the turn it starts. Every kind
/// writes a `turn:` item when a turn ends, and a delivered message is read
/// before the turn it starts or folds into can end, so a duplicate
/// accepted by then is counted.
async fn taken(net: &Net, agent: &str, text: &str) -> usize {
    let end = net.journal_end(agent).unwrap();
    until(
        &format!("{agent} idle past {end}, its messages taken"),
        || async move {
            let Some(row) = row(net, &net.agent(agent).unwrap().host, agent).await else {
                return Err("no row".to_owned());
            };
            let Some(snapshot) = row.snapshot.as_ref() else {
                return Err("no snapshot yet".to_owned());
            };
            let queued = snapshot.queue.len();
            let settled = row.ingest_cursor >= end && row.phase() == Phase::Idle && queued == 0;
            if !settled {
                return Err(format!(
                    "cursor {} of {end}, phase {}, {queued} queued",
                    row.ingest_cursor,
                    row.phase().as_str_name()
                ));
            }
            let items = items(net, agent).await;
            let Some(message) = items
                .iter()
                .filter(|item| !item.input_id.is_empty() && item.input_id != b"testnet-first")
                .filter(|item| item.text.contains(text))
                .map(|item| item.order)
                .max()
            else {
                return Ok(());
            };
            ended_turns(net, agent)
                .await
                .iter()
                .any(|turn| turn.last_order >= message)
                .then_some(())
                .ok_or_else(|| format!("no turn ended after the message at order {message}"))
        },
    )
    .await
    .unwrap();
    net.provider_input(agent)
        .unwrap()
        .iter()
        .filter(|line| line.contains(text))
        .count()
}

async fn outbox(net: &Net, host: &str) -> usize {
    net.runtime(host)
        .unwrap()
        .read_store(|store| store.deliveries().unwrap().len())
        .await
        .unwrap()
}

async fn lifecycle(net: &Net, host: &str, agent: &str) -> Option<Lifecycle> {
    row(net, host, agent)
        .await
        .and_then(|row| Lifecycle::try_from(row.lifecycle).ok())
}

/// The key of the ask a Claude `agent` holds open, from the
/// snapshot its own host holds.
async fn open_ask(net: &Net, agent: &str) -> String {
    let at = net.agent(agent).unwrap().clone();
    let key = at.key();
    let cut = net
        .runtime(&at.host)
        .unwrap()
        .read_store(move |store| store.cut(&key, 0, 0).unwrap())
        .await
        .unwrap();
    let snapshot = cut.snapshot.expect("a snapshot");
    let body = wire::ClaudeSnapshot::decode(snapshot.body.as_slice()).unwrap();
    body.asks.first().expect("an open ask").key.clone()
}

fn fleet(events: &[InventoryEvent]) -> FleetState {
    let mut fleet = FleetState::new();
    for event in events {
        fleet.update(FleetMsg::Event(Box::new(event.clone())));
    }
    fleet
}

fn short(net: &Net, host_id: &[u8]) -> String {
    net.host_names()
        .into_iter()
        .find(|name| net.host(name).unwrap().host_id.as_bytes() == host_id)
        .unwrap_or_else(|| observe::short(host_id))
}

/// What the host that answered said, when it refused.
fn refusal(error: RpcError) -> wire::Error {
    match error {
        RpcError::Refused(error) => error,
        lost => panic!("no answer: {lost}"),
    }
}

fn three_hosts() -> Topology {
    Topology::new()
        .host("desk")
        .host("server")
        .host("phone")
        .link("desk", "server")
        .link("desk", "phone")
        .link("server", "phone")
}

/// A spawn names its host as the person does: the name resolved among
/// this host and the trusted ones, exactly and then ignoring case. No match
/// is NOT_FOUND naming the hosts there are; two are ambiguous, with both as
/// candidates. The create is addressed to the host found, which takes the
/// calling agent as parent and needs a directory there; with none it is
/// refused in words naming that host. The parent's host and a third host
/// list the child under its own host in the parent's family.
#[tokio::test(flavor = "multi_thread")]
async fn a_spawn_by_host_name_resolves_among_trusted_hosts_and_is_carried_there() {
    let mut net = Net::start(
        Topology::new()
            .host("desk")
            .host("box")
            .host("BOX")
            .link("desk", "box")
            .link("desk", "BOX")
            .link("box", "BOX")
            .agent(lead()),
    )
    .await
    .unwrap();
    let tools = net.tools("lead").await.unwrap();
    let request = || wire::CreateAgentRequest {
        provider: wire::agents::CLAUDE.into(),
        ..wire::CreateAgentRequest::default()
    };
    let resolved = |name: &str| {
        let name = name.to_owned();
        let tools = tools.clone();
        async move { tools.inventory().resolve_host(&name).await }
    };

    // An attachment arm this host's build does not know decodes as no arm.
    let desk = resolved("desk").await.unwrap();
    let unreadable = tools
        .host(desk.host_id())
        .agents()
        .create(wire::CreateAgentRequest {
            initial_prompt: Some(wire::PromptSubmission {
                input_id: b"first".to_vec(),
                prompt: Some(wire::PromptInput {
                    text: "see this".into(),
                    attachments: vec![wire::Attachment {
                        of: None,
                        ..Default::default()
                    }],
                    experimental: Default::default(),
                }),
                ..Default::default()
            }),
            ..request()
        })
        .await
        .unwrap_err();
    assert_eq!(unreadable.code(), Some(ErrorCode::FailedPrecondition));
    assert_eq!(
        refusal(unreadable).message,
        "one of its attachments is of a kind this device can't read; the device needs updating"
    );

    let error = refusal(resolved("attic").await.unwrap_err());
    assert_eq!(error.code(), ErrorCode::NotFound);
    for name in ["desk", "box", "BOX"] {
        assert!(error.message.contains(name), "{}", error.message);
    }
    println!("spawn on \"attic\": NOT_FOUND ({})", error.message);

    let error = refusal(resolved("Box").await.unwrap_err());
    assert_eq!(error.code(), ErrorCode::FailedPrecondition);
    let ids = ["box", "BOX"].map(|host| net.host(host).unwrap().host_id.simple().to_string());
    let (said, named) = error.message.split_once("; name one by its id: ").unwrap();
    assert_eq!(said, "2 trusted hosts answer to Box");
    for id in &ids {
        let start = named.split(", ").find(|start| id.starts_with(start));
        let host = resolved(start.unwrap()).await.unwrap();
        assert_eq!(
            uuid::Uuid::from_slice(host.host_id())
                .unwrap()
                .simple()
                .to_string(),
            *id
        );
    }
    println!("spawn on \"Box\": FAILED_PRECONDITION ({})", error.message);

    let spawned = net
        .spawn_child("lead", child("helper", "box", says("Suite green.")))
        .await
        .unwrap();
    let box_id = net.host("box").unwrap().host_id;
    assert_eq!(spawned.host_id, box_id.as_bytes());
    let parent = net.agent("lead").unwrap().parent();
    assert_eq!(
        spawned.parent.as_ref(),
        Some(&parent),
        "parent is host and id"
    );
    let own = row(&net, "box", "helper")
        .await
        .expect("the child lives on box");
    assert_eq!(
        std::path::Path::new(&own.folder).canonicalize().unwrap(),
        net.host("box").unwrap().work.canonicalize().unwrap(),
        "a directory on the child's host"
    );
    println!(
        "spawn on \"box\": carried; helper lives on box with parent lead@desk in {}",
        own.folder
    );

    // The fleet groups the family from replica rows of both hosts, on the
    // parent's host and on a host that is neither.
    let helper = net.agent("helper").unwrap().id;
    let lead_id = net.agent("lead").unwrap().id;
    for host in ["desk", "BOX"] {
        let mut inventory = net.observe_inventory(host).await.unwrap();
        let events = inventory
            .observe_until(
                |events| {
                    let fleet = fleet(events);
                    fleet
                        .find(helper.as_bytes())
                        .is_some_and(|child| fleet.parent(&ui_state::agent_key(child)).is_some())
                },
                PATIENCE,
            )
            .await
            .unwrap();
        let fleet = fleet(events);
        let lead = fleet.find(lead_id.as_bytes()).unwrap();
        let family: Vec<String> = fleet
            .family(&ui_state::agent_key(lead))
            .iter()
            .map(|agent| format!("{}@{}", agent.name.clone(), short(&net, &agent.host_id)))
            .collect();
        assert_eq!(family, ["lead@desk", "helper@box"]);
        println!("{host}'s fleet: family {family:?}");
    }

    // The spawn names no directory on box: refused, naming box and asking
    // for a folder there, and nothing starts.
    let at_box = resolved("box").await.unwrap();
    let error = refusal(
        tools
            .host(at_box.host_id())
            .agents()
            .create(request())
            .await
            .unwrap_err(),
    );
    assert_eq!(error.code(), ErrorCode::InvalidArgument);
    assert!(
        error.message.contains("box") && error.message.contains("folder"),
        "{}",
        error.message
    );
    println!(
        "spawn on \"box\" naming no directory: refused ({})",
        error.message
    );

    // Naming the parent's own host, by any of its names, is a spawn here:
    // with no directory the child starts where its parent works.
    let lead_cwd = row(&net, "desk", "lead").await.unwrap().folder;
    let local = net
        .spawn_child(
            "lead",
            child("neighbour", "desk", says("Here too.")).cwd(""),
        )
        .await
        .unwrap();
    assert_eq!(local.host_id, net.host("desk").unwrap().host_id.as_bytes());
    assert_eq!(local.folder, lead_cwd);
    let named = resolved("DESK").await.unwrap();
    assert_eq!(
        named.host_id(),
        net.host("desk").unwrap().host_id.as_bytes()
    );
    let made = tools
        .host(named.host_id())
        .agents()
        .create(request())
        .await
        .unwrap();
    assert_eq!(made.host_id, net.host("desk").unwrap().host_id.as_bytes());
    assert_eq!(made.folder, lead_cwd);
    println!("spawn on \"desk\" or \"DESK\" naming no directory: the child starts in {lead_cwd}");

    net.shutdown().await.unwrap();
}

/// Stop is an interrupt only a parent may send its own child, and a send
/// to a settled child resumes it only from its parent; both hold with the
/// child on another host, checked where the caller is known and carried
/// out where the child lives.
#[tokio::test(flavor = "multi_thread")]
async fn stop_and_send_are_lineage_checked_across_hosts() {
    let mut net = Net::start(
        three_hosts()
            .agent(lead())
            .agent(AgentDecl::new("other", "desk").steps(says("idle"))),
    )
    .await
    .unwrap();
    net.spawn_child(
        "lead",
        child("helper", "server", vec![waits("never"), Step::TurnEnd]),
    )
    .await
    .unwrap();
    let helper = net.agent("helper").unwrap().clone();
    // Stop cancels a running turn. Until Claude takes input the creation
    // prompt only waits in the queue, and an interrupt then cancels
    // nothing; the prompt's turn would run and wait on its gate forever.
    until("desk to see helper's turn running", || {
        let net = &net;
        async move {
            let phase = row(net, "desk", "helper")
                .await
                .map(|row| row.phase() as i32);
            (phase == Some(Phase::Working as i32))
                .then_some(())
                .ok_or_else(|| format!("phase {phase:?}"))
        }
    })
    .await
    .unwrap();

    let stop = |caller: &'static str| {
        let net = &net;
        let helper = &helper;
        async move {
            net.tools(caller)
                .await
                .unwrap()
                .agent(helper)
                .send_input(interrupt())
                .await
        }
    };
    let refused = stop("other").await.unwrap_err();
    assert_eq!(refused.code(), Some(ErrorCode::PermissionDenied));
    println!("other stops helper: PERMISSION_DENIED (not its child)");
    let verdict = stop("lead").await.unwrap();
    assert!(
        matches!(verdict.of, Some(wire::send_input_response::Of::Accepted(_))),
        "{verdict:?}"
    );
    println!("lead stops helper: accepted on server");
    until("the interrupted one-shot child to exit", || {
        let net = &net;
        async move {
            let lifecycle = lifecycle(net, "server", "helper").await;
            (lifecycle == Some(Lifecycle::Exited))
                .then_some(())
                .ok_or_else(|| format!("lifecycle {lifecycle:?}"))
        }
    })
    .await
    .unwrap();

    let to = helper.parent();
    let refused = refusal(
        send_as(&net, "other", "from-other", &to, "Still there?")
            .await
            .unwrap_err(),
    );
    assert_eq!(refused.code(), ErrorCode::FailedPrecondition);
    // The one-shot child finished its turn, so it settled itself: an agent
    // that is not its parent no longer wakes it.
    assert!(
        refused.message.contains("is settled"),
        "{}",
        refused.message
    );
    println!("other sends to settled helper: {}", refused.message);

    net.next_start(
        "helper",
        Script {
            steps: says("Picked it back up."),
            ..Script::default()
        },
    )
    .unwrap();
    send_as(&net, "lead", "from-lead", &to, "Run it again.")
        .await
        .expect("the parent's send resumes its child");
    let resumed = row(&net, "server", "helper").await.unwrap();
    assert_eq!(resumed.incarnation, 2);
    // The send is accepted before the resumed incarnation's journal holds
    // the message's row; wait for the row rather than read it at once.
    until("the parent's message in the resumed child", || {
        let net = &net;
        async move {
            match with_input(net, "helper", &message_id("from-lead")).await {
                1 => Ok(()),
                held => Err(format!("{held} rows carry it")),
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(
        with_input(&net, "helper", &message_id("from-other")).await,
        0
    );
    println!("lead sends to exited helper: resumed as incarnation 2 with the message");
    net.shutdown().await.unwrap();
}

/// Unpairing the parent's host leaves its far child running: a host that
/// is no longer paired says nothing of the parent. The report the child
/// owes the parent can never be delivered, so its host drops it.
#[tokio::test(flavor = "multi_thread")]
async fn unpairing_the_parents_host_leaves_the_child_and_drops_its_owed_report() {
    let mut net = Net::start(
        Topology::new()
            .host("desk")
            .host("laptop")
            .link("desk", "laptop")
            .agent(lead()),
    )
    .await
    .unwrap();
    net.spawn_child(
        "lead",
        child(
            "scout",
            "laptop",
            vec![waits("finish"), text("Survey done."), Step::TurnEnd],
        ),
    )
    .await
    .unwrap();
    until_live(&net, "laptop", "scout").await;
    net.sever_link("desk", "laptop").unwrap();
    net.wait_link("desk", "laptop", false).await.unwrap();
    net.open_gate("finish").unwrap();
    until("scout's finished report to wait on laptop", || {
        let net = &net;
        async move {
            let rows = outbox(net, "laptop").await;
            (rows == 1)
                .then_some(())
                .ok_or_else(|| format!("{rows} outbox rows"))
        }
    })
    .await
    .unwrap();
    println!("desk away: scout finished, its report waits on laptop");

    net.remove_link("desk", "laptop").await.unwrap();
    until("laptop to drop the report owed to desk", || {
        let net = &net;
        async move {
            let rows = outbox(net, "laptop").await;
            (rows == 0)
                .then_some(())
                .ok_or_else(|| format!("{rows} outbox rows"))
        }
    })
    .await
    .unwrap();
    assert!(
        row(&net, "laptop", "scout").await.is_some(),
        "laptop deleted scout when it unpaired from desk"
    );
    assert!(received(&net, "lead").await.is_empty());
    println!("unpaired: the report is dropped and scout is kept");
    net.shutdown().await.unwrap();
}

/// The same message sent twice at once, across hosts, reaches its
/// recipient once: the recipient's lane takes one at a time and the second
/// finds the first's item.
#[tokio::test(flavor = "multi_thread")]
async fn concurrent_duplicate_sends_across_hosts_yield_one_item() {
    let net = Net::start(
        three_hosts()
            .agent(lead())
            .agent(AgentDecl::new("reviewer", "server").steps(says("Reviewing."))),
    )
    .await
    .unwrap();
    until("desk to hold reviewer's replica", || {
        let net = &net;
        async move {
            row(net, "desk", "reviewer")
                .await
                .map(|_| ())
                .ok_or("no row")
        }
    })
    .await
    .unwrap();
    let to = net.agent("reviewer").unwrap().parent();
    let reviewer = net.tools("lead").await.unwrap().agent(&to);
    let (first, second) = tokio::join!(
        reviewer.send_message(message_id("twice"), words("Please review the survey.")),
        reviewer.send_message(message_id("twice"), words("Please review the survey.")),
    );
    first.expect("the first send");
    second.expect("the duplicate is answered as sent");
    // Accepted is not yet drawn: a reviewer still starting draws the
    // message once its provider is up to take it.
    assert_eq!(
        taken(&net, "reviewer", "Please review the survey.").await,
        1,
        "reviewer's provider was sent the message once"
    );
    assert_eq!(with_input(&net, "reviewer", &message_id("twice")).await, 1);
    println!("two concurrent sends of one envelope to reviewer on server: one item, one turn");
    net.shutdown().await.unwrap();
}

/// The accepted story, end to end: lead on desk spawns helper on server
/// by name; helper's question is flagged on the family from the phone and
/// answered in helper's own chat; helper's one finished message reaches
/// lead once although the link drops while desk is taking it; lead's send
/// resumes the exited helper; deleting lead removes helper from server.
#[tokio::test(flavor = "multi_thread")]
async fn cross_host_family_journey() {
    let mut net = Net::start(three_hosts().agent(lead())).await.unwrap();
    let mut story = Vec::new();
    let mut say = |line: String| {
        println!("{line}");
        story.push(line);
    };

    // Spawn by name.
    let spawned = net
        .spawn_child(
            "lead",
            child(
                "helper",
                "server",
                vec![
                    question(),
                    text("Ran the unit suite: 214 passed."),
                    Step::TurnEnd,
                ],
            ),
        )
        .await
        .unwrap();
    let helper = net.agent("helper").unwrap().clone();
    let lead = net.agent("lead").unwrap().clone();
    let parent = spawned.parent.clone().unwrap();
    assert_eq!(parent, lead.parent());
    say(format!(
        "1. lead@desk spawns helper on \"server\": forwarded; helper@{}, parent lead@{}",
        short(&net, &spawned.host_id),
        short(&net, &parent.host_id)
    ));

    // The ask, flagged on the family from the phone.
    let mut phone = net.observe_inventory("phone").await.unwrap();
    let events = phone
        .observe_until(
            |events| {
                let fleet = fleet(events);
                let Some(lead) = fleet.find(lead.id.as_bytes()) else {
                    return false;
                };
                fleet.family_attention(&ui_state::agent_key(lead)) == Some(Attention::NeedsYou)
            },
            PATIENCE,
        )
        .await
        .unwrap();
    let seen = fleet(events);
    let child_card = seen.find(helper.id.as_bytes()).unwrap();
    assert_eq!(child_card.phase(), Phase::NeedsYou);
    assert_eq!(child_card.host_id, helper.host_id.as_bytes());
    let family: Vec<String> = seen
        .family(&ui_state::agent_key(seen.find(lead.id.as_bytes()).unwrap()))
        .iter()
        .map(|agent| {
            format!(
                "{}@{} {:?}",
                agent.name.clone(),
                short(&net, &agent.host_id),
                agent.phase()
            )
        })
        .collect();
    say(format!(
        "2. phone's fleet: family {family:?}, flagged {:?} on the family",
        Attention::NeedsYou
    ));

    // Answered in the child's own chat, from the phone. The lead is busy
    // when the finished message comes: its process is frozen.
    net.freeze("lead").unwrap();
    let ask = open_ask(&net, "helper").await;
    let answer = interpret::claude_input(
        Uuid::new_v4().as_bytes().to_vec(),
        &interpret::FixtureInput::Answer {
            ask,
            answer: serde_json::json!({ "selected": [0] }),
        },
    )
    .unwrap();
    let verdict = net
        .person("phone")
        .await
        .unwrap()
        .agent(&helper)
        .send_input(answer)
        .await
        .unwrap();
    assert!(
        matches!(verdict.of, Some(wire::send_input_response::Of::Accepted(_))),
        "{verdict:?}"
    );
    say("3. phone answers \"unit\" in helper's chat: carried to server, accepted".into());

    // One finished message under a link fault.
    until("helper's finished row", || {
        let net = &net;
        async move {
            let rows = outbox(net, "server").await;
            (rows == 1)
                .then_some(())
                .ok_or_else(|| format!("{rows} outbox rows"))
        }
    })
    .await
    .unwrap();
    // Server's hand-off reaches desk, which holds it for the frozen lead's
    // verdict.
    let lead_id = net.agent("lead").unwrap().id;
    until("server's hand-off to reach desk", || {
        let desk = net.runtime("desk").unwrap();
        async move {
            desk.in_hand(lead_id)
                .then_some(())
                .ok_or("nothing in hand for lead at desk")
        }
    })
    .await
    .unwrap();
    // Both of server's links, or desk would reach it through the phone.
    net.sever_link("desk", "server").unwrap();
    net.sever_link("server", "phone").unwrap();
    net.wait_link("desk", "server", false).await.unwrap();
    net.thaw("lead").unwrap();
    until("lead to take the first hand-off", || {
        let net = &net;
        async move {
            let got = received(net, "lead").await;
            (got.len() == 1)
                .then_some(())
                .ok_or_else(|| format!("lead received {got:?}"))
        }
    })
    .await
    .unwrap();
    assert_eq!(
        outbox(&net, "server").await,
        1,
        "server never heard the answer"
    );
    say("4. helper finishes; server hands the message to desk; server's links drop before desk answers; lead has it, server still holds the row".into());
    net.restore_link("desk", "server").await.unwrap();
    net.restore_link("server", "phone").await.unwrap();
    until("server's retry to settle the row", || {
        let net = &net;
        async move {
            let rows = outbox(net, "server").await;
            (rows == 0)
                .then_some(())
                .ok_or_else(|| format!("{rows} outbox rows"))
        }
    })
    .await
    .unwrap();
    let got = received(&net, "lead").await;
    assert_eq!(got.len(), 1, "one finished message: {got:?}");
    assert_eq!(
        taken(&net, "lead", "Ran the unit suite: 214 passed.").await,
        1,
        "desk found the envelope id already accepted and relayed nothing"
    );
    say(format!(
        "5. link back: server retries, desk finds the envelope id already accepted; lead holds one finished message: {:?}",
        got[0].text
    ));

    // Resume by send.
    until("the one-shot helper to exit", || {
        let net = &net;
        async move {
            let lifecycle = lifecycle(net, "server", "helper").await;
            (lifecycle == Some(Lifecycle::Exited))
                .then_some(())
                .ok_or_else(|| format!("lifecycle {lifecycle:?}"))
        }
    })
    .await
    .unwrap();
    net.next_start(
        "helper",
        Script {
            steps: says("Added the flaky test to the report."),
            ..Script::default()
        },
    )
    .unwrap();
    send_as(
        &net,
        "lead",
        "follow-up",
        &helper.parent(),
        "Add the flaky test to the report.",
    )
    .await
    .expect("lead's send resumes helper");
    assert_eq!(row(&net, "server", "helper").await.unwrap().incarnation, 2);
    until("helper's second finished message", || {
        let net = &net;
        async move {
            let got = received(net, "lead").await;
            (got.len() == 2)
                .then_some(())
                .ok_or_else(|| format!("lead received {got:?}"))
        }
    })
    .await
    .unwrap();
    say("6. helper exits; lead sends a follow-up: server resumes helper (incarnation 2) with it; lead hears finished again".into());

    // The delete acts on lead; helper follows on server.
    net.delete("lead").await.unwrap();
    until("server to delete helper", || {
        let (net, helper) = (&net, &helper);
        async move {
            let key = helper.key();
            let held = net
                .runtime("server")
                .unwrap()
                .read_store(move |store| store.agent(&key).unwrap())
                .await
                .unwrap();
            held.is_none()
                .then_some(())
                .ok_or_else(|| "server still holds helper".to_owned())
        }
    })
    .await
    .unwrap();
    phone
        .observe_until(
            |events| {
                let fleet = fleet(events);
                fleet.find(lead.id.as_bytes()).is_none()
                    && fleet.find(helper.id.as_bytes()).is_none()
            },
            PATIENCE,
        )
        .await
        .unwrap();
    say("7. delete lead on desk: helper deleted on server; the phone's fleet lists neither".into());
    assert_eq!(story.len(), 7);
    net.shutdown().await.unwrap();
}

/// A Claude parent is told who a report comes from and what it
/// is, as a Codex parent is (`[agent <name> finished its turn]`). The
/// envelope carries the sender and the kind; the line Claude reads on its
/// stdin must carry them too, or the model takes the child's last words
/// for its person's and cannot tell its child has finished.
#[tokio::test(flavor = "multi_thread")]
async fn a_claude_parent_reads_which_child_finished() {
    let mut net = Net::start(
        Topology::new()
            .host("desk")
            .host("server")
            .link("desk", "server")
            .agent(lead()),
    )
    .await
    .unwrap();
    net.settle("lead").await.unwrap();
    net.spawn_child("lead", child("helper", "server", says("Suite green.")))
        .await
        .unwrap();
    until("helper's finished message to reach lead", || {
        let net = &net;
        async move {
            let got = received(net, "lead").await;
            (got.len() == 1)
                .then_some(())
                .ok_or_else(|| format!("lead received {got:?}"))
        }
    })
    .await
    .unwrap();
    assert_eq!(taken(&net, "lead", "Suite green.").await, 1);
    let lines: Vec<String> = net
        .provider_input("lead")
        .unwrap()
        .into_iter()
        .filter(|line| line.contains("Suite green."))
        .collect();
    println!("what lead's Claude read: {lines:?}");
    assert!(
        lines
            .iter()
            .any(|line| line.contains("helper") && line.contains("finished")),
        "the report reached Claude without its sender or kind: {lines:?}"
    );
    net.shutdown().await.unwrap();
}

fn tool(name: &str, input: serde_json::Value, wait_for: Option<&str>) -> Step {
    Step::Tool(provider_fakes::script::Tool {
        name: Some(name.to_owned()),
        class: provider_fakes::script::ToolClass::Consequential,
        input: Some(input),
        outcome: Default::default(),
        wait_for: wait_for.map(Into::into),
    })
}

async fn until_exited(net: &Net, host: &str, agent: &str) {
    until(&format!("{agent} to exit on {host}"), || async move {
        let now = lifecycle(net, host, agent).await;
        (now == Some(Lifecycle::Exited))
            .then_some(())
            .ok_or_else(|| format!("{agent} {now:?}"))
    })
    .await
    .unwrap();
}

async fn until_live(net: &Net, host: &str, agent: &str) {
    until(&format!("{agent} to be live on {host}"), || async move {
        let now = lifecycle(net, host, agent).await;
        (now == Some(Lifecycle::Live))
            .then_some(())
            .ok_or_else(|| format!("{agent} {now:?}"))
    })
    .await
    .unwrap();
}

/// Names are unique on a host, not across hosts: the desk and the server
/// may each run a worker. A bare name that matches agents on two hosts is
/// picked with `name@host`, and the refusal for the bare name offers
/// exactly those forms. QA: the refusal offered ids, which every command
/// and tool then refused, so a lead could reach neither of its workers.
#[tokio::test(flavor = "multi_thread")]
async fn a_name_on_two_hosts_resolves_as_name_at_host_and_the_refusal_offers_those_forms() {
    let net = Net::start(
        Topology::new()
            .host("desk")
            .host("server")
            .link("desk", "server")
            .agent(
                AgentDecl::new("worker", "desk")
                    .prompt("Wait.")
                    .steps(says("Ready.")),
            )
            .agent(
                AgentDecl::new("other", "server")
                    .prompt("Wait.")
                    .steps(says("Ready.")),
            ),
    )
    .await
    .unwrap();
    net.settle("worker").await.unwrap();
    net.settle("other").await.unwrap();
    let other = net.agent("other").unwrap().id;
    net.runtime("server")
        .unwrap()
        .rename(other, "worker")
        .await
        .unwrap();
    until("the desk to hold the server's agent as worker", || {
        let net = &net;
        async move {
            let name = row(net, "desk", "other").await.map(|row| row.name);
            (name.as_deref() == Some("worker"))
                .then_some(())
                .ok_or_else(|| format!("{name:?}"))
        }
    })
    .await
    .unwrap();

    let desk = net.runtime("desk").unwrap();
    let picked = desk.resolve_agent("worker@server").await;
    let bare = desk.resolve_agent("worker").await;
    drop(desk);
    net.shutdown().await.unwrap();
    println!("worker@server: {picked:?}");
    println!("worker: {bare:?}");
    let refusal = bare
        .expect_err("worker names an agent on each host")
        .to_string();
    assert!(
        refusal.contains("worker@desk") && refusal.contains("worker@server"),
        "the refusal does not offer the name@host forms that pick each agent: {refusal}"
    );
    let picked = picked.unwrap_or_else(|error| panic!("worker@server picks nothing: {error:?}"));
    assert_eq!(picked.agent_id, other.as_bytes().to_vec());
}

/// A child's report says how its turn ended. A child deleted in the
/// middle of its turn tells its parent it was stopped before it finished,
/// never that it finished. QA: deleted and denied children reported
/// "finished" with no words, and parents told the person the work was
/// done.
#[tokio::test(flavor = "multi_thread")]
async fn a_child_deleted_mid_turn_tells_its_parent_it_was_stopped() {
    let mut net = Net::start(
        Topology::new()
            .host("desk")
            .host("server")
            .link("desk", "server")
            .agent(lead()),
    )
    .await
    .unwrap();
    net.settle("lead").await.unwrap();
    net.spawn_child(
        "lead",
        child(
            "helper",
            "server",
            vec![waits("never"), text("Suite green."), Step::TurnEnd],
        ),
    )
    .await
    .unwrap();
    until("helper to be working", || {
        let net = &net;
        async move {
            let phase = row(net, "server", "helper")
                .await
                .map(|row| row.phase() as i32);
            (phase == Some(Phase::Working as i32))
                .then_some(())
                .ok_or_else(|| format!("{phase:?}"))
        }
    })
    .await
    .unwrap();
    net.delete("helper").await.unwrap();
    until("helper's report to reach lead", || {
        let net = &net;
        async move {
            let got = received(net, "lead").await;
            (!got.is_empty())
                .then_some(())
                .ok_or_else(|| "nothing yet".to_owned())
        }
    })
    .await
    .unwrap();
    taken(&net, "lead", "").await;
    let lines: Vec<String> = net
        .provider_input("lead")
        .unwrap()
        .into_iter()
        .filter(|line| line.contains("helper"))
        .collect();
    net.shutdown().await.unwrap();
    println!("what lead's Claude read of helper: {lines:?}");
    assert!(
        lines.iter().any(|line| line.contains("stopped")),
        "the deleted child's report does not say it was stopped: {lines:?}"
    );
}

/// A child whose turn fails is not one that finished: its parent hears that
/// it failed and why, and the parent's chat says so too.
#[tokio::test(flavor = "multi_thread")]
async fn a_child_whose_turn_fails_tells_its_parent_why() {
    use prost::Message as _;
    let mut net = Net::start(Topology::new().host("desk").agent(lead()))
        .await
        .unwrap();
    net.settle("lead").await.unwrap();
    let message = "There's an issue with the selected model.".to_owned();
    let fails = vec![Step::AuthFailed { message }];
    net.spawn_child("lead", child("tester", "desk", fails))
        .await
        .unwrap();
    let got = until("tester's report to reach lead", || {
        let net = &net;
        async move {
            let got = received(net, "lead").await;
            (!got.is_empty())
                .then_some(got)
                .ok_or_else(|| "nothing yet".to_owned())
        }
    });
    let got = got.await.unwrap();
    taken(&net, "lead", "").await;
    let read = net.provider_input("lead").unwrap();
    net.shutdown().await.unwrap();
    let [report] = got.as_slice() else {
        panic!("not one report: {got:?}");
    };
    let kind = wire::ClaudeItem::decode(report.body.as_slice())
        .unwrap()
        .kind;
    let Some(wire::claude_item::Kind::AgentMessage(body)) = kind else {
        panic!("no agent's message: {kind:?}");
    };
    assert_eq!(body.kind(), wire::EnvelopeKind::Failed);
    assert!(
        report.text.contains("issue with the selected model"),
        "{report:?}"
    );
    let told = "[agent tester failed before it finished its turn]";
    assert!(read.iter().any(|line| line.contains(told)), "{read:?}");
}

/// The fleet's agent row counts what a stop would cut: live descendants
/// on every host the agent's host knows, and background jobs. Both
/// clients' stop and delete confirms name them ("lead is working and has
/// 1 background job and 2 subagents. Stop anyway?"); the phone, which
/// sees only its paired host's agents, cannot count them itself. QA: a
/// delete removed a child on another host and nothing said so.
#[tokio::test(flavor = "multi_thread")]
async fn the_agent_row_counts_live_descendants_and_background_jobs() {
    let mut net = Net::start(
        three_hosts().agent(
            AgentDecl::new("lead", "desk")
                .prompt("Plan the release survey.")
                .steps(vec![
                    tool(
                        "Bash",
                        serde_json::json!({"command": "make survey", "run_in_background": true}),
                        Some("build"),
                    ),
                    text("A build runs in the background."),
                    Step::TurnEnd,
                ]),
        ),
    )
    .await
    .unwrap();
    net.settle("lead").await.unwrap();
    let busy = || vec![waits("release"), text("Done."), Step::TurnEnd];
    net.spawn_child("lead", child("notes", "desk", busy()))
        .await
        .unwrap();
    net.spawn_child("lead", child("helper", "server", busy()))
        .await
        .unwrap();
    until_live(&net, "desk", "notes").await;
    until_live(&net, "server", "helper").await;
    until("lead's background job to be listed", || {
        let net = &net;
        async move {
            let key = net.agent("lead").unwrap().key();
            let cut = net
                .runtime("desk")
                .unwrap()
                .read_store(move |store| store.cut(&key, 0, 0).unwrap())
                .await
                .unwrap();
            let jobs = cut
                .snapshot
                .and_then(|snapshot| snapshot.jobs)
                .map_or(0, |jobs| jobs.jobs.len());
            (jobs == 1)
                .then_some(())
                .ok_or_else(|| format!("{jobs} jobs"))
        }
    })
    .await
    .unwrap();
    let lead = net
        .runtime("desk")
        .unwrap()
        .resolve_agent("lead")
        .await
        .unwrap();
    net.shutdown().await.unwrap();
    let shown = format!("{lead:?}");
    println!("lead's row: {shown}");
    assert!(
        shown.contains("descendants: 2"),
        "lead's row does not count its two live subagents: {shown}"
    );
    assert!(
        shown.contains("background_jobs: 1"),
        "lead's row does not count its background job: {shown}"
    );
}

/// An agents' `stop` tool stops: the child ends as stopped, as a person's
/// stop ends it, and the child's own descendants follow on every host. QA and the decision: the tool interrupted the child's turn,
/// which left its own children running.
#[tokio::test(flavor = "multi_thread")]
async fn an_agents_stop_tool_stops_its_child_and_the_childs_descendants() {
    let mut net = Net::start(
        three_hosts().agent(
            AgentDecl::new("lead", "desk")
                .prompt("Plan the release survey.")
                .steps(vec![
                    text("I will have a helper run the suite."),
                    Step::TurnEnd,
                    tool(
                        "mcp__amux__stop_subagent",
                        serde_json::json!({"name": "helper"}),
                        None,
                    ),
                    text("Stopped the helper."),
                    Step::TurnEnd,
                ]),
        ),
    )
    .await
    .unwrap();
    net.settle("lead").await.unwrap();
    let busy = || vec![waits("release"), text("Done."), Step::TurnEnd];
    net.spawn_child("lead", child("helper", "server", busy()))
        .await
        .unwrap();
    net.spawn_child("helper", child("scout", "phone", busy()))
        .await
        .unwrap();
    until_live(&net, "server", "helper").await;
    until_live(&net, "phone", "scout").await;
    net.send("lead", "Stop the helper.").await.unwrap();
    net.turn_ended("lead", 2).await.unwrap();
    until_exited(&net, "server", "helper").await;
    // Scout's host stops it once it sees helper's exit.
    until_exited(&net, "phone", "scout").await;
    let helper = row(&net, "server", "helper").await.unwrap();
    let scout = row(&net, "phone", "scout").await.unwrap();
    net.shutdown().await.unwrap();
    let ended = [
        (
            "helper",
            Lifecycle::try_from(helper.lifecycle).ok(),
            wire::ExitCause::try_from(helper.exit_cause).ok(),
        ),
        (
            "scout",
            Lifecycle::try_from(scout.lifecycle).ok(),
            wire::ExitCause::try_from(scout.exit_cause).ok(),
        ),
    ];
    println!("after lead's stop tool: {ended:?}");
    assert!(
        ended.iter().all(
            |(_, lifecycle, cause)| *lifecycle == Some(Lifecycle::Exited)
                && *cause == Some(wire::ExitCause::Stopped)
        ),
        "the stop tool did not stop the child and its descendants: {ended:?}"
    );
}

/// A host that runs no agents (the phone) is never
/// asked to start one: a spawn naming it is refused in plain words.
/// QA: the terminal offered the phone as a host and starting there failed
/// with a socket-path error from the phone's sandbox.
#[tokio::test(flavor = "multi_thread")]
async fn spawning_on_a_host_that_runs_no_agents_is_refused_in_plain_words() {
    let mut net = Net::start_with(
        three_hosts().agent(lead()),
        net_harness::NetOptions {
            edge: Some(Arc::new(|host, edge| {
                if host == "phone" {
                    edge.runs_agents = false;
                }
            })),
            ..net_harness::NetOptions::default()
        },
    )
    .await
    .unwrap();
    net.settle("lead").await.unwrap();
    let spawned = net
        .spawn_child("lead", child("helper", "phone", says("Ready.")))
        .await;
    net.shutdown().await.unwrap();
    println!("a spawn on the phone: {spawned:?}");
    let refusal = spawned
        .expect_err("the phone runs no agents, so a spawn there is refused")
        .to_string();
    assert!(
        refusal.contains("phone") && refusal.contains("run"),
        "the refusal does not say the phone runs no agents: {refusal}"
    );
}

/// A person on the desk puts `bytes` in `agent`'s directory as notes.txt.
async fn put_notes(net: &Net, agent: &str, bytes: &[u8]) -> wire::BlobRef {
    net.person("desk")
        .await
        .unwrap()
        .agent(net.agent(agent).unwrap())
        .put_blob("notes.txt", "text/plain", bytes.to_vec())
        .await
        .unwrap()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A file one agent passes to another arrives as a file, wherever the
/// recipient runs: the send tool moves the attachment out of the text,
/// the recipient's host fetches its bytes from the sender's host, and the
/// recipient reads it from a path on its own host, exactly as a person's
/// attachment. QA: the element travelled as text naming the sender host's
/// path, which an agent on another machine cannot open.
#[tokio::test(flavor = "multi_thread")]
async fn a_file_one_agent_sends_another_arrives_on_the_recipients_own_host() {
    let mut net = Net::start(
        Topology::new()
            .host("desk")
            .host("server")
            .link("desk", "server")
            .agent(
                AgentDecl::new("scribe", "desk")
                    .prompt("Wait.")
                    .steps(says("Ready.")),
            ),
    )
    .await
    .unwrap();
    net.settle("scribe").await.unwrap();
    let bytes = b"release notes: ship on friday\n".to_vec();
    let blob = put_notes(&net, "scribe", &bytes).await;
    let hash = hex(&blob.hash);
    let sender_path = net.agent_dir("scribe").unwrap().join("blobs").join(&hash);
    let element = format!(
        "<amux-attachment kind=\"file\" hash=\"sha256:{hash}\" name=\"notes.txt\" mime=\"text/plain\" size=\"{}\" path=\"{}\"/>",
        bytes.len(),
        sender_path.display()
    );
    net.spawn(
        AgentDecl::new("lead", "desk")
            .prompt("Plan the release survey.")
            .steps(vec![
                text("I will have a helper read the notes."),
                Step::TurnEnd,
                tool(
                    "mcp__amux__message_agent",
                    serde_json::json!({"to": "helper", "text": format!("Please read {element}")}),
                    None,
                ),
                text("Sent the notes."),
                Step::TurnEnd,
            ]),
    )
    .await
    .unwrap();
    net.settle("lead").await.unwrap();
    put_notes(&net, "lead", &bytes).await;
    net.spawn_child(
        "lead",
        child(
            "helper",
            "server",
            vec![waits("hold"), text("Read them."), Step::TurnEnd],
        ),
    )
    .await
    .unwrap();
    until_live(&net, "server", "helper").await;
    net.send("lead", "Pass the notes on.").await.unwrap();
    net.turn_ended("lead", 2).await.unwrap();
    let helper_dir = net.agent_dir("helper").unwrap();
    let delivered = until("helper's provider to read the notes", || {
        let net = &net;
        async move {
            let lines: Vec<String> = net
                .provider_input("helper")
                .unwrap()
                .into_iter()
                .filter(|line| line.contains("notes.txt"))
                .collect();
            (!lines.is_empty())
                .then_some(lines)
                .ok_or_else(|| "nothing yet".to_owned())
        }
    })
    .await
    .unwrap();
    let local = helper_dir.join("blobs").join(&hash);
    let held = local.exists();
    net.shutdown().await.unwrap();
    println!("what helper's Claude read: {delivered:?}; its copy held: {held}");
    // The provider reads JSON lines, so the path is in them as JSON spells
    // it (on Windows each `\` doubled).
    let named = serde_json::to_string(&*local.to_string_lossy()).unwrap();
    let named = named.trim_matches('"');
    assert!(
        delivered.iter().any(|line| line.contains(named)),
        "the file reached the other host's agent naming the sender host's path, not one on its own host: {delivered:?}"
    );
    assert!(held, "the recipient's host holds no copy of the file");
}
