//! An input whose answer was lost comes again under its id, and does no more
//! than it did the first time, for every provider.

use interpret::acp::Acp;
use interpret::claude::{Claude, client_uuid};
use interpret::codex::Codex;
use interpret::{Channel, Event, Interpreter, decode_checkpoint, encode_checkpoint};
use serde_json::json;
use wire::{Bootstrap, Kind, bootstrap};

use crate::from_person::frame;
use crate::waking_message::Run;

/// Inputs an agent remembers.
const REMEMBERED: usize = 256;

#[derive(Debug, PartialEq)]
enum Said {
    Queued,
    Taken,
    /// It had it before; whether it still waits in the queue.
    Again {
        queued: bool,
    },
    Refused,
}

fn prompt_input(words: &str) -> wire::PromptInput {
    wire::PromptInput {
        text: words.to_owned(),
        ..Default::default()
    }
}

fn input<I: Interpreter>(id: &str, of: Of) -> Event {
    let stop = wire::Interrupt {};
    let of = match (I::KIND, of) {
        (Kind::Claude, of) => wire::KindInput::Claude(wire::ClaudeInput {
            of: Some(match of {
                Of::Prompt => wire::claude_input::Of::Prompt(prompt_input(id)),
                Of::Interrupt => wire::claude_input::Of::Interrupt(stop),
                Of::Withdraw(queued) => wire::claude_input::Of::Withdraw(withdraw(queued)),
            }),
        }),
        (Kind::Codex, of) => wire::KindInput::Codex(wire::CodexInput {
            of: Some(match of {
                Of::Prompt => wire::codex_input::Of::Prompt(prompt_input(id)),
                Of::Interrupt => wire::codex_input::Of::Interrupt(stop),
                Of::Withdraw(queued) => wire::codex_input::Of::Withdraw(withdraw(queued)),
            }),
        }),
        (_, of) => wire::KindInput::Acp(wire::AcpInput {
            of: Some(match of {
                Of::Prompt => wire::acp_input::Of::Prompt(prompt_input(id)),
                Of::Interrupt => wire::acp_input::Of::Interrupt(stop),
                Of::Withdraw(queued) => wire::acp_input::Of::Withdraw(withdraw(queued)),
            }),
        }),
    };
    Event::Input(wire::Input::new(id.as_bytes().to_vec(), of))
}

fn withdraw(queued: &str) -> wire::WithdrawQueued {
    wire::WithdrawQueued {
        queued_input_id: queued.as_bytes().to_vec(),
    }
}

enum Of<'a> {
    /// A prompt whose words are its id.
    Prompt,
    Interrupt,
    Withdraw(&'a str),
}

impl<I: Interpreter> Run<I> {
    fn sends(&mut self, id: &str, of: Of) -> Said {
        use wire::send_input_response::Of as Verdict;
        self.step(input::<I>(id, of));
        match self.verdict.take().and_then(|verdict| verdict.of) {
            Some(Verdict::Accepted(took)) if took.repeated => Said::Again {
                queued: took.queued,
            },
            Some(Verdict::Accepted(took)) if took.queued => Said::Queued,
            Some(Verdict::Accepted(_)) => Said::Taken,
            Some(Verdict::Rejected(_)) => Said::Refused,
            None => panic!("{:?} did not answer {id}", I::KIND),
        }
    }

    fn says(&mut self, id: &str) -> Said {
        self.sends(id, Of::Prompt)
    }

    /// The provider takes the prompt and finishes its turn.
    fn answers(&mut self, id: &str) {
        let events = match I::KIND {
            Kind::Claude => {
                let uuid = client_uuid(id.as_bytes());
                vec![
                    frame(
                        Channel::Stream,
                        json!({"type": "command_lifecycle", "command_uuid": uuid,
                            "state": "started"}),
                    ),
                    frame(
                        Channel::Stream,
                        json!({"type": "result", "subtype": "success", "uuid": "r",
                            "duration_ms": 10}),
                    ),
                ]
            }
            Kind::Codex => {
                let turn = |method, status| {
                    json!({"method": method, "params": {"threadId": "t1",
                        "turn": {"id": id, "status": status}}})
                };
                let said = json!({"method": "item/completed", "params": {"threadId": "t1",
                    "turnId": id, "item": {"type": "userMessage", "id": id,
                        "content": [{"type": "text", "text": id}]}}});
                [
                    turn("turn/started", "inProgress"),
                    said,
                    turn("turn/completed", "completed"),
                ]
                .map(|line| frame(Channel::Rpc, line))
                .to_vec()
            }
            _ => vec![frame(
                Channel::Rpc,
                json!({"jsonrpc": "2.0", "id": interpret::acp::prompt_request(id.as_bytes()),
                    "result": {"stopReason": "end_turn"}}),
            )],
        };
        for event in events {
            self.step(event);
        }
    }

    fn times_run(&self, id: &str) -> usize {
        let prompts = self.prompted.iter();
        prompts.filter(|prompt| prompt.contains(id)).count()
    }

    /// What the next process of the agent starts from.
    fn read_back(mut self) -> Self {
        self.state = decode_checkpoint(&encode_checkpoint(&self.state)).unwrap();
        self
    }
}

