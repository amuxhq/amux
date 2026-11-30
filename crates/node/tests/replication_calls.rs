//! What a daemon asks a paired daemon for itself goes on the peer service
//! and nowhere else: following the host's agents and an agent's session, a
//! page below a copy's block, a child's report to its parent there, and a
//! file a message from one of that host's agents carries. Each call a
//! daemon makes of a peer is in its debug log, by method; a desk and a
//! laptop doing all five ask for nothing else.

use std::sync::Arc;

use node::{Daemon, Edge, LoopbackLink, Owner, ProfileRuntime};
use support::synthetic::*;
use support::*;
use tonic::codegen::http;
use tonic::metadata::MetadataMap;

use crate::support;

const SEGMENTS: u64 = 1 << 20;

/// The rows a replica's block opens with: fewer than the desk's agent
/// holds, so the laptop asks the desk for a page below it.
const TAIL: u32 = 2;

/// The words the desk's agent wrote, oldest first.
const SAID: [&str; 5] = ["one", "two", "three", "four", "five"];

/// What each daemon's debug log says it asked a paired host for, by
/// method path, in order.
fn calls_made() -> Vec<String> {
    let log = String::from_utf8_lossy(&captured_log().lock().unwrap()).into_owned();
    log.lines()
        .filter(|line| line.contains("a call to a paired host"))
        .filter_map(|line| line.split("method=").nth(1))
        .filter_map(|method| method.split_whitespace().next())
        .map(str::to_owned)
        .collect()
}

/// `message` as the desk's node carries it for `caller`, with the caller
/// header it writes beside it.
fn carried<T>(message: T, caller: &wire::Caller) -> tonic::Request<T> {
    let mut request = tonic::Request::new(message);
    let mut headers = http::HeaderMap::new();
    headers.insert(wire::CALLER_HEADER, caller.to_header().parse().unwrap());
    *request.metadata_mut() = MetadataMap::from_headers(headers);
    request
}

/// A desk whose agent has said more than a replica's tail, with a lead the
/// laptop's finished child reports to, and a laptop running that child and
/// an agent the desk's agent writes to; paired and linked.
struct Pair {
    desk: Install,
    laptop: Install,
    desk_daemon: Daemon,
    laptop_daemon: Daemon,
    desk_runtime: Arc<ProfileRuntime>,
    laptop_runtime: Arc<ProfileRuntime>,
    desk_edge: Arc<Edge>,
    laptop_edge: Arc<Edge>,
    coder: SyntheticAgent,
    lead: SyntheticAgent,
    child: SyntheticAgent,
    notes: SyntheticAgent,
    _link: LoopbackLink,
}

impl Pair {
    async fn new() -> Self {
        // The log is captured from its first line on.
        captured_log();
        let launch = || {
            let mut launch = quiet_launch();
            launch.core.tail_rows = TAIL;
            launch
        };
        let desk = Install::new();
        let mut coder = SyntheticAgent::new(&desk, "coder", SEGMENTS);
        coder.register(&desk);
        coder.append(&snapshot(wire::Phase::Idle, &[], 1_000));
        for (n, said) in SAID.iter().enumerate() {
            coder.append(&item(&format!("i{n}"), said));
        }
        coder.go_live();
        let mut lead = SyntheticAgent::new(&desk, "lead", SEGMENTS);
        lead.register(&desk);
        lead.go_live();

        let laptop = Install::new();
        let mut child = SyntheticAgent::new(&laptop, "child", SEGMENTS);
        child.parent = Some(lead.key(&desk));
        child.register(&laptop);
        child.append(&snapshot(wire::Phase::Working, &[], 2_000));
        child.go_live();
        let mut notes = SyntheticAgent::new(&laptop, "notes", SEGMENTS);
        notes.register(&laptop);
        notes.go_live();

        let desk_daemon = desk.start("boot-1", launch()).await;
        let desk_runtime = runtime(&desk_daemon, &desk);
        let laptop_daemon = laptop.start("boot-1", launch()).await;
        let laptop_runtime = runtime(&laptop_daemon, &laptop);
        let (desk_edge, laptop_edge) =
            (desk_runtime.edge().unwrap(), laptop_runtime.edge().unwrap());
        desk_edge.trust(&laptop_edge).await.unwrap();
        laptop_edge.trust(&desk_edge).await.unwrap();
        let link = laptop_edge.link_in_process(&desk_edge).unwrap();
        assert!(wait_for_route(&laptop_edge, desk_runtime.host(), PATIENCE).await);
        assert!(wait_for_route(&desk_edge, laptop_runtime.host(), PATIENCE).await);
        Self {
            desk,
            laptop,
            desk_daemon,
            laptop_daemon,
            desk_runtime,
            laptop_runtime,
            desk_edge,
            laptop_edge,
            coder,
            lead,
            child,
            notes,
            _link: link,
        }
    }

