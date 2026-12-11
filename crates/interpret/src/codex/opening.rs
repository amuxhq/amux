//! Opening the agent's thread on a new app server. The agent process
//! sends `initialize` as the server starts; from its answer on, the
//! interpreter sends the rest: `initialized`, then the request that opens
//! the agent's thread (a new thread, a fork of its parent's, or its own
//! resumed), and that request again while another server still holds the
//! thread.

use codex_protocol::client::{ThreadForkParams, ThreadResumeParams, ThreadStartParams};
use codex_protocol::thread::{ApprovalPolicy, ApprovalsReviewer, AskForApproval, SandboxMode};
use codex_protocol::{ClientMessage, ClientNotification, ClientRequest, RequestId, RpcError};
use serde::{Deserialize, Serialize};
use wire::AgentSpec;

use super::{RESUME_REQUEST, State, THREAD_REQUEST, permission};
use crate::{Effect, Emit};

/// How long Codex's app server has to answer `initialize`, from the first
/// tick the interpreter hears in its process, so a server that runs but
/// never answers does not leave the agent starting for good. Codex answers
/// in well under a second; the rest is room for a slow machine's first
/// start.
pub const INITIALIZE_WAIT_MS: i64 = 60_000;
/// How long the opening keeps asking for a thread another Codex server
/// still writes. A killed agent's server is told to finish by its tether,
/// but Codex can take seconds to exit and holds the thread until it does.
const WRITER_WAIT_MS: i64 = 30_000;
/// The pause before asking again for a thread another server holds.
const WRITER_RETRY_MS: i64 = 250;

/// What this incarnation's spec says the thread is opened with. A thread's
/// model and permission are the spec's settings; the effort and the
/// permission also reach Codex as configuration when the agent process
/// starts it, which a fork does not inherit.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct OpenWith {
    model: Option<String>,
    permission: Option<String>,
    effort: Option<String>,
    /// The parent's thread a forked agent's first thread copies.
    fork: Option<String>,
    /// The thread the last incarnation saved, as the agent process read
    /// it: the one to resume should the state have lost its own.
    saved: Option<String>,
    /// The fork copies a chat from outside amux.
    #[serde(default)]
    outside: bool,
    /// What that chat's copy opens with, as the agent process told it; its
    /// turns come with the fork's answer.
    #[serde(default)]
    continued: Option<crate::Continued>,
}

impl OpenWith {
    pub(super) fn of(spec: &AgentSpec) -> Self {
        let settings = spec
            .config
            .as_ref()
            .and_then(|config| config.settings.clone())
            .unwrap_or_default();
        Self {
            model: settings.model,
            permission: settings.permission,
            effort: settings.effort,
            fork: spec.fork.as_ref().map(|fork| fork.session.clone()),
            saved: None,
            outside: spec.fork.as_ref().is_some_and(|fork| fork.outside),
            continued: None,
        }
    }
}

/// How far opening the thread has got in this process.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(super) enum Opening {
    /// Waiting for the answer to the agent process's `initialize`, since
    /// the first tick this process heard; None until it hears one.
    Initializing { since_ms: Option<i64> },
    /// The request that opens the thread went at `sent_ms`, as `request`.
    /// Refused while another server holds the thread, it goes again at
    /// `again_ms`.
    Asked {
        request: String,
        sent_ms: i64,
        again_ms: Option<i64>,
    },
    /// Nothing more to send: the thread answered, or the opening gave up.
    #[default]
    Done,
}

/// A new thread in `cwd` on `model`, with the approval, reviewer and
/// sandbox `permission` names.
pub(super) fn thread_start(
    cwd: &str,
    model: Option<String>,
    permission_value: Option<&str>,
) -> ThreadStartParams {
    let named = permission_value.and_then(permission);
    ThreadStartParams {
        cwd: (!cwd.is_empty()).then(|| cwd.to_owned()),
        model,
        approval_policy: named
            .map(|named| AskForApproval::Named(ApprovalPolicy::parse(named.approval_policy))),
        approvals_reviewer: named.map(|named| ApprovalsReviewer::parse(named.approvals_reviewer)),
        sandbox: named.map(|named| SandboxMode::parse(named.sandbox)),
        ..Default::default()
    }
}

