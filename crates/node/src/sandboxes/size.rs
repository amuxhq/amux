//! How big a repository's sandboxes are, and moving one that is there to the
//! next size up.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use sandbox_core::provider::{Facts, MachineName, Power, Size};
use wire::{ErrorCode, SandboxSize};

use super::status::wire_size;
use super::{Runtime, Unit, awake};
use crate::HostId;
use crate::grpc::wire_error;
use crate::runtime::ProfileRuntime;

/// How long between looks at whether it can be restarted, and whether it is
/// down.
const LOOK: Duration = Duration::from_secs(2);

/// The next size up from `size`.
fn bigger(facts: &Facts, size: SandboxSize) -> Option<Size> {
    let sizes = facts.sizes.iter().copied();
    let larger = sizes.filter(|one| one.memory_gb > size.memory_gb);
    larger.min_by_key(|one| (one.memory_gb, one.cpus))
}

impl ProfileRuntime {
    /// The size a repository's new sandboxes get from now on; none for what
    /// their provider gives by itself.
    pub(crate) fn set_repository_size(
        &self,
        address: &str,
        size: Option<SandboxSize>,
    ) -> Result<(), wire::Error> {
        self.change_repository(address, |repository| repository.size = size)
    }

    /// Moves the sandbox to the next size up, and its repository's new ones
    /// with it. Where its provider can give a machine another size it
    /// restarts, once nothing is at work in it; elsewhere only the new ones
    /// are bigger.
    pub(crate) fn use_bigger_machine(self: &Arc<Self>, id: HostId) -> Result<(), wire::Error> {
        let cannot = |said: &str| wire_error(ErrorCode::FailedPrecondition, said);
        let unit = self.sandbox_unit(id)?;
        if unit.resizing.load(Ordering::Relaxed) {
            // Asked twice before it is done: it goes up once.
            return Ok(());
        }
        let sandbox = self
            .shared_sandbox(id)
            .ok_or_else(|| cannot("it was deleted"))?;
        let (provider, _) = self
            .account_of(&sandbox.sandbox_provider_id)
            .ok_or_else(|| cannot("its account is no longer connected"))?;
        let facts = provider.facts();
        let machine = sandbox.machine.as_ref();
        let of_repository = self.size_for(&sandbox.repository);
        let size = machine.and_then(|machine| machine.size).or(of_repository);
        let size = size.unwrap_or_else(|| wire_size(facts.default_size));
        let next = bigger(&facts, size).ok_or_else(|| cannot("it has the biggest machine"))?;
        let next = wire_size(next);
        if of_repository.is_none_or(|size| size.memory_gb < next.memory_gb) {
            self.set_repository_size(&sandbox.repository, Some(next))?;
        }
        if !facts.resizes {
            return Ok(());
        }
        self.change_sandbox(&unit, |sandbox| {
            if let Some(machine) = &mut sandbox.machine {
                machine.size = Some(next);
            }
        })
        .map_err(|error| wire_error(ErrorCode::Internal, error.to_string()))?;
        // One that sleeps gets it as it next wakes.
        if unit.standing.borrow().up {
            unit.resizing.store(true, Ordering::Relaxed);
            unit.moved.send_replace(());
            let runtime = self.me();
            tokio::spawn(async move {
                restart(&runtime, &unit).await;
                unit.resizing.store(false, Ordering::Relaxed);
                unit.moved.send_replace(());
            });
        }
        Ok(())
    }
}

/// Puts the sandbox to sleep, and once its machine is down has it up again.
async fn restart(runtime: &Runtime, unit: &Unit) {
    loop {
        let Some(me) = runtime.upgrade() else { return };
        let Some(sandbox) = me.shared_sandbox(unit.id) else {
            return;
        };
        if unit.standing.borrow().up {
            // Refused while something is at work in it, which is asked about
            // again.
            let _ = me.sleep_now(unit.id).await;
        } else if let Some((provider, _)) = me.account_of(&sandbox.sandbox_provider_id)
            && let Some(machine) = sandbox.machine
            && let Ok(listing) = provider.list().await
        {
            match listing.machine(&MachineName(machine.name)) {
                None => return,
                Some(machine) if machine.power == Power::Asleep => break,
                Some(_) => {}
            }
        }
        drop(me);
        tokio::time::sleep(LOOK).await;
    }
    drop(awake(runtime, unit.id).await);
}
