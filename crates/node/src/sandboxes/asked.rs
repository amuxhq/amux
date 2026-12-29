//! What a person asks about one sandbox.

use std::time::Duration;

use prost::Message as _;
use shared_values::List;
use wire::{
    ErrorCode, PreviewDeleteSandboxResponse, SandboxPower, SandboxState, SharedDeleted,
    SleepRequest, UnpushedWork, WatchSandboxRequest,
};

use super::tend::waits;
use super::unmade::is_unmade;
use super::{Runtime, Unit, awake};
use crate::HostId;
use crate::grpc::wire_error;
use crate::runtime::ProfileRuntime;
use crate::shared::sandboxes::{ANSWERED, DELETED, PROPOSAL, READY, is_deleted, sandbox};

/// How long a sandbox has to wake and say what it holds, before the person
/// is told that it could not be asked.
const SAYS_WITHIN: Duration = Duration::from_secs(150);

fn no_such() -> wire::Error {
    wire_error(ErrorCode::NotFound, "there is no such sandbox")
}

impl ProfileRuntime {
    pub(crate) fn sandbox_unit(&self, id: HostId) -> Result<std::sync::Arc<Unit>, wire::Error> {
        self.sandboxes.get(id).ok_or_else(no_such)
    }

    /// Puts the sandbox to sleep, if it is up and nothing is at work there.
    pub(crate) async fn sleep_now(&self, id: HostId) -> Result<(), wire::Error> {
        let unit = self.sandbox_unit(id)?;
        let rests = unit
            .said
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|said| said.resting);
        // Asked of the link, as how it stands is only found out again once
        // the provider has answered what it was asked last.
        if !self.is_linked(id) || rests {
            return match unit.standing().borrow().power {
                SandboxPower::Starting => Err(wire_error(
                    ErrorCode::FailedPrecondition,
                    "the sandbox is only just starting",
                )),
                _ => Ok(()),
            };
        }
        let channel = self.reach(id).await;
        let channel = channel.map_err(|why| why.error(&self.host_name(id)))?;
        let mut sandbox = wire::sandbox_control_service_client(channel);
        let asked = sandbox.sleep(SleepRequest {}).await;
        asked.map(drop).map_err(|status| said_by(&status))
    }

    /// Deletes the sandbox with everything in it. Every device forgets its
    /// chats as it hears, and any of them deletes the machine.
    pub(crate) fn delete_sandbox(&self, id: HostId) -> Result<(), wire::Error> {
        self.sandbox_unit(id)?;
        self.mark_deleted(id)
    }

    pub(crate) fn mark_deleted(&self, id: HostId) -> Result<(), wire::Error> {
        self.mark_deleted_if(id, |_| true).map(drop)
    }

    /// Deletes the sandbox `id` for its person, who settled it at `since` and
    /// has not gone back to it; whether it did.
    pub(super) fn goes_settled(&self, id: HostId, since: u64) -> Result<bool, wire::Error> {
        self.mark_deleted_if(id, |list| {
            let held = sandbox(list, id).filter(|_| !is_deleted(list, id));
            let settled = held.and_then(|held| held.filed.settled_at_ms);
            settled.is_some_and(|at| at.max(0) as u64 == since)
        })
    }

    fn mark_deleted_if(
        &self,
        id: HostId,
        may: impl FnOnce(&List) -> bool,
    ) -> Result<bool, wire::Error> {
        let deleted = SharedDeleted {
            at_ms: self.clock_now(),
        };
        // Nobody can answer it, or be told more by its chat.
        let of = [PROPOSAL, ANSWERED, READY].map(|of| (format!("{of}{id}"), None));
        let mut changes = vec![(format!("{DELETED}{id}"), Some(deleted.encode_to_vec()))];
        changes.extend(of);
        let is_marked = self
            .shared()
            .change_all(|list| if may(list) { changes } else { Vec::new() })
            .map_err(|error| error.to_wire())?;
        if is_marked {
            self.has_its_task(id);
            if let Some(unit) = self.sandboxes.get(id) {
                unit.ring.notify_one();
            }
        }
        Ok(is_marked)
    }
}

/// What deleting the sandbox would lose, asked of the sandbox itself, which
/// is woken for it.
pub(crate) async fn preview_delete(
    runtime: &Runtime,
    id: HostId,
) -> Result<PreviewDeleteSandboxResponse, wire::Error> {
    let me = runtime.upgrade().ok_or_else(no_such)?;
    let unit = me.sandbox_unit(id)?;
    if me.shared_sandbox(id).is_some_and(|it| is_unmade(&it)) {
        return Ok(PreviewDeleteSandboxResponse::default());
    }
    drop(me);
    let says = async {
        match unpushed(runtime, id).await {
            // The link to one that was woken may be there only as it goes to
            // sleep again, with no time left to answer.
            Err(_) if waits(runtime, &unit).await => unpushed(runtime, id).await,
            said => said,
        }
    };
    let said = match tokio::time::timeout(SAYS_WITHIN, says).await {
        Ok(Ok(unpushed)) => {
            return Ok(PreviewDeleteSandboxResponse {
                unpushed,
                unreachable: None,
            });
        }
        Ok(Err(error)) => error.message,
        Err(_) => match &*unit.standing().borrow() {
            standing if standing.trouble.is_some() => standing.said.clone(),
            _ => "it did not wake".to_owned(),
        },
    };
    Ok(PreviewDeleteSandboxResponse {
        unpushed: Vec::new(),
        unreachable: Some(said),
    })
}

async fn unpushed(runtime: &Runtime, id: HostId) -> Result<Vec<UnpushedWork>, wire::Error> {
    let _awake = awake(runtime, id).await?;
    let me = runtime.upgrade().ok_or_else(no_such)?;
    let channel = me.reach(id).await;
    let channel = channel.map_err(|why| why.error(&me.host_name(id)))?;
    drop(me);
    let mut client = wire::sandbox_control_service_client(channel);
    // It looks as it is asked, and says so first.
    let states = client.watch_sandbox(WatchSandboxRequest {}).await;
    let said = match states {
        Ok(states) => states.into_inner().message().await,
        Err(status) => Err(status),
    };
    let state = said.map_err(|status| said_by(&status))?;
    let state = state.and_then(|said| said.state);
    unpushed_in(state)
}

/// What a sandbox says that only it has. One that says nothing has not said that
/// nothing would be lost.
fn unpushed_in(state: Option<SandboxState>) -> Result<Vec<UnpushedWork>, wire::Error> {
    let silent = || wire_error(ErrorCode::Unavailable, "it did not say what it holds");
    Ok(state.ok_or_else(silent)?.unpushed)
}

pub(super) fn said_by(status: &tonic::Status) -> wire::Error {
    link_layer::net_error::from_status(status)
        .unwrap_or_else(|| wire_error(ErrorCode::Unavailable, status.message()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sandbox_that_says_nothing_has_not_said_that_nothing_is_lost() {
        assert!(unpushed_in(None).is_err());
        assert_eq!(unpushed_in(Some(SandboxState::default())), Ok(Vec::new()));
    }
}