impl State {
    /// The thread the agent's conversation is, to resume in a later
    /// incarnation: its own, else the one the agent process found saved.
    fn thread_to_resume(&self) -> Option<String> {
        (self.incarnation > 1)
            .then(|| self.thread_id.clone().or_else(|| self.launch.saved.clone()))
            .flatten()
    }

    /// Resumes `thread_id` in the agent's folder on the spec's model,
    /// without its turns, as Codex's own app resumes: a long thread's whole
    /// history can outgrow one message, and the interpreter needs only the
    /// thread.
    pub(super) fn resume_params(&self, thread_id: String) -> ThreadResumeParams {
        ThreadResumeParams {
            thread_id,
            cwd: (!self.folder.is_empty()).then(|| self.folder.clone()),
            model: self.launch.model.clone(),
            exclude_turns: Some(true),
            ..Default::default()
        }
    }

    /// A fork of the parent's thread on the agent's own model, effort and
    /// permission: a fork takes Codex's configured default model rather
    /// than the parent's, and the parent's approval and sandbox rather than
    /// the agent's, unless each is given.
    fn fork_params(&self, thread_id: String) -> ThreadForkParams {
        let named = self.launch.permission.as_deref().and_then(permission);
        let effort = self.launch.effort.clone().map(|effort| {
            let mut overrides = serde_json::Map::new();
            overrides.insert(
                "model_reasoning_effort".to_owned(),
                serde_json::Value::String(effort),
            );
            overrides
        });
        ThreadForkParams {
            thread_id,
            cwd: (!self.folder.is_empty()).then(|| self.folder.clone()),
            model: self.launch.model.clone(),
            approval_policy: named
                .map(|named| AskForApproval::Named(ApprovalPolicy::parse(named.approval_policy))),
            approvals_reviewer: named
                .map(|named| ApprovalsReviewer::parse(named.approvals_reviewer)),
            sandbox: named.map(|named| SandboxMode::parse(named.sandbox)),
            config: effort,
            // A chat continued from outside amux shows its earlier turns.
            exclude_turns: Some(self.launch.continued.is_none()),
            ..Default::default()
        }
    }

    /// The agent process's word on what it found on disk.
    pub(super) fn launched(&mut self, launch: crate::Launch) {
        self.launch.saved = launch.conversation;
        self.launch.continued = launch.continued;
    }

    /// Whether the first prompt waits to be drawn: a chat continued from
    /// outside amux draws its earlier turns first, once the copy is made.
    pub(super) fn holds_opening(&self) -> bool {
        self.launch.outside && !matches!(self.opening, Opening::Done)
    }

    /// What a chat continued from outside amux opens with, once: the turns
    /// of the copy Codex made, each its prompt and the answer that ended
    /// it.
    pub(super) fn take_continued(
        &mut self,
        turns: &[codex_protocol::thread::Turn],
    ) -> Option<crate::Continued> {
        let mut continued = self.launch.continued.take()?;
        continued.turns = turns.iter().filter_map(past_turn).collect();
        Some(continued)
    }

    /// Codex answered `initialize`: the thread is opened, unless Codex
    /// refused, which ends the incarnation with its words.
    pub(super) fn initialized(&mut self, emit: &mut Emit, result: Result<(), &RpcError>) {
        if !matches!(self.opening, Opening::Initializing { .. }) {
            return;
        }
        if let Err(error) = result {
            self.opening = Opening::Done;
            return self.refused_to_start(emit, error);
        }
        // A later incarnation resumes its thread; a forked agent's first
        // thread is a copy of its parent's, answered as a new thread is, so
        // it is the conversation the next incarnation resumes.
        let request = match (self.thread_to_resume(), self.launch.fork.clone()) {
            (Some(thread), _) => (
                RESUME_REQUEST,
                ClientRequest::ThreadResume(self.resume_params(thread)),
            ),
            (None, Some(parent)) => (
                THREAD_REQUEST,
                ClientRequest::ThreadFork(self.fork_params(parent)),
            ),
            (None, None) => (
                THREAD_REQUEST,
                ClientRequest::ThreadStart(thread_start(
                    &self.folder,
                    self.launch.model.clone(),
                    self.launch.permission.as_deref(),
                )),
            ),
        };
        let (id, request) = request;
        let initialized = ClientMessage::notification(ClientNotification::Initialized(()));
        emit.effect(Effect::ProviderWrite(codex_protocol::encode(&initialized)));
        let request = codex_protocol::encode(&ClientMessage::request(
            RequestId::String(id.to_owned()),
            request,
        ));
        emit.effect(Effect::ProviderWrite(request.clone()));
        self.opening = Opening::Asked {
            request: String::from_utf8(request).expect("JSON is UTF-8"),
            sent_ms: self.shared.now_ms(),
            again_ms: None,
        };
    }

