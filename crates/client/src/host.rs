//! The host services: answered by the host a call is addressed to, for what
//! it owns. A handle is made only from a host's id or an agent's address,
//! so every call it makes names its host.

use wire::agent_service_client::AgentServiceClient;
use wire::host_service_client::HostServiceClient;
use wire::review_service_client::ReviewServiceClient;
use wire::{
    BlobRef, Filing, Input, MessageBody, PromptSubmission, SendInputResponse, get_changes_request,
};

use crate::files::HostFiles;
use crate::{Addressed, Conn, RpcError, held, stub};

/// One host's services: what it offers before any agent exists, and making
/// an agent on it.
#[derive(Clone)]
pub struct Host {
    to: Addressed,
}

impl Host {
    pub(crate) fn new(to: Addressed) -> Host {
        Host { to }
    }

    fn stub(&self) -> Result<HostServiceClient<Conn>, RpcError> {
        Ok(stub!(HostServiceClient<Conn>, self.to.conn()?))
    }

    /// Making agents on this host. Every other act on an agent is through
    /// its row ([`crate::Client::agent`]); a new agent has none yet.
    pub fn agents(&self) -> HostAgents {
        HostAgents {
            to: self.to.clone(),
        }
    }

    /// This host's files.
    pub fn files(&self) -> HostFiles {
        HostFiles::new(self.to.clone())
    }

    /// The terminals of `folder` on this host (empty for the host's home
    /// directory).
    pub fn terminals(&self, folder: impl Into<String>) -> crate::terminals::FolderTerminals {
        crate::terminals::FolderTerminals::new(self.to.clone(), folder.into(), None)
    }

    /// What the provider `provider` names by its id ("claude", "codex",
    /// or an ACP agent's) offers on this host with no agent running.
    pub async fn catalogue(&self, provider: &str) -> Result<wire::GetCatalogueResponse, RpcError> {
        let request = wire::GetCatalogueRequest {
            provider: provider.to_owned(),
        };
        Ok(self.stub()?.get_catalogue(request).await?.into_inner())
    }

    /// [`Self::catalogue`], decoded; None where its bytes do not decode.
    pub async fn offered(&self, provider: &str) -> Result<Option<wire::Catalogue>, RpcError> {
        use prost::Message as _;
        let answer = self.catalogue(provider).await?;
        Ok(wire::Catalogue::decode(answer.bytes.as_slice()).ok())
    }

    /// Where new work in a repository can start: each answer holds all that
    /// is known by then, and the last comes within seconds.
    pub async fn start_points(
        &self,
        of: wire::list_start_points_request::Of,
    ) -> Result<tonic::Streaming<wire::ListStartPointsResponse>, RpcError> {
        let request = wire::ListStartPointsRequest { of: Some(of) };
        Ok(self.stub()?.list_start_points(request).await?.into_inner())
    }

    /// Hands this host vaults, as [`Client::let_in`](crate::Client::let_in)
    /// goes about it.
    pub(crate) async fn take_vaults(
        &self,
        said: impl futures_util::Stream<Item = wire::TakeVaultsRequest> + Send + 'static,
    ) -> Result<tonic::Streaming<wire::TakeVaultsResponse>, RpcError> {
        Ok(self.stub()?.take_vaults(said).await?.into_inner())
    }

    /// Pins `path` at the end of this host's repositories, or unpins it.
    /// The folders themselves are read from the host's entry in the
    /// inventory, which says the change once the host has made it.
    pub async fn pin_folder(&self, path: &str, pinned: bool) -> Result<(), RpcError> {
        let request = wire::PinFolderRequest {
            path: path.to_owned(),
            pinned,
        };
        self.stub()?.pin_folder(request).await?;
        Ok(())
    }

    /// What this host's own agents used between each two of `edges_ms`,
    /// which rise, each on a quarter of an hour.
    pub async fn activity(
        &self,
        edges_ms: Vec<i64>,
    ) -> Result<wire::GetActivityResponse, RpcError> {
        let request = wire::GetActivityRequest { edges_ms };
        Ok(self.stub()?.get_activity(request).await?.into_inner())
    }

