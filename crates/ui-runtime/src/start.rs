//! Starting an agent with its first message, as every client does it.
//!
//! The agent's session exists from the press, on the key the client chose,
//! so its chat opens at once with the first message drawn as sent: tracked
//! as any input this client sends, so the agent's own row of it takes its
//! place when it lands. The session subscribes once the create has answered
//! and the fleet lists the agent, whichever comes first.
//!
//! A first message of words alone goes with the create, so the agent and
//! its first prompt arrive together and nothing can come between them. One
//! that carries files cannot: an agent's files are stored in its own
//! directory, which exists only once the create has answered. So the agent
//! is made first, then its files are stored, then the message is sent;
//! anything the person sends meanwhile waits for it.
//!
//! What of the message did not reach the agent is the chat's to give back,
//! as any prompt the agent refused is. With no chat showing it, it is kept
//! as the agent's draft with this machine's daemon, so a chat opened on it
//! later finds it in its composer.
//!
//! An agent its host refuses to make has no chat to give anything back, so
//! [`NotMade`] carries what was written in it after the first message, sent
//! or not, for the client to put after the message it started from.

use std::sync::{Arc, Weak};

use client::RpcError;
use tokio::task::JoinHandle;
use ui_state::{AgentKey, InputOutcome, Msg};
use wire::{
    Agent, Attachment, BlobRef, CreateAgentRequest, Input, SendInputResponse, send_input_response,
};

use crate::fleet::{HELD, Inner};
use crate::session::{KEPT_PICTURE_BYTES, Session};
use crate::{Fleet, inputs};

/// A file put into a first message, held by the client until the agent
/// exists to store it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeldFile {
    pub blob: BlobRef,
    pub bytes: Vec<u8>,
}

/// An agent's first message: its words, each attachment marked among them
/// by [`ui_view::PLACEHOLDER`], and the bytes of those not stored yet.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FirstMessage {
    /// The id the message goes under, chosen by the caller so a chat can
    /// draw it before the agent exists.
    pub input_id: Vec<u8>,
    pub text: String,
    pub attachments: Vec<Attachment>,
    pub files: Vec<HeldFile>,
}

impl FirstMessage {
    fn is_blank(&self) -> bool {
        self.text.trim().is_empty() && self.attachments.is_empty()
    }
}

/// An agent on its way: its chat opens on `key` from now, and the host's
/// answer comes from [`Start::answered`].
pub struct Start {
    pub key: AgentKey,
    fleet: Arc<Inner>,
    answer: JoinHandle<Result<Agent, Box<NotMade>>>,
}

/// An agent its host did not make: why, and what the person wrote in its
/// chat after the first message.
#[derive(Debug)]
pub struct NotMade {
    pub error: RpcError,
    /// The messages sent behind the first, in order. None of them went.
    pub sent: Vec<wire::Draft>,
    /// What was in the composer, as the client last kept it.
    pub unsent: Option<wire::Draft>,
}

/// Drafts as one, in order, each on a line of its own.
pub fn joined(drafts: impl IntoIterator<Item = wire::Draft>) -> wire::Draft {
    drafts
        .into_iter()
        .reduce(|mut all, next| {
            if !all.text.is_empty() && !next.text.is_empty() {
                all.text.push('\n');
            }
            all.text.push_str(&next.text);
            all.attachments.extend(next.attachments);
            all
        })
        .unwrap_or_default()
}

impl Start {
    /// The agent as its host made it, or why it was not made. The fleet
    /// holds a refused agent's session until this says so, however soon the
    /// host answered, so its chat always opens first; a chat still showing
    /// it reads as ended.
    pub async fn answered(self) -> Result<Agent, Box<NotMade>> {
        let answer = self.answer.await.unwrap_or_else(|error| {
            Err(Box::new(NotMade {
                error: RpcError::Transport(format!("the start stopped: {error}")),
                sent: Vec::new(),
                unsent: None,
            }))
        });
        if answer.is_err() {
            self.fleet.forget_start(&self.key);
        }
        answer
    }
}

impl Fleet {
    /// Starts an agent on `host` from `request`, which names its id, with
    /// `first` as its first message. Its session is held from now on its
    /// key with the message drawn as sent, so [`Fleet::open`] opens its
    /// chat at once, before its host has made it or the fleet lists it.
    /// The create runs whatever becomes of that chat.
    pub fn start(&self, host: &[u8], request: CreateAgentRequest, first: FirstMessage) -> Start {
        let inner = self.inner.clone();
        let key = AgentKey {
            host: host.to_vec(),
            agent: request.agent_id.clone(),
        };
        let agent = asked(host, &request);
        let drawn = (!first.is_blank())
            .then(|| inputs::prompt(agent.kind(), &first.text, first.attachments.clone()))
            .flatten()
            .map(|input| Input {
                input_id: first.input_id.clone(),
                ..input
            });
        let held = first
            .files
            .iter()
            .filter(|file| {
                file.blob.mime.starts_with("image/") && file.bytes.len() <= KEPT_PICTURE_BYTES
            })
            .map(|file| {
                (
                    file.blob.hash.clone(),
                    Arc::<[u8]>::from(file.bytes.as_slice()),
                )
            })
            .collect();
        let session = Arc::new(Session::new_agent(
            inner.client().clone(),
            agent,
            (HELD.tail, HELD.cap),
            inner.clock(),
            inner.catalogues(),
            drawn.clone(),
            held,
        ));
        inner.hold_starting(key.clone(), session.clone());
        let started = Starting {
            fleet: inner.clone(),
            key: key.clone(),
            host: host.to_vec(),
            session: Arc::downgrade(&session),
            drawn,
        };
        Start {
            key,
            fleet: inner,
            answer: tokio::spawn(started.run(request, first)),
        }
    }
}

