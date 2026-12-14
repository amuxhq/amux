//! Review and Files as their stories and tests show them: each open in a
//! chat, at full size or beside it.

use std::sync::Arc;

use crossterm::event::{KeyCode, KeyEvent};
use ui_view::{
    FileLink, FileMarks, FilesDelta, FilesFound, Folders, FoundRun, FoundText, FoundTextLine,
    LinesChanged, Listed, MarkedLines, Names,
};

use super::{ChatScene, chat_overview};
use crate::chat::review::{Fetched, Page};

/// A terminal with room for a tool and its list, or a tool beside the chat.
pub(super) const SIZE: (u16, u16) = (140, 36);

const BASE: &str = "b0c1d2e3f4a5b6c7d8e9f0a1b2c3d4e5f6a7b8c9";
const ROUND: &str = "4f2a9c1e7b3d5f6a8c0e2b4d6f8a0c2e4b6d8f0a";
const SNAPSHOT: &str = "9e8d7c6b5a4f3e2d1c0b9a8f7e6d5c4b3a2f1e0d";
/// The prompt whose taking closed the review's one round.
const ROUND_INPUT: &[u8] = b"the round's prompt";

/// Each scene a golden holds, by name.
pub(super) fn scenes() -> Vec<(&'static str, &'static str, ChatScene)> {
    vec![
        (
            "review_first_look",
            "Review at full size on a first look: the page and, at its right, the files changed with what is read of them. Two separate changes to one file with the lines hidden between them, the store's head naming the function being read, a draft under its line and the comment editor open on another.",
            reviewing(review_first_look()),
        ),
        (
            "review_since_last",
            "Review's next look, on what changed since the last review: the one file changed since, a sent comment off the lines shown with its saved code, an outdated one folded, and a draft on the new line.",
            reviewing(review_since_last()),
        ),
        (
            "review_drafts_stale",
            "Review held on its drafts' snapshot after the agent changed code: the banner offering to refresh, which moves the drafts.",
            reviewing(review_drafts_stale()),
        ),
        (
            "review_offer",
            "The lines hidden between two changes with the cursor on them: the keys that show a few more at either end, the whole function and the whole file.",
            reviewing(review_offer()),
        ),
        (
            "review_map",
            "Review's files searched for a word: the files whose names hold it, the functions changed, and the lines of the changes it is on.",
            reviewing(review_search()),
        ),
        (
            "review_beside",
            "Review beside the chat, where one of the page and its files shows at a time.",
            review_beside(),
        ),
        (
            "review_empty",
            "Review with nothing left to review.",
            reviewing(review_empty()),
        ),
        (
            "files_tree",
            "Files beside the chat: the folder's tree with a folder open, what the agent changed marked with its lines added and removed, and what git ignores dim.",
            files_tree(),
        ),
        (
            "files_file",
            "A file the agent named open beside the chat: where it is and the function being read, then its code coloured and numbered, a long line wrapped under its own indentation, the agent's changed lines marked at the numbers, and the two lines the agent named tinted.",
            files_file(),
        ),
        (
            "files_full",
            "Files at full size with a search typed: the file being read, and at its right the files whose names match and the lines that hold the words.",
            files_full(),
        ),
        (
            "files_offline",
            "Files for an agent whose device cannot be reached.",
            files_offline(),
        ),
        (
            "files_refused",
            "Files in a home folder: one macOS keeps until its person allows it, one the account may not read, one still being read, an empty one, and a name longer than the list is wide.",
            files_refused(),
        ),
    ]
}

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, crossterm::event::KeyModifiers::NONE)
}

/// A chat with nothing beside it.
fn chat() -> ChatScene {
    let mut scene = chat_overview();
    scene.view.pane_open = false;
    scene
}

/// `page` at full size over a chat.
pub fn reviewing(page: Page) -> ChatScene {
    let mut scene = chat();
    scene.view.open_review_page(None);
    scene.view.review_page = Some(page);
    scene
}

