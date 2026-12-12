use super::*;

impl Daemon {
    // --- create and resume -----------------------------------------------------

    /// Writes the new agent's row and starts its process, or asks for its
    /// worktree first. Its parent is checked and its name chosen in the
    /// same step as the row is written, so a parent that ends after this
    /// sees the child and stops it, and two creates never take one name.
    pub(super) fn begin_create(
        &mut self,
        create: Box<Create>,
        out: &mut Vec<Output>,
    ) -> Result<Began, Refusal> {
        let key = self.own_key(create.agent);
        if self.store.agent(&key)?.is_some() {
            return Err(Refusal::AlreadyExists);
        }
        self.parent_gate(&create)?;
        let name = self.choose_name(&create, &BTreeSet::new())?;
        let mut create = create;
        create.spec.created_at_ms = self.timers.now_ms as i64;
        if create.new_workspace && self.workspaces_on() {
            // The workspace is planned before the row, without touching the
            // network: a folder it cannot be made in fails the create with
            // no agent made, and a name whose folder or branch is taken
            // gets the next free suffix.
            let job = self.plan_workspace(&create.folder, &name, out);
            return Ok(Began::Waiting(Doing::Planning {
                job,
                create,
                name,
                taken: BTreeSet::new(),
            }));
        }
        if create.new_workspace {
            // A worktree is made before the row: a folder it cannot be made
            // in fails the create with no agent made. Two unnamed creates
            // at once in one repository could pick the same pair; the
            // second then finds the branch taken and fails.
            let job = self.pending.mint();
            out.push(Output::Job {
                id: job,
                op: Job::MakeWorktree {
                    repo: PathBuf::from(&create.folder),
                    name: name.clone(),
                },
            });
            return Ok(Began::Waiting(Doing::Worktree { job, create, name }));
        }
        // The row comes first: a crash after it leaves a row the sweep
        // marks exited, never a directory nothing lists.
        let folder = create.folder.clone();
        if let Some(waiting) = create.waiting.clone() {
            return self.create_waiting(&create, &name, &folder, waiting, out);
        }
        let row = self.new_row(&create, &name, &folder);
        self.put_own_row(&row, out)?;
        self.remember_directory(&create, out);
        if self.workspaces_on()
            && let Some(resolved) = &create.workspace
        {
            self.member_added(create.agent, resolved, out);
        }
        Ok(Began::Waiting(
            self.start_incarnation(create, name, folder, None, out)?,
        ))
    }

    /// Writes a waiting agent's row, stopped, and starts nothing: its
    /// driver keeps its spec, which the first resume carries on from.
    fn create_waiting(
        &mut self,
        create: &Create,
        name: &str,
        folder: &str,
        waiting: crate::families::Waiting,
        out: &mut Vec<Output>,
    ) -> Result<Began, Refusal> {
        let mut row = self.new_row(create, name, folder);
        row.lifecycle = Lifecycle::Exited as i32;
        row.set_exit(&ended_as(ExitCause::Stopped));
        row.status.phase_since_ms = waiting.since_ms;
        row.title = waiting.title.filter(|title| !title.is_empty());
        self.put_own_row(&row, out)?;
        self.remember_directory(create, out);
        Ok(Began::Finished(Box::new(self.row_outcome(create.agent))))
    }

    /// The new agent's name. Names are unique on this host, counting exited
    /// agents, which stay addressable by name: a given name already taken
    /// gets the next free suffix, and the caller learns the name from the
    /// agent it gets back. An unnamed agent's, and with the workspaces
    /// experiment a new workspace's, is no branch of the repository either,
    /// nor any name `taken` holds: one whose workspace's folder or branch
    /// turned out to be taken.
    pub(super) fn choose_name(
        &self,
        create: &Create,
        taken: &BTreeSet<String>,
    ) -> Result<String, StoreError> {
        let names = self.own_names()?;
        let branches = create.given.is_none() || (create.new_workspace && self.workspaces_on());
        let taken = |candidate: &str| {
            names.contains(candidate)
                || taken.contains(candidate)
                || (branches && create.branches.contains(candidate))
        };
        Ok(match &create.given {
            Some(name) => crate::names::free_suffix(name, &taken),
            None => crate::names::assign_name(u128::from_be_bytes(create.agent.0), &taken),
        })
    }

