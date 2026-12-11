//! Chats a person had outside amux, in Claude Code or Codex: which the host
//! lists, and continuing one as a copy that waits, stopped, until it is
//! written to. The session files are seeded under the installation's own
//! home, in the shapes the real tools write.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use prost::Message;
use support::*;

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

/// Directory name Claude Code uses under `.claude/projects/` for `folder`
/// (replaces path separators and drive colons so Windows paths stay a single
/// relative directory component).
fn claude_project_dir(folder: &str) -> String {
    folder.replace(['/', '\\', ':'], "-")
}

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
    let dir = home
        .join(".claude")
        .join("projects")
        .join(claude_project_dir(folder));
    std::fs::create_dir_all(&dir).unwrap();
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
    let path = dir.join(format!("{session}.jsonl"));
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

/// A machine with a little of everything: chats a person drove, in a
/// terminal or an app, and what a program or amux itself left behind.
fn seed(install: &Install, work: &str) {
    let home = home(install);
    claude_log(&home, "c-terminal", work, "cli", 3, 2 * HOUR);
    claude_log(
        &home,
        "c-desktop",
        "/elsewhere/site",
        "claude-desktop",
        1,
        3 * HOUR,
    );
    // A program's one-prompt run through the SDK, and an empty log.
    claude_log(&home, "c-script", work, "sdk-cli", 1, HOUR);
    claude_log(&home, "c-empty", work, "cli", 0, HOUR);
    // A subagent's log lives under its session and is never a chat.
    let sub = home
        .join(".claude/projects")
        .join(claude_project_dir(work))
        .join("c-terminal/subagents");
    std::fs::create_dir_all(&sub).unwrap();
    let cwd = serde_json::to_string(work).unwrap();
    std::fs::write(
        sub.join("agent-1.jsonl"),
        format!(
            r#"{{"type":"user","sessionId":"c-terminal","cwd":{cwd},"entrypoint":"cli","timestamp":"{}","isSidechain":true,"message":{{"role":"user","content":"look around"}}}}"#,
            stamp(HOUR)
        ),
    )
    .unwrap();
    codex_rollout(
        &home,
        "x-cli",
        work,
        "codex_cli_rs",
        r#""cli""#,
        2,
        4 * HOUR,
    );
    codex_rollout(&home, "x-exec", work, "codex_exec", r#""exec""#, 1, HOUR);
    codex_rollout(
        &home,
        "x-sub",
        work,
        "codex_cli_rs",
        r#"{"subagent":"review"}"#,
        1,
        HOUR,
    );
    codex_rollout(&home, "x-amux", work, "amux", r#""vscode""#, 3, HOUR);
    // Older than setup brings in, but still listed.
    codex_rollout(
        &home,
        "x-old",
        work,
        "Codex Desktop",
        r#""vscode""#,
        2,
        20 * DAY,
    );
}

/// The chats a person drove are listed newest first; scripted one-prompt
/// runs, empty logs, subagents and amux's own threads are not.
#[tokio::test(flavor = "multi_thread")]
async fn the_chats_a_person_had_are_listed_newest_first() {
    let install = Install::new();
    let work = install.work.to_string_lossy().into_owned();
    seed(&install, &work);
    let daemon = install
        .start("boot-1", install.launch("idle", vec![]))
        .await;
    let runtime = runtime(&daemon, &install);

    let listed = runtime.outside_chats("", 0).await.unwrap();
    let sessions: Vec<&str> = listed.iter().map(|chat| chat.session.as_str()).collect();
    assert_eq!(
        sessions,
        ["c-terminal", "c-desktop", "x-cli", "x-old"],
        "{listed:#?}"
    );
    assert_eq!(listed[0].provider, "claude");
    assert_eq!(listed[0].prompts, 3);
    assert_eq!(listed[0].title, "prompt 0 of c-terminal");
    assert_eq!(listed[2].provider, "codex");
    assert_eq!(listed[2].title, "codex prompt 0");

    // In one folder, and over the wire.
    let mut host = wire::host_service_client(served_to(&runtime, None).await);
    let here = host
        .list_outside_chats(wire::ListOutsideChatsRequest {
            folder: work.clone(),
            limit: 2,
        })
        .await
        .unwrap()
        .into_inner()
        .chats;
    let sessions: Vec<&str> = here.iter().map(|chat| chat.session.as_str()).collect();
    assert_eq!(sessions, ["c-terminal", "x-cli"]);

    drop(runtime);
    daemon.shutdown().await.unwrap();
}

/// A copy that waits starts no process: its row is stopped, sorted by the
/// chat's last activity and titled after it, and its first resume forks
/// the outside chat. The original's bytes never change, and once a chat is
/// one of this host's agents it is listed no more.
#[tokio::test(flavor = "multi_thread")]
async fn a_waiting_copy_is_stopped_until_written_to_and_leaves_the_original_alone() {
    let install = Install::new();
    let work = install.work.to_string_lossy().into_owned();
    let original = claude_log(&home(&install), "c-terminal", &work, "cli", 2, 2 * HOUR);
    let before = std::fs::read(&original).unwrap();
    let daemon = install
        .start("boot-1", install.launch("idle", vec![]))
        .await;
    let runtime = runtime(&daemon, &install);
    let chat = runtime.outside_chats("", 0).await.unwrap().remove(0);

    let created = runtime
        .spawn(
            wire::CreateAgentRequest {
                name: None,
                folder: String::new(),
                continue_from: Some(wire::ContinueFrom {
                    session: chat.session.clone(),
                    folder: chat.folder.clone(),
                    when_written_to: true,
                    last_active_ms: chat.last_active_ms,
                    title: chat.title.clone(),
                }),
                ..create(&install.work, "unused", None)
            },
            None,
        )
        .await
        .unwrap();
    let id = id_of(&created);
    assert_eq!(created.lifecycle, wire::Lifecycle::Exited as i32);
    assert_eq!(created.exit_cause(), wire::ExitCause::Stopped);
    assert_eq!(
        u64::try_from(created.status().phase_since_ms).unwrap(),
        chat.last_active_ms,
        "sorted by when the chat was last active, not when it came in"
    );
    assert_eq!(created.title(), Some("prompt 0 of c-terminal"));
    assert!(!runtime.live().contains(&id), "no process starts");

    let spec = wire::AgentSpec::decode(
        std::fs::read(install.agent_dir(id).join("spec.1"))
            .unwrap()
            .as_slice(),
    )
    .unwrap();
    let fork = spec.fork.expect("the spec carries the fork");
    assert_eq!((fork.session.as_str(), fork.outside), ("c-terminal", true));
    assert_eq!(spec.folder, created.folder);

    // A chat amux already has is listed no more, and a second copy is
    // refused.
    assert!(runtime.outside_chats("", 0).await.unwrap().is_empty());
    let again = runtime
        .spawn(
            wire::CreateAgentRequest {
                continue_from: Some(wire::ContinueFrom {
                    session: chat.session.clone(),
                    ..Default::default()
                }),
                ..create(&install.work, "again", None)
            },
            None,
        )
        .await
        .unwrap_err();
    assert_eq!(again.code(), tonic::Code::InvalidArgument, "{again:?}");

    // Written to, it starts on a fork of the chat.
    wire::agent_service_client(served_to(&runtime, None).await)
        .resume_agent(wire::ResumeAgentRequest {
            agent_id: id.as_bytes().to_vec(),
            initial_prompt: Some(submission(b"p1", "carry on")),
        })
        .await
        .unwrap();
    let resumed = wire::AgentSpec::decode(
        std::fs::read(install.agent_dir(id).join("spec.2"))
            .unwrap()
            .as_slice(),
    )
    .unwrap();
    assert_eq!(
        resumed.fork.map(|fork| (fork.session, fork.outside)),
        Some(("c-terminal".to_owned(), true)),
        "the first resume forks the outside chat"
    );
    assert_eq!(
        std::fs::read(&original).unwrap(),
        before,
        "the original is untouched"
    );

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

/// Setup's Repositories step, done with its box ticked, brings in the ten
/// newest chats from the last fourteen days in the repositories kept, each
/// stopped until written to, and only the first time it is answered.
#[tokio::test(flavor = "multi_thread")]
async fn setup_brings_in_the_ten_newest_recent_chats_in_the_kept_repositories_once() {
    use wire::installation_service_server::InstallationService as _;
    let install = Install::new();
    let work = install.work.to_string_lossy().into_owned();
    let home = home(&install);
    for n in 1..=11u32 {
        claude_log(&home, &format!("c-{n:02}"), &work, "cli", 2, HOUR * n);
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
    codex_rollout(
        &home,
        "x-old",
        &work,
        "codex_cli_rs",
        r#""cli""#,
        2,
        20 * DAY,
    );
    claude_log(&home, "c-elsewhere", "/elsewhere/site", "cli", 2, HOUR / 2);
    let daemon = install
        .start("boot-1", install.launch("idle", vec![]))
        .await;
    let runtime = runtime(&daemon, &install);
    let door = daemon.front_door();

    // Setup names the agents it found chats from.
    let mut steps = door
        .subscribe_onboarding(tonic::Request::new(
            wire::SubscribeOnboardingRequest::default(),
        ))
        .await
        .unwrap()
        .into_inner();
    let found = loop {
        let onboarding = futures_util::StreamExt::next(&mut steps)
            .await
            .expect("the steps")
            .unwrap()
            .onboarding
            .unwrap();
        if !onboarding.outside_chat_agents.is_empty() {
            break onboarding.outside_chat_agents;
        }
    };
    assert_eq!(found, ["Claude Code", "Codex"]);

    wire::host_service_client(served_to(&runtime, None).await)
        .pin_folder(wire::PinFolderRequest {
            path: work.clone(),
            pinned: true,
        })
        .await
        .unwrap();
    let done = || {
        tonic::Request::new(wire::AnswerOnboardingRequest {
            answer: Some(wire::answer_onboarding_request::Answer::Done(
                wire::OnboardingStepId::Repositories as i32,
            )),
            bring_in_recent_chats: true,
            ..Default::default()
        })
    };
    door.answer_onboarding(done()).await.unwrap();

    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    let rows = loop {
        let rows = runtime
            .read_store(|store| store.agents().unwrap())
            .await
            .unwrap();
        if rows.len() >= 10 || tokio::time::Instant::now() > deadline {
            break rows;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    assert_eq!(rows.len(), 10, "the ten newest");
    assert!(
        rows.iter()
            .all(|row| row.lifecycle == wire::Lifecycle::Exited as i32
                && row.exit_cause == wire::ExitCause::Stopped as i32),
        "each waits, stopped"
    );
    assert!(runtime.live().is_empty(), "no process starts");
    // What is left to continue: the two past the ten newest, the one too
    // old, and the one outside the repositories kept. An agent's row is
    // stored a moment before the spec naming its chat, so the list settles
    // once the last of the ten has both.
    let left = loop {
        let left: Vec<String> = runtime
            .outside_chats("", 0)
            .await
            .unwrap()
            .into_iter()
            .map(|chat| chat.session)
            .collect();
        if left.len() <= 4 || tokio::time::Instant::now() > deadline {
            break left;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    assert_eq!(left, ["c-elsewhere", "c-10", "c-11", "x-old"]);

    // Answered again, nothing more comes in.
    door.answer_onboarding(done()).await.unwrap();
    let again = runtime
        .read_store(|store| store.agents().unwrap().len())
        .await
        .unwrap();
    assert_eq!(again, 10);

    drop(runtime);
    daemon.shutdown().await.unwrap();
}