/// The agent as the create asks for it, standing in for its row until the
/// fleet lists it: what a chat draws of it meanwhile.
fn asked(host: &[u8], request: &CreateAgentRequest) -> Agent {
    let mut agent = Agent {
        agent_id: request.agent_id.clone(),
        host_id: host.to_vec(),
        kind: wire::agents::kind_of(&request.provider) as i32,
        provider: request.provider.clone(),
        name: request.name.clone().unwrap_or_default(),
        folder: request.folder.clone(),
        lifecycle: wire::Lifecycle::Live as i32,
        incarnation: 1,
        status: wire::AgentStatus::in_phase(wire::Phase::Starting),
        ..Agent::default()
    };
    agent.status_mut().settings = request.settings.clone();
    agent
}

/// One start under way.
struct Starting {
    fleet: Arc<Inner>,
    key: AgentKey,
    host: Vec<u8>,
    session: Weak<Session>,
    /// The first message as its session draws it.
    drawn: Option<Input>,
}

impl Starting {
    async fn run(
        self,
        mut request: CreateAgentRequest,
        first: FirstMessage,
    ) -> Result<Agent, Box<NotMade>> {
        let with_files = !first.files.is_empty();
        if !with_files && !first.is_blank() {
            request.initial_prompt = Some(wire::PromptSubmission {
                input_id: first.input_id.clone(),
                ..inputs::submission(&first.text, first.attachments.clone())
            });
        }
        let made = self
            .fleet
            .client()
            .host(&self.host)
            .agents()
            .create(request)
            .await;
        let agent = match made {
            Ok(agent) => agent,
            Err(error) => {
                let unsent = self.fleet.drafts().failed(&self.key, error.uncertain());
                let sent = self.session.upgrade().map_or_else(Vec::new, |session| {
                    session.refuse(error.clone(), &first.input_id)
                });
                return Err(Box::new(NotMade {
                    error,
                    sent,
                    unsent,
                }));
            }
        };
        if let Some(session) = self.session.upgrade() {
            // Words alone went with the create, which took them.
            if !with_files && let Some(drawn) = &self.drawn {
                session.apply(Msg::Sent(
                    drawn.input_id.clone(),
                    InputOutcome::Reply(accepted()),
                ));
            }
            if session.made() {
                self.fleet.begin(&self.key, &session);
            }
        }
        if with_files {
            self.first_message(&agent, first).await;
        }
        let client = self.fleet.client().clone();
        self.fleet.drafts().made(client, &self.key);
        if let Some(session) = self.session.upgrade() {
            session.first_gone();
        }
        Ok(agent)
    }

    /// Stores the first message's files with the agent and sends it.
    async fn first_message(&self, agent: &Agent, first: FirstMessage) {
        let client = self.fleet.client();
        let mut failed: Vec<(Vec<u8>, String, String)> = Vec::new();
        for file in first.files {
            let (hash, name) = (file.blob.hash.clone(), file.blob.name.clone());
            let stored = client
                .agent(agent)
                .put_blob(&file.blob.name, &file.blob.mime, file.bytes)
                .await;
            if let Err(error) = stored {
                failed.push((hash, name, error.to_string()));
            }
        }
        let id = first.input_id.clone();
        if let Some((_, name, why)) = failed.first() {
            let hashes: Vec<&[u8]> = failed.iter().map(|(hash, ..)| hash.as_slice()).collect();
            let kept = without_files(&first.text, first.attachments, &hashes);
            let why = format!("{name} could not be attached: {why}");
            self.not_gone(agent, &id, kept, Some(why));
            return;
        }
        let kept = wire::Draft {
            text: first.text.clone(),
            attachments: first.attachments.clone(),
        };
        let Some(mut input) = inputs::prompt(agent.kind(), &first.text, first.attachments) else {
            if let Some(session) = self.session.upgrade() {
                let refused = rejected(wire::Refusal::Unsupported, None);
                session.apply(Msg::Sent(id.clone(), InputOutcome::Reply(refused)));
            }
            self.not_gone(agent, &id, kept, None);
            return;
        };
        input.input_id = id.clone();
        let outcome = match self.session.upgrade() {
            Some(session) => session.send_first(input).await.outcome,
            None => match client.agent(agent).send_input(input).await {
                Ok(reply) => InputOutcome::Reply(reply),
                Err(_) => InputOutcome::Lost,
            },
        };
        let went = matches!(
            &outcome,
            InputOutcome::Reply(SendInputResponse {
                of: Some(send_input_response::Of::Accepted(_))
            })
        );
        if !went {
            self.not_gone(agent, &id, kept, None);
        }
    }

