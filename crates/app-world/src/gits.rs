//! Git in a world. It is real, but starting it takes longer than the rest
//! of a test, most of all on Windows, and the worlds of one process ask it
//! the same things over and over. So what it said is kept for the whole
//! process, under everything it was said of: the very files, byte for byte.
//! Anything a test changes is asked about anew.

use std::collections::{BTreeMap, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, LazyLock, Mutex, OnceLock, PoisonError};
use std::{fs, io};

use git_facts::Checkout;

/// What was made or said, by what it was made of.
struct Kept<T>(LazyLock<Mutex<HashMap<u64, Arc<OnceLock<T>>>>>);

impl<T: Clone> Kept<T> {
    const fn new() -> Self {
        Self(LazyLock::new(Mutex::default))
    }

    /// Found once: whoever asks meanwhile waits for it.
    fn get(&self, of: u64, find: impl FnOnce() -> T) -> T {
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let one = kept.entry(of).or_default().clone();
        drop(kept);
        one.get_or_init(find).clone()
    }
}

/// Everything in a folder by its path there, in order.
type Contents = BTreeMap<PathBuf, Thing>;

#[derive(Clone, PartialEq, Hash)]
enum Thing {
    Folder,
    File { bytes: Vec<u8>, executable: bool },
}

/// Runs git with each of `commands` in turn in `folder`, a repository's top
/// or what is to be one. A commit has the same time in every world, and so,
/// of the same files, the same name.
pub(crate) fn run(folder: &Path, commands: &[&[&str]]) {
    static LEFT: Kept<Contents> = Kept::new();
    let is_top = || folder.join(".git").is_dir() || commands[0][0] == "init";
    let before = match contents(folder, None) {
        Ok(before) if is_top() => before,
        _ => return start(folder, commands),
    };
    let mut of = DefaultHasher::new();
    (commands, &before).hash(&mut of);
    let mut ran = false;
    let after = LEFT.get(of.finish(), || {
        start(folder, commands);
        ran = true;
        contents(folder, None).expect("what git left is read")
    });
    if !ran {
        become_of(folder, &before, &after).expect("the folder is as git leaves it");
    }
}

fn start(folder: &Path, commands: &[&[&str]]) {
    const WHEN: &str = "2026-01-01T00:00:00Z";
    for args in commands {
        let ran = Command::new(git_facts::program())
            .args(["-c", "user.name=somebody"])
            .args(["-c", "user.email=somebody@example.invalid"])
            .args(*args)
            .env("GIT_AUTHOR_DATE", WHEN)
            .env("GIT_COMMITTER_DATE", WHEN)
            .current_dir(folder)
            .output()
            .expect("git runs");
        let said = String::from_utf8_lossy(&ran.stderr).into_owned();
        assert!(ran.status.success(), "git {args:?}: {said}");
    }
}

/// Has a folder hold `after`, where it held `before`.
fn become_of(folder: &Path, before: &Contents, after: &Contents) -> io::Result<()> {
    // What is in a folder is after it.
    for (path, was) in before.iter().rev() {
        if !after.contains_key(path) {
            match was {
                Thing::Folder => fs::remove_dir(folder.join(path))?,
                Thing::File { .. } => fs::remove_file(folder.join(path))?,
            }
        }
    }
    for (path, is) in after {
        if before.get(path) == Some(is) {
            continue;
        }
        let path = folder.join(path);
        match is {
            Thing::Folder => fs::create_dir(path)?,
            Thing::File { bytes, executable } => {
                fs::write(&path, bytes)?;
                if *executable {
                    os::fs::make_executable(&path)?;
                }
            }
        }
    }
    Ok(())
}

/// What an agent is told of the working tree it is in, as `read` has it.
pub(crate) fn facts(
    (root, main): (PathBuf, Option<PathBuf>),
    base: Option<&str>,
    read: impl FnOnce() -> Option<wire::Git>,
) -> Option<wire::Git> {
    static TOLD: Kept<Option<wire::Git>> = Kept::new();
    let mut of = DefaultHasher::new();
    base.hash(&mut of);
    // What is in a commit is told by its name.
    let git = main.as_ref().unwrap_or(&root).join(".git");
    // What is in a commit is told by its name.
    let objects = git.join("objects");
    for folder in [Some(&root), main.as_ref().map(|_| &git)]
        .into_iter()
        .flatten()
    {
        match contents(folder, Some(&objects)) {
            Ok(contents) => contents.hash(&mut of),
            Err(_) => return read(),
        }
    }
    let mut told = TOLD.get(of.finish(), read);
    // The same files are elsewhere in another world.
    if let Some(checkout) = told.as_mut().and_then(|told| told.checkout.as_mut()) {
        let text = |path: PathBuf| path.to_string_lossy().into_owned();
        (checkout.root, checkout.main) = (text(root), main.map(text));
    }
    told
}

/// As [`git_facts::checkout`] says it.
pub(crate) fn checkout(dir: &Path) -> Option<Checkout> {
    static REMOTES: Kept<Option<String>> = Kept::new();
    let (root, main) = git_facts::working_tree(dir)?;
    let config = main.as_ref().unwrap_or(&root).join(".git/config");
    let Ok(config) = fs::read(config) else {
        return git_facts::checkout(dir);
    };
    let mut of = DefaultHasher::new();
    config.hash(&mut of);
    let remote = REMOTES.get(of.finish(), || git_facts::origin(&root));
    Some(Checkout { root, main, remote })
}

/// All but what is in `but`. An error where there is a link, which nobody
/// makes in a world's repositories.
fn contents(folder: &Path, but: Option<&Path>) -> io::Result<Contents> {
    let mut contents = Contents::new();
    let mut to_read = vec![folder.to_owned()];
    while let Some(within) = to_read.pop() {
        for entry in fs::read_dir(within)? {
            let entry = entry?;
            let (path, meta) = (entry.path(), entry.metadata()?);
            if but == Some(&path) {
                continue;
            }
            let thing = if meta.is_dir() {
                to_read.push(path.clone());
                Thing::Folder
            } else if meta.is_file() {
                Thing::File {
                    bytes: fs::read(&path)?,
                    executable: os::fs::is_executable(&path, &meta),
                }
            } else {
                return Err(io::ErrorKind::Unsupported.into());
            };
            let at = path.strip_prefix(folder).expect("it is in the folder");
            contents.insert(at.to_owned(), thing);
        }
    }
    Ok(contents)
}
