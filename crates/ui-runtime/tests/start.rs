//! Starting an agent against an in-memory runtime: its chat opens at the
//! press with the first message drawn as sent, and its session streams once
//! the host has made the agent and the fleet lists it, in either order.

use std::sync::Arc;

use client::RpcError;
use support::*;
use ui_runtime::{FirstMessage, HELD_ENTRIES, HeldFile, Session};
use ui_state::InputState;
use wire::{Attachment, BlobRef, Kind};

use crate::fleet::{CHAT, Streams, fleet_of, key, named};
use crate::support;

fn asked(id: &[u8]) -> wire::CreateAgentRequest {
    wire::CreateAgentRequest {
        agent_id: id.to_vec(),
        provider: "codex".into(),
        folder: "/src".into(),
        ..Default::default()
    }
}

fn words(input: &[u8], text: &str) -> FirstMessage {
    FirstMessage {
        input_id: input.to_vec(),
        text: text.into(),
        ..Default::default()
    }
}

fn draft(text: &str) -> wire::Draft {
    wire::Draft {
        text: text.into(),
        ..Default::default()
    }
}

fn shot() -> BlobRef {
    BlobRef {
        hash: b"pic".to_vec(),
        name: "shot.png".into(),
        mime: "image/png".into(),
        size: 3,
    }
}

fn image(blob: BlobRef) -> Attachment {
    Attachment {
        of: Some(wire::attachment::Of::Image(blob)),
        ..Default::default()
    }
}

/// Words and a picture, whose bytes the client holds until the agent
/// exists to store them.
fn with_picture(input: &[u8]) -> FirstMessage {
    FirstMessage {
        input_id: input.to_vec(),
        text: format!("look {}", ui_view::PLACEHOLDER),
        attachments: vec![image(shot())],
        files: vec![HeldFile {
            blob: shot(),
            bytes: b"png".to_vec(),
        }],
    }
}

/// Serves an opening of a new agent: a snapshot and the row of its first
/// message.
fn serve_first(streams: &Streams, agent: &[u8], input: &[u8]) {
    let feed = streams.feed(agent);
    feed.send(snapshot(Kind::Codex, 1, &[]));
    feed.send(ev(reflection(Kind::Codex, 1, 1, input)));
    feed.send(caught_up(1));
}

fn first_state(session: &Session, input: &[u8]) -> Option<InputState> {
    session.state().input_state(input)
}

/// The create left, and the connection failed under it.
fn lost() -> RpcError {
    RpcError::Refused(wire::Error::new(
        wire::ErrorCode::Aborted,
        "the link to desk failed",
    ))
}

fn refused() -> RpcError {
    RpcError::Refused(wire::Error::new(
        wire::ErrorCode::InvalidArgument,
        "desk does not offer that program",
    ))
}

