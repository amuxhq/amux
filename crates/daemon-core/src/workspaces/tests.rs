//! Workspaces composed into the daemon core: a create in a
//! new workspace, a launch waiting for its claim, the jobs its lifecycle
//! asks for, and a restarted daemon resolving its agents again.

use std::collections::BTreeSet;

use store::{AgentKey, AgentRow, Sqlite};
use wire::{AgentSpec, Envelope, ExitCause, Lifecycle};
use workspace_core::View;

use super::*;
use crate::families::{Create, Ended};
use crate::ids::CallId;
use crate::payload::{CallError, ClientRequest, Response, Status};
use crate::{Input, StartOptions, TimerId};

const OWN: [u8; 16] = *b"own-host-0000000";
const LEAD: AgentId = AgentId(*b"lead-00000000000");
const MATE: AgentId = AgentId(*b"mate-00000000000");
const IDLE: AgentId = AgentId(*b"idle-00000000000");

struct Rig {
    daemon: Daemon,
    next_call: u64,
    _dir: tempfile::TempDir,
}

fn store() -> Sqlite {
    Sqlite::open_in_memory(OWN).expect("a store opens")
}

fn daemon(store: Sqlite, dir: &tempfile::TempDir) -> Daemon {
    Daemon::new(
        store,
        StartOptions {
            generation: 1,
            agents: dir.path().to_path_buf(),
            budget: crate::StepBudget::UNLIMITED,
            ..StartOptions::default()
        },
    )
}

/// A daemon over `store`, its start done with no workspace this host made
/// left over.
fn rig_over(store: Sqlite) -> Rig {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let mut rig = Rig {
        daemon: daemon(store, &dir),
        next_call: 0,
        _dir: dir,
    };
    let out = rig.step(Input::Swept);
    let (owned, _) = rig.job(&out, |job| matches!(job, WorkspaceJob::Owned));
    rig.done(owned, WorkspaceDone::Owned(Vec::new()));
    rig
}

fn rig() -> Rig {
    rig_over(store())
}

fn wt_tree(path: &str) -> Key {
    Key {
        kind: Kind::Wt,
        id: path.to_owned(),
    }
}

fn planned(path: &str, name: &str) -> Planned {
    Planned {
        workspace: wt_tree(path),
        plan: Plan {
            repository: "/src/shop".into(),
            name: name.into(),
            branch: name.into(),
            from: StartFrom::Checkout,
        },
        base_branch: Some("main".into()),
    }
}

fn create(agent: AgentId, name: Option<&str>, new_worktree: bool, folder: &str) -> ClientRequest {
    ClientRequest::CreateAgent(Box::new(Create {
        parent_incarnation: 0,
        started_by: None,
        agent,
        folder: folder.into(),
        given: name.map(str::to_owned),
        branches: BTreeSet::from(["main".to_owned()]),
        new_worktree: new_worktree.then_some(StartFrom::Checkout),
        workspace: None,
        recent: None,
        spec: AgentSpec {
            agent_id: agent.0.to_vec(),
            kind: wire::Kind::Codex as i32,
            ..AgentSpec::default()
        },
    }))
}

impl Rig {
    fn step(&mut self, input: Input) -> Vec<Output> {
        let mut out = Vec::new();
        crate::ingest::step_with_journals(&mut self.daemon, input, &mut out);
        let dumps: Vec<_> = out
            .iter()
            .filter(|output| matches!(output, Output::Dump { .. }))
            .collect();
        assert!(dumps.is_empty(), "no check fails: {dumps:?}");
        out
    }

    fn call(&mut self, request: ClientRequest) -> (CallId, Vec<Output>) {
        self.next_call += 1;
        let call = CallId(self.next_call);
        (call, self.step(Input::ClientCall { call, request }))
    }

    fn done(&mut self, job: JobId, done: WorkspaceDone) -> Vec<Output> {
        self.step(Input::JobDone {
            job,
            result: JobResult::Workspace(done),
        })
    }

