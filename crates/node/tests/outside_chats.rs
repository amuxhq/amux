//! Chats a person had outside amux: setup counting and bringing in the
//! recent ones as copies that sleep, drawn, until they are written to, and a
//! create continuing one. Claude's are transcripts seeded under the
//! installation's own home in the shape Claude writes; Codex and the ACP
//! agent list and copy the ones their script says they have.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use prost::Message;
use provider_fakes::script::{AcpAgent, PastChat, SCRIPT_ENV, Script, Step};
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

/// The id Claude knows the chat a test calls `name` by: Claude's are UUIDs.
fn claude_id(name: &str) -> String {
    let mut bytes = [0; 16];
    bytes[..name.len()].copy_from_slice(name.as_bytes());
    uuid::Uuid::from_bytes(bytes).to_string()
}

/// Writes a Claude Code session log under `home` with `prompts` prompts,
/// each answered, the last `ago` before now.
fn claude_log(
    home: &Path,
    name: &str,
    folder: &str,
    entrypoint: &str,
    prompts: u32,
    ago: Duration,
) -> PathBuf {
    let session = &claude_id(name);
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
            r#"{{"type":"user","uuid":"{session}-u{n}","sessionId":"{session}","cwd":{cwd},"entrypoint":"{entrypoint}","timestamp":"{at}","isSidechain":false,"message":{{"role":"user","content":"prompt {n} of {name}"}}}}"#
        );
        log += "\n";
        log += &format!(
            r#"{{"type":"assistant","uuid":"{session}-a{n}","sessionId":"{session}","cwd":{cwd},"timestamp":"{at}","isSidechain":false,"message":{{"id":"m{n}","content":[{{"type":"text","text":"reply {n}"}}]}}}}"#
        );
        log += "\n";
    }
    let last = stamp(ago);
    log += &format!(
        r#"{{"type":"assistant","uuid":"{session}-end","sessionId":"{session}","cwd":{cwd},"timestamp":"{last}","isSidechain":false,"message":{{"id":"end","content":[{{"type":"text","text":"done"}}]}}}}"#
    );
    log += "\n";
    write_at(&path, &log, ago);
    path
}

