use super::*;

/// Whether an agent ended because its daemon was gone, and has not been closed
/// since.
fn was_left_behind(row: &AgentRow) -> bool {
    let causes = [
        ExitCause::EndedWhileAway,
        ExitCause::DaemonLost,
        ExitCause::Orphaned,
    ];
    row.lifecycle == Lifecycle::Exited as i32
        && !row.is_closed()
        && causes.iter().any(|cause| row.exit_cause == *cause as i32)
}

impl Daemon {
    // --- what the driver reports ----------------------------------------------

    /// A connection to the agent's process said Hello: the process is live
    /// and hears which of its children are, and a start waiting on it is
    /// answered. A process this daemon has just started has no children to
    /// hear of and is told nothing. One it found running is told even when
    /// it has none: it may hold a spawn its last daemon took and went away
    /// without answering, which only this daemon's word settles.
    pub(crate) fn process_hello(&mut self, agent: AgentId, out: &mut Vec<Output>) {
        let children = self.children_of(agent).unwrap_or_default();
        let found_running = self.doing(agent) != Some(&Doing::Starting);
        let process = self.families.processes.entry(agent).or_default();
        process.hello = true;
        process.told = children;
        if found_running || !process.told.is_empty() {
            out.push(Output::WriteControl {
                agent,
                frame: children_frame(&process.told),
            });
        }
        if self.doing(agent) == Some(&Doing::Starting) {
            out.push(Output::CancelTimer {
                id: TimerId::Start(agent),
            });
            let outcome = self.row_outcome(agent);
            self.finish(agent, outcome, out);
        }
        self.lane_connected(agent, out);
    }

    /// The start's sweep found a process holding the agent's directory that
    /// has not answered yet: the driver keeps dialing it.
    pub(crate) fn adopted(&mut self, agent: AgentId, out: &mut Vec<Output>) {
        if self.is_subagent(agent) {
            return;
        }
        self.families.processes.entry(agent).or_default();
        out.push(Output::DialAgent { agent });
    }

    /// The agent refused an input as exiting: a resume waits for it rather
    /// than refusing it as live.
    pub(crate) fn exiting(&mut self, agent: AgentId) {
        if let Some(process) = self.families.processes.get_mut(&agent) {
            process.leaving = true;
        }
    }

    /// The agent's process is gone: what its journal holds past the cursor
    /// is read, and then its exit recorded.
    pub(crate) fn control_closed(&mut self, agent: AgentId, ended: Ended, out: &mut Vec<Output>) {
        // A provider subagent has no process: one reported ended is a
        // driver's mistake, and its host's process is what ends it.
        if self.is_subagent(agent) {
            tracing::warn!(agent = %crate::hex(&agent.0), "a provider subagent was reported ended");
            return;
        }
        self.families.processes.entry(agent).or_default().ended = Some(ended);
        self.ingest(agent, out);
    }

    /// Ingest read the journal of a process that is gone to its end, or
    /// could not: its exit is recorded, the driver lets go of it, and the
    /// operation waiting on it goes on.
    pub(crate) fn journal_read(&mut self, agent: AgentId, out: &mut Vec<Output>) {
        let Some(ended) = self
            .families
            .processes
            .get(&agent)
            .and_then(|process| process.ended.clone())
        else {
            return;
        };
        // On its way out the daemon records nothing: the next start's
        // sweep decides, as for an agent that ended while it was away.
        if self.families.stopping {
            return;
        }
        let row = self.store.agent(&self.own_key(agent)).ok().flatten();
        if self.awaits_grace(agent, &ended, row.as_ref(), out) {
            return;
        }
        let process = self.families.processes.remove(&agent).unwrap_or_default();
        let gone = self.gone(&ended, &process, row.as_ref());
        let continued = matches!(gone, Gone::Continued | Gone::CutOff);
        let had_a_turn = matches!(gone, Gone::Continued);
        let marked = match gone {
            Gone::Suspended | Gone::Continued | Gone::CutOff => {
                self.mark_suspended(agent, &ended, out)
            }
            Gone::Stopped => self.mark_stopped(agent, out),
            Gone::Exited { fallback, if_live } => self.mark_exited(agent, fallback, if_live, out),
        };
        if let Err(error) = marked {
            tracing::warn!(agent = %crate::hex(&agent.0), %error, "marking an agent's end failed");
        }
        out.push(Output::ForgetAgent { agent });
        self.member_gave_up(agent, out);
        // The operation that waited on the process is done first: a stop
        // that met a suspension leaves the row exited before a message
        // waiting out the exit is judged against it again, so it resumes
        // nothing the person stopped.
        self.after_gone(agent, ended, out);
        self.lane_exited(agent, out);
        if continued && let Some(row) = &row {
            // A wake: a stop the person asked for while the journal was
            // still being read has left it exited, and it stays so.
            let resume = Resume {
                agent,
                bootstrap: had_a_turn.then(|| continue_after_restart(row)),
                starts: Startable::Suspended,
            };
            self.registry_call(Caller::Family, agent, Op::Resume(Box::new(resume)), out);
        }
    }

