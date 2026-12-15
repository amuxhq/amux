//! Writes the desktop app's screens for its native side to draw and test
//! with, each made by its core in front of devices that run in memory.
//!
//! `desk-stories DIR` writes one file a screen, the bytes a
//! [`DeskChanges`] crosses to Swift and Kotlin as: the first hand-over of an
//! app that stands there, which has the whole screen. `steps` is instead
//! every hand-over of one long visit, one after another and counted first,
//! with the whole screen it ended at last.

use std::path::{Path, PathBuf};

use app_core::composer::ComposerAct;
use app_core::feed::FeedAct;
use app_core::kit::{ChatId, FileBytes, Handed, Input};
use app_core::message::{MessageAct, Picked};
use app_core::{Act, FieldId};
use app_desk::{DeskChanges, DeskCore, DeskIntent, DeskScreen, Shows, ToolsAct, UniFfiTag};
use app_test::TestApp;
use app_world::{Machine, Step, World};
use ui_state::AgentKey;
use uniffi::Lower;

fn main() {
    let to = std::env::args_os().nth(1).map(PathBuf::from);
    let to = to.expect("where to write the screens");
    std::fs::create_dir_all(&to).expect("the folder is made");

    let write = |name: &str, desk: &Desk| {
        let whole = [handed(None, desk.app.screen())];
        std::fs::write(to.join(name), bytes(&whole)).expect("the screen is written");
    };
    composer(&write);
    steps(&to);
}

fn handed(was: Option<&DeskScreen>, now: &DeskScreen) -> DeskChanges {
    DeskChanges::new(now.since(was), Vec::new())
}

fn bytes(changes: &[DeskChanges]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for one in changes {
        <DeskChanges as Lower<UniFfiTag>>::write(one.clone(), &mut bytes);
    }
    bytes
}

/// A composer in each state that changes how it is drawn.
fn composer(write: &dyn Fn(&str, &Desk)) {
    let mut desk = Desk::open("fix-login");
    write("composer-empty", &desk);
    desk.type_words("Keep the **old cookie** until the new one is checked.\nThen run `just test`.");
    write("composer-written", &desk);

    let mut desk = Desk::open("fix-login");
    desk.type_words("It looks like ");
    desk.pick(1, "login.png", "image/png");
    desk.file_is(1, PICTURE);
    desk.type_words(" and the log says why: ");
    desk.pick(2, "server.log", "text/plain");
    write("composer-files", &desk);

    let mut desk = Desk::open("fix-login");
    desk.type_words("/");
    write("composer-commands", &desk);
    desk.type_words("rename ");
    desk.pick_of(3, "recording.mov", "video/quicktime", 1 << 40);
    write("composer-refused", &desk);

    let mut desk = Desk::open("fix-login");
    desk.say("Why does signing in twice fail?");
    write("composer-working", &desk);
    desk.say("And does it fail on the phone too?");
    desk.type_words("If so, start with");
    write("composer-queued", &desk);
    desk.studio
        .agent_does(&desk.agent, &[Step::Exit { code: 1 }]);
    desk.w.settle();
    write("composer-exited", &desk);

    let mut desk = Desk::open_from_afar("fix-login");
    desk.type_words("Try it once more");
    let (studio, here) = (desk.studio, desk.here);
    desk.w.cut(studio, here);
    desk.w.advance(60_000);
    write("composer-away", &desk);
}

