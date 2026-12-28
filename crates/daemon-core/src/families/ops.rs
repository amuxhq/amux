use super::*;

impl Daemon {
    // --- operations ------------------------------------------------------------

    /// A registry request: queued behind the agent's operation under way,
    /// or begun now.
    pub(crate) fn registry_call(
        &mut self,
        call: Caller,
        agent: AgentId,
        op: Op,
        out: &mut Vec<Output>,
    ) {
        let lane = self.families.lanes.entry(agent).or_default();
        lane.queued.push_back(Queued { call, op });
        if lane.current.is_none() {
            self.next_operation(agent, out);
        }
    }

    pub(crate) fn create(&mut self, call: CallId, create: Box<Create>, out: &mut Vec<Output>) {
        let agent = create.agent;
        self.registry_call(Caller::Client(call), agent, Op::Create(create), out);
    }

    pub(crate) fn resume(&mut self, call: CallId, resume: Box<Resume>, out: &mut Vec<Output>) {
        let agent = resume.agent;
        if resume.starts != Startable::Any && self.ending(agent) {
            self.reply(agent, Caller::Client(call), Err(Refusal::Ending), out);
            return;
        }
        self.registry_call(Caller::Client(call), agent, Op::Resume(resume), out);
    }

    /// Whether the daemon is ending the agent: a wake would only wait for
    /// the end and then find nothing to wake.
    pub(super) fn ending(&self, agent: AgentId) -> bool {
        let ends = |op: &Op| {
            matches!(
                op,
                Op::Stop | Op::Kill | Op::Delete { .. } | Op::File(Filing::Closed)
            )
        };
        self.families.stopping
            || self
                .families
                .processes
                .get(&agent)
                .is_some_and(|process| process.stopping.is_some())
            || self.families.lanes.get(&agent).is_some_and(|lane| {
                lane.current.as_ref().is_some_and(|operation| {
                    matches!(
                        operation.doing,
                        Doing::Ending { .. } | Doing::Removing { .. }
                    )
                }) || lane.queued.iter().any(|queued| ends(&queued.op))
            })
    }

    pub(crate) fn file(
        &mut self,
        call: CallId,
        agent: AgentId,
        filing: Filing,
        out: &mut Vec<Output>,
    ) {
        self.registry_call(Caller::Client(call), agent, Op::File(filing), out);
    }

    pub(crate) fn kill(&mut self, call: CallId, agent: AgentId, out: &mut Vec<Output>) {
        self.registry_call(Caller::Client(call), agent, Op::Kill, out);
    }

    pub(crate) fn delete(
        &mut self,
        call: CallId,
        agent: AgentId,
        discard: bool,
        out: &mut Vec<Output>,
    ) {
        self.registry_call(Caller::Client(call), agent, Op::Delete { discard }, out);
    }

    /// Begins the agent's next queued operation, and the one after it while
    /// each finishes at once.
    pub(super) fn next_operation(&mut self, agent: AgentId, out: &mut Vec<Output>) {
        loop {
            let Some(lane) = self.families.lanes.get_mut(&agent) else {
                return;
            };
            if lane.current.is_some() {
                return;
            }
            let Some(Queued { call, op }) = lane.queued.pop_front() else {
                self.families.lanes.remove(&agent);
                return;
            };
            let began = match self.subagent_operation(agent, call, &op, out) {
                Some(began) => began,
                None => match op {
                    Op::Create(create) => self.begin_create(create, out),
                    Op::Resume(resume) => self.begin_resume(resume, out),
                    Op::Stop => self.begin_ending(agent, false, Then::Answer, out),
                    Op::Kill => self.begin_ending(agent, true, Then::Answer, out),
                    Op::Delete { discard } => self.begin_delete(agent, discard, out),
                    Op::File(filing) => self.begin_file(agent, filing, out),
                },
            };
            match began {
                Ok(Began::Waiting(doing)) => {
                    if let Some(lane) = self.families.lanes.get_mut(&agent) {
                        lane.current = Some(Operation { call, doing });
                    }
                    return;
                }
                Ok(Began::Finished(outcome)) => self.reply(agent, call, *outcome, out),
                Err(refusal) => self.reply(agent, call, Err(refusal), out),
            }
        }
    }

