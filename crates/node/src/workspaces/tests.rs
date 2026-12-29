//! Worktrees made and removed against real repositories in temporary folders.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use agent_dir::{ManualClock, SystemClock};
use daemon_core::workspaces::{Key, Kind, PlanRefusal, Removal, StartFrom};
use uuid::Uuid;

use super::{Workspaces, needs, start};

const HOST: Uuid = Uuid::from_u128(0x1111_2222_3333_4444_5555_6666_7777_8888);
const OTHER: Uuid = Uuid::from_u128(0x9999_aaaa_bbbb_cccc_dddd_eeee_ffff_0000);

fn run_git(cwd: &Path, args: &[&str]) -> String {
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

/// A folder of its own for one test, canonical, holding a repository named
/// `shop` on `main` with one commit.
struct Place {
    _dir: tempfile::TempDir,
    root: PathBuf,
}

impl Place {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = crate::plain_paths::canonical(dir.path()).unwrap();
        let repo = root.join("shop");
        std::fs::create_dir_all(&repo).unwrap();
        run_git(&repo, &["init", "-q", "-b", "main"]);
        std::fs::write(repo.join("README"), "shop\n").unwrap();
        run_git(&repo, &["add", "README"]);
        run_git(&repo, &["commit", "-q", "-m", "start"]);
        Self { _dir: dir, root }
    }

    fn repo(&self) -> PathBuf {
        self.root.join("shop")
    }

    fn worktrees(&self) -> PathBuf {
        self.root.join("worktrees")
    }

    fn backends(&self, host: Uuid) -> Workspaces {
        Workspaces::new(host, self.worktrees(), Arc::new(SystemClock))
    }
}

fn key(kind: Kind, path: &Path) -> Key {
    Key {
        kind,
        id: path.to_string_lossy().into_owned(),
    }
}

#[test]
fn a_folder_is_in_its_repositorys_working_tree_or_a_folder_of_its_own() {
    let place = Place::new();
    let backends = place.backends(HOST);
    let inside = place.repo().join("src");
    std::fs::create_dir_all(&inside).unwrap();
    let outside = place.root.join("notes");
    std::fs::create_dir_all(&outside).unwrap();

    let resolved = backends.resolve(&inside.to_string_lossy());
    assert_eq!(resolved.workspace, key(Kind::Folder, &place.repo()));
    assert!(!resolved.made_here);
    assert_eq!(
        backends.resolve(&outside.to_string_lossy()).workspace,
        key(Kind::Folder, &outside)
    );
    // Gone from the disk: the path as written.
    let gone = "/no/such/folder/anywhere";
    assert_eq!(
        backends.resolve(gone).workspace,
        Key {
            kind: Kind::Folder,
            id: gone.to_owned()
        }
    );
    assert!(backends.owned().is_empty());
}

#[test]
fn a_worktree_is_planned_made_and_known_as_this_hosts_by_its_marker() {
    let place = Place::new();
    let backends = place.backends(HOST);
    run_git(&place.repo(), &["switch", "-q", "-c", "feature"]);

    let planned = backends
        .plan(&place.repo(), "fix-scroll", &StartFrom::Checkout)
        .unwrap();
    let path = place.worktrees().join("shop").join("fix-scroll");
    assert_eq!(planned.workspace, key(Kind::Git, &path));
    assert_eq!(planned.plan.branch, "fix-scroll");
    assert_eq!(planned.base_branch.as_deref(), Some("feature"));
    assert!(!path.exists(), "planning makes nothing");

    backends.make(&planned.workspace, &planned.plan).unwrap();
    assert_eq!(run_git(&path, &["branch", "--show-current"]), "fix-scroll");
    assert_eq!(
        run_git(&path, &["rev-parse", "HEAD"]),
        run_git(&place.repo(), &["rev-parse", "feature"]),
        "made from what the creating folder had checked out"
    );
    let git_dir = PathBuf::from(run_git(&path, &["rev-parse", "--absolute-git-dir"]));
    assert_eq!(
        std::fs::read_to_string(git_dir.join("amux-owner")).unwrap(),
        HOST.to_string()
    );
    assert!(
        run_git(&path, &["status", "--porcelain"]).is_empty(),
        "the marker is not in the working tree"
    );

    let deep = path.join("src");
    std::fs::create_dir_all(&deep).unwrap();
    let resolved = backends.resolve(&deep.to_string_lossy());
    assert_eq!(resolved.workspace, planned.workspace);
    assert!(resolved.made_here);
    assert_eq!(backends.owned(), vec![planned.workspace.clone()]);

    // Another profile of the installation sees a worktree of the
    // repository, not one it made.
    let other = place.backends(OTHER);
    let theirs = other.resolve(&deep.to_string_lossy());
    assert_eq!(theirs.workspace, key(Kind::Folder, &path));
    assert!(other.owned().is_empty());
    assert_eq!(other.delete(&planned.workspace, false), Removal::Kept);
    assert!(path.exists());
}

