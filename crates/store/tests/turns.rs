//! Turns at commit: each item filed under the turn it was stamped with,
//! each turn record kept with the orders of its items, and what breaks the
//! rules a turn keeps filed as the rule says and reported.

use prost::Message as _;
use store::{
    Absorb, AgentKey, AgentRow, CommitClock, Committed, Delivery, Record, Sqlite, TurnBreak,
    TurnViolation,
};
use wire::{Append, Item, Step, Turn, TurnOutcome, TurnReport};

const OWN: &[u8] = b"own-host";
const PEER: &[u8] = b"peer-host";
const CLOCK: CommitClock = CommitClock {
    now_ms: 1_000,
    notify_delay_ms: 0,
};

fn own(agent: &str) -> AgentKey {
    AgentKey::new(OWN, agent.as_bytes())
}

/// A store in its own temporary directory with one own agent, `a`.
struct Fresh {
    store: Sqlite,
    agent: AgentKey,
    dir: tempfile::TempDir,
    offset: u64,
}

fn fresh() -> Fresh {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Sqlite::open(&dir.path().join("store.sqlite"), OWN).unwrap();
    let agent = own("a");
    store
        .put_agent(&AgentRow::new(agent.clone(), wire::Kind::Claude, "/src"))
        .unwrap();
    Fresh {
        store,
        agent,
        dir,
        offset: 0,
    }
}

impl Fresh {
    /// Commits the steps as one batch of journal frames.
    fn commit(&mut self, steps: Vec<Step>) -> Committed {
        let frames: Vec<(u64, Step)> = steps
            .into_iter()
            .map(|step| {
                self.offset += 1;
                (self.offset, step)
            })
            .collect();
        self.store.commit(&self.agent, &frames, CLOCK).unwrap()
    }

    fn turn(&self, id: u64) -> Turn {
        self.store
            .turn(&self.agent, id)
            .unwrap()
            .unwrap_or_else(|| panic!("turn {id} is held"))
    }

    fn item(&self, key: &str) -> Item {
        self.store.get(&self.agent, key).unwrap().unwrap()
    }
}

/// An item as an interpreter writes it: stamped with `turn`, at `at_ms`.
fn item(key: &str, turn: u64, at_ms: i64) -> Item {
    Item {
        key: key.into(),
        text: format!("text of {key}"),
        kind: wire::Kind::Claude as i32,
        body: vec![1],
        at_ms,
        turn,
        ..Default::default()
    }
}

fn items(items: Vec<Item>) -> Step {
    Step {
        items,
        ..Default::default()
    }
}

/// A turn's open record, as an interpreter writes it.
fn opened(id: u64, at_ms: i64) -> Turn {
    Turn {
        id,
        started_at_ms: at_ms,
        ..Default::default()
    }
}

/// A turn's end record, whole, as an interpreter writes it.
fn ended(id: u64, started: i64, at_ms: i64, opened_by: &[&str], answer: &[&str]) -> Turn {
    Turn {
        id,
        started_at_ms: started,
        ended_at_ms: Some(at_ms),
        outcome: TurnOutcome::Completed as i32,
        opened_by: opened_by.iter().map(|key| (*key).into()).collect(),
        answer: answer.iter().map(|key| (*key).into()).collect(),
        ..Default::default()
    }
}

fn turns(turns: Vec<Turn>) -> Step {
    Step {
        turns,
        ..Default::default()
    }
}

/// The records a commit made, each as `key/order/turn` for an item and
/// `turn N first..last` for a turn record.
fn shapes(records: &[Record]) -> Vec<String> {
    records
        .iter()
        .filter_map(|record| match record {
            Record::Item(item) => Some(format!("{}@{} t{}", item.key, item.order, item.turn)),
            Record::Turn(turn) => Some(format!(
                "turn {} {}..{}{}",
                turn.id,
                turn.first_order,
                turn.last_order,
                if turn.ended_at_ms.is_some() {
                    " ended"
                } else {
                    ""
                }
            )),
            _ => None,
        })
        .collect()
}

