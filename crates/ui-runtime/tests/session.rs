//! The session driver against an in-memory runtime: every call it makes is
//! answered by hand, and time moves only when the test moves it.

use std::sync::Arc;

use client::{ManualClock, RpcError};
use support::*;
use ui_runtime::{
    DriverError, DriverEvent, InputError, PageError, Session, TRACE_EVENTS, TRANSCRIPT_DUMP,
    TraceEvent,
};
use ui_state::{Composer, Connection, InputOutcome, InputState, Refusal, Waiting};
use wire::{
    ErrorCode, GetBlobResponse, Input, Kind, ListItemsResponse, SendInputRequest, claude_input,
    codex_input,
};

use crate::support;

const KIND: Kind = Kind::Claude;
/// The window's cap in cases about something else.
const CAP: u32 = 200;

/// Opens a session and brings it to caught up with `rows` held rows.
async fn open_caught_up(
    clock: &ManualClock,
    rows: u64,
) -> (Arc<Session>, Calls, Feed<wire::SessionEvent>) {
    let (client, mut calls) = runtime();
    let open = tokio::spawn(Session::open(client, agent(KIND), 40, CAP, clock.clone()));
    let (_, feed) = calls.subscribe_session().await;
    feed.send(snapshot(KIND, rows, &[]));
    for order in 1..=rows {
        feed.send(ev(text_item(KIND, order, order, &format!("row {order}"))));
    }
    feed.send(caught_up(rows));
    let session = Arc::new(open.await.unwrap().expect("the session opens"));
    until(session.changed(), || {
        session.state().caught_up().then_some(())
    })
    .await;
    (session, calls, feed)
}

/// Ends the stream and lets the first backoff pass; returns the new feed.
async fn reconnect(
    clock: &ManualClock,
    session: &Session,
    calls: &mut Calls,
    feed: Feed<wire::SessionEvent>,
) -> Feed<wire::SessionEvent> {
    drop(feed);
    let now = clock_now(clock);
    clock.armed(now + 250).await;
    assert_eq!(session.state().connection(), Connection::Reconnecting);
    clock.advance(250);
    let (_, feed) = calls.subscribe_session().await;
    feed
}

fn clock_now(clock: &ManualClock) -> i64 {
    use client::Clock as _;
    clock.now_ms()
}

#[tokio::test]
async fn open_paints_the_snapshot_and_held_rows_before_it_returns() {
    let (client, mut calls) = runtime();
    let open = tokio::spawn(Session::open(
        client,
        agent(KIND),
        40,
        CAP,
        ManualClock::new(0),
    ));
    let (request, feed) = calls.subscribe_session().await;
    assert_eq!(request.tail, 40, "a client asks for a tail");
    feed.send(snapshot(KIND, 7, &[]));
    feed.send(ev(text_item(KIND, 6, 6, "older")));
    feed.send(ev(text_item(KIND, 7, 7, "newest")));
    let session = open.await.unwrap().expect("the session opens");
    {
        let state = session.state();
        assert!(state.has_snapshot());
        assert_eq!(state.transcript().len(), 2, "held rows are applied");
        assert!(!state.caught_up(), "the origin has not been reached");
        assert_eq!(state.composer(), Composer::Waiting(Waiting::CatchingUp));
    }
    feed.send(caught_up(7));
    until(session.changed(), || {
        session.state().caught_up().then_some(())
    })
    .await;
    assert_eq!(session.state().composer(), Composer::Send);
}

#[tokio::test]
async fn an_away_host_paints_its_held_rows_then_detached_with_send_disabled() {
    let (client, mut calls) = runtime();
    let open = tokio::spawn(Session::open(
        client,
        agent(KIND),
        40,
        CAP,
        ManualClock::new(0),
    ));
    let (_, feed) = calls.subscribe_session().await;
    feed.send(snapshot(KIND, 2, &[]));
    feed.send(ev(text_item(KIND, 1, 1, "cached")));
    feed.send(ev(text_item(KIND, 2, 2, "cached too")));
    feed.send(detached());
    let session = open.await.unwrap().unwrap();
    let state = session.state();
    assert_eq!(state.transcript().len(), 2, "the rows stay");
    assert!(!state.can_send());
    assert_eq!(state.composer(), Composer::Waiting(Waiting::Detached));
}

#[tokio::test]
async fn lagged_reopens_with_a_tail_at_once_and_dedupes_the_overlap() {
    let clock = ManualClock::new(0);
    let (session, mut calls, feed) = open_caught_up(&clock, 3).await;
    feed.send(lagged());
    let (request, feed) = calls.subscribe_session().await;
    assert_eq!(request.tail, 40);
    assert!(clock.sleeping().is_empty(), "no backoff after Lagged");
    assert!(!session.state().caught_up());
    assert_eq!(session.state().connection(), Connection::Live);
    feed.send(snapshot(KIND, 4, &[]));
    for order in 2..=4 {
        feed.send(ev(text_item(KIND, order, order, &format!("row {order}"))));
    }
    feed.send(caught_up(4));
    until(session.changed(), || {
        session.state().caught_up().then_some(())
    })
    .await;
    let keys: Vec<_> = session.state().transcript().keys().cloned().collect();
    assert_eq!(
        keys,
        ["k1", "k2", "k3", "k4"],
        "the overlap is deduped by key"
    );
    let trace = session.state().trace();
    assert!(
        trace
            .events
            .iter()
            .any(|traced| traced.event == TraceEvent::Driver(DriverEvent::Retail))
    );
}

#[tokio::test]
async fn the_end_of_the_stream_reconnects_on_the_sessions_clock_with_doubling_backoff() {
    let clock = ManualClock::new(10_000);
    let (session, mut calls, feed) = open_caught_up(&clock, 1).await;
    drop(feed);
    clock.armed(10_250).await;
    assert_eq!(session.state().connection(), Connection::Reconnecting);
    assert!(!session.state().caught_up());
    calls.none().await;
    clock.advance(250);
    calls.refuse_subscribe(transport()).await;
    clock.armed(10_750).await;
    calls.none().await;
    clock.advance(500);
    let (_, feed) = calls.subscribe_session().await;
    until(session.changed(), || {
        (session.state().connection() == Connection::Live).then_some(())
    })
    .await;
    feed.send(snapshot(KIND, 1, &[]));
    feed.send(caught_up(1));
    until(session.changed(), || {
        session.state().caught_up().then_some(())
    })
    .await;
    // Caught up again: the next outage starts from the first wait.
    drop(feed);
    clock.armed(11_000).await;
}

