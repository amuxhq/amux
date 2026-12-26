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
    ErrorCode, GetActivityRequest, GetActivityResponse, GetCatalogueRequest, GetCatalogueResponse,
    ListStartPointsRequest, ListStartPointsResponse, PinFolderRequest, PinFolderResponse,
    RedeemResetRequest, RedeemResetResponse, RefreshLimitsRequest, RefreshLimitsResponse,
    RemoveFolderRequest, RemoveFolderResponse, SetUpSandboxServerRequest,
    SetUpSandboxServerResponse,
};

use crate::api::Entry;
use crate::api::caller::{Caller, for_a_caller};
use crate::grpc::{EventStream, settings_status, status, upgrade, wire_error};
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

    async fn set_up_sandbox_server(
        &self,
        request: Request<SetUpSandboxServerRequest>,
    ) -> Result<Response<SetUpSandboxServerResponse>, Status> {
        if let Caller::Agent { .. } = Caller::of(&request)? {
            return Err(status(wire_error(
                ErrorCode::PermissionDenied,
                "only a person turns sandboxes on for a server",
            )));
        }
        let runtime = upgrade(&self.runtime)?;
        #[cfg(unix)] // out of scope on Windows: holding sandboxes
        let outcome = runtime.set_up_server(request.into_inner()).await;
        #[cfg(windows)]
        let outcome = {
            let _ = runtime;
            Err(wire_error(
                ErrorCode::FailedPrecondition,
                "only a Linux server holds sandboxes",
            ))
        };
        Ok(Response::new(SetUpSandboxServerResponse {
            outcome: outcome.map_err(status)? as i32,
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

    type ListStartPointsStream = EventStream<ListStartPointsResponse>;

    async fn list_start_points(
        &self,
        request: Request<ListStartPointsRequest>,
    ) -> Result<Response<Self::ListStartPointsStream>, Status> {
        if let Caller::Agent { .. } = Caller::of(&request)? {
            return Err(status(wire_error(
                ErrorCode::PermissionDenied,
                "only a person asks where work can start",
            )));
        }
        let runtime = upgrade(&self.runtime)?;
        let of = request.into_inner().of.ok_or_else(|| {
            status(wire_error(
                ErrorCode::InvalidArgument,
                "of which repository",
            ))
        })?;
        let said = runtime.list_start_points(of).await.map_err(status)?;
        Ok(Response::new(said))
    }
}