    /// The new workspace a create waited for is planned, or could not be:
    /// the row is written with the planned folder as its own, the caller is
    /// answered with it, and the workspace is made, after which the process
    /// starts. A name found taken is planned again with the next.
    pub(super) fn workspace_planned(
        &mut self,
        agent: AgentId,
        create: Box<Create>,
        name: String,
        mut taken: BTreeSet<String>,
        result: JobResult,
        out: &mut Vec<Output>,
    ) {
        use crate::workspaces::{PlanRefusal, WorkspaceDone};
        let planned = match result {
            JobResult::Workspace(WorkspaceDone::Planned(Ok(planned))) => planned,
            JobResult::Workspace(WorkspaceDone::Planned(Err(PlanRefusal::Taken(why)))) => {
                return self.plan_again(agent, create, name, taken, why, out);
            }
            JobResult::Workspace(WorkspaceDone::Planned(Err(refusal))) => {
                let refusal = crate::workspaces::could_not_plan(refusal);
                return self.finish(agent, Err(refusal), out);
            }
            other => {
                let error = wire::Error {
                    code: wire::ErrorCode::Internal as i32,
                    message: format!("starting in a new workspace: {other:?}"),
                    details: Vec::new(),
                };
                return self.finish(agent, Err(Refusal::Worktree(error)), out);
            }
        };
        // Judged again as the row is written, since the parent may have
        // ended, and another create taken the name, while this one planned.
        if let Err(refusal) = self.parent_gate(&create) {
            return self.finish(agent, Err(refusal), out);
        }
        match self.own_names() {
            Ok(names) if names.contains(&name) => {
                taken.insert(name.clone());
                let why = format!("another agent took the name {name}");
                return self.plan_again(agent, create, name, taken, why, out);
            }
            Ok(_) => {}
            Err(error) => return self.finish(agent, Err(error.into()), out),
        }
        let folder = planned.workspace.id.clone();
        let row = self.new_row(&create, &name, &folder);
        if let Err(error) = self.put_own_row(&row, out) {
            return self.finish(agent, Err(error.into()), out);
        }
        self.remember_directory(&create, out);
        // The caller hears of the agent now, its workspace still being made;
        // whatever comes of the making is on the row.
        let caller = self
            .families
            .lanes
            .get_mut(&agent)
            .and_then(|lane| lane.current.as_mut())
            .map(|operation| std::mem::replace(&mut operation.call, Caller::Answered));
        self.set_doing(
            agent,
            Doing::Making {
                create,
                name,
                planned: Box::new(planned.clone()),
            },
        );
        self.member_created(agent, &planned, out);
        if let Some(caller) = caller {
            let outcome = self.row_outcome(agent);
            self.reply(agent, caller, outcome, out);
        }
    }

    /// Plans the create's workspace again under the next free name, after
    /// `name`'s folder or branch was found taken; gives up after a few.
    pub(super) fn plan_again(
        &mut self,
        agent: AgentId,
        create: Box<Create>,
        name: String,
        mut taken: BTreeSet<String>,
        why: String,
        out: &mut Vec<Output>,
    ) {
        /// How many taken names a create walks past before it gives up: a
        /// branch template that renders every name to one branch would
        /// otherwise plan forever.
        const TRIES: usize = 16;
        taken.insert(name);
        if taken.len() >= TRIES {
            let refusal =
                crate::workspaces::could_not_plan(crate::workspaces::PlanRefusal::Taken(why));
            return self.finish(agent, Err(refusal), out);
        }
        let name = match self.choose_name(&create, &taken) {
            Ok(name) => name,
            Err(error) => return self.finish(agent, Err(error.into()), out),
        };
        let job = self.plan_workspace(&create.folder, &name, out);
        self.set_doing(
            agent,
            Doing::Planning {
                job,
                create,
                name,
                taken,
            },
        );
    }

    /// The workspace core lets the agent's process start: its workspace is
    /// made, and claimed.
    pub(crate) fn workspace_launched(&mut self, agent: AgentId, out: &mut Vec<Output>) {
        let doing = match self.doing(agent).cloned() {
            Some(Doing::Making {
                create,
                name,
                planned,
            }) => {
                let base_branch = planned.base_branch.clone();
                self.spawn_incarnation(create, name, planned.workspace.id, base_branch, out)
            }
            Some(Doing::AwaitLaunch { spec }) => self.spawn_process(agent, *spec, out),
            // Nothing waits to launch it any more: it is not awake.
            _ => return self.member_slept(agent, out),
        };
        self.set_doing(agent, doing);
    }

