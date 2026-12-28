mod suspension;

use store::Sqlite;

use super::*;
use crate::payload::ClientRequest;
use crate::{Input, StartOptions};

const OWN: [u8; 16] = *b"own-host-0000000";
const PARENT: AgentId = AgentId(*b"parent-000000000");
const CHILD: AgentId = AgentId(*b"child-0000000000");
const OTHER: AgentId = AgentId(*b"other-0000000000");

struct Rig {
    daemon: Daemon,
    next_call: u64,
    _dir: tempfile::TempDir,
}

fn rig() -> Rig {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let daemon = Daemon::new(
        Sqlite::open_in_memory(OWN).expect("a store opens"),
        StartOptions {
            generation: 1,
            agents: dir.path().to_path_buf(),
            budget: crate::StepBudget::UNLIMITED,
            ..StartOptions::default()
        },
    );
    let mut rig = Rig {
        daemon,
        next_call: 0,
        _dir: dir,
    };
    rig.step(Input::Swept);
    rig
}

impl Rig {
    fn step(&mut self, input: Input) -> Vec<Output> {
        let mut out = Vec::new();
        crate::ingest::step_with_journals(&mut self.daemon, input, &mut out);
        out
    }

    fn call(&mut self, request: ClientRequest) -> (CallId, Vec<Output>) {
        self.next_call += 1;
        let call = CallId(self.next_call);
        (call, self.step(Input::ClientCall { call, request }))
    }

    fn row(&self, agent: AgentId) -> Option<AgentRow> {
        self.daemon
            .store
            .agent(&self.daemon.own_key(agent))
            .unwrap()
    }

    /// Creates `agent` under `parent` and has its process say Hello.
    fn live(&mut self, agent: AgentId, name: &str, parent: Option<AgentId>) {
        let (call, out) = self.call(create(agent, name, parent));
        assert!(out.contains(&Output::DialAgent { agent }), "{out:?}");
        let out = self.step(Input::AgentHello { agent });
        assert!(answer_of(&out, call).is_some(), "{out:?}");
    }
}

/// A rig with `rebooted` as the start found it; the sweep not yet reported.
fn suspension_rig(rebooted: bool) -> Rig {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let store = Sqlite::open_in_memory(OWN).expect("a store opens");
    let daemon = Daemon::new(
        store,
        StartOptions {
            generation: 1,
            agents: dir.path().to_path_buf(),
            rebooted,
            budget: crate::StepBudget::UNLIMITED,
            ..StartOptions::default()
        },
    );
    Rig {
        daemon,
        next_call: 0,
        _dir: dir,
    }
}

impl Rig {
    /// The agent's process exits as suspended: its journal's last step
    /// put the cause on the row, as a commit does, then it is gone.
    fn suspend(&mut self, agent: AgentId) -> Vec<Output> {
        let mut row = self.row(agent).unwrap();
        row.exit_cause = ExitCause::Suspended as i32;
        row.status.phase = wire::Phase::Starting as i32;
        self.daemon.store.put_agent(&row).unwrap();
        self.step(Input::ControlClosed {
            agent,
            ended: Ended::Exited,
        })
    }

    /// An own row as a store left it: no process, nothing under way.
    fn left(&mut self, agent: AgentId, phase: wire::Phase, cause: ExitCause) {
        let mut row = AgentRow::new(self.daemon.own_key(agent), wire::Kind::Codex, "/src");
        row.incarnation = 1;
        row.status.phase = phase as i32;
        row.exit_cause = cause as i32;
        // Its last snapshot, which says its program can reopen it.
        row.snapshot = Some(wire::Snapshot {
            kind: wire::Kind::Codex as i32,
            status: wire::AgentStatus::in_phase(phase),
            capabilities: Some(Box::new(wire::AgentCapabilities::codex())),
            ..wire::Snapshot::default()
        });
        self.daemon.store.put_agent(&row).unwrap();
    }