#[tokio::test]
async fn an_uncertain_input_is_settled_from_the_queue_or_the_items_and_otherwise_left() {
    // The connection dropping with the input in flight, and the daemon
    // saying it handed the input on and lost the agent's answer, are the
    // same uncertainty.
    for (lost, found) in ["transport", "answer lost", "carried and lost"]
        .into_iter()
        .flat_map(|lost| ["queue", "items", "nowhere"].map(|found| (lost, found)))
    {
        let clock = ManualClock::new(0);
        let (session, mut calls, feed) = open_caught_up(&clock, 2).await;
        let sending = tokio::spawn({
            let session = session.clone();
            async move { session.send_prompt("hello", Vec::new()).await }
        });
        let (request, reply) = calls.send_input().await;
        let id = request.input.unwrap().input_id;
        let error = match lost {
            "transport" => transport(),
            // The node carried it to the agent's host, and the link failed
            // or no answer began in time.
            "carried and lost" => aborted(),
            _ => RpcError::Refused(wire::Error {
                code: ErrorCode::Aborted as i32,
                message: "the agent's answer was lost; the input may or may not have arrived"
                    .into(),
                details: Vec::new(),
            }),
        };
        reply.send(Err(error)).ok();
        let sent = sending.await.unwrap();
        assert_eq!(sent.outcome, InputOutcome::Lost, "{lost}");
        assert_eq!(
            session.state().input_state(&id),
            Some(InputState::Uncertain)
        );
        let feed = reconnect(&clock, &session, &mut calls, feed).await;
        let queue: &[&[u8]] = if found == "queue" { &[&id] } else { &[] };
        feed.send(snapshot(KIND, 3, queue));
        feed.send(ev(text_item(KIND, 2, 2, "row 2")));
        if found == "items" {
            feed.send(ev(reflection(KIND, 3, 3, &id)));
        }
        // Before CaughtUp nothing is judged.
        assert_eq!(
            session.state().input_state(&id),
            Some(InputState::Uncertain),
            "{found}"
        );
        feed.send(caught_up(3));
        until(session.changed(), || {
            session.state().caught_up().then_some(())
        })
        .await;
        let expected = match found {
            "queue" => InputState::Queued,
            "items" => InputState::Settled,
            _ => InputState::Uncertain,
        };
        assert_eq!(
            session.state().input_state(&id),
            Some(expected),
            "{lost}: {found}"
        );
        if found == "nowhere" {
            assert_eq!(session.state().not_confirmed().count(), 1);
        }
        calls.none().await;
        drop(feed);
    }
}

#[tokio::test]
async fn an_unreachable_origin_is_an_error_never_an_empty_page() {
    let clock = ManualClock::new(0);
    let (session, mut calls, _feed) = open_caught_up(&clock, 3).await;
    let paging = tokio::spawn({
        let session = session.clone();
        async move { session.page_older().await }
    });
    let (_, reply) = calls.list_entries().await;
    reply.send(Err(unreachable())).ok();
    assert_eq!(paging.await.unwrap(), Err(PageError::OriginUnreachable));
    assert_eq!(session.state().transcript().len(), 3);
}

/// A chat of forty rows opened on its newest three, the person's messages
/// at 2, 20 and 39.
async fn open_far(clock: &ManualClock) -> (Arc<Session>, Calls, Feed<wire::SessionEvent>) {
    let (client, mut calls) = runtime();
    let open = tokio::spawn(Session::open(client, agent(KIND), 3, 3, clock.clone()));
    let (_, feed) = calls.subscribe_session().await;
    feed.send(snapshot(KIND, 40, &[]));
    feed.send(wire::SessionEvent {
        of: Some(wire::session_event::Of::Marks(wire::Marks {
            orders: vec![2, 20, 39],
        })),
    });
    for order in 38..=40 {
        feed.send(ev(message_or_text(order)));
    }
    feed.send(caught_up(40));
    let session = Arc::new(open.await.unwrap().expect("the session opens"));
    until(session.changed(), || {
        session.state().caught_up().then_some(())
    })
    .await;
    (session, calls, feed)
}

fn message_or_text(order: u64) -> wire::Item {
    wire::Item {
        from_person: [2, 20, 39].contains(&order),
        ..text_item(KIND, order, order, &format!("row {order}"))
    }
}

fn page(from: u64, to: u64, exhausted: bool) -> wire::ListEntriesResponse {
    let entry = |order| wire::Entry {
        of: Some(wire::entry::Of::Item(message_or_text(order))),
    };
    wire::ListEntriesResponse {
        entries: (from..=to).rev().map(entry).collect(),
        exhausted,
    }
}

/// Going to a message far above the window reads the pages between at their
/// largest until the window reaches it, though the window was at its cap
/// when the reader left the newest row. Going to one it holds reads nothing.
#[tokio::test]
async fn going_to_a_far_message_pages_until_the_window_reaches_it() {
    let clock = ManualClock::new(0);
    let (session, mut calls, _feed) = open_far(&clock).await;
    let go = |order| {
        let session = session.clone();
        tokio::spawn(async move { session.page_to(order).await })
    };
    assert_eq!(go(39).await.unwrap(), Ok(true));
    calls.none().await;
    session.follow(false);

    let far = go(20);
    for (below, from) in [(38, 25), (25, 11)] {
        let (request, reply) = calls.list_entries().await;
        assert_eq!(
            (request.before_order, request.page_size),
            (Some(below), 500)
        );
        reply.send(Ok(page(from, below - 1, false))).ok();
    }
    assert_eq!(far.await.unwrap(), Ok(true));
    calls.none().await;
    assert_eq!(session.state().oldest_entry(), Some(11));

    // The owner has trimmed past the oldest message since.
    let gone = go(2);
    let (_, reply) = calls.list_entries().await;
    reply.send(Ok(page(5, 10, true))).ok();
    assert_eq!(gone.await.unwrap(), Ok(false));
    assert_eq!(session.state().transcript().marks(), Some(&[20, 39][..]));
}

#[tokio::test]
async fn going_to_a_message_whose_host_is_away_says_so() {
    let clock = ManualClock::new(0);
    let (session, mut calls, _feed) = open_far(&clock).await;
    session.follow(false);
    let far = tokio::spawn({
        let session = session.clone();
        async move { session.page_to(2).await }
    });
    let (_, reply) = calls.list_entries().await;
    reply.send(Err(unreachable())).ok();
    assert_eq!(far.await.unwrap(), Err(PageError::OriginUnreachable));
}