    /// Ends the agent's operation under way with `outcome`, and begins the
    /// next.
    pub(crate) fn finish(&mut self, agent: AgentId, outcome: Outcome, out: &mut Vec<Output>) {
        let call = self
            .families
            .lanes
            .get_mut(&agent)
            .and_then(|lane| lane.current.take())
            .map_or(Caller::Family, |operation| operation.call);
        self.reply(agent, call, outcome, out);
        self.next_operation(agent, out);
    }

    /// Answers whoever waits, or says why an operation nobody waits for
    /// did not finish.
    pub(super) fn reply(
        &mut self,
        agent: AgentId,
        call: Caller,
        outcome: Outcome,
        out: &mut Vec<Output>,
    ) {
        let call = match call {
            Caller::Client(call) => call,
            Caller::Family => {
                if let Err(refusal) = outcome
                    && refusal != Refusal::NotFound
                    && refusal != Refusal::NotSuspended
                {
                    tracing::warn!(agent = %crate::hex(&agent.0), ?refusal, "following its parent failed");
                }
                return;
            }
            Caller::Lane => return self.lane_resumed(agent, outcome.map(|_| ()), out),
            Caller::Answered => {
                if let Err(refusal) = outcome {
                    tracing::debug!(agent = %crate::hex(&agent.0), ?refusal, "a create in a new workspace did not start");
                }
                return;
            }
        };
        match outcome {
            Ok(Some(agent)) => crate::serve::answered(call, Response::Agent(Box::new(agent)), out),
            Ok(None) => out.push(Output::EndCall {
                call,
                status: Status::Ok,
            }),
            Err(refusal) => out.push(Output::EndCall {
                call,
                status: Status::Failed(CallError::Registry(refusal)),
            }),
        }
    }

    /// The agent's row as the inventory carries it, or that it has none.
    pub(crate) fn row_outcome(&self, agent: AgentId) -> Outcome {
        match self.store.agent(&self.own_key(agent))? {
            Some(row) => Ok(Some(to_wire(&row))),
            None => Err(Refusal::NotFound),
        }
    }

    // --- stop, kill and delete -------------------------------------------------

    /// Stops the agent's process: the running turn is cancelled the
    /// provider's own way and the agent exits, resumable; a stop that
    /// overruns the stop deadline kills. A kill asks the agent to kill its
    /// provider's group and exit, and only if it does not is its process
    /// killed from outside. An agent with no process is left as it is,
    /// unless it is suspended: then it is marked exited as stopped.
    pub(super) fn begin_ending(
        &mut self,
        agent: AgentId,
        kill: bool,
        then: Then,
        out: &mut Vec<Output>,
    ) -> Result<Began, Refusal> {
        if !self.families.processes.contains_key(&agent) {
            return match then {
                Then::Answer => {
                    self.stop_suspended(agent, out)?;
                    self.asks_no_more(agent, out)?;
                    Ok(Began::Finished(Box::new(self.row_outcome(agent))))
                }
                Then::Delete { discard } => {
                    self.remove_agent(agent, discard, out)
                        .map(|doing| match doing {
                            Some(doing) => Began::Waiting(doing),
                            None => Began::Finished(Box::new(Ok(None))),
                        })
                }
            };
        }
        if kill {
            return Ok(Began::Waiting(self.ask_kill(agent, then, out)));
        }
        if let Some(process) = self.families.processes.get_mut(&agent) {
            process.stopping = Some(Stopping::Stop);
        }
        // A frame that cannot be written means the connection is already
        // going; the deadline still applies.
        out.push(Output::WriteControl {
            agent,
            frame: stop(false),
        });
        self.arm_after(TimerId::Exit(agent), self.settings.stop_deadline_ms, out);
        Ok(Began::Waiting(Doing::Ending {
            phase: Phase::Asked,
            then,
        }))
    }

