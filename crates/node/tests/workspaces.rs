//! Starting agents in new workspaces under the `workspaces/1` experiment,
//! against real repositories and wt homes in temporary folders: the row is
//! the answer and the workspace is made after it, a git worktree carries
//! this host's marker and a wt tree its owner, a wt tree's environment
//! reaches the provider and its hooks run with its agents, each workspace
//! goes with its last agent, and the experiment's entry rides on the rows
//! to every host, whether it runs the experiment or not. Without the
//! experiment a new workspace is a plain worktree, as before.

use std::path::{Path, PathBuf};
use std::process::Command;

use prost::Message as _;
use support::synthetic::read_inventory_until;
use support::*;
use wire::experimental::{AgentWorkspace, WorkspaceKind};
use wire::{AgentSpec, inventory_event};

use crate::support;

fn git(cwd: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args([
            "-c",
            "user.name=amux",
            "-c",
            "user.email=amux@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.fsmonitor=false",
        ])
        .args(args)
        .current_dir(cwd)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

/// A canonical folder under the installation's scratch directory.
fn place(install: &Install, name: &str) -> PathBuf {
    let path = install.path(name);
    std::fs::create_dir_all(&path).unwrap();
    path.canonicalize().unwrap()
}

/// A repository named `shop` with `feature` checked out, one commit past
/// `main`.
fn repository(install: &Install) -> PathBuf {
    let repo = place(install, "shop");
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "start"]);
    git(&repo, &["switch", "-q", "-c", "feature"]);
    std::fs::write(repo.join("feature.txt"), "on feature\n").unwrap();
    git(&repo, &["add", "feature.txt"]);
    git(&repo, &["commit", "-q", "-m", "feature"]);
    repo
}

/// The `.wt.toml` a wt repository commits: an environment, and hooks that
/// record each run in the tree.
const WT_CONFIG: &str = r#"
[env]
SHOP_MODE = "tree-{{name}}"

[lifecycle]
create = "echo created >> .wt/ran"
start = "echo started >> .wt/ran"
stop = "echo stopped >> .wt/ran"
"#;

/// A repository named `shop` on `main`, configured for wt, with a bare
/// `origin` whose default branch is `main`.
fn wt_repository(install: &Install) -> PathBuf {
    wt_repository_with(install, WT_CONFIG)
}

fn wt_repository_with(install: &Install, config: &str) -> PathBuf {
    let repo = place(install, "shop");
    git(&repo, &["init", "-q", "-b", "main"]);
    std::fs::write(repo.join(".wt.toml"), config).unwrap();
    git(&repo, &["add", ".wt.toml"]);
    git(&repo, &["commit", "-q", "-m", "wt"]);
    let origin = install.path("origin.git");
    git(
        &install.path(""),
        &["init", "-q", "--bare", "-b", "main", "origin.git"],
    );
    git(
        &repo,
        &["remote", "add", "origin", &origin.to_string_lossy()],
    );
    git(&repo, &["push", "-q", "-u", "origin", "main"]);
    git(&repo, &["remote", "set-head", "origin", "main"]);
    repo
}

/// What an agent launches with: the experiment on or off, and wt's home in
/// the installation's scratch folder.
fn launch(install: &Install, on: bool) -> node::Launch {
    let mut launch = install.launch("idle", vec![]);
    if on {
        launch.experiments =
            ::settings::experiments::Enabled::of(&[&::settings::experiments::WORKSPACES]);
    }
    launch.wt_home = Some(place(install, "wt-home"));
    launch
}

fn in_new_workspace(cwd: &Path, name: &str) -> wire::CreateAgentRequest {
    wire::CreateAgentRequest {
        new_workspace: true,
        ..create(cwd, name, None)
    }
}

fn entry(agent: &wire::Agent) -> Option<AgentWorkspace> {
    wire::experimental::WORKSPACE.get(&agent.experimental)
}