#[test]
fn a_new_key_takes_its_turn_stamp_and_keeps_it_on_revision() {
    let mut fresh = fresh();
    fresh.commit(vec![turns(vec![opened(1, 10)])]);
    let committed = fresh.commit(vec![items(vec![
        item("prompt", 1, 10),
        item("loose", 0, 11),
    ])]);
    // The record said the turn had no item: it is written again now that
    // it has its first.
    assert_eq!(
        shapes(&committed.records),
        ["prompt@1 t1", "loose@2 t0", "turn 1 1..0"]
    );

    // Revised under another stamp, as no interpreter should: the stamp the
    // key was first committed with stays, as its order does.
    let committed = fresh.commit(vec![items(vec![
        item("prompt", 7, 12),
        item("loose", 1, 13),
    ])]);
    assert_eq!(shapes(&committed.records), ["prompt@1 t1", "loose@2 t0"]);
    assert_eq!(fresh.item("prompt").turn, 1);
    assert_eq!(fresh.item("loose").turn, 0);
    assert!(committed.turn_violations.is_empty());
}

/// A turn's record says where its items begin, and where they stop only
/// with its end: while it runs, items filed under it change nothing its
/// record says, so the record at one revision reads the same wherever it
/// is held.
#[test]
fn a_turn_says_its_first_order_once_it_has_an_item_and_its_last_with_its_end() {
    let mut fresh = fresh();
    // A record before its items says no orders. The commit that files its
    // first item writes it again, with a revision, saying where they begin.
    let committed = fresh.commit(vec![
        items(vec![item("loose", 0, 1)]),
        turns(vec![opened(1, 2)]),
    ]);
    assert_eq!(shapes(&committed.records), ["loose@1 t0", "turn 1 0..0"]);
    let revision = fresh.turn(1).revision;
    let committed = fresh.commit(vec![items(vec![item("p1", 1, 2), item("a1", 1, 3)])]);
    assert_eq!(
        shapes(&committed.records),
        ["p1@2 t1", "a1@3 t1", "turn 1 2..0"]
    );
    let held = fresh.turn(1);
    assert_eq!((held.first_order, held.last_order), (2, 0));
    assert!(
        held.revision > revision,
        "the record that changed is a new revision"
    );

    // Later items of the running turn leave its record as it was written.
    let committed = fresh.commit(vec![items(vec![item("b1", 1, 3)])]);
    assert_eq!(shapes(&committed.records), ["b1@4 t1"]);
    assert_eq!(fresh.turn(1), held);

    // Items before their record, in an earlier commit: the record takes
    // the orders they were filed at.
    fresh.commit(vec![items(vec![item("p2", 2, 4), item("a2", 2, 5)])]);
    let committed = fresh.commit(vec![turns(vec![
        ended(1, 2, 3, &["p1"], &["b1"]),
        opened(2, 4),
    ])]);
    assert_eq!(
        shapes(&committed.records),
        ["turn 1 2..4 ended", "turn 2 5..0"]
    );

    // Items and their end in one step: the end says the last of them.
    let committed = fresh.commit(vec![Step {
        items: vec![item("a2b", 2, 6)],
        turns: vec![ended(2, 4, 6, &["p2"], &["a2b"])],
        ..Default::default()
    }]);
    assert_eq!(
        shapes(&committed.records),
        ["a2b@7 t2", "turn 2 5..7 ended"]
    );
    assert_eq!(fresh.turn(2).last_order, 7);
    assert!(committed.turn_violations.is_empty());
}

#[test]
fn a_new_key_stamped_with_an_ended_turn_is_filed_loose_and_reported() {
    let mut fresh = fresh();
    fresh.commit(vec![Step {
        items: vec![item("p1", 1, 1), item("a1", 1, 2)],
        turns: vec![ended(1, 1, 2, &["p1"], &["a1"])],
        ..Default::default()
    }]);
    let committed = fresh.commit(vec![items(vec![item("late", 1, 3)])]);
    assert_eq!(shapes(&committed.records), ["late@3 t0"]);
    assert_eq!(fresh.item("late").turn, 0, "stored loose");
    let held = fresh.turn(1);
    assert_eq!(
        (held.first_order, held.last_order),
        (1, 2),
        "the ended turn's span is its own"
    );
    assert_eq!(
        committed.turn_violations,
        [TurnViolation {
            agent: fresh.agent.clone(),
            turn: 1,
            broke: TurnBreak::NewKeyAfterEnd { key: "late".into() },
        }]
    );
}

