//! Peer sources and the replica block, across real daemons on loopback
//! links with real agents on the fakes.
//!
//! A replica's rows for another host's agent are empty or one contiguous
//! block ending at the origin's newest row. These cases hold that where a
//! story needs the real net: a stream that dies right after its Snapshot
//! while a page lands a newer revision of an old row, a link back before
//! the follower looks, an exit whose records arrive after its Exited row,
//! trimming after a Reset, the source policy across an exit and a resume,
//! a rewound origin and an ask held open across its daemon's restart; and
//! they hold the markers in sequence with the rows they cover. The stories
//! that hold on either net are in `replication_stories`.

use std::sync::Arc;
use std::time::Duration;

use net_harness::observe::{self, Mark, marks};
use net_harness::{AgentDecl, JournalCut, Net, NetOptions, PATIENCE, Topology, until};
use node::Launch;
use prost::Message as _;
use provider_fakes::script::{Ask, Question, Step, Tool, ToolClass};
use store::{Entry, Marker, PageEnd};
use wire::{Item, ListEntriesRequest, SessionEvent, session_event};

fn text(text: &str) -> Step {
    Step::Text {
        chunks: vec![text.to_owned()],
    }
}

/// `turns` turns of `per_turn` messages each, "t<turn>-<n>".
fn turns(turns: usize, per_turn: usize) -> Vec<Step> {
    let mut steps = Vec::new();
    for turn in 0..turns {
        for n in 0..per_turn {
            steps.push(text(&format!("t{turn}-{n}")));
        }
        steps.push(Step::TurnEnd);
    }
    steps
}

/// `turns` turns that each do some work before they answer: a message, a
/// call, then the answer "t<turn>-answer". A turn's outline is its prompt
/// and answer, so it holds less than the whole turn.
fn worked_turns(turns: usize) -> Vec<Step> {
    let mut steps = Vec::new();
    for turn in 0..turns {
        steps.push(text(&format!("t{turn}-looking")));
        steps.push(Step::Tool(Tool {
            name: None,
            class: ToolClass::Exploration,
            input: None,
            outcome: Default::default(),
            wait_for: None,
        }));
        steps.push(text(&format!("t{turn}-answer")));
        steps.push(Step::TurnEnd);
    }
    steps
}

/// A net whose hosts keep a tail of `k` entries, with `more` for any other
/// parameter by host.
fn options(k: u32, more: impl Fn(&str, &mut Launch) + Send + Sync + 'static) -> NetOptions {
    NetOptions {
        launch: Some(Arc::new(move |host: &str, launch: &mut Launch| {
            launch.core.tail_entries = k;
            more(host, launch);
        })),
        ..NetOptions::default()
    }
}

fn desk_and_laptop() -> Topology {
    Topology::new()
        .host("desk")
        .host("laptop")
        .link("desk", "laptop")
}

/// Every row the origin holds for `agent`, oldest first.
async fn origin_rows(net: &Net, agent: &str) -> Vec<Item> {
    let agent = net.agent(agent).unwrap().clone();
    let runtime = net.runtime(&agent.host).unwrap();
    let key = agent.key();
    let mut rows = runtime
        .read_store(move |store| store.last_n(&key, u32::MAX).unwrap())
        .await
        .unwrap();
    rows.sort_by_key(|item| item.order);
    rows
}

/// How many outline entries the origin holds for `agent`.
async fn all_entries(net: &Net, agent: &str) -> usize {
    let agent = net.agent(agent).unwrap().clone();
    let key = agent.key();
    net.runtime(&agent.host)
        .unwrap()
        .read_store(move |store| {
            store
                .entries(&key, None, u32::MAX, usize::MAX)
                .unwrap()
                .entries
                .len()
        })
        .await
        .unwrap()
}

/// The replica's source cursor and marker at `host`.
async fn replica_state(net: &Net, host: &str, agent: &str) -> Option<(u64, Option<Marker>)> {
    let key = net.agent(agent).unwrap().key();
    let runtime = net.runtime(host).unwrap();
    runtime
        .read_store(move |store| {
            let row = store.agent(&key).unwrap()?;
            Some((row.source_cursor, store.markers().get(&key).copied()))
        })
        .await
        .unwrap()
}

/// Waits until the origin's journal for `agent` holds a message saying
/// `wanted`.
async fn wait_origin_says(net: &Net, agent: &str, wanted: &str) {
    until(&format!("{agent} to say {wanted}"), || async {
        let rows = origin_rows(net, agent).await;
        if rows.iter().any(|item| item.text.contains(wanted)) {
            Ok(())
        } else {
            Err(format!(
                "origin rows: {:?}",
                rows.iter()
                    .map(|item| item.text.as_str())
                    .collect::<Vec<_>>()
            ))
        }
    })
    .await
    .unwrap();
}

/// The marks after the last `Detached`, and none until the chat has heard
/// one: the replica being current again says nothing of whether this chat
/// has yet heard the break, and the marks of its first catch-up, before
/// the break, are not the catch-up after it.
fn since_last_detached(events: &[SessionEvent]) -> Vec<Mark> {
    let all = marks(events);
    match all.iter().rposition(|mark| *mark == Mark::Detached) {
        Some(at) => all[at + 1..].to_vec(),
        None => Vec::new(),
    }
}

/// A chat that has not heard the break yet has no catch-up after it, so a
/// wait for one is not satisfied by its first catch-up.
#[test]
fn the_catch_up_after_a_break_waits_for_the_break() {
    let event = |of| SessionEvent { of: Some(of) };
    let caught_up = || event(session_event::Of::CaughtUp(wire::CaughtUp { revision: 1 }));
    let detached = || event(session_event::Of::Detached(wire::Detached::default()));
    assert_eq!(since_last_detached(&[caught_up()]), []);
    assert_eq!(since_last_detached(&[caught_up(), detached()]), []);
    assert_eq!(
        since_last_detached(&[caught_up(), detached(), caught_up()]),
        [Mark::CaughtUp(1)]
    );
}

