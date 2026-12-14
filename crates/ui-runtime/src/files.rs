//! Files on a device, as a client's Files pages look through them.
//!
//! One [`Files`] is one client's look at one device: its folders as they
//! were listed, the file names of a repository, a search under way, and the
//! folders offered to a new agent. Names are matched here, so a keystroke
//! never waits on the device; only a folder not yet looked into, the names
//! the first time, text and files themselves are asked for.
//!
//! Nothing is watched. The folders are read when they are first shown,
//! again when the agent's changes move, and when the person asks.

use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;

use client::{FileRead, HostFiles, RpcError};
use futures_util::future::join_all;
use tokio::io::AsyncWriteExt as _;
use tokio::sync::{oneshot, watch};
use tokio::task::JoinHandle;
use ui_state::AgentKey;
use ui_view::{
    FileCrumb, FileLink, FileMarks, FilePage, FilesDelta, FilesFound, FilesProblem, FolderChoices,
    Folders, LinesChanged, Listed, MOST_NAMES, MarkedLines, Names,
};
use wire::{FileHead, TextMatch};

use crate::Fleet;
use crate::fleet::Inner;

/// The most of a text file a page shows. A longer one is cut here, and says
/// so: it is data more than reading.
const MOST_TEXT: usize = 8 << 20;

/// The largest picture a page draws.
const MOST_PICTURE: usize = 64 << 20;

/// How long the words stand still before the device looks for them as text.
const TYPING: Duration = Duration::from_millis(250);

/// The fewest letters worth looking for as text.
const LEAST_TEXT: usize = 3;

/// The names shown above the lines found, when there can be any.
const NAMES_OVER_TEXT: usize = 5;

/// The lines of one file shown until more are asked for.
const LINES_OF_FILE: usize = 4;

/// How many of the files opened before are offered.
const LATELY: usize = 6;

/// How many folder pages are kept current: as deep as a person goes back.
const PAGES: usize = 24;

/// What was read of a file.
pub struct Drawn {
    pub head: FileHead,
    pub bytes: Vec<u8>,
    /// The file holds more.
    pub cut: bool,
}

/// Reads as much of the file at `path` as a page can draw: a picture whole,
/// the start of a very long text, and no more than the first piece of
/// anything else, whose host stops reading there.
pub async fn read_drawn(files: &HostFiles, path: &str) -> Result<Drawn, RpcError> {
    let mut read = files.read(path).await?;
    let first = read.next().await?.unwrap_or_default();
    let most = match ui_view::drawn_as(&first) {
        ui_view::DrawnAs::Picture if read.head.size <= MOST_PICTURE as u64 => MOST_PICTURE,
        ui_view::DrawnAs::Text => MOST_TEXT,
        _ => 0,
    };
    take(read, first, most).await
}

/// Reads the file at `path` up to `most` bytes of it.
pub async fn read_up_to(files: &HostFiles, path: &str, most: usize) -> Result<Drawn, RpcError> {
    take(files.read(path).await?, Vec::new(), most).await
}

async fn take(mut read: FileRead, mut bytes: Vec<u8>, most: usize) -> Result<Drawn, RpcError> {
    let mut cut = most == 0 && (bytes.len() as u64) < read.head.size;
    while most > 0
        && let Some(more) = read.next().await?
    {
        bytes.extend(more);
        if bytes.len() > most {
            bytes.truncate(most);
            cut = true;
            break;
        }
    }
    Ok(Drawn {
        head: read.head,
        bytes,
        cut,
    })
}

/// One look through a device's files.
pub struct Files {
    me: Weak<Files>,
    fleet: Arc<Inner>,
    files: HostFiles,
    host: Vec<u8>,
    /// The agent whose folder is looked through and whose changes are
    /// marked; none for the device's own files.
    agent: Option<AgentKey>,
    /// The folder looked through first, as it was asked for.
    start: String,
    held: Mutex<Held>,
    moved: watch::Sender<()>,
    follower: Mutex<Option<JoinHandle<()>>>,
}

#[derive(Default)]
struct Held {
    folders: Folders,
    /// The canonical path of each folder asked for by another: "~", or
    /// through a link.
    canonical: HashMap<String, String>,
    /// Who waits for a folder being asked for.
    waiting: HashMap<String, Vec<oneshot::Sender<()>>>,
    /// The folder the tree shows; what it starts at once that is known.
    root: Option<String>,
    home_root: Option<String>,
    /// The folder whose page a search was begun on; none searches from the
    /// tree's top.
    searched: Option<String>,
    /// The folders shown on pages of their own, the last last.
    pages: Vec<String>,
    names: NamesHeld,
    /// The words searched for, while a search is open.
    words: Option<String>,
    text: Text,
    /// The files opened, the last first.
    lately: Vec<String>,
    choosing: Option<Choosing>,
    moved: Moved,
}