#[test]
fn a_revision_to_an_ended_turns_item_is_committed_and_reported() {
    let mut fresh = fresh();
    fresh.commit(vec![Step {
        items: vec![item("p1", 1, 1), item("a1", 1, 2)],
        turns: vec![ended(1, 1, 2, &["p1"], &["a1"])],
        ..Default::default()
    }]);
    let mut revised = item("a1", 1, 9);
    revised.text = "said again".into();
    let committed = fresh.commit(vec![Step {
        items: vec![revised],
        appends: vec![Append {
            key: "p1".into(),
            text: " and more".into(),
            ..Default::default()
        }],
        ..Default::default()
    }]);
    assert_eq!(fresh.item("a1").text, "said again", "the revision is kept");
    assert_eq!(
        fresh.item("p1").text,
        "text of p1 and more",
        "so is the append"
    );
    let broke = |key: &str| TurnViolation {
        agent: fresh.agent.clone(),
        turn: 1,
        broke: TurnBreak::ChangedAfterEnd { key: key.into() },
    };
    assert_eq!(committed.turn_violations, [broke("a1"), broke("p1")]);
}

#[test]
fn a_newer_turn_ends_an_unfinished_older_one_and_reports_it() {
    let mut fresh = fresh();
    fresh.commit(vec![Step {
        items: vec![item("p1", 1, 100), item("work", 1, 160)],
        turns: vec![opened(1, 100)],
        ..Default::default()
    }]);
    let committed = fresh.commit(vec![Step {
        items: vec![item("p2", 2, 500)],
        turns: vec![opened(2, 500)],
        ..Default::default()
    }]);
    assert_eq!(
        shapes(&committed.records),
        ["turn 1 1..2 ended", "turn 2 3..0", "p2@3 t2"]
    );
    let older = fresh.turn(1);
    assert_eq!(older.outcome, TurnOutcome::Unspecified as i32);
    assert_eq!(
        older.ended_at_ms,
        Some(160),
        "ended at its newest item's time"
    );
    assert!(
        older.revision < fresh.turn(2).revision,
        "the end is written before the newer record"
    );
    assert_eq!(
        committed.turn_violations,
        [TurnViolation {
            agent: fresh.agent.clone(),
            turn: 1,
            broke: TurnBreak::EndedByNewer { newer: 2 },
        }]
    );
}

#[test]
fn a_step_that_ends_one_turn_and_opens_the_next_files_each_item_under_its_own() {
    let mut fresh = fresh();
    fresh.commit(vec![Step {
        items: vec![item("p1", 1, 1)],
        turns: vec![opened(1, 1)],
        ..Default::default()
    }]);
    // The answer of turn 1, its end, the prompt that opens turn 2 and its
    // open, all in one step.
    let committed = fresh.commit(vec![Step {
        items: vec![item("a1", 1, 2), item("p2", 2, 3), item("w2", 2, 4)],
        turns: vec![ended(1, 1, 2, &["p1"], &["a1"]), opened(2, 3)],
        ..Default::default()
    }]);
    assert_eq!(
        shapes(&committed.records),
        [
            "a1@2 t1",
            "turn 1 1..2 ended",
            "turn 2 3..0",
            "p2@3 t2",
            "w2@4 t2"
        ]
    );
    assert!(committed.turn_violations.is_empty());
}

/// A turn's end is the newest revision of everything the turn holds, in
/// the step that ends it too: its last item and an append to one of its
/// items are filed before the end, and the next turn's first item after.
/// A copy that heard the end then holds the turn's final state.
#[test]
fn a_turns_end_takes_its_revision_after_its_last_item_and_append() {
    let mut fresh = fresh();
    fresh.commit(vec![Step {
        items: vec![item("p1", 1, 1), item("a1", 1, 2)],
        turns: vec![opened(1, 1)],
        ..Default::default()
    }]);
    let committed = fresh.commit(vec![Step {
        items: vec![item("p2", 2, 4)],
        appends: vec![Append {
            key: "a1".into(),
            text: " and more".into(),
            ..Default::default()
        }],
        turns: vec![ended(1, 1, 3, &["p1"], &["a1"]), opened(2, 4)],
        ..Default::default()
    }]);
    assert!(committed.turn_violations.is_empty());
    let revisions: Vec<(String, u64)> = committed
        .records
        .iter()
        .map(|record| match record {
            Record::Item(item) => (item.key.clone(), item.revision),
            Record::Append(append) => (format!("+{}", append.key), append.revision),
            Record::Turn(turn) => (format!("turn {}", turn.id), turn.revision),
            Record::Snapshot(snapshot) => ("snapshot".into(), snapshot.revision),
        })
        .collect();
    let names: Vec<&str> = revisions.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["+a1", "turn 1", "turn 2", "p2"]);
    assert!(
        revisions.windows(2).all(|pair| pair[0].1 < pair[1].1),
        "revisions rise in that order: {revisions:?}"
    );
    assert_eq!(fresh.turn(2).first_order, 3, "the order its prompt took");
}