#[tokio::test]
async fn a_new_agents_chat_opens_at_once_and_streams_once_it_is_made_and_then_listed() {
    let (fleet, mut calls, inventory) = fleet_of(vec![]).await;
    let mut streams = Streams::default();
    let start = fleet.start(HOST_A, asked(b"new"), words(b"in-1", "hello"));
    assert_eq!(start.key, key(b"new"));

    // The chat opens on the key at once, before the host has answered or
    // the fleet lists the agent, with the message drawn as sent.
    let chat = fleet
        .open(&key(b"new"), CHAT)
        .await
        .expect("its chat opens at the press");
    assert!(chat.starting());
    assert_eq!(first_state(&chat, b"in-1"), Some(InputState::Sent));
    assert_eq!(chat.state().agent().phase(), wire::Phase::Starting);
    // What the person writes next goes after the first message, so nothing
    // says the chat is catching up.
    assert_eq!(chat.state().composer(), ui_state::Composer::Send);
    // Home lists the agent from the press, as it was asked for, though the
    // inventory does not yet.
    {
        let state = fleet.state();
        let row = state.agent(&key(b"new")).expect("listed from the press");
        assert_eq!(row.phase(), wire::Phase::Starting);
        assert_eq!(row.folder, "/src");
        assert!(state.listed(&key(b"new")).is_none());
    }

    // Words alone go with the create, under the id the chat draws them by.
    let (request, reply) = calls.create().await;
    let prompt = request.initial_prompt.expect("the message goes with it");
    assert_eq!(prompt.input_id, b"in-1");
    calls.none().await;
    reply.send(Ok(named(b"new"))).ok();
    let made = start.answered().await.expect("the agent is made").unwrap();
    assert_eq!(made.agent_id, b"new");
    assert_eq!(
        first_state(&chat, b"in-1"),
        Some(InputState::Sent),
        "taken, and waiting for its row"
    );

    // Made, but the local runtime does not list it yet: nothing to
    // subscribe to. Listed, the chat's session streams it on its tail.
    calls.none().await;
    assert!(chat.starting());
    inventory.send(inventory_agent(named(b"new")));
    let (agent, tail) = streams.answer(&mut calls).await;
    assert_eq!((agent.as_slice(), tail), (&b"new"[..], CHAT.tail));
    {
        let state = fleet.state();
        assert!(state.listed(&key(b"new")).is_some());
        // The stand-in went through the fleet's trace, which replays to it.
        assert_eq!(state.trace().replay(), *state);
    }
    // Subscribed, and its first snapshot not here yet: the message still
    // reads as sending and the composer as sending, not catching up.
    until(chat.changed(), || {
        (chat.state().connection() == ui_state::Connection::Live).then_some(())
    })
    .await;
    assert_eq!(chat.state().composer(), ui_state::Composer::Send);
    assert_eq!(
        ui_view::chat_problem(
            &chat.state(),
            ui_view::Reach::Online(wire::RouteKind::Local),
            None
        ),
        None
    );
    serve_first(&streams, b"new", b"in-1");
    until(chat.changed(), || chat.state().caught_up().then_some(())).await;
    assert!(!chat.starting());
    assert_eq!(first_state(&chat, b"in-1"), Some(InputState::Settled));
    assert!(Arc::ptr_eq(&fleet.session(&key(b"new")).unwrap(), &chat));
    calls.none().await;
}

#[tokio::test]
async fn a_new_agent_listed_before_its_create_answers_streams_once_it_does() {
    let (fleet, mut calls, inventory) = fleet_of(vec![]).await;
    let mut streams = Streams::default();
    let start = fleet.start(HOST_A, asked(b"new"), words(b"in-1", "hello"));
    let (_, reply) = calls.create().await;

    // The local runtime lists the agent as it makes it, before the answer
    // has come back: still nothing to stream until it does.
    inventory.send(inventory_agent(named(b"new")));
    until(fleet.changed(), || {
        fleet.state().listed(&key(b"new")).is_some().then_some(())
    })
    .await;
    let held = fleet.session(&key(b"new")).expect("held from the press");
    assert!(held.starting());
    calls.none().await;

    // With no chat on it, the session streams the fleet's few rows.
    reply.send(Ok(named(b"new"))).ok();
    start.answered().await.expect("the agent is made");
    let (agent, tail) = streams.answer(&mut calls).await;
    assert_eq!((agent.as_slice(), tail), (&b"new"[..], HELD_ENTRIES));
    serve_first(&streams, b"new", b"in-1");
    until(held.changed(), || held.state().caught_up().then_some(())).await;
    assert_eq!(first_state(&held, b"in-1"), Some(InputState::Settled));
    calls.none().await;
}

