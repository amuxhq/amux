//! What a client does about sandboxes: SandboxService.
//!
//! Answered by the node the client is attached to, never on a link: it acts
//! on the providers itself, with every other device off. An agent may start
//! a task, and one in a sandbox may propose how its repository is set up, and
//! nothing else here: the rest spends its person's money or opens their
//! accounts.

use std::sync::{Arc, Weak};

use futures_util::{Stream, StreamExt as _};
use tonic::service::RoutesBuilder;
use tonic::{Request, Response, Status, Streaming};
use wire::sandbox_service_server::SandboxService;
use wire::{
    AnswerSetUpRequest, AnswerSetUpResponse, BuildCleanCopyRequest, BuildCleanCopyResponse,
    ConnectSandboxProviderRequest, ConnectSandboxProviderResponse, DeleteMachineRequest,
    DeleteMachineResponse, DeleteSandboxRequest, DeleteSandboxResponse,
    DisconnectSandboxProviderRequest, DisconnectSandboxProviderResponse, ErrorCode,
    FindFileRequest, FindFileResponse, FindFilesRequest, FindFilesResponse,
    PreviewDeleteSandboxRequest, PreviewDeleteSandboxResponse, ProposeSetUpRequest,
    ProposeSetUpResponse, RecoverMachineRequest, RecoverMachineResponse, SandboxProviderKind,
    SetDeviceYoursRequest, SetDeviceYoursResponse, SetFileRequest, SetFileResponse,
    SetRepositorySizeRequest, SetRepositorySizeResponse, ShareFilesRequest, ShareFilesResponse,
    SignInForSandboxesRequest, SignInForSandboxesResponse, SleepNowRequest, SleepNowResponse,
    StartTaskRequest, StartTaskResponse, SubscribeSandboxesRequest, SubscribeSandboxesResponse,
    UseBiggerMachineRequest, UseBiggerMachineResponse, WantAwakeRequest, WantAwakeResponse,
    connect_sandbox_provider_request, sign_in_for_sandboxes_request,
};

use crate::api::caller::{Caller, for_a_caller};
use crate::grpc::{EventStream, status, upgrade, wire_error};
use crate::pairing::named_host;
use crate::runtime::ProfileRuntime;

pub(in crate::api) fn mount(routes: &mut RoutesBuilder, runtime: &Weak<ProfileRuntime>) {
    routes.add_service(for_a_caller(wire::sandbox_service_server(Sandboxes {
        runtime: runtime.clone(),
    })));
}

#[derive(Clone)]
struct Sandboxes {
    runtime: Weak<ProfileRuntime>,
}

impl Sandboxes {
    /// The runtime, for a call only a person makes.
    fn of_a_person<T>(&self, request: &Request<T>) -> Result<Arc<ProfileRuntime>, Status> {
        if let Caller::Agent { .. } = Caller::of(request)? {
            return Err(status(wire_error(
                ErrorCode::PermissionDenied,
                "only a person decides about sandboxes and the accounts behind them",
            )));
        }
        upgrade(&self.runtime)
    }
}

/// The refusal of a stream whose first message does not say what it is for.
pub(super) fn first_names(what: &str) -> Status {
    status(wire_error(
        ErrorCode::InvalidArgument,
        format!("the first message names the {what}"),
    ))
}

/// What the person types in the rest of `asked`, to the end of the call.
pub(super) fn typed<T: Send + 'static>(
    asked: Streaming<T>,
    of: impl Fn(T) -> Option<String> + Send + 'static,
) -> impl Stream<Item = String> + Send + 'static {
    futures_util::stream::unfold((asked, of), |(mut asked, of)| async move {
        while let Ok(Some(message)) = asked.message().await {
            if let Some(typed) = of(message) {
                return Some((typed, (asked, of)));
            }
        }
        None
    })
}

#[tonic::async_trait]
impl SandboxService for Sandboxes {
    type SubscribeSandboxesStream = EventStream<SubscribeSandboxesResponse>;
    type ConnectSandboxProviderStream = EventStream<ConnectSandboxProviderResponse>;
    type WantAwakeStream = EventStream<WantAwakeResponse>;
    type SignInForSandboxesStream = EventStream<SignInForSandboxesResponse>;

    async fn sign_in_for_sandboxes(
        &self,
        request: Request<Streaming<SignInForSandboxesRequest>>,
    ) -> Result<Response<Self::SignInForSandboxesStream>, Status> {
        use sign_in_for_sandboxes_request::Step;
        let runtime = self.of_a_person(&request)?;
        let mut asked = request.into_inner();
        let Some(Step::Program(program)) = asked.message().await?.and_then(|asked| asked.step)
        else {
            return Err(first_names("program"));
        };
        let answers = typed(asked, |asked| match asked.step {
            Some(Step::Typed(typed)) => Some(typed),
            _ => None,
        });
        runtime
            .sign_in_for_sandboxes(program, answers.boxed())
            .map(Response::new)
            .map_err(status)
    }