const AGAIN: Said = Said::Again { queued: false };

fn a_repeated_input_does_nothing_more<I: Interpreter>() {
    let kind = I::KIND;
    let mut run = Run::<I>::suspended().wakes(2, None);
    run.starts();

    assert_eq!(run.says("alpha"), Said::Taken, "{kind:?}");
    assert_eq!(run.says("alpha"), AGAIN, "{kind:?}: while it runs");
    assert_eq!(run.says("bravo"), Said::Queued, "{kind:?}");
    let queued = Said::Again { queued: true };
    assert_eq!(run.says("bravo"), queued, "{kind:?}: while it waits");

    let back = || Of::Withdraw("bravo");
    assert_eq!(run.sends("back", back()), Said::Taken, "{kind:?}");
    assert_eq!(run.sends("back", back()), AGAIN, "{kind:?}: a withdrawal");
    assert_eq!(run.says("bravo"), AGAIN, "{kind:?}: taken back");

    run.answers("alpha");
    assert_eq!(run.says("alpha"), AGAIN, "{kind:?}: after its turn");

    let mut run = run.read_back();
    assert_eq!(run.says("alpha"), AGAIN, "{kind:?}: read back");
    run.ends(wire::ExitCause::Suspended);
    let mut run = run.read_back().wakes(3, None);
    assert_eq!(run.says("alpha"), AGAIN, "{kind:?}: as it wakes");
    run.starts();
    assert_eq!(run.says("alpha"), AGAIN, "{kind:?}: once awake");
    assert_eq!(run.says("bravo"), AGAIN, "{kind:?}: once awake");
    assert_eq!(run.times_run("alpha"), 1, "{kind:?}: {:?}", run.prompted);
    assert_eq!(run.times_run("bravo"), 0, "{kind:?}: {:?}", run.prompted);
}

#[test]
fn an_input_sent_again_does_nothing_more() {
    a_repeated_input_does_nothing_more::<Claude>();
    a_repeated_input_does_nothing_more::<Codex>();
    a_repeated_input_does_nothing_more::<Acp>();
}

/// The first message comes with the agent's start, and again as an input or
/// with a start made anew.
fn a_first_message_is_remembered<I: Interpreter>() {
    let kind = I::KIND;
    let first = || Bootstrap {
        of: Some(bootstrap::Of::Prompt(wire::PromptSubmission {
            input_id: b"alpha".to_vec(),
            prompt: Some(prompt_input("alpha")),
            ..Default::default()
        })),
        ..Default::default()
    };
    let mut run = Run::<I>::suspended().begins(2, first());
    assert_eq!(run.says("alpha"), AGAIN, "{kind:?}: before it is up");
    run.starts();
    run.answers("alpha");
    run.ends(wire::ExitCause::Suspended);
    let mut run = run.begins(3, first());
    run.starts();
    assert_eq!(run.times_run("alpha"), 1, "{kind:?}: {:?}", run.prompted);
}

#[test]
fn a_first_message_sent_again_does_nothing_more() {
    a_first_message_is_remembered::<Claude>();
    a_first_message_is_remembered::<Codex>();
    a_first_message_is_remembered::<Acp>();
}

/// A provider that ends without a word on what it was given lost it: sent
/// again, it runs.
fn a_lost_prompt_runs_again<I: Interpreter>() {
    let kind = I::KIND;
    let mut run = Run::<I>::suspended().wakes(2, None);
    run.starts();
    assert_eq!(run.says("alpha"), Said::Taken, "{kind:?}");
    run.ends(wire::ExitCause::ProviderExited);
    let mut run = run.wakes(3, None);
    run.starts();
    assert_eq!(run.times_run("alpha"), 1, "{kind:?}: {:?}", run.prompted);
    assert_eq!(run.says("alpha"), Said::Taken, "{kind:?}: lost");
    assert_eq!(run.times_run("alpha"), 2, "{kind:?}: {:?}", run.prompted);
}

#[test]
fn a_prompt_lost_with_its_provider_runs_when_sent_again() {
    a_lost_prompt_runs_again::<Claude>();
    a_lost_prompt_runs_again::<Codex>();
    a_lost_prompt_runs_again::<Acp>();
}

fn the_oldest_is_forgotten<I: Interpreter>() {
    let kind = I::KIND;
    let mut run = Run::<I>::suspended().wakes(2, None);
    run.starts();
    assert_eq!(run.says("alpha"), Said::Taken, "{kind:?}");
    run.answers("alpha");
    for nth in 1..REMEMBERED {
        run.sends(&format!("stop {nth}"), Of::Interrupt);
    }
    assert_eq!(run.says("alpha"), AGAIN, "{kind:?}: the 256th newest");
    run.sends("one more", Of::Interrupt);
    assert_eq!(run.says("alpha"), Said::Taken, "{kind:?}: the 257th");
}

#[test]
fn an_agent_remembers_its_newest_inputs() {
    the_oldest_is_forgotten::<Claude>();
    the_oldest_is_forgotten::<Codex>();
    the_oldest_is_forgotten::<Acp>();
}
