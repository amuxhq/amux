//! Product analytics across hosts: a pairing is counted on both sides, each
//! in its own role, and a prompt to a paired host's agent is counted once,
//! on the agent's host, naming the host and the client the person sent it
//! from. A page review sent from the browser through its bridge, addressed
//! to the host that owns the agent, is counted there the same way, as the
//! browser's, and the browser is counted opening on the host it is attached
//! to.

use std::process::Stdio;

use analytics::{
    By, CheckCause, Client, Event, Kind, Method, Origin, PairingFailure, Recording, Role,
};
use net_harness::pairing::NO;
use net_harness::{AgentDecl, Net, NetOptions, Topology, until};
use node::harness::LiveRoute;
use provider_fakes::script::Step;
use serde_json::{Value, json};
use support::*;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use wire::{ClaudeInput, PromptInput, claude_input};

use crate::support;

const SCOPE: &str = "analytics-test";

/// What `host` counted, without steps that ran over their budget: a step's
/// budget is wall-clock time, so a loaded machine counts some and an idle
/// one none.
fn of(recording: &Recording, host: uuid::Uuid) -> Vec<Event> {
    recording
        .events()
        .into_iter()
        .filter(|(by, _)| *by == host)
        .map(|(_, event)| event)
        .filter(|event| {
            !matches!(
                event,
                Event::CheckFailed {
                    cause: CheckCause::OverBudget,
                    ..
                }
            )
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn pairing_counts_on_both_sides_and_a_prompt_counts_on_the_agents_host() {
    let recording = Recording::new();
    let net = Net::start_with(
        Topology::new()
            .host_decl(lan_host("desk", SCOPE))
            .host_decl(lan_host("laptop", SCOPE))
            .agent(AgentDecl::new("worker", "desk").steps(vec![
                Step::Text {
                    chunks: vec!["Done.".into()],
                },
                Step::TurnEnd,
            ])),
        NetOptions {
            analytics: Some(node::Telemetry::Record(recording.clone())),
            ..NetOptions::default()
        },
    )
    .await
    .unwrap();
    let (desk, laptop) = (host_id(&net, "desk"), host_id(&net, "laptop"));

    pair(&net, "laptop", "desk").await;
    until_via(&net, "laptop", "desk", LiveRoute::Direct).await;
    // The laptop's person asks by a number next, and the desk's says no.
    let (mut near, mut far) = (pairer(&net, "laptop").await, pairer(&net, "desk").await);
    let mut asking = near.ask(row_of(&net, "desk")).await.unwrap();
    asking.compare().await.unwrap();
    let waiting = far.asked().await.unwrap();
    far.answer(&waiting.token, NO).await.unwrap();
    let refused = asking.paired().await.unwrap_err();
    assert_eq!(
        why_unpaired(&refused),
        wire::pairing_error::Reason::Declined
    );

    // The person at the laptop prompts the desk's agent, once the laptop
    // can reach the desk.
    let prompt = || {
        wire::Input::new(
            uuid::Uuid::new_v4().as_bytes().to_vec(),
            ClaudeInput {
                of: Some(claude_input::Of::Prompt(PromptInput {
                    text: "and the tests?".into(),
                    attachments: Vec::new(),
                    experimental: Default::default(),
                })),
            },
        )
    };
    let worker = net
        .person("laptop")
        .await
        .unwrap()
        .agent(net.agent("worker").unwrap());
    until("the laptop's prompt to reach the desk's agent", || async {
        let verdict = worker
            .send_input(prompt())
            .await
            .map_err(|error| error.to_string())?;
        match verdict.of {
            Some(wire::send_input_response::Of::Accepted(_)) => Ok(()),
            other => Err(format!("{other:?}")),
        }
    })
    .await
    .unwrap();

    let (code, ask) = (Method::Invitation, Method::Ask);
    let laptop_events = of(&recording, laptop);
    println!("laptop: {laptop_events:?}");
    assert_eq!(
        laptop_events,
        [
            Event::Installed,
            Event::PairingStarted {
                role: Role::Joiner,
                method: code
            },
            Event::PairingSucceeded {
                role: Role::Joiner,
                method: code,
                remote_host: desk
            },
            Event::PairingStarted {
                role: Role::Joiner,
                method: ask
            },
            Event::PairingFailed {
                role: Role::Joiner,
                method: ask,
                reason: PairingFailure::Declined
            },
        ],
        "the laptop carried the prompt and counted none of it"
    );

    let desk_events = of(&recording, desk);
    println!("desk: {desk_events:?}");
    let prompts: Vec<_> = desk_events
        .iter()
        .filter_map(|event| match event {
            Event::PromptSent {
                kind,
                from,
                surface,
                ..
            } => Some((*kind, *from, *surface)),
            _ => None,
        })
        .collect();
    // The laptop's person is on the in-memory client the phone uses, and
    // the desk counts the prompt for that client, as the laptop named it
    // beside the call it carried.
    assert_eq!(
        prompts,
        [(Kind::Claude, Origin::PairedHost(laptop), Client::Ios)]
    );
    assert_eq!(
        desk_events
            .iter()
            .filter(|event| !matches!(event, Event::PromptSent { .. }))
            .cloned()
            .collect::<Vec<_>>(),
        [
            Event::Installed,
            // The net makes its declared agent as a person on the desk.
            Event::AgentCreated {
                kind: Kind::Claude,
                from: Origin::Here,
                by: By::Person(Client::Ios),
            },
            Event::PairingStarted {
                role: Role::Offerer,
                method: code
            },
            Event::PairingSucceeded {
                role: Role::Offerer,
                method: code,
                remote_host: laptop
            },
            Event::PairingStarted {
                role: Role::Offerer,
                method: ask
            },
            Event::PairingFailed {
                role: Role::Offerer,
                method: ask,
                reason: PairingFailure::Declined
            },
        ]
    );

    shutdown_leaving_no_agent(net).await;
}

/// `amux internal browser` for one host, as a browser starts it, driven
/// as the extension drives it.
struct Bridge {
    input: tokio::process::ChildStdin,
    output: tokio::process::ChildStdout,
    next: u64,
    _child: tokio::process::Child,
}

impl Bridge {
    fn start(net: &Net, host: &str) -> Bridge {
        let mut child = tokio::process::Command::new(net_harness::Binaries::built().amux())
            .arg("--config")
            .arg(&net.host(host).unwrap().config)
            .args(["internal", "browser", "chrome-extension://test/"])
            .env_remove("AMUX_LOG")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .expect("the bridge starts");
        Bridge {
            input: child.stdin.take().unwrap(),
            output: child.stdout.take().unwrap(),
            next: 1,
            _child: child,
        }
    }

    async fn send(&mut self, frame: &Value) {
        let bytes = serde_json::to_vec(frame).unwrap();
        self.input
            .write_all(&(bytes.len() as u32).to_ne_bytes())
            .await
            .unwrap();
        self.input.write_all(&bytes).await.unwrap();
        self.input.flush().await.unwrap();
    }

    async fn read(&mut self) -> Value {
        let read = async {
            let mut length = [0u8; 4];
            self.output.read_exact(&mut length).await.unwrap();
            let mut frame = vec![0; u32::from_ne_bytes(length) as usize];
            self.output.read_exact(&mut frame).await.unwrap();
            serde_json::from_slice(&frame).unwrap()
        };
        tokio::time::timeout(net_harness::REAL_PATIENCE, read)
            .await
            .expect("the bridge answers")
    }

    /// Sends one unary op and returns its `ok` value or `error` payload.
    async fn request(&mut self, mut body: Value) -> Result<Value, Value> {
        let id = self.next;
        self.next += 1;
        body["id"] = json!(id);
        self.send(&body).await;
        let frame = self.read().await;
        assert_eq!(frame["id"], json!(id), "{frame}");
        if let Some(ok) = frame.get("ok") {
            Ok(ok.clone())
        } else if let Some(error) = frame.get("error") {
            Err(error.clone())
        } else {
            panic!("unexpected unary answer: {frame}");
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_review_from_the_browser_is_counted_on_the_agents_host() {
    let recording = Recording::new();
    let net = Net::start_with(
        Topology::new()
            .host_decl(lan_host("desk", SCOPE))
            .host_decl(lan_host("laptop", SCOPE))
            .agent(AgentDecl::new("worker", "desk").steps(vec![
                Step::Text {
                    chunks: vec!["Done.".into()],
                },
                Step::TurnEnd,
            ])),
        NetOptions {
            analytics: Some(node::Telemetry::Record(recording.clone())),
            ..NetOptions::default()
        },
    )
    .await
    .unwrap();
    let (desk, laptop) = (host_id(&net, "desk"), host_id(&net, "laptop"));
    pair(&net, "laptop", "desk").await;
    until_via(&net, "laptop", "desk", LiveRoute::Direct).await;
    let worker = hex(net.agent("worker").unwrap().id.as_bytes());
    let desk_hex = hex(desk.as_bytes());
    let laptop_hex = hex(laptop.as_bytes());

    let mut bridge = Bridge::start(&net, "laptop");
    let hello = bridge.read().await;
    assert_eq!(hello["hello"]["framing"], json!(3), "{hello}");
    let profiles = bridge
        .request(json!({ "op": "listProfiles" }))
        .await
        .unwrap();
    let profile = profiles[0]["id"].as_str().unwrap().to_owned();

    // The extension opens the laptop's fleet, which counts the browser
    // opening there, and sees the desk's paired agent.
    let fleet = bridge.next;
    bridge.next += 1;
    bridge
        .send(&json!({ "id": fleet, "op": "subscribeFleet", "profile": profile }))
        .await;
    loop {
        let frame = bridge.read().await;
        assert_eq!(frame["id"], json!(fleet), "{frame}");
        let seen = frame["event"]["agents"].as_array().is_some_and(|agents| {
            agents
                .iter()
                .any(|agent| agent["host"] == json!(desk_hex) && agent["agent"] == json!(worker))
        });
        if seen {
            break;
        }
    }
    bridge.send(&json!({"id": fleet, "cancel": true})).await;
    loop {
        let frame = bridge.read().await;
        if frame["id"] == json!(fleet) && frame.get("end").is_some() {
            break;
        }
    }

    let review = json!({
        "url": "http://localhost:5173/",
        "title": "Home",
        "comments": [{
            "text": "Bigger",
            "element": { "selector": "h1", "text": "", "source": "" },
            "quote": "Welcome",
            "image": null,
        }],
    });
    // Addressed to the laptop's host, it owns no such agent.
    let unaddressed = bridge
        .request(json!({
            "op": "sendPrompt",
            "profile": profile,
            "host": laptop_hex,
            "agent": worker,
            "text": "Fix this \u{FFFC}",
            "pages": [review],
            "texts": [],
        }))
        .await
        .expect_err("the laptop owns no such agent");
    assert_eq!(
        unaddressed["code"],
        json!(tonic::Code::NotFound as i32),
        "{unaddressed}"
    );
    // Addressed to the desk, the laptop carries it there.
    let verdict = bridge
        .request(json!({
            "op": "sendPrompt",
            "profile": profile,
            "host": desk_hex,
            "agent": worker,
            "text": "Fix this \u{FFFC}",
            "pages": [review],
            "texts": [],
        }))
        .await
        .unwrap();
    assert_eq!(
        verdict["accepted"],
        json!(true),
        "the desk's agent took the review: {verdict}"
    );

    let counted = |events: Vec<Event>| -> Vec<Event> {
        events
            .into_iter()
            .filter(|event| {
                matches!(
                    event,
                    Event::ClientOpened { .. }
                        | Event::PromptSent { .. }
                        | Event::PageReviewSent { .. }
                )
            })
            .collect()
    };
    until("the desk to count the review", || async {
        let desk_events = counted(of(&recording, desk));
        (desk_events.len() >= 2)
            .then_some(())
            .ok_or_else(|| format!("{desk_events:?}"))
    })
    .await
    .unwrap();
    let desk_events = counted(of(&recording, desk));
    println!("desk: {desk_events:?}");
    let [
        Event::PromptSent {
            kind: Kind::Claude,
            from: Origin::PairedHost(from),
            surface: Client::Browser,
            ..
        },
        Event::PageReviewSent {
            comments: 1,
            quotes: 1,
            regions: 0,
        },
    ] = desk_events.as_slice()
    else {
        panic!(
            "the desk counts the prompt, from the browser, and its page review: {desk_events:?}"
        );
    };
    assert_eq!(*from, laptop, "sent from the laptop");
    let laptop_events = counted(of(&recording, laptop));
    println!("laptop: {laptop_events:?}");
    assert_eq!(
        laptop_events,
        [Event::ClientOpened {
            client: Client::Browser
        }],
        "the laptop counts the browser opening, and carried the review uncounted"
    );

    drop(bridge);
    net.shutdown().await.unwrap();
}