#[test]
fn only_the_workspaces_amux_made_count_as_its_own() {
    let place = Place::new();
    let backends = place.backends(HOST);
    let planned = backends
        .plan(&place.repo(), "marked", &StartFrom::Checkout)
        .unwrap();
    backends.make(&planned.workspace, &planned.plan).unwrap();
    // An unmarked worktree under the installation's worktrees folder still
    // counts as amux's: nothing else puts a checkout there.
    let unmarked = place.worktrees().join("shop").join("unmarked");
    std::fs::create_dir_all(unmarked.parent().unwrap()).unwrap();
    run_git(
        &place.repo(),
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "unmarked",
            &unmarked.to_string_lossy(),
        ],
    );
    // A worktree the person made themselves, beside the repository.
    let own = place.root.join("shop-own");
    run_git(
        &place.repo(),
        &["worktree", "add", "-q", "-b", "own", &own.to_string_lossy()],
    );

    let canonical = |path: &Path| crate::plain_paths::canonical(path).unwrap();
    assert!(backends.made_by_amux(&canonical(&place.worktrees().join("shop").join("marked"))));
    assert!(backends.made_by_amux(&canonical(&unmarked)));
    assert!(!backends.made_by_amux(&place.repo()));
    assert!(!backends.made_by_amux(&canonical(&own)));
    let resolved = backends.resolve(&own.to_string_lossy());
    assert_eq!(resolved.workspace, key(Kind::Folder, &canonical(&own)));
    assert!(!resolved.made_here);
}

/// Where a branch starts is `origin`'s word as the worktree is made, not
/// what was last fetched or what the creating folder has checked out.
#[test]
fn a_worktree_starts_from_the_default_branch_a_branch_or_a_pull_request() {
    let place = Place::new();
    let backends = place.backends(HOST);
    let repo = place.repo();
    let origin = place.root.join("origin");
    run_git(&repo, &["clone", "-q", ".", &origin.to_string_lossy()]);
    run_git(
        &repo,
        &["remote", "add", "origin", &origin.to_string_lossy()],
    );
    run_git(&repo, &["fetch", "-q"]);
    let commit = |at: &Path, what: &str| {
        run_git(at, &["commit", "-q", "--allow-empty", "-m", what]);
        run_git(at, &["rev-parse", "HEAD"])
    };
    let newer = commit(&origin, "on main since");
    run_git(&origin, &["switch", "-q", "-c", "theirs"]);
    let theirs = commit(&origin, "someone's branch");
    let proposed = commit(&origin, "proposed");
    run_git(&origin, &["update-ref", "refs/pull/12/head", &proposed]);
    run_git(&origin, &["reset", "-q", "--hard", "HEAD~1"]);
    run_git(&repo, &["switch", "-q", "-c", "unpushed"]);
    let unpushed = commit(&repo, "not pushed");

    let started = |name: &str, from: StartFrom| {
        let planned = backends.plan(&repo, name, &from).unwrap();
        backends.make(&planned.workspace, &planned.plan).unwrap();
        let path = PathBuf::from(&planned.workspace.id);
        assert_eq!(run_git(&path, &["branch", "--show-current"]), name);
        (
            run_git(&path, &["rev-parse", "HEAD"]),
            planned.base_branch,
            planned.workspace,
        )
    };
    let (at, base, _) = started("a", StartFrom::DefaultBranch);
    assert_eq!((at, base), (newer, None));
    let (at, base, _) = started("b", StartFrom::Branch("theirs".into()));
    assert_eq!((at, base), (theirs, Some("theirs".to_owned())));
    let (at, base, _) = started("c", StartFrom::Branch("unpushed".into()));
    assert_eq!((at, base), (unpushed, Some("unpushed".to_owned())));
    let (at, base, workspace) = started("d", StartFrom::PullRequest(12));
    assert_eq!((at, base), (proposed, None));
    // The pull request's commits are not the branch's own.
    assert_eq!(backends.delete(&workspace, false), Removal::Removed);
    assert!(run_git(&repo, &["branch", "--list", "d"]).is_empty());

    for (name, missing) in [
        ("e", StartFrom::Branch("nowhere".into())),
        ("f", StartFrom::PullRequest(99)),
    ] {
        let planned = backends.plan(&repo, name, &missing).unwrap();
        assert!(backends.make(&planned.workspace, &planned.plan).is_err());
        assert!(!Path::new(&planned.workspace.id).exists());
        assert!(run_git(&repo, &["branch", "--list", name]).is_empty());
    }
}