    /// Runs a resume the outputs began through its jobs, to the start of
    /// `incarnation`; returns the bootstrap the spec was asked with.
    fn resume_through(&mut self, out: &[Output], incarnation: u32) -> Option<wire::Bootstrap> {
        let Some((unlock, Job::AwaitUnlocked { agent, .. })) = job_of(out) else {
            panic!("the resume waits for the directory: {out:?}");
        };
        let unlocked = self.step(Input::JobDone {
            job: unlock,
            result: JobResult::Done,
        });
        let Some((spec, Job::NextSpec { bootstrap, .. })) = job_of(&unlocked) else {
            panic!("the spec is asked for: {unlocked:?}");
        };
        self.step(Input::JobDone {
            job: spec,
            result: JobResult::Spec(Some(Box::new(AgentSpec {
                agent_id: agent.0.to_vec(),
                kind: wire::Kind::Codex as i32,
                incarnation,
                ..AgentSpec::default()
            }))),
        });
        bootstrap
    }
}

fn create(agent: AgentId, name: &str, parent: Option<AgentId>) -> ClientRequest {
    ClientRequest::CreateAgent(Box::new(Create {
        parent_incarnation: u32::from(parent.is_some()),
        started_by: None,
        agent,
        folder: "/src".into(),
        given: Some(name.into()),
        branches: BTreeSet::new(),
        new_worktree: None,
        workspace: None,
        recent: None,
        spec: AgentSpec {
            agent_id: agent.0.to_vec(),
            kind: wire::Kind::Codex as i32,
            parent: parent.map(|parent| wire::AgentRef {
                host_id: OWN.to_vec(),
                agent_id: parent.0.to_vec(),
            }),
            ..AgentSpec::default()
        },
    }))
}

/// The row a call was answered with.
fn answer_of(out: &[Output], to: CallId) -> Option<Agent> {
    out.iter().find_map(|output| match output {
        Output::Answer {
            call,
            response: Response::Agent(agent),
        } if *call == to => Some(*agent.clone()),
        _ => None,
    })
}

fn refusal_of(out: &[Output], to: CallId) -> Option<Refusal> {
    out.iter().find_map(|output| match output {
        Output::EndCall {
            call,
            status: Status::Failed(CallError::Registry(refusal)),
        } if *call == to => Some(refusal.clone()),
        _ => None,
    })
}

fn job_of(out: &[Output]) -> Option<(JobId, Job)> {
    out.iter().find_map(|output| match output {
        Output::Job { id, op } => Some((*id, op.clone())),
        _ => None,
    })
}

fn stops(out: &[Output], agent: AgentId) -> Vec<bool> {
    out.iter()
        .filter_map(|output| match output {
            Output::WriteControl {
                agent: to,
                frame:
                    CtlFrame {
                        of: Some(ctl_frame::Of::Stop(stop)),
                    },
            } if *to == agent => Some(stop.kill),
            _ => None,
        })
        .collect()
}

/// The child's row keeps the newest incarnation of its parent heard
/// from the parent itself: another agent's call never moves it, and an
/// older one never lowers it.
#[test]
fn a_child_records_only_its_parents_newest_incarnation_heard_from_it() {
    let mut rig = rig();
    rig.live(PARENT, "lead", None);
    rig.live(OTHER, "other", None);
    rig.live(CHILD, "helper", Some(PARENT));
    assert_eq!(
        rig.row(CHILD).unwrap().parent_incarnation,
        1,
        "from the create"
    );
    let heard = |caller: AgentId, incarnation| ClientRequest::HeardFromCaller {
        agent: CHILD,
        caller: (crate::HostId(OWN), caller),
        incarnation,
    };
    for (caller, incarnation, kept) in [(OTHER, 5, 1), (PARENT, 3, 3), (PARENT, 2, 3)] {
        let (call, out) = rig.call(heard(caller, incarnation));
        assert!(
            out.contains(&Output::EndCall {
                call,
                status: Status::Ok
            }),
            "{out:?}"
        );
        assert_eq!(rig.row(CHILD).unwrap().parent_incarnation, kept);
    }
}