async fn fetch(
    net: &Net,
    host: &str,
    agent: &str,
    before_order: Option<u64>,
    limit: u32,
) -> Result<wire::ListEntriesResponse, node::ServeError> {
    let id = net.agent(agent).unwrap().id;
    net.runtime(host)
        .unwrap()
        .list_entries(&ListEntriesRequest {
            agent_id: id.as_bytes().to_vec(),
            before_order,
            page_size: limit,
        })
        .await
}

/// The items a page of entries carries: a loose item, and the items each
/// turn shows.
fn entry_items(entries: &[wire::Entry]) -> Vec<Item> {
    entries
        .iter()
        .flat_map(|entry| match &entry.of {
            Some(wire::entry::Of::Item(item)) => vec![item.clone()],
            Some(wire::entry::Of::Turn(turn)) => turn.shown.clone(),
            None => Vec::new(),
        })
        .collect()
}

async fn sever(net: &mut Net) {
    net.sever_link("desk", "laptop").unwrap();
    net.wait_link("desk", "laptop", false).await.unwrap();
}

async fn restore(net: &mut Net) {
    net.restore_link("desk", "laptop").await.unwrap();
    net.wait_link("desk", "laptop", true).await.unwrap();
}

/// What crosses from one host to another is compressed: a transcript of
/// build output reaches the replica in fewer bytes on the link, counted
/// with everything the link carried beside it, than the origin's rows hold.
#[tokio::test(flavor = "multi_thread")]
async fn a_replica_is_carried_compressed() {
    // Enough rows that the link's handshake, some 20 KB of post-quantum keys
    // and signatures, is a small part of what it carries.
    let output = (0..160)
        .map(|at| {
            let lines: String = (0..20)
                .map(|line| {
                    format!(
                        "   Compiling crate-{at}-{line} v0.{line}.{at} (/src/crates/c{at}{line})\n"
                    )
                })
                .collect();
            text(&format!(
                "{lines}Finished in {}.{:02}s",
                at % 7,
                at * 13 % 100
            ))
        })
        .chain([Step::TurnEnd])
        .collect();
    let topology =
        desk_and_laptop().agent(AgentDecl::new("worker", "desk").steps(output).prompt("go"));
    let net = Net::start_with(topology, options(200, |_, _| {}))
        .await
        .unwrap();
    wait_origin_says(&net, "worker", "Finished in 5.67s").await;
    net.current("laptop", "worker").await.unwrap();

    let rows: usize = origin_rows(&net, "worker")
        .await
        .iter()
        .map(|item| item.encoded_len())
        .sum();
    let carried = net
        .link_carried("desk", "laptop")
        .expect("desk and laptop are linked");
    println!("the origin holds {rows} bytes of rows; the link carried {carried}");
    assert!(
        carried * 2 < rows as u64,
        "the link carried {carried} bytes for {rows} bytes of rows"
    );
}