/// The first look beside the chat.
pub fn review_beside() -> ChatScene {
    let mut page = scene_of(first_look(), files_all(), Vec::new());
    page.show_file("src/store.rs", None);
    let mut scene = reviewing(page);
    let theme = crate::theme::Theme::default();
    scene.view.key(&scene.state, key(KeyCode::Char('f')), theme);
    scene
}

// --- the review page --------------------------------------------------------

/// Rust's runs, roughly as the host's highlighter colours them.
fn rust_runs(text: &str) -> Vec<wire::ReviewRun> {
    use wire::{ReviewRun, ReviewTokenKind as T};
    const KEYWORDS: &[&str] = &[
        "let", "fn", "pub", "mut", "impl", "struct", "use", "return", "if", "Self",
    ];
    let mut out: Vec<ReviewRun> = Vec::new();
    let mut push = |kind: T, len: usize| match out.last_mut() {
        Some(last) if last.kind == kind as i32 => last.len += len as u32,
        _ => out.push(ReviewRun {
            kind: kind as i32,
            len: len as u32,
        }),
    };
    let bytes = text.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        let c = bytes[at];
        if c == b'"' {
            let end = text[at + 1..]
                .find('"')
                .map_or(bytes.len(), |end| at + end + 2);
            push(T::String, end - at);
            at = end;
        } else if text[at..].starts_with("//") {
            push(T::Comment, bytes.len() - at);
            at = bytes.len();
        } else if c.is_ascii_alphabetic() || c == b'_' {
            let end = text[at..]
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .map_or(bytes.len(), |end| at + end);
            let word = &text[at..end];
            let kind = if KEYWORDS.contains(&word) {
                T::Keyword
            } else if word == "self" {
                T::Receiver
            } else if text[end..].starts_with('(') || text[end..].starts_with("!(") {
                T::Function
            } else if word.starts_with(|c: char| c.is_ascii_uppercase()) {
                T::Type
            } else if text[end..].starts_with("::") {
                T::Module
            } else if text[..at].ends_with('.') || text[end..].starts_with(": ") {
                T::Property
            } else {
                T::Variable
            };
            push(kind, end - at);
            at = end;
        } else if c.is_ascii_digit() {
            push(T::Number, 1);
            at += 1;
        } else {
            let kind = match c {
                b' ' => T::Plain,
                b'&' | b'=' | b'?' | b'!' | b'+' | b'-' | b'*' | b'<' | b'>' => T::Operator,
                _ => T::Punctuation,
            };
            push(kind, 1);
            at += 1;
        }
    }
    out
}

fn review_line(kind: wire::ReviewLineKind, old: u32, new: u32, text: &str) -> wire::ReviewLine {
    wire::ReviewLine {
        kind: kind as i32,
        old_line: old,
        new_line: new,
        text: text.into(),
        runs: rust_runs(text),
    }
}

fn kept(old: u32, new: u32, text: &str) -> wire::ReviewLine {
    review_line(wire::ReviewLineKind::Context, old, new, text)
}

fn put(new: u32, text: &str) -> wire::ReviewLine {
    review_line(wire::ReviewLineKind::Added, 0, new, text)
}

fn cut(old: u32, text: &str) -> wire::ReviewLine {
    review_line(wire::ReviewLineKind::Removed, old, 0, text)
}

fn definition(
    kind: wire::ReviewDefinitionKind,
    label: &str,
    lines: (u32, u32),
    parent: Option<u32>,
) -> wire::ReviewDefinition {
    wire::ReviewDefinition {
        kind: kind as i32,
        name: label.rsplit(' ').next().unwrap_or_default().into(),
        label: label.into(),
        start_line: lines.0,
        end_line: lines.1,
        parent,
        side: wire::ReviewSide::Snapshot as i32,
    }
}

/// `impl Store`, `fn open` and `fn close` of `src/store.rs`.
fn store_definitions() -> Vec<wire::ReviewDefinition> {
    use wire::ReviewDefinitionKind as K;
    vec![
        definition(K::Impl, "impl Store", (12, 96), None),
        definition(K::Method, "fn open", (38, 44), Some(0)),
        definition(K::Method, "fn close", (69, 74), Some(0)),
    ]
}