/// The person sends twice more while the host has not answered, and leaves
/// words in the composer: all of it waits behind the first message. The
/// host refuses the agent: the chat ends with why, nothing goes anywhere,
/// the fleet holds no session for it, and the start hands back everything
/// written since the first message, in order, for the client to restore.
#[tokio::test]
async fn a_start_its_host_refuses_ends_its_chat_and_hands_back_what_followed() {
    let (fleet, mut calls, _inventory) = fleet_of(vec![]).await;
    let start = fleet.start(HOST_A, asked(b"new"), words(b"in-1", "hello"));
    let chat = fleet.open(&key(b"new"), CHAT).await.unwrap();
    let (_, reply) = calls.create().await;
    let mut sends = Vec::new();
    for (id, text) in [(b"in-2", "and then"), (b"in-3", "and last")] {
        let mut input = ui_runtime::inputs::prompt(Kind::Codex, text, Vec::new()).unwrap();
        input.input_id = id.to_vec();
        let sending = chat.clone();
        sends.push(tokio::spawn(async move { sending.send(input).await }));
        until(chat.changed(), || first_state(&chat, id).map(|_| ())).await;
    }
    fleet.keep_draft(&key(b"new"), draft("half a"));
    fleet.keep_draft(&key(b"new"), draft("half a thought"));
    calls.none().await;

    reply.send(Err(refused())).ok();
    let why = start.answered().await.expect_err("the host refuses it");
    assert!(
        why.error.to_string().contains("does not offer"),
        "{:?}",
        why.error
    );
    assert_eq!(why.sent, [draft("and then"), draft("and last")]);
    assert_eq!(why.unsent, Some(draft("half a thought")));
    for send in sends {
        assert!(matches!(
            send.await.unwrap().outcome,
            ui_state::InputOutcome::Reply(_)
        ));
    }
    assert_eq!(
        first_state(&chat, b"in-2"),
        None,
        "the chat gives none of it back a second time"
    );
    // The chat saves its composer once more as it closes: for nobody.
    fleet.keep_draft(&key(b"new"), draft("half a thought"));
    assert!(!chat.agent_exists());
    assert!(!chat.starting());
    assert!(chat.ended().is_some(), "the chat reads as ended");
    assert!(fleet.session(&key(b"new")).is_none());
    assert!(
        fleet.state().agent(&key(b"new")).is_none(),
        "home no longer lists it"
    );
    fleet.close(&key(b"new"));
    calls.none().await;
}

/// A host can refuse before the client has opened the chat: it opens all
/// the same, ended with why, until the start's answer is taken.
#[tokio::test]
async fn a_chat_opens_after_its_host_already_refused_it() {
    let (fleet, mut calls, _inventory) = fleet_of(vec![]).await;
    let start = fleet.start(HOST_A, asked(b"new"), words(b"in-1", "hello"));
    let held = fleet.session(&key(b"new")).unwrap();
    let (_, reply) = calls.create().await;
    reply.send(Err(refused())).ok();
    until(held.changed(), || held.ended().map(drop)).await;

    let chat = fleet
        .open(&key(b"new"), CHAT)
        .await
        .expect("its chat opens");
    assert!(chat.ended().is_some());
    start.answered().await.expect_err("the host refused it");
    assert!(fleet.session(&key(b"new")).is_none());
    assert!(fleet.open(&key(b"new"), CHAT).await.is_err());
    calls.none().await;
}

fn disk_full() -> RpcError {
    RpcError::Refused(wire::Error::new(
        wire::ErrorCode::ResourceExhausted,
        "the disk is full",
    ))
}

/// Why the chat gives back the prompt sent under `input`.
fn given_back(chat: &Session, input: &[u8]) -> String {
    match first_state(chat, input) {
        Some(InputState::Rejected(refusal)) => refusal.detail.unwrap_or_default(),
        other => panic!("the message comes back: {other:?}"),
    }
}

/// A first message with a picture goes after the create, as the agent's
/// files are stored with it. The picture draws from the held bytes from
/// the press; when it cannot be stored, the chat gives the whole message
/// back, saying why, as it does any prompt the agent refused. Sent again,
/// it stores the picture first.
#[tokio::test]
async fn a_picture_that_could_not_be_stored_comes_back_with_its_message_and_is_tried_again() {
    let (fleet, mut calls, _inventory) = fleet_of(vec![]).await;
    let start = fleet.start(HOST_A, asked(b"new"), with_picture(b"in-1"));
    let chat = fleet.open(&key(b"new"), CHAT).await.unwrap();
    assert_eq!(chat.blob(b"pic").as_deref(), Some(&b"png"[..]));
    assert_eq!(first_state(&chat, b"in-1"), Some(InputState::Sent));

    let (request, reply) = calls.create().await;
    assert!(request.initial_prompt.is_none(), "files cannot go with it");
    reply.send(Ok(named(b"new"))).ok();
    let (stored, reply) = calls.put_blob().await;
    assert_eq!(
        (stored.agent_id.as_slice(), stored.bytes.as_slice()),
        (&b"new"[..], &b"png"[..])
    );
    reply.send(Err(disk_full())).ok();
    until(chat.changed(), || {
        matches!(first_state(&chat, b"in-1"), Some(InputState::Rejected(_))).then_some(())
    })
    .await;
    let why = given_back(&chat, b"in-1");
    assert!(why.starts_with("shot.png could not be attached"), "{why}");
    let mut whole = chat.state().inputs().get(b"in-1").unwrap().input.clone();
    assert_eq!(
        whole,
        prompt(b"in-1", "look \u{FFFC}", &[shot()]),
        "given back whole"
    );
    // What was held is tried once more as the start ends.
    let (_, reply) = calls.put_blob().await;
    reply.send(Err(disk_full())).ok();
    start.answered().await.expect("the agent is made");
    calls.none().await;

    whole.input_id = b"in-2".to_vec();
    let sending = chat.clone();
    tokio::spawn(async move { sending.send(whole).await });
    let (stored, reply) = calls.put_blob().await;
    assert_eq!(stored.bytes, b"png");
    reply.send(Ok(shot())).ok();
    let (sent, _reply) = calls.send_input().await;
    assert_eq!(sent.input.unwrap().input_id, b"in-2");
}

