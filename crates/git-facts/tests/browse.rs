//! The files of real repositories made in temporary folders, listed and
//! searched as a person looks through them.

use std::path::Path;
use std::process::Command;

use git_facts::browse::{self, Found};
use git_facts::{Base, ChangedLines};

/// A name git quotes. Windows has no `"` in one.
const QUOTED: &str = match cfg!(windows) {
    true => "with spaces é.txt",
    false => "with \"quotes\" é.txt",
};

/// A name that reads like the start of a found line. Windows has no `:` in
/// one.
const LIKE_A_FOUND_LINE: &str = match cfg!(windows) {
    true => "new 1 file.txt",
    false => "new: file.txt",
};

fn git(cwd: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args([
            "-c",
            "user.name=amux",
            "-c",
            "user.email=amux@example.invalid",
        ])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(cwd)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
}

fn write(cwd: &Path, files: &[(&str, &str)]) {
    for (path, text) in files {
        let path = cwd.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

/// A repository with `files` committed.
fn repository(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    write(dir.path(), files);
    git(dir.path(), &["add", "--all", "--force"]);
    git(dir.path(), &["commit", "-q", "-m", "start"]);
    dir
}

/// Every line `words` finds, each `path:line:column:text`.
async fn searched(dir: &Path, words: &str, match_case: bool) -> Vec<String> {
    let mut search = browse::search(dir, words, match_case).unwrap();
    let mut lines = Vec::new();
    while let Some(Found {
        path,
        line,
        text,
        at,
    }) = search.next().await.unwrap()
    {
        let text = String::from_utf8(text).unwrap();
        lines.push(format!("{path}:{line}:{at}:{text}"));
    }
    lines.sort();
    lines
}

#[tokio::test]
async fn names_are_what_is_on_disk_tracked_or_new_without_what_git_ignores() {
    let repo = repository(&[
        (".gitignore", "target/\n*.log\n"),
        ("src/main.rs", ""),
        ("src/gone.rs", ""),
        ("kept.log", "tracked, though its name is ignored"),
    ]);
    let dir = repo.path();
    std::fs::remove_file(dir.join("src/gone.rs")).unwrap();
    write(
        dir,
        &[
            ("src/new.rs", ""),
            ("target/out", ""),
            ("a.log", ""),
            (QUOTED, ""),
        ],
    );
    // Another repository inside this one answers for its own files.
    write(dir, &[("inner/file.rs", "")]);
    git(&dir.join("inner"), &["init", "-q"]);

    let names = browse::names(dir, 100, 1 << 20).await.unwrap();
    assert_eq!(
        names.files,
        [
            ".gitignore",
            "kept.log",
            "src/main.rs",
            "src/new.rs",
            QUOTED,
        ]
    );
    assert!(!names.cut);

    // Bounded by how many, and by how long they are together.
    let few = browse::names(dir, 2, 1 << 20).await.unwrap();
    assert_eq!(few.files, [".gitignore", "kept.log"]);
    assert!(few.cut);
    let short = browse::names(dir, 100, 20).await.unwrap();
    assert_eq!(short.files, [".gitignore", "kept.log"]);
    assert!(short.cut);
}

#[tokio::test]
async fn ignored_names_only_what_git_ignores_and_does_not_track() {
    let repo = repository(&[
        (".gitignore", "target/\n*.log\n"),
        ("kept.log", ""),
        ("src/main.rs", ""),
    ]);
    let dir = repo.path();
    write(dir, &[("target/out", ""), ("a.log", "")]);
    let asked = ["target", "a.log", "kept.log", "src", "src/main.rs"].map(str::to_owned);
    let mut ignored: Vec<String> = browse::ignored(dir, &asked)
        .await
        .unwrap()
        .into_iter()
        .collect();
    ignored.sort();
    assert_eq!(ignored, ["a.log", "target"]);
    assert!(browse::ignored(dir, &asked[3..]).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_search_finds_words_as_typed_in_every_text_file_listed() {
    let repo = repository(&[
        (".gitignore", "ignored.txt\n"),
        ("src/a.rs", "let Pace = 1;\nnothing\nlet pace = pace;\r\n"),
    ]);
    let dir = repo.path();
    write(
        dir,
        &[
            (LIKE_A_FOUND_LINE, "the pace (of) it\n"),
            ("ignored.txt", "pace\n"),
            ("data.bin", "pace\0pace\n"),
        ],
    );
    let new = format!("{LIKE_A_FOUND_LINE}:1:4:the pace (of) it");
    assert_eq!(
        searched(dir, "pace", false).await,
        [
            new.as_str(),
            "src/a.rs:1:4:let Pace = 1;",
            "src/a.rs:3:4:let pace = pace;",
        ]
    );
    assert_eq!(
        searched(dir, "pace", true).await,
        [new.as_str(), "src/a.rs:3:4:let pace = pace;",]
    );
    // A file git tracks is searched whatever its rules say.
    git(dir, &["add", "--force", "ignored.txt"]);
    assert_eq!(
        searched(dir, "pace", true).await,
        [
            "ignored.txt:1:0:pace",
            new.as_str(),
            "src/a.rs:3:4:let pace = pace;",
        ]
    );
    // Not a pattern, and never an option.
    assert_eq!(
        searched(dir, "(of)", false).await,
        [format!("{LIKE_A_FOUND_LINE}:1:9:the pace (of) it")]
    );
    assert!(searched(dir, "p.ce", false).await.is_empty());
    assert!(searched(dir, "--files", false).await.is_empty());
}

/// The lines changed of the files asked about, in the working tree: a
/// file's end, where lines only went, is one past its last line.
#[tokio::test]
async fn changed_lines_are_the_working_trees_and_only_of_the_files_asked_about() {
    let numbered = |skip: &[u32], edited: &[u32]| -> String {
        (1..=20)
            .filter(|n| !skip.contains(n))
            .map(|n| match edited.contains(&n) {
                true => format!("edited {n}\n"),
                false => format!("line {n}\n"),
            })
            .collect()
    };
    let repo = repository(&[
        ("a.txt", &numbered(&[], &[])),
        ("b.txt", &numbered(&[], &[])),
    ]);
    let dir = repo.path();
    write(
        dir,
        &[
            ("a.txt", &(numbered(&[10, 11, 20], &[3, 4]))),
            ("b.txt", &numbered(&[], &[1])),
            ("new.txt", "one\ntwo\n"),
        ],
    );
    let asked = ["a.txt", "new.txt", "nowhere.txt"].map(str::to_owned);
    let changes = git_facts::changes(dir, &Base::Head, &asked).await.unwrap();
    assert_eq!(changes.files.len(), 3);
    let lines = |start, count, removed| ChangedLines {
        start,
        count,
        removed,
    };
    assert_eq!(
        changes.lines["a.txt"],
        [lines(3, 2, 2), lines(10, 0, 2), lines(18, 0, 1)]
    );
    assert_eq!(changes.lines["new.txt"], [lines(1, 2, 0)]);
    assert_eq!(changes.lines.len(), 2);
}