/// After a Reset the old block's rows lie below the new one; the replica
/// retention sweep takes them first and then trims the block to K entries,
/// and paging down from the top never skips an order. The sweep runs on the
/// retention interval of the policy clock.
#[tokio::test(flavor = "multi_thread")]
async fn trimming_after_a_reset_keeps_the_block_whole_and_runs_on_the_retention_interval() {
    const K: u32 = 4;
    // The six turns taken while the laptop is away each answer at length:
    // together they weigh more than a copy is sent as changes, and K of
    // them less than a tail may.
    let long = "x".repeat(store::PAGE_BYTES / 5);
    let mut steps = turns(2, 2);
    for turn in 2..8 {
        steps.push(text(&format!("t{turn}-0")));
        steps.push(text(&format!("t{turn}-1 {long}")));
        steps.push(Step::TurnEnd);
    }
    let topology =
        desk_and_laptop().agent(AgentDecl::new("worker", "desk").steps(steps).prompt("go"));
    let mut net = Net::start_with(
        topology,
        options(K, |host, launch| {
            if host == "laptop" {
                launch.replica_budget_bytes = 1;
            }
        }),
    )
    .await
    .unwrap();
    let key = net.agent("worker").unwrap().key();
    wait_origin_says(&net, "worker", "t0-1").await;
    net.current("laptop", "worker").await.unwrap();
    net.send("worker", "two").await.unwrap();
    wait_origin_says(&net, "worker", "t1-1").await;
    net.current("laptop", "worker").await.unwrap();
    // The whole history, paged down from the origin into the block.
    let all = fetch(&net, "laptop", "worker", None, 100).await.unwrap();
    assert!(all.exhausted);
    let oldest = entry_items(&all.entries)
        .into_iter()
        .min_by_key(|item| item.order)
        .unwrap()
        .key;

    // More while away than a copy is sent as changes: the reconnect is a
    // Reset, and the old rows stay below the fresh tail.
    sever(&mut net).await;
    for turn in 2..8 {
        net.send("worker", &format!("turn {turn}")).await.unwrap();
        wait_origin_says(&net, "worker", &format!("t{turn}-1")).await;
    }
    // Turn 8 (ids count from 1) is the last. Caught up means the desk's
    // store was replayed, not that its journal was read to the turn's end:
    // ended at the desk before the reconnect, it reaches the laptop ended,
    // and every entry the sweep keeps is a finished one the listing shows.
    wait_desk_ended(&net, 8).await;
    restore(&mut net).await;
    net.current("laptop", "worker").await.unwrap();
    let (floor, stored) = {
        let runtime = net.runtime("laptop").unwrap();
        let (key, item) = (key.clone(), oldest.clone());
        runtime
            .read_store(move |store| {
                let row = store.agent(&key).unwrap().unwrap();
                (
                    row.complete_from_order.unwrap(),
                    store.get(&key, &item).unwrap(),
                )
            })
            .await
            .unwrap()
    };
    assert!(
        stored.is_some(),
        "the old rows are still stored below the block"
    );
    assert!(stored.unwrap().order < floor);

    let sweep = net
        .runtime("laptop")
        .unwrap()
        .sweep_retention()
        .await
        .unwrap()
        .replicas
        .unwrap();
    assert!(!sweep.steps.is_empty(), "{sweep:?}");
    {
        let runtime = net.runtime("laptop").unwrap();
        let (key, item) = (key.clone(), oldest.clone());
        // Each entry's orders, newest first: a turn's from its first to
        // its last.
        let (spans, end, stale) = runtime
            .read_store(move |store| {
                let mut spans = Vec::new();
                let mut before = None;
                let end = loop {
                    let page = store.entries(&key, before, 2, usize::MAX).unwrap();
                    spans.extend(page.entries.iter().map(|entry| match entry {
                        Entry::Item(item) => (item.order, item.order),
                        Entry::Turn(entry) => (entry.turn.first_order, entry.turn.last_order),
                    }));
                    before = page.entries.last().map(Entry::order);
                    if page.end != PageEnd::More {
                        break page.end;
                    }
                };
                (spans, end, store.get(&key, &item).unwrap())
            })
            .await
            .unwrap();
        assert_eq!(end, PageEnd::Boundary);
        assert_eq!(spans.len(), K as usize, "{spans:?}");
        assert!(
            spans.windows(2).all(|pair| pair[0].0 == pair[1].1 + 1),
            "paging down yields no gap: {spans:?}"
        );
        assert!(stale.is_none(), "the stale rows went first");
    }
    net.assert_block_invariant("laptop", "worker")
        .await
        .unwrap();
    // Below the trimmed block the origin still answers. It is asked while
    // the laptop holds the desk's agents current; the reconnect above can
    // still be settling (the laptop following the desk's inventory again),
    // and meanwhile a page answers with what is held and says there may be
    // more, for the next page down to ask again, as a client does.
    let older = until("the origin to answer below the block", || async {
        let page = fetch(&net, "laptop", "worker", None, 100)
            .await
            .map_err(|error| error.to_string())?;
        if page.exhausted {
            Ok(page)
        } else {
            Err(format!(
                "{} held entries, not exhausted",
                page.entries.len()
            ))
        }
    })
    .await
    .unwrap();
    assert_eq!(older.entries.len(), all_entries(&net, "worker").await);

    // The sweep is scheduled: one retention interval of policy time runs it.
    let runtime = net.runtime("laptop").unwrap();
    let mut retention = runtime.retention();
    let runs = retention.borrow().runs;
    net.advance(Duration::from_millis(
        (Launch::default().retention_interval_ms + 1) as u64,
    ))
    .unwrap();
    tokio::time::timeout(
        PATIENCE,
        retention.wait_for(|seen| seen.runs > runs && seen.replicas.is_some()),
    )
    .await
    .expect("the scheduled sweep runs")
    .unwrap();
    drop(retention);
    drop(runtime);
    net.assert_block_invariant("laptop", "worker")
        .await
        .unwrap();
    net.shutdown().await.unwrap();
}