/// A chat of two turns Codex or an ACP agent already has, last used `ago`
/// before now.
fn past_chat(session: &str, folder: &str, ago: Duration) -> PastChat {
    PastChat {
        session: session.to_owned(),
        folder: folder.to_owned(),
        title: format!("About {session}"),
        last_used_at_ms: i64::try_from(now_ms()).unwrap() - i64::try_from(ago.as_millis()).unwrap(),
        turns: vec![
            (format!("first of {session}"), "reply 0".to_owned()),
            (format!("second of {session}"), "reply 1".to_owned()),
        ],
        ..PastChat::default()
    }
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

/// What the providers say and have: Codex and an ACP agent, "mine", each
/// with its own chats, Claude reading its transcripts under the home, and
/// each turn answered "carried on". Another, "cannot", offers no copies.
fn chats_from(install: &Install, codex: Vec<PastChat>, mine: Vec<PastChat>) -> node::Launch {
    let steps = vec![text("carried on"), Step::TurnEnd];
    let mut launch = install.launch("unused", Vec::new());
    let script = |name: &str, chats: Vec<PastChat>, fork: bool| {
        let path = install.path(&format!("{name}.json"));
        let script = Script {
            steps: steps.clone(),
            chats,
            acp: AcpAgent {
                fork,
                lists_by_folder: true,
                ..AcpAgent::default()
            },
            ..Script::default()
        };
        std::fs::write(&path, serde_json::to_string(&script).unwrap()).unwrap();
        path.to_string_lossy().into_owned()
    };
    for (name, value) in [
        (
            "CLAUDE_CONFIG_DIR",
            home(install).join(".claude").to_string_lossy().into_owned(),
        ),
        (
            "CODEX_HOME",
            home(install).join(".codex").to_string_lossy().into_owned(),
        ),
        (SCRIPT_ENV, script("own", codex, true)),
    ] {
        launch.provider_env.insert(name.to_owned(), value);
    }
    let agent = |id: &str, name: &str, script: String| node::agents::AgentProgram {
        id: id.to_owned(),
        name: name.to_owned(),
        command: provider_fakes::binaries::path("fake-acp")
            .to_string_lossy()
            .into_owned(),
        args: vec!["acp".into()],
        env: [
            (SCRIPT_ENV.to_owned(), script),
            (
                provider_fakes::acp::SESSIONS_ENV.to_owned(),
                install.path("sessions").to_string_lossy().into_owned(),
            ),
        ]
        .into(),
        built_in: false,
    };
    launch.agents = vec![
        agent("mine", "Mine", script("mine", mine, true)),
        agent("cannot", "Cannot", script("cannot", Vec::new(), false)),
    ];
    launch.ask_providers_at_start = true;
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

/// The words of what a chat shows, in order: prompts, commands and replies,
/// without its boundaries.
fn words(items: &[(String, String)]) -> Vec<String> {
    items
        .iter()
        .map(|(_, text)| text.clone())
        .filter(|text| !text.is_empty())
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

/// What a program, a subagent or amux itself left behind, and chats whose
/// folder has gone: none of them a chat to bring in.
fn seed_the_rest(install: &Install, work: &str) {
    let home = home(install);
    claude_log(&home, "c-script", work, "sdk-cli", 3, HOUR);
    claude_log(&home, "c-empty", work, "cli", 0, HOUR);
    claude_log(&home, "c-gone", "/no/such/folder", "cli", 2, HOUR);
    claude_log(&home, "c-old", work, "cli", 2, DAY * 40);
    let parent = provider_fakes::playback::transcript_path(
        &home.join(".claude"),
        Path::new(work),
        &claude_id("c-01"),
    );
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
}

/// Whether an agent sleeps: listed as live, with no process.
fn asleep(row: &store::AgentRow) -> bool {
    row.lifecycle == wire::Lifecycle::Live as i32
        && row.exit_cause == wire::ExitCause::Suspended as i32
}

async fn row_of(runtime: &node::ProfileRuntime, id: uuid::Uuid) -> store::AgentRow {
    let key = store::AgentKey::new(runtime.host().as_bytes(), id.as_bytes());
    runtime
        .read_store(move |store| store.agent(&key).unwrap())
        .await
        .unwrap()
        .expect("its row")
}

/// Waits for the one agent to draw its chat and sleep.
async fn slept(runtime: &node::ProfileRuntime, id: uuid::Uuid) -> store::AgentRow {
    until("the agent to sleep", || async {
        let row = row_of(runtime, id).await;
        match asleep(&row) {
            true => Ok(row),
            false => Err(format!("{row:?}")),
        }
    })
    .await
    .unwrap()
}

/// Setup counts the recent chats a person drove by repository, whichever
/// agent they were with and a worktree's with its main clone's, the
/// repository is suggested, and confirming Repositories brings in the ten
/// newest from the repositories kept, once.
#[tokio::test(flavor = "multi_thread")]
async fn setup_counts_recent_chats_and_brings_in_the_ten_newest_once() {
    let install = Install::new();
    let (work, worktree) = repository(&install);
    let elsewhere = install.path("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    let elsewhere = os::fs::canonical(&elsewhere).unwrap();
    let elsewhere = elsewhere.to_str().unwrap();
    let home = home(&install);
    for n in 1..=9u32 {
        let folder = if n == 5 { &worktree } else { &work };
        claude_log(&home, &format!("c-{n:02}"), folder, "cli", 2, HOUR * n);
    }
    claude_log(
        &home,
        "c-elsewhere",
        elsewhere,
        "claude-desktop",
        2,
        HOUR / 2,
    );
    seed_the_rest(&install, &work);
    let codex = vec![
        past_chat("x-cli", &work, HOUR * 5 + HOUR / 2),
        PastChat {
            originator: "amux".into(),
            ..past_chat("x-amux", &work, HOUR)
        },
        past_chat("x-old", &work, DAY * 40),
    ];
    let mine = vec![
        past_chat("m-old", &work, DAY * 40),
        past_chat("m-new", &work, HOUR * 2 + HOUR / 2),
    ];
    let launch = chats_from(&install, codex, mine);
    let daemon = install.start("boot-1", launch).await;
    let runtime = runtime(&daemon, &install);
    let door = daemon.front_door();

    let mut expected = vec![(work.clone(), 11), (elsewhere.to_owned(), 1)];
    expected.sort();
    assert_eq!(counted(&door).await, expected);
    // The same listing suggests the repositories to keep, where a new agent
    // starts: the worktree's is its main clone, and "elsewhere" is none.
    until("the host's entry to suggest the repository", || async {
        let suggested: Vec<String> = runtime
            .host_entry()
            .folders
            .into_iter()
            .filter(|folder| folder.kind() == wire::FolderKind::History)
            .map(|folder| folder.path)
            .collect();
        match suggested == [work.clone()] {
            true => Ok(()),
            false => Err(format!("{suggested:?}")),
        }
    })
    .await
    .unwrap();

    keep(&door, &runtime, &work).await;
    let rows = brought_in(&runtime, 10).await;
    let mut sessions = Vec::new();
    for row in &rows {
        let spec = spec_of(&install, id_in(row), 1).await;
        let session = spec.fork.unwrap().session;
        let ran_in = if session == claude_id("c-05") {
            &worktree
        } else {
            &work
        };
        assert_eq!(&spec.folder, ran_in, "{session}");
        sessions.push(session);
    }
    assert_eq!(
        sessions,
        [
            "c-01", "c-02", "m-new", "c-03", "c-04", "c-05", "x-cli", "c-06", "c-07", "c-08"
        ]
        .map(|name| match name.starts_with("c-") {
            true => claude_id(name),
            false => name.to_owned(),
        })
    );

    // Answered again, nothing more comes in, and nothing more is offered.
    let after = bring_in(&door).await;
    assert!(after.recent_chats.is_empty(), "{after:?}");
    assert_eq!(brought_in(&runtime, 10).await.len(), 10);

    for row in &rows {
        slept(&runtime, id_in(row)).await;
    }
    drop(runtime);
    daemon.shutdown().await.unwrap();
}

/// An agent nobody is signed in to is left out of setup: none of its chats
/// come in, though Codex's and Claude's are there to list all the same, and
/// no row is left saying so.
#[tokio::test(flavor = "multi_thread")]
async fn a_signed_out_agents_chats_stay_out_of_setup() {
    // Claude and Codex answer from one script, "mine" from its own.
    for (out, left) in [
        ("own.json", vec!["m-one".to_owned()]),
        ("mine.json", vec!["x-cli".to_owned(), claude_id("c-one")]),
    ] {
        let install = Install::new();
        let (work, _) = repository(&install);
        claude_log(&home(&install), "c-one", &work, "cli", 1, 3 * HOUR);
        let codex = vec![past_chat("x-cli", &work, HOUR)];
        let mine = vec![past_chat("m-one", &work, 2 * HOUR)];
        let launch = chats_from(&install, codex, mine);
        let path = install.path(out);
        let mut script: Script =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        script.signed_out = true;
        std::fs::write(&path, serde_json::to_string(&script).unwrap()).unwrap();

        let daemon = install.start("boot-1", launch).await;
        let runtime = runtime(&daemon, &install);
        let door = daemon.front_door();
        keep(&door, &runtime, &work).await;
        let rows = brought_in(&runtime, left.len()).await;
        let mut sessions = Vec::new();
        for row in &rows {
            let spec = spec_of(&install, id_in(row), 1).await;
            sessions.push(spec.fork.unwrap().session);
            slept(&runtime, id_in(row)).await;
        }
        assert_eq!(sessions, left, "{out}");
        assert_eq!(brought_in(&runtime, 1).await.len(), left.len(), "{out}");
        drop(runtime);
        daemon.shutdown().await.unwrap();
    }
}

/// An agent that lists only the folder it is asked of says nothing of a
/// repository amux never heard of, until the person adds it themselves.
#[tokio::test(flavor = "multi_thread")]
async fn a_repository_the_person_adds_is_asked_about() {
    let install = Install::new();
    let (work, _) = repository(&install);
    let known = install.path("known");
    std::fs::create_dir_all(&known).unwrap();
    let known = os::fs::canonical(&known).unwrap();
    let codex = vec![past_chat("x-cli", known.to_str().unwrap(), HOUR)];
    let mine = vec![past_chat("m-new", &work, HOUR * 2)];
    let launch = chats_from(&install, codex, mine);
    let daemon = install.start("boot-1", launch).await;
    let runtime = runtime(&daemon, &install);
    let door = daemon.front_door();
    assert_eq!(
        counted(&door).await,
        [(known.to_str().unwrap().to_owned(), 1)]
    );
    keep(&door, &runtime, &work).await;
    let rows = brought_in(&runtime, 1).await;
    assert_eq!(rows.len(), 1);
    let spec = spec_of(&install, id_in(&rows[0]), 1).await;
    assert_eq!(spec.fork.unwrap().session, "m-new");
    slept(&runtime, id_in(&rows[0])).await;
    drop(runtime);
    daemon.shutdown().await.unwrap();
}

/// A chat setup brings in shows the turns it had, under its own title and
/// last used when it was, and its agent sleeps as soon as they are drawn,
/// with the suspension experiment off. Nothing in it is news. Written to,
/// it wakes and carries on below them, and the original's bytes never
/// change.
#[tokio::test(flavor = "multi_thread")]
async fn a_chat_brought_in_sleeps_until_written_to_and_leaves_the_original_alone() {
    let install = Install::new();
    let (work, _) = repository(&install);
    let original = claude_log(&home(&install), "c-terminal", &work, "cli", 2, 2 * HOUR);
    let mut log = std::fs::read_to_string(&original).unwrap();
    log += "{\"type\":\"ai-title\",\"aiTitle\":\"Counting prompts\"}\n";
    write_at(&original, &log, 2 * HOUR);
    let launch = chats_from(
        &install,
        vec![past_chat("x-cli", &work, 4 * HOUR)],
        vec![past_chat("m-one", &work, 6 * HOUR)],
    );
    let daemon = install.start("boot-1", launch).await;
    let runtime = runtime(&daemon, &install);
    counted(&daemon.front_door()).await;
    keep(&daemon.front_door(), &runtime, &work).await;
    let rows = brought_in(&runtime, 3).await;

    // Codex and the ACP agent give back what they did as well.
    let whole = |session: &str| {
        vec![
            format!("first of {session}"),
            "past output".to_owned(),
            "reply 0".to_owned(),
            format!("second of {session}"),
            "past output".to_owned(),
            "reply 1".to_owned(),
        ]
    };
    let said = [
        "prompt 0 of c-terminal",
        "reply 0",
        "prompt 1 of c-terminal",
        "done",
    ];
    for (row, title, ago, turns) in [
        (
            &rows[0],
            "Counting prompts",
            2 * HOUR,
            said.map(str::to_owned).to_vec(),
        ),
        (&rows[1], "About x-cli", 4 * HOUR, whole("x-cli")),
        (&rows[2], "About m-one", 6 * HOUR, whole("m-one")),
    ] {
        let id = id_in(row);
        let row = slept(&runtime, id).await;
        assert_eq!(row.title.as_deref(), Some(title));
        assert_eq!(row.status.phase, wire::Phase::Idle as i32, "{title}");
        assert_eq!(row.unseen_turn, 0, "{title}: none of it is news");
        let since = now_ms() - u64::try_from(row.status.phase_since_ms).unwrap();
        let ago = u64::try_from(ago.as_millis()).unwrap();
        assert!(
            (ago..ago + 60_000).contains(&since),
            "{title}: {since}ms ago"
        );
        let now = shown(&runtime, id).await;
        assert_eq!(words(&now), turns, "{title}");

        wire::agent_service_client(served_to(&runtime, None).await)
            .resume_agent(wire::ResumeAgentRequest {
                agent_id: id.as_bytes().to_vec(),
                initial_prompt: Some(submission(b"p1", "carry on")),
            })
            .await
            .unwrap();
        let carried = [
            &turns[..],
            &["carry on".to_owned(), "carried on".to_owned()],
        ]
        .concat();
        until("the reply to the new prompt", || async {
            let now = shown(&runtime, id).await;
            match words(&now) == carried {
                true => Ok(()),
                false => Err(format!("{now:?}")),
            }
        })
        .await
        .unwrap();
        // Woken by a person it stays, as any agent does.
        assert!(runtime.live().contains(&id), "{title}");
    }
    assert_eq!(
        std::fs::read_to_string(&original).unwrap(),
        log,
        "the original is untouched"
    );

    kill_all(&runtime).await;
    drop(runtime);
    daemon.shutdown().await.unwrap();
}

/// A create continues the newest chat in its folder, however old, or the
/// one it names, with any agent that can, and its agent stays awake; a
/// folder without one is refused, and so is an agent that cannot copy a
/// chat.
#[tokio::test(flavor = "multi_thread")]
async fn a_create_continues_the_newest_chat_in_the_folder_or_the_one_named() {
    let install = Install::new();
    let (work, worktree) = repository(&install);
    let home = home(&install);
    claude_log(&home, "c-older", &work, "cli", 2, 400 * DAY);
    claude_log(&home, "c-newer", &work, "cli", 1, 300 * DAY);
    claude_log(&home, "c-worktree", &worktree, "cli", 1, HOUR);
    let mine = vec![
        past_chat("m-older", &work, 400 * DAY),
        past_chat("m-newer", &work, 300 * DAY),
        past_chat("m-worktree", &worktree, HOUR),
    ];
    let launch = chats_from(&install, Vec::new(), mine);
    let daemon = install.start("boot-1", launch).await;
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
    let newest = || ContinueFrom::NewestSession(wire::Empty {});
    let named = |session: &str| ContinueFrom::Session(session.to_owned());
    for (provider, chat, session) in [
        (wire::agents::CLAUDE, newest(), &*claude_id("c-newer")),
        (
            wire::agents::CLAUDE,
            named(&claude_id("c-older")),
            &claude_id("c-older"),
        ),
        ("mine", newest(), "m-newer"),
        ("mine", named("m-older"), "m-older"),
    ] {
        let made = start(provider, chat).await.unwrap();
        let id = id_of(&made);
        let fork = spec_of(&install, id, 1).await.fork.unwrap();
        assert_eq!((fork.session.as_str(), fork.outside), (session, true));
        assert_eq!(fork.last_used_at_ms, None, "{session}");
        until("its chat to be drawn", || async {
            let now = words(&shown(&runtime, id).await);
            match now
                .last()
                .is_some_and(|text| text == "done" || text == "reply 1")
            {
                true => Ok(()),
                false => Err(format!("{session}: {now:?}")),
            }
        })
        .await
        .unwrap();
        assert!(runtime.live().contains(&id), "{session}");
    }
    for (provider, chat, said) in [
        (wire::agents::CODEX, newest(), "no Codex chat"),
        ("cannot", newest(), "cannot both copy a chat and show it"),
        (
            "cannot",
            named("c-1"),
            "cannot both copy a chat and show it",
        ),
    ] {
        let refused = start(provider, chat).await.unwrap_err();
        assert_eq!(refused.code(), tonic::Code::InvalidArgument, "{refused:?}");
        assert!(refused.message().contains(said), "{refused:?}");
    }

    kill_all(&runtime).await;
    drop(runtime);
    daemon.shutdown().await.unwrap();
}

/// A message sent while a continued chat's history is still being read
/// waits, and lands below it.
#[tokio::test(flavor = "multi_thread")]
async fn a_message_sent_while_the_history_loads_lands_below_it() {
    let install = Install::new();
    let (work, _) = repository(&install);
    let gate = install.path("gate");
    let held = |session: &str| PastChat {
        held_until: Some(gate.clone()),
        ..past_chat(session, &work, HOUR)
    };
    let launch = chats_from(&install, vec![held("x-held")], vec![held("m-held")]);
    let daemon = install.start("boot-1", launch).await;
    let runtime = runtime(&daemon, &install);
    let mut made = Vec::new();
    for (provider, session) in [(wire::agents::CODEX, "x-held"), ("mine", "m-held")] {
        let request = wire::CreateAgentRequest {
            provider: provider.to_owned(),
            continue_from: Some(ContinueFrom::Session(session.to_owned())),
            ..create(&install.work, session, None)
        };
        let id = id_of(&runtime.spawn(request, None).await.unwrap());
        let prompt = wire::PromptInput {
            text: "carry on".to_owned(),
            attachments: Vec::new(),
            experimental: Default::default(),
        };
        let input = match provider {
            "mine" => wire::Input::new(
                b"p1".to_vec(),
                wire::AcpInput {
                    of: Some(wire::acp_input::Of::Prompt(prompt)),
                },
            ),
            _ => wire::Input::new(
                b"p1".to_vec(),
                wire::CodexInput {
                    of: Some(wire::codex_input::Of::Prompt(prompt)),
                },
            ),
        };
        runtime
            .send_input(&wire::SendInputRequest {
                agent_id: id.as_bytes().to_vec(),
                input: Some(input),
            })
            .await
            .unwrap();
        made.push((id, session));
    }
    for (id, _) in &made {
        assert!(words(&shown(&runtime, *id).await).is_empty());
    }
    std::fs::write(&gate, b"").unwrap();
    for (id, session) in made {
        until("the message and its reply, below the history", || async {
            let now = words(&shown(&runtime, id).await);
            let expected = [
                &format!("first of {session}"),
                "past output",
                "reply 0",
                &format!("second of {session}"),
                "past output",
                "reply 1",
                "carry on",
                "carried on",
            ];
            match now == expected {
                true => Ok(()),
                false => Err(format!("{now:?}")),
            }
        })
        .await
        .unwrap();
    }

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
