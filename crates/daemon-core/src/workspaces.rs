//! Workspaces: every own agent is a member of the workspace its folder is in,
//! and the lifecycle of those workspaces is [`workspace_core`]'s, composed
//! here.
//!
//! This module feeds the workspace core what happens to the registry's
//! agents (one created in a new workspace or an existing one, about to
//! launch, no longer awake, deleted), turns its outputs into the driver's
//! jobs, and hands back "this member may launch" to the registry, which
//! waits for it before it spawns a process. Whether a workspace is still
//! being made is kept on the host's own store row (never on the wire) so a
//! daemon restart ends an interrupted create cleanly.
//!
//! As the daemon starts nothing of the workspace core carries over: once
//! the start's sweep is done, each own agent's folder is resolved to its
//! workspace again (one job per distinct folder, those with a running
//! process first), each agent added as it is resolved, and then the
//! workspaces this host made on disk are swept, each without a member
//! removed. A launch asked for before its agent is resolved waits for the
//! resolution.
//!
//! A worktree this host made goes an hour after the last of its agents was
//! settled, unless something in it is unsaved. What makes it again is
//! written to the store before it goes, and it is made again before the
//! next of its agents launches.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::{Deserialize, Serialize};
use store::{TidiedWorktree, WorktreeOffer};
use workspace_core::{Input as Core, MemberId, Output as Wants, Workspaces};
pub use workspace_core::{Key, Kind, Plan, Removal, StartFrom};

use crate::families::Refusal;
use crate::ids::{AgentId, CallId, JobId, TimerId};
use crate::io::{Job, Output};
use crate::payload::{CallError, JobResult, Response, Status};
use crate::{Daemon, codec};

/// A folder's workspace, as the driver resolved it from what is on disk.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Resolved {
    pub workspace: Key,
    /// The workspace says on disk that this host made it.
    pub made_here: bool,
}

/// A new workspace as the driver planned it, without touching the network.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Planned {
    /// The workspace it will be: its kind, and its root as the agent's
    /// folder.
    pub workspace: Key,
    pub plan: Plan,
    /// The branch the new one starts from, as the agent's git facts measure
    /// it; none for the repository's default branch.
    pub base_branch: Option<String>,
}

/// Why a new workspace could not be planned.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum PlanRefusal {
    /// Its name, folder or branch is taken: the next free name is tried.
    Taken(String),
    /// It cannot be made, as the driver says it to the caller.
    Refused(#[serde(with = "codec::message")] wire::Error),
}

/// What the driver does for the workspaces, each answered as
/// [`JobResult::Workspace`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorkspaceJob {
    /// Plan a new workspace of the repository `folder` is in, named `name`,
    /// its branch starting at `from`.
    Plan {
        folder: String,
        name: String,
        from: StartFrom,
    },
    /// Say what would make the workspace again, or that it must stay for
    /// what is in it.
    Inspect { workspace: Key },
    /// Remove the workspace unless something in it is unsaved or in use,
    /// leaving it this host's if it stays.
    Tidy { workspace: Key },
    /// Make the workspace again as it was.
    Remake {
        workspace: Key,
        tidied: TidiedWorktree,
    },
    /// Resolve `folder` to its workspace. `interrupted`: its worktree was
    /// being removed or made again when the daemon before ended, so what is
    /// there counts only if it is whole.
    Resolve { folder: String, interrupted: bool },
    /// List the workspaces this host made, as they say on disk.
    Owned,
    /// Make the workspace by its plan.
    Make { workspace: Key, plan: Plan },
    /// Take amux's claim on the workspace: registered before the driver
    /// performs anything the core asked for after it, and answered once
    /// held.
    TakeClaim { workspace: Key },
    /// Release amux's claim, at once; not answered.
    ReleaseClaim { workspace: Key },
    /// Run its start hook.
    Start { workspace: Key },
    /// Stop it once nothing else holds it.
    StopWhenUnheld { workspace: Key },
    /// Remove it, keeping it and clearing its owner when anyone holds it or
    /// it has changes and `discard` is false.
    Delete { workspace: Key, discard: bool },
}

