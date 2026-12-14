//! What is on this host's disk, as FileService answers it: a folder's
//! entries, a repository's files, the text in them, and one file's bytes.
//! Everything is read when it is asked for, and nothing is written.
//!
//! An agent, here or on a paired host, is refused: it reads with its own
//! tools, which hold it to its own permissions, and this would read past
//! them. A person may read any file, since they could start an agent here
//! that reads it; so a host that runs no agents, as a phone does, refuses
//! them too.

use std::fs::{File, Metadata};
use std::io::{self, ErrorKind, Read as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use git_facts::browse::{self, Found};
use wire::read_file_response::Part;
use wire::{
    Error, ErrorCode, ErrorReason, FileHead, FolderEntry, FolderEntryKind, ListFolderRequest,
    ListFolderResponse, ListRepositoryFilesRequest, ListRepositoryFilesResponse, ReadFileRequest,
    ReadFileResponse, SearchTextRequest, SearchTextResponse, TextMatch,
};

use crate::api::Caller;
use crate::grpc::wire_error as refusal;
use crate::handle::{Host, Parts, parts};

/// The most entries of a folder one answer lists.
const MOST_ENTRIES: usize = 10_000;

/// The most of a repository's files one answer names, and the most bytes
/// their names take in it, well inside what a channel carries.
const MOST_FILES: usize = 100_000;
const MOST_NAME_BYTES: usize = 12 << 20;

/// The most lines a search answers, and the most of them from one file, so
/// a word on every line of one does not hide the others.
const MOST_MATCHES: usize = 1_000;
const MOST_MATCHES_A_FILE: usize = 100;

/// The most bytes of a found line answered, and how many of them come
/// before the match in one that is longer.
const MATCH_TEXT: usize = 256;
const MATCH_LEAD: usize = 64;

/// The most of a file one piece holds.
const PIECE: usize = 256 * 1024;

/// How many folders deep one that holds nothing but the next is joined.
const DEEPEST_JOIN: usize = 32;

/// How long the disk is waited for. macOS holds a read of a folder it
/// guards until its person answers a question on that machine's screen,
/// which nobody may be at; and a network volume can be gone.
const PATIENCE: Duration = Duration::from_secs(5);

/// The person's home on `host`, whose files `caller` may look through.
fn home_for<'a>(host: &'a impl Host, caller: &Caller) -> Result<Option<&'a Path>, Error> {
    if let Caller::Agent { .. } = caller {
        return Err(refusal(
            ErrorCode::PermissionDenied,
            "only a person reads a host's files this way: an agent reads with its own tools",
        ));
    }
    if !host.runs_agents() {
        return Err(refusal(
            ErrorCode::FailedPrecondition,
            "this device runs no agents, and shares no files",
        ));
    }
    Ok(host.roots().home.as_deref())
}

/// Runs `read` aside, for at most [`PATIENCE`].
async fn patiently<T: Send + 'static>(
    asked: &str,
    read: impl FnOnce() -> Result<T, Error> + Send + 'static,
) -> Result<T, Error> {
    match os::task::aside_within(PATIENCE, read).await {
        Some(answer) => answer.expect("reading the disk does not panic"),
        None if os::fs::ASKS_FOR_FOLDERS => Err(kept_from_amux(asked)),
        None => Err(refusal(
            ErrorCode::Unavailable,
            format!("{asked} did not answer"),
        )),
    }
}

/// The operating system keeps `asked` from amux until its person allows it.
fn kept_from_amux(asked: &str) -> Error {
    Error::because(
        ErrorReason::SystemPermission,
        format!("this device keeps {asked} from amux until it is allowed there"),
    )
}

