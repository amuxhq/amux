//! The amux binary as a person and a service manager run it: a real
//! daemon (`amux daemon`, or `amux server start`) hosting real agent
//! processes on the fake providers, driven through the CLI verbs, with the
//! test reading the chat back over the profile's client socket.
//!
//! The daemon is killed mid-turn and its agents finish their turns
//! without it; a restarted daemon adopts them and ingests what they wrote
//! meanwhile; an agent that exited while no daemon was running is found
//! exited; and resuming either loses nothing of what came before.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};
use std::time::Duration;

use patience::{PATIENCE, holds_for, until, until_within};
use provider_fakes::{SCRIPT_ENV, Script, Step, dispatch};
use tokio::io::AsyncBufReadExt as _;
use tokio::process::{Child, Command};
use tonic::transport::{Channel, Endpoint};
use wire::installation_service_client::InstallationServiceClient;

use crate::support::chat;
/// How long agents outlive their daemon. Long enough to restart a daemon
/// under them in a test, short enough to wait out when a test wants them
/// gone.
const GRACE_SECS: u64 = 10;

/// The fake providers, beside the amux binary.
fn binaries() -> &'static Path {
    provider_fakes::binaries::dir()
}

/// An installation in a temporary directory whose `claude` and `codex` are
/// the fakes, all playing one script.
struct Install {
    root: tempfile::TempDir,
    config: PathBuf,
    /// The installation's root, which the config names.
    data: PathBuf,
    /// The front door, which the config leaves to its default in the root.
    socket: PathBuf,
    work: PathBuf,
    daemon: Option<Child>,
    /// Started by `amux server start`: stopped with `amux server stop`.
    detached: bool,
}

impl Install {
    fn new(steps: Vec<Step>) -> Self {
        Self::rooted_at(steps, "data")
    }

    /// An installation whose root is `data` in the temporary directory.
    fn rooted_at(steps: Vec<Step>, data: &str) -> Self {
        let root = tempfile::tempdir().expect("a temp dir");
        let bin = root.path().join("bin");
        let work = root.path().join("work");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(&work).unwrap();
        for (name, fake) in [("claude", "fake-claude"), ("codex", "fake-codex")] {
            dispatch::link(
                &dispatch::program(binaries(), fake),
                &dispatch::program(&bin, name),
            )
            .unwrap();
        }
        // The built-in ACP agents' commands, shadowed by a program that
        // fails at once: a daemon whose config file is removed under it
        // reads the built-ins' own commands again, which on the machine's
        // PATH would start the Antigravity, OpenCode or Grok installed
        // there (see `support::NO_REAL_AGENTS`).
        for name in ["agy", "opencode", "grok"] {
            dispatch::install(
                &dispatch::program(binaries(), dispatch::BINARY),
                &dispatch::program(&bin, name),
                &dispatch::Plan::Answer {
                    lines: 0,
                    stdout: String::new(),
                    stderr: String::new(),
                    code: 1,
                },
            )
            .unwrap();
        }
        let script = root.path().join("script.json");
        std::fs::write(
            &script,
            serde_json::to_string(&Script {
                steps,
                ..Script::default()
            })
            .unwrap(),
        )
        .unwrap();
        let data = root.path().join(data);
        let socket = data.join("amux.sock");
        let config = root.path().join("config.toml");
        std::fs::write(
            &config,
            format!(
                "root = {:?}\nsupervisor = false\n\
                 [agent]\ngrace_secs = {GRACE_SECS}\ndrain_secs = 5\n{}",
                data.display().to_string(),
                crate::support::NO_REAL_AGENTS,
            ),
        )
        .unwrap();
        Self {
            root,
            config,
            data,
            socket,
            work,
            daemon: None,
            detached: false,
        }
    }

    /// A command for the amux binary in this installation's environment.
    fn command(&self, args: &[&str]) -> Command {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let path = std::env::join_paths(
            std::iter::once(self.root.path().join("bin")).chain(std::env::split_paths(&path)),
        )
        .unwrap();
        os::testing::require_test_runner("this test runs amux");
        let mut command = Command::new(source_tree::bin!("amux"));
        command
            .args(args)
            .env("AMUX_CONFIG", &self.config)
            .env("PATH", path)
            .env(
                SCRIPT_ENV,
                self.root
                    .path()
                    .join("script.json")
                    .to_string_lossy()
                    .as_ref(),
            )
            .env("CLAUDE_CONFIG_DIR", self.root.path().join("claude"))
            // Real mDNS would have macOS ask for Local Network access once
            // per rebuilt test binary.
            .env("AMUX_TEST_DISCOVERY_MODE", "disabled")
            .env_remove("AMUX_LOG")
            .stdin(Stdio::null())
            .kill_on_drop(true);
        command
    }