/// What a [`WorkspaceJob`] came to.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum WorkspaceDone {
    Planned(Result<Planned, PlanRefusal>),
    Resolved {
        folder: String,
        resolved: Resolved,
        /// The folder is there, and not as part of a worktree that was
        /// interrupted.
        exists: bool,
    },
    Inspected {
        workspace: Key,
        tidied: Option<TidiedWorktree>,
    },
    Tidied {
        workspace: Key,
        removed: bool,
        /// Part of it would not go, and is still there.
        rest: bool,
    },
    Owned(Vec<Key>),
    Made {
        workspace: Key,
        result: Result<(), String>,
    },
    Claimed {
        workspace: Key,
        result: Result<(), String>,
    },
    Started {
        workspace: Key,
        result: Result<(), String>,
    },
    Stopped {
        workspace: Key,
        result: Result<(), String>,
    },
    Deleted {
        workspace: Key,
        removal: Removal,
    },
}

/// How long after the last of its agents was settled a worktree goes, and
/// how long until one that was kept is looked at again.
pub const TIDY_AFTER_MS: u64 = 60 * 60 * 1000;

/// The workspaces' state in the daemon core.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WorkspaceState {
    core: Workspaces,
    /// Where the start's resolution of every own agent's folder is.
    start: Start,
    /// Launches asked for before their agent was resolved.
    deferred: BTreeSet<AgentId>,
    /// The calls of the offer to clear older worktrees that came before the
    /// start knew which worktrees there are: to list them, or the person's
    /// answer.
    offer_calls: Vec<(CallId, Option<bool>)>,
    /// The jobs outstanding, so a checker can renumber them.
    jobs: BTreeSet<JobId>,
}

/// The start's resolution of every own agent's folder.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
enum Start {
    /// The start's sweep is not done yet.
    #[default]
    Before,
    /// Each folder's resolve job outstanding, with the agents in it, and
    /// the owned workspaces once listed.
    Resolving {
        folders: BTreeMap<String, Vec<AgentId>>,
        owned: Option<Vec<Key>>,
    },
    /// Every own agent is a member, and the sweep of what this host made is
    /// done.
    Done,
}

impl WorkspaceState {
    /// The jobs the workspaces wait on.
    pub(crate) fn jobs(&self, out: &mut Vec<JobId>) {
        out.extend(self.jobs.iter().copied());
    }

    /// The state with the jobs it waits on under canonical ids.
    pub(crate) fn canonical(&self, ids: &crate::fingerprint::Ids) -> WorkspaceState {
        WorkspaceState {
            jobs: self.jobs.iter().map(|job| ids.jobs.get(*job)).collect(),
            ..self.clone()
        }
    }

    /// The workspace core, for reading.
    pub fn core(&self) -> &Workspaces {
        &self.core
    }
}

fn member(agent: AgentId) -> MemberId {
    MemberId(agent.0)
}

/// Whether an agent about to launch may.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Verdict {
    /// At once.
    Now,
    /// Once its workspace is made or claimed:
    /// [`Daemon::workspace_launched`] or [`Daemon::workspace_not_made`]
    /// follows.
    Later,
    /// Never: its workspace could not be made, or is gone, as `detail`
    /// says.
    Never(String),
}

impl Daemon {
    /// The workspaces state, for reading.
    pub fn workspaces(&self) -> &WorkspaceState {
        &self.workspaces
    }

    fn workspace_job(&mut self, job: WorkspaceJob, out: &mut Vec<Output>) -> JobId {
        let id = self.pending.mint();
        // A release is not answered: nothing waits on it.
        if !matches!(job, WorkspaceJob::ReleaseClaim { .. }) {
            self.workspaces.jobs.insert(id);
        }
        out.push(Output::Job {
            id,
            op: Job::Workspace(job),
        });
        id
    }

