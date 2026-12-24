//! Looking through the files on a device, from a chat with one of its
//! agents or from the device itself.
//!
//! Folders and files are read as they are shown and again when somebody
//! asks, or when the agent's own changes move: nothing is watched, and a
//! file never changes under its reader.
//!
//! `look` holds the folders and what the agent changed, `search` the names
//! and the words in them, `page` the files open, `copy` those on their way
//! off the device, `view` what is shown.

mod content;
mod copy;
pub mod file_page;
mod look;
mod page;
mod search;
pub mod tree;
mod view;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

pub use content::FileContent;
pub use copy::CopyFailed;
use ui_format::FileLink;
pub use view::{
    AroundFiles, FileAt, FileSearchView, FileShows, FileView, FilesPane, FilesPart, FilesParts,
    FindView, FolderRows, FolderView, FoldersMoved, LineRange, RefreshView,
};
use wire::ByteKey;

use crate::kit::{ChatId, Cx, Edit, Failure, ProfileId, Told};
use crate::{Act, FilesProblem, Tool};

/// Whose files: those an agent works among, with what it changed marked, or
/// all of a device's, from its home.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, uniffi::Enum)]
pub enum FilesOf {
    Agent(ChatId),
    Device { profile: ByteKey, host: ByteKey },
}

impl FilesOf {
    pub(crate) fn device(profile: &[u8], host: &[u8]) -> Self {
        Self::Device {
            profile: ByteKey(profile.to_vec()),
            host: ByteKey(host.to_vec()),
        }
    }

    /// The profile the device they are on is paired in.
    pub fn profile(&self) -> &ProfileId {
        match self {
            FilesOf::Agent(chat) => &chat.profile,
            FilesOf::Device { profile, .. } => &profile.0,
        }
    }

    /// The device they are on.
    pub fn host(&self) -> &[u8] {
        match self {
            FilesOf::Agent(chat) => &chat.agent.host,
            FilesOf::Device { host, .. } => &host.0,
        }
    }

    fn chat(&self) -> Option<&ChatId> {
        match self {
            FilesOf::Agent(chat) => Some(chat),
            FilesOf::Device { .. } => None,
        }
    }

    fn act(&self, act: FilesAct) -> Act {
        Act::Files(self.clone(), act)
    }
}

/// A list of one folder's things.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, uniffi::Enum)]
pub enum Listing {
    /// Open folders have theirs under them.
    Tree,
    /// A folder on a page of its own, by the path it was asked for; none is
    /// where the files start.
    Folder(String),
}

/// A search, by what it looks through.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, uniffi::Enum)]
pub enum Finder {
    In(Listing),
    /// Over the chat, with no list of files on screen.
    Over,
}

/// What a person does to files.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum FilesAct {
    /// Opens a folder in the tree, or closes it.
    Toggle(String),
    /// Goes to a folder.
    Folder(String),
    /// Reads the folders, the search and the files on screen again.
    Refresh,
    Find(Finder, FindAct),
    /// Opens a file: in place of the one beside the tree, or aside.
    Open {
        link: FileLink,
        aside: bool,
    },
    /// Opens a file a step changed, at the change. Nobody asked for the line,
    /// so it is not picked.
    OpenStep(FileLink),
    /// Opens a changed file where a review names it: from the top of the
    /// repository, at the line being read.
    OpenChanged {
        path: String,
        line: Option<u32>,
    },
    /// Does something to an open file.
    File(u64, FileAct),
    /// Starts an agent in this folder of the device: the one shown, or one
    /// listed in it.
    NewAgent(String),
    /// Puts away word of a copy that came to nothing.
    PutAway(ByteKey),
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum FindAct {
    Open,
    Typed(Edit),
    /// Takes away the words searched for, from the field too.
    Clear,
    /// Shows every line found in this file.
    Whole(String),
    /// Chooses the next of what is listed, or the one before.
    Choose(bool),
    /// Opens the one chosen, or the first found.
    Go {
        aside: bool,
    },
    Close,
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum FileAct {
    /// Reads it again, as it is now.
    Again,
    /// Between what it is drawn as and its source.
    Turn,
    /// Picks a line; with `stretch`, every line from the one picked first.
    /// The only line picked, pressed again, is let go.
    Pick {
        line: u32,
        stretch: bool,
    },
    LetGo,
    /// The reader moved it.
    At(FileAt),
    /// Names the file, and the lines picked, in the message: at this place,
    /// counted in UTF-16 units, or at its end.
    Refer {
        at: Option<u32>,
    },
    /// Copies the lines picked, as they are in the file.
    Copy,
    /// Goes to its changes in the review.
    ShowChange,
    /// Writes the whole of it to this device, where the person says.
    Save,
    /// Hands the whole of it to the system to share.
    Share,
    /// Opens it in an editor on this device.
    Edit,
    /// Shows it in its folder on this device.
    Reveal,
    /// Searches its text, in a field of its own.
    Find(FileFind),
    Close,
}

/// The search of one open file. What it finds is the drawer's to work out,
/// with [`FileContent::find`], away from the thread the person waits for.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum FileFind {
    Open,
    /// Looks for these words from the start, whether it was open or not.
    For(String),
    Typed(Edit),
    /// To the next match, or the one before; past the last is the first.
    Step(bool),
    Close,
}

