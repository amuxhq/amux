//! What takes a while to make for the pages: pictures read, code coloured. It
//! is made away from the thread the person waits for, and kept here, once for
//! all the pages.

use std::sync::Arc;

use app_core::ByteKey;
use app_core::reports::ReportView;
use app_phone::{PhoneCore, PhoneScreen};
use gui::paint::Pixels;
use ui_parts::contents::{self, Contents};
use ui_parts::feed::Entries;
use ui_parts::patch::{self, Patches};
use ui_parts::pictures::{self, Pictures};
pub use ui_parts::pictures::{Film, Still, read as read_picture};

#[derive(Default)]
pub struct Drawn {
    pub(crate) pictures: Pictures,
    pub(crate) patches: Patches,
    pub(crate) files: Contents,
    frozen: Option<Arc<Pixels>>,
}

/// What one view of a page keeps from when it was last described, so as to go
/// through a long list only where that changed.
#[derive(Default)]
pub struct Kept {
    pub(crate) entries: Entries,
    pub(crate) review: crate::review::Entries,
}

/// Something to be made, by whoever has the time.
pub enum Work {
    Picture(ByteKey, Arc<[u8]>),
    Patch(patch::Work),
    File(contents::Work),
}

pub enum Made {
    Picture(ByteKey, pictures::Read),
    Patch(patch::Made),
    File(contents::Made),
}

impl Work {
    /// It takes a while. The system reads a `film`.
    pub fn run(self, film: Film) -> Made {
        match self {
            // As sharp as the sharpest phone shows it.
            Work::Picture(key, bytes) => Made::Picture(key, pictures::read_any(&bytes, 1020, film)),
            Work::Patch(work) => Made::Patch(work.run()),
            Work::File(work) => Made::File(work.run()),
        }
    }
}

impl Drawn {
    /// The screen as it froze for the report being written, which only the
    /// app that froze it can read; none where it could not be photographed.
    pub fn freeze(&mut self, pixels: Option<Arc<Pixels>>) {
        self.frozen = pixels;
    }

    pub(crate) fn frozen(&self) -> Option<&Arc<Pixels>> {
        self.frozen.as_ref()
    }

    /// A picture came into sight that is not here yet. It is read once it is.
    pub fn wants(&mut self, picture: ByteKey) {
        self.pictures.wants(picture);
    }

    /// What this screen needs that nobody is making yet, and the pictures
    /// wanted.
    pub fn work(&mut self, screen: &PhoneScreen, core: &PhoneCore) -> Vec<Work> {
        if !matches!(screen.pages.report, Some(ReportView::Open(_))) {
            self.frozen = None;
        }
        let pictures = self.pictures.unread(|hash| core.blob(hash));
        let pictures = pictures
            .into_iter()
            .map(|(key, bytes)| Work::Picture(key, bytes));
        let pages = screen.frame.stack.iter().rev();
        let asks = pages.filter_map(|page| page.page.chat()).find_map(|id| {
            let asks = screen.chats.get(id)?.asks.as_ref()?;
            Some((id, &asks.card))
        });
        let patch = self.patches.work(asks).map(Work::Patch);
        let open = screen.files.values().flat_map(|pane| &pane.open);
        let files = self.files.work(open, |key| core.file(key)).into_iter();
        pictures.chain(files.map(Work::File)).chain(patch).collect()
    }

    /// Makes all this screen needs before it returns, where nobody waits for
    /// a page. No system is asked for a frame of a video.
    pub fn make_all(&mut self, screen: &PhoneScreen, core: &PhoneCore) {
        for key in pictures::shown(screen) {
            self.wants(key);
        }
        loop {
            let work = self.work(screen, core);
            if work.is_empty() {
                break;
            }
            for work in work {
                self.take(work.run(pictures::made_up));
            }
        }
    }

    pub fn take(&mut self, made: Made) {
        match made {
            Made::Picture(key, read) => self.pictures.put(key, read, |_| false),
            Made::Patch(made) => self.patches.take(made),
            Made::File(made) => self.files.take(made),
        }
    }
}