    /// Asks the driver to plan the new workspace a create names, for the
    /// registry's lane, which waits on the job.
    pub(crate) fn plan_workspace(
        &mut self,
        folder: &str,
        name: &str,
        from: StartFrom,
        out: &mut Vec<Output>,
    ) -> JobId {
        let job = WorkspaceJob::Plan {
            folder: folder.to_owned(),
            name: name.to_owned(),
            from,
        };
        let id = self.workspace_job(job, out);
        // The registry's lane answers to it, not this module.
        self.workspaces.jobs.remove(&id);
        id
    }

    /// Steps the workspace core with one input and carries out what it
    /// wants. What it says of `launching` is returned rather than handed to
    /// the registry: the registry is about to spawn that agent itself.
    fn feed(&mut self, input: Core, launching: Option<AgentId>, out: &mut Vec<Output>) -> Verdict {
        let mut wants = Vec::new();
        self.workspaces.core.step(input, &mut wants);
        let mut verdict = Verdict::Later;
        for want in wants {
            match want {
                Wants::Launch { member } if Some(AgentId(member.0)) == launching => {
                    verdict = Verdict::Now;
                }
                Wants::NotMade { member, detail } if Some(AgentId(member.0)) == launching => {
                    verdict = Verdict::Never(detail);
                }
                want => self.perform(want, out),
            }
        }
        if let Err(broken) = self.workspaces.core.check_invariants() {
            self.touched.workspace_broken = Some(broken);
        }
        verdict
    }

    fn perform(&mut self, want: Wants, out: &mut Vec<Output>) {
        match want {
            Wants::Make { workspace, plan } => {
                self.workspace_job(WorkspaceJob::Make { workspace, plan }, out);
            }
            Wants::TakeClaim { workspace } => {
                self.workspace_job(WorkspaceJob::TakeClaim { workspace }, out);
            }
            Wants::ReleaseClaim { workspace } => {
                self.workspace_job(WorkspaceJob::ReleaseClaim { workspace }, out);
            }
            Wants::Start { workspace } => {
                self.workspace_job(WorkspaceJob::Start { workspace }, out);
            }
            Wants::StopWhenUnheld { workspace } => {
                self.workspace_job(WorkspaceJob::StopWhenUnheld { workspace }, out);
            }
            Wants::Delete { workspace, discard } => {
                self.workspace_job(WorkspaceJob::Delete { workspace, discard }, out);
            }
            // What makes it again is asked for first, and kept before the
            // workspace goes, so a crash between never leaves its agents
            // without either.
            Wants::Tidy { workspace } => {
                self.workspace_job(WorkspaceJob::Inspect { workspace }, out);
            }
            Wants::Remake { workspace } => match self.tidied(&workspace.id) {
                Some(tidied) => {
                    self.note_tidied(&tidied, true);
                    self.workspace_job(WorkspaceJob::Remake { workspace, tidied }, out);
                }
                None => {
                    let result = Err("its worktree is gone".to_owned());
                    self.feed(Core::Made { workspace, result }, None, out);
                }
            },
            Wants::Forget { workspace } => self.forget_tidied(&workspace.id),
            Wants::Launch { member } => self.workspace_launched(AgentId(member.0), out),
            Wants::NotMade { member, detail } => {
                self.workspace_not_made(AgentId(member.0), detail, out)
            }
            Wants::Publish { view } => {
                for member in self.workspaces.core.members(&view.workspace) {
                    self.sync_creating(AgentId(member.0), view.creating);
                }
            }
        }
    }

    /// Records locally whether the member's workspace is still being made,
    /// so a restarted daemon ends an interrupted create cleanly.
    fn sync_creating(&mut self, agent: AgentId, creating: bool) {
        let key = self.own_key(agent);
        if let Err(error) = self.store.set_creating(&key, creating) {
            tracing::warn!(%error, "writing an agent's creating state failed");
        }
    }

    // --- what the registry tells it ------------------------------------------

