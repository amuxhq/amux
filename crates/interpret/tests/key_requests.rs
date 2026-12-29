//! What an agent does with the person's keys, where its provider has a say in
//! it: how its turns end, what stops it, and what keeps it from suspending.

use interpret::acp::Acp;
use interpret::claude::Claude;
use interpret::codex::Codex;
use interpret::{Channel, Effect, Event, Interpreter, KeyUse};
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

fn runs() -> Wants {
    Wants::Run(wire::RunCommand {
        command: vec!["fly".into(), "deploy".into()],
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

/// The chat's own Stop.
fn stops(kind: wire::Kind) -> Event {
    let stop = wire::Interrupt {};
    let input = match kind {
        wire::Kind::Claude => wire::KindInput::Claude(wire::ClaudeInput {
            of: Some(wire::claude_input::Of::Interrupt(stop)),
        }),
        wire::Kind::Codex => wire::KindInput::Codex(wire::CodexInput {
            of: Some(wire::codex_input::Of::Interrupt(stop)),
        }),
        _ => wire::KindInput::Acp(wire::AcpInput {
            of: Some(wire::acp_input::Of::Interrupt(stop)),
        }),
    };
    Event::Input(wire::Input::new(b"stop".to_vec(), input))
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

/// An agent that takes a key for a saved one asks for it by a name nothing has.
#[test]
fn the_agent_is_told_of_a_key_that_is_not_saved() {
    fn holds<I: Interpreter>() {
        for unsaved in [true, false] {
            let mut run = idle::<I>(false);
            run.step(asks(runs()));
            let Event::Request(Of::Answered(mut answer)) = allows() else {
                unreachable!("it is an answer");
            };
            if let Some(wire::answer_approval_request::Answer::Allowed(allowed)) =
                &mut answer.answer
            {
                allowed.given[0].unsaved = unsaved;
            }
            run.step(Event::Request(Of::Answered(answer)));
            run.step(done());
            let told = run.told();
            assert!(told.contains("Your person allowed request 1"), "{told}");
            let says = told.contains("The Hetzner key isn't saved");
            assert_eq!(says, unsaved, "{:?}: {told}", I::KIND);
            // Its person sees the request and what came of it, not the words.
            let messages = run.messages();
            let [drawn] = &*messages else {
                panic!("{:?} draws it once: {messages:?}", I::KIND);
            };
            assert_eq!(drawn.kind(), wire::EnvelopeKind::Outcome);
            let outcome = drawn.outcome.as_ref().expect("what came of it");
            assert_eq!(outcome.end(), wire::ApprovalEnd::Allowed);
            let request = outcome.request.as_ref().expect("of which request");
            assert_eq!(request.request_id, ASK);
        }
    }
    holds::<Claude>();
    holds::<Codex>();
    holds::<Acp>();
}

/// The chat's Stop takes back what waits for the person, and ends what a tool
/// waits for.
#[test]
fn the_chats_stop_takes_back_what_waits() {
    fn holds<I: Interpreter>() {
        let mut run = idle::<I>(false);
        run.step(asks(reads()));
        assert_eq!(I::open_requests(&run.state).waiting, 1, "{:?}", I::KIND);
        let told = run.told().len();
        run.step(stops(I::KIND));
        assert_eq!(I::open_requests(&run.state).waiting, 0, "{:?}", I::KIND);
        assert_eq!(run.told().len(), told, "it is left alone: {:?}", I::KIND);

        // What it was allowed is open for its tools until it is stopped.
        let mut run = idle::<I>(false);
        run.step(asks(reads()));
        run.step(allows());
        let stopped = I::step(&mut run.state, stops(I::KIND));
        let ends = Effect::Key(KeyUse::EndForTools);
        assert!(stopped.effects.contains(&ends), "{:?}", stopped.effects);
        assert_eq!(I::keys_in_use(&run.state), [[0; 16]; 0], "{:?}", I::KIND);
    }
    holds::<Claude>();
    holds::<Codex>();
    holds::<Acp>();
}

/// A command has a stop of its own, among the agent's jobs.
#[test]
fn a_command_runs_on_past_the_chats_stop() {
    fn holds<I: Interpreter>() {
        let mut run = idle::<I>(false);
        run.step(asks(runs()));
        run.step(allows());
        let stopped = I::step(&mut run.state, stops(I::KIND));
        let ends = |effect: &Effect| matches!(effect, Effect::Key(KeyUse::End { .. }));
        assert!(!stopped.effects.iter().any(ends), "{:?}", stopped.effects);
        assert_eq!(I::open_requests(&run.state).doing, 1, "{:?}", I::KIND);
    }
    holds::<Claude>();
    holds::<Codex>();
    holds::<Acp>();
}

/// Its parent waits for a child to finish, so one that ended its turn to wait
/// for the person is told that it waits for nothing any more.
#[test]
fn a_subagent_stopped_while_its_person_is_asked_is_told_to_finish() {
    fn holds<I: Interpreter>() {
        let mut run = idle::<I>(true);
        run.step(asks(reads()));
        run.step(stops(I::KIND));
        assert_eq!(I::open_requests(&run.state).waiting, 0, "{:?}", I::KIND);
        let told = run.told();
        assert!(told.contains("Finish with what you have"), "{told}");
    }
    holds::<Claude>();
    holds::<Codex>();
    holds::<Acp>();
}

/// Suspending an agent ends its process, and what that is doing with the
/// person's keys with it. One that only waits for its person is woken by the
/// answer.
#[test]
fn an_agent_is_held_by_what_it_was_allowed_and_not_by_what_it_asked() {
    fn holds<I: Interpreter>() {
        for wants in [reads(), runs()] {
            let mut run = idle::<I>(false);
            let is_held = |run: &Run<I>| !I::holds(&run.state).nothing();
            let of = format!("{:?}, {wants:?}", I::KIND);
            run.step(asks(wants));
            assert!(!is_held(&run), "waits: {of}");
            run.step(allows());
            assert!(is_held(&run), "is carried out: {of}");
            run.step(done());
            assert!(!is_held(&run), "is over: {of}");
        }
    }
    holds::<Claude>();
    holds::<Codex>();
    holds::<Acp>();
}
