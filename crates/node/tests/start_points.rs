//! Where new work can start, asked as an app asks it, of real repositories
//! in temporary folders and of a stub that answers as GitHub's API does.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use node::harness::{Calling, Served, served_as};
use node::{Launch, ProfileRuntime};
use prost::Message as _;
use provider_fakes::dispatch::{self, Plan};
use provider_fakes::sign_in::Vendor;
use serde_json::{Value, json};
use support::synthetic::quiet_launch;
use support::*;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use wire::ListStartPointsResponse;
use wire::list_start_points_request::Of;

use crate::support;

const SHOP: &str = "github.com/acme/shop";
/// More than any test asks.
const MOST_ASKED: usize = 40;

/// How the stub answers.
#[derive(Clone, Copy, PartialEq)]
enum GitHub {
    /// A public repository, or any to who is signed in.
    Open,
    /// One nobody may see without a sign-in.
    Private,
    /// It takes the question and says nothing.
    Silent,
    /// The hour's questions are spent.
    Spent,
    /// The sign-in it comes with was revoked.
    Revoked,
}

/// What was asked: the method and path, and the sign-in it came with.
type Asked = Arc<Mutex<Vec<(String, Option<String>)>>>;

/// GitHub's answers, in the shapes it gives them, of made-up people.
fn github_says(asked: &str) -> Value {
    let repo = |id: u64, name: &str| json!({ "id": id, "full_name": name, "private": false });
    let pull = |number: u32, title: &str, branch: &str, from: Value| {
        json!({
            "number": number, "state": "open", "title": title, "draft": false,
            "user": { "login": "ada" }, "author_association": "CONTRIBUTOR",
            "created_at": "2026-12-26T10:26:37Z",
            "head": { "label": format!("ada:{branch}"), "ref": branch, "sha": "f38a", "repo": from },
            "base": { "label": "acme:main", "ref": "main", "sha": "d370", "repo": repo(1, "acme/shop") },
        })
    };
    let act = |of: &str, what: &str, at: &str| {
        json!({
            "id": 5, "node_id": "PSH_x", "before": "ae11", "after": "c0de",
            "ref": format!("refs/heads/{of}"), "timestamp": at, "activity_type": what,
            "actor": { "login": "ada" },
        })
    };
    let branch = |name: &str| json!({ "name": name, "commit": { "sha": "beef", "url": "" }, "protected": false });
    let path = asked.split(['?', ' ']).nth(1).unwrap_or_default();
    match path {
        "/repos/acme/shop" => json!({ "id": 1, "default_branch": "main", "private": false }),
        "/repos/acme/shop/branches" => {
            json!([branch("main"), branch("quiet"), branch("totals")])
        }
        "/repos/acme/shop/activity" => json!([
            act("totals", "push", "2026-12-26T09:09:06Z"),
            act("merged", "branch_deletion", "2026-12-25T09:09:06Z"),
        ]),
        "/repos/acme/shop/pulls" => json!([
            pull(12, "Round totals once", "totals", repo(1, "acme/shop")),
            pull(11, "A dark theme", "theme", repo(2, "ada/shop")),
            pull(10, "From a copy since deleted", "lost", Value::Null),
        ]),
        "/user/repos" if asked.contains("page=1 ") => json!([
            { "full_name": "acme/shop", "private": true, "pushed_at": "2026-12-26T09:09:06Z" },
            { "full_name": "ada/notes", "private": false, "pushed_at": "2026-12-20T09:09:06Z" },
        ]),
        "/user/repos" if asked.contains("page=2 ") => json!([
            { "full_name": "acme/Old-Shop", "private": false, "pushed_at": null },
        ]),
        "/user/repos" => json!([]),
        "/search/issues" => json!({
            "total_count": 3, "incomplete_results": false,
            "items": [{ "number": 12, "comments": 4 }, { "number": 11, "comments": 0 }],
        }),
        "/graphql" => json!({ "data": { "repository": { "pullRequests": { "nodes": [
            { "number": 12, "totalCommentsCount": 6, "statusCheckRollup": { "state": "FAILURE" } },
            { "number": 11, "totalCommentsCount": 1, "statusCheckRollup": null },
            null,
        ] } } } }),
        _ => Value::Null,
    }
}