/// Why reading `asked` failed.
fn unreadable(asked: &str, error: &io::Error) -> Error {
    if os::fs::is_kept_by_the_system(error) {
        return kept_from_amux(asked);
    }
    match error.kind() {
        // A path through a file, as through a missing folder, names nothing.
        ErrorKind::NotFound | ErrorKind::NotADirectory => {
            refusal(ErrorCode::NotFound, format!("there is nothing at {asked}"))
        }
        ErrorKind::PermissionDenied => refusal(
            ErrorCode::PermissionDenied,
            format!("amux's account on this device may not read {asked}"),
        ),
        _ => refusal(
            ErrorCode::Internal,
            format!("{asked} could not be read: {error}"),
        ),
    }
}

/// The canonical path `asked` names: absolute, or in this person's home.
fn found(asked: &str, home: Option<&Path>) -> Result<PathBuf, Error> {
    let path = absolute(asked, home).ok_or_else(|| {
        refusal(
            ErrorCode::InvalidArgument,
            format!("{asked:?} is not an absolute path"),
        )
    })?;
    crate::plain_paths::canonical(&path).map_err(|error| unreadable(asked, &error))
}

/// `asked` as a path from the root: one from `~` is in `home`. None for a
/// relative path, which names nothing without an agent's folder.
fn absolute(asked: &str, home: Option<&Path>) -> Option<PathBuf> {
    if let Some(rest) = asked.strip_prefix('~')
        && (rest.is_empty() || rest.starts_with(std::path::is_separator))
    {
        return home.map(|home| home.join(rest.trim_start_matches(std::path::is_separator)));
    }
    let path = PathBuf::from(asked);
    path.is_absolute().then_some(path)
}

fn shown(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn modified_ms(of: &Metadata) -> i64 {
    of.modified()
        .ok()
        .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |at| at.as_millis() as i64)
}

/// The top of the working tree `folder` is in.
fn repository(folder: &Path) -> Option<PathBuf> {
    git_facts::working_tree(folder).map(|(root, _)| root)
}

/// FileService.ListFolder.
pub async fn list_folder(
    host: &impl Host,
    caller: &Caller,
    request: ListFolderRequest,
) -> Result<ListFolderResponse, Error> {
    let home = home_for(host, caller)?.map(Path::to_owned);
    let asked = request.path;
    let words = asked.clone();
    let mut listed = patiently(&words, move || entries(&asked, home.as_deref())).await?;
    let Some(root) = &listed.repository else {
        return Ok(listed);
    };
    let root = Path::new(root);
    let within = Path::new(&listed.path)
        .strip_prefix(root)
        .unwrap_or(Path::new(""));
    let paths: Vec<String> = listed
        .entries
        .iter()
        .map(|entry| shown(&within.join(&entry.name)).replace('\\', "/"))
        .collect();
    match browse::ignored(root, &paths).await {
        Ok(ignored) => {
            for (entry, path) in listed.entries.iter_mut().zip(&paths) {
                entry.ignored = ignored.contains(path);
            }
        }
        Err(error) => tracing::warn!(%error, "telling which files git ignores failed"),
    }
    Ok(listed)
}

/// What the folder at `asked` holds, nothing said of what git ignores.
fn entries(asked: &str, home: Option<&Path>) -> Result<ListFolderResponse, Error> {
    let path = found(asked, home)?;
    let refused = |error: io::Error| unreadable(asked, &error);
    if !path.metadata().map_err(refused)?.is_dir() {
        return Err(refusal(
            ErrorCode::FailedPrecondition,
            format!("{asked} is not a folder"),
        ));
    }
    let repository = repository(&path);
    let mut names: Vec<String> = std::fs::read_dir(&path)
        .map_err(refused)?
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name != ".git")
        .collect();
    // A home holds more of these than of anything a person looks for.
    names.sort_by_cached_key(|name| (name.starts_with('.'), name.to_lowercase(), name.clone()));
    let cut = names.len() > MOST_ENTRIES;
    names.truncate(MOST_ENTRIES);
    let entries = names
        .into_iter()
        .map(|name| entry(&path, name, home, repository.is_some()))
        .collect();
    Ok(ListFolderResponse {
        path: shown(&path),
        entries,
        cut,
        repository: repository.as_deref().map(shown),
    })
}