/// What a client has not taken since it moved.
#[derive(Default)]
struct Moved {
    tree: bool,
    folders: BTreeSet<String>,
    found: bool,
    choices: bool,
    marks: Vec<FileMarks>,
}

/// The names of the repository's files.
#[derive(Default)]
struct NamesHeld {
    names: Names,
    asking: bool,
    /// Never read, or the agent changed files since.
    stale: bool,
    problem: Option<FilesProblem>,
}

/// The lines a device found.
#[derive(Default)]
struct Text {
    /// By file, in the order they arrived.
    files: Vec<(String, Vec<TextMatch>)>,
    /// What the lines hold.
    words: String,
    more: bool,
    problem: Option<FilesProblem>,
    /// The files all of whose lines are shown.
    whole: BTreeSet<String>,
    task: Option<JoinHandle<()>>,
}

/// A new agent's folder being chosen.
#[derive(Clone, Default)]
struct Choosing {
    words: String,
    /// The folder walked to.
    inside: Option<String>,
}

/// Why a folder is asked for again.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ask {
    /// Only if it was never listed, or failed.
    Missing,
    Again,
}

impl Fleet {
    /// Looks through the files of `agent`'s folder, with its changes
    /// marked; or with no agent those of the device `host`, from its home.
    pub fn files(&self, host: &[u8], agent: Option<&AgentKey>) -> Arc<Files> {
        let fleet = self.inner.clone();
        let start = agent
            .and_then(|agent| Some(fleet.model().state.agent(agent)?.folder.clone()))
            .unwrap_or_else(|| "~".to_owned());
        let files = Arc::new_cyclic(|me| Files {
            me: me.clone(),
            files: fleet.client().host(host).files(),
            fleet,
            host: host.to_vec(),
            agent: agent.cloned(),
            start,
            held: Mutex::default(),
            moved: watch::channel(()).0,
            follower: Mutex::default(),
        });
        files.held().names.stale = true;
        // Read now, so what moves from here on is followed however late the
        // follower first runs.
        let seen = files.seen();
        let follower = tokio::spawn(follow(files.me.clone(), self.changed(), seen));
        *files.follower.lock().unwrap_or_else(|p| p.into_inner()) = Some(follower);
        files
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        let follower = self.follower.get_mut().unwrap_or_else(|p| p.into_inner());
        let text = &mut self.held.get_mut().unwrap_or_else(|p| p.into_inner()).text;
        for task in [follower.take(), text.task.take()].into_iter().flatten() {
            task.abort();
        }
    }
}

impl Files {
    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Says what moved, and that it did.
    fn mark(&self, moved: impl FnOnce(&mut Moved)) {
        moved(&mut self.held().moved);
        self.moved.send_replace(());
    }

    /// Runs `work` beside the caller, for as long as this look lasts.
    fn spawn<F>(&self, work: impl FnOnce(Arc<Files>) -> F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        if let Some(me) = self.me.upgrade() {
            tokio::spawn(work(me));
        }
    }

    /// Marked whenever something moved; [`Self::take`] says what.
    pub fn changed(&self) -> watch::Receiver<()> {
        self.moved.subscribe()
    }

    /// The device the files are on.
    pub fn host(&self) -> &[u8] {
        &self.host
    }

    pub fn agent(&self) -> Option<&AgentKey> {
        self.agent.as_ref()
    }

    /// What moved since it was last taken, as it is now.
    pub fn take(&self) -> FilesDelta {
        let mut held = self.held();
        let moved = std::mem::take(&mut held.moved);
        FilesDelta {
            tree: moved.tree.then(|| held.tree()),
            folders: (moved.folders.iter())
                .filter(|asked| held.pages.contains(asked))
                .filter_map(|asked| Some(held.folders.page(asked, held.place(asked)?)))
                .collect(),
            found: (moved.found && held.words.is_some()).then(|| held.found()),
            marks: moved.marks,
            choices: (moved.choices && held.choosing.is_some()).then(|| {
                let home = held.folders.home.as_deref();
                let used = self.used(home);
                held.choices(used)
            }),
        }
    }