    /// A first message that did not plainly reach the agent. A chat showing
    /// it gives it back as it does any prompt the agent refused, or asks
    /// whether one that may not have arrived should go again; `refused`
    /// says why when the session does not know it already, as for a file
    /// that could not be stored, whose message comes back without it. With
    /// no chat showing it, the message waits as the agent's draft, ahead of
    /// what its composer was left with.
    fn not_gone(&self, agent: &Agent, id: &[u8], kept: wire::Draft, refused: Option<String>) {
        let session = self.session.upgrade();
        if let Some(session) = &session
            && self.fleet.in_chat(&self.key, session)
        {
            let Some(why) = refused else {
                return;
            };
            session.apply(Msg::Discard(id.to_vec()));
            if let Some(mut input) = inputs::prompt(agent.kind(), &kept.text, kept.attachments) {
                input.input_id = id.to_vec();
                session.apply(Msg::Send(input));
                let refused = rejected(wire::Refusal::Unspecified, Some(why));
                session.apply(Msg::Sent(id.to_vec(), InputOutcome::Reply(refused)));
            }
            return;
        }
        if let Some(session) = &session {
            session.apply(Msg::Discard(id.to_vec()));
        }
        let drafts = self.fleet.drafts();
        let draft = joined([kept].into_iter().chain(drafts.held(&self.key)));
        drafts.keep(self.fleet.client().clone(), &self.key, draft);
    }
}

fn accepted() -> SendInputResponse {
    SendInputResponse {
        of: Some(send_input_response::Of::Accepted(wire::Accepted {
            queued: false,
        })),
    }
}

fn rejected(refusal: wire::Refusal, detail: Option<String>) -> SendInputResponse {
    SendInputResponse {
        of: Some(send_input_response::Of::Rejected(wire::Rejected {
            refusal: refusal as i32,
            detail,
        })),
    }
}

/// A draft less the attachments holding one of `hashes`, each with its
/// place in the text.
fn without_files(text: &str, attachments: Vec<Attachment>, hashes: &[&[u8]]) -> wire::Draft {
    let mut remaining = attachments.into_iter();
    let mut draft = wire::Draft::default();
    for c in text.chars() {
        if c != ui_view::PLACEHOLDER {
            draft.text.push(c);
            continue;
        }
        let Some(attachment) = remaining.next() else {
            continue;
        };
        let lost = matches!(
            &attachment.of,
            Some(wire::attachment::Of::Image(blob) | wire::attachment::Of::File(blob))
                if hashes.contains(&blob.hash.as_slice())
        );
        if !lost {
            draft.text.push(c);
            draft.attachments.push(attachment);
        }
    }
    draft
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_that_was_not_stored_leaves_the_draft_with_its_mark() {
        let blob = |hash: u8, name: &str| BlobRef {
            hash: vec![hash],
            name: name.into(),
            mime: "image/png".into(),
            ..Default::default()
        };
        let image = |hash, name| Attachment {
            of: Some(wire::attachment::Of::Image(blob(hash, name))),
            ..Default::default()
        };
        let p = ui_view::PLACEHOLDER;
        let draft = without_files(
            &format!("a{p}b{p}c"),
            vec![image(1, "kept.png"), image(2, "lost.png")],
            &[&[2]],
        );
        assert_eq!(draft.text, format!("a{p}bc"));
        assert_eq!(draft.attachments, vec![image(1, "kept.png")]);
    }

    /// A new agent's row, until the fleet lists it, is the one asked for:
    /// starting, under the kind its host starts the provider as.
    #[test]
    fn a_new_agent_stands_as_asked_until_it_is_listed() {
        let request = |provider: &str| CreateAgentRequest {
            agent_id: b"new".to_vec(),
            provider: provider.into(),
            name: Some("fresh".into()),
            folder: "/src".into(),
            ..CreateAgentRequest::default()
        };
        let claude = asked(b"host", &request("claude"));
        assert_eq!(claude.kind(), wire::Kind::Claude);
        assert_eq!(claude.phase(), wire::Phase::Starting);
        assert_eq!(claude.lifecycle(), wire::Lifecycle::Live);
        assert_eq!(claude.name, "fresh");
        assert_eq!(asked(b"host", &request("codex")).kind(), wire::Kind::Codex);
        assert_eq!(asked(b"host", &request("opencode")).kind(), wire::Kind::Acp);
    }
}
