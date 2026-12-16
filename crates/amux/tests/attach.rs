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

/// A newer amux installed under a terminal client: once the daemon runs it
/// and the client has gone untouched with nothing half written in the
/// composer, the client starts the new binary in its place, open on the
/// chat it had. Home then says nothing about restarting to update, which
/// the old client went on saying until it was restarted.
#[tokio::test]
async fn an_idle_terminal_restarts_into_a_newer_amux_on_the_same_chat() {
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
    // Set up long ago, so home comes up as itself at the end.
    desk.set_up().await;
    let work = desk.work.to_string_lossy().into_owned();
    desk.run(&[
        "new", "claude", "--name", "scout", "--cwd", &work, "--prompt", "start",
    ])
    .await;

    say("$ amux attach scout");
    let mut chat = Term::run_with(
        &desk,
        &desk.amux_path(),
        &["attach", "scout"],
        &[("AMUX_TEST_IDLE_RESTART_SECS", "2")],
        30,
        100,
    );
    // The chat's composer, not home's row, which shows the agent's last
    // words too.
    chat.until("scout's chat", |term| {
        let screen = term.contents();
        screen.contains("hello from the agent") && screen.contains("Message scout")
    })
    .await;
    // Nothing half written: a message being written would hold the
    // restart back until it is sent or cleared.

    // An update: the new binary renamed over the old, then the daemon
    // started from it.
    let newer = "99.0.0";
    let staged = desk.amux_path().with_extension("staged");
    node::release::restamp(&desk.amux_path(), &staged, newer).unwrap();
    std::fs::rename(&staged, desk.amux_path()).unwrap();
    say("$ amux server stop && amux server start");
    desk.run(&["server", "stop"]).await;
    desk.run(&["server", "start"]).await;

    // A second client in the same terminal enters the alternate screen
    // again.
    chat.until("the client to restart", |term| {
        term.said().matches("\x1b[?1049h").count() >= 2
    })
    .await;
    chat.until("scout's chat again", |term| {
        let screen = term.contents();
        screen.contains("hello from the agent") && screen.contains("Message scout")
    })
    .await;

    say("<leader> s");
    chat.type_keys(b"\x01s").await;
    chat.until("home", |term| term.contents().contains("n new"))
        .await;
    let home = chat.contents();
    assert!(!home.contains("restart to update"), "{home}");

    say("q");
    chat.type_keys(b"q").await;
    chat.exits().await;
}
