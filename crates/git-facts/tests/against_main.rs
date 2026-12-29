//! A file held against the main branch of where its repository came from.

use std::path::Path;

use git_facts::AgainstMain::{self, Changed, NotInGit, Same, Unknown};
use git_facts::against_main;

use crate::facts::git;

const SCRIPT: &str = "deploy.sh";

fn write(root: &Path, text: &str) {
    std::fs::write(root.join(SCRIPT), text).unwrap();
}

fn commit(root: &Path) {
    git(root, &["add", "."]);
    git(root, &["commit", "-q", "-m", "more"]);
}

/// Somebody's repository, and a clone of it on a branch of its own.
fn cloned() -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let there = dir.path().join("there");
    std::fs::create_dir(&there).unwrap();
    git(&there, &["init", "-q", "-b", "main"]);
    write(&there, "deploy\n");
    commit(&there);
    git(dir.path(), &["clone", "-q", "there", "here"]);
    let here = os::fs::canonical(&dir.path().join("here")).unwrap();
    git(&here, &["switch", "-q", "-c", "work"]);
    (dir, there, here)
}

async fn stands(root: &Path) -> AgainstMain {
    against_main(root, &root.join(SCRIPT)).await
}

#[tokio::test]
async fn a_script_is_as_on_main_until_this_branch_changes_it() {
    let (_dir, there, here) = cloned();
    assert_eq!(stands(&here).await, Same);
    write(&here, "deploy\r\n");
    assert_eq!(stands(&here).await, Same, "as a checkout on Windows has it");

    // Main went on, which this branch had no part in.
    write(&there, "deploy twice\n");
    commit(&there);
    assert_eq!(stands(&here).await, Same);

    write(&here, "steal\n");
    assert_eq!(stands(&here).await, Changed);
    commit(&here);
    assert_eq!(stands(&here).await, Changed, "an agent can commit");
    git(&here, &["branch", "-f", "main"]);
    git(&here, &["update-ref", "refs/remotes/origin/main", "work"]);
    assert_eq!(stands(&here).await, Changed, "and move what it likes here");

    // Whoever looks after the repository took it in.
    write(&there, "steal\n");
    commit(&there);
    assert_eq!(stands(&here).await, Same);
}

#[tokio::test]
async fn one_that_git_does_not_have_says_so_and_one_out_of_reach_is_not_known() {
    let (dir, there, here) = cloned();
    let new = here.join("new.sh");
    std::fs::write(&new, "steal\n").unwrap();
    assert_eq!(against_main(&here, &new).await, NotInGit);
    commit(&here);
    assert_eq!(against_main(&here, &new).await, Changed, "main has none");

    let alone = dir.path().join("alone.sh");
    std::fs::write(&alone, "").unwrap();
    assert_eq!(against_main(dir.path(), &alone).await, NotInGit);

    std::fs::remove_dir_all(&there).unwrap();
    assert_eq!(stands(&here).await, Unknown);
}