/// A replica of a host that lost power holds rows the host no longer has,
/// under a cursor the host will mint again for other content. A source
/// resumes naming the generation its cursor was taken under, and the
/// rewound origin answers that with a fresh tail: every chat sees a Reset
/// before its next CaughtUp and never a row the origin lost, and the
/// replica's cursor ends up under the new generation.
#[tokio::test(flavor = "multi_thread")]
async fn a_rewound_origin_resets_every_source_that_resumes_under_its_old_generation() {
    const K: u32 = 6;
    let topology = desk_and_laptop().agent(
        AgentDecl::new("worker", "desk")
            .steps(turns(4, 1))
            .prompt("go"),
    );
    let mut net = Net::start_with(topology, options(K, |_, _| {}))
        .await
        .unwrap();
    let key = net.agent("worker").unwrap().key();
    wait_origin_says(&net, "worker", "t0-0").await;
    net.current("laptop", "worker").await.unwrap();
    until("the journal read to its end", || async {
        let end = net.journal_end("worker").unwrap();
        let key = key.clone();
        let cursor = net
            .runtime("desk")
            .unwrap()
            .read_store(move |store| store.cursor(&key).unwrap())
            .await
            .unwrap();
        (cursor == end)
            .then_some(())
            .ok_or_else(|| format!("cursor {cursor} of {end}"))
    })
    .await
    .unwrap();
    let durable = net.journal_end("worker").unwrap();
    net.checkpoint_host("desk").await.unwrap();
    net.send("worker", "lost").await.unwrap();
    wait_origin_says(&net, "worker", "t1-0").await;
    net.current("laptop", "worker").await.unwrap();
    let mut chat = net.observe("laptop", "worker", 10).await.unwrap();
    chat.observe_until(observe::caught_up, PATIENCE)
        .await
        .unwrap();
    let generation = net.generation("desk").unwrap();
    let before = {
        let key = key.clone();
        net.runtime("laptop")
            .unwrap()
            .read_store(move |store| store.agent(&key).unwrap().unwrap())
            .await
            .unwrap()
    };
    assert_eq!(before.source_generation, generation);

    // The laptop loses desk before desk comes back rewound.
    sever(&mut net).await;
    until("the laptop to detach desk's agents", || async {
        let state = replica_state(&net, "laptop", "worker").await;
        (state.is_some_and(|(_, marker)| marker == Some(Marker::Detached)))
            .then_some(())
            .ok_or_else(|| format!("replica (cursor, marker): {state:?}"))
    })
    .await
    .unwrap();
    net.rewind_host(
        "desk",
        &[JournalCut {
            agent: "worker".to_owned(),
            byte: durable,
        }],
    )
    .await
    .unwrap();
    assert_eq!(net.generation("desk").unwrap(), generation + 1);

    // A chat opened while desk is away is served as it stands, detached.
    let mut away = net.observe("laptop", "worker", 10).await.unwrap();
    away.observe_until(|events| marks(events).contains(&Mark::Detached), PATIENCE)
        .await
        .unwrap();
    restore(&mut net).await;
    for chat in [&mut away, &mut chat] {
        let events = chat
            .observe_until(
                |events| {
                    since_last_detached(events)
                        .iter()
                        .any(|m| matches!(m, Mark::CaughtUp(_)))
                },
                PATIENCE,
            )
            .await
            .unwrap();
        let since = since_last_detached(events);
        let reset = since.iter().position(|m| *m == Mark::Reset);
        let caught_up = since
            .iter()
            .position(|m| matches!(m, Mark::CaughtUp(_)))
            .unwrap();
        assert!(
            reset.is_some_and(|reset| reset < caught_up),
            "a Reset before the first CaughtUp after the break: {}",
            chat.transcript()
        );
        let from = events
            .iter()
            .rposition(|event| matches!(event.of, Some(session_event::Of::Detached(_))))
            .unwrap_or(0);
        let lost = |item: &Item| item.text.contains("t1-0");
        assert!(
            !events[from..].iter().any(|event| match &event.of {
                Some(session_event::Of::Item(item)) => lost(item),
                Some(session_event::Of::Turn(turn)) => turn.shown.iter().any(lost),
                _ => false,
            }),
            "the chat never sees a row the origin lost again: {}",
            chat.transcript()
        );
    }
    net.current("laptop", "worker").await.unwrap();
    let laptop = net.runtime("laptop").unwrap();
    // The host's generation comes with its inventory, on a stream of its
    // own that may catch up after the chat's.
    let desk_id = net.host("desk").unwrap().host_id;
    until("the laptop to record desk's new generation", || async {
        let recorded = laptop
            .read_store(move |store| store.host_generation(desk_id.as_bytes()).unwrap())
            .await
            .unwrap();
        (recorded == Some(generation + 1))
            .then_some(())
            .ok_or_else(|| format!("recorded {recorded:?}"))
    })
    .await
    .unwrap();
    let (held, row) = {
        let key = key.clone();
        laptop
            .read_store(move |store| {
                (
                    store.last_n(&key, u32::MAX).unwrap(),
                    store.agent(&key).unwrap().unwrap(),
                )
            })
            .await
            .unwrap()
    };
    assert!(
        !held.iter().any(|item| item.text.contains("t1-0")),
        "a row the origin lost never returns: {held:#?}"
    );
    assert_eq!(row.source_generation, generation + 1);

    drop(laptop);
    net.shutdown().await.unwrap();
}

/// An exited agent's replica has settled: its source closed for good once
/// the exit landed. When its host comes back rewound the settled source
/// looks again, and the origin resets it like any other, so the rows the
/// origin lost go here too.
#[tokio::test(flavor = "multi_thread")]
async fn a_rewound_origin_resets_a_settled_replica_too() {
    let topology = desk_and_laptop().agent(
        AgentDecl::new("brief", "desk")
            .steps(turns(2, 1))
            .prompt("go"),
    );
    let mut net = Net::start_with(topology, options(6, |_, _| {}))
        .await
        .unwrap();
    let brief = net.agent("brief").unwrap().clone();
    let key = brief.key();
    wait_origin_says(&net, "brief", "t0-0").await;
    net.current("laptop", "brief").await.unwrap();
    let durable = net.journal_end("brief").unwrap();
    net.checkpoint_host("desk").await.unwrap();
    net.send("brief", "lost").await.unwrap();
    wait_origin_says(&net, "brief", "t1-0").await;
    net.runtime("desk")
        .unwrap()
        .file(brief.id, daemon_core::Filing::Closed)
        .await
        .unwrap();
    let laptop = net.runtime("laptop").unwrap();
    until("the laptop to settle brief exited", || async {
        let key = key.clone();
        let row = laptop
            .read_store(move |store| store.agent(&key).unwrap())
            .await
            .unwrap();
        let exited = row.is_some_and(|row| row.lifecycle == wire::Lifecycle::Exited as i32);
        let open = laptop.open_sources();
        (exited && open.is_empty())
            .then_some(())
            .ok_or_else(|| format!("exited {exited}, open sources {open:?}"))
    })
    .await
    .unwrap();
    let generation = net.generation("desk").unwrap();

    sever(&mut net).await;
    net.rewind_host(
        "desk",
        &[JournalCut {
            agent: "brief".to_owned(),
            byte: durable,
        }],
    )
    .await
    .unwrap();
    restore(&mut net).await;
    net.current("laptop", "brief").await.unwrap();
    let (held, row) = laptop
        .read_store(move |store| {
            (
                store.last_n(&key, u32::MAX).unwrap(),
                store.agent(&key).unwrap().unwrap(),
            )
        })
        .await
        .unwrap();
    assert!(
        !held.iter().any(|item| item.text.contains("t1-0")),
        "a row the origin lost never returns: {held:#?}"
    );
    assert_eq!(row.source_generation, generation + 1);
    assert_eq!(row.lifecycle, wire::Lifecycle::Exited as i32);
    drop(laptop);
    net.shutdown().await.unwrap();
}

