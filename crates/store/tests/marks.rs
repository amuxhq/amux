//! Where a person's messages are in a chat: an own agent's read from its
//! rows, a copy's as its origin last said them and as they have arrived
//! since, and previews of the messages themselves.

use std::collections::{HashMap, HashSet};

use store::{Absorb, AgentKey, AgentRow, CommitClock, Entry, Record, Sqlite, TurnEntry};
use wire::{Item, Lifecycle, MessagePreview, Snapshot, Step, Turn, TurnOutcome};

const OWN: &[u8] = b"own-host";
const PEER: &[u8] = b"peer-host";
const CLOCK: CommitClock = CommitClock {
    now_ms: 1_000,
    notify_delay_ms: 0,
};

/// A store in its own temporary directory with one agent of `host`'s.
fn store_of(host: &[u8]) -> (Sqlite, AgentKey, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Sqlite::open(&dir.path().join("store.sqlite"), OWN).unwrap();
    let agent = AgentKey::new(host, b"a");
    store
        .put_agent(&AgentRow::new(agent.clone(), wire::Kind::Claude, "/src"))
        .unwrap();
    (store, agent, dir)
}

/// An item of `turn`; one keyed `p…` a person sent.
fn item(key: &str, turn: u64) -> Item {
    Item {
        key: key.into(),
        text: format!("text of {key}"),
        kind: wire::Kind::Claude as i32,
        body: vec![1],
        at_ms: 900,
        turn,
        from_person: key.starts_with('p'),
        ..Default::default()
    }
}

/// The item as its origin numbers it.
fn at(order: u64, item: Item) -> Item {
    Item {
        order,
        revision: order,
        ..item
    }
}

fn turn(id: u64, opened_by: &str, steers: &[&str], answer: Option<&str>) -> Turn {
    Turn {
        id,
        started_at_ms: 900,
        ended_at_ms: answer.map(|_| 1_000),
        outcome: TurnOutcome::Completed as i32,
        opened_by: vec![opened_by.into()],
        steers: steers.iter().map(|key| (*key).into()).collect(),
        answer: answer.iter().map(|key| (*key).into()).collect(),
        ..Default::default()
    }
}

fn commit(store: &mut Sqlite, agent: &AgentKey, at: u64, items: Vec<Item>, turns: Vec<Turn>) {
    let step = Step {
        items,
        turns,
        ..Default::default()
    };
    store.commit(agent, &[(at, step)], CLOCK).unwrap();
}

fn marks(store: &Sqlite, agent: &AgentKey) -> Option<Vec<u64>> {
    let marks = store.marks(agent).unwrap();
    assert_eq!(
        store.cut(agent, 1, usize::MAX).unwrap().marks,
        marks,
        "an opening carries them whole, however short its tail"
    );
    marks
}

#[test]
fn an_own_agents_marks_are_its_rows_a_person_sent() {
    let (mut store, agent, _dir) = store_of(OWN);
    assert_eq!(marks(&store, &agent), Some(Vec::new()));
    let opened = turn(1, "p1", &[], None);
    commit(&mut store, &agent, 1, vec![item("p1", 1)], vec![opened]);
    let items = vec![item("w1", 1), item("p2", 1), item("a1", 1)];
    commit(&mut store, &agent, 2, items, vec![]);
    assert_eq!(marks(&store, &agent), Some(vec![1, 3]));

    // Who sent it is kept from the first commit, as its place is.
    let quiet = Item {
        text: "edited".into(),
        from_person: false,
        ..item("p2", 1)
    };
    commit(&mut store, &agent, 3, vec![quiet], vec![]);
    let held = store.get(&agent, "p2").unwrap().unwrap();
    assert_eq!((held.text.as_str(), held.from_person), ("edited", true));
    assert_eq!(marks(&store, &agent), Some(vec![1, 3]));
}

#[test]
fn trimming_a_chat_takes_the_marks_of_what_it_let_go() {
    let (mut store, agent, _dir) = store_of(OWN);
    let items = (0..20)
        .map(|n| item(&format!("{}{n:02}", if n % 2 == 0 { "p" } else { "a" }), 0))
        .collect();
    commit(&mut store, &agent, 1, items, vec![]);
    let mut row = store.agent(&agent).unwrap().unwrap();
    row.lifecycle = Lifecycle::Exited as i32;
    store.put_agent(&row).unwrap();
    assert_eq!(marks(&store, &agent).unwrap().len(), 10);

    store.sweep_own(0, 1, 5).unwrap();
    let page = store.entries(&agent, None, 100, usize::MAX).unwrap();
    let held: Vec<u64> = page
        .entries
        .iter()
        .rev()
        .filter_map(|entry| match entry {
            Entry::Item(item) if item.from_person => Some(item.order),
            _ => None,
        })
        .collect();
    assert!(held.len() < 10, "the sweep let some go: {held:?}");
    assert_eq!(marks(&store, &agent), Some(held));
}

/// A copy holding the newest two rows of a chat whose origin says the
/// person's messages are at 2, 5 and 9.
fn copied(store: &mut Sqlite, agent: &AgentKey) {
    let reset = Absorb::Reset {
        tail: vec![at(9, item("p9", 0)), at(10, item("a9", 0))],
        turns: Vec::new(),
        snapshot: Snapshot::default(),
        generation: 1,
        marks: Some(vec![2, 5, 9]),
    };
    store.absorb(agent, reset).unwrap();
}

fn arrives(store: &mut Sqlite, agent: &AgentKey, item: Item) {
    let delta = Absorb::Delta {
        shown: Vec::new(),
        events: vec![Record::Item(item)],
        live: true,
    };
    store.absorb(agent, delta).unwrap();
}

