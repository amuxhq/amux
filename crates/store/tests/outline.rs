//! A chat read by outline entries: each finished turn one entry with the
//! items a folded turn draws, every other item its own; a copy that holds
//! turns whole or as their outline; and retention that weighs and cuts
//! history in entries.

use std::collections::{HashMap, HashSet};

use store::{
    Absorb, AgentKey, AgentRow, CommitClock, Entry, PageEnd, Record, Sqlite, SweepStep, TurnEntry,
};
use wire::{Item, Step, Turn, TurnOutcome};

const OWN: &[u8] = b"own-host";
const PEER: &[u8] = b"peer-host";
const CLOCK: CommitClock = CommitClock {
    now_ms: 1_000,
    notify_delay_ms: 0,
};
const ALL: usize = usize::MAX;

fn agent() -> AgentKey {
    AgentKey::new(OWN, b"a".as_slice())
}

/// The owner's store of agent `a`, and the journal offset it is through.
struct Origin {
    store: Sqlite,
    offset: u64,
    _dir: tempfile::TempDir,
}

fn origin() -> Origin {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Sqlite::open(&dir.path().join("origin.sqlite"), OWN).unwrap();
    store
        .put_agent(&AgentRow::new(agent(), wire::Kind::Claude, "/src"))
        .unwrap();
    Origin {
        store,
        offset: 0,
        _dir: dir,
    }
}

impl Origin {
    fn commit(&mut self, step: Step) -> Vec<Record> {
        self.offset += 1;
        self.store
            .commit(&agent(), &[(self.offset, step)], CLOCK)
            .unwrap()
            .records
    }

    /// A finished turn: its prompt, `work` items between, and its answer.
    fn turn(&mut self, id: u64, work: usize) -> Vec<Record> {
        let mut records = self.open(id);
        let mut items: Vec<Item> = (0..work).map(|n| item(&format!("w{id}.{n}"), id)).collect();
        items.push(item(&format!("a{id}"), id));
        records.extend(self.commit(Step {
            items,
            turns: vec![end(id, &[&format!("p{id}")], &[&format!("a{id}")])],
            ..Step::default()
        }));
        records
    }

    /// A turn opened by its prompt, left running.
    fn open(&mut self, id: u64) -> Vec<Record> {
        self.commit(Step {
            items: vec![prompt(&format!("p{id}"), id)],
            turns: vec![Turn {
                id,
                started_at_ms: id as i64,
                ..Turn::default()
            }],
            ..Step::default()
        })
    }

    fn loose(&mut self, key: &str) -> Vec<Record> {
        self.commit(Step {
            items: vec![item(key, 0)],
            ..Step::default()
        })
    }

    fn newest(&self) -> u64 {
        self.store.agent(&agent()).unwrap().unwrap().next_revision - 1
    }
}

fn item(key: &str, turn: u64) -> Item {
    Item {
        key: key.into(),
        text: format!("text of {key}"),
        kind: wire::Kind::Claude as i32,
        body: vec![1],
        at_ms: 10,
        turn,
        ..Item::default()
    }
}

fn prompt(key: &str, turn: u64) -> Item {
    Item {
        input_id: key.as_bytes().to_vec(),
        ..item(key, turn)
    }
}

fn end(id: u64, opened_by: &[&str], answer: &[&str]) -> Turn {
    Turn {
        id,
        started_at_ms: id as i64,
        ended_at_ms: Some(20),
        outcome: TurnOutcome::Completed as i32,
        opened_by: opened_by.iter().map(|key| (*key).into()).collect(),
        answer: answer.iter().map(|key| (*key).into()).collect(),
        ..Turn::default()
    }
}

/// Each entry as `key@order` for an item and `turn N@first [shown]` for a
/// finished turn, `turn N@first running [shown]` for the running one.
fn shapes(entries: &[Entry]) -> Vec<String> {
    entries
        .iter()
        .map(|entry| match entry {
            Entry::Item(item) => format!("{}@{}", item.key, item.order),
            Entry::Turn(TurnEntry { turn, shown }) => {
                let shown: Vec<&str> = shown.iter().map(|item| item.key.as_str()).collect();
                let running = if turn.ended_at_ms.is_none() {
                    " running"
                } else {
                    ""
                };
                format!(
                    "turn {}@{}{running} [{}]",
                    turn.id,
                    turn.first_order,
                    shown.join(" ")
                )
            }
        })
        .collect()
}

/// The copy another host keeps of agent `a`, with a row and no history.
fn copy(dir: &tempfile::TempDir) -> Sqlite {
    let mut store = Sqlite::open(&dir.path().join("copy.sqlite"), PEER).unwrap();
    store
        .put_agent(&AgentRow::new(agent(), wire::Kind::Claude, "/src"))
        .unwrap();
    store
}

fn live(events: Vec<Record>) -> Absorb {
    Absorb::Delta {
        events,
        shown: Vec::new(),
        live: true,
    }
}

/// A chat of every shape: a turn, a loose item, a longer turn and a turn
/// still running. Orders: p1 1, w1.0 2, a1 3, l1 4, p2 5, w2.0 6, w2.1 7,
/// a2 8, p3 9, w3 10.
fn chat() -> Origin {
    let mut origin = origin();
    origin.turn(1, 1);
    origin.loose("l1");
    origin.turn(2, 2);
    origin.open(3);
    origin.commit(Step {
        items: vec![item("w3", 3)],
        ..Step::default()
    });
    origin
}

