//! What is asked of one of this host's own agents: its name, how it is
//! filed, what the person has seen of it, starting it again and deleting
//! it. Each finds the agent's own row, lets through a person or the agent's
//! parent, and has the core do it.

use daemon_core::payload::{ClientRequest, Response};
use wire::{
    Agent, Bootstrap, DeleteAgentRequest, DeleteAgentResponse, ErrorCode, MarkSeenRequest,
    MarkSeenResponse, RenameAgentRequest, RenameAgentResponse, ResumeAgentRequest,
    ResumeAgentResponse, SetFilingRequest, SetFilingResponse,
};

use crate::api::Caller;
use crate::changes::{named_agent, own_agent};
use crate::grpc::wire_error;
use crate::handle::Host;
#[cfg(any(test, feature = "testing"))]
use crate::runtime::ProfileRuntime;
use crate::runtime::{AgentId, RegistryError, core_agent, name_refusal, registry_error};
use crate::spec;

/// AgentService.RenameAgent.
pub async fn rename(
    host: &impl Host,
    caller: &Caller,
    request: RenameAgentRequest,
) -> Result<RenameAgentResponse, wire::Error> {
    let refusal = "an agent renames only its own children";
    let id = acting_on(host, caller, &request.agent_id, refusal).await?;
    let renamed = take_name(host, id, &request.name).await;
    let agent = Some(renamed.map_err(|error| error.to_wire())?);
    Ok(RenameAgentResponse { agent })
}

/// Renames an agent. The row takes the name now and the next incarnation's
/// spec when it is resumed; a spec already written keeps the name it was
/// spawned with. A live Codex agent is told, so its thread takes the name.
pub(crate) async fn take_name(
    host: &impl Host,
    id: AgentId,
    name: &str,
) -> Result<Agent, RegistryError> {
    name_refusal(name)?;
    let agent = core_agent(id);
    let name = name.to_owned();
    row(host, id, ClientRequest::RenameAgent { agent, name }).await
}

/// AgentService.SetFiling. Closing a live agent stops its process now: the
/// running turn is cancelled the provider's own way and the agent exits,
/// resumable; a stop that overruns the stop deadline kills. Its children, on
/// this host or another, are closed with it by the family rule once their
/// host sees its row.
pub async fn set_filing(
    host: &impl Host,
    caller: &Caller,
    request: SetFilingRequest,
) -> Result<SetFilingResponse, wire::Error> {
    let Some(filing) = daemon_core::Filing::from_wire(request.filing()) else {
        return Err(wire_error(
            ErrorCode::InvalidArgument,
            "a filing is open, pinned or closed",
        ));
    };
    // An agent closes its own children, as it ends their work; filing them
    // any other way is the person's.
    if matches!(caller, Caller::Agent { .. }) && filing != daemon_core::Filing::Closed {
        return Err(wire_error(
            ErrorCode::PermissionDenied,
            "only the person pins or un-settles an agent",
        ));
    }
    let refusal = "an agent settles only its own children";
    let id = acting_on(host, caller, &request.agent_id, refusal).await?;
    let agent = core_agent(id);
    let filed = row(host, id, ClientRequest::SetFiling { agent, filing }).await;
    let agent = Some(filed.map_err(|error| error.to_wire())?);
    Ok(SetFilingResponse { agent })
}

/// AgentService.MarkSeen: the person has seen the agent's finished turns up
/// to the one named.
pub async fn mark_seen(
    host: &impl Host,
    caller: &Caller,
    request: MarkSeenRequest,
) -> Result<MarkSeenResponse, wire::Error> {
    // What the person has seen is theirs to say, even of an agent's own
    // child.
    if matches!(caller, Caller::Agent { .. }) {
        return Err(wire_error(
            ErrorCode::PermissionDenied,
            "only the person says what they have seen",
        ));
    }
    let id = named_agent(&request.agent_id)?;
    own_agent(host, &request.agent_id).await?;
    let agent = core_agent(id);
    let turn = request.turn;
    ask(host, id, ClientRequest::MarkSeen { agent, turn })
        .await
        .map_err(|error| error.to_wire())?;
    Ok(MarkSeenResponse {})
}

/// AgentService.ResumeAgent: starts an exited agent again, with a first
/// prompt when one is given.
pub async fn resume(
    host: &impl Host,
    caller: &Caller,
    request: ResumeAgentRequest,
) -> Result<ResumeAgentResponse, wire::Error> {
    let refusal = "an agent resumes only its own children";
    let id = acting_on(host, caller, &request.agent_id, refusal).await?;
    let bootstrap = request
        .initial_prompt
        .map(|prompt| spec::prompt_bootstrap(prompt, caller.sender()))
        .transpose()
        .map_err(|error| error.to_wire())?;
    // A parent resuming its child engages it: the child's reports are for
    // the incarnation its host stated.
    heard_from(host, id, caller)
        .await
        .map_err(|error| error.to_wire())?;
    let resumed = start_again(host, id, bootstrap, false).await;
    let agent = Some(resumed.map_err(|error| error.to_wire())?);
    Ok(ResumeAgentResponse { agent })
}

