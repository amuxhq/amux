use super::*;

impl Daemon {
    // --- the family rule ---------------------------------------------------------

    /// Each of this host's own agents under `parent`, whose row now says
    /// `says`, follows it: exited stops each child that is live or waits for
    /// its person, closed closes
    /// each child not yet closed, deleted deletes each child. A parent that is merely out of reach says neither, so
    /// its children carry on and their reports wait in the outbox. An exit
    /// or a close is of the incarnation the parent's row holds here, and a
    /// child that has since heard from a later incarnation of its parent
    /// was engaged after it: word of it came late, and the child carries
    /// on.
    pub(crate) fn parent_changed(
        &mut self,
        parent: &AgentKey,
        says: ParentSays,
        out: &mut Vec<Output>,
    ) -> Result<(), StoreError> {
        let said_at = match says {
            ParentSays::Exited | ParentSays::Closed => {
                self.store.agent(parent)?.map(|row| row.incarnation)
            }
            ParentSays::Deleted => None,
        };
        for child in self.store.agents_of_parent(parent)? {
            if child.agent.host != self.store.own_host()
                || (says == ParentSays::Exited
                    && child.lifecycle != Lifecycle::Live as i32
                    && !self.store.waits_for_its_person(&child)?)
                || said_at.is_some_and(|said| child.parent_incarnation > said)
                || (says == ParentSays::Closed && child.is_closed())
            {
                continue;
            }
            if let Some(child) = AgentId::from_slice(&child.agent.agent) {
                if says == ParentSays::Deleted {
                    let caught_up = crate::HostId::from_slice(&parent.host).is_some_and(|host| {
                        self.sources.ready(host) || self.touched.judging == Some(host)
                    });
                    self.touched
                        .deleted_parents
                        .push((parent.clone(), caught_up));
                }
                self.follow(child, says, out);
            }
        }
        Ok(())
    }

    /// Stops or deletes one of this host's own agents because its parent's
    /// row said so, once the start's sweep has adopted every running agent.
    pub(crate) fn follow(&mut self, child: AgentId, says: ParentSays, out: &mut Vec<Output>) {
        if !self.families.swept {
            self.families.held.push((child, says));
            return;
        }
        let op = match says {
            ParentSays::Exited => Op::Stop,
            ParentSays::Closed => Op::File(Filing::Closed),
            // A child goes with its parent keeping its changes.
            ParentSays::Deleted => Op::Delete { discard: false },
        };
        self.registry_call(Caller::Family, child, op, out);
    }

    /// Whether `parent`, its host saying incarnation `calling` is calling,
    /// has already ended as this host sees it: exited by its row, or
    /// deleted. Another host's row counts only once that host's listing has
    /// caught up, and only at the calling incarnation or later, since a row
    /// kept from before may be stale; and a missing row means deleted only
    /// for this host's own agents, since another host's row may simply not
    /// have arrived yet.
    pub(crate) fn parent_ended(
        &self,
        parent: &AgentKey,
        calling: u32,
    ) -> Result<Option<ParentSays>, StoreError> {
        let own = parent.host == self.store.own_host();
        if !own
            && !crate::HostId::from_slice(&parent.host).is_some_and(|host| self.sources.ready(host))
        {
            return Ok(None);
        }
        Ok(match self.store.agent(parent)? {
            Some(row)
                if row.lifecycle == Lifecycle::Exited as i32 && row.incarnation >= calling =>
            {
                Some(ParentSays::Exited)
            }
            None if own => Some(ParentSays::Deleted),
            _ => None,
        })
    }

    /// An agent calling on one of this host's agents, its host saying it is
    /// incarnation `incarnation`: when it is the agent's parent, the row
    /// keeps the newest incarnation of its parent heard from, which the
    /// agent's reports are for and its parent's wait counts. A person's or
    /// another agent's call never moves it.
    pub(crate) fn heard_from_caller(
        &mut self,
        call: CallId,
        agent: AgentId,
        caller: (crate::HostId, AgentId),
        incarnation: u32,
        out: &mut Vec<Output>,
    ) -> Result<(), CallError> {
        let caller = AgentKey::new(caller.0.0.to_vec(), caller.1.0.to_vec());
        if let Some(mut row) = self.store.agent(&self.own_key(agent))?
            && row.parent.as_ref() == Some(&caller)
            && incarnation > row.parent_incarnation
        {
            row.parent_incarnation = incarnation;
            self.put_own_row(&row, out)?;
        }
        out.push(Output::EndCall {
            call,
            status: Status::Ok,
        });
        Ok(())
    }

    /// The names this host's own agents hold, exited ones included.
    pub(crate) fn own_names(&self) -> Result<BTreeSet<String>, StoreError> {
        let own = self.store.own_host();
        Ok(self
            .store
            .agents()?
            .into_iter()
            .filter(|row| row.agent.host == own)
            .map(|row| row.name)
            .collect())
    }

