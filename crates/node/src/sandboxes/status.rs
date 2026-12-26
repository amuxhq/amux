//! Everything a client is told about sandboxes, whole on every change.

use std::collections::BTreeMap;
use std::sync::atomic::Ordering;

use sandbox_core::provider::Size;
use shared_values::List;
use tokio::sync::watch;
use wire::{
    SandboxPower, SandboxProviderKind, SandboxProviderStatus, SandboxRepositoryStatus, SandboxSize,
    SandboxStatus, SandboxStep, SandboxTrouble, SetUpStanding, SetUpStep, SharedSandbox,
    SharedSandboxProvider, SubscribeSandboxesResponse, UnknownMachine,
};

use super::chores::Strangers;
use super::{Runtime, Standing};
use crate::HostId;
use crate::grpc::EventStream;
use crate::runtime::ProfileRuntime;
use crate::shared::env_files::env_paths;
use crate::shared::providers::connected;
use crate::shared::sandboxes::{repositories, sandboxes, set_up};
use crate::shared::sign_ins::sign_in_statuses;

/// What is wrong with an account, and not with one machine there, worst
/// first.
const OF_ACCOUNT: [SandboxTrouble; 5] = [
    SandboxTrouble::SignIn,
    SandboxTrouble::Plan,
    SandboxTrouble::NeedsPro,
    SandboxTrouble::ServerOffline,
    SandboxTrouble::Busy,
];

pub(super) fn wire_size(size: Size) -> SandboxSize {
    SandboxSize {
        cpus: size.cpus,
        memory_gb: size.memory_gb,
    }
}

/// What stands in a sandbox's way: what keeps it from being up, else what it
/// says of itself.
fn trouble(
    standing: &Standing,
    step: SandboxStep,
    said: &wire::SandboxState,
) -> (SandboxTrouble, String) {
    let own = |trouble| (trouble, String::new());
    match () {
        () if standing.trouble != SandboxTrouble::Unspecified => {
            (standing.trouble, standing.said.clone())
        }
        // Before a setup that failed, as it may have for want of these.
        () if said.out_of_memory => own(SandboxTrouble::OutOfMemory),
        () if said.disk_nearly_full => own(SandboxTrouble::DiskNearlyFull),
        () if step == SandboxStep::Failed => (SandboxTrouble::SetUpFailed, said.said.clone()),
        () => own(SandboxTrouble::Unspecified),
    }
}

/// How each repository's new sandboxes start.
fn repositories_now(list: &List) -> Vec<SandboxRepositoryStatus> {
    let status = |(address, known): (&str, wire::SharedRepository)| {
        let set_up = set_up(list, address).unwrap_or_default();
        let run = set_up.run.unwrap_or_default();
        SandboxRepositoryStatus {
            address: address.to_owned(),
            size: known.size,
            copies: set_up.copies,
            set_up_standing: run.standing,
            set_up: set_up.script,
            env_paths: env_paths(list, address),
            set_up_sandbox_id: run.chat_sandbox_id,
            ..SandboxRepositoryStatus::default()
        }
    };
    repositories(list).map(status).collect()
}

/// What keeps a sandbox from going on that waits for nothing but another
/// one: that one's.
fn inherited(own: SandboxTrouble, of: &SandboxStatus) -> bool {
    own == SandboxTrouble::Unspecified && of.trouble() != SandboxTrouble::SetUpFailed
}

impl ProfileRuntime {
    /// Whether the account is a server of the person's that cannot be
    /// reached now.
    pub(super) fn is_offline(&self, account: &SharedSandboxProvider) -> bool {
        account.kind() == SandboxProviderKind::Server
            && HostId::from_slice(&account.server_host_id)
                .is_ok_and(|server| server != self.host() && !self.is_linked(server))
    }

    pub(super) fn is_on_offline(&self, sandbox: &SharedSandbox) -> bool {
        let on = |list: &List| {
            let account = connected(list).find(|(id, _)| id.as_bytes() == &*sandbox.provider_id);
            account.map(|(_, account)| account)
        };
        self.shared()
            .read(on)
            .is_some_and(|account| self.is_offline(&account))
    }

