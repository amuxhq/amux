//! The functions behind the services, called as a test that runs a whole
//! host in one thread calls them: over a [`Host`] that steps a daemon core
//! in memory, with a real folder and real git, no tokio runtime and no
//! network. Every answer is ready the first time it is asked for, so such a
//! test needs no executor and waits for nothing.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::process::Command;
use std::task::{Context, Poll, Waker};
use std::time::Instant;

use daemon_core::payload::{CallError, ClientRequest, Response, Status};
use daemon_core::{CallId, Daemon, Input, Output, StartOptions, StepBudget};
use futures_util::StreamExt as _;
use node::handle::{Host, Parts, Roots};
use node::{AgentId, Caller, HostId, Surface, files, reviews};
use store::{AgentKey, AgentRow, Sqlite, StoreError};
use uuid::Uuid;
use wire::read_file_response::Part;
use wire::{ErrorCode, ReviewView, review_edit};

/// The time it always is on this host.
const NOW_MS: i64 = 1_767_225_600_000;

/// A host whose core is stepped where it is asked.
struct InMemory {
    id: HostId,
    core: RefCell<Daemon>,
    roots: Roots,
    runs_agents: bool,
    /// Calls and ids made so far.
    made: Cell<u64>,
}

impl InMemory {
    fn next(&self) -> u64 {
        self.made.set(self.made.get() + 1);
        self.made.get()
    }
}

impl Host for InMemory {
    fn id(&self) -> HostId {
        self.id
    }

    fn name_of(&self, host: HostId) -> String {
        host.to_string()
    }

    fn runs_agents(&self) -> bool {
        self.runs_agents
    }

    fn roots(&self) -> &Roots {
        &self.roots
    }

    fn now_ms(&self) -> i64 {
        NOW_MS
    }

    fn new_id(&self) -> Uuid {
        Uuid::from_u128(self.next().into())
    }

    async fn ask(&self, request: ClientRequest) -> Result<Option<Response>, CallError> {
        let call = CallId(self.next());
        let mut out = Vec::new();
        self.core
            .borrow_mut()
            .step(Input::ClientCall { call, request }, &mut out);
        let mut answer = None;
        for output in out {
            match output {
                Output::Answer { call: of, response } if of == call => answer = Some(response),
                Output::EndCall { call: of, status } if of == call => match status {
                    Status::Ok => return Ok(answer),
                    Status::Failed(error) => return Err(error),
                },
                _ => {}
            }
        }
        panic!("the core answers these calls in the step that takes them");
    }

    async fn read<T: Send + 'static>(
        &self,
        read: impl FnOnce(&Sqlite) -> Result<T, StoreError> + Send + 'static,
    ) -> Result<T, StoreError> {
        read(self.core.borrow().store())
    }
}

/// What `work` answers, which it does without ever waiting.
fn now<T>(work: impl Future<Output = T>) -> T {
    assert!(
        tokio::runtime::Handle::try_current().is_err(),
        "no runtime is about"
    );
    match pin!(work).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(answer) => answer,
        Poll::Pending => panic!("this waited for something"),
    }
}

/// Every part of an answer, in order.
fn all<T>(mut parts: Parts<T>) -> Vec<T> {
    std::iter::from_fn(|| now(parts.next()))
        .map(|part| part.expect("a part"))
        .collect()
}

fn git(cwd: &Path, args: &[&str]) {
    let status = Command::new("git")
        .args([
            "-c",
            "user.name=amux",
            "-c",
            "user.email=amux@example.invalid",
        ])
        .args(args)
        .current_dir(cwd)
        .status()
        .expect("git runs");
    assert!(status.success(), "git {args:?}");
}

fn person() -> Caller {
    Caller::person_here(Surface::Terminal)
}

/// A host with one exited agent, which worked in a repository whose
/// `notes.txt` it changed and whose `src/new.rs` it added.
struct Fixture {
    _root: tempfile::TempDir,
    host: InMemory,
    work: PathBuf,
    agent: Vec<u8>,
}