/// The definitions a change touches, each with its lines added and removed.
fn outline(
    definitions: &[wire::ReviewDefinition],
    counts: &[(u32, u32)],
) -> Vec<wire::ReviewOutlineEntry> {
    definitions
        .iter()
        .zip(counts)
        .map(|(definition, &(added, removed))| wire::ReviewOutlineEntry {
            definition: Some(definition.clone()),
            added,
            removed,
        })
        .collect()
}

/// The hunk of `fn close`, as `ended` leaves its new line.
fn close_hunk(old_start: u32, ended: &str) -> wire::ReviewHunk {
    wire::ReviewHunk {
        old_start,
        new_start: 69,
        lines: vec![
            kept(old_start, 69, "    /// Ends the store's use of its file."),
            kept(
                old_start + 1,
                70,
                "    pub fn close(self) -> io::Result<()> {",
            ),
            put(71, ended),
            kept(old_start + 2, 72, "        drop(self.file);"),
            kept(old_start + 3, 73, "        Ok(())"),
            kept(old_start + 4, 74, "    }"),
        ],
    }
}

/// Every change since the base: an edit to `fn open` of the store and one to
/// `fn close`, and a new file of flags.
fn files_all() -> Vec<wire::ReviewFileDiff> {
    use wire::{ReviewFileDiff, ReviewHunk};
    let store = store_definitions();
    let flags = vec![definition(
        wire::ReviewDefinitionKind::Struct,
        "struct Flags",
        (1, 6),
        None,
    )];
    vec![
        ReviewFileDiff {
            path: "src/store.rs".into(),
            hunks: vec![
                ReviewHunk {
                    old_start: 38,
                    new_start: 38,
                    lines: vec![
                        kept(38, 38, "    /// Opens the store under `path`."),
                        kept(
                            39,
                            39,
                            "    pub fn open(path: &Path, flags: Flags) -> io::Result<Store> {",
                        ),
                        kept(40, 40, "        let path = path.join(\"store\");"),
                        cut(41, "        let file = File::open(&path)?;"),
                        put(41, "        let file = open_with_flags(&path, flags)?;"),
                        put(42, "        log::debug!(\"opened {}\", path.display());"),
                        kept(42, 43, "        Ok(Store { file, flags })"),
                        kept(43, 44, "    }"),
                    ],
                },
                close_hunk(68, "        self.file.sync_all()?;"),
            ],
            outline: outline(&store, &[(3, 1), (2, 1), (1, 0)]),
            definitions: store,
            lines: 120,
            context: Vec::new(),
        },
        ReviewFileDiff {
            path: "src/flags.rs".into(),
            hunks: vec![ReviewHunk {
                old_start: 0,
                new_start: 1,
                lines: vec![
                    put(1, "/// How a store opens its file."),
                    put(2, "#[derive(Clone, Copy, Debug, Default)]"),
                    put(3, "pub struct Flags {"),
                    put(4, "    pub read_only: bool,"),
                    put(5, "    pub create: bool,"),
                    put(6, "}"),
                ],
            }],
            outline: outline(&flags, &[(6, 0)]),
            definitions: flags,
            lines: 6,
            context: Vec::new(),
        },
    ]
}

fn changed_file(
    path: &str,
    status: wire::FileStatus,
    added: u32,
    removed: u32,
    flags: &[wire::FileFlag],
) -> wire::ChangedFile {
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
        flags: flags.iter().map(|flag| *flag as i32).collect(),
        ..Default::default()
    }
}

