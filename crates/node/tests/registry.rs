//! The daemon's agent registry, generation file and startup path, against
//! real `amux agent` processes on the scripted fake providers.

use std::path::PathBuf;
use std::time::Duration;

use daemon_core::Filing;
use node::{ActivationError, ActivationPipe, Generation, LockError, RegistryError, StartError};
use prost::Message as _;
use store::{AgentKey, AgentRow};
use support::*;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use wire::{AgentSpec, ExitCause, Lifecycle, Phase};

use crate::support;

fn spec(dir: &std::path::Path, n: u32) -> AgentSpec {
    let bytes = std::fs::read(dir.join(format!("spec.{n}"))).expect("the spec exists");
    AgentSpec::decode(bytes.as_slice()).unwrap()
}

fn key(runtime: &node::ProfileRuntime, id: uuid::Uuid) -> AgentKey {
    AgentKey::new(runtime.host().as_bytes().to_vec(), id.as_bytes().to_vec())
}

/// Where the agent's journal ends: the offset past its last whole frame.
fn journal_end(dir: &std::path::Path) -> u64 {
    let mut reader = journal::Reader::new(dir.join(agent_dir::JOURNAL), 0);
    reader.read_to_end().unwrap();
    reader.cursor()
}

/// The agent's row says a turn is running, or what it says instead.
async fn working(runtime: &node::ProfileRuntime, id: uuid::Uuid) -> Result<(), String> {
    let phase = runtime.agent(id).await.unwrap().phase();
    (phase == Phase::Working)
        .then_some(())
        .ok_or_else(|| format!("phase {phase:?}"))
}

