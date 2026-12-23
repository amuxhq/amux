//! Where every screen is made and written: one person at one device with
//! one agent, and the files the screens are written to.

use std::cell::RefCell;
use std::path::PathBuf;

use app_core::composer::ComposerAct;
use app_core::files::FileShows;
use app_core::kit::{ChatId, FileBytes, Handed, Input};
use app_core::message::{MessageAct, Picked};
use app_core::{Act, FieldId};
use app_desk::{DeskChanges, DeskCore, DeskIntent, DeskScreen, UniFfiTag};
use app_test::TestApp;
use app_world::{Machine, Step, World};
use ui_format::AttachmentView;
use ui_state::{AgentKey, BlobStatus};
use uniffi::Lower;
use wire::ByteKey;

type Then = Box<dyn FnOnce(&mut World, &mut TestApp<DeskCore>)>;

/// Where the screens go as they are made.
pub enum Screens {
    To(PathBuf),
    /// Only the one of this name, to what waits for it.
    Catch(String, RefCell<Option<Then>>),
}

impl Screens {
    pub fn to(to: PathBuf) -> Self {
        std::fs::create_dir_all(&to).expect("the folder is made");
        Self::To(to)
    }

    pub fn catch(name: &str, then: Then) -> Self {
        Self::Catch(name.to_owned(), RefCell::new(Some(then)))
    }

    pub fn caught(&self) -> bool {
        matches!(self, Self::Catch(_, then) if then.borrow().is_none())
    }

    /// What `app` shows, whole, under `name`; and beside it, under
    /// `name.held`, what the screen names but does not carry: the files it
    /// shows and the pictures it has the bytes of.
    pub fn write(&self, name: &str, w: &mut World, app: &mut TestApp<DeskCore>) {
        match self {
            Self::To(to) => {
                let whole = [handed(None, app.screen())];
                std::fs::write(to.join(name), bytes(&whole)).expect("the screen is written");
                std::fs::write(to.join(format!("{name}.held")), held(app))
                    .expect("what it holds is written");
            }
            Self::Catch(wanted, then) if wanted == name => {
                if let Some(then) = then.take() {
                    then(w, app);
                }
            }
            Self::Catch(..) => {}
        }
    }
}

pub fn handed(was: Option<&DeskScreen>, now: &DeskScreen) -> DeskChanges {
    DeskChanges::new(now.since(was), Vec::new())
}

pub fn bytes(changes: &[DeskChanges]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for one in changes {
        <DeskChanges as Lower<UniFfiTag>>::write(one.clone(), &mut bytes);
    }
    bytes
}

/// The files a screen shows and the pictures it has, as
/// `AmuxDeskScreens` reads them: a count of files, then each file's key,
/// text, bytes, colours, prose and scopes; a count of pictures, then each
/// one's key and bytes. A key, text or bytes is its length, four bytes
/// big-endian, and then itself.
fn held(app: &TestApp<DeskCore>) -> Vec<u8> {
    let screen = app.screen();
    let mut contents: Vec<ByteKey> = Vec::new();
    for files in screen.files.values() {
        for file in &files.parts.open {
            let key = match &file.shows {
                FileShows::Lines(key) | FileShows::Prose(key) => key.clone(),
                FileShows::Picture { content, .. } => content.clone(),
                _ => continue,
            };
            if !contents.contains(&key) {
                contents.push(key);
            }
        }
    }
    let mut pictures: Vec<Vec<u8>> = Vec::new();
    let page = screen.pages.new_agent.iter().flat_map(|page| &page.chips);
    let composers = screen
        .chats
        .values()
        .flat_map(|chat| &chat.parts.composer.chips);
    let chips = page.chain(composers).filter_map(|chip| match &chip.view {
        AttachmentView::Image(blob) | AttachmentView::File(blob) | AttachmentView::Video(blob) => {
            Some(blob.hash.clone())
        }
        _ => None,
    });
    let chats = screen.chats.values().flat_map(|chat| &chat.parts.bytes);
    let asked = chats
        .filter(|bytes| bytes.status == BlobStatus::Ready)
        .map(|bytes| bytes.key.0.clone());
    for hash in asked.chain(chips) {
        if !pictures.contains(&hash) {
            pictures.push(hash);
        }
    }

    let mut out = Vec::new();
    let found: Vec<_> = contents
        .into_iter()
        .filter_map(|key| app.beside(|core| core.file(&key)).map(|file| (key, file)))
        .collect();
    out.extend((found.len() as u32).to_be_bytes());
    for (key, file) in found {
        counted(&mut out, &key.0);
        counted(&mut out, file.text().as_bytes());
        counted(&mut out, file.bytes());
        <ui_format::HighlightedCode as Lower<UniFfiTag>>::write(file.code(), &mut out);
        <ui_format::Markdown as Lower<UniFfiTag>>::write(file.prose(), &mut out);
        let scopes = file.scopes();
        out.extend((scopes.len() as u32).to_be_bytes());
        for scope in scopes {
            <ui_format::CodeScope as Lower<UniFfiTag>>::write(scope, &mut out);
        }
    }
    let found: Vec<_> = pictures
        .into_iter()
        .filter_map(|hash| {
            app.beside(|core| core.blob(&hash))
                .map(|bytes| (hash, bytes))
        })
        .collect();
    out.extend((found.len() as u32).to_be_bytes());
    for (hash, bytes) in found {
        counted(&mut out, &hash);
        counted(&mut out, &bytes);
    }
    out
}

