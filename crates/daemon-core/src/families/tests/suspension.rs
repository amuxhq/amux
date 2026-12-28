use super::*;

#[test]
fn a_suspended_exit_leaves_the_row_live_and_idle_and_stops_no_child() {
    let mut rig = rig();
    rig.live(PARENT, "lead", None);
    rig.live(CHILD, "scout", Some(PARENT));
    let out = rig.suspend(PARENT);
    let row = rig.row(PARENT).unwrap();
    assert_eq!(
        (row.lifecycle, row.exit_cause, row.phase()),
        (
            Lifecycle::Live as i32,
            ExitCause::Suspended as i32,
            wire::Phase::Idle
        ),
        "{out:?}"
    );
    assert!(stops(&out, CHILD).is_empty(), "{out:?}");
    assert_eq!(rig.row(CHILD).unwrap().lifecycle, Lifecycle::Live as i32);
    assert!(out.contains(&Output::ForgetAgent { agent: PARENT }));
}

#[test]
fn stopping_a_suspended_agent_marks_it_exited_as_stopped_and_its_children_follow() {
    let mut rig = rig();
    rig.live(PARENT, "lead", None);
    rig.live(CHILD, "scout", Some(PARENT));
    rig.suspend(PARENT);
    let (call, out) = rig.call(ClientRequest::KillAgent { agent: PARENT });
    let answered = answer_of(&out, call).expect("answered at once");
    assert_eq!(answered.lifecycle, Lifecycle::Exited as i32);
    assert_eq!(answered.exit_cause(), ExitCause::Stopped);
    assert_eq!(stops(&out, CHILD), [false], "{out:?}");
}

#[test]
fn closing_a_suspended_agent_closes_it_and_marks_it_exited() {
    let mut rig = rig();
    rig.live(PARENT, "lead", None);
    rig.suspend(PARENT);
    let (call, out) = rig.call(ClientRequest::SetFiling {
        agent: PARENT,
        filing: Filing::Closed,
    });
    let answered = answer_of(&out, call).expect("answered at once");
    assert_eq!(
        (answered.lifecycle, answered.exit_cause()),
        (Lifecycle::Exited as i32, ExitCause::Stopped)
    );
    assert!(rig.row(PARENT).unwrap().is_closed());
}

#[test]
fn deleting_a_suspended_agent_removes_it_without_a_stop() {
    let mut rig = rig();
    rig.live(PARENT, "lead", None);
    rig.suspend(PARENT);
    let (_, out) = rig.call(ClientRequest::DeleteAgent {
        agent: PARENT,
        discard: false,
    });
    assert!(stops(&out, PARENT).is_empty(), "{out:?}");
    assert!(rig.row(PARENT).is_none(), "{out:?}");
    assert!(
        matches!(job_of(&out), Some((_, Job::RemoveDir { .. }))),
        "{out:?}"
    );
}

#[test]
fn a_stop_that_meets_a_suspension_still_leaves_the_agent_stopped() {
    let mut rig = rig();
    rig.live(PARENT, "lead", None);
    let (call, _) = rig.call(ClientRequest::KillAgent { agent: PARENT });
    let out = rig.suspend(PARENT);
    let answered = answer_of(&out, call).expect("answered once it ends");
    assert_eq!(
        (answered.lifecycle, answered.exit_cause()),
        (Lifecycle::Exited as i32, ExitCause::Stopped)
    );
}

fn wake(agent: AgentId, text: &str) -> ClientRequest {
    ClientRequest::ResumeAgent(Box::new(Resume {
        agent,
        bootstrap: Some(wire::Bootstrap {
            of: Some(wire::bootstrap::Of::Prompt(wire::PromptSubmission {
                input_id: text.as_bytes().to_vec(),
                prompt: Some(wire::PromptInput {
                    text: text.into(),
                    attachments: Vec::new(),
                    ..Default::default()
                }),
                ..Default::default()
            })),
            ..Default::default()
        }),
        starts: Startable::Suspended,
    }))
}

