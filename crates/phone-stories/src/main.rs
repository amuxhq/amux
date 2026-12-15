//! Writes the phone app's screens for its native side to test with, each
//! made by its core in front of devices that run in memory.
//!
//! `phone-stories DIR` writes, for each phone, every hand-over of one long
//! visit (`steps-android`, `steps-iphone`): the bytes a [`PhoneChanges`]
//! crosses to Kotlin and Swift as, one after another and counted first, with
//! the whole screen the visit ended at last.

use std::path::{Path, PathBuf};

use app_core::accounts::AccountsAct;
use app_core::asks::AskField;
use app_core::card::{AgentSetting, CardAct};
use app_core::feed::FeedAct;
use app_core::files::{FilesAct, FilesOf};
use app_core::fleet::FleetAct;
use app_core::kit::{Handed, Input, ProxySaid};
use app_core::terminals::TerminalsAct;
use app_core::{Act, FieldId, Tool};
use app_phone::{
    PhoneChanges, PhoneConfig, PhoneCore, PhoneIntent, PhonePage, PhoneScreen, Tab, UniFfiTag,
};
use app_test::TestApp;
use app_world::{Ask, Machine, Step, Tool as Run, ToolClass, World, experiments};
use ui_format::FileLink;
use uniffi::Lower;
use wire::ByteKey;

fn main() {
    let to = std::env::args_os().nth(1).map(PathBuf::from);
    let to = to.expect("where to write the screens");
    std::fs::create_dir_all(&to).expect("the folder is made");
    steps(&to, "steps-android", PhoneConfig::android());
    steps(&to, "steps-iphone", PhoneConfig::iphone());
}

fn handed(was: Option<&PhoneScreen>, now: &PhoneScreen) -> PhoneChanges {
    PhoneChanges::new(now.since(was), Vec::new())
}

fn bytes(changes: &[PhoneChanges]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for one in changes {
        <PhoneChanges as Lower<UniFfiTag>>::write(one.clone(), &mut bytes);
    }
    bytes
}

