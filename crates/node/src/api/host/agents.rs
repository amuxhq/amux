//! This host's own agents: AgentService.
//!
//! One set of handlers answers every entry, the profile's socket, an
//! agent's tools socket, the phone in memory and a link from a paired host
//! alike: the caller the entry settled is all that differs. Each handler
//! reads only this host's own rows, the authoritative ones, and applies
//! every rule about the caller against them:
//!
//! - a person may make every call;
//! - an agent, of this host or a paired one, may message any agent, and
//!   make every other call naming an agent only on its own direct children;
//! - an agent starts children on the model, effort and workspace it picks
//!   and a permission no wider than its own (`crate::delegation`), and
//!   files them only as closed.
//!
//! An agent this node holds only a copy of is another host's to answer for,
//! so it is not found here, and the refusal says which host owns it.
//!
//! Usage is counted here, on the host that does the act, the one place
//! every act lands, once, under this host's telemetry setting. A person's
//! prompts and answers count; an agent's do not; every new agent counts,
//! saying who asked for it.

use std::sync::{Arc, Weak};

use tonic::service::RoutesBuilder;
use tonic::{Request, Response, Status};
use wire::agent_service_server::AgentService;
use wire::{
    CreateAgentRequest, CreateAgentResponse, DeleteAgentRequest, DeleteAgentResponse, ErrorCode,
    MarkSeenRequest, MarkSeenResponse, PutBlobRequest, PutBlobResponse, RenameAgentRequest,
    RenameAgentResponse, ResumeAgentRequest, ResumeAgentResponse, SendInputRequest,
    SendMessageRequest, SendMessageResponse, SetFilingRequest, SetFilingResponse,
};

use crate::api::Entry;
use crate::api::caller::{At, Caller, OnlyAbout, for_a_caller};
use crate::changes::own_agent;
use crate::grpc::{status, upgrade, wire_error};
use crate::own_agents;
use crate::runtime::ProfileRuntime;
use crate::telemetry::{self, InputShape};

/// How long a send's id is: the caller's own, which the recipient's items
/// are searched for to drop a resend. A send of the shape before this one
/// decodes with its whole envelope where the id is, so its length is what
/// tells it apart and refuses it.
const SEND_ID_LEN: usize = 16;

/// Mounts AgentService for `entry`: the same handlers on every entry, as
/// the caller the entry settled is the only thing that differs.
pub(in crate::api) fn mount(
    routes: &mut RoutesBuilder,
    runtime: &Weak<ProfileRuntime>,
    _entry: Entry,
) {
    routes.add_service(for_a_caller(wire::agent_service_server(Agents {
        runtime: runtime.clone(),
    })));
}

/// AgentService for one profile. It holds the runtime weakly: a connection
/// that outlives its runtime is answered unavailable, never kept alive.
#[derive(Clone)]
struct Agents {
    runtime: Weak<ProfileRuntime>,
}

impl Agents {
    fn runtime(&self) -> Result<Arc<ProfileRuntime>, Status> {
        upgrade(&self.runtime)
    }
}

/// Where an act came from, as this host's analytics records it.
fn origin(runtime: &ProfileRuntime, caller: &Caller) -> analytics::Origin {
    let from = match caller {
        Caller::Person { at: At::Here, .. } => None,
        Caller::Person {
            at: At::Paired(host),
            ..
        } => Some(*host),
        Caller::Agent { agent, .. } => Some(agent.host).filter(|host| *host != runtime.host()),
    };
    from.map_or(analytics::Origin::Here, analytics::Origin::PairedHost)
}

/// Records a person's accepted input: a prompt or an answer, and the page
/// reviews a prompt carries. An agent's input is its own business, and
/// input not accepted was not sent.
fn record_input(
    runtime: &ProfileRuntime,
    caller: &Caller,
    shape: Option<InputShape>,
    queued: Option<bool>,
) {
    let (Caller::Person { surface, .. }, Some(shape), Some(queued)) = (caller, shape, queued)
    else {
        return;
    };
    runtime
        .analytics()
        .record(shape.event(origin(runtime, caller), *surface, queued));
    for event in shape.page_reviews() {
        runtime.analytics().record(event);
    }
}