fn prompt(id: &[u8], text: &str, pictures: &[BlobRef]) -> wire::Input {
    let attachments = pictures.iter().cloned().map(image).collect();
    let mut input = ui_runtime::inputs::prompt(Kind::Codex, text, attachments).unwrap();
    input.input_id = id.to_vec();
    input
}

/// A picture attached in the chat of an agent being made is the person's to
/// send at once, as the agent does not have to exist to name it. It is
/// stored once the agent is made, before the message that carries it goes.
#[tokio::test]
async fn a_picture_attached_while_the_agent_is_made_is_stored_before_its_message_goes() {
    let (fleet, mut calls, _inventory) = fleet_of(vec![]).await;
    let start = fleet.start(HOST_A, asked(b"new"), words(b"in-1", "hello"));
    let chat = fleet.open(&key(b"new"), CHAT).await.unwrap();
    let (_, create) = calls.create().await;
    let picture = chat
        .put_blob("late.png", "image/png", b"late".to_vec())
        .await
        .expect("answered before the host has");
    assert_eq!((picture.name.as_str(), picture.size), ("late.png", 4));
    assert_eq!(chat.blob(&picture.hash).as_deref(), Some(&b"late"[..]));
    let input = prompt(b"in-2", "\u{FFFC}", std::slice::from_ref(&picture));
    let sending = chat.clone();
    tokio::spawn(async move { sending.send(input).await });
    until(chat.changed(), || first_state(&chat, b"in-2").map(drop)).await;
    calls.none().await;

    create.send(Ok(named(b"new"))).ok();
    let (stored, reply) = calls.put_blob().await;
    assert_eq!(
        (stored.agent_id.as_slice(), stored.bytes.as_slice()),
        (&b"new"[..], &b"late"[..])
    );
    assert_eq!(
        (stored.name, stored.mime),
        ("late.png".into(), "image/png".into())
    );
    calls.none().await;
    reply.send(Ok(picture)).ok();
    start.answered().await.expect("the agent is made");
    let (sent, _reply) = calls.send_input().await;
    assert_eq!(sent.input.unwrap().input_id, b"in-2");
    calls.none().await;
}

/// The same picture left in the composer is stored before the daemon is
/// handed the draft that names it.
#[tokio::test]
async fn a_picture_left_in_a_new_agents_composer_is_stored_before_its_draft_is_kept() {
    let (fleet, mut calls, _inventory) = fleet_of(vec![]).await;
    let start = fleet.start(HOST_A, asked(b"new"), words(b"in-1", "hello"));
    let chat = fleet.open(&key(b"new"), CHAT).await.unwrap();
    let (_, create) = calls.create().await;
    let picture = chat
        .put_blob("late.png", "image/png", b"late".to_vec())
        .await
        .unwrap();
    let left = wire::Draft {
        text: ui_view::PLACEHOLDER.into(),
        attachments: vec![image(picture.clone())],
    };
    fleet.keep_draft(&key(b"new"), left.clone());
    create.send(Ok(named(b"new"))).ok();
    let (_, reply) = calls.put_blob().await;
    calls.none().await;
    reply.send(Ok(picture)).ok();
    let (kept, reply) = calls.update_draft().await;
    assert_eq!(kept.draft, Some(left.clone()));
    reply.send(Ok(left)).ok();
    start.answered().await.expect("the agent is made");
    calls.none().await;
}