/// What something done to files means for the rest of the app.
#[derive(Clone, Debug, PartialEq)]
pub enum FilesNews {
    /// They go to this folder.
    Folder(String),
    /// This file is open, and on screen beside the tree or aside.
    File {
        id: u64,
        aside: bool,
    },
    Closed(u64),
    /// A page to draw as a browser does, at this path on the device.
    Page(String),
    /// A place in a file goes into the message.
    Refer {
        reference: String,
        at: Option<u32>,
    },
    /// To a file's changes, at this line of it as it is now.
    Change {
        path: String,
        line: Option<u32>,
    },
    NewAgent {
        path: String,
        /// None where its device has not said.
        in_repository: Option<bool>,
    },
}

#[derive(Debug, Default)]
pub struct Files {
    look: look::Look,
    search: search::Search,
    open: BTreeMap<u64, page::OpenFile>,
    /// The number of the last file opened.
    last: u64,
    copies: Vec<copy::Copying>,
    built: view::Built,
}

impl Files {
    pub fn act(&mut self, of: &FilesOf, act: FilesAct, cx: &mut Cx<'_>) -> Option<FilesNews> {
        match act {
            FilesAct::Toggle(path) => self.look.toggle(path),
            FilesAct::Folder(path) => {
                self.search.close(&Finder::Over);
                return Some(FilesNews::Folder(path));
            }
            FilesAct::Refresh => {
                self.look.refresh();
                for file in self.open.values_mut() {
                    file.read_again();
                }
                self.search.again(cx.now);
            }
            FilesAct::Find(at, FindAct::Go { aside }) => {
                let act = self.search.go(&at, aside, &self.look)?;
                return self.act(of, act, cx);
            }
            FilesAct::Find(at, act) => self.search.act(at, act, &self.look, cx.now),
            FilesAct::Open { link, aside } => {
                // Found by the search over the chat, which is over.
                self.search.close(&Finder::Over);
                let page = of.chat().is_some() && crate::opens_as_page(&link);
                let opened = page::OpenFile::new(link, false, page, aside);
                return self.opened(opened);
            }
            FilesAct::OpenStep(link) => {
                let page = of.chat().is_some() && crate::opens_as_page(&link);
                let mut file = page::OpenFile::new(link, false, page, false);
                file.picks = false;
                return self.opened(file);
            }
            FilesAct::OpenChanged { path, line } => {
                let link = FileLink {
                    line,
                    ..FileLink::whole(&path)
                };
                return self.opened(page::OpenFile::new(link, true, false, false));
            }
            FilesAct::File(id, act) => return self.act_on(of, id, act, cx),
            FilesAct::NewAgent(path) => {
                let in_repository = self.look.folders.in_repository(&path);
                return Some(FilesNews::NewAgent {
                    path,
                    in_repository,
                });
            }
            FilesAct::PutAway(copy) => self.copies.retain(|one| !one.failed_as(&copy)),
        }
        None
    }

    /// One drawn as a browser does is shown once it is known to be there.
    fn opened(&mut self, file: page::OpenFile) -> Option<FilesNews> {
        self.last += 1;
        let news = file.shown();
        self.open.insert(self.last, file);
        news.map(|aside| FilesNews::File {
            id: self.last,
            aside,
        })
    }