/// A comment on `lines` of `src/store.rs` in `commit`, placed where `at`
/// says, sent in `round` or a draft.
fn store_comment(
    id: &str,
    commit: &str,
    lines: (u32, u32),
    words: &str,
    round: Option<u32>,
    at: wire::review_placement::At,
) -> wire::ReviewComment {
    use wire::{ReviewAnchor, ReviewComment, ReviewLineRange, ReviewPlacement};
    ReviewComment {
        id: id.as_bytes().to_vec(),
        anchor: Some(ReviewAnchor {
            commit: commit.into(),
            path: "src/store.rs".into(),
            lines: Some(ReviewLineRange {
                start: lines.0,
                end: lines.1,
            }),
        }),
        text: words.into(),
        snippet: Vec::new(),
        scope: Vec::new(),
        round,
        placement: Some(ReviewPlacement {
            at: Some(at),
            changed_near: false,
            path: "src/store.rs".into(),
        }),
        revision: 1,
        sent_revision: round.map(|_| 1),
    }
}

fn placed_on(start: u32, end: u32) -> wire::review_placement::At {
    wire::review_placement::At::Lines(wire::ReviewLineRange { start, end })
}

/// The summary of a first look: three files changed since `main`, and a
/// draft on the store's new call.
fn first_look() -> wire::ReviewSummary {
    use wire::{FileFlag, FileStatus};
    wire::ReviewSummary {
        id: b"review".to_vec(),
        base_branch: "main".into(),
        base_commit: BASE.into(),
        snapshot: SNAPSHOT.into(),
        files: vec![
            changed_file(
                "Cargo.lock",
                FileStatus::Changed,
                12,
                4,
                &[FileFlag::Lockfile],
            ),
            changed_file("src/flags.rs", FileStatus::Created, 6, 0, &[]),
            changed_file("src/store.rs", FileStatus::Changed, 3, 1, &[]),
        ],
        comments: vec![store_comment(
            "draft-open",
            SNAPSHOT,
            (41, 41),
            "Keep File::open for read-only stores: open_with_flags creates the file.",
            None,
            placed_on(41, 41),
        )],
        objects: "/srv/amux/.amux/review/objects".into(),
        root: "/srv/amux".into(),
        ..Default::default()
    }
}

/// A page over `summary` with `all` and `since_last` fetched.
fn scene_of(
    summary: wire::ReviewSummary,
    all: Vec<wire::ReviewFileDiff>,
    since_last: Vec<wire::ReviewFileDiff>,
) -> Page {
    let by_path = |files: Vec<wire::ReviewFileDiff>| {
        files
            .into_iter()
            .map(|file| (file.path.clone(), Arc::new(file)))
            .collect()
    };
    let mut page = Page::new();
    page.update(Fetched {
        summary: Some(Arc::new(summary)),
        all: by_path(all),
        since_last: by_path(since_last),
        context: Vec::new(),
    });
    page
}

/// The first look with the code changed since and `context` read: what a
/// page showing it is given.
pub fn first_look_with(
    context: Vec<(ui_view::ReviewContextAsk, Vec<wire::ReviewLine>)>,
) -> Fetched {
    let files = files_all().into_iter();
    Fetched {
        summary: Some(Arc::new(wire::ReviewSummary {
            stale: true,
            ..first_look()
        })),
        all: files
            .map(|file| (file.path.clone(), Arc::new(file)))
            .collect(),
        since_last: Default::default(),
        context,
    }
}

/// A first look, with a draft under the store's new call and a second being
/// written on `fn close`'s new line; the flags are read.
pub fn review_first_look() -> Page {
    let summary = wire::ReviewSummary {
        read_files: vec!["src/flags.rs".into()],
        ..first_look()
    };
    let mut page = scene_of(summary, files_all(), Vec::new());
    page.show_file("src/store.rs", Some(71));
    page.key(key(KeyCode::Char('c')));
    for c in "Does close need to sync if the store is read-only?".chars() {
        page.key(key(KeyCode::Char(c)));
    }
    page
}

/// The first look with the cursor on the lines hidden between the store's
/// two changes.
pub fn review_offer() -> Page {
    let mut page = scene_of(first_look(), files_all(), Vec::new());
    page.show_file("src/store.rs", Some(44));
    page.key(key(KeyCode::Char('j')));
    page
}

