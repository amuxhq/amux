//! Which items say a person sent them to the agent, for every provider:
//! judged by who sent the input and never by its words, so a client marks
//! the person's messages without filtering anything.

use std::path::PathBuf;

use interpret::acp::{Acp, INITIALIZE_REQUEST, NEW_SESSION_REQUEST};
use interpret::claude::Claude;
use interpret::codex::Codex;
use interpret::{Channel, Event, Fact, Interpreter, PastTurn, history, replay};
use serde_json::{Value, json};
use wire::{
    Bootstrap, Envelope, Item, MessageBody, PromptInput, PromptSubmission, Sender, bootstrap,
    envelope, sender,
};

fn frame(channel: Channel, line: Value) -> Event {
    Event::Fact(Fact {
        channel,
        payload: line.to_string().into_bytes(),
    })
}

/// What has each provider up and taking input.
fn up(kind: wire::Kind) -> Vec<Event> {
    match kind {
        wire::Kind::Claude => vec![frame(
            Channel::Stream,
            json!({"type": "system", "subtype": "init", "uuid": "i", "session_id": "s"}),
        )],
        wire::Kind::Codex => vec![frame(
            Channel::Rpc,
            json!({"id": 2, "result": {
                "thread": {"id": "t1", "cliVersion": "0.162.1", "turns": []}, "model": "m"}}),
        )],
        _ => vec![
            frame(
                Channel::Rpc,
                json!({"jsonrpc": "2.0", "id": INITIALIZE_REQUEST,
                    "result": {"protocolVersion": 1, "agentCapabilities": {}}}),
            ),
            frame(
                Channel::Rpc,
                json!({"jsonrpc": "2.0", "id": NEW_SESSION_REQUEST, "result": {"sessionId": "s1"}}),
            ),
        ],
    }
}

/// Every item of an agent started with `bootstrap` and then told `events`,
/// as its first writing left it.
fn rows<I: Interpreter>(
    kind: wire::Kind,
    bootstrap: Option<Bootstrap>,
    events: Vec<Event>,
) -> Vec<Item> {
    let spec = wire::AgentSpec {
        agent_id: b"agent".to_vec(),
        kind: kind as i32,
        provider: "antigravity".into(),
        incarnation: 1,
        bootstrap,
        ..Default::default()
    };
    let (mut state, first) = I::initial(&spec);
    let mut items = first.items;
    for event in up(kind).into_iter().chain(events) {
        items.extend(I::step(&mut state, event).step.items);
    }
    items
}

fn all(bootstrap: Option<&Bootstrap>, event: Option<&Event>) -> [(wire::Kind, Vec<Item>); 3] {
    use wire::Kind;
    let events = || event.cloned().into_iter().collect();
    let begun = || bootstrap.cloned();
    [
        (
            Kind::Claude,
            rows::<Claude>(Kind::Claude, begun(), events()),
        ),
        (Kind::Codex, rows::<Codex>(Kind::Codex, begun(), events())),
        (Kind::Acp, rows::<Acp>(Kind::Acp, begun(), events())),
    ]
}

/// The row of the input `m1`, for each provider: whether it says a person
/// sent it. No other row may.
fn sent_by_a_person(bootstrap: Option<&Bootstrap>, event: Option<&Event>) -> bool {
    let said = all(bootstrap, event).map(|(kind, items)| {
        let (mine, others): (Vec<_>, Vec<_>) =
            items.iter().partition(|item| item.input_id == b"m1");
        assert!(!mine.is_empty(), "{kind:?} draws it: {items:?}");
        assert!(others.iter().all(|item| !item.from_person), "{kind:?}");
        let said = mine[0].from_person;
        assert!(mine.iter().all(|item| item.from_person == said), "{kind:?}");
        said
    });
    assert!(said.iter().all(|one| *one == said[0]), "{said:?}");
    said[0]
}

fn person() -> Sender {
    Sender {
        value: Some(sender::Value::Person(wire::Person::default())),
    }
}

fn agent() -> Sender {
    Sender {
        value: Some(sender::Value::Agent(wire::AgentSender {
            name: "lead".into(),
            ..Default::default()
        })),
    }
}

fn message(from: Sender) -> Envelope {
    Envelope {
        id: b"m1".to_vec(),
        from: Some(from),
        body: Some(envelope::Body::Message(MessageBody {
            text: "Pick it up again.".into(),
            ..Default::default()
        })),
        ..Default::default()
    }
}

fn first_prompt(from: Option<Sender>) -> Bootstrap {
    Bootstrap {
        of: Some(bootstrap::Of::Prompt(PromptSubmission {
            input_id: b"m1".to_vec(),
            prompt: Some(PromptInput {
                text: "Fix the build.".into(),
                ..Default::default()
            }),
            ..Default::default()
        })),
        prompt_from: from,
    }
}

#[test]
fn the_first_prompt_is_a_persons_unless_an_agent_started_the_agent() {
    assert!(sent_by_a_person(Some(&first_prompt(Some(person()))), None));
    assert!(sent_by_a_person(Some(&first_prompt(None)), None));
    assert!(!sent_by_a_person(Some(&first_prompt(Some(agent()))), None));
}