/// The same end said twice, as a new incarnation says it of a turn its
/// killed predecessor left open and the daemon ended: the first stands.
#[test]
fn an_end_said_again_leaves_the_finished_turn_as_it_was() {
    let mut fresh = fresh();
    fresh.commit(vec![Step {
        items: vec![item("p1", 1, 1), item("a1", 1, 2)],
        turns: vec![ended(1, 1, 2, &["p1"], &["a1"])],
        ..Default::default()
    }]);
    let first = fresh.turn(1);
    let mut again = ended(1, 1, 50, &["p1"], &[]);
    again.outcome = TurnOutcome::Exited as i32;
    let committed = fresh.commit(vec![turns(vec![again])]);
    assert_eq!(shapes(&committed.records), Vec::<String>::new());
    assert_eq!(fresh.turn(1), first);
    assert!(committed.turn_violations.is_empty());
}

#[test]
fn the_report_to_a_parent_takes_its_text_from_the_answer_keys() {
    let mut fresh = fresh();
    let parent = AgentKey::new(PEER, b"parent".as_slice());
    fresh
        .store
        .put_agent(&AgentRow::new(parent.clone(), wire::Kind::Codex, "/p"))
        .unwrap();
    let mut row = fresh.store.agent(&fresh.agent).unwrap().unwrap();
    row.parent = Some(parent.clone());
    fresh.store.put_agent(&row).unwrap();

    let mut failed = ended(3, 1, 4, &["p"], &["a", "b"]);
    failed.outcome = TurnOutcome::Failed as i32;
    fresh.commit(vec![Step {
        items: vec![item("p", 3, 1), item("a", 3, 2), item("b", 3, 3)],
        turns: vec![failed],
        report: Some(TurnReport {
            turn_id: 3,
            last: true,
            waits: false,
            failure: "the model is gone".into(),
        }),
        ..Default::default()
    }]);
    // A report with no record still reaches the parent, so it is not left
    // waiting: no words and no outcome.
    fresh.commit(vec![Step {
        items: vec![item("c", 0, 5)],
        report: Some(TurnReport {
            turn_id: 4,
            last: false,
            waits: false,
            failure: String::new(),
        }),
        ..Default::default()
    }]);
    let report = |turn_id: u64, text: &str, outcome: TurnOutcome, last: bool| Delivery {
        child_id: b"a".to_vec(),
        incarnation: 1,
        turn_id,
        parent: parent.clone(),
        parent_incarnation: 0,
        end: wire::child_report::End::TurnEnded(wire::TurnEnded {
            text: text.into(),
            outcome: outcome as i32,
            last,
            waits: false,
        }),
    };
    assert_eq!(
        fresh.store.deliveries().unwrap(),
        [
            report(
                3,
                "text of a\n\ntext of b\n\nthe model is gone",
                TurnOutcome::Failed,
                true
            ),
            report(4, "", TurnOutcome::Unspecified, false),
        ]
    );
}

/// What a child's process says of a turn's end is what its parent is told.
#[test]
fn a_child_that_waits_for_its_person_says_so_in_its_report() {
    let mut fresh = fresh();
    let mut row = fresh.store.agent(&fresh.agent).unwrap().unwrap();
    row.parent = Some(AgentKey::new(PEER, b"parent".as_slice()));
    fresh.store.put_agent(&row).unwrap();
    for (turn, last, waits) in [(1, false, true), (2, true, false)] {
        fresh.commit(vec![Step {
            items: vec![item(&format!("a{turn}"), turn, 1)],
            turns: vec![ended(turn, 1, 2, &[], &[])],
            report: Some(TurnReport {
                turn_id: turn,
                last,
                waits,
                failure: String::new(),
            }),
            ..Default::default()
        }]);
    }
    let reports = fresh.store.deliveries().unwrap().into_iter();
    let reports = reports.map(|one| match one.end {
        wire::child_report::End::TurnEnded(turn) => (turn.waits, turn.last),
        end => panic!("{end:?}"),
    });
    assert_eq!(reports.collect::<Vec<_>>(), [(true, false), (false, true)]);
}

