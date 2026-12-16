//! Looking through the files on a device, as every client draws it: the
//! folders as a tree or a page each, what a search found, and the folders a
//! new agent can start in. Everything here is made from what the device
//! answered; asking it is the runtime's.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use ui_format::{FoundName, FoundRun, Names, file_path, found_line};
use wire::{ErrorCode, ErrorReason, FolderEntry, FolderEntryKind, ListFolderResponse};

use crate::Repository;

/// Why what was asked of a device's files can't be shown, for a client to
/// say where it would have been.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum FilesProblem {
    /// The device can't be reached.
    Offline,
    /// Nothing is there any more.
    Gone,
    /// The account amux runs as there may not read it.
    NotAllowed,
    /// The device's system keeps it from amux until its person allows it,
    /// on that device's own screen.
    Ask,
    /// A folder was asked for as a file, or something else that is neither.
    NotAFile,
    /// A file was asked for as a folder.
    NotAFolder,
    Failed {
        reason: String,
    },
}

impl FilesProblem {
    /// What a device's refusal says; `None` is no answer at all.
    pub fn of(refused: Option<&wire::Error>, folder: bool) -> FilesProblem {
        let Some(error) = refused else {
            return FilesProblem::Offline;
        };
        match (error.code(), error.reason()) {
            (_, Some(ErrorReason::HostUnreachable)) => FilesProblem::Offline,
            (_, Some(ErrorReason::SystemPermission)) => FilesProblem::Ask,
            (ErrorCode::NotFound, _) => FilesProblem::Gone,
            (ErrorCode::PermissionDenied, _) => FilesProblem::NotAllowed,
            (ErrorCode::FailedPrecondition, _) if folder => FilesProblem::NotAFolder,
            (ErrorCode::FailedPrecondition, _) => FilesProblem::NotAFile,
            _ => FilesProblem::Failed {
                reason: error.message.clone(),
            },
        }
    }
}

/// One line of a list of files.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct FolderRow {
    /// Where it is, absolute on its device. A line that says something of a
    /// folder has the folder's.
    pub path: String,
    /// Its name; folders that hold nothing but the next one are one line,
    /// named together: "main/kotlin/app". Empty for a line about a folder.
    pub name: String,
    /// How many folders of the list it is inside.
    pub depth: u32,
    pub of: FolderRowOf,
    /// Git ignores it.
    pub ignored: bool,
    /// A folder that is the top of a repository.
    pub repository: bool,
    /// The agent changed it: the lines added and removed. Both are zero for
    /// a binary file.
    #[uniffi(default = None)]
    pub changed: Option<LinesChanged>,
    /// A closed folder that holds something the agent changed.
    pub changed_inside: bool,
}

/// How many lines of a file were added and removed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct LinesChanged {
    pub added: u32,
    pub removed: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum FolderRowOf {
    File {
        size: u64,
    },
    Folder {
        open: bool,
    },
    /// Neither: a socket, a device, or a link that leads nowhere.
    Other,
    /// The folder above is being read.
    Loading,
    /// The folder above holds nothing.
    Empty,
    /// The folder above holds more than is listed.
    Cut,
    /// The folder above can't be listed.
    Problem {
        problem: FilesProblem,
    },
}

/// One part of a path, and where it leads.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct FileCrumb {
    /// "~" for the home folder, "/" for a disk's top.
    pub name: String,
    pub path: String,
}

/// The folders below one, each open one's contents under it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct FileTree {
    /// The folder at the top, which has no row of its own; empty until its
    /// device has said where it is.
    pub root: String,
    /// Its name, "~" for the home folder.
    pub name: String,
    /// `root`, with the home folder as "~" where that is known.
    pub shown: String,
    /// The files are a repository's: names and text are found in all of it.
    /// Elsewhere a search narrows the rows listed.
    pub repository: bool,
    pub rows: Vec<FolderRow>,
}

/// One folder on a page of its own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct FolderPage {
    /// As it was asked for.
    pub asked: String,
    pub path: String,
    pub name: String,
    pub shown: String,
    pub crumbs: Vec<FileCrumb>,
    pub repository: bool,
    /// What it holds, none of it open.
    pub rows: Vec<FolderRow>,
}