    async fn stop(mut self) {
        for agent in [
            &mut self.coder,
            &mut self.lead,
            &mut self.child,
            &mut self.notes,
        ] {
            agent.die().await;
        }
        let Self {
            desk,
            laptop,
            desk_daemon,
            laptop_daemon,
            desk_runtime,
            laptop_runtime,
            desk_edge,
            laptop_edge,
            _link,
            ..
        } = self;
        drop((desk_runtime, laptop_runtime, desk_edge, laptop_edge, _link));
        desk_daemon.shutdown().await.unwrap();
        laptop_daemon.shutdown().await.unwrap();
        drop((desk, laptop));
    }
}

/// A laptop follows a desk, reads a page of an agent's history older than
/// its copy holds, delivers a child's report to its parent there, and
/// fetches the file the desk's agent sent one of its own: every call either
/// daemon makes of the other is on the peer service, and each of its five
/// methods is used.
#[tokio::test(flavor = "multi_thread")]
async fn a_daemon_asks_a_paired_one_only_on_the_peer_service() {
    let mut pair = Pair::new().await;
    let coder = pair.coder.id.as_bytes().to_vec();

    // The laptop learns the desk's agents and copies the coder's tail.
    until("the laptop to copy the desk's coder", || async {
        match pair.laptop_runtime.owner(&coder).await {
            Ok(Owner::Peer(_)) => {}
            other => return Err(format!("{other:?}")),
        }
        let key = pair.coder.key(&pair.desk);
        let held = pair
            .laptop_runtime
            .read_store(move |store| store.agent(&key).unwrap())
            .await
            .unwrap()
            .and_then(|row| row.complete_from_order);
        held.map(|_| ()).ok_or_else(|| "no block yet".to_owned())
    })
    .await
    .unwrap();

    // A page of all of it is the copy's block extended from the desk.
    let page = until("the laptop to read the coder's whole history", || async {
        let page = pair
            .laptop_runtime
            .list_items(&wire::ListItemsRequest {
                agent_id: coder.clone(),
                before_order: None,
                page_size: 20,
                ..wire::ListItemsRequest::default()
            })
            .await
            .map_err(|error| error.to_string())?;
        (page.items.len() == SAID.len())
            .then_some(page)
            .ok_or_else(|| "a short page".to_owned())
    })
    .await
    .unwrap();
    assert!(page.exhausted, "nothing older exists");

    // The laptop's child, its parent the desk's lead, ends its turn once
    // the laptop holds the lead's row, and its report reaches the lead.
    let lead = pair.lead.key(&pair.desk);
    until("the laptop to copy the desk's lead", || async {
        let lead = lead.clone();
        let held = pair
            .laptop_runtime
            .read_store(move |store| store.agent(&lead).unwrap())
            .await
            .unwrap();
        held.map(|_| ()).ok_or_else(|| "not yet".to_owned())
    })
    .await
    .unwrap();
    pair.child.append(&item("last", "the tests pass"));
    pair.child.append(&turn_end(1, "last"));
    pair.child.nudge().await;
    until("the lead to hear its child", || async {
        pair.laptop_runtime.drain_deliveries().await;
        let heard = pair.lead.inputs().into_iter().any(|handed| {
            matches!(handed, Handed::Message(envelope)
                if matches!(envelope.body, Some(wire::envelope::Body::Report(_))))
        });
        heard
            .then_some(())
            .ok_or_else(|| "no report yet".to_owned())
    })
    .await
    .unwrap();
    let left = pair
        .laptop_runtime
        .read_store(|store| store.deliveries().unwrap().len())
        .await
        .unwrap();
    assert_eq!(left, 0, "the delivered row is gone");

    // The desk's agent writes the laptop's notes a message with a file;
    // the laptop fetches the file from the desk.
    let file = pair
        .desk_runtime
        .put_blob(wire::PutBlobRequest {
            agent_id: coder.clone(),
            name: "plan.txt".to_owned(),
            mime: "text/plain".to_owned(),
            bytes: b"the plan".to_vec(),
        })
        .await
        .unwrap();
    let channel = pair
        .desk_edge
        .channel(pair.laptop_runtime.host())
        .await
        .unwrap();
    let sender = wire::Caller::agent(coder.clone(), "coder", 1, "claude", Some("auto".into()));
    wire::agent_service_client(channel)
        .send_message(carried(
            wire::SendMessageRequest {
                id: uuid::Uuid::new_v4().as_bytes().to_vec(),
                agent_id: pair.notes.id.as_bytes().to_vec(),
                context: None,
                message: Some(wire::MessageBody {
                    text: "read this".to_owned(),
                    attachments: vec![wire::Attachment {
                        of: Some(wire::attachment::Of::File(file.clone())),
                        ..Default::default()
                    }],
                }),
            },
            &sender,
        ))
        .await
        .expect("the laptop takes the message once it holds the file");
    let fetched = pair
        .laptop_runtime
        .get_blob(wire::GetBlobRequest {
            agent_id: pair.notes.id.as_bytes().to_vec(),
            hash: file.hash.clone(),
        })
        .await
        .unwrap();
    assert_eq!(fetched.bytes, b"the plan");

    let calls = calls_made();
    let others: Vec<&String> = calls
        .iter()
        .filter(|method| !method.starts_with("/amux.v1.PeerService/"))
        .collect();
    assert!(
        others.is_empty(),
        "a daemon asked a peer outside the peer service: {others:?}"
    );
    for method in [
        "FollowAgents",
        "FollowSession",
        "FetchItems",
        "DeliverReport",
        "FetchBlob",
    ] {
        let path = format!("/amux.v1.PeerService/{method}");
        assert!(calls.contains(&path), "no {method} in {calls:?}");
    }
    pair.stop().await;
}