    async fn subscribe_sandboxes(
        &self,
        request: Request<SubscribeSandboxesRequest>,
    ) -> Result<Response<Self::SubscribeSandboxesStream>, Status> {
        let runtime = self.of_a_person(&request)?;
        Ok(Response::new(runtime.follow_sandboxes()))
    }

    async fn connect_sandbox_provider(
        &self,
        request: Request<Streaming<ConnectSandboxProviderRequest>>,
    ) -> Result<Response<Self::ConnectSandboxProviderStream>, Status> {
        use connect_sandbox_provider_request::Step;
        let runtime = self.of_a_person(&request)?;
        let mut asked = request.into_inner();
        let kind = match asked.message().await?.and_then(|asked| asked.step) {
            Some(Step::Kind(kind)) => SandboxProviderKind::try_from(kind).unwrap_or_default(),
            _ => return Err(first_names("provider")),
        };
        let keys = typed(asked, |asked| match asked.step {
            Some(Step::Key(key)) => Some(key),
            _ => None,
        });
        let events = runtime
            .connect_account(kind, keys.boxed())
            .map_err(status)?
            .map(|event| Ok(ConnectSandboxProviderResponse { event: Some(event) }));
        Ok(Response::new(events.boxed()))
    }

    async fn disconnect_sandbox_provider(
        &self,
        request: Request<DisconnectSandboxProviderRequest>,
    ) -> Result<Response<DisconnectSandboxProviderResponse>, Status> {
        self.of_a_person(&request)?
            .disconnect_account(&request.get_ref().provider_id)
            .map_err(status)?;
        Ok(Response::new(DisconnectSandboxProviderResponse {}))
    }

    async fn start_task(
        &self,
        request: Request<StartTaskRequest>,
    ) -> Result<Response<StartTaskResponse>, Status> {
        let caller = Caller::of(&request)?.clone();
        let started = upgrade(&self.runtime)?
            .start_task(&caller, request.into_inner())
            .await;
        started.map(Response::new).map_err(status)
    }

    async fn want_awake(
        &self,
        request: Request<WantAwakeRequest>,
    ) -> Result<Response<Self::WantAwakeStream>, Status> {
        let runtime = self.of_a_person(&request)?;
        let host = named_host(&request.get_ref().sandbox_id).map_err(status)?;
        let unit = runtime.sandbox_unit(host).map_err(status)?;
        let mut standing = unit.standing();
        standing.mark_changed();
        let held = (standing, unit.want());
        let said = futures_util::stream::unfold(held, |(mut standing, want)| async move {
            want.heard().await;
            standing.changed().await.ok()?;
            let now = standing.borrow_and_update().clone();
            let response = WantAwakeResponse {
                power: now.power as i32,
                trouble: now.wire_trouble() as i32,
                said: now.said,
            };
            Some((Ok(response), (standing, want)))
        });
        Ok(Response::new(said.boxed()))
    }

    async fn propose_set_up(
        &self,
        request: Request<ProposeSetUpRequest>,
    ) -> Result<Response<ProposeSetUpResponse>, Status> {
        let runtime = upgrade(&self.runtime)?;
        let refused = |said| status(wire_error(ErrorCode::FailedPrecondition, said));
        let agent = match Caller::of(&request)? {
            Caller::Agent { agent, .. } if agent.host == runtime.host() => agent.agent,
            _ => {
                return Err(refused(
                    "only an agent proposes a setup, in its own sandbox",
                ));
            }
        };
        let sandboxed = runtime
            .sandboxed()
            .ok_or_else(|| refused("only in a sandbox is a repository's setup proposed"))?;
        let summary = request.into_inner().summary;
        let said = sandboxed.propose_set_up(&runtime, agent.as_bytes().to_vec(), summary);
        let said = said.await.map_err(status)?;
        Ok(Response::new(ProposeSetUpResponse { said }))
    }

    async fn answer_set_up(
        &self,
        request: Request<AnswerSetUpRequest>,
    ) -> Result<Response<AnswerSetUpResponse>, Status> {
        let runtime = self.of_a_person(&request)?;
        let asked = request.into_inner();
        let sandbox = named_host(&asked.sandbox_id).map_err(status)?;
        runtime
            .answer_set_up(sandbox, asked.number, asked.answer())
            .map_err(status)?;
        Ok(Response::new(AnswerSetUpResponse {}))
    }

    async fn build_clean_copy(
        &self,
        request: Request<BuildCleanCopyRequest>,
    ) -> Result<Response<BuildCleanCopyResponse>, Status> {
        let runtime = self.of_a_person(&request)?;
        let asked = request.into_inner();
        runtime
            .build_clean_copy(&asked.repository, &asked.provider_id)
            .map_err(status)?;
        Ok(Response::new(BuildCleanCopyResponse {}))
    }

    async fn set_repository_size(
        &self,
        request: Request<SetRepositorySizeRequest>,
    ) -> Result<Response<SetRepositorySizeResponse>, Status> {
        let runtime = self.of_a_person(&request)?;
        let SetRepositorySizeRequest { repository, size } = request.into_inner();
        runtime
            .set_repository_size(&repository, size)
            .map_err(status)?;
        Ok(Response::new(SetRepositorySizeResponse {}))
    }

