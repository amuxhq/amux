//! Inputs and agent messages.
//!
//! A person's input is relayed to the agent over its control socket and
//! the interpreter's verdict comes back as the answer; the daemon answers
//! only for an agent that has exited, and wakes a suspended one with it. An agent message goes to the daemon
//! core, which hands it through the recipient's lane and answers once the
//! recipient has accepted it; what stays here is setting the sender of a
//! message for another host, and bringing the files a message carries to
//! the recipient's host before it is sent.

use std::future::Future;
use std::time::Duration;

use daemon_core::Startable;
use daemon_core::payload::{CallError, ClientRequest, MessageRefusal, Status as CoreStatus};
use store::StoreError;
use tokio::sync::oneshot;
use uuid::Uuid;
use wire::{
    AgentRef, Envelope, ErrorCode, Lifecycle, Refusal, Rejected, SendInputRequest,
    SendInputResponse, SendMessageResponse, ctl_frame, envelope, send_input_response, sender,
};

use crate::api::Caller;
use crate::driver::{Ask, Delivered};
use crate::handle::Host;
use crate::own_agents;
use crate::runtime::{AgentId, ProfileRuntime, Sent, core_agent, ms, registry_error};

/// How long an input waits for the agent to be connected.
const CONNECT_PATIENCE: Duration = Duration::from_secs(5);

#[derive(Debug, thiserror::Error)]
pub enum RelayError {
    #[error("no agent with that id")]
    NoAgent,
    #[error("the request carries no input")]
    NoInput,
    #[error("the agent lives on another host")]
    OtherHost,
    #[error("the agent is not connected")]
    Unavailable,
    #[error("the agent's answer was lost; the input may or may not have arrived")]
    Lost,
    #[error("{}", said(.0))]
    Rejected(Rejected),
    #[error("the recipient's incarnation the message was for has ended")]
    Stale,
    #[error("resuming the agent: {0:?}")]
    Resume(daemon_core::Refusal),
    /// A person's input to a suspended agent could not wake it.
    #[error("waking the agent: {0}")]
    Wake(crate::runtime::RegistryError),
    /// A file the message carries could not be brought to the recipient's
    /// host, so the recipient could not open it; the message is not sent.
    #[error("the message's attachment {name} could not be brought to the recipient: {why}")]
    Attachment { name: String, why: String },
    #[error("the store: {0}")]
    Store(#[from] StoreError),
    /// The core could not take the message, in its words.
    #[error("{0}")]
    Core(String),
}

impl RelayError {
    pub fn to_wire(&self) -> wire::Error {
        if let Self::Rejected(rejected) = self {
            return wire::Error::refused(rejected.refusal(), self.to_string());
        }
        let code = match self {
            Self::NoAgent => ErrorCode::NotFound,
            Self::NoInput => ErrorCode::InvalidArgument,
            Self::OtherHost => ErrorCode::Unimplemented,
            Self::Unavailable => ErrorCode::Unavailable,
            Self::Lost => ErrorCode::Aborted,
            Self::Rejected(_) => unreachable!("answered above"),
            // The incarnation the message was for no longer exists, which
            // tells a sending host to drop its outbox row as surely as a
            // deleted recipient does.
            Self::Stale => ErrorCode::NotFound,
            Self::Wake(error) => return error.to_wire(),
            Self::Attachment { .. } => ErrorCode::FailedPrecondition,
            Self::Resume(_) | Self::Store(_) | Self::Core(_) => ErrorCode::Internal,
        };
        wire::Error {
            code: code as i32,
            message: self.to_string(),
            details: Vec::new(),
        }
    }
}

pub(crate) fn rejected(refusal: Refusal) -> SendInputResponse {
    SendInputResponse {
        of: Some(send_input_response::Of::Rejected(refused(refusal))),
    }
}

fn refused(refusal: Refusal) -> Rejected {
    Rejected {
        refusal: refusal as i32,
        detail: None,
    }
}

fn rejection(verdict: &SendInputResponse) -> Option<&Rejected> {
    match &verdict.of {
        Some(send_input_response::Of::Rejected(rejected)) => Some(rejected),
        _ => None,
    }
}

/// Refuses a message the recipient could not read whole. Where a later
/// build added a body or an attachment, this build decodes nothing in its
/// place: delivered, it would read as an empty message, or as one with a
/// file missing.
fn readable(envelope: &Envelope) -> Result<(), RelayError> {
    let refused = |detail: &str| {
        RelayError::Rejected(Rejected {
            refusal: Refusal::Unsupported as i32,
            detail: Some(detail.to_owned()),
        })
    };
    match &envelope.body {
        None => Err(refused(
            "this device can't read what the message holds; the device needs updating",
        )),
        Some(envelope::Body::Message(message))
            if !attachments::all_readable(&message.attachments) =>
        {
            Err(refused(attachments::UNREADABLE))
        }
        Some(_) => Ok(()),
    }
}

/// A refusal as an error says it: its own words, else a sentence a sending
/// agent's model can act on. The recipient goes unnamed because the sender
/// already knows whom it addressed.
fn said(rejected: &Rejected) -> String {
    if let Some(detail) = &rejected.detail {
        return detail.clone();
    }
    match rejected.refusal() {
        Refusal::Unspecified => "the recipient refused the message",
        Refusal::ClosedAsk => "the question the message answers is no longer open",
        Refusal::NotQueued => "the message it names is no longer waiting",
        Refusal::Unsupported => "the recipient cannot take that input",
        Refusal::Draining => "the recipient is finishing its last turn and takes nothing new",
        Refusal::Exiting => "the recipient is stopping",
        Refusal::Exited => "the recipient has stopped",
        Refusal::AgentClosed => {
            "the recipient is settled, done with; only the person or its parent start it again"
        }
        Refusal::TooLong => "the message is longer than the recipient takes",
    }
    .to_owned()
}

/// A host that can hand its agents' processes an input: what sending one
/// asks of it beside its core.
pub trait Relays: Host {
    /// Hands `of` to the agent's process and waits for its verdict, which
    /// comes back under `input_id`. An agent with no process has exited.
    fn relay(
        &self,
        id: AgentId,
        input_id: Vec<u8>,
        of: ctl_frame::Of,
    ) -> impl Future<Output = Result<SendInputResponse, RelayError>>;