    /// A new agent's row is written in a workspace its create is to make by
    /// `planned`; it launches once the workspace is made.
    pub(crate) fn member_created(
        &mut self,
        agent: AgentId,
        planned: &Planned,
        out: &mut Vec<Output>,
    ) {
        self.feed(
            Core::Create {
                member: member(agent),
                workspace: planned.workspace.clone(),
                plan: planned.plan.clone(),
            },
            None,
            out,
        );
        self.sync_creating(agent, true);
        self.feed(
            Core::Launching {
                member: member(agent),
            },
            None,
            out,
        );
    }

    /// A new agent's row is written in an existing workspace, as the shell
    /// resolved its folder.
    pub(crate) fn member_added(
        &mut self,
        agent: AgentId,
        resolved: &Resolved,
        out: &mut Vec<Output>,
    ) {
        self.feed(
            Core::Added {
                member: member(agent),
                workspace: resolved.workspace.clone(),
                made_here: resolved.made_here,
                away: false,
                running: false,
            },
            None,
            out,
        );
    }

    /// The registry is about to launch the agent's process.
    pub(crate) fn may_launch(&mut self, agent: AgentId, out: &mut Vec<Output>) -> Verdict {
        if self.workspaces.core.workspace_of(member(agent)).is_none() {
            if self.workspaces.start != Start::Done {
                self.workspaces.deferred.insert(agent);
                return Verdict::Later;
            }
            // Every own agent is a member once the start is done; one that
            // is not launches at once.
            tracing::warn!(agent = %crate::hex(&agent.0), "launching an agent in no workspace");
            return Verdict::Now;
        }
        self.feed(
            Core::Launching {
                member: member(agent),
            },
            Some(agent),
            out,
        )
    }

    /// The agent's process is gone, or a launch it waited for was given up.
    pub(crate) fn member_slept(&mut self, agent: AgentId, out: &mut Vec<Output>) {
        self.workspaces.deferred.remove(&agent);
        self.feed(
            Core::Slept {
                member: member(agent),
            },
            None,
            out,
        );
    }

    /// The agent's row was deleted: by a delete, which may agree to discard
    /// its workspace's changes, or by its parent's or retention's, which
    /// never do.
    pub(crate) fn member_removed(&mut self, agent: AgentId, discard: bool, out: &mut Vec<Output>) {
        self.workspaces.deferred.remove(&agent);
        let descendants = if discard {
            self.descendants_in_workspace(agent)
        } else {
            Vec::new()
        };
        self.feed(
            Core::Removed {
                member: member(agent),
                discard,
                descendants,
            },
            None,
            out,
        );
    }

    /// The other members of the agent's workspace that descend from it, by
    /// their rows' parents: the family rule deletes them after it, so its
    /// consent to discard covers their changes. A row that can't be read
    /// counts as no descendant, so the consent stays narrow.
    fn descendants_in_workspace(&self, agent: AgentId) -> Vec<MemberId> {
        let core = &self.workspaces.core;
        let Some(workspace) = core.workspace_of(member(agent)) else {
            return Vec::new();
        };
        let ancestor = self.own_key(agent);
        core.members(workspace)
            .into_iter()
            .filter(|other| *other != member(agent))
            .filter(|other| self.descends(AgentId(other.0), &ancestor))
            .collect()
    }

    fn descends(&self, agent: AgentId, ancestor: &store::AgentKey) -> bool {
        let mut at = self.own_key(agent);
        let mut seen = BTreeSet::new();
        while seen.insert(at.clone()) {
            let Ok(Some(row)) = self.store.agent(&at) else {
                return false;
            };
            match row.parent {
                Some(parent) if &parent == ancestor => return true,
                Some(parent) => at = parent,
                None => return false,
            }
        }
        false
    }

    /// A launch read the workspace's environment, or it would not load.
    pub(crate) fn workspace_environment(
        &mut self,
        agent: AgentId,
        result: Result<(), String>,
        out: &mut Vec<Output>,
    ) {
        let Some(workspace) = self.workspaces.core.workspace_of(member(agent)).cloned() else {
            return;
        };
        self.feed(Core::Environment { workspace, result }, None, out);
    }

    /// The workspace the agent is in, while the core holds it.
    pub(crate) fn workspace_of(&self, agent: AgentId) -> Option<Key> {
        self.workspaces.core.workspace_of(member(agent)).cloned()
    }