#[test]
fn a_worktree_plan_is_refused_before_anything_is_made() {
    let place = Place::new();
    let backends = place.backends(HOST);
    let outside = place.root.join("loose");
    std::fs::create_dir_all(&outside).unwrap();
    assert!(matches!(
        backends.plan(&outside, "tidy", &StartFrom::Checkout),
        Err(PlanRefusal::Refused(error)) if error.message.contains("not in a git repository")
    ));
    assert!(matches!(
        backends.plan(&place.repo(), "main", &StartFrom::Checkout),
        Err(PlanRefusal::Taken(why)) if why.contains("a branch named main")
    ));
    let taken = place.worktrees().join("shop").join("there");
    std::fs::create_dir_all(&taken).unwrap();
    assert!(matches!(
        backends.plan(&place.repo(), "there", &StartFrom::Checkout),
        Err(PlanRefusal::Taken(why)) if why.contains("already exists")
    ));
    run_git(&place.repo(), &["switch", "-q", "--detach"]);
    assert!(matches!(
        backends.plan(&place.repo(), "loose-end", &StartFrom::Checkout),
        Err(PlanRefusal::Refused(error)) if error.message.contains("no branch checked out")
    ));
}

#[test]
fn a_clean_worktree_goes_with_its_empty_branch_and_a_dirty_one_stays_nobodys() {
    let place = Place::new();
    let backends = place.backends(HOST);
    let make = |name: &str| {
        let planned = backends
            .plan(&place.repo(), name, &StartFrom::Checkout)
            .unwrap();
        backends.make(&planned.workspace, &planned.plan).unwrap();
        planned.workspace
    };
    let branches = || run_git(&place.repo(), &["branch", "--format=%(refname:short)"]);

    // What a delete's warning says of the branch and what the removal does
    // with it read one count: the branch goes exactly when it is zero.
    let own_commits = |name: &str| git_facts::branch_own_commits(&place.repo(), name).unwrap();

    // Clean, nothing committed: the worktree and its branch go.
    let empty = make("empty");
    std::fs::create_dir_all(Path::new(&empty.id).join("target")).unwrap();
    std::fs::write(Path::new(&empty.id).join(".gitignore"), "target\n").unwrap();
    run_git(Path::new(&empty.id), &["add", ".gitignore"]);
    run_git(Path::new(&empty.id), &["stash", "-q"]);
    assert_eq!(own_commits("empty"), Some(0));
    assert!(git_facts::branch_goes(own_commits("empty")));
    assert_eq!(backends.delete(&empty, false), Removal::Removed);
    assert!(!Path::new(&empty.id).exists());
    assert!(!branches().contains("empty"), "{}", branches());
    assert_eq!(own_commits("empty"), None, "no branch left to count");

    // Clean with commits of its own: the branch keeps them.
    let worked = make("worked");
    std::fs::write(Path::new(&worked.id).join("work.txt"), "work\n").unwrap();
    run_git(Path::new(&worked.id), &["add", "work.txt"]);
    run_git(Path::new(&worked.id), &["commit", "-q", "-m", "work"]);
    assert_eq!(own_commits("worked"), Some(1));
    assert!(!git_facts::branch_goes(own_commits("worked")));
    assert_eq!(backends.delete(&worked, false), Removal::Removed);
    assert!(!Path::new(&worked.id).exists());
    assert!(branches().contains("worked"));
    assert_eq!(
        own_commits("worked"),
        Some(1),
        "its commits are still its own"
    );

    // Uncommitted work: kept, and no longer this host's.
    let dirty = make("dirty");
    std::fs::write(Path::new(&dirty.id).join("draft.txt"), "draft\n").unwrap();
    assert_eq!(backends.delete(&dirty, false), Removal::Kept);
    assert!(Path::new(&dirty.id).join("draft.txt").exists());
    assert!(!backends.resolve(&dirty.id).made_here);
    assert!(backends.owned().is_empty());
    // A workspace gone from the disk has nothing left to remove.
    assert_eq!(backends.delete(&empty, false), Removal::Removed);
}