/// Word of a far parent's exit stops a child that last heard from that
/// incarnation or an earlier one, and not one a later incarnation has
/// engaged since: the word came late.
#[test]
fn a_far_parents_exit_stops_only_a_child_engaged_no_later_than_it() {
    const FAR: [u8; 16] = *b"far-host-0000000";
    for (heard, stopped) in [(1, true), (2, false)] {
        let mut rig = rig();
        let (call, out) = rig.call(ClientRequest::CreateAgent(Box::new(Create {
            parent_incarnation: heard,
            started_by: None,
            agent: CHILD,
            folder: "/src".into(),
            given: Some("helper".into()),
            branches: BTreeSet::new(),
            new_worktree: None,
            workspace: None,
            recent: None,
            spec: AgentSpec {
                agent_id: CHILD.0.to_vec(),
                kind: wire::Kind::Codex as i32,
                parent: Some(wire::AgentRef {
                    host_id: FAR.to_vec(),
                    agent_id: PARENT.0.to_vec(),
                }),
                ..AgentSpec::default()
            },
        })));
        assert!(out.contains(&Output::DialAgent { agent: CHILD }), "{out:?}");
        let out = rig.step(Input::AgentHello { agent: CHILD });
        assert!(answer_of(&out, call).is_some(), "{out:?}");
        let parent = AgentKey::new(FAR.to_vec(), PARENT.0.to_vec());
        let mut row = AgentRow::new(parent.clone(), wire::Kind::Codex, "/src");
        row.lifecycle = Lifecycle::Exited as i32;
        row.incarnation = 1;
        rig.daemon.store.put_agent(&row).unwrap();
        let mut out = Vec::new();
        rig.daemon
            .parent_changed(&parent, ParentSays::Exited, &mut out)
            .unwrap();
        assert_eq!(
            !stops(&out, CHILD).is_empty(),
            stopped,
            "heard from {heard}: {out:?}"
        );
    }
}

#[test]
fn closing_a_parent_files_it_and_its_child_and_stops_both() {
    let mut rig = rig();
    rig.live(PARENT, "lead", None);
    rig.live(CHILD, "helper", Some(PARENT));
    let (call, out) = rig.call(ClientRequest::SetFiling {
        agent: PARENT,
        filing: Filing::Closed,
    });
    assert!(rig.row(PARENT).unwrap().is_closed());
    assert!(rig.row(CHILD).unwrap().is_closed(), "{out:?}");
    assert_eq!(stops(&out, PARENT), [false], "{out:?}");
    assert_eq!(stops(&out, CHILD), [false], "{out:?}");
    assert!(answer_of(&out, call).is_none(), "answered once it ended");
    let gone = rig.step(Input::ControlClosed {
        agent: PARENT,
        ended: Ended::Exited,
    });
    let row = answer_of(&gone, call).expect("the settle is answered with its row");
    assert_eq!(
        (row.lifecycle(), row.filing()),
        (Lifecycle::Exited, wire::Filing::Closed)
    );
}

impl Rig {
    /// The agent's row says that it waits for its person, may read a website
    /// and has something being done.
    fn asks(&mut self, agent: AgentId) {
        let one = |id: u8| wire::ApprovalRequest {
            request_id: vec![id; 16],
            ..Default::default()
        };
        let asked = wire::AgentApprovals {
            waiting: vec![one(1)],
            doing: vec![one(2)],
            reading: vec![wire::OpenWebsite::default()],
        };
        let key = self.daemon.own_key(agent);
        self.daemon.store.set_approvals(&key, Some(&asked)).unwrap();
    }

    fn ends(&mut self, agent: AgentId, cause: ExitCause) -> Vec<Output> {
        let mut row = self.row(agent).unwrap();
        row.exit_cause = cause as i32;
        self.daemon.store.put_agent(&row).unwrap();
        let mut out = self.step(Input::ControlClosed {
            agent,
            ended: Ended::Exited,
        });
        // An end that a shutdown may have caused is judged a moment later.
        let id = TimerId::Grace(agent);
        let waits =
            |out: &Output| matches!(out, Output::ArmTimer { id: armed, .. } if *armed == id);
        if out.iter().any(waits) {
            out.extend(self.step(Input::Timer { id }));
        }
        out
    }

