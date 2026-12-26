//! Starting agents in new workspaces, against real repositories and wt
//! homes in temporary folders: the row is the answer and the workspace is
//! made after it, a git worktree carries this host's marker and a wt tree
//! its owner, a wt tree's environment reaches the provider and its hooks run
//! with its agents, and each workspace goes with its last agent.

use std::path::{Path, PathBuf};
use std::process::Command;

use prost::Message as _;
use support::*;
use wire::AgentSpec;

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

/// What an agent launches with: wt's home in the installation's scratch folder.
fn launch(install: &Install) -> node::Launch {
    let mut launch = install.launch("idle", vec![]);
    launch.wt_home = Some(place(install, "wt-home"));
    launch
}

fn in_new_worktree(cwd: &Path, name: &str) -> wire::CreateAgentRequest {
    wire::CreateAgentRequest {
        new_worktree: Some(wire::NewWorktree::default()),
        ..create(cwd, name, None)
    }
}

async fn is_creating(runtime: &node::ProfileRuntime, agent: &wire::Agent) -> bool {
    let key = store::AgentKey::new(
        runtime.host().as_bytes().to_vec(),
        id_of(agent).as_bytes().to_vec(),
    );
    runtime
        .read_store(move |store| store.is_creating(&key).unwrap())
        .await
        .unwrap()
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

/// Waits for `agent`'s workspace to finish being made.
async fn made(runtime: &node::ProfileRuntime, agent: &wire::Agent) -> wire::Agent {
    until("the workspace to be made", || async {
        if is_creating(runtime, agent).await {
            return Err("still creating".to_owned());
        }
        runtime
            .agent(id_of(agent))
            .await
            .map_err(|error| error.to_string())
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
    let daemon = install.start("boot-1", launch(&install)).await;
    let runtime = runtime(&daemon, &install);

    let agent = runtime
        .spawn(in_new_worktree(&repo, "checkout-fix"), None)
        .await
        .unwrap();
    let expected = os::fs::canonical(&install.data_dir)
        .unwrap()
        .join(node::WORKTREES)
        .join("shop")
        .join("checkout-fix");
    // The answer is the row, already at its final folder.
    assert_eq!(Path::new(&agent.folder), expected);
    // The answer already names the repository the workspace was made from,
    // before the agent reads its own git facts: no client guesses it from
    // the folder's name, which is the branch's.
    let checkout = agent
        .git()
        .and_then(|git| git.checkout.as_deref())
        .expect("the row names its checkout");
    assert_eq!(checkout.main.as_deref().map(canonical), Some(repo.clone()));
    running(&runtime, &agent).await;
    let made_row = made(&runtime, &agent).await;
    assert_eq!(
        canonical(&made_row.folder),
        expected.canonicalize().unwrap()
    );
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
        .spawn(in_new_worktree(&repo, "main"), None)
        .await
        .unwrap();
    assert_eq!(clash.name, "main-2");
    running(&runtime, &clash).await;
    made(&runtime, &clash).await;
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
    let daemon = install.start("boot-1", launch(&install)).await;
    let runtime = runtime(&daemon, &install);
    let make = |name: &'static str| {
        let runtime = runtime.clone();
        let repo = repo.clone();
        async move {
            let agent = runtime
                .spawn(in_new_worktree(&repo, name), None)
                .await
                .unwrap();
            running(&runtime, &agent).await;
            made(&runtime, &agent).await;
            // Work nobody committed.
            std::fs::write(Path::new(&agent.folder).join("draft.txt"), "draft\n").unwrap();
            agent
        }
    };

    // A delete that says nothing of the changes, as every client before
    // the warning sends: the worktree stays, with its branch, and is no
    // longer amux's.
    let kept = make("keep-draft").await;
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
    let lost = make("lose-draft").await;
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
    let mut slowly = launch(&install);
    slowly.install_path = slow;
    let daemon = install.start("boot-1", slowly).await;
    let runtime = runtime(&daemon, &install);

    let agent = runtime
        .spawn(in_new_worktree(&repo, "fix-scroll"), None)
        .await
        .unwrap();
    let tree = wt_home.join("trees").join("shop").join("fix-scroll");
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
    let daemon = install.start("boot-2", launch(&install)).await;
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
    let daemon = install.start("boot-1", launch(&install)).await;
    let runtime = runtime(&daemon, &install);

    let agent = runtime
        .spawn(in_new_worktree(&repo, "fix-scroll"), None)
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

/// Every agent there settled for over an hour, the worktree goes, and a
/// message to one of them brings it back, a daemon later, at the same
/// folder and commit.
#[tokio::test(flavor = "multi_thread")]
async fn a_settled_worktree_goes_and_comes_back_when_its_agent_is_written_to() {
    let install = Install::new();
    let repo = repository(&install);
    let daemon = install.start("boot-1", launch(&install)).await;
    let runtime = runtime(&daemon, &install);
    let agent = runtime
        .spawn(in_new_worktree(&repo, "fix"), None)
        .await
        .unwrap();
    running(&runtime, &agent).await;
    let tree = PathBuf::from(&agent.folder);
    git(&tree, &["commit", "-q", "--allow-empty", "-m", "fix"]);
    let head = git(&tree, &["rev-parse", "HEAD"]);
    runtime
        .file(id_of(&agent), daemon_core::Filing::Closed)
        .await
        .unwrap();
    drop(runtime);
    daemon.shutdown().await.unwrap();

    // As if that was two hours ago, tidying having begun before it.
    let mut store = install.store();
    let key = store::AgentKey::new(
        install.profile.as_bytes().to_vec(),
        id_of(&agent).as_bytes().to_vec(),
    );
    let mut row = store.agent(&key).unwrap().unwrap();
    row.filed_at_ms -= 2 * 60 * 60 * 1000;
    store.put_agent(&row).unwrap();
    let settled_before_ms = row.filed_at_ms - 1;
    store
        .put_worktree_offer(store::WorktreeOffer {
            settled_before_ms,
            answered: false,
        })
        .unwrap();
    drop(store);

    let daemon = install.start("boot-1", launch(&install)).await;
    gone(&tree).await;
    let runtime = support::runtime(&daemon, &install);
    let refused = runtime.changes(id_of(&agent), None).await.unwrap_err();
    assert!(refused.to_string().contains("write to it"), "{refused}");
    drop(runtime);
    daemon.shutdown().await.unwrap();
    assert!(branches(&repo).contains(&"fix".to_owned()));

    // As if the next daemon was killed while it made the worktree again.
    let mut store = install.store();
    let mut tidied = store.tidied_worktrees().unwrap().remove(0);
    assert!(!tidied.interrupted);
    tidied.interrupted = true;
    store.put_tidied_worktree(&tidied).unwrap();
    drop(store);
    let half = tree.to_string_lossy();
    git(
        &repo,
        &["worktree", "add", "-q", "--no-checkout", &half, "fix"],
    );

    let daemon = install.start("boot-1", launch(&install)).await;
    let runtime = support::runtime(&daemon, &install);
    let resumed = runtime.resume(id_of(&agent), None).await.unwrap();
    assert_eq!(resumed.incarnation, 2);
    assert_eq!(resumed.folder, agent.folder);
    running(&runtime, &agent).await;
    assert_eq!(git(&tree, &["branch", "--show-current"]), "fix");
    assert_eq!(git(&tree, &["rev-parse", "HEAD"]), head);
    assert_eq!(git(&tree, &["status", "--porcelain"]), "", "all of it");

    // It is this host's as before: it goes with its last agent.
    kill_all(&runtime).await;
    runtime.delete(id_of(&agent)).await.unwrap();
    gone(&tree).await;
    drop(runtime);
    daemon.shutdown().await.unwrap();
}

/// A worktree settled before this host tidied any is offered with its size
/// to a person, never to an agent, and goes at their word.
#[tokio::test(flavor = "multi_thread")]
async fn a_worktree_settled_before_tidying_began_goes_when_the_person_says_so() {
    use node::harness::{Calling, Served, served_as};

    let install = Install::new();
    let repo = repository(&install);
    let daemon = install.start("boot-1", launch(&install)).await;
    let runtime = runtime(&daemon, &install);
    let agent = runtime
        .spawn(in_new_worktree(&repo, "fix"), None)
        .await
        .unwrap();
    running(&runtime, &agent).await;
    let tree = PathBuf::from(&agent.folder);
    runtime
        .file(id_of(&agent), daemon_core::Filing::Closed)
        .await
        .unwrap();
    drop(runtime);
    daemon.shutdown().await.unwrap();
    // As if settled two hours ago, by a build that tidied nothing.
    let mut store = install.store();
    let key = store::AgentKey::new(
        install.profile.as_bytes().to_vec(),
        id_of(&agent).as_bytes().to_vec(),
    );
    let mut row = store.agent(&key).unwrap().unwrap();
    row.filed_at_ms -= 2 * 60 * 60 * 1000;
    store.put_agent(&row).unwrap();
    drop(store);

    let daemon = install.start("boot-1", launch(&install)).await;
    let runtime = support::runtime(&daemon, &install);
    let ours = Calling::Agent {
        host: runtime.host(),
        agent: id_of(&agent),
        name: "fix".into(),
        incarnation: 1,
        provider: "claude".into(),
        permission: Some("auto".into()),
    };
    let mut asks =
        wire::host_service_client(served_as(&runtime, Served::Tools(id_of(&agent)), ours));
    let answer = wire::AnswerSettledWorktreesRequest { clear: true };
    for refused in [
        asks.get_settled_worktrees(wire::GetSettledWorktreesRequest {})
            .await
            .unwrap_err(),
        asks.answer_settled_worktrees(answer).await.unwrap_err(),
    ] {
        assert_eq!(refused.code(), tonic::Code::PermissionDenied);
    }

    let mut person = wire::host_service_client(served_as(
        &runtime,
        Served::Profile,
        Calling::PersonHere(analytics::Client::Terminal),
    ));
    let offered = person
        .get_settled_worktrees(wire::GetSettledWorktreesRequest {})
        .await
        .unwrap()
        .into_inner()
        .worktrees;
    let [one] = offered.as_slice() else {
        panic!("the one worktree: {offered:?}");
    };
    assert_eq!(
        (canonical(&one.folder), &one.branch[..]),
        (canonical(&agent.folder), "fix")
    );
    assert!(one.bytes >= "on feature\n".len() as u64, "{one:?}");
    person.answer_settled_worktrees(answer).await.unwrap();
    gone(&tree).await;
    let after = person
        .get_settled_worktrees(wire::GetSettledWorktreesRequest {})
        .await
        .unwrap();
    assert!(after.into_inner().worktrees.is_empty());
    drop(runtime);
    daemon.shutdown().await.unwrap();
}
