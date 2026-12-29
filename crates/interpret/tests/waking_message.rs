//! An agent's message is the same message whether it wakes its recipient or
//! reaches it running: the same row, naming its sender, and the same words
//! to the model, for every provider.

use interpret::acp::{Acp, INITIALIZE_REQUEST, NEW_SESSION_REQUEST, RESUME_REQUEST};
use interpret::claude::Claude;
use interpret::codex::Codex;
use interpret::{Channel, Effect, Event, Interpreter};
use prost::Message as _;
use serde_json::json;
use wire::{
    AcpItem, Bootstrap, ClaudeItem, CodexItem, Envelope, Item, acp_item, bootstrap, child_report,
    claude_item, codex_item, envelope,
};

use crate::claude::initialized;
use crate::from_person::{agent, frame, message, up};

/// An agent, and everything its steps wrote and gave its provider.
pub(crate) struct Run<I: Interpreter> {
    pub(crate) state: I::State,
    items: Vec<Item>,
    given: String,
    /// Each prompt handed to its provider, as it was written.
    pub(crate) prompted: Vec<String>,
    /// What the last input was answered.
    pub(crate) verdict: Option<wire::SendInputResponse>,
}

fn spec(kind: wire::Kind, incarnation: u32, first: Option<Envelope>) -> wire::AgentSpec {
    wire::AgentSpec {
        agent_id: b"agent".to_vec(),
        kind: kind as i32,
        provider: "antigravity".into(),
        incarnation,
        bootstrap: first.map(|envelope| Bootstrap {
            of: Some(bootstrap::Of::AgentMessage(envelope)),
            ..Default::default()
        }),
        ..Default::default()
    }
}

/// The prompt `effect` hands a provider, if it does.
fn prompted(effect: &Effect) -> Option<String> {
    match effect {
        Effect::UserMessage { text, .. } => Some(text.clone()),
        Effect::ProviderWrite(bytes) => {
            let line = String::from_utf8(bytes.clone()).unwrap();
            let prompts = ["\"turn/start\"", "\"session/prompt\""];
            prompts
                .iter()
                .any(|call| line.contains(call))
                .then_some(line)
        }
        _ => None,
    }
}

impl<I: Interpreter> Run<I> {
    /// An agent that ran once and suspended.
    pub(crate) fn suspended() -> Self {
        let mut run = Self {
            state: I::initial(&spec(I::KIND, 1, None)).0,
            items: Vec::new(),
            given: String::new(),
            prompted: Vec::new(),
            verdict: None,
        };
        run.starts();
        run.ends(wire::ExitCause::Suspended);
        run
    }

    pub(crate) fn step(&mut self, event: Event) {
        let stepped = I::step(&mut self.state, event);
        self.items.extend(stepped.step.items);
        for effect in stepped.effects {
            if let Some(prompt) = prompted(&effect) {
                self.prompted.push(prompt);
            }
            match effect {
                Effect::Inject { text, .. } | Effect::UserMessage { text, .. } => {
                    self.given.push_str(&text);
                }
                Effect::ProviderWrite(bytes) => {
                    self.given.push_str(&String::from_utf8(bytes).unwrap());
                }
                Effect::Reply { verdict, .. } => self.verdict = Some(verdict),
                _ => {}
            }
        }
    }

    /// The provider starts and takes input: Claude says so as it answers
    /// initialize, before its init, and an ACP agent opens its session or
    /// reopens the one it had.
    pub(crate) fn starts(&mut self) {
        let events = match I::KIND {
            wire::Kind::Claude => {
                self.step(frame(Channel::Stream, initialized(&[])));
                up(I::KIND)
            }
            wire::Kind::Acp => {
                let capabilities = json!({"sessionCapabilities": {"resume": {}}});
                let mut events = vec![frame(
                    Channel::Rpc,
                    json!({"jsonrpc": "2.0", "id": INITIALIZE_REQUEST,
                        "result": {"protocolVersion": 1, "agentCapabilities": capabilities}}),
                )];
                events.extend([NEW_SESSION_REQUEST, RESUME_REQUEST].map(|id| {
                    frame(
                        Channel::Rpc,
                        json!({"jsonrpc": "2.0", "id": id, "result": {"sessionId": "s1"}}),
                    )
                }));
                events
            }
            _ => up(I::KIND),
        };
        for event in events {
            self.step(event);
        }
    }

    /// All that its provider was given.
    pub(crate) fn told(&self) -> &str {
        &self.given
    }

    pub(crate) fn ends(&mut self, cause: wire::ExitCause) {
        self.step(Event::Exiting(wire::IncarnationEnd {
            cause: cause as i32,
            ..Default::default()
        }));
    }

    /// The next incarnation, whose spec begins with `first`; its first step
    /// says it accepted it.
    pub(crate) fn wakes(mut self, incarnation: u32, first: Option<Envelope>) -> Self {
        let id = first.as_ref().map(|envelope| envelope.id.clone());
        let (state, step) = I::reincarnate(self.state, &spec(I::KIND, incarnation, first));
        assert_eq!(step.accepted, Vec::from_iter(id), "{:?}", I::KIND);
        self.state = state;
        self.items.extend(step.items);
        self
    }