    /// Files the agent as the person asked. Closing writes the filing
    /// first, so its children here and on every host that follows its row
    /// are closed with it, then stops it when it is live and answers once
    /// it has ended.
    pub(super) fn begin_file(
        &mut self,
        agent: AgentId,
        filing: Filing,
        out: &mut Vec<Output>,
    ) -> Result<Began, Refusal> {
        let key = self.own_key(agent);
        let mut row = self.store.agent(&key)?.ok_or(Refusal::NotFound)?;
        if filing == Filing::Pinned && row.parent.is_some() {
            return Err(Refusal::HasParent);
        }
        let wire = filing.to_wire() as i32;
        if row.filing != wire {
            row.filing = wire;
            row.filed_at_ms = self.timers.now_ms as i64;
            self.put_own_row(&row, out)?;
        }
        if filing != Filing::Closed {
            return Ok(Began::Finished(Box::new(Ok(Some(to_wire(&row))))));
        }
        self.parent_changed(&key, ParentSays::Closed, out)?;
        self.begin_ending(agent, false, Then::Answer, out)
    }

    /// Takes back what an agent with no process asked its person.
    fn asks_no_more(&mut self, agent: AgentId, out: &mut Vec<Output>) -> Result<(), StoreError> {
        let key = self.own_key(agent);
        if let Some(mut row) = self.store.agent(&key)?
            && row.approvals.is_some()
        {
            self.asks_on(&mut row, false)?;
            self.publish_row(&key, out)?;
        }
        Ok(())
    }

    /// Leaves on the row of an agent whose process is gone only what it still
    /// asks: its keys went with the process, and what was being done with them
    /// ended. What waits for its person does so on where the agent `goes_on`.
    pub(super) fn asks_on(
        &mut self,
        row: &mut store::AgentRow,
        goes_on: bool,
    ) -> Result<(), StoreError> {
        let Some(asked) = row.approvals.take() else {
            return Ok(());
        };
        if goes_on && !asked.waiting.is_empty() {
            row.approvals = Some(wire::AgentApprovals {
                waiting: asked.waiting,
                ..Default::default()
            });
        }
        self.store
            .set_approvals(&row.agent, row.approvals.as_ref())?;
        Ok(())
    }

    pub(super) fn ask_kill(&mut self, agent: AgentId, then: Then, out: &mut Vec<Output>) -> Doing {
        if let Some(process) = self.families.processes.get_mut(&agent) {
            process.stopping = Some(Stopping::Kill);
        }
        out.push(Output::WriteControl {
            agent,
            frame: stop(true),
        });
        self.arm_after(TimerId::Exit(agent), KILL_ASK_PATIENCE_MS, out);
        Doing::Ending {
            phase: Phase::KillAsked,
            then,
        }
    }

    /// Deletes an agent: stops its process if live, then removes its rows
    /// and its directory. Nothing about it reaches a subscriber until its
    /// removal does, so none reads the stop as an exit it could resume
    /// from.
    pub(super) fn begin_delete(
        &mut self,
        agent: AgentId,
        discard: bool,
        out: &mut Vec<Output>,
    ) -> Result<Began, Refusal> {
        let key = self.own_key(agent);
        if self.store.agent(&key)?.is_none() {
            return Err(Refusal::NotFound);
        }
        self.answers.mute(&key);
        self.begin_ending(agent, false, Then::Delete { discard }, out)
    }

    /// Removes a stopped agent's rows, then its directory. Its children, on
    /// this host or another, follow by the family rule once their host
    /// sees it gone.
    pub(super) fn remove_agent(
        &mut self,
        agent: AgentId,
        discard: bool,
        out: &mut Vec<Output>,
    ) -> Result<Option<Doing>, Refusal> {
        let key = self.own_key(agent);
        let mut native = false;
        let mut deleted_folder = None;
        let removed = (|| {
            let row = self.store.agent(&key)?;
            native = row.as_ref().is_some_and(|row| row.native.is_some());
            if !native {
                deleted_folder = row
                    .as_ref()
                    .map(|row| row.folder.clone())
                    .filter(|folder| !folder.is_empty());
            }
            let parent = row.and_then(|row| row.parent);
            // Rows first: a crash between the two leaves a directory with
            // no row, which the next sweep removes.
            self.store.delete_agent(&key)?;
            self.member_removed(agent, discard, out);
            if let Some(folder) = deleted_folder {
                let remaining = self.store.agents()?.into_iter().any(|other| {
                    other.agent.host == key.host && other.native.is_none() && other.folder == folder
                });
                if !remaining {
                    out.push(Output::Shell(crate::ShellWork::FolderEmptied { folder }));
                }
            }
            let removed = AgentRemoved {
                host_id: key.host.clone(),
                agent_id: key.agent.clone(),
            };
            let removed = inventory(inventory_event::Of::AgentRemoved(removed));
            self.agent_removed(&key, Arc::new(removed), out);
            self.recount_from(parent, out)?;
            self.parent_changed(&key, ParentSays::Deleted, out)
        })();
        if let Err(error) = removed {
            self.unmute_published(&key, out);
            return Err(error.into());
        }
        self.drop_journal_agent(agent, out);
        // A provider subagent has no directory: its files are its host's.
        if native {
            self.answers.unmute(&key);
            self.forget_draft(&agent.0);
            return Ok(None);
        }
        let job = self.pending.mint();
        out.push(Output::Job {
            id: job,
            op: Job::RemoveDir {
                path: self.agent_dir(agent),
            },
        });
        Ok(Some(Doing::Removing { job }))
    }

