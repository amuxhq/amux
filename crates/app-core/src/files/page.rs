//! A file that is open, as it was when it was read.

use std::sync::Arc;

use attachments::native_image;
use ui_format::{FileLink, file_path};
use wire::read_file_response::Part;
use wire::{ByteKey, FileHead};

use super::{
    FileAct, FileAt, FileContent, FileFind, Files, FilesNews, FilesOf, LineRange, copy, problem,
};
use crate::kit::{Cx, Effect, Field, Listening, Words};
use crate::{DrawnAs, FilesProblem, drawn_as, file_reference};

/// The most of a text that is shown. A longer one is data more than
/// reading: it is cut here, and says so.
const MOST_TEXT: usize = 8 << 20;
/// The largest picture drawn.
const MOST_PICTURE: usize = 64 << 20;

#[derive(Debug)]
pub(super) struct OpenFile {
    pub link: FileLink,
    /// Its path is from the top of the agent's repository.
    from_top: bool,
    /// The lines its link names were asked for, and so are picked.
    pub picks: bool,
    /// It is drawn as a browser does, if it is there.
    page: bool,
    aside: bool,
    /// It is to be read, again or for the first time.
    due: bool,
    reading: Option<Reading>,
    pub read: Option<Read>,
    /// Why the last reading came to nothing.
    pub problem: Option<FilesProblem>,
    /// The source of prose is shown.
    pub source: bool,
    picked_first: u32,
    pub picked: Option<LineRange>,
    /// Where the reader is in it as it reads, and in its lines.
    places: [Option<FileAt>; 2],
    /// What its text is searched for, while that is open.
    pub search: Option<InFile>,
}

/// The search of an open file's text.
#[derive(Debug, Default)]
pub(super) struct InFile {
    pub words: Field,
    /// How many matches on from the first the reader stepped.
    pub at: i32,
}

#[derive(Debug)]
struct Reading {
    stream: Listening<wire::ReadFileResponse>,
    path: String,
    head: Option<FileHead>,
    bytes: Vec<u8>,
    /// How much of it is wanted, once its start has said what it is.
    most: Option<usize>,
    /// How many lines end in what was read, counted as it comes so that
    /// no one step goes through all of a long file.
    ends: u32,
    /// It was not where it was looked for first.
    elsewhere: bool,
}