    /// Where the setup of a repository under way is, and the device it cannot
    /// go on without, where that is away.
    fn set_up_now(&self, run: &wire::SetUpRun) -> (SetUpStep, Vec<u8>) {
        if run.standing() != SetUpStanding::Working {
            return Default::default();
        }
        let asks = HostId::from_slice(&run.chat_sandbox_id)
            .ok()
            .and_then(|chat| self.sandboxes.get(chat))
            .is_some_and(|unit| unit.asks.load(Ordering::Relaxed));
        let step = match &run.trial {
            Some(trial) if trial.passed => SetUpStep::Keeping,
            Some(trial) if trial.of == 0 => SetUpStep::Looking,
            Some(_) => SetUpStep::Trying,
            None if asks => SetUpStep::Asking,
            None if !run.chat_sandbox_id.is_empty() => SetUpStep::WorkingOut,
            None => SetUpStep::Looking,
        };
        let away = HostId::from_slice(&run.carried_by_host_id)
            .is_ok_and(|carrier| carrier != self.host() && !self.is_linked(carrier));
        let needs = away.then(|| run.carried_by_host_id.clone());
        (step, needs.unwrap_or_default())
    }

    fn status_of(&self, id: HostId, sandbox: SharedSandbox) -> SandboxStatus {
        let unit = self.sandboxes.get(id);
        let standing = unit.as_ref().map(|unit| unit.standing.borrow().clone());
        let standing = standing.unwrap_or_default();
        let said = unit
            .as_ref()
            .and_then(|unit| unit.said.lock().unwrap().clone());
        let said = said.unwrap_or_default();
        let step = said.step();
        let resizing = unit.is_some_and(|unit| unit.resizing.load(Ordering::Relaxed));
        let (trouble, words) = match trouble(&standing, step, &said) {
            // Being seen to.
            (SandboxTrouble::OutOfMemory, _) if resizing => Default::default(),
            other => other,
        };
        let waits_for = self.waited_for(&sandbox).unwrap_or_default();
        let size = sandbox.machine.and_then(|machine| machine.size);
        SandboxStatus {
            sandbox_id: id.as_bytes().to_vec(),
            provider_id: sandbox.provider_id,
            size: size.or_else(|| self.size_for(&sandbox.repository)),
            repository: sandbox.repository,
            start_from: sandbox.start_from,
            power: match standing.power {
                // Not looked at yet.
                SandboxPower::Unspecified => SandboxPower::Asleep,
                power => power,
            } as i32,
            step: step as i32,
            trouble: trouble as i32,
            said: words,
            waits_for_sandbox_id: waits_for,
        }
    }

    fn provider_status(
        self: &std::sync::Arc<Self>,
        id: uuid::Uuid,
        account: SharedSandboxProvider,
        sandboxes: &[SandboxStatus],
    ) -> SandboxProviderStatus {
        let facts = self.open_account(&account).map(|open| open.facts());
        // A key or a plan is refused for every sandbox there alike.
        let here = || {
            sandboxes
                .iter()
                .filter(|one| one.provider_id == id.as_bytes())
        };
        let worst = OF_ACCOUNT
            .iter()
            .find_map(|trouble| here().find(|one| one.trouble() == *trouble));
        let (trouble, said) = match worst {
            _ if self.is_offline(&account) => (SandboxTrouble::ServerOffline, String::new()),
            Some(one) => (one.trouble(), one.said.clone()),
            None => (SandboxTrouble::Unspecified, String::new()),
        };
        SandboxProviderStatus {
            provider_id: id.as_bytes().to_vec(),
            kind: account.kind,
            label: account.label,
            trouble: trouble as i32,
            said,
            default_size: facts.as_ref().map(|facts| wire_size(facts.default_size)),
            resizes: facts.as_ref().is_some_and(|facts| facts.resizes),
            sizes: facts
                .map(|facts| facts.sizes.into_iter().map(wire_size).collect())
                .unwrap_or_default(),
            server_host_id: account.server_host_id,
        }
    }