#[test]
fn untracked_files_count_as_changes_whatever_the_repository_shows() {
    let place = Place::new();
    let backends = place.backends(HOST);
    // Large repositories often hide untracked files from `git status`; the
    // forced removal would still delete them.
    run_git(
        &place.repo(),
        &["config", "status.showUntrackedFiles", "no"],
    );
    let planned = backends
        .plan(&place.repo(), "draft", &StartFrom::Checkout)
        .unwrap();
    backends.make(&planned.workspace, &planned.plan).unwrap();
    let draft = Path::new(&planned.workspace.id).join("draft.txt");
    std::fs::write(&draft, "draft\n").unwrap();
    assert_eq!(backends.delete(&planned.workspace, false), Removal::Kept);
    assert!(
        draft.exists(),
        "an untracked file was deleted without consent"
    );
}

/// Writes `path` under `tree`, with the folders above it.
fn write(tree: &Path, path: &str) {
    let path = tree.join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, "contents\n").unwrap();
}

/// A worktree this host made in `place`, of a repository that ignores
/// `ignored`.
fn worktree_ignoring(place: &Place, ignored: &str) -> Key {
    std::fs::write(place.repo().join(".gitignore"), ignored).unwrap();
    run_git(&place.repo(), &["add", ".gitignore"]);
    run_git(&place.repo(), &["commit", "-q", "-m", "ignore"]);
    let backends = place.backends(HOST);
    let planned = backends
        .plan(&place.repo(), "built", &StartFrom::Checkout)
        .unwrap();
    backends.make(&planned.workspace, &planned.plan).unwrap();
    planned.workspace
}

#[test]
fn clearing_takes_the_build_folders_git_ignores_and_nothing_else() {
    let place = Place::new();
    let worktree = worktree_ignoring(
        &place,
        "target/\nnode_modules\n/notes/\n/web/build/\n/all/\nbundle/\nout/\n.env\n*.log\n",
    );
    let tree = PathBuf::from(&worktree.id);
    // Tracked, though a rule ignores the folder it is in.
    write(&tree, "tool/target/kept");
    write(&tree, "web/index");
    write(&tree, "vendor/.keep");
    run_git(&tree, &["add", "-f", "tool", "web", "vendor"]);
    run_git(&tree, &["commit", "-q", "-m", "tool"]);
    write(&tree, "tool/target/beside.log");
    let kept = [
        "README",
        "tool/target/kept",
        "tool/target/beside.log",
        // Nobody ignores this one.
        "build/untracked",
        "notes/build/plan",
        "all/target/result",
        "out/result",
        "bundle/result",
        ".env",
        "run.log",
        "linked/result",
    ];
    for path in &kept[3..] {
        write(&tree, path);
    }
    std::fs::write(tree.join("README"), "changed\n").unwrap();
    let link = tree.join("node_modules");
    let linked = os::testing::faults::symlink(&tree.join("linked"), &link).unwrap();
    let heavy = ["target", "web/build", "web/node_modules", "vendor/bundle"];
    for folder in heavy {
        write(&tree, &format!("{folder}/deep/output"));
    }

    let before = run_git(&tree, &["status", "--porcelain"]);
    let backends = place.backends(HOST);
    backends.clear(&worktree).unwrap();
    for folder in heavy {
        assert!(!tree.join(folder).exists(), "{folder} is cleared");
    }
    backends.delete_cleared(&worktree);
    for path in kept {
        assert!(tree.join(path).is_file(), "{path} stays");
    }
    if matches!(linked, os::testing::faults::Linked::Made) {
        assert!(link.is_symlink());
    }
    assert_eq!(run_git(&tree, &["status", "--porcelain"]), before);
    assert!(!cleared_folder(&tree).exists(), "all of it is deleted");

    // Another host's worktree is not this one's to clear.
    write(&tree, "target/output");
    assert!(place.backends(OTHER).clear(&worktree).is_err());
    assert!(tree.join("target/output").exists());
}

fn cleared_folder(tree: &Path) -> PathBuf {
    git_facts::private_dir(tree).unwrap().join("amux-cleared")
}

#[test]
fn a_daemon_that_ends_while_it_deletes_leaves_no_half_folder_and_the_next_finishes() {
    let place = Place::new();
    let worktree = worktree_ignoring(&place, "target/\n");
    let tree = PathBuf::from(&worktree.id);
    write(&tree, "target/debug/output");
    // It ends before it has deleted what it moved.
    place.backends(HOST).clear(&worktree).unwrap();
    assert!(!tree.join("target").exists());
    let left: Vec<_> = std::fs::read_dir(cleared_folder(&tree)).unwrap().collect();
    assert_eq!(left.len(), 1);

    let next = place.backends(HOST);
    next.clear(&worktree).unwrap();
    next.delete_cleared(&worktree);
    assert!(!cleared_folder(&tree).exists());
    // Leftovers do not keep the worktree from being deleted either.
    write(&tree, "target/output");
    next.clear(&worktree).unwrap();
    assert_eq!(next.delete(&worktree, false), Removal::Removed);
    assert!(!tree.exists());
}

