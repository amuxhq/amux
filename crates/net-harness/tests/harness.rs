//! The harness's own conformance: topologies validate, real agents run on
//! each fake provider, the driven clock is the one every daemon's policy
//! timers sleep on, each fault verb installs its fault, observations fail
//! when their predicate is stuck, the block invariant catches a broken
//! replica, and the door serves a topology to a real client.

use std::io::Write as _;
use std::net::TcpStream;
use std::process::Stdio;
use std::time::{Duration, Instant};

use net_harness::observe::{self, Mark, marks};
use net_harness::{
    AgentDecl, FakeKind, Faults, HostDecl, JournalCut, Net, NetError, PATIENCE, Stuck, Topology,
    TopologyError, UdpGate, holds_for, until, until_within,
};
use provider_fakes::script::Step;
use serde_json::Value;
use store::{Absorb, AgentRow};
use wire::{SessionEvent, session_event};

use crate::support::{gate, says, text};

/// Whether a turn's end record has been seen: the last thing its turn
/// writes, so the agent's journal is settled once this shows.
fn turn_ended(events: &[SessionEvent]) -> bool {
    events.iter().any(|event| match &event.of {
        Some(session_event::Of::Turn(entry)) => entry
            .turn
            .as_ref()
            .is_some_and(|turn| turn.ended_at_ms.is_some()),
        _ => false,
    })
}