/// What a search of the files shows.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct FilesFound {
    pub words: String,
    /// The files whose names match, nearest first. With no words, the ones
    /// the agent changed.
    pub files: Vec<FoundFile>,
    /// How many match by name, at most [`ui_format::MOST_NAMES`].
    pub files_total: u32,
    pub files_more: bool,
    /// With no words, the files opened before, the last first.
    pub lately: Vec<FoundFile>,
    /// The lines holding the words, by file, as the device found them.
    pub text: Vec<FoundText>,
    pub lines_total: u32,
    /// The device stopped at its limit.
    pub lines_more: bool,
    /// The names are on their way, or the device is still looking.
    pub searching: bool,
    #[uniffi(default = None)]
    pub problem: Option<FilesProblem>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct FoundFile {
    pub path: String,
    /// A folder, found only outside a repository.
    pub folder: bool,
    pub name: Vec<FoundRun>,
    /// The folders it is in, from the top of what was searched.
    pub place: Vec<FoundRun>,
    #[uniffi(default = None)]
    pub changed: Option<LinesChanged>,
}

/// The lines found in one file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct FoundText {
    pub path: String,
    pub name: String,
    pub place: String,
    pub lines: Vec<FoundTextLine>,
    /// How many more were found than `lines` has.
    pub more: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct FoundTextLine {
    pub line: u32,
    pub runs: Vec<FoundRun>,
}

/// Where a file differs from what the agent started on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct FileMarks {
    pub path: String,
    /// None when the agent has not changed it.
    #[uniffi(default = None)]
    pub changed: Option<LinesChanged>,
    pub lines: Vec<MarkedLines>,
}

/// Changed lines one after another.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct MarkedLines {
    /// The first, from 1. With `count` zero, lines were only removed, before
    /// this one.
    pub start: u32,
    pub count: u32,
    pub removed: u32,
}

/// The folders offered for a new agent to start in.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct FolderChoices {
    /// What was typed.
    pub words: String,
    /// The folder being looked in, with the home folder as "~": by walking
    /// there, or by typing its path.
    #[uniffi(default = None)]
    pub inside: Option<FileCrumb>,
    /// The folder above it, while walking below home.
    #[uniffi(default = None)]
    pub above: Option<String>,
    /// The repositories kept on the device; with words or a folder looked
    /// in, whatever matches.
    pub folders: Vec<FolderChoice>,
    /// Where agents started lately; only before anything is typed.
    pub recent: Vec<FolderChoice>,
    /// The folder that can be taken as it stands: the one walked to, or
    /// typed in full.
    #[uniffi(default = None)]
    pub take: Option<FolderChoice>,
    /// The path typed leads nowhere.
    #[uniffi(default = None)]
    pub missing: Option<String>,
    #[uniffi(default = None)]
    pub problem: Option<FilesProblem>,
    pub loading: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct FolderChoice {
    pub path: String,
    /// `path`, with the home folder as "~" where that is known.
    pub shown: String,
    pub name: Vec<FoundRun>,
    /// Pressing it takes it: a repository, or a folder used before. Any
    /// other opens.
    pub takes: bool,
    /// Inside a repository, where an agent can have a workspace of its own.
    pub in_repository: bool,
    /// How it is marked, for one that `takes`.
    #[uniffi(default = None)]
    pub mark: Option<Repository>,
}

/// What has moved since a client last took it; a part that has not is
/// absent or empty.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct FilesDelta {
    #[uniffi(default = None)]
    pub tree: Option<FileTree>,
    pub folders: Vec<FolderPage>,
    #[uniffi(default = None)]
    pub found: Option<FilesFound>,
    pub marks: Vec<FileMarks>,
    #[uniffi(default = None)]
    pub choices: Option<FolderChoices>,
}

/// A folder as its device last answered for it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Listed {
    pub answer: Option<ListFolderResponse>,
    pub problem: Option<FilesProblem>,
    /// Being asked for, again or for the first time.
    pub asking: bool,
}