#[cfg(unix)] // Unix only by nature: Buck2 keeps a daemon's files by its tree's path from `/`
#[test]
fn buck2s_folder_stays_while_its_daemon_runs_and_the_others_go() {
    let place = Place::new();
    let worktree = worktree_ignoring(&place, "/buck-out/\ntarget/\n");
    let tree = PathBuf::from(&worktree.id);
    write(&tree, "buck-out/v2/output");
    write(&tree, "target/output");
    let home = place.root.join("home");
    let daemon = home
        .join(".buck/buckd")
        .join(tree.strip_prefix("/").unwrap())
        .join("v2");
    std::fs::create_dir_all(&daemon).unwrap();
    let running = std::process::id().to_string();
    std::fs::write(daemon.join("buckd.pid"), running).unwrap();

    assert!(super::clear::set_aside(&tree, &home).is_err(), "look again");
    assert!(tree.join("buck-out/v2/output").exists());
    assert!(!tree.join("target").exists());

    // It has ended, its file left behind.
    let mut ended = Command::new("true").spawn().unwrap();
    ended.wait().unwrap();
    std::fs::write(daemon.join("buckd.pid"), ended.id().to_string()).unwrap();
    super::clear::set_aside(&tree, &home).unwrap();
    assert!(!tree.join("buck-out").exists());
}