/// What a message in a sandbox asks for, where amux may have died with nobody
/// watching. One closed or stopped by the time the registry has the request
/// stays so, whatever its row said when the message came.
#[test]
fn an_agent_left_behind_is_started_again_unless_it_was_closed_or_stopped() {
    let left_behind = |agent| {
        ClientRequest::ResumeAgent(Box::new(Resume {
            agent,
            bootstrap: None,
            starts: Startable::LeftBehind,
        }))
    };
    let ended = |cause| {
        let mut rig = rig();
        rig.left(PARENT, wire::Phase::Idle, cause);
        let mut row = rig.row(PARENT).unwrap();
        row.lifecycle = Lifecycle::Exited as i32;
        rig.daemon.store.put_agent(&row).unwrap();
        rig
    };
    for cause in [
        ExitCause::EndedWhileAway,
        ExitCause::DaemonLost,
        ExitCause::Orphaned,
    ] {
        let mut rig = ended(cause);
        let (_, out) = rig.call(left_behind(PARENT));
        rig.resume_through(&out, 2);
        let row = rig.row(PARENT).unwrap();
        assert_eq!(row.lifecycle, Lifecycle::Live as i32, "{cause:?}");
    }

    let mut rig = ended(ExitCause::EndedWhileAway);
    rig.call(ClientRequest::SetFiling {
        agent: PARENT,
        filing: Filing::Closed,
    });
    let (call, out) = rig.call(left_behind(PARENT));
    assert_eq!(refusal_of(&out, call), Some(Refusal::NotSuspended));
    let row = rig.row(PARENT).unwrap();
    assert!(row.is_closed() && row.lifecycle == Lifecycle::Exited as i32);

    let mut rig = ended(ExitCause::Stopped);
    let (call, out) = rig.call(left_behind(PARENT));
    assert_eq!(refusal_of(&out, call), Some(Refusal::NotSuspended));
}

/// A person's input to an agent with no process wakes it only if it is
/// suspended, with the input as the next incarnation's first: one the
/// person stopped is refused, and one running is left to take the
/// input itself.
#[test]
fn a_wake_resumes_only_a_suspended_agent_with_its_input_first() {
    let mut rig = rig();
    rig.live(PARENT, "lead", None);
    rig.live(CHILD, "scout", None);
    rig.suspend(PARENT);
    let (call, out) = rig.call(wake(PARENT, "go on"));
    let bootstrap = rig.resume_through(&out, 2);
    assert!(
        matches!(
            bootstrap.and_then(|bootstrap| bootstrap.of),
            Some(wire::bootstrap::Of::Prompt(prompt)) if prompt.input_id == b"go on"
        ),
        "the input is the first"
    );
    let out = rig.step(Input::AgentHello { agent: PARENT });
    let row = answer_of(&out, call).expect("answered once it is up");
    assert_eq!(
        (row.lifecycle(), row.incarnation),
        (Lifecycle::Live, 2),
        "{out:?}"
    );

    let (call, out) = rig.call(wake(CHILD, "go on"));
    assert_eq!(refusal_of(&out, call), Some(Refusal::Live), "{out:?}");
    rig.call(ClientRequest::KillAgent { agent: CHILD });
    rig.step(Input::ControlClosed {
        agent: CHILD,
        ended: Ended::Exited,
    });
    let (call, out) = rig.call(wake(CHILD, "go on"));
    assert_eq!(
        refusal_of(&out, call),
        Some(Refusal::NotSuspended),
        "{out:?}"
    );
    assert_eq!(job_of(&out), None, "{out:?}");
}

/// A wake that meets an agent on its way out waits for the exit, then
/// resumes it only if the exit left it suspended: typed as it was
/// suspending it starts again, typed as a stop was under way it is
/// refused at once.
#[test]
fn a_wake_waiting_out_an_exit_resumes_a_suspension_and_not_a_stop() {
    let mut rig = rig();
    rig.live(PARENT, "lead", None);
    rig.step(Input::Exiting { agent: PARENT });
    let (call, out) = rig.call(wake(PARENT, "go on"));
    assert_eq!(job_of(&out), None, "it waits for the exit: {out:?}");
    let gone = rig.suspend(PARENT);
    rig.resume_through(&gone, 2);
    let out = rig.step(Input::AgentHello { agent: PARENT });
    assert_eq!(answer_of(&out, call).map(|row| row.incarnation), Some(2));

    rig.live(CHILD, "scout", None);
    let (stop, _) = rig.call(ClientRequest::KillAgent { agent: CHILD });
    let (call, out) = rig.call(wake(CHILD, "go on"));
    assert_eq!(
        refusal_of(&out, call),
        Some(Refusal::Ending),
        "refused, not waiting behind the stop: {out:?}"
    );
    let gone = rig.suspend(CHILD);
    assert_eq!(
        answer_of(&gone, stop).map(|row| row.exit_cause()),
        Some(ExitCause::Stopped)
    );
    assert_eq!(job_of(&gone), None, "nothing starts: {gone:?}");

    // Its process ending some other way leaves nothing to wake either,
    // though only the relaunch can tell.
    rig.live(OTHER, "other", None);
    rig.step(Input::Exiting { agent: OTHER });
    let (call, _) = rig.call(wake(OTHER, "go on"));
    rig.step(Input::ControlClosed {
        agent: OTHER,
        ended: Ended::Exited,
    });
    let gone = rig.step(Input::Timer {
        id: TimerId::Grace(OTHER),
    });
    let Some((unlock, Job::AwaitUnlocked { .. })) = job_of(&gone) else {
        panic!("the wake waits for the directory: {gone:?}");
    };
    let unlocked = rig.step(Input::JobDone {
        job: unlock,
        result: JobResult::Done,
    });
    let Some((spec, Job::NextSpec { .. })) = job_of(&unlocked) else {
        panic!("the spec is asked for: {unlocked:?}");
    };
    let out = rig.step(Input::JobDone {
        job: spec,
        result: JobResult::Spec(Some(Box::new(AgentSpec {
            agent_id: OTHER.0.to_vec(),
            kind: wire::Kind::Codex as i32,
            incarnation: 2,
            ..AgentSpec::default()
        }))),
    });
    assert_eq!(
        refusal_of(&out, call),
        Some(Refusal::NotSuspended),
        "{out:?}"
    );
    assert_eq!(rig.row(OTHER).unwrap().lifecycle, Lifecycle::Exited as i32);
}

