use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use wire::ByteKey;

use super::page::{Body, OpenFile};
use super::{
    CopyFailed, FileAct, FileFind, Files, FilesAct, FilesOf, FindAct, Finder, Listing, local,
};
use crate::kit::{Given, Shared, Told, memos_off};
use crate::{
    FileCrumb, FilesFound, FilesProblem, FolderRow, FolderRowOf, LinesChanged, MarkedLines, Offer,
    Tool, Why,
};

/// The rows of a folder, in order.
pub type FolderRows = Shared<Vec<Shared<FolderRow>>>;

/// One look through files, as it is on screen.
#[derive(Clone, Debug, PartialEq)]
pub struct FilesPane {
    /// The rows of each folder on screen that has any.
    pub rows: BTreeMap<Listing, FolderRows>,
    pub parts: FilesParts,
}

impl std::ops::Deref for FilesPane {
    type Target = FilesParts;

    fn deref(&self) -> &FilesParts {
        &self.parts
    }
}

impl FilesPane {
    /// Whether there is nothing in that list but that it is being read, or
    /// why it can't be.
    pub(crate) fn lists_nothing(&self, at: &Listing) -> bool {
        let rows = self.rows.get(at);
        rows.is_none_or(|rows| match &rows[..] {
            [] => true,
            [only] => matches!(only.of, FolderRowOf::Loading | FolderRowOf::Problem { .. }),
            _ => false,
        })
    }

    pub(crate) fn reads_nothing(&self, id: u64) -> bool {
        let file = self.open.iter().find(|file| file.id == id);
        file.is_none_or(|file| matches!(file.shows, FileShows::Reading | FileShows::Not(_)))
    }
}

/// Files on screen but the rows of their folders.
#[derive(Clone, Debug, PartialEq)]
pub struct FilesParts {
    pub folders: Vec<FolderView>,
    pub refresh: RefreshView,
    pub finds: Vec<FindView>,
    pub open: Vec<FileView>,
    /// Copies that came to nothing, until they are put away.
    pub failed: Vec<CopyFailed>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RefreshView {
    pub going: bool,
    pub press: Offer,
}

/// What stands around the rows of a folder.
#[derive(Clone, Debug, PartialEq)]
pub struct FolderView {
    pub at: Listing,
    /// Where it is; as it was asked for until its device has said.
    pub path: String,
    pub name: String,
    /// `path`, with the home folder as "~".
    pub shown: String,
    pub crumbs: Vec<FileCrumb>,
    /// It is in a repository, whose names and text a search looks through.
    pub repository: bool,
    /// Why it, or a folder open in it, is shown as it was read before.
    pub not_again: Option<FilesProblem>,
    /// Starts an agent in it.
    pub new_agent: Offer,
    /// Each folder listed in it starts an agent too, with its path
    /// ([`FilesAct::NewAgent`]): a device's own files, not an agent's.
    pub agents_in_folders: bool,
    /// Each file listed in it can be opened aside too, in a place of its
    /// own ([`FilesAct::Open`] with `aside`): an agent's files, beside its
    /// chat.
    pub files_aside: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FindView {
    pub at: Finder,
    pub words: Given,
    /// Looks through all of a repository; otherwise through the names
    /// listed, and nothing else.
    pub all: bool,
    pub found: Shared<FilesFound>,
    /// Which of what is listed the arrows chose, counted through the files,
    /// those opened lately and the lines; with nothing typed over a list of
    /// files, through that list's files and folders.
    pub chosen: Option<u32>,
    pub close: Offer,
}

/// Lines one after another, counted from 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct LineRange {
    pub first: u32,
    pub last: u32,
}

/// Where a reader is in a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FileAt {
    /// The line, or the part of a page, at the top of what they see.
    pub row: u32,
    /// How far below the top it begins, in the client's own units: less
    /// than nothing when part of it is above.
    pub below: i32,
}

/// An open file. It stays as it was read until it is read again.
#[derive(Clone, Debug, PartialEq)]
pub struct FileView {
    pub id: u64,
    /// Where it is; as it was asked for until it is read.
    pub path: String,
    pub name: String,
    pub crumbs: Vec<FileCrumb>,
    pub shows: FileShows,
    /// How long the whole of it is, in bytes.
    pub size: u64,
    /// Only its start is here.
    pub cut: bool,
    pub reading: bool,
    /// Why it could not be read again, and is shown as it was.
    pub not_again: Option<FilesProblem>,
    /// What the agent changed in it, as it is on the device now.
    pub changed: Option<LinesChanged>,
    pub marks: Shared<Vec<MarkedLines>>,
    /// The lines it was opened for, to have in sight first.
    pub opens_at: Option<LineRange>,
    /// Where the reader left it, for a view made anew.
    pub left_at: Option<FileAt>,
    pub picked: Option<LineRange>,
    pub again: Offer,
    /// To its source, or back from it; for prose.
    pub turn: Offer,
    /// Names it, and the lines picked, in the message.
    pub refer: Offer,
    pub copy: Offer,
    pub let_go: Offer,
    pub show_change: Offer,
    pub save: Offer,
    pub share: Offer,
    pub edit: Offer,
    pub reveal: Offer,
    /// Opens the search of its text, for a text.
    pub find: Offer,
    pub search: Option<FileSearchView>,
    pub close: Offer,
}

