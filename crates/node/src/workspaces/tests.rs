//! The backends against real repositories in temporary folders: git's
//! worktrees, and (on Unix) wt's trees under a wt home of their own.

use std::path::{Path, PathBuf};
use std::process::Command;

use daemon_core::workspaces::{Key, Kind, PlanRefusal, Removal, StartFrom};
use uuid::Uuid;

use super::{Tidy, Workspaces};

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

    fn wt_home(&self) -> PathBuf {
        self.root.join("wt-home")
    }

    fn backends(&self, host: Uuid) -> Workspaces {
        Workspaces::new(host, self.worktrees(), Some(self.wt_home()))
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

/// A worktree with nothing unsaved goes and comes back as it was: on its
/// branch, at its commit, and still this host's. Its branch stays with
/// commits of its own, pushed or not, and is put back without.
#[test]
fn a_tidied_worktree_comes_back_on_its_branch_at_its_commit() {
    let place = Place::new();
    let backends = place.backends(HOST);
    let repo = place.repo();
    for (name, commits) in [("untouched", false), ("worked", true)] {
        let planned = backends.plan(&repo, name, &StartFrom::Checkout).unwrap();
        backends.make(&planned.workspace, &planned.plan).unwrap();
        let (workspace, path) = (&planned.workspace, Path::new(&planned.workspace.id));
        if commits {
            std::fs::write(path.join("fix"), "").unwrap();
            run_git(path, &["add", "fix"]);
            run_git(path, &["commit", "-q", "-m", "fix"]);
        }
        let head = run_git(path, &["rev-parse", "HEAD"]);
        let tidied = backends.inspect(workspace).unwrap();
        assert_eq!((&tidied.branch[..], &tidied.head), (name, &head));

        assert_eq!(backends.tidy(workspace), Tidy::Gone);
        assert!(!path.exists());
        let kept = run_git(&repo, &["branch", "--list", name]);
        assert_eq!(!kept.is_empty(), commits);
        // The repository moves on meanwhile.
        run_git(&repo, &["commit", "-q", "--allow-empty", "-m", "later"]);

        backends.remake(workspace, &tidied).unwrap();
        assert_eq!(run_git(path, &["branch", "--show-current"]), name);
        assert_eq!(run_git(path, &["rev-parse", "HEAD"]), head);
        assert!(backends.resolve(&workspace.id).made_here);
        assert_eq!(backends.inspect(workspace), Some(tidied));
    }
}

/// What has no home but the worktree keeps it, and it stays this host's, to
/// go once that is saved.
#[test]
fn a_worktree_with_anything_unsaved_is_not_tidied_away() {
    let place = Place::new();
    let backends = place.backends(HOST);
    let repo = place.repo();
    let planned = backends.plan(&repo, "fix", &StartFrom::Checkout).unwrap();
    backends.make(&planned.workspace, &planned.plan).unwrap();
    let (workspace, path) = (&planned.workspace, Path::new(&planned.workspace.id));
    let stays = |why: &str| {
        assert_eq!(backends.inspect(workspace), None, "{why}");
        assert!(backends.resolve(&workspace.id).made_here, "{why}");
    };

    std::fs::write(path.join("draft"), "").unwrap();
    stays("an untracked file");
    // Saved after it was looked at: the removal looks again.
    assert_eq!(backends.tidy(workspace), Tidy::Kept);
    assert!(path.join("draft").exists());
    stays("an untracked file, still");
    std::fs::remove_file(path.join("draft")).unwrap();
    std::fs::write(path.join("README"), "changed\n").unwrap();
    stays("a change");
    run_git(path, &["checkout", "-q", "README"]);
    // As in the middle of a rebase: its commits are on no branch.
    run_git(path, &["checkout", "-q", "--detach"]);
    run_git(path, &["commit", "-q", "--allow-empty", "-m", "loose"]);
    stays("commits on no branch");
    run_git(path, &["checkout", "-q", "fix"]);

    // Another host's, or a person's, is never this one's to tidy.
    assert_eq!(place.backends(OTHER).inspect(workspace), None);
    assert_eq!(place.backends(OTHER).tidy(workspace), Tidy::Kept);
    assert!(backends.inspect(workspace).is_some());

    // Its branch in use elsewhere, it cannot come back, and says where.
    let tidied = backends.inspect(workspace).unwrap();
    std::fs::write(path.join("fix"), "").unwrap();
    run_git(path, &["add", "fix"]);
    run_git(path, &["commit", "-q", "-m", "fix"]);
    assert_eq!(backends.tidy(workspace), Tidy::Gone);
    run_git(&repo, &["switch", "-q", "fix"]);
    let refused = backends.remake(workspace, &tidied).unwrap_err();
    assert!(refused.contains("shop"), "{refused}");
    assert!(!path.exists());
}

/// An ignored file goes with a worktree only if a build makes it again, the
/// main checkout has it too, or it was there when the worktree was set up.
#[test]
fn an_ignored_file_that_is_nowhere_else_keeps_its_worktree() {
    let place = Place::new();
    let backends = place.backends(HOST);
    let repo = place.repo();
    std::fs::write(
        repo.join(".gitignore"),
        "notes/\n.env\ntarget/\nnode_modules/\n",
    )
    .unwrap();
    run_git(&repo, &["add", ".gitignore"]);
    run_git(&repo, &["commit", "-q", "-m", "ignore"]);
    std::fs::write(repo.join(".env"), "KEY=main\n").unwrap();
    // What another worktree's agent wrote well before this one was made.
    let elsewhere = place.root.join("elsewhere");
    std::fs::create_dir_all(elsewhere.join("drafts")).unwrap();
    std::fs::write(elsewhere.join("drafts/plan.md"), "plan\n").unwrap();
    let planned = backends.plan(&repo, "fix", &StartFrom::Checkout).unwrap();
    backends.make(&planned.workspace, &planned.plan).unwrap();
    let (workspace, path) = (&planned.workspace, Path::new(&planned.workspace.id));
    let write = |name: &str, text: &str| {
        let file = path.join(name);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    };
    let keeps = |why: &str| {
        assert_eq!(backends.inspect(workspace), None, "{why}");
        assert_eq!(backends.tidy(workspace), Tidy::Kept, "{why}");
        assert!(backends.resolve(&workspace.id).made_here, "{why}");
    };

    write("target/debug/shop", "built");
    write("web/node_modules/left-pad/index.js", "pad");
    write(".env", "KEY=main\n");
    assert!(backends.inspect(workspace).is_some());

    write("notes/rehearse.sh", "echo\n");
    keeps("a script in a notes folder");
    std::fs::remove_dir_all(path.join("notes")).unwrap();
    assert!(backends.inspect(workspace).is_some());

    write(".env", "KEY=mine\n");
    keeps("an edited .env");
    write(".env", "KEY=main\n");

    // Its files say nothing of when they came.
    std::fs::rename(&elsewhere, path.join("notes")).unwrap();
    keeps("a folder moved in");
    std::fs::remove_dir_all(path.join("notes")).unwrap();

    assert_eq!(backends.tidy(workspace), Tidy::Gone);
    assert!(!path.exists());
}

/// What the daemon asks of a folder whose worktree was being removed or
/// made again when the daemon before ended.
fn interrupted_there(backends: &Workspaces, folder: &str) -> bool {
    let job = daemon_core::workspaces::WorkspaceJob::Resolve {
        folder: folder.to_owned(),
        interrupted: true,
    };
    match super::run(backends, job) {
        daemon_core::workspaces::WorkspaceDone::Resolved { exists, .. } => exists,
        other => panic!("{other:?}"),
    }
}

/// Half a worktree is not taken for one, and is made whole again. Nothing
/// a person wrote in it since is lost, and nothing a person put where a
/// worktree had gone is touched.
#[test]
fn a_worktree_left_half_there_is_made_whole() {
    let place = Place::new();
    let backends = place.backends(HOST);
    let repo = place.repo();
    std::fs::write(repo.join("till"), "till\n").unwrap();
    std::fs::write(repo.join(".gitignore"), "target/\n").unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-q", "-m", "till"]);
    let planned = backends.plan(&repo, "fix", &StartFrom::Checkout).unwrap();
    backends.make(&planned.workspace, &planned.plan).unwrap();
    let (workspace, path) = (&planned.workspace, Path::new(&planned.workspace.id));
    let folder = &workspace.id;
    let aside = PathBuf::from(format!("{folder}.interrupted-1"));
    let tidied = backends.inspect(workspace).unwrap();
    assert!(interrupted_there(&backends, folder), "still all there");
    let whole = |why: &str| {
        assert!(!interrupted_there(&backends, folder), "{why}");
        backends.remake(workspace, &tidied).unwrap();
        assert!(interrupted_there(&backends, folder), "{why}");
        assert_eq!(run_git(path, &["status", "--porcelain"]), "", "{why}");
        assert_eq!(run_git(path, &["branch", "--show-current"]), "fix");
    };

    // A removal that stopped before it reached git's own files, and after.
    std::fs::create_dir_all(path.join("target")).unwrap();
    std::fs::write(path.join("target/shop"), "built").unwrap();
    std::fs::remove_file(path.join("till")).unwrap();
    whole("part of the checkout is gone");
    std::fs::remove_file(path.join(".git")).unwrap();
    std::fs::remove_file(path.join("README")).unwrap();
    whole("its link to the repository is gone");
    std::fs::remove_dir_all(path).unwrap();
    whole("only git still counts it");

    // A making that stopped before it had checked everything out.
    let halfway = || {
        std::fs::remove_dir_all(path).unwrap();
        run_git(&repo, &["worktree", "prune"]);
        run_git(
            &repo,
            &["worktree", "add", "-q", "--no-checkout", folder, "fix"],
        );
        run_git(&repo, &["worktree", "lock", folder]);
        std::fs::write(path.join("README"), "shop\n").unwrap();
    };
    halfway();
    whole("half checked out");
    assert!(!aside.exists(), "nothing was worth keeping");

    halfway();
    std::fs::write(path.join("draft"), "mine\n").unwrap();
    whole("half checked out, and written in");
    assert!(!path.join("draft").exists());
    let draft = std::fs::read_to_string(aside.join("draft")).unwrap();
    assert_eq!(draft, "mine\n");

    let gone = store::TidiedWorktree {
        interrupted: false,
        ..tidied.clone()
    };
    let refused = backends.remake(workspace, &gone).unwrap_err();
    assert!(refused.contains("already exists"), "{refused}");
    assert!(path.join("till").exists());
}

/// A removal that cannot finish, as when a container left files that are
/// root's in a build folder, leaves no workspace, and what is left does not
/// stop the worktree from coming back.
#[cfg(unix)]
#[test]
fn a_worktree_that_only_partly_goes_comes_back_whole() {
    use std::os::unix::fs::PermissionsExt;
    let place = Place::new();
    let backends = place.backends(HOST);
    let repo = place.repo();
    std::fs::write(repo.join(".gitignore"), "target/\n").unwrap();
    run_git(&repo, &["add", ".gitignore"]);
    run_git(&repo, &["commit", "-q", "-m", "ignore"]);
    let planned = backends.plan(&repo, "fix", &StartFrom::Checkout).unwrap();
    backends.make(&planned.workspace, &planned.plan).unwrap();
    let (workspace, path) = (&planned.workspace, Path::new(&planned.workspace.id));
    let held = path.join("target/held");
    std::fs::create_dir_all(&held).unwrap();
    std::fs::write(held.join("shop"), "built").unwrap();
    let mode = |path: &Path, mode| {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    let tidied = backends.inspect(workspace).unwrap();
    mode(&held, 0o555);

    assert_eq!(backends.tidy(workspace), Tidy::Part);
    assert!(held.join("shop").exists());
    backends.remake(workspace, &tidied).unwrap();
    assert!(interrupted_there(&backends, &workspace.id));
    let aside = PathBuf::from(format!("{}.interrupted-1", workspace.id));
    mode(&aside.join("target/held"), 0o755);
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

/// The wt backend, against a wt home and trees folder of the test's own.
#[cfg(not(any(windows, target_os = "ios", target_os = "android")))] // out of scope on Windows: wt
mod wt {
    use super::*;

    /// The repository's `.wt.toml`, committed so its trees have it: an
    /// environment, and hooks that record each run in the tree.
    const CONFIG: &str = r#"
[env]
SHOP_MODE = "tree-{{name}}"

[lifecycle]
create = "echo created >> .wt/ran"
start = "echo started >> .wt/ran"
stop = "echo stopped >> .wt/ran"
"#;

    /// `place`'s repository configured for wt, with a bare `origin` whose
    /// default branch is `main`.
    fn configured(place: &Place) {
        let repo = place.repo();
        std::fs::write(repo.join(".wt.toml"), CONFIG).unwrap();
        run_git(&repo, &["add", ".wt.toml"]);
        run_git(&repo, &["commit", "-q", "-m", "wt"]);
        let origin = place.root.join("origin.git");
        run_git(
            &place.root,
            &["init", "-q", "--bare", "-b", "main", "origin.git"],
        );
        run_git(
            &repo,
            &["remote", "add", "origin", &origin.to_string_lossy()],
        );
        run_git(&repo, &["push", "-q", "-u", "origin", "main"]);
        run_git(&repo, &["remote", "set-head", "origin", "main"]);
    }

    fn ran(tree: &Key) -> String {
        std::fs::read_to_string(Path::new(&tree.id).join(".wt/ran")).unwrap_or_default()
    }

    /// Waits for what `ran` says to include `what`: the create hook runs on
    /// after the tree is made.
    fn wait_for(tree: &Key, what: &str) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while !ran(tree).contains(what) {
            assert!(
                std::time::Instant::now() < deadline,
                "{what} never ran: {}",
                ran(tree)
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    #[test]
    fn a_repository_without_wt_gets_a_worktree() {
        let place = Place::new();
        let planned = place
            .backends(HOST)
            .plan(&place.repo(), "plain", &StartFrom::Checkout)
            .unwrap();
        assert_eq!(planned.workspace.kind, Kind::Git);
    }

    #[test]
    fn a_tree_is_made_owned_and_run_in_its_environment() {
        let place = Place::new();
        configured(&place);
        let backends = place.backends(HOST);

        // On the default branch: the new branch starts from origin's,
        // fetched.
        let planned = backends
            .plan(&place.repo(), "fix-scroll", &StartFrom::Checkout)
            .unwrap();
        let path = place
            .wt_home()
            .join("trees")
            .join("shop")
            .join("fix-scroll");
        assert_eq!(planned.workspace, key(Kind::Wt, &path));
        assert_eq!(planned.plan.branch, "fix-scroll");
        assert_eq!(planned.base_branch.as_deref(), Some("main"));
        assert!(!path.exists(), "planning makes nothing");

        backends.make(&planned.workspace, &planned.plan).unwrap();
        let tree = planned.workspace.clone();
        assert_eq!(
            std::fs::read_to_string(path.join(".wt/owner")).unwrap(),
            format!("amux:{HOST}")
        );
        wait_for(&tree, "created");
        std::fs::create_dir_all(path.join("src")).unwrap();
        let resolved = backends.resolve(&path.join("src").to_string_lossy());
        assert_eq!(resolved.workspace, tree);
        assert!(resolved.made_here);
        assert_eq!(backends.owned(), vec![tree.clone()]);
        // To another host it is hand-made.
        let other = place.backends(OTHER);
        assert!(!other.resolve(&tree.id).made_here);
        assert!(other.owned().is_empty());

        let env = backends.environment(&tree).unwrap().unwrap();
        assert_eq!(env.vars["SHOP_MODE"], "tree-fix-scroll");
        assert_eq!(env.vars["WT_TREE"], "shop/fix-scroll");
        assert_eq!(env.path_prefix, vec![path.join(".wt/bin")]);
        let mut provider = std::collections::BTreeMap::from([
            ("PATH".to_owned(), "/usr/bin".to_owned()),
            ("KEPT".to_owned(), "yes".to_owned()),
        ]);
        env.apply(&mut provider);
        assert_eq!(
            provider["PATH"],
            format!("{}:/usr/bin", path.join(".wt/bin").display())
        );
        assert_eq!(provider["KEPT"], "yes");

        // A name the tree has is taken.
        assert!(matches!(
            backends.plan(&place.repo(), "fix-scroll", &StartFrom::Checkout),
            Err(PlanRefusal::Taken(_))
        ));

        // A folder on another branch starts its new branch from its own
        // commit.
        run_git(&place.repo(), &["switch", "-q", "-c", "feature"]);
        let child = backends
            .plan(&place.repo(), "child", &StartFrom::Checkout)
            .unwrap();
        assert_eq!(child.base_branch.as_deref(), Some("feature"));
        std::fs::write(place.repo().join("feature"), "").unwrap();
        run_git(&place.repo(), &["add", "feature"]);
        run_git(&place.repo(), &["commit", "-q", "-m", "feature"]);
        backends.make(&child.workspace, &child.plan).unwrap();
        assert!(Path::new(&child.workspace.id).join("feature").exists());
        wait_for(&child.workspace, "created");
    }

    /// A wt tree goes unless it is held or has something unsaved, and comes
    /// back with its environment and its hooks run.
    #[test]
    fn a_tidied_tree_is_set_up_again_where_it_was() {
        let place = Place::new();
        configured(&place);
        let backends = place.backends(HOST);
        let planned = backends
            .plan(&place.repo(), "fix", &StartFrom::Checkout)
            .unwrap();
        backends.make(&planned.workspace, &planned.plan).unwrap();
        let tree = &planned.workspace;
        wait_for(tree, "created");
        let tidied = backends.inspect(tree).unwrap();
        assert!(tidied.by_wt);

        // As a person's `wt shell` holds it.
        let wt = ::wt::Wt::with_home(place.wt_home()).unwrap();
        let held = wt.find(None, Path::new(&tree.id)).unwrap();
        let hold = held.try_hold().unwrap().unwrap();
        assert_eq!(backends.tidy(tree), Tidy::Kept);
        assert!(backends.resolve(&tree.id).made_here, "still this host's");
        drop(hold);

        assert_eq!(backends.tidy(tree), Tidy::Gone);
        assert!(!Path::new(&tree.id).exists());
        backends.remake(tree, &tidied).unwrap();
        wait_for(tree, "created");
        assert!(backends.resolve(&tree.id).made_here);
        assert_eq!(
            run_git(Path::new(&tree.id), &["branch", "--show-current"]),
            planned.plan.branch
        );
        let env = backends.environment(tree).unwrap().unwrap();
        assert_eq!(env.vars["SHOP_MODE"], "tree-fix");
        assert_eq!(backends.inspect(tree), Some(tidied));
    }

    /// What setting a tree up put there is not work: its copied files, the
    /// files wt writes and what the create hook made. Written to since, it
    /// is. A removal that stopped halfway leaves a tree that can be made
    /// again, whatever wt still says of it.
    #[test]
    fn what_a_trees_set_up_made_goes_with_it_until_it_is_written_to() {
        let place = Place::new();
        configured(&place);
        let repo = place.repo();
        let config = r#"
[[copy]]
from = "seed.db"
to = "data/copied.db"

[files."wt.env"]
content = "NAME={{name}}"

[lifecycle]
create = "mkdir made && echo made > made/cert; sleep 0.3"
"#;
        std::fs::write(repo.join(".wt.toml"), config).unwrap();
        std::fs::write(repo.join(".gitignore"), "made/\ndata/\nseed.db\n").unwrap();
        std::fs::write(repo.join("seed.db"), "seed").unwrap();
        run_git(&repo, &["add", "."]);
        run_git(&repo, &["commit", "-q", "-m", "set-up"]);
        run_git(&repo, &["push", "-q", "origin", "main"]);
        let backends = place.backends(HOST);
        let planned = backends.plan(&repo, "fix", &StartFrom::Checkout).unwrap();
        backends.make(&planned.workspace, &planned.plan).unwrap();
        let (tree, path) = (&planned.workspace, Path::new(&planned.workspace.id));
        let set_up = || {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
            loop {
                let made = path.join("made/cert").exists();
                match backends.inspect(tree) {
                    Some(tidied) if made => return tidied,
                    _ => assert!(std::time::Instant::now() < deadline, "never set up"),
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        };
        let tidied = set_up();
        assert!(path.join("data/copied.db").exists());
        assert!(path.join("wt.env").exists());

        std::fs::write(path.join("made/cert"), "mine").unwrap();
        assert_eq!(backends.tidy(tree), Tidy::Kept);
        assert_eq!(std::fs::read(path.join("made/cert")).unwrap(), b"mine");
        std::fs::remove_dir_all(path.join("made")).unwrap();

        std::fs::remove_file(path.join("README")).unwrap();
        assert!(!interrupted_there(&backends, &tree.id));
        backends.remake(tree, &tidied).unwrap();
        assert_eq!(set_up(), tidied);
        std::fs::remove_dir_all(path).unwrap();
        backends.remake(tree, &tidied).unwrap();
        assert_eq!(set_up(), tidied);
        assert_eq!(backends.tidy(tree), Tidy::Gone);
    }

    #[test]
    fn a_held_tree_stops_only_once_amux_lets_go_and_starts_again_when_asked() {
        let place = Place::new();
        configured(&place);
        let backends = std::sync::Arc::new(place.backends(HOST));
        let planned = backends
            .plan(&place.repo(), "busy", &StartFrom::Checkout)
            .unwrap();
        backends.make(&planned.workspace, &planned.plan).unwrap();
        let tree = planned.workspace.clone();
        wait_for(&tree, "created");

        assert!(backends.try_claim(&tree).unwrap());
        backends.start(&tree).unwrap();
        assert!(ran(&tree).contains("started"));

        let stopper = {
            let (backends, tree) = (backends.clone(), tree.clone());
            std::thread::spawn(move || backends.stop_when_unheld(&tree))
        };
        // A held tree blocks the stopper's flock; wait briefly and confirm
        // neither the stopper finishes nor the stop hook runs while claimed.
        let held_until = std::time::Instant::now() + std::time::Duration::from_millis(150);
        while std::time::Instant::now() < held_until {
            assert!(!stopper.is_finished(), "a claim keeps the stopper waiting");
            assert!(!ran(&tree).contains("stopped"), "a claim keeps it running");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        backends.release(&tree);
        stopper.join().unwrap().unwrap();
        assert!(ran(&tree).contains("stopped"));

        // Removal never waits: held, it is kept and disowned.
        assert!(backends.try_claim(&tree).unwrap());
        assert_eq!(backends.delete(&tree, false), Removal::Kept);
        assert!(!backends.resolve(&tree.id).made_here);
        backends.release(&tree);
    }

    #[test]
    fn a_tree_another_host_made_is_neither_removed_nor_disowned() {
        // Two profiles that planned the same tree: the one whose make lost
        // deletes what it would have made, and finds the winner's there.
        let place = Place::new();
        configured(&place);
        let winner = place.backends(HOST);
        let planned = winner
            .plan(&place.repo(), "shared", &StartFrom::Checkout)
            .unwrap();
        winner.make(&planned.workspace, &planned.plan).unwrap();
        let tree = planned.workspace;
        wait_for(&tree, "created");

        let loser = place.backends(OTHER);
        assert_eq!(loser.delete(&tree, false), Removal::Kept);
        assert_eq!(loser.delete(&tree, true), Removal::Kept);
        assert!(Path::new(&tree.id).is_dir(), "the winner's tree stays");
        assert!(winner.resolve(&tree.id).made_here, "and stays the winner's");
        assert_eq!(winner.owned(), vec![tree.clone()]);
        // Its own host still removes it.
        assert_eq!(winner.delete(&tree, false), Removal::Removed);
    }

    #[test]
    fn a_clean_tree_is_removed_and_a_dirty_one_kept_nobodys() {
        let place = Place::new();
        configured(&place);
        let backends = place.backends(HOST);
        let make = |name: &str| {
            let planned = backends
                .plan(&place.repo(), name, &StartFrom::Checkout)
                .unwrap();
            backends.make(&planned.workspace, &planned.plan).unwrap();
            wait_for(&planned.workspace, "created");
            planned.workspace
        };

        let branches = || run_git(&place.repo(), &["branch", "--format=%(refname:short)"]);
        let own_commits = |name: &str| git_facts::branch_own_commits(&place.repo(), name).unwrap();

        let clean = make("clean");
        assert_eq!(own_commits("clean"), Some(0));
        assert_eq!(backends.delete(&clean, false), Removal::Removed);
        assert!(!Path::new(&clean.id).exists());
        assert!(
            !branches().contains("clean"),
            "its empty branch goes: {}",
            branches()
        );

        // Commits of its own keep the branch, by the same count.
        let worked = make("worked");
        std::fs::write(Path::new(&worked.id).join("work.txt"), "work\n").unwrap();
        run_git(Path::new(&worked.id), &["add", "work.txt"]);
        run_git(Path::new(&worked.id), &["commit", "-q", "-m", "work"]);
        assert_eq!(own_commits("worked"), Some(1));
        assert_eq!(backends.delete(&worked, false), Removal::Removed);
        assert!(!Path::new(&worked.id).exists());
        assert!(branches().contains("worked"), "{}", branches());

        let dirty = make("dirty");
        std::fs::write(Path::new(&dirty.id).join("draft.txt"), "draft\n").unwrap();
        assert_eq!(backends.delete(&dirty, false), Removal::Kept);
        assert!(Path::new(&dirty.id).join("draft.txt").exists());
        assert!(!Path::new(&dirty.id).join(".wt/owner").exists());
        assert!(backends.owned().is_empty());
    }

    #[test]
    fn a_tree_whose_configuration_does_not_load_gives_no_environment() {
        let place = Place::new();
        configured(&place);
        let backends = place.backends(HOST);
        let planned = backends
            .plan(&place.repo(), "broken", &StartFrom::Checkout)
            .unwrap();
        backends.make(&planned.workspace, &planned.plan).unwrap();
        wait_for(&planned.workspace, "created");
        std::fs::write(
            Path::new(&planned.workspace.id).join(".wt.toml"),
            "[env\nnot toml",
        )
        .unwrap();
        assert!(backends.environment(&planned.workspace).is_err());
    }
}