/// A first prompt, as analytics counts it, for an agent of `kind`.
fn first_prompt(
    kind: Option<analytics::Kind>,
    prompt: Option<&wire::PromptSubmission>,
) -> Option<InputShape> {
    let (kind, prompt) = kind.zip(prompt)?;
    let pages = prompt
        .prompt
        .as_ref()
        .map(telemetry::pages)
        .unwrap_or_default();
    Some(InputShape::Prompt(kind, pages))
}

#[tonic::async_trait]
impl AgentService for Agents {
    async fn create_agent(
        &self,
        request: Request<CreateAgentRequest>,
    ) -> Result<Response<CreateAgentResponse>, Status> {
        let caller = Caller::of(&request)?;
        let request = request.into_inner();
        let runtime = self.runtime()?;
        let prompt = request.initial_prompt.clone();
        let created = match runtime.sandboxed().cloned() {
            None => crate::create::create(&*runtime, &caller, request).await,
            // Finished whether or not the caller stays, so that what it
            // starts is counted.
            Some(sandboxed) => {
                let (runtime, caller) = (runtime.clone(), caller.clone());
                let creating = tokio::spawn(async move {
                    let create = crate::create::create(&*runtime, &caller, request);
                    sandboxed.begin(create).await
                });
                let created = creating.await;
                created.map_err(|error| Status::internal(error.to_string()))?
            }
        };
        let created = created.map_err(status)?;
        let kind = telemetry::kind(created.kind(), &created.provider);
        let first = first_prompt(kind, prompt.as_ref());
        if let Some(kind) = kind {
            let by = match caller {
                Caller::Person { surface, .. } => analytics::By::Person(surface),
                Caller::Agent { .. } => analytics::By::Agent,
            };
            runtime.analytics().record(analytics::Event::AgentCreated {
                kind,
                from: origin(&runtime, &caller),
                by,
            });
            record_input(&runtime, &caller, first, Some(false));
        }
        let name = |device| runtime.host_entry_name(device).unwrap_or_default();
        let onboarding = runtime.onboarding();
        if let Err(error) = onboarding.agent_made(runtime.profile(), &caller, &created, name) {
            tracing::warn!(%error, "recording the first agent from a device");
        }
        Ok(Response::new(CreateAgentResponse {
            agent: Some(created),
        }))
    }

    async fn rename_agent(
        &self,
        request: Request<RenameAgentRequest>,
    ) -> Result<Response<RenameAgentResponse>, Status> {
        let caller = Caller::of(&request)?;
        own_agents::rename(&*self.runtime()?, &caller, request.into_inner())
            .await
            .map(Response::new)
            .map_err(status)
    }

    async fn set_filing(
        &self,
        request: Request<SetFilingRequest>,
    ) -> Result<Response<SetFilingResponse>, Status> {
        let caller = Caller::of(&request)?;
        own_agents::set_filing(&*self.runtime()?, &caller, request.into_inner())
            .await
            .map(Response::new)
            .map_err(status)
    }

    async fn mark_seen(
        &self,
        request: Request<MarkSeenRequest>,
    ) -> Result<Response<MarkSeenResponse>, Status> {
        let caller = Caller::of(&request)?;
        own_agents::mark_seen(&*self.runtime()?, &caller, request.into_inner())
            .await
            .map(Response::new)
            .map_err(status)
    }

    async fn resume_agent(
        &self,
        request: Request<ResumeAgentRequest>,
    ) -> Result<Response<ResumeAgentResponse>, Status> {
        let caller = Caller::of(&request)?;
        let request = request.into_inner();
        let runtime = self.runtime()?;
        let prompt = request.initial_prompt.clone();
        let resumed = own_agents::resume(&*runtime, &caller, request)
            .await
            .map_err(status)?;
        if let Some(agent) = &resumed.agent {
            let kind = telemetry::kind(agent.kind(), &agent.provider);
            let first = first_prompt(kind, prompt.as_ref());
            record_input(&runtime, &caller, first, Some(false));
        }
        Ok(Response::new(resumed))
    }

