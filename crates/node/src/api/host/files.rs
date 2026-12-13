//! The files on this host, for a person to look through: FileService.
//!
//! Answered about this host's own disk. An agent, here or on a paired host,
//! is refused: it reads with its own tools, which hold it to its own
//! permissions, and this would read past them. A person may read any file,
//! since they could start an agent here that reads it; so a host that runs no
//! agents, as a phone does, refuses them too.

use std::sync::Weak;

use tokio::sync::mpsc;
use tonic::service::RoutesBuilder;
use tonic::{Request, Response, Status};
use wire::file_service_server::FileService;
use wire::{
    ErrorCode, ListFolderRequest, ListFolderResponse, ListRepositoryFilesRequest,
    ListRepositoryFilesResponse, ReadFileRequest, ReadFileResponse, SearchTextRequest,
    SearchTextResponse,
};

use crate::api::caller::{Caller, for_a_caller};
use crate::files;
use crate::grpc::{EventStream, status, upgrade, wire_error};
use crate::runtime::ProfileRuntime;

/// Mounts FileService: on every entry, since the rule about the caller is
/// the same wherever the call came in.
pub(in crate::api) fn mount(routes: &mut RoutesBuilder, runtime: &Weak<ProfileRuntime>) {
    routes.add_service(for_a_caller(wire::file_service_server(Files {
        runtime: runtime.clone(),
    })));
}

#[derive(Clone)]
struct Files {
    runtime: Weak<ProfileRuntime>,
}

impl Files {
    /// What a person asks; refused for an agent, and on a host that shares
    /// no files.
    fn asked<T>(&self, request: Request<T>) -> Result<T, Status> {
        if let Caller::Agent { .. } = Caller::of(&request)? {
            return Err(status(wire_error(
                ErrorCode::PermissionDenied,
                "only a person reads a host's files this way: an agent reads with its own tools",
            )));
        }
        if !upgrade(&self.runtime)?.runs_agents() {
            return Err(status(wire_error(
                ErrorCode::FailedPrecondition,
                "this device runs no agents, and shares no files",
            )));
        }
        Ok(request.into_inner())
    }
}

/// A call's answer as the parts arrive; dropping it ends the work.
pub(super) fn streamed<T: Send + 'static>(
    parts: mpsc::Receiver<Result<T, Status>>,
) -> Response<EventStream<T>> {
    Response::new(Box::pin(futures_util::stream::unfold(
        parts,
        |mut parts| async move { parts.recv().await.map(|part| (part, parts)) },
    )))
}

#[tonic::async_trait]
impl FileService for Files {
    async fn list_folder(
        &self,
        request: Request<ListFolderRequest>,
    ) -> Result<Response<ListFolderResponse>, Status> {
        files::list_folder(self.asked(request)?.path)
            .await
            .map(Response::new)
    }

    async fn list_repository_files(
        &self,
        request: Request<ListRepositoryFilesRequest>,
    ) -> Result<Response<ListRepositoryFilesResponse>, Status> {
        files::list_repository_files(self.asked(request)?.path)
            .await
            .map(Response::new)
    }

    type SearchTextStream = EventStream<SearchTextResponse>;

    async fn search_text(
        &self,
        request: Request<SearchTextRequest>,
    ) -> Result<Response<Self::SearchTextStream>, Status> {
        files::search_text(self.asked(request)?).await.map(streamed)
    }

    type ReadFileStream = EventStream<ReadFileResponse>;

    async fn read_file(
        &self,
        request: Request<ReadFileRequest>,
    ) -> Result<Response<Self::ReadFileStream>, Status> {
        files::read_file(self.asked(request)?.path)
            .await
            .map(streamed)
    }
}
