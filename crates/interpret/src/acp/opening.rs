//! Opening the agent's session in a new process. The agent process sends
//! `initialize` as the agent starts; from its answer on, the interpreter
//! decides and sends the rest: whether the agent speaks amux's version of
//! ACP, how the session opens (new, forked, resumed or loaded), and the
//! request that opens it, sent again when a person may have signed in.

use acp_protocol::agent::InitializeResponse;
use acp_protocol::client::{
    ForkSessionRequest, LoadSessionRequest, NewSessionRequest, PROTOCOL_VERSION,
    ResumeSessionRequest,
};
use acp_protocol::session::{McpServer, McpServerStdio};
use acp_protocol::{ClientMessage, ClientRequest, Extra, RequestId};
use serde::{Deserialize, Serialize};
use wire::AgentSpec;

use super::{LOAD_REQUEST, NEW_SESSION_REQUEST, Opening, RESUME_REQUEST, State, opening_or_fork};
use crate::shared::AMUX_TOOL_SERVER;
use crate::{Effect, Emit};

/// How long an ACP agent has to answer each request that opens its
/// session (`initialize`, then the session's own), from the first tick the
/// interpreter hears in its process: long enough for an agent that loads a
/// lot at its start, or reaches a slow network for its sign-in.
pub const ANSWER_WAIT_MS: i64 = 60_000;

/// Whether the agent speaks amux's version of ACP, as its `initialize`
/// answer says: an agent may answer with an older one, whose messages amux
/// cannot be sure to read. The error says so in words for a person.
pub fn speaks(agent: &str, init: &InitializeResponse) -> Result<(), String> {
    if init.protocol_version == PROTOCOL_VERSION {
        return Ok(());
    }
    Err(format!(
        "{agent} speaks version {} of the Agent Client Protocol; amux speaks version {PROTOCOL_VERSION}",
        init.protocol_version
    ))
}

/// What this incarnation's session is opened with, from its spec and the
/// agent process's word on what it launched.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct OpenWith {
    /// The agent's folder.
    folder: String,
    /// The parent's session a forked agent's first session copies.
    fork: Option<String>,
    /// That session is a chat from outside amux, whose history is drawn.
    #[serde(default)]
    outside: bool,
    /// When that chat was last used, where that is known.
    #[serde(default)]
    pub(super) last_used_ms: Option<i64>,
    /// The agent takes more folders than its working one.
    #[serde(default)]
    takes_folders: bool,
    /// What the agent process found and set up: the session the last
    /// incarnation saved, the folders the session may also read, and
    /// amux's tool server.
    launch: crate::Launch,
}

impl OpenWith {
    pub(super) fn of(spec: &AgentSpec) -> Self {
        Self {
            folder: spec.folder.clone(),
            fork: spec.fork.as_ref().map(|fork| fork.session.clone()),
            outside: spec.fork.as_ref().is_some_and(|fork| fork.outside),
            last_used_ms: spec.fork.as_ref().and_then(|fork| fork.last_used_at_ms),
            takes_folders: false,
            launch: crate::Launch::default(),
        }
    }

    fn servers(&self) -> Vec<McpServer> {
        self.launch
            .tool_server
            .iter()
            .map(|(command, args)| {
                McpServer::Stdio(McpServerStdio {
                    name: AMUX_TOOL_SERVER.to_owned(),
                    command: command.clone(),
                    args: args.clone(),
                    env: Vec::new(),
                    meta: None,
                    extra: Extra::new(),
                })
            })
            .collect()
    }

    /// The folders beyond its working one, for an agent that takes them.
    fn folders(&self) -> Option<Vec<String>> {
        (self.takes_folders && !self.launch.folders.is_empty()).then(|| self.launch.folders.clone())
    }

    /// The request that opens the session `opening` names, under the id
    /// its answer is read by; None for a conversation no new process can
    /// reopen.
    pub(super) fn request(&self, opening: &Opening) -> Option<Vec<u8>> {
        let cwd = self.folder.clone();
        let folders = self.folders();
        let (id, request) = match opening {
            Opening::New => (
                NEW_SESSION_REQUEST,
                ClientRequest::SessionNew(NewSessionRequest {
                    cwd,
                    additional_directories: folders,
                    mcp_servers: self.servers(),
                    system_prompt: None,
                    meta: None,
                    extra: Extra::new(),
                }),
            ),
            Opening::Resume(session) => (
                RESUME_REQUEST,
                ClientRequest::SessionResume(ResumeSessionRequest {
                    session_id: session.clone(),
                    cwd,
                    additional_directories: folders,
                    mcp_servers: Some(self.servers()),
                    system_prompt: None,
                    meta: None,
                    extra: Extra::new(),
                }),
            ),
            Opening::Load(session) => (
                LOAD_REQUEST,
                ClientRequest::SessionLoad(LoadSessionRequest {
                    mcp_servers: self.servers(),
                    cwd,
                    additional_directories: folders,
                    session_id: session.clone(),
                    system_prompt: None,
                    meta: None,
                    extra: Extra::new(),
                }),
            ),
            // Answered as a new session is.
            Opening::Fork(session) => (
                NEW_SESSION_REQUEST,
                ClientRequest::SessionFork(ForkSessionRequest {
                    session_id: session.clone(),
                    cwd,
                    additional_directories: folders,
                    mcp_servers: Some(self.servers()),
                    system_prompt: None,
                    meta: None,
                    extra: Extra::new(),
                }),
            ),
            Opening::Unresumable | Opening::Unforkable | Opening::Uncontinuable => return None,
        };
        Some(acp_protocol::encode(&ClientMessage::request(
            RequestId::String(id.to_owned()),
            request,
        )))
    }
}