/// The journal's last step puts the suspension on the row while the
/// process is still finishing, so a person sees it suspended and types
/// before it is gone, and before it ever refused anything as exiting.
/// The wake waits for the exit and then resumes it. Refused as live,
/// the input went to a process that no longer read it, and its sender
/// heard the answer was lost.
#[test]
fn a_wake_after_the_journal_said_it_suspends_waits_for_the_process() {
    let mut rig = rig();
    rig.live(PARENT, "lead", None);
    let mut row = rig.row(PARENT).unwrap();
    row.exit_cause = ExitCause::Suspended as i32;
    rig.daemon.store.put_agent(&row).unwrap();
    let (call, out) = rig.call(wake(PARENT, "go on"));
    assert_eq!(refusal_of(&out, call), None, "it waits: {out:?}");
    assert_eq!(job_of(&out), None, "it waits for the exit: {out:?}");
    let gone = rig.step(Input::ControlClosed {
        agent: PARENT,
        ended: Ended::Exited,
    });
    rig.resume_through(&gone, 2);
    let out = rig.step(Input::AgentHello { agent: PARENT });
    assert_eq!(answer_of(&out, call).map(|row| row.incarnation), Some(2));
}

/// A wake for an agent the daemon is stopping, or about to, is refused
/// at once instead of waiting out the stop's deadline behind it.
#[test]
fn a_wake_for_an_agent_the_daemon_is_ending_is_refused_at_once() {
    let mut rig = rig();
    rig.live(PARENT, "lead", None);
    rig.call(ClientRequest::KillAgent { agent: PARENT });
    let (call, out) = rig.call(wake(PARENT, "go on"));
    assert_eq!(refusal_of(&out, call), Some(Refusal::Ending), "{out:?}");

    rig.live(CHILD, "scout", None);
    rig.step(Input::Exiting { agent: CHILD });
    let (first, _) = rig.call(wake(CHILD, "go on"));
    rig.call(ClientRequest::SetFiling {
        agent: CHILD,
        filing: Filing::Closed,
    });
    let (call, out) = rig.call(wake(CHILD, "and on"));
    assert_eq!(
        refusal_of(&out, call),
        Some(Refusal::Ending),
        "a close waits its turn: {out:?}"
    );
    assert_eq!(refusal_of(&out, first), None, "the first wake still waits");
}

/// Switched off or on, the start's sweep finds a suspended agent's
/// directory unlocked, as it is, and leaves its row as it was.
#[test]
fn the_sweep_leaves_a_suspended_row_alone_with_the_experiment_on_or_off() {
    for mut rig in [suspension_rig(true), {
        let mut rig = rig();
        rig.daemon.families.swept = false;
        rig
    }] {
        rig.left(PARENT, wire::Phase::Idle, ExitCause::Suspended);
        rig.step(Input::ControlClosed {
            agent: PARENT,
            ended: Ended::Away,
        });
        rig.step(Input::Swept);
        let row = rig.row(PARENT).unwrap();
        assert_eq!(
            (row.lifecycle, row.exit_cause),
            (Lifecycle::Live as i32, ExitCause::Suspended as i32)
        );
        // And a stop still marks it exited.
        let (call, out) = rig.call(ClientRequest::KillAgent { agent: PARENT });
        assert_eq!(
            answer_of(&out, call).map(|agent| agent.exit_cause()),
            Some(ExitCause::Stopped)
        );
    }
}