    /// Lists the folder the look starts at, for the tree, and answers once
    /// the repository it is in is known: which folders are open in the tree
    /// and what the agent changed come after.
    pub async fn begin(&self) {
        if self.held().home_root.is_some() {
            return;
        }
        self.mark(|moved| moved.tree = true);
        let path = self.list(&self.start, Ask::Missing).await;
        let repository = {
            let mut held = self.held();
            let repository = held.folders.repository_of(&path).map(str::to_owned);
            let root = repository.clone().unwrap_or_else(|| path.clone());
            if self.agent.is_some() {
                held.folders.repository = repository.clone();
            }
            held.root.get_or_insert_with(|| root.clone());
            // A failed look starts again at the next.
            let listed = held.folders.listed.get(&path);
            if listed.is_some_and(|listed| listed.answer.is_some()) {
                held.home_root = Some(root);
            }
            repository
        };
        self.mark(|moved| moved.tree = true);
        // A search opened before the repository was known had no names to
        // read and nothing to search the text of.
        let words = self.held().words.take();
        if let Some(words) = words {
            self.search(Some(&words));
        }
        if repository.is_none() && self.start != "~" {
            // Outside a repository a path is shown from home, which only the
            // device knows.
            self.list("~", Ask::Missing).await;
        }
        self.spawn(|files| async move {
            tokio::join!(files.reveal(&path), files.ask_changes(Vec::new()));
        });
    }

    /// Lists the folder `asked`, unless it is held and not wanted again,
    /// and answers its canonical path: `asked` itself where the device
    /// could not say.
    async fn list(&self, asked: &str, ask: Ask) -> String {
        let (path, wait) = {
            let mut held = self.held();
            let path = held.canonical.get(asked).cloned();
            let path = path.unwrap_or_else(|| asked.to_owned());
            let listed = held.folders.listed.entry(path.clone()).or_default();
            if listed.asking {
                let (done, wait) = oneshot::channel();
                held.waiting.entry(path.clone()).or_default().push(done);
                (path, Some(wait))
            } else if listed.answer.is_some() && ask == Ask::Missing {
                return path;
            } else {
                listed.asking = true;
                (path, None)
            }
        };
        if let Some(wait) = wait {
            let _ = wait.await;
            return self.held().canonical.get(asked).cloned().unwrap_or(path);
        }
        // The caller may go away while the device answers; who waits must
        // still hear.
        let asking = Asking {
            files: self,
            path: path.clone(),
        };
        let answer = self.files.list(&path).await;
        let mut held = self.held();
        let path = match answer {
            Ok(answer) => {
                let found = answer.path.clone();
                if found != path {
                    held.folders.listed.remove(&path);
                    held.canonical.insert(path, found.clone());
                }
                if asked == "~" {
                    held.folders.home = Some(found.clone());
                }
                held.canonical.insert(asked.to_owned(), found.clone());
                held.folders.listed.insert(
                    found.clone(),
                    Listed {
                        answer: Some(answer),
                        ..Listed::default()
                    },
                );
                found
            }
            Err(error) => {
                let listed = held.folders.listed.entry(path.clone()).or_default();
                listed.problem = Some(problem(&error, true));
                listed.answer = None;
                path
            }
        };
        drop(held);
        drop(asking);
        path
    }

    /// Opens the folder at `path` in the tree, or closes it.
    pub fn toggle(&self, path: &str) {
        let path = path.to_owned();
        let opened = {
            let mut held = self.held();
            let open = &mut held.folders.open;
            match open.remove(&path) {
                true => false,
                false => open.insert(path.clone()),
            }
        };
        self.mark(|moved| {
            moved.tree = true;
            moved.found = true;
        });
        if opened {
            self.spawn(|files| async move {
                files.list(&path, Ask::Missing).await;
            });
        }
    }

    /// Shows the folder at `path` in the tree, opened with those around it.
    /// One outside what the tree shows becomes its top.
    pub fn look(&self, path: &str) {
        let path = path.to_owned();
        {
            let mut held = self.held();
            let within = |top: &String| *top == path || ui_view::below(top, &path).is_some();
            let root = (held.home_root.clone().filter(within))
                .or(held.root.clone().filter(within))
                .unwrap_or_else(|| path.clone());
            held.root = Some(root);
        }
        self.mark(|moved| moved.tree = true);
        self.spawn(|files| async move {
            files.list(&path, Ask::Missing).await;
            files.reveal(&path).await;
        });
    }

    /// Opens the folders of the tree down to `path`, itself too when it is
    /// one.
    async fn reveal(&self, path: &str) {
        let Some(mut at) = self.held().root.clone() else {
            return;
        };
        while at != path {
            self.list(&at, Ask::Missing).await;
            let next = {
                let mut held = self.held();
                let Some(next) = held.folders.towards(&at, path) else {
                    break;
                };
                held.folders.open.insert(next.clone());
                next
            };
            self.mark(|moved| moved.tree = true);
            at = next;
            // The folder asked for is a part of this line.
            if ui_view::below(path, &at).is_some() {
                break;
            }
        }
        self.list(&at, Ask::Missing).await;
    }