    /// The agent refused an input because it is leaving.
    fn mark_exiting(&self, id: AgentId);

    /// Whether this host is a sandbox.
    fn is_sandbox(&self) -> bool;
}

/// An own agent's id from request bytes: not found, or on another host.
async fn own_agent(host: &impl Host, agent_id: &[u8]) -> Result<AgentId, RelayError> {
    let id = Uuid::from_slice(agent_id).map_err(|_| RelayError::NoAgent)?;
    let by_id = agent_id.to_vec();
    match host.read(move |store| store.agent_by_id(&by_id)).await? {
        Some(row) if row.agent.host == host.id().as_bytes() => Ok(id),
        Some(_) => Err(RelayError::OtherHost),
        None => Err(RelayError::NoAgent),
    }
}

/// AgentService.SendInput: what a person says to one of this host's agents,
/// or an agent to its own child, and the verdict its interpreter gives.
pub async fn send_input(
    host: &impl Relays,
    caller: &Caller,
    request: &SendInputRequest,
) -> Result<SendInputResponse, wire::Error> {
    let refusal = "an agent sends input only to its own children";
    let id = own_agents::acting_on(host, caller, &request.agent_id, refusal).await?;
    // Input from its parent engages the child, as a message does.
    own_agents::heard_from(host, id, caller)
        .await
        .map_err(|error| error.to_wire())?;
    relay_input(host, request)
        .await
        .map_err(|error| error.to_wire())
}

/// Relays a person's input and returns the interpreter's verdict. An exited
/// agent is answered here; one that refuses as exiting is from then on
/// treated as leaving, so a resume waits for it. Every way a person sends
/// input comes here, from this host's clients or carried from another's, so
/// this is where input to an agent with no process, or to one leaving of its
/// own accord, wakes it if it is or ends up suspended (see [`wake_with`]).
///
/// In a sandbox a message also starts an agent that ended with its amux. The
/// person wrote to a chat that was idle when their device last heard of it,
/// and the machine may have died since with nobody watching.
async fn relay_input(
    host: &impl Relays,
    request: &SendInputRequest,
) -> Result<SendInputResponse, RelayError> {
    let input = request.input.clone().ok_or(RelayError::NoInput)?;
    let id = own_agent(host, &request.agent_id).await?;
    let by_id = request.agent_id.clone();
    let row = host
        .read(move |store| store.agent_by_id(&by_id))
        .await?
        .ok_or(RelayError::NoAgent)?;
    if row.lifecycle == Lifecycle::Exited as i32 {
        let refused = rejected(Refusal::Exited);
        if host.is_sandbox() && row.native.is_none() && is_prompt(&input) {
            return wake_with(host, id, input.into(), refused, Startable::LeftBehind).await;
        }
        return Ok(refused);
    }
    if row.native.is_some() {
        return send_subagent_input(host, &row, input).await;
    }
    relay_or_wake(host, id, &row, input.into(), Startable::Suspended).await
}

/// What a person says to an agent's process, and the id its verdict comes
/// back under.
#[derive(Clone)]
pub(crate) struct Said {
    pub id: Vec<u8>,
    pub of: ctl_frame::Of,
}

impl From<wire::Input> for Said {
    fn from(input: wire::Input) -> Self {
        Self {
            id: input.input_id.clone(),
            of: ctl_frame::Of::Input(input),
        }
    }
}

/// Hands it to the agent's process, or to the one it wakes where the agent has
/// none and is one of `starts`.
pub(crate) async fn relay_or_wake(
    host: &impl Relays,
    id: AgentId,
    row: &store::AgentRow,
    said: Said,
    starts: Startable,
) -> Result<SendInputResponse, RelayError> {
    // A row that says suspended has no process to relay to: asked first, the
    // wake does not write to a connection its process left behind for a
    // moment, which would lose the input.
    let gone = row.lifecycle == Lifecycle::Exited as i32
        || row.exit_cause == wire::ExitCause::Suspended as i32;
    let verdict = if gone {
        rejected(Refusal::Exited)
    } else {
        host.relay(id, said.id.clone(), said.of.clone()).await?
    };
    match rejection(&verdict).map(Rejected::refusal) {
        Some(Refusal::Exited) => wake_with(host, id, said, verdict, starts).await,
        // On its way out: as it suspends the input waits for the exit and
        // wakes it. One the daemon is stopping is answered at once, not
        // after the stop's deadline.
        Some(Refusal::Exiting) => {
            host.mark_exiting(id);
            wake_with(host, id, said, verdict, starts).await
        }
        _ => Ok(verdict),
    }
}

/// Input the agent's process could not take, as it has none or is on its way
/// out: a suspended agent, or one suspending, is woken by it, and the input
/// goes to the new process once it is connected, as it came, for its
/// interpreter's verdict. The core decides: it waits out an exit the agent
/// chose (one it refused an input for, or whose row already carries the cause
/// its journal's last step put there, so a row read as suspended is never one
/// whose process is handed the input) and then wakes it only if the exit left
/// it one of `starts`, else the input is refused as exited; an agent the
/// daemon is stopping is answered at once with the refusal the input had.
async fn wake_with(
    host: &impl Relays,
    id: AgentId,
    said: Said,
    mut refused: SendInputResponse,
    starts: Startable,
) -> Result<SendInputResponse, RelayError> {
    use crate::runtime::RegistryError;
    // Twice at most: a process found running is handed the input, and one
    // that refuses it as it suspends, or is gone by then, is woken once more.
    for _ in 0..2 {
        let wake = daemon_core::Resume {
            agent: core_agent(id),
            bootstrap: None,
            starts,
        };
        let woken = host.ask(ClientRequest::ResumeAgent(Box::new(wake))).await;
        match woken.map_err(|error| registry_error(id, error)) {
            // Running: woken now, or started by something else first. A
            // process on its way out is not one: the wake waits for it to
            // go.
            Ok(_) | Err(RegistryError::Live(_)) => {
                let verdict = host.relay(id, said.id.clone(), said.of.clone()).await?;
                match rejection(&verdict).map(Rejected::refusal) {
                    Some(Refusal::Exiting) => host.mark_exiting(id),
                    // Gone between the two: the wake decides again.
                    Some(Refusal::Exited) => {}
                    _ => return Ok(verdict),
                }
                refused = verdict;
            }
            Err(RegistryError::NotSuspended(_)) => return Ok(rejected(Refusal::Exited)),
            // The daemon is stopping it, or it did not let go of its
            // directory in time: as refused.
            Err(RegistryError::Ending(_) | RegistryError::StillLocked(_)) => {
                return Ok(refused);
            }
            Err(error) => return Err(RelayError::Wake(error)),
        }
    }
    Ok(refused)
}

/// Whether an input is a message, and not a key, a setting or an answer to
/// something an agent that ended no longer asks.
fn is_prompt(input: &wire::Input) -> bool {
    use wire::{KindInput, acp_input, claude_input, codex_input};
    match input.decode_body() {
        Some(KindInput::Claude(input)) => matches!(input.of, Some(claude_input::Of::Prompt(_))),
        Some(KindInput::Codex(input)) => matches!(input.of, Some(codex_input::Of::Prompt(_))),
        Some(KindInput::Acp(input)) => matches!(input.of, Some(acp_input::Of::Prompt(_))),
        None => false,
    }
}

/// A person's input to a provider subagent, which has no process: it goes to
/// the process of the agent that runs it, whose interpreter takes an answer
/// to the subagent's ask or a stop of its job and refuses anything else, and
/// that process's verdict is the answer.
async fn send_subagent_input(
    host: &impl Relays,
    row: &store::AgentRow,
    input: wire::Input,
) -> Result<SendInputResponse, RelayError> {
    let runs_it = row
        .parent
        .as_ref()
        .and_then(|parent| Uuid::from_slice(&parent.agent).ok())
        .ok_or(RelayError::NoAgent)?;
    let input_id = input.input_id.clone();
    let child = wire::ChildInput {
        agent_id: row.agent.agent.clone(),
        input_id: input_id.clone(),
        of: Some(wire::child_input::Of::Input(input)),
    };
    host.relay(runs_it, input_id, ctl_frame::Of::ChildInput(child))
        .await
}

impl Relays for ProfileRuntime {
    async fn relay(
        &self,
        id: AgentId,
        input_id: Vec<u8>,
        of: ctl_frame::Of,
    ) -> Result<SendInputResponse, RelayError> {
        self.relay(id, input_id, of).await
    }