    /// Leaves the gone process's row live with no process: cause suspended,
    /// phase idle, since a provider's exit can leave it starting, and
    /// caught up, since nothing more comes until it is resumed. The
    /// provider subagents its process ran and its journal never ended (a
    /// reboot killed it first) end now, with the cause its row would have
    /// taken without the experiment: none runs without its host's process.
    pub(super) fn mark_suspended(
        &mut self,
        agent: AgentId,
        ended: &Ended,
        out: &mut Vec<Output>,
    ) -> Result<(), StoreError> {
        let key = self.own_key(agent);
        let Some(mut row) = self.store.agent(&key)? else {
            return Ok(());
        };
        let own_cause = row.exit_cause != ExitCause::Unspecified as i32
            && row.exit_cause != ExitCause::Suspended as i32;
        let host_end = if own_cause {
            row.exit()
        } else {
            let cause = match ended {
                Ended::Away => ExitCause::EndedWhileAway,
                _ => ExitCause::EndedUnexpectedly,
            };
            wire::IncarnationEnd {
                cause: cause as i32,
                detail: None,
                ..Default::default()
            }
        };
        let subagents = self.subagents_ending_with(&key, &host_end)?;
        if !subagents.is_empty() {
            let ended = self.store.put_agents(&subagents)?;
            self.publish_turns(ended, out)?;
            self.subagents_ended_with_host(&key, &subagents, out)?;
        }
        self.asks_on(&mut row, true)?;
        if row.phase() != wire::Phase::Idle {
            self.store
                .set_phase(&key, wire::Phase::Idle, self.timers.now_ms as i64)?;
        }
        if row.exit_cause != ExitCause::Suspended as i32 {
            row.set_exit(&ended_as(ExitCause::Suspended));
            self.put_own_row(&row, out)?;
        } else {
            self.publish_row(&key, out)?;
        }
        self.drop_journal_agent(agent, out);
        Ok(())
    }

    /// Marks the gone process's row exited as stopped, whatever cause its
    /// journal ended with, and caught up.
    pub(super) fn mark_stopped(
        &mut self,
        agent: AgentId,
        out: &mut Vec<Output>,
    ) -> Result<(), StoreError> {
        let key = self.own_key(agent);
        let Some(mut row) = self.store.agent(&key)? else {
            return Ok(());
        };
        let stopped = ended_as(ExitCause::Stopped);
        row.set_exit(&stopped);
        self.record_exit(row, stopped, out)?;
        self.drop_journal_agent(agent, out);
        Ok(())
    }

    /// Whether the agent's row is live with no process: suspended, or left
    /// so by a restart of the machine. A message resumes it, and a stop
    /// marks it exited.
    pub(crate) fn suspended(&self, agent: AgentId, row: &AgentRow) -> bool {
        row.lifecycle == Lifecycle::Live as i32
            && row.exit_cause == ExitCause::Suspended as i32
            && !self.families.processes.contains_key(&agent)
    }

    /// Whether a resume of the agents `starts` names starts this one.
    pub(super) fn may_start(&self, starts: Startable, agent: AgentId, row: &AgentRow) -> bool {
        match starts {
            Startable::Any => true,
            Startable::Suspended => self.suspended(agent, row),
            Startable::LeftBehind => self.suspended(agent, row) || was_left_behind(row),
            Startable::Asking => row.approvals.iter().any(|asked| !asked.waiting.is_empty()),
        }
    }