    /// Shows the folder at `path` on a page of its own, which the changes
    /// carry from then on; with no path, the folder the tree shows.
    pub fn browse(&self, path: &str) {
        let path = path.to_owned();
        {
            let mut held = self.held();
            held.pages.retain(|page| *page != path);
            held.pages.push(path.clone());
            let extra = held.pages.len().saturating_sub(PAGES);
            held.pages.drain(..extra);
        }
        self.mark(|moved| moved.folders.extend([path.clone()]));
        self.spawn(|files| async move {
            if path.is_empty() {
                files.begin().await;
                files.mark(|moved| moved.folders.extend([path]));
            } else {
                files.list(&path, Ask::Missing).await;
            }
        });
    }

    /// Reads the folders, the changes and the names again. The file being
    /// read is its page's to read again.
    pub async fn refresh(&self) {
        {
            let mut held = self.held();
            held.names.stale = true;
        }
        if self.held().home_root.is_none() {
            self.begin().await;
        }
        self.relist().await;
        if self.held().words.is_some() {
            self.ask_names().await;
        }
    }

    /// Lists again every folder that shows, and what the agent changed.
    async fn relist(&self) {
        let shown: BTreeSet<String> = {
            let held = self.held();
            let pages = held.pages.iter().filter_map(|asked| held.place(asked));
            (held.root.iter())
                .chain(&held.folders.open)
                .map(String::as_str)
                .chain(pages)
                .filter(|path| held.folders.listed.contains_key(*path))
                .map(str::to_owned)
                .collect()
        };
        // A folder closed since is listed afresh when it opens again.
        (self.held().folders.listed).retain(|path, listed| shown.contains(path) || listed.asking);
        tokio::join!(
            join_all(shown.iter().map(|path| self.list(path, Ask::Again))),
            self.ask_changes(Vec::new())
        );
    }

    /// Asks what the agent changed, and which lines of `lines_of`, paths
    /// from the top of its repository.
    async fn ask_changes(&self, lines_of: Vec<String>) {
        let Some(agent) = &self.agent else { return };
        if self.held().folders.repository.is_none() {
            return;
        }
        let agent = self.fleet.client().agent(&crate::fleet::Keyed(agent));
        let Ok(answer) = agent.changes(None, lines_of.clone()).await else {
            return;
        };
        let mut held = self.held();
        let lines = |file: &wire::ChangedFile| LinesChanged {
            added: file.added,
            removed: file.removed,
        };
        // A deleted file has nowhere to be shown.
        let here = |file: &&wire::ChangedFile| file.status() != wire::FileStatus::Deleted;
        held.folders.changes = (answer.files.iter().filter(here))
            .map(|file| (file.path.clone(), lines(file)))
            .collect();
        let top = held.folders.repository.clone().unwrap_or_default();
        for path in lines_of {
            let file = answer.files.iter().find(|file| file.path == path);
            let marks = FileMarks {
                path: ui_view::child(&top, &path),
                changed: file.map(lines),
                lines: (file.iter().flat_map(|file| &file.changes))
                    .map(|of| MarkedLines {
                        start: of.start,
                        count: of.count,
                        removed: of.removed,
                    })
                    .collect(),
            };
            held.moved.marks.push(marks);
        }
        let pages = held.pages.clone();
        held.moved.folders.extend(pages);
        held.moved.tree = true;
        held.moved.found = true;
        drop(held);
        self.moved.send_replace(());
    }