fn fixture() -> Fixture {
    let root = tempfile::tempdir().expect("a temporary directory");
    let place = root.path().canonicalize().expect("the folder is there");
    let work = place.join("work");
    std::fs::create_dir_all(work.join("src")).unwrap();
    git(&work, &["init", "-q", "-b", "main"]);
    std::fs::write(work.join("notes.txt"), "one\ntwo\nthree\n").unwrap();
    git(&work, &["add", "."]);
    git(&work, &["commit", "-q", "-m", "first"]);
    git(&work, &["switch", "-q", "-c", "feature"]);
    std::fs::write(work.join("notes.txt"), "one\n2\nthree\n").unwrap();
    std::fs::write(work.join("src/new.rs"), "fn added() {}\n").unwrap();

    let id = HostId::from(Uuid::from_u128(1));
    let agent = AgentId::from(Uuid::from_u128(2));
    let roots = Roots {
        agents: place.join("agents"),
        home: Some(place.clone()),
    };
    let dir = roots.agent(agent);
    std::fs::create_dir_all(&dir).unwrap();
    let spec = wire::AgentSpec {
        agent_id: agent.as_bytes().to_vec(),
        kind: wire::Kind::Claude as i32,
        folder: work.display().to_string(),
        name: "coder".into(),
        incarnation: 1,
        base_branch: Some("main".into()),
        ..wire::AgentSpec::default()
    };
    std::fs::write(dir.join("spec.1"), prost::Message::encode_to_vec(&spec)).unwrap();

    let mut store = Sqlite::open_in_memory(id.as_bytes().to_vec()).expect("a store opens");
    let mut row = AgentRow::new(
        AgentKey::new(id.as_bytes().to_vec(), agent.as_bytes().to_vec()),
        wire::Kind::Claude,
        work.display().to_string(),
    );
    row.provider = wire::agents::CLAUDE.to_owned();
    row.name = "coder".into();
    row.incarnation = 1;
    row.created_at_ms = 1;
    row.lifecycle = wire::Lifecycle::Exited as i32;
    row.exit_cause = wire::ExitCause::Finished as i32;
    store.put_agent(&row).unwrap();

    let core = Daemon::new(
        store,
        StartOptions {
            agents: roots.agents.clone(),
            budget: StepBudget::UNLIMITED,
            ..StartOptions::default()
        },
    );
    Fixture {
        _root: root,
        host: InMemory {
            id,
            core: RefCell::new(core),
            roots,
            runs_agents: true,
            made: Cell::new(0),
        },
        work,
        agent: agent.as_bytes().to_vec(),
    }
}

#[test]
fn a_review_is_opened_read_and_edited() {
    let Fixture {
        _root,
        host,
        work,
        agent,
    } = fixture();
    let began = Instant::now();

    let opened = now(reviews::open(
        &host,
        &person(),
        wire::OpenReviewRequest {
            agent_id: agent.clone(),
            ..Default::default()
        },
    ))
    .unwrap()
    .review
    .unwrap();
    let open_took = began.elapsed();
    let paths: Vec<&str> = opened.files.iter().map(|file| file.path.as_str()).collect();
    assert_eq!(paths, ["notes.txt", "src/new.rs"]);

    let asked = Instant::now();
    let diffs: Vec<wire::ReviewFileDiff> = all(now(reviews::get_files(
        &host,
        &person(),
        wire::GetReviewFilesRequest {
            agent_id: agent.clone(),
            snapshot: opened.snapshot.clone(),
            from: opened.base_commit.clone(),
            view: ReviewView::All as i32,
            files: paths
                .iter()
                .map(|path| wire::ReviewFileRequest {
                    path: (*path).to_owned(),
                    context: Vec::new(),
                })
                .collect(),
            ..Default::default()
        },
    ))
    .unwrap())
    .into_iter()
    .flat_map(|answer| answer.files)
    .collect();
    let files_took = asked.elapsed();
    let answered: Vec<&str> = diffs.iter().map(|file| file.path.as_str()).collect();
    assert_eq!(answered, paths);
    assert!(diffs.iter().all(|file| !file.hunks.is_empty()));

    let asked = Instant::now();
    let edited = now(reviews::edit(
        &host,
        &person(),
        wire::EditReviewRequest {
            agent_id: agent.clone(),
            edits: vec![wire::ReviewEdit {
                of: Some(review_edit::Of::Put(wire::ReviewPutComment {
                    id: b"first".to_vec(),
                    anchor: Some(wire::ReviewAnchor {
                        commit: opened.snapshot.clone(),
                        path: "notes.txt".into(),
                        lines: Some(wire::ReviewLineRange { start: 2, end: 2 }),
                    }),
                    text: "spell it out".into(),
                })),
            }],
        },
    ))
    .unwrap()
    .review
    .unwrap();
    let edit_took = asked.elapsed();
    assert_eq!(edited.comments.len(), 1);
    assert_eq!(edited.comments[0].text, "spell it out");
    assert_eq!(edited.snapshot, opened.snapshot);

    // The draft is the core's: a second open finds it, and the snapshot it
    // waits on stays though the tree has moved.
    std::fs::write(work.join("notes.txt"), "one\ntwo again\nthree\n").unwrap();
    let again = now(reviews::open(
        &host,
        &person(),
        wire::OpenReviewRequest {
            agent_id: agent,
            ..Default::default()
        },
    ))
    .unwrap()
    .review
    .unwrap();
    assert_eq!(again.snapshot, opened.snapshot);
    assert_eq!(again.comments, edited.comments);

    println!(
        "a review with no runtime: opened in {open_took:?}, its files read in {files_took:?}, \
         edited in {edit_took:?}, all in {:?}",
        began.elapsed()
    );
}