    async fn preview_delete(
        &self,
        request: Request<wire::PreviewDeleteRequest>,
    ) -> Result<Response<wire::PreviewDeleteResponse>, Status> {
        let caller = Caller::of(&request)?;
        let runtime = self.runtime()?;
        crate::changes::preview_delete(&*runtime, &caller, request.into_inner())
            .await
            .map(Response::new)
            .map_err(status)
    }

    async fn delete_agent(
        &self,
        request: Request<DeleteAgentRequest>,
    ) -> Result<Response<DeleteAgentResponse>, Status> {
        let caller = Caller::of(&request)?.clone();
        let (runtime, request) = (self.runtime()?, request.into_inner());
        let Some(sandboxed) = runtime.sandboxed().cloned() else {
            let deleted = own_agents::delete(&*runtime, &caller, request).await;
            return deleted.map(Response::new).map_err(status);
        };
        // Finished whether or not the caller stays, as the delete is: the
        // sandbox would be left with nothing in it.
        let deleting = tokio::spawn(async move {
            let (agent, discard) = (request.agent_id.clone(), request.discard_changes);
            let delete = own_agents::delete(&*runtime, &caller, request);
            sandboxed.end(&runtime, &agent, discard, delete).await
        });
        let deleted = deleting.await;
        let deleted = deleted.map_err(|error| Status::internal(error.to_string()))?;
        deleted.map(Response::new).map_err(status)
    }

    async fn send_input(
        &self,
        request: Request<SendInputRequest>,
    ) -> Result<Response<wire::SendInputResponse>, Status> {
        let caller = Caller::of(&request)?;
        let request = request.into_inner();
        let runtime = self.runtime()?;
        // An ACP agent is counted by its program, which its row names; the
        // other kinds' inputs name theirs.
        let row = own_agent(&*runtime, &request.agent_id)
            .await
            .map_err(status)?;
        let shape = request
            .input
            .as_ref()
            .and_then(|input| InputShape::of(input, row.provider.as_str()));
        let verdict = crate::relay::send_input(&*runtime, &caller, &request)
            .await
            .map_err(status)?;
        record_input(&runtime, &caller, shape, telemetry::accepted(&verdict));
        Ok(Response::new(verdict))
    }

    async fn send_message(
        &self,
        request: Request<SendMessageRequest>,
    ) -> Result<Response<SendMessageResponse>, Status> {
        let caller = Caller::of(&request)?;
        OnlyAbout::check(&request, &request.get_ref().agent_id)?;
        let request = request.into_inner();
        if request.id.len() != SEND_ID_LEN {
            return Err(status(wire_error(
                ErrorCode::InvalidArgument,
                format!(
                    "a message's id is {SEND_ID_LEN} bytes, not {}",
                    request.id.len()
                ),
            )));
        }
        if request.message.is_none() {
            return Err(status(wire_error(
                ErrorCode::InvalidArgument,
                "a message carries words or attachments",
            )));
        }
        let runtime = self.runtime()?;
        // Any agent may message any agent, so the only question about the
        // recipient is whether it is this host's to deliver to.
        own_agent(&*runtime, &request.agent_id)
            .await
            .map_err(status)?;
        let id = crate::grpc::agent_id(&request.agent_id)?;
        // A message from its parent engages the child: its reports are for
        // the incarnation the parent's host stated. The core records it only
        // for the recipient's own parent.
        own_agents::heard_from(&*runtime, id, &caller)
            .await
            .map_err(|error| status(error.to_wire()))?;
        runtime
            .send_message_by(request, &caller)
            .await
            .map(Response::new)
            .map_err(|error| status(error.to_wire()))
    }

    async fn put_blob(
        &self,
        request: Request<PutBlobRequest>,
    ) -> Result<Response<PutBlobResponse>, Status> {
        let caller = Caller::of(&request)?;
        crate::blobs::put(&*self.runtime()?, &caller, request.into_inner())
            .await
            .map(Response::new)
            .map_err(status)
    }
}
