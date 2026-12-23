//! Finding files by their names, and the words in them.
//!
//! Names are matched here, against all of a repository's, so a letter never
//! waits for the device. The device looks for words.

use std::collections::{BTreeMap, BTreeSet};

use ui_format::{FileLink, MOST_NAMES, Names};
use wire::TextMatch;

use super::look::Look;
use super::{FilesAct, FilesOf, FindAct, Finder, Listing, problem};
use crate::kit::{Asked, Cx, Field, Given, Listening, Memo, Ms, Shared};
use crate::{FilesFound, FilesProblem, FolderRow, FolderRowOf, Tool, child};

/// How long the words stand still before a device looks for them.
const TYPING_MS: Ms = 250;
/// The fewest letters worth looking for in files.
const LEAST_TEXT: usize = 3;
/// The names shown above the lines found, when there can be any.
const NAMES_OVER_TEXT: usize = 5;
/// The lines of one file shown until more are asked for.
const LINES_OF_FILE: usize = 4;
/// How many of the files opened before are offered.
const LATELY: usize = 6;
/// What a device stops at, in all and in one file.
const MOST_LINES: usize = 1_000;
const MOST_OF_FILE: usize = 100;

#[derive(Debug, Default)]
pub(super) struct Search {
    finds: BTreeMap<Finder, Find>,
    /// The names in each repository searched, by its top.
    names: BTreeMap<String, NamesOf>,
    /// The files opened, the last first.
    lately: Vec<String>,
    /// Moves with the names and with the files opened.
    revision: u64,
}

#[derive(Debug, Default)]
struct Find {
    words: Field,
    /// What was found holds these words, or shorter ones.
    of: String,
    /// The lines found by file, in the order they came.
    files: Vec<(String, Vec<TextMatch>)>,
    problem: Option<FilesProblem>,
    /// The files all of whose lines are shown.
    whole: BTreeSet<String>,
    /// Which of what is listed is chosen, counted through its
    /// [`Stop`]s.
    chosen: Option<usize>,
    /// When the device is to look for the words.
    due: Option<Ms>,
    looking: Option<Looking>,
    /// Moves with everything above but the field.
    revision: u64,
    found: Memo<(u64, u64, u64), FilesFound>,
}

#[derive(Debug)]
struct Looking {
    stream: Listening<wire::SearchTextResponse>,
    words: String,
    /// It said something: what was found for other words is gone.
    began: bool,
}

#[derive(Debug, Default)]
struct NamesOf {
    names: Names,
    /// Never read, or not since the agent changed files.
    stale: bool,
    asked: Option<Asked<wire::ListRepositoryFilesResponse>>,
    problem: Option<FilesProblem>,
}

/// What the arrows in a search come to, and what opening it does.
enum Stop {
    File(FileLink),
    Folder(String),
    /// A folder of the tree, which opens where it is.
    Toggle(String),
}

impl Find {
    fn typed(&self) -> &str {
        self.words.words().text.trim()
    }

    /// Whether the words are worth looking for in files.
    fn worth(&self) -> bool {
        self.typed().chars().count() >= LEAST_TEXT
    }

    /// Keeps of the lines found those that hold what is typed now, until
    /// the device answers: words typed on find no line the shorter ones did
    /// not, and any others start again.
    fn narrow(&mut self) {
        self.problem = None;
        let words = self.typed().to_owned();
        if self.of.is_empty() || !words.starts_with(&self.of) {
            self.begin("");
            return;
        }
        let cased = words.chars().any(char::is_uppercase);
        for (_, lines) in &mut self.files {
            lines.retain_mut(|line| {
                let at = match cased {
                    true => line.text.find(&words),
                    false => line.text.to_lowercase().find(&words),
                };
                if let Some(at) = at {
                    line.start = at as u32;
                    line.end = (at + words.len()) as u32;
                }
                at.is_some()
            });
        }
        self.files.retain(|(_, lines)| !lines.is_empty());
    }

    fn begin(&mut self, words: &str) {
        self.files.clear();
        self.whole.clear();
        self.of = words.to_owned();
    }

    fn add(&mut self, lines: Vec<TextMatch>) {
        for line in lines {
            match self.files.last_mut() {
                Some((file, lines)) if *file == line.file => lines.push(line),
                _ => self.files.push((line.file.clone(), vec![line])),
            }
        }
    }

    fn settle(
        &mut self,
        of: &FilesOf,
        look: &Look,
        from: &str,
        top: Option<&str>,
        cx: &mut Cx<'_>,
    ) {
        if let Some(due) = self.due {
            if due > cx.now {
                cx.wake(due);
            } else if let Some(top) = top.filter(|_| self.worth()) {
                let words = self.typed().to_owned();
                let request = wire::SearchTextRequest {
                    path: top.to_owned(),
                    match_case: words.chars().any(char::is_uppercase),
                    text: words.clone(),
                };
                let stream = cx.host(of.profile(), of.host()).listen(request);
                self.looking = Some(Looking {
                    stream,
                    words,
                    began: false,
                });
                self.due = None;
            } else if !self.worth() || look.knows_repository(from) {
                self.due = None;
            }
            // What repository it is in is on its way.
        }
        let Some(mut looking) = self.looking.take() else {
            return;
        };
        while let Some(some) = cx.next(&mut looking.stream) {
            self.revision += 1;
            if !std::mem::replace(&mut looking.began, true) {
                self.begin(&looking.words);
            }
            self.add(some.matches);
        }
        let Some(ended) = cx.ended(&looking.stream) else {
            self.looking = Some(looking);
            return;
        };
        self.revision += 1;
        self.problem = ended.map(|why| problem(&why, true));
        if !looking.began && self.problem.is_none() {
            self.begin(&looking.words);
        }
    }
}

