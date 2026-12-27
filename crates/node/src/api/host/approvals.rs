//! Using a key without seeing it: ApprovalService, for this host's agents
//! and the commands in its terminals.

use std::sync::Weak;

use tonic::service::RoutesBuilder;
use tonic::{Request, Response, Status};
use wire::approval_service_server::ApprovalService;
use wire::{
    AnswerApprovalRequest, AnswerApprovalResponse, AskApprovalRequest, AskApprovalResponse,
    ErrorCode, StopApprovalsRequest, StopApprovalsResponse,
};

use crate::api::caller::{Caller, for_a_caller};
use crate::approvals;
use crate::grpc::{status, upgrade, wire_error};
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

fn not_built() -> Status {
    status(wire_error(
        ErrorCode::Unimplemented,
        "no key can be used on this host yet",
    ))
}

#[tonic::async_trait]
impl ApprovalService for Approvals {
    async fn ask_approval(
        &self,
        request: Request<AskApprovalRequest>,
    ) -> Result<Response<AskApprovalResponse>, Status> {
        let runtime = upgrade(&self.runtime)?;
        approvals::asking(runtime.host(), &Caller::of(&request)?).map_err(status)?;
        Err(not_built())
    }

    async fn answer_approval(
        &self,
        request: Request<AnswerApprovalRequest>,
    ) -> Result<Response<AnswerApprovalResponse>, Status> {
        approvals::decides(&Caller::of(&request)?).map_err(status)?;
        Err(not_built())
    }

    async fn stop_approvals(
        &self,
        request: Request<StopApprovalsRequest>,
    ) -> Result<Response<StopApprovalsResponse>, Status> {
        approvals::decides(&Caller::of(&request)?).map_err(status)?;
        Err(not_built())
    }
}