/// A page of entries is loose items and finished turns: the running turn
/// is the opening's to carry and its items are read with it, so no page
/// holds it or them, from the newest or below any order.
#[test]
fn an_entry_page_merges_loose_items_and_finished_turns_never_the_running_turn() {
    let origin = chat();
    let page = origin.store.entries(&agent(), None, 10, ALL).unwrap();
    assert_eq!(
        shapes(&page.entries),
        ["turn 2@5 [p2 a2]", "l1@4", "turn 1@1 [p1 a1]"]
    );
    assert_eq!(page.end, PageEnd::Exhausted);
    let page = origin.store.entries(&agent(), Some(11), 10, ALL).unwrap();
    assert_eq!(
        shapes(&page.entries),
        ["turn 2@5 [p2 a2]", "l1@4", "turn 1@1 [p1 a1]"]
    );

    // Paged: entries wholly below the oldest held, a turn never split.
    let page = origin.store.entries(&agent(), Some(9), 2, ALL).unwrap();
    assert_eq!(shapes(&page.entries), ["turn 2@5 [p2 a2]", "l1@4"]);
    assert_eq!(page.end, PageEnd::More);
    let page = origin.store.entries(&agent(), Some(4), 2, ALL).unwrap();
    assert_eq!(shapes(&page.entries), ["turn 1@1 [p1 a1]"]);
    assert_eq!(page.end, PageEnd::Exhausted);
}

#[test]
fn an_entry_page_stops_at_the_byte_budget_with_at_least_one_entry() {
    let origin = chat();
    let newest = origin.store.entries(&agent(), None, 1, ALL).unwrap();
    let one = newest.entries[0].encoded_len();
    let page = origin.store.entries(&agent(), None, 10, one + 1).unwrap();
    assert_eq!(shapes(&page.entries), ["turn 2@5 [p2 a2]"]);
    assert_eq!(page.end, PageEnd::More);
    let page = origin.store.entries(&agent(), None, 10, 1).unwrap();
    assert_eq!(
        shapes(&page.entries),
        ["turn 2@5 [p2 a2]"],
        "one entry past the budget is still a page"
    );
    assert_eq!(page.end, PageEnd::More);
}

#[test]
fn a_turn_without_items_is_not_an_entry() {
    let mut origin = origin();
    origin.loose("l1");
    // A local command that ran no model turn and wrote nothing under it.
    origin.commit(Step {
        turns: vec![end(1, &[], &[])],
        ..Step::default()
    });
    origin.loose("l2");
    let page = origin.store.entries(&agent(), None, 10, ALL).unwrap();
    assert_eq!(shapes(&page.entries), ["l2@2", "l1@1"]);

    // The running turn with no items yet is the opening's newest entry,
    // so a reader knows it runs; no page holds it. With no order to page
    // below, it takes none of the opening's count: the entries before it
    // come as though it were not there.
    origin.commit(Step {
        turns: vec![Turn {
            id: 2,
            started_at_ms: 30,
            ..Turn::default()
        }],
        ..Step::default()
    });
    let page = origin.store.entries(&agent(), None, 10, ALL).unwrap();
    assert_eq!(shapes(&page.entries), ["l2@2", "l1@1"]);
    let cut = origin.store.cut(&agent(), 2, ALL).unwrap();
    assert_eq!(shapes(&cut.held), ["l1@1", "l2@2", "turn 2@0 running []"]);
    let cut = origin.store.cut(&agent(), 1, ALL).unwrap();
    assert_eq!(shapes(&cut.held), ["l2@2", "turn 2@0 running []"]);
}

/// An opening counts the running turn as one entry: its record, then its
/// items, the entries before it counted apart from them.
#[test]
fn an_outline_opening_carries_the_running_turn_as_one_entry() {
    let mut origin = chat();
    origin.commit(Step {
        items: vec![item("w3b", 3), item("w3c", 3)],
        ..Step::default()
    });
    let cut = origin.store.cut(&agent(), 2, ALL).unwrap();
    assert_eq!(
        shapes(&cut.held),
        [
            "turn 2@5 [p2 a2]",
            "turn 3@9 running []",
            "p3@9",
            "w3@10",
            "w3b@11",
            "w3c@12"
        ]
    );
    let cut = origin.store.cut(&agent(), 1, ALL).unwrap();
    assert_eq!(
        shapes(&cut.held),
        ["turn 3@9 running []", "p3@9", "w3@10", "w3b@11", "w3c@12"]
    );
    assert!(cut.snapshot.is_none());
}

/// A turn running long: what opened and steered it comes with its record
/// (each one the newest items do not already carry), then its newest
/// items; nothing older of it, and the entries before it after that.
#[test]
fn an_opening_mid_way_through_a_long_running_turn_carries_its_prompt_and_newest_items() {
    let mut origin = origin();
    origin.turn(1, 2);
    let running = Turn {
        id: 2,
        started_at_ms: 2,
        opened_by: vec!["p2".into()],
        ..Turn::default()
    };
    origin.commit(Step {
        items: vec![prompt("p2", 2)],
        turns: vec![running.clone()],
        ..Step::default()
    });
    for n in 0..300 {
        let mut step = Step {
            items: vec![item(&format!("w2.{n}"), 2)],
            ..Step::default()
        };
        if n == 100 {
            step.items.push(prompt("s2", 2));
            step.turns.push(Turn {
                steers: vec!["s2".into()],
                ..running.clone()
            });
        }
        origin.commit(step);
    }
    let cut = origin.store.cut(&agent(), 24, store::PAGE_BYTES).unwrap();
    let opened = shapes(&cut.held);
    let newest: Vec<String> = (276..300).map(|n| format!("w2.{n}@{}", n + 7)).collect();
    assert_eq!(
        opened[..2],
        ["turn 1@1 [p1 a1]", "turn 2@5 running [p2 s2]"]
    );
    assert_eq!(opened[2..], newest[..]);
    assert_eq!(cut.held.len(), 2 + wire::RUNNING_TURN_TAIL as usize);

    // Older than the opening: the finished turn, never the running one's
    // items.
    let page = origin.store.entries(&agent(), Some(283), 24, ALL).unwrap();
    assert_eq!(shapes(&page.entries), ["turn 1@1 [p1 a1]"]);
    let page = origin.store.entries(&agent(), Some(5), 24, ALL).unwrap();
    assert_eq!(shapes(&page.entries), ["turn 1@1 [p1 a1]"]);
}