#[test]
fn a_topology_rejects_unknown_and_duplicate_names_before_anything_starts() {
    let two = || Topology::new().host("a").host("b");
    let cases: Vec<(Topology, &str)> = vec![
        (Topology::new(), "at least one host"),
        (two().host("a"), "declared twice"),
        (Topology::new().host("a b"), "non-empty word"),
        (two().link("a", "c"), "unknown host \"c\""),
        (two().link("a", "a"), "linked to itself"),
        (two().link("a", "b").link("b", "a"), "linked twice"),
        (two().agent(AgentDecl::new("x", "c")), "unknown host \"c\""),
        (
            two()
                .agent(AgentDecl::new("x", "a"))
                .agent(AgentDecl::new("x", "b")),
            "agent \"x\" is declared twice",
        ),
        (
            two()
                .agent(AgentDecl::new("child", "a").parent("parent"))
                .agent(AgentDecl::new("parent", "b")),
            "not declared before it",
        ),
        (
            two().agent(AgentDecl::new("x", "a").branch("feature")),
            "names a branch",
        ),
        (
            two().agent(AgentDecl::new("x", "a").cwd("/tmp").branch("feature")),
            "names a branch",
        ),
        (
            Topology::new().host_decl(HostDecl {
                name: "a".to_owned(),
                process: true,
                router: Some(net_harness::RouterKind::Strict),
                ..HostDecl::default()
            }),
            "a router stands only in front of an in-process host",
        ),
    ];
    for (topology, expected) in cases {
        let error = topology.validate().expect_err(expected).to_string();
        assert!(
            error.contains(expected),
            "{error:?} should say {expected:?}"
        );
    }
    two()
        .link("a", "b")
        .agent(AgentDecl::new("parent", "a"))
        .agent(AgentDecl::new("child", "b").parent("parent"))
        .validate()
        .unwrap();

    // The JSON loader reads script files beside the topology and holds the
    // same rules.
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("hello.json"),
        r#"{"steps": [{"text": {"chunks": ["hello"]}}, "turn_end"]}"#,
    )
    .unwrap();
    let path = dir.path().join("topology.json");
    std::fs::write(
        &path,
        r#"{"hosts": [{"name": "a"}],
            "agents": [{"name": "x", "host": "a", "kind": "codex", "script_file": "hello.json"}]}"#,
    )
    .unwrap();
    let loaded = Topology::load(&path).unwrap();
    assert_eq!(loaded.agents[0].kind, FakeKind::Codex);
    assert_eq!(
        loaded.agents[0].script.as_ref().unwrap().steps,
        vec![text("hello"), Step::TurnEnd]
    );
    std::fs::write(&path, r#"{"hosts": [{"name": "a", "router": "strict"}]}"#).unwrap();
    assert_eq!(
        Topology::load(&path).unwrap().hosts[0].router,
        Some(net_harness::RouterKind::Strict)
    );
    std::fs::write(&path, r#"{"hosts": [{"name": "a", "colour": "red"}]}"#).unwrap();
    assert!(matches!(
        Topology::load(&path),
        Err(TopologyError::Parse { .. })
    ));
}

#[tokio::test(start_paused = true)]
async fn the_polling_waiters_fail_on_a_false_a_broken_or_a_hung_check() {
    let deadline = Duration::from_secs(1);
    let never = until_within("never", deadline, || async { Err::<(), _>("still no") }).await;
    match &never {
        Err(Stuck::Deadline { seen, .. }) => assert_eq!(seen, "still no"),
        other => panic!("{other:?}"),
    }
    let hung = until_within("hung", deadline, std::future::pending::<Result<(), String>>).await;
    assert!(matches!(hung, Err(Stuck::Hung { .. })), "{hung:?}");
    until_within("at once", deadline, || async { Ok::<_, String>(()) })
        .await
        .unwrap();

    let broke = holds_for("broken", deadline, || async { false }).await;
    assert!(matches!(broke, Err(Stuck::Broke { .. })), "{broke:?}");
    // The old stability waiter passed here: its check timed out and it
    // took the silence for the condition holding.
    let silent = holds_for("silent", deadline, std::future::pending::<bool>).await;
    assert!(matches!(silent, Err(Stuck::Hung { .. })), "{silent:?}");
    holds_for("steady", deadline, || async { true })
        .await
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_real_agent_runs_on_each_fake_and_its_stream_opens_with_a_snapshot() {
    let mut topology = Topology::new().host("desk");
    let mut fakes = vec![("sdk", FakeKind::ClaudeSdk), ("codex", FakeKind::Codex)];
    // out of scope on Windows: terminal Claude (claude_pty)
    if !cfg!(windows) {
        fakes.insert(0, ("pty", FakeKind::ClaudePty));
    }
    let names: Vec<&str> = fakes.iter().map(|(name, _)| *name).collect();
    for (name, kind) in fakes {
        topology = topology.agent(
            AgentDecl::new(name, "desk")
                .kind(kind)
                .steps(vec![text(&format!("hello from {name}")), Step::TurnEnd])
                .prompt("say hello")
                .cwd(name)
                .branch(&format!("{name}-work")),
        );
    }
    let net = Net::start(topology).await.unwrap();
    for name in names {
        let mut observer = net.observe("desk", name, 50).await.unwrap();
        let wanted = format!("hello from {name}");
        let events = observer
            .observe_until(|events| says(events, &wanted), PATIENCE)
            .await
            .unwrap();
        assert!(
            matches!(marks(&events[..2])[..], [Mark::Opening(_), Mark::Snapshot]),
            "{name}: a stream opens with its generation and the snapshot"
        );
        println!("{name}:\n{}", observer.transcript());
        // Its folder is a repository on the branch it declares, which its
        // row reports.
        let branch = format!("{name}-work");
        observer
            .observe_until(
                |events| {
                    events.iter().any(|event| match &event.of {
                        Some(session_event::Of::Snapshot(snapshot)) => snapshot
                            .status()
                            .git
                            .as_ref()
                            .is_some_and(|git| git.branch.as_deref() == Some(branch.as_str())),
                        _ => false,
                    })
                },
                PATIENCE,
            )
            .await
            .unwrap();
    }
    net.shutdown().await.unwrap();
}

/// Waits until both daemons' retention sweeps sleep until `at`.
async fn sweeps_asleep(clock: &net_harness::DrivenClock, at: i64) {
    net_harness::until(&format!("both retention sweeps asleep until {at}"), || {
        let sleeping = clock.sleeping();
        async move {
            let asleep = sleeping.iter().filter(|until| **until == at).count();
            (asleep == 2)
                .then_some(())
                .ok_or_else(|| format!("{asleep} asleep until {at}; sleeping: {sleeping:?}"))
        }
    })
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn every_daemon_sleeps_its_policy_timers_on_the_driven_clock() {
    let net = Net::start(Topology::new().host("a").host("b"))
        .await
        .unwrap();
    let clock = net.clock().expect("a driven net").clone();
    let start = net.now_ms();
    let interval = node::Launch::default().retention_interval_ms;
    // Each daemon's retention sweep ran at start and sleeps one interval on
    // the driven clock; wall time passing wakes neither.
    sweeps_asleep(&clock, start + interval).await;
    // A window: nothing gates the wall, so the only proof policy time
    // ignores it is that it stays put while the wall moves.
    holds_for(
        "policy time to ignore the wall",
        Duration::from_millis(200),
        || async { net.now_ms() == start },
    )
    .await
    .unwrap();

    net.advance(Duration::from_millis(interval as u64)).unwrap();
    sweeps_asleep(&clock, start + 2 * interval).await;
    net.shutdown().await.unwrap();
}

// quarantine:
//   since: 2026-12-02
//   main: 46095143c7
//   platforms: linux, macos
//   rate: 1/2 under --load (failed round 2 of 50)
//   repro: just flaky --load --ignored //crates/net-harness:integration harness::a_rewound_host_loses_what_the_drive_never_got_under_a_new_generation 50
//   symptom: post-rewind observe_until(caught_up) misses "one" when Turn 1 arrives folded
#[ignore = "quarantine: post-rewind observe_until(caught_up) misses \"one\" when Turn 1 arrives folded"]
#[tokio::test(flavor = "multi_thread")]
async fn a_rewound_host_loses_what_the_drive_never_got_under_a_new_generation() {
    let topology = Topology::new().host("desk").agent(
        AgentDecl::new("worker", "desk")
            .steps(vec![text("one"), Step::TurnEnd, text("two"), Step::TurnEnd])
            .prompt("first"),
    );
    let mut net = Net::start(topology).await.unwrap();
    let generation = net.generation("desk").unwrap();
    let key = net.agent("worker").unwrap().key();
    let mut observer = net.observe("desk", "worker", 50).await.unwrap();
    observer
        .observe_until(|events| says(events, "one"), PATIENCE)
        .await
        .unwrap();
    // Everything the agent wrote so far is committed, then reaches the
    // drive.
    net_harness::until("the journal read to its end", || async {
        let end = net.journal_end("worker").unwrap();
        let key = key.clone();
        let cursor = net
            .runtime("desk")
            .unwrap()
            .read_store(move |store| store.cursor(&key).unwrap())
            .await
            .unwrap();
        (cursor == end)
            .then_some(())
            .ok_or_else(|| format!("cursor {cursor} of {end}"))
    })
    .await
    .unwrap();
    let durable = net.journal_end("worker").unwrap();
    assert!(matches!(
        net.rewind_host("desk", &[]).await,
        Err(NetError::NoCheckpoint(_))
    ));
    net.checkpoint_host("desk").await.unwrap();

    net.send("worker", "second").await.unwrap();
    observer
        .observe_until(|events| says(events, "two"), PATIENCE)
        .await
        .unwrap();

    net.rewind_host(
        "desk",
        &[JournalCut {
            agent: "worker".to_owned(),
            byte: durable,
        }],
    )
    .await
    .unwrap();
    assert_eq!(
        net.generation("desk").unwrap(),
        generation + 1,
        "an unclean start under a new boot is a new generation"
    );
    assert_eq!(net.journal_end("worker").unwrap(), durable);
    let mut after = net.observe("desk", "worker", 50).await.unwrap();
    let events = after
        .observe_until(observe::caught_up, PATIENCE)
        .await
        .unwrap();
    assert!(says(events, "one"), "{}", after.transcript());
    assert!(!says(events, "two"), "{}", after.transcript());
    let agent = net
        .runtime("desk")
        .unwrap()
        .agent(net.agent("worker").unwrap().id)
        .await
        .unwrap();
    assert_eq!(
        agent.lifecycle,
        wire::Lifecycle::Exited as i32,
        "the power took the agent too"
    );
    net.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_block_invariant_holds_at_the_origin_and_catches_a_replica_with_a_hole() {
    // The attic is linked to nothing, so no source writes its replica and
    // the hole written there by hand stays.
    let topology = Topology::new()
        .host("desk")
        .host("laptop")
        .host("attic")
        .link("desk", "laptop")
        .agent(
            AgentDecl::new("worker", "desk")
                .steps(vec![text("one"), text("two"), text("three"), Step::TurnEnd])
                .prompt("count"),
        );
    let net = Net::start(topology).await.unwrap();
    // The check wants a settled block: wait for the turn's end, the last
    // row the turn writes, not its last text.
    let mut observer = net.observe("desk", "worker", 50).await.unwrap();
    observer.observe_until(turn_ended, PATIENCE).await.unwrap();
    net.assert_block_invariant("desk", "worker").await.unwrap();
    net.assert_block_invariant("attic", "worker").await.unwrap();
    // The laptop follows the desk: once settled, its block is the desk's.
    let mut replica = net.observe("laptop", "worker", 50).await.unwrap();
    replica
        .observe_until(
            |events| turn_ended(events) && observe::caught_up(events),
            PATIENCE,
        )
        .await
        .unwrap();
    net.assert_block_invariant("laptop", "worker")
        .await
        .unwrap();

    // A replica in the attic that skipped a row: the check names the hole.
    let worker = net.agent("worker").unwrap().clone();
    let key = worker.key();
    let (origin, snapshot) = {
        let runtime = net.runtime("desk").unwrap();
        let key = key.clone();
        runtime
            .read_store(move |store| {
                let snapshot = store.agent(&key).unwrap().and_then(|row| row.snapshot);
                (
                    store.last_n(&key, 50).unwrap(),
                    snapshot.unwrap_or_default(),
                )
            })
            .await
            .unwrap()
    };
    assert!(origin.len() >= 3, "{origin:#?}");
    let mut holed = origin.clone();
    holed.remove(1);
    {
        // Written through a connection of the test's own, beside the
        // daemon's.
        let runtime = net.runtime("attic").unwrap();
        let mut store = store::Sqlite::open(
            &runtime.dir().join(node::STORE),
            runtime.host().as_bytes().to_vec(),
        )
        .unwrap();
        store
            .put_agent(&AgentRow::new(key.clone(), wire::Kind::ClaudeSdk, "/"))
            .unwrap();
        store
            .absorb(
                &key,
                Absorb::Reset {
                    turns: Vec::new(),
                    tail: holed,
                    snapshot,
                    generation: 1,
                },
            )
            .unwrap();
    }
    let broken = net
        .assert_block_invariant("attic", "worker")
        .await
        .expect_err("a hole breaks the block");
    let NetError::Block(violation) = &broken else {
        panic!("a block violation, not {broken:?}");
    };
    assert!(violation.problem.contains("hole"), "{violation}");
    println!("{violation}");
    net.shutdown().await.unwrap();
}

fn wall() -> net_harness::NetOptions {
    net_harness::NetOptions {
        clock: net_harness::ClockMode::Wall,
        ..net_harness::NetOptions::default()
    }
}

fn lan_host(name: &str) -> HostDecl {
    HostDecl {
        name: name.to_owned(),
        lan: true,
        ..HostDecl::default()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_empty_net_grows_hosts_links_and_accounts_and_sheds_them_while_it_runs() {
    let mut net = Net::start_with(Topology::new(), net_harness::NetOptions::default())
        .await
        .unwrap();
    assert!(net.host_names().is_empty(), "a net may start with no host");
    net.add_host(lan_host("desk")).await.unwrap();
    net.add_host(lan_host("laptop")).await.unwrap();
    assert!(matches!(
        net.add_host(lan_host("desk")).await,
        Err(NetError::Topology(TopologyError::DuplicateHost(..)))
    ));
    net.add_link("desk", "laptop").await.unwrap();
    assert!(net.link_up("desk", "laptop").await);
    net.spawn(
        AgentDecl::new("worker", "desk")
            .steps(vec![text("grown"), Step::TurnEnd])
            .prompt("go"),
    )
    .await
    .unwrap();
    net.settle("worker").await.unwrap();
    let mut laptop = net.observe_inventory("laptop").await.unwrap();
    laptop
        .observe_until(
            |events| {
                observe::inventory_agents(events)
                    .iter()
                    .any(|agent| agent.name == "worker")
            },
            PATIENCE,
        )
        .await
        .unwrap();

    net.remove_link("desk", "laptop").await.unwrap();
    net.wait_link("desk", "laptop", false).await.unwrap();
    assert!(net.topology().links.is_empty());

    net.add_account(net_harness::AccountDecl {
        name: "ada".to_owned(),
        tier: net_harness::TierDecl::Pro,
    })
    .await
    .unwrap();
    assert!(net.relay().is_ok(), "the first account starts the relay");
    net.add_host(HostDecl {
        account: Some("ada".to_owned()),
        ..lan_host("phone-less")
    })
    .await
    .unwrap();

    let removed = net.host("laptop").unwrap().clone();
    net.remove_host("laptop").await.unwrap();
    assert_eq!(net.host_names(), vec!["desk", "phone-less"]);
    assert!(matches!(net.host("laptop"), Err(NetError::NoHost(..))));
    // A host added under a removed one's name is a new machine, not the
    // removed one coming back with its profile and agents.
    net.add_host(lan_host("laptop")).await.unwrap();
    let added = net.host("laptop").unwrap();
    assert_ne!(added.dir, removed.dir);
    assert_ne!(added.host_id, removed.host_id);
    net.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_gate_reorders_jitters_and_caps_the_rate_of_what_it_passes() {
    async fn pass(faults: Faults, count: usize, size: usize) -> (Vec<u8>, Duration) {
        let sink = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let gate = UdpGate::bind(Some(sink.local_addr().unwrap())).unwrap();
        gate.set_faults(faults);
        let sender = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let started = Instant::now();
        for n in 0..count {
            let mut datagram = vec![0_u8; size.max(1)];
            datagram[0] = n as u8;
            sender.send_to(&datagram, gate.addr()).await.unwrap();
        }
        let mut order = Vec::new();
        let mut buffer = vec![0_u8; 65_536];
        while order.len() < count {
            let (_, _) = tokio::time::timeout(Duration::from_secs(10), sink.recv_from(&mut buffer))
                .await
                .expect("every datagram arrives")
                .unwrap();
            order.push(buffer[0]);
        }
        (order, started.elapsed())
    }
    let in_order: Vec<u8> = (0..40).collect();

    let (order, _) = pass(
        Faults {
            delay: Duration::from_millis(5),
            jitter: Duration::from_millis(20),
            ..Faults::default()
        },
        40,
        1,
    )
    .await;
    assert_eq!(order, in_order, "jitter alone keeps the wire's order");

    let (order, _) = pass(
        Faults {
            delay: Duration::from_millis(20),
            reorder_percent: 50,
            ..Faults::default()
        },
        40,
        1,
    )
    .await;
    let mut sorted = order.clone();
    sorted.sort_unstable();
    assert_eq!(sorted, in_order, "reordering loses nothing");
    assert_ne!(order, in_order, "half held back: some are overtaken");

    // Ten kilobytes at ten a second take a second, within the second's
    // worth the gate queues before it drops.
    let (_, took) = pass(
        Faults {
            rate_bytes_per_sec: 10_000,
            ..Faults::default()
        },
        10,
        1_000,
    )
    .await;
    assert!(
        took >= Duration::from_millis(800),
        "the rate cap spaces them out: {took:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_process_host_pairs_for_real_through_gates_that_cut_it_and_survives_a_crash() {
    assert!(matches!(
        Net::start(Topology::new().host_decl(HostDecl {
            process: true,
            ..lan_host("box")
        }))
        .await,
        Err(NetError::Process { .. })
    ));

    let mut net = Net::start_with(
        Topology::new(),
        net_harness::NetOptions {
            gated_lan: true,
            ..wall()
        },
    )
    .await
    .unwrap();
    net.add_host(HostDecl {
        process: true,
        discovery: true,
        ..lan_host("box")
    })
    .await
    .unwrap();
    net.add_host(HostDecl {
        discovery: true,
        ..lan_host("desk")
    })
    .await
    .unwrap();
    assert!(net.host("box").unwrap().process);
    net.add_link("desk", "box").await.unwrap();
    assert!(net.link_up("desk", "box").await);

    net.spawn(
        AgentDecl::new("worker", "box")
            .steps(vec![
                text("from a process"),
                Step::TurnEnd,
                text("while cut"),
                Step::TurnEnd,
                text("after the crash"),
                Step::TurnEnd,
            ])
            .prompt("go"),
    )
    .await
    .unwrap();
    let ended = net.turn_ended("worker", 1).await.unwrap();
    // The desk serves the session only once it holds the agent's row;
    // asked before that row arrives, it answers that it has no such agent.
    net.fence("desk", "worker", ended).await.unwrap();
    let mut replica = net.observe("desk", "worker", 50).await.unwrap();
    replica
        .observe_until(|events| says(events, "from a process"), PATIENCE)
        .await
        .unwrap();

    // The pair's gate cuts a link the hosts made by pairing, silently, as
    // a dead network does: nothing crosses until it is restored, and then
    // what was held back arrives.
    net.sever_link("desk", "box").unwrap();
    net.send("worker", "again").await.unwrap();
    net.turn_ended("worker", 2).await.unwrap();
    assert!(
        replica
            .observe_until(|events| says(events, "while cut"), Duration::from_secs(2))
            .await
            .is_err(),
        "nothing crosses a cut link"
    );
    net.restore_link("desk", "box").await.unwrap();
    replica
        .observe_until(|events| says(events, "while cut"), PATIENCE)
        .await
        .unwrap();

    // A crash kills the daemon process; its agent runs on in its grace and
    // the next daemon adopts it.
    net.kill_daemon("box").await.unwrap();
    assert!(!net.is_up("box"));
    net.restart_daemon("box").await.unwrap();
    net.send("worker", "once more").await.unwrap();
    net.turn_ended("worker", 3).await.unwrap();

    assert!(
        net.checkpoint_host("box").await.is_err(),
        "reaching into a process's store is refused"
    );
    net.stop_daemon("box").await.unwrap();
    assert!(!net.is_up("box"));

    // Removed, it is gone for good: no daemon left running, and no longer
    // advertised to browsers.
    net.restart_daemon("box").await.unwrap();
    let removed = net.host("box").unwrap().clone();
    assert!(net.advertised().contains(&removed.host_id));
    remove_leaving_nothing(&mut net, "box", 1).await;
    assert!(
        !net.advertised().contains(&removed.host_id),
        "a removed host is not advertised"
    );
    net.shutdown().await.unwrap();
}

/// Removes the process host `host`, whose `expected` processes (the
/// daemon, and its supervisor when it has one) are pinned first: each has
/// exited once the removal returns, or soon after, and the front door no
/// longer answers.
async fn remove_leaving_nothing(net: &mut Net, host: &str, expected: usize) {
    let pinned = net.host_processes(host).await.unwrap();
    assert_eq!(pinned.len(), expected, "{host}'s processes are found");
    let front_door = net.host(host).unwrap().front_door.clone();
    net.remove_host(host).await.unwrap();
    until("nothing of the removed host to run on", || {
        let left: Vec<u32> = pinned
            .iter()
            .filter(|process| process.alive())
            .map(|process| process.pid())
            .collect();
        async move {
            if left.is_empty() {
                Ok(())
            } else {
                Err(format!("still running: {left:?}"))
            }
        }
    })
    .await
    .unwrap();
    assert!(
        agent_dir::local_socket::connect(&front_door).await.is_err(),
        "the removed host's front door answers nothing"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_supervised_host_takes_a_published_release_and_rolls_back_a_broken_one() {
    let mut net = Net::start_with(Topology::new(), wall()).await.unwrap();
    net.add_host(HostDecl {
        supervised: true,
        ..lan_host("box")
    })
    .await
    .unwrap();
    let install = net
        .host("box")
        .unwrap()
        .dir
        .join("install")
        .join(os::paths::exe_name("amux"));
    let supervisor_log = net.host("box").unwrap().data_dir.join("supervisor.log");
    // The installed binary's version, read as an until's probe: async and
    // killed if the wait's deadline passes, so a slow start reports what it
    // saw rather than holding the test past its runner's limit.
    let version = || {
        let install = install.clone();
        async move {
            tokio::process::Command::new(&install)
                .arg("--version")
                .stdin(Stdio::null())
                .kill_on_drop(true)
                .output()
                .await
                .ok()
                .filter(|output| output.status.success())
                .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
                .unwrap_or_default()
        }
    };
    let before = version().await;
    assert!(
        before.ends_with(net_harness::SUPERVISED_VERSION),
        "{before}"
    );
    println!("box runs {before} under its supervisor");

    net.publish_release("0.0.2", "stable", None, false)
        .await
        .unwrap();
    println!("0.0.2 published");
    // The supervisor's log is read every look; the binary, which takes a
    // process to read, only once the log says the supervisor took it.
    until("the supervisor to run 0.0.2", || async {
        let log = std::fs::read_to_string(&supervisor_log).unwrap_or_default();
        if !log.contains("supervising version=\"0.0.2\"") {
            return Err("not supervising 0.0.2 yet".to_owned());
        }
        let now = version().await;
        now.ends_with("0.0.2").then_some(()).ok_or(now)
    })
    .await
    .unwrap();
    println!("box runs 0.0.2");

    net.publish_release("0.0.3", "stable", None, true)
        .await
        .unwrap();
    println!("a broken 0.0.3 published");
    until(
        "the supervisor to reject 0.0.3 and put 0.0.2 back",
        || async {
            let log = std::fs::read_to_string(&supervisor_log).unwrap_or_default();
            if !(log.contains("rejected=0.0.3") && log.contains("put prev back")) {
                return Err("0.0.3 not rejected yet".to_owned());
            }
            let now = version().await;
            now.ends_with("0.0.2").then_some(()).ok_or(now)
        },
    )
    .await
    .unwrap();
    println!("0.0.3 rejected and 0.0.2 put back");
    // Putting prev back only starts its daemon: the crash below needs one
    // serving, and the binary on disk says nothing of the process.
    until("0.0.2's daemon to serve again", || async {
        let mut door = net
            .front_door("box")
            .await
            .map_err(|error| error.to_string())?;
        let serving = door
            .get_installation(wire::GetInstallationRequest {})
            .await
            .map_err(|error| error.to_string())?
            .into_inner()
            .installation
            .map(|installation| installation.version)
            .unwrap_or_default();
        serving
            .ends_with("0.0.2")
            .then_some(())
            .ok_or_else(|| format!("serving {serving:?}"))
    })
    .await
    .unwrap();
    println!("0.0.2's daemon serves again");

    // A crash under a supervisor is followed by a start it makes itself.
    net.kill_daemon("box").await.unwrap();
    println!("box's daemon killed");
    net.spawn(
        AgentDecl::new("worker", "box")
            .steps(vec![text("after the crash"), Step::TurnEnd])
            .prompt("go"),
    )
    .await
    .unwrap();
    net.turn_ended("worker", 1).await.unwrap();
    println!("an agent ran after the crash");
    // Removing it takes the supervisor with the daemon.
    remove_leaving_nothing(&mut net, "box", 2).await;
    net.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn removing_a_host_leaves_a_host_whose_name_it_starts_alone() {
    let mut net = Net::start_with(Topology::new(), net_harness::NetOptions::default())
        .await
        .unwrap();
    net.add_host(lan_host("desk")).await.unwrap();
    net.add_host(lan_host("desk2")).await.unwrap();
    net.spawn(
        AgentDecl::new("held", "desk2")
            .steps(vec![gate("go"), text("still here"), Step::TurnEnd])
            .prompt("wait"),
    )
    .await
    .unwrap();
    net.remove_host("desk").await.unwrap();
    net.open_gate("go").unwrap();
    net.turn_ended("held", 1).await.unwrap();
    net.shutdown().await.unwrap();
}

/// The plan the net's account service gives `account` when the phone
/// reads it: the `access` of its answer to `/api/graphql`.
fn plan(net: &Net, account: &str) -> Value {
    let url = net.relay().unwrap().url().to_owned();
    let addr = url.trim_start_matches("http://");
    let body = r#"{"query":"{ me { access { pro until grant { __typename } } } }"}"#;
    let mut stream = TcpStream::connect(addr).unwrap();
    let token = net_harness::Relay::login(account);
    write!(
        stream,
        "POST /api/graphql HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {token}\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut answer = String::new();
    std::io::Read::read_to_string(&mut stream, &mut answer).unwrap();
    let (_, json) = answer.split_once("\r\n\r\n").expect("an HTTP answer");
    serde_json::from_str::<Value>(json).unwrap()["data"]["me"]["access"].take()
}

/// A changed plan reaches a host running as its own process as at once as
/// one in the net's process, and the plan read a phone makes says the same:
/// given access while Pro, access that ended when it went Free.
#[tokio::test(flavor = "multi_thread")]
async fn a_changed_tier_reaches_a_process_host_and_the_plan_read_at_once() {
    let mut net = Net::start_with(Topology::new().relay(&["ada"]), wall())
        .await
        .unwrap();
    net.add_host(HostDecl {
        process: true,
        account: Some("ada".to_owned()),
        ..HostDecl {
            name: "box".to_owned(),
            ..HostDecl::default()
        }
    })
    .await
    .unwrap();
    let tier = async |net: &Net| {
        net.front_door("box")
            .await
            .unwrap()
            .list_profiles(wire::ListProfilesRequest {})
            .await
            .unwrap()
            .into_inner()
            .profiles[0]
            .relay_connected()
            .map(wire::RelayConnected::tier)
    };
    assert_eq!(tier(&net).await, Some(wire::Tier::Pro));
    assert_eq!(plan(&net, "ada")["pro"], true);

    let said = net
        .set_tier("ada", net_harness::TierDecl::Free)
        .await
        .unwrap();
    assert!(said.installed.contains("box learned it"), "{said:?}");
    assert_eq!(
        tier(&net).await,
        Some(wire::Tier::Free),
        "box knows at once"
    );
    let lapsed = plan(&net, "ada");
    assert_eq!(lapsed["pro"], false, "{lapsed}");
    assert!(lapsed["until"].is_string(), "the access ended: {lapsed}");
    assert_eq!(
        net.topology().relay.as_ref().unwrap().accounts[0].tier,
        net_harness::TierDecl::Free,
        "the net's own account of it, which `ctl status` prints, follows"
    );

    net.set_tier("ada", net_harness::TierDecl::Pro)
        .await
        .unwrap();
    assert_eq!(tier(&net).await, Some(wire::Tier::Pro));
    assert_eq!(plan(&net, "ada")["until"], Value::Null);
    net.shutdown().await.unwrap();
}

/// Two in-process hosts with no LAN between them, for links a test makes
/// by hand.
#[cfg(not(windows))] // out of scope on Windows: SSH with a Windows machine at the far end
fn bare_host(name: &str) -> HostDecl {
    HostDecl {
        name: name.to_owned(),
        ..HostDecl::default()
    }
}

/// Waits until `near` reaches `far` by `via`, as `near` sees it.
async fn until_route(net: &Net, near: &str, far: &str, via: node::harness::LiveRoute) {
    let edge = net.edge(near).unwrap();
    let far_id = net.host(far).unwrap().host_id;
    until(&format!("{near} to reach {far} {via:?}"), || {
        let edge = edge.clone();
        async move {
            let seen = edge.via(far_id).await;
            (seen == via).then_some(()).ok_or(format!("{seen:?}"))
        }
    })
    .await
    .unwrap();
}

#[cfg(not(windows))] // out of scope on Windows: SSH with a Windows machine at the far end
#[tokio::test(flavor = "multi_thread")]
async fn the_ssh_stand_in_carries_a_link_into_the_far_hosts_link_socket() {
    let mut net = Net::start_with(Topology::new(), net_harness::NetOptions::default())
        .await
        .unwrap();
    net.add_host(bare_host("desk")).await.unwrap();
    net.add_host(bare_host("laptop")).await.unwrap();
    let desk = net.host("desk").unwrap().clone();
    let target = net.ssh_target("desk").unwrap();

    // The desk trusts the laptop, so its link socket admits the laptop's
    // pinned handshake; the laptop trusts the desk as an SSH pairing does,
    // with the target and profile it reaches the desk by.
    net.trust("desk", "laptop").await.unwrap();
    let desk_edge = net.edge("desk").unwrap();
    net.edge("laptop")
        .unwrap()
        .trust_ssh_peer(wire::TrustSshPeerRequest {
            peer: Some(wire::PairingIdentity {
                host_id: desk.host_id.as_bytes().to_vec(),
                pubkey: desk_edge.public_key().to_vec(),
                name: "desk".to_owned(),
                expires_at_ms: 0,
            }),
            ssh_target: Some(wire::SshTarget {
                target: target.clone(),
            }),
        })
        .await
        .unwrap();
    until_route(&net, "laptop", "desk", node::harness::LiveRoute::Ssh).await;
    until("the laptop's link log to name SSH", || async {
        match net.carrying_path("laptop", "desk") {
            Ok(Some(node::link_log::PathKind::Ssh)) => Ok(()),
            other => Err(format!("{other:?}")),
        }
    })
    .await
    .unwrap();
    println!("the laptop reached the desk over the stand-in at {target}");
    net.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_link_behind_a_router_survives_its_host_changing_network() {
    let mut net = Net::start_with(Topology::new(), net_harness::NetOptions::default())
        .await
        .unwrap();
    net.add_host(lan_host("desk")).await.unwrap();
    net.add_host(lan_host("laptop")).await.unwrap();
    net.set_router("laptop", net_harness::RouterKind::Ordinary)
        .unwrap();
    net.trust("desk", "laptop").await.unwrap();
    net.trust("laptop", "desk").await.unwrap();
    let desk = net.host("desk").unwrap().host_id;
    let laptop = net.edge("laptop").unwrap();
    assert!(
        laptop.lan_addr().is_some(),
        "the laptop listens behind its router"
    );
    // From behind an ordinary router the laptop's dial opens the mapping
    // the desk's answers come back through.
    laptop.dial(desk, net.edge("desk").unwrap().lan_addr().unwrap());
    until_route(&net, "laptop", "desk", node::harness::LiveRoute::Direct).await;
    // The link is routed before its `Up` is written to the link log, so
    // the count below waits for the line: read at once, it could miss the
    // first `Up` and blame the move for it.
    until("the laptop's link log to have the link up", || async {
        match net.carrying_path("laptop", "desk") {
            Ok(Some(_)) => Ok(()),
            other => Err(format!("{other:?}")),
        }
    })
    .await
    .unwrap();
    let ups = |net: &Net| {
        net.link_log("laptop")
            .unwrap()
            .iter()
            .filter(|event| event.event == node::link_log::LinkTransition::Up)
            .count()
    };
    let before = ups(&net);

    // A new network is a new router with new public ports: the connection
    // migrates, and the link neither drops nor comes up again.
    println!("{}", net.change_network("laptop").unwrap().installed);
    let mut peer = net
        .edge("laptop")
        .unwrap()
        .peer(desk)
        .await
        .expect("a channel to the desk after the move");
    let mut inventory = peer
        .peer
        .follow_agents(wire::FollowAgentsRequest {})
        .await
        .expect("the desk answers across the moved link")
        .into_inner();
    inventory
        .message()
        .await
        .expect("the desk's inventory streams across the moved link")
        .expect("a first event");
    assert_eq!(
        laptop.via(desk).await,
        node::harness::LiveRoute::Direct,
        "the link stays direct"
    );
    assert_eq!(ups(&net), before, "the link did not come up again");
    assert!(matches!(
        net.change_network("nobody"),
        Err(NetError::NoHost(_))
    ));
    net.shutdown().await.unwrap();
}