#[test]
fn a_provider_subagents_turns_are_filed_under_its_own_row() {
    let mut fresh = fresh();
    let sub = own("sub");
    let mut row = AgentRow::new(sub.clone(), wire::Kind::Claude, "/src");
    row.parent = Some(fresh.agent.clone());
    row.native = Some(wire::NativeChild {
        provider_child_id: "task-1".into(),
    });
    fresh.store.put_agent(&row).unwrap();
    let committed = fresh.commit(vec![Step {
        items: vec![item("host", 0, 1)],
        agents: vec![wire::AgentStep {
            agent_id: sub.agent.clone(),
            items: vec![item("task", 1, 1), item("reply", 1, 2)],
            turns: vec![ended(1, 1, 2, &["task"], &["reply"])],
            ..Default::default()
        }],
        ..Default::default()
    }]);
    assert_eq!(shapes(&committed.records), ["host@1 t0"]);
    assert_eq!(committed.subagents.len(), 1);
    assert_eq!(
        shapes(&committed.subagents[0].1),
        ["task@1 t1", "reply@2 t1", "turn 1 1..2 ended"]
    );
    assert!(fresh.store.turn(&fresh.agent, 1).unwrap().is_none());
}

#[test]
fn an_exited_rows_open_turn_ends_exited_with_its_exit_in_the_same_write() {
    let mut fresh = fresh();
    fresh.commit(vec![Step {
        items: vec![item("p1", 1, 10), item("w1", 1, 70)],
        turns: vec![opened(1, 10)],
        ..Default::default()
    }]);
    let next = fresh
        .store
        .agent(&fresh.agent)
        .unwrap()
        .unwrap()
        .next_revision;
    let mut row = fresh.store.agent(&fresh.agent).unwrap().unwrap();
    row.lifecycle = wire::Lifecycle::Exited as i32;
    row.exit_cause = wire::ExitCause::EndedUnexpectedly as i32;
    row.exit_detail = Some("its process was gone".into());
    let exit = row.exit();
    let ended = fresh.store.put_agents(&[row]).unwrap();
    let [(agent, turn)] = &ended[..] else {
        panic!("one turn ended: {ended:?}");
    };
    assert_eq!(agent, &fresh.agent);
    assert_eq!(
        (turn.outcome, turn.ended_at_ms, turn.revision),
        (TurnOutcome::Exited as i32, Some(70), next)
    );
    // The row's end, typed: the store writes no client's body.
    assert_eq!(turn.exit.as_ref(), Some(&exit));
    assert!(turn.body.is_empty());
    assert_eq!(&fresh.turn(1), turn);
    let held = fresh.store.agent(&fresh.agent).unwrap().unwrap();
    assert_eq!(held.lifecycle, wire::Lifecycle::Exited as i32);
    assert_eq!(held.next_revision, next + 1);

    // Written again, nothing is left open to end.
    assert!(fresh.store.put_agents(&[held]).unwrap().is_empty());
}

/// Records a store's turn bodies, as a dump's redaction sees them.
struct Keep(std::cell::RefCell<Vec<String>>);

impl store::redact::Redactor for Keep {
    fn text(&self, _: &str, _: &str, text: &str) -> String {
        text.to_owned()
    }
    fn message(&self, name: &str, bytes: &[u8]) -> Vec<u8> {
        if name != "amux.v1.TurnBody" {
            return bytes.to_vec();
        }
        let body = wire::TurnBody::decode(bytes).unwrap();
        self.0.borrow_mut().push(body.detail);
        wire::TurnBody {
            detail: "redacted".into(),
            duration_ms: None,
        }
        .encode_to_vec()
    }
    fn hash(&self, bytes: &[u8]) -> Vec<u8> {
        bytes.to_vec()
    }
}

