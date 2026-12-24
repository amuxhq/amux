//! What takes a while to make for the screens: pictures read, code coloured,
//! prose taken apart, words found. It is made away from the thread the
//! person waits for, and kept here for as long as it is on screen.

use std::collections::HashSet;
use std::sync::Arc;

use app_core::ByteKey;
use app_desk::{DeskCore, DeskScreen};
use ui_parts::contents::{self, Contents};
use ui_parts::feed::Entries;
use ui_parts::patch::{self, Patches};
use ui_parts::pictures::{self, Film, LONGEST, Pictures};

use crate::faces::{Face, Faces};
use crate::open_chat;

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
            Work::Picture(key, bytes) => {
                Made::Picture(key, pictures::read_any(&bytes, LONGEST, film))
            }
            Work::File(work) => Made::File(work.run()),
            Work::Patch(work) => Made::Patch(work.run()),
        }
    }
}

impl Drawn {
    /// What this screen needs that nobody is making yet.
    pub fn work(&mut self, desk: &DeskScreen, core: &DeskCore) -> Vec<Work> {
        for key in pictures::shown(desk) {
            self.pictures.wants(key);
        }
        let pictures = self.pictures.unread(|hash| core.blob(hash));
        let pictures = pictures
            .into_iter()
            .map(|(key, bytes)| Work::Picture(key, bytes));
        let open = desk.files.values().flat_map(|pane| &pane.open);
        let files = self.files.work(open, |key| core.file(key)).into_iter();
        let asks = open_chat(desk).and_then(|(id, chat)| Some((id, &chat.asks.as_ref()?.card)));
        let patch = self.patches.work(asks).map(Work::Patch);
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
            Made::Picture(key, read) => {
                let shown: HashSet<_> = pictures::shown(desk).collect();
                self.pictures.put(key, read, |key| shown.contains(key));
            }
            Made::File(made) => self.files.take(made),
            Made::Patch(made) => self.patches.take(made),
            Made::Face(face) => self.faces.put(face),
        }
    }
}