fn counted(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend((bytes.len() as u32).to_be_bytes());
    out.extend(bytes);
}

/// One person at one device with one agent.
pub struct Desk {
    pub w: World,
    /// Where the agent runs.
    pub studio: Machine,
    /// Where the person is.
    pub here: Machine,
    pub agent: AgentKey,
    pub chat: ChatId,
    pub app: TestApp<DeskCore>,
}

impl Desk {
    /// With its agent on this device and no chat open.
    pub fn begin(name: &str) -> Self {
        let mut w = World::new(1);
        let studio = w.machine("Studio");
        Self::at(w, studio, studio, name)
    }

    /// In a world made for the screen, with its agent on `studio` and the
    /// app on `here`.
    pub fn at(w: World, studio: Machine, here: Machine, name: &str) -> Self {
        let agent = studio.agent(name);
        Self::with(w, studio, here, agent)
    }

    /// The same, with an agent made for the screen.
    pub fn with(mut w: World, studio: Machine, here: Machine, agent: AgentKey) -> Self {
        let app = w.attach::<DeskCore>(here);
        let chat = here.chat(&agent);
        w.settle();
        Self {
            w,
            studio,
            here,
            agent,
            chat,
            app,
        }
    }

    pub fn open(name: &str) -> Self {
        let mut desk = Self::begin(name);
        desk.go(DeskIntent::OpenChat(desk.chat.clone()));
        desk
    }

    pub fn open_from_afar(name: &str) -> Self {
        let mut w = World::new(1);
        let studio = w.machine("Studio");
        let laptop = w.machine("Laptop");
        w.pair(studio, laptop);
        let mut desk = Self::at(w, studio, laptop, name);
        desk.go(DeskIntent::OpenChat(desk.chat.clone()));
        desk
    }

    /// Does something on screen whether or not it is offered, and lets come
    /// what comes of it.
    pub fn go(&mut self, intent: impl Into<DeskIntent>) {
        self.app.press_stale(intent.into());
        self.w.settle();
    }

    pub fn act(&mut self, act: ComposerAct) {
        self.go(Act::Composer(self.chat.clone(), act));
    }

    pub fn type_words(&mut self, text: &str) {
        self.app
            .type_into(&FieldId::Message(self.chat.clone()), text);
    }

    pub fn say(&mut self, text: &str) {
        self.type_words(text);
        self.act(ComposerAct::Send);
    }

    /// The agent does these steps, and everything comes of them.
    pub fn agent_does(&mut self, steps: &[Step]) {
        self.studio.agent_does(&self.agent, steps);
        self.w.settle();
    }

    pub fn pick(&mut self, source: u64, name: &str, mime: &str) {
        self.pick_of(source, name, mime, 48_230);
    }

    pub fn pick_of(&mut self, source: u64, name: &str, mime: &str, size: u64) {
        let file = Picked {
            source,
            name: name.to_owned(),
            mime: mime.to_owned(),
            size,
        };
        let files = vec![file];
        self.act(ComposerAct::Write(MessageAct::Attach {
            files,
            at: None,
            over: 0,
        }));
    }

    pub fn file_is(&mut self, source: u64, bytes: &[u8]) {
        let read = Ok(FileBytes::of(bytes.to_vec()));
        self.app.step(Input::FileRead { source, read });
        self.w.settle();
    }

    pub fn write(&mut self, screens: &Screens, name: &str) {
        screens.write(name, &mut self.w, &mut self.app);
    }
}

/// One white pixel.
pub const PICTURE: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0x0d, 0x49, 0x48, 0x44, 0x52, 0, 0, 0,
    1, 0, 0, 0, 1, 8, 0, 0, 0, 0, 0x3a, 0x7e, 0x9b, 0x55, 0, 0, 0, 0x0a, 0x49, 0x44, 0x41, 0x54,
    0x78, 0x9c, 0x63, 0xf8, 0x0f, 0, 1, 1, 1, 0, 0x1b, 0xb6, 0xee, 0x56, 0, 0, 0, 0, 0x49, 0x45,
    0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];