    /// The workspace core says the agent's process cannot start: its
    /// workspace could not be made, or is gone. Its row exits as could not
    /// start, saying why.
    pub(crate) fn workspace_not_made(
        &mut self,
        agent: AgentId,
        detail: String,
        out: &mut Vec<Output>,
    ) {
        let doing = self.doing(agent).cloned();
        if !matches!(
            doing,
            Some(Doing::Making { .. } | Doing::AwaitLaunch { .. })
        ) {
            return;
        }
        if let Err(error) = self.could_not_start(agent, &detail, out) {
            tracing::warn!(agent = %crate::hex(&agent.0), %error, "marking an agent exited failed");
        }
        let outcome = match doing {
            Some(Doing::Making { .. }) => self.row_outcome(agent),
            _ => Err(Refusal::CouldNotStart(detail)),
        };
        self.finish(agent, outcome, out);
    }

    /// Marks an agent whose process never started exited as could not
    /// start, with `detail`; a message waiting for it is judged again
    /// against the exited row.
    pub(super) fn could_not_start(
        &mut self,
        agent: AgentId,
        detail: &str,
        out: &mut Vec<Output>,
    ) -> Result<(), StoreError> {
        let fallback = wire::IncarnationEnd {
            cause: ExitCause::CouldNotStart as i32,
            detail: Some(detail.to_owned()),
            ..Default::default()
        };
        self.mark_exited(agent, fallback, false, out)?;
        self.lane_exited(agent, out);
        Ok(())
    }

    /// Whether a child may be written under the create's parent now: run
    /// as the row is written, so the parent's host and its row are judged
    /// in the step that makes the child.
    pub(super) fn parent_gate(&self, create: &Create) -> Result<(), Refusal> {
        let Some(parent) = create.spec.parent.as_ref() else {
            return Ok(());
        };
        let parent = AgentKey::new(parent.host_id.clone(), parent.agent_id.clone());
        // A parent on another host is judged only from a caught-up row. A
        // child made before this host caught up with the parent's host, or
        // before the parent's row arrived, is made: an exited parent's
        // listing stops it, and one that outlives a deleted parent finishes
        // its work and exits, left for the clean-up of leftover agents. A
        // row older than the incarnation the parent's host says is calling
        // is a copy from before a resume, and says nothing of the caller.
        if self
            .parent_ended(&parent, create.parent_incarnation)?
            .is_some()
        {
            let id = AgentId::from_slice(&parent.agent).unwrap_or(AgentId([0; 16]));
            return Err(Refusal::ParentEnded(id));
        }
        Ok(())
    }

    /// Keeps the directory an agent was made in among the recent ones. A
    /// failed write is logged: an agent that was made is not a failed
    /// create for want of history.
    pub(super) fn remember_directory(&mut self, create: &Create, out: &mut Vec<Output>) {
        let Some(path) = &create.recent else {
            return;
        };
        let at_ms = self.timers.now_ms as i64;
        match self.store.record_recent_directory(path, at_ms) {
            Ok(()) => out.push(Output::Shell(ShellWork::RecentDirectory)),
            Err(error) => tracing::warn!(%error, "cannot keep the recent directory"),
        }
    }

    /// Takes a folder off the recent ones, as a person asked. Answered at
    /// once, like a draft's save: a write the store refuses is logged, and
    /// the host's entry goes on offering the folder.
    pub(crate) fn remove_folder(&mut self, call: CallId, path: &str, out: &mut Vec<Output>) {
        let at_ms = self.timers.now_ms as i64;
        match self.store.remove_recent_directory(path, at_ms) {
            Ok(()) => out.push(Output::Shell(ShellWork::RecentDirectory)),
            Err(error) => tracing::warn!(%error, "cannot take a folder off the recent ones"),
        }
        out.push(Output::EndCall {
            call,
            status: Status::Ok,
        });
    }

    pub(super) fn new_row(&self, create: &Create, name: &str, folder: &str) -> AgentRow {
        let mut row = AgentRow::new(self.own_key(create.agent), create.spec.kind(), folder);
        row.name = name.to_owned();
        row.name_given = create.given.is_some();
        row.provider = create.spec.provider.clone();
        row.parent = create
            .spec
            .parent
            .as_ref()
            .map(|parent| AgentKey::new(parent.host_id.clone(), parent.agent_id.clone()));
        row.created_at_ms = create.spec.created_at_ms;
        row.incarnation = 1;
        row.parent_incarnation = create.parent_incarnation;
        row.started_by = create
            .started_by
            .as_ref()
            .map(|agent| AgentKey::new(agent.host_id.clone(), agent.agent_id.clone()));
        // Until the agent reads its own git facts, what the host read as it
        // made the agent, so the row names its repository from the start.
        row.status.git = super::checkout_of(create, folder).map(|checkout| wire::Git {
            checkout: Some(Box::new(checkout)),
            ..Default::default()
        });
        row
    }