    /// How many requests its row says wait, once none is being done and
    /// nothing is open.
    fn waiting(&self, agent: AgentId) -> usize {
        let said = self.row(agent).unwrap().approvals.unwrap_or_default();
        assert_eq!((said.doing.len(), said.reading.len()), (0, 0));
        said.waiting.len()
    }

    /// Its person's answer comes, and whether it starts the agent.
    fn answered(&mut self, agent: AgentId) -> bool {
        let resume = Resume {
            agent,
            bootstrap: None,
            starts: Startable::Asking,
        };
        let (call, out) = self.call(ClientRequest::ResumeAgent(Box::new(resume)));
        match refusal_of(&out, call) {
            None => true,
            Some(why) => {
                assert_eq!(why, Refusal::NotSuspended);
                false
            }
        }
    }
}

/// The keys go with an agent's process, and so does what was done with them.
/// What waits stays for an answer to start an agent again that nobody meant to
/// end, and for no other: that of one that was stopped starts nothing.
#[test]
fn an_agents_requests_outlast_its_process_where_an_answer_may_start_it() {
    use ExitCause::*;
    let kept = [
        Suspended,
        EndedUnexpectedly,
        DaemonLost,
        ProviderExited,
        Quit,
    ];
    for cause in [kept.as_slice(), &[Stopped, Killed, Finished]].concat() {
        let mut rig = rig();
        rig.live(PARENT, "lead", None);
        rig.asks(PARENT);
        rig.ends(PARENT, cause);
        let stays = kept.contains(&cause);
        assert_eq!(rig.waiting(PARENT), usize::from(stays), "{cause:?}");
        assert_eq!(rig.answered(PARENT), stays, "{cause:?}");
    }
}

/// A subagent's end is its parent's to hear, and the end of what it asked. It
/// goes on only where it was suspended, and its parent with it.
#[test]
fn a_subagents_requests_end_with_it() {
    use ExitCause::*;
    for cause in [Suspended, Stopped, Finished, EndedUnexpectedly, DaemonLost] {
        let mut rig = rig();
        rig.live(PARENT, "lead", None);
        rig.live(CHILD, "helper", Some(PARENT));
        rig.asks(CHILD);
        rig.ends(CHILD, cause);
        let stays = cause == Suspended;
        assert_eq!(rig.waiting(CHILD), usize::from(stays), "{cause:?}");
        assert_eq!(rig.answered(CHILD), stays, "{cause:?}");
    }
}

/// Settling, by itself or with its parent, and its parent's end each take back
/// what a suspended subagent waits for.
#[test]
fn a_suspended_subagent_waits_no_longer_than_its_parent_wants_it() {
    let settles = |agent| ClientRequest::SetFiling {
        agent,
        filing: Filing::Closed,
    };
    for ends in [Some(settles(CHILD)), Some(settles(PARENT)), None] {
        let mut rig = rig();
        rig.live(PARENT, "lead", None);
        rig.live(CHILD, "helper", Some(PARENT));
        rig.asks(CHILD);
        rig.ends(CHILD, ExitCause::Suspended);
        assert_eq!(rig.waiting(CHILD), 1);
        match ends {
            Some(request) => drop(rig.call(request)),
            None => drop(rig.ends(PARENT, ExitCause::Stopped)),
        }
        assert_eq!(rig.waiting(CHILD), 0);
        assert!(!rig.answered(CHILD), "a late answer starts nothing");
    }
}

