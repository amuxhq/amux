//! Chats a person had outside amux, in Claude Code or Codex: setup counting
//! and bringing in the recent ones as copies that wait, stopped, until they
//! are written to, and a create continuing one. The session files are seeded
//! under the installation's own home, in the shapes the real tools write.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use prost::Message;
use support::*;
use wire::answer_onboarding_request::Answer;
use wire::create_agent_request::ContinueFrom;

use crate::support;

fn now_ms() -> u64 {
    u64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis(),
    )
    .unwrap()
}

/// An RFC 3339 time `ago` before now, as both tools write it.
fn stamp(ago: Duration) -> String {
    let ms = now_ms() - u64::try_from(ago.as_millis()).unwrap();
    let secs = i64::try_from(ms / 1000).unwrap();
    let days = secs.div_euclid(86_400);
    let rest = secs.rem_euclid(86_400);
    // Days to a civil date (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60,
        ms % 1000
    )
}

const HOUR: Duration = Duration::from_secs(3600);
const DAY: Duration = Duration::from_secs(24 * 3600);

/// Writes a Claude Code session log under `home` with `prompts` prompts,
/// each answered, the last `ago` before now.
fn claude_log(
    home: &Path,
    session: &str,
    folder: &str,
    entrypoint: &str,
    prompts: u32,
    ago: Duration,
) -> PathBuf {
    let path = provider_fakes::playback::transcript_path(
        &home.join(".claude"),
        Path::new(folder),
        session,
    );
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let cwd = serde_json::to_string(folder).unwrap();
    let mut log = String::new();
    for n in 0..prompts {
        let at = stamp(ago + HOUR * (prompts - n));
        log += &format!(
            r#"{{"type":"user","sessionId":"{session}","cwd":{cwd},"entrypoint":"{entrypoint}","timestamp":"{at}","isSidechain":false,"message":{{"role":"user","content":"prompt {n} of {session}"}}}}"#
        );
        log += "\n";
        log += &format!(
            r#"{{"type":"assistant","sessionId":"{session}","cwd":{cwd},"timestamp":"{at}","isSidechain":false,"message":{{"id":"m{n}","content":[{{"type":"text","text":"reply {n}"}}]}}}}"#
        );
        log += "\n";
    }
    let last = stamp(ago);
    log += &format!(
        r#"{{"type":"assistant","sessionId":"{session}","cwd":{cwd},"timestamp":"{last}","isSidechain":false,"message":{{"id":"end","content":[{{"type":"text","text":"done"}}]}}}}"#
    );
    log += "\n";
    write_at(&path, &log, ago);
    path
}

/// Writes a Codex rollout under `home`, `ago` before now.
fn codex_rollout(
    home: &Path,
    session: &str,
    folder: &str,
    originator: &str,
    source: &str,
    prompts: u32,
    ago: Duration,
) -> PathBuf {
    let dir = home
        .join(".codex")
        .join("sessions")
        .join("2026")
        .join("12")
        .join("01");
    std::fs::create_dir_all(&dir).unwrap();
    let start = stamp(ago + HOUR);
    let cwd = serde_json::to_string(folder).unwrap();
    let mut log = format!(
        r#"{{"timestamp":"{start}","type":"session_meta","payload":{{"id":"{session}","cwd":{cwd},"originator":"{originator}","source":{source},"thread_source":"user"}}}}"#
    );
    log += "\n";
    for n in 0..prompts {
        let at = stamp(ago);
        log += &format!(
            r#"{{"timestamp":"{at}","type":"event_msg","payload":{{"type":"item_completed","item":{{"type":"UserMessage","id":"u{n}","content":[{{"type":"text","text":"codex prompt {n}"}}]}}}}}}"#
        );
        log += "\n";
        log += &format!(
            r#"{{"timestamp":"{at}","type":"event_msg","payload":{{"type":"item_completed","item":{{"type":"AgentMessage","id":"a{n}","phase":"final_answer","content":[{{"type":"Text","text":"codex reply {n}"}}]}}}}}}"#
        );
        log += "\n";
    }
    let path = dir.join(format!("rollout-2026-12-01T10-00-00-{session}.jsonl"));
    write_at(&path, &log, ago);
    path
}

