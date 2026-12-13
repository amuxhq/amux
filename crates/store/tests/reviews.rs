//! The reviews' tables: one review per own agent, its rows read whole and
//! written in one transaction, gone with the agent's row.

use std::collections::BTreeSet;

use store::reviews::{Anchor, Comment, Review, ReviewWriter, Round, Taken};
use store::{AgentKey, AgentRow, Sqlite, StoreError};
use wire::{AgentReview, ReviewDefinition, ReviewLine, ReviewLineKind};

const OWN: &[u8] = b"own-host";
const REVIEW: &[u8] = &[0x5e; 16];

fn agent(id: &[u8]) -> AgentKey {
    AgentKey::new(OWN, id.to_vec())
}

fn open(path: &std::path::Path) -> Sqlite {
    Sqlite::open(path, OWN).unwrap()
}

fn with_agent(path: &std::path::Path, id: &[u8]) -> Sqlite {
    let mut store = open(path);
    store
        .put_agent(&AgentRow::new(agent(id), wire::Kind::Codex, "/src"))
        .unwrap();
    store
}

fn taken(commit: &str) -> Taken {
    Taken {
        commit: commit.into(),
        base_commit: format!("base of {commit}"),
        base_name: "main".into(),
        bases: vec![format!("base of {commit}")],
        taken_ms: 5,
        omitted: vec!["big.bin".into(), "assets/huge.png".into()],
        merging: false,
    }
}

fn comment(id: u8, commit: &str, round: Option<u32>) -> Comment {
    Comment {
        id: vec![id; 16],
        anchor: Anchor {
            commit: commit.into(),
            path: "src/lib.rs".into(),
            start: 3,
            end: 4,
        },
        text: format!("comment {id}"),
        snippet: vec![ReviewLine {
            kind: ReviewLineKind::Added as i32,
            new_line: 3,
            text: "fn open() {}".into(),
            ..Default::default()
        }],
        scope: vec![ReviewDefinition {
            name: "open".into(),
            label: "fn open".into(),
            start_line: 3,
            end_line: 4,
            ..Default::default()
        }],
        round,
        revision: 1,
        sent_revision: round.map(|_| 1),
        updated_ms: 9,
    }
}

fn write<T>(
    store: &mut Sqlite,
    id: &[u8],
    write: impl FnOnce(&ReviewWriter<'_>) -> Result<T, StoreError>,
) -> Result<T, StoreError> {
    store.write_review(&agent(id), write)
}

fn begin(store: &mut Sqlite, id: &[u8], review: &[u8]) -> Result<(), StoreError> {
    write(store, id, |w| {
        w.begin(review, "main", "c0ffee", "/src/.git", 1)
    })
}

fn review(store: &Sqlite, id: &[u8]) -> Review {
    store.review(id).unwrap().expect("the agent has a review")
}

/// A review reads back whole as it was written: its base, its snapshots
/// oldest first, its rounds and its comments with their snippets.
#[test]
fn a_review_reads_back_as_written() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = with_agent(&dir.path().join("store.sqlite"), b"agent");
    assert_eq!(store.review(b"agent").unwrap(), None);
    begin(&mut store, b"agent", REVIEW).unwrap();
    write(&mut store, b"agent", |w| {
        w.add_snapshot(REVIEW, &taken("s1"))?;
        w.add_snapshot(REVIEW, &taken("s2"))?;
        w.put_comment(REVIEW, &comment(1, "s1", None))?;
        w.put_comment(REVIEW, &comment(2, "s2", Some(1)))?;
        w.add_round(
            REVIEW,
            &Round {
                n: 1,
                snapshot: "s2".into(),
                base_commit: "base".into(),
                input_id: b"input".to_vec(),
                sent_ms: 7,
            },
        )?;
        w.set_base(REVIEW, "develop")
    })
    .unwrap();
    let read = review(&store, b"agent");
    assert_eq!(read.id, REVIEW);
    assert_eq!(read.agent_id, b"agent");
    assert_eq!(read.base_branch, "develop");
    assert_eq!(
        (read.began_at.as_str(), read.common_dir.as_str()),
        ("c0ffee", "/src/.git")
    );
    assert_eq!(read.snapshots, [taken("s1"), taken("s2")]);
    assert_eq!(read.latest(), Some(&taken("s2")));
    assert_eq!(
        read.comments,
        [comment(1, "s1", None), comment(2, "s2", Some(1))]
    );
    assert_eq!(read.drafts().count(), 1);
    assert_eq!(read.rounds.len(), 1);
    assert_eq!(
        store.latest_snapshots().unwrap(),
        [(b"agent".to_vec(), taken("s2"))]
    );

    // Taken again, a snapshot is the latest once more.
    write(&mut store, b"agent", |w| {
        w.add_snapshot(REVIEW, &taken("s1"))
    })
    .unwrap();
    assert_eq!(review(&store, b"agent").latest(), Some(&taken("s1")));

    // A comment put again is changed in place, keeping its place, and its
    // revision is what was written.
    let mut edited = comment(1, "s1", None);
    edited.text = "said better".into();
    edited.revision = 2;
    write(&mut store, b"agent", |w| w.put_comment(REVIEW, &edited)).unwrap();
    assert_eq!(review(&store, b"agent").comments[0], edited);

    // A snapshot's base is recorded with it, and can be recorded again,
    // named anew; every base it was shown against stays its.
    write(&mut store, b"agent", |w| {
        w.set_snapshot_base(REVIEW, "s2", "picked", "dev")
    })
    .unwrap();
    let read = review(&store, b"agent");
    let s2 = read.snapshot("s2").unwrap();
    assert_eq!(
        (s2.base_commit.as_str(), s2.base_name.as_str()),
        ("picked", "dev")
    );
    assert_eq!(s2.bases, ["base of s2", "picked"]);
    assert_eq!(read.snapshot("s1").unwrap().base_commit, "base of s1");
}

