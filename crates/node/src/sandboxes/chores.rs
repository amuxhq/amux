//! What an account needs beside the sandboxes in use, done by whichever of
//! the person's devices is on: machines left behind by a deleted sandbox go,
//! those nobody knows are found, and disks are kept from being cleared.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use prost::Message as _;
use sandbox_core::chores::{Copies, Known, Loose, copies, loose, stale};
use sandbox_core::device::{Ms, WHOSE};
use sandbox_core::provider::{
    Listing, Machine, MachineName, MachineRef, ProviderError, RunOutput, SavedCopy,
};
use sandbox_providers::SandboxProvider;
use shared_values::List;
use wire::{
    ErrorCode, SandboxMachine, SandboxPurpose, SandboxSize, SharedSandbox, SharedSandboxMachine,
};

use super::{Runtime, awake};
use crate::HostId;
use crate::grpc::wire_error;
use crate::runtime::ProfileRuntime;
use crate::shared::providers::connected;
use crate::shared::sandboxes::{MACHINE, SANDBOX, deleted, entries, sandboxes};

/// How long after it starts a device looks, once it has heard from the
/// others, and how long until it looks again.
const SOON: i64 = 30 * 1000;
const EVERY: i64 = 60 * 60 * 1000;
/// The longest a listing or a deletion may take.
const ANSWERS_WITHIN: Duration = Duration::from_secs(60);
/// The longest a machine nobody knows has to come up and say whose it is.
const SAYS_WITHIN: Duration = Duration::from_secs(150);
const AGAIN: Duration = Duration::from_secs(2);
/// The longest a sandbox woken for its disk's sake is waited for.
const WAKES_WITHIN: Duration = Duration::from_secs(10 * 60);

/// How long after it was started a sandbox for a sign-in is nobody's: a
/// good while longer than one may take.
const LEFT_AFTER: i64 = 60 * 60 * 1000;

/// The machines nobody knows, by the account they are in.
pub(super) type Strangers = BTreeMap<Vec<u8>, Vec<Stranger>>;

/// A machine nobody knows, by what amux wrote of it as it was made and by when
/// that was: what is on it could say anything.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stranger {
    pub name: MachineName,
    pub repository: String,
    pub made_at: Option<Ms>,
}

/// Looks now and again until the task is aborted.
pub(super) async fn keep_up(runtime: Runtime) {
    let mut wait = SOON;
    loop {
        let Some(me) = runtime.upgrade() else { return };
        let (clock, until) = (me.clock().clone(), me.clock_now() + wait);
        drop(me);
        clock.sleep_until(until).await;
        wait = EVERY;
        let Some(me) = runtime.upgrade() else { return };
        let stale = me.tidy_sandboxes().await;
        drop(me);
        // One at a time, or they would keep the person's own from starting.
        // Each is told what is new, finds nothing to do and sleeps again.
        for id in stale {
            if let Ok(Err(error)) = tokio::time::timeout(WAKES_WITHIN, awake(&runtime, id)).await {
                tracing::warn!(error = %error.message, sandbox = %id, "a sandbox long asleep was not woken");
            }
        }
    }
}

/// The sandboxes of sign-ins whose device went away before they were over.
fn left_behind(list: &List, now_ms: i64) -> Vec<HostId> {
    let since = |id: &HostId| {
        let entry = list.entry(&format!("{SANDBOX}{id}"));
        entry.map_or(now_ms, |entry| entry.stamp.at_ms)
    };
    sandboxes(list)
        .filter(|(id, sandbox)| {
            sandbox.started.purpose() == SandboxPurpose::SignIn && since(id) + LEFT_AFTER <= now_ms
        })
        .map(|(id, _)| id)
        .collect()
}

fn in_time<T>(
    done: Result<Result<T, ProviderError>, tokio::time::error::Elapsed>,
) -> Result<T, ProviderError> {
    done.unwrap_or_else(|_| Err(ProviderError::busy("it did not answer")))
}

fn refused(error: &ProviderError) -> wire::Error {
    wire_error(ErrorCode::Unavailable, error.to_string())
}

fn cannot(said: &str) -> wire::Error {
    wire_error(ErrorCode::FailedPrecondition, said)
}