    /// Runs a CLI verb to completion.
    async fn amux(&self, args: &[&str]) -> Output {
        let run = self.command(args).output();
        tokio::time::timeout(PATIENCE, run)
            .await
            .unwrap_or_else(|_| panic!("amux {args:?} did not finish"))
            .expect("amux runs")
    }

    /// Runs a CLI verb that must succeed and returns what it printed.
    async fn ok(&self, args: &[&str]) -> String {
        let output = self.amux(args).await;
        assert!(
            output.status.success(),
            "amux {args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }

    /// Runs the daemon in the foreground as a service manager would, and
    /// waits until it serves: its front door answers and it has logged its
    /// serving line. The daemon binds the front door before it logs that
    /// line, so a test counting serving lines waits for both.
    async fn run_daemon(&mut self) {
        assert!(self.daemon.is_none(), "one daemon at a time");
        let served = serving_lines(self).len();
        let log = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.root.path().join("daemon.stderr"))
            .unwrap();
        let child = self
            .command(&["daemon"])
            .stdout(Stdio::null())
            .stderr(log)
            .spawn()
            .expect("the daemon starts");
        self.daemon = Some(child);
        until("the front door answers", || async {
            self.front_door().await.map(|_| ()).ok_or("no front door")
        })
        .await
        .unwrap();
        until("the daemon logs that it serves", || async {
            let lines = serving_lines(self).len();
            (lines > served)
                .then_some(())
                .ok_or_else(|| format!("{lines} serving lines, {served} before this start"))
        })
        .await
        .unwrap();
    }

    /// SIGKILLs the daemon: no clean shutdown, no chance to tell anyone.
    async fn kill_daemon(&mut self) {
        let mut daemon = self.daemon.take().expect("a daemon runs");
        daemon.kill().await.expect("the daemon is killed");
    }

    async fn front_door(&self) -> Option<Channel> {
        channel(&self.socket).await.ok()
    }

    /// A client of the first profile's node.
    async fn client(&self) -> client::Client {
        let door = self.front_door().await.expect("a daemon answers");
        let profile = InstallationServiceClient::new(door)
            .list_profiles(wire::ListProfilesRequest {})
            .await
            .unwrap()
            .into_inner()
            .profiles
            .into_iter()
            .next()
            .expect("a profile");
        let socket = Path::new(&profile.socket_path);
        client::Client::connect(socket, client::Surface::Terminal)
            .await
            .unwrap()
    }

    fn agent_dir(&self, id: &[u8]) -> PathBuf {
        let profiles = self.data.join("profiles");
        let profile = std::fs::read_dir(&profiles)
            .unwrap()
            .next()
            .expect("a profile directory")
            .unwrap()
            .path();
        profile
            .join("agents")
            .join(uuid::Uuid::from_slice(id).unwrap().to_string())
    }
}

impl Drop for Install {
    fn drop(&mut self) {
        if let Some(daemon) = self.daemon.as_mut() {
            let _ = daemon.start_kill();
        }
        if self.detached {
            let _ = std::process::Command::new(source_tree::bin!("amux"))
                .args(["server", "stop"])
                .env("AMUX_CONFIG", &self.config)
                .env("AMUX_TEST_DISCOVERY_MODE", "disabled")
                .output();
        }
    }
}

async fn channel(path: &Path) -> std::io::Result<Channel> {
    let path = path.to_owned();
    Endpoint::from_static("http://amux.test")
        .connect_with_connector(tower::service_fn(move |_| {
            let path = path.clone();
            async move {
                agent::local_socket::connect(&path)
                    .await
                    .map(hyper_util::rt::TokioIo::new)
            }
        }))
        .await
        .map_err(std::io::Error::other)
}

fn texts(chat: &[(String, String)]) -> Vec<&str> {
    chat.iter().map(|(_, text)| text.as_str()).collect()
}

fn count(chat: &[(String, String)], text: &str) -> usize {
    chat.iter().filter(|(_, said)| said == text).count()
}

/// How many turns the agent's journal says ended, read from its files.
fn turns_journaled(dir: &Path) -> usize {
    journal::Reader::new(dir.join("journal"), 0)
        .read_to_end()
        .map(|batch| {
            batch
                .frames
                .iter()
                .filter(|(_, step)| step.report.is_some())
                .count()
        })
        .unwrap_or(0)
}

/// The id of the agent `amux create` just created, from its output.
fn created_id(output: &str) -> Vec<u8> {
    let start = output.find('(').expect("an id in parentheses") + 1;
    let end = output[start..].find(')').unwrap() + start;
    uuid::Uuid::parse_str(&output[start..end])
        .unwrap()
        .as_bytes()
        .to_vec()
}

fn line_of<'a>(listing: &'a str, name: &str) -> &'a str {
    listing
        .lines()
        .find(|line| line.split_whitespace().next() == Some(name))
        .unwrap_or_else(|| panic!("no {name} in:\n{listing}"))
}

