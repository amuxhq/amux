//! The files on this host, for a person to look through: FileService.
//!
//! Answered about this host's own disk, by the rules in [`crate::files`].

use std::sync::Weak;
use std::task::Poll;
use std::time::{Duration, Instant};

use futures_util::StreamExt as _;
use tonic::service::RoutesBuilder;
use tonic::{Request, Response, Status};
use wire::file_service_server::FileService;
use wire::{
    ListFolderRequest, ListFolderResponse, ListRepositoryFilesRequest, ListRepositoryFilesResponse,
    ReadFileRequest, ReadFileResponse, SearchTextRequest, SearchTextResponse,
};

use crate::api::caller::{Caller, for_a_caller};
use crate::files;
use crate::grpc::{EventStream, status, streamed, upgrade};
use crate::handle::Parts;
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

/// How long found lines wait for more to be sent with them.
const GATHER: Duration = Duration::from_millis(30);

/// `found` with the lines git has found already sent together, and none
/// held back while git looks for the next.
fn gathered(mut found: Parts<SearchTextResponse>) -> Parts<SearchTextResponse> {
    let mut held = SearchTextResponse::default();
    let mut sent = Instant::now();
    Box::pin(futures_util::stream::poll_fn(move |cx| {
        loop {
            let next = found.poll_next_unpin(cx);
            let due = match next {
                Poll::Ready(Some(Ok(part))) => {
                    held.matches.extend(part.matches);
                    sent.elapsed() >= GATHER
                }
                Poll::Ready(Some(Err(_))) => return next,
                Poll::Ready(None) | Poll::Pending if held.matches.is_empty() => return next,
                Poll::Ready(None) | Poll::Pending => true,
            };
            if due {
                sent = Instant::now();
                return Poll::Ready(Some(Ok(std::mem::take(&mut held))));
            }
        }
    }))
}

#[tonic::async_trait]
impl FileService for Files {
    async fn list_folder(
        &self,
        request: Request<ListFolderRequest>,
    ) -> Result<Response<ListFolderResponse>, Status> {
        let caller = Caller::of(&request)?;
        let host = upgrade(&self.runtime)?;
        files::list_folder(&*host, &caller, request.into_inner())
            .await
            .map(Response::new)
            .map_err(status)
    }

    async fn list_repository_files(
        &self,
        request: Request<ListRepositoryFilesRequest>,
    ) -> Result<Response<ListRepositoryFilesResponse>, Status> {
        let caller = Caller::of(&request)?;
        let host = upgrade(&self.runtime)?;
        files::list_repository_files(&*host, &caller, request.into_inner())
            .await
            .map(Response::new)
            .map_err(status)
    }

    type SearchTextStream = EventStream<SearchTextResponse>;

    async fn search_text(
        &self,
        request: Request<SearchTextRequest>,
    ) -> Result<Response<Self::SearchTextStream>, Status> {
        let caller = Caller::of(&request)?;
        let host = upgrade(&self.runtime)?;
        files::search_text(&*host, &caller, request.into_inner())
            .await
            .map(|found| streamed(gathered(found), 8))
            .map_err(status)
    }

    type ReadFileStream = EventStream<ReadFileResponse>;

    async fn read_file(
        &self,
        request: Request<ReadFileRequest>,
    ) -> Result<Response<Self::ReadFileStream>, Status> {
        let caller = Caller::of(&request)?;
        let host = upgrade(&self.runtime)?;
        files::read_file(&*host, &caller, request.into_inner())
            .await
            .map(|pieces| streamed(pieces, 4))
            .map_err(status)
    }
}