/// An opener among the running turn's newest items travels once, as an
/// item of the tail, and is charged once against the opening's budget: an
/// opening whose budget is exactly what it sends holds every entry, however
/// large the prompt.
#[test]
fn an_opening_charges_a_prompt_among_the_newest_items_once() {
    let mut origin = origin();
    origin.turn(1, 0);
    let prompt = Item {
        text: "a long prompt ".repeat(500),
        ..prompt("p2", 2)
    };
    origin.commit(Step {
        items: vec![prompt],
        turns: vec![Turn {
            id: 2,
            started_at_ms: 2,
            opened_by: vec!["p2".into()],
            ..Turn::default()
        }],
        ..Step::default()
    });
    origin.commit(Step {
        items: vec![item("w2", 2)],
        ..Step::default()
    });
    let whole = origin.store.cut(&agent(), 2, ALL).unwrap();
    assert_eq!(
        shapes(&whole.held),
        ["turn 1@1 [p1 a1]", "turn 2@3 running []", "p2@3", "w2@4"]
    );
    let len = |at: usize| whole.held[at].encoded_len();
    let sent: usize = whole.held.iter().map(Entry::encoded_len).sum();
    // Exactly what it sends, and that less the finished turn plus the
    // prompt again: a prompt charged twice would leave the finished turn
    // no room in either.
    for budget in [sent, sent - len(0) + len(2)] {
        let cut = origin.store.cut(&agent(), 2, budget).unwrap();
        assert_eq!(shapes(&cut.held), shapes(&whole.held), "within {budget}");
    }
}

#[test]
fn turn_items_page_from_the_turns_first_item_and_say_when_done() {
    let mut origin = origin();
    origin.turn(1, 0);
    origin.turn(2, 3);
    let keys = |items: &[Item]| {
        items
            .iter()
            .map(|item| item.key.clone())
            .collect::<Vec<_>>()
    };
    let page = origin
        .store
        .turn_items(&agent(), 2, 0, 2, ALL)
        .unwrap()
        .unwrap();
    assert_eq!(keys(&page.items), ["p2", "w2.0"]);
    assert!(!page.done);
    let last = page.items.last().unwrap().order;
    let page = origin
        .store
        .turn_items(&agent(), 2, last, 10, ALL)
        .unwrap()
        .unwrap();
    assert_eq!(keys(&page.items), ["w2.1", "w2.2", "a2"]);
    assert!(page.done);
    let page = origin
        .store
        .turn_items(&agent(), 2, 0, 3, ALL)
        .unwrap()
        .unwrap();
    assert!(!page.done, "a page exactly the limit long, with more after");
    let page = origin
        .store
        .turn_items(&agent(), 2, 0, 10, 1)
        .unwrap()
        .unwrap();
    assert_eq!(keys(&page.items), ["p2"], "the budget holds one at least");
    assert!(!page.done);
    assert_eq!(
        origin.store.turn_items(&agent(), 9, 0, 10, ALL).unwrap(),
        None
    );
}

#[test]
fn catch_up_sends_turns_that_ended_since_and_the_running_turns_changes() {
    let mut origin = origin();
    origin.turn(1, 1);
    let held = origin.newest();
    origin.turn(2, 5);
    origin.loose("l1");
    origin.turn(3, 5);
    origin.open(4);
    origin.commit(Step {
        items: vec![item("w4", 4)],
        ..Step::default()
    });
    let missing = origin
        .store
        .after(&agent(), held, store::PAGE_BYTES)
        .unwrap()
        .unwrap();
    assert_eq!(
        shapes(&missing),
        [
            "turn 2@4 [p2 a2]",
            "l1@11",
            "turn 3@12 [p3 a3]",
            "turn 4@19 running []",
            "p4@19",
            "w4@20",
        ],
        "three finished turns are three entries, whatever their work"
    );
    assert!(
        missing
            .windows(2)
            .all(|pair| pair[0].revision() < pair[1].revision())
    );
    assert_eq!(missing.last().unwrap().revision(), origin.newest());
    assert_eq!(
        origin
            .store
            .after(&agent(), origin.newest(), store::PAGE_BYTES)
            .unwrap(),
        Some(Vec::new())
    );
}

/// A catch-up is given by what it weighs, not by how many records it is:
/// a long turn revises hundreds of small items, and a copy that takes them
/// keeps its block where a tail would start it over. One that weighs more
/// than the budget is none, and a tail is the answer.
#[test]
fn catch_up_is_given_while_it_fits_the_budget_however_many_records_it_is() {
    let mut origin = origin();
    origin.open(1);
    let held = origin.newest();
    for n in 0..300 {
        origin.commit(Step {
            items: vec![item(&format!("w1.{n}"), 1)],
            ..Step::default()
        });
    }
    let missing = origin
        .store
        .after(&agent(), held, store::PAGE_BYTES)
        .unwrap()
        .expect("three hundred small items fit a tail's budget");
    assert_eq!(missing.len(), 300);
    assert!(
        missing
            .windows(2)
            .all(|pair| pair[0].revision() < pair[1].revision()),
        "in revision order"
    );
    let bytes: usize = missing.iter().map(Entry::encoded_len).sum();
    assert!(
        origin.store.after(&agent(), held, bytes).unwrap().is_some(),
        "exactly the budget fits"
    );
    assert_eq!(origin.store.after(&agent(), held, bytes - 1).unwrap(), None);
}