    /// Whether the agent's row says its workspace is still being made: what
    /// a restarted daemon finds of a create it was making.
    pub(crate) fn row_was_creating(&self, row: &store::AgentRow) -> bool {
        self.store.is_creating(&row.agent).unwrap_or(false)
    }

    // --- the start ---------------------------------------------------------------

    /// The start's sweep has reported every agent: each own agent's folder
    /// is resolved, those with a running process first, and the workspaces
    /// this host made are listed.
    pub(crate) fn resolve_members(&mut self, out: &mut Vec<Output>) {
        if self.workspaces.start != Start::Before {
            return;
        }
        let own = self.store.own_host().to_vec();
        let rows = match self.store.agents() {
            Ok(rows) => rows,
            Err(error) => {
                tracing::warn!(%error, "reading the agents to resolve their workspaces failed");
                Vec::new()
            }
        };
        let mut folders: BTreeMap<String, Vec<AgentId>> = BTreeMap::new();
        // A provider subagent runs in its parent's process and folder: it
        // is never a member, as it never is when it starts.
        for row in rows
            .into_iter()
            .filter(|row| row.agent.host == own && row.native.is_none())
        {
            let Some(agent) = AgentId::from_slice(&row.agent.agent) else {
                continue;
            };
            // Created since the daemon started: it joined as it was made.
            if self.workspaces.core.workspace_of(member(agent)).is_some() {
                continue;
            }
            folders.entry(row.folder).or_default().push(agent);
        }
        let running: BTreeSet<AgentId> = self.families.processes().collect();
        let (mut awake, mut asleep): (Vec<_>, Vec<_>) = folders
            .keys()
            .cloned()
            .partition(|folder| folders[folder].iter().any(|agent| running.contains(agent)));
        awake.append(&mut asleep);
        for folder in awake {
            let interrupted = self
                .tidied(&folder)
                .is_some_and(|tidied| tidied.interrupted);
            let resolve = WorkspaceJob::Resolve {
                folder,
                interrupted,
            };
            self.workspace_job(resolve, out);
        }
        self.workspace_job(WorkspaceJob::Owned, out);
        self.workspaces.start = Start::Resolving {
            folders,
            owned: None,
        };
    }

    /// Each agent in a folder just resolved joins its workspace, running if
    /// its process still is.
    fn folder_resolved(
        &mut self,
        folder: String,
        resolved: Resolved,
        exists: bool,
        out: &mut Vec<Output>,
    ) {
        let Start::Resolving { folders, .. } = &mut self.workspaces.start else {
            return;
        };
        let Some(agents) = folders.remove(&folder) else {
            return;
        };
        // A folder that is gone may be in a worktree tidied away. One that
        // is there was never removed, or was put back by hand.
        let tidied = self.tidied(&folder);
        let (resolved, away) = match tidied {
            Some(tidied) if !exists => (tidied_workspace(&tidied), true),
            Some(tidied) => {
                self.forget_tidied(&tidied.path);
                (resolved, false)
            }
            None => (resolved, false),
        };
        for agent in agents {
            // Deleted while its folder was resolved.
            if !matches!(self.store.agent(&self.own_key(agent)), Ok(Some(_))) {
                continue;
            }
            let running = self.families.processes().any(|known| known == agent)
                && !self.families.ended(agent);
            self.feed(
                Core::Added {
                    member: member(agent),
                    workspace: resolved.workspace.clone(),
                    made_here: resolved.made_here,
                    away,
                    running,
                },
                None,
                out,
            );
            self.sync_creating(agent, false);
        }
        self.start_done(out);
    }