/// The first look's files searched for a word.
pub fn review_search() -> Page {
    let mut page = scene_of(first_look(), files_all(), Vec::new());
    page.show_file("src/store.rs", None);
    page.key(key(KeyCode::Char('/')));
    for c in "flags".chars() {
        page.key(key(KeyCode::Char(c)));
    }
    page
}

/// The summary after one round, the store's `fn close` changed again since.
fn next_look() -> wire::ReviewSummary {
    use wire::review_placement::At;
    use wire::{ReviewRound, ReviewSummary};
    let mut sent = store_comment(
        "sent-open",
        ROUND,
        (41, 41),
        "Keep File::open for read-only stores: open_with_flags creates the file.",
        Some(1),
        placed_on(41, 41),
    );
    sent.snippet = vec![
        kept(
            39,
            39,
            "    pub fn open(path: &Path, flags: Flags) -> io::Result<Store> {",
        ),
        kept(40, 40, "        let path = path.join(\"store\");"),
        cut(41, "        let file = File::open(&path)?;"),
        put(41, "        let file = open_with_flags(&path, flags)?;"),
    ];
    let store = store_definitions();
    sent.scope = vec![store[0].clone(), store[1].clone()];
    let mut outdated = store_comment(
        "sent-close",
        ROUND,
        (71, 71),
        "sync_all can fail: don't drop its error.",
        Some(1),
        At::Outdated(wire::Empty {}),
    );
    outdated.snippet = vec![
        kept(69, 70, "    pub fn close(self) -> io::Result<()> {"),
        put(71, "        self.file.sync_all();"),
    ];
    outdated.scope = vec![store[0].clone(), store[2].clone()];
    let draft = store_comment(
        "draft-close",
        SNAPSHOT,
        (71, 71),
        "Good. Say in a comment why the error matters here.",
        None,
        placed_on(71, 71),
    );
    ReviewSummary {
        rounds: vec![ReviewRound {
            snapshot: ROUND.into(),
            base_commit: BASE.into(),
            input_id: ROUND_INPUT.to_vec(),
        }],
        since_last: vec![changed_file(
            "src/store.rs",
            wire::FileStatus::Changed,
            1,
            1,
            &[],
        )],
        comments: vec![sent, outdated, draft],
        ..first_look()
    }
}

/// The review's next look: since the last review.
pub fn review_since_last() -> Page {
    let store = store_definitions();
    let since = wire::ReviewFileDiff {
        path: "src/store.rs".into(),
        hunks: vec![{
            let mut hunk = close_hunk(69, "        self.file.sync_all()?;");
            hunk.lines
                .insert(2, cut(71, "        self.file.sync_all();"));
            hunk
        }],
        outline: outline(&store, &[(1, 1), (0, 0), (1, 1)])
            .into_iter()
            .step_by(2)
            .collect(),
        definitions: store,
        lines: 120,
        context: Vec::new(),
    };
    let mut page = scene_of(next_look(), files_all(), vec![since]);
    page.show_file("src/store.rs", None);
    page
}

/// The round the review sent before the next look closed, opened from the
/// sent review in the chat: its whole diff, from the base to the round's
/// snapshot, with its two comments on the lines they were written on.
pub fn review_round() -> Page {
    let summary = next_look();
    let (_, mut round) =
        ui_runtime::review::round_of(&summary, &summary.id, ROUND_INPUT).expect("the round");
    round.files = first_look().files;
    // The round's snapshot, before the agent made close keep sync_all's
    // error.
    let mut files: Vec<_> = files_all()
        .into_iter()
        .map(|mut file| {
            if file.path == "src/store.rs" {
                file.hunks[1] = close_hunk(68, "        self.file.sync_all();");
            }
            file
        })
        .collect();
    // A past round opens its lockfile too, which the review folds.
    files.push(wire::ReviewFileDiff {
        path: "Cargo.lock".into(),
        hunks: vec![wire::ReviewHunk {
            old_start: 210,
            new_start: 210,
            lines: vec![
                kept(210, 210, "[[package]]"),
                kept(211, 211, "name = \"store\""),
                cut(212, "version = \"0.3.0\""),
                put(212, "version = \"0.4.0\""),
            ],
        }],
        lines: 480,
        ..Default::default()
    });
    let state = ui_view::ReviewPageState {
        folds: [("Cargo.lock".to_owned(), false)].into(),
        ..ui_view::ReviewPageState::default()
    };
    let mut page = Page::round(1);
    page.round_read(
        Ok(Some(ui_runtime::review::Round {
            summary: round,
            files,
            notices: Vec::new(),
            state,
        })),
        "",
    );
    page
}