#[test]
fn a_copy_holds_a_turn_whole_once_it_has_every_item() {
    let mut origin = origin();
    let dir = tempfile::tempdir().unwrap();
    let mut copy = copy(&dir);
    let records = origin.open(1);
    copy.absorb(&agent(), live(records)).unwrap();
    for n in 0..3 {
        let records = origin.commit(Step {
            items: vec![item(&format!("w1.{n}"), 1)],
            ..Step::default()
        });
        copy.absorb(&agent(), live(records)).unwrap();
    }
    let records = origin.commit(Step {
        items: vec![item("a1", 1)],
        turns: vec![end(1, &["p1"], &["a1"])],
        ..Step::default()
    });
    copy.absorb(&agent(), live(records)).unwrap();
    assert_eq!(copy.turn_whole(&agent(), 1).unwrap(), Some(true));
}

/// A copy that joined while a turn ran never saw its opener as an item; the
/// turn's ending event carries it, and the copy keeps it, so it folds the
/// turn with its prompt, though the block still starts where it joined.
#[test]
fn a_copy_that_joined_mid_turn_keeps_the_opener_its_end_carries() {
    let mut origin = origin();
    let dir = tempfile::tempdir().unwrap();
    let mut copy = copy(&dir);
    origin.open(1);
    origin.commit(Step {
        items: vec![item("w1", 1)],
        ..Step::default()
    });
    let tail = origin.store.last_n(&agent(), 1).unwrap();
    copy.absorb(
        &agent(),
        Absorb::Reset {
            tail,
            turns: Vec::new(),
            snapshot: wire::Snapshot::default(),
            generation: 1,
        },
    )
    .unwrap();
    let records = origin.commit(Step {
        items: vec![item("a1", 1)],
        turns: vec![end(1, &["p1"], &["a1"])],
        ..Step::default()
    });
    let shown = vec![
        origin.store.get(&agent(), "p1").unwrap().unwrap(),
        origin.store.get(&agent(), "a1").unwrap().unwrap(),
    ];
    copy.absorb(
        &agent(),
        Absorb::Delta {
            events: records,
            shown,
            live: true,
        },
    )
    .unwrap();
    assert_eq!(copy.turn_whole(&agent(), 1).unwrap(), Some(true));
    assert!(copy.get(&agent(), "p1").unwrap().is_some());
    let row = copy.agent(&agent()).unwrap().unwrap();
    assert_eq!(row.complete_from_order, Some(2), "the block did not move");
    assert_eq!(
        shapes(
            &copy
                .last_n(&agent(), 10)
                .unwrap()
                .into_iter()
                .map(Entry::Item)
                .collect::<Vec<_>>()
        ),
        ["w1@2", "a1@3"],
        "the block's rows are still one contiguous run"
    );
}

#[test]
fn an_outline_catch_up_keeps_only_what_it_brought_of_a_turn_that_ended() {
    let mut origin = origin();
    let dir = tempfile::tempdir().unwrap();
    let mut copy = copy(&dir);
    // The copy watched turn 1 run, then lost its stream.
    let records = origin.open(1);
    copy.absorb(&agent(), live(records)).unwrap();
    let records = origin.commit(Step {
        items: vec![item("w1", 1)],
        ..Step::default()
    });
    copy.absorb(&agent(), live(records)).unwrap();
    let held = origin.newest();
    origin.commit(Step {
        items: vec![Item {
            text: "w1 as it finished".into(),
            ..item("w1", 1)
        }],
        ..Step::default()
    });
    origin.commit(Step {
        items: vec![item("a1", 1)],
        turns: vec![end(1, &["p1"], &["a1"])],
        ..Step::default()
    });
    // Turn 2 is its prompt and answer alone.
    origin.turn(2, 0);
    let missing = origin
        .store
        .after(&agent(), held, store::PAGE_BYTES)
        .unwrap()
        .unwrap();
    copy.absorb(&agent(), Absorb::Outline { entries: missing })
        .unwrap();
    assert_eq!(
        copy.turn_whole(&agent(), 1).unwrap(),
        Some(false),
        "w1 as the copy held it may be stale"
    );
    assert_eq!(
        copy.get(&agent(), "w1").unwrap(),
        None,
        "so it goes, and what is held of the turn is final"
    );
    assert_eq!(copy.turn_whole(&agent(), 2).unwrap(), Some(true));
}

#[test]
fn a_fetched_turn_makes_an_outline_turn_whole() {
    let mut origin = origin();
    origin.turn(1, 4);
    let dir = tempfile::tempdir().unwrap();
    let mut copy = copy(&dir);
    let tail = origin.store.cut(&agent(), 10, ALL).unwrap();
    let Entry::Turn(entry) = tail.held[0].clone() else {
        panic!("one finished turn: {tail:?}");
    };
    copy.absorb(
        &agent(),
        Absorb::Reset {
            tail: Vec::new(),
            turns: vec![entry],
            snapshot: wire::Snapshot::default(),
            generation: 1,
        },
    )
    .unwrap();
    assert_eq!(copy.turn_whole(&agent(), 1).unwrap(), Some(false));
    assert_eq!(
        copy.agent(&agent()).unwrap().unwrap().complete_from_order,
        Some(1),
        "the block counts from the turn's first order"
    );
    let entries = copy.entries(&agent(), None, 10, ALL).unwrap();
    assert_eq!(shapes(&entries.entries), ["turn 1@1 [p1 a1]"]);

    let first = origin
        .store
        .turn_items(&agent(), 1, 0, 3, ALL)
        .unwrap()
        .unwrap();
    let after = first.items.last().unwrap().order;
    copy.absorb(&agent(), Absorb::TurnItems { items: first.items })
        .unwrap();
    assert_eq!(copy.turn_whole(&agent(), 1).unwrap(), Some(false));
    let rest = origin
        .store
        .turn_items(&agent(), 1, after, 10, ALL)
        .unwrap()
        .unwrap();
    copy.absorb(&agent(), Absorb::TurnItems { items: rest.items })
        .unwrap();
    assert_eq!(copy.turn_whole(&agent(), 1).unwrap(), Some(true));
    assert_eq!(
        copy.turn_items(&agent(), 1, 0, 10, ALL).unwrap(),
        origin.store.turn_items(&agent(), 1, 0, 10, ALL).unwrap()
    );
}