/// Writes a session file last modified `ago`, as its tool left it.
fn write_at(path: &Path, text: &str, ago: Duration) {
    std::fs::write(path, text).unwrap();
    std::fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(SystemTime::now() - ago)
        .unwrap();
}

fn home(install: &Install) -> PathBuf {
    install.path("home")
}

/// What agents start with, their providers keeping their files under the
/// installation's own home, where the chats are seeded.
fn at_home(install: &Install) -> node::Launch {
    let never = wait_for(&install.path("never"));
    let mut launch = install.launch("held", vec![never]);
    for (name, folder) in [("CLAUDE_CONFIG_DIR", ".claude"), ("CODEX_HOME", ".codex")] {
        launch.provider_env.insert(
            name.to_owned(),
            home(install).join(folder).to_string_lossy().into_owned(),
        );
    }
    launch
}

/// What an agent's chat holds: each item's key and text, in order.
async fn shown(runtime: &node::ProfileRuntime, id: uuid::Uuid) -> Vec<(String, String)> {
    let key = store::AgentKey::new(runtime.host().as_bytes(), id.as_bytes());
    runtime
        .read_store(move |store| store.last_n(&key, 100).unwrap())
        .await
        .unwrap()
        .into_iter()
        .map(|item| (item.key, item.text))
        .collect()
}

fn texts(items: &[(String, String)]) -> Vec<(&str, &str)> {
    items
        .iter()
        .map(|(key, text)| (key.as_str(), text.as_str()))
        .collect()
}

/// Subscribes to setup's steps with a screen shown, and waits for the recent
/// chats it counts.
async fn counted(door: &node::FrontDoor) -> Vec<(String, u32)> {
    use wire::installation_service_server::InstallationService as _;
    let mut steps = door
        .subscribe_onboarding(tonic::Request::new(
            wire::SubscribeOnboardingRequest::default(),
        ))
        .await
        .unwrap()
        .into_inner();
    answer(
        door,
        Answer::Shown(wire::OnboardingStepId::Repositories as i32),
    )
    .await;
    loop {
        let onboarding = futures_util::StreamExt::next(&mut steps)
            .await
            .expect("the steps")
            .unwrap()
            .onboarding
            .unwrap();
        if !onboarding.recent_chats.is_empty() {
            return onboarding
                .recent_chats
                .into_iter()
                .map(|recent| (recent.folder, recent.chats))
                .collect();
        }
    }
}

async fn answer(door: &node::FrontDoor, answer: Answer) -> wire::Onboarding {
    use wire::installation_service_server::InstallationService as _;
    door.answer_onboarding(tonic::Request::new(wire::AnswerOnboardingRequest {
        profile_id: Vec::new(),
        answer: Some(answer),
    }))
    .await
    .unwrap()
    .into_inner()
    .onboarding
    .unwrap()
}

/// Keeps `folder` and confirms Repositories with the box ticked.
async fn keep(door: &node::FrontDoor, runtime: &Arc<node::ProfileRuntime>, folder: &str) {
    runtime.pin_folder(folder, true).await.unwrap();
    bring_in(door).await;
}

async fn bring_in(door: &node::FrontDoor) -> wire::Onboarding {
    answer(
        door,
        Answer::RepositoriesKept(wire::RepositoriesKept {
            bring_in_recent_chats: true,
        }),
    )
    .await
}

/// The agents brought in, once there are `count`, the last active first.
async fn brought_in(runtime: &node::ProfileRuntime, count: usize) -> Vec<store::AgentRow> {
    until("the chats to come in", || async {
        let mut rows = runtime
            .read_store(|store| store.agents().unwrap())
            .await
            .unwrap();
        rows.sort_by_key(|row| std::cmp::Reverse(row.status.phase_since_ms));
        match rows.len() {
            len if len >= count => Ok(rows),
            len => Err(format!("{len} so far")),
        }
    })
    .await
    .unwrap()
}

fn id_in(row: &store::AgentRow) -> uuid::Uuid {
    uuid::Uuid::from_slice(&row.agent.agent).unwrap()
}

