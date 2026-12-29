//! One entry of an agent's facts ring: every event the interpreter was fed,
//! as the agent process writes it and a dump carries it. Payloads and
//! protocol messages are kept as raw bytes inside the ring's compact binary
//! frames (`postcard`). A segment of the ring is these entries, one per
//! event; the checkpoint beside it is the interpreter's state before its
//! first entry.

use prost::Message as _;
use serde::{Deserialize, Serialize};

use crate::{Channel, Event, Fact};

/// One event as the ring records it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Entry {
    Fact {
        channel: Channel,
        payload: Vec<u8>,
    },
    Input {
        bytes: Vec<u8>,
    },
    /// The encoded `wire::ChildInput`: a person's input to one of the
    /// provider subagents the agent runs.
    ChildInput {
        bytes: Vec<u8>,
    },
    /// The encoded `wire::Envelope`.
    AgentMessage {
        bytes: Vec<u8>,
    },
    Rename {
        name: String,
    },
    Tick {
        at_ms: i64,
    },
    ProviderExit {
        code: Option<i32>,
        signal: Option<i32>,
    },
    DaemonLost,
    Stop,
    /// The cause's raw value, so one this build does not know is kept.
    Exiting {
        cause: i32,
        detail: Option<String>,
        exit_code: Option<i32>,
        signal: Option<i32>,
    },
    /// The encoded `wire::Git`, absent outside a repository.
    Git {
        bytes: Option<Vec<u8>>,
    },
    /// The encoded `wire::BlobRef` of the picture read for `item`, absent
    /// where there was none.
    Picture {
        item: String,
        bytes: Option<Vec<u8>>,
    },
    /// The encoded `wire::RequestNews`.
    Request {
        bytes: Vec<u8>,
    },
    SignedIn,
}

impl Entry {
    pub fn of(event: &Event) -> Self {
        match event {
            Event::Fact(fact) => Entry::Fact {
                channel: fact.channel,
                payload: fact.payload.clone(),
            },
            Event::Input(input) => Entry::Input {
                bytes: input.encode_to_vec(),
            },
            Event::ChildInput {
                agent_id,
                input_id,
                of,
            } => Entry::ChildInput {
                bytes: wire::ChildInput {
                    agent_id: agent_id.clone(),
                    input_id: input_id.clone(),
                    of: Some(of.clone()),
                }
                .encode_to_vec(),
            },
            Event::AgentMessage(envelope) => Entry::AgentMessage {
                bytes: envelope.encode_to_vec(),
            },
            Event::Request(news) => Entry::Request {
                bytes: wire::RequestNews {
                    of: Some(news.clone()),
                }
                .encode_to_vec(),
            },
            Event::Rename { name } => Entry::Rename { name: name.clone() },
            Event::Tick { at_ms } => Entry::Tick { at_ms: *at_ms },
            Event::ProviderExit { code, signal } => Entry::ProviderExit {
                code: *code,
                signal: *signal,
            },
            Event::DaemonLost => Entry::DaemonLost,
            Event::StopRequested => Entry::Stop,
            Event::SignedIn => Entry::SignedIn,
            Event::Exiting(exiting) => Entry::Exiting {
                cause: exiting.cause,
                detail: exiting.detail.clone(),
                exit_code: exiting.exit_code,
                signal: exiting.signal,
            },
            Event::Git(git) => Entry::Git {
                bytes: git.as_ref().map(prost::Message::encode_to_vec),
            },
            Event::Picture { item, picture } => Entry::Picture {
                item: item.clone(),
                bytes: picture.as_ref().map(prost::Message::encode_to_vec),
            },
        }
    }

    /// The event again; None for an entry this build cannot read.
    pub fn event(self) -> Option<Event> {
        Some(match self {
            Entry::Fact { channel, payload } => Event::Fact(Fact { channel, payload }),
            Entry::Input { bytes } => Event::Input(wire::Input::decode(bytes.as_slice()).ok()?),
            Entry::ChildInput { bytes } => {
                let child = wire::ChildInput::decode(bytes.as_slice()).ok()?;
                Event::ChildInput {
                    agent_id: child.agent_id,
                    input_id: child.input_id,
                    of: child.of?,
                }
            }
            Entry::AgentMessage { bytes } => {
                Event::AgentMessage(wire::Envelope::decode(bytes.as_slice()).ok()?)
            }
            Entry::Request { bytes } => {
                Event::Request(wire::RequestNews::decode(bytes.as_slice()).ok()?.of?)
            }
            Entry::Rename { name } => Event::Rename { name },
            Entry::Tick { at_ms } => Event::Tick { at_ms },
            Entry::ProviderExit { code, signal } => Event::ProviderExit { code, signal },
            Entry::DaemonLost => Event::DaemonLost,
            Entry::Stop => Event::StopRequested,
            Entry::SignedIn => Event::SignedIn,
            Entry::Exiting {
                cause,
                detail,
                exit_code,
                signal,
            } => Event::Exiting(wire::IncarnationEnd {
                cause,
                detail,
                exit_code,
                signal,
            }),
            Entry::Git { bytes: None } => Event::Git(None),
            Entry::Git { bytes: Some(bytes) } => {
                Event::Git(Some(wire::Git::decode(bytes.as_slice()).ok()?))
            }
            Entry::Picture { item, bytes } => Event::Picture {
                item,
                picture: match bytes {
                    Some(bytes) => Some(wire::BlobRef::decode(bytes.as_slice()).ok()?),
                    None => None,
                },
            },
        })
    }
}