#[tokio::test]
async fn previews_of_loaded_messages_need_no_call_and_the_rest_take_one() {
    let clock = ManualClock::new(0);
    let (session, mut calls, _feed) = open_far(&clock).await;
    let held = session.message_previews(&[39]).await;
    assert_eq!((held.len(), held[0].text.as_str()), (1, "row 39"));
    calls.none().await;

    let asked = tokio::spawn({
        let session = session.clone();
        async move { session.message_previews(&[2, 20, 39]).await }
    });
    let (request, reply) = calls.list_messages().await;
    assert_eq!(request.orders, [2, 20], "only those not loaded");
    let theirs = |order| wire::MessagePreview {
        order,
        ..Default::default()
    };
    reply
        .send(Ok(wire::ListMessagesResponse {
            messages: vec![theirs(2), theirs(20)],
        }))
        .ok();
    let mut orders: Vec<u64> = asked
        .await
        .unwrap()
        .iter()
        .map(|preview| preview.order)
        .collect();
    orders.sort();
    assert_eq!(orders, [2, 20, 39]);

    // The others' host is away: the one held still comes.
    let asked = tokio::spawn(async move { session.message_previews(&[2, 39]).await });
    let (_, reply) = calls.list_messages().await;
    reply.send(Err(unreachable())).ok();
    let held: Vec<u64> = asked.await.unwrap().iter().map(|one| one.order).collect();
    assert_eq!(held, [39]);
}

#[tokio::test]
async fn an_append_whose_base_is_not_held_is_answered_with_get() {
    let clock = ManualClock::new(0);
    let (session, mut calls, feed) = open_caught_up(&clock, 2).await;
    feed.send(append("k2", 5, 6, " more"));
    let (request, reply) = calls.get_item().await;
    assert_eq!(request.key, "k2");
    reply
        .send(Ok(text_item(KIND, 2, 6, "row 2 as of revision 6")))
        .ok();
    feed.send(append("k2", 6, 7, "!"));
    until(session.changed(), || {
        let state = session.state();
        let held = state.transcript().get("k2")?;
        (held.item.revision == 7).then(|| held.item.text.clone())
    })
    .await;
    assert_eq!(
        session.state().transcript().get("k2").unwrap().item.text,
        "row 2 as of revision 6!"
    );
}

/// An ask's answer as a card makes it, under the ask's key: for Codex an
/// approval.
fn answering(kind: Kind) -> Input {
    let answer = wire::ClaudeAnswer {
        ask_key: "ask-1".into(),
        of: None,
    };
    let of = match kind {
        Kind::Claude => wire::KindInput::Claude(wire::ClaudeInput {
            of: Some(claude_input::Of::Answer(answer)),
        }),
        _ => wire::KindInput::Codex(wire::CodexInput {
            of: Some(codex_input::Of::Answer(wire::CodexAnswer {
                ask_key: "ask-1".into(),
                of: Some(wire::codex_answer::Of::Approve(
                    wire::CodexDecision::Approve as i32,
                )),
            })),
        }),
    };
    Input::new(Vec::new(), of)
}

fn act_arm(request: &SendInputRequest) -> String {
    let of = request.input.as_ref().unwrap().decode_body();
    match of.as_ref().unwrap() {
        wire::KindInput::Claude(claude) => match claude.of.as_ref().unwrap() {
            claude_input::Of::Withdraw(_) => "withdraw",
            claude_input::Of::SendNow(_) => "send_now",
            claude_input::Of::Interrupt(_) => "interrupt",
            claude_input::Of::Answer(_) => "answer",
            _ => "other",
        },
        wire::KindInput::Codex(codex) => match codex.of.as_ref().unwrap() {
            codex_input::Of::Withdraw(_) => "withdraw",
            codex_input::Of::SendNow(_) => "send_now",
            codex_input::Of::Interrupt(_) => "interrupt",
            codex_input::Of::Answer(_) => "answer",
            _ => "other",
        },
        wire::KindInput::Acp(acp) => match acp.of.as_ref().unwrap() {
            wire::acp_input::Of::Withdraw(_) => "withdraw",
            wire::acp_input::Of::SendNow(_) => "send_now",
            wire::acp_input::Of::Interrupt(_) => "interrupt",
            wire::acp_input::Of::Answer(_) => "answer",
            _ => "other",
        },
    }
    .into()
}

#[tokio::test]
async fn acts_on_the_chat_go_in_the_kinds_own_arm_and_return_the_verdict() {
    for kind in [Kind::Claude, Kind::Codex] {
        let (client, mut calls) = runtime();
        let open = tokio::spawn(Session::open(
            client,
            agent(kind),
            40,
            CAP,
            ManualClock::new(0),
        ));
        let (_, feed) = calls.subscribe_session().await;
        feed.send(snapshot(kind, 1, &[b"queued-1"]));
        feed.send(caught_up(1));
        let session = Arc::new(open.await.unwrap().unwrap());
        for (act, verdict) in [
            ("withdraw", Ok(accepted(false))),
            ("send_now", Ok(accepted(false))),
            ("interrupt", Ok(rejected(wire::Refusal::Unsupported))),
            ("answer", Err(transport())),
        ] {
            let acting = tokio::spawn({
                let session = session.clone();
                async move {
                    match act {
                        "withdraw" => session.withdraw(b"queued-1").await,
                        "send_now" => session.send_now(b"queued-1").await,
                        "interrupt" => session.interrupt().await,
                        _ => session.answer(answering(kind)).await,
                    }
                }
            });
            let (request, reply) = calls.send_input().await;
            assert_eq!(act_arm(&request), act, "{kind:?}");
            if act == "send_now" {
                // Steering: the queued row reads steered while it is sent.
                let state = session.state();
                let row = &state.queue()[0];
                assert!(
                    row.steered,
                    "{kind:?}: a queued prompt sent now reads steered"
                );
            }
            let expected = match &verdict {
                Ok(response) if *response == accepted(false) => Ok(()),
                Ok(_) => Err(InputError::Rejected(Refusal::of(
                    wire::Refusal::Unsupported,
                ))),
                Err(_) => Err(InputError::Uncertain),
            };
            reply.send(verdict).ok();
            assert_eq!(acting.await.unwrap(), expected, "{kind:?} {act}");
        }
        drop(feed);
    }
}

#[tokio::test]
async fn the_exited_composer_resumes_with_the_draft_as_the_first_prompt() {
    let (client, mut calls) = runtime();
    let open = tokio::spawn(Session::open(
        client,
        exited(agent(KIND)),
        40,
        CAP,
        ManualClock::new(0),
    ));
    let (_, feed) = calls.subscribe_session().await;
    feed.send(snapshot(KIND, 1, &[]));
    feed.send(caught_up(1));
    let session = Arc::new(open.await.unwrap().unwrap());
    assert_eq!(session.state().composer(), Composer::Resume);

    // A failed resume keeps nothing: the draft is still the composer's.
    let draft = ui_runtime::inputs::submission("carry on", Vec::new());
    let resuming = tokio::spawn({
        let (session, draft) = (session.clone(), draft.clone());
        async move { session.resume_with(draft).await }
    });
    let (_, reply) = calls.resume().await;
    reply.send(Err(transport())).ok();
    assert!(resuming.await.unwrap().is_err());
    assert_eq!(session.state().inputs().iter().count(), 0);
    assert_eq!(session.state().composer(), Composer::Resume);

    let resuming = tokio::spawn({
        let (session, draft) = (session.clone(), draft.clone());
        async move { session.resume_with(draft).await }
    });
    let (request, reply) = calls.resume().await;
    assert_eq!(request.initial_prompt.as_ref(), Some(&draft));
    let mut live = agent(KIND);
    live.incarnation = 2;
    reply.send(Ok(live)).ok();
    resuming.await.unwrap().expect("resumed");
    let state = session.state();
    assert_eq!(state.composer(), Composer::Send);
    assert_eq!(state.sending().count(), 1, "the draft shows until it lands");
    drop(feed);
}

