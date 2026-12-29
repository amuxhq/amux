//! Everything a client is told about sandboxes, whole on every change.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::Ordering;

use sandbox_core::device::Held;
use sandbox_core::provider::Size;
use shared_values::List;
use tokio::sync::watch;
use wire::sandboxes_on_host::Standing as ComputerStanding;
use wire::{
    RepositoryAtProvider, SandboxPower, SandboxProviderKind, SandboxProviderStatus,
    SandboxRepositoryStatus, SandboxSize, SandboxStatus, SandboxStep, SandboxTrouble,
    SetUpProposal, SetUpReady, SharedSandbox, SharedSandboxProvider, SubscribeSandboxesResponse,
    UnknownMachine,
};

use super::chores::Strangers;
use super::setup::{not_set_up, sets_up_first};
use super::{Runtime, Standing};
use crate::HostId;
use crate::grpc::EventStream;
use crate::runtime::ProfileRuntime;
use crate::shared::files::{files_of, personal};
use crate::shared::providers::connected;
use crate::shared::sandboxes::{
    Sandbox, answered, has_no, is_older, passing, proposal, ready_since, repositories, said_no,
    sandboxes, script, set_ups_of, size_of,
};
use crate::shared::sign_ins::sign_in_statuses;

/// What is wrong with an account, and not with one machine there, worst
/// first. That it refused one at its size says nothing of the next.
const OF_ACCOUNT: [SandboxTrouble; 7] = [
    SandboxTrouble::SignIn,
    SandboxTrouble::Plan,
    SandboxTrouble::NeedsPro,
    SandboxTrouble::DeviceOffline,
    SandboxTrouble::DeviceGettingReady,
    SandboxTrouble::StartsUsed,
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
            let said = standing.quoted.then(|| standing.said.clone());
            (standing.trouble, said.unwrap_or_default())
        }
        () if standing.ran_out => own(SandboxTrouble::EndedForMemory),
        // Before a setup that failed, as it may have for want of these.
        () if said.out_of_memory => own(SandboxTrouble::OutOfMemory),
        () if said.disk_nearly_full => own(SandboxTrouble::DiskNearlyFull),
        () if step == SandboxStep::Failed => (SandboxTrouble::SetUpFailed, said.said.clone()),
        () => own(SandboxTrouble::Unspecified),
    }
}

/// How each repository's new sandboxes start.
fn repositories_now(list: &List) -> Vec<SandboxRepositoryStatus> {
    let status = |address: &str| {
        let at = set_ups_of(list, address).map(|(at, known)| {
            let (copy, run) = (known.copy, known.run.unwrap_or_default());
            RepositoryAtProvider {
                sandbox_provider_id: at.sandbox_provider_id,
                standing: run.standing,
                copy_made_at_ms: copy.as_ref().map(|copy| copy.made_at_ms),
                copy_disk_bytes: copy.and_then(|copy| copy.disk_bytes),
                said: run.said,
            }
        });
        let (not_set_up, chat) = not_set_up(list, address).unzip();
        SandboxRepositoryStatus {
            address: address.to_owned(),
            size: size_of(list, address),
            set_up: script(list, address),
            at: at.collect(),
            files: files_of(list, address),
            not_set_up: not_set_up.unwrap_or_default(),
            not_set_up_chat: chat,
            sets_up_first: sets_up_first(list, address),
            refused_script: has_no(list, address),
        }
    };
    repositories(list).into_iter().map(status).collect()
}

impl ProfileRuntime {
    /// Whether the account is a computer of the person's that cannot be
    /// reached now.
    pub(super) fn is_offline(&self, account: &SharedSandboxProvider) -> bool {
        account.kind() == SandboxProviderKind::Device
            && HostId::from_slice(&account.server_host_id)
                .is_ok_and(|computer| computer != self.host() && !self.is_linked(computer))
    }

    /// Whether the account is a computer of the person's that can start no
    /// sandbox yet, by its own word.
    fn is_getting_ready(&self, account: &SharedSandboxProvider) -> bool {
        let says = || {
            let computer = HostId::from_slice(&account.server_host_id).ok()?;
            self.host_entry_of(computer)?.sandboxes?.standing
        };
        account.kind() == SandboxProviderKind::Device
            && matches!(says(), Some(ComputerStanding::Held(held)) if held.getting_ready)
    }

    /// What keeps the computer a sandbox is on from being asked for anything.
    pub(super) fn computer_held(&self, sandbox: &SharedSandbox) -> Option<Held> {
        let account = self.shared().read(|list| {
            let account =
                connected(list).find(|(id, _)| id.as_bytes() == &*sandbox.sandbox_provider_id);
            account.map(|(_, account)| account)
        })?;
        self.is_held(&account)
    }

    fn is_held(&self, account: &SharedSandboxProvider) -> Option<Held> {
        match () {
            () if self.is_offline(account) => Some(Held::Offline),
            () if self.is_getting_ready(account) => Some(Held::GettingReady),
            () => None,
        }
    }