/// The folders of one device, as far as they were looked into.
#[derive(Clone, Debug, Default)]
pub struct Folders {
    /// By canonical path.
    pub listed: BTreeMap<String, Listed>,
    /// The folders open in the tree.
    pub open: BTreeSet<String>,
    /// The top of the repository the agent works in, whose changes these
    /// are.
    pub repository: Option<String>,
    /// What the agent changed, from the top of the repository.
    pub changes: BTreeMap<String, LinesChanged>,
    /// The device's home folder, once it said where that is.
    pub home: Option<String>,
}

impl Folders {
    /// The tree below `root`.
    pub fn tree(&self, root: &str) -> FileTree {
        let mut rows = Vec::new();
        self.rows(root, 0, true, &mut rows);
        FileTree {
            root: root.to_owned(),
            name: self.name(root),
            shown: self.shown(root),
            repository: self.repository_of(root).is_some(),
            rows,
        }
    }

    /// The folder asked for as `asked`, which is at `path`.
    pub fn page(&self, asked: &str, path: &str) -> FolderPage {
        let mut rows = Vec::new();
        self.rows(path, 0, false, &mut rows);
        FolderPage {
            asked: asked.to_owned(),
            path: path.to_owned(),
            name: self.name(path),
            shown: self.shown(path),
            crumbs: self.crumbs(path, self.repository_of(path)),
            repository: self.repository_of(path).is_some(),
            rows,
        }
    }

    fn rows(&self, folder: &str, depth: u32, opened: bool, rows: &mut Vec<FolderRow>) {
        let note = |of| FolderRow {
            path: folder.to_owned(),
            name: String::new(),
            depth,
            of,
            ignored: false,
            repository: false,
            changed: None,
            changed_inside: false,
        };
        let listed = self.listed.get(folder);
        if let Some(problem) = listed.and_then(|listed| listed.problem.clone()) {
            return rows.push(note(FolderRowOf::Problem { problem }));
        }
        let Some(answer) = listed.and_then(|listed| listed.answer.as_ref()) else {
            return rows.push(note(FolderRowOf::Loading));
        };
        let before = rows.len();
        let entries = || answer.entries.iter().filter(|entry| entry.name != ".git");
        let (folders, files): (Vec<_>, Vec<_>) =
            entries().partition(|entry| entry.kind() == FolderEntryKind::Folder);
        for entry in folders.into_iter().chain(files) {
            let path = child(folder, &entry.name);
            let open = opened && self.open.contains(&path);
            let changed = (self.relative(&path)).and_then(|from| self.changes.get(&from));
            rows.push(FolderRow {
                name: entry.name.clone(),
                depth,
                of: kind(entry, open),
                ignored: entry.ignored,
                repository: entry.repository,
                changed: changed.copied(),
                changed_inside: !open && self.changed_inside(entry, &path),
                path: path.clone(),
            });
            if open {
                self.rows(&path, depth + 1, true, rows);
            }
        }
        if answer.cut {
            rows.push(note(FolderRowOf::Cut));
        } else if rows.len() == before {
            rows.push(note(FolderRowOf::Empty));
        }
    }

    fn changed_inside(&self, entry: &FolderEntry, path: &str) -> bool {
        if entry.kind() != FolderEntryKind::Folder || self.changes.is_empty() {
            return false;
        }
        let Some(below) = self.relative(path).map(|path| path + "/") else {
            return false;
        };
        let mut from = self.changes.range(below.clone()..);
        from.next()
            .is_some_and(|(path, _)| path.starts_with(&below))
    }

    /// `path` from the top of the agent's repository, when it is in it.
    pub fn relative(&self, path: &str) -> Option<String> {
        below(self.repository.as_deref()?, path)
    }

    /// Whether `folder` is in a repository, where its listing or its
    /// parent's says.
    pub fn in_repository(&self, folder: &str) -> Option<bool> {
        let answer = |path: &str| self.listed.get(path)?.answer.as_ref();
        if let Some(answer) = answer(folder) {
            return Some(answer.repository.is_some());
        }
        let (parent, name) = folder.rsplit_once('/')?;
        let parent = answer(if parent.is_empty() { "/" } else { parent })?;
        let top = parent
            .entries
            .iter()
            .any(|entry| entry.name == name && entry.repository);
        Some(top || parent.repository.is_some())
    }

