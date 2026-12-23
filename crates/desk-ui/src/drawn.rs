//! What takes a while to make for the screens: pictures read, code coloured,
//! prose taken apart, words found. It is made away from the thread the
//! person waits for, and kept here for as long as it is on screen.

use std::sync::Arc;

use app_core::ByteKey;
use app_desk::{DeskCore, DeskScreen};

use crate::contents::{self, Contents};
use crate::pictures::{self, Pictures};

#[derive(Default)]
pub struct Drawn {
    pub pictures: Pictures,
    pub files: Contents,
}

/// Something to be made, by whoever has the time.
pub enum Work {
    Picture(ByteKey, Arc<[u8]>),
    File(contents::Work),
}

pub enum Made {
    Picture(ByteKey, pictures::Read),
    File(contents::Made),
}

impl Work {
    /// It takes a while.
    pub fn run(self) -> Made {
        match self {
            Work::Picture(key, bytes) => {
                Made::Picture(key, pictures::read(&bytes, pictures::LONGEST))
            }
            Work::File(work) => Made::File(work.run()),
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
        pictures.chain(files.map(Work::File)).collect()
    }

    pub fn take(&mut self, made: Made, desk: &DeskScreen) {
        match made {
            Made::Picture(key, read) => self.pictures.put(key, read, desk),
            Made::File(made) => self.files.take(made),
        }
    }
}