#[test]
fn a_worktree_that_cannot_be_marked_is_undone_with_its_branch() {
    let place = Place::new();
    let backends = place.backends(HOST);
    // A post-checkout hook, which `git worktree add` runs, puts a folder
    // where the marker goes, so writing it fails after the worktree and its
    // branch were made.
    let hooks = place.root.join("hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    let hook = hooks.join("post-checkout");
    std::fs::write(
        &hook,
        "#!/bin/sh\nmkdir \"$(git rev-parse --absolute-git-dir)/amux-owner\"\n",
    )
    .unwrap();
    // Git for Windows runs a hook with its own sh, executable bit or not.
    os::fs::make_executable(&hook).unwrap();
    run_git(
        &place.repo(),
        &["config", "core.hooksPath", &hooks.to_string_lossy()],
    );

    let planned = backends
        .plan(&place.repo(), "unmarked", &StartFrom::Checkout)
        .unwrap();
    let made = backends.make(&planned.workspace, &planned.plan);
    assert!(
        made.is_err(),
        "a worktree with no marker was made: {made:?}"
    );
    assert!(
        !Path::new(&planned.workspace.id).exists(),
        "the worktree was left behind"
    );
    let branches = run_git(&place.repo(), &["branch", "--format=%(refname:short)"]);
    assert!(
        !branches.contains("unmarked"),
        "the branch was left behind: {branches}"
    );
    let worktrees = run_git(&place.repo(), &["worktree", "list", "--porcelain"]);
    assert!(!worktrees.contains("unmarked"), "{worktrees}");
}

/// A process holding a worktree's git metadata for a moment, as a git
/// still reading there does, fails git's removal with the checkout and the
/// metadata both left: the removal is tried again while it can still
/// succeed, and the worktree goes once the hold ends. Unix has no hold of
/// this kind: opens never exclude each other there.
#[test]
fn a_worktree_whose_metadata_is_held_for_a_moment_still_goes() {
    let place = Place::new();
    let backends = place.backends(HOST);
    let planned = backends
        .plan(&place.repo(), "held", &StartFrom::Checkout)
        .unwrap();
    backends.make(&planned.workspace, &planned.plan).unwrap();
    let checkout = PathBuf::from(&planned.workspace.id);
    let metadata = PathBuf::from(run_git(&checkout, &["rev-parse", "--absolute-git-dir"]));
    // What `git worktree remove` reads to find the worktree, and nothing
    // before it does.
    let held = match provider_fakes::faults::hold_exclusively(&metadata.join("gitdir")) {
        Ok(held) => held,
        Err(error) if error.kind() == std::io::ErrorKind::Unsupported => {
            println!("skipped: {error}");
            return;
        }
        Err(error) => panic!("holding the metadata: {error}"),
    };
    let release = std::thread::spawn(move || {
        // Longer than the git commands before the removal take, shorter
        // than the removal's patience.
        std::thread::sleep(std::time::Duration::from_millis(1_200));
        drop(held);
    });
    assert_eq!(backends.delete(&planned.workspace, false), Removal::Removed);
    release.join().unwrap();
    assert!(!checkout.exists(), "the checkout was left");
    assert!(!metadata.exists(), "git's metadata was left");
}

/// A change saved while the removal waits out a hold on the worktree's git
/// metadata is a change like one there before: without consent to lose
/// it, the worktree is kept with the change and disowned, as it would have
/// been had the change come first, though the hold then ends and git could
/// remove it. Unix has no hold of this kind.
#[test]
fn a_change_saved_while_the_removal_waits_is_kept() {
    let place = Place::new();
    let backends = place.backends(HOST);
    let planned = backends
        .plan(&place.repo(), "saved", &StartFrom::Checkout)
        .unwrap();
    backends.make(&planned.workspace, &planned.plan).unwrap();
    let checkout = PathBuf::from(&planned.workspace.id);
    let metadata = PathBuf::from(run_git(&checkout, &["rev-parse", "--absolute-git-dir"]));
    let held = match provider_fakes::faults::hold_exclusively(&metadata.join("gitdir")) {
        Ok(held) => held,
        Err(error) if error.kind() == std::io::ErrorKind::Unsupported => {
            println!("skipped: {error}");
            return;
        }
        Err(error) => panic!("holding the metadata: {error}"),
    };
    let saved = checkout.join("saved-meanwhile.txt");
    let person = {
        let saved = saved.clone();
        std::thread::spawn(move || {
            // After the git commands before the removal, and its first
            // try; the hold ends well within the removal's patience.
            std::thread::sleep(std::time::Duration::from_millis(700));
            std::fs::write(&saved, "mine\n").unwrap();
            std::thread::sleep(std::time::Duration::from_millis(700));
            drop(held);
        })
    };
    assert_eq!(backends.delete(&planned.workspace, false), Removal::Kept);
    person.join().unwrap();
    assert_eq!(std::fs::read_to_string(&saved).unwrap(), "mine\n");
    assert!(metadata.exists(), "git's metadata went");
    assert!(
        !backends.resolve(&planned.workspace.id).made_here,
        "a kept worktree is disowned"
    );
}

/// Makes the worktree `name` of the place's repository, and says where it is
/// and what it got.
fn made(place: &Place, name: &str) -> (PathBuf, wire::MadeWorktree) {
    let backends = place.backends(HOST);
    let from = StartFrom::Checkout;
    let planned = backends.plan(&place.repo(), name, &from).unwrap();
    let made = backends.make(&planned.workspace, &planned.plan).unwrap();
    (PathBuf::from(planned.workspace.id), made)
}

fn put(tree: &Path, path: &str, text: &str) {
    let at = tree.join(path);
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::fs::write(at, text).unwrap();
}

fn read(tree: &Path, path: &str) -> Option<String> {
    std::fs::read_to_string(tree.join(path)).ok()
}

#[test]
fn a_worktree_gets_the_env_files_of_its_checkout_and_keeps_its_own() {
    let place = Place::new();
    let repo = place.repo();
    put(&repo, ".gitignore", ".env*\nnode_modules/\n");
    put(&repo, ".env.example", "PORT=\n");
    run_git(&repo, &["add", "-f", ".gitignore", ".env.example"]);
    run_git(&repo, &["commit", "-q", "-m", "app"]);
    put(&repo, ".env.example", "PORT=changed\n");
    put(&repo, ".env", "PORT=1\n");
    put(&repo, "apps/web/.env.local", "KEY=1\n");
    put(&repo, "node_modules/dep/.env", "theirs\n");

    let (tree, got) = made(&place, "cart");
    assert_eq!(got.from_branch, "main");
    assert_eq!(got.copied, [".env", "apps/web/.env.local"]);
    assert!(got.not_copied.is_empty(), "{got:?}");
    assert_eq!(read(&tree, ".env").unwrap(), "PORT=1\n");
    assert_eq!(read(&tree, "apps/web/.env.local").unwrap(), "KEY=1\n");
    assert_eq!(read(&tree, ".env.example").unwrap(), "PORT=\n", "Git's");
    assert_eq!(read(&tree, "node_modules/dep/.env"), None);

    // What an agent does to its own stays there, and is known.
    assert!(needs::changed(&tree).is_empty());
    put(&tree, ".env", "PORT=2\n");
    assert_eq!(needs::changed(&tree), [".env"]);
    assert_eq!(read(&repo, ".env").unwrap(), "PORT=1\n");
    // A worktree made from inside that one gets the checkout's.
    let from = StartFrom::Checkout;
    let backends = place.backends(HOST);
    let next = backends.plan(&tree, "next", &from).unwrap();
    backends.make(&next.workspace, &next.plan).unwrap();
    assert_eq!(
        read(Path::new(&next.workspace.id), ".env").unwrap(),
        "PORT=1\n"
    );
}

#[test]
fn a_list_names_what_a_worktree_gets_folders_too() {
    let place = Place::new();
    let repo = place.repo();
    put(&repo, ".gitignore", ".env\n/certs/\n/data/\n");
    let list = "certs/\ndata/seed.sql\nplain.txt\nREADME\n";
    put(&repo, ".worktreeinclude", list);
    run_git(&repo, &["add", ".gitignore"]);
    run_git(&repo, &["commit", "-q", "-m", "ignore"]);
    put(&repo, ".env", "PORT=1\n");
    put(&repo, "certs/dev/key.pem", "key\n");
    put(&repo, "data/seed.sql", "seed\n");
    put(&repo, "data/big.sql", "big\n");
    // Listed, but Git does not ignore it.
    put(&repo, "plain.txt", "mine\n");

    let (tree, got) = made(&place, "cart");
    assert_eq!(got.copied, ["certs/", "data/seed.sql"]);
    assert!(got.not_copied.is_empty(), "{got:?}");
    assert_eq!(read(&tree, "certs/dev/key.pem").unwrap(), "key\n");
    assert_eq!(read(&tree, "data/seed.sql").unwrap(), "seed\n");
    for path in [".env", "data/big.sql", "plain.txt"] {
        assert_eq!(read(&tree, path), None, "{path}");
    }
}

/// A file its branch has already stays, and what would be published by a
/// commit there is taken back.
#[test]
fn a_worktree_says_which_files_it_could_not_get() {
    let place = Place::new();
    let repo = place.repo();
    put(&repo, "config/dev", "in Git\n");
    run_git(&repo, &["add", "config"]);
    run_git(&repo, &["commit", "-q", "-m", "config"]);
    run_git(&repo, &["branch", "-m", "old"]);
    run_git(&repo, &["switch", "-q", "-c", "main"]);
    run_git(&repo, &["rm", "-q", "--cached", "config/dev"]);
    put(&repo, ".gitignore", ".env*\nconfig/\n");
    put(&repo, ".worktreeinclude", ".env*\nconfig/dev\n");
    run_git(&repo, &["add", ".gitignore", ".worktreeinclude"]);
    run_git(&repo, &["commit", "-q", "-m", "ignore them"]);
    put(&repo, "config/dev", "the checkout's\n");
    put(&repo, ".env", "PORT=1\n");

    let from = StartFrom::Branch("old".to_owned());
    let backends = place.backends(HOST);
    let old = backends.plan(&repo, "from-old", &from).unwrap();
    let got = backends.make(&old.workspace, &old.plan).unwrap();
    let tree = PathBuf::from(old.workspace.id);
    assert!(got.copied.is_empty(), "{got:?}");
    let [refused] = &got.not_copied[..] else {
        panic!("{got:?}");
    };
    assert_eq!(refused.path, ".env");
    assert!(refused.why.starts_with("Git doesn’t ignore it"));
    assert_eq!(read(&tree, ".env"), None);
    assert_eq!(read(&tree, "config/dev").unwrap(), "in Git\n");
    assert!(needs::changed(&tree).is_empty(), "Git has that one");
    assert_eq!(run_git(&tree, &["status", "--porcelain"]), "");
}

#[cfg(unix)] // Unix only by nature: making a link on Windows takes an administrator
#[test]
fn a_link_is_not_followed_into_a_worktree() {
    let place = Place::new();
    let repo = place.repo();
    put(&repo, ".gitignore", ".env*\n");
    run_git(&repo, &["add", ".gitignore"]);
    run_git(&repo, &["commit", "-q", "-m", "ignore"]);
    put(&place.root, "shared.env", "PORT=1\n");
    std::os::unix::fs::symlink(place.root.join("shared.env"), repo.join(".env")).unwrap();
    put(&repo, ".env.local", "KEY=1\n");

    let (tree, got) = made(&place, "cart");
    assert_eq!(got.copied, [".env.local"]);
    let [link] = &got.not_copied[..] else {
        panic!("{got:?}");
    };
    assert_eq!((&link.path[..], &link.why[..]), (".env", "it’s a link"));
    assert!(std::fs::symlink_metadata(tree.join(".env")).is_err());
    assert_eq!(read(&place.root, "shared.env").unwrap(), "PORT=1\n");
}

/// A clone of the place's repository, beside it, as `origin` moves on.
fn cloned(place: &Place) -> PathBuf {
    let clone = place.root.join("clone");
    let from = place.repo().display().to_string();
    let to = clone.display().to_string();
    run_git(&place.root, &["clone", "-q", &from, &to]);
    clone
}

/// Another commit on `origin`'s `main`.
fn moves_on(place: &Place) -> String {
    let more = ["commit", "-q", "--allow-empty", "-m", "more"];
    run_git(&place.repo(), &more);
    run_git(&place.repo(), &["rev-parse", "HEAD"])
}

fn starts(clone: &Path, clock: &ManualClock) -> String {
    let clock: Arc<dyn crate::Clock> = Arc::new(clock.clone());
    start::start_commit(clone, &StartFrom::DefaultBranch, &clock).unwrap()
}

/// Nobody moves the clock while a fetch is waited for here, so each is
/// started from as soon as it ends.
#[test]
fn a_start_has_the_latest_unless_a_fetch_just_ended_or_fails() {
    let place = Place::new();
    let clone = cloned(&place);
    let clock = ManualClock::new(1_000_000);
    let first = moves_on(&place);
    assert_eq!(starts(&clone, &clock), first);

    let second = moves_on(&place);
    clock.advance(10 * 60 * 1_000 - 1);
    assert_eq!(starts(&clone, &clock), first, "fetched just now");
    clock.advance(1);
    assert_eq!(starts(&clone, &clock), second);

    clock.advance(10 * 60 * 1_000);
    let nowhere = place.root.join("nowhere").display().to_string();
    run_git(&clone, &["remote", "set-url", "origin", &nowhere]);
    assert_eq!(starts(&clone, &clock), second);
}

/// A slow fetch is waited for three seconds. It ends behind the agent that
/// has started by then, whose files stay as they are.
#[cfg(unix)] // Unix only by nature: the slow fetch is a script for sh
#[test]
fn a_slow_fetch_holds_nobody_up_and_changes_nothing_under_an_agent() {
    use std::os::unix::fs::PermissionsExt;
    let place = Place::new();
    let clone = cloned(&place);
    let before = run_git(&clone, &["rev-parse", "HEAD"]);
    let latest = moves_on(&place);
    // Opening one of these waits for whoever opens the other end.
    let gates = ["answers", "ended"].map(|name| place.root.join(name));
    for gate in &gates {
        assert!(Command::new("mkfifo").arg(gate).status().unwrap().success());
    }
    let [answers, ended] = gates;
    let script = |at: &Path, does: String| {
        std::fs::write(at, format!("#!/bin/sh\n{does}\n")).unwrap();
        std::fs::set_permissions(at, PermissionsExt::from_mode(0o755)).unwrap();
    };
    let slow = place.root.join("slow-upload-pack");
    let does = format!(
        "read -r _ < '{}'; exec git-upload-pack \"$@\"",
        answers.display()
    );
    script(&slow, does);
    let slow = slow.display().to_string();
    run_git(&clone, &["config", "remote.origin.uploadpack", &slow]);

    let clock = ManualClock::new(1_000_000);
    let person = clock.clone();
    let waits = std::thread::spawn(move || {
        let armed = tokio::runtime::Builder::new_current_thread().build();
        armed.unwrap().block_on(person.armed(1_003_000));
        person.advance(3_000);
    });
    let backends = Workspaces::new(HOST, place.worktrees(), Arc::new(clock));
    let from = StartFrom::DefaultBranch;
    let planned = backends.plan(&clone, "cart", &from).unwrap();
    backends.make(&planned.workspace, &planned.plan).unwrap();
    waits.join().unwrap();
    let tree = PathBuf::from(&planned.workspace.id);
    assert_eq!(run_git(&tree, &["rev-parse", "HEAD"]), before);
    put(&tree, "README", "the agent's\n");

    let moved = format!(
        "[ \"$1\" = committed ] && grep -q ' refs/remotes/origin/main$' && echo > '{}'\nexit 0",
        ended.display()
    );
    script(&clone.join(".git/hooks/reference-transaction"), moved);
    std::fs::write(&answers, "now\n").unwrap();
    std::fs::read_to_string(&ended).unwrap();
    let origins = ["rev-parse", "refs/remotes/origin/main"];
    assert_eq!(run_git(&tree, &origins), latest);
    assert_eq!(run_git(&tree, &["rev-parse", "HEAD"]), before);
    assert_eq!(run_git(&tree, &["status", "--porcelain"]), "M README");
    assert_eq!(read(&tree, "README").unwrap(), "the agent's\n");
}