    /// The top of the repository `folder` is in, where that was answered.
    pub fn repository_of(&self, folder: &str) -> Option<&str> {
        match self.listed.get(folder).and_then(|it| it.answer.as_ref()) {
            Some(answer) => answer.repository.as_deref(),
            None => self
                .repository
                .as_deref()
                .filter(|top| *top == folder || below(top, folder).is_some()),
        }
    }

    /// The parts of `path`: from the top of `repository` when it has one,
    /// else from home, else from the disk's top.
    pub fn crumbs(&self, path: &str, repository: Option<&str>) -> Vec<FileCrumb> {
        let within = |top: &&str| *top == path || below(top, path).is_some();
        let top = repository
            .filter(within)
            .or(self.home.as_deref().filter(within))
            .unwrap_or_else(|| disk(path));
        let mut at = top.to_owned();
        let mut crumbs = vec![FileCrumb {
            name: self.name(top),
            path: at.clone(),
        }];
        for part in below(top, path).iter().flat_map(|rest| rest.split('/')) {
            at = child(&at, part);
            crumbs.push(FileCrumb {
                name: part.to_owned(),
                path: at.clone(),
            });
        }
        crumbs
    }

    /// `path`'s last part; "~" for home, and a disk's top as it is written.
    pub fn name(&self, path: &str) -> String {
        if self.home.as_deref() == Some(path) {
            return "~".to_owned();
        }
        match path.rsplit(['/', '\\']).next() {
            Some(name) if !name.is_empty() => name.to_owned(),
            _ => path.to_owned(),
        }
    }

    /// `path` with the home folder as "~".
    pub fn shown(&self, path: &str) -> String {
        match &self.home {
            Some(home) if home == path => "~".to_owned(),
            Some(home) => {
                below(home, path).map_or_else(|| path.to_owned(), |rest| format!("~/{rest}"))
            }
            None => path.to_owned(),
        }
    }

    /// The folder entry on the way from the listed `folder` to `path`, or
    /// the one `path` is a part of where folders are listed as one line.
    pub fn towards(&self, folder: &str, path: &str) -> Option<String> {
        let answer = self.listed.get(folder)?.answer.as_ref()?;
        answer
            .entries
            .iter()
            .filter(|entry| entry.kind() == FolderEntryKind::Folder)
            .map(|entry| child(folder, &entry.name))
            .find(|at| at == path || below(at, path).is_some() || below(path, at).is_some())
    }

    /// The files the agent changed, for a search to offer before anything
    /// is typed.
    pub fn changed(&self) -> Vec<FoundFile> {
        let Some(top) = &self.repository else {
            return Vec::new();
        };
        (self.changes.keys())
            .map(|path| self.found_file(&child(top, path)))
            .collect()
    }

    /// `path` as a search lists it, nothing in it lit.
    pub fn found_file(&self, path: &str) -> FoundFile {
        let from = self.relative(path);
        let shown = from.clone().unwrap_or_else(|| self.shown(path));
        let (place, name) = split(&shown);
        FoundFile {
            path: path.to_owned(),
            folder: false,
            name: plain(name),
            place: plain(place),
            changed: from.and_then(|from| self.changes.get(&from)).copied(),
        }
    }

    /// The files of the repository at `top` whose names match `words`, at
    /// most `most` of them, and how many do.
    pub fn find(
        &self,
        top: &str,
        names: &Names,
        words: &str,
        most: usize,
    ) -> (Vec<FoundFile>, usize) {
        let ours = self.repository.as_deref() == Some(top);
        let changed = |path: &str| ours.then(|| self.changes.get(path)).flatten().copied();
        let found = names.find(
            words,
            |path| changed(path).is_some(),
            ui_format::MOST_NAMES + 1,
        );
        let total = found.len();
        let files = (found.into_iter().take(most))
            .map(|FoundName { path, name, folder }| FoundFile {
                changed: changed(&path),
                path: child(top, &path),
                folder: false,
                name,
                place: folder,
            })
            .collect();
        (files, total)
    }