/// A visit that goes through every part of the phone's frame and of what
/// it shares with the other apps: the list, a chat as it streams, its
/// files, its review, a terminal, a page of its device, a notification, New Agent, the other tab, the accounts, Settings,
/// Usage, and the agent deleted.
fn steps(to: &Path, name: &str, config: PhoneConfig) {
    let mut p = Pocket::new(config);
    p.studio.write("code/README.md", "# Code\n");
    p.studio.write("code/src/login.rs", "fn sign_in() {}\n");
    p.studio.repo("code");
    let agent = p.studio.agent_in("fix-login", "~/code/src");
    let other = p.studio.agent("write-docs");
    p.w.settle();
    let mut seen = Seen::default();
    seen.look(&p);
    let chat = p.phone.chat(&agent);
    p.go(PhoneIntent::Open(PhonePage::Chat(chat.clone())));
    seen.look(&p);
    p.app.type_into(
        &FieldId::Message(chat.clone()),
        "Why does signing in twice fail?",
    );
    seen.look(&p);
    let send = p.app.screen().chats[&chat].composer.send.clone();
    p.app.press(&send);
    // Once while the message is on its way, and once it is there.
    seen.look(&p);
    p.w.settle();
    seen.look(&p);
    for part in [
        "Because the old cookie ",
        "is still sent.",
        " It is set twice.",
    ] {
        let chunks = vec![part.to_owned()];
        p.studio.agent_does(&agent, &[Step::Text { chunks }]);
        p.w.settle();
        seen.look(&p);
    }
    p.studio.agent_does(&agent, &[Step::TurnEnd]);
    p.w.settle();
    seen.look(&p);
    let card = p.app.screen().chats[&chat].parts.agent.card.as_ref();
    let folder = card.expect("it is listed").folder.clone();
    p.go(PhoneIntent::Open(PhonePage::Tool(
        chat.clone(),
        Tool::Folder(folder),
    )));
    seen.look(&p);
    let of = FilesOf::Agent(chat.clone());
    let login = p.studio.home().join("code/src/login.rs");
    let link = FileLink::whole(login.to_str().expect("it is text"));
    p.go(Act::Files(of, FilesAct::Open { link, aside: false }));
    seen.look(&p);
    for n in 0..30 {
        p.studio.agent_says(&agent, &format!("Step {n} is done."));
        p.w.settle();
        seen.look(&p);
    }
    // Back from the file to its folder, then to the chat, long now.
    p.back();
    seen.look(&p);
    p.back();
    seen.look(&p);
    // A change of the agent's, reviewed over its chat.
    p.studio
        .write("code/src/login.rs", "fn sign_in() {}\nfn sign_out() {}\n");
    p.go(PhoneIntent::Open(PhonePage::Tool(
        chat.clone(),
        Tool::Review,
    )));
    seen.look(&p);
    p.back();
    seen.look(&p);
    // Its card pulled in over the chat, then its settings, then both put
    // away.
    for act in [
        CardAct::Open,
        CardAct::PickFrom(AgentSetting::Model),
        CardAct::StopPicking,
        CardAct::Close,
    ] {
        p.go(Act::Card(chat.clone(), act));
        seen.look(&p);
    }
    // The agent asks before it runs a command, and is turned down with a
    // note.
    p.studio.say(&agent, "Run the tests.");
    let tests = Run {
        name: None,
        class: ToolClass::Consequential,
        input: None,
        outcome: Default::default(),
        wait_for: None,
    };
    p.studio
        .agent_does(&agent, &[Step::Ask(Ask::Permission(tests))]);
    p.w.settle();
    seen.look(&p);
    let asks = |p: &Pocket| p.app.screen().chats[&chat].parts.asks.clone();
    let refuse = asks(&p).expect("it asks").refusals[0].press.clone();
    p.app.press(&refuse);
    seen.look(&p);
    let ask = asks(&p).expect("it asks").card.key.clone();
    let note = FieldId::Ask(chat.clone(), ask, AskField::Note);
    p.app.type_into(&note, "Only the unit tests.");
    seen.look(&p);
    let send = asks(&p).and_then(|it| it.note).expect("it takes a note");
    p.app.press(&send.send.press);
    p.w.settle();
    p.studio.agent_does(&agent, &[Step::TurnEnd]);
    p.w.settle();
    seen.look(&p);
    // A terminal in the agent's folder, on a page over its chat, drawn at
    // its size.
    let terminals = |p: &Pocket| p.app.screen().chats[&chat].parts.terminals.clone();
    let open = terminals(&p).expect("terminals are offered").open;
    p.app.press(&open);
    p.w.settle();
    let screen = terminals(&p).and_then(|it| it.screen);
    let view = screen.expect("the terminal is on screen").view;
    let sized = TerminalsAct::Sized {
        view,
        cols: 40,
        rows: 12,
    };
    p.go(Act::Terminals(chat.clone(), sized));
    p.studio.terminals()[0].prints("cargo test\r\n");
    p.w.settle();
    p.w.advance(20);
    seen.look(&p);
    p.back();
    seen.look(&p);
    // A page of the agent's device over its chat, once its proxy listens.
    let link = FeedAct::Link("http://localhost:5173/".to_owned());
    p.go(Act::Feed(chat.clone(), link));
    p.app.step(Input::Proxy {
        proxy: 1,
        said: ProxySaid::Listening(49152),
    });
    p.w.settle();
    seen.look(&p);
    p.back();
    seen.look(&p);
    let notice = FleetAct::Notice {
        agent: other.clone(),
        terminal: None,
    };
    p.go(Act::Fleet(p.profile(), notice));
    seen.look(&p);
    p.go(PhoneIntent::Open(PhonePage::NewAgent));
    seen.look(&p);
    p.back();
    seen.look(&p);
    p.go(PhoneIntent::Tab(Tab::Devices));
    seen.look(&p);
    p.go(PhoneIntent::Tab(Tab::Agents));
    seen.look(&p);
    // The account button's sheet, then Settings and Usage, each read in.
    p.go(PhoneIntent::Accounts);
    seen.look(&p);
    p.back();
    for page in [PhonePage::Settings, PhonePage::Usage] {
        p.go(PhoneIntent::Open(page));
        p.w.settle();
        seen.look(&p);
        p.back();
        seen.look(&p);
    }
    p.studio.delete(&other);
    p.w.settle();
    seen.look(&p);

    let last = seen.screen.as_ref().expect("it was looked at");
    let mut all = (seen.changes.len() as u32).to_be_bytes().to_vec();
    all.extend(bytes(&seen.changes));
    all.extend(bytes(&[handed(None, last)]));
    std::fs::write(to.join(name), all).expect("the visit is written");
}

/// What an app's native side was handed, look by look.
#[derive(Default)]
struct Seen {
    screen: Option<PhoneScreen>,
    changes: Vec<PhoneChanges>,
}

impl Seen {
    fn look(&mut self, p: &Pocket) {
        let now = p.app.screen();
        self.changes.push(handed(self.screen.as_ref(), now));
        self.screen = Some(now.clone());
    }
}

/// A person with a phone paired with the computer their agents run on.
struct Pocket {
    w: World,
    studio: Machine,
    phone: Machine,
    app: TestApp<PhoneCore>,
}

impl Pocket {
    fn new(config: PhoneConfig) -> Self {
        let mut w = World::new(1);
        let running = [
            &experiments::TERMINALS,
            &experiments::WORKSPACES,
            &experiments::TUNNELS,
        ];
        let studio = w.machine_running("Studio", &running);
        let phone = w.phone("Phone");
        w.pair(phone, studio);
        let app = w.attach_with::<PhoneCore>(phone, config);
        let mut pocket = Self {
            w,
            studio,
            phone,
            app,
        };
        pocket.go(Act::Accounts(AccountsAct::Switch(pocket.profile())));
        pocket
    }

    fn profile(&self) -> ByteKey {
        ByteKey(self.phone.profile())
    }

    fn go(&mut self, intent: impl Into<PhoneIntent>) {
        self.app.press_stale(intent);
        self.w.settle();
    }

    fn back(&mut self) {
        let back = self.app.screen().frame.back.clone();
        self.app.press(&back);
        self.w.settle();
    }
}
