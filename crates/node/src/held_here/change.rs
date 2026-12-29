//! Changing what sandboxes on this computer may have, and turning them off.
//! Root's part does both because the account they are for asks, so neither
//! takes a password; it refuses where an administrator set them up.

use std::time::Duration;

use tonic::Status;
use vm_core::{Amounts, Stage, State};
use wire::machine_admin_service_client::MachineAdminServiceClient;
use wire::{
    ErrorCode, MachineLimits, SetMachineLimitsRequest, SleepMachinesRequest, TurnOffMachinesRequest,
};

use super::{Paths, service, state};
use crate::grpc::wire_error;
use crate::runtime::ProfileRuntime;
use crate::shared::sandboxes::entries;

fn not(why: &str) -> wire::Error {
    wire_error(ErrorCode::FailedPrecondition, why)
}

fn said(status: Status) -> wire::Error {
    not(status.message())
}

/// How long this device's sandboxes have to fall asleep before amux stops all
/// the same: well within what a supervisor gives its daemon to stop. Root's
/// part goes on with the rest.
const ASLEEP_WITHIN: Duration = Duration::from_secs(20);

/// Puts the sandboxes on this device to sleep, where it has any. Those that only
/// this daemon holds are ended if they still run then: nobody would hold them
/// to what they may have, or put them to sleep.
pub(crate) async fn sleep_all(paths: &Paths) {
    let is_on = matches!(state(&paths.root), Ok(Some(state))
        if state.owner == paths.account.uid && state.stage == Stage::On);
    if !is_on {
        return;
    }
    let asleep = async {
        let mut root = wire::machine_admin_service_client(service(&paths.socket).await?);
        root.sleep_machines(SleepMachinesRequest {}).await
    };
    match tokio::time::timeout(ASLEEP_WITHIN, asleep).await {
        Ok(Ok(_)) => {}
        Ok(Err(status)) => tracing::warn!("sandboxes stay awake: {}", status.message()),
        Err(_) => tracing::warn!("some sandboxes are not asleep yet"),
    }
    if let Some(own) = &paths.own {
        let end = own.end.clone();
        let ended = tokio::task::spawn_blocking(move || end()).await;
        if let Err(error) = ended.map_err(std::io::Error::other).and_then(|done| done) {
            tracing::warn!(%error, "a sandbox runs on with nobody to hold it");
        }
    }
}

impl ProfileRuntime {
    /// The sandboxes here, if they are this account's, and root's part.
    async fn with_them_on(
        &self,
    ) -> Result<
        (
            Paths,
            State,
            MachineAdminServiceClient<tonic::transport::Channel>,
        ),
        wire::Error,
    > {
        let off = || not("Sandboxes aren’t turned on there.");
        let paths = self.launch().held_here.ok_or_else(off)?;
        let may = self.held_here.may.lock().unwrap().clone();
        let state = state(&paths.root).map_err(|error| not(&error.to_string()))?;
        let mine = state.filter(|state| may.is_some_and(|(account, _)| account.uid == state.owner));
        let state = mine.ok_or_else(off)?;
        if state.by_administrator {
            return Err(not(
                "An administrator of this computer set its sandboxes up, and changes them.",
            ));
        }
        let channel = service(&paths.socket).await.map_err(said)?;
        Ok((paths, state, wire::machine_admin_service_client(channel)))
    }

    pub(crate) async fn change_here(&self, to: Amounts) -> Result<(), wire::Error> {
        let (paths, state, mut root) = self.with_them_on().await?;
        if let Some(why) = to.refused(&paths.look(), state.amounts.disk_gb) {
            return Err(wire_error(ErrorCode::InvalidArgument, &why));
        }
        let limits = Some(MachineLimits {
            memory_mib: u64::from(to.memory_gb) << 10,
            disk_bytes: u64::from(to.disk_gb) << 30,
        });
        root.set_machine_limits(SetMachineLimitsRequest { limits })
            .await
            .map_err(said)?;
        self.held_here.ring.notify_one();
        Ok(())
    }

    pub(crate) async fn turn_off_here(&self) -> Result<(), wire::Error> {
        let (paths, _, mut root) = self.with_them_on().await?;
        root.turn_off_machines(TurnOffMachinesRequest {})
            .await
            .map_err(said)?;
        // Root answered that it will. It begins by taking away what says that
        // they are on, which the look below is to find gone.
        for _ in 0..50 {
            if matches!(super::state(&paths.root), Ok(None)) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        self.held_here.ring.notify_one();
        Ok(())
    }

    /// Whether the host `id` is a sandbox on this device.
    pub(crate) fn holds_sandbox(&self, id: &[u8]) -> bool {
        let sandbox = crate::HostId::from_slice(id).ok();
        let sandbox = sandbox.and_then(|id| self.shared_sandbox(id));
        sandbox.is_some_and(|sandbox| sandbox.started.sandbox_provider_id == self.host().as_bytes())
    }

    /// Forgets every sandbox that was on this computer, on every device: their
    /// machines went as it was turned off, whoever did that.
    pub(super) fn forget_sandboxes_here(&self) {
        let mine = self.host();
        let gone: Vec<_> = self.shared().read(|list| {
            entries(list)
                .filter(|(_, sandbox)| sandbox.started.sandbox_provider_id == mine.as_bytes())
                .map(|(id, _)| id)
                .collect()
        });
        for id in gone {
            let forgotten = self.mark_deleted(id).and_then(|()| {
                let forgotten = self.forget_sandbox(id);
                forgotten.map_err(|error| error.to_wire())
            });
            if let Err(error) = forgotten {
                tracing::warn!(error = %error.message, sandbox = %id, "a sandbox that went is still listed");
            }
        }
    }
}