/// Starts an exited agent's next incarnation, its queue seeded by
/// `bootstrap` when one is given: the core waits for a dying process to
/// release the directory, and `spec.<n+1>` is written from the current
/// configuration and the settings the agent last ran with. With
/// `if_suspended` it starts only an agent still suspended by then.
pub(crate) async fn start_again(
    host: &impl Host,
    id: AgentId,
    bootstrap: Option<Bootstrap>,
    if_suspended: bool,
) -> Result<Agent, RegistryError> {
    // An agent the store does not hold is the core's to refuse; the core
    // asks for the next spec once the previous process has ended.
    let resume = daemon_core::Resume {
        agent: core_agent(id),
        bootstrap,
        if_suspended,
    };
    row(host, id, ClientRequest::ResumeAgent(Box::new(resume))).await
}

/// AgentService.DeleteAgent: stops the agent's process if it is live, then
/// removes its rows and its directory. Its children, on this host or
/// another, follow by the family rule once their host sees it gone. A delete
/// whose caller goes away still finishes.
pub async fn delete(
    host: &impl Host,
    caller: &Caller,
    request: DeleteAgentRequest,
) -> Result<DeleteAgentResponse, wire::Error> {
    let refusal = "an agent deletes only its own children";
    let id = acting_on(host, caller, &request.agent_id, refusal).await?;
    // The consent covers only the uncommitted changes of a workspace the
    // delete removes; the host looks for them itself as it does. It is the
    // workspaces experiment's, read whether or not the experiment is on:
    // without it no workspace is removed.
    let discard = wire::experimental::DELETE_CONSENT
        .get(&request.experimental)
        .is_some_and(|consent| consent.discard_changes);
    let agent = core_agent(id);
    ask(host, id, ClientRequest::DeleteAgent { agent, discard })
        .await
        .map_err(|error| error.to_wire())?;
    Ok(DeleteAgentResponse {})
}

/// The own agent a call names, once the caller may act on it.
pub(crate) async fn acting_on(
    host: &impl Host,
    caller: &Caller,
    agent_id: &[u8],
    refusal: &str,
) -> Result<AgentId, wire::Error> {
    let row = own_agent(host, agent_id).await?;
    caller.person_or_parent(&row, refusal)?;
    named_agent(agent_id)
}

/// Tells the core that `caller` is calling on one of this host's agents,
/// `id`, before the node passes on what it asks (a message, input or a
/// resume): when the caller is the agent's parent, the agent's row records
/// the incarnation the caller's host stated, which the agent's reports are
/// for. A person states nothing.
pub(crate) async fn heard_from(
    host: &impl Host,
    id: AgentId,
    caller: &Caller,
) -> Result<(), RegistryError> {
    let Caller::Agent {
        agent, incarnation, ..
    } = caller
    else {
        return Ok(());
    };
    let request = ClientRequest::HeardFromCaller {
        agent: core_agent(id),
        caller: (
            daemon_core::HostId(agent.host.into_bytes()),
            core_agent(agent.agent),
        ),
        incarnation: *incarnation,
    };
    ask(host, id, request).await.map(drop)
}

/// Hands a call on `id` to the core and waits for its answer: the agent's
/// row, or nothing, as a delete answers.
pub(crate) async fn ask(
    host: &impl Host,
    id: AgentId,
    request: ClientRequest,
) -> Result<Option<Agent>, RegistryError> {
    match host.ask(request).await {
        Ok(Some(Response::Agent(agent))) => Ok(Some(*agent)),
        Ok(Some(other)) => Err(RegistryError::Core(format!(
            "a registry call was answered with {other:?}"
        ))),
        Ok(None) => Ok(None),
        Err(error) => Err(registry_error(id, error)),
    }
}

/// [`ask`], for a call answered with the agent's row.
pub(crate) async fn row(
    host: &impl Host,
    id: AgentId,
    request: ClientRequest,
) -> Result<Agent, RegistryError> {
    ask(host, id, request)
        .await?
        .ok_or_else(|| RegistryError::Core("a registry call was answered with no row".into()))
}

/// The same for a profile under test, past the caller's rules.
#[cfg(any(test, feature = "testing"))]
impl ProfileRuntime {
    pub async fn rename(&self, id: AgentId, name: &str) -> Result<Agent, RegistryError> {
        take_name(self, id, name).await
    }

    pub async fn file(
        &self,
        id: AgentId,
        filing: daemon_core::Filing,
    ) -> Result<Agent, RegistryError> {
        let agent = core_agent(id);
        row(self, id, ClientRequest::SetFiling { agent, filing }).await
    }

    pub async fn resume(
        &self,
        id: AgentId,
        bootstrap: Option<Bootstrap>,
    ) -> Result<Agent, RegistryError> {
        start_again(self, id, bootstrap, false).await
    }

    /// A workspace it removes keeps its changes: one with uncommitted work
    /// stays on disk, no longer amux's.
    pub async fn delete(&self, id: AgentId) -> Result<(), RegistryError> {
        self.delete_discarding(id, false).await
    }

    pub async fn delete_discarding(&self, id: AgentId, discard: bool) -> Result<(), RegistryError> {
        let agent = core_agent(id);
        ask(self, id, ClientRequest::DeleteAgent { agent, discard })
            .await
            .map(drop)
    }
}
