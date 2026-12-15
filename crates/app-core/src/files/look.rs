//! The folders as far as they were looked into, and what the agent changed
//! in them.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use ui_view::{FilesProblem, Folders, LinesChanged, Listed, MarkedLines, below};
use wire::ChangeTotals;

use super::{FilesOf, problem};
use crate::kit::{Asked, Cx, Failure, Shared, Told};

/// What the agent's list entry says it has changed.
type Totals = (Option<ChangeTotals>, Option<ChangeTotals>);

#[derive(Debug, Default)]
pub(super) struct Look {
    /// What was listed, in the words every client draws it from.
    pub folders: Folders,
    /// The canonical path of each folder asked for by another: "~", or
    /// through a link.
    canonical: HashMap<String, String>,
    asked: BTreeMap<String, Asked<wire::ListFolderResponse>>,
    /// Listed, and to be listed again.
    stale: BTreeSet<String>,
    /// Why a folder still shown as it was could not be listed again.
    kept: BTreeMap<String, FilesProblem>,
    /// The folder the files start at, as the agent was started in it; none
    /// until its device has said where that is.
    started: Option<String>,
    start: Option<String>,
    /// The folder the tree shows, and the one it began with.
    root: Option<String>,
    home_root: Option<String>,
    /// The tree is to be opened down to this.
    reveal: Option<String>,
    changes: Option<Asked<wire::GetChangesResponse>>,
    changes_due: Due,
    /// The files whose changed lines were asked for with the changes.
    lines_of: Vec<String>,
    marks: BTreeMap<String, Marks>,
    totals: Option<Totals>,
    links: Option<u64>,
    /// The person asked for it all again, and it is not all here yet.
    pub refreshing: bool,
    /// Moves with everything listed.
    pub revision: u64,
}

/// What differs in one file from what the agent started on.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Marks {
    pub changed: Option<LinesChanged>,
    pub lines: Shared<Vec<MarkedLines>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Due {
    #[default]
    Now,
    /// Once the device is back.
    Back,
    No,
}

/// What is on screen, and so must be known.
#[derive(Debug, PartialEq)]
pub(super) struct Needs {
    pub tree: bool,
    pub pages: Vec<String>,
    /// Where the files start, and the repository that is in.
    pub start: bool,
    pub lines_of: Vec<String>,
}

/// What the list of agents says happened since it was last asked.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Followed {
    /// The agent changed files.
    pub changed: bool,
    /// The device came back: what failed may be asked again.
    pub back: bool,
}

impl Look {
    /// Takes in what the list of agents says of the device and the agent.
    pub fn follow(&mut self, of: &FilesOf, told: &Told) -> Followed {
        let mut followed = Followed::default();
        let Some(fleet) = told.fleet_so_far(of.profile()) else {
            return followed;
        };
        let agent = of.chat().and_then(|chat| fleet.agent(&chat.agent));
        if self.start.is_none() {
            self.start = match of {
                FilesOf::Agent(_) => agent.map(|agent| agent.folder.clone()),
                FilesOf::Device { .. } => Some("~".to_owned()),
            };
        }
        let git = agent.and_then(|agent| agent.git());
        let totals = git.map(|git| (git.uncommitted, git.on_branch));
        if totals.is_some() && totals != self.totals {
            if self.totals.is_some() {
                self.read_again();
                followed.changed = true;
            }
            self.totals = totals;
        }
        let links = fleet.links(of.host());
        let was = self.links.replace(links);
        if was.is_none_or(|was| was == links) {
            return followed;
        }
        let failed = (self.folders.listed.iter()).filter(|(_, listed)| listed.problem.is_some());
        let failed = failed.map(|(path, _)| path.clone());
        self.stale.extend(failed);
        self.stale.extend(self.kept.keys().cloned());
        if self.changes_due == Due::Back {
            self.changes_due = Due::Now;
        }
        followed.back = true;
        followed
    }

    /// Whether it is known what repository the files are in, or that the
    /// device will not say.
    pub fn knows_start(&self) -> bool {
        let Some(start) = &self.start else {
            return false;
        };
        self.started.is_some() || self.listed(start).is_some_and(|it| it.problem.is_some())
    }

    /// The top of the repository a search from this folder looks through.
    pub fn top_of(&self, from: &str) -> Option<&str> {
        let ours = self.folders.repository.as_deref();
        ours.or_else(|| self.folders.repository_of(from))
    }

    /// Whether the device has said what repository this folder is in, if
    /// in any.
    pub fn knows_repository(&self, folder: &str) -> bool {
        self.listed(folder).is_some()
    }

    /// The folder the agent was started in, as its host wrote it.
    pub fn start(&self) -> Option<&str> {
        self.start.as_deref()
    }

    /// The folder the tree shows.
    pub fn root(&self) -> Option<&str> {
        self.root.as_deref().or(self.start())
    }