/// Each own agent has one review at most, and a comment id is one
/// comment's wherever it is.
#[test]
fn an_agent_has_one_review() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = with_agent(&dir.path().join("store.sqlite"), b"agent");
    begin(&mut store, b"agent", REVIEW).unwrap();
    assert!(matches!(
        begin(&mut store, b"agent", &[0x6f; 16]),
        Err(StoreError::Sqlite(_))
    ));
    assert_eq!(review(&store, b"agent").id, REVIEW);
    write(&mut store, b"agent", |w| {
        w.put_comment(REVIEW, &comment(1, "s1", None))
    })
    .unwrap();
    write(&mut store, b"agent", |w| {
        assert_eq!(w.comment_owner(&[1; 16])?, Some(REVIEW.to_vec()));
        assert_eq!(w.comment_owner(&[2; 16])?, None);
        Ok(())
    })
    .unwrap();
}

/// A write that fails leaves the review as it was before it began.
#[test]
fn a_failed_write_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = with_agent(&dir.path().join("store.sqlite"), b"agent");
    begin(&mut store, b"agent", REVIEW).unwrap();
    let failed: Result<(), StoreError> = write(&mut store, b"agent", |w| {
        w.put_comment(REVIEW, &comment(1, "s1", None))?;
        w.add_snapshot(REVIEW, &taken("s1"))?;
        Err(StoreError::Corrupt("stopped halfway".into()))
    });
    assert!(failed.is_err());
    let read = review(&store, b"agent");
    assert!(read.comments.is_empty() && read.snapshots.is_empty());
}

/// Drafts are discarded with sent comments left, one comment is deleted
/// by id, and a review removed takes every row with it.
#[test]
fn comments_are_discarded_and_deleted_and_a_review_removed() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = with_agent(&dir.path().join("store.sqlite"), b"agent");
    begin(&mut store, b"agent", REVIEW).unwrap();
    write(&mut store, b"agent", |w| {
        w.put_comment(REVIEW, &comment(1, "s1", None))?;
        w.put_comment(REVIEW, &comment(2, "s1", None))?;
        w.put_comment(REVIEW, &comment(3, "s1", Some(1)))?;
        w.put_comment(REVIEW, &comment(4, "s1", Some(1)))
    })
    .unwrap();
    assert_eq!(
        write(&mut store, b"agent", |w| w.discard_drafts(REVIEW)).unwrap(),
        2
    );
    assert!(write(&mut store, b"agent", |w| w.delete_comment(REVIEW, &[3; 16])).unwrap());
    assert!(!write(&mut store, b"agent", |w| w.delete_comment(REVIEW, &[3; 16])).unwrap());
    assert_eq!(
        review(&store, b"agent").comments,
        [comment(4, "s1", Some(1))]
    );

    write(&mut store, b"agent", |w| {
        w.add_snapshot(REVIEW, &taken("s1"))?;
        w.remove()
    })
    .unwrap();
    assert_eq!(store.review(b"agent").unwrap(), None);
    assert!(store.latest_snapshots().unwrap().is_empty());
    begin(&mut store, b"agent", &[0x6f; 16]).unwrap();
    assert!(
        review(&store, b"agent").comments.is_empty(),
        "a new review starts empty"
    );
}