    fn mark_exiting(&self, id: AgentId) {
        self.mark_exiting(id);
    }

    fn is_sandbox(&self) -> bool {
        self.sandboxed().is_some()
    }
}

impl ProfileRuntime {
    /// Sends a person's input to one of this host's agents, for a test.
    #[cfg(any(test, feature = "testing"))]
    pub async fn send_input(
        &self,
        request: &SendInputRequest,
    ) -> Result<SendInputResponse, RelayError> {
        relay_input(self, request).await
    }

    /// Hands an input or an agent message to the agent over its control
    /// connection and waits for the verdict, which comes back keyed by
    /// `input_id`: the input's id, or the message's envelope id.
    pub(crate) async fn relay(
        &self,
        id: AgentId,
        input_id: Vec<u8>,
        of: ctl_frame::Of,
    ) -> Result<SendInputResponse, RelayError> {
        let Some(handle) = self.handle(id) else {
            return Ok(rejected(Refusal::Exited));
        };
        // Each connection the watcher adopts says its Hello, and the
        // process's end says it exited: the write is tried again on either,
        // watched from before the first try so neither is missed.
        let mut connected = handle.hello.subscribe();
        let mut exited = handle.exited.subscribe();
        let (tx, rx) = oneshot::channel();
        let write = handle.expect_reply(input_id.clone(), tx);
        let frame = wire::CtlFrame { of: Some(of) };
        let launch = self.launch();
        let connect_by = tokio::time::Instant::now() + CONNECT_PATIENCE;
        loop {
            match handle.write_ctl(&frame, ms(launch.ctl_write_ms)).await {
                Sent::Written => break,
                Sent::Failed => {
                    handle.forget_reply(&input_id, write);
                    return Err(RelayError::Lost);
                }
                Sent::NoConnection => {}
            }
            if *handle.exited.borrow() {
                handle.forget_reply(&input_id, write);
                return Ok(rejected(Refusal::Exited));
            }
            let waited = tokio::select! {
                changed = connected.changed() => changed.is_ok(),
                changed = exited.changed() => changed.is_ok(),
                () = tokio::time::sleep_until(connect_by) => false,
            };
            if !waited {
                handle.forget_reply(&input_id, write);
                return Err(RelayError::Unavailable);
            }
        }
        let _handed = Handed::new(&handle);
        // Reply patience is policy time, on the profile's clock.
        let patience = self.clock().sleep_until(
            self.clock_now()
                .saturating_add_unsigned(launch.core.reply_patience_ms),
        );
        tokio::select! {
            waited = rx => match waited {
                Ok(Some(verdict)) => Ok(verdict),
                // The connection ended before the answer, or a later write
                // of the input waits in this one's place.
                Ok(None) | Err(_) => Err(RelayError::Lost),
            },
            () = patience => {
                handle.forget_reply(&input_id, write);
                Err(RelayError::Lost)
            }
        }
    }