/// The agent's first spec. The daemon writes it as it launches the
/// process, which may be just after the agent is listed live.
fn spec(install: &Install, agent: &wire::Agent) -> AgentSpec {
    let path = install.agent_dir(id_of(agent)).join("spec.1");
    let deadline = std::time::Instant::now() + PATIENCE;
    let bytes = loop {
        match std::fs::read(&path) {
            Ok(bytes) => break bytes,
            Err(error) if std::time::Instant::now() >= deadline => {
                panic!("{} was never written: {error}", path.display())
            }
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(20)),
        }
    };
    AgentSpec::decode(bytes.as_slice()).unwrap()
}

fn branches(repo: &Path) -> Vec<String> {
    git(
        repo,
        &["for-each-ref", "--format=%(refname:short)", "refs/heads"],
    )
    .lines()
    .map(str::to_owned)
    .collect()
}

fn canonical(path: &str) -> PathBuf {
    Path::new(path).canonicalize().unwrap()
}

/// Waits for the agent's process to be running.
async fn running(runtime: &node::ProfileRuntime, agent: &wire::Agent) {
    let id = id_of(agent);
    until("the agent to be running", || async {
        if runtime.live().contains(&id) {
            Ok(())
        } else {
            Err("not yet")
        }
    })
    .await
    .unwrap();
}

/// Waits for the agent's row here to satisfy `done`, and returns it.
async fn row_until(
    runtime: &node::ProfileRuntime,
    agent: &wire::Agent,
    what: &str,
    done: impl Fn(&wire::Agent) -> bool,
) -> wire::Agent {
    until(what, || async {
        let row = runtime
            .agent(id_of(agent))
            .await
            .map_err(|error| error.to_string())?;
        if done(&row) {
            Ok(row)
        } else {
            Err(format!("{:?}", entry(&row)))
        }
    })
    .await
    .unwrap()
}

/// Waits for `path` to be gone.
async fn gone(path: &Path) {
    until("the workspace to be removed", || async {
        if path.exists() {
            Err(format!("{} is still there", path.display()))
        } else {
            Ok(())
        }
    })
    .await
    .unwrap();
}

/// What the tree's hooks have recorded.
#[cfg(not(windows))] // out of scope on Windows: wt
fn ran(tree: &Path) -> String {
    std::fs::read_to_string(tree.join(".wt/ran")).unwrap_or_default()
}

