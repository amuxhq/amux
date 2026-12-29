//! Clearing the heavy folders builds and installs leave in a worktree.
//!
//! Only a folder git itself lists as ignored goes, so nothing tracked and
//! nothing git would show as a change is ever in one. A build that finds
//! half of such a folder may fail for good, so each leaves the worktree in
//! one rename, into its private git directory, and is deleted there.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use uuid::Uuid;

/// The folders cleared, wherever in a worktree they are. Names people and
/// agents also give to folders of results, such as `out`, are not here.
const HEAVY: &[&str] = &[
    ".build",
    ".dart_tool",
    ".gradle",
    ".mypy_cache",
    ".next",
    ".nuxt",
    ".parcel-cache",
    ".pytest_cache",
    ".ruff_cache",
    ".svelte-kit",
    ".tox",
    ".turbo",
    ".venv",
    "DerivedData",
    "Pods",
    "__pycache__",
    "_build",
    "buck-out",
    "build",
    "dist",
    "node_modules",
    "target",
    "vendor/bundle",
    "venv",
];

/// Where in a worktree's private git directory the folders wait to be
/// deleted. What a daemon that ended left there goes the next time.
const ASIDE: &str = "amux-cleared";

/// Moves the heavy folders of the worktree at `root` out of it, for
/// [`delete`]. One that will not move stays as it is. An error says why to
/// look again later. `home` is the person's home folder.
pub(super) fn set_aside(root: &Path, home: &Path) -> Result<(), String> {
    let aside = aside(root)?;
    let listed = git_facts::configured::git(
        root,
        &[
            "ls-files",
            "--others",
            "--ignored",
            "--exclude-standard",
            "--directory",
            "-z",
        ],
    )?;
    // A folder is listed with a slash at its end, a link to one without.
    let folders: HashSet<&Path> = listed
        .split_terminator('\0')
        .filter_map(|name| name.strip_suffix('/'))
        .map(Path::new)
        .collect();
    let mut result = Ok(());
    for folder in &folders {
        let heavy = HEAVY.iter().any(|name| folder.ends_with(name));
        // In a folder that is ignored whole, it is whatever its owner made
        // it: `notes/build` is notes.
        let within = folder.ancestors().skip(1).any(|up| folders.contains(up));
        if !heavy || within {
            continue;
        }
        let path = root.join(folder);
        if folder.ends_with("buck-out") && buck_runs(&path, home) {
            result = Err(format!("Buck2 is running for {}", path.display()));
            continue;
        }
        let moved = make_dir(&aside)
            .and_then(|()| std::fs::rename(&path, aside.join(Uuid::new_v4().to_string())));
        if let Err(error) = moved {
            tracing::info!(path = %path.display(), %error, "leaving a build folder where it is");
        }
    }
    result
}

/// Whether the Buck2 daemon that builds into `buck_out` is running. Every
/// build fails if the folder goes from under it, until somebody kills it.
fn buck_runs(buck_out: &Path, home: &Path) -> bool {
    let Some(project) = buck_out.parent() else {
        return false;
    };
    // Each daemon of a project writes its process id in a folder of its own.
    let daemons = home
        .join(".buck/buckd")
        .join(project.strip_prefix("/").unwrap_or(project));
    std::fs::read_dir(daemons)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|daemon| std::fs::read_to_string(daemon.path().join("buckd.pid")).ok())
        .filter_map(|pid| pid.trim().parse().ok())
        .any(|pid| os::process::ProcessRef::open(pid).is_ok())
}

/// Deletes what [`set_aside`] moved out of the worktree at `root`.
pub(super) fn delete(root: &Path) {
    let Ok(aside) = aside(root) else { return };
    match os::fs::remove_patiently(&aside, Duration::ZERO) {
        Ok(os::fs::Removed::Gone) => {}
        Ok(os::fs::Removed::Later) => {
            tracing::info!(path = %aside.display(), "a cleared build folder is still in use");
        }
        Err(error) => {
            tracing::warn!(path = %aside.display(), %error, "deleting a cleared build folder failed");
        }
    }
}

fn aside(root: &Path) -> Result<PathBuf, String> {
    git_facts::private_dir(root)
        .map(|dir| dir.join(ASIDE))
        .ok_or_else(|| format!("{} has no git directory", root.display()))
}

/// Makes `path` unless it is there. Its parent is not made: a worktree
/// deleted meanwhile has none, and gets none back.
fn make_dir(path: &Path) -> std::io::Result<()> {
    match std::fs::create_dir(path) {
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        made => made,
    }
}