#[test]
fn a_copys_marks_are_its_origins_then_grow_with_what_arrives() {
    let (mut store, agent, dir) = store_of(PEER);
    assert_eq!(marks(&store, &agent), None, "its origin has not said");
    copied(&mut store, &agent);
    assert_eq!(marks(&store, &agent), Some(vec![2, 5, 9]));

    arrives(&mut store, &agent, at(11, item("p11", 0)));
    arrives(&mut store, &agent, at(12, item("a11", 0)));
    assert_eq!(marks(&store, &agent), Some(vec![2, 5, 9, 11]));
    arrives(
        &mut store,
        &agent,
        Item {
            revision: 13,
            ..at(11, item("p11", 0))
        },
    );
    assert_eq!(
        marks(&store, &agent),
        Some(vec![2, 5, 9, 11]),
        "one revised is the same message"
    );

    // The daemon starts again with the origin away.
    drop(store);
    let store = Sqlite::open(&dir.path().join("store.sqlite"), OWN).unwrap();
    assert_eq!(marks(&store, &agent), Some(vec![2, 5, 9, 11]));
}

#[test]
fn a_catch_up_replaces_a_copys_marks_with_what_its_origin_says_now() {
    let (mut store, agent, _dir) = store_of(PEER);
    copied(&mut store, &agent);

    // A turn ran and ended while the copy was away: what it draws comes
    // inside its entry. The origin has trimmed past order 2 since.
    let ended = Turn {
        revision: 15,
        first_order: 11,
        last_order: 14,
        ..turn(1, "p11", &["p13"], Some("a14"))
    };
    let entry = Entry::Turn(TurnEntry {
        turn: ended,
        shown: vec![
            at(11, item("p11", 1)),
            at(13, item("p13", 1)),
            at(14, item("a14", 1)),
        ],
    });
    let caught_up = Absorb::Outline {
        entries: vec![entry],
        marks: Some(vec![5, 9, 11, 13]),
    };
    store.absorb(&agent, caught_up).unwrap();
    assert_eq!(marks(&store, &agent), Some(vec![5, 9, 11, 13]));

    // A new block's are its own, and an origin that says nothing of them
    // leaves the copy knowing nothing.
    for said in [Some(vec![1]), None] {
        let reset = Absorb::Reset {
            tail: Vec::new(),
            turns: Vec::new(),
            snapshot: Snapshot::default(),
            generation: 2,
            marks: said.clone(),
        };
        store.absorb(&agent, reset).unwrap();
        assert_eq!(marks(&store, &agent), said);
    }
}

/// The origin trimmed old messages while the copy stayed connected, so only
/// paging to the end of the chat shows they are gone.
#[test]
fn reaching_the_oldest_kept_takes_a_copys_marks_of_what_was_trimmed() {
    let (mut store, agent, _dir) = store_of(PEER);
    copied(&mut store, &agent);
    let page = |before_order, order, exhausted| Absorb::Entries {
        before_order,
        entries: vec![Entry::Item(at(order, item(&format!("p{order}"), 0)))],
        exhausted,
    };
    store.absorb(&agent, page(9, 8, false)).unwrap();
    assert_eq!(marks(&store, &agent), Some(vec![2, 5, 8, 9]));
    store.absorb(&agent, page(8, 5, true)).unwrap();
    assert_eq!(marks(&store, &agent), Some(vec![5, 8, 9]));
}

#[test]
fn a_copy_evicted_for_room_forgets_its_marks_with_its_rows() {
    let (mut store, agent, _dir) = store_of(PEER);
    copied(&mut store, &agent);
    store
        .sweep_replicas(0, 0, &HashSet::new(), &HashMap::new())
        .unwrap();
    assert!(store.block(&agent).unwrap().is_empty(), "it was evicted");
    assert_eq!(marks(&store, &agent), None);
}

#[test]
fn a_preview_is_the_message_and_the_answer_its_turn_came_to() {
    let (mut store, agent, _dir) = store_of(OWN);
    let long = Item {
        text: "é".repeat(500),
        ..item("p1", 1)
    };
    let blank = Item {
        text: " \n".into(),
        ..item("a1", 1)
    };
    let answer = Item {
        text: "Done. ".repeat(100),
        ..item("a2", 1)
    };
    let ended = Turn {
        answer: vec!["a1".into(), "a2".into()],
        ..turn(1, "p1", &["p2"], Some("a1"))
    };
    let items = vec![long, item("w1", 1), item("p2", 1), blank, answer];
    commit(&mut store, &agent, 1, items, vec![ended]);
    let running = turn(2, "p3", &[], None);
    let items = vec![item("p3", 2), item("a3", 2)];
    commit(&mut store, &agent, 2, items, vec![running]);

    // Order 2 is work, order 99 nothing: neither is a message.
    let previews = store.message_previews(&agent, &[1, 2, 3, 6, 99]).unwrap();
    let [first, steered, running] = previews.as_slice() else {
        panic!("three messages were asked for: {previews:?}");
    };
    assert_eq!((first.order, first.key.as_str(), first.turn), (1, "p1", 1));
    assert_eq!(first.text, "é".repeat(200), "400 bytes, no character split");
    assert!(first.answer.starts_with("Done. Done."), "{}", first.answer);
    assert_eq!(first.answer.len(), 200);
    assert_eq!(
        steered,
        &MessagePreview {
            order: 3,
            key: "p2".into(),
            at_ms: 900,
            text: "text of p2".into(),
            turn: 1,
            answer: first.answer.clone(),
        }
    );
    assert_eq!(running.answer, "", "its turn is not over");
}
