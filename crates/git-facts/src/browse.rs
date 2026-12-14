//! A repository's files as a person looks through them: their names, which
//! of a folder's git ignores, and the lines of text in them. Read from the
//! working tree, tracked files and new ones alike, and nothing is written.

use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};

use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, BufReader};
use tokio::process::{Child, ChildStdout};

use crate::{GitError, Scratch, command, text};

/// A repository's files, each from its top folder, by name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Names {
    pub files: Vec<String>,
    /// There are more.
    pub cut: bool,
}

/// The files of the working tree at `root`, its top folder: tracked or not,
/// without what git ignores, at most `most` of them taking at most `bytes`
/// together. A submodule's files are its own repository's.
pub async fn names(root: &Path, most: usize, bytes: usize) -> Result<Names, GitError> {
    let scratch = Scratch::copied(root).await?;
    let (tracked, gone, new) = tokio::try_join!(
        scratch.checked(&["ls-files", "--stage", "-z"]),
        scratch.checked(&["ls-files", "--deleted", "-z"]),
        scratch.checked(&["ls-files", "--others", "--exclude-standard", "-z"]),
    )?;
    let gone: HashSet<&[u8]> = records(&gone).collect();
    // `mode id stage TAB path`; a conflicted file has a record a stage, and
    // a submodule is a commit, which is no file.
    let tracked = records(&tracked).filter_map(|record| {
        let tab = record.iter().position(|byte| *byte == b'\t')?;
        let path = &record[tab + 1..];
        (!record.starts_with(b"160000") && !gone.contains(path)).then_some(path)
    });
    // A repository inside this one is listed as its folder alone.
    let new = records(&new).filter(|path| !path.ends_with(b"/"));
    let all: BTreeSet<&[u8]> = tracked.chain(new).collect();
    let mut names = Names::default();
    let mut left = bytes;
    for path in all {
        if names.files.len() == most || path.len() > left {
            names.cut = true;
            break;
        }
        left -= path.len();
        names.files.push(String::from_utf8_lossy(path).into_owned());
    }
    Ok(names)
}

/// Which of `paths`, each from `root`, git ignores: none that it tracks.
pub async fn ignored(root: &Path, paths: &[String]) -> Result<HashSet<String>, GitError> {
    let mut input = Vec::new();
    for path in paths {
        input.extend_from_slice(path.as_bytes());
        input.push(0);
    }
    let scratch = Scratch::copied(root).await?;
    let args = ["check-ignore", "-z", "--stdin"];
    let output = crate::run(root, Some(&scratch.index()), &args, Some(input)).await?;
    // It ends with 1 when none of them is ignored.
    if output.status.code() == Some(1) {
        return Ok(HashSet::new());
    }
    Ok(records(&crate::succeeded(&args, output)?)
        .map(|path| String::from_utf8_lossy(path).into_owned())
        .collect())
}

fn records(output: &[u8]) -> impl Iterator<Item = &[u8]> {
    output
        .split(|byte| *byte == 0)
        .filter(|record| !record.is_empty())
}

/// One line a search found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// From the repository's top folder.
    pub path: String,
    /// From 1.
    pub line: u32,
    /// The line's bytes, without its ending.
    pub text: Vec<u8>,
    /// Where in `text` its first match starts.
    pub at: usize,
}

/// A search for text in a repository's files, under way: git finds lines
/// while they are read here. Dropping it stops git.
pub struct Search {
    root: PathBuf,
    words: String,
    match_case: bool,
    child: Child,
    out: BufReader<ChildStdout>,
    /// The files git tracks although it would ignore them have been looked
    /// in too.
    kept: bool,
}

/// The most such files looked in: their names are git's arguments, which
/// have a limit.
const MOST_KEPT: usize = 1_000;

/// Looks for `words`, as typed, in the files of the working tree at `root`
/// that [`names`] lists and that hold text.
pub fn search(root: &Path, words: &str, match_case: bool) -> Result<Search, GitError> {
    let (child, out) = grep(root, words, match_case, &[])?;
    Ok(Search {
        root: root.to_owned(),
        words: words.to_owned(),
        match_case,
        child,
        out,
        kept: false,
    })
}