    /// Has the host read its accounts' limits again. What it finds shows on
    /// its entry in the inventory.
    pub async fn refresh_limits(&self) -> Result<(), RpcError> {
        let request = wire::RefreshLimitsRequest {};
        self.stub()?.refresh_limits(request).await?;
        Ok(())
    }

    /// Redeems a reset of an account this host is signed in to, which
    /// cannot be undone. A try whose answer was lost is made again with the
    /// same `idempotency_key`, and redeems nothing twice.
    pub async fn redeem_reset(
        &self,
        request: wire::RedeemResetRequest,
    ) -> Result<wire::RedeemOutcome, RpcError> {
        let answer = self.stub()?.redeem_reset(request).await?.into_inner();
        Ok(answer.outcome())
    }

    /// Takes `path` off the recent folders this host offers, until an agent
    /// starts there again. The host's entry says the change.
    pub async fn remove_folder(&self, path: &str) -> Result<(), RpcError> {
        let request = wire::RemoveFolderRequest {
            path: path.to_owned(),
        };
        self.stub()?.remove_folder(request).await?;
        Ok(())
    }

    /// Turns sandboxes on for this host, where that takes no password. Its
    /// entry says how far it is.
    pub async fn set_up_sandboxes(&self, memory_gb: u32, disk_gb: u32) -> Result<(), RpcError> {
        let request = wire::SetUpSandboxServerRequest {
            memory_gb,
            disk_gb,
            password: None,
        };
        self.stub()?.set_up_sandbox_server(request).await?;
        Ok(())
    }

    /// Changes what sandboxes on this host may have between them.
    pub async fn change_sandboxes(&self, memory_gb: u32, disk_gb: u32) -> Result<(), RpcError> {
        let request = wire::ChangeSandboxServerRequest { memory_gb, disk_gb };
        self.stub()?.change_sandbox_server(request).await?;
        Ok(())
    }

    /// Turns sandboxes off for this host, which deletes every one there.
    pub async fn turn_off_sandboxes(&self) -> Result<(), RpcError> {
        let request = wire::TurnOffSandboxServerRequest {};
        self.stub()?.turn_off_sandbox_server(request).await?;
        Ok(())
    }
}

/// Making agents on one host.
#[derive(Clone)]
pub struct HostAgents {
    to: Addressed,
}

impl HostAgents {
    /// Makes an agent on this host. The call's address is the host; an
    /// agent that calls is the new agent's parent.
    pub async fn create(&self, request: wire::CreateAgentRequest) -> Result<wire::Agent, RpcError> {
        let mut stub = stub!(AgentServiceClient<Conn>, self.to.conn()?);
        held(stub.create_agent(request).await?.into_inner().agent)
    }
}

/// One agent's host services, at its host, each call naming the agent by
/// the id held with that host.
#[derive(Clone)]
pub struct Agent {
    to: Addressed,
    agent_id: Vec<u8>,
}

impl Agent {
    pub(crate) fn new(to: Addressed, agent_id: Vec<u8>) -> Agent {
        Agent { to, agent_id }
    }

    /// The agent's id, as each call names it.
    pub fn id(&self) -> &[u8] {
        &self.agent_id
    }

    fn agents(&self) -> Result<AgentServiceClient<Conn>, RpcError> {
        Ok(stub!(AgentServiceClient<Conn>, self.to.conn()?))
    }

    fn id_owned(&self) -> Vec<u8> {
        self.agent_id.clone()
    }

    /// The files on the agent's host.
    pub fn files(&self) -> HostFiles {
        HostFiles::new(self.to.clone())
    }

    /// The agent's review.
    pub fn reviews(&self) -> crate::reviews::AgentReviews {
        crate::reviews::AgentReviews::new(self.to.clone(), self.id_owned())
    }

    /// The terminals of `folder` on the agent's host, naming this agent as
    /// opener / capture target.
    pub fn terminals(&self, folder: impl Into<String>) -> crate::terminals::FolderTerminals {
        crate::terminals::FolderTerminals::new(
            self.to.clone(),
            folder.into(),
            Some(self.id_owned()),
        )
    }

    /// Input for the agent's interpreter, answered with its verdict.
    pub async fn send_input(&self, input: Input) -> Result<SendInputResponse, RpcError> {
        let request = wire::SendInputRequest {
            agent_id: self.id_owned(),
            input: Some(input),
        };
        let request = wire::repeatable(request);
        Ok(self.agents()?.send_input(request).await?.into_inner())
    }