#[test]
fn a_message_is_a_persons_when_a_person_sent_it() {
    let resumed_by = |from| Bootstrap {
        of: Some(bootstrap::Of::AgentMessage(message(from))),
        ..Default::default()
    };
    assert!(sent_by_a_person(Some(&resumed_by(person())), None));
    assert!(!sent_by_a_person(Some(&resumed_by(agent())), None));

    let arrives = |from| Event::AgentMessage(message(from));
    assert!(sent_by_a_person(None, Some(&arrives(person()))));
    assert!(!sent_by_a_person(None, Some(&arrives(agent()))));
}

#[test]
fn a_childs_report_is_not_a_persons() {
    let report = Envelope {
        body: Some(envelope::Body::Report(wire::ChildReport {
            end: Some(wire::child_report::End::Exited(wire::Exited::default())),
            ..Default::default()
        })),
        ..message(agent())
    };
    assert!(!sent_by_a_person(None, Some(&Event::AgentMessage(report))));
}

/// The prompt amux itself sends an agent its machine's restart cut short.
#[test]
fn the_continuation_after_a_restart_is_nobodys() {
    let mut prompt = first_prompt(None);
    if let Some(bootstrap::Of::Prompt(submission)) = &mut prompt.of {
        wire::experimental::CONTINUATION.put(
            &mut submission.experimental,
            &wire::experimental::SuspensionContinuation {},
        );
    }
    assert!(!sent_by_a_person(Some(&prompt), None));
}

/// What a person types, a command among it, is theirs, whatever an agent
/// wrote before it.
#[test]
fn what_a_person_types_is_theirs() {
    for text in ["Now the tests.", "/compact"] {
        let prompt = PromptInput {
            text: text.into(),
            ..Default::default()
        };
        let id = b"m1".to_vec();
        use wire::{acp_input, claude_input, codex_input};
        let claude = wire::ClaudeInput {
            of: Some(claude_input::Of::Prompt(prompt.clone())),
        };
        let codex = wire::CodexInput {
            of: Some(codex_input::Of::Prompt(prompt.clone())),
        };
        let acp = wire::AcpInput {
            of: Some(acp_input::Of::Prompt(prompt)),
        };
        let typed = |items: Vec<Item>| -> Vec<bool> {
            items
                .iter()
                .filter(|item| item.input_id == b"m1")
                .map(|item| item.from_person)
                .collect()
        };
        let input = |input| vec![Event::Input(input)];
        let claude = input(wire::Input::new(id.clone(), claude));
        let codex = input(wire::Input::new(id.clone(), codex));
        let acp = input(wire::Input::new(id, acp));
        assert_eq!(
            typed(rows::<Claude>(wire::Kind::Claude, None, claude)),
            [true]
        );
        assert_eq!(typed(rows::<Codex>(wire::Kind::Codex, None, codex)), [true]);
        assert_eq!(typed(rows::<Acp>(wire::Kind::Acp, None, acp)), [true]);
    }
}

/// A chat carried on from outside amux: its prompts are the person's.
#[test]
fn an_earlier_chats_prompts_are_a_persons() {
    let turn = PastTurn {
        prompt: "Plan it.".into(),
        reply: "Planned.".into(),
        at_ms: None,
    };
    for kind in [wire::Kind::Claude, wire::Kind::Codex] {
        let items = history(kind, std::slice::from_ref(&turn), 0).items;
        let said: Vec<bool> = items.iter().map(|item| item.from_person).collect();
        assert_eq!(said, [true, false]);
    }
}

/// What every recorded session says of its items: the rows of `I`'s
/// fixtures whose input an arm of `arms` draws are a person's, and no
/// other is, a provider subagent's task, a background task's end and
/// amux's own notes to the provider among them.
fn check_recordings<I: Interpreter>(kind: &str) -> usize {
    let dir: PathBuf = source_tree::crate_dir!().join("fixtures").join(kind);
    let mut steers = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|ext| ext != "json") {
            continue;
        }
        for replayed in replay::<I>(&path).unwrap() {
            for part in &replayed.step.agents {
                assert!(
                    part.items.iter().all(|item| !item.from_person),
                    "{}: a subagent is asked by its agent: {part:?}",
                    path.display()
                );
            }
            for item in &replayed.step.items {
                let arm = I::describe_item(&item.body).arm;
                let typed = matches!(arm.as_str(), "prompt" | "steer") && !item.input_id.is_empty();
                assert_eq!(
                    item.from_person,
                    typed,
                    "{} {}: {arm} {:?}",
                    path.display(),
                    replayed.label,
                    item.text
                );
                steers += usize::from(arm == "steer" && typed);
            }
        }
    }
    steers
}

#[test]
fn every_recorded_session_says_which_messages_were_the_persons() {
    assert!(check_recordings::<Claude>("claude") > 0, "one was steered");
    assert!(check_recordings::<Codex>("codex") > 0, "one was steered");
    assert!(check_recordings::<Acp>("acp") > 0, "one was steered");
}
