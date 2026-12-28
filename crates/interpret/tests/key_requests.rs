//! What an agent does with the person's keys, where its provider has a say in
//! it.

use interpret::codex::Codex;
use interpret::{Channel, Effect, Event, Interpreter};
use serde_json::{Value, json};
use wire::approval_request::Wants;
use wire::request_news::Of;

use crate::from_person::frame;
use crate::waking_message::Run;

const ASK: [u8; 16] = *b"a request's name";

/// An agent that is up and idle; another agent's child where it
/// `has_parent`.
fn idle<I: Interpreter>(has_parent: bool) -> Run<I> {
    let mut run = Run::<I>::suspended();
    let parent = has_parent.then(|| wire::AgentRef {
        host_id: b"host".to_vec(),
        agent_id: b"lead".to_vec(),
    });
    let spec = wire::AgentSpec {
        agent_id: b"agent".to_vec(),
        kind: I::KIND.into(),
        provider: "antigravity".into(),
        incarnation: 1,
        parent,
        ..Default::default()
    };
    run.state = I::initial(&spec).0;
    run.starts();
    run
}

fn reads() -> Wants {
    Wants::Website(wire::UseWebsite {
        host: "api.example.com".into(),
        method: "GET".into(),
        url: "https://api.example.com/v1/servers".into(),
        effect: wire::RequestEffect::Reads.into(),
        ..Default::default()
    })
}

fn asks(wants: Wants) -> Event {
    Event::Request(Of::Made(wire::RequestMade {
        request: Some(wire::ApprovalRequest {
            request_id: ASK.to_vec(),
            wants: Some(wants),
            secrets: vec![wire::WantedSecret {
                placeholder: "KEY".into(),
                name: "Hetzner".into(),
                ..Default::default()
            }],
            ..Default::default()
        }),
        unknown: String::new(),
    }))
}

/// Its person's yes, as the agent's process hands it on.
fn allows() -> Event {
    let given = wire::GivenSecret {
        placeholder: "KEY".into(),
        name: "Hetzner".into(),
        ..Default::default()
    };
    Event::Request(Of::Answered(wire::AnswerApprovalRequest {
        request_id: ASK.to_vec(),
        answer: Some(wire::answer_approval_request::Answer::Allowed(
            wire::Allowed { given: vec![given] },
        )),
    }))
}

fn done() -> Event {
    Event::Request(Of::Done(wire::RequestDone {
        request_id: ASK.to_vec(),
        end: wire::ApprovalEnd::Allowed.into(),
        text: "HTTP 200".into(),
    }))
}

/// The request of this method among what Codex was written, by its id.
fn written(effects: &[Effect], method: &str) -> Option<Value> {
    let lines = effects.iter().filter_map(|effect| match effect {
        Effect::ProviderWrite(line) => serde_json::from_slice::<Value>(line).ok(),
        _ => None,
    });
    let mut asked = lines.filter(|line| line["method"] == method);
    asked.next().map(|line| line["id"].clone())
}

/// What came of a request is read in the turn it begins, and what the request
/// opened is read from until that turn is over. Codex may refuse to begin it.
#[test]
fn a_turn_codex_refuses_leaves_no_key_for_the_next() {
    let mut run = idle::<Codex>(false);
    run.step(asks(reads()));
    run.step(allows());
    let told = Codex::step(&mut run.state, done());
    let turn = written(&told.effects, "turn/start").expect("a turn on what came of it");
    assert_eq!(Codex::keys_in_use(&run.state), [ASK]);
    let error = json!({"code": -32600, "message": "thread busy"});
    run.step(frame(Channel::Rpc, json!({"id": turn, "error": error})));
    assert_eq!(Codex::keys_in_use(&run.state), [[0; 16]; 0]);
}

/// What came of a request reached Codex in a turn that ended before Codex
/// said it could not take it.
#[test]
fn a_message_codex_could_not_take_leaves_no_key_for_the_next_turn() {
    let mut run = idle::<Codex>(false);
    run.step(asks(reads()));
    run.step(allows());
    let turn = |method: &str, status: &str| {
        let turn = json!({"id": "turn-1", "items": [], "status": status, "error": null});
        let params = json!({"threadId": "t1", "turn": turn});
        frame(Channel::Rpc, json!({"method": method, "params": params}))
    };
    run.step(turn("turn/started", "inProgress"));
    let told = Codex::step(&mut run.state, done());
    let given = written(&told.effects, "thread/inject_items").expect("the running turn is told");
    run.step(turn("turn/completed", "completed"));
    assert_eq!(
        Codex::keys_in_use(&run.state),
        [ASK],
        "it is yet to be read"
    );
    let error = json!({"code": -32600, "message": "no such thread"});
    run.step(frame(Channel::Rpc, json!({"id": given, "error": error})));
    assert_eq!(Codex::keys_in_use(&run.state), [[0; 16]; 0]);
}