impl ProfileRuntime {
    /// Looks over every connected account: deletes the machines of deleted
    /// sandboxes, notes those nobody knows, and answers the sandboxes whose
    /// disks are to be kept from being cleared.
    pub async fn tidy_sandboxes(self: &Arc<Self>) -> Vec<HostId> {
        let accounts: Vec<Vec<u8>> = self.shared().read(|list| {
            connected(list)
                .map(|(id, _)| id.as_bytes().to_vec())
                .collect()
        });
        let now = self.clock_now();
        for id in self.shared().read(|list| left_behind(list, now)) {
            if let Err(error) = self.mark_deleted(id) {
                tracing::warn!(error = %error.message, sandbox = %id, "a sign-in's sandbox stays");
            }
        }
        let mut strangers = Strangers::new();
        let mut due = Vec::new();
        for account in accounts {
            let Some((provider, mark)) = self.account_of(&account) else {
                continue;
            };
            let listing = tokio::time::timeout(ANSWERS_WITHIN, provider.list()).await;
            let listing = match in_time(listing) {
                Ok(listing) => listing,
                Err(error) => {
                    tracing::info!(%error, "an account's machines were not listed");
                    // What was found there last still is, for all this knows.
                    let held = self.strange_machines().remove(&account);
                    strangers.extend(held.map(|held| (account, held)));
                    continue;
                }
            };
            // Read after the listing: a sandbox is in the list before its
            // machine is asked for.
            let known = self.known_sandboxes();
            let now = self.clock_now().max(0) as Ms;
            let Loose { deleted, unknown } = loose(&listing, &mark, &known, now);
            for machine in deleted {
                tracing::info!(machine = %machine.name, "deleting a deleted sandbox's machine");
                let done = tokio::time::timeout(ANSWERS_WITHIN, provider.delete(&machine.id));
                if let Err(error) = in_time(done.await) {
                    tracing::warn!(%error, machine = %machine.name, "it was not deleted");
                }
            }
            if !unknown.is_empty() {
                let found = unknown.into_iter().map(|machine| Stranger {
                    name: machine.name,
                    repository: machine.repository,
                    made_at: machine.made_at,
                });
                strangers.insert(account, found.collect());
            }
            let touch_every = provider.facts().touch_every;
            let in_use = self.copies_in_use();
            let Copies { unused, idle } =
                copies(&listing, &mark, &known, &in_use, touch_every, now);
            for copy in unused {
                tracing::info!(copy = %copy.name.0, "deleting a copy nothing starts from");
                let done = tokio::time::timeout(ANSWERS_WITHIN, provider.delete_copy(&copy.id));
                if let Err(error) = in_time(done.await) {
                    tracing::info!(%error, copy = %copy.name.0, "it was not deleted");
                }
            }
            for copy in idle {
                let touched = tokio::time::timeout(WAKES_WITHIN, touch(&*provider, &copy)).await;
                if let Err(error) = in_time(touched) {
                    tracing::warn!(%error, copy = %copy.name.0, "a copy long unused was not woken");
                }
            }
            if let Some(touch_every) = touch_every {
                due.extend(stale(&listing, &known, touch_every, now));
            }
        }
        self.sandboxes.strangers.send_if_modified(|held| {
            let changed = *held != strangers;
            *held = strangers;
            changed
        });
        due.into_iter().map(HostId::from_bytes).collect()
    }

    /// The machines none of the person's devices knows, by the account each
    /// is in, as last looked.
    pub fn strange_machines(&self) -> BTreeMap<Vec<u8>, Vec<Stranger>> {
        self.sandboxes.strangers.borrow().clone()
    }

    fn known_sandboxes(&self) -> BTreeMap<[u8; 16], Known> {
        self.shared().read(|list| {
            let kept = entries(list).map(|(id, sandbox)| {
                let machine = sandbox.machine.machine;
                let name = machine.map(|machine| MachineName(machine.name));
                (*id.as_bytes(), Known::Kept(name))
            });
            // Last, as one whose machine is still there is in both.
            kept.chain(deleted(list).map(|id| (*id.as_bytes(), Known::Deleted)))
                .collect()
        })
    }

    /// The machine called `name` in an account, if no sandbox accounts for
    /// it.
    async fn stranger(
        self: &Arc<Self>,
        account: &[u8],
        name: &str,
    ) -> Result<(Arc<dyn SandboxProvider>, Machine), wire::Error> {
        let (provider, mark) = self
            .account_of(account)
            .ok_or_else(|| cannot("that account is no longer connected"))?;
        let listed = tokio::time::timeout(ANSWERS_WITHIN, provider.list()).await;
        let listing: Listing = in_time(listed).map_err(|error| refused(&error))?;
        let Loose { deleted, unknown } = loose(&listing, &mark, &self.known_sandboxes(), Ms::MAX);
        let mut strange = deleted.into_iter().chain(unknown);
        match strange.find(|machine| machine.name.0 == name) {
            Some(machine) => Ok((provider, machine)),
            None => Err(wire_error(
                ErrorCode::NotFound,
                "that machine is gone, or one of your sandboxes runs on it",
            )),
        }
    }

    fn no_stranger(&self, account: &[u8], name: &str) {
        self.sandboxes.strangers.send_modify(|strangers| {
            if let Some(found) = strangers.get_mut(account) {
                found.retain(|held| held.name.0 != name);
            }
            strangers.retain(|_, found| !found.is_empty());
        });
    }

    pub(crate) async fn delete_unknown_machine(
        self: &Arc<Self>,
        account: &[u8],
        name: &str,
    ) -> Result<(), wire::Error> {
        let (provider, machine) = self.stranger(account, name).await?;
        let deleted = tokio::time::timeout(ANSWERS_WITHIN, provider.delete(&machine.id)).await;
        in_time(deleted).map_err(|error| refused(&error))?;
        self.no_stranger(account, name);
        Ok(())
    }

