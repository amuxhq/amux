//! `amux attach` as a person runs it: the real binary in a terminal of its
//! own, against a real daemon hosting an agent on the fake providers.

#![cfg(not(windows))] // out of scope on Windows: the TUI driven through a pty

use provider_fakes::Step;
use support::desk::{Desk, LONG_GRACE_SECS, say};
use support::line_of;
use support::term::Term;

use crate::support;

/// The leader, Ctrl+A, and its quit chord.
const QUIT: &[u8] = b"\x01d";

/// `amux attach <agent>` opens the terminal client on the agent's chat,
/// and the leader's quit leaves for the shell with the agent running on.
#[tokio::test]
async fn attach_opens_the_agents_chat() {
    let desk = Desk::new(
        false,
        LONG_GRACE_SECS,
        node::version(),
        "http://127.0.0.1:9/",
        vec![
            Step::Text {
                chunks: vec!["hello from the agent".to_owned()],
            },
            Step::TurnEnd,
        ],
    );
    desk.run(&["server", "start"]).await;
    let work = desk.work.to_string_lossy().into_owned();
    desk.run(&[
        "new", "claude", "--name", "scout", "--cwd", &work, "--prompt", "start",
    ])
    .await;

    say("$ amux attach scout");
    let mut chat = Term::run(&desk, &desk.amux_path(), &["attach", "scout"], 30, 100);
    // The chat, not home's row for the agent: its first prompt is there and
    // home's hints are not.
    chat.until("scout's chat", |term| {
        let screen = term.contents();
        screen.contains("hello from the agent")
            && screen.contains("start")
            && !screen.contains("n new")
    })
    .await;

    say("<leader> d");
    chat.type_keys(QUIT).await;
    chat.exits().await;
    let listing = desk.run(&["ls"]).await;
    assert!(!line_of(&listing, "scout").contains("exited"), "{listing}");
}