/// Waits for the tree's hooks to have recorded `what` `times` times.
#[cfg(not(windows))] // out of scope on Windows: wt
async fn hook_ran(tree: &Path, what: &str, times: usize) {
    until(&format!("{what} to run {times} times"), || async {
        let ran = ran(tree);
        if ran.lines().filter(|line| *line == what).count() >= times {
            Ok(())
        } else {
            Err(ran)
        }
    })
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_worktree_is_answered_first_marked_as_this_hosts_and_goes_with_its_agent() {
    let install = Install::new();
    let repo = repository(&install);
    let daemon = install.start("boot-1", launch(&install, true)).await;
    let runtime = runtime(&daemon, &install);

    let agent = runtime
        .spawn(in_new_workspace(&repo, "checkout-fix"), None)
        .await
        .unwrap();
    let expected = install
        .data_dir
        .join(node::WORKTREES)
        .join("shop")
        .join("checkout-fix");
    // The answer is the row, already at its final folder.
    let answered = entry(&agent).expect("the row carries its workspace");
    assert_eq!(answered.kind(), WorkspaceKind::Git);
    assert!(answered.made_by_amux);
    assert_eq!(Path::new(&agent.folder), Path::new(&answered.root));
    // The answer already names the repository the workspace was made from,
    // before the agent reads its own git facts: no client guesses it from
    // the folder's name, which is the branch's.
    let checkout = agent
        .git()
        .and_then(|git| git.checkout.as_deref())
        .expect("the row names its checkout");
    assert_eq!(checkout.main.as_deref().map(canonical), Some(repo.clone()));
    running(&runtime, &agent).await;
    let made = row_until(&runtime, &agent, "the worktree to be made", |row| {
        entry(row).is_some_and(|entry| !entry.creating)
    })
    .await;
    assert_eq!(canonical(&made.folder), expected.canonicalize().unwrap());
    assert!(expected.join("feature.txt").is_file());
    assert_eq!(
        git(&expected, &["branch", "--show-current"]),
        "checkout-fix"
    );
    assert_eq!(
        std::fs::read_to_string(repo.join(".git/worktrees/checkout-fix/amux-owner")).unwrap(),
        runtime.host().to_string(),
        "the worktree says which host made it"
    );
    assert_eq!(
        spec(&install, &agent).base_branch.as_deref(),
        Some("feature")
    );

    // A name the repository's branches already have gets the next free
    // suffix, branch and folder alike.
    let clash = runtime
        .spawn(in_new_workspace(&repo, "main"), None)
        .await
        .unwrap();
    assert_eq!(clash.name, "main-2");
    running(&runtime, &clash).await;
    row_until(&runtime, &clash, "the second worktree", |row| {
        entry(row).is_some_and(|entry| !entry.creating)
    })
    .await;
    assert!(branches(&repo).contains(&"main-2".to_owned()));
    println!(
        "{} in {}, {} in {}",
        agent.name, agent.folder, clash.name, clash.folder
    );

    // Its last agent deleted, a clean worktree goes, and its branch with
    // it, since nothing was committed on it.
    kill_all(&runtime).await;
    runtime.delete(id_of(&agent)).await.unwrap();
    gone(&expected).await;
    until("the empty branch to go", || async {
        if branches(&repo).contains(&"checkout-fix".to_owned()) {
            Err("still there")
        } else {
            Ok(())
        }
    })
    .await
    .unwrap();
    assert!(Path::new(&clash.folder).is_dir(), "the other agent's stays");

    drop(runtime);
    daemon.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dirty_worktree_stays_nobodys_without_consent_and_goes_with_it() {
    let install = Install::new();
    let repo = repository(&install);
    let daemon = install.start("boot-1", launch(&install, true)).await;
    let runtime = runtime(&daemon, &install);
    let made = |name: &'static str| {
        let runtime = runtime.clone();
        let repo = repo.clone();
        async move {
            let agent = runtime
                .spawn(in_new_workspace(&repo, name), None)
                .await
                .unwrap();
            running(&runtime, &agent).await;
            row_until(&runtime, &agent, "the worktree made", |row| {
                entry(row).is_some_and(|entry| !entry.creating)
            })
            .await;
            // Work nobody committed.
            std::fs::write(Path::new(&agent.folder).join("draft.txt"), "draft\n").unwrap();
            agent
        }
    };

    // A delete that says nothing of the changes, as every client before
    // the warning sends: the worktree stays, with its branch, and is no
    // longer amux's.
    let kept = made("keep-draft").await;
    runtime.kill_agent(id_of(&kept)).await.unwrap();
    runtime.delete(id_of(&kept)).await.unwrap();
    let marker = repo.join(".git/worktrees/keep-draft/amux-owner");
    until("the worktree to be disowned", || async {
        if marker.exists() {
            Err("still marked")
        } else {
            Ok(())
        }
    })
    .await
    .unwrap();
    assert!(
        Path::new(&kept.folder).join("draft.txt").is_file(),
        "the draft stays"
    );
    assert!(branches(&repo).contains(&"keep-draft".to_owned()));

    // With consent the dirty worktree goes, and its empty branch with it.
    let lost = made("lose-draft").await;
    runtime.kill_agent(id_of(&lost)).await.unwrap();
    runtime.delete_discarding(id_of(&lost), true).await.unwrap();
    gone(Path::new(&lost.folder)).await;
    until("the empty branch to go", || async {
        if branches(&repo).contains(&"lose-draft".to_owned()) {
            Err("still there")
        } else {
            Ok(())
        }
    })
    .await
    .unwrap();

    drop(runtime);
    daemon.shutdown().await.unwrap();
}

// wt and its backend are Unix-only.
#[cfg(not(windows))] // out of scope on Windows: wt
#[tokio::test(flavor = "multi_thread")]
async fn a_new_wt_tree_runs_its_agent_in_its_environment_and_its_hooks_with_its_agents() {
    let install = Install::new();
    let repo = wt_repository(&install);
    let wt_home = place(&install, "wt-home");
    // The agent's process takes a while to start, as on a first launch
    // that macOS checks: the daemon below stops before it has its lock.
    let slow = install.path("slow-amux");
    let program = format!(
        "#!/bin/sh\nsleep 1\nexec '{}' \"$@\"\n",
        amux_binary().display()
    );
    std::fs::write(&slow, program).unwrap();
    os::fs::make_executable(&slow).unwrap();
    let mut slowly = launch(&install, true);
    slowly.install_path = slow;
    let daemon = install.start("boot-1", slowly).await;
    let runtime = runtime(&daemon, &install);

    let agent = runtime
        .spawn(in_new_workspace(&repo, "fix-scroll"), None)
        .await
        .unwrap();
    let tree = wt_home.join("trees").join("shop").join("fix-scroll");
    let answered = entry(&agent).expect("the row carries its workspace");
    assert_eq!(answered.kind(), WorkspaceKind::Wt);
    assert!(answered.made_by_amux);
    assert_eq!(Path::new(&answered.root), tree);
    assert_eq!(Path::new(&agent.folder), tree);
    running(&runtime, &agent).await;
    assert_eq!(
        std::fs::read_to_string(tree.join(".wt/owner")).unwrap(),
        format!("amux:{}", runtime.host())
    );
    // From origin's default branch, since the creating folder was on it.
    assert_eq!(git(&tree, &["branch", "--show-current"]), "fix-scroll");
    assert_eq!(spec(&install, &agent).base_branch.as_deref(), Some("main"));

    // The provider runs in the tree's environment.
    let env = spec(&install, &agent).provider_env;
    assert_eq!(env["SHOP_MODE"], "tree-fix-scroll");
    assert_eq!(env["WT_TREE"], "shop/fix-scroll");
    let bin = tree.join(".wt/bin").to_string_lossy().into_owned();
    assert!(
        env["PATH"].starts_with(&format!("{bin}:")),
        "{}",
        env["PATH"]
    );
    hook_ran(&tree, "created", 1).await;
    hook_ran(&tree, "started", 1).await;
    assert!(!ran(&tree).contains("stopped"));

    // A restart takes its claim again and starts the tree again, the agent
    // still running.
    drop(runtime);
    daemon.shutdown().await.unwrap();
    let daemon = install.start("boot-2", launch(&install, true)).await;
    let runtime = support::runtime(&daemon, &install);
    running(&runtime, &agent).await;
    hook_ran(&tree, "started", 2).await;
    assert!(!ran(&tree).contains("stopped"), "{}", ran(&tree));

    // Its agent stopped, nothing holds the tree and it stops.
    kill_all(&runtime).await;
    hook_ran(&tree, "stopped", 1).await;
    println!("{} in {}: {:?}", agent.name, agent.folder, ran(&tree));

    // Deleted, its clean tree goes.
    runtime.delete(id_of(&agent)).await.unwrap();
    gone(&tree).await;

    drop(runtime);
    daemon.shutdown().await.unwrap();
}

/// The `shop` repository with a checkout hook that holds every worktree
/// git adds until the gate exists, and a daemon on it running the
/// workspaces experiment as its settings, in memory, switch on.
async fn slow_checkouts(install: &Install) -> (PathBuf, PathBuf, node::Daemon) {
    let repo = repository(install);
    let gate = install.path("checkout-gate");
    let hook = repo.join(".git/hooks/post-checkout");
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    // Bounded, and over once the install's folder is gone: a test killed
    // before it opens the gate must not leave the hook polling forever.
    std::fs::write(
        &hook,
        format!(
            "#!/bin/sh\ni=0\nwhile [ ! -e '{gate}' ] && [ -d '{home}' ] && [ $i -lt 1200 ]; do sleep 0.1; i=$((i+1)); done\n",
            gate = gate.display(),
            home = gate.parent().unwrap().display(),
        ),
    )
    .unwrap();
    // Git for Windows runs a hook with its own sh, executable bit or not.
    os::fs::make_executable(&hook).unwrap();
    let mut options = install.options("boot-1", launch(install, true));
    // Started with what its settings switch on, as `amux daemon` is.
    options.settings.initial =
        ::settings::InstallationConfig::from_toml("[experiments]\nenabled = [\"workspaces\"]\n")
            .unwrap();
    let daemon = node::start(options, None).await.unwrap();
    (repo, gate, daemon)
}

/// Switches the daemon's experiments to `names` through its front door.
async fn switch(daemon: &node::Daemon, names: &[&str]) {
    use wire::installation_service_server::InstallationService as _;
    daemon
        .front_door()
        .update_settings(tonic::Request::new(wire::UpdateSettingsRequest {
            experiments: Some(wire::ExperimentList {
                names: names.iter().map(|name| (*name).to_owned()).collect(),
            }),
            ..Default::default()
        }))
        .await
        .unwrap();
}

/// A switch of experiments restarts the daemon only once the workspace it
/// is making is made: cut off by the restart, the agent would end as could
/// not start. git's checkout hook holds the make here until the test opens
/// its gate; the restart is wanted only after, with the row made.
#[tokio::test(flavor = "multi_thread")]
async fn a_restart_for_an_experiment_switch_waits_for_a_workspace_being_made() {
    let install = Install::new();
    let (repo, gate, daemon) = slow_checkouts(&install).await;
    let runtime = runtime(&daemon, &install);

    let agent = runtime
        .spawn(in_new_workspace(&repo, "slow-checkout"), None)
        .await
        .unwrap();
    assert!(entry(&agent).is_some_and(|entry| entry.creating));
    let mut restart = Box::pin(daemon.restart_wanted(|| true));
    switch(&daemon, &["workspaces", "suspension"]).await;

    let held = tokio::time::timeout(
        node::RESTART_DEBOUNCE + std::time::Duration::from_secs(3),
        &mut restart,
    )
    .await;
    assert!(held.is_err(), "wanted while the make runs: {held:?}");
    let row = runtime.agent(id_of(&agent)).await.unwrap();
    assert!(
        entry(&row).is_some_and(|entry| entry.creating),
        "the make is still under way"
    );

    std::fs::write(&gate, b"").unwrap();
    let wanted = tokio::time::timeout(PATIENCE, &mut restart)
        .await
        .expect("a restart is wanted once the make is done");
    assert_eq!(
        wanted,
        node::RestartWanted {
            running: vec!["workspaces/1"],
            wanted: vec!["workspaces/1", "suspension/1"],
            settings: vec!["suspension.after = 30m".to_owned()],
            settled: true,
        }
    );
    let row = runtime.agent(id_of(&agent)).await.unwrap();
    assert!(
        entry(&row).is_some_and(|entry| !entry.creating && entry.problem.is_none()),
        "made before the restart: {:?}",
        entry(&row)
    );
    assert!(Path::new(&row.folder).join("feature.txt").is_file());
    running(&runtime, &agent).await;

    drop(restart);
    kill_all(&runtime).await;
    drop(runtime);
    daemon.shutdown().await.unwrap();
}

/// The restart is one decision made again whenever anything moves: a
/// config that stopped reading holds it, and once the file reads again a
/// workspace begun meanwhile is waited for like any other.
#[tokio::test(flavor = "multi_thread")]
async fn a_restart_held_by_an_unreadable_config_still_waits_for_work_begun_meanwhile() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    let install = Install::new();
    let (repo, gate, daemon) = slow_checkouts(&install).await;
    let runtime = runtime(&daemon, &install);
    let reads = Arc::new(AtomicBool::new(false));
    let mut restart = Box::pin(daemon.restart_wanted({
        let reads = reads.clone();
        move || reads.load(Ordering::SeqCst)
    }));
    switch(&daemon, &["workspaces", "suspension"]).await;
    let quiet = node::RESTART_DEBOUNCE + std::time::Duration::from_secs(2);
    let held = tokio::time::timeout(quiet, &mut restart).await;
    assert!(held.is_err(), "the config does not read: {held:?}");

    let agent = runtime
        .spawn(in_new_workspace(&repo, "begun-meanwhile"), None)
        .await
        .unwrap();
    assert!(entry(&agent).is_some_and(|entry| entry.creating));
    reads.store(true, Ordering::SeqCst);
    let held = tokio::time::timeout(std::time::Duration::from_secs(4), &mut restart).await;
    assert!(held.is_err(), "wanted while the make runs: {held:?}");

    std::fs::write(&gate, b"").unwrap();
    let wanted = tokio::time::timeout(PATIENCE, &mut restart)
        .await
        .expect("a restart once the make is done");
    assert!(wanted.settled);
    let row = runtime.agent(id_of(&agent)).await.unwrap();
    assert!(
        entry(&row).is_some_and(|entry| !entry.creating),
        "{:?}",
        entry(&row)
    );

    drop(restart);
    kill_all(&runtime).await;
    drop(runtime);
    daemon.shutdown().await.unwrap();
}