#[test]
fn after_a_reboot_an_idle_agent_is_suspended_one_in_a_turn_continued_and_one_ended_exited() {
    const BUSY: AgentId = AgentId(*b"busy-00000000000");
    const ASKING: AgentId = AgentId(*b"asking-000000000");
    const DONE: AgentId = AgentId(*b"done-00000000000");
    let mut rig = suspension_rig(true);
    rig.left(PARENT, wire::Phase::Idle, ExitCause::Unspecified);
    rig.left(BUSY, wire::Phase::Working, ExitCause::Unspecified);
    rig.left(ASKING, wire::Phase::NeedsYou, ExitCause::Unspecified);
    rig.left(DONE, wire::Phase::Idle, ExitCause::Finished);
    let mut resumes = Vec::new();
    for agent in [PARENT, BUSY, ASKING, DONE] {
        let out = rig.step(Input::ControlClosed {
            agent,
            ended: Ended::Away,
        });
        if job_of(&out).is_some() {
            resumes.push((agent, out));
        }
    }
    rig.step(Input::Swept);

    let row = rig.row(PARENT).unwrap();
    assert_eq!(
        (row.lifecycle, row.exit_cause),
        (Lifecycle::Live as i32, ExitCause::Suspended as i32),
        "idle: suspended"
    );
    assert_eq!(rig.row(DONE).unwrap().lifecycle, Lifecycle::Exited as i32);
    assert_eq!(
        resumes.iter().map(|(agent, _)| *agent).collect::<Vec<_>>(),
        [BUSY, ASKING],
        "in a turn: continued at once"
    );
    for (agent, out) in resumes {
        let bootstrap = rig.resume_through(&out, 2).expect("resumed with a prompt");
        let Some(wire::bootstrap::Of::Prompt(prompt)) = bootstrap.of else {
            panic!("a prompt: {bootstrap:?}");
        };
        assert!(prompt.continuation);
        assert_eq!(prompt.prompt.unwrap().text, CONTINUE_AFTER_RESTART);
        let row = rig.row(agent).unwrap();
        assert_eq!(
            (row.lifecycle, row.incarnation),
            (Lifecycle::Live as i32, 2)
        );
        assert_eq!(
            rig.daemon.store.run_start(&agent.0).unwrap(),
            Some(1),
            "the continue keeps the run"
        );
    }
}

/// An idle agent may have had something its person allowed under way. Its next
/// process says that this was cut off, and what to do then is the model's: it
/// is started with no prompt of amux's.
#[test]
fn after_a_reboot_an_idle_agent_whose_command_was_cut_off_is_started_to_hear_it() {
    let mut rig = suspension_rig(true);
    rig.left(PARENT, wire::Phase::Idle, ExitCause::Unspecified);
    rig.asks(PARENT);
    let out = rig.step(Input::ControlClosed {
        agent: PARENT,
        ended: Ended::Away,
    });
    assert_eq!(rig.resume_through(&out, 2), None);
    assert_eq!(rig.waiting(PARENT), 1, "and still asks");
}

/// A provider that journals the shutdown's SIGTERM leaves its row
/// suspended after the reboot, and a stop then marks it stopped: neither
/// end keeps the signal, so the stop never reads "killed by signal 15"
/// for a process that did not run.
#[test]
fn a_suspended_then_stopped_agent_keeps_no_signal_of_the_shutdown() {
    let mut rig = suspension_rig(true);
    rig.left(PARENT, wire::Phase::Idle, ExitCause::ProviderExited);
    let mut row = rig.row(PARENT).unwrap();
    row.exit_signal = Some(15);
    rig.daemon.store.put_agent(&row).unwrap();
    rig.step(Input::ControlClosed {
        agent: PARENT,
        ended: Ended::Away,
    });
    rig.step(Input::Swept);
    let row = rig.row(PARENT).unwrap();
    assert_eq!(
        (row.lifecycle, row.exit()),
        (Lifecycle::Live as i32, ended_as(ExitCause::Suspended)),
        "suspended, with nothing of the shutdown's end"
    );
    let (call, out) = rig.call(ClientRequest::KillAgent { agent: PARENT });
    let stopped = answer_of(&out, call).expect("the stop's answer");
    assert_eq!(stopped.exit, Some(ended_as(ExitCause::Stopped)));
    assert_eq!(
        rig.row(PARENT).unwrap().exit(),
        ended_as(ExitCause::Stopped)
    );
}