#[test]
fn a_dump_redacts_turn_bodies() {
    let mut fresh = fresh();
    let mut failed = ended(1, 1, 2, &["p1"], &[]);
    failed.outcome = TurnOutcome::Failed as i32;
    failed.body = wire::TurnBody {
        detail: "the API said no".into(),
        duration_ms: None,
    }
    .encode_to_vec();
    fresh.commit(vec![Step {
        items: vec![item("p1", 1, 1)],
        turns: vec![failed, opened(2, 3)],
        ..Default::default()
    }]);
    let path = fresh.dir.path().join("store.sqlite");
    let Fresh { store, dir, .. } = fresh;
    drop(store);

    let redactor = Keep(Default::default());
    store::redact::redact_file(&path, &redactor).unwrap();
    assert_eq!(
        *redactor.0.borrow(),
        ["the API said no"],
        "one body to redact"
    );
    let store = Sqlite::open(&path, OWN).unwrap();
    let held = store.turn(&own("a"), 1).unwrap().unwrap();
    assert_eq!(
        wire::TurnBody::decode(held.body.as_slice()).unwrap().detail,
        "redacted"
    );
    assert_eq!(
        held.opened_by,
        ["p1"],
        "keys are kept, as items keep theirs"
    );
    drop(dir);
}

/// The copy another host keeps of agent `a`, with a row and no history.
fn copy(dir: &tempfile::TempDir) -> Sqlite {
    let mut store = Sqlite::open(&dir.path().join("copy.sqlite"), PEER).unwrap();
    store
        .put_agent(&AgentRow::new(own("a"), wire::Kind::Claude, "/src"))
        .unwrap();
    store
}

/// The origin's newest revision of agent `a`.
fn newest(fresh: &Fresh) -> u64 {
    let row = fresh.store.agent(&fresh.agent).unwrap().unwrap();
    row.next_revision - 1
}

fn live(events: Vec<Record>) -> Absorb {
    Absorb::Delta {
        shown: Vec::new(),
        events,
        live: true,
    }
}

#[test]
fn a_copy_takes_turn_records_live_and_is_current_through_them() {
    let mut origin = fresh();
    let dir = tempfile::tempdir().unwrap();
    let mut copy = copy(&dir);
    let agent = origin.agent.clone();
    let mut absorbed = Vec::new();
    for step in [
        Step {
            items: vec![item("p1", 1, 1)],
            turns: vec![opened(1, 1)],
            ..Default::default()
        },
        Step {
            items: vec![item("a1", 1, 2)],
            turns: vec![ended(1, 1, 2, &["p1"], &["a1"])],
            ..Default::default()
        },
    ] {
        let records = origin.commit(vec![step]).records;
        absorbed.extend(copy.absorb(&agent, live(records)).unwrap().stored);
    }
    assert_eq!(
        shapes(&absorbed),
        ["turn 1 1..0", "p1@1 t1", "a1@2 t1", "turn 1 1..2 ended"]
    );
    // The origin's newest revision is the end record's, and the copy's
    // cursor is past it.
    assert_eq!(origin.turn(1).revision, newest(&origin));
    assert_eq!(copy.cursor(&agent).unwrap(), newest(&origin));
    assert_eq!(copy.turn(&agent, 1).unwrap().unwrap(), origin.turn(1));
    assert_eq!(copy.turn_whole(&agent, 1).unwrap(), Some(true));

    // The open record again, arriving late: the end it holds stays.
    let mut stale = opened(1, 1);
    stale.revision = 1;
    let again = copy
        .absorb(&agent, live(vec![Record::Turn(stale)]))
        .unwrap();
    assert!(again.stored.is_empty());
    assert!(copy.turn(&agent, 1).unwrap().unwrap().ended_at_ms.is_some());
}

#[test]
fn a_copy_that_joined_mid_turn_holds_it_as_outline() {
    let mut origin = fresh();
    let dir = tempfile::tempdir().unwrap();
    let mut copy = copy(&dir);
    let agent = origin.agent.clone();
    origin.commit(vec![Step {
        items: vec![item("p1", 1, 1), item("call", 1, 2)],
        turns: vec![opened(1, 1)],
        ..Default::default()
    }]);
    // The copy hears of the turn only from here on.
    let records = origin
        .commit(vec![Step {
            items: vec![item("a1", 1, 3)],
            turns: vec![ended(1, 1, 3, &["p1"], &["a1"])],
            ..Default::default()
        }])
        .records;
    copy.absorb(&agent, live(records)).unwrap();
    assert_eq!(copy.turn_whole(&agent, 1).unwrap(), Some(false));
    assert_eq!(copy.cursor(&agent).unwrap(), newest(&origin));
}

