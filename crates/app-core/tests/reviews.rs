//! The review page composed from a review's summary, the bodies fetched for
//! it and the person's choices: authored goldens for each state the page
//! can be in, read as text, and the anchors, chips and sent reviews built
//! beside it.

use std::fmt::Write as _;

use app_core::*;
use ui_format::*;
use wire::{
    AgentReview, ReviewAnchor as WireAnchor, ReviewComment, ReviewComparedLines, ReviewDefinition,
    ReviewDefinitionKind, ReviewFileDiff, ReviewHunk, ReviewLine, ReviewLineKind, ReviewLineRange,
    ReviewOutlineEntry as WireOutlineEntry, ReviewPlacement, ReviewRound, ReviewRun as WireRun,
    ReviewSide, ReviewSummary, ReviewTokenKind, SentReview, SentReviewComment, review_placement,
};

const SNAPSHOT: &str = "s2";
const BASE: &str = "b0";
const LAST_ROUND: &str = "s1";

fn line(kind: ReviewLineKind, old: u32, new: u32, text: &str) -> ReviewLine {
    ReviewLine {
        kind: kind as i32,
        old_line: old,
        new_line: new,
        text: text.into(),
        runs: Vec::new(),
    }
}

fn context(old: u32, new: u32, text: &str) -> ReviewLine {
    line(ReviewLineKind::Context, old, new, text)
}

fn added(new: u32, text: &str) -> ReviewLine {
    line(ReviewLineKind::Added, 0, new, text)
}

fn removed(old: u32, text: &str) -> ReviewLine {
    line(ReviewLineKind::Removed, old, 0, text)
}

fn def(
    kind: ReviewDefinitionKind,
    label: &str,
    start: u32,
    end: u32,
    parent: Option<u32>,
) -> ReviewDefinition {
    ReviewDefinition {
        kind: kind as i32,
        name: label.rsplit(' ').next().unwrap_or_default().into(),
        label: label.into(),
        start_line: start,
        end_line: end,
        parent,
        side: ReviewSide::Snapshot as i32,
    }
}

fn impl_store() -> ReviewDefinition {
    def(ReviewDefinitionKind::Impl, "impl Store", 5, 90, None)
}

fn fn_open() -> ReviewDefinition {
    def(ReviewDefinitionKind::Method, "fn open", 30, 48, Some(0))
}

fn fn_close() -> ReviewDefinition {
    def(ReviewDefinitionKind::Method, "fn close", 66, 75, Some(0))
}

fn changed(path: &str, status: wire::FileStatus, added: u32, removed: u32) -> wire::ChangedFile {
    wire::ChangedFile {
        path: path.into(),
        status: status as i32,
        added,
        removed,
        language: if path.ends_with(".rs") {
            "rust".into()
        } else {
            String::new()
        },
        ..Default::default()
    }
}

fn flagged(mut file: wire::ChangedFile, flag: wire::FileFlag) -> wire::ChangedFile {
    file.flags.push(flag as i32);
    file
}

fn range(start: u32, end: u32) -> ReviewLineRange {
    ReviewLineRange { start, end }
}

enum At {
    Lines(u32, u32),
    /// On removed lines of the comment's own commit.
    Compared(u32, u32),
    File,
    Outdated,
}

fn comment(
    id: &str,
    commit: &str,
    path: &str,
    lines: (u32, u32),
    text: &str,
    round: Option<u32>,
    at: At,
) -> ReviewComment {
    ReviewComment {
        id: id.as_bytes().to_vec(),
        anchor: Some(WireAnchor {
            commit: commit.into(),
            path: path.into(),
            lines: Some(range(lines.0, lines.1)),
        }),
        text: text.into(),
        snippet: Vec::new(),
        scope: Vec::new(),
        round,
        placement: Some(ReviewPlacement {
            at: Some(match at {
                At::Lines(start, end) => review_placement::At::Lines(range(start, end)),
                At::Compared(start, end) => review_placement::At::Compared(ReviewComparedLines {
                    commit: commit.into(),
                    lines: Some(range(start, end)),
                }),
                At::File => review_placement::At::File(wire::Empty {}),
                At::Outdated => review_placement::At::Outdated(wire::Empty {}),
            }),
            changed_near: false,
            path: path.into(),
        }),
        revision: 1,
        sent_revision: round.map(|_| 1),
    }
}

/// The store's change against the base: an edit to `fn open` and a line
/// added to `fn close`.
fn store_all() -> ReviewFileDiff {
    let mut opened = removed(41, "        let file = open(&path)?;");
    opened.runs = vec![
        run(ReviewTokenKind::Plain, 8),
        run(ReviewTokenKind::Keyword, 3),
    ];
    let mut flagged = added(41, "        let file = open_with_flags(&path, flags)?;");
    flagged.runs = vec![
        run(ReviewTokenKind::Plain, 8),
        run(ReviewTokenKind::Keyword, 3),
    ];
    ReviewFileDiff {
        path: "src/store.rs".into(),
        hunks: vec![
            ReviewHunk {
                old_start: 40,
                new_start: 40,
                lines: vec![
                    context(40, 40, "    pub fn open(path: &Path) -> Store {"),
                    opened,
                    flagged,
                    added(42, "        log::debug!(\"opened\");"),
                    context(42, 43, "        Store { file }"),
                    context(43, 44, "    }"),
                    context(44, 45, ""),
                    context(45, 46, "    /// Closes the store."),
                ],
            },
            store_close(68),
        ],
        outline: vec![
            touched(impl_store(), 3, 1),
            touched(fn_open(), 2, 1),
            touched(fn_close(), 1, 0),
        ],
        definitions: vec![impl_store(), fn_open(), fn_close()],
        lines: 300,
        context: Vec::new(),
    }
}

/// The hunk adding a line to `fn close`.
fn store_close(old_start: u32) -> ReviewHunk {
    ReviewHunk {
        old_start,
        new_start: 70,
        lines: vec![
            context(old_start, 70, "    pub fn close(self) {"),
            added(71, "        self.file.sync_all();"),
            context(old_start + 1, 72, "        drop(self.file);"),
            context(old_start + 2, 73, "    }"),
            context(old_start + 3, 74, ""),
        ],
    }
}

fn touched(definition: ReviewDefinition, added: u32, removed: u32) -> WireOutlineEntry {
    WireOutlineEntry {
        definition: Some(definition),
        added,
        removed,
    }
}

fn run(kind: ReviewTokenKind, len: u32) -> WireRun {
    WireRun {
        kind: kind as i32,
        len,
    }
}