    /// Sends one of this host's agents a message from `caller`, as
    /// AgentService's SendMessage asks. The stored sender is the caller,
    /// since the request has nowhere to name one: an agent, of this host or
    /// of the paired host it called from, or a person. Who the sender is
    /// also says who may wake the recipient: a person or its parent always,
    /// another agent unless it is closed. A person reads the same wherever
    /// they are, so a person at a paired host is stored and woken with as a
    /// person here is. Answers once the recipient has accepted.
    pub(crate) async fn send_message_by(
        &self,
        request: wire::SendMessageRequest,
        caller: &crate::api::Caller,
    ) -> Result<SendMessageResponse, RelayError> {
        let envelope = Envelope {
            from: Some(caller.sender()),
            id: request.id,
            to: Some(AgentRef {
                host_id: self.host().as_bytes().to_vec(),
                agent_id: request.agent_id,
            }),
            body: request.message.map(envelope::Body::Message),
        };
        self.send_envelope(envelope).await
    }

    /// Hands a child's report from `from`, the paired host whose daemon
    /// delivered it, to its parent here, as a message from the child. The
    /// child is the link's peer's, whoever that daemon is, so a daemon
    /// reports only for its own agents.
    pub(crate) async fn deliver_report(
        &self,
        from: crate::HostId,
        report: wire::DeliverReportRequest,
    ) -> Result<SendMessageResponse, RelayError> {
        let envelope =
            daemon_core::payload::report_envelope(from.as_bytes(), self.host().as_bytes(), report);
        self.send_envelope(envelope).await
    }