/// The first look's draft held on its snapshot after the agent changed
/// code.
pub fn review_drafts_stale() -> Page {
    let summary = wire::ReviewSummary {
        stale: true,
        ..first_look()
    };
    let mut page = scene_of(summary, files_all(), Vec::new());
    page.show_file("src/store.rs", None);
    page
}

/// A review with nothing changed and no comments.
pub fn review_empty() -> Page {
    let summary = wire::ReviewSummary {
        files: Vec::new(),
        comments: Vec::new(),
        ..first_look()
    };
    scene_of(summary, Vec::new(), Vec::new())
}

/// A sent review's round over its chat.
pub fn reviewing_round() -> ChatScene {
    let mut scene = chat();
    let sent = ui_view::SentReviewRef {
        review_id: b"review".to_vec().into(),
        input_id: ROUND_INPUT.to_vec().into(),
        round: 1,
    };
    scene.view.open_round(&sent);
    scene.view.round = Some((sent, review_round()));
    scene
}

// --- files ------------------------------------------------------------------

const TOP: &str = "/srv/amux";

const CODE: &str = "\
//! Where an agent's changed files are listed.

use std::path::Path;

/// The files under `folder`, root files first, each with its counts.
pub fn by_folder(folder: &Path, files: &[ChangedFile]) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    for file in files {
        match groups.last_mut() {
            Some(group) if group.folder == file.folder() => group.files.push(file.clone()),
            _ => groups.push(Group::new(file)),
        }
    }
    groups
}
";

fn entry(name: &str, folder: bool) -> wire::FolderEntry {
    use wire::FolderEntryKind as K;
    wire::FolderEntry {
        name: name.into(),
        kind: if folder { K::Folder } else { K::File } as i32,
        ignored: name == "target",
        ..Default::default()
    }
}

fn listed(path: &str, folders: &[&str], files: &[&str]) -> (String, Listed) {
    let entries = folders
        .iter()
        .map(|name| entry(name, true))
        .chain(files.iter().map(|name| entry(name, false)))
        .collect();
    let answer = wire::ListFolderResponse {
        path: path.into(),
        entries,
        cut: false,
        repository: Some(TOP.into()),
    };
    (
        path.into(),
        Listed {
            answer: Some(answer),
            ..Listed::default()
        },
    )
}

/// The repository with its `src` open, and what the agent changed of it.
fn folders() -> Folders {
    let changed = |added, removed| LinesChanged { added, removed };
    Folders {
        listed: [
            listed(
                TOP,
                &["docs", "src", "target", "tests"],
                &["Cargo.lock", "Cargo.toml", "README.md"],
            ),
            listed(
                "/srv/amux/src",
                &["render"],
                &[
                    "changes.rs",
                    "flags.rs",
                    "lib.rs",
                    "overview.rs",
                    "store.rs",
                ],
            ),
        ]
        .into(),
        open: ["/srv/amux/src".to_owned()].into(),
        repository: Some(TOP.into()),
        changes: [
            ("src/changes.rs".to_owned(), changed(6, 2)),
            ("src/flags.rs".to_owned(), changed(6, 0)),
            ("src/store.rs".to_owned(), changed(3, 1)),
        ]
        .into(),
        home: Some("/home/ana".into()),
    }
}