    /// Writes an own row's registry fields and tells inventory subscribers.
    /// A lifecycle or incarnation change can make a waiting delivery
    /// deliverable, or stale.
    pub(crate) fn put_own_row(
        &mut self,
        row: &AgentRow,
        out: &mut Vec<Output>,
    ) -> Result<(), StoreError> {
        self.store.put_agent(row)?;
        self.deliveries_due();
        if row.is_closed() {
            self.clear_later(out);
        }
        self.publish_row(&row.agent, out)?;
        self.recount_from(row.parent.clone(), out)
    }

    /// Marks the row exited, unless `if_live` and it already says so:
    /// everything the process wrote is committed, and nothing more comes.
    pub(super) fn mark_exited(
        &mut self,
        agent: AgentId,
        fallback: wire::IncarnationEnd,
        if_live: bool,
        out: &mut Vec<Output>,
    ) -> Result<(), StoreError> {
        let key = self.own_key(agent);
        let Some(row) = self.store.agent(&key)? else {
            return Ok(());
        };
        if !if_live || row.lifecycle != Lifecycle::Exited as i32 {
            self.record_exit(row, fallback, out)?;
        } else {
            self.end_subagents_of(&row, out)?;
        }
        // Nothing more comes, so its journal's file is not held open: a
        // daemon may hold the history of many agents that have ended.
        self.drop_journal_agent(agent, out);
        Ok(())
    }

    /// Tells the person a top-level agent's process died, once the delay is
    /// up: one resumed by then has nothing to report. An end somebody meant,
    /// or whose cause is not known, is news to nobody; unknown is not failure.
    pub(super) fn owe_news_of_a_death(
        &mut self,
        row: &AgentRow,
        cause: &wire::IncarnationEnd,
        out: &mut Vec<Output>,
    ) -> Result<(), StoreError> {
        // With nobody to tell, a row would only hold a timer armed to find
        // that out.
        if !ExitCause::failed(cause.cause) || self.push_recipients().is_empty() {
            return Ok(());
        }
        self.store.put_notification(&Notification {
            agent_id: row.agent.agent.clone(),
            revision: row.next_revision,
            due_at_ms: self.timers.now_ms as i64 + self.settings.notify_delay_ms,
            name: row.title.clone().unwrap_or_else(|| row.name.clone()),
            notice: wire::Notice {
                of: Some(wire::notice::Of::Died(wire::DiedNotice {
                    ended: Some(cause.clone()),
                })),
            }
            .encode_to_vec(),
        })?;
        self.drain_notifications(out);
        Ok(())
    }

    /// Marks the row exited, then closes what the process leaves: its
    /// unsent notifications go, since no push may name an agent that is
    /// gone, a top-level agent that died is news, and a child whose incarnation ended without sending its last
    /// report tells its parent it failed: its turn was open, or it ended
    /// idle, as a sub-agent stopped while it waits for its own child does.
    /// A turn end marked last already told it.
    ///
    /// The row keeps the cause its journal's last step put there at commit;
    /// `fallback` is the daemon's own, for an incarnation whose journal
    /// stops without saying why.
    pub(crate) fn record_exit(
        &mut self,
        mut row: AgentRow,
        fallback: wire::IncarnationEnd,
        out: &mut Vec<Output>,
    ) -> Result<(), StoreError> {
        row.lifecycle = Lifecycle::Exited as i32;
        if row.exit_cause == ExitCause::Unspecified as i32 {
            row.exit_cause = fallback.cause;
            row.exit_detail = fallback.detail;
        }
        // A one-shot child that did its work is done with, as its parent
        // closing it would make it. One that asked its person for something
        // is told to end its turn, and goes on once it is answered.
        let waits = self.store.waits_for_its_person(&row)?;
        if row.exit_cause == ExitCause::Finished as i32 && !row.is_closed() && !waits {
            row.filing = wire::Filing::Closed as i32;
            row.filed_at_ms = self.timers.now_ms as i64;
        }
        let cause = row.exit();
        // The provider subagents its process ran end with it, in the same
        // write: none outlives the process that ran it, even for a moment
        // a subscriber could see.
        let subagents = match row.native {
            None => self.subagents_ending_with(&row.agent, &cause)?,
            Some(_) => Vec::new(),
        };
        // A turn still open is one the interpreter could not end, its
        // process killed or gone before it said the provider exited: it
        // ends with the row, in the same write.
        let mut rows = vec![row.clone()];
        rows.extend(subagents.iter().cloned());
        let ended = self.store.put_agents(&rows)?;
        if waits && row.parent.is_some() && row.exit_cause == ExitCause::Stopped as i32 {
            // Nobody is asked any more for a child its parent stopped.
            self.store.set_approvals(&row.agent, None)?;
        }
        self.deliveries_due();
        self.publish_turns(ended, out)?;
        self.publish_row(&row.agent, out)?;
        if !subagents.is_empty() {
            self.subagents_ended_with_host(&row.agent, &subagents, out)?;
        }
        self.recount_from(row.parent.clone(), out)?;
        self.parent_changed(&row.agent, ParentSays::Exited, out)?;
        self.store.remove_notifications(&row.agent.agent)?;
        if row.parent.is_none() {
            self.owe_news_of_a_death(&row, &cause, out)?;
            return Ok(());
        }
        // As committed: the phase at exit says nothing here, since a
        // provider's exit leaves it starting whether or not the turn ended.
        let held = self.store.agent(&row.agent)?.unwrap_or(row.clone());
        // A provider subagent's answer went back through its parent's
        // provider: it never owes a report.
        if !held.owes_report || held.native.is_some() {
            return Ok(());
        }
        // Its parent has heard that it waits, and hears the rest when it has
        // gone on, or when it is settled before that.
        if cause.cause == ExitCause::Finished as i32 && waits {
            return Ok(());
        }
        self.report_exit(&held, cause)
    }