    /// Whether `error`, answering request `id`, is another server's hold on
    /// the thread the opening asks for, which is asked for again shortly:
    /// a refusal handed on would end the incarnation.
    pub(super) fn thread_held(&mut self, id: &str, error: &RpcError) -> bool {
        let now = self.shared.now_ms();
        let Opening::Asked {
            sent_ms, again_ms, ..
        } = &mut self.opening
        else {
            return false;
        };
        let held = (id == THREAD_REQUEST || id == RESUME_REQUEST)
            && error.message.contains("active writer")
            && now < *sent_ms + WRITER_WAIT_MS;
        if held {
            *again_ms = Some(now + WRITER_RETRY_MS);
        }
        held
    }

    /// The opening's thread was answered, or no more is to be asked.
    pub(super) fn opened(&mut self) {
        self.opening = Opening::Done;
    }

    /// The clock moved: the first tick starts the wait for `initialize`'s
    /// answer, the wait's end gives up on a server that never answered,
    /// and a held thread is asked for again when its pause is over.
    pub(super) fn opening_tick(&mut self, emit: &mut Emit, at_ms: i64) {
        match &mut self.opening {
            Opening::Initializing { since_ms: None } => {
                self.opening = Opening::Initializing {
                    since_ms: Some(at_ms),
                };
            }
            Opening::Initializing {
                since_ms: Some(since),
            } if at_ms >= *since + INITIALIZE_WAIT_MS => {
                self.opening = Opening::Done;
                emit.effect(Effect::Unstarted {
                    why: format!(
                        "Codex did not answer initialize within {} seconds",
                        INITIALIZE_WAIT_MS / 1000
                    ),
                });
            }
            Opening::Asked {
                request,
                again_ms: Some(again),
                ..
            } if at_ms >= *again => {
                let request = request.clone().into_bytes();
                if let Opening::Asked { again_ms, .. } = &mut self.opening {
                    *again_ms = None;
                }
                emit.effect(Effect::ProviderWrite(request));
            }
            _ => {}
        }
    }

    /// When the opening next wants to hear the clock.
    pub(super) fn opening_wake(&self) -> Option<i64> {
        match &self.opening {
            Opening::Initializing {
                since_ms: Some(since),
            } => Some(since + INITIALIZE_WAIT_MS),
            Opening::Asked {
                again_ms: Some(again),
                ..
            } => Some(*again),
            _ => None,
        }
    }
}

/// One of Codex's turns as a continued chat shows it: the person's words
/// and the turn's final answer, else its last message.
fn past_turn(turn: &codex_protocol::thread::Turn) -> Option<crate::PastTurn> {
    use codex_protocol::items::{MessagePhase, ThreadItem, UserInput};
    let prompt = turn.items.iter().find_map(|item| match item {
        ThreadItem::UserMessage(message) => Some(
            message
                .content
                .iter()
                .filter_map(|input| match input {
                    UserInput::Text(text) => Some(text.text.as_str()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("\n"),
        ),
        _ => None,
    })?;
    let messages: Vec<_> = turn
        .items
        .iter()
        .filter_map(|item| match item {
            ThreadItem::AgentMessage(message) => Some(message),
            _ => None,
        })
        .collect();
    let reply = messages
        .iter()
        .rev()
        .find(|message| message.phase != Some(MessagePhase::Commentary))
        .or(messages.last())
        .map(|message| message.text.clone())
        .unwrap_or_default();
    Some(crate::PastTurn {
        prompt,
        reply,
        at_ms: None,
    })
}