/// A host that refuses the agent leaves its files nowhere to be stored: the
/// start hands back those attached in its chat, sent or not, beside the
/// first message's, for the client to put back with the words.
#[tokio::test]
async fn a_start_its_host_refuses_hands_back_the_files_attached_meanwhile() {
    let (fleet, mut calls, _inventory) = fleet_of(vec![]).await;
    let start = fleet.start(HOST_A, asked(b"new"), with_picture(b"in-1"));
    let chat = fleet.open(&key(b"new"), CHAT).await.unwrap();
    let (_, create) = calls.create().await;
    let sent = chat
        .put_blob("sent.png", "image/png", b"sent".to_vec())
        .await
        .unwrap();
    let left = chat
        .put_blob("left.txt", "text/plain", b"left".to_vec())
        .await
        .unwrap();
    let opened = chat.attachment(&left.hash).await;
    assert_eq!(opened.as_deref(), Ok(&b"left"[..]), "it opens from here");
    assert_eq!(chat.blob(&left.hash).as_deref(), Some(&b"left"[..]));
    let input = prompt(b"in-2", "\u{FFFC}", std::slice::from_ref(&sent));
    let sending = chat.clone();
    tokio::spawn(async move { sending.send(input).await });
    until(chat.changed(), || first_state(&chat, b"in-2").map(drop)).await;

    create.send(Err(refused())).ok();
    let why = start.answered().await.expect_err("the host refuses it");
    assert_eq!(why.sent[0].attachments, [image(sent.clone())]);
    let held = |blob: BlobRef, bytes: &[u8]| HeldFile {
        blob,
        bytes: bytes.to_vec(),
    };
    assert_eq!(
        why.files,
        [
            held(shot(), b"png"),
            held(sent, b"sent"),
            held(left, b"left")
        ]
    );
    assert!(
        chat.put_blob("too-late.png", "image/png", b"x".to_vec())
            .await
            .is_err(),
        "there is nothing to hold it for"
    );
    calls.none().await;
}

/// What the person leaves in the composer of an agent being made waits for
/// it: a chat that opens again finds it, and the daemon is handed it once
/// the agent is made.
#[tokio::test]
async fn a_new_agents_draft_goes_to_the_daemon_once_it_is_made() {
    let (fleet, mut calls, _inventory) = fleet_of(vec![]).await;
    let start = fleet.start(HOST_A, asked(b"new"), words(b"in-1", "hello"));
    let (_, reply) = calls.create().await;
    fleet.keep_draft(&key(b"new"), draft("next"));
    assert_eq!(fleet.kept_draft(&key(b"new")).await, Some(draft("next")));
    calls.none().await;
    reply.send(Ok(named(b"new"))).ok();
    let (kept, reply) = calls.update_draft().await;
    assert_eq!(kept.agent_id, b"new");
    assert_eq!(kept.draft, Some(draft("next")));
    reply.send(Ok(draft("next"))).ok();
    start.answered().await.expect("the agent is made");
    calls.none().await;
}

/// With no chat showing the new agent, a first message its agent refused
/// waits as the agent's draft, so a chat opened on it later finds it, ahead
/// of what the person had begun to write after it.
#[tokio::test]
async fn a_first_message_refused_with_no_chat_on_it_waits_as_the_agents_draft() {
    let (fleet, mut calls, _inventory) = fleet_of(vec![]).await;
    let start = fleet.start(HOST_A, asked(b"new"), with_picture(b"in-1"));
    let (_, reply) = calls.create().await;
    fleet.keep_draft(&key(b"new"), draft("and then"));
    reply.send(Ok(named(b"new"))).ok();
    let (_, reply) = calls.put_blob().await;
    reply.send(Ok(shot())).ok();
    let (sent, reply) = calls.send_input().await;
    assert_eq!(sent.agent_id, b"new");
    assert_eq!(sent.input.unwrap().input_id, b"in-1");
    reply.send(Ok(rejected(wire::Refusal::Unsupported))).ok();
    let (kept, reply) = calls.update_draft().await;
    let draft = kept.draft.clone().unwrap();
    assert_eq!(kept.agent_id, b"new");
    assert_eq!(
        draft.text,
        format!("look {}\nand then", ui_view::PLACEHOLDER)
    );
    assert_eq!(draft.attachments.len(), 1);
    reply.send(Ok(draft)).ok();
    start.answered().await.expect("the agent is made");
    let held = fleet.session(&key(b"new")).unwrap();
    assert_eq!(first_state(&held, b"in-1"), None, "nothing to give back");
    calls.none().await;
}