#[test]
fn a_folder_is_listed_searched_and_read() {
    let Fixture {
        _root, host, work, ..
    } = fixture();
    let at = work.display().to_string();
    let began = Instant::now();

    let listed = now(files::list_folder(
        &host,
        &person(),
        wire::ListFolderRequest { path: at.clone() },
    ))
    .unwrap();
    let names: Vec<&str> = listed
        .entries
        .iter()
        .map(|entry| entry.name.as_str())
        .collect();
    assert_eq!(names, ["notes.txt", "src"]);
    assert_eq!(listed.repository.as_deref(), Some(at.as_str()));

    let every = now(files::list_repository_files(
        &host,
        &person(),
        wire::ListRepositoryFilesRequest { path: at.clone() },
    ))
    .unwrap();
    assert_eq!(every.files, ["notes.txt", "src/new.rs"]);

    let found: Vec<wire::TextMatch> = all(now(files::search_text(
        &host,
        &person(),
        wire::SearchTextRequest {
            path: at.clone(),
            text: "added".into(),
            match_case: true,
        },
    ))
    .unwrap())
    .into_iter()
    .flat_map(|answer| answer.matches)
    .collect();
    assert_eq!(found.len(), 1);
    assert_eq!((found[0].file.as_str(), found[0].line), ("src/new.rs", 1));

    let read: Vec<Part> = all(now(files::read_file(
        &host,
        &person(),
        wire::ReadFileRequest {
            path: format!("{at}/notes.txt"),
        },
    ))
    .unwrap())
    .into_iter()
    .filter_map(|answer| answer.part)
    .collect();
    let [Part::Head(head), Part::Bytes(bytes)] = read.as_slice() else {
        panic!("a short file is its head and one piece: {read:?}");
    };
    assert_eq!(head.size, bytes.len() as u64);
    assert_eq!(bytes.as_slice(), b"one\n2\nthree\n");

    println!(
        "a folder with no runtime: listed, searched and read in {:?}",
        began.elapsed()
    );
}

/// The rules about who may ask are the functions' own, so a test host has
/// them too.
#[test]
fn a_host_that_runs_no_agents_shows_no_files() {
    let Fixture {
        _root,
        mut host,
        work,
        ..
    } = fixture();
    host.runs_agents = false;
    let refused = now(files::list_folder(
        &host,
        &person(),
        wire::ListFolderRequest {
            path: work.display().to_string(),
        },
    ))
    .unwrap_err();
    assert_eq!(refused.code, ErrorCode::FailedPrecondition as i32);
}
