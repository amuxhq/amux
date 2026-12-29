//! What is asked of the agent in a sandbox that has no machine yet, where
//! that needs none: to delete it, or to settle it. The provider may never
//! give it one, and it would else be waited for. One that has a machine which
//! cannot be started is settled without it too, and hears so once it is up.

use std::ops::ControlFlow;

use daemon_core::serve::to_wire;
use store::AgentRow;
use tonic::body::Body;
use tonic::codegen::http;
use tonic::{Request, Response, Status};
use wire::{
    DeleteAgentRequest, DeleteAgentResponse, ErrorCode, Filing, PreviewDeleteRequest,
    PreviewDeleteResponse, SetFilingRequest, SetFilingResponse, SharedSandbox,
};

use super::family::by_its_person;
use super::{Runtime, Standing, Unit};
use crate::HostId;
use crate::api::Caller;
use crate::grpc::{status, wire_error};
use crate::runtime::ProfileRuntime;

/// Whether no machine was heard of for it yet, so that nothing is lost with
/// it and nobody answers for it.
pub(super) fn is_unmade(sandbox: &SharedSandbox) -> bool {
    !sandbox.told && sandbox.machine.as_ref().is_none_or(|machine| !machine.seen)
}

/// Its person is done with it before it began.
pub(super) fn is_settled(sandbox: &SharedSandbox) -> bool {
    let chat = sandbox.chat.as_ref();
    chat.is_some_and(|chat| chat.filing() == Filing::Closed)
}

/// Answers a call for the agent in the sandbox `host`, or gives it back where
/// it is for the sandbox itself.
pub(crate) async fn answer(
    runtime: &Runtime,
    host: HostId,
    request: http::Request<Body>,
) -> ControlFlow<http::Response<Body>, http::Request<Body>> {
    let path = request.uri().path();
    let Some(sandbox) = runtime.upgrade().and_then(|me| me.shared_sandbox(host)) else {
        return ControlFlow::Continue(request);
    };
    if sandbox.filing_unheard && GOES_ON.contains(&path) {
        // As the agent itself would open its chat again.
        let me = runtime.upgrade();
        let opened = me.map(|me| me.file_in_list(host, Filing::Open));
        if let Some(Err(error)) = opened {
            return ControlFlow::Break(status(error).into_http());
        }
    }
    if !is_unmade(&sandbox) && (path != SET_FILING || is_up_once_wanted(runtime, host).await) {
        return ControlFlow::Continue(request);
    }
    let Some(me) = runtime.upgrade() else {
        return ControlFlow::Continue(request);
    };
    let me = &me;
    let deletes = "an agent deletes only its own children";
    ControlFlow::Break(match request.uri().path() {
        "/amux.v1.AgentService/DeleteAgent" => {
            let delete = |request: Request<DeleteAgentRequest>| async move {
                me.may_act(&request, &request.get_ref().agent_id, deletes)
                    .await?;
                me.delete_sandbox(host).map_err(status)?;
                Ok(Response::new(DeleteAgentResponse {}))
            };
            answered(request, delete).await
        }
        "/amux.v1.AgentService/PreviewDelete" => {
            let preview = |request: Request<PreviewDeleteRequest>| async move {
                me.may_act(&request, &request.get_ref().agent_id, deletes)
                    .await?;
                Ok(Response::new(PreviewDeleteResponse::default()))
            };
            answered(request, preview).await
        }
        SET_FILING => {
            let file = |request: Request<SetFilingRequest>| async move {
                let settles = "an agent settles only its own children";
                me.may_act(&request, &request.get_ref().agent_id, settles)
                    .await?;
                let filed = me.file_without_it(host, request.into_inner()).await;
                filed.map(Response::new).map_err(status)
            };
            answered(request, file).await
        }
        _ => return ControlFlow::Continue(request),
    })
}

const SET_FILING: &str = "/amux.v1.AgentService/SetFiling";
/// What has a settled chat go on.
const GOES_ON: [&str; 3] = [
    "/amux.v1.AgentService/ResumeAgent",
    "/amux.v1.AgentService/SendInput",
    "/amux.v1.AgentService/SendMessage",
];

/// Wants the sandbox `host` up, and answers whether it is, as soon as it is
/// known what stands in the way.
async fn is_up_once_wanted(runtime: &Runtime, host: HostId) -> bool {
    let unit = runtime.upgrade().and_then(|me| me.sandboxes.get(host));
    let Some(unit) = unit else { return false };
    let mut standing = unit.standing();
    let is_known = |standing: &Standing| standing.up || standing.trouble.is_some();
    // Wanted anew, one that never answered would be tried for as long again.
    if !is_known(&standing.borrow()) {
        let want = unit.want();
        want.heard().await;
        let _ = standing.wait_for(is_known).await;
    }
    standing.borrow().up
}

