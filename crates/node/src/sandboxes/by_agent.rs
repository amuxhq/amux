//! What an agent on this device asks of sandboxes: one for a subagent or an
//! agent of its person's, and no more awake than it may have.
//!
//! An agent names no provider's id and no repository's address, and picks for
//! the agent it starts, so what it asked is settled here into what a
//! person's client asks. It is refused here, in words it can act on, before
//! there is a machine to pay for.

use std::collections::BTreeSet;
use std::path::Path;

use link_layer::trust::{Role, Starter};
use sandbox_core::limit::{self, Is};
use store::AgentRow;
use wire::{ErrorCode, Phase, SandboxPower, StartFrom, StartTaskRequest, start_from};

use super::Unit;
use super::task::invalid;
use crate::create::{provider_kind, this_hosts_folder};
use crate::grpc::wire_error;
use crate::handle::Host as _;
use crate::runtime::ProfileRuntime;
use crate::shared::providers::connected;
use crate::workspaces::git;
use crate::{AgentId, HostId, delegation};

/// How long to wait for room before saying there is none. An agent often asks
/// for its next as the report of the last arrives, which may be before this
/// device hears that the last is done.
const SAYS_SO_WITHIN: std::time::Duration = std::time::Duration::from_secs(5);

fn cannot(said: impl Into<String>) -> wire::Error {
    wire_error(ErrorCode::FailedPrecondition, said)
}

impl ProfileRuntime {
    /// `asked` by an agent here, as a person's client would ask it.
    pub(super) async fn settled(
        &self,
        mut asked: StartTaskRequest,
    ) -> Result<StartTaskRequest, wire::Error> {
        let agent = asked.agent.get_or_insert_default();
        let settled = async {
            let kind = provider_kind(self, &agent.provider)?;
            delegation::name_acp_model(self, kind, agent).await?;
            let settings = delegation::in_sandbox(self, agent).await?;
            let home = self.roots().home.clone();
            let folder = this_hosts_folder(&agent.folder, home.as_deref())?;
            Ok::<_, crate::runtime::RegistryError>((settings, folder))
        };
        let (settings, folder) = settled.await.map_err(|error| error.to_wire())?;
        agent.settings = Some(settings);
        // Where it works there is the sandbox's to say.
        agent.folder = "~".to_owned();
        let from = asked.start_from.clone();
        asked.repository =
            os::task::aside(move || repository_of(Path::new(&folder), from.as_ref()))
                .await
                .map_err(|error| wire_error(ErrorCode::Internal, error.to_string()))??;
        if !asked.provider_name.is_empty() {
            asked.sandbox_provider_id = self.named_account(&asked.provider_name)?;
        }
        Ok(asked)
    }

    /// The connected account an agent calls `name`.
    fn named_account(&self, name: &str) -> Result<Vec<u8>, wire::Error> {
        let known = self.shared().read(|list| {
            let known =
                connected(list).map(|(id, account)| (id.as_bytes().to_vec(), account.label));
            known.collect::<Vec<_>>()
        });
        let called = |id: &[u8], label: &str| {
            [self.runs_on(id).as_str(), label]
                .iter()
                .any(|known| known.eq_ignore_ascii_case(name))
        };
        let found = known.iter().find(|(id, label)| called(id, label));
        let found = found.map(|(id, _)| id.clone());
        found.ok_or_else(|| self.not_connected(known.iter().map(|(id, _)| id.as_slice()), name))
    }