    /// The worktree a create waited for is made, or could not be.
    pub(super) fn worktree_made(
        &mut self,
        agent: AgentId,
        create: Box<Create>,
        name: String,
        result: JobResult,
        out: &mut Vec<Output>,
    ) {
        let (path, base_branch) = match result {
            JobResult::Worktree { path, base_branch } => (path, base_branch),
            JobResult::Refused(error) => {
                return self.finish(agent, Err(Refusal::Worktree(error)), out);
            }
            _ => {
                let error = wire::Error {
                    code: wire::ErrorCode::Internal as i32,
                    message: format!("starting in a new worktree: {result:?}"),
                    details: Vec::new(),
                };
                return self.finish(agent, Err(Refusal::Worktree(error)), out);
            }
        };
        // The worktree took a while: the parent is judged again as the row
        // is written, since its host may have fallen behind or the parent
        // ended meanwhile. A refusal leaves the worktree for the caller.
        if let Err(refusal) = self.parent_gate(&create) {
            return self.finish(agent, Err(refusal), out);
        }
        let row = self.new_row(&create, &name, &path);
        if let Err(error) = self.put_own_row(&row, out) {
            return self.finish(agent, Err(error.into()), out);
        }
        self.remember_directory(&create, out);
        let doing = self.spawn_incarnation(create, name, path, Some(base_branch), out);
        if let Some(lane) = self.families.lanes.get_mut(&agent)
            && let Some(operation) = lane.current.as_mut()
        {
            operation.doing = doing;
        }
    }

    /// Asks the driver for the agent's first process, once its workspace
    /// lets it launch.
    pub(super) fn start_incarnation(
        &mut self,
        create: Box<Create>,
        name: String,
        folder: String,
        base_branch: Option<String>,
        out: &mut Vec<Output>,
    ) -> Result<Doing, Refusal> {
        let agent = create.agent;
        let spec = first_spec(create, name, folder, base_branch);
        self.launch(agent, spec, out)
    }

    /// Asks the driver for the agent's first process now: its workspace
    /// already let it launch.
    pub(super) fn spawn_incarnation(
        &mut self,
        create: Box<Create>,
        name: String,
        folder: String,
        base_branch: Option<String>,
        out: &mut Vec<Output>,
    ) -> Doing {
        let agent = create.agent;
        let spec = first_spec(create, name, folder, base_branch);
        self.spawn_process(agent, spec, out)
    }

    /// Starts the agent's process once its workspace lets it: at once, or
    /// once the workspace is claimed. One whose workspace is gone exits as
    /// could not start.
    pub(super) fn launch(
        &mut self,
        agent: AgentId,
        spec: AgentSpec,
        out: &mut Vec<Output>,
    ) -> Result<Doing, Refusal> {
        match self.may_launch(agent, out) {
            crate::workspaces::Verdict::Now => Ok(self.spawn_process(agent, spec, out)),
            crate::workspaces::Verdict::Later => Ok(Doing::AwaitLaunch {
                spec: Box::new(spec),
            }),
            crate::workspaces::Verdict::Never(detail) => {
                self.could_not_start(agent, &detail, out)?;
                Err(Refusal::CouldNotStart(detail))
            }
        }
    }

    /// Starts the agent's next incarnation: waits for a process on its way
    /// out to end and release the directory, then writes the row and starts
    /// the process.
    pub(super) fn begin_resume(
        &mut self,
        resume: Box<Resume>,
        out: &mut Vec<Output>,
    ) -> Result<Began, Refusal> {
        let agent = resume.agent;
        let Some(row) = self.store.agent(&self.own_key(agent))? else {
            return Err(Refusal::NotFound);
        };
        if let Some(process) = self.families.processes.get(&agent) {
            // A cause on a live row with a process is its journal's last
            // step, written as the agent begins to exit: it is on its way
            // out though it may have refused nothing yet, and once it
            // finishes it no longer reads input. The cause is committed
            // with the step that makes the row read as suspended, so a
            // wake for a row a client saw suspended always finds it here;
            // read from the row rather than kept beside the process, it
            // holds for a process adopted by a restarted daemon too.
            let journal_ended = row.exit_cause != ExitCause::Unspecified as i32;
            let leaving = process.leaving
                || process.stopping.is_some()
                || process.ended.is_some()
                || journal_ended;
            if !leaving {
                return Err(Refusal::Live);
            }
            self.arm_after(TimerId::Exit(agent), self.settings.stop_deadline_ms, out);
            return Ok(Began::Waiting(Doing::AwaitExit { resume }));
        }
        // Answered now rather than after the unlock and the spec; the
        // relaunch checks again.
        if resume.if_suspended && !self.suspended(agent, &row) {
            return Err(Refusal::NotSuspended);
        }
        Ok(Began::Waiting(self.await_unlock(resume, out)))
    }