    /// Marks a suspended agent exited as stopped: it has no process to stop.
    /// Its children follow it as they follow any exit.
    pub(super) fn stop_suspended(
        &mut self,
        agent: AgentId,
        out: &mut Vec<Output>,
    ) -> Result<(), StoreError> {
        let Some(mut row) = self.store.agent(&self.own_key(agent))? else {
            return Ok(());
        };
        if !self.suspended(agent, &row) {
            return Ok(());
        }
        let stopped = ended_as(ExitCause::Stopped);
        row.set_exit(&stopped);
        self.record_exit(row, stopped, out)
    }

    /// The daemon has been asked to stop: it records no more exits from here on.
    pub(crate) fn daemon_stopping(&mut self) {
        self.families.stopping = true;
    }

    /// Whether the agent's causeless end waits out its grace first; arms it
    /// when it begins.
    pub(super) fn awaits_grace(
        &mut self,
        agent: AgentId,
        ended: &Ended,
        row: Option<&AgentRow>,
        out: &mut Vec<Output>,
    ) -> bool {
        let starting = self.doing(agent) == Some(&Doing::Starting);
        let Some(process) = self.families.processes.get_mut(&agent) else {
            return false;
        };
        if let Some(over) = process.grace {
            return !over;
        }
        // The grace only defers the end to the next start, should the daemon
        // be stopped meanwhile, which decides as for an agent that ended
        // while it was away.
        let causeless =
            row.is_some_and(|row| row.lifecycle == Lifecycle::Live as i32 && shutdown_like(row));
        // A stop the daemon asked for, or a start that failed, is no news
        // a shutdown could get ahead of.
        if *ended != Ended::Exited || process.stopping.is_some() || starting || !causeless {
            return false;
        }
        process.grace = Some(false);
        self.arm_after(TimerId::Grace(agent), CAUSELESS_GRACE_MS, out);
        true
    }

    /// What the gone process leaves its row as. A row its journal left
    /// suspended stays so, with the experiment on or not. After a restart
    /// of the machine, under the experiment, an agent whose journal gives
    /// no cause ended with the machine: idle, it is suspended; in a turn,
    /// it is continued.
    pub(super) fn gone(&self, ended: &Ended, process: &Process, row: Option<&AgentRow>) -> Gone {
        let live = row.filter(|row| row.lifecycle == Lifecycle::Live as i32);
        let restarted = *ended == Ended::Away && self.options.rebooted;
        // One the person closed was on its way out; it has no turn to carry
        // on and nothing may wake it: a restart that came between the close
        // and the end of a suspension it met leaves it so.
        if let Some(row) = live
            && row.is_closed()
            && (row.exit_cause == ExitCause::Suspended as i32 || restarted && shutdown_like(row))
        {
            return Gone::Stopped;
        }
        if live.is_some_and(|row| row.exit_cause == ExitCause::Suspended as i32) {
            return Gone::Suspended;
        }
        // The provider's own end can come first in a shutdown, its journal
        // then saying it was signalled, or that it quit as it was asked to:
        // with the machine restarted since, that is the shutdown. An agent
        // whose conversation no new process can reopen ended for good with
        // it, as any end of its process does: suspending it would offer a
        // resume that cannot happen.
        if restarted
            && let Some(row) = live
            && shutdown_like(row)
            && reopens(row)
        {
            // A provider subagent still running is its work under way, as
            // a turn is.
            let runs_subagents = self.store.agents_of_parent(&row.agent).is_ok_and(|rows| {
                rows.iter()
                    .any(|sub| sub.native.is_some() && sub.lifecycle == Lifecycle::Live as i32)
            });
            let has_a_turn = row.phase() != wire::Phase::Idle || runs_subagents;
            let does = row.approvals.iter().any(|asked| !asked.doing.is_empty());
            return match (has_a_turn, does) {
                (true, _) => Gone::Continued,
                (false, true) => Gone::CutOff,
                (false, false) => Gone::Suspended,
            };
        }
        // Unless the journal, now read to its end, said why.
        let (cause, detail, if_live) = match ended {
            Ended::Exited if process.stopping == Some(Stopping::Kill) => {
                (ExitCause::Killed, None, false)
            }
            Ended::Exited => (ExitCause::EndedUnexpectedly, None, false),
            Ended::CouldNotStart(words) => (
                ExitCause::CouldNotStart,
                Some(format!("the agent process: {words}")),
                false,
            ),
            Ended::Away => (ExitCause::EndedWhileAway, None, true),
            // A create the daemon before was making a workspace for when it
            // went: nothing of its process was ever written.
            Ended::NoDirectory if row.is_some_and(|row| self.row_was_creating(row)) => (
                ExitCause::CouldNotStart,
                Some("its workspace was being made when the daemon restarted".to_owned()),
                true,
            ),
            Ended::NoDirectory => (
                ExitCause::DirectoryFailed,
                Some("it is gone".to_owned()),
                true,
            ),
        };
        Gone::Exited {
            fallback: wire::IncarnationEnd {
                cause: cause as i32,
                detail,
                ..Default::default()
            },
            if_live,
        }
    }