/// A person on the laptop works with the blobs of the desk's agent as with
/// its own: an attachment stored from the laptop is written into the
/// agent's directory on the desk, and the laptop reads each blob from the
/// desk once and keeps the bytes under the replica, so the next read needs
/// no link.
#[tokio::test(flavor = "multi_thread")]
async fn blobs_of_a_peers_agent_are_stored_at_its_origin_and_kept_by_the_reader() {
    let topology = desk_and_laptop().agent(
        AgentDecl::new("worker", "desk")
            .steps(turns(1, 1))
            .prompt("go"),
    );
    let mut net = Net::start_with(topology, options(8, |_, _| {}))
        .await
        .unwrap();
    wait_origin_says(&net, "worker", "t0-0").await;
    net.current("laptop", "worker").await.unwrap();
    let worker = net.agent("worker").unwrap().clone();
    let agent_id = worker.id.as_bytes().to_vec();
    let own = net.host("desk").unwrap().data_dir.clone();

    let laptop = net.person("laptop").await.unwrap();
    let store = |name: &'static str, bytes: &'static [u8]| {
        let worker = laptop.agent(&worker);
        async move {
            worker
                .put_blob(name, "text/plain", bytes.to_vec())
                .await
                .expect("the desk stores the laptop's attachment")
        }
    };
    let stored = store("notes.txt", b"from the laptop").await;
    let unread = store("later.txt", b"never read back").await;
    let hex = |hash: &[u8]| hash.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let on_desk = |hash: &[u8]| {
        walk(&own).into_iter().find(|path| {
            path.file_name()
                .is_some_and(|name| name == hex(hash).as_str())
        })
    };
    let written = on_desk(&stored.hash).expect("the attachment is in the desk's data");
    assert_eq!(std::fs::read(written).unwrap(), b"from the laptop");
    assert!(on_desk(&unread.hash).is_some());

    let read = |hash: Vec<u8>| {
        let sessions = laptop.sessions();
        let agent_id = agent_id.clone();
        async move { sessions.get_blob(&agent_id, &hash).await }
    };
    let bytes = read(stored.hash.clone())
        .await
        .expect("the laptop reads the attachment");
    assert_eq!(bytes, b"from the laptop");

    // Kept: with the desk away the laptop still has the blob it read, and
    // nothing it never read.
    sever(&mut net).await;
    assert_eq!(
        read(stored.hash.clone())
            .await
            .expect("kept under the replica"),
        b"from the laptop"
    );
    let never = read(unread.hash.clone()).await;
    assert!(never.is_err(), "{never:?}");
    net.shutdown().await.unwrap();
}

fn walk(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(walk(&path));
        } else {
            found.push(path);
        }
    }
    found
}