    /// Takes a machine nobody knows up as the sandbox it was made for. It is
    /// believed in one thing: the key it answers under. An agent there could
    /// have it say anything else.
    pub(crate) async fn recover_unknown_machine(
        self: &Arc<Self>,
        account: &[u8],
        name: &str,
    ) -> Result<(), wire::Error> {
        let (provider, machine) = self.stranger(account, name).await?;
        let id = machine
            .name
            .sandbox()
            .map(HostId::from_bytes)
            .ok_or_else(|| cannot("amux did not make that machine for a sandbox"))?;
        if self.is_deleted(id) {
            return Err(cannot("that machine is a deleted sandbox's"));
        }
        if self.shared_sandbox(id).is_some() {
            return Err(cannot("you have that sandbox, on another machine"));
        }
        let said = tokio::time::timeout(SAYS_WITHIN, asks_whose(&*provider, &machine)).await;
        let said = in_time(said).map_err(|error| refused(&error))?;
        let pubkey = crate::sandboxed::key_said(&said.stdout)
            .filter(|_| said.exit_code == 0)
            .ok_or_else(|| cannot("nothing was ever started on that machine"))?;
        let size = provider.facts().default_size;
        let started = SharedSandbox {
            sandbox_provider_id: account.to_vec(),
            repository: machine.repository,
            purpose: SandboxPurpose::Chat as i32,
            pubkey,
            ..SharedSandbox::default()
        };
        let runs_on = SharedSandboxMachine {
            machine: Some(SandboxMachine {
                name: machine.name.0,
                size: Some(SandboxSize {
                    cpus: size.cpus,
                    memory_gb: size.memory_gb,
                }),
                seen: true,
                ..SandboxMachine::default()
            }),
            told: true,
            ..SharedSandboxMachine::default()
        };
        let kept = [
            (format!("{MACHINE}{id}"), Some(runs_on.encode_to_vec())),
            (format!("{SANDBOX}{id}"), Some(started.encode_to_vec())),
        ];
        self.shared()
            .change_all(|_| kept.into())
            .map_err(|error| error.to_wire())?;
        self.no_stranger(account, name);
        // It is up. It is told of this device, says what it has, and sleeps.
        let runtime = self.me();
        tokio::spawn(async move {
            let taken_up = async {
                // The list's followers take it on in a moment.
                while runtime
                    .upgrade()
                    .is_some_and(|me| me.sandboxes.get(id).is_none())
                {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                let _ = awake(&runtime, id).await;
            };
            let _ = tokio::time::timeout(WAKES_WITHIN, taken_up).await;
        });
        Ok(())
    }
}

/// Has the copy up for a moment, as the machine it is kept in, and asleep
/// again.
async fn touch(provider: &dyn SandboxProvider, copy: &SavedCopy) -> Result<(), ProviderError> {
    let machine = MachineRef(copy.id.0.clone());
    provider
        .start(&machine, provider.facts().default_size)
        .await?;
    loop {
        // It answers once its disk is back.
        match provider.run(&machine, "true", b"").await {
            Err(ProviderError::Busy { .. }) => tokio::time::sleep(AGAIN).await,
            Err(error) => return Err(error),
            Ok(_) => break,
        }
    }
    loop {
        match provider.stop(&machine).await {
            Err(ProviderError::Busy { .. }) => tokio::time::sleep(AGAIN).await,
            other => return other,
        }
    }
}

/// Has the machine up, and asks it.
async fn asks_whose(
    provider: &dyn SandboxProvider,
    machine: &Machine,
) -> Result<RunOutput, ProviderError> {
    let size = provider.facts().default_size;
    loop {
        match provider.run(&machine.id, WHOSE, b"").await {
            Err(ProviderError::Busy { .. }) => {}
            other => return other,
        }
        match provider.start(&machine.id, size).await {
            Ok(()) | Err(ProviderError::Busy { .. }) => tokio::time::sleep(AGAIN).await,
            Err(error) => return Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Nobody would see one, and it may be running.
    #[test]
    fn a_sandbox_left_from_a_sign_in_is_deleted_after_an_hour() {
        let mut list = List::default();
        let (task, signs_in) = (HostId::from_u128(1), HostId::from_u128(2));
        for (id, purpose) in [
            (task, SandboxPurpose::Chat),
            (signs_in, SandboxPurpose::SignIn),
        ] {
            let sandbox = SharedSandbox {
                purpose: purpose as i32,
                ..SharedSandbox::default()
            };
            let name = format!("{SANDBOX}{id}");
            let entry = list.change(&name, Some(sandbox.encode_to_vec()), 1_000, [1; 16]);
            list.take(name, entry.unwrap().unwrap());
        }
        assert!(left_behind(&list, 1_000 + LEFT_AFTER - 1).is_empty());
        assert_eq!(left_behind(&list, 1_000 + LEFT_AFTER), [signs_in]);
    }
}