// --- turns on a copy ---------------------------------------------------------

/// The work items each heavy turn writes between its prompt and answer.
const WORK: usize = 12;

/// One finished turn's two steps: the prompt opening it, then `WORK`
/// items of `bytes` each and its answer, which end it.
fn finished_turn(id: u64, bytes: usize) -> [wire::Step; 2] {
    let stamped = |key: String, text: String| wire::Item {
        turn: id,
        ..item(&key, &text).items.remove(0)
    };
    let prompt = wire::Item {
        input_id: format!("p{id}").into_bytes(),
        ..stamped(format!("p{id}"), format!("do task {id}"))
    };
    let opened = wire::Turn {
        id,
        started_at_ms: 1_000 * id as i64,
        ..wire::Turn::default()
    };
    // Text the link's compression cannot fold away, as tool output is.
    let noise = |n: usize| {
        let mut state = (id as u64) << 32 | n as u64;
        (0..bytes)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                char::from(b'a' + (state % 26) as u8)
            })
            .collect::<String>()
    };
    let mut work: Vec<wire::Item> = (0..WORK)
        .map(|n| stamped(format!("w{id}.{n}"), noise(n + 1)))
        .collect();
    work.push(stamped(format!("a{id}"), format!("task {id} is done")));
    [
        wire::Step {
            items: vec![prompt],
            turns: vec![opened.clone()],
            ..wire::Step::default()
        },
        wire::Step {
            items: work,
            turns: vec![wire::Turn {
                ended_at_ms: Some(1_000 * id as i64 + 500),
                outcome: wire::TurnOutcome::Completed as i32,
                opened_by: vec![format!("p{id}")],
                answer: vec![format!("a{id}")],
                ..opened
            }],
            ..wire::Step::default()
        },
    ]
}