    /// Reads the file `link` names, from the folder the look starts at when
    /// it says no more, and opens the tree down to it. Its changed lines
    /// come after, in the changes.
    pub async fn read(&self, link: &FileLink) -> Result<FilePage, FilesProblem> {
        let path = ui_view::file_path(&self.start, &link.path);
        let first = async {
            if self.agent.is_some() {
                // The page says where the file is in the agent's repository.
                self.begin().await;
            }
        };
        let (read, ()) = tokio::join!(read_drawn(&self.files, &path), first);
        let mut read = read.map_err(|error| problem(&error, false));
        if matches!(read, Err(FilesProblem::Gone)) && path != link.path {
            // A message names a file from the top of the agent's repository,
            // which the agent's folder can be anywhere below.
            let top = self.held().folders.repository.clone();
            let from_top = top.map(|top| ui_view::file_path(&top, &link.path));
            if let Some(from_top) = from_top.filter(|from_top| *from_top != path) {
                read = (read_drawn(&self.files, &from_top).await)
                    .map_err(|error| problem(&error, false));
            }
        }
        let read = read?;
        let mut page = {
            let held = self.held();
            ui_view::file_page(link, read.head, read.bytes, read.cut, &held.folders)
        };
        if let ui_view::FileBody::Text { text } = &page.body {
            let language = highlight::Language::from_path(&page.path);
            let definitions = highlight::Definitions::of(text, language);
            page.scopes = ui_view::code_scopes((definitions.all().iter()).map(|definition| {
                let lines = definition.lines;
                (lines.start, lines.end, definition.label.as_str())
            }));
        }
        let place = {
            let mut held = self.held();
            held.lately.retain(|before| *before != page.path);
            held.lately.insert(0, page.path.clone());
            held.lately.truncate(LATELY + 1);
            held.folders.relative(&page.path)
        };
        let path = page.path.clone();
        self.spawn(|files| async move {
            files.begin().await;
            let within = (files.held().root.as_deref())
                .is_some_and(|root| ui_view::below(root, &path).is_some());
            let place = place.or_else(|| files.held().folders.relative(&path));
            tokio::join!(
                async {
                    if within {
                        files.reveal(&path).await;
                    }
                },
                async {
                    if let Some(place) = place {
                        files.ask_changes(vec![place]).await;
                    }
                }
            );
        });
        Ok(page)
    }

    /// [`Files::read`] for a link whose path is from the top of the agent's
    /// repository, as a review names its files: the agent's folder can be
    /// anywhere below it.
    pub async fn read_from_top(&self, link: &FileLink) -> Result<FilePage, FilesProblem> {
        self.begin().await;
        let top = self.held().folders.repository.clone();
        let path = match &top {
            Some(top) => ui_view::file_path(top, &link.path),
            None => link.path.clone(),
        };
        self.read(&FileLink {
            path,
            ..link.clone()
        })
        .await
    }

    /// Writes the whole file at `path` to `to` on this device.
    pub async fn save(&self, path: &str, to: &Path) -> Result<(), FilesProblem> {
        let said = |error: RpcError| problem(&error, false);
        let here = |error: std::io::Error| FilesProblem::Failed {
            reason: error.to_string(),
        };
        let mut read = self.files.read(path).await.map_err(said)?;
        let mut file = tokio::fs::File::create(to).await.map_err(here)?;
        while let Some(bytes) = read.next().await.map_err(said)? {
            file.write_all(&bytes).await.map_err(here)?;
        }
        file.flush().await.map_err(here)
    }

    /// Searches for `words`, or closes the search. No words list what the
    /// agent changed and what was opened before.
    pub fn search(&self, words: Option<&str>) {
        let words = words.map(str::to_owned);
        let (names, text) = {
            let mut held = self.held();
            if let Some(task) = held.text.task.take() {
                task.abort();
            }
            let opened = held.words.is_none() && words.is_some();
            held.words = words.clone();
            let words = words.unwrap_or_default().trim().to_owned();
            held.text.narrow(&words);
            let repository = held.repository().is_some();
            let text = words.chars().count() >= LEAST_TEXT && repository;
            (
                opened && repository && held.names.stale,
                text.then_some(words),
            )
        };
        if names {
            self.spawn(|files| async move { files.ask_names().await });
        }
        if let Some(words) = text {
            let me = self.me.clone();
            let task = tokio::spawn(async move {
                tokio::time::sleep(TYPING).await;
                if let Some(files) = me.upgrade() {
                    files.find_text(words).await;
                }
            });
            self.held().text.task = Some(task);
        }
        self.mark(|moved| moved.found = true);
    }

    /// Searches for `words` from the folder at `path`, which a page shows:
    /// all of its repository, or outside one the rows it lists.
    pub fn search_from(&self, path: &str, words: &str) {
        {
            let mut held = self.held();
            let before = held.repository();
            // A page whose folder has not answered yet is the look's top.
            held.searched = (!path.is_empty()).then(|| path.to_owned());
            if held.repository() != before {
                // What was read is of another repository.
                held.names = NamesHeld {
                    stale: true,
                    ..NamesHeld::default()
                };
                held.text.narrow("");
                held.words = None;
            }
        }
        self.search(Some(words));
    }

    /// Shows every line found in the file at `path`.
    pub fn whole(&self, path: &str) {
        let mut held = self.held();
        held.text.whole.insert(path.to_owned());
        drop(held);
        self.mark(|moved| moved.found = true);
    }