/// A visit in which every kind of change crosses: chats opened and left,
/// rows that come, change and go, and words the core takes back.
fn steps(to: &Path) {
    let mut desk = Desk::begin("fix-login");
    desk.studio.write("README.md", "# Login\n");
    desk.studio.write("src/login.rs", "fn sign_in() {}\n");
    let other = desk.studio.agent("write-docs");
    let mut seen = Seen::default();
    seen.look(&desk);
    let chat = desk.chat.clone();
    desk.go(DeskIntent::OpenPage(app_core::Page::Fleet));
    seen.look(&desk);
    desk.go(DeskIntent::OpenChat(chat.clone()));
    seen.look(&desk);
    desk.type_words("Why does signing in twice fail?");
    seen.look(&desk);
    let send = desk.app.screen().chats[&chat].composer.send.clone();
    desk.app.press(&send);
    // Once while the message is on its way, and once it is there.
    seen.look(&desk);
    desk.w.settle();
    seen.look(&desk);
    for part in [
        "Because the old cookie ",
        "is still sent.",
        " It is set twice.",
    ] {
        let chunks = vec![part.to_owned()];
        desk.studio
            .agent_does(&desk.agent, &[Step::Text { chunks }]);
        desk.w.settle();
        seen.look(&desk);
    }
    desk.say("And on the phone?");
    seen.look(&desk);
    desk.studio.agent_does(&desk.agent, &[Step::TurnEnd]);
    desk.w.settle();
    seen.look(&desk);
    desk.go(DeskIntent::Tools(
        chat.clone(),
        ToolsAct::Open(Shows::Files),
    ));
    seen.look(&desk);
    for n in 0..40 {
        desk.studio
            .agent_says(&desk.agent, &format!("Step {n} is done."));
        desk.w.settle();
        seen.look(&desk);
    }
    let there = desk.studio.chat(&other);
    desk.go(DeskIntent::OpenChat(there));
    seen.look(&desk);
    desk.go(DeskIntent::OpenPage(app_core::Page::NewAgent));
    seen.look(&desk);
    desk.go(DeskIntent::OpenChat(chat.clone()));
    seen.look(&desk);
    let up = FeedAct::Reading {
        newest: false,
        at: None,
    };
    desk.go(Act::Feed(chat, up).into());
    seen.look(&desk);
    desk.studio
        .agent_says(&desk.agent, "That was the last of it.");
    desk.w.settle();
    seen.look(&desk);
    desk.studio.delete(&desk.agent);
    desk.w.settle();
    seen.look(&desk);

    let last = seen.screen.as_ref().expect("it was looked at");
    let mut all = (seen.changes.len() as u32).to_be_bytes().to_vec();
    all.extend(bytes(&seen.changes));
    all.extend(bytes(&[handed(None, last)]));
    std::fs::write(to.join("steps"), all).expect("the visit is written");
}

/// What an app's native side was handed, look by look.
#[derive(Default)]
struct Seen {
    screen: Option<DeskScreen>,
    changes: Vec<DeskChanges>,
}

impl Seen {
    fn look(&mut self, desk: &Desk) {
        let now = desk.app.screen();
        self.changes.push(handed(self.screen.as_ref(), now));
        self.screen = Some(now.clone());
    }
}

/// One person at one device with one agent.
struct Desk {
    w: World,
    studio: Machine,
    here: Machine,
    agent: AgentKey,
    chat: ChatId,
    app: TestApp<DeskCore>,
}

impl Desk {
    /// With its agent on this device and no chat open.
    fn begin(name: &str) -> Self {
        let mut w = World::new(1);
        let studio = w.machine("Studio");
        Self::at(w, studio, studio, name)
    }

    fn at(mut w: World, studio: Machine, here: Machine, name: &str) -> Self {
        let agent = studio.agent(name);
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

    fn open(name: &str) -> Self {
        let mut desk = Self::begin(name);
        desk.go(DeskIntent::OpenChat(desk.chat.clone()));
        desk
    }

    fn open_from_afar(name: &str) -> Self {
        let mut w = World::new(1);
        let studio = w.machine("Studio");
        let laptop = w.machine("Laptop");
        w.pair(studio, laptop);
        let mut desk = Self::at(w, studio, laptop, name);
        desk.go(DeskIntent::OpenChat(desk.chat.clone()));
        desk
    }

    fn go(&mut self, intent: DeskIntent) {
        self.app.press_stale(intent);
        self.w.settle();
    }

    fn act(&mut self, act: ComposerAct) {
        self.go(Act::Composer(self.chat.clone(), act).into());
    }

    fn type_words(&mut self, text: &str) {
        self.app
            .type_into(&FieldId::Message(self.chat.clone()), text);
    }

    fn say(&mut self, text: &str) {
        self.type_words(text);
        self.act(ComposerAct::Send);
    }

    fn pick(&mut self, source: u64, name: &str, mime: &str) {
        self.pick_of(source, name, mime, 48_230);
    }

    fn pick_of(&mut self, source: u64, name: &str, mime: &str, size: u64) {
        let file = Picked {
            source,
            name: name.to_owned(),
            mime: mime.to_owned(),
            size,
        };
        let files = vec![file];
        self.act(ComposerAct::Write(MessageAct::Attach { files, at: None }));
    }

    fn file_is(&mut self, source: u64, bytes: &[u8]) {
        let read = Ok(FileBytes::of(bytes.to_vec()));
        self.app.step(Input::FileRead { source, read });
        self.w.settle();
    }
}

/// One white pixel.
const PICTURE: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0x0d, 0x49, 0x48, 0x44, 0x52, 0, 0, 0,
    1, 0, 0, 0, 1, 8, 0, 0, 0, 0, 0x3a, 0x7e, 0x9b, 0x55, 0, 0, 0, 0x0a, 0x49, 0x44, 0x41, 0x54,
    0x78, 0x9c, 0x63, 0xf8, 0x0f, 0, 1, 1, 1, 0, 0x1b, 0xb6, 0xee, 0x56, 0, 0, 0, 0, 0x49, 0x45,
    0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];