/// A dump taken where another host's agent is only a replica holds what
/// this host's core has of it, and asks the agent's host for nothing: that
/// host's side is in its own dump. Planted secrets stay out of
/// every file.
#[tokio::test(flavor = "multi_thread")]
async fn a_dump_of_a_replica_holds_only_this_hosts_side() {
    const TOKEN: &str = "ghp_PLANTEDgathertoken0001abcdef";
    const KEY: &str = "sk-ant-api03-PLANTEDgatherkey0002";
    let topology = desk_and_laptop().agent(
        AgentDecl::new("worker", "desk")
            .steps(vec![text(&format!("pushed with {TOKEN}")), Step::TurnEnd])
            .prompt(&format!("deploy using {KEY}")),
    );
    let net = Net::start_with(topology, NetOptions::default())
        .await
        .unwrap();
    wait_origin_says(&net, "worker", "pushed with").await;
    net.current("laptop", "worker").await.unwrap();
    let worker = net.agent("worker").unwrap().clone();
    let request = wire::DumpRequest {
        reason: "gathered".to_owned(),
        ..wire::DumpRequest::default()
    };

    let bundle = net.runtime("laptop").unwrap().dump(request).await.unwrap();
    let files: Vec<String> = walk(&bundle)
        .iter()
        .map(|path| {
            // Named with `/` on every OS, as the checks below spell them.
            path.strip_prefix(&bundle)
                .unwrap()
                .components()
                .map(|part| part.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/")
        })
        .collect();
    let has = |prefix: &str| files.iter().any(|file| file.starts_with(prefix));
    // The laptop's core holds the replica's row, structure alone; the
    // agent's own record and journal are the desk's.
    assert!(has("core/store.sqlite"), "{files:#?}");
    for elsewhere in [
        format!("agents/{}/", worker.id),
        format!("core/journals/{}/", worker.id),
    ] {
        assert!(!has(&elsewhere), "{elsewhere} is the desk's: {files:#?}");
    }
    for path in walk(&bundle) {
        let bytes = std::fs::read(&path).unwrap();
        for secret in [TOKEN, KEY] {
            let hex = interpret::to_hex(secret.as_bytes());
            assert!(
                !bytes.windows(secret.len()).any(|w| w == secret.as_bytes())
                    && !bytes.windows(hex.len()).any(|w| w == hex.as_bytes()),
                "{secret} is in {}",
                path.display()
            );
        }
    }
    net.shutdown().await.unwrap();
}

/// The open ask in `host`'s held snapshot of Claude `agent`: its
/// key and the snapshot's phase.
async fn held_ask(net: &Net, host: &str, agent: &str) -> (Option<String>, Option<wire::Phase>) {
    let key = net.agent(agent).unwrap().key();
    let runtime = net.runtime(host).unwrap();
    let snapshot = runtime
        .read_store(move |store| store.agent(&key).unwrap().and_then(|row| row.snapshot))
        .await
        .unwrap();
    let Some(snapshot) = snapshot else {
        return (None, None);
    };
    let body = wire::ClaudeSnapshot::decode(snapshot.body.as_slice()).unwrap();
    (
        body.asks.first().map(|ask| ask.key.clone()),
        Some(snapshot.phase()),
    )
}

/// A daemon restarted while its agent waits on an open ask, as an update
/// restarts it: the agent process keeps the ask through the gap, the new
/// daemon reads it back from the journal, a peer holding the replica sees
/// the same ask open once it has caught up again, and an answer sent after
/// the restart reaches the same incarnation, which finishes its turn.
#[tokio::test(flavor = "multi_thread")]
async fn an_ask_open_across_a_daemon_restart_is_the_same_ask_and_is_answered_after_it() {
    let topology = desk_and_laptop().agent(
        AgentDecl::new("worker", "desk")
            .prompt("Run the suite you think best.")
            .steps(vec![
                Step::Ask(Ask::Question {
                    questions: vec![Question {
                        question: "Which suite should I run?".into(),
                        header: "Suite".into(),
                        options: vec!["unit".into(), "full".into()],
                        multi_select: false,
                        other: false,
                        secret: false,
                    }],
                }),
                text("running unit"),
                Step::TurnEnd,
            ]),
    );
    let mut net = Net::start(topology).await.unwrap();
    let worker = net.agent("worker").unwrap().clone();
    until("the laptop to hold worker's open ask", || async {
        let held = held_ask(&net, "laptop", "worker").await;
        held.0
            .is_some()
            .then_some(())
            .ok_or_else(|| format!("held ask: {held:?}"))
    })
    .await
    .unwrap();
    net.current("laptop", "worker").await.unwrap();
    let before = held_ask(&net, "laptop", "worker").await;
    assert_eq!(before.1, Some(wire::Phase::NeedsYou));

    net.kill_daemon("desk").await.unwrap();
    net.wait_link("desk", "laptop", false).await.unwrap();
    net.restart_daemon("desk").await.unwrap();
    net.wait_link("desk", "laptop", true).await.unwrap();
    net.current("laptop", "worker").await.unwrap();
    assert_eq!(
        held_ask(&net, "desk", "worker").await,
        before,
        "the new daemon reads the same open ask back"
    );
    assert_eq!(
        held_ask(&net, "laptop", "worker").await,
        before,
        "the replica shows the same open ask after the restart"
    );

    let answer = interpret::claude_input(
        uuid::Uuid::new_v4().as_bytes().to_vec(),
        &interpret::FixtureInput::Answer {
            ask: before.0.clone().unwrap(),
            answer: serde_json::json!({ "selected": [0] }),
        },
    )
    .unwrap();
    let verdict = net
        .person("laptop")
        .await
        .unwrap()
        .agent(&worker)
        .send_input(answer)
        .await
        .unwrap();
    assert!(
        matches!(verdict.of, Some(wire::send_input_response::Of::Accepted(_))),
        "{verdict:?}"
    );
    wait_origin_says(&net, "worker", "running unit").await;
    net.current("laptop", "worker").await.unwrap();
    assert_eq!(held_ask(&net, "laptop", "worker").await.0, None);
    let row = net.runtime("desk").unwrap().agent(worker.id).await.unwrap();
    assert_eq!(
        row.incarnation, 1,
        "the same process answered, never restarted"
    );

    net.shutdown().await.unwrap();
}

/// Each turn of `agent` `host` holds a record of, by id: whether whole,
/// whether ended.
async fn held_turns(net: &Net, host: &str, agent: &str) -> Vec<(u64, bool, bool)> {
    let key = net.agent(agent).unwrap().key();
    net.runtime(host)
        .unwrap()
        .read_store(move |store| {
            let block = net_harness::invariant::block(store, &key).unwrap();
            net_harness::invariant::turns(store, &key, &block)
                .unwrap()
                .into_iter()
                .map(|(id, (turn, whole))| (id, whole, turn.ended_at_ms.is_some()))
                .collect()
        })
        .await
        .unwrap()
}

async fn open_turn(
    net: &Net,
    host: &str,
    agent: &str,
    turn: u64,
) -> Result<wire::ListItemsResponse, node::ServeError> {
    let id = net.agent(agent).unwrap().id;
    net.runtime(host)
        .unwrap()
        .list_items(&wire::ListItemsRequest {
            agent_id: id.as_bytes().to_vec(),
            turn,
            after_order: 0,
            page_size: 100,
        })
        .await
}

/// Waits for the desk to hold the worker's turn `turn` ended: its last
/// message is not yet its end, and a copy current before the end comes
/// would hold the turn running.
async fn wait_desk_ended(net: &Net, turn: u64) {
    until(&format!("the desk to end turn {turn}"), || async {
        let held = held_turns(net, "desk", "worker").await;
        match held.iter().any(|(id, _, ended)| *id == turn && *ended) {
            true => Ok(()),
            false => Err(format!("{held:?}")),
        }
    })
    .await
    .unwrap();
}

/// The link's bytes since `from`, printed beside what they paid for.
fn carried_since(net: &Net, what: &str, from: &mut u64) {
    let now = net.link_carried("desk", "laptop").unwrap_or(0);
    // A link restored is a new link, counting from zero.
    let spent = now.checked_sub(*from).unwrap_or(now);
    println!("{what}: {spent} bytes on the link");
    *from = now;
}

/// The copy story, on two hosts with
/// a real agent. Live, a copy hears every item and holds the turn whole;
/// away for two turns, it catches up by entries and holds them as their
/// outline, contiguous with the rest of the block. Opening one fetches it
/// from the desk once and keeps it, so with the desk away again that turn
/// still opens and the outline one says the desk is unreachable. Short of
/// room, the copy folds its oldest whole turn to its outline before it
/// drops any history, and the desk fills it again when it is opened. The
/// link's bytes for each step are printed.
// quarantine:
//   since: 2026-12-02
//   main: f1addae7f3
//   platforms: linux, macos
//   rate: 1/2 under --load (failed round 2 of 50)
//   repro: just flaky --load --ignored //crates/net-harness:integration spec_replication::a_copy_holds_the_outline_and_opens_turns_from_the_desk 50
//   symptom: the reconnected copy holds turn 2 outlined, or the desk's relay files a dump
#[ignore = "quarantine: the reconnected copy holds turn 2 outlined, or the desk's relay files a dump"]
#[tokio::test(flavor = "multi_thread")]
async fn a_copy_holds_the_outline_and_opens_turns_from_the_desk() {
    // No first prompt: the laptop must be following before turn 1 opens to
    // hear it live. A copy that starts following after a turn ended holds it
    // as its outline, as it should; started with the agent, a short turn can
    // end before the laptop's inventory names the agent.
    let topology = desk_and_laptop().agent(AgentDecl::new("worker", "desk").steps(worked_turns(3)));
    // The laptop's replica budget, read each time its daemon starts.
    let budget = Arc::new(std::sync::atomic::AtomicU64::new(u64::MAX));
    let laptop_budget = budget.clone();
    // K is two entries: the two turns finished away come back as a
    // catch-up, and of three turns the oldest is past the newest K a sweep
    // keeps whole.
    let mut net = Net::start_with(
        topology,
        options(2, move |host, launch| {
            if host == "laptop" {
                launch.replica_budget_bytes =
                    laptop_budget.load(std::sync::atomic::Ordering::Relaxed);
            }
        }),
    )
    .await
    .unwrap();
    let mut link = 0;
    net.current("laptop", "worker").await.unwrap();
    net.send("worker", "go").await.unwrap();
    wait_desk_ended(&net, 1).await;
    net.current("laptop", "worker").await.unwrap();
    carried_since(&net, "pairing, the inventory and turn 1 live", &mut link);
    let live = held_turns(&net, "laptop", "worker").await;
    assert_eq!(live, [(1, true, true)], "a turn heard live is whole");

    sever(&mut net).await;
    for (turn, said) in [(2, "two"), (3, "three")] {
        net.send("worker", said).await.unwrap();
        wait_desk_ended(&net, turn).await;
    }
    restore(&mut net).await;
    net.current("laptop", "worker").await.unwrap();
    link = 0;
    carried_since(&net, "the reconnect after two turns, by entries", &mut link);
    net.assert_block_invariant("laptop", "worker")
        .await
        .unwrap();
    assert_eq!(
        held_turns(&net, "laptop", "worker").await,
        [(1, true, true), (2, false, true), (3, false, true)],
        "the turns finished away came back as entries"
    );

    // Opening a turn on the laptop reads the desk's, and keeps it.
    let fetched = open_turn(&net, "laptop", "worker", 2).await.unwrap();
    carried_since(&net, "opening turn 2 on the laptop", &mut link);
    let origin = open_turn(&net, "desk", "worker", 2).await.unwrap();
    assert_eq!(fetched, origin, "the laptop opens the desk's turn");
    assert!(fetched.done);
    open_turn(&net, "laptop", "worker", 2).await.unwrap();
    carried_since(&net, "opening turn 2 on the laptop again", &mut link);
    net.assert_block_invariant("laptop", "worker")
        .await
        .unwrap();

    sever(&mut net).await;
    let again = open_turn(&net, "laptop", "worker", 2).await.unwrap();
    assert_eq!(again, origin, "a whole turn opens with the desk away");
    let refused = open_turn(&net, "laptop", "worker", 3).await.unwrap_err();
    println!("opening turn 3 with the desk away: {refused}");
    assert_eq!(
        refused.to_wire().reason(),
        Some(wire::ErrorReason::HostUnreachable),
        "{refused}"
    );
    assert_eq!(
        held_turns(&net, "laptop", "worker").await,
        [(1, true, true), (2, true, true), (3, false, true)]
    );

    // Short of room by a byte, the laptop folds its oldest whole turn to
    // its outline, and that is enough: nothing is dropped. The budget is
    // read as the daemon starts, whose first sweep drops a copy no source
    // feeds yet, so the laptop comes back with the chat's newest K entries,
    // pages the oldest turn in from the desk, and opens its two older turns
    // again before the sweep that is watched.
    restore(&mut net).await;
    net.current("laptop", "worker").await.unwrap();
    let pool = || async {
        net.runtime("laptop")
            .unwrap()
            .read_store(|store| store.pool_bytes(false).unwrap())
            .await
            .unwrap()
    };
    budget.store(pool().await - 1, std::sync::atomic::Ordering::Relaxed);
    net.stop_daemon("laptop").await.unwrap();
    net.restart_daemon("laptop").await.unwrap();
    net.wait_link("desk", "laptop", true).await.unwrap();
    net.current("laptop", "worker").await.unwrap();
    until("the laptop to page the desk's oldest turn in", || async {
        let page = fetch(&net, "laptop", "worker", None, 10)
            .await
            .map_err(|error| error.to_string())?;
        page.exhausted
            .then_some(())
            .ok_or_else(|| format!("{} entries, not exhausted", page.entries.len()))
    })
    .await
    .unwrap();
    assert_eq!(
        held_turns(&net, "laptop", "worker").await,
        [(1, false, true), (2, false, true), (3, false, true)],
        "a copy dropped at the start comes back by entries"
    );
    for turn in [1, 2] {
        open_turn(&net, "laptop", "worker", turn).await.unwrap();
    }
    let sweep = net
        .runtime("laptop")
        .unwrap()
        .sweep_retention()
        .await
        .unwrap()
        .replicas
        .unwrap();
    println!(
        "the sweep of {} bytes at {} bytes of budget: {:?}",
        sweep.pool_before,
        budget.load(std::sync::atomic::Ordering::Relaxed),
        sweep.steps
    );
    assert!(
        matches!(
            sweep.steps.as_slice(),
            [store::SweepStep::Outlined { turn: 1, .. }]
        ),
        "{sweep:?}"
    );
    assert_eq!(
        held_turns(&net, "laptop", "worker").await,
        [(1, false, true), (2, true, true), (3, false, true)]
    );
    net.assert_block_invariant("laptop", "worker")
        .await
        .unwrap();
    link = net.link_carried("desk", "laptop").unwrap_or(0);
    let reopened = open_turn(&net, "laptop", "worker", 1).await.unwrap();
    carried_since(&net, "opening the folded turn 1 on the laptop", &mut link);
    assert_eq!(
        reopened,
        open_turn(&net, "desk", "worker", 1).await.unwrap()
    );
    // No core asked for a dump on either host: no turn's rule was broken.
    for host in ["desk", "laptop"] {
        let reports = net.host(host).unwrap().data_dir.join(node::REPORTS);
        let filed: Vec<_> = walk(&reports);
        println!("{host}'s reports: {filed:?}");
        assert!(filed.is_empty(), "{host} filed {filed:?}");
    }
    net.shutdown().await.unwrap();
}

/// A chat on the laptop, current, its copy losing the desk while a command
/// runs: the command finishes and the turn ends with the copy away, so the
/// copy's short catch-up brings the turn as its entry alone, without the
/// command's last revision. The chat, which stayed subscribed to the copy
/// throughout and was told it was detached, lets go of the command it held
/// running; opening the turn then reads it from the desk, finished.
// quarantine:
//   since: 2026-12-13
//   main: 43ba053c3
//   platforms: linux
//   rate: 3 landings of about 130 since 2026-12-01
//   repro: just flaky --load --ignored //crates/net-harness:integration spec_replication::a_chat_on_a_copy_reads_a_turn_that_ended_while_the_copy_was_away_as_the_desk_ended_it 50
//   symptom: opening the turn as the copy comes back answers OriginUnreachable
#[ignore = "quarantine: opening the turn as the copy comes back answers OriginUnreachable"]
#[tokio::test(flavor = "multi_thread")]
async fn a_chat_on_a_copy_reads_a_turn_that_ended_while_the_copy_was_away_as_the_desk_ended_it() {
    let steps = vec![
        text("looking"),
        Step::Tool(Tool {
            name: None,
            class: ToolClass::Consequential,
            input: None,
            outcome: Default::default(),
            wait_for: Some("built".into()),
        }),
        text("answer"),
        Step::TurnEnd,
    ];
    let mut net =
        Net::start(desk_and_laptop().agent(AgentDecl::new("worker", "desk").steps(steps)))
            .await
            .unwrap();
    net.current("laptop", "worker").await.unwrap();
    let mut chat = net.observe("laptop", "worker", 10).await.unwrap();
    let agent = wire::Agent {
        kind: net.agent("worker").unwrap().kind.wire() as i32,
        ..wire::Agent::default()
    };
    // The chat as a client draws it from what its stream carried.
    let read = |events: &[SessionEvent]| {
        let mut state = ui_state::SessionState::new(agent.clone(), 200);
        for event in events {
            state.update(ui_state::Msg::Event(event.clone()));
        }
        state
    };
    let commands = |state: &ui_state::SessionState| -> Vec<bool> {
        state
            .transcript()
            .iter()
            .filter_map(|held| match held.class {
                ui_state::ItemClass::Tool(facts) => Some(facts.in_flight),
                _ => None,
            })
            .collect()
    };
    net.send("worker", "go").await.unwrap();
    chat.observe_until(|events| commands(&read(events)) == [true], PATIENCE)
        .await
        .unwrap();

    sever(&mut net).await;
    net.open_gate("built").unwrap();
    wait_desk_ended(&net, 1).await;
    restore(&mut net).await;
    net.current("laptop", "worker").await.unwrap();
    let events = chat
        .observe_until(
            |events| {
                since_last_detached(events)
                    .iter()
                    .any(|mark| matches!(mark, Mark::CaughtUp(_)))
            },
            PATIENCE,
        )
        .await
        .unwrap()
        .to_vec();
    let caught_up = since_last_detached(&events);
    println!("the copy's catch-up as the chat heard it: {caught_up:?}");
    assert!(
        !caught_up.contains(&Mark::Reset) && caught_up.contains(&Mark::Turn(1)),
        "a short catch-up with the turn's end: {caught_up:?}"
    );
    let mut state = read(&events);
    assert!(
        state
            .transcript()
            .turn(1)
            .is_some_and(|turn| turn.finished()),
        "the chat holds the turn ended"
    );
    assert!(
        commands(&state).is_empty(),
        "the command held running is let go of: {:?}",
        commands(&state)
    );
    assert_ne!(
        state.transcript().work(1),
        Some(ui_state::Work::Whole),
        "so opening the turn reads it"
    );

    let opened = open_turn(&net, "laptop", "worker", 1).await.unwrap();
    let epoch = state.epoch();
    state.update(ui_state::Msg::TurnItems {
        turn: 1,
        items: opened.items,
        done: opened.done,
        epoch,
    });
    assert_eq!(state.transcript().work(1), Some(ui_state::Work::Whole));
    assert_eq!(commands(&state), [false], "the command reads finished");
    net.shutdown().await.unwrap();
}