    /// Reads the names of the repository's files.
    async fn ask_names(&self) {
        let top = {
            let mut held = self.held();
            let Some(top) = held.repository() else { return };
            if std::mem::replace(&mut held.names.asking, true) {
                return;
            }
            held.names.stale = false;
            top
        };
        let answer = self.files.repository(&top).await;
        let mut held = self.held();
        if held.repository().as_ref() != Some(&top) {
            // The look has gone on to another repository, whose names are
            // asked for by themselves.
            return;
        }
        held.names.asking = false;
        match answer {
            Ok(answer) => {
                held.names.names = Names::new(answer.files);
                held.names.problem = None;
            }
            Err(error) => {
                held.names.stale = true;
                held.names.problem = Some(problem(&error, true));
            }
        }
        held.moved.found = true;
        drop(held);
        self.moved.send_replace(());
    }

    async fn find_text(&self, words: String) {
        let Some(top) = self.held().repository() else {
            return;
        };
        let cased = words.chars().any(char::is_uppercase);
        // A search ended while its answer was being read keeps none of it.
        let wanted = |held: &Held| held.words.as_deref().map(str::trim) == Some(&words);
        let mut first = true;
        let answer = async {
            let mut found = self.files.search(&top, &words, cased).await?;
            while let Some(some) = found.message().await? {
                let mut held = self.held();
                if !wanted(&held) {
                    return Ok(());
                }
                if std::mem::take(&mut first) {
                    held.text.begin(&words);
                }
                held.text.add(some.matches);
                held.moved.found = true;
                drop(held);
                self.moved.send_replace(());
            }
            Ok::<(), RpcError>(())
        }
        .await;
        let mut held = self.held();
        if !wanted(&held) {
            return;
        }
        if first {
            held.text.begin(&words);
        }
        held.text.task = None;
        held.text.problem = answer.err().map(|error| problem(&error, true));
        held.moved.found = true;
        drop(held);
        self.moved.send_replace(());
    }

    /// Offers folders for a new agent to start in: those used on the
    /// device that match `words`, the ones a typed path leads to, or with
    /// no words those in `inside`, a folder walked to.
    pub fn choose(&self, words: &str, inside: Option<&str>) {
        let wanted = match ui_view::typed_path(words) {
            Some((folder, _)) => Some(folder),
            None if words.trim().is_empty() => inside.map(str::to_owned),
            None => None,
        };
        self.held().choosing = Some(Choosing {
            words: words.to_owned(),
            inside: inside.map(str::to_owned),
        });
        self.mark(|moved| moved.choices = true);
        self.spawn(|files| async move {
            // What is used is shown from home.
            files.list("~", Ask::Missing).await;
            if let Some(folder) = wanted {
                files.list(&folder, Ask::Missing).await;
            }
        });
    }

    /// Stops offering folders. The next time, they are listed as they are
    /// then.
    pub fn chosen(&self) {
        let mut held = self.held();
        held.choosing = None;
        let home = held.folders.home.clone();
        let shown = |path: &String| Some(path) == home.as_ref();
        if self.agent.is_none() && held.pages.is_empty() && held.root.is_none() {
            (held.folders.listed).retain(|path, listed| shown(path) || listed.asking);
        }
    }

    /// The folders used on the device, each kind in its own order: those
    /// kept, then the others.
    fn used(&self, home: Option<&str>) -> (Vec<ui_view::FolderChoice>, Vec<ui_view::FolderChoice>) {
        let model = self.fleet.model();
        let folders = model.state.host(&self.host);
        let folders = folders.map_or(&[][..], |host| &host.folders);
        let of = |kept: bool| {
            (folders.iter())
                .filter(|folder| (folder.kind() == wire::FolderKind::Pinned) == kept)
                .map(|folder| ui_view::used_folder(folder, home))
                .collect()
        };
        (of(true), of(false))
    }

    /// What moves the folders: the agent's change totals, the device coming
    /// back, and while one is being chosen, those used there.
    fn seen(&self) -> Seen {
        let choosing = self.held().choosing.is_some();
        let model = self.fleet.model();
        let agent = (self.agent.as_ref()).and_then(|agent| model.state.agent(agent));
        let git = agent.and_then(|agent| agent.git());
        Seen {
            changes: git.map(|git| (git.uncommitted, git.on_branch)),
            online: (model.state.host(&self.host)).is_some_and(|host| {
                use wire::trusted::Reach;
                let reach = host.trusted().and_then(|trusted| trusted.reach.as_ref());
                matches!(reach, Some(Reach::Here(_) | Reach::Online(_)))
            }),
            used: (model.state.host(&self.host).filter(|_| choosing))
                .map(|host| host.folders.clone()),
        }
    }
}

#[derive(Clone, PartialEq)]
struct Seen {
    changes: Option<(Option<wire::ChangeTotals>, Option<wire::ChangeTotals>)>,
    online: bool,
    used: Option<Vec<wire::Folder>>,
}

