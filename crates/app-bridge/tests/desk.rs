//! The desktop app's core through the bridge, as its native side runs it:
//! the test's own thread is the main thread, and another waits for the
//! daemon and steps what it says.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::thread::JoinHandle;

use app_bridge::{DeskApp, FileRead, attach_desk};
use app_core::composer::ComposerAct;
use app_core::kit::{ChatId, Effect, Handed as _, Words};
use app_core::message::{MessageAct, Picked};
use app_core::{Act, ChatPane, RowKind, ScreenMoved};
use app_desk::{DeskChanges, DeskConfig, DeskIntent, DeskScreen};
use app_driver::Woken;
use net_harness::{AgentDecl, FakeKind, Net, PATIENCE, Topology};
use provider_fakes::script::Step;
use ui_state::AgentKey;

fn topology() -> Topology {
    let steps = vec![
        Step::Text {
            chunks: vec!["turn one".to_owned()],
        },
        Step::TurnEnd,
        Step::Text {
            chunks: vec!["ran it".to_owned()],
        },
        Step::TurnEnd,
    ];
    let worker = AgentDecl::new("worker", "desk")
        .kind(FakeKind::Claude)
        .steps(steps)
        .prompt("go");
    Topology::new().host("desk").agent(worker)
}

struct Window {
    app: Arc<DeskApp>,
    copy: Option<DeskScreen>,
    effects: Vec<Effect>,
    kept: HashMap<String, Option<Vec<u8>>>,
    /// Says there is something to take.
    moved: Receiver<()>,
    core: Option<JoinHandle<()>>,
}

impl Window {
    fn open(app: DeskApp) -> Self {
        let app = Arc::new(app);
        let (say, moved) = channel();
        let stepped = app.clone();
        let core = std::thread::spawn(move || {
            while stepped.wait_wake(-1) != Woken::Stopped {
                if stepped.pump() && say.send(()).is_err() {
                    return;
                }
            }
        });
        let mut window = Self {
            app,
            copy: None,
            effects: Vec::new(),
            kept: HashMap::new(),
            moved,
            core: Some(core),
        };
        window.apply(window.app.take());
        window
    }

    fn apply(&mut self, changes: DeskChanges) {
        let whole = changes.opened.into_iter();
        let whole = whole.map(|opened| ScreenMoved::Whole(opened.frame, opened.pages));
        let frame = changes.frame.into_iter().map(ScreenMoved::Frame);
        let shared = changes.shared.into_iter().map(ScreenMoved::Shared);
        self.copy = DeskScreen::apply(self.copy.take(), whole.chain(frame).chain(shared).collect());
        // What the app keeps on this device is kept as the platform would,
        // and the rest is for the test to look at.
        for effect in changes.effects {
            match effect {
                Effect::Keep { name, bytes } => {
                    self.kept.insert(name, bytes);
                }
                Effect::ReadKept { name } => {
                    let bytes = self.kept.get(&name).cloned().flatten();
                    self.app.kept(name, bytes);
                }
                effect => self.effects.push(effect),
            }
        }
    }

    fn send(&mut self, intent: impl Into<DeskIntent>) {
        self.apply(self.app.send(intent.into()));
    }

    fn until(&mut self, what: &str, shows: impl Fn(&ChatPane) -> bool) {
        while !self.pane().is_some_and(&shows) {
            let said = self.moved.recv_timeout(PATIENCE);
            assert!(said.is_ok(), "{what}: {:?}", self.copy);
            self.apply(self.app.take());
        }
    }

    fn pane(&self) -> Option<&ChatPane> {
        let screen = self.copy.as_ref()?;
        screen.chats.get(screen.frame.chat.as_ref()?)
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        self.app.stop();
        let _ = self.core.take().unwrap().join();
    }
}

#[test]
#[cfg_attr(
    miri,
    ignore = "starts an installation: SQLite's C code, files and sockets, which Miri cannot run"
)]
fn the_desktop_app_writes_in_a_chat_with_a_file() {
    let tokio = tokio::runtime::Runtime::new().unwrap();
    let net = tokio.block_on(Net::start(topology())).unwrap();
    let desk = net.host("desk").unwrap();
    let mut window = Window::open(attach_desk(&desk.front_door, DeskConfig::default()).unwrap());
    let worker = net.agent("worker").unwrap();
    let chat = ChatId {
        profile: desk.profile.as_bytes().to_vec(),
        agent: AgentKey {
            host: worker.host_id.as_bytes().to_vec(),
            agent: worker.id.as_bytes().to_vec(),
        },
    };
    window.send(DeskIntent::OpenChat(chat.clone()));
    window.until("the chat opens", |pane| {
        pane.rows.len() > 1 && pane.composer.field.is_some()
    });

    let write = |act| Act::Composer(chat.clone(), ComposerAct::Write(act));
    let bytes = b"\x89PNG\r\n\x1a\nnot much of a picture".to_vec();
    let empty = window.pane().unwrap().composer.field.clone().unwrap();
    let edit = empty.edit(&Words::plain("look at "));
    window.send(write(MessageAct::Typed(edit)));
    window.send(write(MessageAct::Attach {
        files: vec![Picked {
            source: 9,
            name: "shot.png".into(),
            mime: "image/png".into(),
            size: bytes.len() as u64,
        }],
        at: None,
        over: 0,
    }));
    // Which previews keep their web data is said once the fleet loads,
    // whenever that is; the attachment's only effect is its read.
    let effects = window.effects.iter();
    let effects: Vec<_> = effects
        .filter(|it| !matches!(it, Effect::KeepPreviewData { .. }))
        .collect();
    assert_eq!(effects, [&Effect::ReadFile { source: 9 }]);
    let given = window.pane().unwrap().composer.field.clone().unwrap();
    assert_eq!(given.words.text, "look at \u{FFFC}");

    let (app, read) = (window.app.clone(), bytes.clone());
    std::thread::spawn(move || app.file_read(9, FileRead::Read(read)));
    window.until("the file is with the agent", |pane| {
        pane.composer.send.ready().is_some()
    });
    let hash = app_core::kit::FileBytes::of(bytes.clone()).hash;
    assert_eq!(window.app.blob(hash.into()), Some(bytes));
    assert_eq!(window.app.blob(vec![0; 32].into()), None);

    let send = window.pane().unwrap().composer.send.ready().cloned();
    window.send(send.unwrap());
    window.until("the message is in the chat", |pane| {
        pane.composer.blank
            && pane.rows.iter().any(|row| match &row.kind {
                RowKind::Prompt { text, .. } => format!("{text:?}").contains("look at"),
                _ => false,
            })
    });
    drop(window);
    tokio.block_on(net.shutdown()).unwrap();
}