    /// The rows listed below `root` whose names match `words`: what there
    /// is to search outside a repository.
    pub fn filter(&self, root: &str, words: &str) -> Vec<FoundFile> {
        let mut rows = Vec::new();
        self.rows(root, 0, true, &mut rows);
        let mut folders = BTreeSet::new();
        let names = Names::new(
            (rows.iter())
                .filter(|row| !row.name.is_empty())
                .filter_map(|row| {
                    let from = below(root, &row.path)?;
                    if matches!(row.of, FolderRowOf::Folder { .. }) {
                        folders.insert(from.clone());
                    }
                    Some(from)
                })
                .collect(),
        );
        names
            .find(words, |_| false, ui_format::MOST_NAMES)
            .into_iter()
            .map(|FoundName { path, name, folder }| FoundFile {
                folder: folders.contains(&path),
                path: child(root, &path),
                name,
                place: folder,
                changed: None,
            })
            .collect()
    }

    /// The folders in `folder` whose names start with `start`, as choices.
    /// Those named with a dot only when asked for with one.
    pub fn choices(&self, folder: &str, start: &str) -> Vec<FolderChoice> {
        let Some(answer) = self.listed.get(folder).and_then(|it| it.answer.as_ref()) else {
            return Vec::new();
        };
        let start = start.to_lowercase();
        (answer.entries.iter())
            .filter(|entry| entry.kind() == FolderEntryKind::Folder)
            .filter(|entry| start.starts_with('.') || !entry.name.starts_with('.'))
            .filter(|entry| entry.name.to_lowercase().starts_with(&start))
            .map(|entry| {
                let path = child(folder, &entry.name);
                FolderChoice {
                    shown: self.shown(&path),
                    name: plain(&entry.name),
                    takes: entry.repository,
                    in_repository: entry.repository || answer.repository.is_some(),
                    mark: entry
                        .repository
                        .then(|| Repository::of(None, &path))
                        .flatten(),
                    path,
                }
            })
            .collect()
    }

    /// `folder` itself as a choice to take.
    pub fn taking(&self, folder: &str) -> FolderChoice {
        let top = self.repository_of(folder);
        FolderChoice {
            path: folder.to_owned(),
            shown: self.shown(folder),
            name: plain(&self.name(folder)),
            takes: true,
            in_repository: top.is_some(),
            mark: top.and_then(|_| Repository::of(None, folder)),
        }
    }
}

/// A folder a device offers among those used there, as a choice; `shown` is
/// what was searched when words matched it.
pub fn used_folder(folder: &wire::Folder, home: Option<&str>) -> FolderChoice {
    let folders = Folders {
        home: home.map(str::to_owned),
        ..Folders::default()
    };
    FolderChoice {
        path: folder.path.clone(),
        shown: folders.shown(&folder.path),
        name: plain(&folder.name),
        takes: true,
        in_repository: folder.checkout.is_some(),
        mark: Repository::of_checkout(folder.checkout.as_ref(), &folder.path),
    }
}

/// The used folders matching `words`, nearest first: by name, letters in
/// order, or by any part of the path as it is shown.
pub fn find_used(used: Vec<FolderChoice>, words: &str) -> Vec<FolderChoice> {
    let names = Names::new(used.iter().map(|folder| folder.shown.clone()).collect());
    let mut by_path: BTreeMap<String, FolderChoice> = (used
        .into_iter()
        .map(|folder| (folder.shown.clone(), folder)))
    .collect();
    names
        .find(words, |_| false, ui_format::MOST_NAMES)
        .into_iter()
        .filter_map(|found| {
            let folder = by_path.remove(&found.path)?;
            Some(FolderChoice {
                name: found.name,
                ..folder
            })
        })
        .collect()
}

/// What of typed words is a path to complete: the folder it is in, and the
/// start of a name there. None for words to search by.
pub fn typed_path(words: &str) -> Option<(String, String)> {
    let words = words.trim_start();
    let drive = words.as_bytes().get(1) == Some(&b':');
    if !words.starts_with(['/', '~', '\\']) && !drive {
        return None;
    }
    match words.rfind(['/', '\\']) {
        None if drive => Some((format!("{words}\\"), String::new())),
        None => Some(("~".to_owned(), String::new())),
        Some(0) => Some(("/".to_owned(), words[1..].to_owned())),
        Some(at) => {
            let mut folder = words[..at].to_owned();
            if folder.ends_with(':') {
                folder.push('\\');
            }
            Some((folder, words[at + 1..].to_owned()))
        }
    }
}