    /// Once every folder is resolved and the owned workspaces are listed,
    /// those without a member are removed, and the launches that waited
    /// are asked for.
    fn start_done(&mut self, out: &mut Vec<Output>) {
        let Start::Resolving {
            folders,
            owned: Some(owned),
        } = &self.workspaces.start
        else {
            return;
        };
        if !folders.is_empty() {
            return;
        }
        let owned = owned.clone();
        self.workspaces.start = Start::Done;
        self.feed(Core::Swept { owned }, None, out);
        self.forget_unclaimed();
        self.start_tidying(out);
        for (call, answer) in std::mem::take(&mut self.workspaces.offer_calls) {
            self.worktree_offer_call(call, answer, out);
        }
        for agent in std::mem::take(&mut self.workspaces.deferred) {
            if self.workspaces.core.workspace_of(member(agent)).is_none() {
                // Not resolved at the start: nothing holds it back.
                self.workspace_launched(agent, out);
                continue;
            }
            self.feed(
                Core::Launching {
                    member: member(agent),
                },
                None,
                out,
            );
        }
    }

    // --- tidying away what is settled -------------------------------------

    /// Tidying begins with this start. The worktrees settled before the
    /// first such start are left for the person to say, once.
    fn start_tidying(&mut self, out: &mut Vec<Output>) {
        match self.store.worktree_offer() {
            Ok(None) => {
                let offer = WorktreeOffer {
                    settled_before_ms: self.timers.now_ms as i64,
                    answered: false,
                };
                if let Err(error) = self.store.put_worktree_offer(offer) {
                    tracing::warn!(%error, "noting when tidying began failed");
                }
            }
            Ok(Some(_)) => self.tidy_due(out),
            Err(error) => tracing::warn!(%error, "reading when tidying began failed"),
        }
    }

    /// An agent's row is settled: its worktree may go an hour from then. A
    /// timer already set comes no later than this one would, and looks at
    /// every worktree when it rings.
    pub(crate) fn arm_tidy(&mut self, row: &store::AgentRow, out: &mut Vec<Output>) {
        let made_here = AgentId::from_slice(&row.agent.agent)
            .and_then(|agent| self.workspaces.core.view_of(member(agent)))
            .is_some_and(|view| view.made_here && view.workspace.kind.tidies());
        if made_here && !self.timers.armed.contains(&TimerId::Tidy) {
            self.arm(TimerId::Tidy, row.filed_at_ms as u64 + TIDY_AFTER_MS, out);
        }
    }

    /// Asks for every worktree whose hour is up to be tidied away, and sets
    /// the timer for the next. One that is kept is looked at again an hour
    /// from now, since what kept it may have been saved or closed.
    pub(crate) fn tidy_due(&mut self, out: &mut Vec<Output>) {
        self.timers.armed.remove(&TimerId::Tidy);
        let now = self.timers.now_ms;
        let left_alone = match self.store.worktree_offer() {
            Ok(offer) => offer.map_or(0, |offer| offer.settled_before_ms),
            Err(error) => {
                tracing::warn!(%error, "reading which worktrees to leave failed");
                return;
            }
        };
        let mut next: Option<u64> = None;
        for workspace in self.workspaces.core.keys().cloned().collect::<Vec<_>>() {
            let Some(settled_at) = self.settled_at(&workspace) else {
                continue;
            };
            if settled_at <= left_alone {
                continue;
            }
            let mut due = settled_at as u64 + TIDY_AFTER_MS;
            if due <= now {
                due = now + TIDY_AFTER_MS;
                let settled = self.workspaces.core.members(&workspace);
                self.feed(Core::Tidy { workspace, settled }, None, out);
            }
            next = Some(next.map_or(due, |next| next.min(due)));
        }
        if let Some(next) = next {
            self.arm(TimerId::Tidy, next, out);
        }
    }

    /// When the last agent of a worktree this host made was settled; none
    /// while one of them is not, or it was already tidied away.
    fn settled_at(&self, workspace: &Key) -> Option<i64> {
        let view = self.workspaces.core.view(workspace)?;
        if !view.made_here || !workspace.kind.tidies() || view.away {
            return None;
        }
        let mut latest = None;
        for member in self.workspaces.core.members(workspace) {
            let row = self.store.agent(&self.own_key(AgentId(member.0))).ok()??;
            if !row.is_closed() {
                return None;
            }
            latest = latest.max(Some(row.filed_at_ms));
        }
        latest
    }

