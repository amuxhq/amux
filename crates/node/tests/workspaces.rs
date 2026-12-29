//! Starting agents in new worktrees, against real repositories in temporary
//! folders: the row is the answer and the worktree is made after it, carries
//! this host's marker and goes with its last agent.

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

fn launch(install: &Install) -> node::Launch {
    install.launch("idle", vec![])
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

/// A worktree some other program made, with an agent of an earlier daemon in
/// it: the profile opens, the agent goes on there, and the worktree stays
/// when its last agent is deleted.
#[tokio::test(flavor = "multi_thread")]
async fn a_worktree_amux_did_not_make_outlives_the_agents_in_it() {
    let install = Install::new();
    let repo = repository(&install);
    let theirs = install.path("theirs");
    let at = theirs.to_string_lossy().into_owned();
    git(&repo, &["worktree", "add", "-q", "-b", "theirs", &at]);
    let agent = {
        let daemon = install.start("boot-1", launch(&install)).await;
        let runtime = runtime(&daemon, &install);
        let agent = runtime.spawn(create(&theirs, "guest", None), None).await;
        let agent = agent.unwrap();
        running(&runtime, &agent).await;
        kill_all(&runtime).await;
        drop(runtime);
        daemon.shutdown().await.unwrap();
        agent
    };

    let daemon = install.start("boot-2", launch(&install)).await;
    let runtime = support::runtime(&daemon, &install);
    runtime.resume(id_of(&agent), None).await.unwrap();
    running(&runtime, &agent).await;
    kill_all(&runtime).await;
    let asked = runtime.preview_delete(id_of(&agent)).await.unwrap();
    assert!(!asked.removes_workspace, "{asked:?}");
    runtime
        .delete_discarding(id_of(&agent), true)
        .await
        .unwrap();
    drop(runtime);
    daemon.shutdown().await.unwrap();
    assert!(theirs.join("feature.txt").is_file());
    assert!(branches(&repo).contains(&"theirs".to_owned()));
}

/// Every agent there settled for over an hour, a worktree loses its build
/// folder and nothing else, and its agent goes on in it; one with a terminal
/// open, though the daemon that opened it is gone, is left as it is.
#[tokio::test(flavor = "multi_thread")]
async fn a_settled_worktree_loses_its_build_folders_unless_a_terminal_is_open_there() {
    use node::harness::{Calling, Served, served_as};

    let install = Install::new();
    let repo = repository(&install);
    std::fs::write(repo.join(".gitignore"), "target/\n.env\n").unwrap();
    git(&repo, &["add", ".gitignore"]);
    git(&repo, &["commit", "-q", "-m", "ignore"]);
    let launch = || {
        let mut launch = launch(&install);
        launch.install_path = support::amux_binary();
        launch
    };
    let daemon = install.start("boot-1", launch()).await;
    let runtime = runtime(&daemon, &install);
    let mut agents = Vec::new();
    // They are looked at one at a time, in the order of their folders.
    for name in ["a-watched", "b-idle"] {
        let agent = runtime
            .spawn(in_new_worktree(&repo, name), None)
            .await
            .unwrap();
        running(&runtime, &agent).await;
        let tree = PathBuf::from(&agent.folder);
        std::fs::create_dir(tree.join("target")).unwrap();
        for file in ["target/output", ".env", "notes"] {
            std::fs::write(tree.join(file), "contents").unwrap();
        }
        agents.push(agent);
    }
    let [watched, idle] = agents.try_into().unwrap();
    let mut person = wire::terminal_service_client(served_as(
        &runtime,
        Served::Profile,
        Calling::PersonHere(analytics::Client::Terminal),
    ));
    person
        .create_terminal(wire::CreateTerminalRequest {
            folder: watched.folder.clone(),
            agent_id: None,
            size: None,
        })
        .await
        .unwrap();
    for agent in [&watched, &idle] {
        runtime
            .file(id_of(agent), daemon_core::Filing::Closed)
            .await
            .unwrap();
    }
    drop((person, runtime));
    daemon.shutdown().await.unwrap();

    // As if that was two hours ago.
    let mut store = install.store();
    for agent in [&watched, &idle] {
        let key = store::AgentKey::new(
            install.profile.as_bytes().to_vec(),
            id_of(agent).as_bytes().to_vec(),
        );
        let mut row = store.agent(&key).unwrap().unwrap();
        row.filed_at_ms -= 2 * 60 * 60 * 1000;
        store.put_agent(&row).unwrap();
    }
    drop(store);

    let daemon = install.start("boot-1", launch()).await;
    let runtime = support::runtime(&daemon, &install);
    let tree = PathBuf::from(&idle.folder);
    gone(&tree.join("target")).await;
    assert!(Path::new(&watched.folder).join("target/output").exists());
    for file in [".env", "notes", "feature.txt"] {
        assert!(tree.join(file).exists(), "{file} stays");
    }
    let resumed = runtime.resume(id_of(&idle), None).await.unwrap();
    assert_eq!(resumed.folder, idle.folder);
    running(&runtime, &idle).await;

    kill_all(&runtime).await;
    // The terminal ends before its worktree goes.
    runtime
        .delete_discarding(id_of(&watched), true)
        .await
        .unwrap();
    gone(Path::new(&watched.folder)).await;
    drop(runtime);
    daemon.shutdown().await.unwrap();
}