fn created() -> ReviewFileDiff {
    ReviewFileDiff {
        path: "src/new.rs".into(),
        hunks: vec![ReviewHunk {
            old_start: 0,
            new_start: 1,
            lines: vec![added(1, "//! New."), added(2, "pub fn new() {}")],
        }],
        lines: 2,
        ..ReviewFileDiff::default()
    }
}

fn files() -> Vec<wire::ChangedFile> {
    vec![
        changed("src/store.rs", wire::FileStatus::Changed, 3, 1),
        changed("src/new.rs", wire::FileStatus::Created, 2, 0),
        flagged(
            changed("Cargo.lock", wire::FileStatus::Changed, 40, 12),
            wire::FileFlag::Lockfile,
        ),
        wire::ChangedFile {
            binary: true,
            ..changed("assets/logo.png", wire::FileStatus::Changed, 0, 0)
        },
        flagged(
            changed("vendor/zlib.c", wire::FileStatus::Changed, 9, 9),
            wire::FileFlag::Vendored,
        ),
        flagged(
            changed("src/schema.rs", wire::FileStatus::Changed, 900, 0),
            wire::FileFlag::Generated,
        ),
        flagged(
            changed("data/big.json", wire::FileStatus::Changed, 1, 1),
            wire::FileFlag::Large,
        ),
    ]
}

fn summary() -> ReviewSummary {
    ReviewSummary {
        id: b"review".to_vec(),
        base_branch: "main".into(),
        base_commit: BASE.into(),
        snapshot: SNAPSHOT.into(),
        files: files(),
        objects: "/agents/a/review/objects".into(),
        root: "/work/repo".into(),
        ..Default::default()
    }
}

/// The first look: drafts on an added line, a removed line and the
/// whole file.
fn first_look() -> ReviewSummary {
    ReviewSummary {
        comments: vec![
            comment(
                "d1",
                SNAPSHOT,
                "src/store.rs",
                (41, 41),
                "Why the flags?",
                None,
                At::Lines(41, 41),
            ),
            comment(
                "d2",
                BASE,
                "src/store.rs",
                (41, 41),
                "This read the path twice.",
                None,
                At::Compared(41, 41),
            ),
            comment(
                "d3",
                SNAPSHOT,
                "src/store.rs",
                (0, 0),
                "Split this file.",
                None,
                At::File,
            ),
        ],
        ..summary()
    }
}

fn snippet() -> Vec<ReviewLine> {
    vec![
        context(9, 9, "    fn ready(&self) -> bool {"),
        removed(10, "        self.open"),
        added(10, "        self.open && !self.closing"),
    ]
}

/// The second look: a round sent on the last snapshot, the agent changed
/// `fn close` since.
fn second_look() -> ReviewSummary {
    let mut near = comment(
        "r3",
        LAST_ROUND,
        "src/store.rs",
        (10, 10),
        "Is ready still right?",
        Some(1),
        At::Lines(10, 10),
    );
    near.placement.as_mut().unwrap().changed_near = true;
    near.snippet = snippet();
    near.scope = vec![
        impl_store(),
        def(ReviewDefinitionKind::Method, "fn ready", 9, 12, Some(0)),
    ];
    let mut outdated = comment(
        "r2",
        LAST_ROUND,
        "src/store.rs",
        (41, 41),
        "Don't log the path.",
        Some(1),
        At::Outdated,
    );
    outdated.snippet = vec![added(41, "        log::debug!(\"{path:?}\");")];
    let mut readme = comment(
        "r4",
        LAST_ROUND,
        "README.md",
        (3, 3),
        "Mention the flags.",
        Some(1),
        At::Lines(3, 3),
    );
    readme.snippet = vec![context(3, 3, "Opens a store.")];
    let mut gone = comment(
        "r5",
        LAST_ROUND,
        "old/gone.rs",
        (1, 1),
        "Is this used?",
        Some(1),
        At::Outdated,
    );
    gone.snippet = vec![context(1, 1, "pub fn gone() {}")];
    let mut files = files();
    files.push(changed("README.md", wire::FileStatus::Changed, 2, 0));
    ReviewSummary {
        rounds: vec![ReviewRound {
            snapshot: LAST_ROUND.into(),
            base_commit: BASE.into(),
            input_id: b"the last round's prompt".to_vec(),
        }],
        since_last: vec![changed("src/store.rs", wire::FileStatus::Changed, 1, 0)],
        comments: vec![
            comment(
                "r1",
                LAST_ROUND,
                "src/store.rs",
                (70, 70),
                "Sync before drop.",
                Some(1),
                At::Lines(72, 72),
            ),
            outdated,
            near,
            readme,
            gone,
        ],
        files,
        ..summary()
    }
}

fn store_since_last() -> ReviewFileDiff {
    ReviewFileDiff {
        path: "src/store.rs".into(),
        hunks: vec![store_close(70)],
        outline: vec![touched(impl_store(), 1, 0), touched(fn_close(), 1, 0)],
        definitions: vec![impl_store(), fn_open(), fn_close()],
        lines: 300,
        context: Vec::new(),
    }
}

/// The page as text: its header, banners and rows, one to a line. A
/// line's changed words are in brackets.
fn render(page: &ReviewPage) -> String {
    let mut out = String::new();
    match &page.header {
        Some(header) => {
            let views: Vec<String> = header
                .views
                .iter()
                .map(|tab| format!("{:?} {}", tab.view, tab.files))
                .collect();
            writeln!(
                out,
                "header base {} at {} snapshot {} view {:?} against {} views [{}] rounds {} files {} read {} +{} -{} drafts {} sent {} discard {} start-over {}",
                header.base_branch,
                header.base_commit,
                header.snapshot,
                header.view,
                header.compared_with,
                views.join(", "),
                header.rounds,
                header.files,
                header.read,
                header.added,
                header.removed,
                header.drafts,
                header.sent,
                header.discard_drafts,
                header.start_over,
            )
            .unwrap();
        }
        None => writeln!(out, "header none opening {}", page.opening).unwrap(),
    }
    writeln!(out, "banners {:?}", page.banners).unwrap();
    writeln!(out, "empty {:?} fetch {:?}", page.empty, page.to_fetch).unwrap();
    for row in &page.rows {
        writeln!(out, "  {}", row_text(&row.of)).unwrap();
    }
    out
}

