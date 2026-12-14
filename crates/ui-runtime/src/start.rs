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
//! A file attached in the chat while the agent is being made waits as the
//! first message's do: the session holds its bytes, stores them once the
//! agent exists and before any message that carries them. One that cannot be
//! stored stays held, and its message comes back whole with why, so sending
//! it again tries the file again.
//!
//! A create whose answer was lost refused nothing: the host may have made the
//! agent, and a second start would be a second agent. So its chat stays as it
//! is and says it is not known ([`Session::start_unknown`]), and nothing is
//! sent until the fleet lists the agent, from when the start goes on as if it
//! had been answered.
//!
//! An agent its host refuses to make has no chat to give anything back, so
//! [`NotMade`] carries what was written in it after the first message, sent
//! or not, and the files held for it, for the client to put after the
//! message it started from.

use std::sync::Arc;

use client::RpcError;
use tokio::task::JoinHandle;
use ui_state::{AgentKey, InputOutcome, Msg};
use wire::{
    Agent, Attachment, BlobRef, CreateAgentRequest, Input, SendInputResponse, send_input_response,
};

use crate::fleet::{HELD, Inner};
use crate::session::Session;
use crate::{Fleet, inputs};

/// A file attached to a message before the agent it is for exists to store
/// it, held by the client until then.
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
    answer: JoinHandle<Result<Option<Agent>, Box<NotMade>>>,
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
    /// The files held for the agent, those the messages above carry among
    /// them.
    pub files: Vec<HeldFile>,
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
    /// The agent as its host made it, or why it was not made; None when the
    /// answer was lost, which the agent's chat says from then on. The fleet
    /// holds a refused agent's session until this says so, however soon the
    /// host answered, so its chat always opens first; a chat still showing
    /// it reads as ended.
    pub async fn answered(self) -> Result<Option<Agent>, Box<NotMade>> {
        let answer = self.answer.await.unwrap_or_else(|error| {
            Err(Box::new(NotMade {
                error: RpcError::Transport(format!("the start stopped: {error}")),
                sent: Vec::new(),
                unsent: None,
                files: Vec::new(),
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
    pub fn start(
        &self,
        host: &[u8],
        request: CreateAgentRequest,
        mut first: FirstMessage,
    ) -> Start {
        let inner = self.inner.clone();
        let key = AgentKey {
            host: host.to_vec(),
            agent: request.agent_id.clone(),
        };
        let mut agent = asked(host, &request);
        // Listed from the press, it sorts as an agent that started now.
        let now_ms = inner.clock().now_ms();
        agent.created_at_ms = now_ms;
        agent.status_mut().phase_since_ms = now_ms;
        let drawn = (!first.is_blank())
            .then(|| inputs::prompt(agent.kind(), &first.text, first.attachments.clone()))
            .flatten()
            .map(|input| Input {
                input_id: first.input_id.clone(),
                ..input
            });
        let files = std::mem::take(&mut first.files);
        let with_files = !files.is_empty();
        let session = Arc::new(Session::new_agent(
            inner.client().clone(),
            agent,
            (HELD.tail, HELD.cap),
            inner.clock(),
            inner.catalogues(),
            drawn.clone(),
            files,
        ));
        inner.hold_starting(key.clone(), session.clone());
        let started = Starting {
            fleet: inner.clone(),
            key: key.clone(),
            host: host.to_vec(),
            session,
            drawn,
            with_files,
        };
        Start {
            key,
            fleet: inner,
            answer: tokio::spawn(started.run(request, first)),
        }
    }
}

/// The agent as the create asks for it, standing in for its row until the
/// fleet lists it: the row home lists and the chat draws meanwhile.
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
    session: Arc<Session>,
    /// The first message as its session draws it.
    drawn: Option<Input>,
    /// The first message carries files, which its session holds.
    with_files: bool,
}

impl Starting {
    async fn run(
        self,
        mut request: CreateAgentRequest,
        first: FirstMessage,
    ) -> Result<Option<Agent>, Box<NotMade>> {
        if !self.with_files && !first.is_blank() {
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
        match made {
            Ok(agent) => {
                self.made(first).await;
                Ok(Some(agent))
            }
            Err(error) if left(&error) => {
                if self.session.answer_lost() {
                    let agent = self.session.state().agent().clone();
                    self.made(first).await;
                    return Ok(Some(agent));
                }
                let client = self.fleet.client().clone();
                self.fleet.drafts().made(client, &self.key);
                tokio::spawn(self.once_listed(first));
                Ok(None)
            }
            Err(error) => {
                let unsent = self.fleet.drafts().failed(&self.key);
                let (sent, files) = self.session.refuse(error.clone(), &first.input_id);
                Err(Box::new(NotMade {
                    error,
                    sent,
                    unsent,
                    files,
                }))
            }
        }
    }

    /// Goes on with a start whose answer was lost once the fleet lists its
    /// agent, however long that takes. Holds neither the fleet nor the
    /// session meanwhile: the wait is over with them.
    fn once_listed(self, first: FirstMessage) -> impl Future<Output = ()> + Send + use<> {
        let found = self.session.found();
        let Starting {
            fleet,
            key,
            host,
            session,
            drawn,
            with_files,
        } = self;
        let (fleet, session) = (Arc::downgrade(&fleet), Arc::downgrade(&session));
        async move {
            if !found.await {
                return;
            }
            let (Some(fleet), Some(session)) = (fleet.upgrade(), session.upgrade()) else {
                return;
            };
            let starting = Starting {
                fleet,
                key,
                host,
                session,
                drawn,
                with_files,
            };
            starting.made(first).await;
        }
    }

    /// The agent exists: its session streams once the fleet lists it, and
    /// what of its first message did not go with the create goes.
    async fn made(&self, first: FirstMessage) {
        self.fleet.made_start(&self.key);
        // Words alone went with the create, which took them.
        if !self.with_files
            && let Some(drawn) = &self.drawn
        {
            self.session.apply(Msg::Sent(
                drawn.input_id.clone(),
                InputOutcome::Reply(accepted()),
            ));
        }
        if self.session.made() {
            self.fleet.begin(&self.key, &self.session);
        }
        if self.with_files
            && let Some(drawn) = self.drawn.clone()
        {
            self.first_message(drawn, first).await;
        }
        self.session.first_gone().await;
        let client = self.fleet.client().clone();
        self.fleet.drafts().made(client, &self.key);
    }

    /// Sends the first message, `drawn` in its session, which stores its
    /// files first. One that did not plainly reach the agent is for a chat
    /// showing it to give back, as it does any prompt the agent refused, or
    /// to ask whether one that may not have arrived should go again. With no
    /// chat showing it, the message waits as the agent's draft, ahead of
    /// what its composer was left with.
    async fn first_message(&self, drawn: Input, first: FirstMessage) {
        let outcome = self.session.send_first(drawn).await.outcome;
        let went = matches!(
            &outcome,
            InputOutcome::Reply(SendInputResponse {
                of: Some(send_input_response::Of::Accepted(_))
            })
        );
        if went || self.fleet.in_chat(&self.key, &self.session) {
            return;
        }
        self.session.apply(Msg::Discard(first.input_id));
        let kept = wire::Draft {
            text: first.text,
            attachments: first.attachments,
        };
        let drafts = self.fleet.drafts();
        let client = self.fleet.client().clone();
        let left = drafts.kept(&client, &self.key).await;
        let draft = joined([kept].into_iter().chain(left));
        drafts.keep(client, &self.key, draft);
    }
}

/// Whether a create that failed may have reached the host all the same.
fn left(error: &RpcError) -> bool {
    error.uncertain() && !matches!(error, RpcError::NoConnection(_))
}

fn accepted() -> SendInputResponse {
    SendInputResponse {
        of: Some(send_input_response::Of::Accepted(wire::Accepted {
            queued: false,
        })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only a create that went out and was lost may have made an agent. One
    /// with no connection to go out on, or that the node could not carry to
    /// its host, made none.
    #[test]
    fn only_a_create_that_left_may_have_made_an_agent() {
        let lost = wire::Error::new(wire::ErrorCode::Aborted, "the link failed");
        assert!(left(&RpcError::Refused(lost)));
        assert!(left(&RpcError::Transport("connection reset".into())));
        assert!(!left(&RpcError::NoConnection("no such file".into())));
        let unreachable = wire::ErrorReason::HostUnreachable;
        assert!(!left(&RpcError::Refused(wire::Error::because(
            unreachable,
            "desk is not reachable"
        ))));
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
