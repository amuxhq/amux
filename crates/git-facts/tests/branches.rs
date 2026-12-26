//! The branches of real repositories made in temporary folders.

use std::path::Path;
use std::process::Command;

use git_facts::branches;

fn git(cwd: &Path, at: i64, args: &[&str]) {
    let date = format!("@{at} +0000");
    let output = Command::new("git")
        .args(["-c", "user.name=amux", "-c", "commit.gpgsign=false"])
        .args(["-c", "user.email=amux@example.invalid"])
        .args(args)
        .env("GIT_COMMITTER_DATE", &date)
        .env("GIT_AUTHOR_DATE", &date)
        .current_dir(cwd)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "git {args:?}: {said}");
}

fn commit(cwd: &Path, at: i64) {
    let says = at.to_string();
    git(cwd, at, &["commit", "-q", "--allow-empty", "-m", &says]);
}

#[test]
fn branches_say_when_they_were_worked_on_and_what_origin_has_not_got() {
    let dir = tempfile::tempdir().unwrap();
    let origin = dir.path().join("origin");
    let here = dir.path().join("here");
    std::fs::create_dir(&origin).unwrap();
    git(&origin, 1, &["init", "-q", "-b", "main"]);
    commit(&origin, 1_000);
    git(&origin, 1, &["switch", "-q", "-c", "theirs"]);
    commit(&origin, 2_000);
    git(&origin, 1, &["switch", "-q", "main"]);
    git(dir.path(), 1, &["clone", "-q", "origin", "here"]);
    // Two of one's own on a branch, and one more on another over it.
    git(&here, 1, &["switch", "-q", "-c", "mine"]);
    commit(&here, 3_000);
    commit(&here, 4_000);
    git(&here, 1, &["switch", "-q", "-c", "over"]);
    commit(&here, 5_000);
    // What is of another of origin's branches is not unpushed.
    git(&here, 1, &["branch", "-q", "copy", "origin/theirs"]);

    let found = branches(&here).unwrap();
    let said: Vec<_> = found
        .iter()
        .map(|(name, at)| {
            let there = (at.here.is_some(), at.origin.is_some());
            (&**name, at.worked_at, there, at.unpushed, at.checked_out)
        })
        .collect();
    assert_eq!(
        said,
        [
            ("copy", 2_000, (true, false), 0, false),
            ("main", 1_000, (true, true), 0, false),
            ("mine", 4_000, (true, false), 2, false),
            ("over", 5_000, (true, false), 3, true),
            ("theirs", 2_000, (false, true), 0, false),
        ]
    );
    // With no origin there is nothing to have pushed to.
    let alone = branches(&origin).unwrap();
    assert!(alone.values().all(|at| at.unpushed == 0));
    assert!(branches(dir.path()).is_err(), "no repository");
}