    /// Keeps whether part of the worktree may be at its path, so that a
    /// daemon starting later tells what an interruption left there from what
    /// a person put there.
    fn note_tidied(&mut self, tidied: &TidiedWorktree, interrupted: bool) {
        let tidied = TidiedWorktree {
            interrupted,
            ..tidied.clone()
        };
        if let Err(error) = self.store.put_tidied_worktree(&tidied) {
            tracing::warn!(path = %tidied.path, %error, "noting where a worktree stands failed");
        }
    }

    fn tidied_away(&mut self, workspace: Key, removed: bool, rest: bool, out: &mut Vec<Output>) {
        if !removed {
            self.forget_tidied(&workspace.id);
        } else if let Some(tidied) = self.tidied(&workspace.id) {
            self.note_tidied(&tidied, rest);
        }
        self.feed(Core::Tidied { workspace, removed }, None, out);
    }

    /// What makes the worktree `folder` was in again, when it was tidied
    /// away.
    fn tidied(&self, folder: &str) -> Option<TidiedWorktree> {
        let tidied = self.store.tidied_worktrees().unwrap_or_else(|error| {
            tracing::warn!(%error, "reading the worktrees tidied away failed");
            Vec::new()
        });
        tidied
            .into_iter()
            .find(|tidied| Path::new(folder).starts_with(&tidied.path))
    }

    fn forget_tidied(&mut self, path: &str) {
        if let Err(error) = self.store.remove_tidied_worktree(path) {
            tracing::warn!(%error, "forgetting a worktree tidied away failed");
        }
    }

    /// Forgets the worktrees whose last agent went as the daemon before
    /// ended.
    fn forget_unclaimed(&mut self) {
        for tidied in self.store.tidied_worktrees().unwrap_or_default() {
            let workspace = tidied_workspace(&tidied).workspace;
            if self.workspaces.core.view(&workspace).is_none() {
                self.forget_tidied(&tidied.path);
            }
        }
    }

    /// Lists the worktrees offered, or takes the person's `answer`, once the
    /// start knows which there are. Before then the list would be empty, and
    /// an answer to leave them would not know which to leave.
    pub(crate) fn worktree_offer_call(
        &mut self,
        call: CallId,
        answer: Option<bool>,
        out: &mut Vec<Output>,
    ) {
        match answer {
            _ if self.workspaces.start != Start::Done => {
                self.workspaces.offer_calls.push((call, answer));
            }
            None => self.offered_worktrees(call, out),
            Some(clear) => self.answer_worktree_offer(call, clear, out),
        }
    }

    pub(crate) fn worktree_offer_cancelled(&mut self, call: CallId) {
        self.workspaces
            .offer_calls
            .retain(|(held, _)| *held != call);
    }

    /// The worktrees settled before tidying began, until the person has said
    /// what becomes of them.
    fn offered_worktrees(&self, call: CallId, out: &mut Vec<Output>) {
        let offer = match self.store.worktree_offer() {
            Ok(offer) => offer.filter(|offer| !offer.answered),
            Err(error) => {
                let status = Status::Failed(CallError::Store(error.to_string()));
                return out.push(Output::EndCall { call, status });
            }
        };
        let offered = |workspace: &&Key| {
            offer.is_some_and(|offer| {
                self.settled_at(workspace)
                    .is_some_and(|at| at <= offer.settled_before_ms)
            })
        };
        let worktrees = self.workspaces.core.keys().filter(offered).cloned();
        out.push(Output::Answer {
            call,
            response: Response::Worktrees(worktrees.collect()),
        });
        out.push(Output::EndCall {
            call,
            status: Status::Ok,
        });
    }

    /// The person's answer to the offer: the older worktrees go as any
    /// other does, or are left until their chats are settled again.
    fn answer_worktree_offer(&mut self, call: CallId, clear: bool, out: &mut Vec<Output>) {
        let settled_before_ms = match self.store.worktree_offer() {
            Ok(Some(offer)) if !clear => offer.settled_before_ms,
            _ => 0,
        };
        let answered = self.store.put_worktree_offer(WorktreeOffer {
            settled_before_ms,
            answered: true,
        });
        let status = match answered {
            Ok(()) => Status::Ok,
            Err(error) => Status::Failed(CallError::Store(error.to_string())),
        };
        if clear {
            self.tidy_due(out);
        }
        out.push(Output::EndCall { call, status });
    }