/// Starts the stub, and says where it is and what it is asked.
async fn github(how: GitHub) -> (String, Asked) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = format!("http://{}", listener.local_addr().unwrap());
    let asked = Asked::default();
    let heard = asked.clone();
    tokio::spawn(async move {
        for _ in 0..MOST_ASKED {
            let Ok((mut stream, _)) = listener.accept().await else {
                return;
            };
            let heard = heard.clone();
            tokio::spawn(async move {
                let mut head = Vec::new();
                while !head.windows(4).any(|end| end == b"\r\n\r\n") && head.len() < 1 << 16 {
                    if stream.read_buf(&mut head).await.unwrap_or(0) == 0 {
                        return;
                    }
                }
                let head = String::from_utf8_lossy(&head).into_owned();
                let line = head.lines().next().unwrap_or_default().to_owned();
                let mut headers = head.lines().filter_map(|line| line.split_once(": "));
                let token = headers
                    .find(|(name, _)| name.eq_ignore_ascii_case("authorization"))
                    .map(|(_, value)| value.to_owned());
                heard.lock().unwrap().push((line.clone(), token.clone()));
                let (status, more, body) = match how {
                    GitHub::Silent => return std::future::pending().await,
                    GitHub::Spent => ("403 Forbidden", "x-ratelimit-remaining: 0\r\n", json!({})),
                    GitHub::Revoked if token.as_deref() == Some("Bearer made-up") => {
                        ("401 Unauthorized", "", json!({}))
                    }
                    GitHub::Private if token.is_none() => ("404 Not Found", "", json!({})),
                    GitHub::Open | GitHub::Private | GitHub::Revoked => {
                        ("200 OK", "", github_says(&line))
                    }
                };
                let body = body.to_string();
                let length = body.len();
                let answer = format!(
                    "HTTP/1.1 {status}\r\ncontent-length: {length}\r\n{more}connection: close\r\n\r\n{body}"
                );
                let _ = stream.write_all(answer.as_bytes()).await;
            });
        }
    });
    (at, asked)
}

/// Runs git at `date`, which a commit it makes has.
fn git(cwd: &Path, date: &str, args: &[&str]) {
    let output = Command::new("git")
        .env("GIT_AUTHOR_DATE", date)
        .env("GIT_COMMITTER_DATE", date)
        .args(["-c", "user.name=amux", "-c", "commit.gpgsign=false"])
        .args(["-c", "user.email=amux@example.invalid"])
        .args(args)
        .current_dir(cwd)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "git {args:?}: {said}");
}

/// A checkout of [`SHOP`] with a branch of its own.
fn checkout(install: &Install) -> PathBuf {
    let root = install.path("shop");
    let (then, now) = ("2026-12-01T09:00:00Z", "2026-12-26T12:00:00Z");
    std::fs::create_dir_all(&root).unwrap();
    git(&root, then, &["init", "-q", "-b", "main"]);
    git(
        &root,
        then,
        &["commit", "-q", "--allow-empty", "-m", "start"],
    );
    let origin = "git@github.com:acme/shop.git";
    git(&root, then, &["remote", "add", "origin", origin]);
    for branch in ["main", "merged"] {
        let there = format!("refs/remotes/origin/{branch}");
        git(&root, then, &["update-ref", &there, "HEAD"]);
    }
    git(&root, then, &["switch", "-q", "-c", "mine"]);
    git(&root, now, &["commit", "-q", "--allow-empty", "-m", "mine"]);
    root
}

type Client = wire::host_service_client::HostServiceClient<node::harness::InMemory>;

fn person(runtime: &Arc<ProfileRuntime>) -> Client {
    let person = Calling::PersonHere(analytics::Client::Mac);
    wire::host_service_client(served_as(runtime, Served::Profile, person))
}

async fn ask(client: &mut Client, of: Of) -> tonic::Streaming<ListStartPointsResponse> {
    let request = wire::ListStartPointsRequest { of: Some(of) };
    client
        .list_start_points(request)
        .await
        .unwrap()
        .into_inner()
}

/// Every answer until the stream ends.
async fn all(client: &mut Client, of: Of) -> Vec<ListStartPointsResponse> {
    let mut said = ask(client, of).await;
    let mut all = Vec::new();
    while let Some(more) = said.message().await.unwrap() {
        all.push(more);
        assert!(all.len() <= 2, "{all:#?}");
    }
    all
}