    fn not_connected<'a>(&self, known: impl Iterator<Item = &'a [u8]>, name: &str) -> wire::Error {
        let known: Vec<String> = known.map(|id| self.runs_on(id)).collect();
        match known.is_empty() {
            true => none_connected(),
            false => cannot(format!(
                "{name} is no sandbox provider the person connected; they have {}",
                known.join(", ")
            )),
        }
    }

    /// The agents on this device that share the most sandboxes `agent` may
    /// have awake: the head of its family, and everything below that.
    fn family(&self, rows: &[AgentRow], agent: AgentId) -> BTreeSet<[u8; 16]> {
        let own = self.host();
        let here = |of: &store::AgentKey| {
            let id = <[u8; 16]>::try_from(of.agent.as_slice()).ok()?;
            (of.host == own.as_bytes()).then_some(id)
        };
        let parents: Vec<([u8; 16], [u8; 16])> = rows
            .iter()
            .filter_map(|row| Some((here(&row.agent)?, here(row.parent.as_ref()?)?)))
            .collect();
        let mut head = agent.into_bytes();
        let mut climbed = BTreeSet::new();
        while climbed.insert(head)
            && let Some((_, parent)) = parents.iter().find(|(child, _)| *child == head)
        {
            head = *parent;
        }
        let mut family = BTreeSet::from([head]);
        let mut looked = vec![head];
        while let Some(parent) = looked.pop() {
            for (child, _) in parents.iter().filter(|(_, of)| *of == parent) {
                if family.insert(*child) {
                    looked.push(*child);
                }
            }
        }
        family
    }

    /// Makes room for one more sandbox awake for `agent` here and its
    /// family, beside those they have. One that finished its work a moment
    /// ago and has yet to fall asleep does so now. Refused in words for
    /// `agent` where too many stay at work.
    ///
    /// Whoever asks holds [`Sandboxes::one_at_a_time`] until the one it asks
    /// for counts too.
    ///
    /// [`Sandboxes::one_at_a_time`]: super::Sandboxes
    pub(super) async fn make_room(&self, agent: AgentId, wakes: bool) -> Result<(), wire::Error> {
        let mut moved = self.sandboxes.moved.subscribe();
        let until = tokio::time::Instant::now() + SAYS_SO_WITHIN;
        let mut stays = BTreeSet::new();
        let mut waited = false;
        loop {
            moved.borrow_and_update();
            let rows = self.read_store(|store| store.agents()).await;
            let rows = rows
                .map_err(|error| wire_error(ErrorCode::Internal, error.to_string()))?
                .map_err(|error| wire_error(ErrorCode::Internal, error.to_string()))?;
            let family = self.family(&rows, agent);
            let theirs = self.sandboxes.all().into_iter().filter(|unit| {
                self.started_here(unit.id)
                    .is_some_and(|agent| family.contains(agent.as_bytes()))
            });
            let each: Vec<(HostId, Is)> = theirs
                .map(|unit| {
                    let is = self.stands(&unit, &rows);
                    let stays = is == Is::Idle && stays.contains(&unit.id);
                    (unit.id, if stays { Is::AtWork } else { is })
                })
                .collect();
            if let Some(idle) = limit::room(&each) {
                let before = stays.len();
                for id in idle {
                    if self.sleep_now(id).await.is_err() {
                        stays.insert(id);
                    }
                }
                if stays.len() == before {
                    return Ok(());
                }
                // Each turn finds one more that will not sleep, or answers.
                continue;
            }
            if !waited {
                // Its chat may be the last to say that it is done, which does
                // not end the wait, so there is one more look after it.
                waited = tokio::time::timeout_at(until, moved.changed())
                    .await
                    .is_err();
                continue;
            }
            let up = each.iter().filter(|(_, is)| *is != Is::Asleep);
            return Err(self.too_many(up.map(|(id, _)| *id), wakes));
        }
    }

    fn too_many(&self, up: impl Iterator<Item = HostId>, wakes: bool) -> wire::Error {
        let names: Vec<String> = up
            .filter_map(|id| Some(self.shared_sandbox(id)?.said.chat?.name))
            .collect();
        let then = match wakes {
            true => "send this again",
            false => "start this one, or start it with workspace here or new_worktree now",
        };
        wire_error(
            ErrorCode::ResourceExhausted,
            format!(
                "you and your subagents have {} sandboxes at work, and {} may be awake at a time: \
                 {}. Wait until one of them reports, or stop one with stop_subagent, and then {then}",
                names.len(),
                limit::AWAKE,
                names.join(", "),
            ),
        )
    }

    /// The agent on this device the sandbox `id` was started for.
    pub(super) fn started_here(&self, id: HostId) -> Option<AgentId> {
        let Some(Role::Sandbox {
            started_for: Some(Starter { host, agent }),
        }) = self.driver().role(id)
        else {
            return None;
        };
        (host.0 == *self.host().as_bytes()).then(|| AgentId::from_bytes(agent))
    }

    /// Whether writing to the sandbox would start it.
    pub(super) fn sleeps(&self, unit: &Unit) -> bool {
        let told = self
            .shared_sandbox(unit.id)
            .is_some_and(|it| it.machine.told);
        let up = matches!(
            unit.standing().borrow().power,
            SandboxPower::Starting | SandboxPower::Awake
        );
        told && !up && *unit.wants.borrow() == 0
    }

    /// How the sandbox stands, for how many are awake.
    fn stands(&self, unit: &Unit, rows: &[AgentRow]) -> Is {
        let told = self
            .shared_sandbox(unit.id)
            .is_some_and(|it| it.machine.told);
        let standing = unit.standing().borrow().clone();
        if standing.hopeless() || standing.never_answered() {
            return Is::Asleep;
        }
        if !told || *unit.wants.borrow() > 0 {
            return Is::AtWork;
        }
        match standing.power {
            SandboxPower::Starting => Is::AtWork,
            SandboxPower::Awake => {
                let host = unit.id.as_bytes();
                let quiet = rows.iter().filter(|row| row.agent.host == host).all(|row| {
                    row.lifecycle == wire::Lifecycle::Exited as i32
                        || row.status.phase() == Phase::Idle && row.status.background_jobs == 0
                });
                match &*unit.said.lock().unwrap() {
                    Some(said) if said.resting => Is::Asleep,
                    Some(said) if !said.busy && quiet => Is::Idle,
                    _ => Is::AtWork,
                }
            }
            _ => Is::Asleep,
        }
    }
}