/// Keeps the folders as the agent changes them, and asks again for what
/// failed while the device was away.
async fn follow(files: Weak<Files>, mut fleet: watch::Receiver<()>, mut seen: Seen) {
    while fleet.changed().await.is_ok() {
        let Some(files) = files.upgrade() else { return };
        let now = files.seen();
        let back = now.online && !seen.online;
        if now == seen {
            continue;
        }
        let changed = now.changes != seen.changes;
        if now.used != seen.used {
            files.mark(|moved| moved.choices = true);
        }
        seen = now;
        if changed {
            files.held().names.stale = true;
        }
        let failed = (files.held().folders.listed.values()).any(|it| it.problem.is_some());
        if changed || (back && failed) {
            files.relist().await;
        }
        if back && files.held().home_root.is_none() && files.held().root.is_some() {
            files.begin().await;
        }
        let again = {
            let mut held = files.held();
            let failed = held.names.problem.is_some() || held.text.problem.is_some();
            (back && failed).then(|| held.words.take()).flatten()
        };
        if let Some(words) = again {
            files.search(Some(&words));
        }
    }
}

/// A folder being asked for: however that ends, those waiting hear.
struct Asking<'a> {
    files: &'a Files,
    path: String,
}

impl Drop for Asking<'_> {
    fn drop(&mut self) {
        let mut held = self.files.held();
        for wait in held.waiting.remove(&self.path).unwrap_or_default() {
            let _ = wait.send(());
        }
        let unanswered = match held.folders.listed.get_mut(&self.path) {
            Some(listed) => {
                listed.asking = false;
                listed.answer.is_none() && listed.problem.is_none()
            }
            None => false,
        };
        if unanswered {
            held.folders.listed.remove(&self.path);
        }
        let pages = held.pages.clone();
        held.moved.folders.extend(pages);
        held.moved.tree = true;
        held.moved.choices = true;
        held.moved.found = true;
        drop(held);
        self.files.moved.send_replace(());
    }
}

impl Held {
    fn tree(&self) -> ui_view::FileTree {
        match &self.root {
            Some(root) => self.folders.tree(root),
            None => ui_view::FileTree::default(),
        }
    }

    /// The folder the page asked for as `asked` shows: with no path the
    /// tree's, once that is known.
    fn place<'a>(&'a self, asked: &'a str) -> Option<&'a str> {
        match asked {
            "" => self.root.as_deref(),
            asked => Some(self.canonical.get(asked).map_or(asked, String::as_str)),
        }
    }

    /// The folder a search looks from.
    fn searched_from(&self) -> Option<&str> {
        self.searched.as_deref().or(self.root.as_deref())
    }

    /// The top of the repository searched.
    fn repository(&self) -> Option<String> {
        match &self.folders.repository {
            Some(top) => Some(top.clone()),
            None => {
                let from = self.searched_from()?;
                self.folders.repository_of(from).map(str::to_owned)
            }
        }
    }

    fn found(&self) -> FilesFound {
        let words = self.words.clone().unwrap_or_default();
        let typed = words.trim();
        let top = self.repository();
        if typed.is_empty() {
            let files = self.folders.changed();
            let lately = (self.lately.iter())
                .filter(|path| files.iter().all(|file| file.path != **path))
                .take(LATELY)
                .map(|path| self.folders.found_file(path))
                .collect();
            return FilesFound {
                files_total: files.len() as u32,
                files,
                lately,
                words,
                ..FilesFound::default()
            };
        }
        let Some(top) = top else {
            let from = self.searched_from().unwrap_or_default();
            let files = self.folders.filter(from, typed);
            return FilesFound {
                files_total: files.len() as u32,
                files,
                words,
                ..FilesFound::default()
            };
        };
        let looking = self.text.task.is_some();
        let most = match looking || !self.text.files.is_empty() {
            true => NAMES_OVER_TEXT,
            false => MOST_NAMES,
        };
        let (files, total) = self.folders.find(&top, &self.names.names, typed, most);
        let text = (self.text.files.iter())
            .map(|(path, matches)| {
                let path = ui_view::child(&top, path);
                let most = match self.text.whole.contains(&path) {
                    true => usize::MAX,
                    false => LINES_OF_FILE,
                };
                ui_view::found_text(&self.folders.found_file(&path), matches, most)
            })
            .collect();
        let lines = self.text.files.iter().map(|(_, matches)| matches.len());
        FilesFound {
            words,
            files,
            files_total: total.min(MOST_NAMES) as u32,
            files_more: total > MOST_NAMES,
            lately: Vec::new(),
            text,
            lines_total: lines.sum::<usize>() as u32,
            lines_more: self.text.more,
            searching: looking || self.names.asking,
            problem: (self.names.problem.clone()).or_else(|| self.text.problem.clone()),
        }
    }