/// Runs `git grep` over `only`, whether or not git ignores them, or with
/// none over every file that it does not.
fn grep(
    root: &Path,
    words: &str,
    match_case: bool,
    only: &[String],
) -> Result<(Child, BufReader<ChildStdout>), GitError> {
    let mut args = vec!["grep", "--untracked"];
    if !only.is_empty() {
        args.push("--no-exclude-standard");
    }
    args.extend([
        "--fixed-strings",
        "-I",
        "--line-number",
        "--column",
        "--null",
        "--no-color",
        "--full-name",
    ]);
    if !match_case {
        args.push("--ignore-case");
    }
    args.extend(["-e", words, "--"]);
    args.extend(only.iter().map(String::as_str));
    let mut child = command(root, None, &args)
        .spawn()
        .map_err(GitError::Spawn)?;
    let out = child.stdout.take().expect("standard output is piped");
    Ok((child, BufReader::with_capacity(64 * 1024, out)))
}

/// The files git tracks although a rule says to ignore them, which
/// `git grep --untracked` passes over, each as a pathspec.
async fn kept(root: &Path) -> Result<Vec<String>, GitError> {
    let scratch = Scratch::copied(root).await?;
    let args = [
        "ls-files",
        "--cached",
        "--ignored",
        "--exclude-standard",
        "-z",
    ];
    let output = scratch.checked(&args).await?;
    Ok(records(&output)
        .take(MOST_KEPT)
        .filter_map(|path| std::str::from_utf8(path).ok())
        .map(|path| format!(":(top,literal){path}"))
        .collect())
}

impl Search {
    /// The next line found, a file's together and in order; none after the
    /// last.
    pub async fn next(&mut self) -> Result<Option<Found>, GitError> {
        // `path NUL line NUL column NUL text LF`.
        let path = loop {
            if let Some(path) = self.field(0).await? {
                break path;
            }
            self.ended().await?;
            if std::mem::replace(&mut self.kept, true) {
                return Ok(None);
            }
            let only = kept(&self.root).await?;
            if only.is_empty() {
                return Ok(None);
            }
            (self.child, self.out) = grep(&self.root, &self.words, self.match_case, &only)?;
        };
        let number = |field: Option<Vec<u8>>| -> Option<u32> {
            std::str::from_utf8(&field?).ok()?.parse().ok()
        };
        let line = number(self.field(0).await?);
        let column = number(self.field(0).await?);
        let text = self.field(b'\n').await?;
        let (Some(line), Some(column), Some(mut text)) = (line, column, text) else {
            return Ok(None);
        };
        if text.last() == Some(&b'\r') {
            text.pop();
        }
        let at = (column.saturating_sub(1) as usize).min(text.len());
        Ok(Some(Found {
            path: String::from_utf8_lossy(&path).into_owned(),
            line,
            text,
            at,
        }))
    }

    /// Whether git has written more than was read: if not, reading the next
    /// line waits for it to be found.
    pub fn waiting(&self) -> bool {
        self.out.buffer().is_empty()
    }

    async fn field(&mut self, end: u8) -> Result<Option<Vec<u8>>, GitError> {
        let mut field = Vec::new();
        let read = self.out.read_until(end, &mut field).await;
        if read.map_err(GitError::Spawn)? == 0 {
            return Ok(None);
        }
        if field.last() == Some(&end) {
            field.pop();
        }
        Ok(Some(field))
    }

    /// Git ended: with 1 when it found nothing.
    async fn ended(&mut self) -> Result<(), GitError> {
        let status = self.child.wait().await.map_err(GitError::Spawn)?;
        if status.success() || status.code() == Some(1) {
            return Ok(());
        }
        let mut errors = Vec::new();
        if let Some(stderr) = &mut self.child.stderr {
            let _ = stderr.read_to_end(&mut errors).await;
        }
        Err(GitError::Failed {
            command: "grep".to_owned(),
            stderr: text(&errors),
        })
    }
}