    /// Tells one of this host's agents something as amux itself, which starts
    /// a turn. Answers once the agent has it; the same `id` twice is one
    /// message.
    pub(crate) async fn tell_agent(
        &self,
        agent: AgentId,
        id: Vec<u8>,
        body: envelope::Body,
    ) -> Result<(), RelayError> {
        let envelope = Envelope {
            id,
            from: Some(wire::Sender {
                value: Some(sender::Value::Agent(wire::AgentSender {
                    agent: None,
                    name: "amux".into(),
                })),
            }),
            to: Some(AgentRef {
                host_id: self.host().as_bytes().to_vec(),
                agent_id: agent.as_bytes().to_vec(),
            }),
            body: Some(body),
        };
        self.send_envelope(envelope).await.map(drop)
    }

    /// Sends a message, its sender set by whoever took the call, to one of
    /// this host's agents.
    pub(crate) async fn send_envelope(
        &self,
        mut envelope: Envelope,
    ) -> Result<SendMessageResponse, RelayError> {
        let to = envelope.to.clone().ok_or(RelayError::NoAgent)?;
        if envelope.id.is_empty() {
            envelope.id = Uuid::new_v4().as_bytes().to_vec();
        }
        let id = own_agent(self, &to.agent_id).await?;
        readable(&envelope)?;
        if let Some(sender::Value::Agent(sender)) =
            envelope.from.as_ref().and_then(|from| from.value.as_ref())
        {
            let agent = sender.agent.clone().unwrap_or_default();
            self.bring_attachments(id, &agent.host_id, &agent.agent_id, &envelope)
                .await?;
        }
        let request = ClientRequest::SendMessage {
            envelope: Box::new(envelope),
        };
        let mut answers = self.driver().call(Ask::Ready(request), 1).await;
        loop {
            match answers.next().await {
                Some(Delivered::Answer(_)) => {}
                Some(Delivered::End(CoreStatus::Ok)) => {
                    return Ok(SendMessageResponse {});
                }
                Some(Delivered::End(CoreStatus::Failed(CallError::Message(refusal)))) => {
                    return Err(refused_message(refusal));
                }
                Some(Delivered::End(CoreStatus::Failed(CallError::NoAgent))) => {
                    return Err(RelayError::NoAgent);
                }
                Some(Delivered::End(CoreStatus::Failed(other))) => {
                    return Err(RelayError::Core(format!("{other:?}")));
                }
                // The profile stopped before the recipient answered.
                None => return Err(RelayError::Lost),
            }
        }
    }

