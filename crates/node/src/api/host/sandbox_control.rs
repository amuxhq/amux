//! What a device asks a sandbox it controls: SandboxControlService.
//!
//! Mounted on links only, and answered only to a daemon this one trusts as
//! its controller, so on an ordinary computer nobody is answered.

use std::sync::{Arc, Weak};

use futures_util::StreamExt as _;
use link_layer::trust::Role;
use tonic::service::RoutesBuilder;
use tonic::{Request, Response, Status, Streaming};
use wire::sandbox_control_service_server::SandboxControlService;
use wire::sign_in_program_request::Step;
use wire::{
    ErrorCode, HoldAwakeRequest, HoldAwakeResponse, SignInProgramRequest, SignInProgramResponse,
    WatchSandboxRequest, WatchSandboxResponse,
};

use crate::api::caller::PairedDaemon;
use crate::grpc::{EventStream, status, upgrade, wire_error};
use crate::runtime::ProfileRuntime;

pub(in crate::api) fn mount(routes: &mut RoutesBuilder, runtime: &Weak<ProfileRuntime>) {
    routes.add_service(wire::sandbox_control_service_server(Control {
        runtime: runtime.clone(),
    }));
}

#[derive(Clone)]
struct Control {
    runtime: Weak<ProfileRuntime>,
}

impl Control {
    /// The runtime, for a call from a device that controls this sandbox.
    fn controlled<T>(&self, request: &Request<T>) -> Result<Arc<ProfileRuntime>, Status> {
        let PairedDaemon(from) = PairedDaemon::of(request)?;
        let runtime = upgrade(&self.runtime)?;
        match runtime.driver().role(from) {
            Some(Role::Controller) => Ok(runtime),
            _ => Err(status(wire_error(
                ErrorCode::PermissionDenied,
                "only a device that controls this sandbox may ask that",
            ))),
        }
    }
}

#[tonic::async_trait]
impl SandboxControlService for Control {
    type WatchSandboxStream = EventStream<WatchSandboxResponse>;
    type HoldAwakeStream = EventStream<HoldAwakeResponse>;
    type SignInProgramStream = EventStream<SignInProgramResponse>;

    async fn watch_sandbox(
        &self,
        request: Request<WatchSandboxRequest>,
    ) -> Result<Response<Self::WatchSandboxStream>, Status> {
        self.controlled(&request)?;
        Err(Status::unimplemented("watching a sandbox"))
    }

    async fn hold_awake(
        &self,
        request: Request<HoldAwakeRequest>,
    ) -> Result<Response<Self::HoldAwakeStream>, Status> {
        self.controlled(&request)?;
        Err(Status::unimplemented("holding a sandbox awake"))
    }

    async fn sign_in_program(
        &self,
        request: Request<Streaming<SignInProgramRequest>>,
    ) -> Result<Response<Self::SignInProgramStream>, Status> {
        let runtime = self.controlled(&request)?;
        let mut asked = request.into_inner();
        let Some(Step::Program(program)) = asked.message().await?.and_then(|asked| asked.step)
        else {
            return Err(super::sandboxes::first_names("program"));
        };
        let answers = super::sandboxes::typed(asked, |asked| match asked.step {
            Some(Step::Typed(typed)) => Some(typed),
            _ => None,
        });
        let steps = runtime.sign_in_as_sandbox(&program, answers.boxed());
        Ok(Response::new(steps))
    }
}