/// A desk whose coder has finished `turns` heavy turns, and a laptop
/// paired with it whose copies follow by entries when `outline`; linked
/// until the copy of the coder holds all of them.
struct Copied {
    desk: Install,
    laptop: Install,
    desk_daemon: Daemon,
    laptop_daemon: Daemon,
    desk_runtime: Arc<ProfileRuntime>,
    laptop_runtime: Arc<ProfileRuntime>,
    desk_edge: Arc<Edge>,
    laptop_edge: Arc<Edge>,
    coder: SyntheticAgent,
    link: Option<LoopbackLink>,
}

impl Copied {
    async fn new(turns: u64, outline: bool) -> Self {
        let launch = || {
            let mut launch = quiet_launch();
            launch.core.outline_sources = outline;
            launch
        };
        let desk = Install::new();
        let mut coder = SyntheticAgent::new(&desk, "coder", SEGMENTS);
        coder.register(&desk);
        coder.append(&snapshot(wire::Phase::Idle, &[], 1_000));
        for id in 1..=turns {
            for step in finished_turn(id, 2_048) {
                coder.append(&step);
            }
        }
        coder.go_live();
        let laptop = Install::new();
        let desk_daemon = desk.start("boot-1", launch()).await;
        let desk_runtime = runtime(&desk_daemon, &desk);
        let laptop_daemon = laptop.start("boot-1", launch()).await;
        let laptop_runtime = runtime(&laptop_daemon, &laptop);
        let (desk_edge, laptop_edge) =
            (desk_runtime.edge().unwrap(), laptop_runtime.edge().unwrap());
        desk_edge.trust(&laptop_edge).await.unwrap();
        laptop_edge.trust(&desk_edge).await.unwrap();
        let mut copied = Self {
            desk,
            laptop,
            desk_daemon,
            laptop_daemon,
            desk_runtime,
            laptop_runtime,
            desk_edge,
            laptop_edge,
            coder,
            link: None,
        };
        copied.relink().await;
        copied.until_copied(turns).await;
        copied
    }

    async fn relink(&mut self) {
        self.link = Some(self.laptop_edge.link_in_process(&self.desk_edge).unwrap());
        assert!(wait_for_route(&self.laptop_edge, self.desk_runtime.host(), PATIENCE).await);
    }

    /// Severs the link and waits until the laptop no longer reaches the
    /// desk.
    async fn sever(&mut self) {
        if let Some(link) = self.link.take() {
            link.sever();
        }
        let desk = self.desk_runtime.host();
        until("the laptop to lose the desk", || async {
            match self.laptop_edge.via(desk).await {
                node::harness::LiveRoute::Offline => Ok(()),
                route => Err(format!("{route:?}")),
            }
        })
        .await
        .unwrap();
    }

    /// Waits until the laptop's copy of the coder holds turn `last` ended
    /// and is caught up past it.
    async fn until_copied(&self, last: u64) {
        let key = self.coder.key(&self.desk);
        until("the laptop to copy the coder's turns", || async {
            let key = key.clone();
            let held = self
                .laptop_runtime
                .read_store(move |store| store.turn(&key, last).unwrap())
                .await
                .unwrap();
            match held {
                Some(turn) if turn.ended_at_ms.is_some() => Ok(()),
                other => Err(format!("{other:?}")),
            }
        })
        .await
        .unwrap();
    }