    fn choices(
        &self,
        used: (Vec<ui_view::FolderChoice>, Vec<ui_view::FolderChoice>),
    ) -> FolderChoices {
        let Choosing { words, inside } = self.choosing.clone().unwrap_or_default();
        let typed = ui_view::typed_path(&words);
        let walked = inside.filter(|_| words.trim().is_empty());
        let mut choices = FolderChoices {
            words: words.clone(),
            ..FolderChoices::default()
        };
        let (folder, start) = match (typed, walked) {
            (Some(typed), _) => typed,
            (None, Some(inside)) => {
                let at = self.canonical.get(&inside).unwrap_or(&inside);
                if self.folders.home.as_ref() != Some(at) {
                    choices.above = Some(ui_view::parent(at));
                }
                (inside, String::new())
            }
            (None, None) if words.trim().is_empty() => {
                (choices.folders, choices.recent) = used;
                return choices;
            }
            (None, None) => {
                let all = used.0.into_iter().chain(used.1).collect();
                choices.folders = ui_view::find_used(all, words.trim());
                return choices;
            }
        };
        let path = self.canonical.get(&folder).unwrap_or(&folder).clone();
        let listed = self.folders.listed.get(&path);
        choices.inside = Some(FileCrumb {
            name: self.folders.shown(&path),
            path: path.clone(),
        });
        choices.loading = listed.is_none_or(|it| it.asking && it.answer.is_none());
        let whole = || match start.is_empty() {
            true => self.folders.shown(&path),
            false => self.folders.shown(&ui_view::child(&path, &start)),
        };
        match listed.and_then(|listed| listed.problem.clone()) {
            Some(FilesProblem::Gone | FilesProblem::NotAFolder) => choices.missing = Some(whole()),
            problem => choices.problem = problem,
        }
        if choices.loading || choices.missing.is_some() || choices.problem.is_some() {
            return choices;
        }
        choices.folders = self.folders.choices(&path, &start);
        for choice in &mut choices.folders {
            // A folder used before is marked as it is elsewhere.
            let before = used.0.iter().chain(&used.1);
            if let Some(used) = before.clone().find(|used| used.path == choice.path) {
                (choice.takes, choice.mark) = (true, used.mark.clone());
            }
        }
        let exact = |choice: &&ui_view::FolderChoice| choice.path == ui_view::child(&path, &start);
        choices.take = match start.is_empty() {
            true => Some(self.folders.taking(&path)),
            false => choices.folders.iter().find(exact).cloned(),
        };
        if choices.folders.is_empty() && choices.take.is_none() {
            choices.missing = Some(whole());
        }
        choices
    }
}

impl Text {
    /// Keeps of the lines found those `words` leave, until the device
    /// answers for them: words typed on find no line the shorter ones did
    /// not, and any others start again.
    fn narrow(&mut self, words: &str) {
        self.problem = None;
        let going_on = !self.words.is_empty() && words.starts_with(&self.words);
        if !going_on {
            self.files.clear();
            self.whole.clear();
            self.words.clear();
            self.more = false;
            return;
        }
        let cased = words.chars().any(char::is_uppercase);
        for (_, matches) in &mut self.files {
            matches.retain_mut(|found| {
                let at = match cased {
                    true => found.text.find(words),
                    false => found.text.to_lowercase().find(words),
                };
                if let Some(at) = at {
                    found.start = at as u32;
                    found.end = (at + words.len()) as u32;
                }
                at.is_some()
            });
        }
        self.files.retain(|(_, matches)| !matches.is_empty());
    }

    fn begin(&mut self, words: &str) {
        self.files.clear();
        self.whole.clear();
        self.words = words.to_owned();
        self.more = false;
    }

    fn add(&mut self, matches: Vec<TextMatch>) {
        for found in matches {
            match self.files.last_mut() {
                Some((file, matches)) if *file == found.file => matches.push(found),
                _ => self.files.push((found.file.clone(), vec![found])),
            }
        }
        /// What a device stops at, in all and in one file.
        const MOST_LINES: usize = 1_000;
        const MOST_OF_FILE: usize = 100;
        let of_each = || self.files.iter().map(|(_, matches)| matches.len());
        self.more =
            of_each().sum::<usize>() >= MOST_LINES || of_each().any(|lines| lines >= MOST_OF_FILE);
    }
}

fn problem(error: &RpcError, folder: bool) -> FilesProblem {
    FilesProblem::of(
        match error {
            RpcError::Transport(_) | RpcError::NoConnection(_) => None,
            RpcError::Refused(error) => Some(error),
        },
        folder,
    )
}