/// An agent's spec for one of its incarnations, once written: a row is
/// stored a moment before the spec naming its chat.
async fn spec_of(install: &Install, id: uuid::Uuid, incarnation: u32) -> wire::AgentSpec {
    let path = install.agent_dir(id).join(format!("spec.{incarnation}"));
    until("the spec", || async {
        std::fs::read(&path).map_err(|error| error.to_string())
    })
    .await
    .map(|bytes| wire::AgentSpec::decode(bytes.as_slice()).unwrap())
    .unwrap()
}

/// A repository at the installation's work folder, and a worktree of it.
fn repository(install: &Install) -> (String, String) {
    let work = os::fs::canonical(&install.work).unwrap();
    let linked = work.join(".git/worktrees/feature");
    std::fs::create_dir_all(&linked).unwrap();
    let worktree = work.with_file_name("work-feature");
    std::fs::create_dir_all(&worktree).unwrap();
    std::fs::write(
        worktree.join(".git"),
        format!("gitdir: {}\n", linked.display()),
    )
    .unwrap();
    let text = |path: PathBuf| path.to_str().unwrap().to_owned();
    (text(work), text(worktree))
}

/// What a program, a subagent or amux itself left behind, chats whose
/// folder has gone and ones from before the last two weeks: none of them a
/// chat to bring in.
fn seed_the_rest(install: &Install, work: &str) {
    let home = home(install);
    claude_log(&home, "c-script", work, "sdk-cli", 3, HOUR);
    claude_log(&home, "c-empty", work, "cli", 0, HOUR);
    claude_log(&home, "c-gone", "/no/such/folder", "cli", 2, HOUR);
    let parent =
        provider_fakes::playback::transcript_path(&home.join(".claude"), Path::new(work), "c-01");
    let sub = parent.with_extension("").join("subagents");
    let cwd = serde_json::to_string(work).unwrap();
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::write(
        sub.join("agent-1.jsonl"),
        format!(
            r#"{{"type":"user","sessionId":"c-01","cwd":{cwd},"entrypoint":"cli","timestamp":"{}","isSidechain":true,"message":{{"role":"user","content":"look around"}}}}"#,
            stamp(HOUR)
        ),
    )
    .unwrap();
    for (session, originator, source, ago) in [
        ("x-exec", "codex_exec", r#""exec""#, HOUR),
        ("x-sub", "codex_cli_rs", r#"{"subagent":"review"}"#, HOUR),
        ("x-amux", "amux", r#""vscode""#, HOUR),
        ("x-old", "codex_cli_rs", r#""cli""#, 20 * DAY),
    ] {
        codex_rollout(&home, session, work, originator, source, 2, ago);
    }
}

/// Setup counts the recent chats a person drove by repository, a worktree's
/// with its main clone's, and confirming Repositories brings in the ten
/// newest from the repositories kept, once, each stopped.
#[tokio::test(flavor = "multi_thread")]
async fn setup_counts_recent_chats_and_brings_in_the_ten_newest_once() {
    let install = Install::new();
    let (work, worktree) = repository(&install);
    let elsewhere = install.path("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    let elsewhere = os::fs::canonical(&elsewhere).unwrap();
    let elsewhere = elsewhere.to_str().unwrap();
    let home = home(&install);
    for n in 1..=11u32 {
        let folder = if n == 5 { &worktree } else { &work };
        claude_log(&home, &format!("c-{n:02}"), folder, "cli", 2, HOUR * n);
    }
    codex_rollout(
        &home,
        "x-cli",
        &work,
        "codex_cli_rs",
        r#""cli""#,
        2,
        HOUR * 5 + HOUR / 2,
    );
    claude_log(
        &home,
        "c-elsewhere",
        elsewhere,
        "claude-desktop",
        2,
        HOUR / 2,
    );
    seed_the_rest(&install, &work);
    let daemon = install
        .start("boot-1", install.launch("idle", vec![]))
        .await;
    let runtime = runtime(&daemon, &install);
    let door = daemon.front_door();

    let mut expected = vec![(work.clone(), 12), (elsewhere.to_owned(), 1)];
    expected.sort();
    assert_eq!(counted(&door).await, expected);

    keep(&door, &runtime, &work).await;
    let rows = brought_in(&runtime, 10).await;
    let mut sessions = Vec::new();
    for row in &rows {
        let spec = spec_of(&install, id_in(row), 1).await;
        let session = spec.fork.unwrap().session;
        let ran_in = if session == "c-05" { &worktree } else { &work };
        assert_eq!(&spec.folder, ran_in, "{session}");
        sessions.push(session);
    }
    assert_eq!(
        sessions,
        [
            "c-01", "c-02", "c-03", "c-04", "c-05", "x-cli", "c-06", "c-07", "c-08", "c-09"
        ]
    );
    assert!(
        rows.iter()
            .all(|row| row.lifecycle == wire::Lifecycle::Exited as i32
                && row.exit_cause == wire::ExitCause::Stopped as i32),
        "each waits, stopped"
    );
    assert!(runtime.live().is_empty(), "no process starts");

    // Answered again, nothing more comes in, and nothing more is offered.
    let after = bring_in(&door).await;
    assert!(after.recent_chats.is_empty(), "{after:?}");
    assert_eq!(brought_in(&runtime, 10).await.len(), 10);

    drop(runtime);
    daemon.shutdown().await.unwrap();
}

/// A chat brought in shows the turns it had, under its provider's title and
/// in its place among the agents, and starts no process. Written to, it
/// starts on a fork with the new prompt below those turns. The original's
/// bytes never change.
#[tokio::test(flavor = "multi_thread")]
async fn a_chat_brought_in_waits_until_written_to_and_leaves_the_original_alone() {
    let install = Install::new();
    let (work, _) = repository(&install);
    let home = home(&install);
    let original = claude_log(&home, "c-terminal", &work, "cli", 2, 2 * HOUR);
    let mut log = std::fs::read_to_string(&original).unwrap();
    log += "{\"type\":\"ai-title\",\"aiTitle\":\"Counting prompts\"}\n";
    write_at(&original, &log, 2 * HOUR);
    codex_rollout(
        &home,
        "x-cli",
        &work,
        "codex_cli_rs",
        r#""cli""#,
        2,
        4 * HOUR,
    );
    let daemon = install.start("boot-1", at_home(&install)).await;
    let runtime = runtime(&daemon, &install);
    keep(&daemon.front_door(), &runtime, &work).await;
    let rows = brought_in(&runtime, 2).await;
    let (claude, codex) = (&rows[0], &rows[1]);
    let history = [
        ("continued:0:prompt", "prompt 0 of c-terminal"),
        ("continued:0:reply", "reply 0"),
        ("continued:1:prompt", "prompt 1 of c-terminal"),
        ("continued:1:reply", "done"),
    ];
    for (row, title, ago, turns) in [
        (claude, "Counting prompts", 2 * HOUR, history),
        (
            codex,
            "codex prompt 0",
            4 * HOUR,
            [
                ("continued:0:prompt", "codex prompt 0"),
                ("continued:0:reply", "codex reply 0"),
                ("continued:1:prompt", "codex prompt 1"),
                ("continued:1:reply", "codex reply 1"),
            ],
        ),
    ] {
        assert_eq!(row.title.as_deref(), Some(title));
        let since = now_ms() - u64::try_from(row.status.phase_since_ms).unwrap();
        let ago = u64::try_from(ago.as_millis()).unwrap();
        assert!(
            (ago..ago + 60_000).contains(&since),
            "{title}: {since}ms ago"
        );
        until("its earlier turns", || async {
            let shown = shown(&runtime, id_in(row)).await;
            match texts(&shown) == turns {
                true => Ok(()),
                false => Err(format!("{shown:?}")),
            }
        })
        .await
        .unwrap();
    }
    assert!(runtime.live().is_empty(), "no process starts");

    let id = id_in(claude);
    wire::agent_service_client(served_to(&runtime, None).await)
        .resume_agent(wire::ResumeAgentRequest {
            agent_id: id.as_bytes().to_vec(),
            initial_prompt: Some(submission(b"p1", "carry on")),
        })
        .await
        .unwrap();
    let fork = spec_of(&install, id, 2).await.fork.unwrap();
    assert_eq!((fork.session.as_str(), fork.outside), ("c-terminal", true));
    // The copy's own process draws the same turns again in their places,
    // and the new prompt goes below them.
    until("the new prompt to be drawn", || async {
        let now = shown(&runtime, id).await;
        match now.iter().any(|(_, text)| text == "carry on") {
            true => Ok(()),
            false => Err(format!("{now:?}")),
        }
    })
    .await
    .unwrap();
    let now = shown(&runtime, id).await;
    assert_eq!(texts(&now)[..history.len()], history);
    let drawn_again = now
        .iter()
        .filter(|(key, _)| key.starts_with("continued"))
        .count();
    assert_eq!(drawn_again, history.len(), "{now:?}");
    assert_eq!(
        std::fs::read_to_string(&original).unwrap(),
        log,
        "the original is untouched"
    );

    kill_all(&runtime).await;
    drop(runtime);
    daemon.shutdown().await.unwrap();
}

/// A create continues the newest chat in its folder, or the one it names,
/// and starts at once; a folder without one is refused.
#[tokio::test(flavor = "multi_thread")]
async fn a_create_continues_the_newest_chat_in_the_folder_or_the_one_named() {
    let install = Install::new();
    let (work, worktree) = repository(&install);
    let home = home(&install);
    claude_log(&home, "c-older", &work, "cli", 2, 40 * DAY);
    claude_log(&home, "c-newer", &work, "cli", 1, 30 * DAY);
    claude_log(&home, "c-worktree", &worktree, "cli", 1, HOUR);
    let daemon = install.start("boot-1", at_home(&install)).await;
    let runtime = runtime(&daemon, &install);
    let start = |provider: &str, chat| {
        let request = wire::CreateAgentRequest {
            provider: provider.to_owned(),
            continue_from: Some(chat),
            ..create(&install.work, "unused", None)
        };
        runtime.spawn(
            wire::CreateAgentRequest {
                name: None,
                ..request
            },
            None,
        )
    };
    for (chat, session) in [
        (ContinueFrom::NewestSession(wire::Empty {}), "c-newer"),
        (ContinueFrom::Session("c-older".into()), "c-older"),
    ] {
        let made = start(wire::agents::CLAUDE, chat).await.unwrap();
        let id = id_of(&made);
        assert!(runtime.live().contains(&id), "{made:?}");
        let fork = spec_of(&install, id, 1).await.fork.unwrap();
        assert_eq!((fork.session.as_str(), fork.outside), (session, true));
    }
    let none = start(
        wire::agents::CODEX,
        ContinueFrom::NewestSession(wire::Empty {}),
    )
    .await
    .unwrap_err();
    assert_eq!(none.code(), tonic::Code::InvalidArgument, "{none:?}");
    assert!(none.message().contains("no Codex chat"), "{none:?}");

    kill_all(&runtime).await;
    drop(runtime);
    daemon.shutdown().await.unwrap();
}

/// Arguments amux sets itself are refused after `--`, naming what to use.
#[tokio::test(flavor = "multi_thread")]
async fn a_provider_argument_amux_owns_is_refused_with_its_replacement() {
    let install = Install::new();
    let daemon = install
        .start("boot-1", install.launch("idle", vec![]))
        .await;
    let runtime = runtime(&daemon, &install);
    for args in [
        vec!["--resume".to_owned(), "abc".to_owned()],
        vec!["--session-id=abc".to_owned()],
        vec!["-c".to_owned()],
    ] {
        let refused = runtime
            .spawn(
                wire::CreateAgentRequest {
                    args: args.clone(),
                    ..create(&install.work, "reserved", None)
                },
                None,
            )
            .await
            .unwrap_err();
        assert_eq!(refused.code(), tonic::Code::InvalidArgument, "{args:?}");
        assert!(
            refused.message().contains("amux sets"),
            "{args:?}: {}",
            refused.message()
        );
    }
    drop(runtime);
    daemon.shutdown().await.unwrap();
}