/// `name` in `folder`, which is in a repository when `joins`.
fn entry(folder: &Path, name: String, home: Option<&Path>, joins: bool) -> FolderEntry {
    let path = folder.join(&name);
    // What a link leads to; a link that leads nowhere is the link itself.
    let Ok(of) = path.metadata() else {
        return FolderEntry {
            name,
            kind: FolderEntryKind::Other as i32,
            ..FolderEntry::default()
        };
    };
    let kind = match (of.is_dir(), of.is_file()) {
        (true, _) => FolderEntryKind::Folder,
        (_, true) => FolderEntryKind::File,
        _ => FolderEntryKind::Other,
    };
    let inside_is_private = home == Some(folder) && asks_to_look(&name);
    let repository =
        kind == FolderEntryKind::Folder && !inside_is_private && path.join(".git").exists();
    // What is in a linked folder is not in this repository.
    let joins = joins && !inside_is_private && !path.is_symlink();
    let name = match joins && kind == FolderEntryKind::Folder && !repository {
        true => joined(&path, name),
        false => name,
    };
    FolderEntry {
        name,
        kind: kind as i32,
        size: match kind {
            FolderEntryKind::File => of.len(),
            _ => 0,
        },
        modified_ms: modified_ms(&of),
        ignored: false,
        repository,
    }
}

/// Whether macOS asks its person before a program looks inside the home
/// folder `name`. Listing the home must not ask about each of them, so
/// nothing in them is looked at until a person opens one.
fn asks_to_look(name: &str) -> bool {
    cfg!(target_os = "macos")
        && [
            "Desktop",
            "Documents",
            "Downloads",
            "Library",
            "Movies",
            "Music",
            "Pictures",
        ]
        .contains(&name)
}

/// The folder at `path`, called `name`, and each folder down from it that
/// is all its parent holds, as one name.
fn joined(path: &Path, name: String) -> String {
    let (mut path, mut name) = (path.to_owned(), name);
    for _ in 0..DEEPEST_JOIN {
        let Ok(mut held) = std::fs::read_dir(&path) else {
            break;
        };
        let (Some(Ok(only)), None) = (held.next(), held.next()) else {
            break;
        };
        // A link is a way out of here, not the next folder down.
        let folder = only.file_type().is_ok_and(|kind| kind.is_dir());
        let Ok(next) = only.file_name().into_string() else {
            break;
        };
        if !folder || next == ".git" {
            break;
        }
        path.push(&next);
        name.push('/');
        name.push_str(&next);
    }
    name
}

/// The repository the path `asked` is in.
async fn repository_of(asked: String, home: Option<&Path>) -> Result<PathBuf, Error> {
    let home = home.map(Path::to_owned);
    let words = asked.clone();
    patiently(&words, move || {
        let path = found(&asked, home.as_deref())?;
        let folder = match path.is_dir() {
            true => path.as_path(),
            false => path.parent().unwrap_or(&path),
        };
        repository(folder).ok_or_else(|| {
            refusal(
                ErrorCode::FailedPrecondition,
                format!("{asked} is not in a Git repository"),
            )
        })
    })
    .await
}

/// FileService.ListRepositoryFiles.
pub async fn list_repository_files(
    host: &impl Host,
    caller: &Caller,
    request: ListRepositoryFilesRequest,
) -> Result<ListRepositoryFilesResponse, Error> {
    let root = repository_of(request.path, home_for(host, caller)?).await?;
    let names = browse::names(&root, MOST_FILES, MOST_NAME_BYTES)
        .await
        .map_err(|error| refusal(ErrorCode::Internal, error.to_string()))?;
    Ok(ListRepositoryFilesResponse {
        root: shown(&root),
        files: names.files,
        cut: names.cut,
    })
}