#[test]
fn an_entries_page_joins_a_copys_block_below_it() {
    let mut origin = origin();
    origin.turn(1, 2);
    origin.loose("l1");
    origin.turn(2, 2);
    let dir = tempfile::tempdir().unwrap();
    let mut copy = copy(&dir);
    let tail = origin.store.cut(&agent(), 1, ALL).unwrap();
    let turns = tail
        .held
        .into_iter()
        .map(|entry| match entry {
            Entry::Turn(entry) => entry,
            other => panic!("the newest entry is turn 2: {other:?}"),
        })
        .collect();
    copy.absorb(
        &agent(),
        Absorb::Reset {
            tail: Vec::new(),
            turns,
            snapshot: wire::Snapshot::default(),
            generation: 1,
        },
    )
    .unwrap();
    let floor = copy.agent(&agent()).unwrap().unwrap().complete_from_order;
    assert_eq!(floor, Some(6));
    let held = copy.entries(&agent(), None, 10, ALL).unwrap();
    assert_eq!(held.end, PageEnd::Boundary);
    let older = origin.store.entries(&agent(), floor, 10, ALL).unwrap();
    let absorbed = copy
        .absorb(
            &agent(),
            Absorb::Entries {
                before_order: 6,
                entries: older.entries,
                exhausted: true,
            },
        )
        .unwrap();
    assert!(absorbed.joined);
    let page = copy.entries(&agent(), None, 10, ALL).unwrap();
    assert_eq!(
        shapes(&page.entries),
        ["turn 2@6 [p2 a2]", "l1@5", "turn 1@1 [p1 a1]"]
    );
    assert_eq!(page.end, PageEnd::Exhausted);
    // A page from anywhere but the boundary is answered and not kept.
    let again = copy
        .absorb(
            &agent(),
            Absorb::Entries {
                before_order: 6,
                entries: Vec::new(),
                exhausted: true,
            },
        )
        .unwrap();
    assert!(!again.joined);
}

/// The block a copy follows by item, every turn whole, its source ahead.
fn followed(turns: u64, work: usize) -> (Origin, Sqlite, tempfile::TempDir) {
    let mut origin = origin();
    let dir = tempfile::tempdir().unwrap();
    let mut copy = copy(&dir);
    copy.absorb(
        &agent(),
        Absorb::Reset {
            tail: Vec::new(),
            turns: Vec::new(),
            snapshot: wire::Snapshot::default(),
            generation: 1,
        },
    )
    .unwrap();
    for id in 1..=turns {
        let records = origin.turn(id, work);
        copy.absorb(&agent(), live(records)).unwrap();
    }
    (origin, copy, dir)
}

#[test]
fn the_replica_budget_trims_old_turns_to_outline_before_dropping_history() {
    let (_origin, mut copy, _dir) = followed(4, 6);
    for id in 1..=4 {
        assert_eq!(copy.turn_whole(&agent(), id).unwrap(), Some(true));
    }
    let sourced = HashSet::from([agent()]);
    let pool = copy.pool_bytes(false).unwrap();
    // Enough room for the outlines and the newest two turns whole.
    let sweep = copy
        .sweep_replicas(pool * 7 / 10, 2, &sourced, &HashMap::new())
        .unwrap();
    let outlined: Vec<u64> = sweep
        .steps
        .iter()
        .filter_map(|step| match step {
            SweepStep::Outlined { turn, .. } => Some(*turn),
            _ => None,
        })
        .collect();
    assert!(!outlined.is_empty(), "{sweep:?}");
    assert!(outlined.iter().all(|turn| *turn <= 2), "{sweep:?}");
    assert!(
        !sweep
            .steps
            .iter()
            .any(|step| matches!(step, SweepStep::Trimmed { .. })),
        "no history dropped while outlines fit: {sweep:?}"
    );
    assert_eq!(copy.turn_whole(&agent(), 1).unwrap(), Some(false));
    assert_eq!(copy.turn_whole(&agent(), 4).unwrap(), Some(true));
    let page = copy.entries(&agent(), None, 10, ALL).unwrap();
    assert_eq!(page.entries.len(), 4, "every turn still an entry");
    assert!(copy.get(&agent(), "w1.0").unwrap().is_none());
    assert!(copy.get(&agent(), "a1").unwrap().is_some());

    // Squeezed further, history goes, a turn at a time and its row with it.
    let sweep = copy
        .sweep_replicas(1, 2, &sourced, &HashMap::new())
        .unwrap();
    assert!(
        sweep
            .steps
            .iter()
            .any(|step| matches!(step, SweepStep::Trimmed { .. })),
        "{sweep:?}"
    );
    let page = copy.entries(&agent(), None, 10, ALL).unwrap();
    assert_eq!(
        shapes(&page.entries)
            .iter()
            .map(|shape| shape.split('@').next().unwrap().to_owned())
            .collect::<Vec<_>>(),
        ["turn 4", "turn 3"]
    );
    assert_eq!(page.end, PageEnd::Boundary);
    assert_eq!(
        copy.turn(&agent(), 1).unwrap(),
        None,
        "its row went with it"
    );
    assert_eq!(copy.pool_bytes(false).unwrap(), sweep.pool_after);
}

