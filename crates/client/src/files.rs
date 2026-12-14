//! The files on a host, for a person to look through: `FileService`.

use wire::file_service_client::FileServiceClient;
use wire::read_file_response::Part;
use wire::{FileHead, ListFolderResponse, ListRepositoryFilesResponse, SearchTextResponse};

use crate::{Addressed, Conn, RpcError, held, stub};

/// One host's files. Every path is absolute on that host, or from its home
/// (`~/…`).
#[derive(Clone)]
pub struct HostFiles {
    to: Addressed,
}

impl HostFiles {
    pub(crate) fn new(to: Addressed) -> Self {
        Self { to }
    }

    fn stub(&self) -> Result<FileServiceClient<Conn>, RpcError> {
        Ok(stub!(FileServiceClient<Conn>, self.to.conn()?))
    }

    /// What the folder at `path` holds, one level down.
    pub async fn list(&self, path: &str) -> Result<ListFolderResponse, RpcError> {
        let request = wire::ListFolderRequest {
            path: path.to_owned(),
        };
        Ok(self.stub()?.list_folder(request).await?.into_inner())
    }

    /// Every file of the repository `path` is in.
    pub async fn repository(&self, path: &str) -> Result<ListRepositoryFilesResponse, RpcError> {
        let request = wire::ListRepositoryFilesRequest {
            path: path.to_owned(),
        };
        let answer = self.stub()?.list_repository_files(request).await?;
        Ok(answer.into_inner())
    }

    /// The lines holding `text` in the files of the repository `path` is
    /// in, as they are found. Dropping the stream ends the search.
    pub async fn search(
        &self,
        path: &str,
        text: &str,
        match_case: bool,
    ) -> Result<tonic::Streaming<SearchTextResponse>, RpcError> {
        let request = wire::SearchTextRequest {
            path: path.to_owned(),
            text: text.to_owned(),
            match_case,
        };
        Ok(self.stub()?.search_text(request).await?.into_inner())
    }

    /// The file at `path` as it is now, its bytes to be read from the
    /// answer. Dropping it stops the host reading.
    pub async fn read(&self, path: &str) -> Result<FileRead, RpcError> {
        let request = wire::ReadFileRequest {
            path: path.to_owned(),
        };
        let mut parts = self.stub()?.read_file(request).await?.into_inner();
        let first = parts.message().await?.and_then(|first| first.part);
        let head = held(match first {
            Some(Part::Head(head)) => Some(head),
            _ => None,
        })?;
        Ok(FileRead { head, parts })
    }
}

/// A file being read.
pub struct FileRead {
    pub head: FileHead,
    parts: tonic::Streaming<wire::ReadFileResponse>,
}

impl FileRead {
    /// The next bytes, in order; none after the last.
    pub async fn next(&mut self) -> Result<Option<Vec<u8>>, RpcError> {
        Ok(match self.parts.message().await? {
            Some(wire::ReadFileResponse {
                part: Some(Part::Bytes(bytes)),
            }) => Some(bytes),
            _ => None,
        })
    }
}