/// FileService.SearchText: each line as git finds it, until the most are or
/// the answer is dropped, which stops git.
pub async fn search_text(
    host: &impl Host,
    caller: &Caller,
    request: SearchTextRequest,
) -> Result<Parts<SearchTextResponse>, Error> {
    let home = home_for(host, caller)?;
    let words = request.text;
    if words.is_empty() || words.contains(['\n', '\r', '\0']) {
        return Err(refusal(
            ErrorCode::InvalidArgument,
            "a search is for some text on one line",
        ));
    }
    let root = repository_of(request.path, home).await?;
    let failed = |error: git_facts::GitError| refusal(ErrorCode::Internal, error.to_string());
    let mut search = browse::search(&root, &words, request.match_case).map_err(failed)?;
    Ok(parts(move |tx| async move {
        let mut total = 0;
        let mut in_file = (String::new(), 0);
        while total < MOST_MATCHES {
            let found = match search.next().await {
                Ok(Some(found)) => found,
                Ok(None) => break,
                Err(error) => {
                    let _ = tx.send(Err(failed(error))).await;
                    return;
                }
            };
            if in_file.0 != found.path {
                in_file = (found.path.clone(), 0);
            }
            in_file.1 += 1;
            if in_file.1 <= MOST_MATCHES_A_FILE {
                let matches = vec![matched(found, words.len())];
                let _ = tx.send(Ok(SearchTextResponse { matches })).await;
                total += 1;
            }
        }
    }))
}

/// A found line as it is answered: cut around its match when it is long,
/// and never through a character.
fn matched(found: Found, words: usize) -> TextMatch {
    let long = found.text.len() > MATCH_TEXT;
    let from = match long {
        true => found.at.saturating_sub(MATCH_LEAD),
        false => 0,
    };
    let to = match long {
        true => (from + MATCH_TEXT)
            .max(found.at + words)
            .min(found.text.len()),
        false => found.text.len(),
    };
    // A byte that continues a character belongs with the one before it.
    let whole = |mut at: usize| {
        while at > 0 && found.text.get(at).is_some_and(|byte| byte & 0xC0 == 0x80) {
            at -= 1;
        }
        at
    };
    let (from, to) = (whole(from), whole(to));
    let end = (found.at + words).min(to);
    let piece = |from: usize, to: usize| String::from_utf8_lossy(&found.text[from..to]);
    let mut text = piece(from, found.at).into_owned();
    let start = text.len() as u32;
    text.push_str(&piece(found.at, end));
    let match_end = text.len() as u32;
    text.push_str(&piece(end, to));
    TextMatch {
        file: found.path,
        line: found.line,
        text,
        start,
        end: match_end,
    }
}

/// FileService.ReadFile: the file's head, then its bytes as they are read,
/// until its end or the answer is dropped.
pub async fn read_file(
    host: &impl Host,
    caller: &Caller,
    request: ReadFileRequest,
) -> Result<Parts<ReadFileResponse>, Error> {
    let home = home_for(host, caller)?.map(Path::to_owned);
    let asked = request.path;
    let words = asked.clone();
    let (head, file) = patiently(&words, move || opened(&asked, home.as_deref())).await?;
    Ok(pieces(words, head, file))
}

/// `head`, then the bytes of `file`, which was asked for as `words`.
fn pieces(words: String, head: FileHead, file: File) -> Parts<ReadFileResponse> {
    parts(move |tx| async move {
        let part = |part| Ok(ReadFileResponse { part: Some(part) });
        let _ = tx.send(part(Part::Head(head))).await;
        let mut file = Some(file);
        while let Some(mut open) = file.take() {
            let read = os::task::aside(move || {
                let mut bytes = Vec::with_capacity(PIECE);
                let read = (&mut open).take(PIECE as u64).read_to_end(&mut bytes);
                read.map(|_| (open, bytes))
            })
            .await
            .flatten();
            let piece = match read {
                Ok((_, bytes)) if bytes.is_empty() => return,
                Ok((open, bytes)) => {
                    file = Some(open);
                    part(Part::Bytes(bytes))
                }
                Err(error) => Err(unreadable(&words, &error)),
            };
            let _ = tx.send(piece).await;
        }
    })
}

