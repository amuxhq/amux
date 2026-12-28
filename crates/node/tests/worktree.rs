//! Starting an agent in a new worktree. The create request only says yes;
//! the agent's host plans the worktree, answers with the row at its final
//! folder, makes the worktree under its own folder by repository then agent
//! name on a branch named after the agent from what the chosen folder has
//! checked out, and removes a clean worktree when its last agent is deleted.
//! A folder that is not a repository fails the create with nothing made; a
//! taken branch name earns the next free suffix.

use std::path::{Path, PathBuf};
use std::process::Command;

use prost::Message as _;
use support::synthetic::{quiet_launch, read_until};
use support::*;
use wire::{AgentSpec, SessionEvent, session_event};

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

/// A repository named `shop` with `feature` checked out, one commit past
/// `main`.
fn repository(install: &Install) -> PathBuf {
    let repo = install.path("shop");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "start"]);
    git(&repo, &["switch", "-q", "-c", "feature"]);
    std::fs::write(repo.join("feature.txt"), "on feature\n").unwrap();
    git(&repo, &["add", "feature.txt"]);
    git(&repo, &["commit", "-q", "-m", "feature"]);
    repo
}

fn in_worktree(cwd: &Path, name: Option<&str>) -> wire::CreateAgentRequest {
    wire::CreateAgentRequest {
        name: name.map(str::to_owned),
        new_worktree: Some(wire::NewWorktree::default()),
        ..create(cwd, "", None)
    }
}

fn branches(repo: &Path) -> Vec<String> {
    let listed = git(
        repo,
        &["for-each-ref", "--format=%(refname:short)", "refs/heads"],
    );
    listed.lines().map(str::to_owned).collect()
}

fn spec(install: &Install, agent: &wire::Agent) -> AgentSpec {
    let bytes = std::fs::read(install.agent_dir(id_of(agent)).join("spec.1")).unwrap();
    AgentSpec::decode(bytes.as_slice()).unwrap()
}

fn same_place(a: &Path, b: &Path) -> bool {
    a.canonicalize().unwrap() == b.canonicalize().unwrap()
}

async fn made(runtime: &node::ProfileRuntime, agent: &wire::Agent) {
    let key = store::AgentKey {
        host: agent.host_id.clone(),
        agent: agent.agent_id.clone(),
    };
    until("the worktree to finish creating", || {
        let key = key.clone();
        async move {
            let creating = runtime
                .read_store(move |store| store.is_creating(&key).unwrap())
                .await
                .unwrap();
            if creating {
                Err("still creating".to_owned())
            } else {
                Ok(())
            }
        }
    })
    .await
    .unwrap();
}