    /// Puts the bytes of every file a message carries into the recipient's
    /// own blobs, from the sending agent's: copied when it runs on this
    /// host, fetched from its host's peer service otherwise, since only
    /// the host an agent runs on holds its files. The recipient then reads
    /// each file at a path on its own host, exactly as a person's
    /// attachment. A message from a person carries files already stored
    /// with the recipient.
    async fn bring_attachments(
        &self,
        recipient: AgentId,
        sender_host: &[u8],
        sender_agent: &[u8],
        envelope: &Envelope,
    ) -> Result<(), RelayError> {
        let blobs = self.agent_dir(recipient).join(agent_dir::BLOBS);
        let Some(envelope::Body::Message(message)) = &envelope.body else {
            return Ok(());
        };
        for blob in message.attachments.iter().flat_map(attachments::blobs) {
            let name = if blob.name.is_empty() {
                crate::blobs::hex(&blob.hash)
            } else {
                blob.name.clone()
            };
            let failed = |why: String| RelayError::Attachment {
                name: name.clone(),
                why,
            };
            if blobs.join(crate::blobs::hex(&blob.hash)).is_file() {
                continue;
            }
            let bytes = if sender_host == self.host().as_bytes() {
                let request = wire::GetBlobRequest {
                    agent_id: sender_agent.to_vec(),
                    hash: blob.hash.clone(),
                };
                self.get_blob(request)
                    .await
                    .map_err(|error| failed(error.to_string()))?
                    .bytes
            } else {
                let host = Uuid::from_slice(sender_host)
                    .map_err(|_| failed("its sender names no host".to_owned()))?;
                self.peer_blob(host, sender_agent, &blob.hash)
                    .await
                    .map_err(|error| failed(error.to_string()))?
            };
            use sha2::Digest as _;
            if sha2::Sha256::digest(&bytes)[..] != blob.hash[..] {
                return Err(failed("the bytes that came are not the file".to_owned()));
            }
            let put = wire::PutBlobRequest {
                agent_id: recipient.as_bytes().to_vec(),
                name: blob.name.clone(),
                mime: blob.mime.clone(),
                bytes,
            };
            self.put_blob(put)
                .await
                .map_err(|error| failed(error.to_string()))?;
        }
        Ok(())
    }

    /// Whether an input to the agent is in hand: written to its process
    /// and awaiting the verdict. A message waiting in its lane is not in
    /// hand: a caller that goes away then takes it with it.
    pub fn in_hand(&self, id: AgentId) -> bool {
        self.handle(id)
            .is_some_and(|handle| handle.handed.load(std::sync::atomic::Ordering::SeqCst) > 0)
    }
}

/// An input written to an agent's process, counted until its wait for the
/// verdict ends, however it ends.
struct Handed<'a>(&'a crate::runtime::AgentHandle);

impl<'a> Handed<'a> {
    fn new(handle: &'a crate::runtime::AgentHandle) -> Self {
        handle
            .handed
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Self(handle)
    }
}

impl Drop for Handed<'_> {
    fn drop(&mut self) {
        self.0
            .handed
            .fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// A message the core did not get accepted, as the shell's callers read it.
fn refused_message(refusal: MessageRefusal) -> RelayError {
    match refusal {
        MessageRefusal::NoAgent => RelayError::NoAgent,
        MessageRefusal::OtherHost => RelayError::OtherHost,
        MessageRefusal::Unavailable => RelayError::Unavailable,
        MessageRefusal::Lost => RelayError::Lost,
        MessageRefusal::Rejected(rejected) => RelayError::Rejected(rejected),
        MessageRefusal::Stale => RelayError::Stale,
        MessageRefusal::Resume(refusal) => RelayError::Resume(refusal),
        MessageRefusal::Store(words) => RelayError::Core(format!("the store: {words}")),
    }
}