#[derive(Debug)]
pub(super) struct Read {
    pub head: FileHead,
    /// It is longer than what was read.
    pub cut: bool,
    pub body: Body,
    /// How many lines it has, for a text.
    pub lines: u32,
    content: Option<(ByteKey, Arc<FileContent>)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Body {
    Empty,
    Text,
    Prose,
    Picture(&'static str),
    Nothing,
}

impl Read {
    pub fn content(&self) -> Option<&(ByteKey, Arc<FileContent>)> {
        self.content.as_ref()
    }

    /// Whether what was read is all there is.
    pub fn whole(&self) -> bool {
        !self.cut && self.body != Body::Nothing
    }

    pub fn is_text(&self) -> bool {
        matches!(self.body, Body::Text | Body::Prose)
    }
}

impl OpenFile {
    pub fn new(link: FileLink, from_top: bool, page: bool, aside: bool) -> Self {
        Self {
            // A line is a place in the source alone.
            source: link.line.is_some(),
            link,
            from_top,
            picks: !from_top,
            page,
            aside,
            due: true,
            reading: None,
            read: None,
            problem: None,
            picked_first: 0,
            picked: None,
            places: [None, None],
            search: None,
        }
    }

    /// Whether it is on screen, and how.
    pub fn shown(&self) -> Option<bool> {
        (!self.page).then_some(self.aside)
    }

    /// Where it is on its device, once it was read.
    pub fn path(&self) -> Option<&str> {
        self.read.as_ref().map(|read| read.head.path.as_str())
    }

    pub fn content(&self) -> Option<&(ByteKey, Arc<FileContent>)> {
        self.read.as_ref()?.content()
    }

    pub fn read_again(&mut self) {
        self.due = true;
    }

    pub fn is_reading(&self) -> bool {
        self.due || self.reading.is_some()
    }

    /// Whether its own lines are drawn, rather than what they say.
    fn in_lines(&self) -> usize {
        let prose = self.read.as_ref().is_some_and(|it| it.body == Body::Prose);
        usize::from(self.source || !prose)
    }

    pub fn at(&self) -> Option<&FileAt> {
        self.places[self.in_lines()].as_ref()
    }

    /// The line its link named, or the last there is.
    pub fn named(&self) -> Option<LineRange> {
        let lines = self.read.as_ref().filter(|read| read.is_text())?.lines;
        let first = self.link.line?.clamp(1, lines);
        let last = self.link.last_line.unwrap_or(first).clamp(first, lines);
        Some(LineRange { first, last })
    }

    fn pick(&mut self, line: u32, stretch: bool) {
        let Some(read) = self.read.as_ref().filter(|read| read.is_text()) else {
            return;
        };
        let line = line.clamp(1, read.lines);
        let only = LineRange {
            first: line,
            last: line,
        };
        if self.picked == Some(only) {
            self.picked = None;
        } else if stretch && self.picked.is_some() {
            self.picked = Some(LineRange {
                first: self.picked_first.min(line),
                last: self.picked_first.max(line),
            });
        } else {
            self.picked_first = line;
            self.picked = Some(only);
        }
    }

    fn take(&mut self, mut read: Read) {
        // What reads the same keeps its name, so nothing made of it is made
        // again and what is on screen stays.
        let was = self.content().filter(|(_, was)| {
            let now = read.content.as_ref();
            now.is_some_and(|(_, now)| now == was)
        });
        if was.is_some() {
            read.content = was.cloned();
        }
        let first = self.read.is_none();
        let lines = read.lines;
        self.problem = None;
        self.read = Some(read);
        if first && self.picks {
            self.picked = self.named();
            self.picked_first = self.picked.map_or(0, |picked| picked.first);
        }
        self.picked = self.picked.filter(|picked| picked.last <= lines);
    }
}

impl Reading {
    /// Takes in what came of it. Says when that is all that is wanted.
    fn hear(&mut self, part: Option<Part>) -> bool {
        let bytes = match part {
            Some(Part::Head(head)) => {
                self.head = Some(head);
                return false;
            }
            Some(Part::Bytes(bytes)) => bytes,
            None => return false,
        };
        let size = self.head.as_ref().map_or(0, |head| head.size);
        let most = *self.most.get_or_insert_with(|| {
            let most = match drawn_as(&bytes) {
                DrawnAs::Picture if size <= MOST_PICTURE as u64 => MOST_PICTURE,
                DrawnAs::Text => MOST_TEXT,
                // Its host stops reading there.
                DrawnAs::Picture | DrawnAs::Nothing => 0,
            };
            // All at once, so no piece waits for those before it to be
            // moved out of its way.
            self.bytes.reserve(size.min(most as u64) as usize);
            most
        });
        let kept = bytes.len().min(most.saturating_sub(self.bytes.len()));
        self.ends += bytes[..kept].iter().filter(|byte| **byte == b'\n').count() as u32;
        self.bytes.extend_from_slice(&bytes);
        if self.bytes.len() <= most {
            return false;
        }
        if most > 0 {
            self.bytes.truncate(most);
        }
        true
    }

    fn finish(self, cut: bool, cx: &mut Cx<'_>) -> Option<Read> {
        let (head, ends) = (self.head?, self.ends);
        let picture = native_image(&self.bytes);
        let (body, content, lines) = match picture {
            Some(_) if cut => (Body::Nothing, None, 0),
            Some(mime) => {
                let content = FileContent::picture_of(&head.path, self.bytes);
                (Body::Picture(mime), Some(content), 0)
            }
            None => match crate::file_text(self.bytes, cut) {
                None => (Body::Nothing, None, 0),
                Some(text) => {
                    let lines = ends + u32::from(!text.is_empty() && !text.ends_with('\n'));
                    let name = head.path.rsplit(['/', '\\']).next().unwrap_or_default();
                    let body = match text.is_empty() {
                        true => Body::Empty,
                        false if crate::is_prose(name) => Body::Prose,
                        false => Body::Text,
                    };
                    (body, Some(FileContent::text_of(&head.path, text)), lines)
                }
            },
        };
        Some(Read {
            head,
            cut,
            body,
            lines,
            content: content.map(|content| (ByteKey(cx.new_id()), Arc::new(content))),
        })
    }
}

impl Files {
    pub(super) fn act_on(
        &mut self,
        of: &FilesOf,
        id: u64,
        act: FileAct,
        cx: &mut Cx<'_>,
    ) -> Option<FilesNews> {
        let file = self.open.get_mut(&id)?;
        match act {
            FileAct::Again => file.read_again(),
            FileAct::Turn => file.source = !file.source,
            FileAct::Pick { line, stretch } => file.pick(line, stretch),
            FileAct::LetGo => file.picked = None,
            FileAct::At(at) => file.places[file.in_lines()] = Some(at),
            FileAct::Refer { at } => {
                let path = file.path()?;
                let place = self.look.folders.relative(path);
                let place = place.unwrap_or_else(|| path.to_owned());
                let picked = file.picked.take();
                let (first, last) = (picked.map(|it| it.first), picked.map(|it| it.last));
                return Some(FilesNews::Refer {
                    reference: file_reference(&place, first, last),
                    at,
                });
            }
            FileAct::Copy => {
                let ((_, content), picked) = (file.content()?, file.picked?);
                cx.effect(Effect::Copy(content.lines(picked.first, picked.last)));
            }
            FileAct::ShowChange => {
                let path = self.look.folders.relative(file.path()?)?;
                let line = file.places[1].as_ref().map(|at| at.row);
                return Some(FilesNews::Change { path, line });
            }
            FileAct::Save | FileAct::Share => {
                let read = file.read.as_ref()?;
                let share = act == FileAct::Share;
                if !self.copies.iter().any(|copy| copy.is_of(id)) {
                    self.copies
                        .push(copy::Copying::new(of, id, read, share, cx));
                }
            }
            FileAct::Edit => cx.effect(Effect::EditFile(file.path()?.to_owned())),
            FileAct::Reveal => cx.effect(Effect::RevealFile(file.path()?.to_owned())),
            FileAct::Find(FileFind::Open) => {
                // What is found is placed in the source; prose drawn as it
                // reads could light none of it.
                file.source = true;
                file.search.get_or_insert_default();
            }
            FileAct::Find(FileFind::For(words)) => {
                file.source = true;
                let search = file.search.get_or_insert_default();
                search.words.give(Words::plain(words));
                search.at = 0;
            }
            FileAct::Find(FileFind::Typed(edit)) => {
                if let Some(search) = &mut file.search {
                    let was = search.words.words().text.clone();
                    search.words.edit(edit);
                    if search.words.words().text != was {
                        search.at = 0;
                    }
                }
            }
            FileAct::Find(FileFind::Step(on)) => {
                if let Some(search) = &mut file.search {
                    search.at += if on { 1 } else { -1 };
                }
            }
            FileAct::Find(FileFind::Close) => file.search = None,
            FileAct::Close => {
                self.open.remove(&id);
                return Some(FilesNews::Closed(id));
            }
        }
        None
    }

    /// Reads it, and says whether that came to anything.
    pub(super) fn settle_file(
        &mut self,
        of: &FilesOf,
        id: u64,
        cx: &mut Cx<'_>,
        news: &mut Vec<FilesNews>,
    ) -> bool {
        let Self { look, open, .. } = self;
        let Some(file) = open.get_mut(&id) else {
            return false;
        };
        let top = || look.folders.repository.as_deref();
        let read = |path: String, elsewhere, cx: &mut Cx<'_>| Reading {
            stream: (cx.host(of.profile(), of.host()))
                .listen(wire::ReadFileRequest { path: path.clone() }),
            path,
            head: None,
            bytes: Vec::new(),
            most: None,
            ends: 0,
            elsewhere,
        };
        let path = match (file.path(), look.start()) {
            (Some(path), _) => Some(path.to_owned()),
            (None, _) if file.from_top && !look.knows_start() => None,
            (None, Some(start)) => {
                let from = top().filter(|_| file.from_top).unwrap_or(start);
                Some(file_path(from, &file.link.path))
            }
            (None, None) => None,
        };
        if file.due
            && let Some(path) = path
        {
            // One asked for twice is as it was when last asked for.
            file.reading = Some(read(path, false, cx));
            file.due = false;
        }
        let Some(reading) = &mut file.reading else {
            return false;
        };
        let mut done = false;
        while !done && let Some(part) = cx.next(&mut reading.stream) {
            done = reading.hear(part.part);
        }
        if file.page
            && let Some(head) = &reading.head
        {
            news.push(FilesNews::Page(head.path.clone()));
            open.remove(&id);
            return true;
        }
        let ended = match done {
            true => Some(None),
            false => cx.ended(&reading.stream),
        };
        let Some(ended) = ended else { return false };
        let Some(why) = ended else {
            let finished = file
                .reading
                .take()
                .and_then(|reading| reading.finish(done, cx));
            match finished {
                Some(read) => {
                    let path = read.head.path.clone();
                    if file.read.is_none() {
                        look.reveal(&path);
                    }
                    file.take(read);
                    self.search.opened(path);
                }
                None => file.fail(FilesProblem::Offline, news, id),
            }
            return true;
        };
        let why = problem(&why, false);
        // A message names a file from the top of the agent's repository,
        // which the agent's folder can be anywhere below.
        if why == FilesProblem::Gone && file.read.is_none() && !reading.elsewhere {
            if of.chat().is_some() && !look.knows_start() {
                return false;
            }
            let from_top = top().map(|top| file_path(top, &file.link.path));
            if let Some(from_top) = from_top.filter(|path| *path != reading.path) {
                file.reading = Some(read(from_top, true, cx));
                return false;
            }
        }
        file.reading = None;
        file.fail(why, news, id);
        true
    }
}

impl OpenFile {
    /// One that was to be a page says why it is none as a file does.
    fn fail(&mut self, why: FilesProblem, news: &mut Vec<FilesNews>, id: u64) {
        self.problem = Some(why);
        if std::mem::take(&mut self.page) {
            let aside = self.aside;
            news.push(FilesNews::File { id, aside });
        }
    }
}