    /// Everything about sandboxes, as this device has it now.
    fn sandboxes_now(self: &std::sync::Arc<Self>) -> SubscribeSandboxesResponse {
        let now = self.clock_now();
        let (accounts, mut repositories, sign_ins, held) = self.shared().read(|list| {
            (
                connected(list).collect::<Vec<_>>(),
                repositories_now(list),
                sign_in_statuses(list, now),
                sandboxes(list).collect::<BTreeMap<_, _>>(),
            )
        });
        for repository in &mut repositories {
            let run = self.set_up_of(&repository.address).and_then(|it| it.run);
            if let Some(run) = run {
                let (step, needs) = self.set_up_now(&run);
                repository.set_up_step = step as i32;
                repository.set_up_needs_host_id = needs;
            }
        }
        // A trial has no chat and is gone in minutes, and the tasks that wait
        // for it say how it stands. Of one for a sign-in, the sign-in does.
        let unlisted: Vec<Vec<u8>> = held
            .iter()
            .filter(|(_, one)| one.part() == wire::SetUpPart::Trial || one.for_sign_in)
            .map(|(id, _)| id.as_bytes().to_vec())
            .collect();
        let mut sandboxes: Vec<SandboxStatus> = held
            .into_iter()
            .map(|(id, sandbox)| self.status_of(id, sandbox))
            .collect();
        let all = sandboxes.clone();
        for one in &mut sandboxes {
            let run = self.set_up_of(&one.repository).and_then(|it| it.run);
            let trial = run.and_then(|run| run.trial).map(|trial| trial.sandbox_id);
            let waits_for = |other: &&SandboxStatus| {
                !one.waits_for_sandbox_id.is_empty()
                    && (one.waits_for_sandbox_id == other.sandbox_id
                        || trial.as_ref() == Some(&other.sandbox_id))
            };
            let of = all.iter().filter(waits_for);
            let mut of = of.filter(|of| inherited(one.trouble(), of));
            if let Some(of) = of.find(|of| of.trouble() != SandboxTrouble::Unspecified) {
                let (trouble, said) = (of.trouble, of.said.clone());
                (one.trouble, one.said) = (trouble, said);
            }
        }
        let unknown = self.strange_machines().into_iter();
        // Their troubles are the account's all the same.
        let providers = accounts
            .into_iter()
            .map(|(id, account)| self.provider_status(id, account, &all))
            .collect();
        sandboxes.retain(|one| !unlisted.contains(&one.sandbox_id));
        SubscribeSandboxesResponse {
            providers,
            repositories,
            sign_ins,
            sandboxes,
            unknown_machines: unknown
                .flat_map(|(account, names)| {
                    names.into_iter().map(move |name| UnknownMachine {
                        provider_id: account.clone(),
                        name: name.0,
                    })
                })
                .collect(),
            ask_about_host_ids: self
                .devices_to_ask_about()
                .into_iter()
                .map(|host| host.as_bytes().to_vec())
                .collect(),
        }
    }

    /// Everything about sandboxes, now and whenever any of it changes.
    pub(crate) fn follow_sandboxes(&self) -> EventStream<SubscribeSandboxesResponse> {
        let following = Following {
            runtime: self.me(),
            hosts: self.subscribe_hosts(),
            shared: self.shared().changes(),
            moved: self.sandboxes.moved.subscribe(),
            strangers: self.sandboxes.strangers.subscribe(),
            last: None,
        };
        Box::pin(futures_util::stream::unfold(following, |mut it| async {
            Some((Ok(it.next().await?), it))
        }))
    }
}

struct Following {
    runtime: Runtime,
    hosts: watch::Receiver<Vec<wire::HostEntry>>,
    shared: watch::Receiver<u64>,
    moved: watch::Receiver<()>,
    strangers: watch::Receiver<Strangers>,
    last: Option<SubscribeSandboxesResponse>,
}

impl Following {
    /// What there is to say, once it is not what was said last; none once the
    /// profile stops.
    async fn next(&mut self) -> Option<SubscribeSandboxesResponse> {
        loop {
            let runtime = self.runtime.upgrade()?;
            self.hosts.mark_unchanged();
            self.shared.mark_unchanged();
            self.moved.mark_unchanged();
            self.strangers.mark_unchanged();
            let now = runtime.sandboxes_now();
            // A sign-in stops working by itself.
            let ends = now.sign_ins.iter().filter(|it| it.works);
            let ends = ends.filter_map(|it| it.ends_at_ms).min();
            if self.last.as_ref() != Some(&now) {
                self.last = Some(now.clone());
                return Some(now);
            }
            let clock = runtime.clock().clone();
            drop(runtime);
            tokio::select! {
                more = self.hosts.changed() => more.ok()?,
                more = self.shared.changed() => more.ok()?,
                more = self.moved.changed() => more.ok()?,
                more = self.strangers.changed() => more.ok()?,
                () = clock.sleep_until(ends.unwrap_or(i64::MAX)) => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A setup may fail for want of memory, and a bigger machine then helps.
    #[test]
    fn running_out_of_memory_is_said_before_a_setup_that_failed() {
        let mut said = wire::SandboxState {
            said: "npm: Killed".into(),
            out_of_memory: true,
            disk_nearly_full: true,
            ..wire::SandboxState::default()
        };
        let of = |said: &_| trouble(&Standing::default(), SandboxStep::Failed, said).0;
        assert_eq!(of(&said), SandboxTrouble::OutOfMemory);
        said.out_of_memory = false;
        assert_eq!(of(&said), SandboxTrouble::DiskNearlyFull);
        said.disk_nearly_full = false;
        assert_eq!(of(&said), SandboxTrouble::SetUpFailed);
    }
}