    /// The workspace job a step asked for that `matches`.
    fn job(
        &self,
        out: &[Output],
        matches: impl Fn(&WorkspaceJob) -> bool,
    ) -> (JobId, WorkspaceJob) {
        out.iter()
            .find_map(|output| match output {
                Output::Job {
                    id,
                    op: Job::Workspace(job),
                } if matches(job) => Some((*id, job.clone())),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no such workspace job: {out:#?}"))
    }

    fn row(&self, agent: AgentId) -> Option<AgentRow> {
        self.daemon
            .store
            .agent(&AgentKey::new(OWN, agent.0))
            .unwrap()
    }

    fn view(&self, agent: AgentId) -> View {
        self.daemon
            .workspaces()
            .core()
            .view_of(member(agent))
            .expect("its workspace in the core")
    }

    /// Creates `agent` in a new wt tree at `path`, made and claimed, its
    /// process started.
    fn launched_in_new_tree(&mut self, agent: AgentId, name: &str, path: &str) {
        let (_, out) = self.call(create(agent, Some(name), true, "/src/shop"));
        let (plan, _) = self.job(&out, |job| matches!(job, WorkspaceJob::Plan { .. }));
        let out = self.done(plan, WorkspaceDone::Planned(Ok(planned(path, name))));
        let (make, _) = self.job(&out, |job| matches!(job, WorkspaceJob::Make { .. }));
        let out = self.done(
            make,
            WorkspaceDone::Made {
                workspace: wt_tree(path),
                result: Ok(()),
            },
        );
        let (claim, _) = self.job(&out, |job| matches!(job, WorkspaceJob::TakeClaim { .. }));
        let out = self.done(
            claim,
            WorkspaceDone::Claimed {
                workspace: wt_tree(path),
                result: Ok(()),
            },
        );
        assert!(spawned(&out, agent).is_some(), "{out:#?}");
    }
}

fn spawned(out: &[Output], agent: AgentId) -> Option<(AgentSpec, Option<Key>)> {
    out.iter().find_map(|output| match output {
        Output::SpawnAgent {
            spec, workspace, ..
        } if spec.agent_id == agent.0 => Some((*spec.clone(), workspace.clone())),
        _ => None,
    })
}

fn answer_of(out: &[Output], to: CallId) -> Option<wire::Agent> {
    out.iter().find_map(|output| match output {
        Output::Answer {
            call,
            response: Response::Agent(agent),
        } if *call == to => Some(*agent.clone()),
        _ => None,
    })
}

fn workspace_jobs(out: &[Output]) -> Vec<WorkspaceJob> {
    out.iter()
        .filter_map(|output| match output {
            Output::Job {
                op: Job::Workspace(job),
                ..
            } => Some(job.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_create_in_a_new_worktree_answers_with_its_row_and_starts_once_made_and_claimed() {
    let mut rig = rig();
    let (call, out) = rig.call(create(LEAD, Some("fix"), true, "/src/shop"));
    assert!(rig.row(LEAD).is_none(), "no row before the plan");
    assert!(answer_of(&out, call).is_none());
    let (plan, job) = rig.job(&out, |job| matches!(job, WorkspaceJob::Plan { .. }));
    assert_eq!(
        job,
        WorkspaceJob::Plan {
            folder: "/src/shop".into(),
            name: "fix".into(),
            from: StartFrom::Checkout,
        }
    );

    // The name's folder or branch is taken: the next free one is planned.
    let out = rig.done(
        plan,
        WorkspaceDone::Planned(Err(PlanRefusal::Taken("there".into()))),
    );
    let (plan, job) = rig.job(&out, |job| matches!(job, WorkspaceJob::Plan { .. }));
    assert!(matches!(job, WorkspaceJob::Plan { name, .. } if name == "fix-2"));
    assert!(rig.row(LEAD).is_none());

    let path = "/trees/shop/fix-2";
    let out = rig.done(plan, WorkspaceDone::Planned(Ok(planned(path, "fix-2"))));
    let answered = answer_of(&out, call).expect("answered once the row is written");
    assert_eq!(answered.folder, path, "its final folder");
    assert_eq!(answered.name, "fix-2");
    assert!(
        answered.experimental.is_empty(),
        "no experimental workspace entry on the wire"
    );
    let view = rig.view(LEAD);
    assert!(view.creating && view.made_here, "{view:?}");
    assert_eq!(view.workspace.id, path);
    assert!(
        rig.daemon
            .store
            .is_creating(&AgentKey::new(OWN, LEAD.0))
            .unwrap()
    );
    assert!(
        spawned(&out, LEAD).is_none(),
        "nothing starts before it is made"
    );
    let (make, job) = rig.job(&out, |job| matches!(job, WorkspaceJob::Make { .. }));
    assert_eq!(
        job,
        WorkspaceJob::Make {
            workspace: wt_tree(path),
            plan: planned(path, "fix-2").plan
        }
    );

    // A message meanwhile waits for the process, with no patience of its
    // own.
    rig.next_call += 1;
    let message = CallId(rig.next_call);
    let out = rig.step(Input::ClientCall {
        call: message,
        request: ClientRequest::SendMessage {
            envelope: Box::new(Envelope {
                id: b"envelope".to_vec(),
                to: Some(wire::AgentRef {
                    host_id: OWN.to_vec(),
                    agent_id: LEAD.0.to_vec(),
                }),
                ..Envelope::default()
            }),
        },
    });
    assert!(
        !out.iter().any(|output| matches!(
            output,
            Output::ArmTimer { id: TimerId::Lane(agent), .. } if *agent == LEAD
        )),
        "{out:#?}"
    );

    let out = rig.done(
        make,
        WorkspaceDone::Made {
            workspace: wt_tree(path),
            result: Ok(()),
        },
    );
    assert!(!rig.view(LEAD).creating);
    assert!(
        !rig.daemon
            .store
            .is_creating(&AgentKey::new(OWN, LEAD.0))
            .unwrap()
    );
    assert!(spawned(&out, LEAD).is_none(), "it waits for its claim");
    let (claim, _) = rig.job(&out, |job| matches!(job, WorkspaceJob::TakeClaim { .. }));

    let out = rig.done(
        claim,
        WorkspaceDone::Claimed {
            workspace: wt_tree(path),
            result: Ok(()),
        },
    );
    let (spec, workspace) = spawned(&out, LEAD).expect("it starts once claimed");
    assert_eq!(spec.folder, path);
    assert_eq!(spec.base_branch.as_deref(), Some("main"));
    assert_eq!(workspace, Some(wt_tree(path)));
    let (start, _) = rig.job(&out, |job| {
        *job == WorkspaceJob::Start {
            workspace: wt_tree(path),
        }
    });

    // The message goes to the process once it takes input.
    let out = rig.step(Input::AgentHello { agent: LEAD });
    assert!(
        out.iter().any(|output| matches!(
            output,
            Output::WriteControl { agent, frame } if *agent == LEAD
                && matches!(frame.of, Some(wire::ctl_frame::Of::AgentMessage(_)))
        )),
        "{out:#?}"
    );

    // Its last awake member gone, the claim goes; the stop waits for the
    // start it follows, then is asked for once nothing else holds the tree.
    rig.step(Input::ControlClosed {
        agent: LEAD,
        ended: Ended::Exited,
    });
    let out = rig.step(Input::Timer {
        id: crate::TimerId::Grace(LEAD),
    });
    assert_eq!(
        workspace_jobs(&out),
        vec![WorkspaceJob::ReleaseClaim {
            workspace: wt_tree(path)
        }]
    );
    let out = rig.done(
        start,
        WorkspaceDone::Started {
            workspace: wt_tree(path),
            result: Ok(()),
        },
    );
    assert_eq!(
        workspace_jobs(&out),
        vec![WorkspaceJob::StopWhenUnheld {
            workspace: wt_tree(path)
        }]
    );
}

#[test]
fn a_workspace_that_cannot_be_made_ends_its_agent_and_a_stop_meanwhile_waits_for_it() {
    let mut rig = rig();
    let (call, out) = rig.call(create(LEAD, Some("fix"), true, "/src/shop"));
    let (plan, _) = rig.job(&out, |job| matches!(job, WorkspaceJob::Plan { .. }));
    let path = "/trees/shop/fix";
    let out = rig.done(plan, WorkspaceDone::Planned(Ok(planned(path, "fix"))));
    assert!(answer_of(&out, call).is_some());
    let (make, _) = rig.job(&out, |job| matches!(job, WorkspaceJob::Make { .. }));

    let (stop, out) = rig.call(ClientRequest::KillAgent { agent: LEAD });
    assert!(
        !out.iter()
            .any(|output| matches!(output, Output::EndCall { call, .. } if *call == stop)),
        "the kill waits in the agent's lane: {out:#?}"
    );

    let out = rig.done(
        make,
        WorkspaceDone::Made {
            workspace: wt_tree(path),
            result: Err("making the wt tree: branch `fix` already exists on origin".into()),
        },
    );
    let row = rig.row(LEAD).unwrap();
    assert_eq!(row.lifecycle, Lifecycle::Exited as i32);
    assert_eq!(row.exit_cause, ExitCause::CouldNotStart as i32);
    assert!(
        row.exit_detail
            .as_deref()
            .is_some_and(|detail| detail.contains("already exists on origin")),
        "{row:?}"
    );
    assert!(spawned(&out, LEAD).is_none());
    let stopped = answer_of(&out, stop).expect("the kill is answered after the making");
    assert_eq!(stopped.lifecycle, Lifecycle::Exited as i32);
}

#[test]
fn a_plan_that_is_refused_fails_the_create_with_no_agent_made() {
    let mut rig = rig();
    let (call, out) = rig.call(create(LEAD, None, true, "/loose"));
    let (plan, _) = rig.job(&out, |job| matches!(job, WorkspaceJob::Plan { .. }));
    let refused = wire::Error {
        code: wire::ErrorCode::FailedPrecondition as i32,
        message: "starting in a new workspace: /loose is not in a git repository".into(),
        details: Vec::new(),
    };
    let out = rig.done(
        plan,
        WorkspaceDone::Planned(Err(PlanRefusal::Refused(refused.clone()))),
    );
    assert!(
        out.contains(&Output::EndCall {
            call,
            status: Status::Failed(CallError::Registry(Refusal::Worktree(refused))),
        }),
        "{out:#?}"
    );
    assert!(rig.row(LEAD).is_none());
}

#[test]
fn an_agent_in_an_existing_folder_launches_at_once_and_deleting_the_last_member_removes_what_was_made()
 {
    let mut rig = rig();
    let git = Key {
        kind: Kind::Git,
        id: "/worktrees/shop/fix".into(),
    };
    // A worktree this host made, and an agent created in it, resolved by
    // the shell as it created the agent.
    let mut request = create(MATE, Some("mate"), false, &git.id);
    if let ClientRequest::CreateAgent(create) = &mut request {
        create.workspace = Some(Resolved {
            workspace: git.clone(),
            made_here: true,
        });
    }
    let (_, out) = rig.call(request);
    let (_, workspace) = spawned(&out, MATE).expect("a worktree needs no claim");
    assert_eq!(workspace, Some(git.clone()));
    assert_eq!(rig.view(MATE).workspace.kind, Kind::Git);
    assert!(
        workspace_jobs(&out).is_empty(),
        "a worktree has no hooks: {out:#?}"
    );
    rig.step(Input::AgentHello { agent: MATE });
    rig.step(Input::ControlClosed {
        agent: MATE,
        ended: Ended::Exited,
    });
    rig.step(Input::Timer {
        id: crate::TimerId::Grace(MATE),
    });

    let (_, out) = rig.call(ClientRequest::DeleteAgent {
        agent: MATE,
        discard: false,
    });
    assert!(
        workspace_jobs(&out).contains(&WorkspaceJob::Delete {
            workspace: git.clone(),
            discard: false
        }),
        "{out:#?}"
    );
    assert!(rig.row(MATE).is_none());
}

#[test]
fn an_agent_waiting_for_its_workspaces_claim_starts_once_it_is_taken() {
    let mut rig = rig();
    let tree = wt_tree("/trees/shop/held");
    let mut request = create(MATE, Some("mate"), false, &tree.id);
    if let ClientRequest::CreateAgent(create) = &mut request {
        create.workspace = Some(Resolved {
            workspace: tree.clone(),
            made_here: false,
        });
    }
    let (_, out) = rig.call(request);
    assert!(spawned(&out, MATE).is_none(), "a wt tree is claimed first");
    let (claim, _) = rig.job(&out, |job| matches!(job, WorkspaceJob::TakeClaim { .. }));

    let out = rig.done(
        claim,
        WorkspaceDone::Claimed {
            workspace: tree.clone(),
            result: Ok(()),
        },
    );
    assert!(spawned(&out, MATE).is_some(), "{out:#?}");
}

/// Two agents created in a worktree this host made, both exited.
fn two_members(rig: &mut Rig) -> Key {
    let git = Key {
        kind: Kind::Git,
        id: "/worktrees/shop/pair".into(),
    };
    for (agent, name) in [(LEAD, "lead"), (MATE, "mate")] {
        let mut request = create(agent, Some(name), false, &git.id);
        if let ClientRequest::CreateAgent(create) = &mut request {
            create.workspace = Some(Resolved {
                workspace: git.clone(),
                made_here: true,
            });
        }
        rig.call(request);
        rig.step(Input::AgentHello { agent });
        rig.step(Input::ControlClosed {
            agent,
            ended: Ended::Exited,
        });
        rig.step(Input::Timer {
            id: crate::TimerId::Grace(agent),
        });
    }
    git
}

#[test]
fn consent_to_discard_covers_a_child_that_follows_its_parent() {
    let mut rig = rig();
    let git = two_members(&mut rig);
    let mut mate = rig.row(MATE).expect("mate's row");
    mate.parent = Some(AgentKey::new(OWN, LEAD.0));
    rig.daemon
        .store
        .put_agent(&mate)
        .expect("mate is lead's child");

    // The parent's delete agrees to discard; its child, in the same
    // workspace, follows it without saying so, as the family rule deletes
    // it: the consent covers the child's changes too.
    let mut jobs = Vec::new();
    let (_, out) = rig.call(ClientRequest::DeleteAgent {
        agent: LEAD,
        discard: true,
    });
    jobs.extend(workspace_jobs(&out));
    if rig.row(MATE).is_some() {
        let (_, out) = rig.call(ClientRequest::DeleteAgent {
            agent: MATE,
            discard: false,
        });
        jobs.extend(workspace_jobs(&out));
    }
    assert!(
        jobs.contains(&WorkspaceJob::Delete {
            workspace: git,
            discard: true
        }),
        "{jobs:#?}"
    );
}

#[test]
fn consent_to_discard_does_not_cover_another_agent_working_in_the_workspace() {
    let mut rig = rig();
    let git = two_members(&mut rig);

    // The first delete agrees to discard, but another agent, not its
    // descendant, still works in the workspace: nothing is removed, and the
    // consent was not this delete's to give.
    let (_, out) = rig.call(ClientRequest::DeleteAgent {
        agent: MATE,
        discard: true,
    });
    assert!(workspace_jobs(&out).is_empty(), "{out:#?}");
    let (_, out) = rig.call(ClientRequest::DeleteAgent {
        agent: LEAD,
        discard: false,
    });
    assert!(
        workspace_jobs(&out).contains(&WorkspaceJob::Delete {
            workspace: git,
            discard: false
        }),
        "the other agent's work was lost to a consent that never covered it: {out:#?}"
    );
}

#[test]
fn without_consent_the_last_members_delete_keeps_the_workspaces_changes() {
    let mut rig = rig();
    let git = two_members(&mut rig);
    let mut jobs = Vec::new();
    for agent in [MATE, LEAD] {
        let (_, out) = rig.call(ClientRequest::DeleteAgent {
            agent,
            discard: false,
        });
        jobs.extend(workspace_jobs(&out));
    }
    assert!(
        jobs.contains(&WorkspaceJob::Delete {
            workspace: git,
            discard: false
        }),
        "{jobs:#?}"
    );
}

#[test]
fn a_restarted_daemon_resolves_its_agents_running_first_then_sweeps_what_it_made() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = store();
    let tree = wt_tree("/trees/shop/lead");
    let orphan = Key {
        kind: Kind::Git,
        id: "/worktrees/shop/gone".into(),
    };
    for (agent, folder, live) in [
        (IDLE, "/src/notes", false),
        (LEAD, tree.id.as_str(), true),
        (MATE, tree.id.as_str(), false),
    ] {
        let mut row = AgentRow::new(AgentKey::new(OWN, agent.0), wire::Kind::Codex, folder);
        if !live {
            row.lifecycle = Lifecycle::Exited as i32;
        }
        store.put_agent(&row).unwrap();
    }
    let mut rig = Rig {
        daemon: daemon(store, &dir),
        next_call: 0,
        _dir: dir,
    };
    // The sweep found the lead's process running.
    rig.step(Input::Adopted { agent: LEAD });
    let out = rig.step(Input::Swept);
    let jobs = workspace_jobs(&out);
    assert_eq!(
        jobs,
        vec![
            WorkspaceJob::Resolve {
                folder: tree.id.clone(),
                interrupted: false,
            },
            WorkspaceJob::Resolve {
                folder: "/src/notes".into(),
                interrupted: false,
            },
            WorkspaceJob::Owned,
        ],
        "one job per folder, the running agent's first"
    );
    let ids: Vec<JobId> = out
        .iter()
        .filter_map(|output| match output {
            Output::Job {
                id,
                op: Job::Workspace(_),
            } => Some(*id),
            _ => None,
        })
        .collect();

    // A resume asked for before its agent is resolved waits for it.
    let out = rig.done(
        ids[0],
        WorkspaceDone::Resolved {
            folder: tree.id.clone(),
            exists: true,
            resolved: Resolved {
                workspace: tree.clone(),
                made_here: true,
            },
        },
    );
    // The running member retakes the claim, and the tree is started again:
    // nothing says whether the daemon before finished starting it.
    let (claim, _) = rig.job(&out, |job| matches!(job, WorkspaceJob::TakeClaim { .. }));
    let out = rig.done(
        claim,
        WorkspaceDone::Claimed {
            workspace: tree.clone(),
            result: Ok(()),
        },
    );
    assert!(workspace_jobs(&out).contains(&WorkspaceJob::Start {
        workspace: tree.clone()
    }));
    assert_eq!(rig.view(MATE).workspace.id, tree.id);

    rig.done(
        ids[1],
        WorkspaceDone::Resolved {
            folder: "/src/notes".into(),
            exists: true,
            resolved: Resolved {
                workspace: Key {
                    kind: Kind::Folder,
                    id: "/src/notes".into(),
                },
                made_here: false,
            },
        },
    );
    // What this host made that has no member left goes, keeping changes.
    let out = rig.done(
        ids[2],
        WorkspaceDone::Owned(vec![tree.clone(), orphan.clone()]),
    );
    assert_eq!(
        workspace_jobs(&out),
        vec![WorkspaceJob::Delete {
            workspace: orphan,
            discard: false
        }]
    );
    assert_eq!(rig.view(IDLE).workspace.kind, Kind::Folder);
}

#[test]
fn a_daemon_restarted_while_it_made_a_workspace_ends_that_agent_as_could_not_start() {
    let mut store = store();
    let key = AgentKey::new(OWN, LEAD.0);
    store
        .put_agent(&AgentRow::new(
            key.clone(),
            wire::Kind::Codex,
            "/trees/shop/fix",
        ))
        .unwrap();
    assert!(store.set_creating(&key, true).unwrap());
    let dir = tempfile::tempdir().unwrap();
    let mut rig = Rig {
        daemon: daemon(store, &dir),
        next_call: 0,
        _dir: dir,
    };
    rig.step(Input::ControlClosed {
        agent: LEAD,
        ended: Ended::NoDirectory,
    });
    let row = rig.row(LEAD).unwrap();
    assert_eq!(row.exit_cause, ExitCause::CouldNotStart as i32, "{row:?}");
    assert!(row.exit_detail.unwrap().contains("restarted"));
}

#[test]
fn a_hook_that_fails_or_an_environment_that_does_not_load_is_tracked_on_the_workspace() {
    let mut rig = rig();
    let path = "/trees/shop/lead";
    rig.launched_in_new_tree(LEAD, "lead", path);
    let out = rig.step(Input::WorkspaceEnvironment {
        agent: LEAD,
        problem: Some("its environment did not load: .wt.toml: bad".into()),
    });
    assert!(
        rig.view(LEAD)
            .problem
            .is_some_and(|problem| problem.contains("did not load")),
        "{out:#?}"
    );
    rig.step(Input::WorkspaceEnvironment {
        agent: LEAD,
        problem: None,
    });
    assert_eq!(rig.view(LEAD).problem, None, "a later load clears it");
}

#[test]
fn a_replica_row_carries_its_origins_experimental_entries() {
    let dir = tempfile::tempdir().unwrap();
    let mut daemon = daemon(store(), &dir);
    let agent = wire::Agent {
        host_id: b"far-host-0000000".to_vec(),
        agent_id: b"theirs".to_vec(),
        name: "far".into(),
        lifecycle: Lifecycle::Live as i32,
        experimental: [("sample/1".to_owned(), b"opaque".to_vec())].into(),
        ..wire::Agent::default()
    };
    let mut out = Vec::new();
    daemon.put_replica_row(&agent, &mut out).unwrap();
    let held = daemon
        .store
        .agent(&AgentKey::new(
            agent.host_id.clone(),
            agent.agent_id.clone(),
        ))
        .unwrap()
        .unwrap();
    let served = crate::serve::to_wire(&held);
    assert_eq!(served.experimental["sample/1"], b"opaque");
}

#[test]
fn a_checkpoint_carries_the_workspaces_and_restores_them() {
    let mut rig = rig();
    rig.launched_in_new_tree(LEAD, "lead", "/trees/shop/lead");
    let checkpoint = rig.daemon.checkpoint();
    let dir = tempfile::tempdir().unwrap();
    let restored = Daemon::restore(&checkpoint, store(), dir.path().to_path_buf()).unwrap();
    assert_eq!(restored.workspaces(), rig.daemon.workspaces());
    assert!(
        restored
            .workspaces()
            .core()
            .workspace_of(MemberId(LEAD.0))
            .is_some()
    );
}

/// A provider subagent runs in its parent's process and folder: it is no
/// member of the parent's workspace, before a restart or after it, so it
/// neither keeps the workspace from going nor carries an entry of its own.
#[test]
fn a_restarted_daemon_makes_no_provider_subagent_a_member_of_its_parents_workspace() {
    const SUB: AgentId = AgentId(*b"sub-000000000000");
    let dir = tempfile::tempdir().unwrap();
    let mut store = store();
    let tree = wt_tree("/trees/shop/lead");
    let lead = AgentRow::new(AgentKey::new(OWN, LEAD.0), wire::Kind::Codex, &tree.id);
    let mut sub = AgentRow::new(AgentKey::new(OWN, SUB.0), wire::Kind::Codex, &tree.id);
    sub.parent = Some(lead.agent.clone());
    sub.native = Some(wire::NativeChild {
        provider_child_id: "thread-1".into(),
    });
    store.put_agents(&[lead, sub]).unwrap();
    let mut rig = Rig {
        daemon: daemon(store, &dir),
        next_call: 0,
        _dir: dir,
    };
    rig.step(Input::Adopted { agent: LEAD });
    let out = rig.step(Input::Swept);
    let (resolve, _) = rig.job(&out, |job| matches!(job, WorkspaceJob::Resolve { .. }));
    rig.done(
        resolve,
        WorkspaceDone::Resolved {
            folder: tree.id.clone(),
            exists: true,
            resolved: Resolved {
                workspace: tree.clone(),
                made_here: true,
            },
        },
    );

    assert_eq!(rig.view(LEAD).workspace.id, tree.id);
    assert_eq!(
        rig.daemon.workspaces().core().members(&tree),
        vec![member(LEAD)],
        "the subagent is no member"
    );
    assert!(
        rig.daemon
            .workspaces()
            .core()
            .view_of(member(SUB))
            .is_none()
    );
}

const HOUR: u64 = TIDY_AFTER_MS;
const FIX: &str = "/trees/shop/fix";

fn fix() -> Key {
    Key {
        kind: Kind::Git,
        id: FIX.to_owned(),
    }
}

fn tidied_fix() -> TidiedWorktree {
    TidiedWorktree {
        path: FIX.into(),
        by_wt: false,
        repository: "/src/shop".into(),
        branch: "fix".into(),
        head: "c0ffee".into(),
        interrupted: true,
    }
}

/// An exited agent that worked in the worktree, settled at `settled_at`.
fn finished(agent: AgentId, settled_at: Option<u64>) -> AgentRow {
    let mut row = AgentRow::new(AgentKey::new(OWN, agent.0), wire::Kind::Codex, FIX);
    row.name = String::from_utf8_lossy(&agent.0[..4]).into_owned();
    row.lifecycle = Lifecycle::Exited as i32;
    if let Some(at) = settled_at {
        row.filing = wire::Filing::Closed as i32;
        row.filed_at_ms = at as i64;
    }
    row
}

fn tidying(out: &[Output]) -> Vec<WorkspaceJob> {
    workspace_jobs(out)
        .into_iter()
        .filter(|job| {
            matches!(
                job,
                WorkspaceJob::Inspect { .. }
                    | WorkspaceJob::Tidy { .. }
                    | WorkspaceJob::Remake { .. }
            )
        })
        .collect()
}

impl Rig {
    /// A daemon started at `now` over `rows`, all in the worktree this host
    /// made, which is on disk or is not.
    fn over_worktree(store: Sqlite, now: u64, exists: bool) -> (Self, Vec<Output>) {
        let (mut rig, resolving) = Self::looking_for_worktree(store, now);
        let out = rig.found_worktree(resolving, exists);
        (rig, out)
    }

    fn unstarted(store: Sqlite) -> Self {
        let dir = tempfile::tempdir().expect("a temporary directory");
        Rig {
            daemon: daemon(store, &dir),
            next_call: 0,
            _dir: dir,
        }
    }

    /// A daemon started at `now` that has yet to hear what is on disk.
    fn looking_for_worktree(store: Sqlite, now: u64) -> (Self, [JobId; 2]) {
        let mut rig = Self::unstarted(store);
        rig.at(now);
        let out = rig.step(Input::Swept);
        let (resolve, _) = rig.job(&out, |job| matches!(job, WorkspaceJob::Resolve { .. }));
        let (owned, _) = rig.job(&out, |job| matches!(job, WorkspaceJob::Owned));
        (rig, [resolve, owned])
    }

    fn found_worktree(&mut self, [resolve, owned]: [JobId; 2], exists: bool) -> Vec<Output> {
        // What is not there resolves as a plain folder.
        let workspace = match exists {
            true => fix(),
            false => Key {
                kind: Kind::Folder,
                id: FIX.into(),
            },
        };
        self.done(
            resolve,
            WorkspaceDone::Resolved {
                folder: FIX.into(),
                resolved: Resolved {
                    workspace,
                    made_here: exists,
                },
                exists,
            },
        );
        let owns = if exists { vec![fix()] } else { Vec::new() };
        self.done(owned, WorkspaceDone::Owned(owns))
    }

    fn at(&mut self, now_ms: u64) {
        self.step(Input::Tick { now_ms, link_ms: 0 });
    }

    /// The timer rings at `now`.
    fn tidies_at(&mut self, now: u64) -> Vec<Output> {
        self.at(now);
        self.step(Input::Timer { id: TimerId::Tidy })
    }

    fn file(&mut self, agent: AgentId, filing: crate::families::Filing) -> Vec<Output> {
        self.call(ClientRequest::SetFiling { agent, filing }).1
    }

    /// The worktree is found to hold nothing unsaved, and goes.
    fn goes(&mut self, out: &[Output]) {
        let (inspect, _) = self.job(out, |job| matches!(job, WorkspaceJob::Inspect { .. }));
        let out = self.done(
            inspect,
            WorkspaceDone::Inspected {
                workspace: fix(),
                tidied: Some(tidied_fix()),
            },
        );
        assert_eq!(
            self.daemon.store.tidied_worktrees().unwrap(),
            vec![tidied_fix()],
            "what makes it again is kept before it goes"
        );
        let (tidy, _) = self.job(&out, |job| matches!(job, WorkspaceJob::Tidy { .. }));
        self.done(
            tidy,
            WorkspaceDone::Tidied {
                workspace: fix(),
                removed: true,
                rest: false,
            },
        );
        assert!(
            !self.daemon.store.tidied_worktrees().unwrap()[0].interrupted,
            "all of it went"
        );
    }

    /// Resumes `agent` as a message to it does, up to its launch.
    fn written_to(&mut self, agent: AgentId) -> Vec<Output> {
        let (_, out) = self.call(ClientRequest::ResumeAgent(Box::new(crate::Resume {
            agent,
            bootstrap: None,
            if_suspended: false,
        })));
        let next = |out: &[Output]| {
            out.iter()
                .find_map(|output| match output {
                    Output::Job { id, op } if !matches!(op, Job::Workspace(_)) => Some(*id),
                    _ => None,
                })
                .expect("a job of the resume's")
        };
        let out = self.step(Input::JobDone {
            job: next(&out),
            result: JobResult::Done,
        });
        self.step(Input::JobDone {
            job: next(&out),
            result: JobResult::Spec(Some(Box::new(AgentSpec {
                agent_id: agent.0.to_vec(),
                kind: wire::Kind::Codex as i32,
                folder: FIX.into(),
                incarnation: 2,
                ..AgentSpec::default()
            }))),
        })
    }
}

/// A store in which tidying began long ago, holding `rows`.
fn tidying_store(rows: &[AgentRow]) -> Sqlite {
    let mut store = store();
    store
        .put_worktree_offer(WorktreeOffer {
            settled_before_ms: 0,
            answered: true,
        })
        .unwrap();
    store.put_agents(rows).unwrap();
    store
}

#[test]
fn a_worktree_goes_an_hour_after_its_last_agent_is_settled_and_comes_back_when_one_is_written_to() {
    use crate::families::Filing;
    let store = tidying_store(&[finished(LEAD, Some(1_000)), finished(MATE, None)]);
    let (mut rig, _) = Rig::over_worktree(store, 5_000, true);
    assert_eq!(tidying(&rig.tidies_at(2 * HOUR)), vec![], "one is not");

    let settled = 3 * HOUR;
    rig.at(settled);
    let out = rig.file(MATE, Filing::Closed);
    assert!(out.contains(&Output::ArmTimer {
        id: TimerId::Tidy,
        at_ms: settled + HOUR
    }));
    // Taken back within the hour, and settled again.
    rig.at(settled + HOUR / 2);
    rig.file(MATE, Filing::Open);
    assert_eq!(tidying(&rig.tidies_at(settled + HOUR)), vec![]);
    rig.file(MATE, Filing::Closed);

    let out = rig.tidies_at(settled + 2 * HOUR);
    assert_eq!(
        tidying(&out),
        vec![WorkspaceJob::Inspect { workspace: fix() }]
    );
    // Something in it is unsaved: it stays, and is looked at an hour on.
    let (inspect, _) = rig.job(&out, |job| matches!(job, WorkspaceJob::Inspect { .. }));
    let none = WorkspaceDone::Inspected {
        workspace: fix(),
        tidied: None,
    };
    assert_eq!(tidying(&rig.done(inspect, none)), vec![]);
    let out = rig.tidies_at(settled + 3 * HOUR);
    rig.goes(&out);
    assert_eq!(tidying(&rig.tidies_at(settled + 5 * HOUR)), vec![]);

    let out = rig.written_to(LEAD);
    let remake = WorkspaceJob::Remake {
        workspace: fix(),
        tidied: TidiedWorktree {
            interrupted: false,
            ..tidied_fix()
        },
    };
    assert_eq!(tidying(&out), vec![remake.clone()]);
    assert!(spawned(&out, LEAD).is_none(), "not before it is there");
    let (job, _) = rig.job(&out, |job| *job == remake);
    let out = rig.done(
        job,
        WorkspaceDone::Made {
            workspace: fix(),
            result: Ok(()),
        },
    );
    assert!(spawned(&out, LEAD).is_some());
    assert!(rig.daemon.store.tidied_worktrees().unwrap().is_empty());
}

#[test]
fn a_restarted_daemon_knows_a_worktree_it_tidied_away() {
    let rows = [finished(LEAD, Some(1_000))];
    let mut store = tidying_store(&rows);
    store.put_tidied_worktree(&tidied_fix()).unwrap();
    let (mut rig, _) = Rig::over_worktree(store, 9 * HOUR, false);
    let out = rig.written_to(LEAD);
    let (job, _) = rig.job(&out, |job| matches!(job, WorkspaceJob::Remake { .. }));
    // It cannot be made: the agent says why, and may be written to again.
    let why = "fix is checked out at /src/shop";
    rig.done(
        job,
        WorkspaceDone::Made {
            workspace: fix(),
            result: Err(why.into()),
        },
    );
    let row = rig.row(LEAD).unwrap();
    assert_eq!(row.exit_cause, ExitCause::CouldNotStart as i32);
    assert_eq!(row.exit_detail.as_deref(), Some(why));
    let out = rig.written_to(LEAD);
    rig.job(&out, |job| matches!(job, WorkspaceJob::Remake { .. }));

    // A daemon that ended between keeping what makes it again and removing
    // it finds the worktree where it was.
    let mut store = tidying_store(&rows);
    store.put_tidied_worktree(&tidied_fix()).unwrap();
    let (rig, out) = Rig::over_worktree(store, 9 * HOUR, true);
    assert_eq!(
        tidying(&out),
        vec![WorkspaceJob::Inspect { workspace: fix() }]
    );
    assert!(rig.daemon.store.tidied_worktrees().unwrap().is_empty());
}

/// Half a worktree, as a daemon killed while removing one or making one
/// again leaves it, is made again before an agent launches there; what a
/// person put where a worktree had gone is theirs.
#[test]
fn half_a_worktree_is_no_workspace_until_it_is_made_again() {
    let rows = [finished(LEAD, Some(1_000))];
    for interrupted in [true, false] {
        let mut store = tidying_store(&rows);
        store
            .put_tidied_worktree(&TidiedWorktree {
                interrupted,
                ..tidied_fix()
            })
            .unwrap();
        let mut rig = Rig::unstarted(store);
        rig.at(9 * HOUR);
        let out = rig.step(Input::Swept);
        rig.job(&out, |job| {
            *job == WorkspaceJob::Resolve {
                folder: FIX.into(),
                interrupted,
            }
        });
    }

    let mut store = tidying_store(&rows);
    store.put_tidied_worktree(&tidied_fix()).unwrap();
    let (mut rig, _) = Rig::over_worktree(store, 9 * HOUR, false);
    let out = rig.written_to(LEAD);
    assert!(spawned(&out, LEAD).is_none());
    let (_, job) = rig.job(&out, |job| matches!(job, WorkspaceJob::Remake { .. }));
    let WorkspaceJob::Remake { tidied, .. } = job else {
        unreachable!()
    };
    assert!(tidied.interrupted, "what is there is in the way");

    // One that had gone is made again from nothing, which a daemon ending
    // now would leave half done.
    let mut store = tidying_store(&rows);
    let gone = TidiedWorktree {
        interrupted: false,
        ..tidied_fix()
    };
    store.put_tidied_worktree(&gone).unwrap();
    let (mut rig, _) = Rig::over_worktree(store, 9 * HOUR, false);
    let out = rig.written_to(LEAD);
    let (job, _) = rig.job(&out, |job| {
        *job == WorkspaceJob::Remake {
            workspace: fix(),
            tidied: gone.clone(),
        }
    });
    let kept = |rig: &Rig| rig.daemon.store.tidied_worktrees().unwrap();
    assert_eq!(kept(&rig), vec![tidied_fix()]);
    rig.done(
        job,
        WorkspaceDone::Made {
            workspace: fix(),
            result: Err("the disk is full".into()),
        },
    );
    assert_eq!(kept(&rig), vec![gone]);
}

fn offered(out: &[Output]) -> Option<Vec<Key>> {
    out.iter().find_map(|output| match output {
        Output::Answer {
            response: Response::Worktrees(worktrees),
            ..
        } => Some(worktrees.clone()),
        _ => None,
    })
}

/// An app that asks as the daemon starts hears of the worktrees once the
/// daemon has found them, and an answer given as early keeps them.
#[test]
fn the_offer_asked_or_answered_as_a_daemon_starts_waits_for_it_to_know() {
    let begun = 9 * HOUR;
    let mut store = store();
    store.put_agents(&[finished(LEAD, Some(1_000))]).unwrap();
    let (mut rig, resolving) = Rig::looking_for_worktree(store, begun);
    let (_, out) = rig.call(ClientRequest::OfferedWorktrees);
    assert_eq!(offered(&out), None);
    let (_, out) = rig.call(ClientRequest::AnswerWorktreeOffer { clear: false });
    assert!(
        !out.iter()
            .any(|output| matches!(output, Output::EndCall { .. }))
    );
    let out = rig.found_worktree(resolving, true);
    assert_eq!(offered(&out), Some(vec![fix()]));
    assert_eq!(tidying(&out), vec![]);
    assert_eq!(tidying(&rig.tidies_at(begun + 9 * HOUR)), vec![], "left");
}

#[test]
fn worktrees_settled_before_tidying_began_wait_for_the_persons_word() {
    let begun = 9 * HOUR;
    for clear in [true, false] {
        let mut store = store();
        store.put_agents(&[finished(LEAD, Some(1_000))]).unwrap();
        let (mut rig, out) = Rig::over_worktree(store, begun, true);
        assert_eq!(tidying(&out), vec![]);
        assert_eq!(tidying(&rig.tidies_at(begun + 5 * HOUR)), vec![]);
        let offered = |rig: &mut Rig| {
            let (_, out) = rig.call(ClientRequest::OfferedWorktrees);
            offered(&out).expect("an answer")
        };
        assert_eq!(offered(&mut rig), vec![fix()]);
        let (_, out) = rig.call(ClientRequest::AnswerWorktreeOffer { clear });
        assert_eq!(offered(&mut rig), vec![], "asked once");
        assert_eq!(tidying(&out).len(), usize::from(clear));
        let offer = rig.daemon.store.worktree_offer().unwrap().unwrap();
        assert!(offer.answered);
        if !clear {
            assert_eq!(tidying(&rig.tidies_at(begun + 9 * HOUR)), vec![]);
        }
    }
}