/// An ACP agent ends for good with the machine unless its newest
/// snapshot says its program offered to reopen the conversation: one
/// whose program offered neither, and one whose answer was never seen,
/// are exited as ended while away, idle or in a turn, neither suspended
/// nor continued; one whose program resumes is suspended as Codex is.
#[test]
fn after_a_reboot_an_acp_agent_reopens_only_where_its_program_said_it_can() {
    const NEITHER: AgentId = AgentId(*b"neither-00000000");
    const UNSEEN: AgentId = AgentId(*b"unseen-000000000");
    const RESUMES: AgentId = AgentId(*b"resumes-00000000");
    let mut rig = suspension_rig(true);
    rig.left(PARENT, wire::Phase::Idle, ExitCause::Unspecified);
    for (agent, phase, resumable) in [
        (NEITHER, wire::Phase::Idle, Some(false)),
        (UNSEEN, wire::Phase::Working, None),
        (RESUMES, wire::Phase::Idle, Some(true)),
    ] {
        let mut row = AgentRow::new(rig.daemon.own_key(agent), wire::Kind::Acp, "/src");
        row.incarnation = 1;
        row.status.phase = phase as i32;
        row.snapshot = Some(wire::Snapshot {
            kind: wire::Kind::Acp as i32,
            status: wire::AgentStatus::in_phase(phase),
            conversation: Some("s".into()),
            capabilities: resumable
                .map(|resumable| wire::AgentCapabilities::acp(resumable, false, false))
                .map(Box::new),
            ..Default::default()
        });
        rig.daemon.store.put_agent(&row).unwrap();
    }
    for agent in [PARENT, NEITHER, UNSEEN, RESUMES] {
        let out = rig.step(Input::ControlClosed {
            agent,
            ended: Ended::Away,
        });
        assert!(job_of(&out).is_none(), "nothing resumes {agent:?}: {out:?}");
    }
    rig.step(Input::Swept);
    for agent in [PARENT, RESUMES] {
        let row = rig.row(agent).unwrap();
        assert_eq!(
            (row.lifecycle, row.exit_cause),
            (Lifecycle::Live as i32, ExitCause::Suspended as i32),
            "{agent:?} reopens, so it is suspended"
        );
    }
    for agent in [NEITHER, UNSEEN] {
        let row = rig.row(agent).unwrap();
        assert_eq!(
            (row.lifecycle, row.exit_cause),
            (Lifecycle::Exited as i32, ExitCause::EndedWhileAway as i32),
            "{agent:?}"
        );
    }
}