/// The lines of one file a search shows, at most `most`.
pub fn found_text(file: &FoundFile, matches: &[wire::TextMatch], most: usize) -> FoundText {
    let text = |runs: &[FoundRun]| runs.iter().map(|run| run.text.as_str()).collect();
    FoundText {
        path: file.path.clone(),
        name: text(&file.name),
        place: text(&file.place),
        lines: (matches.iter().take(most))
            .map(|found| FoundTextLine {
                line: found.line,
                runs: found_line(&found.text, found.start as usize..found.end as usize),
            })
            .collect(),
        more: matches.len().saturating_sub(most) as u32,
    }
}

/// A file, and lines of it, as a message names them, and what a chat makes a
/// link of.
#[uniffi::export]
pub fn file_reference(path: &str, first: Option<u32>, last: Option<u32>) -> String {
    let lines = match (first, last) {
        (Some(first), Some(last)) if last > first => format!(":{first}-{last}"),
        (Some(first), _) => format!(":{first}"),
        _ => String::new(),
    };
    match path.contains(char::is_whitespace) {
        true => format!("`{path}{lines}`"),
        false => format!("{path}{lines}"),
    }
}

/// `name`, which can be several joined with "/", in `folder`.
pub fn child(folder: &str, name: &str) -> String {
    let path = file_path(folder, name);
    match windows(folder) {
        true => path.replace('/', "\\"),
        false => path,
    }
}

/// The folder `path` is in; a disk's top is in itself.
pub fn parent(path: &str) -> String {
    let top = disk(path);
    match path.trim_end_matches(['/', '\\']).rfind(['/', '\\']) {
        Some(at) if at >= top.len() => path[..at].to_owned(),
        _ => top.to_owned(),
    }
}

/// What of `path` is below `top`, its parts between "/"s; None for `top`
/// itself and anything outside it.
pub fn below(top: &str, path: &str) -> Option<String> {
    let rest = path.strip_prefix(top)?;
    let rest = match top.ends_with(['/', '\\']) {
        true => rest,
        false => rest.strip_prefix(['/', '\\'])?,
    };
    match rest.is_empty() {
        true => None,
        false if windows(top) => Some(rest.replace('\\', "/")),
        false => Some(rest.to_owned()),
    }
}

fn windows(path: &str) -> bool {
    path.starts_with("\\\\") || path.as_bytes().get(1) == Some(&b':')
}

/// The top of the disk `path` is on.
fn disk(path: &str) -> &str {
    match windows(path) {
        true => &path[..path[2..].find('\\').map_or(path.len(), |at| at + 3)],
        false => "/",
    }
}

fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}

fn plain(text: &str) -> Vec<FoundRun> {
    match text.is_empty() {
        true => Vec::new(),
        false => vec![FoundRun {
            text: text.to_owned(),
            lit: false,
        }],
    }
}