    /// The next incarnation, begun with a prompt.
    pub(crate) fn begins(mut self, incarnation: u32, first: Bootstrap) -> Self {
        let mut spec = spec(I::KIND, incarnation, None);
        spec.bootstrap = Some(first);
        let (state, step) = I::reincarnate(self.state, &spec);
        self.state = state;
        self.items.extend(step.items);
        self
    }

    /// Every message that was drawn.
    pub(crate) fn messages(&self) -> Vec<wire::AgentMessage> {
        let messages = self.items.iter().filter_map(|item| {
            let body = &*item.body;
            match I::KIND {
                wire::Kind::Claude => match ClaudeItem::decode(body).unwrap().kind {
                    Some(claude_item::Kind::AgentMessage(it)) => Some(it),
                    _ => None,
                },
                wire::Kind::Codex => match CodexItem::decode(body).unwrap().kind {
                    Some(codex_item::Kind::AgentMessage(it)) => Some(it),
                    _ => None,
                },
                _ => match AcpItem::decode(body).unwrap().kind {
                    Some(acp_item::Kind::AgentMessage(it)) => Some(it),
                    _ => None,
                },
            }
        });
        messages.collect()
    }

    /// The one row of the message, and where it is among what was written.
    fn row(&self) -> (usize, Item) {
        let rows = self.items.iter().enumerate();
        let rows: Vec<_> = rows.filter(|(_, item)| item.input_id == b"m1").collect();
        let [(at, row)] = rows[..] else {
            panic!("{:?} draws the message once: {rows:?}", I::KIND);
        };
        (at, row.clone())
    }

    fn times_given(&self, words: &str) -> usize {
        self.given.matches(words).count()
    }
}

/// `envelope` wakes an agent as it would reach the agent running: labelled
/// `label` for its model, and `words` alone on its row.
fn wakes_as_it_arrives<I: Interpreter>(envelope: &Envelope, label: &str, words: &str) {
    let mut live = Run::<I>::suspended().wakes(2, None);
    live.starts();
    live.step(Event::AgentMessage(envelope.clone()));

    let mut woken = Run::<I>::suspended().wakes(2, Some(envelope.clone()));
    // The daemon may hand it over again before the provider is up.
    woken.step(Event::AgentMessage(envelope.clone()));
    assert_eq!(woken.times_given(label), 0, "{:?} is not up yet", I::KIND);
    woken.starts();

    for run in [&live, &woken] {
        let (at, row) = run.row();
        assert_eq!(I::describe_item(&row.body).arm, "agent_message");
        assert!(!row.from_person);
        assert_eq!(row.text, words, "without the label");
        assert_eq!(run.times_given(label), 1, "{:?}: {}", I::KIND, run.given);
        let above = I::describe_item(&run.items[at - 1].body).arm;
        assert_eq!(above, "boundary", "{:?}: under its start", I::KIND);
        assert_eq!(I::pending_messages(&run.state), [b"m1"]);
    }
    let (live, woken) = (live.row().1, woken.row().1);
    assert_eq!(
        (live.key, live.body, live.text),
        (woken.key, woken.body, woken.text)
    );
}

#[test]
fn a_message_that_wakes_an_agent_is_the_message_it_is_live() {
    let said = message(agent());
    let (label, words) = ("[message from agent lead]", "Pick it up again.");
    wakes_as_it_arrives::<Claude>(&said, label, words);
    wakes_as_it_arrives::<Codex>(&said, label, words);
    wakes_as_it_arrives::<Acp>(&said, label, words);
}

#[test]
fn a_childs_report_that_wakes_its_parent_is_the_report_it_is_live() {
    let report = Envelope {
        body: Some(envelope::Body::Report(wire::ChildReport {
            end: Some(child_report::End::TurnEnded(wire::TurnEnded {
                outcome: wire::TurnOutcome::Completed as i32,
                text: "All green.".into(),
                ..Default::default()
            })),
            ..Default::default()
        })),
        ..message(agent())
    };
    let (label, words) = ("[agent lead finished its turn]", "All green.");
    wakes_as_it_arrives::<Claude>(&report, label, words);
    wakes_as_it_arrives::<Codex>(&report, label, words);
    wakes_as_it_arrives::<Acp>(&report, label, words);
}

/// A provider that ends before it takes input leaves the message for the
/// next one, and one that ends holding the message took it: it is never
/// given twice, and nothing goes on waiting for it.
fn outlasts_only_a_provider_that_never_had_it<I: Interpreter>() {
    let mut run = Run::<I>::suspended().wakes(2, Some(message(agent())));
    run.ends(wire::ExitCause::ProviderExited);
    assert_eq!(I::pending_messages(&run.state), [b"m1"], "{:?}", I::KIND);

    let mut run = run.wakes(3, None);
    run.starts();
    run.row();
    run.ends(wire::ExitCause::ProviderExited);
    assert!(I::pending_messages(&run.state).is_empty(), "{:?}", I::KIND);

    let mut run = run.wakes(4, None);
    run.starts();
    run.row();
    assert_eq!(run.times_given("[message from agent lead]"), 1);
}

#[test]
fn a_waking_message_outlasts_only_a_provider_that_never_had_it() {
    outlasts_only_a_provider_that_never_had_it::<Claude>();
    outlasts_only_a_provider_that_never_had_it::<Codex>();
    outlasts_only_a_provider_that_never_had_it::<Acp>();
}
