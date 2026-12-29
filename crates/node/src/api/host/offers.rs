//! What this host offers before any agent exists: HostService.
//!
//! Answered by this host about itself. What its providers offer is the
//! same to every caller. Its folders are not asked here: they ride on its
//! own entry, which every node holds a copy of. Pinning one changes its
//! `repositories` setting, which is its person's, as the rest of its
//! settings are: an agent, here or on a paired host, is refused. So is one
//! redeeming a reset of a provider's account, which cannot be undone.

use std::sync::{Arc, Weak};

use futures_util::StreamExt as _;
use tonic::service::RoutesBuilder;
use tonic::{Request, Response, Status, Streaming};
use wire::host_service_server::HostService;
use wire::sign_in_program_request::Step;
use wire::{
    ChangeSandboxServerRequest, ChangeSandboxServerResponse, CheckProgramsRequest,
    CheckProgramsResponse, ErrorCode, GetActivityRequest, GetActivityResponse, GetCatalogueRequest,
    GetCatalogueResponse, ListStartPointsRequest, ListStartPointsResponse, PinFolderRequest,
    PinFolderResponse, RedeemResetRequest, RedeemResetResponse, RefreshLimitsRequest,
    RefreshLimitsResponse, RemoveFolderRequest, RemoveFolderResponse, SetUpSandboxServerRequest,
    SetUpSandboxServerResponse, SignInFor, SignInProgramRequest, SignInProgramResponse,
    TakeVaultsRequest, TakeVaultsResponse, TurnOffSandboxServerRequest,
    TurnOffSandboxServerResponse, UpdateProgramRequest, UpdateProgramResponse,
};

use super::sandboxes::{first_names, typed};
use crate::api::Entry;
use crate::api::caller::{At, Caller, for_a_caller};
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

impl Offers {
    /// This host as a place for sandboxes, for a person to change.
    fn as_server<T>(&self, request: &Request<T>) -> Result<Arc<ProfileRuntime>, Status> {
        let refused = "only a person decides about the sandboxes a server holds";
        self.for_a_person(request, refused)
    }

    /// This host, unless an agent asks, who is `refused`.
    fn for_a_person<T>(
        &self,
        request: &Request<T>,
        refused: &str,
    ) -> Result<Arc<ProfileRuntime>, Status> {
        if let Caller::Agent { .. } = Caller::of(request)? {
            return Err(status(wire_error(ErrorCode::PermissionDenied, refused)));
        }
        upgrade(&self.runtime)
    }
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
        let server = self.as_server(&request)?;
        let from = match Caller::of(&request)? {
            Caller::Person {
                at: At::Paired(from),
                ..
            } => Some(from),
            _ => None,
        };
        let outcome = server.set_up_server(from, request.into_inner()).await;
        Ok(Response::new(SetUpSandboxServerResponse {
            outcome: outcome.map_err(status)? as i32,
        }))
    }

    async fn change_sandbox_server(
        &self,
        request: Request<ChangeSandboxServerRequest>,
    ) -> Result<Response<ChangeSandboxServerResponse>, Status> {
        let server = self.as_server(&request)?;
        let ChangeSandboxServerRequest { memory_gb, disk_gb } = request.into_inner();
        let amounts = vm_core::Amounts { memory_gb, disk_gb };
        server.change_server(amounts).await.map_err(status)?;
        Ok(Response::new(ChangeSandboxServerResponse {}))
    }

    async fn turn_off_sandbox_server(
        &self,
        request: Request<TurnOffSandboxServerRequest>,
    ) -> Result<Response<TurnOffSandboxServerResponse>, Status> {
        let server = self.as_server(&request)?;
        server.turn_off_server().await.map_err(status)?;
        Ok(Response::new(TurnOffSandboxServerResponse {}))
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

    type TakeVaultsStream = EventStream<TakeVaultsResponse>;

    async fn take_vaults(
        &self,
        request: Request<Streaming<TakeVaultsRequest>>,
    ) -> Result<Response<Self::TakeVaultsStream>, Status> {
        let Caller::Person {
            at: At::Paired(from),
            ..
        } = Caller::of(&request)?
        else {
            return Err(status(wire_error(
                ErrorCode::PermissionDenied,
                "only a person at another of their devices lets this one in",
            )));
        };
        let runtime = upgrade(&self.runtime)?;
        let said = runtime.take_vaults(from, request.into_inner());
        said.map(Response::new).map_err(status)
    }

    type SignInProgramStream = EventStream<SignInProgramResponse>;

    async fn sign_in_program(
        &self,
        request: Request<Streaming<SignInProgramRequest>>,
    ) -> Result<Response<Self::SignInProgramStream>, Status> {
        let Caller::Person { at, .. } = Caller::of(&request)? else {
            return Err(status(wire_error(
                ErrorCode::PermissionDenied,
                "only a person signs a program in",
            )));
        };
        let runtime = upgrade(&self.runtime)?;
        let mut asked = request.into_inner();
        let Some(Step::Begin(begin)) = asked.message().await?.and_then(|asked| asked.step) else {
            return Err(first_names("program"));
        };
        let what_for = begin.what_for();
        let answers = typed(asked, |asked| match asked.step {
            Some(Step::Typed(typed)) => Some(typed),
            _ => None,
        });
        let steps = match (what_for, at) {
            (SignInFor::ThisHost, at) => {
                let here = matches!(at, At::Here);
                runtime.sign_in_here(&begin.program, here, answers.boxed())
            }
            (SignInFor::Sandboxes, At::Here) => {
                runtime.sign_in_for_sandboxes(begin.program, begin.with_key, answers.boxed())
            }
            (SignInFor::Sandboxes, At::Paired(from)) => {
                runtime.sign_in_for_controller(from, &begin.program, answers.boxed())
            }
            (SignInFor::Unspecified, _) => return Err(first_names("use of the sign-in")),
        };
        steps.map(Response::new).map_err(status)
    }

    async fn check_programs(
        &self,
        request: Request<CheckProgramsRequest>,
    ) -> Result<Response<CheckProgramsResponse>, Status> {
        let refused = "only a person looks at a device’s programs";
        self.for_a_person(&request, refused)?.check_programs();
        Ok(Response::new(CheckProgramsResponse {}))
    }

    type UpdateProgramStream = EventStream<UpdateProgramResponse>;

    async fn update_program(
        &self,
        request: Request<UpdateProgramRequest>,
    ) -> Result<Response<Self::UpdateProgramStream>, Status> {
        let runtime = self.for_a_person(&request, "only a person updates a program")?;
        let updated = runtime.update_program(request.into_inner().program);
        updated.map(Response::new).map_err(status)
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
