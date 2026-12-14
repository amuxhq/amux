//! FileService as its callers reach it: people look through a host's files
//! where it runs agents and agents never do, a folder says what git ignores
//! in it, a file of any size comes whole, and a search ends when its caller
//! stops listening.

use std::path::Path;
use std::process::Command;

use node::harness::InMemory;
use support::*;
use tonic::Code;
use wire::file_service_client::FileServiceClient;
use wire::read_file_response::Part;
use wire::{
    FileHead, FolderEntryKind, ListFolderRequest, ListRepositoryFilesRequest, ReadFileRequest,
    SearchTextRequest, TextMatch,
};

use crate::host_acts::{EVERYONE, Setup, Who};
use crate::support;

fn repository(dir: &Path, files: &[(&str, &str)]) {
    for (path, text) in files {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let made = Command::new("git")
        .args(["init", "-q"])
        .current_dir(dir)
        .status()
        .unwrap();
    assert!(made.success());
}

fn shown(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// The file at `path` as a person reads it: its head, and its bytes put
/// together, each piece within the bound.
async fn read(files: &mut FileServiceClient<InMemory>, path: &Path) -> (FileHead, Vec<u8>) {
    let request = ReadFileRequest { path: shown(path) };
    let mut parts = files.read_file(request).await.unwrap().into_inner();
    let Some(Part::Head(head)) = parts.message().await.unwrap().unwrap().part else {
        panic!("the head comes first");
    };
    let mut whole = Vec::new();
    while let Some(piece) = parts.message().await.unwrap() {
        let Some(Part::Bytes(bytes)) = piece.part else {
            panic!("one head, then bytes");
        };
        assert!(!bytes.is_empty() && bytes.len() <= 256 * 1024);
        whole.extend(bytes);
    }
    (head, whole)
}

/// A person looks through this host's files, from here or a paired host; an
/// agent never does, and no one does on a host that runs no agents.
#[tokio::test(flavor = "multi_thread")]
async fn a_person_reads_a_hosts_files_where_it_runs_agents() {
    for runs_agents in [true, false] {
        let host = Setup::new()
            .start_with(|options| options.edge.runs_agents = runs_agents)
            .await;
        let work = host.install.work.join("app");
        repository(&work, &[("notes.md", "# Notes")]);
        let path = shown(&work.join("notes.md"));
        let folder = shown(&work);
        for who in EVERYONE {
            let mut files = host.files(who);
            let answers = [
                files
                    .list_folder(ListFolderRequest {
                        path: folder.clone(),
                    })
                    .await
                    .map(drop),
                files
                    .list_repository_files(ListRepositoryFilesRequest {
                        path: folder.clone(),
                    })
                    .await
                    .map(drop),
                files
                    .search_text(SearchTextRequest {
                        path: folder.clone(),
                        text: "notes".to_owned(),
                        match_case: false,
                    })
                    .await
                    .map(drop),
                files
                    .read_file(ReadFileRequest { path: path.clone() })
                    .await
                    .map(drop),
            ];
            let expected = match (who.is_agent(), runs_agents) {
                (true, _) => Err(Code::PermissionDenied),
                (false, true) => Ok(()),
                (false, false) => Err(Code::FailedPrecondition),
            };
            for answer in answers {
                assert_eq!(
                    answer.map_err(|refused| refused.code()),
                    expected,
                    "{who:?}, runs agents: {runs_agents}"
                );
            }
        }
        host.stop().await;
    }
}

/// A file longer than any one message is sent whole, and nothing of an
/// empty one but its head.
#[tokio::test(flavor = "multi_thread")]
async fn a_file_of_any_size_is_read_whole() {
    let host = Setup::new().start().await;
    let path = host.install.work.join("long.bin");
    let bytes: Vec<u8> = (0..(9 << 20) + 7).map(|n: u32| (n % 251) as u8).collect();
    std::fs::write(&path, &bytes).unwrap();
    std::fs::write(host.install.work.join("empty"), "").unwrap();
    let mut files = host.files(Who::PersonThere);

    let (head, whole) = read(&mut files, &path).await;
    assert_eq!(head.size, bytes.len() as u64);
    assert_eq!(head.path, shown(&os::fs::canonical(&path).unwrap()));
    assert!(head.modified_ms > 0);
    assert_eq!(head.repository, None);
    assert!(whole == bytes, "{} bytes of {}", whole.len(), bytes.len());

    let (head, whole) = read(&mut files, &host.install.work.join("empty")).await;
    assert_eq!((head.size, whole.len()), (0, 0));
    host.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_says_what_git_ignores_and_a_repository_lists_the_rest() {
    let host = Setup::new().start().await;
    let work = host.install.work.join("app");
    repository(
        &work,
        &[
            (".gitignore", "target/\nnested/*.log\n"),
            ("src/main/deep/Main.kt", "fun main()"),
            ("nested/a.log", ""),
            ("nested/b.txt", "four"),
            ("target/debug/app", ""),
        ],
    );
    let root = shown(&os::fs::canonical(&work).unwrap());
    let mut files = host.files(Who::PersonHere);
    let mut list = async |path: &Path| {
        let request = ListFolderRequest { path: shown(path) };
        files.list_folder(request).await.unwrap().into_inner()
    };

    let top = list(&work).await;
    assert_eq!((top.path.as_str(), top.cut), (root.as_str(), false));
    assert_eq!(top.repository.as_ref(), Some(&root));
    let entries: Vec<(&str, FolderEntryKind, bool)> = top
        .entries
        .iter()
        .map(|entry| (entry.name.as_str(), entry.kind(), entry.ignored))
        .collect();
    assert_eq!(
        entries,
        [
            ("nested", FolderEntryKind::Folder, false),
            ("src/main/deep", FolderEntryKind::Folder, false),
            ("target/debug", FolderEntryKind::Folder, true),
            (".gitignore", FolderEntryKind::File, false),
        ]
    );
    // A folder further in is read by the same rules, from the same root.
    let nested = list(&work.join("nested")).await;
    assert_eq!(nested.repository.as_ref(), Some(&root));
    let entries: Vec<(&str, u64, bool)> = nested
        .entries
        .iter()
        .map(|entry| (entry.name.as_str(), entry.size, entry.ignored))
        .collect();
    assert_eq!(entries, [("a.log", 0, true), ("b.txt", 4, false)]);

    // A link to a folder is listed as itself: git knows nothing under it,
    // and would say what it ignores of none of them.
    {
        let away = host.install.work.join("away");
        std::fs::create_dir_all(away.join("only/one")).unwrap();
        provider_fakes::faults::link_dir(&away, &work.join("linked")).unwrap();
        let top = list(&work).await;
        let entries: Vec<(&str, bool)> = top
            .entries
            .iter()
            .map(|entry| (entry.name.as_str(), entry.ignored))
            .collect();
        assert!(entries.contains(&("linked", false)), "{entries:?}");
        assert!(entries.contains(&("target/debug", true)), "{entries:?}");
        provider_fakes::faults::remove_link(&work.join("linked")).unwrap();
    }

    // From anywhere in it, the repository's files are from its top.
    let request = ListRepositoryFilesRequest {
        path: shown(&work.join("nested/b.txt")),
    };
    let listed = files.list_repository_files(request).await.unwrap();
    let listed = listed.into_inner();
    assert_eq!(listed.root, root);
    assert_eq!(
        listed.files,
        [".gitignore", "nested/b.txt", "src/main/deep/Main.kt"]
    );
    assert!(!listed.cut);

    // Outside a repository there is none to list or search.
    let outside = shown(&host.install.work);
    let refused = files
        .list_repository_files(ListRepositoryFilesRequest {
            path: outside.clone(),
        })
        .await
        .unwrap_err();
    assert_eq!(refused.code(), Code::FailedPrecondition, "{refused:?}");
    let refused = files
        .search_text(SearchTextRequest {
            path: outside,
            text: "fun".to_owned(),
            match_case: false,
        })
        .await
        .unwrap_err();
    assert_eq!(refused.code(), Code::FailedPrecondition, "{refused:?}");
    host.stop().await;
}

/// A word on every line of a file does not hide the other files, and a
/// search of one everywhere ends.
#[tokio::test(flavor = "multi_thread")]
async fn a_search_answers_at_most_so_many_lines_and_so_many_of_one_file() {
    let host = Setup::new().start().await;
    let work = host.install.work.join("app");
    let every = "needle\n".repeat(150);
    let names: Vec<String> = (0..12).map(|n| format!("f{n:02}.txt")).collect();
    let all: Vec<(&str, &str)> = names
        .iter()
        .map(|name| (name.as_str(), every.as_str()))
        .chain([("last.txt", "one needle here\n")])
        .collect();
    repository(&work, &all);
    let mut files = host.files(Who::PersonHere);
    let mut search = async |text: &str| {
        let request = SearchTextRequest {
            path: shown(&work),
            text: text.to_owned(),
            match_case: false,
        };
        let mut parts = files.search_text(request).await.unwrap().into_inner();
        let mut found: Vec<TextMatch> = Vec::new();
        while let Some(part) = parts.message().await.unwrap() {
            found.extend(part.matches);
        }
        found
    };
    let found = search("needle").await;
    assert_eq!(found.len(), 1_000);
    for name in &names[..10] {
        let of = found.iter().filter(|line| line.file == *name).count();
        assert_eq!(of, 100, "{name}");
    }
    let found = search("needle HERE").await;
    assert_eq!(
        found,
        [TextMatch {
            file: "last.txt".to_owned(),
            line: 1,
            text: "one needle here".to_owned(),
            start: 4,
            end: 15,
        }]
    );
    let refused = files
        .search_text(SearchTextRequest {
            path: shown(&work),
            text: "two\nlines".to_owned(),
            match_case: false,
        })
        .await
        .unwrap_err();
    assert_eq!(refused.code(), Code::InvalidArgument, "{refused:?}");
    host.stop().await;
}

/// The words change as they are typed, so a search is dropped more often
/// than it ends: git stops with it.
#[cfg(unix)] // Unix only by nature: ps tells what runs
#[tokio::test(flavor = "multi_thread")]
async fn a_search_its_caller_stops_listening_to_stops_git() {
    let host = Setup::new().start().await;
    let work = host.install.work.join("app");
    let word = format!("needle{}", std::process::id());
    // Only the first hundred of one file are sent, so git goes on reading
    // it, and waits for its lines to be taken, long after the first answer.
    let line = format!("{word} {}\n", "x".repeat(200));
    repository(&work, &[("long.txt", &line.repeat(400_000))]);
    let searching = || {
        let ps = Command::new("ps")
            .args(["-axww", "-o", "command="])
            .output()
            .unwrap();
        String::from_utf8_lossy(&ps.stdout)
            .lines()
            .any(|line| line.contains("grep") && line.contains(&word))
    };
    let mut files = host.files(Who::PersonHere);
    let mut parts = files
        .search_text(SearchTextRequest {
            path: shown(&work),
            text: word.clone(),
            match_case: true,
        })
        .await
        .unwrap()
        .into_inner();
    let first = parts.message().await.unwrap().unwrap();
    assert!(!first.matches.is_empty());
    drop(parts);
    until("git stops", async || match searching() {
        true => Err("git still searches"),
        false => Ok(()),
    })
    .await
    .unwrap();
    host.stop().await;
}