    async fn use_bigger_machine(
        &self,
        request: Request<UseBiggerMachineRequest>,
    ) -> Result<Response<UseBiggerMachineResponse>, Status> {
        let runtime = self.of_a_person(&request)?;
        let host = named_host(&request.get_ref().sandbox_id).map_err(status)?;
        runtime.use_bigger_machine(host).map_err(status)?;
        Ok(Response::new(UseBiggerMachineResponse {}))
    }

    async fn sleep_now(
        &self,
        request: Request<SleepNowRequest>,
    ) -> Result<Response<SleepNowResponse>, Status> {
        let runtime = self.of_a_person(&request)?;
        let host = named_host(&request.get_ref().sandbox_id).map_err(status)?;
        runtime.sleep_now(host).await.map_err(status)?;
        Ok(Response::new(SleepNowResponse {}))
    }

    async fn preview_delete_sandbox(
        &self,
        request: Request<PreviewDeleteSandboxRequest>,
    ) -> Result<Response<PreviewDeleteSandboxResponse>, Status> {
        self.of_a_person(&request)?;
        let host = named_host(&request.get_ref().sandbox_id).map_err(status)?;
        let preview = crate::sandboxes::preview_delete(&self.runtime, host).await;
        preview.map(Response::new).map_err(status)
    }

    async fn delete_sandbox(
        &self,
        request: Request<DeleteSandboxRequest>,
    ) -> Result<Response<DeleteSandboxResponse>, Status> {
        let runtime = self.of_a_person(&request)?;
        let host = named_host(&request.get_ref().sandbox_id).map_err(status)?;
        let deleted = "the person deleted it".to_owned();
        let owed = runtime
            .owed_for(host, wire::ExitCause::Stopped, deleted)
            .await;
        runtime.delete_sandbox(host).map_err(status)?;
        if let Some(report) = owed {
            tokio::spawn(async move { runtime.tell_parent(host, report).await });
        }
        Ok(Response::new(DeleteSandboxResponse {}))
    }

    async fn set_device_yours(
        &self,
        request: Request<SetDeviceYoursRequest>,
    ) -> Result<Response<SetDeviceYoursResponse>, Status> {
        let runtime = self.of_a_person(&request)?;
        let host = named_host(&request.get_ref().host_id).map_err(status)?;
        runtime
            .say_yours(host, request.get_ref().yours)
            .map_err(|error| status(error.to_wire()))?;
        Ok(Response::new(SetDeviceYoursResponse {}))
    }

    async fn find_files(
        &self,
        request: Request<FindFilesRequest>,
    ) -> Result<Response<FindFilesResponse>, Status> {
        let runtime = self.of_a_person(&request)?;
        let found = runtime.find_files(&request.get_ref().repository).await;
        let found = found.map_err(status)?;
        Ok(Response::new(found))
    }

    async fn find_file(
        &self,
        request: Request<FindFileRequest>,
    ) -> Result<Response<FindFileResponse>, Status> {
        let runtime = self.of_a_person(&request)?;
        let FindFileRequest { repository, path } = request.into_inner();
        let found = runtime.find_file(&repository, path).await;
        let file = Some(found.map_err(status)?);
        Ok(Response::new(FindFileResponse { file }))
    }

    async fn share_files(
        &self,
        request: Request<ShareFilesRequest>,
    ) -> Result<Response<ShareFilesResponse>, Status> {
        let runtime = self.of_a_person(&request)?;
        let ShareFilesRequest { repository, paths } = request.into_inner();
        runtime
            .share_files(&repository, paths)
            .await
            .map_err(status)?;
        Ok(Response::new(ShareFilesResponse {}))
    }

    async fn set_file(
        &self,
        request: Request<SetFileRequest>,
    ) -> Result<Response<SetFileResponse>, Status> {
        let runtime = self.of_a_person(&request)?;
        let file = request.into_inner();
        runtime
            .set_file(&file.repository, &file.path, file.contents)
            .map_err(status)?;
        Ok(Response::new(SetFileResponse {}))
    }

    async fn recover_machine(
        &self,
        request: Request<RecoverMachineRequest>,
    ) -> Result<Response<RecoverMachineResponse>, Status> {
        let runtime = self.of_a_person(&request)?;
        let asked = request.into_inner();
        let done = runtime.recover_machine(&asked.provider_id, &asked.name);
        done.await.map_err(status)?;
        Ok(Response::new(RecoverMachineResponse {}))
    }

    async fn delete_machine(
        &self,
        request: Request<DeleteMachineRequest>,
    ) -> Result<Response<DeleteMachineResponse>, Status> {
        let runtime = self.of_a_person(&request)?;
        let asked = request.into_inner();
        let done = runtime.delete_machine(&asked.provider_id, &asked.name);
        done.await.map_err(status)?;
        Ok(Response::new(DeleteMachineResponse {}))
    }
}