/// A switch made while the restart waits for work restarts the quiet: once
/// the work is done the restart still waits until the latest switch has
/// stayed put, so switches in a row stay one restart.
#[tokio::test(flavor = "multi_thread")]
async fn a_switch_made_while_work_settles_restarts_the_quiet() {
    let install = Install::new();
    let (repo, gate, daemon) = slow_checkouts(&install).await;
    let runtime = runtime(&daemon, &install);
    let agent = runtime
        .spawn(in_new_workspace(&repo, "slow-checkout"), None)
        .await
        .unwrap();
    let mut restart = Box::pin(daemon.restart_wanted(|| true));
    switch(&daemon, &["workspaces", "suspension"]).await;
    let held = tokio::time::timeout(
        node::RESTART_DEBOUNCE + std::time::Duration::from_secs(2),
        &mut restart,
    )
    .await;
    assert!(held.is_err(), "the make runs: {held:?}");

    // Another switch, then the work ends at once.
    switch(&daemon, &["suspension"]).await;
    let last = std::time::Instant::now();
    std::fs::write(&gate, b"").unwrap();
    let wanted = tokio::time::timeout(PATIENCE, &mut restart)
        .await
        .expect("a restart");
    assert!(
        last.elapsed() >= node::RESTART_DEBOUNCE,
        "wanted {:?} after the last switch",
        last.elapsed()
    );
    assert_eq!(wanted.wanted, ["suspension/1"]);
    running(&runtime, &agent).await;

    drop(restart);
    kill_all(&runtime).await;
    drop(runtime);
    daemon.shutdown().await.unwrap();
}