/// Files the chat of the sandbox `host` where that cannot be started to do it.
/// False for one that is up, whose own word it is.
pub(super) async fn files_without_it(
    runtime: &Runtime,
    host: HostId,
    filing: Filing,
) -> Result<bool, wire::Error> {
    if is_up_once_wanted(runtime, host).await {
        return Ok(false);
    }
    let Some(me) = runtime.upgrade() else {
        return Ok(false);
    };
    me.file_in_list(host, filing)?;
    me.list_chats().await;
    Ok(true)
}

/// `request` as a service whose one call is `does` answers it.
async fn answered<Q, A, F>(
    request: http::Request<Body>,
    does: impl FnMut(Request<Q>) -> F,
) -> http::Response<Body>
where
    Q: prost::Message + Default + Send + 'static,
    A: prost::Message + Send + 'static,
    F: Future<Output = Result<Response<A>, Status>>,
{
    let codec = tonic_prost::ProstCodec::<A, Q>::default();
    let mut service = tonic::server::Grpc::new(codec);
    service.unary(tower::service_fn(does), request).await
}

impl ProfileRuntime {
    async fn may_act<T>(
        &self,
        request: &Request<T>,
        agent: &[u8],
        refusal: &str,
    ) -> Result<(), Status> {
        let row = self.row_of_agent(agent).await.map_err(status)?;
        Caller::of(request)?
            .person_or_parent(&row, refusal)
            .map_err(status)
    }

    async fn row_of_agent(&self, agent: &[u8]) -> Result<AgentRow, wire::Error> {
        let agent = agent.to_vec();
        let row = self.read_store(move |store| store.agent_by_id(&agent));
        let row = row.await.ok().and_then(Result::ok).flatten();
        row.ok_or_else(|| wire_error(ErrorCode::NotFound, "there is no such agent"))
    }

    /// Has a sandbox that has no machine yet start at the provider
    /// `sandbox_provider_id` instead.
    pub(crate) fn run_elsewhere(
        &self,
        id: HostId,
        sandbox_provider_id: Vec<u8>,
    ) -> Result<(), wire::Error> {
        let cannot = |said: &str| wire_error(ErrorCode::FailedPrecondition, said);
        let unit = self.sandbox_unit(id)?;
        let is_made = "it has a machine, and its files are there";
        if !self.shared_sandbox(id).is_some_and(|held| is_unmade(&held)) {
            return Err(cannot(is_made));
        }
        let sandbox_provider_id = self.provider_for(sandbox_provider_id, "")?;
        let moved = self.change_sandbox(&unit, |sandbox| {
            // Made in the meantime, it stays where it is.
            if is_unmade(sandbox) {
                sandbox.sandbox_provider_id = sandbox_provider_id;
                sandbox.machine = None;
            }
        });
        moved.map_err(|error| wire_error(ErrorCode::Internal, error.to_string()))?;
        unit.ring.notify_one();
        Ok(())
    }

    /// Files the chat of the sandbox `id` in the list: the device that is to
    /// start it reads there whether it still is, and one that links to it tells
    /// it, where it is there.
    fn file_in_list(&self, id: HostId, filing: Filing) -> Result<(), wire::Error> {
        if let Some(mut sandbox) = self.shared_sandbox(id)
            && let Some(chat) = &mut sandbox.chat
        {
            chat.filing = filing as i32;
            sandbox.filing_unheard = !is_unmade(&sandbox);
            self.keep_sandbox(id, &sandbox)?;
        }
        Ok(())
    }

    /// Tells a sandbox that is up how its person filed its chat while it was
    /// not.
    pub(super) async fn says_how_it_is_filed(
        &self,
        unit: &Unit,
        sandbox: &SharedSandbox,
    ) -> Result<(), wire::Error> {
        let channel = self.reach(unit.id).await;
        let channel = channel.map_err(|why| why.error(&self.host_name(unit.id)))?;
        if let Some(chat) = &sandbox.chat {
            let filed = SetFilingRequest {
                agent_id: chat.agent_id.clone(),
                filing: chat.filing,
            };
            let mut agents = wire::agent_service_client(channel);
            let told = agents.set_filing(by_its_person(filed)).await;
            told.map_err(|refused| wire_error(ErrorCode::Unavailable, refused.message()))?;
        }
        self.change_sandbox(unit, |sandbox| sandbox.filing_unheard = false)
            .map_err(|error| wire_error(ErrorCode::Unavailable, error.to_string()))
    }

    async fn file_without_it(
        &self,
        id: HostId,
        asked: SetFilingRequest,
    ) -> Result<SetFilingResponse, wire::Error> {
        self.file_in_list(id, asked.filing())?;
        self.list_chats().await;
        let row = self.row_of_agent(&asked.agent_id).await?;
        Ok(SetFilingResponse {
            agent: Some(to_wire(&row)),
        })
    }
}