    /// The operation that waited on the gone process goes on.
    pub(super) fn after_gone(&mut self, agent: AgentId, ended: Ended, out: &mut Vec<Output>) {
        match self.doing(agent).cloned() {
            Some(Doing::Starting) => {
                out.push(Output::CancelTimer {
                    id: TimerId::Start(agent),
                });
                let outcome = match ended {
                    Ended::CouldNotStart(words) => Err(Refusal::CouldNotStart(words)),
                    _ => self.row_outcome(agent),
                };
                self.finish(agent, outcome, out);
            }
            Some(Doing::AwaitExit { resume }) => {
                out.push(Output::CancelTimer {
                    id: TimerId::Exit(agent),
                });
                let doing = self.await_unlock(resume, out);
                self.set_doing(agent, doing);
            }
            Some(Doing::Ending { then, .. }) => {
                out.push(Output::CancelTimer {
                    id: TimerId::Exit(agent),
                });
                match then {
                    Then::Answer => {
                        // A stop asked of a process that went its own way,
                        // suspending as it was asked, still stops it.
                        if let Err(error) = self.stop_suspended(agent, out) {
                            tracing::warn!(agent = %crate::hex(&agent.0), %error, "marking a suspended agent stopped failed");
                        }
                        let outcome = self.row_outcome(agent);
                        self.finish(agent, outcome, out);
                    }
                    Then::Delete { discard } => match self.remove_agent(agent, discard, out) {
                        Ok(Some(doing)) => self.set_doing(agent, doing),
                        Ok(None) => self.finish(agent, Ok(None), out),
                        Err(refusal) => self.finish(agent, Err(refusal), out),
                    },
                }
            }
            Some(
                Doing::Planning { .. }
                | Doing::Making { .. }
                | Doing::AwaitLaunch { .. }
                | Doing::AwaitUnlock { .. }
                | Doing::AwaitSpec { .. }
                | Doing::Removing { .. }
                | Doing::StoppingSubagent { .. },
            )
            | None => {}
        }
    }

    /// A registry timer fired.
    pub(crate) fn registry_timer(&mut self, id: TimerId, out: &mut Vec<Output>) {
        match id {
            TimerId::Start(agent) => {
                if self.doing(agent) == Some(&Doing::Starting) {
                    let job = self.pending.mint();
                    out.push(Output::Job {
                        id: job,
                        op: Job::KillAgent { agent },
                    });
                    self.finish(agent, Err(Refusal::StartTimeout), out);
                }
            }
            TimerId::Exit(agent) => match self.doing(agent).cloned() {
                // Past the deadline the stop becomes a kill.
                Some(Doing::Ending {
                    phase: Phase::Asked,
                    then,
                }) => {
                    let doing = self.ask_kill(agent, then, out);
                    self.set_doing(agent, doing);
                }
                Some(Doing::Ending {
                    phase: Phase::KillAsked,
                    then,
                }) => {
                    let job = self.pending.mint();
                    out.push(Output::Job {
                        id: job,
                        op: Job::KillAgent { agent },
                    });
                    self.set_doing(
                        agent,
                        Doing::Ending {
                            phase: Phase::Killing { job: Some(job) },
                            then,
                        },
                    );
                }
                Some(Doing::Ending {
                    phase: Phase::Killing { job: None },
                    then,
                }) => self.stop_timed_out(agent, then, out),
                Some(Doing::AwaitExit { .. }) => self.finish(agent, Err(Refusal::StillLocked), out),
                Some(Doing::StoppingSubagent {
                    filing,
                    filed_at_ms,
                }) => self.subagent_stop_timed_out(agent, filing, filed_at_ms, out),
                _ => {}
            },
            TimerId::Grace(agent) => {
                if let Some(process) = self.families.processes.get_mut(&agent)
                    && process.grace == Some(false)
                {
                    process.grace = Some(true);
                    self.journal_read(agent, out);
                }
            }
            _ => {}
        }
    }

