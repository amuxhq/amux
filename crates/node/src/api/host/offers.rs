//! What this host offers before any agent exists: HostService.
//!
//! Answered by this host about itself. What its providers offer is the
//! same to every caller. Its folders are not asked here: they ride on its
//! own entry, which every node holds a copy of. Pinning one changes its
//! `repositories` setting, which is its person's, as the rest of its
//! settings are: an agent, here or on a paired host, is refused. So is one
//! redeeming a reset of a provider's account, which cannot be undone.

use std::sync::Weak;

use tonic::service::RoutesBuilder;
use tonic::{Request, Response, Status};
use wire::host_service_server::HostService;
use wire::{
    AnswerSettledWorktreesRequest, AnswerSettledWorktreesResponse, ErrorCode, GetActivityRequest,
    GetActivityResponse, GetCatalogueRequest, GetCatalogueResponse, GetSettledWorktreesRequest,
    GetSettledWorktreesResponse, ListStartPointsRequest, ListStartPointsResponse, PinFolderRequest, PinFolderResponse, RedeemResetRequest,
    RedeemResetResponse, RefreshLimitsRequest, RefreshLimitsResponse, RemoveFolderRequest,
    RemoveFolderResponse,
};

use crate::api::Entry;
use crate::api::caller::{Caller, for_a_caller};
use crate::grpc::{settings_status, status, upgrade, wire_error};
use crate::runtime::ProfileRuntime;

/// Mounts HostService for `entry`: every entry asks the same.
pub(in crate::api) fn mount(
    routes: &mut RoutesBuilder,
    runtime: &Weak<ProfileRuntime>,
    _entry: Entry,
) {
    routes.add_service(for_a_caller(wire::host_service_server(Offers {
        runtime: runtime.clone(),
    })));
}

#[derive(Clone)]
struct Offers {
    runtime: Weak<ProfileRuntime>,
}

#[tonic::async_trait]
impl HostService for Offers {
    async fn get_catalogue(
        &self,
        request: Request<GetCatalogueRequest>,
    ) -> Result<Response<GetCatalogueResponse>, Status> {
        let runtime = upgrade(&self.runtime)?;
        let provider = request.into_inner().provider;
        let offered = runtime
            .host_catalogue(&provider)
            .await
            .map_err(|error| status(error.to_wire()))?;
        Ok(Response::new(GetCatalogueResponse {
            hash: offered.blob.hash,
            bytes: offered.blob.bytes,
        }))
    }

    async fn pin_folder(
        &self,
        request: Request<PinFolderRequest>,
    ) -> Result<Response<PinFolderResponse>, Status> {
        if let Caller::Agent { .. } = Caller::of(&request)? {
            return Err(status(wire_error(
                ErrorCode::PermissionDenied,
                "only a person pins a folder: the list is the host's setting",
            )));
        }
        let runtime = upgrade(&self.runtime)?;
        let request = request.into_inner();
        runtime
            .pin_folder(&request.path, request.pinned)
            .await
            .map_err(settings_status)?;
        Ok(Response::new(PinFolderResponse {}))
    }

    async fn get_activity(
        &self,
        request: Request<GetActivityRequest>,
    ) -> Result<Response<GetActivityResponse>, Status> {
        let runtime = upgrade(&self.runtime)?;
        crate::usage::activity(&*runtime, request.into_inner())
            .await
            .map(Response::new)
            .map_err(status)
    }

    async fn refresh_limits(
        &self,
        _request: Request<RefreshLimitsRequest>,
    ) -> Result<Response<RefreshLimitsResponse>, Status> {
        upgrade(&self.runtime)?.refresh_limits();
        Ok(Response::new(RefreshLimitsResponse {}))
    }

    async fn redeem_reset(
        &self,
        request: Request<RedeemResetRequest>,
    ) -> Result<Response<RedeemResetResponse>, Status> {
        if let Caller::Agent { .. } = Caller::of(&request)? {
            return Err(status(wire_error(
                ErrorCode::PermissionDenied,
                "only a person redeems a reset: it cannot be undone",
            )));
        }
        let runtime = upgrade(&self.runtime)?;
        let outcome = runtime
            .redeem_reset(request.into_inner())
            .await
            .map_err(|error| status(error.to_wire()))?;
        Ok(Response::new(RedeemResetResponse {
            outcome: outcome as i32,
        }))
    }

    async fn remove_folder(
        &self,
        request: Request<RemoveFolderRequest>,
    ) -> Result<Response<RemoveFolderResponse>, Status> {
        if let Caller::Agent { .. } = Caller::of(&request)? {
            return Err(status(wire_error(
                ErrorCode::PermissionDenied,
                "only a person takes a folder off the list",
            )));
        }
        let runtime = upgrade(&self.runtime)?;
        runtime.remove_folder(request.into_inner().path).await;
        Ok(Response::new(RemoveFolderResponse {}))
    }

    async fn get_settled_worktrees(
        &self,
        request: Request<GetSettledWorktreesRequest>,
    ) -> Result<Response<GetSettledWorktreesResponse>, Status> {
        let caller = Caller::of(&request)?;
        crate::settled::offered(&*upgrade(&self.runtime)?, &caller)
            .await
            .map(Response::new)
            .map_err(status)
    }

    async fn answer_settled_worktrees(
        &self,
        request: Request<AnswerSettledWorktreesRequest>,
    ) -> Result<Response<AnswerSettledWorktreesResponse>, Status> {
        let caller = Caller::of(&request)?;
        crate::settled::answer(&*upgrade(&self.runtime)?, &caller, request.into_inner())
            .await
            .map(Response::new)
            .map_err(status)
    }
    async fn list_start_points(
        &self,
        _: Request<ListStartPointsRequest>,
    ) -> Result<Response<ListStartPointsResponse>, Status> {
        Err(Status::unimplemented("listing where work can start"))
    }
}