pub(super) fn none_connected() -> wire::Error {
    cannot(
        "no sandbox provider is connected: the person connects one in amux, by choosing a new \
         sandbox for a new agent",
    )
}

/// The address of the repository `folder` is in, for a clone that starts
/// from `from`; empty for a folder in none. Refused where the clone would not
/// have what was asked for.
fn repository_of(folder: &Path, from: Option<&StartFrom>) -> Result<String, wire::Error> {
    let shown = folder.display();
    let Some(checkout) = git_facts::checkout(folder) else {
        return match from {
            None => Ok(String::new()),
            Some(_) => Err(invalid(format!(
                "{shown} is in no Git repository, so there is no branch or pull request to start \
                 from"
            ))),
        };
    };
    let Some(address) = checkout.remote else {
        return Err(cannot(format!(
            "the repository at {shown} has no origin, and a sandbox can only clone one: push it \
             somewhere first, or start this with workspace here or new_worktree"
        )));
    };
    if let Some(start_from::At::Branch(branch)) = from.and_then(|from| from.at.as_ref()) {
        is_pushed(folder, branch)?;
    }
    Ok(address)
}

/// Refuses a branch whose commits here the sandbox would not have.
fn is_pushed(folder: &Path, branch: &str) -> Result<(), wire::Error> {
    let local = format!("refs/heads/{branch}");
    if let Ok(ahead) = git(
        folder,
        &["rev-list", "--count", &local, "--not", "--remotes"],
    ) && ahead != "0"
    {
        let commits = match ahead.as_str() {
            "1" => "1 commit".to_owned(),
            ahead => format!("{ahead} commits"),
        };
        return Err(cannot(format!(
            "{branch} has {commits} here that no remote has, and a sandbox has only what is \
             pushed: push {branch} first, or leave branch out to start from the default branch"
        )));
    }
    let tracked = format!("refs/remotes/origin/{branch}");
    if git(folder, &["rev-parse", "--verify", "--quiet", &tracked]).is_ok() {
        return Ok(());
    }
    // Where the remote does not answer here, it may there.
    match git(folder, &["ls-remote", "--heads", "origin", &local]) {
        Ok(found) if found.is_empty() => Err(cannot(format!(
            "the repository's remote has no branch {branch}: push it first, or leave branch out \
             to start from the default branch"
        ))),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sandbox clones what is pushed, so a branch is refused while it has
    /// more here than there, and taken once it has not.
    #[test]
    fn a_branch_is_taken_only_as_pushed() {
        let home = tempfile::tempdir().unwrap();
        let (origin, shop) = (home.path().join("origin.git"), home.path().join("shop"));
        std::fs::create_dir_all(&shop).unwrap();
        let bare = origin.display().to_string();
        git(home.path(), &["init", "--quiet", "--bare", &bare]).unwrap();
        let commit = |message: &str| {
            let who = ["-c", "user.name=Ada", "-c", "user.email=ada@example.com"];
            let made = ["commit", "--quiet", "--allow-empty", "-m", message];
            git(&shop, &[&who[..], &made[..]].concat()).unwrap();
        };
        git(&shop, &["init", "--quiet", "--initial-branch=main"]).unwrap();
        commit("A shop");
        let of = |branch: Option<&str>| {
            let from = branch.map(|branch| StartFrom {
                at: Some(start_from::At::Branch(branch.to_owned())),
            });
            repository_of(&shop, from.as_ref()).map_err(|error| error.message)
        };
        assert!(of(None).unwrap_err().contains("has no origin"));
        git(&shop, &["remote", "add", "origin", &bare]).unwrap();
        assert!(of(None).is_ok());

        git(&shop, &["switch", "--quiet", "--create", "fix-cart"]).unwrap();
        commit("Fix the cart");
        let refused = of(Some("fix-cart")).unwrap_err();
        assert!(
            refused.starts_with("fix-cart has 2 commits here"),
            "{refused}"
        );
        git(&shop, &["push", "--quiet", "origin", "fix-cart"]).unwrap();
        assert!(of(Some("fix-cart")).is_ok());
        assert!(of(Some("sale")).unwrap_err().contains("no branch sale"));
        assert_eq!(repository_of(home.path(), None), Ok(String::new()));
    }
}