/// The snapshots a review keeps are those a round or a comment names, and
/// the latest and the one before it; the rest may be forgotten.
#[test]
fn the_kept_snapshots_are_those_named_the_latest_and_the_one_before() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = with_agent(&dir.path().join("store.sqlite"), b"agent");
    begin(&mut store, b"agent", REVIEW).unwrap();
    write(&mut store, b"agent", |w| {
        for commit in ["s1", "s2", "s3", "s4", "s5"] {
            w.add_snapshot(REVIEW, &taken(commit))?;
        }
        w.put_comment(REVIEW, &comment(1, "s2", None))?;
        // A comment on a removed line anchors to a commit of the
        // repository, which is no snapshot.
        w.put_comment(REVIEW, &comment(2, "base", Some(1)))?;
        w.add_round(
            REVIEW,
            &Round {
                n: 1,
                snapshot: "s3".into(),
                base_commit: "base".into(),
                input_id: b"input".to_vec(),
                sent_ms: 7,
            },
        )
    })
    .unwrap();
    let kept = review(&store, b"agent").kept([]);
    // s4 is the one before the latest, which a page opened before s5 was
    // taken may still show.
    let expected: BTreeSet<String> = ["s2", "s3", "s4", "s5"].map(String::from).into();
    assert_eq!(kept, expected);
    // A sent review still waiting in the agent's queue keeps the snapshot
    // it names; a commit no snapshot of the review is, nothing.
    let waiting: BTreeSet<String> = ["s1", "s2", "s3", "s4", "s5"].map(String::from).into();
    assert_eq!(review(&store, b"agent").kept(["s1", "gone"]), waiting);

    write(&mut store, b"agent", |w| w.keep_snapshots(REVIEW, &kept)).unwrap();
    let read = review(&store, b"agent");
    assert_eq!(
        read.snapshots
            .iter()
            .map(|taken| taken.commit.as_str())
            .collect::<Vec<_>>(),
        ["s2", "s3", "s4", "s5"]
    );
    assert_eq!(read.kept([]), expected, "keeping is stable");
}

/// An agent's review goes with its row; another agent's stays.
#[test]
fn a_review_goes_with_its_agents_row() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = with_agent(&dir.path().join("store.sqlite"), b"agent");
    store
        .put_agent(&AgentRow::new(agent(b"other"), wire::Kind::Codex, "/src"))
        .unwrap();
    begin(&mut store, b"agent", REVIEW).unwrap();
    begin(&mut store, b"other", &[0x6f; 16]).unwrap();
    for id in [&b"agent"[..], b"other"] {
        write(&mut store, id, |w| {
            let review = w.review()?.unwrap().id;
            w.add_snapshot(&review, &taken("s1"))?;
            w.put_comment(&review, &comment(id[0], "s1", None))?;
            w.mark_file(&review, "src/lib.rs", Some("b10b"))?;
            w.add_round(
                &review,
                &Round {
                    n: 1,
                    snapshot: "s1".into(),
                    base_commit: "base".into(),
                    input_id: b"input".to_vec(),
                    sent_ms: 7,
                },
            )
        })
        .unwrap();
    }
    store.delete_agent(&agent(b"agent")).unwrap();
    assert_eq!(store.review(b"agent").unwrap(), None);
    let other = review(&store, b"other");
    assert_eq!(
        (
            other.snapshots.len(),
            other.comments.len(),
            other.rounds.len()
        ),
        (1, 1, 1)
    );
    let conn = store.connection();
    for table in [
        "reviews",
        "review_snapshots",
        "review_rounds",
        "review_comments",
        "review_read_files",
    ] {
        let held: i64 = conn
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(held, 1, "{table} holds only the other agent's");
    }
}