fn row_text(row: &ReviewRowOf) -> String {
    match row {
        ReviewRowOf::File(head) => {
            let outline: Vec<String> = head
                .outline
                .iter()
                .map(|entry| {
                    format!(
                        "{}{} +{} -{} at {}",
                        entry.scope.join(" › "),
                        if entry.gone { " gone" } else { "" },
                        entry.added,
                        entry.removed,
                        entry.target
                    )
                })
                .collect();
            format!(
                "file {} {:?} +{} -{}{}{}{}{} flags {:?}{}{} comments {}{}",
                head.path,
                head.status,
                head.added,
                head.removed,
                if head.binary { " binary" } else { "" },
                if head.folded { " folded" } else { "" },
                if head.read { " read" } else { "" },
                if head.opened { " opened" } else { "" },
                head.flags,
                if head.changed_since_last {
                    " changed-since"
                } else {
                    ""
                },
                if head.in_change {
                    ""
                } else {
                    " outside-the-change"
                },
                head.comments,
                if outline.is_empty() {
                    String::new()
                } else {
                    format!(" outline [{}]", outline.join(", "))
                }
            )
        }
        ReviewRowOf::Comment(comment) => {
            let mut text = format!(
                "    comment {} {:?} {:?}{}{} scope {:?} {:?}",
                String::from_utf8_lossy(&comment.id),
                comment.state,
                comment.at,
                if comment.changed_near {
                    " changed-near"
                } else {
                    ""
                },
                if comment.folded { " folded" } else { "" },
                comment.scope,
                comment.text,
            );
            for line in &comment.snippet {
                write!(text, "\n      snippet {}", code(line)).unwrap();
            }
            text
        }
        ReviewRowOf::Line(line) => code(line),
        ReviewRowOf::Break(hidden) => {
            let mut text = format!("break {}", hidden.hidden);
            if !hidden.scope.is_empty() {
                write!(text, " in {}", hidden.scope.join(" › ")).unwrap();
            }
            let mut offer = |name: &str, lines: &Option<ReviewLines>| {
                if let Some(ReviewLines { start, end, hold }) = lines {
                    write!(text, ", {name} {start}-{end} holding {hold}").unwrap();
                }
            };
            offer("all", &hidden.all);
            let whole = hidden.whole.as_ref();
            let name = whole.map(|whole| format!("whole {:?} of {}", whole.of, whole.count));
            offer(
                &name.unwrap_or_default(),
                &whole.map(|whole| whole.lines.clone()),
            );
            offer("up", &hidden.up);
            offer("down", &hidden.down);
            if hidden.loading {
                text.push_str(", loading");
            }
            text
        }
        ReviewRowOf::Loading { path } => format!("loading {path}"),
        ReviewRowOf::NoLines { path, why } => format!("no lines {path} {why:?}"),
    }
}

fn code(line: &ReviewCodeLine) -> String {
    let sign = match line.kind {
        LineKind::Context => ' ',
        LineKind::Added => '+',
        LineKind::Removed => '-',
    };
    let number = |n: Option<u32>| n.map_or("    ".into(), |n| format!("{n:>4}"));
    let mut text = String::new();
    for (piece, _, changed) in line.run_slices() {
        if changed {
            write!(text, "[{piece}]").unwrap();
        } else {
            text.push_str(piece);
        }
    }
    format!(
        "{sign} {} {} |{}{}{}",
        number(line.old_line),
        number(line.new_line),
        text,
        if line.commented { "   ◆" } else { "" },
        if line.extra { "   (more)" } else { "" }
    )
}

fn page(summary: &ReviewSummary, files: &[ReviewFileDiff], state: &ReviewPageState) -> ReviewPage {
    review_page(Some(summary), files, &[], state)
}

fn row_of(page: &ReviewPage, matches: impl Fn(&ReviewRowOf) -> bool) -> usize {
    page.rows
        .iter()
        .position(|row| matches(&row.of))
        .expect("the row is on the page")
}

fn line_at(
    page: &ReviewPage,
    path: &str,
    kind: LineKind,
    old: Option<u32>,
    new: Option<u32>,
) -> usize {
    row_of(page, |row| {
        matches!(row, ReviewRowOf::Line(line)
            if line.path == path && line.kind == kind && line.old_line == old && line.new_line == new)
    })
}