    /// Where the page asked for by this path is; by none, the tree's.
    pub fn place<'a>(&'a self, asked: &'a str) -> Option<&'a str> {
        match asked {
            "" => self.root(),
            asked => Some(self.canonical(asked)),
        }
    }

    fn canonical<'a>(&'a self, asked: &'a str) -> &'a str {
        self.canonical.get(asked).map_or(asked, String::as_str)
    }

    fn listed(&self, asked: &str) -> Option<&Listed> {
        self.folders.listed.get(self.canonical(asked))
    }

    /// Why a folder below `top`, or `top`, is still shown as it was.
    pub fn not_again(&self, top: &str) -> Option<&FilesProblem> {
        let mut kept = self.kept.iter();
        let within = |path: &str| path == top || below(top, path).is_some();
        kept.find_map(|(path, why)| within(path).then_some(why))
    }

    /// What differs in the file at `path`.
    pub fn marks(&self, path: &str) -> Option<&Marks> {
        self.marks.get(&self.folders.relative(path)?)
    }

    pub fn toggle(&mut self, path: String) {
        self.revision += 1;
        if !self.folders.open.remove(&path) {
            self.ask_failed(&path);
            self.folders.open.insert(path);
        }
    }

    pub fn look_at(&mut self, path: &str) {
        self.revision += 1;
        self.ask_failed(path);
        let within = |top: &&String| *top == path || below(top, path).is_some();
        let root = self.home_root.as_ref().filter(within);
        let root = root.or(self.root.as_ref().filter(within)).cloned();
        self.root = Some(root.unwrap_or_else(|| path.to_owned()));
        self.reveal = Some(path.to_owned());
    }

    /// Opens the tree down to a file, if it is in it.
    pub fn reveal(&mut self, path: &str) {
        self.reveal = Some(path.to_owned());
    }

    /// One that could not be listed is asked for anew when it is opened
    /// again.
    fn ask_failed(&mut self, path: &str) {
        if self.listed(path).is_some_and(|it| it.problem.is_some()) {
            self.stale.insert(self.canonical(path).to_owned());
        }
    }

    pub fn refresh(&mut self) {
        self.refreshing = true;
        self.read_again();
    }

    /// Every folder is listed again when it is next needed: those on screen
    /// now, a closed one when it opens.
    fn read_again(&mut self) {
        self.stale.extend(self.folders.listed.keys().cloned());
        self.changes_due = Due::Now;
    }

    /// Asks for what is needed. Says whether anything was learned.
    pub fn settle(&mut self, of: &FilesOf, needs: &Needs, cx: &mut Cx<'_>) -> bool {
        let mut learned = false;
        for asked in self.asked.keys().cloned().collect::<Vec<_>>() {
            let call = self.asked.get_mut(&asked);
            let Some(landed) = call.and_then(|call| cx.heard(call)) else {
                continue;
            };
            self.asked.remove(&asked);
            self.revision += 1;
            learned = true;
            match landed {
                Ok(answer) => self.list(asked, answer),
                Err(why) => self.not_listed(asked, &why),
            }
        }
        if let Some(landed) = cx.landed(&mut self.changes) {
            self.revision += 1;
            learned = true;
            match landed {
                Ok(changes) => self.changed(&changes),
                Err(_) => self.changes_due = Due::Back,
            }
        }
        self.begin(of);
        let mut wanted = self.revealed(needs.tree);
        if needs.tree || needs.start || !needs.pages.is_empty() {
            wanted.extend(self.start.clone());
            // Outside a repository a path is shown from home, which only
            // the device knows.
            if self.started.is_some() && self.home_root.is_some() && self.outside() {
                wanted.push("~".to_owned());
            }
        }
        if needs.tree && self.started.is_some() {
            wanted.extend(self.root.clone());
            wanted.extend(self.folders.open.iter().cloned());
        }
        for page in &needs.pages {
            match page.is_empty() {
                true => wanted.extend(self.root.clone()),
                false => wanted.push(page.clone()),
            }
        }
        for path in wanted {
            self.want(of, &path, cx);
        }
        self.ask_changes(of, needs, cx);
        if self.asked.is_empty() && self.changes.is_none() {
            self.refreshing = false;
        }
        learned
    }

    fn outside(&self) -> bool {
        let at = self.started.as_deref();
        at.is_some_and(|at| self.folders.repository_of(at).is_none())
    }

    fn want(&mut self, of: &FilesOf, path: &str, cx: &mut Cx<'_>) {
        let path = self.canonical(path).to_owned();
        let stale = self.stale.contains(&path);
        if self.asked.contains_key(&path) || (self.folders.listed.contains_key(&path) && !stale) {
            return;
        }
        self.stale.remove(&path);
        let request = wire::ListFolderRequest { path: path.clone() };
        let call = cx.host(of.profile(), of.host()).ask(request);
        self.asked.insert(path, call);
    }