/// What a row says of its review is its owner's: an own row's is written
/// with the review and no registry write touches it, and a replica's comes
/// with its row, whose review is never here.
#[test]
fn a_row_says_what_its_owner_wrote_of_the_review() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.sqlite");
    let mut store = with_agent(&path, b"agent");
    let entry = AgentReview {
        drafts: 1,
        counter: 3,
        moved: true,
        review_id: REVIEW.to_vec(),
    };
    let mut replica = AgentRow::new(
        AgentKey::new(b"far-host".to_vec(), b"theirs".to_vec()),
        wire::Kind::Codex,
        "/src",
    );
    replica.review = Some(entry.clone());
    store.put_agent(&replica).unwrap();
    begin(&mut store, b"agent", REVIEW).unwrap();
    write(&mut store, b"agent", |w| w.set_row(Some(&entry))).unwrap();
    assert!(matches!(
        store.write_review(&replica.agent, |_| Ok::<_, StoreError>(())),
        Err(StoreError::NotOwn)
    ));
    let mut own = store.agent(&agent(b"agent")).unwrap().unwrap();
    assert_eq!(own.review, Some(entry.clone()));
    own.review = None;
    own.name = "renamed".into();
    store.put_agent(&own).unwrap();
    drop(store);

    let mut store = open(&path);
    let own = store.agent(&own.agent).unwrap().unwrap();
    assert_eq!(
        (own.name.as_str(), own.review),
        ("renamed", Some(entry.clone()))
    );
    let theirs = store.agent(&replica.agent).unwrap().unwrap();
    assert_eq!(theirs.review, Some(entry));
    replica.review = None;
    store.put_agent(&replica).unwrap();
    let theirs = store.agent(&replica.agent).unwrap().unwrap();
    assert_eq!(theirs.review, None);
    write(&mut store, b"agent", |w| w.set_row(None)).unwrap();
    let own = store.agent(&agent(b"agent")).unwrap().unwrap();
    assert_eq!(own.review, None);
}

/// A file is read at one content: read again at another, it is read there.
#[test]
fn a_file_is_marked_read_at_one_content() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = with_agent(&dir.path().join("store.sqlite"), b"agent");
    begin(&mut store, b"agent", REVIEW).unwrap();
    write(&mut store, b"agent", |w| {
        w.mark_file(REVIEW, "a.rs", Some("one"))?;
        w.mark_file(REVIEW, "gone.rs", Some(""))?;
        w.mark_file(REVIEW, "b.rs", Some("one"))?;
        w.mark_file(REVIEW, "a.rs", Some("two"))?;
        w.mark_file(REVIEW, "b.rs", None)
    })
    .unwrap();
    let read: Vec<_> = review(&store, b"agent").read_files.into_iter().collect();
    assert_eq!(
        read,
        [
            ("a.rs".to_owned(), "two".to_owned()),
            ("gone.rs".to_owned(), String::new())
        ]
    );
}

/// A dump's copy of the store carries no review.
#[test]
fn a_redacted_copy_carries_no_review() {
    struct Keep;
    impl store::redact::Redactor for Keep {
        fn text(&self, _: &str, _: &str, text: &str) -> String {
            text.to_owned()
        }
        fn message(&self, _: &str, bytes: &[u8]) -> Vec<u8> {
            bytes.to_vec()
        }
        fn hash(&self, bytes: &[u8]) -> Vec<u8> {
            bytes.to_vec()
        }
    }
    const WORDS: &str = "the PLANTED words of a comment";
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.sqlite");
    let mut store = with_agent(&path, b"agent");
    begin(&mut store, b"agent", REVIEW).unwrap();
    let mut planted = comment(1, "s1", None);
    planted.text = WORDS.into();
    write(&mut store, b"agent", |w| {
        w.put_comment(REVIEW, &planted)?;
        w.mark_file(REVIEW, WORDS, Some("b10b"))
    })
    .unwrap();
    drop(store);
    store::redact::redact_file(&path, &Keep).unwrap();
    assert_eq!(open(&path).review(b"agent").unwrap(), None);
    let file = std::fs::read(&path).unwrap();
    assert!(
        !file
            .windows(WORDS.len())
            .any(|window| window == WORDS.as_bytes()),
        "the file keeps the comment's words somewhere"
    );
}