/// Every state of the page, in one golden.
#[test]
fn review_page_goldens() {
    let mut out = String::new();
    let mut case = |title: &str, page: ReviewPage| {
        let mut keys = std::collections::HashSet::new();
        for row in &page.rows {
            assert!(
                keys.insert(row.key.clone()),
                "{title}: key {} twice",
                row.key
            );
        }
        writeln!(out, "## {title}\n{}", render(&page)).unwrap();
    };
    let none = ReviewPageState::default();

    case(
        "first look: drafts on an added line, a removed line and the whole file; flagged files folded; changed words",
        page(&first_look(), &[store_all(), created()], &none),
    );

    let mut asked = ReviewPageState::default();
    let top = ReviewContextAsk {
        path: "src/store.rs".into(),
        commit: SNAPSHOT.into(),
        start: 30,
        end: 39,
    };
    let past_the_end = ReviewContextAsk {
        path: "src/store.rs".into(),
        commit: SNAPSHOT.into(),
        start: 75,
        end: 75,
    };
    let waiting = ReviewContextAsk {
        path: "src/store.rs".into(),
        commit: SNAPSHOT.into(),
        start: 47,
        end: 48,
    };
    asked.asked = vec![top.clone(), past_the_end.clone(), waiting];
    let answers = vec![
        (
            top,
            (30..=39)
                .map(|n| context(n, n, &format!("    // line {n}")))
                .collect(),
        ),
        (past_the_end, vec![context(75, 75, "}")]),
    ];
    let mut with_comment = first_look();
    with_comment.comments = vec![comment(
        "d4",
        SNAPSHOT,
        "src/store.rs",
        (33, 34),
        "Say why.",
        None,
        At::Lines(33, 34),
    )];
    case(
        "lines opened: the top to fn open's start, the end of fn close, some still on their way, a comment on opened lines",
        review_page(Some(&with_comment), &[store_all()], &answers, &asked),
    );

    // A file whose change only removes a method: the hunk's scope is the
    // compared commit's, ten lines on from the snapshot's above it, and the
    // hunk reaches the file's end. A comment written on the file before it
    // was renamed sits where the host placed it.
    let mut removing = summary();
    removing.files = vec![wire::ChangedFile {
        old_path: Some("src/old_gone.rs".into()),
        ..changed("src/gone.rs", wire::FileStatus::Renamed, 0, 3)
    }];
    let mut renamed = comment(
        "d6",
        SNAPSHOT,
        "src/old_gone.rs",
        (41, 41),
        "Keep the closing brace's comment.",
        None,
        At::Lines(41, 41),
    );
    renamed.placement.as_mut().unwrap().path = "src/gone.rs".into();
    removing.comments = vec![renamed];
    let mut gone_method = def(ReviewDefinitionKind::Method, "fn gone", 47, 53, None);
    gone_method.side = ReviewSide::Compared as i32;
    let only_removed = ReviewFileDiff {
        path: "src/gone.rs".into(),
        hunks: vec![ReviewHunk {
            old_start: 50,
            new_start: 40,
            lines: vec![
                context(50, 40, "    }"),
                removed(51, "    fn gone() {"),
                removed(52, "        todo!()"),
                removed(53, "    }"),
                context(54, 41, "}"),
            ],
        }],
        outline: vec![touched(gone_method, 0, 3)],
        lines: 41,
        ..ReviewFileDiff::default()
    };
    case(
        "a hunk that only removes, to the end of the file, and a comment seated by its placed path",
        page(&removing, &[only_removed], &none),
    );

    case(
        "since your last review: placed, outdated, changed near, a file unchanged since, one outside the change",
        page(&second_look(), &[store_since_last()], &none),
    );

    let mut opened = ReviewPageState::default();
    opened.toggle_comment(b"r2");
    case(
        "since your last review with the outdated comment opened",
        page(&second_look(), &[store_since_last()], &opened),
    );

    let all = ReviewPageState {
        view: Some(ReviewView::All),
        ..ReviewPageState::default()
    };
    case(
        "all changes, one switch away on the second look",
        page(&second_look(), &[store_all(), created()], &all),
    );

    let round_gone = ReviewPageState {
        notices: vec![ReviewNotice::RoundGone],
        ..ReviewPageState::default()
    };
    case(
        "a round whose commits are gone: since your last review from the comments' snippets",
        page(&second_look(), &[], &round_gone),
    );

    let mut stale = first_look();
    stale.stale = true;
    stale.snapshot = LAST_ROUND.into();
    for comment in &mut stale.comments {
        if let Some(anchor) = &mut comment.anchor
            && anchor.commit == SNAPSHOT
        {
            anchor.commit = LAST_ROUND.into();
        }
    }
    case(
        "drafts on an old snapshot: changed since you started, refresh",
        page(&stale, &[], &none),
    );

    let mut refreshed = first_look();
    refreshed.moved_drafts = 2;
    let mut moved = comment(
        "d5",
        SNAPSHOT,
        "src/store.rs",
        (41, 41),
        "Was on an edited line.",
        None,
        At::File,
    );
    moved.snippet = vec![added(41, "        let file = open(&path)?;")];
    refreshed.comments.push(moved);
    case(
        "refreshed: two drafts moved, the edited one now on its file",
        page(&refreshed, &[], &none),
    );

    let moved_since = ReviewPageState {
        notices: vec![ReviewNotice::Moved],
        ..ReviewPageState::default()
    };
    case(
        "no drafts, the agent changed code since",
        page(&summary(), &[], &moved_since),
    );

    let mut merging = summary();
    merging.merge_in_progress = true;
    case("a merge under way", page(&merging, &[], &none));

    let empty = ReviewSummary {
        files: Vec::new(),
        ..summary()
    };
    case("nothing left to review", page(&empty, &[], &none));

    let mut quiet = second_look();
    quiet.since_last.clear();
    quiet.comments.clear();
    case(
        "nothing changed since your last review",
        page(&quiet, &[], &none),
    );

    case("opening", review_page(None, &[], &[], &none));
    let not_a_repository = ReviewPageState {
        notices: vec![ReviewNotice::NotARepository],
        ..ReviewPageState::default()
    };
    case(
        "not a repository",
        review_page(None, &[], &[], &not_a_repository),
    );
    let unreachable = ReviewPageState {
        notices: vec![
            ReviewNotice::SnapshotFailed {
                message: "a file vanished while it was read".into(),
            },
            ReviewNotice::Unreachable,
        ],
        ..ReviewPageState::default()
    };
    case(
        "a snapshot that failed and a host gone: what was loaded still reads",
        page(&first_look(), &[store_all()], &unreachable),
    );

    let folds = [
        ("Cargo.lock", false),
        ("data/big.json", false),
        ("src/schema.rs", false),
        ("src/new.rs", true),
    ];
    let folded = ReviewPageState {
        folds: folds.map(|(path, fold)| (path.to_owned(), fold)).into(),
        ..ReviewPageState::default()
    };
    case(
        "a lock file, a large and a generated file opened, an ordinary file folded, which still needs its body for the map",
        page(&summary(), &[], &folded),
    );

    let mut reading = first_look();
    reading.read_files = vec!["src/new.rs".into(), "src/store.rs".into()];
    let one_open = ReviewPageState {
        folds: [("src/new.rs".to_owned(), false)].into(),
        ..ReviewPageState::default()
    };
    case(
        "two files read, one of them opened again: the folded one still says what it touches",
        page(&reading, &[store_all(), created()], &one_open),
    );

    let path = source_tree::crate_dir!().join("tests/goldens/reviews.golden");
    if std::env::var("UI_VIEW_UPDATE_GOLDENS").as_deref() == Ok("1") {
        std::fs::write(&path, &out).unwrap();
        return;
    }
    match std::fs::read_to_string(&path) {
        Ok(golden) if golden == out => {}
        _ => panic!(
            "{} differs; rerun with UI_VIEW_UPDATE_GOLDENS=1 and review\n{out}",
            path.display()
        ),
    }
}

