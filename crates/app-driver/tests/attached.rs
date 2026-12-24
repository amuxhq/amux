//! The desktop app's core attached to a real daemon: a message is written and
//! sent with a file.

use app_core::composer::ComposerAct;
use app_core::kit::{ChatId, Effect, FileBytes, Words};
use app_core::message::{MessageAct, Picked};
use app_core::{Act, RowKind};
use app_desk::DeskIntent;
use net_harness::{AgentDecl, FakeKind, Net, Topology};
use provider_fakes::script::Step;
use ui_state::AgentKey;
use wire::ByteKey;

use crate::window::Window;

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

#[test]
#[cfg_attr(
    miri,
    ignore = "starts an installation: SQLite's C code, files and sockets, which Miri cannot run"
)]
fn the_desktop_app_writes_in_a_chat_with_a_file() {
    let tokio = tokio::runtime::Runtime::new().unwrap();
    let net = tokio.block_on(Net::start(topology())).unwrap();
    let desk = net.host("desk").unwrap();
    let mut window = Window::open(&tokio, &desk.front_door);
    let worker = net.agent("worker").unwrap();
    let chat = ChatId {
        profile: desk.profile.as_bytes().to_vec(),
        agent: AgentKey {
            host: worker.host_id.as_bytes().to_vec(),
            agent: worker.id.as_bytes().to_vec(),
        },
    };
    window.send(DeskIntent::OpenChat(chat.clone()));
    window.until_pane("the chat opens", |pane| {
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
    std::thread::spawn(move || app.file_read(9, Ok(FileBytes::of(read))));
    window.until_pane("the file is with the agent", |pane| {
        pane.composer.send.ready().is_some()
    });
    let hash = FileBytes::of(bytes.clone()).hash;
    let blob = |hash: ByteKey| window.app.with(|core| core.blob(&hash));
    assert_eq!(blob(hash.into()).as_deref(), Some(&bytes[..]));
    assert_eq!(blob(vec![0; 32].into()), None);

    let send = window.pane().unwrap().composer.send.ready().cloned();
    window.send(send.unwrap());
    window.until_pane("the message is in the chat", |pane| {
        pane.composer.blank
            && pane.rows.iter().any(|row| match &row.kind {
                RowKind::Prompt { text, .. } => format!("{text:?}").contains("look at"),
                _ => false,
            })
    });
    drop(window);
    tokio.block_on(net.shutdown()).unwrap();
}