    fn status_of(&self, id: HostId, whole: Sandbox) -> SandboxStatus {
        let sandbox = whole.started;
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
            (SandboxTrouble::OutOfMemory | SandboxTrouble::EndedForMemory, _) if resizing => {
                Default::default()
            }
            other => other,
        };
        let (is_older, proposed, answered, ready, saved) = self.shared().read(|list| {
            (
                is_older(list, id),
                proposal(list, id).and_then(|held| held.proposal),
                answered(list, id),
                ready_since(list, id),
                script(list, &sandbox.repository),
            )
        });
        let chat = whole.said.chat.map(|chat| chat.agent_id);
        let by = proposed.as_ref().map(|it| it.agent_id.clone()).or(chat);
        let ready = ready.map(|at_ms| SetUpReady {
            agent_id: by.unwrap_or_default(),
            at_ms,
        });
        // Its agent may propose again before the sandbox has heard an answer.
        let is_new = |it: &SetUpProposal| {
            it.script.as_ref().is_some_and(|script| {
                saved.as_ref().and_then(|saved| saved.script.as_ref()) != Some(script)
                    && !self
                        .shared()
                        .read(|list| said_no(list, &sandbox.repository, script))
            })
        };
        let open = proposed.filter(|it| !is_older && it.number > answered && is_new(it));
        let size = whole.machine.machine.and_then(|machine| machine.size);
        SandboxStatus {
            sandbox_id: id.as_bytes().to_vec(),
            sandbox_provider_id: sandbox.sandbox_provider_id,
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
            proposal_replaces: open
                .as_ref()
                .and_then(|_| saved.and_then(|saved| saved.script)),
            proposal: open,
            outside_author: sandbox.outside_author,
            set_up_ready: ready,
            starts_from_ms: standing.starts_from,
            plan: standing.plan.map(|plan| wire::SandboxPlan {
                dollars: plan.dollars,
            }),
            starting_since_ms: standing.starting_since,
            ..SandboxStatus::default()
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
                .filter(|one| one.sandbox_provider_id == id.as_bytes())
        };
        let worst = OF_ACCOUNT
            .iter()
            .find_map(|trouble| here().find(|one| one.trouble() == *trouble));
        let (trouble, said, starts_from_ms) = match (self.is_held(&account), worst) {
            (Some(Held::Offline), _) => (SandboxTrouble::DeviceOffline, String::new(), None),
            (Some(Held::GettingReady), _) => {
                (SandboxTrouble::DeviceGettingReady, String::new(), None)
            }
            (None, Some(one)) => (one.trouble(), one.said.clone(), one.starts_from_ms),
            (None, None) => Default::default(),
        };
        SandboxProviderStatus {
            sandbox_provider_id: id.as_bytes().to_vec(),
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
            starts_from_ms,
            ..SandboxProviderStatus::default()
        }
    }

    /// Everything about sandboxes, as this device has it now.
    fn sandboxes_now(self: &std::sync::Arc<Self>) -> SubscribeSandboxesResponse {
        let now = self.clock_now();
        let (accounts, mut repositories, sign_ins, held, personal) = self.shared().read(|list| {
            (
                connected(list).collect::<Vec<_>>(),
                repositories_now(list),
                sign_in_statuses(list, now),
                sandboxes(list).collect::<BTreeMap<_, _>>(),
                personal(list),
            )
        });
        // Of one for a sign-in, the sign-in says how it stands.
        let passing = self.shared().read(passing);
        for repository in &mut repositories {
            let of = held
                .iter()
                .filter(|(_, one)| one.started.repository == repository.address);
            let said = of.filter_map(|(id, _)| {
                let unit = self.sandboxes.get(*id)?;
                let said = unit.said.lock().unwrap();
                Some(said.as_ref()?.files_in_git.clone())
            });
            let in_git: BTreeSet<String> = said.flatten().collect();
            for file in &mut repository.files {
                file.in_git = in_git.contains(&file.path);
            }
        }
        let all: Vec<SandboxStatus> = held
            .into_iter()
            .map(|(id, sandbox)| self.status_of(id, sandbox))
            .collect();
        let mut sandboxes = all.clone();
        let unknown = self.strange_machines().into_iter();
        // Their troubles are the account's all the same.
        let providers = accounts
            .into_iter()
            .map(|(id, account)| self.provider_status(id, account, &all))
            .collect();
        sandboxes.retain(|one| !passing.iter().any(|id| id.as_bytes()[..] == one.sandbox_id));
        SubscribeSandboxesResponse {
            personal: Some(personal),
            providers,
            repositories,
            sign_ins,
            sandboxes,
            unknown_machines: unknown
                .flat_map(|(account, names)| {
                    names.into_iter().map(move |name| UnknownMachine {
                        sandbox_provider_id: account.clone(),
                        name: name.0,
                        ..UnknownMachine::default()
                    })
                })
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