#[tokio::test]
async fn a_send_that_raced_the_exit_is_rejected_and_the_composer_offers_resume() {
    let clock = ManualClock::new(0);
    let (session, mut calls, _feed) = open_caught_up(&clock, 1).await;
    let sending = tokio::spawn({
        let session = session.clone();
        async move { session.send_prompt("too late", Vec::new()).await }
    });
    let (_, reply) = calls.send_input().await;
    reply.send(Ok(rejected(wire::Refusal::Exited))).ok();
    let sent = sending.await.unwrap();
    assert_eq!(
        session.state().input_state(&sent.id),
        Some(InputState::Rejected(Refusal::of(wire::Refusal::Exited)))
    );
    assert_eq!(session.state().composer(), Composer::Resume);
}

#[tokio::test]
async fn a_refused_call_is_a_rejection_never_uncertain() {
    let clock = ManualClock::new(0);
    let (session, mut calls, _feed) = open_caught_up(&clock, 1).await;
    let sending = tokio::spawn({
        let session = session.clone();
        async move { session.send_prompt("hi", Vec::new()).await }
    });
    let (_, reply) = calls.send_input().await;
    reply
        .send(Err(RpcError::Refused(wire::Error {
            code: ErrorCode::NotFound as i32,
            message: "no such agent".into(),
            details: Vec::new(),
        })))
        .ok();
    let sent = sending.await.unwrap();
    assert_eq!(
        session.state().input_state(&sent.id),
        Some(InputState::Rejected(Refusal {
            reason: ui_state::RefusalReason::Unspecified,
            detail: Some("no such agent".into()),
        }))
    );
}

#[tokio::test]
async fn attachment_bytes_are_fetched_lazily_once_and_redraw_their_row() {
    let (client, mut calls) = runtime();
    let open = tokio::spawn(Session::open(
        client,
        agent(KIND),
        40,
        CAP,
        ManualClock::new(0),
    ));
    let (_, feed) = calls.subscribe_session().await;
    feed.send(snapshot(KIND, 1, &[]));
    feed.send(ev(image_item(KIND, 1, 1, b"hash-1")));
    feed.send(caught_up(1));
    let session = open.await.unwrap().unwrap();
    session.take_changes();
    calls.none().await;
    assert_eq!(session.blob(b"hash-1"), None, "a placeholder until fetched");
    let (request, reply) = calls.get_blob().await;
    assert_eq!(request.hash, b"hash-1");
    assert_eq!(session.blob(b"hash-1"), None);
    calls.none().await;
    reply
        .send(Ok(GetBlobResponse {
            bytes: b"png".to_vec(),
        }))
        .ok();
    let bytes = until(session.changed(), || session.blob(b"hash-1")).await;
    assert_eq!(&*bytes, b"png");
    assert_eq!(session.take_changes().keys, ["k1"], "the row redraws");
    calls.none().await;
}

#[tokio::test]
async fn opening_an_attachment_still_downloading_waits_for_that_download() {
    let (client, mut calls) = runtime();
    let open = tokio::spawn(Session::open(
        client,
        agent(KIND),
        40,
        CAP,
        ManualClock::new(0),
    ));
    let (_, feed) = calls.subscribe_session().await;
    feed.send(snapshot(KIND, 1, &[]));
    feed.send(ev(image_item(KIND, 1, 1, b"hash-1")));
    feed.send(caught_up(1));
    let session = open.await.unwrap().unwrap();
    session.take_changes();
    calls.none().await;
    assert_eq!(session.blob(b"hash-1"), None, "starts the download");
    let (_, reply) = calls.get_blob().await;
    let (bytes, ()) = tokio::join!(session.attachment(b"hash-1"), async {
        calls.none().await;
        reply
            .send(Ok(GetBlobResponse {
                bytes: b"png".to_vec(),
            }))
            .ok();
    });
    assert_eq!(&*bytes.unwrap(), b"png");
    calls.none().await;
}

#[tokio::test]
async fn the_trace_is_bounded_and_replays_from_its_starting_state() {
    let clock = ManualClock::new(0);
    let (session, _calls, feed) = open_caught_up(&clock, 1).await;
    for revision in 2..=1_000u64 {
        feed.send(ev(text_item(
            KIND,
            1,
            revision,
            &format!("revision {revision}"),
        )));
    }
    until(session.changed(), || {
        let state = session.state();
        (state.transcript().get("k1")?.item.revision == 1_000).then_some(())
    })
    .await;
    let state = session.state();
    let trace = state.trace();
    assert!(trace.events.len() <= TRACE_EVENTS);
    assert!(trace.events.len() >= TRACE_EVENTS / 2);
    assert_eq!(trace.replay(), *state, "the trace replays to the state");
    drop(state);
    let seqs: Vec<u64> = trace.events.iter().map(|traced| traced.seq).collect();
    assert!(
        seqs.windows(2).all(|pair| pair[1] == pair[0] + 1),
        "in order, no gaps"
    );
}

#[tokio::test]
async fn a_sessions_history_is_its_trace_in_the_form_a_dump_carries() {
    let clock = ManualClock::new(0);
    let (session, _calls, _feed) = open_caught_up(&clock, 2).await;
    let history = session.history();
    assert_eq!(history.agent_id, agent(KIND).agent_id);
    let start = history
        .start
        .clone()
        .expect("the state the trace began from");
    let events = history.events.clone().expect("the events since").traced;
    assert!(
        events.windows(2).all(|pair| pair[1].seq == pair[0].seq + 1),
        "in order, no gaps"
    );
    let driver: Vec<&str> = events
        .iter()
        .filter_map(|traced| match &traced.event {
            Some(wire::dump::client_traced::Event::Driver(driver)) => Some(driver.as_str()),
            _ => None,
        })
        .collect();
    assert!(driver.contains(&"Subscribed { tail: 40 }"), "{driver:?}");

    // Read back, the start and its messages replay to the session as it
    // stands.
    let mut replayed = ui_state::SessionState::from_wire(start).expect("the start reads back");
    for traced in events {
        if let Some(wire::dump::client_traced::Event::Msg(msg)) = traced.event {
            replayed.update(ui_state::Msg::from_wire(msg).expect("a message reads back"));
        }
    }
    assert_eq!(replayed, *session.state());
}

