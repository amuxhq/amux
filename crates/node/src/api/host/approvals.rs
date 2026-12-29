//! Using a key without seeing it: ApprovalService, for this host's agents
//! and the commands in its terminals.

use std::sync::Weak;

use tonic::service::RoutesBuilder;
use tonic::{Request, Response, Status};
use wire::approval_service_server::ApprovalService;
use wire::{
    AnswerApprovalRequest, AnswerApprovalResponse, AskForCommandRequest, AskForCommandResponse,
    ListSecretsRequest, ListSecretsResponse, StopApprovalsRequest, StopApprovalsResponse,
};

use crate::api::caller::{Caller, for_a_caller};
use crate::approvals;
use crate::changes::named_agent;
use crate::grpc::{CalledBy, status, upgrade};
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
        Ok(Response::new(ListSecretsResponse {
            secrets: runtime.listed_secrets(),
            not_shared: runtime.is_left_out(),
        }))
    }

    async fn ask_for_command(
        &self,
        request: Request<AskForCommandRequest>,
    ) -> Result<Response<AskForCommandResponse>, Status> {
        approvals::types(&Caller::of(&request)?).map_err(status)?;
        let from = request.extensions().get::<CalledBy>().and_then(|by| by.0);
        let runtime = upgrade(&self.runtime)?;
        let given = runtime.ask_for_command(from, request.into_inner()).await;
        Ok(Response::new(given.map_err(status)?))
    }

    async fn answer_approval(
        &self,
        request: Request<AnswerApprovalRequest>,
    ) -> Result<Response<AnswerApprovalResponse>, Status> {
        let at = approvals::decides(&Caller::of(&request)?).map_err(status)?;
        let runtime = upgrade(&self.runtime)?;
        let answered =
            tokio::spawn(async move { runtime.answer_approval(at, request.into_inner()).await });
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
