//! How big a repository's sandboxes are, and moving one that is there to the
//! next size up.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use prost::Message as _;
use sandbox_core::provider::{Facts, MachineName, Power, Size};
use tokio::time::Instant;
use wire::{ErrorCode, SandboxSize, SharedSandboxMachine};

use super::status::wire_size;
use super::{Runtime, Unit, awake};
use crate::HostId;
use crate::grpc::wire_error;
use crate::runtime::ProfileRuntime;
use crate::shared::sandboxes::{MACHINE, SIZE};

/// How long between looks at whether it can be restarted, and whether it is
/// down.
const LOOK: Duration = Duration::from_secs(2);
/// The longest it may take to be down and up again, once nothing is at work in
/// it. It has its new size whenever it wakes after that.
const RESTARTS_WITHIN: Duration = Duration::from_secs(10 * 60);

/// What a restart does next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Next {
    Look,
    Wake,
    Leave,
}

/// By the machine's `power`, which is none where it is gone and an error where
/// its account did not say, `waited` after nothing was at work in it.
fn next(power: Result<Option<Power>, ()>, waited: Duration) -> Next {
    match power {
        Ok(Some(Power::Asleep)) => Next::Wake,
        // It comes up no more, or is gone.
        Ok(Some(Power::Broken) | None) => Next::Leave,
        _ if waited >= RESTARTS_WITHIN => Next::Leave,
        _ => Next::Look,
    }
}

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
        if address.is_empty() {
            return Ok(());
        }
        let size = size.map(|size| size.encode_to_vec());
        self.shared()
            .change_all(|_| vec![(format!("{SIZE}{address}"), size)])
            .map(drop)
            .map_err(|error| error.to_wire())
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
            .account_of(&sandbox.started.sandbox_provider_id)
            .ok_or_else(|| cannot("its account is no longer connected"))?;
        let facts = provider.facts();
        let machine = sandbox.machine.machine.as_ref();
        let of_repository = self.size_for(&sandbox.started.repository);
        let size = machine.and_then(|machine| machine.size).or(of_repository);
        let size = size.unwrap_or_else(|| wire_size(facts.default_size));
        let next = bigger(&facts, size).ok_or_else(|| cannot("it has the biggest machine"))?;
        let next = wire_size(next);
        if of_repository.is_none_or(|size| size.memory_gb < next.memory_gb) {
            self.set_repository_size(&sandbox.started.repository, Some(next))?;
        }
        if !facts.resizes {
            return Ok(());
        }
        self.revise_sandbox(MACHINE, id, |held: &mut SharedSandboxMachine| {
            if let Some(machine) = &mut held.machine {
                machine.size = Some(next);
            }
        })?;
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
    let mut since = None;
    loop {
        let Some(me) = runtime.upgrade() else { return };
        let Some(sandbox) = me.shared_sandbox(unit.id) else {
            return;
        };
        if unit.standing.borrow().up {
            since = None;
            // Refused while something is at work in it, which is asked about
            // again.
            let _ = me.sleep_now(unit.id).await;
            drop(me);
        } else {
            let since = *since.get_or_insert_with(Instant::now);
            let account = me.account_of(&sandbox.started.sandbox_provider_id);
            drop(me);
            let looks = async {
                let (provider, _) = account.ok_or(())?;
                let listing = provider.list().await.map_err(drop)?;
                let machine = sandbox.machine.machine.ok_or(())?;
                let machine = listing.machine(&MachineName(machine.name));
                Ok(machine.map(|machine| machine.power))
            };
            let within = since + RESTARTS_WITHIN;
            let power = tokio::time::timeout_at(within, looks).await;
            match next(power.unwrap_or(Err(())), since.elapsed()) {
                Next::Look => {}
                Next::Leave => return,
                Next::Wake => {
                    let _ = tokio::time::timeout_at(within, awake(runtime, unit.id)).await;
                    return;
                }
            }
        }
        tokio::time::sleep(LOOK).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_restart_ends_whatever_becomes_of_the_machine() {
        let (soon, late) = (Duration::from_secs(5), RESTARTS_WITHIN);
        let of = |power: Power| Ok(Some(power));
        for (power, at_first, at_last) in [
            (of(Power::Asleep), Next::Wake, Next::Wake),
            (of(Power::Stopping), Next::Look, Next::Leave),
            (of(Power::Paused), Next::Look, Next::Leave),
            (of(Power::Broken), Next::Leave, Next::Leave),
            (Ok(None), Next::Leave, Next::Leave),
            (Err(()), Next::Look, Next::Leave),
        ] {
            let does = [next(power, soon), next(power, late)];
            assert_eq!(does, [at_first, at_last], "{power:?}");
        }
    }
}
