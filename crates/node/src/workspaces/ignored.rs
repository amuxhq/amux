//! Whether an ignored file in a worktree is somebody's work.
//!
//! Git calls a worktree clean whatever its ignored files hold, and people
//! keep notes, scripts and keys in ignored folders. A worktree that goes by
//! itself takes only what is there again without it: what a build makes,
//! what setting the worktree up put there, and what the main checkout has
//! too. Whatever cannot be told apart from work counts as work.

use std::fs::Metadata;
use std::io::Read;
use std::path::{Component, Path};
use std::time::SystemTime;

/// Folders whose contents a build, an install or a tool makes again, at any
/// depth. `.wt` is where wt keeps its own files in a tree.
const REBUILT: [&str; 26] = [
    ".build",
    ".cache",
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
    ".wt",
    "DerivedData",
    "Pods",
    "__pycache__",
    "_build",
    "build",
    "buck-out",
    "dist",
    "node_modules",
    "out",
    "target",
    "venv",
];

/// Lists a worktree's ignored files for [`holds_work`], a folder ignored
/// whole as itself.
pub(super) const LIST: [&str; 6] = [
    "ls-files",
    "--others",
    "--ignored",
    "--exclude-standard",
    "--directory",
    "-z",
];

/// Whether one of the files git listed with [`LIST`] in the worktree at
/// `path` is work that would go with it. The main checkout is at `main`,
/// and the worktree was set up by `set_up`; not known, every file may be
/// work. Looks no further than the first.
pub(super) fn holds_work(
    listed: Result<String, String>,
    path: &Path,
    main: &Path,
    set_up: Option<SystemTime>,
) -> bool {
    let Ok(listed) = listed else {
        return true;
    };
    // Each with whether it was put where it is since the set-up.
    let mut left: Vec<_> = listed
        .split_terminator('\0')
        .map(|name| (Path::new(name).to_owned(), false))
        .collect();
    while let Some((name, moved)) = left.pop() {
        let at = path.join(&name);
        let Ok(meta) = at.symlink_metadata() else {
            return true;
        };
        if !meta.is_file() && rebuilt(&name) {
            continue;
        }
        // A folder moved here whole brings files that say nothing of the
        // move, so what is in a folder that changed counts as new.
        let new = moved || set_up.is_none_or(|set_up| changed(&meta) >= Some(set_up));
        if meta.is_dir() {
            let Ok(entries) = std::fs::read_dir(&at) else {
                return true;
            };
            for entry in entries {
                let Ok(entry) = entry else {
                    return true;
                };
                left.push((name.join(entry.file_name()), new));
            }
        } else if (meta.is_file() || meta.is_symlink())
            && new
            && name.file_name().is_some_and(|name| name != ".DS_Store")
            && !same(&at, &main.join(&name))
        {
            return true;
        }
    }
    false
}

/// Whether the folder `name` is or is in one that is made again.
fn rebuilt(name: &Path) -> bool {
    let mut before = None;
    name.components().any(|part| {
        let Component::Normal(part) = part else {
            return false;
        };
        let bundle = part == "bundle" && before == Some("vendor".as_ref());
        before = Some(part);
        bundle || REBUILT.iter().any(|rebuilt| part == *rebuilt)
    })
}

/// When the file was last written or put where it is, as far as the file
/// system says. The time of writing alone would call a file copied here with
/// its times, or moved here, as old as it was elsewhere.
fn changed(meta: &Metadata) -> Option<SystemTime> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let since = std::time::Duration::new(
            meta.ctime().try_into().ok()?,
            meta.ctime_nsec().try_into().ok()?,
        );
        Some(SystemTime::UNIX_EPOCH + since)
    }
    #[cfg(not(unix))]
    {
        meta.modified().ok().max(meta.created().ok())
    }
}

/// Whether both hold the same: as links to the same place, or as files
/// (through a link, if it is one) with the same contents.
fn same(one: &Path, other: &Path) -> bool {
    if let (Ok(one), Ok(other)) = (std::fs::read_link(one), std::fs::read_link(other)) {
        return one == other;
    }
    let size = |path: &Path| {
        let meta = path.metadata().ok()?;
        meta.is_file().then(|| meta.len())
    };
    if size(one).is_none() || size(one) != size(other) {
        return false;
    }
    let (Ok(one), Ok(other)) = (std::fs::File::open(one), std::fs::File::open(other)) else {
        return false;
    };
    let mut others = std::io::BufReader::new(other).bytes();
    std::io::BufReader::new(one)
        .bytes()
        .all(|byte| matches!((byte, others.next()), (Ok(one), Some(Ok(other))) if one == other))
        && others.next().is_none()
}