/// A copy away while the turn it followed ended and another began is told
/// only of the new one. The old turn's record would otherwise stay for
/// good: it has no end to say it is finished, and no last item to say it
/// lies below the block.
#[test]
fn a_tail_that_replaces_what_a_copy_holds_takes_the_record_of_a_turn_it_left_running() {
    let mut origin = fresh();
    let dir = tempfile::tempdir().unwrap();
    let mut copy = copy(&dir);
    let agent = origin.agent.clone();
    let joined = |tail, turns| Absorb::Reset {
        tail,
        turns,
        snapshot: wire::Snapshot::default(),
        generation: 1,
        marks: None,
    };
    copy.absorb(&agent, joined(Vec::new(), Vec::new())).unwrap();
    let records = origin
        .commit(vec![Step {
            items: vec![item("p1", 1, 1), item("w1", 1, 2)],
            turns: vec![opened(1, 1)],
            ..Default::default()
        }])
        .records;
    copy.absorb(&agent, live(records)).unwrap();
    assert!(copy.turn(&agent, 1).unwrap().is_some());

    // Away: the first turn ends and the second begins.
    origin.commit(vec![Step {
        items: vec![item("a1", 1, 3)],
        turns: vec![ended(1, 1, 3, &["p1"], &["a1"])],
        ..Default::default()
    }]);
    origin.commit(vec![Step {
        items: vec![item("p2", 2, 4)],
        turns: vec![opened(2, 4)],
        ..Default::default()
    }]);
    let running = store::TurnEntry {
        turn: origin.turn(2),
        shown: Vec::new(),
    };
    copy.absorb(&agent, joined(vec![origin.item("p2")], vec![running]))
        .unwrap();
    assert_eq!(copy.turn(&agent, 1).unwrap(), None);
    assert_eq!(copy.turn(&agent, 2).unwrap(), Some(origin.turn(2)));
    assert_eq!(copy.get(&agent, "w1").unwrap(), None);
}

#[test]
fn a_copy_forgets_its_turns_when_the_origin_numbers_afresh() {
    let mut origin = fresh();
    let dir = tempfile::tempdir().unwrap();
    let mut copy = copy(&dir);
    let agent = origin.agent.clone();
    let records = origin
        .commit(vec![Step {
            items: vec![item("p1", 1, 1)],
            turns: vec![ended(1, 1, 1, &["p1"], &[])],
            ..Default::default()
        }])
        .records;
    copy.absorb(&agent, live(records)).unwrap();
    assert!(copy.turn(&agent, 1).unwrap().is_some());
    copy.absorb(
        &agent,
        Absorb::Reset {
            turns: Vec::new(),
            tail: Vec::new(),
            snapshot: wire::Snapshot::default(),
            generation: 7,
            marks: None,
        },
    )
    .unwrap();
    assert_eq!(copy.turn(&agent, 1).unwrap(), None);
}

/// A turn's end as the interpreter reports it, with how it ended.
fn reported(id: u64, outcome: TurnOutcome) -> Step {
    Step {
        turns: vec![Turn {
            outcome: outcome as i32,
            ..ended(id, 100, 900, &[], &[])
        }],
        report: Some(TurnReport {
            turn_id: id,
            last: false,
            waits: false,
            failure: String::new(),
        }),
        ..Default::default()
    }
}