#[test]
fn own_retention_never_splits_a_turn() {
    let mut origin = origin();
    origin.turn(1, 8);
    origin.loose("l1");
    origin.turn(2, 8);
    origin.turn(3, 1);
    let pool = origin.store.pool_bytes(true).unwrap();
    // A chunk of one byte trims one entry a round.
    let sweep = origin.store.sweep_own(pool - 1, 1, 2).unwrap();
    let [SweepStep::Trimmed { from_order, .. }] = sweep.steps[..] else {
        panic!("one round: {sweep:?}");
    };
    assert_eq!(from_order, 11, "turn 1 went whole, to l1");
    assert_eq!(origin.store.turn(&agent(), 1).unwrap(), None);
    let sweep = origin.store.sweep_own(1, 1, 2).unwrap();
    let froms: Vec<u64> = sweep
        .steps
        .iter()
        .filter_map(|step| match step {
            SweepStep::Trimmed { from_order, .. } => Some(*from_order),
            _ => None,
        })
        .collect();
    assert_eq!(froms, [12], "l1 went, then turns 2 and 3 are the floor");
    assert_eq!(sweep.steps.last(), Some(&SweepStep::Floor));
    let page = origin.store.entries(&agent(), None, 10, ALL).unwrap();
    assert_eq!(
        shapes(&page.entries),
        ["turn 3@22 [p3 a3]", "turn 2@12 [p2 a2]"]
    );
    assert_eq!(page.end, PageEnd::Exhausted);
    assert_eq!(origin.store.pool_bytes(true).unwrap(), sweep.pool_after);
}

/// An ended provider subagent's rows go whole when retention empties it,
/// its turns with them, and every byte it held is counted.
#[test]
fn an_emptied_subagent_leaves_no_turn_rows() {
    let mut origin = origin();
    let sub = AgentKey::new(OWN, b"sub".as_slice());
    let mut host = origin.store.agent(&agent()).unwrap().unwrap();
    host.lifecycle = wire::Lifecycle::Live as i32;
    origin.store.put_agent(&host).unwrap();
    let mut row = AgentRow::new(sub.clone(), wire::Kind::Claude, "/src");
    row.parent = Some(agent());
    row.native = Some(wire::NativeChild {
        provider_child_id: "task-1".into(),
    });
    row.lifecycle = wire::Lifecycle::Exited as i32;
    origin.store.put_agent(&row).unwrap();
    origin.commit(Step {
        agents: vec![wire::AgentStep {
            agent_id: sub.agent.clone(),
            items: vec![prompt("task", 1), item("reply", 1)],
            turns: vec![end(1, &["task"], &["reply"])],
            ..wire::AgentStep::default()
        }],
        ..Step::default()
    });
    assert!(origin.store.turn(&sub, 1).unwrap().is_some());
    let sweep = origin.store.sweep_own(0, 1, 0).unwrap();
    assert!(
        sweep
            .steps
            .iter()
            .any(|step| matches!(step, SweepStep::Trimmed { agent, .. } if *agent == sub)),
        "{sweep:?}"
    );
    assert_eq!(origin.store.turn(&sub, 1).unwrap(), None);
    assert_eq!(origin.store.pool_bytes(true).unwrap(), sweep.pool_after);
}

/// Whether what `copy` holds of a turn it calls whole is exactly the
/// origin's, every item in its final state.
fn whole_is_exact(origin: &Origin, copy: &Sqlite, turn: u64) -> bool {
    copy.turn_whole(&agent(), turn).unwrap() != Some(true)
        || copy.turn_items(&agent(), turn, 0, 100, ALL).unwrap()
            == origin
                .store
                .turn_items(&agent(), turn, 0, 100, ALL)
                .unwrap()
}

/// A copy that joined while a turn ran, at an order past its first, holds
/// it once it ends as an outline holds it: its record and the items its end
/// draws. Its first order is below the copy's block, and it is still the
/// outline's oldest entry; a page from the origin below it joins there.
#[test]
fn a_finished_turn_reaching_across_a_copys_floor_is_in_its_outline() {
    let mut origin = origin();
    origin.turn(1, 0);
    origin.open(2);
    origin.commit(Step {
        items: vec![item("w2", 2)],
        ..Step::default()
    });
    let dir = tempfile::tempdir().unwrap();
    let mut copy = copy(&dir);
    let tail = origin.store.last_n(&agent(), 1).unwrap();
    copy.absorb(
        &agent(),
        Absorb::Reset {
            tail,
            turns: Vec::new(),
            snapshot: wire::Snapshot::default(),
            generation: 1,
        },
    )
    .unwrap();
    let records = origin.commit(Step {
        items: vec![item("a2", 2)],
        turns: vec![end(2, &["p2"], &["a2"])],
        ..Step::default()
    });
    let shown = vec![
        origin.store.get(&agent(), "p2").unwrap().unwrap(),
        origin.store.get(&agent(), "a2").unwrap().unwrap(),
    ];
    copy.absorb(
        &agent(),
        Absorb::Delta {
            events: records,
            shown,
            live: true,
        },
    )
    .unwrap();
    assert_eq!(
        copy.agent(&agent()).unwrap().unwrap().complete_from_order,
        Some(4),
        "items are contiguous from where it joined"
    );
    let page = copy.entries(&agent(), None, 10, ALL).unwrap();
    assert_eq!(shapes(&page.entries), ["turn 2@3 [p2 a2]"]);
    assert_eq!(page.end, PageEnd::Boundary);
    let cut = copy.cut(&agent(), 10, ALL).unwrap();
    assert_eq!(shapes(&cut.held), ["turn 2@3 [p2 a2]"]);

    // A reader pages on from the turn's first order.
    let older = origin.store.entries(&agent(), Some(3), 10, ALL).unwrap();
    let absorbed = copy
        .absorb(
            &agent(),
            Absorb::Entries {
                before_order: 3,
                entries: older.entries,
                exhausted: true,
            },
        )
        .unwrap();
    assert!(absorbed.joined, "the outline's block starts at the turn");
    let page = copy.entries(&agent(), None, 10, ALL).unwrap();
    assert_eq!(
        shapes(&page.entries),
        ["turn 2@3 [p2 a2]", "turn 1@1 [p1 a1]"]
    );
    assert_eq!(page.end, PageEnd::Exhausted);
}

