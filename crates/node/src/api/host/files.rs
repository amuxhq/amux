//! The files on this host, for a person to read: FileService.
//!
//! Answered about this host's own disk. An agent, here or on a paired host,
//! is refused: it reads with its own tools, which hold it to its own
//! permissions, and this would read past them. A person may read any file,
//! since they could start an agent here that reads it; so a host that runs no
//! agents, as a phone does, refuses them too.

use std::fs::File;
use std::io::{ErrorKind, Read as _};
use std::path::{Path, PathBuf};
use std::sync::Weak;

use tonic::service::RoutesBuilder;
use tonic::{Request, Response, Status};
use wire::file_service_server::FileService;
use wire::{ErrorCode, ReadFileRequest, ReadFileResponse};

use crate::api::Entry;
use crate::api::caller::{Caller, for_a_caller};
use crate::grpc::{status, upgrade, wire_error};
use crate::runtime::ProfileRuntime;

/// The most of a file one answer holds: room for any source file and a
/// phone's or a screen's picture.
const READ_LIMIT: u64 = 8 * 1024 * 1024;

/// Mounts FileService for `entry`: every entry, since the rule about the
/// caller is the same wherever the call came in.
pub(in crate::api) fn mount(
    routes: &mut RoutesBuilder,
    runtime: &Weak<ProfileRuntime>,
    _entry: Entry,
) {
    routes.add_service(for_a_caller(wire::file_service_server(Files {
        runtime: runtime.clone(),
    })));
}

#[derive(Clone)]
struct Files {
    runtime: Weak<ProfileRuntime>,
}

#[tonic::async_trait]
impl FileService for Files {
    async fn read_file(
        &self,
        request: Request<ReadFileRequest>,
    ) -> Result<Response<ReadFileResponse>, Status> {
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
        let path = request.into_inner().path;
        tokio::task::spawn_blocking(move || {
            read(&path, std::env::home_dir().as_deref(), READ_LIMIT)
        })
        .await
        .expect("reading a file does not panic")
        .map(Response::new)
        .map_err(|(code, why)| status(wire_error(code, why)))
    }
}

/// The file at `asked`, up to `limit` bytes of it, or why not.
fn read(
    asked: &str,
    home: Option<&Path>,
    limit: u64,
) -> Result<ReadFileResponse, (ErrorCode, String)> {
    let refused = |error: std::io::Error| match error.kind() {
        // A path through a file, as through a missing folder, names nothing.
        ErrorKind::NotFound | ErrorKind::NotADirectory => {
            (ErrorCode::NotFound, format!("there is no file at {asked}"))
        }
        _ => (
            ErrorCode::FailedPrecondition,
            format!("{asked} could not be read: {error}"),
        ),
    };
    let Some(path) = absolute(asked, home) else {
        return Err((
            ErrorCode::InvalidArgument,
            format!("{asked:?} is not an absolute path"),
        ));
    };
    let path = crate::plain_paths::canonical(&path).map_err(refused)?;
    // Checked before it is opened: opening a pipe waits for its writer.
    let found = path.metadata().map_err(refused)?;
    if !found.is_file() {
        let what = if found.is_dir() {
            "a folder"
        } else {
            "not a file"
        };
        return Err((ErrorCode::FailedPrecondition, format!("{asked} is {what}")));
    }
    let mut bytes = Vec::new();
    File::open(&path)
        .and_then(|file| file.take(limit).read_to_end(&mut bytes))
        .map_err(refused)?;
    Ok(ReadFileResponse {
        path: path.to_string_lossy().into_owned(),
        // The file may have grown since it was measured.
        size: found.len().max(bytes.len() as u64),
        bytes,
    })
}

/// `asked` as a path from the root: one from `~` is in `home`. None for a
/// relative path, which names nothing without an agent's folder.
fn absolute(asked: &str, home: Option<&Path>) -> Option<PathBuf> {
    if let Some(rest) = asked.strip_prefix('~')
        && rest.starts_with(std::path::is_separator)
    {
        return home.map(|home| home.join(rest.trim_start_matches(std::path::is_separator)));
    }
    let path = PathBuf::from(asked);
    path.is_absolute().then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_read_whole_or_cut_at_the_limit_and_says_its_size() {
        let temp = tempfile::tempdir().unwrap();
        let home = crate::plain_paths::canonical(temp.path()).unwrap();
        let file = home.join("notes.md");
        std::fs::write(&file, "# Notes").unwrap();
        let whole = ReadFileResponse {
            path: file.to_string_lossy().into_owned(),
            bytes: b"# Notes".to_vec(),
            size: 7,
        };
        let path = file.to_str().unwrap();
        assert_eq!(read(path, None, 7), Ok(whole.clone()));
        assert_eq!(read("~/notes.md", Some(&home), 7), Ok(whole.clone()));
        let cut = ReadFileResponse {
            bytes: b"# No".to_vec(),
            ..whole
        };
        assert_eq!(read(path, None, 4), Ok(cut));
    }

    #[test]
    fn what_is_not_a_file_says_so() {
        let temp = tempfile::tempdir().unwrap();
        let home = crate::plain_paths::canonical(temp.path()).unwrap();
        std::fs::write(home.join("file"), "").unwrap();
        let refused = |asked: &str| read(asked, Some(&home), READ_LIMIT).unwrap_err().0;
        assert_eq!(refused("~/missing.rs"), ErrorCode::NotFound);
        assert_eq!(refused("~/missing/main.rs"), ErrorCode::NotFound);
        assert_eq!(refused("~/file/main.rs"), ErrorCode::NotFound);
        assert_eq!(
            refused(home.to_str().unwrap()),
            ErrorCode::FailedPrecondition
        );
        for relative in ["", "file", "./file", "~", "~someone/file"] {
            assert_eq!(refused(relative), ErrorCode::InvalidArgument, "{relative}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_link_answers_with_the_file_it_leads_to() {
        let temp = tempfile::tempdir().unwrap();
        let home = crate::plain_paths::canonical(temp.path()).unwrap();
        std::fs::write(home.join("real"), "x").unwrap();
        std::os::unix::fs::symlink("real", home.join("link")).unwrap();
        let answer = read("~/link", Some(&home), READ_LIMIT).unwrap();
        assert_eq!(answer.path, home.join("real").to_string_lossy());
    }
}