/// A resume whose next spec the driver refuses, as it refuses one for
/// an agent that cannot reopen its conversation, answers the caller in
/// the driver's own words and leaves the row exited as it was.
#[test]
fn a_resume_whose_spec_is_refused_says_why_in_the_drivers_words() {
    let mut rig = suspension_rig(false);
    rig.left(PARENT, wire::Phase::Idle, ExitCause::ProviderExited);
    let mut row = rig.row(PARENT).unwrap();
    row.lifecycle = Lifecycle::Exited as i32;
    rig.daemon.store.put_agent(&row).unwrap();
    let (call, out) = rig.call(ClientRequest::ResumeAgent(Box::new(Resume {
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
    let refused = wire::Error {
        code: wire::ErrorCode::FailedPrecondition as i32,
        message: "it cannot reopen its conversation".into(),
        details: Vec::new(),
    };
    let out = rig.step(Input::JobDone {
        job: spec,
        result: JobResult::Refused(refused.clone()),
    });
    assert_eq!(refusal_of(&out, call), Some(Refusal::Spec(refused)));
    assert_eq!(rig.row(PARENT).unwrap().lifecycle, Lifecycle::Exited as i32);
}

/// A stop the person asks for while the start is still reading the
/// journal of an agent the restart cut off in its turn stops it: the
/// continuation that follows the read is a wake, which the stopped row
/// does not take, so the agent is not started again.
#[test]
fn a_stop_while_a_restart_reads_the_journal_is_not_undone_by_the_continuation() {
    let mut rig = suspension_rig(true);
    rig.left(PARENT, wire::Phase::Working, ExitCause::Unspecified);
    let mut journal =
        journal::synthetic::SyntheticWriter::open(rig.daemon.journal_dir(PARENT), 1 << 30)
            .expect("the journal opens");
    for n in 0..crate::ingest::INGEST_BATCH + 10 {
        journal
            .append(&wire::Step {
                items: vec![wire::Item {
                    key: format!("k{n:03}"),
                    ..wire::Item::default()
                }],
                ..wire::Step::default()
            })
            .expect("a frame is written");
    }
    let gone = rig.step(Input::ControlClosed {
        agent: PARENT,
        ended: Ended::Away,
    });
    assert!(
        gone.contains(&Output::ArmTimer {
            id: TimerId::Ingest(PARENT),
            at_ms: rig.daemon.timers.now_ms,
        }),
        "the journal takes more than one batch: {gone:?}"
    );
    rig.step(Input::Swept);
    let (stop, _) = rig.call(ClientRequest::KillAgent { agent: PARENT });
    let read = rig.step(Input::Timer {
        id: TimerId::Ingest(PARENT),
    });
    let row = rig.row(PARENT).unwrap();
    assert_eq!(
        (row.lifecycle, row.exit_cause),
        (Lifecycle::Exited as i32, ExitCause::Stopped as i32),
        "{read:?}"
    );
    assert!(
        answer_of(&read, stop).is_some(),
        "the stop is answered: {read:?}"
    );
    assert!(
        !read.iter().any(|output| matches!(
            output,
            Output::Job {
                op: Job::AwaitUnlocked { .. },
                ..
            }
        )),
        "nothing is started again: {read:?}"
    );
}

#[test]
fn without_a_reboot_an_agent_found_gone_ended_while_away() {
    let mut rig = suspension_rig(false);
    rig.left(PARENT, wire::Phase::Working, ExitCause::Unspecified);
    let out = rig.step(Input::ControlClosed {
        agent: PARENT,
        ended: Ended::Away,
    });
    assert!(job_of(&out).is_none(), "nothing resumed: {out:?}");
    let row = rig.row(PARENT).unwrap();
    assert_eq!(
        (row.lifecycle, row.exit_cause),
        (Lifecycle::Exited as i32, ExitCause::EndedWhileAway as i32)
    );
}

#[test]
fn an_end_its_journal_gives_no_cause_for_is_recorded_after_a_grace() {
    let mut rig = suspension_rig(false);
    rig.step(Input::Swept);
    rig.live(PARENT, "lead", None);
    rig.live(CHILD, "scout", Some(PARENT));
    let out = rig.step(Input::ControlClosed {
        agent: PARENT,
        ended: Ended::Exited,
    });
    assert!(
        out.iter().any(|output| matches!(
            output,
            Output::ArmTimer { id: TimerId::Grace(PARENT), at_ms } if *at_ms == CAUSELESS_GRACE_MS
        )),
        "{out:?}"
    );
    assert_eq!(rig.row(PARENT).unwrap().lifecycle, Lifecycle::Live as i32);
    assert!(stops(&out, CHILD).is_empty());
    let out = rig.step(Input::Timer {
        id: TimerId::Grace(PARENT),
    });
    let row = rig.row(PARENT).unwrap();
    assert_eq!(
        (row.lifecycle, row.exit_cause),
        (
            Lifecycle::Exited as i32,
            ExitCause::EndedUnexpectedly as i32
        )
    );
    assert_eq!(stops(&out, CHILD), [false], "{out:?}");
}

/// What the journal leaves on the row when the provider ended first.
fn provider_ended(rig: &mut Rig, agent: AgentId, phase: wire::Phase, end: &wire::IncarnationEnd) {
    let mut row = rig.row(agent).unwrap();
    row.set_exit(end);
    rig.daemon.store.put_agent(&row).unwrap();
    rig.daemon.store.set_phase(&row.agent, phase, 0).unwrap();
}

/// A shutdown can end the provider before the agent process: the
/// journal then says the provider was signalled (killed by the signal,
/// or exiting 128 and its number, as Claude exits 143 on
/// SIGTERM), or that it quit cleanly, as Codex's app server does on
/// SIGTERM even mid-turn. Each gets the grace a causeless end gets and
/// is recorded as it is once the grace is up. A provider that failed is
/// no shutdown and is recorded at once.
#[test]
fn a_provider_signalled_or_quitting_first_gets_the_grace_and_one_that_failed_does_not() {
    let idle = wire::Phase::Idle;
    let starting = wire::Phase::Starting;
    let codex = wire::Kind::Codex;
    let ended = |code, signal| wire::IncarnationEnd::provider_exited(code, signal);
    for (kind, phase, end, grace) in [
        (codex, idle, ended(None, Some(15)), true),
        (codex, idle, ended(Some(143), None), true),
        (codex, idle, ended(Some(129), None), true),
        (codex, idle, ended(Some(130), None), true),
        (codex, starting, ended(Some(137), None), true),
        (codex, idle, ended(Some(0), None), true),
        (codex, starting, ended(Some(0), None), true),
        (codex, idle, ended(Some(1), None), false),
        (codex, idle, ended(Some(134), None), false),
        (codex, idle, ended(None, Some(6)), false),
    ] {
        let mut rig = suspension_rig(false);
        rig.step(Input::Swept);
        rig.live(PARENT, "lead", None);
        rig.live(CHILD, "scout", Some(PARENT));
        let mut row = rig.row(PARENT).unwrap();
        row.kind = kind as i32;
        rig.daemon.store.put_agent(&row).unwrap();
        provider_ended(&mut rig, PARENT, phase, &end);
        let out = rig.step(Input::ControlClosed {
            agent: PARENT,
            ended: Ended::Exited,
        });
        let armed = out.iter().any(|output| {
            matches!(
                output,
                Output::ArmTimer {
                    id: TimerId::Grace(PARENT),
                    ..
                }
            )
        });
        assert_eq!(armed, grace, "{kind:?} {phase:?} {end:?}: {out:?}");
        if grace {
            assert_eq!(rig.row(PARENT).unwrap().lifecycle, Lifecycle::Live as i32);
            assert!(stops(&out, CHILD).is_empty(), "{out:?}");
            rig.step(Input::Timer {
                id: TimerId::Grace(PARENT),
            });
        }
        let row = rig.row(PARENT).unwrap();
        assert_eq!(
            (row.lifecycle, row.exit()),
            (Lifecycle::Exited as i32, end),
            "recorded as it is once the grace is up"
        );
    }
}

/// After a reboot, an agent whose provider the shutdown ended first is
/// treated as one whose journal gave no cause: idle, suspended; cut off
/// in its turn, continued. That holds for Claude, which exits
/// 143 on SIGTERM, and for Codex, whose app server exits cleanly on
/// SIGTERM even mid-turn. A clean quit counts only because the machine
/// restarted: without a reboot it is a quit. A provider that failed
/// stays failed either way.
#[test]
fn after_a_reboot_a_provider_ended_first_is_suspended_or_continued() {
    const BUSY: AgentId = AgentId(*b"busy-00000000000");
    const QUIT: AgentId = AgentId(*b"quit-00000000000");
    const CUT_OFF: AgentId = AgentId(*b"cut-off-00000000");
    const TERMED: AgentId = AgentId(*b"termed-000000000");
    const FAILED: AgentId = AgentId(*b"failed-000000000");
    let signalled = (None, Some(15));
    for rebooted in [true, false] {
        let mut rig = suspension_rig(rebooted);
        rig.left(PARENT, wire::Phase::Idle, ExitCause::ProviderExited);
        rig.left(BUSY, wire::Phase::Starting, ExitCause::ProviderExited);
        rig.left(QUIT, wire::Phase::Idle, ExitCause::Quit);
        // Quit in a turn, as Codex exits cleanly on SIGTERM mid-turn.
        rig.left(CUT_OFF, wire::Phase::Starting, ExitCause::Quit);
        rig.left(TERMED, wire::Phase::Idle, ExitCause::ProviderExited);
        rig.left(FAILED, wire::Phase::Idle, ExitCause::ProviderExited);
        for (agent, (code, signal)) in [
            (PARENT, signalled),
            (BUSY, signalled),
            (TERMED, (Some(143), None)),
            (FAILED, (Some(1), None)),
        ] {
            let mut row = rig.row(agent).unwrap();
            row.exit_code = code;
            row.exit_signal = signal;
            rig.daemon.store.put_agent(&row).unwrap();
        }
        let mut resumed = Vec::new();
        for agent in [PARENT, BUSY, QUIT, CUT_OFF, TERMED, FAILED] {
            let out = rig.step(Input::ControlClosed {
                agent,
                ended: Ended::Away,
            });
            if job_of(&out).is_some() {
                resumed.push(agent);
            }
        }
        rig.step(Input::Swept);
        let read = |rig: &Rig, agent| {
            let row = rig.row(agent).unwrap();
            (row.lifecycle, row.exit_cause)
        };
        let live = Lifecycle::Live as i32;
        let exited = Lifecycle::Exited as i32;
        if rebooted {
            for agent in [PARENT, QUIT, TERMED] {
                assert_eq!(read(&rig, agent), (live, ExitCause::Suspended as i32));
            }
            assert_eq!(resumed, [BUSY, CUT_OFF], "cut off in its turn: continued");
        } else {
            for agent in [QUIT, CUT_OFF] {
                assert_eq!(read(&rig, agent), (exited, ExitCause::Quit as i32));
            }
            for agent in [PARENT, TERMED] {
                assert_eq!(
                    read(&rig, agent),
                    (exited, ExitCause::ProviderExited as i32)
                );
            }
            assert!(resumed.is_empty(), "{resumed:?}");
        }
        assert_eq!(
            read(&rig, FAILED),
            (exited, ExitCause::ProviderExited as i32)
        );
    }
}

/// A provider subagent runs inside its host's provider process, so it
/// ends with that process however the host's row is left: a reboot
/// that kills the host before its journal could say so leaves no
/// subagent live under a row with no process. One still running is
/// the host's work under way, so an idle host with one is continued
/// as one cut off in its turn; an idle host whose subagents had ended
/// is suspended, with its ended subagents as they were.
#[test]
fn after_a_reboot_a_hosts_live_provider_subagents_end_and_it_is_continued() {
    const SUB: AgentId = AgentId(*b"sub-000000000000");
    const DONE_SUB: AgentId = AgentId(*b"done-sub-0000000");
    let mut rig = suspension_rig(true);
    rig.left(PARENT, wire::Phase::Idle, ExitCause::Unspecified);
    rig.left(OTHER, wire::Phase::Idle, ExitCause::Unspecified);
    let subagent = |rig: &Rig, agent: AgentId, host: AgentId, live: bool| {
        let mut row = AgentRow::new(rig.daemon.own_key(agent), wire::Kind::Codex, "/src");
        row.parent = Some(rig.daemon.own_key(host));
        row.native = Some(wire::NativeChild {
            provider_child_id: format!("thread-{}", agent.0[0]),
        });
        row.status.phase = wire::Phase::Working as i32;
        if !live {
            row.lifecycle = Lifecycle::Exited as i32;
            row.exit_cause = ExitCause::Finished as i32;
        }
        row
    };
    let rows = [
        subagent(&rig, SUB, PARENT, true),
        subagent(&rig, DONE_SUB, OTHER, false),
    ];
    rig.daemon.store.put_agents(&rows).unwrap();
    let mut resumed = Vec::new();
    for agent in [PARENT, OTHER] {
        let out = rig.step(Input::ControlClosed {
            agent,
            ended: Ended::Away,
        });
        if job_of(&out).is_some() {
            resumed.push(agent);
        }
    }
    rig.step(Input::Swept);

    assert_eq!(resumed, [PARENT], "its subagent's work was cut off");
    let sub = rig.row(SUB).unwrap();
    assert_eq!(
        (sub.lifecycle, sub.exit_cause),
        (Lifecycle::Exited as i32, ExitCause::EndedWhileAway as i32),
        "the subagent ended with its host's process"
    );
    let other = rig.row(OTHER).unwrap();
    assert_eq!(
        (other.lifecycle, other.exit_cause),
        (Lifecycle::Live as i32, ExitCause::Suspended as i32)
    );
    let done = rig.row(DONE_SUB).unwrap();
    assert_eq!(
        done.exit_cause,
        ExitCause::Finished as i32,
        "left as it was"
    );
}

#[test]
fn a_daemon_asked_to_stop_records_no_more_exits() {
    let mut rig = suspension_rig(false);
    rig.step(Input::Swept);
    rig.live(PARENT, "lead", None);
    rig.live(CHILD, "scout", Some(PARENT));
    rig.step(Input::ControlClosed {
        agent: PARENT,
        ended: Ended::Exited,
    });
    rig.step(Input::Stopping);
    let out = rig.step(Input::Timer {
        id: TimerId::Grace(PARENT),
    });
    let out_too = rig.step(Input::ControlClosed {
        agent: CHILD,
        ended: Ended::Exited,
    });
    for agent in [PARENT, CHILD] {
        assert_eq!(rig.row(agent).unwrap().lifecycle, Lifecycle::Live as i32);
    }
    assert!(stops(&out, CHILD).is_empty() && stops(&out_too, CHILD).is_empty());
}

#[test]
fn a_resume_after_a_suspension_keeps_the_run_and_any_other_starts_a_new_one() {
    let mut rig = suspension_rig(false);
    rig.step(Input::Swept);
    rig.live(PARENT, "lead", None);
    rig.suspend(PARENT);
    let (_, out) = rig.call(ClientRequest::ResumeAgent(Box::new(Resume {
        agent: PARENT,
        bootstrap: None,
        starts: Startable::Any,
    })));
    rig.resume_through(&out, 2);
    assert_eq!(rig.daemon.store.run_start(&PARENT.0).unwrap(), Some(1));
    rig.step(Input::AgentHello { agent: PARENT });

    rig.call(ClientRequest::KillAgent { agent: PARENT });
    rig.step(Input::ControlClosed {
        agent: PARENT,
        ended: Ended::Exited,
    });
    assert_eq!(
        rig.row(PARENT).unwrap().exit_cause,
        ExitCause::Killed as i32
    );
    let (_, out) = rig.call(ClientRequest::ResumeAgent(Box::new(Resume {
        agent: PARENT,
        bootstrap: None,
        starts: Startable::Any,
    })));
    rig.resume_through(&out, 3);
    assert_eq!(rig.daemon.store.run_start(&PARENT.0).unwrap(), Some(3));
}

/// A restart caught a close after its filing was stored and before the
/// suspension it met was finished: the row is live, closed and
/// suspended. The start marks it exited as stopped, so nothing resumes
/// it and undoes the close, with the experiment on or off.
#[test]
fn a_closed_row_left_suspended_is_marked_stopped_at_start() {
    for mut rig in [suspension_rig(true), suspension_rig(false), {
        let mut rig = rig();
        rig.daemon.families.swept = false;
        rig
    }] {
        rig.left(PARENT, wire::Phase::Idle, ExitCause::Suspended);
        let mut row = rig.row(PARENT).unwrap();
        row.filing = wire::Filing::Closed as i32;
        rig.daemon.store.put_agent(&row).unwrap();
        rig.step(Input::ControlClosed {
            agent: PARENT,
            ended: Ended::Away,
        });
        let row = rig.row(PARENT).unwrap();
        assert_eq!(
            (row.lifecycle, row.exit_cause),
            (Lifecycle::Exited as i32, ExitCause::Stopped as i32)
        );
        assert!(row.is_closed());
    }
}
