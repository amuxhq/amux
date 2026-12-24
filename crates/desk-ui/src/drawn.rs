//! What takes a while to make for the screens: pictures read, code coloured,
//! prose taken apart, words found. It is made away from the thread the
//! person waits for, and kept here for as long as it is on screen.

use std::sync::Arc;

use app_core::ByteKey;
use app_desk::{DeskCore, DeskScreen};

use crate::contents::{self, Contents};
use crate::faces::{Face, Faces};
use crate::feed::Entries;
use crate::patch::{self, Patches};
use crate::pictures::{self, Film, Pictures};

#[derive(Default)]
pub struct Drawn {
    pub pictures: Pictures,
    pub(crate) entries: Entries,
    pub files: Contents,
    pub patches: Patches,
    pub faces: Faces,
}

/// Something to be made, by whoever has the time.
pub enum Work {
    Picture(ByteKey, Arc<[u8]>),
    File(contents::Work),
    Patch(patch::Work),
}

pub enum Made {
    Picture(ByteKey, pictures::Read),
    File(contents::Made),
    Patch(patch::Made),
    Face(Face),
}

impl Work {
    /// It takes a while. The system reads a `film`.
    pub fn run(self, film: Film) -> Made {
        match self {
            Work::Picture(key, bytes) => Made::Picture(key, pictures::read_any(&bytes, film)),
            Work::File(work) => Made::File(work.run()),
            Work::Patch(work) => Made::Patch(work.run()),
        }
    }
}

impl Drawn {
    /// What this screen needs that nobody is making yet.
    pub fn work(&mut self, desk: &DeskScreen, core: &DeskCore) -> Vec<Work> {
        let pictures = self.pictures.unread(desk, |hash| core.blob(hash));
        let pictures = pictures
            .into_iter()
            .map(|(key, bytes)| Work::Picture(key, bytes));
        let files = self.files.work(desk, |key| core.file(key)).into_iter();
        let patch = self.patches.work(desk).map(Work::Patch);
        pictures.chain(files.map(Work::File)).chain(patch).collect()
    }

    /// Makes all this screen needs before it returns, where nobody waits for
    /// a window. No system is asked for a frame of a video.
    pub fn make_all(&mut self, desk: &DeskScreen, core: &DeskCore) {
        loop {
            let work = self.work(desk, core);
            if work.is_empty() {
                break;
            }
            for work in work {
                self.take(work.run(pictures::made_up), desk);
            }
        }
    }

    pub fn take(&mut self, made: Made, desk: &DeskScreen) {
        match made {
            Made::Picture(key, read) => self.pictures.put(key, read, desk),
            Made::File(made) => self.files.take(made),
            Made::Patch(made) => self.patches.take(made),
            Made::Face(face) => self.faces.put(face),
        }
    }
}