/// A turn a copy holds whole whose first items lie below its block (it
/// joined while the turn ran and fetched the rest) is still whole after
/// retention sweeps what lies below the block: those items are the turn's,
/// not rows a reset left behind.
#[test]
fn sweeping_below_a_copys_floor_keeps_a_turn_that_reaches_across_it() {
    let mut origin = origin();
    origin.open(1);
    origin.commit(Step {
        items: vec![item("w1a", 1), item("w1b", 1)],
        ..Step::default()
    });
    let dir = tempfile::tempdir().unwrap();
    let mut copy = copy(&dir);
    let tail = origin.store.last_n(&agent(), 1).unwrap();
    copy.absorb(
        &agent(),
        Absorb::Reset {
            tail,
            turns: Vec::new(),
            snapshot: wire::Snapshot::default(),
            generation: 1,
        },
    )
    .unwrap();
    let records = origin.commit(Step {
        items: vec![item("a1", 1)],
        turns: vec![end(1, &["p1"], &["a1"])],
        ..Step::default()
    });
    let shown = vec![
        origin.store.get(&agent(), "p1").unwrap().unwrap(),
        origin.store.get(&agent(), "a1").unwrap().unwrap(),
    ];
    copy.absorb(
        &agent(),
        Absorb::Delta {
            events: records,
            shown,
            live: true,
        },
    )
    .unwrap();
    assert_eq!(copy.turn_whole(&agent(), 1).unwrap(), Some(false));
    let fetched = origin
        .store
        .turn_items(&agent(), 1, 0, 10, ALL)
        .unwrap()
        .unwrap();
    copy.absorb(
        &agent(),
        Absorb::TurnItems {
            items: fetched.items,
        },
    )
    .unwrap();
    assert_eq!(copy.turn_whole(&agent(), 1).unwrap(), Some(true));

    let sourced = HashSet::from([agent()]);
    let pool = copy.pool_bytes(false).unwrap();
    copy.sweep_replicas(pool - 1, 2, &sourced, &HashMap::new())
        .unwrap();
    assert!(whole_is_exact(&origin, &copy, 1));
    assert_eq!(copy.turn_whole(&agent(), 1).unwrap(), Some(true));
    assert_eq!(
        shapes(&copy.entries(&agent(), None, 10, ALL).unwrap().entries),
        ["turn 1@1 [p1 a1]"]
    );
}

/// What a copy holds of a finished turn is final. An outline catch-up of a
/// turn that ended while the copy was away brings only the items it draws,
/// so the copy drops the others it held of it, which may have changed
/// since: a fetch of the turn's last page alone cannot then make it whole
/// over one of them.
#[test]
fn a_turn_is_whole_only_over_items_in_their_final_state() {
    let mut origin = origin();
    let dir = tempfile::tempdir().unwrap();
    let mut copy = copy(&dir);
    let records = origin.open(1);
    copy.absorb(&agent(), live(records)).unwrap();
    let records = origin.commit(Step {
        items: vec![item("w1", 1)],
        ..Step::default()
    });
    copy.absorb(&agent(), live(records)).unwrap();
    let held = origin.newest();
    origin.commit(Step {
        items: vec![Item {
            text: "w1 as it finished".into(),
            ..item("w1", 1)
        }],
        ..Step::default()
    });
    origin.commit(Step {
        items: vec![item("a1", 1)],
        turns: vec![end(1, &["p1"], &["a1"])],
        ..Step::default()
    });
    let missing = origin
        .store
        .after(&agent(), held, store::PAGE_BYTES)
        .unwrap()
        .unwrap();
    copy.absorb(&agent(), Absorb::Outline { entries: missing })
        .unwrap();
    let w1 = origin.store.get(&agent(), "w1").unwrap().unwrap().order;
    let last = origin
        .store
        .turn_items(&agent(), 1, w1, 10, ALL)
        .unwrap()
        .unwrap();
    assert!(last.done);
    copy.absorb(&agent(), Absorb::TurnItems { items: last.items })
        .unwrap();
    assert_eq!(copy.turn_whole(&agent(), 1).unwrap(), Some(false));
    assert!(whole_is_exact(&origin, &copy, 1));

    let all = origin
        .store
        .turn_items(&agent(), 1, 0, 10, ALL)
        .unwrap()
        .unwrap();
    copy.absorb(&agent(), Absorb::TurnItems { items: all.items })
        .unwrap();
    assert_eq!(copy.turn_whole(&agent(), 1).unwrap(), Some(true));
    assert!(whole_is_exact(&origin, &copy, 1));
}