/// Says something, holds the turn until the gate exists, then finishes.
fn gated_turn(gate: &Path) -> Vec<Step> {
    vec![
        Step::Text {
            chunks: vec!["started".to_owned()],
        },
        Step::WaitFor {
            path: gate.to_owned(),
        },
        Step::Text {
            chunks: vec!["finished".to_owned()],
        },
        Step::TurnEnd,
    ]
}

#[tokio::test(flavor = "multi_thread")]
async fn a_daemon_killed_mid_turn_loses_nothing() {
    let gate = tempfile::tempdir().unwrap();
    let gate = gate.path().join("gate");
    let mut install = Install::new(gated_turn(&gate));
    install.run_daemon().await;
    let work = install.work.to_string_lossy().into_owned();

    let claude = created_id(
        &install
            .ok(&[
                "new",
                "claude",
                "--name",
                "claude",
                "--cwd",
                &work,
                "--prompt",
                "first task",
            ])
            .await,
    );
    let codex = created_id(
        &install
            .ok(&[
                "new",
                "codex",
                "--name",
                "codex",
                "--cwd",
                &work,
                "--prompt",
                "first task",
            ])
            .await,
    );
    let client = install.client().await;
    for agent in [&claude, &codex] {
        until("both agents are mid-turn", || {
            let client = client.clone();
            async move {
                let chat = chat(&client, agent).await;
                texts(&chat)
                    .contains(&"started")
                    .then_some(())
                    .ok_or_else(|| format!("chat: {chat:?}"))
            }
        })
        .await
        .unwrap();
    }
    assert!(line_of(&install.ok(&["ls"]).await, "claude").contains("working"));

    // The daemon dies mid-turn. Nothing tells the agents but their control
    // sockets closing; they carry on and finish their turns into their
    // journals with no daemon to read them.
    install.kill_daemon().await;
    std::fs::write(&gate, b"").unwrap();
    for agent in [&claude, &codex] {
        let dir = install.agent_dir(agent);
        until("each agent finishes its turn with no daemon", || async {
            let turns = turns_journaled(&dir);
            (turns == 1)
                .then_some(())
                .ok_or_else(|| format!("{turns} turns journaled"))
        })
        .await
        .unwrap();
        assert!(agent_dir::locked(&dir), "the agent is still running");
    }

    // A new daemon adopts them and ingests what they wrote meanwhile.
    install.run_daemon().await;
    let client = install.client().await;
    let before: BTreeMap<&str, Vec<(String, String)>> = [
        ("claude", chat(&client, &claude).await),
        ("codex", chat(&client, &codex).await),
    ]
    .into();
    for (name, chat) in &before {
        assert_eq!(
            count(chat, "first task") + count(chat, "started") + count(chat, "finished"),
            3,
            "{name}'s whole first turn is in the store: {:?}",
            texts(chat)
        );
    }
    let listing = install.ok(&["ls"]).await;
    for name in ["claude", "codex"] {
        assert!(
            line_of(&listing, name).contains("idle"),
            "{name} is adopted, live and idle:\n{listing}"
        );
    }

    // Stopped and resumed through the CLI, the Claude agent keeps every
    // item of its first incarnation and adds its second turn.
    install.ok(&["settle", "claude"]).await;
    assert!(line_of(&install.ok(&["ls"]).await, "claude").contains("settled"));
    install.ok(&["resume", "claude", "second", "task"]).await;
    until("the resumed agent finishes its second turn", || {
        let client = client.clone();
        let claude = &claude;
        async move {
            let chat = chat(&client, claude).await;
            (count(&chat, "finished") == 2)
                .then_some(())
                .ok_or_else(|| format!("chat: {chat:?}"))
        }
    })
    .await
    .unwrap();
    let after = chat(&client, &claude).await;
    for item in &before["claude"] {
        assert!(after.contains(item), "{item:?} survives the resume");
    }
    assert!(texts(&after).contains(&"second task"));

    // Codex exits while no daemon runs: the next daemon finds it exited,
    // with everything it wrote, and a resume picks up from there.
    install.kill_daemon().await;
    let codex_dir = install.agent_dir(&codex);
    until_within(
        "codex drains and exits once its grace runs out",
        Duration::from_secs(GRACE_SECS) + PATIENCE,
        || async {
            (!agent_dir::locked(&codex_dir))
                .then_some(())
                .ok_or("the directory is still locked")
        },
    )
    .await
    .unwrap();
    install.run_daemon().await;
    let client = install.client().await;
    assert!(
        line_of(&install.ok(&["ls"]).await, "codex").contains("exited: while amux was stopped")
    );
    let found = chat(&client, &codex).await;
    for item in &before["codex"] {
        assert!(
            found.contains(item),
            "{item:?} is still there after the exit"
        );
    }
    install.ok(&["resume", "codex", "second", "task"]).await;
    until("the resumed codex agent finishes its second turn", || {
        let client = client.clone();
        let codex = &codex;
        async move {
            let chat = chat(&client, codex).await;
            (count(&chat, "finished") == 2)
                .then_some(())
                .ok_or_else(|| format!("chat: {chat:?}"))
        }
    })
    .await
    .unwrap();
    let after = chat(&client, &codex).await;
    for item in &before["codex"] {
        assert!(after.contains(item), "{item:?} survives the resume");
    }

    for name in ["claude", "codex"] {
        install.ok(&["settle", name]).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_cli_verbs_work_against_a_started_daemon() {
    let gate = tempfile::tempdir().unwrap();
    let gate = gate.path().join("gate");
    std::fs::write(&gate, b"").unwrap();
    let mut install = Install::new(gated_turn(&gate));
    let work = install.work.to_string_lossy().into_owned();

    // With no daemon and no supervisor a client starts nothing: it says
    // the service manager owns the daemon and waits for one to appear.
    let mut waiting = install
        .command(&["ls"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut said = tokio::io::BufReader::new(waiting.stderr.take().unwrap()).lines();
    let line = tokio::time::timeout(PATIENCE, said.next_line())
        .await
        .expect("the client says why it waits")
        .unwrap()
        .expect("a line");
    assert!(
        line.contains("no supervisor") && line.contains("service manager"),
        "{line}"
    );
    // A window: a daemon that must not start leaves no mark to wait on.
    holds_for("no daemon started", Duration::from_millis(500), || async {
        install.front_door().await.is_none()
    })
    .await
    .expect("the waiting client started no daemon");

    // `amux server start` runs the startup path detached, and the waiting
    // client carries on once it answers.
    install.detached = true;
    assert!(install.ok(&["server", "start"]).await.contains("Started"));
    let listed = tokio::time::timeout(PATIENCE, waiting.wait_with_output())
        .await
        .expect("the waiting client finishes")
        .unwrap();
    assert!(listed.status.success());
    assert_eq!(String::from_utf8_lossy(&listed.stdout), "No agents.\n");
    assert!(
        install
            .ok(&["server", "start"])
            .await
            .contains("already running")
    );

    let profiles = install.ok(&["profile", "ls"]).await;
    assert!(profiles.contains("default"), "{profiles}");

    let helper = created_id(
        &install
            .ok(&["new", "claude", "--name", "helper", "--cwd", &work])
            .await,
    );
    let client = install.client().await;
    assert!(
        install
            .ok(&["send", "helper", "hello", "there"])
            .await
            .contains("Sent")
    );
    until("the prompt and its answer are in the chat", || {
        let client = client.clone();
        let helper = &helper;
        async move {
            let chat = chat(&client, helper).await;
            (count(&chat, "hello there") == 1 && count(&chat, "finished") == 1)
                .then_some(())
                .ok_or_else(|| format!("chat: {chat:?}"))
        }
    })
    .await
    .unwrap();

    install.ok(&["rename", "helper", "aide"]).await;
    let listing = install.ok(&["ls"]).await;
    assert!(line_of(&listing, "aide").contains("claude"), "{listing}");

    let bundle = install.ok(&["dump", "--reason", "a test"]).await;
    let bundle = PathBuf::from(bundle.trim());
    assert!(
        bundle.join(node::MANIFEST).is_file(),
        "{}",
        bundle.display()
    );

    // A missing agent is a plain refusal, not a crash.
    let missing = install.amux(&["send", "nobody", "hi"]).await;
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("no agent named nobody"));

    // Profiles are made, renamed and removed at the front door; a new one
    // does not take over as the profile verbs act in by default.
    let helper_dir = install.agent_dir(&helper);
    install.ok(&["profile", "new", "work"]).await;
    let profiles = install.ok(&["profile", "ls"]).await;
    assert!(
        profiles.find("default") < profiles.find("work"),
        "{profiles}"
    );
    assert!(install.ok(&["ls"]).await.contains("aide"));
    install.ok(&["profile", "rename", "work", "office"]).await;
    assert_eq!(
        install.ok(&["--profile", "office", "ls"]).await,
        "No agents.\n"
    );
    install.ok(&["profile", "rm", "office"]).await;
    assert!(!install.ok(&["profile", "ls"]).await.contains("office"));

    install.ok(&["rm", "aide"]).await;
    assert_eq!(install.ok(&["ls"]).await, "No agents.\n");
    assert!(!helper_dir.exists());

    // Stopped means gone: the lock is free for the next daemon at once.
    assert!(install.ok(&["server", "stop"]).await.contains("Stopped"));
    install.detached = false;
    assert!(install.front_door().await.is_none());
    install.run_daemon().await;
}

/// `amux uninstall` without a terminal refuses while agents run, and with
/// `--yes --delete-data` stops them, stops the daemon and deletes the
/// installation. An installation named by its config leaves the installed
/// binary, which serves the default one, where it is.
#[tokio::test(flavor = "multi_thread")]
async fn uninstall_stops_agents_and_the_daemon_and_deletes_the_installation() {
    let gate = tempfile::NamedTempFile::new().unwrap();
    let mut install = Install::new(gated_turn(gate.path()));
    let work = install.work.to_string_lossy().into_owned();
    install.run_daemon().await;
    created_id(
        &install
            .ok(&["new", "claude", "--name", "busy", "--cwd", &work])
            .await,
    );

    let refused = install.amux(&["uninstall"]).await;
    assert!(!refused.status.success());
    let said = String::from_utf8_lossy(&refused.stderr);
    assert!(
        said.contains("1 agent is still running") && said.contains("--yes"),
        "{said}"
    );
    assert!(install.front_door().await.is_some(), "nothing was stopped");

    let said = install.ok(&["uninstall", "--yes", "--delete-data"]).await;
    assert!(said.contains("Stopped busy."), "{said}");
    assert!(!said.contains("Removed amux from"), "{said}");
    let data = install.data.clone();
    assert!(!data.exists(), "{said}");
    assert!(!install.config.exists(), "{said}");
    let daemon = install.daemon.take().expect("the daemon ran");
    tokio::time::timeout(PATIENCE, daemon.wait_with_output())
        .await
        .expect("the daemon exits")
        .unwrap();
}

/// A root too deep for a Unix socket's address still has its front door
/// there, and the CLI finds it, as it finds the profile's socket beside it.
#[tokio::test(flavor = "multi_thread")]
async fn a_root_too_deep_for_a_socket_address_still_serves() {
    let mut install = Install::rooted_at(Vec::new(), &"deep".repeat(30));
    assert!(install.socket.as_os_str().len() > 108);
    install.detached = true;
    assert!(install.ok(&["server", "start"]).await.contains("Started"));
    assert!(install.socket.exists(), "{}", install.socket.display());
    assert!(install.ok(&["profile", "ls"]).await.contains("default"));
    assert_eq!(install.ok(&["ls"]).await, "No agents.\n");
    assert!(install.ok(&["server", "stop"]).await.contains("Stopped"));
    install.detached = false;
    assert!(install.front_door().await.is_none());
}

/// An install with no supervisor whose config is the default file under a
/// relative `XDG_CONFIG_HOME`: the CLI reads it from where it runs, and the
/// daemon it starts, which runs in the installation's root, reads that same
/// file and serves the root the CLI waits on.
#[tokio::test(flavor = "multi_thread")]
async fn a_daemon_started_under_a_relative_config_home_serves_the_callers_root() {
    use crate::support::desk::{Desk, LONG_GRACE_SECS};
    let desk = Desk::new(
        false,
        LONG_GRACE_SECS,
        node::version(),
        "http://127.0.0.1:9/",
        Vec::new(),
    );
    let home = desk.root.path().join("cfg").join("amux");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::copy(&desk.config, home.join("config.toml")).unwrap();
    let mut start = desk.command(&["server", "start"]);
    start
        .env_remove("AMUX_CONFIG")
        .env("XDG_CONFIG_HOME", "cfg")
        // Where a daemon that missed the file would put its root: in the
        // test's own folder, whatever this machine's home holds.
        .env("XDG_DATA_HOME", desk.root.path().join("elsewhere"))
        .env("HOME", desk.root.path().join("home"))
        .current_dir(desk.root.path());
    let started = tokio::time::timeout(PATIENCE, start.output())
        .await
        .expect("amux server start finishes")
        .unwrap();
    assert!(
        started.status.success(),
        "amux server start failed: {}{}",
        String::from_utf8_lossy(&started.stdout),
        String::from_utf8_lossy(&started.stderr)
    );
    assert!(desk.socket.exists(), "the daemon serves the config's root");
}

/// The `serving` lines of the daemon's log: one per start.
fn serving_lines(install: &Install) -> Vec<String> {
    std::fs::read_to_string(install.data.join("daemon.log"))
        .unwrap_or_default()
        .lines()
        .filter(|line| line.contains(" serving "))
        .map(str::to_owned)
        .collect()
}

/// The processes whose parent is `pid` that have exited and not been
/// waited for.
fn zombies_of(pid: u32) -> Vec<String> {
    let listed = std::process::Command::new("ps")
        .args(["-A", "-o", "pid=,ppid=,stat="])
        .output()
        .expect("ps runs");
    String::from_utf8_lossy(&listed.stdout)
        .lines()
        .filter(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            fields.get(1) == Some(&pid.to_string().as_str())
                && fields.get(2).is_some_and(|stat| stat.starts_with('Z'))
        })
        .map(str::to_owned)
        .collect()
}

/// Switching an experiment restarts a daemon that has no supervisor in
/// place, serving again with the experiments the config now switches on,
/// and its agent working on across it. Several switches in a row are one
/// restart, and a name this build does not have restarts nothing. Where the
/// OS has exec (Unix) the restart is the same process, so the service
/// manager running `amux daemon` sees nothing, and the agent the old image
/// started is reaped by the new one once it exits. Windows has no exec: the
/// daemon starts a successor and exits cleanly, and the successor serves.
#[tokio::test(flavor = "multi_thread")]
async fn switching_an_experiment_restarts_the_daemon_in_place_once() {
    let gate = tempfile::tempdir().unwrap();
    let gate = gate.path().join("gate");
    let mut install = Install::new(gated_turn(&gate));
    install.run_daemon().await;
    let pid = install
        .daemon
        .as_ref()
        .unwrap()
        .id()
        .expect("the daemon runs");
    let work = install.work.to_string_lossy().into_owned();
    let claude = created_id(
        &install
            .ok(&[
                "new",
                "claude",
                "--name",
                "claude",
                "--cwd",
                &work,
                "--prompt",
                "first task",
            ])
            .await,
    );
    let client = install.client().await;
    until("the agent is mid-turn", || {
        let client = client.clone();
        let claude = &claude;
        async move {
            let chat = chat(&client, claude).await;
            texts(&chat)
                .contains(&"started")
                .then_some(())
                .ok_or_else(|| format!("chat: {chat:?}"))
        }
    })
    .await
    .unwrap();
    assert_eq!(serving_lines(&install).len(), 1);

    let said = install
        .ok(&["config", "set", "experiments.enabled", r#"["workspaces"]"#])
        .await;
    assert!(said.contains("restarts to apply it"), "{said}");
    install
        .ok(&["config", "set", "experiments.enabled", r#"["suspension"]"#])
        .await;
    install
        .ok(&[
            "config",
            "set",
            "experiments.enabled",
            r#"["suspension", "teleport"]"#,
        ])
        .await;

    until("the daemon serves again", || async {
        let lines = serving_lines(&install);
        (lines.len() >= 2)
            .then_some(())
            .ok_or_else(|| format!("{lines:#?}"))
    })
    .await
    .unwrap();
    until("its front door answers again", || async {
        install
            .front_door()
            .await
            .map(|_| ())
            .ok_or("no front door")
    })
    .await
    .unwrap();
    let lines = serving_lines(&install);
    assert!(lines[0].contains("experiments=[]"), "{}", lines[0]);
    assert!(
        lines[1].contains(r#"experiments=["suspension/1"]"#),
        "{}",
        lines[1]
    );
    let daemon = install.daemon.as_mut().unwrap();
    if os::process::EXEC_KEEPS_PID {
        assert!(
            daemon.try_wait().unwrap().is_none(),
            "the daemon the service manager started is still running"
        );
        assert_eq!(daemon.id(), Some(pid), "the same process");
    } else {
        // No exec: the daemon started its successor and exited cleanly,
        // and the successor, which the test does not hold, is what serves.
        let exited = tokio::time::timeout(PATIENCE, daemon.wait())
            .await
            .expect("the daemon that started its successor exits")
            .unwrap();
        assert!(exited.success(), "it exits cleanly: {exited}");
        install.daemon = None;
        install.detached = true;
    }
    let dir = install.agent_dir(&claude);
    assert!(agent_dir::locked(&dir), "the agent kept running");

    // The turn the agent was in finishes, and the restarted daemon has it.
    std::fs::write(&gate, b"").unwrap();
    let client = install.client().await;
    until("the agent finishes its turn", || {
        let client = client.clone();
        let claude = &claude;
        async move {
            let chat = chat(&client, claude).await;
            (count(&chat, "finished") == 1)
                .then_some(())
                .ok_or_else(|| format!("chat: {chat:?}"))
        }
    })
    .await
    .unwrap();
    assert_eq!(count(&chat(&client, &claude).await, "first task"), 1);

    // A name only another build has changes nothing this daemon runs.
    install
        .ok(&[
            "config",
            "set",
            "experiments.enabled",
            r#"["suspension", "warp"]"#,
        ])
        .await;
    holds_for(
        "no second restart",
        node::RESTART_DEBOUNCE + Duration::from_secs(4),
        || async { serving_lines(&install).len() == 2 },
    )
    .await
    .expect("one restart");

    // The agent the replaced image started exits under the new one, which
    // waits for it.
    install.ok(&["settle", "claude"]).await;
    until("the agent exits", || async {
        (!agent_dir::locked(&dir))
            .then_some(())
            .ok_or("still running")
    })
    .await
    .unwrap();
    // A successor (Windows) is no parent of the agent, which leaves no
    // zombie: only an exec'd image has a child to reap.
    if !os::process::EXEC_KEEPS_PID {
        return;
    }
    until("the agent is reaped", || async {
        let zombies = zombies_of(pid);
        zombies
            .is_empty()
            .then_some(())
            .ok_or_else(|| format!("{zombies:?}"))
    })
    .await
    .unwrap();
}

/// A running experiment's own setting restarts the daemon in place as its
/// switch does, as suspension reads it: a value it cannot use, written by
/// hand, reads as the default it runs already, and a key it does not read is
/// nothing, so neither restarts; a new delay set with `amux config` is one
/// restart, and the next serving line runs it.
// On Windows, which has no exec, the restarted daemon is a new process the
// test doesn't hold: it is stopped at the end as one `server start` left is.
#[tokio::test(flavor = "multi_thread")]
async fn a_running_experiments_setting_restarts_the_daemon_once() {
    let mut install = Install::new(Vec::new());
    let mut text = std::fs::read_to_string(&install.config).unwrap();
    text.push_str("[experiments]\nenabled = [\"suspension\"]\n");
    std::fs::write(&install.config, &text).unwrap();
    install.run_daemon().await;

    text.push_str("[experiments.suspension]\nafter = \"soon\"\nbefore = \"1h\"\n");
    std::fs::write(&install.config, &text).unwrap();
    holds_for(
        "no restart for what suspension cannot use",
        node::RESTART_DEBOUNCE + Duration::from_secs(4),
        || async { serving_lines(&install).len() == 1 },
    )
    .await
    .expect("no restart");

    let said = install
        .ok(&["config", "set", "experiments.suspension.after", "45m"])
        .await;
    assert!(said.contains("restarts to apply it"), "{said}");
    until("the daemon serves again", || async {
        let lines = serving_lines(&install);
        (lines.len() >= 2)
            .then_some(())
            .ok_or_else(|| format!("{lines:#?}"))
    })
    .await
    .unwrap();
    install.detached = !os::process::EXEC_KEEPS_PID;
    let lines = serving_lines(&install);
    assert!(
        lines[0].contains(r#"experiment_settings=["suspension.after = 30m"]"#),
        "{}",
        lines[0]
    );
    assert!(
        lines[1].contains(r#"experiment_settings=["suspension.after = 45m"]"#),
        "{}",
        lines[1]
    );
    holds_for(
        "one restart",
        node::RESTART_DEBOUNCE + Duration::from_secs(3),
        || async { serving_lines(&install).len() == 2 },
    )
    .await
    .expect("one restart");
}

/// A daemon started on a config named explicitly (here by `AMUX_CONFIG`)
/// does not restart when that file is removed: the next start would refuse
/// a named file that is not there, so it counts as a config that does not
/// read, and the daemon keeps serving until the file is back.
#[tokio::test(flavor = "multi_thread")]
async fn a_named_config_removed_is_no_reason_to_restart() {
    let mut install = Install::new(Vec::new());
    let mut text = std::fs::read_to_string(&install.config).unwrap();
    text.push_str("[experiments]\nenabled = [\"suspension\"]\n");
    std::fs::write(&install.config, &text).unwrap();
    install.run_daemon().await;

    std::fs::remove_file(&install.config).unwrap();
    holds_for(
        "the daemon serving on",
        node::RESTART_DEBOUNCE + Duration::from_secs(4),
        || async { install.front_door().await.is_some() && serving_lines(&install).len() == 1 },
    )
    .await
    .expect("no restart while the named config is missing");

    std::fs::write(&install.config, &text).unwrap();
    holds_for(
        "the daemon serving on",
        node::RESTART_DEBOUNCE + Duration::from_secs(3),
        || async { serving_lines(&install).len() == 1 },
    )
    .await
    .expect("back as it was: nothing to restart for");
    assert!(install.front_door().await.is_some());
}

/// The log is a pipe whose reader has gone, so every line written to it is
/// refused, as a full disk refuses one. Losing the log is no reason to stop.
#[cfg(unix)] // Unix only by nature: a named pipe opened by a file's path, as a log
#[tokio::test(flavor = "multi_thread")]
async fn a_daemon_that_cannot_write_its_log_still_serves() {
    use std::io::Read as _;
    use std::os::unix::ffi::OsStrExt as _;
    use std::os::unix::fs::OpenOptionsExt as _;

    let mut install = Install::new(Vec::new());
    let log = install.root.path().join("log");
    let name = std::ffi::CString::new(log.as_os_str().as_bytes()).unwrap();
    // SAFETY: `name` is a path ended by a NUL, read during the call alone.
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
    let reader = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(&log)
        .unwrap();
    install.daemon = Some(
        install
            .command(&["daemon"])
            .env("AMUX_LOG", &log)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("the daemon starts"),
    );
    until("the daemon starts its log", || async {
        match (&reader).read(&mut [0; 1]) {
            Ok(1) => Ok(()),
            other => Err(format!("{other:?}")),
        }
    })
    .await
    .unwrap();
    drop(reader);

    until("the front door answers", || async {
        install
            .front_door()
            .await
            .map(|_| ())
            .ok_or("no front door")
    })
    .await
    .unwrap();
    install.ok(&["ls"]).await;
    let daemon = install.daemon.as_mut().unwrap();
    assert_eq!(daemon.try_wait().unwrap(), None, "the daemon is gone");
}