impl Search {
    /// What is listed under a search, in order: with nothing typed over the
    /// tree, that is the tree.
    fn stops(&self, at: &Finder, look: &Look) -> Vec<Stop> {
        let Some(find) = self.finds.get(at) else {
            return Vec::new();
        };
        let from = from(at, look).unwrap_or_default();
        if find.typed().is_empty() && *at != Finder::Over {
            let rows = match at {
                Finder::In(Listing::Folder(asked)) => look.folders.page(asked, from).rows,
                _ => look.folders.tree(from).rows,
            };
            let stop = |row: FolderRow| match row.of {
                FolderRowOf::Folder { .. } => Some(Stop::Toggle(row.path)),
                FolderRowOf::File { .. } | FolderRowOf::Other => {
                    Some(Stop::File(FileLink::whole(&row.path)))
                }
                _ => None,
            };
            return rows.into_iter().filter_map(stop).collect();
        }
        let found = self.found(find, look, from, look.top_of(from));
        let files = found.files.iter().chain(&found.lately);
        let files = files.map(|file| match file.folder {
            true => Stop::Folder(file.path.clone()),
            false => Stop::File(FileLink::whole(&file.path)),
        });
        let lines = found.text.iter().flat_map(|file| {
            file.lines.iter().map(|line| {
                Stop::File(FileLink {
                    line: Some(line.line),
                    ..FileLink::whole(&file.path)
                })
            })
        });
        files.chain(lines).collect()
    }

    /// What opening the one chosen does. With none chosen it is the first
    /// found; the tree has to be stepped into.
    pub fn go(&self, at: &Finder, aside: bool, look: &Look) -> Option<FilesAct> {
        let find = self.finds.get(at)?;
        let listed = find.typed().is_empty() && *at != Finder::Over;
        let chosen = find.chosen.or((!listed).then_some(0))?;
        Some(match self.stops(at, look).into_iter().nth(chosen)? {
            Stop::File(link) => FilesAct::Open { link, aside },
            Stop::Folder(path) => FilesAct::Folder(path),
            Stop::Toggle(path) => FilesAct::Toggle(path),
        })
    }

    pub fn act(&mut self, at: Finder, act: FindAct, look: &Look, now: Ms) {
        if act == FindAct::Close {
            return self.close(&at);
        }
        let count = match act {
            FindAct::Choose(_) => self.stops(&at, look).len(),
            _ => 0,
        };
        let find = match act {
            FindAct::Open => self.finds.entry(at.clone()).or_default(),
            _ => match self.finds.get_mut(&at) {
                Some(find) => find,
                None => return,
            },
        };
        find.revision += 1;
        match act {
            // What could not be read is asked for again.
            FindAct::Open => {
                for names in self.names.values_mut() {
                    names.stale |= names.problem.is_some();
                }
            }
            FindAct::Typed(_) | FindAct::Clear => {
                let was = find.typed().to_owned();
                match act {
                    FindAct::Typed(edit) => find.words.edit(edit),
                    _ => find.words.clear(),
                }
                if find.typed() != was {
                    find.looking = None;
                    find.chosen = None;
                    find.narrow();
                    find.due = Some(now + TYPING_MS);
                }
            }
            FindAct::Whole(path) => {
                find.whole.insert(path);
            }
            FindAct::Choose(on) => {
                // The first found is as good as chosen over the chat.
                let first = (at == Finder::Over).then_some(0);
                find.chosen = match (find.chosen.or(first), on) {
                    _ if count == 0 => None,
                    (None, true) => Some(0),
                    (None, false) => Some(count - 1),
                    (Some(at), true) => Some((at + 1).min(count - 1)),
                    (Some(at), false) => Some(at.saturating_sub(1)),
                };
            }
            FindAct::Go { .. } | FindAct::Close => {}
        }
    }

    pub fn close(&mut self, at: &Finder) {
        self.finds.remove(at);
    }

    /// Whether a search is open over the chat.
    pub fn over(&self) -> bool {
        self.finds.contains_key(&Finder::Over)
    }

    /// A file was opened.
    pub fn opened(&mut self, path: String) {
        self.lately.retain(|before| *before != path);
        self.lately.insert(0, path);
        // One over, for it may be among those the agent changed.
        self.lately.truncate(LATELY + 1);
        self.revision += 1;
    }

    /// Everything on show is asked for again.
    pub fn again(&mut self, now: Ms) {
        for names in self.names.values_mut() {
            names.stale = true;
        }
        for find in self.finds.values_mut() {
            find.revision += 1;
            find.due = Some(now);
        }
    }