fn kind(entry: &FolderEntry, open: bool) -> FolderRowOf {
    match entry.kind() {
        FolderEntryKind::Folder => FolderRowOf::Folder { open },
        FolderEntryKind::File => FolderRowOf::File { size: entry.size },
        FolderEntryKind::Other | FolderEntryKind::Unspecified => FolderRowOf::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str) -> FolderEntry {
        let kind = match name.strip_suffix('/') {
            Some(_) => FolderEntryKind::Folder,
            None => FolderEntryKind::File,
        };
        FolderEntry {
            name: name.trim_end_matches('/').to_owned(),
            kind: kind as i32,
            ..FolderEntry::default()
        }
    }

    fn folders(listed: &[(&str, &[&str])]) -> Folders {
        let mut folders = Folders {
            repository: Some("/home/ada/amux".into()),
            home: Some("/home/ada".into()),
            ..Folders::default()
        };
        for (path, names) in listed {
            let answer = ListFolderResponse {
                path: path.to_string(),
                entries: names.iter().map(|name| entry(name)).collect(),
                cut: false,
                repository: path
                    .starts_with("/home/ada/amux")
                    .then(|| "/home/ada/amux".into()),
            };
            folders.listed.insert(
                path.to_string(),
                Listed {
                    answer: Some(answer),
                    ..Listed::default()
                },
            );
        }
        folders
    }

    fn drawn(rows: &[FolderRow]) -> Vec<String> {
        rows.iter()
            .map(|row| {
                let mark = match &row.of {
                    FolderRowOf::Folder { open: true } => "v ",
                    FolderRowOf::Folder { open: false } => "> ",
                    FolderRowOf::File { .. } | FolderRowOf::Other => "",
                    other => return format!("{:?}", other),
                };
                let changed = match (row.changed, row.changed_inside) {
                    (Some(lines), _) => format!(" +{} -{}", lines.added, lines.removed),
                    (None, true) => " *".to_owned(),
                    (None, false) => String::new(),
                };
                format!(
                    "{}{mark}{}{changed}",
                    "  ".repeat(row.depth as usize),
                    row.name
                )
            })
            .collect()
    }

    const TOP: &str = "/home/ada/amux";

    #[test]
    fn folders_come_first_and_an_open_ones_contents_under_it() {
        let mut folders = folders(&[
            (TOP, &[".git/", "Cargo.toml", "crates/ui-view/", "docs/"]),
            ("/home/ada/amux/crates/ui-view", &["lib.rs", "src/"]),
        ]);
        folders.open.insert("/home/ada/amux/crates/ui-view".into());
        folders.open.insert("/home/ada/amux/docs".into());
        let lines = |added, removed| LinesChanged { added, removed };
        folders
            .changes
            .insert("crates/ui-view/src/a.rs".into(), lines(2, 1));
        folders.changes.insert("Cargo.toml".into(), lines(1, 0));
        let tree = folders.tree(TOP);
        assert_eq!(
            (tree.name.as_str(), tree.shown.as_str()),
            ("amux", "~/amux")
        );
        assert!(tree.repository);
        assert_eq!(
            drawn(&tree.rows),
            [
                "v crates/ui-view",
                "  > src *",
                "  lib.rs",
                "v docs",
                "Loading",
                "Cargo.toml +1 -0"
            ]
        );
        // The same folder on a page of its own has nothing open.
        let page = folders.page(TOP, TOP);
        assert_eq!(
            drawn(&page.rows),
            ["> crates/ui-view *", "> docs", "Cargo.toml +1 -0"]
        );
    }

    #[test]
    fn a_folder_that_cannot_be_shown_says_why_in_its_place() {
        let mut folders = folders(&[(TOP, &["docs/", "empty/"]), ("/home/ada/amux/empty", &[])]);
        folders.listed.insert(
            "/home/ada/amux/docs".into(),
            Listed {
                problem: Some(FilesProblem::NotAllowed),
                ..Listed::default()
            },
        );
        folders.open.insert("/home/ada/amux/docs".into());
        folders.open.insert("/home/ada/amux/empty".into());
        assert_eq!(
            drawn(&folders.tree(TOP).rows),
            [
                "v docs",
                "Problem { problem: NotAllowed }",
                "v empty",
                "Empty"
            ]
        );
    }

    #[test]
    fn a_path_starts_at_its_repository_then_home_then_the_disk() {
        let folders = folders(&[]);
        let crumbs = |path: &str, repository| -> Vec<(String, String)> {
            (folders.crumbs(path, repository).into_iter())
                .map(|crumb| (crumb.name, crumb.path))
                .collect()
        };
        let pairs = |pairs: &[(&str, &str)]| -> Vec<(String, String)> {
            (pairs.iter())
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .collect()
        };
        assert_eq!(
            crumbs("/home/ada/amux/docs/a.md", Some(TOP)),
            pairs(&[
                ("amux", TOP),
                ("docs", "/home/ada/amux/docs"),
                ("a.md", "/home/ada/amux/docs/a.md")
            ])
        );
        assert_eq!(
            crumbs("/home/ada/logs", None),
            pairs(&[("~", "/home/ada"), ("logs", "/home/ada/logs")])
        );
        assert_eq!(
            crumbs("/etc/hosts", None),
            pairs(&[("/", "/"), ("etc", "/etc"), ("hosts", "/etc/hosts")])
        );
        assert_eq!(
            crumbs("C:\\app\\a.rs", None),
            pairs(&[
                ("C:\\", "C:\\"),
                ("app", "C:\\app"),
                ("a.rs", "C:\\app\\a.rs")
            ])
        );
        assert_eq!(parent("/etc/hosts"), "/etc");
        assert_eq!(parent("/etc"), "/");
        assert_eq!(parent("/"), "/");
        assert_eq!(parent("C:\\app"), "C:\\");
    }

    #[test]
    fn a_folder_on_the_way_is_found_where_several_are_one_line() {
        let folders = folders(&[(TOP, &["app/src/main/", "docs/", "a.rs"])]);
        let towards = |path: &str| folders.towards(TOP, &child(TOP, path));
        assert_eq!(
            towards("app/src/main/java/a.kt").as_deref(),
            Some("/home/ada/amux/app/src/main")
        );
        assert_eq!(
            towards("app/src").as_deref(),
            Some("/home/ada/amux/app/src/main")
        );
        assert_eq!(towards("a.rs"), None);
        assert_eq!(towards("gone/b.rs"), None);
    }

    #[test]
    fn outside_a_repository_the_rows_listed_are_searched() {
        let mut folders = folders(&[
            ("/home/ada", &["logs/", "notes.txt"]),
            ("/home/ada/logs", &["relay.log"]),
        ]);
        let found = |folders: &Folders, words: &str| -> Vec<(String, bool)> {
            (folders.filter("/home/ada", words).into_iter())
                .map(|found| (found.path, found.folder))
                .collect()
        };
        assert_eq!(found(&folders, "log"), [("/home/ada/logs".into(), true)]);
        folders.open.insert("/home/ada/logs".into());
        assert_eq!(
            found(&folders, "relay"),
            [("/home/ada/logs/relay.log".into(), false)]
        );
    }

    #[test]
    fn a_typed_path_is_completed_from_its_last_slash() {
        let typed = |words: &str| typed_path(words).map(|(a, b)| format!("{a}|{b}"));
        assert_eq!(typed("amux"), None);
        assert_eq!(typed("~").as_deref(), Some("~|"));
        assert_eq!(typed("~/").as_deref(), Some("~|"));
        assert_eq!(typed("~/src/am").as_deref(), Some("~/src|am"));
        assert_eq!(typed("/").as_deref(), Some("/|"));
        assert_eq!(typed("/et").as_deref(), Some("/|et"));
        assert_eq!(typed("C:").as_deref(), Some("C:\\|"));
        assert_eq!(typed("C:\\app\\s").as_deref(), Some("C:\\app|s"));
    }

    #[test]
    fn choices_are_folders_by_the_start_of_their_names() {
        let mut folders = folders(&[("/home/ada", &[".config/", "src/", "Scratch/", "s.txt"])]);
        let answer = folders.listed.get_mut("/home/ada").unwrap().answer.as_mut();
        answer.unwrap().entries[1].repository = true;
        let names = |start: &str| -> Vec<(String, bool)> {
            (folders.choices("/home/ada", start).into_iter())
                .map(|choice| (choice.shown, choice.takes))
                .collect()
        };
        assert_eq!(
            names("s"),
            [("~/src".into(), true), ("~/Scratch".into(), false)]
        );
        assert_eq!(
            names(""),
            [("~/src".into(), true), ("~/Scratch".into(), false)]
        );
        assert_eq!(names(".c"), [("~/.config".into(), false)]);
    }

    #[test]
    fn a_reference_names_the_lines_and_keeps_a_path_with_spaces_whole() {
        assert_eq!(file_reference("src/a.rs", None, None), "src/a.rs");
        assert_eq!(file_reference("src/a.rs", Some(4), Some(4)), "src/a.rs:4");
        assert_eq!(file_reference("src/a.rs", Some(4), Some(9)), "src/a.rs:4-9");
        assert_eq!(file_reference("a b.md", Some(2), None), "`a b.md:2`");
    }
}