#[tokio::test(flavor = "multi_thread")]
async fn the_installation_lock_admits_one_daemon() {
    let install = Install::new();
    let first = install
        .start("boot-1", install.launch("idle", vec![]))
        .await;
    let second = node::start(
        install.options("boot-1", install.launch("idle", vec![])),
        None,
    )
    .await;
    assert!(
        matches!(second, Err(StartError::Lock(LockError::Busy(_)))),
        "a second daemon on the same data directory is refused"
    );
    first.shutdown().await.unwrap();
    let third = install
        .start("boot-1", install.launch("idle", vec![]))
        .await;
    third.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_generation_bumps_only_after_an_unclean_reboot() {
    let install = Install::new();
    let launch = || install.launch("idle", vec![]);
    let on_disk = || Generation::read(&install.data_dir).unwrap().unwrap();

    let daemon = install.start("boot-1", launch()).await;
    assert_eq!(
        daemon.generation().counter,
        1,
        "the first start is generation 1"
    );
    assert!(
        !on_disk().clean,
        "the flag is cleared before anything is served"
    );
    daemon.shutdown().await.unwrap();
    assert!(on_disk().clean, "a clean shutdown sets the flag last");

    // A clean reboot: new boot id, flag set. Nothing was lost.
    let daemon = install.start("boot-2", launch()).await;
    assert_eq!(
        daemon.generation().counter,
        1,
        "a clean reboot keeps the generation"
    );
    drop(daemon);

    // A daemon crash: same boot id, flag clear. The page cache survived.
    let daemon = install.start("boot-2", launch()).await;
    assert_eq!(
        daemon.generation().counter,
        1,
        "a daemon crash keeps the generation"
    );
    drop(daemon);

    // Power loss: the machine came back with a new boot id and the last
    // run never shut down cleanly.
    let daemon = install.start("boot-3", launch()).await;
    assert_eq!(
        daemon.generation().counter,
        2,
        "an unclean reboot bumps the generation"
    );
    assert_eq!(on_disk().boot_id, "boot-3");
    daemon.shutdown().await.unwrap();

    let leftovers: Vec<_> = std::fs::read_dir(&install.data_dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".tmp"))
        .collect();
    assert!(
        leftovers.is_empty(),
        "no temporary file is left: {leftovers:?}"
    );
    println!(
        "generation file after an unclean reboot and a clean shutdown: {}",
        std::fs::read_to_string(install.data_dir.join(node::GENERATION)).unwrap()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn startup_prepares_after_looking_and_writes_only_after_go() {
    let install = Install::new();
    let host = install.profile;
    let store_path = install.profile_dir().join(node::STORE);

    // An agent that ran while no daemon was up: a live row, a directory with
    // a journal nobody ingested, and no process holding its lock.
    let away = uuid::Uuid::new_v4();
    // A row whose directory is gone, and a directory no row lists.
    let missing = uuid::Uuid::new_v4();
    let orphan = uuid::Uuid::new_v4();
    {
        let mut store = store::Sqlite::open(&store_path, host.as_bytes().to_vec()).unwrap();
        for id in [away, missing] {
            let key = AgentKey::new(host.as_bytes().to_vec(), id.as_bytes().to_vec());
            store
                .put_agent(&AgentRow::new(key, wire::Kind::Claude, "/tmp"))
                .unwrap();
        }
    }
    let away_dir = install.agent_dir(away);
    let mut writer = journal::Writer::open(away_dir.join(agent_dir::JOURNAL), 1 << 20).unwrap();
    writer
        .append(&wire::Step {
            snapshot: Some(wire::Snapshot {
                status: wire::AgentStatus::in_phase(Phase::Idle),
                at_ms: 1_000,
                ..Default::default()
            }),
            ..Default::default()
        })
        .unwrap();
    let written = writer.offset();
    std::fs::create_dir_all(install.agent_dir(orphan)).unwrap();

    // A supervisor that answers go only when the test says so.
    let (daemon_end, supervisor_end) = tokio::io::duplex(64);
    let (daemon_read, daemon_write) = tokio::io::split(daemon_end);
    let (supervisor_read, mut supervisor_write) = tokio::io::split(supervisor_end);
    let pipe = ActivationPipe::new(daemon_read, daemon_write);
    let options = install.options("boot-1", install.launch("idle", vec![]));
    let starting = tokio::spawn(node::start(options, Some(pipe)));

    let mut lines = BufReader::new(supervisor_read).lines();
    let prepared = tokio::time::timeout(PATIENCE, lines.next_line())
        .await
        .expect("the daemon prepares")
        .unwrap();
    assert_eq!(prepared.as_deref(), Some(node::PREPARED));

    // Prepared: the store is migrated and nothing else is written yet.
    {
        let look = store::Sqlite::open(&store_path, host.as_bytes().to_vec()).unwrap();
        let row = look
            .agent(&AgentKey::new(
                host.as_bytes().to_vec(),
                away.as_bytes().to_vec(),
            ))
            .unwrap()
            .unwrap();
        assert_eq!(
            row.lifecycle,
            Lifecycle::Live as i32,
            "not marked exited before go"
        );
        assert_eq!(row.ingest_cursor, 0, "nothing ingested before go");
        let stamp: u32 = look
            .connection()
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        assert_eq!(stamp, store::SCHEMA_VERSION, "created before prepared");
    }
    assert!(
        install.agent_dir(orphan).exists(),
        "nothing removed before go"
    );
    assert!(!starting.is_finished(), "the daemon waits for go");

    supervisor_write.write_all(b"go\n").await.unwrap();
    let daemon = tokio::time::timeout(PATIENCE, starting)
        .await
        .expect("the daemon starts after go")
        .unwrap()
        .expect("the start succeeds");
    let runtime = runtime(&daemon, &install);
    let report = daemon.sweep(install.profile).unwrap().clone();
    println!("sweep after go: {report:#?}");

    let mut exited = vec![away, missing];
    exited.sort();
    assert_eq!(report.exited, exited);
    assert_eq!(report.removed, vec![orphan]);
    assert!(report.live.is_empty() && report.unanswered.is_empty());
    assert!(!install.agent_dir(orphan).exists());

    let (away_key, missing_key) = (key(&runtime, away), key(&runtime, missing));
    let (row, missing_row) = runtime
        .read_store(move |store| {
            (
                store.agent(&away_key).unwrap().unwrap(),
                store.agent(&missing_key).unwrap().unwrap(),
            )
        })
        .await
        .unwrap();
    assert_eq!(row.lifecycle, Lifecycle::Exited as i32);
    assert_eq!(row.exit_cause, ExitCause::EndedWhileAway as i32);
    assert_eq!(row.ingest_cursor, written, "the remainder is ingested");
    assert_eq!(row.phase(), Phase::Idle);
    let row = missing_row;
    assert_eq!(row.exit_cause, ExitCause::DirectoryFailed as i32);
    assert_eq!(row.exit_detail.as_deref(), Some("it is gone"));
    drop(runtime);
    daemon.shutdown().await.unwrap();

    // A supervisor that goes away before go: the daemon does not start.
    let (daemon_end, supervisor_end) = tokio::io::duplex(64);
    let (daemon_read, daemon_write) = tokio::io::split(daemon_end);
    let pipe = ActivationPipe::new(daemon_read, daemon_write);
    let options = install.options("boot-1", install.launch("idle", vec![]));
    let starting = tokio::spawn(node::start(options, Some(pipe)));
    let (supervisor_read, supervisor_write) = tokio::io::split(supervisor_end);
    let mut lines = BufReader::new(supervisor_read).lines();
    assert_eq!(
        lines.next_line().await.unwrap().as_deref(),
        Some(node::PREPARED)
    );
    drop(supervisor_write);
    drop(lines);
    let result = tokio::time::timeout(PATIENCE, starting)
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(
        result,
        Err(StartError::Activation(ActivationError::SupervisorGone))
    ));
}

/// The cause an agent's journal ends with reaches its row in the commit
/// that ingests that step, not when the daemon marks the agent exited: a
/// daemon that ingested the final step and died before marking leaves the
/// cause on the row, and the next daemon's sweep, with nothing left to
/// ingest, keeps it rather than recording that the agent ended while away.
/// What keeps an orphaned directory from going: on Windows a file in it
/// held open without delete sharing (`Get-Content -Wait` on its log, a
/// shell working in it); on Unix, whose opens never stop a removal, a
/// folder that refuses it.
enum Held {
    Open(#[allow(dead_code)] provider_fakes::faults::Held),
    Denied(#[allow(dead_code)] provider_fakes::faults::Denied),
}

/// An orphaned agent directory that something still holds is left for the
/// next sweep with a warning, never a start that fails: the daemon starts
/// all the same, and the start after the hold ends removes it.
#[tokio::test(flavor = "multi_thread")]
async fn an_orphan_something_holds_is_left_for_the_next_sweep_and_the_daemon_starts() {
    use provider_fakes::faults;
    let install = Install::new();
    let orphan = uuid::Uuid::new_v4();
    let dir = install.agent_dir(orphan);
    std::fs::create_dir_all(&dir).unwrap();
    let log = dir.join(agent_dir::AGENT_LOG);
    std::fs::write(&log, "the last incarnation's log\n").unwrap();
    let held = match faults::hold_exclusively(&log) {
        Ok(held) => Held::Open(held),
        Err(error) if error.kind() == std::io::ErrorKind::Unsupported => {
            if let Some(why) = faults::unenforced() {
                println!("skipped: {why}");
                return;
            }
            Held::Denied(faults::deny(&dir, faults::Deny::Write).unwrap())
        }
        Err(error) => panic!("holding the orphan's log: {error}"),
    };

    let launch = || install.launch("idle", vec![]);
    let daemon = install.start("boot-1", launch()).await;
    let report = daemon.sweep(install.profile).unwrap().clone();
    assert!(
        report.removed.is_empty(),
        "nothing held is reported removed: {report:?}"
    );
    assert!(dir.exists(), "the held directory is left");
    daemon.shutdown().await.unwrap();

    drop(held);
    let daemon = install.start("boot-1", launch()).await;
    assert_eq!(
        daemon.sweep(install.profile).unwrap().removed,
        vec![orphan],
        "the next sweep removes it"
    );
    assert!(!dir.exists());
    daemon.shutdown().await.unwrap();
}

/// A root made in a folder other users may read, as one on a second drive
/// or anywhere outside the user's profile on Windows is (`D:\amux`): the
/// root, its reports, the profile, its agents and the files that hold its
/// secrets are this user's alone from the first start, not what the
/// folder around them passes on.
#[tokio::test(flavor = "multi_thread")]
async fn a_root_in_a_folder_others_may_read_is_private() {
    use os::testing::is_private;
    use os::testing::private::open_to_others;
    let install = Install::new();
    let around = install.path("second-drive");
    std::fs::create_dir(&around).unwrap();
    open_to_others(&around).unwrap();
    let data_dir = around.join("amux");
    let profile = node::create_profile(&data_dir).unwrap();
    let mut options = install.options("boot-1", install.launch("idle", vec![]));
    options.data_dir = data_dir.clone();
    let daemon = node::start(options, None).await.expect("the daemon starts");

    let profile_dir = node::profile_dir(&data_dir, profile);
    for path in [
        data_dir.clone(),
        data_dir.join(node::REPORTS),
        profile_dir.clone(),
        profile_dir.join(node::AGENTS),
        node::harness::device_key_path(&profile_dir),
        data_dir.join(node::GENERATION),
    ] {
        assert!(is_private(&path).unwrap(), "{} is private", path.display());
    }
    assert!(
        !is_private(&around).unwrap(),
        "the folder around it is the person's"
    );
    daemon.shutdown().await.unwrap();
}

/// A profile binds the link socket SSH relays hand a link to only where
/// anything dials it: not on Windows, where SSH with a Windows machine at
/// the far end is out of scope.
#[tokio::test(flavor = "multi_thread")]
async fn a_profile_binds_its_link_socket_only_where_ssh_dials_it() {
    let install = Install::new();
    let mut options = install.options("boot-1", install.launch("idle", vec![]));
    options.edge.link_socket = true;
    let daemon = node::start(options, None).await.expect("the daemon starts");
    let socket = install.profile_dir().join(node::LINK_SOCKET);
    assert_eq!(
        socket.exists(),
        !cfg!(windows),
        "the link socket at {}",
        socket.display()
    );
    daemon.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn an_ingested_cause_survives_a_daemon_that_died_before_marking() {
    let install = Install::new();
    let host = install.profile;
    let id = uuid::Uuid::new_v4();
    let key = AgentKey::new(host.as_bytes().to_vec(), id.as_bytes().to_vec());
    let mut writer =
        journal::Writer::open(install.agent_dir(id).join(agent_dir::JOURNAL), 1 << 20).unwrap();
    let last = wire::Step {
        snapshot: Some(wire::Snapshot {
            status: wire::AgentStatus::in_phase(Phase::Idle),
            at_ms: 1_000,
            ..Default::default()
        }),
        incarnation_end: Some(wire::IncarnationEnd {
            cause: ExitCause::ProviderExited as i32,
            exit_code: Some(3),
            ..Default::default()
        }),
        ..Default::default()
    };
    writer.append(&last).unwrap();
    let written = writer.offset();
    drop(writer);

    // What the earlier daemon got done: the row, and the journal's last
    // step committed. It died before it marked the agent exited.
    {
        let mut store = store::Sqlite::open(
            &install.profile_dir().join(node::STORE),
            host.as_bytes().to_vec(),
        )
        .unwrap();
        store
            .put_agent(&AgentRow::new(key.clone(), wire::Kind::Claude, "/tmp"))
            .unwrap();
        let clock = store::CommitClock {
            now_ms: 1_000,
            notify_delay_ms: 0,
        };
        store.commit(&key, &[(written, last)], clock).unwrap();
        let row = store.agent(&key).unwrap().unwrap();
        assert_eq!(row.lifecycle, Lifecycle::Live as i32, "not marked exited");
        assert_eq!(
            (row.exit_cause, row.exit_code),
            (ExitCause::ProviderExited as i32, Some(3)),
            "the ingested step put its cause on the row"
        );
    }

    let daemon = install
        .start("boot-1", install.launch("idle", vec![]))
        .await;
    let runtime = runtime(&daemon, &install);
    let report = daemon.sweep(install.profile).unwrap().clone();
    assert_eq!(report.exited, vec![id]);
    let row = runtime
        .read_store(move |store| store.agent(&key).unwrap().unwrap())
        .await
        .unwrap();
    assert_eq!(row.lifecycle, Lifecycle::Exited as i32);
    assert_eq!(row.ingest_cursor, written, "nothing was left to ingest");
    assert_eq!(
        (row.exit_cause, row.exit_code),
        (ExitCause::ProviderExited as i32, Some(3)),
        "the sweep keeps the agent's own cause"
    );
    drop(runtime);
    daemon.shutdown().await.unwrap();
}

/// An ACP agent is created by its agent's id: its spec names the id and
/// starts the program the id names, found where agents are started from,
/// with that program's arguments and environment; the agent runs its first
/// prompt to the end of its turn. An id the host knows no program for is
/// refused before anything starts.
#[tokio::test(flavor = "multi_thread")]
async fn an_acp_agent_is_created_by_its_agents_id() {
    let install = Install::new();
    let mut launch = install.launch("reply", vec![text("hello"), wire_turn_end()]);
    let sessions = install.path("sessions");
    launch.agents = vec![node::agents::AgentProgram {
        id: "mine".into(),
        name: "Mine".into(),
        command: provider_fakes::binaries::path("fake-acp")
            .to_string_lossy()
            .into_owned(),
        args: vec!["acp".into()],
        env: [(
            provider_fakes::acp::SESSIONS_ENV.to_owned(),
            sessions.to_string_lossy().into_owned(),
        )]
        .into(),
        built_in: false,
    }];
    let daemon = install.start("boot-1", launch.clone()).await;
    let runtime = runtime(&daemon, &install);
    let acp = |agent: &str| wire::CreateAgentRequest {
        provider: agent.to_owned(),
        settings: Some(wire::AgentSettings {
            model: None,
            effort: None,
            mode: Some("default".into()),
            ..Default::default()
        }),
        ..create(&install.work, "mine-first", Some("say hello"))
    };

    let agent = runtime
        .spawn(acp("mine"), None)
        .await
        .expect("the agent spawns");
    assert_eq!(agent.kind(), wire::Kind::Acp);
    let id = id_of(&agent);
    let spec = spec(&install.agent_dir(id), 1);
    assert_eq!(spec.kind(), wire::Kind::Acp);
    assert_eq!(spec.provider, "mine");
    // The program as the host found it: an absolute path in the platform's
    // own spelling, which on Windows is not the `/`-joined path configured.
    assert_eq!(
        Some(PathBuf::from(&spec.provider_command)),
        launch.agents[0].find(&launch.provider_env)
    );
    assert_eq!(spec.provider_args, ["acp"]);
    assert_eq!(
        spec.provider_env.get(provider_fakes::acp::SESSIONS_ENV),
        Some(&sessions.to_string_lossy().into_owned())
    );
    assert_eq!(
        spec.config
            .as_ref()
            .and_then(|config| config.settings.as_ref()?.mode.as_deref()),
        Some("default")
    );
    until("the reply to be committed", || async {
        let key = key(&runtime, id);
        let (row, said) = runtime
            .read_store(move |store| {
                let row = store.agent(&key).unwrap().unwrap();
                let said = store
                    .last_n(&key, 50)
                    .unwrap()
                    .iter()
                    .any(|item| item.text.contains("hello"));
                (row, said)
            })
            .await
            .unwrap();
        (row.phase() == Phase::Idle && said)
            .then_some(())
            .ok_or_else(|| format!("phase {:?}, said hello {said}", row.phase()))
    })
    .await
    .unwrap();

    let unknown = runtime
        .spawn(
            wire::CreateAgentRequest {
                name: Some("theirs-first".into()),
                ..acp("theirs")
            },
            None,
        )
        .await;
    assert!(
        matches!(&unknown, Err(status) if status.message().contains("knows no agent \"theirs\"")),
        "{unknown:?}"
    );
    kill_all(&runtime).await;
    drop(runtime);
    daemon.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn spawn_writes_spec_one_and_starts_the_agent_process() {
    let install = Install::new();
    let launch = install.launch("reply", vec![text("hello"), wire_turn_end()]);
    let daemon = install.start("boot-1", launch.clone()).await;
    let runtime = runtime(&daemon, &install);

    let agent = runtime
        .spawn(create(&install.work, "first", Some("say hello")), None)
        .await
        .expect("the agent spawns");
    let id = id_of(&agent);
    let dir = install.agent_dir(id);
    assert_eq!(agent.lifecycle, Lifecycle::Live as i32);
    assert_eq!(agent.incarnation, 1);
    assert_eq!(agent.name, "first");
    assert!(
        node::locked(&dir),
        "the agent process holds its directory's lock"
    );
    assert!(runtime.hello(id).is_some(), "the agent said Hello");
    assert!(
        listens(&dir.join(agent_dir::TOOLS_SOCK)).await,
        "the daemon listens on the agent's tools socket"
    );
    // The tools socket is the agent's client surface and never its
    // profile's administration: an agent cannot pair, unpair or sign its
    // profile out.
    let refused = wire::profile_admin_service_client::ProfileAdminServiceClient::new(
        local_channel(&dir.join(agent_dir::TOOLS_SOCK)).await,
    )
    .list_peers(wire::ListPeersRequest {})
    .await
    .expect_err("no administration on an agent's tools socket");
    assert_eq!(refused.code(), tonic::Code::Unimplemented);

    let spec = spec(&dir, 1);
    assert_eq!(spec.agent_id, id.as_bytes().to_vec());
    assert_eq!(spec.kind(), wire::Kind::Claude);
    assert_eq!(
        std::path::Path::new(&spec.folder).canonicalize().unwrap(),
        install.work.canonicalize().unwrap(),
        "the host keeps the folder it was given"
    );
    assert_eq!(spec.name, "first");
    assert_eq!(spec.incarnation, 1);
    assert_eq!(spec.provider_command, launch.claude_command);
    assert!(spec.bootstrap.is_some(), "spec.1 carries the first prompt");
    let config = spec.config.as_ref().unwrap();
    assert_eq!(config.install_path, launch.install_path.to_string_lossy());
    assert_eq!(config.grace_ms, 20_000);
    println!("spec.1 of a spawned agent: {spec:#?}");

    // The journal is ingested as the agent writes it: the prompt runs to
    // the end of its turn and the row follows the snapshot to idle.
    until("the reply to be committed", || async {
        let key = key(&runtime, id);
        let (row, said) = runtime
            .read_store(move |store| {
                let row = store.agent(&key).unwrap().unwrap();
                let said = store
                    .last_n(&key, 50)
                    .unwrap()
                    .iter()
                    .any(|item| item.text.contains("hello"));
                (row, said)
            })
            .await
            .unwrap();
        (row.phase() == Phase::Idle && said)
            .then_some(())
            .ok_or_else(|| format!("phase {:?}, said hello {said}", row.phase()))
    })
    .await
    .unwrap();

    let again = runtime
        .spawn(
            wire::CreateAgentRequest {
                agent_id: id.as_bytes().to_vec(),
                ..create(&install.work, "again", None)
            },
            None,
        )
        .await;
    assert!(
        matches!(&again, Err(status) if status.code() == tonic::Code::AlreadyExists),
        "{again:?}"
    );
    let nowhere = runtime
        .spawn(create(&install.path("missing"), "nowhere", None), None)
        .await;
    assert!(
        matches!(&nowhere, Err(status) if status.code() == tonic::Code::InvalidArgument),
        "{nowhere:?}"
    );

    kill_all(&runtime).await;
    assert!(
        !listens(&dir.join(agent_dir::TOOLS_SOCK)).await
            && !dir.join(agent_dir::TOOLS_SOCK).exists(),
        "the tools socket goes when the agent exits"
    );
    drop(runtime);
    daemon.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_and_a_kill_end_the_process_and_record_why() {
    let install = Install::new();
    let never = install.path("never");
    let daemon = install
        .start("boot-1", install.launch("held", vec![wait_for(&never)]))
        .await;
    let runtime = runtime(&daemon, &install);

    // The stop a person makes, on an idle agent and on a working one, and
    // the kill the stop deadline escalates to.
    for (mode, cause, name, prompt) in [
        ("stop", ExitCause::Stopped, "stopped", None),
        (
            "stop",
            ExitCause::Stopped,
            "stopped-working",
            Some("work until stopped"),
        ),
        (
            "kill",
            ExitCause::Killed,
            "killed",
            Some("work until killed"),
        ),
    ] {
        let agent = runtime
            .spawn(create(&install.work, name, prompt), None)
            .await
            .unwrap();
        let id = id_of(&agent);
        let dir = install.agent_dir(id);
        if prompt.is_some() {
            until("the turn to start", || working(&runtime, id))
                .await
                .unwrap();
        }
        let stopped = if mode == "kill" {
            runtime.kill_agent(id).await
        } else {
            runtime.file(id, Filing::Closed).await
        }
        .expect("the stop completes");
        assert_eq!(stopped.lifecycle, Lifecycle::Exited as i32, "{mode:?}");
        assert_eq!(stopped.exit_cause(), cause, "{mode:?}");
        assert!(!node::locked(&dir), "{mode:?}: the lock is released");
        assert!(
            !listens(&dir.join(agent_dir::TOOLS_SOCK)).await
                && !dir.join(agent_dir::TOOLS_SOCK).exists(),
            "{mode:?}"
        );
        assert!(!runtime.live().contains(&id), "{mode:?}");
        // Stopping an exited agent leaves it as it is.
        let again = runtime.kill_agent(id).await.unwrap();
        assert_eq!(again.exit_cause(), cause);
    }
    drop(runtime);
    daemon.shutdown().await.unwrap();
}

/// A killed incarnation writes no final boundary, so the next one writes it
/// when it starts. That step carries no cause: the killed incarnation's row
/// was marked with the daemon's own when its process went, and a cause on
/// the step would land on the new, live incarnation's row and stand in for
/// how that one ends.
#[tokio::test(flavor = "multi_thread")]
async fn a_resumed_agent_ends_with_its_own_cause_not_the_one_its_repair_boundary_names() {
    let install = Install::new();
    let never = install.path("never");
    let daemon = install
        .start("boot-1", install.launch("held", vec![wait_for(&never)]))
        .await;
    let runtime = runtime(&daemon, &install);
    let agent = runtime
        .spawn(
            create(&install.work, "killed-twice", Some("work until killed")),
            None,
        )
        .await
        .unwrap();
    let id = id_of(&agent);
    let dir = install.agent_dir(id);
    until("the turn to start", || working(&runtime, id))
        .await
        .unwrap();
    let killed = runtime.kill_agent(id).await.unwrap();
    assert_eq!(killed.exit_cause(), ExitCause::Killed);
    let end = journal_end(&dir);

    let resumed = runtime.resume(id, None).await.unwrap();
    assert_eq!(resumed.incarnation, 2);
    // The repair boundary, then the resume step, both committed.
    let frames = until(
        "the new incarnation's first steps to be committed",
        || async {
            let mut reader = journal::Reader::new(dir.join(agent_dir::JOURNAL), end);
            let frames = reader
                .read_to_end()
                .map_err(|error| error.to_string())?
                .frames;
            let key = key(&runtime, id);
            let row = runtime
                .read_store(move |store| store.agent(&key).unwrap().unwrap())
                .await
                .unwrap();
            if frames.len() >= 2 && row.ingest_cursor >= reader.cursor() {
                Ok(frames)
            } else {
                Err(format!(
                    "{} new frames, cursor {}",
                    frames.len(),
                    row.ingest_cursor
                ))
            }
        },
    )
    .await
    .unwrap();
    assert_eq!(
        frames[0].1.incarnation_end, None,
        "the repair boundary carries no cause"
    );
    let id_key = key(&runtime, id);
    let row = runtime
        .read_store(move |store| store.agent(&id_key).unwrap().unwrap())
        .await
        .unwrap();
    assert_eq!(row.lifecycle, Lifecycle::Live as i32);
    assert_eq!(
        (row.exit_cause, row.exit_detail.as_deref()),
        (ExitCause::Unspecified as i32, None),
        "the live incarnation's row holds no cause"
    );

    let killed = runtime.kill_agent(id).await.unwrap();
    assert_eq!(
        killed.exit_cause(),
        ExitCause::Killed,
        "the second kill records its own cause"
    );
    drop(runtime);
    daemon.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn resume_writes_the_next_spec_and_waits_for_a_dying_process() {
    let install = Install::new();
    let gate = install.path("gate");
    let daemon = install
        .start(
            "boot-1",
            install.launch("gated-exit", vec![wait_for(&gate), exit(0)]),
        )
        .await;
    let runtime = runtime(&daemon, &install);
    let agent = runtime
        .spawn(
            create(&install.work, "resumable", Some("wait at the gate")),
            None,
        )
        .await
        .unwrap();
    let id = id_of(&agent);
    let dir = install.agent_dir(id);

    let live = runtime.resume(id, None).await;
    assert!(
        matches!(live, Err(RegistryError::Live(_))),
        "a live agent is not resumed"
    );

    // The agent has said it is leaving (it refused an input as exiting),
    // but its process still holds the directory: the resume waits.
    runtime.mark_exiting(id);
    let resuming = {
        let runtime = runtime.clone();
        tokio::spawn(async move {
            runtime
                .resume(
                    id,
                    Some(wire::Bootstrap {
                        of: Some(wire::bootstrap::Of::Prompt(wire::PromptSubmission {
                            input_id: b"p1".to_vec(),
                            prompt: Some(wire::PromptInput {
                                text: "carry on".into(),
                                ..Default::default()
                            }),
                            ..Default::default()
                        })),
                        ..Default::default()
                    }),
                )
                .await
        })
    };
    // A window: a resume blocked on the lock leaves no mark to wait on.
    holds_for(
        "the resume to wait for the lock",
        Duration::from_millis(500),
        || async { !resuming.is_finished() && !dir.join("spec.2").exists() },
    )
    .await
    .expect("the resume waits for the lock, and no spec is written under a live one");

    std::fs::write(&gate, "").unwrap();
    let resumed = tokio::time::timeout(PATIENCE, resuming)
        .await
        .expect("the resume completes once the old process is gone")
        .unwrap()
        .expect("the resume succeeds");
    assert_eq!(resumed.incarnation, 2);
    let spec2 = spec(&dir, 2);
    assert_eq!(spec2.incarnation, 2);
    assert_eq!(spec2.agent_id, id.as_bytes().to_vec());
    assert_eq!(spec2.name, "resumable", "a spec keeps the spawn's name");
    assert_eq!(
        spec2.bootstrap.and_then(|bootstrap| match bootstrap.of {
            Some(wire::bootstrap::Of::Prompt(prompt)) => Some(prompt.input_id),
            _ => None,
        }),
        Some(b"p1".to_vec()),
        "the resume's prompt seeds the new incarnation"
    );
    assert_eq!(spec(&dir, 1).incarnation, 1, "spec.1 is never rewritten");

    kill_all(&runtime).await;
    drop(runtime);
    daemon.shutdown().await.unwrap();
}

/// A delete stops the agent first and removes it; its children on this
/// host follow by the family rule, stopped and deleted once its row is
/// gone. A child on another host is that host's to follow: this host
/// leaves its row alone.
// quarantine:
//   since: 2026-12-20
//   main: d369c3cd57
//   platforms: macos
//   rate: 1/7 under --load (3x repeat in local flake log)
//   repro: just flaky --load --ignored //crates/node:integration registry::delete_aborts_first_and_its_children_here_follow 20
//   symptom: agent directory still exists immediately after draft clears on delete
#[ignore = "quarantine: agent directory still exists immediately after draft clears on delete"]
#[tokio::test(flavor = "multi_thread")]
async fn delete_aborts_first_and_its_children_here_follow() {
    let install = Install::new();
    let never = install.path("never");
    let daemon = install
        .start("boot-1", install.launch("held", vec![wait_for(&never)]))
        .await;
    let runtime = runtime(&daemon, &install);

    let parent = id_of(
        &runtime
            .spawn(create(&install.work, "parent", Some("hold")), None)
            .await
            .unwrap(),
    );
    let child = runtime
        .spawn(create(&install.work, "child", Some("hold")), Some(parent))
        .await
        .unwrap();
    assert_eq!(
        parent_of(&child).map(|p| p.agent_id),
        Some(parent.as_bytes().to_vec()),
        "the caller is the parent"
    );
    let child = id_of(&child);
    let bystander = id_of(
        &runtime
            .spawn(create(&install.work, "bystander", None), None)
            .await
            .unwrap(),
    );
    // A child on another host, as a replica row.
    let remote = AgentKey::new(vec![7; 16], uuid::Uuid::new_v4().as_bytes().to_vec());
    {
        let mut row = AgentRow::new(remote.clone(), wire::Kind::Codex, "/");
        row.parent = Some(key(&runtime, parent));
        install.store().put_agent(&row).unwrap();
    }
    for id in [parent, child] {
        until("the turn to start", || working(&runtime, id))
            .await
            .unwrap();
    }
    for id in [parent, child, bystander] {
        runtime
            .update_draft(
                id.as_bytes(),
                &wire::Draft {
                    text: "unsent".into(),
                    attachments: Vec::new(),
                },
            )
            .await;
    }

    runtime.delete(parent).await.expect("the delete completes");
    // Its draft is the last thing a delete lets go of.
    until("the child to follow its parent", || {
        let runtime = &runtime;
        async move {
            match runtime.agent(child).await {
                Err(RegistryError::NotFound(_))
                    if runtime.draft(child.as_bytes()).await.text.is_empty() =>
                {
                    Ok(())
                }
                other => Err(format!("the child is {other:?}")),
            }
        }
    })
    .await
    .unwrap();
    for id in [parent, child] {
        assert!(!install.agent_dir(id).exists(), "the directory is removed");
        assert!(matches!(
            runtime.agent(id).await,
            Err(RegistryError::NotFound(_))
        ));
        assert!(!runtime.live().contains(&id));
        assert!(
            runtime.draft(id.as_bytes()).await.text.is_empty(),
            "a deleted agent's draft is forgotten"
        );
    }
    assert!(
        runtime
            .read_store(move |store| store.agent(&remote).unwrap().is_some())
            .await
            .unwrap(),
        "another host's child is its own host's to follow"
    );
    assert_eq!(runtime.draft(bystander.as_bytes()).await.text, "unsent");
    assert_eq!(
        runtime.agent(bystander).await.unwrap().lifecycle,
        Lifecycle::Live as i32
    );
    assert!(matches!(
        runtime.delete(parent).await,
        Err(RegistryError::NotFound(_))
    ));

    kill_all(&runtime).await;
    drop(runtime);
    daemon.shutdown().await.unwrap();
}

/// Polls a future once, as far as it gets before it waits.
async fn poll_once<F: std::future::Future + Unpin>(future: &mut F) -> std::task::Poll<F::Output> {
    std::future::poll_fn(|cx| std::task::Poll::Ready(std::pin::Pin::new(&mut *future).poll(cx)))
        .await
}

/// A parent this host already sees as exited starts no more children: the
/// create is refused and says why, rather than start a child the family
/// rule would only stop again.
#[tokio::test]
async fn a_spawn_for_an_exited_parent_is_refused() {
    let install = Install::new();
    let never = install.path("never");
    let daemon = install
        .start("boot-1", install.launch("held", vec![wait_for(&never)]))
        .await;
    let runtime = runtime(&daemon, &install);
    let parent = id_of(
        &runtime
            .spawn(create(&install.work, "parent", Some("hold")), None)
            .await
            .unwrap(),
    );
    until("the turn to start", || working(&runtime, parent))
        .await
        .unwrap();
    runtime.file(parent, Filing::Closed).await.unwrap();

    let refusal = runtime
        .spawn(
            create(&install.work, "late-child", Some("hold")),
            Some(parent),
        )
        .await
        .expect_err("a child was made for an exited parent");
    assert_eq!(
        refusal.code(),
        tonic::Code::FailedPrecondition,
        "{refusal:?}"
    );
    assert_eq!(
        refusal.message(),
        format!("agent {parent} has ended and starts no more agents"),
    );

    kill_all(&runtime).await;
    drop(runtime);
    daemon.shutdown().await.unwrap();
}

/// A child its parent asks for while the parent is being stopped never
/// outlives the stop: the create checks the parent and writes the child's
/// row under one hold of the store, so either the parent's exit is already
/// there and the create is refused, or the child's row is, and the exit
/// stops it. Holding the core thread in a read lines the stop up behind
/// it every run, and the create too whenever it reaches the core before
/// the read lets go; either way one of the two outcomes holds.
#[tokio::test]
async fn a_child_asked_for_while_its_parent_stops_never_outlives_it() {
    let install = Install::new();
    let never = install.path("never");
    let daemon = install
        .start("boot-1", install.launch("held", vec![wait_for(&never)]))
        .await;
    let runtime = runtime(&daemon, &install);
    let parent = id_of(
        &runtime
            .spawn(create(&install.work, "parent", Some("hold")), None)
            .await
            .unwrap(),
    );
    until("the turn to start", || working(&runtime, parent))
        .await
        .unwrap();

    let (stopped, spawned) = {
        // The read waits on `release`, so the core steps nothing until both
        // are queued behind it.
        let mut tools = wire::agent_service_client(served_to(&runtime, Some(parent)).await);
        let (release, gate) = std::sync::mpsc::channel::<()>();
        let mut hold = std::pin::pin!(runtime.read_store(move |_| gate.recv().is_ok()));
        assert!(poll_once(&mut hold).await.is_pending());
        let mut stop = std::pin::pin!(runtime.file(parent, Filing::Closed));
        let early_stop = poll_once(&mut stop).await;
        let mut spawn =
            std::pin::pin!(tools.create_agent(create(&install.work, "late-child", Some("hold"))));
        let early_spawn = poll_once(&mut spawn).await;
        release.send(()).unwrap();
        assert!(hold.await.unwrap());
        tokio::join!(
            async move {
                match early_stop {
                    std::task::Poll::Ready(stopped) => stopped,
                    std::task::Poll::Pending => stop.await,
                }
            },
            async move {
                match early_spawn {
                    std::task::Poll::Ready(spawned) => spawned,
                    std::task::Poll::Pending => spawn.await,
                }
            }
        )
    };
    stopped.expect("the stop completes");
    match spawned.map(|created| created.into_inner().agent.unwrap()) {
        Err(refusal) => assert_eq!(
            refusal.message(),
            format!("agent {parent} has ended and starts no more agents"),
        ),
        Ok(child) => {
            let child = id_of(&child);
            until("the late child to stop with its parent", || {
                let runtime = &runtime;
                async move {
                    let lifecycle = runtime.agent(child).await.unwrap().lifecycle;
                    (lifecycle == Lifecycle::Exited as i32)
                        .then_some(())
                        .ok_or_else(|| format!("lifecycle {lifecycle}"))
                }
            })
            .await
            .unwrap();
        }
    }

    kill_all(&runtime).await;
    drop(runtime);
    daemon.shutdown().await.unwrap();
}

/// A delete whose caller goes away mid-way still finishes: the agent is
/// stopped and removed, and its removal reaches every subscriber. The
/// delete mutes the agent's changes until its removal is published, so a
/// delete that stopped where its caller left would keep every later change
/// of the agent from every client.
#[tokio::test]
async fn a_delete_whose_caller_goes_away_still_finishes() {
    let install = Install::new();
    let never = install.path("never");
    let daemon = install
        .start("boot-1", install.launch("held", vec![wait_for(&never)]))
        .await;
    let runtime = runtime(&daemon, &install);
    let parent = id_of(
        &runtime
            .spawn(create(&install.work, "parent", Some("hold")), None)
            .await
            .unwrap(),
    );
    until("the turn to start", || working(&runtime, parent))
        .await
        .unwrap();
    let mut inventory = runtime.subscribe_inventory().await.unwrap();

    {
        // A read waiting on `release` holds the profile's core thread;
        // polling then hands the delete to the core behind it, and the
        // delete's caller goes away before the core can step it.
        let (release, gate) = std::sync::mpsc::channel::<()>();
        let mut hold = Box::pin(runtime.read_store(move |_| gate.recv().is_ok()));
        assert!(poll_once(&mut hold).await.is_pending());
        let mut delete = Box::pin(runtime.delete(parent));
        for _ in 0..8 {
            assert!(
                poll_once(&mut delete).await.is_pending(),
                "the delete waits for the core"
            );
            tokio::task::yield_now().await;
        }
        drop(delete);
        release.send(()).unwrap();
        assert!(hold.await.unwrap());
    }

    let removed = tokio::time::timeout(PATIENCE, async {
        while let Some(event) = inventory.next().await {
            if let Some(wire::inventory_event::Of::AgentRemoved(removed)) = &event.of
                && removed.agent_id == parent.as_bytes()
            {
                return true;
            }
        }
        false
    })
    .await;
    assert!(
        matches!(removed, Ok(true)),
        "the parent's removal never reached a subscriber after its delete's caller went away"
    );
    assert!(matches!(
        runtime.agent(parent).await,
        Err(RegistryError::NotFound(_))
    ));
    until("the directory to go", || {
        let dir = install.agent_dir(parent);
        async move {
            (!dir.exists())
                .then_some(())
                .ok_or_else(|| "the directory is there".to_owned())
        }
    })
    .await
    .unwrap();

    kill_all(&runtime).await;
    drop(runtime);
    daemon.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn rename_changes_the_row_and_the_next_spec_never_a_written_one() {
    let install = Install::new();
    let daemon = install
        .start("boot-1", install.launch("idle", vec![]))
        .await;
    let runtime = runtime(&daemon, &install);
    let id = id_of(
        &runtime
            .spawn(create(&install.work, "before", None), None)
            .await
            .unwrap(),
    );
    let renamed = runtime.rename(id, "after").await.unwrap();
    assert_eq!(renamed.name, "after");
    assert_eq!(runtime.agent(id).await.unwrap().name, "after");
    assert_eq!(spec(&install.agent_dir(id), 1).name, "before");
    kill_all(&runtime).await;
    runtime.resume(id, None).await.unwrap();
    assert_eq!(
        spec(&install.agent_dir(id), 2).name,
        "after",
        "the next incarnation runs under the name it has now"
    );
    kill_all(&runtime).await;
    drop(runtime);
    daemon.shutdown().await.unwrap();
}

/// The names a fake Codex was asked to give its thread, in order.
fn thread_names(log: &std::path::Path) -> Vec<String> {
    std::fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|line| line["method"] == "thread/name/set")
        .map(|line| {
            line["params"]["name"]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        })
        .collect()
}

/// The arm that carries a create's settings is its kind, so a create with
/// no arm names no interpreter and is refused before anything is made.
#[tokio::test]
async fn a_create_without_a_provider_is_invalid() {
    let install = Install::new();
    let daemon = install
        .start("boot-1", install.launch("idle", vec![]))
        .await;
    let runtime = runtime(&daemon, &install);
    let refused = runtime
        .spawn(
            wire::CreateAgentRequest {
                provider: String::new(),
                ..create(&install.work, "kindless", None)
            },
            None,
        )
        .await
        .unwrap_err();
    assert_eq!(refused.code(), tonic::Code::InvalidArgument, "{refused:?}");
    assert!(
        runtime
            .read_store(|store| store.agents().unwrap().is_empty())
            .await
            .unwrap(),
        "no agent was made"
    );
    drop(runtime);
    daemon.shutdown().await.unwrap();
}

/// Nobody named it, so the row carries the title Claude gave the
/// conversation; a rename ends that for good.
#[tokio::test(flavor = "multi_thread")]
async fn an_unnamed_agent_shows_its_providers_title_until_it_is_renamed() {
    let install = Install::new();
    let daemon = install
        .start("boot-1", install.launch("idle", vec![]))
        .await;
    let runtime = runtime(&daemon, &install);
    let created = runtime
        .spawn(
            wire::CreateAgentRequest {
                provider: "claude".into(),
                initial_prompt: Some(submission(b"p1", "fix the login test")),
                name: None,
                ..create(&install.work, "unused", None)
            },
            None,
        )
        .await
        .unwrap();
    assert!(
        created.title().is_none(),
        "no title before Claude gives one"
    );
    let id = id_of(&created);
    until("the title reaches the row", || async {
        let agent = runtime.agent(id).await.map_err(|e| e.to_string())?;
        let title = agent.title();
        (title == Some("Fake session title"))
            .then_some(())
            .ok_or(format!("{title:?}"))
    })
    .await
    .unwrap();
    let renamed = runtime.rename(id, "login-work").await.unwrap();
    assert_eq!(renamed.name, "login-work");
    assert_eq!(renamed.title(), None, "the name is what shows now");
    kill_all(&runtime).await;
    drop(runtime);
    daemon.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn renaming_a_live_codex_agent_renames_its_thread() {
    let install = Install::new();
    let log = install.path("codex-input.jsonl");
    let mut launch = install.launch("idle", vec![]);
    launch.provider_env.insert(
        provider_fakes::INPUT_LOG_ENV.to_owned(),
        log.to_string_lossy().into_owned(),
    );
    let daemon = install.start("boot-1", launch).await;
    let runtime = runtime(&daemon, &install);
    let id = id_of(
        &runtime
            .spawn(
                wire::CreateAgentRequest {
                    provider: "codex".into(),
                    ..create(&install.work, "before", None)
                },
                None,
            )
            .await
            .unwrap(),
    );
    let named = |want: &'static [&'static str]| {
        let log = log.clone();
        move || {
            let names = thread_names(&log);
            std::future::ready((names == want).then_some(()).ok_or(format!("{names:?}")))
        }
    };
    until("the thread named at start", named(&["before"]))
        .await
        .unwrap();
    runtime.rename(id, "after").await.unwrap();
    until("the thread renamed", named(&["before", "after"]))
        .await
        .unwrap();
    kill_all(&runtime).await;
    drop(runtime);
    daemon.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restarted_daemon_adopts_live_agents_and_sweeps_exited_ones() {
    let install = Install::new();
    let gate = install.path("gate");
    let launch = install.launch(
        "finish-while-away",
        // The provider plays steps only within a turn, so the exit is part
        // of the turn the gate holds open.
        vec![wait_for(&gate), text("done while away"), exit(0)],
    );
    let daemon = install.start("boot-1", launch.clone()).await;
    let runtime = runtime(&daemon, &install);
    let stays = id_of(
        &runtime
            .spawn(create(&install.work, "stays", None), None)
            .await
            .unwrap(),
    );
    let leaves = id_of(
        &runtime
            .spawn(create(&install.work, "leaves", Some("finish later")), None)
            .await
            .unwrap(),
    );
    until("the turn to start", || working(&runtime, leaves))
        .await
        .unwrap();

    // The daemon dies without shutting down; one agent finishes its turn
    // and exits while it is away, the other keeps running.
    drop(runtime);
    drop(daemon);
    std::fs::write(&gate, "").unwrap();
    let leaves_dir = install.agent_dir(leaves);
    until("the agent to exit while the daemon is away", || async {
        (!node::locked(&leaves_dir))
            .then_some(())
            .ok_or("the directory is still locked")
    })
    .await
    .unwrap();
    assert!(node::locked(&install.agent_dir(stays)));

    let daemon = install.start("boot-1", launch).await;
    assert_eq!(
        daemon.generation().counter,
        1,
        "a daemon crash keeps the generation"
    );
    let runtime = support::runtime(&daemon, &install);
    let report = daemon.sweep(install.profile).unwrap().clone();
    println!("sweep after a daemon crash: {report:#?}");
    assert_eq!(
        report.live,
        vec![stays],
        "the live agent answered with a Hello"
    );
    assert_eq!(report.exited, vec![leaves]);
    assert!(runtime.hello(stays).is_some());
    assert!(runtime.live().contains(&stays));

    let leaves_key = key(&runtime, leaves);
    let (row, said) = runtime
        .read_store(move |store| {
            (
                store.agent(&leaves_key).unwrap().unwrap(),
                store
                    .last_n(&leaves_key, 50)
                    .unwrap()
                    .iter()
                    .any(|item| item.text.contains("done while away")),
            )
        })
        .await
        .unwrap();
    assert_eq!(row.lifecycle, Lifecycle::Exited as i32);
    // Its journal says why it ended, though no daemon saw it go.
    assert_eq!(row.exit_cause, ExitCause::Quit as i32);
    assert_eq!(row.exit_detail, None);
    assert_eq!(
        row.ingest_cursor,
        journal_end(&leaves_dir),
        "the journal written while the daemon was away is ingested"
    );
    assert!(said);

    // The adopted agent is the registry's like any other: it stops.
    let stopped = runtime.file(stays, Filing::Closed).await.unwrap();
    assert_eq!(stopped.exit_cause(), ExitCause::Stopped);
    drop(runtime);
    daemon.shutdown().await.unwrap();
}

/// A stop that overruns the stop deadline kills the agent's process group,
/// whichever daemon started it. An agent adopted from an earlier daemon is
/// known only by its directory and its Hello, so the daemon that adopted it
/// must still be able to end it, or the person is told the stop failed and
/// the live process refuses every resume as still holding the directory.
#[tokio::test(flavor = "multi_thread")]
async fn the_stop_deadline_kills_an_agent_adopted_from_an_earlier_daemon() {
    let install = Install::new();
    let never = install.path("never");
    let mut launch = install.launch("held", vec![wait_for(&never)]);
    launch.core.stop_deadline_ms = 2_000;
    let daemon = install.start("boot-1", launch.clone()).await;
    let runtime = runtime(&daemon, &install);
    let id = id_of(
        &runtime
            .spawn(
                create(&install.work, "held", Some("work until stopped")),
                None,
            )
            .await
            .unwrap(),
    );
    until("the turn to start", || working(&runtime, id))
        .await
        .unwrap();

    // A clean daemon stop leaves the agent running for the next daemon.
    drop(runtime);
    daemon.shutdown().await.unwrap();
    let daemon = install.start("boot-1", launch).await;
    let runtime = support::runtime(&daemon, &install);
    assert_eq!(daemon.sweep(install.profile).unwrap().live, vec![id]);

    // A frozen agent cannot answer the stop, so it overruns its deadline
    // and the kill, asked of the agent and then done from outside, ends it.
    let agent = support::agent_process(&install.agent_dir(id)).await;
    agent.suspend().expect("the agent process is frozen");
    let stopped = runtime.file(id, Filing::Closed).await;
    // Let a process the kill missed run, finish its turn and go.
    let _ = agent.resume();
    std::fs::write(&never, "").unwrap();
    let stopped = stopped.expect("the deadline's kill ends the adopted agent");
    assert_eq!(stopped.lifecycle, Lifecycle::Exited as i32);
    assert_eq!(stopped.exit_cause(), ExitCause::Killed);
    assert!(
        !node::locked(&install.agent_dir(id)),
        "the lock is released"
    );
    drop(runtime);
    daemon.shutdown().await.unwrap();
}

/// Whether the agent's journal holds a daemon-lost boundary: the agent
/// gave up on its daemon and is draining.
fn lost_its_daemon(dir: &std::path::Path) -> Result<(), String> {
    let mut reader = journal::Reader::new(dir.join(agent_dir::JOURNAL), 0);
    let frames = reader
        .read_to_end()
        .map_err(|error| error.to_string())?
        .frames;
    frames
        .into_iter()
        .flat_map(|(_, step)| step.items)
        .filter_map(
            |item| match wire::ClaudeItem::decode(item.body.as_slice()).ok()?.kind? {
                wire::claude_item::Kind::Boundary(boundary) => Some(boundary.kind()),
                _ => None,
            },
        )
        .any(|kind| kind == wire::BoundaryKind::DaemonLost)
        .then_some(())
        .ok_or_else(|| "no daemon-lost boundary yet".to_owned())
}

/// The agent's own account of its exit reaches its row through its
/// journal: an agent that drains after losing its daemon, and one whose
/// open ask is orphaned, both end while no daemon runs, and the next daemon
/// reads why from what they wrote last. It could not tell either from a
/// plain exit.
#[tokio::test(flavor = "multi_thread")]
async fn agent_cause_reaches_the_row() {
    let install = Install::new();
    let gate = install.path("gate");
    let short = |mut launch: node::Launch| {
        launch.agent.grace_secs = 1;
        launch.agent.drain_secs = 5;
        launch
    };
    let held = short(install.launch(
        "held",
        vec![
            wait_for(&gate),
            text("done after the daemon left"),
            wire_turn_end(),
        ],
    ));
    let asking = short(install.launch(
        "asking",
        vec![provider_fakes::script::Step::Ask(
            provider_fakes::script::Ask::Permission(provider_fakes::script::Tool {
                name: None,
                class: provider_fakes::script::ToolClass::Consequential,
                input: None,
                outcome: Default::default(),
                wait_for: None,
            }),
        )],
    ));
    let daemon = install.start("boot-1", held.clone()).await;
    let runtime = runtime(&daemon, &install);
    let drains = id_of(
        &runtime
            .spawn(
                create(&install.work, "drains", Some("work through the gap")),
                None,
            )
            .await
            .unwrap(),
    );
    runtime.set_launch(asking);
    let orphaned = id_of(
        &runtime
            .spawn(
                create(&install.work, "orphaned", Some("ask me first")),
                None,
            )
            .await
            .unwrap(),
    );
    until("the held turn to start", || working(&runtime, drains))
        .await
        .unwrap();
    until("the ask to open", || async {
        let phase = runtime.agent(orphaned).await.unwrap().phase();
        (phase == Phase::NeedsYou)
            .then_some(())
            .ok_or_else(|| format!("phase {phase:?}"))
    })
    .await
    .unwrap();

    // The daemon dies; past the grace both agents drain, one through its
    // running turn, one with an ask nobody can answer.
    let gone = std::sync::Arc::downgrade(&runtime);
    drop(runtime);
    drop(daemon);
    until("the crashed daemon to let go", || async {
        gone.upgrade()
            .map_or(Ok(()), |_| Err("the runtime is still held"))
    })
    .await
    .unwrap();
    for id in [drains, orphaned] {
        let dir = install.agent_dir(id);
        until("the agent to lose its daemon", || {
            std::future::ready(lost_its_daemon(&dir))
        })
        .await
        .unwrap();
    }

    // With no daemon back, the held turn finishes and its agent drains;
    // the other's ask has nobody to answer it. Both end and let go of
    // their directories before any daemon returns.
    std::fs::write(&gate, "").unwrap();
    for id in [drains, orphaned] {
        let dir = install.agent_dir(id);
        until("the agent to exit with no daemon", || {
            std::future::ready(
                (!agent_dir::locked(&dir))
                    .then_some(())
                    .ok_or("its process still holds the directory"),
            )
        })
        .await
        .unwrap();
    }

    let daemon = install.start("boot-1", held).await;
    let runtime = support::runtime(&daemon, &install);
    let report = daemon.sweep(install.profile).unwrap().clone();
    let mut exited = report.exited.clone();
    exited.sort();
    let mut both = vec![drains, orphaned];
    both.sort();
    assert_eq!(exited, both, "the sweep found both ended");
    let drained = runtime.agent(drains).await.unwrap();
    assert_eq!(drained.lifecycle(), Lifecycle::Exited);
    assert_eq!(drained.exit_cause(), ExitCause::DaemonLost);
    assert_eq!(drained.exit_words(), None);
    let orphan = runtime.agent(orphaned).await.unwrap();
    assert_eq!(orphan.exit_cause(), ExitCause::Orphaned);
    assert_eq!(orphan.exit_words(), None);
    drop(runtime);
    daemon.shutdown().await.unwrap();
}

fn wire_turn_end() -> provider_fakes::script::Step {
    provider_fakes::script::Step::TurnEnd
}

fn exit(code: i32) -> provider_fakes::script::Step {
    provider_fakes::script::Step::Exit { code }
}

/// The folders an entry offers, by name and why.
fn offered(entry: Option<wire::HostEntry>) -> Vec<(String, wire::FolderKind)> {
    entry
        .map(|entry| entry.folders)
        .unwrap_or_default()
        .into_iter()
        .map(|folder| (folder.name.clone(), folder.kind()))
        .collect()
}

/// Where a host offers to start an agent: its repositories, in the order its
/// person chose them, then the directories its agents ran in, newest first
/// and still after the agents are deleted. A paired host sees the same list
/// on the host's entry, and its person can take a folder off it, until an
/// agent starts there again.
#[tokio::test(flavor = "multi_thread")]
async fn a_host_offers_its_repositories_and_where_its_agents_ran_to_paired_hosts() {
    let desk = Install::new();
    let code = desk.path("code");
    for repository in ["site", "amux", "amux-review"] {
        std::fs::create_dir_all(code.join(repository)).unwrap();
    }
    let (older, newer) = (desk.work.join("older"), desk.work.join("newer"));
    std::fs::create_dir_all(&older).unwrap();
    std::fs::create_dir_all(&newer).unwrap();
    let mut launch = desk.launch("idle", Vec::new());
    launch.repositories = vec![
        code.join("site"),
        code.join("amux"),
        desk.path("missing"),
        code.join("amux-review"),
        // A repository an agent also ran in is offered once, as pinned.
        newer.clone(),
    ];
    let desk_daemon = desk.start("boot-1", launch).await;
    let desk_runtime = runtime(&desk_daemon, &desk);
    let first = id_of(
        &desk_runtime
            .spawn(create(&older, "first", None), None)
            .await
            .unwrap(),
    );
    desk_runtime
        .spawn(create(&newer, "second", None), None)
        .await
        .unwrap();
    desk_runtime.delete(first).await.unwrap();

    let pinned = wire::FolderKind::Pinned;
    let expected: Vec<(String, wire::FolderKind)> = [
        ("site", pinned),
        ("amux", pinned),
        ("amux-review", pinned),
        ("newer", pinned),
        // A deleted agent's folder too.
        ("older", wire::FolderKind::Recent),
    ]
    .into_iter()
    .map(|(name, kind)| (name.to_owned(), kind))
    .collect();
    let offers = |entry: Option<wire::HostEntry>| {
        let offered = offered(entry);
        std::future::ready(if offered == expected {
            Ok(())
        } else {
            Err(format!("{offered:?}"))
        })
    };
    until("the desk's entry to offer its folders", || {
        offers(Some(desk_runtime.host_entry()))
    })
    .await
    .unwrap();
    let older_path = os::fs::canonical(&older).unwrap();
    assert!(
        desk_runtime
            .host_entry()
            .folders
            .iter()
            .any(|folder| folder.path == older_path.to_str().unwrap()),
        "a recent folder is offered by its canonical path"
    );

    let laptop = Install::new();
    let laptop_daemon = laptop
        .start("boot-1", laptop.launch("idle", Vec::new()))
        .await;
    let laptop_runtime = runtime(&laptop_daemon, &laptop);
    let (desk_edge, laptop_edge) = (desk_runtime.edge().unwrap(), laptop_runtime.edge().unwrap());
    desk_edge.trust(&laptop_edge).await.unwrap();
    laptop_edge.trust(&desk_edge).await.unwrap();
    let link = laptop_edge.link_in_process(&desk_edge).unwrap();
    assert!(wait_for_route(&laptop_edge, desk_runtime.host(), PATIENCE).await);
    until("the laptop to see the desk's folders", || {
        offers(laptop_runtime.host_entry_of(desk_runtime.host()))
    })
    .await
    .unwrap();

    // The laptop's own entrance, as its apps call it, addressed to the desk.
    let origin = format!("http://{}", wire::authority(&desk_runtime.host()))
        .parse()
        .unwrap();
    let mut on_desk = wire::host_service_client::HostServiceClient::with_origin(
        laptop_daemon.registry().routes(laptop.profile).unwrap(),
        origin,
    );
    on_desk
        .remove_folder(wire::RemoveFolderRequest {
            path: older_path.to_str().unwrap().to_owned(),
        })
        .await
        .unwrap();
    let without: Vec<_> = expected[..4].to_vec();
    until("the laptop to see the folder go", || {
        let offered = offered(laptop_runtime.host_entry_of(desk_runtime.host()));
        std::future::ready(if offered == without {
            Ok(())
        } else {
            Err(format!("{offered:?}"))
        })
    })
    .await
    .unwrap();
    desk_runtime
        .spawn(create(&older, "third", None), None)
        .await
        .unwrap();
    until("an agent started there to bring it back", || {
        offers(laptop_runtime.host_entry_of(desk_runtime.host()))
    })
    .await
    .unwrap();

    drop(on_desk);
    drop(link);
    kill_all(&desk_runtime).await;
    drop((desk_runtime, laptop_runtime, desk_edge, laptop_edge));
    desk_daemon.shutdown().await.unwrap();
    laptop_daemon.shutdown().await.unwrap();
}

/// A Codex agent whose process the daemon had to kill leaves its Codex
/// server behind for a moment: the server is in a process group of its own,
/// is told to finish by its tether once the agent dies, and, like real
/// Codex, can take seconds to exit, staying its thread's writer until it
/// does. A resume in that moment must wait for the old server (or retry
/// past it), not race it: the next incarnation resumes the thread, takes
/// its prompt and comes to rest. Real Codex refuses the racing resume with
/// "thread … already has an active writer", and the agent then sat at
/// starting forever.
#[tokio::test(flavor = "multi_thread")]
async fn a_codex_resume_after_a_kill_waits_for_the_old_server_instead_of_racing_it() {
    let install = Install::new();
    let log = install.path("codex-input.jsonl");
    let mut launch = install.launch("lingering", vec![]);
    // Every Codex server the agent starts answers a prompt and then, asked
    // to finish, lingers five seconds as its thread's writer.
    let script = provider_fakes::script::Script {
        steps: vec![text("answered"), wire_turn_end()],
        exit_ms: 5_000,
        ..provider_fakes::script::Script::default()
    };
    let script_path = install.path("lingering.json");
    std::fs::write(&script_path, serde_json::to_string(&script).unwrap()).unwrap();
    launch.provider_env.insert(
        provider_fakes::script::SCRIPT_ENV.to_owned(),
        script_path.to_string_lossy().into_owned(),
    );
    launch.provider_env.insert(
        provider_fakes::INPUT_LOG_ENV.to_owned(),
        log.to_string_lossy().into_owned(),
    );
    // The agent will not answer its stop: the daemon kills it at once.
    launch.core.stop_deadline_ms = 500;
    let daemon = install.start("boot-1", launch).await;
    let runtime = runtime(&daemon, &install);
    let id = id_of(
        &runtime
            .spawn(
                wire::CreateAgentRequest {
                    provider: "codex".into(),
                    ..create(&install.work, "codex", Some("first"))
                },
                None,
            )
            .await
            .unwrap(),
    );
    let dir = install.agent_dir(id);
    let at_rest = |incarnation: u32| {
        let runtime = runtime.clone();
        move || {
            let runtime = runtime.clone();
            async move {
                let row = runtime.agent(id).await.map_err(|error| error.to_string())?;
                (row.incarnation == incarnation
                    && row.lifecycle == Lifecycle::Live as i32
                    && row.phase() == Phase::Idle)
                    .then_some(())
                    .ok_or_else(|| {
                        format!(
                            "incarnation {}, {:?}, {:?}",
                            row.incarnation,
                            row.lifecycle(),
                            row.phase()
                        )
                    })
            }
        }
    };
    until("the first incarnation at rest", at_rest(1))
        .await
        .unwrap();

    // A frozen agent cannot answer the stop, so the deadline's kill ends
    // it, as when a stop overruns; its Codex server is told to finish.
    support::agent_process(&dir)
        .await
        .suspend()
        .expect("the agent process is frozen");
    let stopped = runtime.file(id, Filing::Closed).await.unwrap();
    assert_eq!(stopped.exit_cause(), ExitCause::Killed);

    runtime
        .resume(
            id,
            Some(wire::Bootstrap {
                of: Some(wire::bootstrap::Of::Prompt(submission(b"p1", "carry on"))),
                ..Default::default()
            }),
        )
        .await
        .expect("the resume is accepted");
    let rested = until(
        "the resumed incarnation to resume its thread, take its prompt and rest",
        at_rest(2),
    )
    .await;
    let input = std::fs::read_to_string(&log).unwrap_or_default();
    let resumes = input.matches("\"thread/resume\"").count();
    let turns = input.matches("\"turn/start\"").count();
    kill_all(&runtime).await;
    drop(runtime);
    daemon.shutdown().await.unwrap();
    rested.unwrap_or_else(|stuck| {
        panic!(
            "the resume raced the old Codex server, which still held the thread: {stuck:?}; \
             Codex read {resumes} thread/resume and {turns} turn/start"
        )
    });
    assert_eq!(turns, 2, "the resumed incarnation ran its prompt");
    // Only where a family outlives its holder is the old server left behind
    // to wait for: elsewhere it ends with the agent, and the resume finds
    // no writer.
    if os::testing::FAMILY_OUTLIVES_ITS_HOLDER {
        assert!(
            resumes > 1,
            "the resume never met the old server still writing the thread: Codex read {resumes} thread/resume"
        );
    }
}

/// The same kill, but the Codex server never finishes on the terminate
/// signal: real Codex with a command approval open goes on waiting for it,
/// so the tether's SIGTERM leaves it holding the thread for good. When the
/// agent process dies without its own orderly exit (the daemon's kill
/// escalation, a resume reaping a dying agent, a crash), nothing ever
/// sends that server SIGKILL, and every later resume is refused with
/// "thread … already has an active writer" (QA: a Codex agent waiting on an
/// approval when its daemon died could never be resumed). Formerly the
/// server stood behind for a moment: the server is in a process group of its own,
/// is told to finish by its tether once the agent dies, and, like real
/// Codex, can take seconds to exit, staying its thread's writer until it
/// does. A resume in that moment must wait for the old server (or retry
/// past it), not race it: the next incarnation resumes the thread, takes
/// its prompt and comes to rest. Real Codex refuses the racing resume with
/// "thread … already has an active writer", and the agent then sat at
/// starting forever.
#[tokio::test(flavor = "multi_thread")]
async fn a_codex_server_that_ignores_terminate_does_not_hold_its_thread_from_the_next_incarnation()
{
    let install = Install::new();
    let log = install.path("codex-input.jsonl");
    let mut launch = install.launch("lingering", vec![]);
    // Every Codex server the agent starts answers a prompt and then, asked
    // to finish, stays its thread's writer for two minutes, longer than any
    // wait here: it does not finish on the terminate signal alone.
    let script = provider_fakes::script::Script {
        steps: vec![text("answered"), wire_turn_end()],
        exit_ms: 120_000,
        ..provider_fakes::script::Script::default()
    };
    let script_path = install.path("lingering.json");
    std::fs::write(&script_path, serde_json::to_string(&script).unwrap()).unwrap();
    launch.provider_env.insert(
        provider_fakes::script::SCRIPT_ENV.to_owned(),
        script_path.to_string_lossy().into_owned(),
    );
    launch.provider_env.insert(
        provider_fakes::INPUT_LOG_ENV.to_owned(),
        log.to_string_lossy().into_owned(),
    );
    // The agent will not answer its stop: the daemon kills it at once.
    launch.core.stop_deadline_ms = 500;
    let daemon = install.start("boot-1", launch).await;
    let runtime = runtime(&daemon, &install);
    let id = id_of(
        &runtime
            .spawn(
                wire::CreateAgentRequest {
                    provider: "codex".into(),
                    ..create(&install.work, "codex", Some("first"))
                },
                None,
            )
            .await
            .unwrap(),
    );
    let dir = install.agent_dir(id);
    let at_rest = |incarnation: u32| {
        let runtime = runtime.clone();
        move || {
            let runtime = runtime.clone();
            async move {
                let row = runtime.agent(id).await.map_err(|error| error.to_string())?;
                (row.incarnation == incarnation
                    && row.lifecycle == Lifecycle::Live as i32
                    && row.phase() == Phase::Idle)
                    .then_some(())
                    .ok_or_else(|| {
                        format!(
                            "incarnation {}, {:?}, {:?}",
                            row.incarnation,
                            row.lifecycle(),
                            row.phase()
                        )
                    })
            }
        }
    };
    until("the first incarnation at rest", at_rest(1))
        .await
        .unwrap();

    // A frozen agent cannot answer the stop, so the deadline's kill ends
    // it, as when a stop overruns; its Codex server is told to finish.
    support::agent_process(&dir)
        .await
        .suspend()
        .expect("the agent process is frozen");
    let stopped = runtime.file(id, Filing::Closed).await.unwrap();
    assert_eq!(stopped.exit_cause(), ExitCause::Killed);

    runtime
        .resume(
            id,
            Some(wire::Bootstrap {
                of: Some(wire::bootstrap::Of::Prompt(submission(b"p1", "carry on"))),
                ..Default::default()
            }),
        )
        .await
        .expect("the resume is accepted");
    let rested = until(
        "the resumed incarnation to resume its thread, take its prompt and rest",
        at_rest(2),
    )
    .await;
    let input = std::fs::read_to_string(&log).unwrap_or_default();
    let resumes = input.matches("\"thread/resume\"").count();
    let turns = input.matches("\"turn/start\"").count();
    kill_all(&runtime).await;
    drop(runtime);
    daemon.shutdown().await.unwrap();
    rested.unwrap_or_else(|stuck| {
        panic!(
            "the old Codex server, told only to terminate, still held the thread: {stuck:?}; \
             Codex read {resumes} thread/resume and {turns} turn/start"
        )
    });
    assert_eq!(turns, 2, "the resumed incarnation ran its prompt");
    // Only where a family outlives its holder is the old server left behind
    // to wait for: elsewhere it ends with the agent, and the resume finds
    // no writer.
    if os::testing::FAMILY_OUTLIVES_ITS_HOLDER {
        assert!(
            resumes > 1,
            "the resume never met the old server still writing the thread: Codex read {resumes} thread/resume"
        );
    }
}

/// A child agent ends after its one turn, as finished. When its daemon is
/// gone past the grace and the child drains, the turn it was draining
/// through still ends the child's work: its report reaches the parent as
/// finished, so its row must say finished too, not "while the daemon was
/// away" (QA: a child the parent heard finish was listed as lost). This is
/// wrong at the production grace too, for a child still working when the
/// grace runs out.
#[tokio::test(flavor = "multi_thread")]
async fn a_child_that_finishes_its_turn_while_its_daemon_is_away_ends_finished() {
    let install = Install::new();
    let gate = install.path("gate");
    let never = install.path("never");
    let short = |mut launch: node::Launch| {
        launch.agent.grace_secs = 1;
        launch.agent.drain_secs = 5;
        launch
    };
    let held = short(install.launch("held", vec![wait_for(&never)]));
    let gated = short(install.launch(
        "gated",
        vec![wait_for(&gate), text("done"), wire_turn_end()],
    ));
    let daemon = install.start("boot-1", held.clone()).await;
    let runtime = runtime(&daemon, &install);
    let parent = id_of(
        &runtime
            .spawn(create(&install.work, "parent", Some("hold")), None)
            .await
            .unwrap(),
    );
    runtime.set_launch(gated);
    let child = id_of(
        &runtime
            .spawn(create(&install.work, "child", Some("work")), Some(parent))
            .await
            .unwrap(),
    );
    until("the child's turn to start", || working(&runtime, child))
        .await
        .unwrap();

    let gone = std::sync::Arc::downgrade(&runtime);
    drop(runtime);
    drop(daemon);
    until("the crashed daemon to let go", || async {
        gone.upgrade()
            .map_or(Ok(()), |_| Err("the runtime is still held"))
    })
    .await
    .unwrap();
    let dir = install.agent_dir(child);
    until("the child to lose its daemon", || {
        std::future::ready(lost_its_daemon(&dir))
    })
    .await
    .unwrap();
    // The child's work finishes with no daemon running.
    std::fs::write(&gate, "").unwrap();
    until("the child to exit with no daemon", || {
        std::future::ready(
            (!agent_dir::locked(&dir))
                .then_some(())
                .ok_or("its process still holds the directory"),
        )
    })
    .await
    .unwrap();

    let daemon = install.start("boot-1", held).await;
    let runtime = support::runtime(&daemon, &install);
    let row = runtime.agent(child).await.unwrap();
    let cause = row.exit_cause();
    kill_all(&runtime).await;
    drop(runtime);
    daemon.shutdown().await.unwrap();
    assert_eq!(
        cause,
        ExitCause::Finished,
        "a child whose turn ended while its daemon was away finished its work"
    );
}

/// An agent's amux tools reach the daemon through `<dir>/tools.sock`, which
/// the daemon serves for that agent alone. A daemon that adopts a live agent
/// after a restart must serve it again, or every fleet tool call the agent
/// makes answers "amux daemon isn't running" until the agent is stopped and
/// resumed (QA: Codex agents that outlived a daemon restart lost amux's
/// tools).
#[tokio::test(flavor = "multi_thread")]
async fn a_restarted_daemon_serves_the_tools_of_the_agents_it_adopts() {
    let install = Install::new();
    let launch = install.launch("idle", vec![]);
    let daemon = install.start("boot-1", launch.clone()).await;
    let runtime = runtime(&daemon, &install);
    let id = id_of(
        &runtime
            .spawn(create(&install.work, "stays", None), None)
            .await
            .unwrap(),
    );
    let tools = install.agent_dir(id).join(agent_dir::TOOLS_SOCK);
    assert!(
        listens(&tools).await,
        "the spawning daemon serves its tools"
    );

    drop(runtime);
    drop(daemon);
    let daemon = install.start("boot-1", launch).await;
    let runtime = support::runtime(&daemon, &install);
    let report = daemon.sweep(install.profile).unwrap().clone();
    assert_eq!(report.live, vec![id], "the live agent was adopted");
    let served = listens(&tools).await;
    kill_all(&runtime).await;
    drop(runtime);
    daemon.shutdown().await.unwrap();
    assert!(
        served,
        "the adopting daemon serves the adopted agent's tools.sock"
    );
}

fn claude_input(of: wire::claude_input::Of) -> wire::Input {
    wire::Input::new(
        uuid::Uuid::new_v4().as_bytes().to_vec(),
        wire::ClaudeInput { of: Some(of) },
    )
}

/// A person's Stop is "stop now": the turn is cancelled the provider's own
/// way and the agent exits as stopped within seconds, whatever its turn
/// was doing. Every client sends the same stop; there is no "stop when
/// done". Today the stop waits for the running command, and only the stop
/// deadline's kill ends it, recorded as killed (QA: a stop mid-command
/// read "ended unexpectedly" after half a minute).
#[tokio::test(flavor = "multi_thread")]
async fn a_persons_stop_ends_a_working_agent_as_stopped_within_seconds() {
    let install = Install::new();
    let never = install.path("never");
    let command = provider_fakes::script::Step::Tool(provider_fakes::script::Tool {
        name: None,
        class: provider_fakes::script::ToolClass::Consequential,
        input: None,
        outcome: Default::default(),
        wait_for: Some(never),
    });
    let daemon = install
        .start("boot-1", install.launch("long-command", vec![command]))
        .await;
    let runtime = runtime(&daemon, &install);
    let agent = runtime
        .spawn(
            create(&install.work, "builder", Some("run the long build")),
            None,
        )
        .await
        .unwrap();
    let id = id_of(&agent);
    until("the command to run", || working(&runtime, id))
        .await
        .unwrap();
    let started = std::time::Instant::now();
    // The stop every client sends today; the decided wire has no mode.
    let stopped =
        tokio::time::timeout(Duration::from_secs(8), runtime.file(id, Filing::Closed)).await;
    let took = started.elapsed();
    kill_all(&runtime).await;
    let row = runtime.agent(id).await.unwrap();
    drop(runtime);
    daemon.shutdown().await.unwrap();
    println!(
        "the stop answered after {took:?}: {stopped:?}; the row ended {:?}",
        row.exit_cause()
    );
    assert!(
        matches!(&stopped, Ok(Ok(_))),
        "a person's stop of a working agent did not end it within seconds: {stopped:?}"
    );
    assert_eq!(row.exit_cause(), ExitCause::Stopped);
}

/// A resumed agent carries on with the settings it last ran with, not the
/// ones it was created with: a permission and an effort chosen in the chat
/// survive a stop and a resume (QA: a resume silently went back to plan
/// mode and to the creation model).
#[tokio::test(flavor = "multi_thread")]
async fn a_resume_keeps_the_permission_and_effort_the_agent_last_ran_with() {
    let install = Install::new();
    let daemon = install
        .start("boot-1", install.launch("idle", vec![]))
        .await;
    let runtime = runtime(&daemon, &install);
    let agent = runtime
        .spawn(create(&install.work, "settled", None), None)
        .await
        .unwrap();
    let id = id_of(&agent);
    for of in [
        wire::claude_input::Of::Permission(wire::SetPermission {
            value: "acceptEdits".into(),
        }),
        wire::claude_input::Of::Effort(wire::SetEffort {
            effort: Some("high".into()),
        }),
    ] {
        let answer = runtime
            .send_input(&wire::SendInputRequest {
                agent_id: agent.agent_id.clone(),
                input: Some(claude_input(of)),
            })
            .await
            .unwrap();
        assert!(
            matches!(answer.of, Some(wire::send_input_response::Of::Accepted(_))),
            "{answer:?}"
        );
    }
    until("the snapshot to hold the new settings", || async {
        let key = key(&runtime, id);
        let cut = runtime
            .read_store(move |store| store.cut(&key, 0, 0).unwrap())
            .await
            .unwrap();
        let settings = cut
            .snapshot
            .map(|snapshot| snapshot.settings().clone())
            .unwrap_or_default();
        (settings.permission.as_deref() == Some("acceptEdits")
            && settings.effort.as_deref() == Some("high"))
        .then_some(())
        .ok_or_else(|| {
            format!(
                "permission {:?}, effort {:?}",
                settings.permission, settings.effort
            )
        })
    })
    .await
    .unwrap();
    runtime.kill_agent(id).await.unwrap();
    runtime.resume(id, None).await.unwrap();
    kill_all(&runtime).await;
    drop(runtime);
    daemon.shutdown().await.unwrap();
    let config = spec(&install.agent_dir(id), 2)
        .config
        .unwrap_or_default()
        .settings
        .unwrap_or_default();
    println!("the resumed incarnation's settings: {config:?}");
    assert_eq!(
        config.permission.as_deref(),
        Some("acceptEdits"),
        "the resume went back to the permission the agent was created with"
    );
    assert!(
        format!("{config:?}").contains("effort: Some(\"high\")"),
        "the resume dropped the effort the agent last ran with: {config:?}"
    );
}