/// One with a process has to hear it, so that it doesn't go on waiting. One
/// that has suspended would have to be started for that.
#[test]
fn requests_are_taken_back_here_only_from_an_agent_that_hears_nothing() {
    let take = || ClientRequest::TakeBackRequests { agent: PARENT };
    let mut rig = rig();
    rig.live(PARENT, "lead", None);
    rig.asks(PARENT);
    let (call, out) = rig.call(take());
    assert_eq!(refusal_of(&out, call), Some(Refusal::Live));
    rig.ends(PARENT, ExitCause::Suspended);
    assert_eq!(rig.waiting(PARENT), 1);
    let (call, out) = rig.call(take());
    assert_eq!(refusal_of(&out, call), None);
    assert_eq!(rig.waiting(PARENT), 0);

    let mut rig = self::rig();
    rig.live(PARENT, "lead", None);
    rig.asks(PARENT);
    let mut row = rig.row(PARENT).unwrap();
    row.exit_cause = ExitCause::Suspended as i32;
    rig.daemon.store.put_agent(&row).unwrap();
    let (call, out) = rig.call(take());
    assert_eq!(refusal_of(&out, call), None, "its process is still going");
    assert_eq!(rig.waiting(PARENT), 0);
}

#[test]
fn only_an_agent_with_no_parent_is_pinned_and_a_pin_stops_nothing() {
    let mut rig = rig();
    rig.live(PARENT, "lead", None);
    rig.live(CHILD, "helper", Some(PARENT));
    let (call, out) = rig.call(ClientRequest::SetFiling {
        agent: CHILD,
        filing: Filing::Pinned,
    });
    assert_eq!(refusal_of(&out, call), Some(Refusal::HasParent));
    let (call, out) = rig.call(ClientRequest::SetFiling {
        agent: PARENT,
        filing: Filing::Pinned,
    });
    let row = answer_of(&out, call).expect("a pin answers at once");
    assert_eq!(row.filing(), wire::Filing::Pinned);
    assert!(stops(&out, PARENT).is_empty(), "{out:?}");
    assert_eq!(row.lifecycle(), Lifecycle::Live);
}

#[test]
fn a_resume_files_a_closed_agent_active_again() {
    let mut rig = rig();
    rig.live(PARENT, "lead", None);
    rig.call(ClientRequest::SetFiling {
        agent: PARENT,
        filing: Filing::Closed,
    });
    rig.step(Input::ControlClosed {
        agent: PARENT,
        ended: Ended::Exited,
    });
    assert!(rig.row(PARENT).unwrap().is_closed());
    let (_, out) = rig.call(ClientRequest::ResumeAgent(Box::new(Resume {
        agent: PARENT,
        bootstrap: None,
        starts: Startable::Any,
    })));
    let Some((unlock, Job::AwaitUnlocked { .. })) = job_of(&out) else {
        panic!("the resume waits for the directory: {out:?}");
    };
    let unlocked = rig.step(Input::JobDone {
        job: unlock,
        result: JobResult::Done,
    });
    let Some((spec, Job::NextSpec { .. })) = job_of(&unlocked) else {
        panic!("the spec is asked for: {unlocked:?}");
    };
    rig.step(Input::JobDone {
        job: spec,
        result: JobResult::Spec(Some(Box::new(AgentSpec {
            agent_id: PARENT.0.to_vec(),
            kind: wire::Kind::Codex as i32,
            incarnation: 2,
            ..AgentSpec::default()
        }))),
    });
    let row = rig.row(PARENT).unwrap();
    assert_eq!(
        (row.lifecycle, row.filing),
        (Lifecycle::Live as i32, wire::Filing::Open as i32)
    );
}

#[test]
fn an_agent_that_ended_holds_no_journal_file_open() {
    let mut rig = rig();
    rig.live(PARENT, "lead", None);
    let mut journal =
        journal::Writer::open(rig.daemon.journal_dir(PARENT), 1 << 20).expect("the journal opens");
    journal
        .append(&wire::Step::default())
        .expect("a frame is written");
    let out = rig.step(Input::ControlClosed {
        agent: PARENT,
        ended: Ended::Exited,
    });
    assert!(out.iter().any(|output| matches!(
        output,
        Output::ArmTimer {
            id: TimerId::Grace(PARENT),
            ..
        }
    )));
    let out = rig.step(Input::Timer {
        id: TimerId::Grace(PARENT),
    });
    assert!(
        out.contains(&Output::CloseJournalReader { agent: PARENT }),
        "an ended agent asks the driver to close its journal reader: {out:?}"
    );
}