    fn coder_id(&self) -> Vec<u8> {
        self.coder.id.as_bytes().to_vec()
    }

    /// What the laptop's copy holds of each turn it has a record of:
    /// whether whole, and how many of its items.
    async fn held(&self) -> Vec<(u64, bool, usize)> {
        let key = self.coder.key(&self.desk);
        self.laptop_runtime
            .read_store(move |store| {
                (1..)
                    .map_while(|id| {
                        let whole = store.turn_whole(&key, id).unwrap()?;
                        let items = store
                            .turn_items(&key, id, 0, 500, usize::MAX)
                            .unwrap()
                            .map_or(0, |page| page.items.len());
                        Some((id, whole, items))
                    })
                    .collect()
            })
            .await
            .unwrap()
    }

    async fn open_turn(&self, turn: u64) -> Result<wire::ListItemsResponse, node::ServeError> {
        self.laptop_runtime
            .list_items(&wire::ListItemsRequest {
                agent_id: self.coder_id(),
                turn,
                page_size: 100,
                ..wire::ListItemsRequest::default()
            })
            .await
    }

    async fn stop(mut self) {
        self.coder.die().await;
        let Self {
            desk,
            laptop,
            desk_daemon,
            laptop_daemon,
            desk_runtime,
            laptop_runtime,
            desk_edge,
            laptop_edge,
            link,
            ..
        } = self;
        drop((desk_runtime, laptop_runtime, desk_edge, laptop_edge, link));
        desk_daemon.shutdown().await.unwrap();
        laptop_daemon.shutdown().await.unwrap();
        drop((desk, laptop));
    }
}

fn keys(page: &wire::ListItemsResponse) -> Vec<&str> {
    page.items.iter().map(|item| item.key.as_str()).collect()
}

/// A copy that follows by entries holds a finished turn as its outline;
/// opening it fetches its items from the desk once, and from then on the
/// copy opens it with the desk gone.
#[tokio::test(flavor = "multi_thread")]
async fn a_copy_opens_a_whole_turn_with_the_owner_down() {
    let mut copied = Copied::new(2, true).await;
    assert_eq!(
        copied.held().await,
        [(1, false, 2), (2, false, 2)],
        "each finished turn is held as its prompt and answer"
    );
    let fetched = copied.open_turn(1).await.unwrap();
    assert!(fetched.done);
    assert_eq!(keys(&fetched).len(), WORK + 2);
    assert_eq!(keys(&fetched).first(), Some(&"p1"));
    assert_eq!(keys(&fetched).last(), Some(&"a1"));
    assert_eq!(copied.held().await, [(1, true, WORK + 2), (2, false, 2)]);

    copied.sever().await;
    let opened = copied.open_turn(1).await.unwrap();
    assert_eq!(opened, fetched, "the copy opens the whole turn itself");
    copied.stop().await;
}

/// With the desk out of reach a copy cannot open a turn it holds only as
/// its outline, and says the desk is unreachable rather than answering
/// with the outline.
#[tokio::test(flavor = "multi_thread")]
async fn a_copy_says_the_owner_is_unreachable_for_an_outline_turn() {
    let mut copied = Copied::new(2, true).await;
    copied.sever().await;
    let refused = copied.open_turn(2).await.unwrap_err();
    assert_eq!(
        refused.to_wire().reason(),
        Some(wire::ErrorReason::HostUnreachable),
        "{refused}"
    );
    let unknown = copied.open_turn(9).await.unwrap_err();
    assert_eq!(
        unknown.to_wire().reason(),
        Some(wire::ErrorReason::HostUnreachable),
        "a turn the copy has never seen is the desk's to answer: {unknown}"
    );
    copied.stop().await;
}