fn names(said: &ListStartPointsResponse) -> Vec<(&str, bool)> {
    let branches = said.branches.iter();
    branches.map(|at| (&*at.name, at.only_here)).collect()
}

#[tokio::test]
async fn a_repository_nobody_has_here_is_read_from_github_with_no_sign_in() {
    let (at, asked) = github(GitHub::Open).await;
    let install = Install::new();
    let mut launch = quiet_launch();
    launch.github_api = at;
    let daemon = install.start("boot-1", launch).await;
    let runtime = runtime(&daemon, &install);
    let said = all(&mut person(&runtime), Of::Repository(SHOP.into())).await;
    let [said] = &said[..] else {
        panic!("one answer: {said:#?}");
    };
    assert_eq!(said.default_branch, "main");
    assert_eq!(names(said), [("totals", false), ("quiet", false)]);
    let pulls = said.pull_requests.iter();
    let pulls: Vec<_> = pulls
        .map(|at| (at.number, &*at.branch, at.from_outside, at.comments))
        .collect();
    assert_eq!(
        pulls,
        [
            (12, "totals", false, 4),
            (11, "theme", true, 0),
            (10, "lost", true, 0),
        ]
    );
    assert_eq!(said.no_pull_requests, None);
    let asked = asked.lock().unwrap().clone();
    assert!(asked.iter().all(|(_, token)| token.is_none()), "{asked:?}");
    drop(runtime);
    daemon.shutdown().await.unwrap();
}

/// A private one is read with the sign-in sandboxes have, which alone is
/// told of checks.
#[tokio::test]
async fn a_private_repository_is_read_with_the_sign_in_sandboxes_have() {
    let (at, asked) = github(GitHub::Private).await;
    let install = Install::new();
    let mut launch = quiet_launch();
    launch.github_api = at;
    let daemon = install.start("boot-1", launch).await;
    let runtime = runtime(&daemon, &install);
    let mut client = person(&runtime);
    let said = all(&mut client, Of::Repository(SHOP.into())).await;
    assert_eq!(
        said[0].no_pull_requests.as_deref(),
        Some(
            "If this repository is private, sign in to GitHub for sandboxes to list branches \
             and pull requests."
        )
    );
    sign_in_to_github(&runtime, "made-up");
    asked.lock().unwrap().clear();
    let said = all(&mut client, Of::Repository(SHOP.into())).await;
    let first = &said[0].pull_requests[0];
    assert_eq!(
        (first.number, first.comments, first.checks_failing),
        (12, 6, true)
    );
    assert!(!said[0].pull_requests[1].checks_failing);
    let asked = asked.lock().unwrap().clone();
    let signed = |(_, token): &(String, Option<String>)| token.as_deref() == Some("Bearer made-up");
    assert!(asked.iter().all(signed), "{asked:?}");
    drop((client, runtime));
    daemon.shutdown().await.unwrap();
}

/// A device whose `gh` is a pretend one, and what that is signed in with.
fn launch_with_gh(install: &Install) -> (Launch, Vendor) {
    let (vendor, bin) = (Vendor(install.path("vendor")), install.path("bin"));
    std::fs::create_dir_all(&vendor.0).unwrap();
    let plan = Plan::SignIn {
        dir: vendor.0.clone(),
    };
    let fake = provider_fakes::binaries::path(dispatch::BINARY);
    dispatch::install(&fake, &dispatch::program(&bin, "gh"), &plan).unwrap();
    let launch = Launch {
        provider_env: [("PATH".to_owned(), bin.display().to_string())].into(),
        ..quiet_launch()
    };
    (launch, vendor)
}