/// What stepping the interpreter through recorded entries produced.
#[derive(Debug, Default)]
pub struct Rerun {
    /// Every non-empty step, in order: what the agent journaled.
    pub steps: Vec<wire::Step>,
    /// The entries this build could not read and skipped, counted from one.
    pub unreadable: Vec<usize>,
}

/// Steps the interpreter through entries an incarnation recorded, as it
/// first stepped through them. Both an agent resuming and a dump's replay
/// go through here, so what a dump replays is what a resume does.
pub fn rerun<I: crate::Interpreter>(
    state: &mut I::State,
    entries: impl IntoIterator<Item = Entry>,
) -> Rerun {
    let mut rerun = Rerun::default();
    for (at, entry) in entries.into_iter().enumerate() {
        let Some(event) = entry.event() else {
            rerun.unreadable.push(at + 1);
            continue;
        };
        let stepped = I::step(state, event);
        if stepped.step != wire::Step::default() {
            rerun.steps.push(stepped.step);
        }
    }
    rerun
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Channel, Event, Fact};

    #[test]
    fn entries_round_trip_every_event() {
        let events = [
            Event::Fact(Fact {
                channel: Channel::Rpc,
                payload: br#"{"a":1}"#.to_vec(),
            }),
            Event::Fact(Fact {
                channel: Channel::Stream,
                payload: vec![0xff, 0x00],
            }),
            Event::Fact(Fact {
                channel: Channel::Agent,
                payload: br#"{"type":"tools_withheld"}"#.to_vec(),
            }),
            Event::Input(wire::Input {
                input_id: b"i1".to_vec(),
                ..Default::default()
            }),
            Event::ChildInput {
                agent_id: vec![7; 16],
                input_id: b"i2".to_vec(),
                of: wire::child_input::Of::Input(wire::Input {
                    input_id: b"i2".to_vec(),
                    body: vec![1, 2, 3],
                    ..Default::default()
                }),
            },
            Event::ChildInput {
                agent_id: vec![7; 16],
                input_id: b"i3".to_vec(),
                of: wire::child_input::Of::StopJob(wire::StopJob { key: "job".into() }),
            },
            Event::Request(wire::request_news::Of::Done(wire::RequestDone {
                request_id: vec![9; 16],
                end: wire::ApprovalEnd::Allowed as i32,
                text: "HTTP 200 OK".into(),
            })),
            Event::Tick { at_ms: 5 },
            Event::ProviderExit {
                code: Some(3),
                signal: None,
            },
            Event::DaemonLost,
            Event::StopRequested,
            Event::SignedIn,
            Event::Exiting(wire::IncarnationEnd {
                cause: wire::ExitCause::Stopped as i32,
                detail: None,
                ..Default::default()
            }),
            Event::Exiting(wire::IncarnationEnd {
                cause: wire::ExitCause::ProviderExited as i32,
                exit_code: Some(3),
                ..Default::default()
            }),
            // A cause a newer build wrote is kept as its value.
            Event::Exiting(wire::IncarnationEnd {
                cause: 99,
                detail: None,
                ..Default::default()
            }),
        ];
        for event in events {
            let mut batch = core_ring::Batch::new();
            batch.push(&Entry::of(&event)).unwrap();
            let decoded: Vec<Entry> = core_ring::inputs(batch.as_bytes());
            assert_eq!(decoded.len(), 1);
            assert_eq!(decoded[0].clone().event(), Some(event));
        }
    }

    /// A person's input to a subagent round-trips through binary ring frames;
    /// an empty ChildInput with neither input nor stop is skipped as unreadable.
    #[test]
    fn a_child_input_entry_round_trips_and_rejects_empty() {
        let original = Event::ChildInput {
            agent_id: vec![7, 7],
            input_id: b"i2".to_vec(),
            of: wire::child_input::Of::Input(wire::Input {
                input_id: b"i2".to_vec(),
                ..Default::default()
            }),
        };
        let mut batch = core_ring::Batch::new();
        batch.push(&Entry::of(&original)).unwrap();
        let entry = core_ring::inputs::<Entry>(batch.as_bytes()).remove(0);
        assert_eq!(entry.event(), Some(original));

        let empty = Entry::ChildInput {
            bytes: wire::ChildInput::default().encode_to_vec(),
        };
        assert_eq!(empty.event(), None);
    }

    /// Entries this build cannot read are skipped and named; every other
    /// is stepped, and each step it made comes back in order.
    #[test]
    fn a_rerun_steps_every_readable_entry_and_names_the_rest() {
        use crate::Interpreter as _;
        use crate::testkind::TestKind;
        let text = |id: &str| Entry::Fact {
            channel: Channel::Stream,
            payload: format!(r#"{{"type":"text","id":"{id}","delta":"hi"}}"#).into_bytes(),
        };
        let (mut state, _) = TestKind::<false>::initial(&wire::AgentSpec::default());
        let rerun = rerun::<TestKind>(
            &mut state,
            [
                text("a"),
                Entry::Input {
                    bytes: vec![0xff, 0xff, 0xff],
                },
                text("b"),
            ],
        );
        assert_eq!(rerun.unreadable, [2]);
        let keys: Vec<_> = rerun
            .steps
            .iter()
            .flat_map(|step| step.items.iter().map(|item| item.key.as_str()))
            .collect();
        assert_eq!(keys, ["a", "b"]);
    }
}