/// The git facts the agent's snapshot reports once it has read them.
async fn reported_git(runtime: &node::ProfileRuntime, agent: &wire::Agent) -> wire::Git {
    let mut subscription = until("a subscription to the new agent", || {
        runtime.subscribe_session(&agent.agent_id, 10)
    })
    .await
    .unwrap();
    // The agent's own read names its branch; what its host read as it
    // made the agent names only the checkout.
    let git = |event: &SessionEvent| match &event.of {
        Some(session_event::Of::Snapshot(snapshot)) => snapshot
            .status()
            .git
            .clone()
            .filter(|git| git.branch.is_some()),
        _ => None,
    };
    let mut seen = Vec::new();
    read_until(
        &mut subscription,
        &mut seen,
        "the agent's git facts",
        |seen| seen.iter().any(|event| git(event).is_some()),
    )
    .await;
    seen.iter().rev().find_map(git).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_starts_in_a_worktree_on_its_own_branch_from_what_was_checked_out() {
    let install = Install::new();
    let repo = repository(&install);
    let daemon = install
        .start("boot-1", install.launch("idle", vec![]))
        .await;
    let runtime = runtime(&daemon, &install);

    let agent = runtime
        .spawn(in_worktree(&repo, Some("checkout-fix")), None)
        .await
        .unwrap();
    made(&runtime, &agent).await;
    let expected = install
        .data_dir
        .join(node::WORKTREES)
        .join("shop")
        .join("checkout-fix");
    assert!(
        same_place(Path::new(&agent.folder), &expected),
        "{}",
        agent.folder
    );
    assert!(expected.join("feature.txt").is_file());
    assert_eq!(
        git(&expected, &["branch", "--show-current"]),
        "checkout-fix"
    );
    assert_eq!(
        git(&repo, &["branch", "--show-current"]),
        "feature",
        "the chosen folder keeps its own checkout"
    );
    let reported = reported_git(&runtime, &agent).await;
    assert_eq!(reported.branch.as_deref(), Some("checkout-fix"));
    assert_eq!(reported.base_branch.as_deref(), Some("feature"));
    // Its process is started once the worktree is there.
    assert_eq!(
        spec(&install, &agent).base_branch.as_deref(),
        Some("feature")
    );
    println!(
        "{} in {} on {:?} from {:?}",
        agent.name, agent.folder, reported.branch, reported.base_branch
    );

    // An agent created without a name gets a word pair, and its branch is
    // that pair.
    let unnamed = runtime.spawn(in_worktree(&repo, None), None).await.unwrap();
    made(&runtime, &unnamed).await;
    assert!(node::word_pairs().any(|pair| pair == unnamed.name));
    assert!(branches(&repo).contains(&unnamed.name));
    assert!(same_place(
        Path::new(&unnamed.folder),
        &install
            .data_dir
            .join(node::WORKTREES)
            .join("shop")
            .join(&unnamed.name)
    ));

    // A rename leaves the branch and the folder alone.
    let renamed = runtime
        .rename(id_of(&agent), "checkout-redesign")
        .await
        .unwrap();
    assert_eq!(renamed.name, "checkout-redesign");
    assert!(branches(&repo).contains(&"checkout-fix".to_owned()));
    assert!(!branches(&repo).contains(&"checkout-redesign".to_owned()));
    assert_eq!(
        runtime.agent(id_of(&agent)).await.unwrap().folder,
        agent.folder
    );

    // Stopping and deleting the clean agent removes its worktree and empty branch.
    kill_all(&runtime).await;
    runtime.delete(id_of(&agent)).await.unwrap();
    until("the clean worktree to go", || async {
        if expected.exists() {
            Err("still on disk".to_owned())
        } else {
            Ok(())
        }
    })
    .await
    .unwrap();
    until("its empty branch to go", || async {
        let all = branches(&repo);
        if all.contains(&"checkout-fix".to_owned()) {
            Err(format!("{all:?}"))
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
async fn a_folder_outside_a_repository_or_a_taken_branch_fails_the_create() {
    let install = Install::new();
    let repo = repository(&install);
    let daemon = install
        .start("boot-1", install.launch("idle", vec![]))
        .await;
    let runtime = runtime(&daemon, &install);
    let worktrees = install.data_dir.join(node::WORKTREES);

    let outside = install.path("notes");
    std::fs::create_dir_all(&outside).unwrap();
    let refused = runtime
        .spawn(in_worktree(&outside, Some("tidy")), None)
        .await
        .unwrap_err();
    assert_eq!(refused.code(), tonic::Code::FailedPrecondition);
    assert!(
        refused.message().contains("is not in a git repository"),
        "{}",
        refused.message()
    );
    println!("not a repository: {}", refused.message());

    assert!(
        runtime
            .read_store(|store| store.agents().unwrap().is_empty())
            .await
            .unwrap(),
        "no agent is made"
    );
    assert!(
        !worktrees.exists() || std::fs::read_dir(worktrees.join("shop")).unwrap().count() == 0,
        "no worktree is made"
    );
    assert_eq!(branches(&repo), vec!["feature", "main"]);

    // A taken branch name earns the next free suffix rather than failing.
    let suffixed = runtime
        .spawn(in_worktree(&repo, Some("main")), None)
        .await
        .unwrap();
    made(&runtime, &suffixed).await;
    assert_eq!(suffixed.name, "main-2");
    assert!(branches(&repo).contains(&"main-2".to_owned()));
    kill_all(&runtime).await;

    drop(runtime);
    daemon.shutdown().await.unwrap();
}

// quarantine:
//   since: 2026-12-18
//   main: d1a24a5046
//   platforms: macos
//   rate: 1/3 under --load (reproduced via flake-verify)
//   repro: just flaky --load --ignored //crates/node:integration worktree::an_agent_created_from_another_host_gets_its_worktree_on_its_own_host 20
//   symptom: spec.1 not yet present when spec(&desk, &agent) reads after made() returns
#[ignore = "quarantine: spec.1 not yet present when spec(&desk, &agent) reads after made() returns"]
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_created_from_another_host_gets_its_worktree_on_its_own_host() {
    let desk = Install::new();
    let repo = repository(&desk);
    let desk_daemon = node::start(desk.serving("boot-1", desk.launch("idle", vec![])), None)
        .await
        .unwrap();
    let desk_runtime = runtime(&desk_daemon, &desk);
    let laptop = Install::new();
    let laptop_daemon = node::start(laptop.serving("boot-1", quiet_launch()), None)
        .await
        .unwrap();
    let laptop_runtime = runtime(&laptop_daemon, &laptop);
    let (desk_edge, laptop_edge) = (desk_runtime.edge().unwrap(), laptop_runtime.edge().unwrap());
    desk_edge.trust(&laptop_edge).await.unwrap();
    laptop_edge.trust(&desk_edge).await.unwrap();
    let link = laptop_edge.link_in_process(&desk_edge).unwrap();
    assert!(wait_for_route(&laptop_edge, desk_runtime.host(), PATIENCE).await);
    // A person on the laptop, addressing the desk: the laptop carries the
    // call there.
    let from_laptop = wire::agent_service_client(
        addressed(&laptop_runtime, &wire::authority(&desk_runtime.host())).await,
    );
    let on_desk = |name: &str| in_worktree(&repo, Some(name));

    let agent = from_laptop
        .clone()
        .create_agent(tonic::Request::new(on_desk("from-laptop")))
        .await
        .unwrap()
        .into_inner()
        .agent
        .unwrap();
    made(&desk_runtime, &agent).await;
    let expected = desk
        .data_dir
        .join(node::WORKTREES)
        .join("shop")
        .join("from-laptop");
    assert!(
        same_place(Path::new(&agent.folder), &expected),
        "{}",
        agent.folder
    );
    assert!(!laptop.data_dir.join(node::WORKTREES).exists());
    assert_eq!(spec(&desk, &agent).base_branch.as_deref(), Some("feature"));
    let reported = reported_git(&desk_runtime, &agent).await;
    assert_eq!(reported.branch.as_deref(), Some("from-laptop"));
    assert_eq!(reported.base_branch.as_deref(), Some("feature"));

    // The desk's refusal reaches the laptop as the desk said it.
    let outside = desk.path("notes");
    std::fs::create_dir_all(&outside).unwrap();
    let refused = from_laptop
        .clone()
        .create_agent(tonic::Request::new(in_worktree(&outside, Some("tidy"))))
        .await
        .unwrap_err();
    assert_eq!(
        refused.code(),
        tonic::Code::FailedPrecondition,
        "{refused:?}"
    );
    assert!(
        refused.message().contains("is not in a git repository"),
        "{refused:?}"
    );
    println!(
        "from the laptop: {} in {}; again: {}",
        agent.name,
        agent.folder,
        refused.message()
    );

    drop(link);
    kill_all(&desk_runtime).await;
    drop((
        from_laptop,
        desk_runtime,
        laptop_runtime,
        desk_edge,
        laptop_edge,
    ));
    desk_daemon.shutdown().await.unwrap();
    laptop_daemon.shutdown().await.unwrap();
}