/// A worktree is made on one device, and needs no sandbox to be set up.
#[tokio::test]
async fn a_folder_of_a_private_repository_is_read_with_the_sign_in_of_its_device() {
    let (at, asked) = github(GitHub::Private).await;
    let install = Install::new();
    let root = checkout(&install);
    let (mut launch, vendor) = launch_with_gh(&install);
    launch.github_api = at;
    let daemon = install.start("boot-1", launch).await;
    let runtime = runtime(&daemon, &install);
    // What sandboxes are signed in with is not for this.
    sign_in_to_github(&runtime, "of-sandboxes");
    let mut client = person(&runtime);
    let folder = Of::Folder(root.to_string_lossy().into_owned());
    let said = all(&mut client, folder.clone()).await;
    let why = said[1].no_pull_requests.as_deref().unwrap_or_default();
    assert!(
        why.starts_with("If this repository is private, sign in with GitHub’s gh on ")
            && why.ends_with(" to list pull requests."),
        "{why}"
    );
    vendor.signed_in_to_github("made-up");
    let said = all(&mut client, folder).await;
    assert_eq!(said[1].pull_requests.len(), 3);
    let asked = asked.lock().unwrap().clone();
    let with = |token: &str| {
        let token = format!("Bearer {token}");
        asked.iter().any(|(_, with)| with.as_ref() == Some(&token))
    };
    assert!(with("made-up") && !with("of-sandboxes"), "{asked:?}");
    drop((client, runtime));
    daemon.shutdown().await.unwrap();
}

fn sign_in_to_github(runtime: &Arc<ProfileRuntime>, token: &str) {
    let sign_in = wire::SharedSignIn {
        sign_in: Some(wire::shared_sign_in::SignIn::Token(token.into())),
        ..Default::default()
    };
    let shared = runtime.shared();
    shared
        .set("sign-in/github", sign_in.encode_to_vec())
        .unwrap();
}

/// GitHub's token has no end of its own: that it was revoked is heard as it is
/// used, and is of that token alone.
#[tokio::test]
async fn a_sign_in_github_refuses_is_signed_out() {
    let (at, _) = github(GitHub::Revoked).await;
    let install = Install::new();
    let mut launch = quiet_launch();
    launch.github_api = at;
    let daemon = install.start("boot-1", launch).await;
    let runtime = runtime(&daemon, &install);
    let works = || {
        runtime.shared().read(|list| {
            let all = node::shared::sign_ins::sign_in_statuses(list, i64::MAX - 1);
            all[0].works
        })
    };
    let mut client = person(&runtime);
    sign_in_to_github(&runtime, "made-up");
    assert!(works());
    all(&mut client, Of::Repository(SHOP.into())).await;
    assert!(!works());
    sign_in_to_github(&runtime, "another");
    all(&mut client, Of::Repository(SHOP.into())).await;
    assert!(works());
    drop((client, runtime));
    daemon.shutdown().await.unwrap();
}

/// A phone with no computer has no other way to name one.
#[tokio::test]
async fn a_person_picks_from_the_repositories_their_sign_in_can_open() {
    let (at, _) = github(GitHub::Private).await;
    let install = Install::new();
    let mut launch = quiet_launch();
    launch.github_api = at;
    let daemon = install.start("boot-1", launch).await;
    let runtime = runtime(&daemon, &install);
    let person = Calling::PersonHere(analytics::Client::Ios);
    let mut client = wire::sandbox_service_client(served_as(&runtime, Served::Profile, person));
    let mut list = async |query: &str| {
        let query = query.to_owned();
        let request = wire::ListGitHubRepositoriesRequest { query };
        let said = client.list_git_hub_repositories(request).await.unwrap();
        let said = said.into_inner();
        let found = said.repositories.iter();
        let found: Vec<_> = found
            .map(|at| (at.address.clone(), at.is_private))
            .collect();
        (found, said.trouble())
    };
    let of = |all: &[(&str, bool)]| -> Vec<_> {
        let all = all.iter().map(|(at, private)| ((*at).to_owned(), *private));
        all.collect()
    };
    assert_eq!(list("").await, (of(&[]), wire::GitHubTrouble::SignIn));
    sign_in_to_github(&runtime, "made-up");
    let shop = ("github.com/acme/shop", true);
    let last = of(&[shop, ("github.com/ada/notes", false)]);
    assert_eq!(list("").await, (last, wire::GitHubTrouble::Unspecified));
    let named = of(&[shop, ("github.com/acme/old-shop", false)]);
    assert_eq!(
        list("sHop").await,
        (named, wire::GitHubTrouble::Unspecified)
    );
    drop((client, runtime));
    daemon.shutdown().await.unwrap();
}