/// A delete that lands while the tree's stop hook runs, as `amux rm` of an
/// agent whose process just ended does: wt refuses a removal under the
/// hook's exclusive hold, so the delete waits for the stop, and the tree
/// goes rather than staying on disk, nobody's.
#[cfg(not(windows))] // out of scope on Windows: wt
#[tokio::test(flavor = "multi_thread")]
async fn a_wt_tree_deleted_while_its_stop_hook_runs_goes_once_the_stop_ends() {
    /// A stop hook slow enough to delete the tree's agent while it runs,
    /// which says when it begins.
    const SLOW_STOP_CONFIG: &str = r#"
[lifecycle]
start = "echo started >> .wt/ran"
stop = "echo stopping >> .wt/ran; sleep 3; echo stopped >> .wt/ran"
"#;

    let install = Install::new();
    let repo = wt_repository_with(&install, SLOW_STOP_CONFIG);
    let wt_home = place(&install, "wt-home");
    let daemon = install.start("boot-1", launch(&install, true)).await;
    let runtime = runtime(&daemon, &install);

    let agent = runtime
        .spawn(in_new_workspace(&repo, "fix-scroll"), None)
        .await
        .unwrap();
    let tree = wt_home.join("trees").join("shop").join("fix-scroll");
    running(&runtime, &agent).await;
    hook_ran(&tree, "started", 1).await;

    kill_all(&runtime).await;
    hook_ran(&tree, "stopping", 1).await;
    assert!(
        !ran(&tree).contains("stopped"),
        "the stop hook already ended"
    );
    // What a delete's warning asks the host: its branch has no commits of
    // its own, so it goes with the tree.
    let asked = runtime.preview_delete(id_of(&agent)).await.unwrap();
    assert_eq!(asked.own_commits, Some(0));
    runtime.delete(id_of(&agent)).await.unwrap();
    gone(&tree).await;
    // Its branch, with no commits of its own, goes too, just after the tree.
    until("its empty branch to go", || async {
        let branches = branches(&repo);
        if branches.contains(&"fix-scroll".to_owned()) {
            Err(format!("{branches:?}"))
        } else {
            Ok(())
        }
    })
    .await
    .unwrap();

    drop(runtime);
    daemon.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn without_the_experiment_a_new_workspace_is_a_plain_worktree() {
    let install = Install::new();
    let repo = wt_repository(&install);
    let wt_home = place(&install, "wt-home");
    let daemon = install.start("boot-1", launch(&install, false)).await;
    let runtime = runtime(&daemon, &install);

    let agent = runtime
        .spawn(in_new_workspace(&repo, "fix-scroll"), None)
        .await
        .unwrap();
    assert!(entry(&agent).is_none());
    let expected = install
        .data_dir
        .join(node::WORKTREES)
        .join("shop")
        .join("fix-scroll");
    assert_eq!(canonical(&agent.folder), expected.canonicalize().unwrap());
    assert!(
        !wt_home.join("trees").exists(),
        "wt made nothing without the experiment"
    );
    assert!(
        !repo.join(".git/worktrees/fix-scroll/amux-owner").exists(),
        "nor is the worktree marked"
    );
    // The answer already names the repository the workspace was made from,
    // before the agent reads its own git facts: no client guesses it from
    // the folder's name, which is the branch's.
    let checkout = agent
        .git()
        .and_then(|git| git.checkout.as_deref())
        .expect("the row names its checkout");
    assert_eq!(checkout.main.as_deref().map(canonical), Some(repo.clone()));
    running(&runtime, &agent).await;
    assert!(
        !spec(&install, &agent)
            .provider_env
            .contains_key("SHOP_MODE")
    );

    // As before, a delete leaves the worktree.
    kill_all(&runtime).await;
    runtime.delete(id_of(&agent)).await.unwrap();
    assert!(expected.is_dir());

    drop(runtime);
    daemon.shutdown().await.unwrap();
}

/// One host of three, each paired with the others.
struct Host {
    install: Install,
    daemon: node::Daemon,
    runtime: std::sync::Arc<node::ProfileRuntime>,
    edge: std::sync::Arc<node::Edge>,
}

impl Host {
    async fn start(on: bool) -> Self {
        let install = Install::new();
        let mut launch = install.launch("idle", vec![]);
        if on {
            launch.experiments =
                ::settings::experiments::Enabled::of(&[&::settings::experiments::WORKSPACES]);
        }
        launch.wt_home = Some(place(&install, "wt-home"));
        let daemon = install.start("boot-1", launch).await;
        let runtime = runtime(&daemon, &install);
        let edge = runtime.edge().unwrap();
        Self {
            install,
            daemon,
            runtime,
            edge,
        }
    }

    /// The agent's row as this host's inventory has it, once it is there.
    async fn sees(&self, origin: &Host, agent: &wire::Agent) -> wire::Agent {
        let host = origin.runtime.host().as_bytes().to_vec();
        until("the row to replicate", || async {
            let mut inventory = self
                .runtime
                .subscribe_inventory()
                .await
                .map_err(|error| error.to_string())?;
            let mut seen = Vec::new();
            read_inventory_until(&mut inventory, &mut seen, "CaughtUp", |seen| {
                seen.last()
                    .is_some_and(|event| matches!(event.of, Some(inventory_event::Of::CaughtUp(_))))
            })
            .await;
            seen.iter()
                .rev()
                .find_map(|event| match &event.of {
                    Some(inventory_event::Of::Agent(row))
                        if row.agent_id == agent.agent_id && row.host_id == host =>
                    {
                        Some(row.clone())
                    }
                    _ => None,
                })
                .ok_or_else(|| "not yet".to_owned())
        })
        .await
        .unwrap()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_experiments_entry_rides_on_the_row_to_every_host_whatever_it_runs() {
    let a = Host::start(true).await;
    let b = Host::start(false).await;
    let c = Host::start(true).await;
    // An agent on B, which does not run the experiment.
    let b_folder = place(&b.install, "notes");
    let on_b_own = b
        .runtime
        .spawn(create(&b_folder, "reader", None), None)
        .await
        .unwrap();
    assert_eq!(entry(&on_b_own), None);
    let mut links = Vec::new();
    for (one, other) in [(&b, &c), (&a, &b), (&a, &c)] {
        one.edge.trust(&other.edge).await.unwrap();
        other.edge.trust(&one.edge).await.unwrap();
        links.push(one.edge.link_in_process(&other.edge).unwrap());
    }
    for (one, other) in [(&a, &b), (&a, &c), (&b, &c), (&b, &a), (&c, &a), (&c, &b)] {
        assert!(wait_for_route(&one.edge, other.runtime.host(), PATIENCE).await);
    }

    // An agent on A in a folder of its own: its entry is a folder.
    let folder = place(&a.install, "notes");
    let on_a = a
        .runtime
        .spawn(create(&folder, "scribe", None), None)
        .await
        .unwrap();
    let at_origin = row_until(&a.runtime, &on_a, "A's entry", |row| entry(row).is_some()).await;
    let expected = entry(&at_origin).unwrap();
    assert_eq!(expected.kind(), WorkspaceKind::Folder);
    assert_eq!(canonical(&expected.root), folder);

    let on_c = c.sees(&a, &on_a).await;
    assert_eq!(
        entry(&on_c),
        Some(expected.clone()),
        "C runs it and keeps it"
    );
    let on_b = b.sees(&a, &on_a).await;
    assert_eq!(
        entry(&on_b),
        Some(expected.clone()),
        "B does not run it, and keeps and serves A's entry all the same"
    );
    assert_eq!(on_b.name, on_a.name);

    // B writes no entry on its own agents, to anyone.
    assert_eq!(entry(&a.sees(&b, &on_b_own).await), None);
    assert_eq!(entry(&c.sees(&b, &on_b_own).await), None);

    println!("A's entry on C: {expected:?}");

    drop(links);
    let mut installs = Vec::new();
    let mut daemons = Vec::new();
    for host in [a, b, c] {
        kill_all(&host.runtime).await;
        drop((host.runtime, host.edge));
        daemons.push(host.daemon);
        installs.push(host.install);
    }
    let [a, b, c] = <[_; 3]>::try_from(daemons).ok().unwrap();
    let (a, b, c) = tokio::join!(a.shutdown(), b.shutdown(), c.shutdown());
    a.unwrap();
    b.unwrap();
    c.unwrap();
    drop(installs);
}
