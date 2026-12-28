//! What is asked of the agent in a sandbox that has no machine yet, where
//! that needs none: to delete it, or to settle it. The provider may never
//! give it one, and it would else be waited for.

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

use super::Runtime;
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
    let me = runtime.upgrade();
    let Some(me) = me.filter(|me| me.shared_sandbox(host).is_some_and(|it| is_unmade(&it))) else {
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
        "/amux.v1.AgentService/SetFiling" => {
            let file = |request: Request<SetFilingRequest>| async move {
                let settles = "an agent settles only its own children";
                me.may_act(&request, &request.get_ref().agent_id, settles)
                    .await?;
                let filed = me.file_unmade(host, request.into_inner()).await;
                filed.map(Response::new).map_err(status)
            };
            answered(request, file).await
        }
        _ => return ControlFlow::Continue(request),
    })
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

    /// Files the chat of the sandbox `id` in the list, where the device that
    /// is to start it reads whether it still is.
    async fn file_unmade(
        &self,
        id: HostId,
        asked: SetFilingRequest,
    ) -> Result<SetFilingResponse, wire::Error> {
        if let Some(mut sandbox) = self.shared_sandbox(id)
            && let Some(chat) = &mut sandbox.chat
        {
            chat.filing = asked.filing;
            self.keep_sandbox(id, &sandbox)?;
        }
        self.list_chats().await;
        let row = self.row_of_agent(&asked.agent_id).await?;
        Ok(SetFilingResponse {
            agent: Some(to_wire(&row)),
        })
    }
}
