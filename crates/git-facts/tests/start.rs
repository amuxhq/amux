//! The commit a new branch starts from, over real repositories.

use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use agent_dir::{Clock, ManualClock};
use git_facts::start::start_commit;
use workspace_core::StartFrom;

fn git(cwd: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(["-c", "user.name=amux", "-c", "commit.gpgsign=false"])
        .args(["-c", "user.email=amux@example.invalid"])
        .args(args)
        .current_dir(cwd)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "git {args:?}: {said}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

/// Another commit on `origin`'s `main`.
fn moves_on(origin: &Path) -> String {
    git(origin, &["commit", "-q", "--allow-empty", "-m", "more"]);
    git(origin, &["rev-parse", "HEAD"])
}

fn starts(clone: &Path, clock: &ManualClock) -> String {
    let clock: Arc<dyn Clock> = Arc::new(clock.clone());
    start_commit(clone, &StartFrom::DefaultBranch, &clock).unwrap()
}

/// Nobody moves the clock while a fetch is waited for here, so each is
/// started from as soon as it ends.
#[test]
fn a_start_has_the_latest_unless_a_fetch_just_ended_or_fails() {
    let dir = tempfile::tempdir().unwrap();
    let origin = dir.path().join("shop");
    let clone = dir.path().join("clone");
    std::fs::create_dir(&origin).unwrap();
    git(&origin, &["init", "-q", "-b", "main"]);
    moves_on(&origin);
    git(dir.path(), &["clone", "-q", "shop", "clone"]);

    let clock = ManualClock::new(1_000_000);
    let first = moves_on(&origin);
    assert_eq!(starts(&clone, &clock), first);

    let second = moves_on(&origin);
    clock.advance(10 * 60 * 1_000 - 1);
    assert_eq!(starts(&clone, &clock), first, "fetched just now");
    clock.advance(1);
    assert_eq!(starts(&clone, &clock), second);

    clock.advance(10 * 60 * 1_000);
    let nowhere = dir.path().join("nowhere").display().to_string();
    git(&clone, &["remote", "set-url", "origin", &nowhere]);
    assert_eq!(starts(&clone, &clock), second);
}