    /// A message to the agent from the caller, under `id` (16 bytes), so a
    /// resend of the same message is dropped.
    pub async fn send_message(&self, id: Vec<u8>, message: MessageBody) -> Result<(), RpcError> {
        let request = wire::SendMessageRequest {
            id,
            agent_id: self.id_owned(),
            message: Some(message),
        };
        self.agents()?.send_message(request).await?;
        Ok(())
    }

    pub async fn rename(&self, name: &str) -> Result<wire::Agent, RpcError> {
        let request = wire::RenameAgentRequest {
            agent_id: self.id_owned(),
            name: name.to_owned(),
        };
        held(
            self.agents()?
                .rename_agent(request)
                .await?
                .into_inner()
                .agent,
        )
    }

    /// Files the agent open, pinned or closed; closing a live one stops it.
    pub async fn set_filing(&self, filing: Filing) -> Result<wire::Agent, RpcError> {
        let request = wire::SetFilingRequest {
            agent_id: self.id_owned(),
            filing: filing as i32,
        };
        held(self.agents()?.set_filing(request).await?.into_inner().agent)
    }

    /// The person has seen the agent's finished turns up to `turn`.
    pub async fn mark_seen(&self, turn: u64) -> Result<(), RpcError> {
        let request = wire::MarkSeenRequest {
            agent_id: self.id_owned(),
            turn,
        };
        self.agents()?.mark_seen(request).await?;
        Ok(())
    }

    /// Spawns the agent again, its first prompt `initial_prompt` when one
    /// is given.
    pub async fn resume(
        &self,
        initial_prompt: Option<PromptSubmission>,
    ) -> Result<wire::Agent, RpcError> {
        let request = wire::ResumeAgentRequest {
            agent_id: self.id_owned(),
            initial_prompt,
        };
        held(
            self.agents()?
                .resume_agent(request)
                .await?
                .into_inner()
                .agent,
        )
    }

    /// What deleting the agent now would take with it. Changes nothing.
    pub async fn preview_delete(&self) -> Result<Option<wire::PreviewDeleteResponse>, RpcError> {
        let request = wire::PreviewDeleteRequest {
            agent_id: self.id_owned(),
        };
        match self.agents()?.preview_delete(request).await {
            Ok(answer) => Ok(Some(answer.into_inner())),
            Err(status) => match RpcError::from(status) {
                refused if refused.code() == Some(wire::ErrorCode::Unimplemented) => Ok(None),
                refused => Err(refused),
            },
        }
    }

    /// Removes the agent for good. `discard_workspace_changes` is the
    /// person's consent to lose the uncommitted changes the preview named.
    pub async fn delete(&self, discard_workspace_changes: bool) -> Result<(), RpcError> {
        let request = wire::DeleteAgentRequest {
            agent_id: self.id_owned(),
            discard_changes: discard_workspace_changes,
            ..Default::default()
        };
        self.agents()?.delete_agent(request).await?;
        Ok(())
    }

    /// Writes a file into the agent's directory, for a prompt or a message
    /// to reference.
    pub async fn put_blob(
        &self,
        name: &str,
        mime: &str,
        bytes: Vec<u8>,
    ) -> Result<BlobRef, RpcError> {
        let request = wire::PutBlobRequest {
            agent_id: self.id_owned(),
            name: name.to_owned(),
            mime: mime.to_owned(),
            bytes,
        };
        held(self.agents()?.put_blob(request).await?.into_inner().blob)
    }

    /// The changed files against `base` (absent, the default rule), and
    /// which base that was, with which lines changed of the files
    /// `lines_of`.
    pub async fn changes(
        &self,
        base: Option<get_changes_request::Base>,
        lines_of: Vec<String>,
    ) -> Result<wire::GetChangesResponse, RpcError> {
        let request = wire::GetChangesRequest {
            agent_id: self.id_owned(),
            base,
            lines_of,
        };
        let mut reviews = stub!(ReviewServiceClient<Conn>, self.to.conn()?);
        Ok(reviews.get_changes(request).await?.into_inner())
    }
}