/// A chat with Files open beside it on the repository's tree.
pub fn files_tree() -> ChatScene {
    let mut scene = chat();
    scene.view.open_files();
    let files = scene.view.files.as_mut().expect("Files is open");
    files.moved(FilesDelta {
        tree: Some(folders().tree(TOP)),
        ..FilesDelta::default()
    });
    for _ in 0..3 {
        files.key(key(KeyCode::Char('j')));
    }
    scene
}

/// A source file opened on two of its lines, from the chat.
pub fn files_file() -> ChatScene {
    let mut scene = files_tree();
    let link = FileLink {
        path: "src/changes.rs".into(),
        line: Some(8),
        last_line: Some(9),
    };
    scene.view.open_file(link.clone());
    let files = scene.view.files.as_mut().expect("Files is open");
    let head = wire::FileHead {
        path: "/srv/amux/src/changes.rs".into(),
        size: CODE.len() as u64,
        modified_ms: 0,
        repository: Some(TOP.into()),
    };
    let mut page = ui_view::file_page(&link, head, CODE.into(), false, &folders());
    page.scopes = vec![ui_view::CodeScope {
        line: 5,
        labels: vec!["fn by_folder".into()],
    }];
    files.read(&link, Ok(page));
    files.moved(FilesDelta {
        marks: vec![FileMarks {
            path: "/srv/amux/src/changes.rs".into(),
            changed: Some(LinesChanged {
                added: 6,
                removed: 2,
            }),
            lines: vec![
                MarkedLines {
                    start: 5,
                    count: 2,
                    removed: 2,
                },
                MarkedLines {
                    start: 10,
                    count: 4,
                    removed: 0,
                },
            ],
        }],
        ..FilesDelta::default()
    });
    scene
}

/// Files at full size on a file, with a search typed.
pub fn files_full() -> ChatScene {
    let mut scene = files_file();
    let theme = crate::theme::Theme::default();
    for code in [KeyCode::Char('f'), KeyCode::Char('/')] {
        scene.view.key(&scene.state, key(code), theme);
    }
    for c in "changed".chars() {
        scene.view.key(&scene.state, key(KeyCode::Char(c)), theme);
    }
    let names = Names::new(
        [
            "docs/changes.md",
            "src/changes.rs",
            "src/flags.rs",
            "src/render/changed_files.rs",
            "src/store.rs",
        ]
        .map(str::to_owned)
        .into(),
    );
    let (files, total) = folders().find(TOP, &names, "changed", 20);
    let line = |line, before: &str, after: &str| FoundTextLine {
        line,
        runs: vec![
            FoundRun {
                text: before.into(),
                lit: false,
            },
            FoundRun {
                text: "Changed".into(),
                lit: true,
            },
            FoundRun {
                text: after.into(),
                lit: false,
            },
        ],
    };
    let found = FilesFound {
        words: "changed".into(),
        files,
        files_total: total as u32,
        text: vec![
            FoundText {
                path: "/srv/amux/src/changes.rs".into(),
                name: "changes.rs".into(),
                place: "src".into(),
                lines: vec![line(
                    6,
                    "pub fn by_folder(folder: &Path, files: &[",
                    "File]) -> Vec<Group> {",
                )],
                more: 0,
            },
            FoundText {
                path: "/srv/amux/src/overview.rs".into(),
                name: "overview.rs".into(),
                place: "src".into(),
                lines: vec![
                    line(14, "use crate::changes::", "File;"),
                    line(88, "    pub fn files(&self) -> &[", "File] {"),
                    line(131, "        files: Vec<", "File>,"),
                ],
                more: 4,
            },
        ],
        lines_total: 8,
        ..FilesFound::default()
    };
    let files = scene.view.files.as_mut().expect("Files is open");
    files.moved(FilesDelta {
        found: Some(found),
        ..FilesDelta::default()
    });
    scene
}