/// The file at `asked`, opened, and what is said of it first.
fn opened(asked: &str, home: Option<&Path>) -> Result<(FileHead, File), Error> {
    let path = found(asked, home)?;
    let refused = |error: io::Error| unreadable(asked, &error);
    // Checked before it is opened: opening a pipe waits for its writer.
    let of = path.metadata().map_err(refused)?;
    if !of.is_file() {
        let what = if of.is_dir() {
            "a folder"
        } else {
            "not a file"
        };
        return Err(refusal(
            ErrorCode::FailedPrecondition,
            format!("{asked} is {what}"),
        ));
    }
    let file = File::open(&path).map_err(refused)?;
    let repository = path.parent().and_then(repository);
    let head = FileHead {
        path: shown(&path),
        size: of.len(),
        modified_ms: modified_ms(&of),
        repository: repository.as_deref().map(shown),
    };
    Ok((head, file))
}

#[cfg(test)]
mod tests {
    use futures_util::StreamExt as _;
    use provider_fakes::faults;

    use super::*;

    fn code<T: std::fmt::Debug>(answer: Result<T, Error>) -> tonic::Code {
        tonic::Code::from_i32(answer.unwrap_err().code)
    }

    fn home() -> (tempfile::TempDir, PathBuf) {
        let temp = tempfile::tempdir().unwrap();
        let home = crate::plain_paths::canonical(temp.path()).unwrap();
        (temp, home)
    }