    fn list(&mut self, asked: String, answer: wire::ListFolderResponse) {
        let found = answer.path.clone();
        self.kept.remove(&asked);
        if asked != found {
            if asked == "~" {
                self.folders.home = Some(found.clone());
            }
            self.canonical.insert(asked, found.clone());
        }
        let listed = Listed {
            answer: Some(answer),
            ..Listed::default()
        };
        self.hold(found, listed);
    }

    /// A folder that is a link is drawn where the link is, and what is in
    /// it under that.
    fn hold(&mut self, path: String, listed: Listed) {
        let links = self.canonical.iter().filter(|(_, at)| **at == path);
        for (link, _) in links {
            (self.folders.listed).insert(link.clone(), listed.clone());
        }
        self.folders.listed.insert(path, listed);
    }

    /// A device that does not answer says nothing of the folder, so what was
    /// listed stands; one that says it is gone does.
    fn not_listed(&mut self, asked: String, why: &Failure) {
        let why = problem(why, true);
        let held = self.folders.listed.get(&asked);
        let says = matches!(
            why,
            FilesProblem::Gone | FilesProblem::NotAllowed | FilesProblem::NotAFolder
        );
        if held.is_some_and(|held| held.answer.is_some()) && !says {
            self.kept.insert(asked, why);
            return;
        }
        self.kept.remove(&asked);
        let problem = Listed {
            problem: Some(why),
            ..Listed::default()
        };
        self.hold(asked, problem);
    }

    /// The tree starts at the top of the repository the agent works in, or
    /// in its folder when that is in none.
    fn begin(&mut self, of: &FilesOf) {
        if self.started.is_some() {
            return;
        }
        let Some(start) = &self.start else { return };
        let path = self.canonical(start).to_owned();
        let listed = self.folders.listed.get(&path);
        if listed.is_none_or(|listed| listed.answer.is_none()) {
            return;
        }
        let repository = self.folders.repository_of(&path).map(str::to_owned);
        if of.chat().is_some() {
            self.folders.repository = repository.clone();
        }
        let root = repository.unwrap_or_else(|| path.clone());
        self.root.get_or_insert_with(|| root.clone());
        self.home_root = Some(root);
        self.reveal.get_or_insert_with(|| path.clone());
        self.started = Some(path);
        self.revision += 1;
    }

    /// Opens the folders on the way to what is to be revealed, as far as
    /// they are known, and answers the next one to list.
    fn revealed(&mut self, tree: bool) -> Vec<String> {
        let (Some(path), Some(root)) = (&self.reveal, &self.root) else {
            return Vec::new();
        };
        if !tree || self.started.is_none() {
            return Vec::new();
        }
        let path = self.canonical(path).to_owned();
        let mut at = self.canonical(root).to_owned();
        while at != path {
            let held = self.canonical(&at);
            let waits = self.asked.contains_key(held) || self.stale.contains(held);
            if waits || !self.folders.listed.contains_key(held) {
                return vec![at];
            }
            let Some(next) = self.folders.towards(&at, &path) else {
                break;
            };
            if self.folders.open.insert(next.clone()) {
                self.revision += 1;
            }
            // The folder asked for is one of several on this line.
            if below(&path, &next).is_some() {
                break;
            }
            at = next;
        }
        self.reveal = None;
        Vec::new()
    }

    fn ask_changes(&mut self, of: &FilesOf, needs: &Needs, cx: &mut Cx<'_>) {
        let Some(chat) = of.chat().filter(|_| self.folders.repository.is_some()) else {
            return;
        };
        let more = needs
            .lines_of
            .iter()
            .any(|one| !self.lines_of.contains(one));
        if self.changes_due != Due::Now && !more {
            return;
        }
        self.changes_due = Due::No;
        self.lines_of.clone_from(&needs.lines_of);
        let request = wire::GetChangesRequest {
            lines_of: self.lines_of.clone(),
            ..Default::default()
        };
        self.changes = Some(cx.agent(chat).ask(request));
    }

    fn changed(&mut self, changes: &wire::GetChangesResponse) {
        let lines = |file: &wire::ChangedFile| LinesChanged {
            added: file.added,
            removed: file.removed,
        };
        // A deleted file has nowhere to be shown.
        let here = |file: &&wire::ChangedFile| file.status() != wire::FileStatus::Deleted;
        self.folders.changes = (changes.files.iter().filter(here))
            .map(|file| (file.path.clone(), lines(file)))
            .collect();
        self.marks = (self.lines_of.iter())
            .map(|path| {
                let file = changes.files.iter().find(|file| file.path == *path);
                let marked = file.iter().flat_map(|file| &file.changes);
                let marked = marked.map(|of| MarkedLines {
                    start: of.start,
                    count: of.count,
                    removed: of.removed,
                });
                let marks = Marks {
                    changed: file.map(lines),
                    lines: Shared::new(marked.collect()),
                };
                (path.clone(), marks)
            })
            .collect();
    }
}