/// A resume issued while the process is still on its way out builds
/// its spec only once the exit is recorded, from the snapshot the
/// journal's tail left, so it carries the settings the agent last ran
/// with.
#[test]
fn a_resume_behind_a_stop_asks_for_its_spec_from_the_snapshot_the_exit_committed() {
    let mut rig = rig();
    rig.live(PARENT, "lead", None);
    let mut journal =
        journal::Writer::open(rig.daemon.journal_dir(PARENT), 1 << 20).expect("the journal opens");
    let mut said = |body: &[u8]| {
        journal
            .append(&wire::Step {
                snapshot: Some(wire::Snapshot {
                    kind: wire::Kind::Codex as i32,
                    body: body.to_vec(),
                    ..wire::Snapshot::default()
                }),
                ..wire::Step::default()
            })
            .expect("a frame is written");
    };
    said(b"model a");
    rig.step(Input::Nudge { agent: PARENT });

    rig.call(ClientRequest::SetFiling {
        agent: PARENT,
        filing: Filing::Closed,
    });
    let (resume, out) = rig.call(ClientRequest::ResumeAgent(Box::new(Resume {
        agent: PARENT,
        bootstrap: None,
        starts: Startable::Any,
    })));
    assert_eq!(job_of(&out), None, "it waits behind the stop: {out:?}");
    // The last snapshot is written as the agent ends, and read with the
    // rest of its journal at the exit.
    said(b"model b");
    let gone = rig.step(Input::ControlClosed {
        agent: PARENT,
        ended: Ended::Exited,
    });
    let Some((unlock, Job::AwaitUnlocked { .. })) = job_of(&gone) else {
        panic!("the resume waits for the directory: {gone:?}");
    };
    let unlocked = rig.step(Input::JobDone {
        job: unlock,
        result: JobResult::Done,
    });
    let Some((
        spec_job,
        Job::NextSpec {
            agent: PARENT,
            snapshot,
            ..
        },
    )) = job_of(&unlocked)
    else {
        panic!("the spec is asked for once the directory is free: {unlocked:?}");
    };
    assert_eq!(
        snapshot.as_deref().map(|snapshot| snapshot.body.as_slice()),
        Some(&b"model b"[..])
    );

    let built = rig.step(Input::JobDone {
        job: spec_job,
        result: JobResult::Spec(Some(Box::new(AgentSpec {
            agent_id: PARENT.0.to_vec(),
            kind: wire::Kind::Codex as i32,
            incarnation: 2,
            ..AgentSpec::default()
        }))),
    });
    let spawned = built.iter().find_map(|output| match output {
        Output::SpawnAgent { spec, .. } => Some(spec.clone()),
        _ => None,
    });
    assert_eq!(
        spawned.map(|spec| (spec.name, spec.incarnation)),
        Some(("lead".into(), 2)),
        "{built:?}"
    );
    assert_eq!(rig.row(PARENT).unwrap().incarnation, 2);
    let hello = rig.step(Input::AgentHello { agent: PARENT });
    assert!(answer_of(&hello, resume).is_some(), "{hello:?}");
}

fn children_told(out: &[Output], agent: AgentId) -> Option<Vec<Vec<u8>>> {
    out.iter().find_map(|output| match output {
        Output::WriteControl {
            agent: to,
            frame:
                CtlFrame {
                    of: Some(ctl_frame::Of::Children(children)),
                },
        } if *to == agent => Some(
            children
                .children
                .iter()
                .map(|child| child.agent_id.clone())
                .collect(),
        ),
        _ => None,
    })
}