/// A copy away while its agent finishes three heavy turns catches up by
/// entries: three turns, each as its prompt and answer, none of its work;
/// following by items it would carry all of it. The bytes each way crosses
/// the link are printed for the record.
#[tokio::test(flavor = "multi_thread")]
async fn a_reconnect_after_three_turns_sends_three_entries() {
    let mut carried = Vec::new();
    for outline in [true, false] {
        let mut copied = Copied::new(1, outline).await;
        copied.sever().await;
        for id in 2..=4 {
            for step in finished_turn(id, 2_048) {
                copied.coder.append(&step);
            }
        }
        copied.coder.nudge().await;
        copied.relink().await;
        copied.until_copied(4).await;
        let bytes = copied.link.as_ref().map_or(0, LoopbackLink::carried);
        let held = copied.held().await;
        if outline {
            assert_eq!(
                held,
                [(1, false, 2), (2, false, 2), (3, false, 2), (4, false, 2)],
                "the catch-up carried three entries, not their work"
            );
        } else {
            let items: Vec<usize> = held.iter().map(|(_, _, items)| *items).collect();
            assert_eq!(items, [WORK + 2; 4], "following by items carries the work");
        }
        eprintln!(
            "reconnect after three turns of {WORK} x 2 KiB, {}: {bytes} bytes on the link",
            if outline { "by entries" } else { "by items" }
        );
        carried.push(bytes);
        copied.stop().await;
    }
    assert!(
        carried[0] * 3 < carried[1],
        "entries cost a fraction of the items: {carried:?}"
    );
}

/// The bytes of a stream's opening on `runtime`, through its CaughtUp.
async fn opening_bytes(runtime: &ProfileRuntime, agent: &[u8], outline: bool) -> usize {
    let tail = if outline { 48 } else { 200 };
    let mut subscription = runtime
        .subscribe_session(agent, tail, outline)
        .await
        .unwrap();
    let mut seen = Vec::new();
    read_until(&mut subscription, &mut seen, "the opening", |seen| {
        caught_ups(seen) > 0
    })
    .await;
    seen.iter().map(prost::Message::encoded_len).sum()
}

/// The bytes it takes to open a short and a long chat of heavy turns, on
/// its own host and on a copy, by items and by entries: what a client's
/// stream carries, and what the link carries to bring the copy up to date.
/// Printed as one JSON line each, for the record.
#[tokio::test(flavor = "multi_thread")]
async fn bytes_to_open_a_chat_here_and_on_a_copy_by_items_and_by_entries() {
    let mut measured = Vec::new();
    for (chat, turns) in [("short", 5), ("long", 40)] {
        for outline in [false, true] {
            let copied = Copied::new(turns, outline).await;
            let copy_sync = copied.link.as_ref().map_or(0, LoopbackLink::carried);
            let id = copied.coder_id();
            let own = opening_bytes(&copied.desk_runtime, &id, outline).await;
            let link_before = copied.link.as_ref().map_or(0, LoopbackLink::carried);
            let copy = opening_bytes(&copied.laptop_runtime, &id, outline).await;
            let copy_link = copied.link.as_ref().map_or(0, LoopbackLink::carried) - link_before;
            let line = serde_json::json!({
                "chat": chat,
                "turns": turns,
                "items_per_turn": WORK + 2,
                "mode": if outline { "entries" } else { "items" },
                "open_here_bytes": own,
                "copy_up_to_date_link_bytes": copy_sync,
                "open_on_copy_bytes": copy,
                "open_on_copy_link_bytes": copy_link,
            });
            println!("{line}");
            measured.push((chat, outline, own, copy_sync));
            copied.stop().await;
        }
    }
    for chat in ["short", "long"] {
        let of = |outline| {
            measured
                .iter()
                .find(|(name, mode, ..)| *name == chat && *mode == outline)
                .map(|(_, _, own, sync)| (*own, *sync))
                .unwrap()
        };
        let ((items_open, items_sync), (entries_open, entries_sync)) = (of(false), of(true));
        assert!(entries_open < items_open, "{chat}: {measured:?}");
        assert!(entries_sync < items_sync, "{chat}: {measured:?}");
    }
}