/// Files for a device out of reach.
pub fn files_offline() -> ChatScene {
    let mut scene = chat();
    scene.view.open_files();
    let mut folders = Folders::default();
    folders.listed.insert(
        TOP.into(),
        Listed {
            problem: Some(ui_view::FilesProblem::Offline),
            ..Listed::default()
        },
    );
    let files = scene.view.files.as_mut().expect("Files is open");
    files.device = "studio".into();
    files.moved(FilesDelta {
        tree: Some(folders.tree(TOP)),
        ..FilesDelta::default()
    });
    scene
}

/// A home folder, some of whose folders say why they have nothing to show.
pub fn files_refused() -> ChatScene {
    const HOME: &str = "/Users/ana";
    let said = |name: &str, problem| {
        let listed = Listed {
            problem,
            ..Listed::default()
        };
        (format!("{HOME}/{name}"), listed)
    };
    let (_, mut home) = listed(
        HOME,
        &["Desktop", "backups", "empty", "mail", "src"],
        &[
            "a-recording-of-the-terminal-client-resizing-while-a-review-is-open-beside-the-chat.cast",
        ],
    );
    let (_, mut empty) = listed("", &[], &[]);
    for answer in [&mut home, &mut empty]
        .into_iter()
        .flat_map(|it| &mut it.answer)
    {
        answer.repository = None;
    }
    let mut folders = Folders {
        home: Some(HOME.into()),
        listed: [
            (HOME.to_owned(), home),
            said("Desktop", Some(ui_view::FilesProblem::Ask)),
            said("backups", Some(ui_view::FilesProblem::NotAllowed)),
            (format!("{HOME}/empty"), empty),
            said("mail", None),
        ]
        .into(),
        ..Folders::default()
    };
    for name in ["Desktop", "backups", "empty", "mail"] {
        folders.open.insert(format!("{HOME}/{name}"));
    }
    if let Some(mail) = folders.listed.get_mut(&format!("{HOME}/mail")) {
        mail.asking = true;
    }
    let mut scene = chat();
    scene.view.open_files();
    let files = scene.view.files.as_mut().expect("Files is open");
    files.device = "studio".into();
    files.moved(FilesDelta {
        tree: Some(folders.tree(HOME)),
        ..FilesDelta::default()
    });
    scene
}

// --- a new agent's folder ---------------------------------------------------

/// The folders a device offers before anything is typed: the repositories
/// it keeps, then where agents started lately.
pub fn used_folders() -> ui_view::FolderChoices {
    let used = |name: &str, path: &str, repository: bool| {
        let folder = wire::Folder {
            path: path.into(),
            name: name.into(),
            checkout: repository.then(wire::Checkout::default),
            ..Default::default()
        };
        ui_view::used_folder(&folder, Some("/home/ana"))
    };
    ui_view::FolderChoices {
        folders: vec![
            used("amux", "/home/ana/src/amux", true),
            used("infra", "/home/ana/src/infra", true),
        ],
        recent: vec![
            used("website", "/home/ana/work/acme/website", true),
            used("notes", "/home/ana/notes", false),
        ],
        ..ui_view::FolderChoices::default()
    }
}

/// The folders a path typed as far as `~/src/` leads to.
pub fn typed_folders() -> ui_view::FolderChoices {
    let entry = |name: &str, repository: bool| wire::FolderEntry {
        repository,
        ..entry(name, true)
    };
    let answer = wire::ListFolderResponse {
        path: "/home/ana/src".into(),
        entries: vec![
            entry("amux", true),
            entry("experiments", false),
            entry("infra", true),
            entry("vendor", false),
        ],
        ..Default::default()
    };
    let mut folders = Folders {
        home: Some("/home/ana".into()),
        ..Folders::default()
    };
    folders.listed.insert(
        "/home/ana/src".into(),
        Listed {
            answer: Some(answer),
            ..Listed::default()
        },
    );
    ui_view::FolderChoices {
        words: "~/src/".into(),
        inside: Some(ui_view::FileCrumb {
            name: "~/src".into(),
            path: "/home/ana/src".into(),
        }),
        folders: folders.choices("/home/ana/src", ""),
        take: Some(folders.taking("/home/ana/src")),
        ..ui_view::FolderChoices::default()
    }
}
