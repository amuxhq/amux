//! `amux new --worktree`: an agent started from the shell in a new worktree
//! of its folder's repository.

use std::path::{Path, PathBuf};

use support::desk::{Desk, LONG_GRACE_SECS};

use crate::support;

fn git(cwd: &Path, args: &[&str]) -> String {
    let output = std::process::Command::new("git")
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

/// A desk whose work folder is a repository on `main`.
async fn desk() -> Desk {
    let desk = Desk::new(
        false,
        LONG_GRACE_SECS,
        node::version(),
        "http://127.0.0.1:9/",
        Vec::new(),
    );
    git(&desk.work, &["init", "-q", "-b", "main"]);
    std::fs::write(desk.work.join("README"), "shop\n").unwrap();
    std::fs::write(desk.work.join(".gitignore"), ".env\n").unwrap();
    std::fs::write(desk.work.join(".env"), "KEY=1\n").unwrap();
    git(&desk.work, &["add", "README", ".gitignore"]);
    git(&desk.work, &["commit", "-q", "-m", "start"]);
    let started = tokio::time::timeout(
        support::PATIENCE,
        desk.command(&["server", "start"]).output(),
    )
    .await
    .expect("amux server start finishes")
    .unwrap();
    assert!(
        started.status.success(),
        "amux server start: {}",
        String::from_utf8_lossy(&started.stderr)
    );
    desk
}

#[tokio::test(flavor = "multi_thread")]
async fn amux_new_with_worktree_starts_its_agent_in_a_new_worktree() {
    let desk = desk().await;
    let work = os::fs::canonical(&desk.work).unwrap();
    let work_text = work.to_string_lossy().into_owned();
    let created = desk
        .run(&[
            "new",
            "claude",
            "--worktree",
            "--name",
            "fix-scroll",
            "--cwd",
            &work_text,
        ])
        .await;
    // It answers once the worktree is made, and names it.
    let (at, rest) = created
        .strip_prefix("✓ fix-scroll works in ")
        .and_then(|rest| rest.split_once(", on a new branch from main\n"))
        .unwrap_or_else(|| panic!("no worktree named in: {created}"));
    let at = match at.strip_prefix("~/") {
        Some(below) => os::paths::home_dir().unwrap().join(below),
        None => PathBuf::from(at),
    };
    assert_ne!(at, work, "the agent works in its checkout");
    assert_eq!(rest, "  Copied .env from your checkout\n");
    assert_eq!(std::fs::read_to_string(at.join(".env")).unwrap(), "KEY=1\n");
    assert_eq!(git(&at, &["branch", "--show-current"]), "fix-scroll");
    assert_eq!(
        git(&work, &["branch", "--show-current"]),
        "main",
        "the checkout is untouched"
    );
    let listing = desk.run(&["ls"]).await;
    assert!(listing.contains("fix-scroll"), "{listing}");
}
