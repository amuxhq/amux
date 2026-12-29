//! What a client does about sandboxes: SandboxService.
//!
//! Answered by the node the client is attached to, never on a link: it acts
//! on the providers itself, with every other device off. An agent may start
//! a task, and one in a sandbox may propose how its repository is set up, and
//! nothing else here: the rest spends its person's money or opens their
//! accounts.

use std::sync::{Arc, Weak};

use futures_util::{Stream, StreamExt as _};
use git_facts::remote_identity;
use tonic::service::RoutesBuilder;
use tonic::{Request, Response, Status, Streaming};
use wire::sandbox_service_server::SandboxService;
use wire::{
    AnswerSetUpRequest, AnswerSetUpResponse, BuildCleanCopyRequest, BuildCleanCopyResponse,
    ConnectSandboxProviderRequest, ConnectSandboxProviderResponse, DeleteSandboxRequest,
    DeleteSandboxResponse, DeleteUnknownMachineRequest, DeleteUnknownMachineResponse,
    DisconnectSandboxProviderRequest, DisconnectSandboxProviderResponse, ErrorCode,
    FindFileRequest, FindFileResponse, FindFilesRequest, FindFilesResponse, FindPersonalRequest,
    FindPersonalResponse, ForgetSetUpRequest, ForgetSetUpResponse, ForgetSharedFileRequest,
    ForgetSharedFileResponse, ImportPersonalRequest, ImportPersonalResponse,
    ListGitHubRepositoriesRequest, ListGitHubRepositoriesResponse, PreviewDeleteSandboxRequest,
    PreviewDeleteSandboxResponse, ProposeSetUpRequest, ProposeSetUpResponse,
    ReadProviderUsageRequest, ReadProviderUsageResponse, ReadSharedFileRequest,
    ReadSharedFileResponse, RecoverUnknownMachineRequest, RecoverUnknownMachineResponse,
    RunElsewhereRequest, RunElsewhereResponse, SandboxProviderKind, SaveSharedFileRequest,
    SaveSharedFileResponse, SetRepositorySizeRequest, SetRepositorySizeResponse, ShareFilesRequest,
    ShareFilesResponse, SleepNowRequest, SleepNowResponse, StartTaskRequest, StartTaskResponse,
    SubscribeSandboxesRequest, SubscribeSandboxesResponse, UseBiggerMachineRequest,
    UseBiggerMachineResponse, WantAwakeRequest, WantAwakeResponse,
    connect_sandbox_provider_request,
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
        let profile = self.of_a_person(&request)?;
        let account = &request.get_ref().sandbox_provider_id;
        profile.clear_account(account).await;
        profile.disconnect_account(account).map_err(status)?;
        Ok(Response::new(DisconnectSandboxProviderResponse {}))
    }

    async fn read_provider_usage(
        &self,
        request: Request<ReadProviderUsageRequest>,
    ) -> Result<Response<ReadProviderUsageResponse>, Status> {
        self.of_a_person(&request)?
            .read_provider_usage(request.get_ref());
        Ok(Response::new(ReadProviderUsageResponse {}))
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
            .build_clean_copy(
                &remote_identity(&asked.repository),
                &asked.sandbox_provider_id,
            )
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
            .set_repository_size(&remote_identity(&repository), size)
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

    async fn run_elsewhere(
        &self,
        request: Request<RunElsewhereRequest>,
    ) -> Result<Response<RunElsewhereResponse>, Status> {
        let runtime = self.of_a_person(&request)?;
        let RunElsewhereRequest {
            sandbox_id,
            sandbox_provider_id,
        } = request.into_inner();
        let host = named_host(&sandbox_id).map_err(status)?;
        runtime
            .run_elsewhere(host, sandbox_provider_id)
            .map_err(status)?;
        Ok(Response::new(RunElsewhereResponse {}))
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

    async fn find_files(
        &self,
        request: Request<FindFilesRequest>,
    ) -> Result<Response<FindFilesResponse>, Status> {
        let runtime = self.of_a_person(&request)?;
        let repository = remote_identity(&request.get_ref().repository);
        let found = runtime.find_files(&repository).await;
        let found = found.map_err(status)?;
        Ok(Response::new(found))
    }

    async fn find_file(
        &self,
        request: Request<FindFileRequest>,
    ) -> Result<Response<FindFileResponse>, Status> {
        let runtime = self.of_a_person(&request)?;
        let FindFileRequest { repository, path } = request.into_inner();
        let found = runtime.find_file(&remote_identity(&repository), path).await;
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
            .share_files(&remote_identity(&repository), paths)
            .await
            .map_err(status)?;
        Ok(Response::new(ShareFilesResponse {}))
    }

    async fn forget_set_up(
        &self,
        request: Request<ForgetSetUpRequest>,
    ) -> Result<Response<ForgetSetUpResponse>, Status> {
        let runtime = self.of_a_person(&request)?;
        let gone = runtime.forget_set_up(&remote_identity(&request.into_inner().repository));
        gone.map_err(status)?;
        Ok(Response::new(ForgetSetUpResponse {}))
    }

    async fn list_git_hub_repositories(
        &self,
        request: Request<ListGitHubRepositoriesRequest>,
    ) -> Result<Response<ListGitHubRepositoriesResponse>, Status> {
        let runtime = self.of_a_person(&request)?;
        let query = request.into_inner().query;
        Ok(Response::new(runtime.github_repositories(&query).await))
    }

    async fn find_personal(
        &self,
        request: Request<FindPersonalRequest>,
    ) -> Result<Response<FindPersonalResponse>, Status> {
        let runtime = self.of_a_person(&request)?;
        Ok(Response::new(runtime.find_personal().await))
    }

    async fn import_personal(
        &self,
        request: Request<ImportPersonalRequest>,
    ) -> Result<Response<ImportPersonalResponse>, Status> {
        let runtime = self.of_a_person(&request)?;
        let ImportPersonalRequest { text, skills } = request.into_inner();
        let kept = runtime.import_personal(text, skills).await;
        kept.map_err(status)?;
        Ok(Response::new(ImportPersonalResponse {}))
    }

    async fn read_shared_file(
        &self,
        request: Request<ReadSharedFileRequest>,
    ) -> Result<Response<ReadSharedFileResponse>, Status> {
        let runtime = self.of_a_person(&request)?;
        let file = runtime.read_shared_file(request.into_inner().name);
        let file = file.map_err(status)?;
        Ok(Response::new(ReadSharedFileResponse {
            contents: file.contents,
            executable: file.executable,
        }))
    }

    async fn save_shared_file(
        &self,
        request: Request<SaveSharedFileRequest>,
    ) -> Result<Response<SaveSharedFileResponse>, Status> {
        let runtime = self.of_a_person(&request)?;
        let file = request.into_inner();
        runtime
            .save_shared_file(file.name, file.contents, file.executable)
            .map_err(status)?;
        Ok(Response::new(SaveSharedFileResponse {}))
    }

    async fn forget_shared_file(
        &self,
        request: Request<ForgetSharedFileRequest>,
    ) -> Result<Response<ForgetSharedFileResponse>, Status> {
        let runtime = self.of_a_person(&request)?;
        let gone = runtime.forget_shared_file(request.into_inner().name);
        gone.map_err(status)?;
        Ok(Response::new(ForgetSharedFileResponse {}))
    }

    async fn recover_unknown_machine(
        &self,
        request: Request<RecoverUnknownMachineRequest>,
    ) -> Result<Response<RecoverUnknownMachineResponse>, Status> {
        let runtime = self.of_a_person(&request)?;
        let asked = request.into_inner();
        let done = runtime.recover_unknown_machine(&asked.sandbox_provider_id, &asked.name);
        done.await.map_err(status)?;
        Ok(Response::new(RecoverUnknownMachineResponse {}))
    }

    async fn delete_unknown_machine(
        &self,
        request: Request<DeleteUnknownMachineRequest>,
    ) -> Result<Response<DeleteUnknownMachineResponse>, Status> {
        let runtime = self.of_a_person(&request)?;
        let asked = request.into_inner();
        let done = runtime.delete_unknown_machine(&asked.sandbox_provider_id, &asked.name);
        done.await.map_err(status)?;
        Ok(Response::new(DeleteUnknownMachineResponse {}))
    }
}