/// How far opening the session has got in this process.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(super) enum Start {
    /// Waiting for the answer to the agent process's `initialize`, since
    /// the first tick this process heard; None until it hears one.
    Initializing { since_ms: Option<i64> },
    /// The request that opens the session went at `sent_ms`, as `method`.
    Asked { method: String, sent_ms: i64 },
    /// Nothing more to wait for: the session answered, or the opening gave
    /// up.
    #[default]
    Done,
}

/// Whether an ACP agent takes more folders than its working one.
fn takes_folders(init: &InitializeResponse) -> bool {
    init.agent_capabilities.as_ref().is_some_and(|caps| {
        // Antigravity writes each capability again in snake case.
        [&caps.session_capabilities, &caps.session_capabilities_again]
            .into_iter()
            .flatten()
            .any(|session| matches!(session.additional_directories, Some(Some(_))))
    })
}

impl State {
    /// The agent process's word on what it launched.
    pub(super) fn launched(&mut self, launch: crate::Launch) {
        self.open_with.launch = launch;
    }

    /// How the session opens after `initialize` answered `init`: the
    /// agent's own conversation where it has one (the one the agent process
    /// found saved, should the state have lost its own), else a fork of its
    /// parent's or a new one.
    pub(super) fn opening(&self, init: &InitializeResponse) -> Opening {
        let saved = self
            .session_id
            .clone()
            .or_else(|| self.open_with.launch.conversation.clone());
        opening_or_fork(
            init,
            saved.as_deref(),
            self.open_with.fork.as_deref(),
            self.open_with.outside,
        )
    }

    /// Whether the session that opens is a fresh copy of a chat from
    /// outside amux, whose history is drawn first. Once it is made, later
    /// incarnations reopen that copy.
    pub(super) fn continues_outside(&self) -> bool {
        self.open_with.outside && self.open_with.launch.conversation.is_none()
    }

    /// Whether the first prompt waits to be drawn: the history of a chat
    /// continued from outside amux goes above it.
    pub(super) fn holds_opening(&self) -> bool {
        self.in_history() || self.continues_outside() && self.session_id.is_none()
    }

    /// No copy is coming in this process: the first prompt waits no longer.
    pub(super) fn release_opening(&mut self) {
        self.open_with.outside = false;
    }

    /// Sends the request that opens the session, and keeps it to ask again
    /// should the agent want a sign-in first.
    pub(super) fn open_session(&mut self, emit: &mut Emit, init: &InitializeResponse) {
        self.open_with.takes_folders = takes_folders(init);
        let opening = self.opening(init);
        self.ask_to_open(emit, &opening);
    }

    pub(super) fn ask_to_open(&mut self, emit: &mut Emit, opening: &Opening) {
        let Some(request) = self.open_with.request(opening) else {
            self.start = Start::Done;
            return;
        };
        let method = match opening {
            Opening::Resume(_) => "session/resume",
            Opening::Load(_) => "session/load",
            Opening::Fork(_) => "session/fork",
            Opening::New | Opening::Unresumable | Opening::Unforkable | Opening::Uncontinuable => {
                "session/new"
            }
        };
        self.start = Start::Asked {
            method: method.to_owned(),
            sent_ms: self.shared.now_ms(),
        };
        self.opening_request = Some(String::from_utf8(request.clone()).expect("JSON is UTF-8"));
        emit.effect(Effect::ProviderWrite(request));
    }

    /// The request that opened the session, sent again.
    pub(super) fn ask_to_open_again(&mut self, emit: &mut Emit) {
        if let Some(request) = &self.opening_request {
            emit.effect(Effect::ProviderWrite(request.clone().into_bytes()));
        }
    }

    /// The clock moved: the first tick starts the wait for `initialize`'s
    /// answer, and a request of the opening left unanswered past its wait
    /// gives up on an agent that never answered.
    pub(super) fn start_tick(&mut self, emit: &mut Emit, at_ms: i64) {
        let late = match &self.start {
            Start::Initializing { since_ms: None } => {
                self.start = Start::Initializing {
                    since_ms: Some(at_ms),
                };
                return;
            }
            Start::Initializing {
                since_ms: Some(since),
            } if at_ms >= since + ANSWER_WAIT_MS => "initialize".to_owned(),
            Start::Asked { method, sent_ms } if at_ms >= sent_ms + ANSWER_WAIT_MS => method.clone(),
            _ => return,
        };
        self.start = Start::Done;
        emit.effect(Effect::Unstarted {
            why: format!(
                "{} did not answer {late} within {} seconds",
                self.agent,
                ANSWER_WAIT_MS / 1000
            ),
        });
    }

    /// When the opening next wants to hear the clock.
    pub(super) fn start_wake(&self) -> Option<i64> {
        match &self.start {
            Start::Initializing {
                since_ms: Some(since),
            } => Some(since + ANSWER_WAIT_MS),
            Start::Asked { sent_ms, .. } => Some(sent_ms + ANSWER_WAIT_MS),
            _ => None,
        }
    }
}