/// A reset replaces the block with a fresh tail: what the copy held below
/// it of a turn still running may have changed since, so it goes, and the
/// turn's end cannot make it whole over a stale item.
#[test]
fn a_reset_drops_what_a_copy_held_of_a_running_turn_below_its_tail() {
    let (mut origin, mut copy, _dir) = followed(0, 0);
    let records = origin.open(1);
    copy.absorb(&agent(), live(records)).unwrap();
    let records = origin.commit(Step {
        items: vec![item("w1a", 1), item("w1b", 1)],
        ..Step::default()
    });
    copy.absorb(&agent(), live(records)).unwrap();
    origin.commit(Step {
        items: vec![Item {
            text: "w1a as it finished".into(),
            ..item("w1a", 1)
        }],
        ..Step::default()
    });
    let tail = origin.store.last_n(&agent(), 1).unwrap();
    copy.absorb(
        &agent(),
        Absorb::Reset {
            tail,
            turns: Vec::new(),
            snapshot: wire::Snapshot::default(),
            generation: 1,
        },
    )
    .unwrap();
    let records = origin.commit(Step {
        items: vec![item("a1", 1)],
        turns: vec![end(1, &["p1"], &["a1"])],
        ..Step::default()
    });
    let shown = vec![
        origin.store.get(&agent(), "p1").unwrap().unwrap(),
        origin.store.get(&agent(), "a1").unwrap().unwrap(),
    ];
    copy.absorb(
        &agent(),
        Absorb::Delta {
            events: records,
            shown,
            live: true,
        },
    )
    .unwrap();
    assert!(whole_is_exact(&origin, &copy, 1));
    assert_eq!(copy.turn_whole(&agent(), 1).unwrap(), Some(false));
}

/// A tail's byte budget lets its first entry through whatever its size; the
/// running turn's record with no items yet rides beside the entries and is
/// not that first one, so it never leaves a tail with no order to page
/// below.
#[test]
fn a_tail_holds_an_entry_beside_the_running_turns_itemless_record() {
    let mut origin = origin();
    origin.turn(1, 0);
    origin.commit(Step {
        turns: vec![Turn {
            id: 2,
            started_at_ms: 30,
            ..Turn::default()
        }],
        ..Step::default()
    });
    let cut = origin.store.cut(&agent(), 10, 1).unwrap();
    assert_eq!(
        shapes(&cut.held),
        ["turn 1@1 [p1 a1]", "turn 2@0 running []"]
    );
}

/// An entry page below an order holds only entries wholly below it: a
/// finished turn that reaches the order is not older history.
#[test]
fn an_entry_page_holds_only_entries_wholly_below_its_cursor() {
    let origin = chat();
    let page = origin.store.entries(&agent(), Some(7), 10, ALL).unwrap();
    assert_eq!(shapes(&page.entries), ["l1@4", "turn 1@1 [p1 a1]"]);
}

/// A sweep may remove every entry an agent holds, own or a copy's, and its
/// block then starts past the last of them.
#[test]
fn a_sweep_that_removes_every_entry_moves_the_floor_past_them() {
    let mut origin = origin();
    origin.turn(1, 1);
    origin.loose("l1");
    let sweep = origin.store.sweep_own(0, u64::MAX, 0).unwrap();
    assert!(
        sweep.steps.contains(&SweepStep::Trimmed {
            agent: agent(),
            rows: 4,
            bytes: sweep.pool_before - sweep.pool_after,
            from_order: 5,
        }),
        "{sweep:?}"
    );
    let page = origin.store.entries(&agent(), None, 10, ALL).unwrap();
    assert!(page.entries.is_empty());
    assert_eq!(page.end, PageEnd::Exhausted);

    let (_origin, mut copy, _dir) = followed(2, 1);
    let sourced = HashSet::from([agent()]);
    copy.sweep_replicas(0, 0, &sourced, &HashMap::new())
        .unwrap();
    assert_eq!(
        copy.agent(&agent()).unwrap().unwrap().complete_from_order,
        Some(7)
    );
    let page = copy.entries(&agent(), None, 10, ALL).unwrap();
    assert!(page.entries.is_empty());
    assert_eq!(page.end, PageEnd::Boundary);
}

/// A copy sweeping to no floor removes its newest turn whole even when it
/// holds that turn as its outline and the turn's last item is not one the
/// outline keeps: the block starts past the turn's last order, so its
/// record goes with its items and no empty turn comes back as an entry.
#[test]
fn a_sweep_to_no_floor_removes_an_outlined_turn_whose_last_item_it_does_not_hold() {
    let mut origin = origin();
    let dir = tempfile::tempdir().unwrap();
    let mut copy = copy(&dir);
    copy.absorb(
        &agent(),
        Absorb::Reset {
            tail: Vec::new(),
            turns: Vec::new(),
            snapshot: wire::Snapshot::default(),
            generation: 1,
        },
    )
    .unwrap();
    copy.absorb(&agent(), live(origin.open(1))).unwrap();
    // The answer, then a step after it: p1 1, a1 2, w1 3.
    let records = origin.commit(Step {
        items: vec![item("a1", 1), item("w1", 1)],
        turns: vec![end(1, &["p1"], &["a1"])],
        ..Step::default()
    });
    copy.absorb(&agent(), live(records)).unwrap();
    assert_eq!(copy.turn_whole(&agent(), 1).unwrap(), Some(true));

    let sourced = HashSet::from([agent()]);
    copy.sweep_replicas(0, 0, &sourced, &HashMap::new())
        .unwrap();
    assert_eq!(
        copy.agent(&agent()).unwrap().unwrap().complete_from_order,
        Some(4)
    );
    assert_eq!(copy.turn_whole(&agent(), 1).unwrap(), None);
    let page = copy.entries(&agent(), None, 10, ALL).unwrap();
    assert!(page.entries.is_empty(), "{:?}", shapes(&page.entries));
}