    /// The device is back: what failed while it was away is asked again.
    pub fn back(&mut self, now: Ms) {
        for names in self.names.values_mut() {
            names.stale |= names.problem.is_some();
        }
        for find in self.finds.values_mut() {
            if find.problem.is_some() {
                find.revision += 1;
                find.due = Some(now);
            }
        }
    }

    /// The agent changed files: there may be others.
    pub fn changed(&mut self) {
        for names in self.names.values_mut() {
            names.stale = true;
        }
    }

    pub fn settle(&mut self, of: &FilesOf, look: &Look, tools: &BTreeSet<Tool>, cx: &mut Cx<'_>) {
        for (at, find) in &mut self.finds {
            if !on_screen(at, tools) {
                continue;
            }
            let Some(from) = from(at, look) else { continue };
            let top = look.top_of(from);
            find.settle(of, look, from, top, cx);
            let Some(top) = top else { continue };
            let names = self.names.entry(top.to_owned());
            let names = names.or_insert_with(|| NamesOf {
                stale: true,
                ..NamesOf::default()
            });
            if let Some(landed) = cx.landed(&mut names.asked) {
                self.revision += 1;
                match landed {
                    Ok(answer) => {
                        names.names = Names::new(answer.files);
                        names.problem = None;
                    }
                    Err(why) => names.problem = Some(problem(&why, true)),
                }
            }
            if names.stale && names.asked.is_none() {
                let path = top.to_owned();
                let request = wire::ListRepositoryFilesRequest { path };
                names.asked = Some(cx.host(of.profile(), of.host()).ask(request));
                names.stale = false;
                self.revision += 1;
            }
        }
    }

    /// Each search on screen: what is typed, and what it found.
    pub fn view(&self, look: &Look, tools: &BTreeSet<Tool>) -> Vec<Found> {
        let finds = self.finds.iter().filter(|(at, _)| on_screen(at, tools));
        let finds = finds.map(|(at, find)| {
            let from = from(at, look);
            let top = from.and_then(|from| look.top_of(from));
            let key = (self.revision, find.revision, look.revision);
            let found = || self.found(find, look, from.unwrap_or_default(), top);
            Found {
                at: at.clone(),
                words: find.words.given(),
                all: top.is_some(),
                found: find.found.get(key, found),
                chosen: find.chosen,
            }
        });
        finds.collect()
    }

    fn found(&self, find: &Find, look: &Look, from: &str, top: Option<&str>) -> FilesFound {
        let folders = &look.folders;
        let words = find.words.words().text.clone();
        let typed = find.typed();
        if typed.is_empty() {
            let files = folders.changed();
            let lately = (self.lately.iter())
                .filter(|path| files.iter().all(|file| file.path != **path))
                .take(LATELY)
                .map(|path| folders.found_file(path))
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
            let files = folders.filter(from, typed);
            return FilesFound {
                files_total: files.len() as u32,
                files,
                words,
                ..FilesFound::default()
            };
        };
        let looking = find.worth() && (find.due.is_some() || find.looking.is_some());
        let most = match looking || !find.files.is_empty() {
            true => NAMES_OVER_TEXT,
            false => MOST_NAMES,
        };
        let nothing = NamesOf::default();
        let names = self.names.get(top).unwrap_or(&nothing);
        let (files, total) = folders.find(top, &names.names, typed, most);
        let text = find.files.iter().map(|(path, lines)| {
            let path = child(top, path);
            let most = match find.whole.contains(&path) {
                true => usize::MAX,
                false => LINES_OF_FILE,
            };
            crate::found_text(&folders.found_file(&path), lines, most)
        });
        let of_each = || find.files.iter().map(|(_, lines)| lines.len());
        let lines = of_each().sum::<usize>();
        FilesFound {
            words,
            files,
            files_total: total.min(MOST_NAMES) as u32,
            files_more: total > MOST_NAMES,
            lately: Vec::new(),
            text: text.collect(),
            lines_total: lines as u32,
            lines_more: lines >= MOST_LINES || of_each().any(|lines| lines >= MOST_OF_FILE),
            searching: looking || names.asked.is_some(),
            problem: names.problem.clone().or_else(|| find.problem.clone()),
        }
    }
}

pub(super) struct Found {
    pub at: Finder,
    pub words: Given,
    /// All of a repository is searched, and not only the rows listed.
    pub all: bool,
    pub found: Shared<FilesFound>,
    pub chosen: Option<usize>,
}

fn on_screen(at: &Finder, tools: &BTreeSet<Tool>) -> bool {
    match at {
        Finder::In(Listing::Tree) => tools.contains(&Tool::Files),
        Finder::In(Listing::Folder(path)) => tools.contains(&Tool::Folder(path.clone())),
        Finder::Over => true,
    }
}

/// The folder it looks from.
fn from<'a>(at: &'a Finder, look: &'a Look) -> Option<&'a str> {
    match at {
        Finder::In(Listing::Folder(path)) => look.place(path),
        Finder::In(Listing::Tree) | Finder::Over => look.root(),
    }
}