/// The checkout's branches come while GitHub is still being asked, and when
/// it never answers the list ends saying so.
#[tokio::test]
async fn a_silent_github_holds_up_no_branch_of_a_checkout() {
    let (at, _) = github(GitHub::Silent).await;
    let install = Install::new();
    let root = checkout(&install);
    let (mut launch, _) = launch_with_gh(&install);
    launch.github_api = at;
    let daemon = install.start("boot-1", launch).await;
    let runtime = runtime(&daemon, &install);
    let mut client = person(&runtime);
    let folder = root.to_string_lossy().into_owned();
    let began = std::time::Instant::now();
    let mut said = ask(&mut client, Of::Folder(folder)).await;
    let first = said.message().await.unwrap().unwrap();
    let first_after = began.elapsed();
    assert_eq!(names(&first), [("mine", true), ("merged", false)]);
    assert!(first.branches[0].checked_out);
    assert_eq!(first.branches[0].unpushed_commits, 1);
    assert_eq!(first.no_pull_requests, None, "it is still asked");
    let last = said.message().await.unwrap().unwrap();
    assert!(first_after < began.elapsed() / 2, "{first_after:?}");
    assert_eq!(last.branches, first.branches);
    assert_eq!(
        last.no_pull_requests.as_deref(),
        Some("GitHub didn’t answer, so pull requests aren’t listed. Type a pull request’s number.")
    );
    assert!(said.message().await.unwrap().is_none());
    drop((said, client, runtime));
    daemon.shutdown().await.unwrap();
}

#[tokio::test]
async fn a_checkout_is_told_what_became_of_its_branches_and_an_agent_is_told_nothing() {
    let (at, _) = github(GitHub::Open).await;
    let install = Install::new();
    let root = checkout(&install);
    let (mut launch, _) = launch_with_gh(&install);
    launch.github_api = at;
    let daemon = install.start("boot-1", launch).await;
    let runtime = runtime(&daemon, &install);
    let folder = Of::Folder(root.to_string_lossy().into_owned());
    let said = all(&mut person(&runtime), folder.clone()).await;
    assert_eq!(said.len(), 2);
    // `merged` was deleted there, and is only a memory here. The newest is a
    // commit made here after what was pushed there.
    assert_eq!(
        names(&said[1]),
        [("mine", true), ("totals", false), ("quiet", false)]
    );
    assert_eq!(said[1].pull_requests.len(), 3);

    let nowhere = Of::Folder(install.path("").to_string_lossy().into_owned());
    let request = wire::ListStartPointsRequest { of: Some(nowhere) };
    let refused = person(&runtime).list_start_points(request).await;
    assert_eq!(refused.unwrap_err().code(), tonic::Code::FailedPrecondition);

    let agent = Calling::Agent {
        host: runtime.host(),
        agent: uuid::Uuid::from_u128(7),
        name: "fix".into(),
        incarnation: 1,
        provider: "claude".into(),
        permission: None,
    };
    let served = served_as(&runtime, Served::Profile, agent);
    let request = wire::ListStartPointsRequest { of: Some(folder) };
    let refused = wire::host_service_client(served)
        .list_start_points(request)
        .await;
    assert_eq!(refused.unwrap_err().code(), tonic::Code::PermissionDenied);
    drop(runtime);
    daemon.shutdown().await.unwrap();
}

#[tokio::test]
async fn too_many_questions_are_told_from_a_refusal() {
    let (at, _) = github(GitHub::Spent).await;
    let install = Install::new();
    let mut launch = quiet_launch();
    launch.github_api = at;
    let daemon = install.start("boot-1", launch).await;
    let runtime = runtime(&daemon, &install);
    let mut client = person(&runtime);
    let said = all(&mut client, Of::Repository(SHOP.into())).await;
    let why = said[0].no_pull_requests.as_deref().unwrap_or_default();
    assert!(
        why.starts_with("GitHub answers little without a sign-in."),
        "{why}"
    );
    // One that is not on GitHub is not asked of it.
    let elsewhere = Of::Repository("git.example.com/acme/shop".into());
    let said = all(&mut client, elsewhere).await;
    let why = said[0].no_pull_requests.as_deref().unwrap_or_default();
    assert!(why.starts_with("This device has no copy"), "{why}");
    drop((client, runtime));
    daemon.shutdown().await.unwrap();
}