/// A parked chat still has the new agent's session: a first message that
/// did not go waits there to be given back, not in a draft the parked
/// composer would overwrite.
#[tokio::test]
async fn a_first_message_refused_under_a_parked_chat_is_the_chats_to_give_back() {
    let (fleet, mut calls, _inventory) = fleet_of(vec![]).await;
    let start = fleet.start(HOST_A, asked(b"new"), with_picture(b"in-1"));
    let chat = fleet.open(&key(b"new"), CHAT).await.unwrap();
    let (_, reply) = calls.create().await;
    fleet.park(&key(b"new"), CHAT);
    reply.send(Ok(named(b"new"))).ok();
    let (_, reply) = calls.put_blob().await;
    reply.send(Ok(shot())).ok();
    let (_, reply) = calls.send_input().await;
    reply.send(Ok(rejected(wire::Refusal::Unsupported))).ok();
    start.answered().await.expect("the agent is made");
    assert_eq!(ui_view::refused_prompts(&chat.state()).len(), 1);
    calls.none().await;
}

/// Prompts sent behind the first message go one after another, in the
/// order they were sent.
#[tokio::test]
async fn prompts_behind_the_first_message_go_in_order() {
    let (fleet, mut calls, _inventory) = fleet_of(vec![]).await;
    let start = fleet.start(HOST_A, asked(b"new"), words(b"in-1", "hello"));
    let chat = fleet.open(&key(b"new"), CHAT).await.unwrap();
    let (_, create) = calls.create().await;
    for id in [b"in-2", b"in-3"] {
        let mut input = ui_runtime::inputs::prompt(Kind::Codex, "more", Vec::new()).unwrap();
        input.input_id = id.to_vec();
        let sending = chat.clone();
        tokio::spawn(async move { sending.send(input).await });
        until(chat.changed(), || first_state(&chat, id).map(|_| ())).await;
    }
    create.send(Ok(named(b"new"))).ok();
    start.answered().await.expect("the agent is made");
    let (sent, reply) = calls.send_input().await;
    assert_eq!(sent.input.unwrap().input_id, b"in-2");
    calls.none().await;
    reply.send(Ok(accepted(false))).ok();
    let (sent, _reply) = calls.send_input().await;
    assert_eq!(sent.input.unwrap().input_id, b"in-3");
}

/// A create whose answer was lost may have made the agent, so what is left
/// in its composer from then on is kept.
#[tokio::test]
async fn an_agent_whose_create_lost_its_answer_keeps_its_drafts() {
    let (fleet, mut calls, _inventory) = fleet_of(vec![]).await;
    let start = fleet.start(HOST_A, asked(b"new"), words(b"in-1", "hello"));
    let (_, reply) = calls.create().await;
    reply
        .send(Err(RpcError::Transport("the link dropped".into())))
        .ok();
    assert!(start.answered().await.expect("no refusal").is_none());
    fleet.keep_draft(&key(b"new"), draft("next"));
    let (kept, _reply) = calls.update_draft().await;
    assert_eq!(kept.draft, Some(draft("next")));
}

/// A create whose answer was lost is not a refusal: the host may have made
/// the agent. Its chat stays, saying it is not known, with the words in it
/// rather than handed back, and carries on once the fleet lists the agent.
/// Nothing is sent a second time.
#[tokio::test]
async fn a_start_whose_answer_was_lost_waits_in_its_chat_for_the_agent_to_be_listed() {
    let (fleet, mut calls, inventory) = fleet_of(vec![]).await;
    let mut streams = Streams::default();
    let start = fleet.start(HOST_A, asked(b"new"), words(b"in-1", "hello"));
    let chat = fleet.open(&key(b"new"), CHAT).await.unwrap();
    let (_, reply) = calls.create().await;
    reply.send(Err(lost())).ok();
    let answer = start.answered().await.expect("nobody refused it");
    assert!(answer.is_none(), "nobody knows whether it was made");
    assert!(chat.start_unknown(), "the chat says so");
    assert!(chat.ended().is_none());
    assert_eq!(first_state(&chat, b"in-1"), Some(InputState::Sent));
    assert!(fleet.state().agent(&key(b"new")).is_some());
    calls.none().await;

    inventory.send(inventory_agent(named(b"new")));
    streams.answer(&mut calls).await;
    serve_first(&streams, b"new", b"in-1");
    until(chat.changed(), || chat.state().caught_up().then_some(())).await;
    assert!(!chat.start_unknown());
    assert_eq!(first_state(&chat, b"in-1"), Some(InputState::Settled));
    calls.none().await;
}