    /// Shows a folder in the tree: opened with those around it, or as the
    /// top of it where it is outside.
    pub fn look_at(&mut self, path: &str) {
        self.look.look_at(path);
    }

    /// Whether two folders asked for are one, as far as their device has
    /// said: a page asked for by none is where the files start.
    pub fn same_folder(&self, one: &str, other: &str) -> bool {
        one == other
            || self
                .found(one)
                .is_some_and(|at| self.found(other) == Some(at))
    }

    fn found<'a>(&'a self, asked: &'a str) -> Option<&'a str> {
        let place = self.look.place(asked)?;
        self.look.place(place)
    }

    /// What an open file is called.
    pub fn name(&self, id: u64) -> Option<String> {
        let file = self.open.get(&id)?;
        let path = file.path().unwrap_or(&file.link.path);
        Some(self.look.folders.name(path))
    }

    /// Whether an open file has a search over it.
    pub fn searches(&self, id: u64) -> bool {
        self.open.get(&id).is_some_and(|file| file.search.is_some())
    }

    /// Lets a file go that is no longer on screen anywhere.
    pub fn close(&mut self, id: u64) {
        self.open.remove(&id);
    }

    /// Whether a file is still on its way off the device.
    pub fn holds(&self) -> bool {
        self.copies.iter().any(copy::Copying::going)
    }

    /// Nothing more comes of what is going on.
    pub fn let_go(&mut self, cx: &mut Cx<'_>) {
        for copy in self.copies.drain(..) {
            copy.stop(cx);
        }
    }

    /// The contents a screen names by this id.
    pub fn content(&self, id: &ByteKey) -> Option<Arc<FileContent>> {
        let open = self.open.values().filter_map(page::OpenFile::content);
        let copied = self.copies.iter().filter_map(copy::Copying::content);
        let mut all = open.chain(copied);
        let (_, content) = all.find(|(one, _)| one == id)?;
        Some(content.clone())
    }

    /// `tools` is what of these files is on screen; none when they are not.
    pub fn settle(
        &mut self,
        of: &FilesOf,
        tools: Option<&BTreeSet<Tool>>,
        cx: &mut Cx<'_>,
    ) -> Vec<FilesNews> {
        for copy in &mut self.copies {
            copy.settle(of, cx);
        }
        self.copies.retain(|copy| !copy.is_over());
        if tools.is_none() {
            self.search.close(&Finder::Over);
        }
        let nothing = BTreeSet::new();
        let tools = tools.unwrap_or(&nothing);
        let followed = self.look.follow(of, cx.told());
        if followed.changed {
            self.search.changed();
        }
        if followed.back {
            self.search.back(cx.now);
        }
        let mut news = Vec::new();
        loop {
            let needs = self.needs(tools);
            let mut moved = self.look.settle(of, &needs, cx);
            let ids: Vec<u64> = self.open.keys().copied().collect();
            for id in ids {
                moved |= self.settle_file(of, id, cx, &mut news);
            }
            if !moved {
                break;
            }
        }
        self.search.settle(of, &self.look, tools, cx);
        news
    }

    fn needs(&self, tools: &BTreeSet<Tool>) -> look::Needs {
        let shown = tools.iter().filter_map(|tool| match tool {
            Tool::Folder(path) => Some(path.clone()),
            _ => None,
        });
        let places = self.open.values().filter_map(page::OpenFile::path);
        look::Needs {
            tree: tools.contains(&Tool::Files),
            pages: shown.collect(),
            start: !self.open.is_empty() || self.search.over(),
            lines_of: places
                .filter_map(|path| self.look.folders.relative(path))
                .collect(),
        }
    }
}

/// What a call that failed says of the folder or the file it was about.
fn problem(why: &Failure, folder: bool) -> FilesProblem {
    let refused = match why {
        Failure::Refused(error) => Some(error),
        Failure::NotSent(_) | Failure::Unsure(_) => None,
    };
    FilesProblem::of(refused, folder)
}

/// Whether the files are on the device the person is at.
fn local(of: &FilesOf, told: &Told) -> bool {
    let fleet = told.fleet_so_far(of.profile());
    let host = fleet.and_then(|fleet| fleet.host(of.host()));
    host.is_some_and(wire::HostEntry::here)
}
