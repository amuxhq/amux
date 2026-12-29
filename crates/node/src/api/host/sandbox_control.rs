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
    ErrorCode, FollowActivityRequest, FollowActivityResponse, HoldAwakeRequest, HoldAwakeResponse,
    SignInProgramRequest, SignInProgramResponse, SleepRequest, SleepResponse, TellSetUpRequest,
    TellSetUpResponse, WatchSandboxRequest, WatchSandboxResponse,
};

use crate::api::caller::PairedDaemon;
use crate::grpc::{EventStream, status, upgrade, wire_error};
use crate::runtime::ProfileRuntime;
use crate::sandboxed::Sandboxed;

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

fn sandboxed(runtime: &ProfileRuntime) -> Result<&Arc<Sandboxed>, Status> {
    runtime.sandboxed().ok_or_else(|| {
        status(wire_error(
            ErrorCode::FailedPrecondition,
            "this computer is not a sandbox",
        ))
    })
}

#[tonic::async_trait]
impl SandboxControlService for Control {
    type WatchSandboxStream = EventStream<WatchSandboxResponse>;
    type FollowActivityStream = EventStream<FollowActivityResponse>;
    type HoldAwakeStream = EventStream<HoldAwakeResponse>;
    type SignInProgramStream = EventStream<SignInProgramResponse>;

    async fn watch_sandbox(
        &self,
        request: Request<WatchSandboxRequest>,
    ) -> Result<Response<Self::WatchSandboxStream>, Status> {
        let runtime = self.controlled(&request)?;
        let sandboxed = sandboxed(&runtime)?.clone();
        sandboxed.find_unpushed(&runtime).await;
        let mut state = sandboxed.state();
        state.mark_changed();
        let states = futures_util::stream::unfold(state, |mut state| async move {
            state.changed().await.ok()?;
            let now = state.borrow_and_update().clone();
            let response = WatchSandboxResponse { state: Some(now) };
            Some((Ok(response), state))
        });
        Ok(Response::new(states.boxed()))
    }

    async fn follow_activity(
        &self,
        request: Request<FollowActivityRequest>,
    ) -> Result<Response<Self::FollowActivityStream>, Status> {
        let runtime = self.controlled(&request)?;
        let since_ms = request.into_inner().since_ms;
        Ok(Response::new(crate::usage::follow_activity(
            &runtime, since_ms,
        )))
    }

    async fn hold_awake(
        &self,
        request: Request<HoldAwakeRequest>,
    ) -> Result<Response<Self::HoldAwakeStream>, Status> {
        let runtime = self.controlled(&request)?;
        let held = sandboxed(&runtime)?.enter().map_err(status)?;
        // Held as long as the stream is: it says so once and then nothing.
        let said = futures_util::stream::once(async { Ok(HoldAwakeResponse {}) });
        let holding = futures_util::stream::pending().map(move |never| {
            let _ = &held;
            never
        });
        Ok(Response::new(said.chain(holding).boxed()))
    }

    async fn sleep(
        &self,
        request: Request<SleepRequest>,
    ) -> Result<Response<SleepResponse>, Status> {
        let runtime = self.controlled(&request)?;
        let sandboxed = sandboxed(&runtime)?;
        sandboxed.sleep_now(&runtime).await.map_err(status)?;
        Ok(Response::new(SleepResponse {}))
    }

    async fn tell_set_up(
        &self,
        request: Request<TellSetUpRequest>,
    ) -> Result<Response<TellSetUpResponse>, Status> {
        let runtime = self.controlled(&request)?;
        let sandboxed = sandboxed(&runtime)?;
        let told = sandboxed.tell_set_up(&runtime, request.into_inner());
        told.await.map_err(status)?;
        Ok(Response::new(TellSetUpResponse {}))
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
        let steps = sandboxed(&runtime)?.sign_in(&runtime, &program, answers.boxed());
        steps.map(Response::new).map_err(status)
    }
}