/// The search of one open file's text, while it is open.
#[derive(Clone, Debug, PartialEq)]
pub struct FileSearchView {
    pub words: Given,
    /// Which match is gone to, counted from the first. Only the drawer
    /// knows how many there are: this goes on past the last of them, and
    /// below nothing before the first, round and round.
    pub at: i32,
    pub close: Offer,
}

/// What is drawn of a file. What was read of it is the core's, by its id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileShows {
    /// Nothing yet: it is being read.
    Reading,
    Not(FilesProblem),
    Empty,
    /// Its lines, numbered and coloured.
    Lines(ByteKey),
    /// What its prose says.
    Prose(ByteKey),
    Picture {
        content: ByteKey,
        mime: String,
    },
    /// It is nothing amux draws.
    Nothing,
}

/// The rows as last built, each with what it was built from.
#[derive(Debug, Default)]
pub(super) struct Built(RefCell<BTreeMap<Listing, (u64, FolderRows)>>);

/// What of a chat says what can be done with its files.
#[derive(Clone, Copy, Debug)]
pub struct AroundFiles {
    /// There is somewhere to write to the agent.
    pub takes_words: bool,
    /// Its provider started it for another agent, whose changes these are.
    pub of_another: bool,
}

impl Files {
    /// What of these files is on screen; nothing when none of it is.
    pub fn pane(
        &self,
        of: &FilesOf,
        tools: &BTreeSet<Tool>,
        around: AroundFiles,
        told: &Told,
    ) -> Option<FilesPane> {
        let listings: Vec<Listing> = (tools.iter())
            .filter_map(|tool| match tool {
                Tool::Files => Some(Listing::Tree),
                Tool::Folder(path) => Some(Listing::Folder(path.clone())),
                _ => None,
            })
            .collect();
        let rows = listings.iter().filter_map(|at| {
            let rows = self.rows(at)?;
            (!rows.is_empty()).then(|| (at.clone(), rows))
        });
        let finds = self.search.view(&self.look, tools).into_iter();
        let finds = finds.map(|find| FindView {
            close: Offer::Ready(of.act(FilesAct::Find(find.at.clone(), FindAct::Close))),
            at: find.at,
            words: find.words,
            all: find.all,
            found: find.found,
            chosen: find.chosen.map(|at| at as u32),
        });
        let here = local(of, told);
        let open = self.open.iter();
        let open = open.filter(|(id, _)| tools.contains(&Tool::File(**id)));
        let open = open.map(|(id, file)| self.file(of, *id, file, around, here));
        let pane = FilesPane {
            rows: rows.collect(),
            parts: FilesParts {
                folders: listings.iter().map(|at| self.folder(of, at)).collect(),
                refresh: RefreshView {
                    going: self.look.refreshing,
                    press: Offer::Ready(of.act(FilesAct::Refresh)),
                },
                finds: finds.collect(),
                open: open.collect(),
                failed: self.copies.iter().filter_map(|it| it.failed(of)).collect(),
            },
        };
        let FilesParts {
            folders,
            finds,
            open,
            failed,
            ..
        } = &pane.parts;
        let nothing =
            folders.is_empty() && finds.is_empty() && open.is_empty() && failed.is_empty();
        (!nothing).then_some(pane)
    }

    fn place<'a>(&'a self, at: &'a Listing) -> Option<&'a str> {
        match at {
            Listing::Tree => self.look.root(),
            Listing::Folder(path) => self.look.place(path),
        }
    }

    fn rows(&self, at: &Listing) -> Option<FolderRows> {
        let place = self.place(at)?;
        let build = || {
            let rows = match at {
                Listing::Tree => self.look.folders.tree(place).rows,
                Listing::Folder(asked) => self.look.folders.page(asked, place).rows,
            };
            Shared::new(rows.into_iter().map(Shared::new).collect())
        };
        if memos_off() {
            return Some(build());
        }
        let mut built = self.built.0.borrow_mut();
        let now = self.look.revision;
        let (from, rows) = built.entry(at.clone()).or_insert_with(|| (now, build()));
        if *from != now {
            (*from, *rows) = (now, build());
        }
        Some(rows.clone())
    }