    /// Owes the child's parent the word that this incarnation of it ended for
    /// `cause`, its last report.
    pub(super) fn report_exit(
        &mut self,
        child: &AgentRow,
        cause: wire::IncarnationEnd,
    ) -> Result<(), StoreError> {
        let Some(parent) = child.parent.clone() else {
            return Ok(());
        };
        // For the parent incarnation the child last heard from, as a turn
        // end's report is.
        self.store.put_delivery(&Delivery {
            child_id: child.agent.agent.clone(),
            incarnation: child.incarnation,
            turn_id: 0,
            parent,
            parent_incarnation: child.parent_incarnation,
            end: wire::child_report::End::Exited(wire::Exited { ended: Some(cause) }),
        })?;
        self.deliveries_due();
        Ok(())
    }

    /// Counts the live descendants of `parent` again, and of each own
    /// ancestor above it, writing and answering every count that changed;
    /// a count that did not change leaves those above it unchanged too. A
    /// replica ancestor's count is its origin's. A running own `parent`
    /// also hears which of its children are live, when that changed.
    pub(crate) fn recount_from(
        &mut self,
        mut parent: Option<AgentKey>,
        out: &mut Vec<Output>,
    ) -> Result<(), StoreError> {
        let own = self.store.own_host().to_vec();
        if let Some(key) = &parent
            && key.host == own
            && let Some(agent) = AgentId::from_slice(&key.agent)
        {
            self.tell_children(agent, out)?;
        }
        while let Some(key) = parent {
            if key.host != own {
                break;
            }
            let Some(row) = self.store.agent(&key)? else {
                break;
            };
            let count = self.store.live_descendants(&key)?;
            if count == row.descendants {
                break;
            }
            self.store.set_descendants(&key, count)?;
            self.publish_row(&key, out)?;
            parent = row.parent;
        }
        Ok(())
    }

    /// Tells a running agent which agents directly below it are now live,
    /// when that changed: a one-shot agent waits for the last report of
    /// every child incarnation it was told of.
    pub(super) fn tell_children(
        &mut self,
        agent: AgentId,
        out: &mut Vec<Output>,
    ) -> Result<(), StoreError> {
        if !self.families.processes.contains_key(&agent) {
            return Ok(());
        }
        let children = self.children_of(agent)?;
        let Some(process) = self.families.processes.get_mut(&agent) else {
            return Ok(());
        };
        if process.told == children {
            return Ok(());
        }
        process.told = children;
        if process.hello {
            out.push(Output::WriteControl {
                agent,
                frame: children_frame(&process.told),
            });
        }
        Ok(())
    }

    /// The live agents directly below `agent` on any host with their
    /// incarnations, in agent id order so two lists compare equal when
    /// nothing changed. A child on another host is here once its host lists
    /// it; until then the agent's own process holds it, having carried the
    /// create itself, and a list from here only ever adds to what it holds.
    /// Only a child last engaged by an incarnation of the agent's current
    /// run is named: one an earlier life engaged reports to that life,
    /// which is gone, so the agent never hears its last report.
    pub(super) fn children_of(&self, agent: AgentId) -> Result<Vec<(Vec<u8>, u32)>, StoreError> {
        let key = self.own_key(agent);
        let Some(parent) = self.store.agent(&key)? else {
            return Ok(Vec::new());
        };
        let rows = self.store.agents_of_parent(&key)?;
        // A provider subagent sends no report, so a parent told of one would
        // wait for it forever; the parent's own process follows those it
        // runs from its journal.
        let mut children = Vec::new();
        for row in rows {
            if row.lifecycle == Lifecycle::Live as i32
                && row.native.is_none()
                && self.of_current_run(&parent, row.parent_incarnation)?
            {
                children.push((row.agent.agent.clone(), row.incarnation));
            }
        }
        children.sort();
        Ok(children)
    }
}