    // --- what the driver reports ---------------------------------------------

    /// A workspace job finished. Returns whether it was one.
    pub(crate) fn workspace_job_done(
        &mut self,
        job: JobId,
        result: &JobResult,
        out: &mut Vec<Output>,
    ) -> bool {
        let JobResult::Workspace(done) = result else {
            return false;
        };
        if matches!(done, WorkspaceDone::Planned(_)) {
            // The registry's lane waits on a plan.
            return false;
        }
        if !self.workspaces.jobs.remove(&job) {
            return true;
        }
        match done.clone() {
            WorkspaceDone::Planned(_) => {}
            WorkspaceDone::Resolved {
                folder,
                resolved,
                exists,
            } => self.folder_resolved(folder, resolved, exists, out),
            WorkspaceDone::Inspected { workspace, tidied } => {
                let kept = tidied.map(|tidied| self.store.put_tidied_worktree(&tidied));
                match kept {
                    Some(Ok(())) => {
                        self.workspace_job(WorkspaceJob::Tidy { workspace }, out);
                    }
                    Some(Err(error)) => {
                        tracing::warn!(id = %workspace.id, %error, "remembering a worktree failed");
                        self.tidied_away(workspace, false, false, out);
                    }
                    None => self.tidied_away(workspace, false, false, out),
                }
            }
            WorkspaceDone::Tidied {
                workspace,
                removed,
                rest,
            } => self.tidied_away(workspace, removed, rest, out),
            WorkspaceDone::Owned(owned) => {
                if let Start::Resolving { owned: listed, .. } = &mut self.workspaces.start {
                    *listed = Some(owned);
                }
                self.start_done(out);
            }
            WorkspaceDone::Made { workspace, result } => {
                match self.tidied(&workspace.id) {
                    Some(tidied) if result.is_err() => self.note_tidied(&tidied, false),
                    Some(tidied) => self.forget_tidied(&tidied.path),
                    None => {}
                }
                self.feed(Core::Made { workspace, result }, None, out);
            }
            WorkspaceDone::Claimed { workspace, result } => {
                self.feed(Core::Claimed { workspace, result }, None, out);
            }
            WorkspaceDone::Started { workspace, result } => {
                if let Err(problem) = &result {
                    tracing::warn!(id = %workspace.id, %problem, "a workspace's start hook failed");
                }
                self.feed(Core::Started { workspace, result }, None, out);
            }
            WorkspaceDone::Stopped { workspace, result } => {
                if let Err(problem) = &result {
                    tracing::warn!(id = %workspace.id, %problem, "a workspace's stop hook failed");
                }
                self.feed(Core::Stopped { workspace, result }, None, out);
            }
            WorkspaceDone::Deleted { workspace, removal } => {
                self.feed(Core::Deleted { workspace, removal }, None, out);
            }
        }
        true
    }
}

/// The workspace a worktree tidied away was, and will be again.
fn tidied_workspace(tidied: &TidiedWorktree) -> Resolved {
    Resolved {
        workspace: Key {
            kind: if tidied.by_wt { Kind::Wt } else { Kind::Git },
            id: tidied.path.clone(),
        },
        made_here: true,
    }
}

/// Why a create in a new workspace failed, as its caller reads it.
pub(crate) fn could_not_plan(refusal: PlanRefusal) -> Refusal {
    match refusal {
        PlanRefusal::Refused(error) => Refusal::Worktree(error),
        PlanRefusal::Taken(why) => Refusal::Worktree(wire::Error {
            code: wire::ErrorCode::AlreadyExists as i32,
            message: format!("starting in a new workspace: {why}"),
            details: Vec::new(),
        }),
    }
}

#[cfg(test)]
mod tests;