/// The agent undoing its own change since the last round: a line put back
/// and a file it made and then deleted. All changes lists neither, yet since
/// your last review lists, counts, fetches and shows both from that
/// comparison's own list.
#[test]
fn an_undo_since_the_last_round_is_listed_fetched_and_shown() {
    let summary = ReviewSummary {
        files: Vec::new(),
        rounds: vec![ReviewRound {
            snapshot: LAST_ROUND.into(),
            base_commit: BASE.into(),
            input_id: b"the last round's prompt".to_vec(),
        }],
        since_last: vec![
            changed("made.txt", wire::FileStatus::Deleted, 0, 1),
            changed("notes.txt", wire::FileStatus::Changed, 1, 1),
        ],
        comments: Vec::new(),
        ..summary()
    };
    let none = ReviewPageState::default();
    let opened = page(&summary, &[], &none);
    let header = opened.header.as_ref().unwrap();
    assert_eq!(header.view, ReviewView::SinceLast);
    assert_eq!(
        (header.files, header.added, header.removed),
        (2, 1, 2),
        "counted from since-last's own list"
    );
    assert_eq!(
        header
            .views
            .iter()
            .map(|tab| (tab.view, tab.files))
            .collect::<Vec<_>>(),
        [(ReviewView::All, 0), (ReviewView::SinceLast, 2)]
    );
    assert_eq!(opened.empty, None, "something changed since");
    assert_eq!(opened.to_fetch, ["made.txt", "notes.txt"]);
    let heads: Vec<(&str, FileStatus, u32, u32, bool)> = opened
        .rows
        .iter()
        .filter_map(|row| match &row.of {
            ReviewRowOf::File(head) => Some((
                head.path.as_str(),
                head.status,
                head.added,
                head.removed,
                head.changed_since_last,
            )),
            _ => None,
        })
        .collect();
    assert_eq!(
        heads,
        [
            ("made.txt", FileStatus::Deleted, 0, 1, true),
            ("notes.txt", FileStatus::Modified, 1, 1, true),
        ]
    );

    let bodies = [
        ReviewFileDiff {
            path: "made.txt".into(),
            hunks: vec![ReviewHunk {
                old_start: 1,
                new_start: 0,
                lines: vec![removed(1, "made")],
            }],
            ..ReviewFileDiff::default()
        },
        ReviewFileDiff {
            path: "notes.txt".into(),
            hunks: vec![ReviewHunk {
                old_start: 1,
                new_start: 1,
                lines: vec![
                    context(1, 1, "one"),
                    context(2, 2, "two"),
                    removed(3, "three"),
                    added(3, "line 3"),
                ],
            }],
            lines: 3,
            ..ReviewFileDiff::default()
        },
    ];
    let shown = page(&summary, &bodies, &none);
    assert!(shown.to_fetch.is_empty(), "{:?}", shown.to_fetch);
    let lines: Vec<(&str, &str)> = shown
        .rows
        .iter()
        .filter_map(|row| match &row.of {
            ReviewRowOf::Line(line) => Some((line.path.as_str(), line.text.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(
        lines,
        [
            ("made.txt", "made"),
            ("notes.txt", "one"),
            ("notes.txt", "two"),
            ("notes.txt", "three"),
            ("notes.txt", "line 3")
        ]
    );
    // All changes lists nothing, and says so.
    let all = page(
        &summary,
        &[],
        &ReviewPageState {
            view: Some(ReviewView::All),
            ..ReviewPageState::default()
        },
    );
    assert_eq!(all.empty, Some(ReviewEmpty::Nothing));
}

/// A removed line of a renamed file is a line of the compared commit,
/// where the file has its old name: its anchor names that path, and the
/// host places it in the file as the snapshot names it.
#[test]
fn a_removed_line_of_a_renamed_file_anchors_on_its_old_path() {
    let mut summary = summary();
    summary.files = vec![wire::ChangedFile {
        old_path: Some("src/old.rs".into()),
        ..changed("src/new.rs", wire::FileStatus::Renamed, 1, 1)
    }];
    summary.comments.clear();
    let diff = ReviewFileDiff {
        path: "src/new.rs".into(),
        hunks: vec![ReviewHunk {
            old_start: 1,
            new_start: 1,
            lines: vec![
                context(1, 1, "//! Old."),
                context(2, 2, ""),
                context(3, 3, "fn kept() {}"),
                removed(4, "fn gone() {}"),
                added(4, "fn made() {}"),
            ],
        }],
        lines: 4,
        ..ReviewFileDiff::default()
    };
    let page = page(&summary, &[diff], &ReviewPageState::default());
    let gone = line_at(&page, "src/new.rs", LineKind::Removed, Some(4), None);
    let made = line_at(&page, "src/new.rs", LineKind::Added, None, Some(4));
    assert_eq!(
        anchor(&page, gone, gone),
        Some(ReviewAnchor {
            commit: BASE.into(),
            path: "src/old.rs".into(),
            start: 4,
            end: 4,
        }),
        "the compared commit's line, in the file as that commit names it"
    );
    assert_eq!(
        anchor(&page, made, made).map(|anchor| anchor.path),
        Some("src/new.rs".into()),
        "the snapshot's line, in the file as the snapshot names it"
    );
}

#[test]
fn a_selection_anchors_to_the_commit_its_lines_belong_to() {
    let page = page(
        &first_look(),
        &[store_all(), created()],
        &ReviewPageState::default(),
    );
    let path = "src/store.rs";
    let on = |commit: &str, start, end| ReviewAnchor {
        commit: commit.into(),
        path: path.into(),
        start,
        end,
    };
    let context_line = line_at(&page, path, LineKind::Context, Some(40), Some(40));
    let added_line = line_at(&page, path, LineKind::Added, None, Some(41));
    let removed_line = line_at(&page, path, LineKind::Removed, Some(41), None);
    let below = line_at(&page, path, LineKind::Context, Some(42), Some(43));
    assert_eq!(
        anchor(&page, context_line, context_line),
        Some(on(SNAPSHOT, 40, 40))
    );
    assert_eq!(
        anchor(&page, added_line, added_line),
        Some(on(SNAPSHOT, 41, 41))
    );
    assert_eq!(
        anchor(&page, removed_line, removed_line),
        Some(on(BASE, 41, 41)),
        "a removed line is the compared commit's"
    );
    assert_eq!(
        anchor(&page, below, context_line),
        Some(on(SNAPSHOT, 40, 43)),
        "a range across a removed line takes the snapshot's lines in it, in either order"
    );
    let head = row_of(
        &page,
        |row| matches!(row, ReviewRowOf::File(head) if head.path == path),
    );
    assert_eq!(
        anchor(&page, head, head),
        Some(on(SNAPSHOT, 0, 0)),
        "a head alone is the whole file"
    );
    let other = line_at(&page, "src/new.rs", LineKind::Added, None, Some(1));
    assert_eq!(
        anchor(&page, context_line, other),
        None,
        "a selection across files"
    );
    assert_eq!(
        anchor(&page, head, other),
        None,
        "from one file's head into another"
    );
    let hidden = row_of(&page, |row| matches!(row, ReviewRowOf::Break(_)));
    assert_eq!(anchor(&page, hidden, hidden), None, "no line selected");
    assert_eq!(
        anchor(&page, context_line, context_line).unwrap().to_wire(),
        WireAnchor {
            commit: SNAPSHOT.into(),
            path: path.into(),
            lines: Some(range(40, 40)),
        }
    );

    // Lines read for more context are the snapshot's.
    let ask = ReviewContextAsk {
        path: path.into(),
        commit: SNAPSHOT.into(),
        start: 30,
        end: 39,
    };
    let state = ReviewPageState {
        asked: vec![ask.clone()],
        ..ReviewPageState::default()
    };
    let answers = vec![(ask, vec![context(36, 36, "    /// Opens it.")])];
    let page = review_page(Some(&first_look()), &[store_all()], &answers, &state);
    let extra = line_at(&page, path, LineKind::Context, Some(36), Some(36));
    assert_eq!(anchor(&page, extra, extra), Some(on(SNAPSHOT, 36, 36)));

    // In since your last review a removed line is the last round's.
    let mut since = second_look();
    since.comments.clear();
    let mut diff = store_since_last();
    diff.hunks[0]
        .lines
        .insert(1, removed(71, "        self.file.flush();"));
    let page = review_page(Some(&since), &[diff], &[], &ReviewPageState::default());
    let gone = line_at(&page, path, LineKind::Removed, Some(71), None);
    assert_eq!(anchor(&page, gone, gone), Some(on(LAST_ROUND, 71, 71)));
}

#[test]
fn highlighting_runs_arrive_with_the_lines_and_split_at_changed_words() {
    let page = page(&first_look(), &[store_all()], &ReviewPageState::default());
    let at = line_at(&page, "src/store.rs", LineKind::Added, None, Some(41));
    let ReviewRowOf::Line(line) = &page.rows[at].of else {
        unreachable!()
    };
    let runs = line.run_slices();
    assert_eq!(
        runs,
        [
            ("        ", TokenKind::Plain, false),
            ("let", TokenKind::Keyword, false),
            (" file = ", TokenKind::Plain, false),
            ("open_with_flags", TokenKind::Plain, true),
            ("(&path", TokenKind::Plain, false),
            (", flags", TokenKind::Plain, true),
            (")?;", TokenKind::Plain, false),
        ]
    );
    assert_eq!(
        runs.iter().map(|(text, _, _)| *text).collect::<String>(),
        line.text,
        "the runs cover the text"
    );
}

#[test]
fn runs_that_overrun_or_cut_a_character_are_cut_at_the_next_one() {
    let mut summary = first_look();
    summary.comments.clear();
    let mut diff = store_all();
    diff.hunks.truncate(1);
    let mut line = added(41, "é = 1");
    // "é" is two bytes; a run of one ends inside it.
    line.runs = vec![
        run(ReviewTokenKind::Keyword, 1),
        run(ReviewTokenKind::Number, 400),
    ];
    diff.hunks[0].lines = vec![line];
    let page = page(&summary, &[diff], &ReviewPageState::default());
    let at = line_at(&page, "src/store.rs", LineKind::Added, None, Some(41));
    let ReviewRowOf::Line(line) = &page.rows[at].of else {
        unreachable!()
    };
    let runs: Vec<(&str, TokenKind)> = line
        .run_slices()
        .into_iter()
        .map(|(text, kind, _)| (text, kind))
        .collect();
    assert_eq!(
        runs,
        [("é", TokenKind::Keyword), (" = 1", TokenKind::Number)]
    );
}

#[test]
fn changed_words_mark_an_edit_and_leave_a_line_with_no_partner() {
    let lines = [
        (LineKind::Removed, "let file = open(&path)?;"),
        (
            LineKind::Added,
            "let file = open_with_flags(&path, flags)?;",
        ),
        (LineKind::Added, "log::debug!(\"opened\");"),
    ];
    let spans = changed_words(&lines);
    let marked = |at: usize| -> Vec<&str> {
        spans[at]
            .iter()
            .map(|span| &lines[at].1[span.clone()])
            .collect()
    };
    assert_eq!(marked(0), ["open"]);
    assert_eq!(marked(1), ["open_with_flags", ", flags"]);
    assert!(
        spans[2].is_empty(),
        "a line with no partner carries no marks"
    );
}

#[test]
fn the_chip_comes_from_the_agents_row() {
    let mut agent = wire::Agent::default();
    assert_eq!(review_chip(&agent), None, "no review");
    agent.review = Some(AgentReview {
        drafts: 0,
        counter: 4,
        moved: false,
        review_id: b"review".to_vec(),
    });
    assert_eq!(review_chip(&agent), None, "a review with nothing to send");
    agent.review = Some(AgentReview {
        drafts: 3,
        counter: 5,
        moved: true,
        review_id: b"review".to_vec(),
    });
    assert_eq!(
        review_chip(&agent),
        Some(ReviewChip {
            comments: 3,
            moved: true,
        })
    );
}

#[test]
fn a_text_attachment_with_the_entry_draws_as_a_sent_review() {
    let text = wire::attachment::Of::Text(wire::InlineText {
        name: "review".into(),
        text: "src/store.rs:41\nWhy the flags?".into(),
    });
    let mut attachment = wire::Attachment {
        of: Some(text),
        ..Default::default()
    };
    assert!(matches!(
        AttachmentView::of(&attachment, b"the prompt"),
        AttachmentView::Text { .. }
    ));
    attachment.review = Some(SentReview {
        review_id: b"review".to_vec(),
        round: 2,
        snapshot: SNAPSHOT.into(),
        base_commit: BASE.into(),
        comments: vec![
            SentReviewComment {
                id: b"d1".to_vec(),
                revision: 1,
                anchor: None,
            },
            SentReviewComment {
                id: b"d3".to_vec(),
                revision: 2,
                anchor: None,
            },
        ],
    });
    // The chip names the input that held it, by which its round is found.
    assert_eq!(
        segments(
            PLACEHOLDER.to_string().as_str(),
            &[attachment],
            b"the prompt"
        ),
        [Segment::Attachment(AttachmentView::SentReview {
            comments: 2,
            review: SentReviewRef {
                review_id: b"review".to_vec().into(),
                round: 2,
                input_id: b"the prompt".to_vec().into(),
            },
            text: "src/store.rs:41\nWhy the flags?".into(),
        })]
    );
}

#[test]
fn the_page_and_its_state_cross_as_json() {
    let mut state = ReviewPageState {
        view: Some(ReviewView::SinceLast),
        notices: vec![ReviewNotice::Moved],
        ..ReviewPageState::default()
    };
    state.folds.insert("Cargo.lock".into(), false);
    let json = serde_json::to_string(&state).unwrap();
    assert_eq!(
        serde_json::from_str::<ReviewPageState>(&json).unwrap(),
        state
    );
    let page = page(&second_look(), &[store_since_last()], &state);
    let value = serde_json::to_value(&page).unwrap();
    assert_eq!(value["header"]["view"], "SinceLast");
    assert!(value["rows"][0]["of"]["File"]["path"].is_string());
}

#[test]
fn toggling_a_comment_flips_and_flips_back() {
    let mut state = ReviewPageState::default();
    state.toggle_comment(b"c");
    assert_eq!(state.opened_comments, [b"c"]);
    state.toggle_comment(b"c");
    assert_eq!(state, ReviewPageState::default());
}

/// A file of `lines` lines, each changed line in `changed` with three lines
/// either side, holding `definitions`.
fn long_file(lines: u32, changed: &[u32], definitions: Vec<ReviewDefinition>) -> ReviewFileDiff {
    // How many lines were added above `line`.
    let before = |line: u32| changed.iter().filter(|at| **at < line).count() as u32;
    let hunks = changed.iter().map(|at| {
        let lines: Vec<ReviewLine> = (at - 3..=at + 3)
            .map(|n| match n == *at {
                true => added(n, "changed"),
                false => context(n - before(n), n, "kept"),
            })
            .collect();
        ReviewHunk {
            old_start: at - 3 - before(at - 3),
            new_start: at - 3,
            lines,
        }
    });
    ReviewFileDiff {
        path: "src/store.rs".into(),
        hunks: hunks.collect(),
        definitions,
        lines,
        ..ReviewFileDiff::default()
    }
}

/// The page's breaks once `pressed` ranges were asked for in turn, and all
/// but the last `waiting` of them came.
fn breaks(diff: &ReviewFileDiff, pressed: &[(u32, u32)], waiting: usize) -> Vec<ReviewBreak> {
    let mut asked: Vec<ReviewContextAsk> = Vec::new();
    for (start, end) in pressed {
        let (start, end) = lines_to_show(diff, &asked, *start, *end);
        asked.push(ReviewContextAsk {
            path: diff.path.clone(),
            commit: SNAPSHOT.into(),
            start,
            end,
        });
    }
    let answers: Vec<_> = asked[..asked.len() - waiting]
        .iter()
        .map(|ask| {
            let lines = (ask.start..=ask.end).map(|n| context(n, n, "kept"));
            (ask.clone(), lines.collect())
        })
        .collect();
    let state = ReviewPageState {
        asked,
        ..ReviewPageState::default()
    };
    let page = review_page(
        Some(&summary()),
        std::slice::from_ref(diff),
        &answers,
        &state,
    );
    let on_page = |key: &str| page.rows.iter().any(|row| row.key == key);
    let found: Vec<ReviewBreak> = page
        .rows
        .iter()
        .filter_map(|row| match &row.of {
            ReviewRowOf::Break(hidden) if hidden.path == diff.path => Some(hidden.clone()),
            _ => None,
        })
        .collect();
    for hidden in &found {
        let whole = hidden.whole.as_ref().map(|whole| &whole.lines);
        for lines in [&hidden.all, &hidden.up, &hidden.down]
            .into_iter()
            .flatten()
            .chain(whole)
        {
            assert!(on_page(&lines.hold), "{} is a row", lines.hold);
        }
    }
    found
}

fn span(lines: &Option<ReviewLines>) -> Option<(u32, u32)> {
    lines.as_ref().map(|lines| (lines.start, lines.end))
}

fn whole(hidden: &ReviewBreak) -> Option<(ReviewWholeOf, u32, u32)> {
    let whole = hidden.whole.as_ref()?;
    Some((whole.of, whole.lines.start, whole.lines.end))
}

#[test]
fn a_break_reads_on_by_twenty_lines_and_stops_at_the_functions_edge() {
    let method = |label, start, end| def(ReviewDefinitionKind::Method, label, start, end, Some(0));
    let diff = long_file(
        400,
        &[100, 300],
        vec![
            def(ReviewDefinitionKind::Impl, "impl Store", 10, 390, None),
            method("fn near", 85, 110),
            method("fn far", 200, 350),
        ],
    );
    let found = breaks(&diff, &[], 0);
    let [top, middle, end] = &found[..] else {
        panic!("three breaks: {found:#?}");
    };
    // At the top there is no code above to read on from, and the function
    // below starts eleven lines up.
    assert_eq!((top.hidden, span(&top.down)), (96, None));
    assert_eq!(span(&top.up), Some((85, 96)));
    assert_eq!(top.scope, ["impl Store", "fn near"]);
    // In the middle each side reads on into its own function.
    assert_eq!(span(&middle.down), Some((104, 110)));
    assert_eq!(span(&middle.up), Some((277, 296)));
    assert_eq!(middle.scope, ["impl Store", "fn far"]);
    // At the end there is no code below.
    assert_eq!((end.hidden, span(&end.up)), (97, None));
    assert_eq!(span(&end.down), Some((304, 323)));
    assert_eq!(end.scope, ["impl Store", "fn far"]);

    // The code beside a press is what stays put: the code below a break for
    // what reads up to it, the code above for what reads down from it.
    let hold = |lines: &Option<ReviewLines>| lines.as_ref().unwrap().hold.clone();
    assert_eq!(hold(&middle.up), "l/src/store.rs/296/297");
    assert_eq!(hold(&middle.down), "l/src/store.rs/102/103");
    assert_eq!(
        middle.whole.as_ref().unwrap().lines.hold,
        hold(&middle.up),
        "the function is the one below"
    );
    assert_eq!(end.whole.as_ref().unwrap().lines.hold, hold(&end.down));

    // With its function's start on the page, a break has nothing to name.
    let read = breaks(&diff, &[(85, 96)], 0);
    assert!(read[0].scope.is_empty());
    assert_eq!(span(&read[0].up), Some((65, 84)));
}

#[test]
fn a_whole_function_is_offered_up_to_four_hundred_lines() {
    let offered = |kind, start, end| {
        let diff = long_file(2_000, &[1_000], vec![def(kind, "it", start, end, None)]);
        whole(&breaks(&diff, &[], 0)[0])
    };
    use ReviewDefinitionKind as Kind;
    assert_eq!(
        offered(Kind::Function, 700, 1_099),
        Some((ReviewWholeOf::Function, 700, 1_099))
    );
    assert_eq!(offered(Kind::Function, 700, 1_100), None, "401 lines");
    assert_eq!(
        offered(Kind::Struct, 900, 1_100),
        Some((ReviewWholeOf::Type, 900, 1_100))
    );
    assert_eq!(
        offered(Kind::Constant, 900, 1_100),
        Some((ReviewWholeOf::Value, 900, 1_100))
    );
    for holder in [Kind::Impl, Kind::Module] {
        assert_eq!(offered(holder, 900, 1_100), None, "{holder:?}");
    }
    assert_eq!(
        offered(Kind::Function, 998, 1_100),
        None,
        "its start is on the page already"
    );
}

#[test]
fn a_break_of_twenty_lines_opens_whole() {
    let found = |next: u32| breaks(&long_file(200, &[60, next], Vec::new()), &[], 0)[1].clone();
    let short = found(87);
    assert_eq!((short.hidden, span(&short.all)), (20, Some((64, 83))));
    assert_eq!(
        (&short.up, &short.down, &short.whole),
        (&None, &None, &None)
    );
    let longer = found(88);
    assert_eq!((longer.hidden, &longer.all), (21, &None));
    assert!(longer.up.is_some() && longer.down.is_some());
    assert!(longer.scope.is_empty(), "the count says enough");
}

#[test]
fn what_is_opened_never_leaves_fewer_than_ten_lines_hidden() {
    let diff = long_file(200, &[60, 100], Vec::new());
    // 64 to 96 is hidden: 33 lines.
    assert_eq!(breaks(&diff, &[], 0)[1].hidden, 33);
    let after = |pressed: &[(u32, u32)], waiting| -> Vec<(u32, bool)> {
        breaks(&diff, pressed, waiting)
            .iter()
            .map(|hidden| (hidden.hidden, hidden.loading))
            .collect()
    };
    let (top, end) = ((56, false), (97, false));
    assert_eq!(after(&[(64, 83)], 0), [top, (13, false), end]);
    // Reading twenty from one end and the rest is too little to hide.
    assert_eq!(after(&[(64, 88)], 0), [top, end], "eight would stay");
    assert_eq!(after(&[(72, 96)], 0), [top, end], "eight would stay");
    assert_eq!(after(&[(74, 80)], 0), [top, (10, false), (16, false), end]);
    // Both ends pressed before either came.
    assert_eq!(after(&[(64, 76), (84, 96)], 0), [top, end]);
    assert_eq!(after(&[(64, 83)], 1), [top, (33, true), end]);
    // The file's own ends count too.
    assert_eq!(after(&[(8, 56)], 0), [(33, false), end]);
    assert_eq!(after(&[(104, 195)], 0), [top, (33, false)]);
}

/// Opening lines says the file was opened, and letting go of what was asked
/// shows only its changes again.
#[test]
fn only_the_changes_show_again_once_nothing_is_asked() {
    let diff = long_file(200, &[60], Vec::new());
    let ask = ReviewContextAsk {
        path: diff.path.clone(),
        commit: SNAPSHOT.into(),
        start: 37,
        end: 56,
    };
    let answers = vec![(ask.clone(), vec![context(37, 37, "kept")])];
    let mut state = ReviewPageState {
        asked: vec![ask],
        ..ReviewPageState::default()
    };
    let opened = |state: &ReviewPageState| {
        let page = review_page(
            Some(&summary()),
            std::slice::from_ref(&diff),
            &answers,
            state,
        );
        let ReviewRowOf::File(head) = &page.rows[0].of else {
            unreachable!()
        };
        (
            head.opened,
            page.rows
                .iter()
                .filter(|row| matches!(&row.of, ReviewRowOf::Line(line) if line.extra))
                .count(),
        )
    };
    assert_eq!(opened(&state), (true, 1));
    state.asked.clear();
    assert_eq!(opened(&state), (false, 0));
}

#[test]
fn every_line_says_where_it_sits() {
    let page = page(&first_look(), &[store_all()], &ReviewPageState::default());
    let head = row_of(
        &page,
        |row| matches!(row, ReviewRowOf::File(head) if head.path == "src/store.rs"),
    );
    let ReviewRowOf::File(head) = &page.rows[head].of else {
        unreachable!()
    };
    let at = |kind, old, new| {
        let row = line_at(&page, "src/store.rs", kind, old, new);
        let ReviewRowOf::Line(line) = &page.rows[row].of else {
            unreachable!()
        };
        line.scope
            .map(|at| head.scopes[at as usize].labels.join(" › "))
    };
    let open = Some("impl Store › fn open".to_owned());
    assert_eq!(at(LineKind::Added, None, Some(41)), open);
    assert_eq!(
        at(LineKind::Removed, Some(41), None),
        open,
        "a removed line sits where the next line does"
    );
    assert_eq!(
        at(LineKind::Context, Some(71), Some(74)),
        Some("impl Store › fn close".into())
    );
}

#[test]
fn a_search_finds_files_definitions_and_changed_lines() {
    let summary = first_look();
    let files = [store_all(), created()].map(std::sync::Arc::new);
    let mut composer = ReviewPageComposer::new();
    composer.read(
        Some(&summary),
        |_| files.to_vec(),
        &[],
        &ReviewPageState::default(),
    );
    let find = |words: &str| composer.find(words, files.iter().map(|file| &**file));
    let text = |runs: &[FoundRun]| -> String {
        runs.iter()
            .map(|run| match run.lit {
                true => format!("[{}]", run.text),
                false => run.text.clone(),
            })
            .collect()
    };

    let open = find("open");
    assert!(open.files.is_empty());
    let names: Vec<String> = open
        .definitions
        .iter()
        .map(|found| format!("{} {} {}", found.word, text(&found.name), found.target))
        .collect();
    assert_eq!(names, ["fn [open] l/src/store.rs/41/0"]);
    let lines: Vec<String> = open
        .lines
        .iter()
        .map(|found| {
            format!(
                "{}{}",
                if found.added { '+' } else { '-' },
                text(&found.text)
            )
        })
        .collect();
    assert_eq!(
        lines,
        [
            "-let file = [open](&path)?;",
            "+let file = [open]_with_flags(&path, flags)?;",
            "+log::debug!(\"[open]ed\");",
        ],
        "context lines are not the change"
    );
    assert_eq!(open.count, 3);

    let store = find("src/st");
    assert_eq!(text(&store.files[0].name), "[st]ore.rs");
    assert_eq!((store.files[0].added, store.files[0].removed), (3, 1));
    assert_eq!(find("PATH").count, 0, "capitals match as typed");
    assert_eq!(find("o").count, 0, "one letter is in every line");
    assert_eq!(find(" "), ReviewFound::default());
}

#[test]
fn a_comment_leaves_every_row_but_its_own_lines_the_same_one() {
    let mut summary = first_look();
    let files = [store_all(), created()].map(std::sync::Arc::new);
    let mut composer = ReviewPageComposer::new();
    let mut rows = |summary: &ReviewSummary| {
        let state = ReviewPageState::default();
        composer.compose(Some(summary), |_| files.to_vec(), &[], &state);
        let rows = composer.files().flat_map(|(_, rows)| rows.to_vec());
        rows.collect::<Vec<_>>()
    };
    summary.comments.clear();
    let before = rows(&summary);
    summary.comments = first_look().comments;
    let after = rows(&summary);
    let new = after.iter().filter(|row| {
        let same = |was| std::sync::Arc::ptr_eq(row, was);
        !before.iter().any(same)
    });
    for row in new {
        let its_own = match &row.of {
            ReviewRowOf::Line(line) => line.commented,
            ReviewRowOf::File(_) | ReviewRowOf::Comment(_) => true,
            _ => false,
        };
        assert!(its_own, "{} was made anew", row.key);
    }
}