    fn write(path: PathBuf, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn names(listed: &ListFolderResponse) -> Vec<&str> {
        listed
            .entries
            .iter()
            .map(|entry| entry.name.as_str())
            .collect()
    }

    #[test]
    fn what_is_not_there_or_not_asked_for_rightly_says_so() {
        let (_temp, home) = home();
        write(home.join("file"), "");
        for missing in ["~/missing", "~/missing/main.rs", "~/file/main.rs"] {
            assert_eq!(code(opened(missing, Some(&home))), tonic::Code::NotFound);
            assert_eq!(code(entries(missing, Some(&home))), tonic::Code::NotFound);
        }
        assert_eq!(
            code(opened("~", Some(&home))),
            tonic::Code::FailedPrecondition
        );
        assert_eq!(
            code(entries("~/file", Some(&home))),
            tonic::Code::FailedPrecondition
        );
        for relative in ["", "file", "./file", "~someone/file"] {
            let asked = opened(relative, Some(&home));
            assert_eq!(code(asked), tonic::Code::InvalidArgument, "{relative}");
        }
    }

    #[test]
    fn a_roundabout_path_answers_with_the_file_it_leads_to() {
        let (_temp, home) = home();
        write(home.join("real"), "four");
        std::fs::create_dir(home.join("folder")).unwrap();
        let (head, _) = opened("~/folder/../real", Some(&home)).unwrap();
        assert_eq!(head.path, shown(&home.join("real")));
        assert_eq!((head.size, head.repository), (4, None));
    }

    #[test]
    fn a_folder_this_account_may_not_read_is_denied_without_the_systems_reason() {
        if let Some(why) = faults::unenforced() {
            return eprintln!("nothing is denied: {why}");
        }
        // GitHub's Windows runner starts a test with privileges that read
        // past what is denied.
        faults::hold_to_acls().unwrap();
        let (_temp, home) = home();
        write(home.join("shut/key"), "secret");
        let _shut = faults::deny(&home.join("shut"), faults::Deny::Read).unwrap();
        let refused = entries("~/shut", Some(&home)).unwrap_err();
        assert_eq!(refused.code, ErrorCode::PermissionDenied as i32);
        assert!(refused.message.contains("may not read"), "{refused:?}");
    }

    /// A caller that has seen enough of a file ends the read: here of one
    /// that is nothing for a very long way, which only its end would stop.
    #[test]
    fn a_read_given_up_stops_reading() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("endless");
        // Windows sets the disk space aside for a file's whole length.
        let long: u64 = if cfg!(windows) { 1 << 30 } else { 1 << 40 };
        File::create(&path).unwrap().set_len(long).unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let (head, file) = opened(&shown(&path), None).unwrap();
            let mut parts = pieces(shown(&path), head, file);
            let head = parts.next().await.unwrap().unwrap().part;
            assert!(matches!(head, Some(Part::Head(head)) if head.size == long));
            let piece = parts.next().await.unwrap().unwrap().part;
            assert!(matches!(piece, Some(Part::Bytes(bytes)) if bytes.len() == PIECE));
        });
        // It waits for the reads still running.
        drop(runtime);
    }

    /// In a repository a folder that holds only a folder is one row, as the
    /// folders of Kotlin and Java code are; outside one nothing inside a
    /// folder is looked at but whether it is a repository.
    #[test]
    fn folders_that_hold_only_a_folder_are_joined_inside_a_repository() {
        let (_temp, home) = home();
        write(home.join("app/src/main/kotlin/sh/A.kt"), "");
        write(home.join("app/src/main/kotlin/sh/B.kt"), "");
        write(home.join("app/docs/index.md"), "");
        write(home.join("app/README.md"), "");
        let outside = entries("~/app", Some(&home)).unwrap();
        assert_eq!(names(&outside), ["docs", "README.md", "src"]);
        assert_eq!(outside.repository, None);

        std::fs::create_dir(home.join("app/.git")).unwrap();
        let inside = entries("~/app", Some(&home)).unwrap();
        assert_eq!(names(&inside), ["docs", "README.md", "src/main/kotlin/sh"]);
        assert_eq!(inside.repository, Some(shown(&home.join("app"))));
        let above = entries("~", Some(&home)).unwrap();
        assert!(above.entries[0].repository, "{above:?}");
        assert_eq!(names(&above), ["app"]);
    }

    #[test]
    fn a_link_is_what_it_leads_to_and_one_that_leads_nowhere_is_still_listed() {
        let (_temp, home) = home();
        write(home.join("real/a"), "abc");
        faults::link_dir(&home.join("real"), &home.join("folder")).unwrap();
        for (target, link) in [("real/a", "link"), ("gone", "lost")] {
            let made = faults::symlink(&home.join(target), &home.join(link)).unwrap();
            if let faults::Linked::Skipped(why) = made {
                return eprintln!("no link to a file: {why}");
            }
        }
        let listed = entries("~", Some(&home)).unwrap();
        let kinds: Vec<(&str, FolderEntryKind, u64)> = listed
            .entries
            .iter()
            .map(|entry| (entry.name.as_str(), entry.kind(), entry.size))
            .collect();
        assert_eq!(
            kinds,
            [
                ("folder", FolderEntryKind::Folder, 0),
                ("link", FolderEntryKind::File, 3),
                ("lost", FolderEntryKind::Other, 0),
                ("real", FolderEntryKind::Folder, 0),
            ]
        );
    }

    #[test]
    fn a_long_line_is_cut_around_its_match_and_never_through_a_character() {
        let line = |lead: usize, tail: usize| Found {
            path: "a.rs".into(),
            line: 1,
            text: format!("{}match{}", "é".repeat(lead), "ü".repeat(tail)).into_bytes(),
            at: lead * 2,
        };
        let short = matched(line(3, 2), 5);
        assert_eq!(short.text, "ééématchüü");
        assert_eq!((short.start, short.end), (6, 11));
        for (lead, tail) in [(200, 0), (0, 200), (200, 200), (33, 150)] {
            let cut = matched(line(lead, tail), 5);
            assert!(cut.text.len() <= MATCH_TEXT + 1, "{}", cut.text.len());
            assert!(!cut.text.contains('\u{FFFD}'), "{}", cut.text);
            assert_eq!(&cut.text[cut.start as usize..cut.end as usize], "match");
        }
    }
}
