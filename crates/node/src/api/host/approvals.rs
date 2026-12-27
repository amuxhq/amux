//! Using a key without seeing it: ApprovalService, for this host's agents
//! and the commands in its terminals.

use std::sync::Weak;

use tonic::service::RoutesBuilder;
use tonic::{Request, Response, Status};
use wire::approval_service_server::ApprovalService;
use wire::{
    AnswerApprovalRequest, AnswerApprovalResponse, AskApprovalRequest, AskApprovalResponse,
    ListSecretsRequest, ListSecretsResponse, StopApprovalsRequest, StopApprovalsResponse,
};

use crate::api::caller::{Caller, for_a_caller};
use crate::approvals;
use crate::changes::named_agent;
use crate::grpc::{status, upgrade};
use crate::runtime::ProfileRuntime;

pub(in crate::api) fn mount(routes: &mut RoutesBuilder, runtime: &Weak<ProfileRuntime>) {
    routes.add_service(for_a_caller(wire::approval_service_server(Approvals {
        runtime: runtime.clone(),
    })));
}

#[derive(Clone)]
struct Approvals {
    runtime: Weak<ProfileRuntime>,
}

fn ended(error: tokio::task::JoinError) -> Status {
    Status::internal(error.to_string())
}

#[tonic::async_trait]
impl ApprovalService for Approvals {
    async fn list_secrets(
        &self,
        request: Request<ListSecretsRequest>,
    ) -> Result<Response<ListSecretsResponse>, Status> {
        let runtime = upgrade(&self.runtime)?;
        approvals::asking(runtime.host(), &Caller::of(&request)?).map_err(status)?;
        let secrets = runtime.listed_secrets();
        Ok(Response::new(ListSecretsResponse { secrets }))
    }

    async fn ask_approval(
        &self,
        request: Request<AskApprovalRequest>,
    ) -> Result<Response<AskApprovalResponse>, Status> {
        let runtime = upgrade(&self.runtime)?;
        let agent = approvals::asking(runtime.host(), &Caller::of(&request)?).map_err(status)?;
        // Finished whether or not the caller stays: what was decided is
        // written down.
        let asked = tokio::spawn(async move {
            let asked = runtime.ask_approval(agent, request.into_inner());
            asked.await
        });
        let text = asked.await.map_err(ended)?.map_err(status)?;
        Ok(Response::new(AskApprovalResponse { text }))
    }

    async fn answer_approval(
        &self,
        request: Request<AnswerApprovalRequest>,
    ) -> Result<Response<AnswerApprovalResponse>, Status> {
        approvals::decides(&Caller::of(&request)?).map_err(status)?;
        let runtime = upgrade(&self.runtime)?;
        let answered =
            tokio::spawn(async move { runtime.answer_approval(request.into_inner()).await });
        answered.await.map_err(ended)?.map_err(status)?;
        Ok(Response::new(AnswerApprovalResponse {}))
    }

    async fn stop_approvals(
        &self,
        request: Request<StopApprovalsRequest>,
    ) -> Result<Response<StopApprovalsResponse>, Status> {
        approvals::decides(&Caller::of(&request)?).map_err(status)?;
        let agent = named_agent(&request.into_inner().agent_id).map_err(status)?;
        let runtime = upgrade(&self.runtime)?;
        runtime.stop_approvals(agent).await.map_err(status)?;
        Ok(Response::new(StopApprovalsResponse {}))
    }
}
