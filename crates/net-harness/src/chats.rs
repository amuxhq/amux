//! Playing a benchmark chat ([`test_chats::Chat`]) into an agent whose
//! script holds its turns: the person's side of each turn, sent through the
//! agent's host as a client sends it.
//!
//! Each turn is a prompt and a wait for the turn's mark (words in the last
//! thing it shows) followed by the agent at rest. A steer is sent once the
//! message before it has arrived, steered into the running turn, and the
//! gate holding the turn opens once the provider has read it, so it lands
//! at the same point every run; a stopped turn is interrupted at the gate
//! it waits at. What the player waits on is the session stream's bytes and
//! the agent's status, which every build of the protocol carries, so the
//! same chat plays the same way whatever a build makes of its turns.

use std::time::Duration;

use prost::Message as _;
use test_chats::{Chat, End, Item, steer_gate};
use uuid::Uuid;
use wire::{ClaudeSdkInput, Input, SendQueuedNow, SessionEvent, claude_sdk_input, session_event};

use crate::net::{Ack, Net, NetError, prompt};
use crate::observe::Observer;
use crate::topology::FakeKind;

/// How long one turn may take to play: the heaviest of the long chat's
/// carry megabytes of tool output.
const TURN_PATIENCE: Duration = Duration::from_secs(120);

impl Net {
    /// Plays `chat`'s turns into `agent`, whose script holds them as
    /// [`Chat::steps_from`] wrote them with gates named `gates`, the first
    /// numbered `first`. Answers once the last turn has ended and the agent
    /// rests.
    pub async fn play_chat(
        &self,
        agent: &str,
        chat: &Chat,
        gates: &str,
        first: usize,
    ) -> Result<Ack, NetError> {
        let kind = self.agent(agent)?.kind;
        if kind != FakeKind::ClaudeSdk {
            return Err(NetError::Host {
                host: self.agent(agent)?.host.clone(),
                error: "a benchmark chat plays into headless Claude".to_owned(),
            });
        }
        let host = self.agent(agent)?.host.clone();
        for (at, turn) in chat.turns.iter().enumerate() {
            let number = first + at;
            let mut session = Watch::new(self.observe(&host, agent, 0).await?);
            session.until_caught_up().await?;
            self.input(agent, prompt(kind, Uuid::new_v4().as_bytes(), &turn.prompt))
                .await?;
            for item in &turn.items {
                let Item::Steer { text, after } = item else {
                    continue;
                };
                session.until_mentioned(after).await?;
                self.steer(agent, text).await?;
                self.open_gate(&steer_gate(gates, number))?;
            }
            session.until_mentioned(&turn.mark).await?;
            if turn.end == End::Stopped {
                self.input(agent, interrupt()).await?;
            }
            session.until_resting().await?;
        }
        Ok(self.ack(format!(
            "{agent} played {} turns of {} ({} items)",
            chat.turns.len(),
            chat.name,
            chat.items()
        )))
    }

    /// Sends `text` to the running turn as a person steers: queued, then
    /// sent into the turn, and answered once the provider has read it.
    async fn steer(&self, agent: &str, text: &str) -> Result<(), NetError> {
        let id = Uuid::new_v4();
        self.input(agent, prompt(FakeKind::ClaudeSdk, id.as_bytes(), text))
            .await?;
        self.input(
            agent,
            Input::new(
                Uuid::new_v4().as_bytes().to_vec(),
                wire::KindInput::ClaudeSdk(ClaudeSdkInput {
                    of: Some(claude_sdk_input::Of::SendNow(SendQueuedNow {
                        queued_input_id: id.as_bytes().to_vec(),
                    })),
                }),
            ),
        )
        .await?;
        crate::observe::until_within("the provider to read the steer", TURN_PATIENCE, || {
            let read = self
                .provider_input(agent)
                .map(|lines| lines.iter().any(|line| line.contains(text)));
            async move {
                match read {
                    Ok(true) => Ok(()),
                    Ok(false) => Err("not yet read".to_owned()),
                    Err(error) => Err(error.to_string()),
                }
            }
        })
        .await?;
        Ok(())
    }
}

fn interrupt() -> Input {
    Input::new(
        Uuid::new_v4().as_bytes().to_vec(),
        wire::KindInput::ClaudeSdk(ClaudeSdkInput {
            of: Some(claude_sdk_input::Of::Interrupt(wire::Interrupt {})),
        }),
    )
}

/// One turn's session stream, read once: what has been scanned for words
/// stays scanned.
struct Watch {
    observer: Observer,
    /// Events already searched for the words being waited on.
    scanned: usize,
    /// Where the last words waited on arrived.
    mentioned_at: usize,
}

impl Watch {
    fn new(observer: Observer) -> Watch {
        Watch {
            observer,
            scanned: 0,
            mentioned_at: 0,
        }
    }

    async fn until_caught_up(&mut self) -> Result<(), NetError> {
        self.observer
            .observe_until(crate::observe::caught_up, TURN_PATIENCE)
            .await?;
        Ok(())
    }

    /// Waits until an event carries `words` in its bytes: the text of a
    /// row is in its encoding as written, whichever message holds it.
    async fn until_mentioned(&mut self, words: &str) -> Result<(), NetError> {
        let needle = words.as_bytes();
        let from = self.scanned;
        let found = std::sync::Mutex::new(None);
        self.observer
            .observe_until(
                |events| {
                    let at = events[from..]
                        .iter()
                        .position(|event| contains(&event.encode_to_vec(), needle));
                    match at {
                        Some(at) => {
                            *found.lock().unwrap() = Some(from + at);
                            true
                        }
                        None => false,
                    }
                },
                TURN_PATIENCE,
            )
            .await?;
        let at = found
            .into_inner()
            .unwrap()
            .expect("found when the wait ended");
        self.scanned = at + 1;
        self.mentioned_at = at;
        Ok(())
    }

    /// Waits until a snapshot newer than the last words waited on says the
    /// agent rests with nothing queued: the turn is over.
    async fn until_resting(&mut self) -> Result<(), NetError> {
        let after = self.mentioned_at;
        self.observer
            .observe_until(
                |events| {
                    events[after..]
                        .iter()
                        .rev()
                        .find_map(snapshot)
                        .is_some_and(|snapshot| {
                            snapshot.queue.is_empty()
                                && matches!(
                                    snapshot.phase(),
                                    wire::Phase::Idle | wire::Phase::NeedsYou
                                )
                        })
                },
                TURN_PATIENCE,
            )
            .await?;
        Ok(())
    }
}

fn snapshot(event: &SessionEvent) -> Option<&wire::Snapshot> {
    match &event.of {
        Some(session_event::Of::Snapshot(snapshot)) => Some(snapshot),
        _ => None,
    }
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty()
        && haystack
            .windows(needle.len())
            .any(|window| window == needle)
}