/// A finished turn is unseen until the person says they saw it or a later
/// one, and saying so of an older one leaves it.
#[test]
fn a_finished_turn_is_unseen_until_it_is_marked_seen() {
    let mut fresh = fresh();
    let agent = fresh.agent.clone();
    let unseen = |store: &Sqlite| store.agent(&agent).unwrap().unwrap().unseen_turn;
    fresh.commit(vec![turns(vec![opened(1, 100)])]);
    assert_eq!(unseen(&fresh.store), 0, "a running turn is no news");
    let committed = fresh.commit(vec![reported(1, TurnOutcome::Completed)]);
    assert_eq!(unseen(&fresh.store), 1);
    assert_eq!(
        committed.listed,
        std::slice::from_ref(&agent),
        "its row is told again"
    );
    let failed = |store: &Sqlite| store.agent(&agent).unwrap().unwrap().unseen_failed;
    assert!(!failed(&fresh.store));
    fresh.commit(vec![reported(2, TurnOutcome::Failed)]);
    assert!(failed(&fresh.store));
    assert!(
        !fresh.store.mark_seen(&agent, 1).unwrap(),
        "the second turn finished while the first was read"
    );
    assert_eq!(unseen(&fresh.store), 2);
    // A registry write, as a rename is, leaves it.
    let mut row = fresh.store.agent(&agent).unwrap().unwrap();
    row.unseen_turn = 0;
    fresh.store.put_agent(&row).unwrap();
    assert_eq!(unseen(&fresh.store), 2);
    assert!(fresh.store.mark_seen(&agent, 2).unwrap());
    assert_eq!(unseen(&fresh.store), 0);
    assert!(!failed(&fresh.store));
    assert!(!fresh.store.mark_seen(&agent, 2).unwrap(), "said twice");
}

/// What somebody stopped is no news to them, nor is a turn that ran no
/// model, and a child's turns are its parent's to read.
#[test]
fn a_turn_that_is_nobodys_news_is_not_unseen() {
    let mut fresh = fresh();
    fresh.commit(vec![
        reported(1, TurnOutcome::Interrupted),
        reported(2, TurnOutcome::Stopped),
        turns(vec![ended(3, 100, 900, &[], &[])]),
    ]);
    let row = fresh.store.agent(&fresh.agent).unwrap().unwrap();
    assert_eq!(row.unseen_turn, 0);
    let mut child = row;
    child.parent = Some(own("lead"));
    fresh.store.put_agent(&child).unwrap();
    fresh.commit(vec![reported(4, TurnOutcome::Completed)]);
    let child = fresh.store.agent(&fresh.agent).unwrap().unwrap();
    assert_eq!(child.unseen_turn, 0);
}

/// A turn its process's end cut short is news, whether the interpreter saw
/// the provider go or the store ends the turn of a process found gone.
#[test]
fn a_turn_its_process_cut_short_is_unseen() {
    let mut fresh = fresh();
    let agent = fresh.agent.clone();
    fresh.commit(vec![turns(vec![Turn {
        outcome: TurnOutcome::Exited as i32,
        ..ended(1, 100, 900, &[], &[])
    }])]);
    let row = fresh.store.agent(&agent).unwrap().unwrap();
    assert_eq!(row.unseen_turn, 1);
    fresh.commit(vec![turns(vec![opened(2, 1_000)])]);
    let mut row = fresh.store.agent(&agent).unwrap().unwrap();
    row.lifecycle = wire::Lifecycle::Exited as i32;
    fresh.store.put_agents(&[row]).unwrap();
    let mut row = fresh.store.agent(&agent).unwrap().unwrap();
    assert_eq!(row.unseen_turn, 2);
    assert!(row.unseen_failed, "cut short is not done");
    // A stop that overran its deadline killed the process: somebody meant it.
    fresh.commit(vec![turns(vec![opened(3, 2_000)])]);
    row.exit_cause = wire::ExitCause::Killed as i32;
    fresh.store.put_agents(&[row]).unwrap();
    let row = fresh.store.agent(&agent).unwrap().unwrap();
    assert_eq!(row.unseen_turn, 2);
}

/// What an agent asks its person for is on its row, and a step that changes
/// that alone has the row told again.
#[test]
fn what_an_agent_asks_its_person_for_has_its_row_told_again() {
    let mut fresh = fresh();
    let agent = fresh.agent.clone();
    let said = |waiting: Vec<wire::ApprovalRequest>| Step {
        snapshot: Some(wire::Snapshot {
            approvals: Some(wire::AgentApprovals {
                waiting,
                ..Default::default()
            }),
            ..Default::default()
        }),
        ..Default::default()
    };
    fresh.commit(vec![said(Vec::new())]);
    let asks = wire::ApprovalRequest::default();
    let committed = fresh.commit(vec![said(vec![asks.clone()])]);
    assert_eq!(committed.listed, std::slice::from_ref(&agent));
    let row = fresh.store.agent(&agent).unwrap().unwrap();
    assert_eq!(row.approvals.unwrap().waiting, std::slice::from_ref(&asks));
    let committed = fresh.commit(vec![said(vec![asks])]);
    assert_eq!(committed.listed, [], "it says the same");
}