/// The fleet can list the agent before its create is known to be lost: it
/// was made, and the chat never says otherwise.
#[tokio::test]
async fn a_listed_agent_whose_create_lost_its_answer_was_made() {
    let (fleet, mut calls, inventory) = fleet_of(vec![]).await;
    let mut streams = Streams::default();
    let start = fleet.start(HOST_A, asked(b"new"), words(b"in-1", "hello"));
    let chat = fleet.open(&key(b"new"), CHAT).await.unwrap();
    let (_, reply) = calls.create().await;
    inventory.send(inventory_agent(named(b"new")));
    until(fleet.changed(), || {
        fleet.state().listed(&key(b"new")).map(|_| ())
    })
    .await;
    reply.send(Err(lost())).ok();
    let made = start.answered().await.expect("it was made");
    assert_eq!(made.map(|agent| agent.agent_id), Some(b"new".to_vec()));
    assert!(!chat.start_unknown());
    streams.answer(&mut calls).await;
    serve_first(&streams, b"new", b"in-1");
    until(chat.changed(), || chat.state().caught_up().then_some(())).await;
    assert_eq!(first_state(&chat, b"in-1"), Some(InputState::Settled));
}

/// A create the node could not carry to the host made nothing: the words
/// come back as from a refusal, with why.
#[tokio::test]
async fn a_start_that_was_never_sent_hands_its_words_back() {
    let (fleet, mut calls, _inventory) = fleet_of(vec![]).await;
    let start = fleet.start(HOST_A, asked(b"new"), words(b"in-1", "hello"));
    fleet.keep_draft(&key(b"new"), draft("and then"));
    let (_, reply) = calls.create().await;
    let error = RpcError::Refused(wire::Error::because(
        wire::ErrorReason::HostUnreachable,
        "desk is not reachable",
    ));
    reply.send(Err(error.clone())).ok();
    let why = start.answered().await.expect_err("it never left");
    assert_eq!(why.error, error);
    assert_eq!(why.unsent, Some(draft("and then")));
    assert!(fleet.state().agent(&key(b"new")).is_none());
}

/// Two starts under way, answered out of order: each answers for its own
/// agent, and each chat holds its own message and outcome.
#[tokio::test]
async fn two_starts_under_way_are_answered_each_for_itself() {
    let (fleet, mut calls, inventory) = fleet_of(vec![]).await;
    let mut streams = Streams::default();
    let first = fleet.start(HOST_A, asked(b"one"), words(b"in-1", "first"));
    let second = fleet.start(HOST_A, asked(b"two"), words(b"in-2", "second"));
    let one = fleet.open(&key(b"one"), CHAT).await.unwrap();
    let two = fleet.open(&key(b"two"), CHAT).await.unwrap();
    assert_eq!(first_state(&one, b"in-1"), Some(InputState::Sent));
    assert_eq!(first_state(&one, b"in-2"), None);
    assert_eq!(first_state(&two, b"in-2"), Some(InputState::Sent));

    let mut replies = Vec::new();
    for _ in 0..2 {
        let (request, reply) = calls.create().await;
        replies.push((request.agent_id, reply));
    }
    replies.sort_by(|a, b| a.0.cmp(&b.0));
    let [(_, made_one), (_, made_two)] = <[_; 2]>::try_from(replies).ok().unwrap();
    made_two.send(Ok(named(b"two"))).ok();
    let two_made = second
        .answered()
        .await
        .expect("the second is made")
        .unwrap();
    assert_eq!(two_made.agent_id, b"two");
    assert!(one.starting(), "the first is still on its way");
    made_one.send(Err(refused())).ok();
    first.answered().await.expect_err("the first is refused");

    assert!(one.ended().is_some());
    assert!(two.ended().is_none());
    inventory.send(inventory_agent(named(b"two")));
    let (agent, _) = streams.answer(&mut calls).await;
    assert_eq!(agent, b"two");
    serve_first(&streams, b"two", b"in-2");
    until(two.changed(), || two.state().caught_up().then_some(())).await;
    assert_eq!(first_state(&two, b"in-2"), Some(InputState::Settled));
    calls.none().await;
}