    pub(super) fn stop_timed_out(&mut self, agent: AgentId, then: Then, out: &mut Vec<Output>) {
        if matches!(then, Then::Delete { .. }) {
            let key = self.own_key(agent);
            self.unmute_published(&key, out);
        }
        self.finish(agent, Err(Refusal::StopTimeout), out);
    }

    /// A registry job finished. Returns whether one waited on it.
    pub(crate) fn registry_job(
        &mut self,
        job: JobId,
        result: JobResult,
        out: &mut Vec<Output>,
    ) -> bool {
        let Some((agent, doing)) = self.families.lanes.iter().find_map(|(agent, lane)| {
            let doing = &lane.current.as_ref()?.doing;
            let waits = match doing {
                Doing::Planning { job: waiting, .. }
                | Doing::AwaitUnlock { job: waiting, .. }
                | Doing::AwaitSpec { job: waiting, .. }
                | Doing::Removing { job: waiting } => *waiting == job,
                Doing::Ending {
                    phase: Phase::Killing { job: Some(waiting) },
                    ..
                } => *waiting == job,
                _ => false,
            };
            waits.then(|| (*agent, doing.clone()))
        }) else {
            return false;
        };
        match doing {
            Doing::Planning {
                create,
                name,
                taken,
                ..
            } => self.workspace_planned(agent, create, name, taken, result, out),
            Doing::AwaitUnlock { resume, .. } => match result {
                JobResult::Done => match self.ask_spec(resume, out) {
                    Ok(doing) => self.set_doing(agent, doing),
                    Err(error) => self.finish(agent, Err(error.into()), out),
                },
                _ => self.finish(agent, Err(Refusal::StillLocked), out),
            },
            Doing::AwaitSpec { resume, .. } => match result {
                JobResult::Spec(spec) => match self.resume_unlocked(&resume, spec.map(|s| *s), out)
                {
                    Ok(doing) => self.set_doing(agent, doing),
                    Err(refusal) => self.finish(agent, Err(refusal), out),
                },
                JobResult::Refused(error) => self.finish(agent, Err(Refusal::Spec(error)), out),
                JobResult::Failed(words) => {
                    self.finish(agent, Err(Refusal::CouldNotStart(words)), out)
                }
                other => self.finish(
                    agent,
                    Err(Refusal::CouldNotStart(format!("{other:?}"))),
                    out,
                ),
            },
            Doing::Ending { then, .. } => match result {
                JobResult::Done => {
                    self.arm_after(TimerId::Exit(agent), KILL_PATIENCE_MS, out);
                    self.set_doing(
                        agent,
                        Doing::Ending {
                            phase: Phase::Killing { job: None },
                            then,
                        },
                    );
                }
                _ => self.stop_timed_out(agent, then, out),
            },
            Doing::Removing { .. } => {
                let key = self.own_key(agent);
                self.answers.unmute(&key);
                let outcome = match result {
                    JobResult::Done => {
                        self.forget_draft(&agent.0);
                        Ok(None)
                    }
                    other => Err(Refusal::Directory(format!("{other:?}"))),
                };
                self.finish(agent, outcome, out);
            }
            Doing::Starting
            | Doing::Making { .. }
            | Doing::AwaitLaunch { .. }
            | Doing::AwaitExit { .. }
            | Doing::StoppingSubagent { .. } => {}
        }
        true
    }

    /// The start's sweep has reported every agent it found: the children
    /// waiting to follow their parents do.
    pub(crate) fn swept(&mut self, out: &mut Vec<Output>) {
        self.families.swept = true;
        self.resolve_members(out);
        for (child, says) in std::mem::take(&mut self.families.held) {
            self.follow(child, says, out);
        }
    }

    pub(crate) fn doing(&self, agent: AgentId) -> Option<&Doing> {
        Some(&self.families.lanes.get(&agent)?.current.as_ref()?.doing)
    }

    pub(super) fn set_doing(&mut self, agent: AgentId, doing: Doing) {
        if let Some(operation) = self
            .families
            .lanes
            .get_mut(&agent)
            .and_then(|lane| lane.current.as_mut())
        {
            operation.doing = doing;
        }
    }
}