/// A process the daemon has just started is told nothing of children
/// it cannot have. One that says Hello with no start waiting on it was
/// found running, as a restarted daemon finds it: it is told it has
/// none, which settles a spawn its last daemon never answered.
#[test]
fn a_process_found_running_hears_its_children_even_when_it_has_none() {
    let mut rig = rig();
    let (_, out) = rig.call(create(PARENT, "lead", None));
    assert!(out.contains(&Output::DialAgent { agent: PARENT }));
    let started = rig.step(Input::AgentHello { agent: PARENT });
    assert_eq!(children_told(&started, PARENT), None, "{started:?}");

    let found = rig.step(Input::AgentHello { agent: PARENT });
    assert_eq!(children_told(&found, PARENT), Some(Vec::new()), "{found:?}");
}

#[test]
fn a_parents_exit_stops_its_live_children_here_once_the_sweep_is_done() {
    let mut rig = rig();
    rig.daemon.families.swept = false;
    rig.live(PARENT, "lead", None);
    rig.live(CHILD, "scout", Some(PARENT));

    rig.step(Input::ControlClosed {
        agent: PARENT,
        ended: Ended::Exited,
    });
    let gone = rig.step(Input::Timer {
        id: TimerId::Grace(PARENT),
    });
    assert!(stops(&gone, CHILD).is_empty(), "no stop before the sweep");
    let swept = rig.step(Input::Swept);
    assert_eq!(stops(&swept, CHILD), vec![false], "the child follows");

    let (late, out) = rig.call(create(AgentId(*b"late-00000000000"), "late", Some(PARENT)));
    assert_eq!(refusal_of(&out, late), Some(Refusal::ParentEnded(PARENT)));
}

#[test]
fn a_child_deleted_for_a_parent_whose_hosts_listing_has_not_caught_up_asks_for_a_dump() {
    let mut rig = rig();
    rig.step(Input::Swept);
    let parent = AgentKey::new(vec![9; 16], b"far-parent-00000".to_vec());
    let mut child = AgentRow::new(rig.daemon.own_key(CHILD), 1, "/src");
    child.parent = Some(parent.clone());
    rig.daemon.store.put_agent(&child).unwrap();

    // Removed for good before its host's listing caught up, as no input
    // removes another host's agent: the boundary's check names it.
    rig.daemon.touched = crate::Touched::default();
    rig.daemon.removed_for_good(&parent, &mut Vec::new());
    let violation = rig.daemon.check_step_invariants().unwrap_err();
    assert_eq!(violation.invariant, crate::DELETED_UNDER_A_STALE_LISTING);
}

#[test]
fn a_stop_and_the_delete_queued_behind_it_ending_in_one_step_ask_for_no_dump() {
    let mut rig = rig();
    rig.live(PARENT, "lead", None);
    let mut journal =
        journal::Writer::open(rig.daemon.journal_dir(PARENT), 1 << 20).expect("the journal opens");
    journal
        .append(&wire::Step {
            items: vec![wire::Item {
                key: "said".into(),
                text: "hello".into(),
                ..wire::Item::default()
            }],
            ..wire::Step::default()
        })
        .expect("a frame is written");
    rig.step(Input::Nudge { agent: PARENT });
    // A daemon that started again adopts the process.
    rig.step(Input::AgentHello { agent: PARENT });
    rig.call(ClientRequest::SetFiling {
        agent: PARENT,
        filing: Filing::Closed,
    });
    rig.call(ClientRequest::DeleteAgent {
        agent: PARENT,
        discard: false,
    });

    // The exit answers the stop, and the delete behind it removes the
    // row, all in one step.
    let gone = rig.step(Input::ControlClosed {
        agent: PARENT,
        ended: Ended::Exited,
    });
    assert!(rig.row(PARENT).is_none(), "the delete went ahead: {gone:?}");
    assert!(
        !gone
            .iter()
            .any(|output| matches!(output, Output::Dump { .. })),
        "an answer about an agent the step went on to delete was committed: {gone:?}"
    );
}
