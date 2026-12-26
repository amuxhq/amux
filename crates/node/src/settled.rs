//! The one-time offer to clear the worktrees whose chats were settled before
//! this host began removing such worktrees by itself.

use std::path::Path;

use daemon_core::payload::{ClientRequest, Response};
use wire::{
    AnswerSettledWorktreesRequest, AnswerSettledWorktreesResponse, ErrorCode,
    GetSettledWorktreesResponse, SettledWorktree,
};

use crate::api::Caller;
use crate::create::Starts;
use crate::grpc::wire_error;

/// HostService.GetSettledWorktrees: the worktrees offered that hold nothing
/// unsaved, each with what it takes on disk.
pub async fn offered(
    host: &impl Starts,
    caller: &Caller,
) -> Result<GetSettledWorktreesResponse, wire::Error> {
    persons(caller)?;
    let offered = match host.ask(ClientRequest::OfferedWorktrees).await {
        Ok(Some(Response::Worktrees(worktrees))) => worktrees,
        other => return Err(failed(&other)),
    };
    let backends = host.workspaces().clone();
    let worktrees = os::task::aside(move || {
        // Each on a thread of its own: most of it is waiting for the drive.
        std::thread::scope(|scope| {
            let measured: Vec<_> = offered
                .iter()
                .map(|workspace| {
                    scope.spawn(|| {
                        let tidied = backends.inspect(workspace)?;
                        Some(SettledWorktree {
                            bytes: bytes_under(Path::new(&tidied.path)),
                            folder: tidied.path,
                            branch: tidied.branch,
                        })
                    })
                })
                .collect();
            measured
                .into_iter()
                .filter_map(|one| one.join().expect("measuring a worktree does not panic"))
                .collect()
        })
    })
    .await
    .map_err(|error| failed(&error))?;
    Ok(GetSettledWorktreesResponse { worktrees })
}

/// HostService.AnswerSettledWorktrees.
pub async fn answer(
    host: &impl Starts,
    caller: &Caller,
    request: AnswerSettledWorktreesRequest,
) -> Result<AnswerSettledWorktreesResponse, wire::Error> {
    persons(caller)?;
    let clear = request.clear;
    match host.ask(ClientRequest::AnswerWorktreeOffer { clear }).await {
        Ok(_) => Ok(AnswerSettledWorktreesResponse {}),
        Err(error) => Err(failed(&error)),
    }
}

fn persons(caller: &Caller) -> Result<(), wire::Error> {
    match caller {
        Caller::Person { .. } => Ok(()),
        Caller::Agent { .. } => Err(wire_error(
            ErrorCode::PermissionDenied,
            "only a person clears the worktrees of settled chats",
        )),
    }
}

fn failed(why: &impl std::fmt::Debug) -> wire::Error {
    wire_error(
        ErrorCode::Internal,
        format!("the settled worktrees: {why:?}"),
    )
}

/// What the files under `folder` hold. One that cannot be read counts for
/// nothing: this is for a person to weigh, not to the byte.
fn bytes_under(folder: &Path) -> u64 {
    let mut bytes = 0;
    let mut folders = vec![folder.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            // Of the link itself, for a link.
            match entry.metadata() {
                Ok(meta) if meta.is_dir() => folders.push(entry.path()),
                Ok(meta) => bytes += meta.len(),
                Err(_) => {}
            }
        }
    }
    bytes
}