#[tokio::test]
async fn closing_drops_the_stream_and_a_late_result_changes_nothing() {
    let (client, mut calls) = runtime();
    let open = tokio::spawn(Session::open(
        client,
        agent(KIND),
        40,
        CAP,
        ManualClock::new(0),
    ));
    let (_, feed) = calls.subscribe_session().await;
    feed.send(snapshot(KIND, 1, &[]));
    feed.send(ev(image_item(KIND, 1, 1, b"hash-1")));
    feed.send(caught_up(1));
    let session = open.await.unwrap().unwrap();
    assert_eq!(session.blob(b"hash-1"), None);
    let (_, reply) = calls.get_blob().await;
    // Dropping the session drops its stream; a call still in flight
    // changes nothing.
    drop(session);
    tokio::time::timeout(PATIENCE, async {
        while !feed.is_closed() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the stream is dropped");
    reply
        .send(Ok(GetBlobResponse {
            bytes: b"late".to_vec(),
        }))
        .ok();
    calls.none().await;
}

#[tokio::test]
async fn an_agent_the_runtime_no_longer_serves_ends_the_session() {
    let clock = ManualClock::new(0);
    let (session, mut calls, feed) = open_caught_up(&clock, 1).await;
    drop(feed);
    clock.armed(250).await;
    clock.advance(250);
    calls
        .refuse_subscribe(RpcError::Refused(wire::Error {
            code: ErrorCode::NotFound as i32,
            message: "no such agent".into(),
            details: Vec::new(),
        }))
        .await;
    let ended = until(session.changed(), || session.ended()).await;
    assert_eq!(ended.code(), Some(ErrorCode::NotFound));
    calls.none().await;
    assert!(clock.sleeping().is_empty(), "nothing retries");
}

#[tokio::test]
async fn a_refusals_words_reach_no_trace_only_its_kind() {
    let clock = ManualClock::new(0);
    let (session, mut calls, feed) = open_caught_up(&clock, 1).await;
    drop(feed);
    clock.armed(250).await;
    clock.advance(250);
    let words = "the far host says zebra";
    calls
        .refuse_subscribe(RpcError::Refused(wire::Error::because(
            wire::ErrorReason::HostUnreachable,
            words,
        )))
        .await;
    until(session.changed(), || session.ended()).await;
    let ended = format!(
        "{:?}",
        DriverEvent::Ended {
            error: DriverError::Refused {
                code: ErrorCode::FailedPrecondition,
                reason: Some(wire::ErrorReason::HostUnreachable),
            },
        }
    );
    for history in [session.history(), session.record()] {
        let drivers: Vec<_> = history
            .events
            .unwrap_or_default()
            .traced
            .into_iter()
            .filter_map(|traced| match traced.event {
                Some(wire::dump::client_traced::Event::Driver(driver)) => Some(driver),
                _ => None,
            })
            .collect();
        assert!(drivers.contains(&ended), "{drivers:?}");
        assert!(
            !drivers.iter().any(|driver| driver.contains("zebra")),
            "{drivers:?}"
        );
    }
}

fn keys(session: &Session) -> Vec<String> {
    session.state().transcript().keys().cloned().collect()
}

#[tokio::test]
async fn a_following_window_trims_to_its_cap_and_a_return_past_the_held_rows_reloads_the_head() {
    let (client, mut calls) = runtime();
    let open = tokio::spawn(Session::open(
        client,
        agent(KIND),
        3,
        3,
        ManualClock::new(0),
    ));
    let (_, feed) = calls.subscribe_session().await;
    feed.send(snapshot(KIND, 3, &[]));
    for order in 1..=3 {
        feed.send(ev(text_item(KIND, order, order, &format!("row {order}"))));
    }
    feed.send(caught_up(3));
    let session = open.await.unwrap().expect("the session opens");
    until(session.changed(), || {
        session.state().caught_up().then_some(())
    })
    .await;

    // Following, a live row trims the top, and the full window fetches no
    // page however often the client asks.
    feed.send(ev(text_item(KIND, 4, 4, "row 4")));
    until(session.changed(), || {
        (session.state().transcript().head() == Some(4)).then_some(())
    })
    .await;
    assert_eq!(keys(&session), ["k2", "k3", "k4"]);
    assert_eq!(session.page_older().await, Ok(0));
    calls.none().await;

    // In history, arrivals are held apart until they pass the cap.
    session.follow(false);
    for order in 5..=8 {
        feed.send(ev(text_item(KIND, order, order, &format!("row {order}"))));
    }
    until(session.changed(), || {
        session.state().head_moved_on().then_some(())
    })
    .await;
    assert!(session.state().arrivals_held());
    assert_eq!(
        keys(&session),
        ["k2", "k3", "k4"],
        "the reader's window stays"
    );
    session.take_changes();

    // The return reopens the stream with a fresh tail, keeping the old
    // window on screen until the fresh one is caught up.
    session.follow(true);
    let (request, fresh) = calls.subscribe_session().await;
    assert_eq!(request.tail, 3);
    assert!(feed.is_closed(), "the old stream is dropped");
    fresh.send(snapshot(KIND, 9, &[]));
    for order in 7..=9 {
        fresh.send(ev(text_item(KIND, order, order, &format!("row {order}"))));
    }
    until(session.changed(), || {
        session.state().reset_pending().then_some(())
    })
    .await;
    assert_eq!(keys(&session), ["k2", "k3", "k4"]);
    fresh.send(caught_up(9));
    until(session.changed(), || {
        (!session.state().reset_pending()).then_some(())
    })
    .await;
    assert_eq!(keys(&session), ["k7", "k8", "k9"]);
    assert!(session.take_changes().reloaded, "the swap reports reloaded");
    assert!(!session.state().arrivals_held());

    let state = session.state();
    let trace = state.trace();
    assert!(
        trace
            .events
            .iter()
            .any(|traced| traced.event == TraceEvent::Driver(DriverEvent::Reload))
    );
    assert_eq!(trace.replay(), *state, "the trace rebuilds the same window");
}

#[tokio::test]
async fn a_return_whose_held_rows_fit_releases_them_without_a_fetch() {
    let (client, mut calls) = runtime();
    let open = tokio::spawn(Session::open(
        client,
        agent(KIND),
        3,
        3,
        ManualClock::new(0),
    ));
    let (_, feed) = calls.subscribe_session().await;
    feed.send(snapshot(KIND, 3, &[]));
    for order in 1..=3 {
        feed.send(ev(text_item(KIND, order, order, &format!("row {order}"))));
    }
    feed.send(caught_up(3));
    let session = open.await.unwrap().expect("the session opens");
    session.follow(false);
    for order in 4..=5 {
        feed.send(ev(text_item(KIND, order, order, &format!("row {order}"))));
    }
    until(session.changed(), || {
        (session.state().held_arrivals() == 2).then_some(())
    })
    .await;
    // In history a page is not bounded by the cap.
    let paging = tokio::spawn({
        let session = Arc::new(session);
        let paged = session.clone();
        async move { (paged.page_older().await, session) }
    });
    let (request, reply) = calls.list_entries().await;
    assert_eq!(request.page_size, ui_runtime::PAGE_ENTRIES);
    reply.send(Ok(wire::ListEntriesResponse::default())).ok();
    let (_, session) = paging.await.unwrap();
    session.follow(true);
    calls.none().await;
    assert_eq!(keys(&session), ["k3", "k4", "k5"]);
    assert!(!feed.is_closed());
}

// --- decided: sends the host never received are refused ----------------------

/// Decided: an input the runtime refused before it was written, because the
/// agent's host could not be reached, never left. It is refused like any
/// other, and nothing sends it again once the host is back: the person
/// sends it again if they want it. Covers a prompt and an ask answer.
#[tokio::test]
async fn an_input_refused_because_the_host_was_unreachable_is_refused_and_never_sent_again() {
    for act in ["prompt", "answer"] {
        let clock = ManualClock::new(0);
        let (session, mut calls, feed) = open_caught_up(&clock, 2).await;
        let sending = tokio::spawn({
            let session = session.clone();
            async move {
                match act {
                    "prompt" => {
                        session.send_prompt("hello", Vec::new()).await;
                        None
                    }
                    _ => session.answer(answering(KIND)).await.err(),
                }
            }
        });
        let (request, reply) = calls.send_input().await;
        let id = request.input.unwrap().input_id;
        reply.send(Err(host_unreachable())).ok();
        let refusal = Refusal::of(ui_state::RefusalReason::HostUnreachable);
        let error = sending.await.unwrap();
        if act == "answer" {
            assert_eq!(error, Some(InputError::Rejected(refusal.clone())));
        }
        assert_eq!(
            session.state().input_state(&id),
            Some(InputState::Rejected(refusal)),
            "{act}: an input that never left is refused"
        );
        // The host comes back: the chat reconnects and catches up.
        let feed = reconnect(&clock, &session, &mut calls, feed).await;
        feed.send(snapshot(KIND, 3, &[]));
        feed.send(ev(text_item(KIND, 2, 2, "row 2")));
        feed.send(caught_up(3));
        until(session.changed(), || {
            session.state().caught_up().then_some(())
        })
        .await;
        let again = tokio::time::timeout(std::time::Duration::from_millis(200), calls.next()).await;
        if let Ok(Call::SendInput(request, _)) = again {
            panic!("{act}: the refused input went again: {request:?}");
        }
        drop(feed);
    }
}

/// An input the node could not carry to its agent's host never left, for
/// either reason: no link reached the host, or only the relay does and the
/// plan lapsed. Both read as the host being away, which the composer
/// holds: refused, never uncertain, the lapse in its own words so the chat
/// says why. The input was addressed to the agent's host, named by the row.
#[tokio::test]
async fn an_input_that_never_left_for_its_host_is_held_for_either_reason() {
    for (why, error) in [("unreachable", host_unreachable()), ("lapsed", lapsed())] {
        let clock = ManualClock::new(0);
        let (session, mut calls, _feed) = open_caught_up(&clock, 2).await;
        let sending = tokio::spawn({
            let session = session.clone();
            async move { session.send_prompt("hello", Vec::new()).await }
        });
        let (request, reply) = calls.send_input().await;
        assert_eq!(request.agent_id, agent(KIND).agent_id, "{why}");
        let id = request.input.unwrap().input_id;
        let detail = (why == "lapsed").then(|| error.to_string());
        reply.send(Err(error)).ok();
        let sent = sending.await.unwrap();
        assert_eq!(
            sent.outcome,
            InputOutcome::NotSent {
                detail: detail.clone()
            },
            "{why}"
        );
        assert_eq!(
            session.state().input_state(&id),
            Some(InputState::Rejected(Refusal {
                reason: ui_state::RefusalReason::HostUnreachable,
                detail,
            })),
            "{why}"
        );
        assert_eq!(session.state().not_confirmed().count(), 0, "{why}");
        let host = uuid::Uuid::from_slice(HOST_A).unwrap();
        assert_eq!(
            calls.addressed("SendInput"),
            [wire::authority(&host)],
            "{why}: the input is addressed to the agent's host"
        );
    }
}

#[tokio::test]
async fn a_transcript_that_fails_its_check_asks_for_a_dump_with_its_trace_cut_there() {
    let (client, mut calls) = runtime();
    let open = tokio::spawn(Session::open(
        client,
        agent(KIND),
        40,
        CAP,
        ManualClock::new(0),
    ));
    let (_, feed) = calls.subscribe_session().await;
    feed.send(snapshot(KIND, 3, &[]));
    // An origin skipping an order breaks the block the client holds.
    feed.send(ev(text_item(KIND, 1, 1, "one")));
    feed.send(ev(text_item(KIND, 3, 3, "three")));
    let _session = open.await.unwrap().expect("the session opens");
    feed.send(caught_up(3));
    let Call::Dump(request, reply) = calls.next().await else {
        panic!("the driver asked for no dump");
    };
    assert!(request.automatic);
    assert!(
        request.reason.starts_with(TRANSCRIPT_DUMP) && request.reason.contains("between 1 and 3"),
        "{}",
        request.reason
    );
    // The session's record rides along, cut at the message that broke the
    // transcript, for the daemon to write before it answers.
    let [history] = &request.sessions[..] else {
        panic!("{} sessions in the request", request.sessions.len());
    };
    let history = <wire::dump::ClientSessionHistory as prost::Message>::decode(history.as_slice())
        .expect("a session");
    assert_eq!(history.agent_id, agent(KIND).agent_id);
    assert!(history.structure_only, "a check's dump carries the record");
    let events = &history.events.as_ref().expect("events").traced;
    let last = events.last().expect("an event");
    assert!(
        matches!(
            &last.event,
            Some(wire::dump::client_traced::Event::Msg(
                wire::dump::ClientSessionMsg {
                    of: Some(wire::dump::client_session_msg::Of::Event(
                        wire::SessionEvent {
                            of: Some(wire::session_event::Of::CaughtUp(_))
                        }
                    ))
                }
            ))
        ),
        "{last:?}"
    );
    reply
        .send(Ok(wire::DumpResponse {
            report_path: "elsewhere".to_owned(),
        }))
        .unwrap();

    // The same transcript fails again at the next CaughtUp: one dump is
    // enough for the session.
    feed.send(caught_up(3));
    feed.send(lagged());
    let (_, _feed) = calls.subscribe_session().await;
}

/// A prompt carrying an image for an agent that takes none is refused at
/// once and never sent, as a prompt the agent refused is: it is among the
/// refused prompts with its words and attachments, so the client gives the
/// draft back with why.
#[tokio::test]
async fn an_attachment_the_agent_does_not_take_is_refused_and_kept_as_a_refused_prompt() {
    let (client, mut calls) = runtime();
    let open = tokio::spawn(Session::open(
        client,
        agent(Kind::Acp),
        40,
        CAP,
        ManualClock::new(0),
    ));
    let (_, feed) = calls.subscribe_session().await;
    let mut snapshot = snapshot(Kind::Acp, 1, &[]);
    if let Some(wire::session_event::Of::Snapshot(held)) = &mut snapshot.of {
        held.capabilities = Some(Box::new(wire::AgentCapabilities::acp(true, false, false)));
    }
    feed.send(snapshot);
    feed.send(caught_up(1));
    let session = Arc::new(open.await.unwrap().unwrap());
    let image = wire::Attachment {
        of: Some(wire::attachment::Of::Image(wire::BlobRef {
            hash: vec![7; 32],
            name: "shot.png".into(),
            mime: "image/png".into(),
            size: 8,
        })),
        ..Default::default()
    };
    // Nothing answers a send here, so one that went out would never return.
    let sent = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        session.send_prompt("look at this \u{FFFC}", vec![image.clone()]),
    )
    .await
    .expect("refused without being sent");
    assert!(!sent.id.is_empty(), "the refusal is recorded under an id");
    let state = session.state();
    assert_eq!(
        state.input_state(&sent.id),
        Some(InputState::Rejected(Refusal::of(
            wire::Refusal::Unsupported
        )))
    );
    let refused = ui_view::refused_prompts(&state);
    assert_eq!(refused.len(), 1);
    assert_eq!(refused[0].input_id, sent.id);
    let kept = state
        .inputs()
        .iter()
        .find(|input| input.id == sent.id)
        .map(|input| input.what.clone());
    assert_eq!(
        kept,
        Some(ui_state::InputWhat::Prompt {
            text: "look at this \u{FFFC}".into(),
            attachments: vec![image],
        })
    );
    drop(feed);
}

/// Opens a session with the opening tail every client asks for, its
/// stream holding `opening` before CaughtUp; returns it with its calls and
/// stream.
async fn open_by_entries(
    opening: Vec<wire::SessionEvent>,
) -> (Arc<Session>, Calls, Feed<wire::SessionEvent>) {
    let (client, mut calls) = runtime();
    let open = tokio::spawn(Session::open(
        client,
        agent(KIND),
        ui_runtime::OPEN_TAIL_ENTRIES,
        CAP,
        ManualClock::new(0),
    ));
    let (request, feed) = calls.subscribe_session().await;
    assert_eq!(request.tail, ui_runtime::OPEN_TAIL_ENTRIES);
    feed.send(snapshot(KIND, 1_000, &[]));
    for event in opening {
        feed.send(event);
    }
    feed.send(caught_up(1_000));
    let session = Arc::new(open.await.unwrap().expect("the session opens"));
    until(session.changed(), || {
        session.state().caught_up().then_some(())
    })
    .await;
    (session, calls, feed)
}

#[tokio::test]
async fn a_session_opens_with_the_newest_24_entries() {
    let (session, mut calls, _feed) =
        open_by_entries(vec![ev_turn(finished_turn(1, 1, 4)), ev(said(5, 0))]).await;
    {
        let state = session.state();
        assert_eq!(state.transcript().entries_len(), 2);
        assert_eq!(state.oldest_entry(), Some(1));
        assert!(!state.transcript().has_older());
    }
    calls.none().await;
}

/// Older than an opening are finished turns and loose items, so a page is
/// one fixed size, asked once whatever it draws.
#[tokio::test]
async fn paging_older_asks_one_page_of_entries() {
    let (session, mut calls, _feed) = open_by_entries(vec![ev(said(100, 0))]).await;
    let paging = tokio::spawn({
        let session = session.clone();
        async move { session.page_older().await }
    });
    let (request, reply) = calls.list_entries().await;
    assert_eq!(request.before_order, Some(100));
    assert_eq!(request.page_size, ui_runtime::PAGE_ENTRIES);
    let nothing: Vec<wire::Entry> = (76..=99)
        .rev()
        .map(|order| item_entry(undrawn(order, 0)))
        .collect();
    reply
        .send(Ok(wire::ListEntriesResponse {
            entries: nothing,
            exhausted: false,
        }))
        .ok();
    assert_eq!(paging.await.unwrap(), Ok(24));
    calls.none().await;
    assert_eq!(session.state().oldest_entry(), Some(76));
}

/// A chat opened mid-way through a running turn holds its prompt and its
/// newest items. Expanding its earlier work reads the turn from its top,
/// page by page, into the gap, while its newest items go on arriving live.
#[tokio::test]
async fn expanding_the_running_turns_earlier_work_reads_it_from_the_top() {
    let mut opening = vec![ev_turn(finished_turn(1, 1, 3)), ev_turn(running_turn(2, 4))];
    opening.extend((277..=300).map(|order| ev(said(order, 2))));
    let (session, mut calls, feed) = open_by_entries(opening).await;
    {
        let state = session.state();
        let transcript = state.transcript();
        assert_eq!(transcript.running_gap(), Some(5..=276));
        assert_eq!(
            transcript.work(2),
            Some(ui_state::Work::Folded { through: 4 })
        );
        assert_eq!(state.oldest_entry(), Some(1));
    }
    let reading = tokio::spawn({
        let session = session.clone();
        async move { session.open_turn(2).await }
    });
    let (request, reply) = calls.list_items().await;
    assert_eq!(
        (request.turn, request.after_order),
        (2, 4),
        "from the turn's top, after its prompt"
    );
    // A new item arrives live while the page is out.
    feed.send(ev(said(301, 2)));
    reply
        .send(Ok(ListItemsResponse {
            items: (5..=204).map(|order| said(order, 2)).collect(),
            done: false,
        }))
        .ok();
    let (request, reply) = calls.list_items().await;
    assert_eq!((request.turn, request.after_order), (2, 204));
    reply
        .send(Ok(ListItemsResponse {
            items: (205..=301).map(|order| said(order, 2)).collect(),
            done: true,
        }))
        .ok();
    assert_eq!(reading.await.unwrap(), Ok(()));
    let state = session.state();
    assert_eq!(state.transcript().running_gap(), None);
    assert_eq!(state.transcript().work(2), Some(ui_state::Work::Whole));
    assert!(state.transcript().get("k301").is_some());
    assert_eq!(state.transcript().check(), Ok(()));
}

/// A page of the running turn's earlier work that answers after the reader
/// closed it lands nowhere: the work stays in its gap, the turn is not
/// kept whole, and no more of it is read.
#[tokio::test]
async fn a_page_answering_after_the_reader_closed_the_earlier_work_lands_nowhere() {
    let mut opening = vec![ev_turn(finished_turn(1, 1, 3)), ev_turn(running_turn(2, 4))];
    opening.extend((277..=300).map(|order| ev(said(order, 2))));
    let (session, mut calls, _feed) = open_by_entries(opening).await;
    let reading = tokio::spawn({
        let session = session.clone();
        async move { session.open_turn(2).await }
    });
    let (_, reply) = calls.list_items().await;
    session.close_turn(2);
    reply
        .send(Ok(ListItemsResponse {
            items: (5..=204).map(|order| said(order, 2)).collect(),
            done: false,
        }))
        .ok();
    assert_eq!(reading.await.unwrap(), Ok(()));
    calls.none().await;
    let state = session.state();
    let transcript = state.transcript();
    assert_eq!(transcript.running_gap(), Some(5..=276));
    assert!(transcript.get("k5").is_none(), "the page put work back");
    assert!(!transcript.turn(2).unwrap().kept);
    assert_eq!(transcript.check(), Ok(()));
}

#[tokio::test]
async fn opening_a_turn_reads_it_from_the_top_until_done() {
    let (session, mut calls, _feed) =
        open_by_entries(vec![ev_turn(finished_turn(1, 1, 5)), ev(said(6, 0))]).await;
    assert_eq!(
        session.state().transcript().work(1),
        Some(ui_state::Work::Folded { through: 1 })
    );
    let reading = tokio::spawn({
        let session = session.clone();
        async move { session.open_turn(1).await }
    });
    let (request, reply) = calls.list_items().await;
    assert_eq!(
        (request.turn, request.after_order, request.page_size),
        (1, 1, ui_runtime::TURN_PAGE_ITEMS),
        "from the turn's top, after what is held of it"
    );
    reply
        .send(Ok(ListItemsResponse {
            items: vec![said(2, 1), said(3, 1)],
            done: false,
        }))
        .ok();
    let (request, reply) = calls.list_items().await;
    assert_eq!((request.turn, request.after_order), (1, 3));
    reply
        .send(Ok(ListItemsResponse {
            items: vec![said(4, 1), said(5, 1)],
            done: true,
        }))
        .ok();
    assert_eq!(reading.await.unwrap(), Ok(()));
    assert_eq!(
        session.state().transcript().work(1),
        Some(ui_state::Work::Whole)
    );
    // Held whole, opening it again reads nothing.
    assert_eq!(session.open_turn(1).await, Ok(()));
    calls.none().await;
}

#[tokio::test]
async fn a_turn_on_a_copy_with_the_owner_away_reads_unreachable() {
    let (session, mut calls, _feed) = open_by_entries(vec![ev_turn(finished_turn(1, 1, 5))]).await;
    let reading = tokio::spawn({
        let session = session.clone();
        async move { session.open_turn(1).await }
    });
    let (_, reply) = calls.list_items().await;
    reply.send(Err(host_unreachable())).ok();
    assert_eq!(reading.await.unwrap(), Err(PageError::OriginUnreachable));
    let unreachable = |session: &Session| {
        session
            .state()
            .transcript()
            .turn(1)
            .is_some_and(|turn| turn.unread == Some(ui_state::Unread::Unreachable))
    };
    assert!(unreachable(&session), "the line says the owner is away");
    // Opened again while it reads unreachable, nothing is asked; closed and
    // opened, it is tried again.
    assert_eq!(session.open_turn(1).await, Ok(()));
    calls.none().await;
    session.close_turn(1);
    assert!(!unreachable(&session));
    let reading = tokio::spawn({
        let session = session.clone();
        async move { session.open_turn(1).await }
    });
    let (request, reply) = calls.list_items().await;
    assert_eq!(request.turn, 1);
    reply
        .send(Ok(ListItemsResponse {
            items: (2..=5).map(|order| said(order, 1)).collect(),
            done: true,
        }))
        .ok();
    assert_eq!(reading.await.unwrap(), Ok(()));
    assert_eq!(
        session.state().transcript().work(1),
        Some(ui_state::Work::Whole)
    );
}

/// A read of a turn the reader closed while its page was out answers into
/// nothing: its owner being away then does not mark the turn, so opening
/// it again reads it.
#[tokio::test]
async fn an_unreachable_answer_to_a_closed_turns_read_marks_nothing() {
    let (session, mut calls, _feed) = open_by_entries(vec![ev_turn(finished_turn(1, 1, 5))]).await;
    let reading = tokio::spawn({
        let session = session.clone();
        async move { session.open_turn(1).await }
    });
    let (_, reply) = calls.list_items().await;
    session.close_turn(1);
    reply.send(Err(host_unreachable())).ok();
    let _ = reading.await.unwrap();
    assert!(
        session
            .state()
            .transcript()
            .turn(1)
            .unwrap()
            .unread
            .is_none(),
        "a closed turn's late failure says nothing"
    );
    let reading = tokio::spawn({
        let session = session.clone();
        async move { session.open_turn(1).await }
    });
    let (request, reply) = calls.list_items().await;
    assert_eq!(request.turn, 1);
    reply
        .send(Ok(ListItemsResponse {
            items: (2..=5).map(|order| said(order, 1)).collect(),
            done: true,
        }))
        .ok();
    assert_eq!(reading.await.unwrap(), Ok(()));
}

/// A turn the owner no longer keeps (its retention took it) fails to read
/// with no turn: the read stops and the turn reads failed, so its line
/// stops saying it loads. Opened again it reads nothing until the reader
/// closes it; closed and opened, it is tried again.
#[tokio::test]
async fn a_turn_that_fails_to_read_for_another_reason_stops_loading() {
    let (session, mut calls, _feed) = open_by_entries(vec![ev_turn(finished_turn(1, 1, 5))]).await;
    let reading = tokio::spawn({
        let session = session.clone();
        async move { session.open_turn(1).await }
    });
    let (_, reply) = calls.list_items().await;
    let no_turn = RpcError::Refused(wire::Error::new(wire::ErrorCode::NotFound, "no turn 1"));
    reply.send(Err(no_turn)).ok();
    assert!(matches!(
        reading.await.unwrap(),
        Err(PageError::Rpc(RpcError::Refused(_)))
    ));
    let unread = |session: &Session| session.state().transcript().turn(1).unwrap().unread;
    assert_eq!(unread(&session), Some(ui_state::Unread::Failed));
    assert_eq!(session.open_turn(1).await, Ok(()));
    calls.none().await;
    session.close_turn(1);
    assert_eq!(unread(&session), None);

    // A read the owner calls done that still leaves the turn short ends
    // the same way: nothing more would come of reading it.
    let reading = tokio::spawn({
        let session = session.clone();
        async move { session.open_turn(1).await }
    });
    let (_, reply) = calls.list_items().await;
    reply
        .send(Ok(ListItemsResponse {
            items: vec![said(2, 1)],
            done: true,
        }))
        .ok();
    assert_eq!(reading.await.unwrap(), Ok(()));
    assert_eq!(unread(&session), Some(ui_state::Unread::Failed));
}