    /// The process may be gone from the registry and still dying: the new
    /// one cannot take a lock the old one holds.
    pub(super) fn await_unlock(&mut self, resume: Box<Resume>, out: &mut Vec<Output>) -> Doing {
        let job = self.pending.mint();
        out.push(Output::Job {
            id: job,
            op: Job::AwaitUnlocked {
                agent: resume.agent,
                patience_ms: self.settings.stop_deadline_ms,
            },
        });
        Doing::AwaitUnlock { job, resume }
    }

    /// The directory is free, so the previous process has ended and its
    /// journal's tail is committed: the next spec is built from the
    /// snapshot as it stands now, carrying the settings that process last
    /// ran with.
    pub(super) fn ask_spec(
        &mut self,
        resume: Box<Resume>,
        out: &mut Vec<Output>,
    ) -> Result<Doing, StoreError> {
        let snapshot = self
            .store
            .agent(&self.own_key(resume.agent))?
            .ok_or(StoreError::UnknownAgent)?
            .snapshot
            .map(Box::new);
        let job = self.pending.mint();
        out.push(Output::Job {
            id: job,
            op: Job::NextSpec {
                agent: resume.agent,
                bootstrap: resume.bootstrap.clone(),
                snapshot,
            },
        });
        Ok(Doing::AwaitSpec { job, resume })
    }

    /// The next spec is built: the row says live under the next incarnation
    /// and its process starts.
    pub(super) fn resume_unlocked(
        &mut self,
        resume: &Resume,
        spec: Option<AgentSpec>,
        out: &mut Vec<Output>,
    ) -> Result<Doing, Refusal> {
        let agent = resume.agent;
        let key = self.own_key(agent);
        // Looked up again: retention may have removed an exited agent while
        // the resume waited, and a stop or a process it waited out may have
        // left it exited.
        let mut row = self.store.agent(&key)?.ok_or(Refusal::NotFound)?;
        if resume.if_suspended && !self.suspended(agent, &row) {
            return Err(Refusal::NotSuspended);
        }
        let mut spec = spec.ok_or(Refusal::NoSpec)?;
        // A resume of a suspended agent continues its run; any other
        // starts a new one. A run kept since before the table held it
        // began no later than the incarnation it continues.
        let run = if self.suspended(agent, &row) {
            self.store.run_start(&key.agent)?.unwrap_or(row.incarnation)
        } else {
            spec.incarnation
        };
        self.store.put_run_start(&key.agent, Some(run))?;
        // The name it has now: a rename while it was not running reaches
        // the agent this way.
        spec.name = row.name.clone();
        spec.name_given = row.name_given;
        spec.title = row.title.clone();
        spec.created_at_ms = self.timers.now_ms as i64;
        row.lifecycle = Lifecycle::Live as i32;
        row.clear_exit();
        row.incarnation = spec.incarnation;
        self.store.remove_notifications(&row.agent.agent)?;
        // Resumed by the person or its parent: no longer done with.
        if row.is_closed() {
            row.filing = wire::Filing::Open as i32;
            row.filed_at_ms = self.timers.now_ms as i64;
        }
        self.put_own_row(&row, out)?;
        self.launch(agent, spec, out)
    }

    pub(super) fn spawn_process(
        &mut self,
        agent: AgentId,
        spec: AgentSpec,
        out: &mut Vec<Output>,
    ) -> Doing {
        self.families.processes.insert(agent, Process::default());
        out.push(Output::SpawnAgent {
            dir: self.agent_dir(agent),
            spec: Box::new(spec),
            workspace: self.workspace_of(agent),
        });
        out.push(Output::DialAgent { agent });
        self.arm_after(TimerId::Start(agent), self.settings.start_deadline_ms, out);
        Doing::Starting
    }
}