    fn folder(&self, of: &FilesOf, at: &Listing) -> FolderView {
        let folders = &self.look.folders;
        let path = self.place(at).unwrap_or_default();
        let repository = folders.repository_of(path);
        let listed = folders.listed.get(path);
        let new_agent = match of.chat() {
            None if listed.is_some_and(|listed| listed.answer.is_some()) => {
                Offer::Ready(of.act(FilesAct::NewAgent(path.to_owned())))
            }
            _ => Offer::Hidden,
        };
        FolderView {
            at: at.clone(),
            name: folders.name(path),
            shown: folders.shown(path),
            crumbs: match listed {
                Some(_) => folders.crumbs(path, repository),
                None => Vec::new(),
            },
            // An agent's folder nearly always is in one, and what its search
            // says of itself should not change once the folder is read.
            repository: match listed.and_then(|listed| listed.answer.as_ref()) {
                None => repository.is_some() || of.chat().is_some(),
                Some(_) => repository.is_some(),
            },
            not_again: self.look.not_again(path).cloned(),
            agents_in_folders: of.chat().is_none(),
            files_aside: of.chat().is_some(),
            new_agent,
            path: path.to_owned(),
        }
    }

    fn file(
        &self,
        of: &FilesOf,
        id: u64,
        file: &OpenFile,
        around: AroundFiles,
        here: bool,
    ) -> FileView {
        let folders = &self.look.folders;
        let act = |act| Offer::Ready(of.act(FilesAct::File(id, act)));
        let offer = |offered: bool, then| match offered {
            true => act(then),
            false => Offer::Hidden,
        };
        let read = file.read.as_ref();
        let body = read.map(|read| read.body);
        let text = read.is_some_and(|read| read.is_text());
        let path = file.path().unwrap_or(&file.link.path);
        let content = || file.content().map(|(id, _)| id.clone()).unwrap_or_default();
        let shows = match (body, &file.problem) {
            (None, Some(why)) => FileShows::Not(why.clone()),
            (None, None) => FileShows::Reading,
            (Some(Body::Empty), _) => FileShows::Empty,
            (Some(Body::Prose), _) if !file.source => FileShows::Prose(content()),
            (Some(Body::Text | Body::Prose), _) => FileShows::Lines(content()),
            (Some(Body::Picture(mime)), _) => FileShows::Picture {
                content: content(),
                mime: mime.to_owned(),
            },
            (Some(Body::Nothing), _) => FileShows::Nothing,
        };
        let cut = text && read.is_some_and(|read| read.cut);
        let marks = self.look.marks(path);
        let changed = marks.and_then(|marks| marks.changed);
        let busy = self.copies.iter().any(|copy| copy.is_of(id));
        let take = |offered: bool, then| match busy && offered {
            true => Offer::Disabled(Why::Working),
            false => offer(offered, then),
        };
        FileView {
            id,
            name: folders.name(path),
            crumbs: read.map_or_else(Vec::new, |read| {
                folders.crumbs(path, read.head.repository.as_deref())
            }),
            path: path.to_owned(),
            shows,
            size: read.map_or(0, |read| read.head.size),
            cut,
            reading: file.is_reading(),
            not_again: file.problem.clone().filter(|_| read.is_some()),
            changed,
            marks: marks.map_or_else(Shared::default, |marks| marks.lines.clone()),
            opens_at: file.named(),
            left_at: file.at().copied(),
            picked: file.picked,
            again: act(FileAct::Again),
            turn: offer(body == Some(Body::Prose), FileAct::Turn),
            refer: match (read, of.chat()) {
                (Some(_), Some(_)) if around.takes_words => act(FileAct::Refer { at: None }),
                (Some(_), Some(_)) => Offer::Disabled(Why::TakesNoMessage),
                _ => Offer::Hidden,
            },
            copy: offer(file.picked.is_some(), FileAct::Copy),
            let_go: offer(file.picked.is_some(), FileAct::LetGo),
            show_change: offer(changed.is_some() && !around.of_another, FileAct::ShowChange),
            save: take(read.is_some() && !here, FileAct::Save),
            share: take(read.is_some() && !cut, FileAct::Share),
            edit: offer(text && here, FileAct::Edit),
            reveal: offer(read.is_some() && here, FileAct::Reveal),
            find: offer(text, FileAct::Find(FileFind::Open)),
            search: file.search.as_ref().map(|search| FileSearchView {
                words: search.words.given(),
                at: search.at,
                close: act(FileAct::Find(FileFind::Close)),
            }),
            close: act(FileAct::Close),
        }
    }
}