    /// Lets the agent's changes reach subscribers again, telling them the
    /// row as it now stands: what changed while it was muted reached none.
    pub(super) fn unmute_published(&mut self, key: &AgentKey, out: &mut Vec<Output>) {
        self.answers.unmute(key);
        if let Err(error) = self.publish_row(key, out) {
            tracing::warn!(%error, "publishing an agent's row failed");
        }
    }

    /// The person has seen the agent's finished turns up to `turn`. It
    /// waits for no operation under way on the agent: it changes nothing one
    /// reads.
    pub(crate) fn mark_seen(
        &mut self,
        call: CallId,
        agent: AgentId,
        turn: u64,
        out: &mut Vec<Output>,
    ) {
        let outcome = (|| {
            let key = self.own_key(agent);
            self.store.agent(&key)?.ok_or(Refusal::NotFound)?;
            if self.store.mark_seen(&key, turn)? {
                self.publish_row(&key, out)?;
            }
            Ok(None)
        })();
        self.reply(agent, Caller::Client(call), outcome, out);
    }

    /// Its person takes back what an agent asked them that has no process to
    /// hear so; one that has is told by the frame that says it. Like
    /// [`Self::mark_seen`], it waits for no operation.
    pub(crate) fn take_back_requests(
        &mut self,
        call: CallId,
        agent: AgentId,
        out: &mut Vec<Output>,
    ) {
        let outcome = (|| {
            // One that has suspended hears no more, though its process may
            // take a moment to go.
            let row = self.store.agent(&self.own_key(agent))?;
            let suspended =
                row.is_some_and(|row| row.exit_cause == wire::ExitCause::Suspended as i32);
            if self.families.processes.contains_key(&agent) && !suspended {
                return Err(Refusal::Live);
            }
            self.asks_no_more(agent, out)?;
            Ok(None)
        })();
        self.reply(agent, Caller::Client(call), outcome, out);
    }

    // --- rename ----------------------------------------------------------------

    /// Renames an agent. The row takes the name now and the next
    /// incarnation's spec when it is resumed; a spec already written keeps
    /// the name it was spawned with. A live Codex agent is told, so its
    /// thread takes the name; a missed word is made good at the next
    /// resume.
    pub(crate) fn rename(
        &mut self,
        call: CallId,
        agent: AgentId,
        name: String,
        out: &mut Vec<Output>,
    ) {
        let outcome = (|| {
            let key = self.own_key(agent);
            let mut row = self.store.agent(&key)?.ok_or(Refusal::NotFound)?;
            if row.name != name && self.own_names()?.contains(&name) {
                return Err(Refusal::NameTaken(name));
            }
            row.name = name;
            row.name_given = true;
            row.title = None;
            self.put_own_row(&row, out)?;
            if self
                .families
                .processes
                .get(&agent)
                .is_some_and(|process| process.hello)
            {
                out.push(Output::WriteControl {
                    agent,
                    frame: CtlFrame {
                        of: Some(ctl_frame::Of::Rename(wire::Rename {
                            name: row.name.clone(),
                        })),
                    },
                });
            }
            Ok(Some(to_wire(&row)))
        })();
        self.reply(agent, Caller::Client(call), outcome, out);
    }
}
