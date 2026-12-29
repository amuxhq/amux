//! A profile as a released build left it, opened by this one. What outlives
//! a build is read as this build reads it, so a change that stops it reading
//! what really shipped fails here: the profile, its account and its store,
//! the device key, each agent's spec, journal, facts and provider session,
//! the settings file, and a git worktree it made for an agent.
//!
//! The store is opened first, on its own, which is where this build's
//! migrations run on what the release wrote. It holds something in every
//! table a release fills over time: an agent of its own with its history, a
//! paired host with the address it answered at and the agent it listed, a
//! child's report waiting for a parent that has exited, a notification still
//! owed to the person, and a draft.
//!
//! An agent's folder is an absolute path of the writer's machine, so the one
//! with a worktree is told where the worktree is now, and then goes on
//! working in it. No other is resumed. Blobs are bytes named by their hash, with no format to
//! stop reading, and the core's ring and the session tickets are records a
//! build makes afresh, so nothing here reads those.
//!
//! Each directory under `tests/fixtures/upgrade/` is one release's, made at
//! its tag by `just upgrade-fixture`. 0.10.44's is the oldest a build has to
//! open. A later release gets one only when it writes something the ones here
//! do not hold.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use futures_util::StreamExt as _;
use node::{Cloud, LanOptions, ProfileRuntime};
use prost::Message as _;
use provider_fakes::script::Step;
use replay_support::replay::{RESUME_CONTINUES, Verdict, replay_facts};
use support::synthetic::{SyntheticAgent, item, quiet_launch, snapshot, turn_end};
use support::*;
use wire::installation_service_server::InstallationService as _;
use wire::{
    AskNotice, Notice, OnboardingStepId, Phase, RunWant, StepState, answer_onboarding_request,
    ask_notice, notice,
};

use crate::support;

/// The release's own agent, run by its real agent process.
const AGENT: &str = "keeper";
const REPLY: &str = "Kept for the next build.";
/// Its child, whose finished turn it has not been told of.
const CHILD: &str = "helper";
const REPORT: &str = "The tests pass.";
/// An agent waiting on the person, who has not been notified yet.
const ASKER: &str = "asker";
const ASKED: &str = "cargo test";
/// The paired host's agent, which the release lists.
const AFAR: &str = "afar";
/// An agent of the release's own in a worktree the release made for it, of
/// the repository `REPOSITORY`, with a file nobody has committed.
const APART: &str = "apart";
const REPOSITORY: &str = "shop";
const UNCOMMITTED: &str = "notes.txt";
/// What it says once this build has resumed it.
const RESUMED: &str = "Carried on.";
const DRAFT: &str = "Not sent yet.";
const SERVICE: &str = "https://account.example";
const SUBJECT: &str = "the-release's-account";
const EMAIL: &str = "keeper@example.com";

/// The parts of a release's fixture: its data directory, its settings file,
/// and the repository, which is the person's.
const DATA: &str = "data";
const SETTINGS: &str = "config.toml";
/// The settings the person wrote themselves, which the release then changed.
const WRITTEN: &str = "# Mine.
host_name = \"bench\"
keep_awake = false

[new_agent.claude]
model = \"opus\"
";
const HOST_NAME: &str = "workshop";
/// What a `.git` is called in a fixture: git commits nothing named `.git`.
const KEPT_GIT: &str = "dot-git";

const SEGMENTS: u64 = 1 << 20;
/// Longer than the writer runs, so the notification is still owed when it
/// stops.
const NOTIFY_DELAY_MS: i64 = 3_600_000;

/// Edge options listening on loopback, on any port, for a host called
/// `name`: else it has this computer's own name, and so would the fixture.
fn lan(name: &str) -> node::EdgeOptions {
    node::EdgeOptions {
        host_name: name.to_owned(),
        lan: Some(LanOptions {
            bind: "127.0.0.1:0".parse().unwrap(),
            socket: None,
        }),
        dial: true,
        ..Default::default()
    }
}

/// `install`'s options, with its settings file as `amux daemon` reads it.
fn with_settings(install: &Install, boot_id: &str, launch: node::Launch) -> node::StartOptions {
    let file = install.path(SETTINGS);
    let mut options = install.options(boot_id, launch);
    options.settings.initial = settings::InstallationConfig::from_file(&file).unwrap();
    options.edge.host_name = options.settings.initial.host_name().to_string();
    options.settings.file = Some(file);
    options
}

fn git(cwd: &Path, args: &[&str]) -> String {
    let output = std::process::Command::new("git")
        .args(args)
        .current_dir(cwd)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

/// Renames everything called `from` under `dir` to `to`.
fn rename_all(dir: &Path, from: &str, to: &str) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.file_name().is_some_and(|name| name == from) {
            std::fs::rename(&path, path.with_file_name(to)).unwrap();
        } else if path.is_dir() {
            rename_all(&path, from, to);
        }
    }
}

/// The agent with a worktree, its id and the worktree's folder.
fn apart(store: &store::Sqlite) -> store::AgentRow {
    let agents = store.agents().unwrap();
    let row = agents.into_iter().find(|row| row.name == APART);
    row.expect("the release's agent with a worktree is listed")
}

/// A copy of what the release left, with the worktree and its repository
/// knowing each other, and the agent in it, at the paths they have here.
fn installed(release: &Path) -> Install {
    let install = Install::holding(&release.join(DATA));
    std::fs::copy(release.join(SETTINGS), install.path(SETTINGS)).unwrap();
    let repository = install.path(REPOSITORY);
    copy_files(&release.join(REPOSITORY), &repository);
    let worktrees = install.data_dir.join(node::WORKTREES);
    rename_all(&repository, KEPT_GIT, ".git");
    rename_all(&worktrees, KEPT_GIT, ".git");
    let worktree = worktrees.join(REPOSITORY).join(APART);
    let folder = os::fs::canonical(&worktree).unwrap();
    let folder = folder.into_os_string().into_string().unwrap();
    git(&repository, &["worktree", "repair", &folder]);

    let mut store = install.store();
    let mut row = apart(&store);
    row.folder.clone_from(&folder);
    store.put_agent(&row).unwrap();
    let agent = uuid::Uuid::from_slice(&row.agent.agent).unwrap();
    let dir = install.agent_dir(agent);
    let spec = dir.join("spec.1");
    let mut told = wire::AgentSpec::decode(std::fs::read(&spec).unwrap().as_slice()).unwrap();
    told.folder.clone_from(&folder);
    std::fs::write(&spec, told.encode_to_vec()).unwrap();
    // Claude keeps its own transcript of the session, by folder, and resumes
    // none without one.
    let session = dir.join(agent_dir::PRIVATE).join("provider-session");
    let transcript = provider_fakes::playback::transcript_path(
        &install.path("claude"),
        Path::new(&folder),
        std::fs::read_to_string(session).unwrap().trim(),
    );
    std::fs::create_dir_all(transcript.parent().unwrap()).unwrap();
    std::fs::write(transcript, "{\"type\":\"user\"}\n").unwrap();
    install
}

fn fixtures() -> PathBuf {
    source_tree::crate_dir!().join("tests/fixtures/upgrade")
}

/// Every release's profile starts under this build, with its identity, its
/// agent and what that agent said still there.
#[tokio::test(flavor = "multi_thread")]
async fn a_profile_a_release_wrote_opens_with_its_agent_and_history() {
    for release in std::fs::read_dir(fixtures()).expect("a release's profile") {
        verify_profile_from(&release.unwrap().path()).await;
    }
}

/// The writer still writes what the reader reads, so the next release that
/// needs a fixture can have one.
#[tokio::test(flavor = "multi_thread")]
async fn this_builds_profile_reopens_under_itself() {
    let root = tempfile::tempdir().expect("a temp dir");
    let out = root.path().join("current");
    write_profile_to(&out).await;
    verify_profile_from(&out).await;
}

async fn verify_profile_from(release: &Path) {
    let install = installed(release);
    let settings = std::fs::read(install.path(SETTINGS)).unwrap();
    let profile = install.profile_dir();
    let device_key = node::harness::device_key_path(&profile);
    let written = std::fs::read(&device_key).expect("the release's device key");
    let generation: serde_json::Value = serde_json::from_slice(
        &std::fs::read(install.data_dir.join(node::GENERATION))
            .expect("the release's generation file"),
    )
    .expect("valid generation JSON");
    assert_eq!(generation["clean"], true, "clean shutdown: {generation}");
    assert!(
        generation["counter"].as_u64().unwrap_or(0) > 0,
        "positive generation counter: {generation}"
    );
    assert!(
        install.data_dir.join("onboarding.json").exists(),
        "the release's onboarding.json exists"
    );
    the_store_holds_what_the_release_left(&install);
    let launch = install.launch("upgraded", vec![text(RESUMED), Step::TurnEnd]);
    let daemon = node::start(with_settings(&install, "upgraded", launch), None)
        .await
        .expect("the daemon starts on what the release left");
    let runtime = runtime(&daemon, &install);
    the_settings_are_in_force(&install, &daemon).await;
    let listed = daemon.registry().list().expect("the profiles list");
    let account = listed[0].account.as_ref().expect("the release's account");
    assert_eq!(
        (account.subject.as_str(), account.email.as_deref()),
        (SUBJECT, Some(EMAIL)),
        "{}'s account",
        release.display()
    );
    assert_eq!(listed[0].cloud, Cloud::SignedOut);
    let mut onboarding = daemon
        .front_door()
        .subscribe_onboarding(tonic::Request::new(wire::SubscribeOnboardingRequest {
            profile_id: install.profile.as_bytes().to_vec(),
        }))
        .await
        .unwrap()
        .into_inner();
    let state = onboarding
        .next()
        .await
        .expect("onboarding snapshot")
        .unwrap()
        .onboarding
        .unwrap();
    let welcome = state
        .steps
        .iter()
        .find(|step| step.id() == OnboardingStepId::Welcome)
        .expect("welcome step");
    assert_eq!(
        welcome.state(),
        StepState::Done,
        "onboarding.json kept Welcome confirmed"
    );
    drop(onboarding);
    let (agent, items) = runtime
        .read_store(|store| {
            let agents = store.agents().unwrap();
            let row = agents.iter().find(|row| row.name == AGENT);
            let key = &row.expect("the release's agent is listed").agent;
            (key.agent.clone(), store.last_n(key, 1_000).unwrap())
        })
        .await
        .unwrap();
    assert!(
        items.iter().any(|item| item.text == REPLY),
        "{} lost what its agent said: {items:?}",
        release.display()
    );
    node::harness::load_or_create_device_identity_in(&profile, runtime.host())
        .expect("the release's device key reads");
    assert_eq!(
        std::fs::read(&device_key).unwrap(),
        written,
        "the host keeps the identity its peers know it by"
    );
    let agent = uuid::Uuid::from_slice(&agent).unwrap();
    an_agents_directory_reads(&install.agent_dir(agent), agent);
    // A later build may make different steps of the same facts, so an
    // old ring need not replay as it was journaled. It has to read, and
    // to break none of the interpreter's checks.
    match replay_facts(&profile.join(node::AGENTS)) {
        Verdict::Holds(_) => {}
        Verdict::Fails(failing) if failing.property == RESUME_CONTINUES => {}
        verdict => panic!("{}'s facts: {verdict:?}", release.display()),
    }
    the_agent_with_a_worktree_goes_on(&install, &runtime).await;
    kill_all(&runtime).await;
    drop(runtime);
    daemon.shutdown().await.unwrap();
    assert_eq!(
        std::fs::read(install.path(SETTINGS)).unwrap(),
        settings,
        "the settings file is the person's, and as it was"
    );
}

/// What the person wrote and what the release changed for them both hold, and
/// every key of them still means something.
async fn the_settings_are_in_force(install: &Install, daemon: &node::Daemon) {
    let config = settings::InstallationConfig::from_file(&install.path(SETTINGS)).unwrap();
    assert_eq!(config.ignored, Vec::<String>::new());
    assert_eq!(config.new_agent.of("claude").model.as_deref(), Some("opus"));
    assert_eq!(config.repositories.len(), 1, "the repository it pinned");
    let settings = daemon
        .front_door()
        .get_settings(tonic::Request::new(wire::GetSettingsRequest {}))
        .await
        .unwrap()
        .into_inner()
        .settings
        .unwrap();
    assert_eq!(settings.host_name, HOST_NAME);
    assert!(!settings.keep_awake);
    assert!(!settings.telemetry);
}

/// The worktree the release made is where it was with what was not committed
/// in it, its agent goes on in it with its history, and it is still amux's: it
/// goes with its agent once nothing in it would be lost.
async fn the_agent_with_a_worktree_goes_on(install: &Install, runtime: &Arc<ProfileRuntime>) {
    let said = |store: &store::Sqlite, text: &str| {
        let items = store.last_n(&apart(store).agent, 1_000).unwrap();
        items.iter().any(|item| item.text == text)
    };
    let row = runtime
        .read_store(move |store| {
            assert!(said(store, REPLY), "it lost what it had said");
            apart(store)
        })
        .await
        .unwrap();
    let (id, worktree) = (row.agent.agent.clone(), PathBuf::from(&row.folder));
    let id = uuid::Uuid::from_slice(&id).unwrap();
    let uncommitted = worktree.join(UNCOMMITTED);
    assert_eq!(std::fs::read_to_string(&uncommitted).unwrap(), DRAFT);
    assert_eq!(git(&worktree, &["branch", "--show-current"]), APART);

    let go_on = wire::Bootstrap {
        of: Some(wire::bootstrap::Of::Prompt(submission(b"p1", "Go on."))),
        ..Default::default()
    };
    runtime
        .resume(id, Some(go_on))
        .await
        .expect("the release's agent resumes");
    until_store(runtime, "the resumed agent's reply", move |store| {
        apart(store).status.phase() == Phase::Idle && said(store, RESUMED) && said(store, REPLY)
    })
    .await;
    kill_all(runtime).await;

    std::fs::remove_file(uncommitted).unwrap();
    runtime.delete(id).await.unwrap();
    until("the worktree to go with its agent", || {
        let worktree = worktree.clone();
        async move {
            match worktree.exists() {
                true => Err("still on disk"),
                false => Ok(()),
            }
        }
    })
    .await
    .unwrap();
    assert!(install.path(REPOSITORY).join(".git").is_dir());
}

/// Opens the release's store with this build, which runs the migrations it
/// lacks, and reads a row of every kind the release left in it.
fn the_store_holds_what_the_release_left(install: &Install) {
    let store = install.store();
    let own = store.own_host().to_vec();
    let agents = store.agents().unwrap();
    let named = |name: &str| {
        agents
            .iter()
            .find(|row| row.name == name)
            .unwrap_or_else(|| panic!("the release's {name} is listed"))
    };
    let (keeper, child, asker, afar) = (named(AGENT), named(CHILD), named(ASKER), named(AFAR));
    assert_eq!(child.parent.as_ref(), Some(&afar.agent));
    // Each row names its program, which is what the inventory says of it.
    for row in [keeper, child, asker, afar] {
        assert!(
            matches!(row.provider.as_str(), "claude" | "codex"),
            "{} reads as {:?}",
            row.name,
            row.provider
        );
        assert_eq!(node::to_wire(row).provider, row.provider);
    }

    // The paired host: its pinned key, where it answered, and its agent.
    let hosts = store.trusted_hosts().unwrap();
    let [peer] = hosts.as_slice() else {
        panic!("one paired host, not {hosts:?}");
    };
    assert_eq!(peer.pubkey.len(), core_ring::trust::PUBKEY_LEN);
    let direct: serde_json::Value = serde_json::from_str(&peer.direct).unwrap();
    assert!(
        direct
            .as_array()
            .is_some_and(|addresses| !addresses.is_empty()),
        "the paired host answered somewhere: {}",
        peer.direct
    );
    assert_eq!(afar.agent.host, peer.host_id, "its agent is a replica");
    assert_ne!(afar.agent.host, own);
    assert!(store.host_generation(&peer.host_id).unwrap().is_some());

    // The child's report, waiting for its parent on the paired host.
    let deliveries = store.deliveries().unwrap();
    let [delivery] = deliveries.as_slice() else {
        panic!("one report waits, not {deliveries:?}");
    };
    assert_eq!(delivery.child_id, child.agent.agent);
    assert_eq!(delivery.parent, afar.agent);
    match &delivery.end {
        wire::child_report::End::TurnEnded(ended) => assert_eq!(ended.text, REPORT),
        other => panic!("the report is a finished turn, not {other:?}"),
    }

    // The notification owed for the agent that asks.
    let owed = store.notifications().unwrap();
    let owed = owed
        .iter()
        .find(|row| row.agent_id == asker.agent.agent)
        .expect("a notification is owed for the agent that asks");
    assert_eq!(owed.name, ASKER);
    match Notice::decode(owed.notice.as_slice()).unwrap().of {
        Some(notice::Of::Ask(ask)) => match ask.wants {
            Some(ask_notice::Wants::Run(run)) => assert_eq!(run.command, ASKED),
            other => panic!("the ask wants to run a command, not {other:?}"),
        },
        other => panic!("the notice is an ask, not {other:?}"),
    }

    let recent = store.recent_directories().unwrap().used;
    assert_eq!(recent.len(), 2, "where the release's agents were started");

    let draft = store
        .draft(&keeper.agent.agent)
        .unwrap()
        .expect("the release's draft");
    assert_eq!(wire::Draft::decode(draft.as_slice()).unwrap().text, DRAFT);

    let accounts = store.accounts().unwrap();
    assert!(
        accounts
            .iter()
            .any(|row| row.provider == "claude" && row.account.email == EMAIL),
        "the release's provider account: {accounts:?}"
    );
    let (used, used_by) = store.activity(&[0, 4_102_444_800_000]).unwrap();
    assert!(
        used.iter()
            .any(|row| row.agent == child.agent.agent && row.input_tokens == 1_200),
        "the release's activity rows: {used:?}"
    );
    assert!(
        used_by.iter().any(|row| row.agent == child.agent.agent),
        "the release's activity agents: {used_by:?}"
    );
    let known = store.known_devices().unwrap();
    assert!(
        known
            .iter()
            .any(|row| row.name == "old-phone" && row.ignored),
        "the release's known devices: {known:?}"
    );
    let intros = store.introductions().unwrap();
    assert!(
        intros.iter().any(|row| row.told == peer.host_id),
        "the release's introductions: {intros:?}"
    );
    let host_providers = store.host_providers().unwrap();
    assert!(
        host_providers.contains_key(&peer.host_id),
        "the release's cached host providers: {host_providers:?}"
    );
    let review = store
        .review(&keeper.agent.agent)
        .unwrap()
        .expect("the release's review");
    assert_eq!(review.base_branch, "main");
    assert_eq!(review.snapshots.len(), 1);
    assert_eq!(review.comments.len(), 1);
    assert_eq!(review.rounds.len(), 1);
    assert_eq!(
        review.read_files.get("src/lib.rs").map(String::as_str),
        Some("deadbeef")
    );
    assert!(
        keeper.review.is_some(),
        "the release's agent review summary"
    );
}

/// What an agent's next incarnation starts from: its spec, the journal it
/// goes on writing, the facts it resumes from, and the session the provider
/// resumes.
fn an_agents_directory_reads(dir: &Path, agent: uuid::Uuid) {
    let spec = std::fs::read(dir.join("spec.1")).expect("the release's spec");
    let spec = wire::AgentSpec::decode(spec.as_slice()).unwrap();
    assert_eq!(spec.agent_id, agent.as_bytes());
    assert!(
        matches!(spec.provider.as_str(), "claude" | "codex"),
        "the spec reads as {:?}",
        spec.provider
    );
    let journal = journal::Reader::new(dir.join(agent_dir::JOURNAL), 0)
        .read_to_end()
        .unwrap();
    assert!(
        journal
            .frames
            .iter()
            .any(|(_, step)| step.items.iter().any(|item| item.text == REPLY)),
        "the journal lost what the agent said: {:?}",
        journal.frames
    );
    // The replay finds no fault in a ring it finds nothing in, and an agent
    // with no ring silently starts over.
    let facts = dir.join(agent_dir::PRIVATE).join("facts");
    let saved = core_ring::saved::<interpret::ring::Entry>(&facts)
        .unwrap()
        .expect("the release's facts ring");
    assert!(!saved.inputs.is_empty(), "the facts ring reads as empty");
    let session = dir.join(agent_dir::PRIVATE).join("provider-session");
    let session = std::fs::read_to_string(session).expect("the release's provider session");
    assert!(!session.is_empty());
}

/// Writes this build's profile, with something in every table of its store.
/// Run by `just upgrade-fixture` at the tag of a release that changed
/// what a profile holds, and the result committed.
///
/// The release's own agent is a real agent process on the fake provider.
/// Its child, the agent that asks and the paired host's agent are journals
/// written by hand, as the daemon's own tests write them: what the store
/// keeps of them is what this build's daemon made of those journals.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "writes a fixture; `just upgrade-fixture` runs it at a release's tag"]
async fn write_this_releases_profile() {
    let version = std::env::var("AMUX_UPGRADE_VERSION")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| node::version().to_owned());
    let out = fixtures().join(version);
    assert!(!out.exists(), "{} already exists", out.display());
    write_profile_to(&out).await;
}

async fn write_profile_to(out: &Path) {
    let install = Install::new();

    std::fs::write(install.path(SETTINGS), WRITTEN).unwrap();
    let repository = install.path(REPOSITORY);
    std::fs::create_dir_all(&repository).unwrap();
    git(&repository, &["init", "-q", "-b", "main", "--template="]);
    // Its own, as amux's git writes whoever this computer's says they are.
    for (key, value) in [
        ("user.name", "amux"),
        ("user.email", "amux@example.com"),
        ("commit.gpgsign", "false"),
    ] {
        git(&repository, &["config", key, value]);
    }
    std::fs::write(repository.join("till.txt"), "open\n").unwrap();
    git(&repository, &["add", "."]);
    git(&repository, &["commit", "-q", "-m", "Open the shop"]);

    // The settings change, and two agents run a turn and are stopped, one of
    // them in a worktree of its own.
    let launch = install.launch(AGENT, vec![text(REPLY), Step::TurnEnd]);
    let daemon = node::start(with_settings(&install, "released", launch), None)
        .await
        .unwrap();
    let runtime = runtime(&daemon, &install);
    daemon
        .front_door()
        .update_settings(tonic::Request::new(wire::UpdateSettingsRequest {
            host_name: Some(HOST_NAME.to_owned()),
            telemetry: Some(false),
            ..Default::default()
        }))
        .await
        .unwrap();
    wire::host_service_client(node::harness::served_as(
        &runtime,
        node::harness::Served::Profile,
        node::harness::Calling::PersonHere(analytics::Client::Terminal),
    ))
    .pin_folder(wire::PinFolderRequest {
        path: repository.to_str().unwrap().to_owned(),
        pinned: true,
    })
    .await
    .unwrap();
    let elsewhere = wire::CreateAgentRequest {
        new_worktree: Some(wire::NewWorktree::default()),
        ..create(&repository, APART, Some("Say something."))
    };
    let elsewhere = runtime
        .spawn(elsewhere, None)
        .await
        .expect("the agent with a worktree spawns");
    let agent = runtime
        .spawn(create(&install.work, AGENT, Some("Say something.")), None)
        .await
        .expect("the agent spawns");
    let keeper = store::AgentKey::new(runtime.host().as_bytes().to_vec(), agent.agent_id);
    // A reply reads whole in the store while it still streams, before the
    // journal has the finished message.
    until_store(&runtime, "both agents' turns to end", |store| {
        let agents = store.agents().unwrap();
        agents.len() == 2
            && agents.iter().all(|row| {
                let items = store.last_n(&row.agent, 1_000).unwrap();
                row.status.phase() == Phase::Idle && items.iter().any(|item| item.text == REPLY)
            })
    })
    .await;
    std::fs::write(Path::new(&elsewhere.folder).join(UNCOMMITTED), DRAFT).unwrap();
    kill_all(&runtime).await;
    drop(runtime);
    daemon.shutdown().await.unwrap();

    // A second machine, with an agent of its own.
    let peer = Install::new();
    let afar = SyntheticAgent::new(&peer, AFAR, SEGMENTS);
    afar.register(&peer);
    let mut options = peer.options("peer", quiet_launch());
    options.edge = lan("study");
    let peer_daemon = node::start(options, None).await.unwrap();
    let peer_edge = support::runtime(&peer_daemon, &peer).edge().unwrap();
    let afar_key = store::AgentKey::new(
        peer_edge.host_id().as_bytes().to_vec(),
        afar.id.as_bytes().to_vec(),
    );

    // While no daemon runs, a child of the peer's agent starts working, and
    // another agent starts.
    let mut child = SyntheticAgent::new(&install, CHILD, SEGMENTS);
    child.parent = Some(afar_key);
    child.register(&install);
    child.go_live();
    child.append(&snapshot(Phase::Working, &[], 2_000));
    let mut asker = SyntheticAgent::new(&install, ASKER, SEGMENTS);
    asker.register(&install);
    asker.go_live();

    // The release's daemon again, on the network and slow to notify.
    let mut launch = quiet_launch();
    launch.core.notify_delay_ms = NOTIFY_DELAY_MS;
    let mut options = with_settings(&install, "released", launch);
    options.edge = lan(HOST_NAME);
    let daemon = node::start(options, None).await.unwrap();
    let runtime = support::runtime(&daemon, &install);
    let edge = runtime.edge().unwrap();

    // The two pair, and the release links to the other.
    edge.trust(&peer_edge).await.unwrap();
    peer_edge.trust(&edge).await.unwrap();
    edge.dial(peer_edge.host_id(), peer_edge.lan_addr().unwrap());
    assert!(
        wait_for_route(&edge, peer_edge.host_id(), PATIENCE).await,
        "the release links to its peer"
    );
    let peer_id = peer_edge.host_id().as_bytes().to_vec();
    until_store(&runtime, "the peer's address and its agent", {
        let peer_id = peer_id.clone();
        move |store| {
            let answered = store
                .trusted_hosts()
                .unwrap()
                .iter()
                .any(|host| host.host_id == peer_id && host.direct != "[]");
            let listed = store
                .agents()
                .unwrap()
                .iter()
                .any(|row| row.agent.host == peer_id && row.name == AFAR);
            let generation = store.host_generation(&peer_id).unwrap().is_some();
            answered && listed && generation
        }
    })
    .await;

    // Take the peer offline so the child's finished turn stays waiting in the
    // deliveries outbox for its unreachable parent.
    drop(peer_edge);
    peer_daemon.shutdown().await.unwrap();
    child.append(&item("last", REPORT));
    let mut finished = turn_end(1, "last");
    finished.usage = Some(wire::UsageReport {
        at_ms: agent_dir::Clock::now_ms(&agent_dir::SystemClock),
        account: Some(wire::ProviderAccount {
            email: EMAIL.to_owned(),
            ..Default::default()
        }),
        limits: None,
        spent: vec![wire::Spent {
            model: "claude-sonnet".to_owned(),
            input_tokens: 1_200,
            output_tokens: 300,
            ..Default::default()
        }],
        work_ms: 500,
    });
    child.append(&finished);
    child.nudge().await;

    // The child's report waits: its parent's host is offline.
    until_store(&runtime, "the child's report to wait", |store| {
        store.deliveries().unwrap().len() == 1
    })
    .await;
    assert_eq!(runtime.drain_deliveries().await.kept, 1);

    // The other agent asks to run a command.
    let mut asks = snapshot(Phase::NeedsYou, &[], 3_000);
    asks.snapshot.as_mut().unwrap().status_mut().notice = Some(Box::new(Notice {
        of: Some(notice::Of::Ask(AskNotice {
            key: "ask:1".to_owned(),
            wants: Some(ask_notice::Wants::Run(RunWant {
                command: ASKED.to_owned(),
            })),
            why: String::new(),
            more: 0,
        })),
    }));
    asker.append(&asks);
    asker.nudge().await;
    let asking = asker.id.as_bytes().to_vec();
    until_store(&runtime, "the notification to be owed", move |store| {
        store
            .notifications()
            .unwrap()
            .iter()
            .any(|row| row.agent_id == asking)
    })
    .await;

    runtime
        .update_draft(
            &keeper.agent,
            &wire::Draft {
                text: DRAFT.into(),
                attachments: Vec::new(),
            },
        )
        .await;
    let drafted = keeper.agent.clone();
    until_store(&runtime, "the draft", move |store| {
        store.draft(&drafted).unwrap().is_some()
    })
    .await;

    daemon
        .front_door()
        .answer_onboarding(tonic::Request::new(wire::AnswerOnboardingRequest {
            profile_id: install.profile.as_bytes().to_vec(),
            answer: Some(answer_onboarding_request::Answer::Done(
                OnboardingStepId::Welcome as i32,
            )),
        }))
        .await
        .unwrap();

    let closing = Arc::downgrade(&runtime);
    drop((edge, runtime));
    daemon.shutdown().await.unwrap();
    drop((child, asker));
    // The store is closed, and its log folded into its file, once the last
    // task holding the profile has ended.
    until("the release's daemon to let go of its store", || {
        let held = closing.strong_count();
        async move {
            match held {
                0 => Ok(()),
                held => Err(format!("{held} references held")),
            }
        }
    })
    .await
    .unwrap();
    // Populate tables that need no live peer choreography (remembered device,
    // queued introduction, cached peer providers, and a review with its
    // snapshot, comment and round).
    {
        let mut store = install.store();
        let remembered = vec![0xAA; 16];
        store
            .put_known_device(&store::KnownDevice {
                host_id: remembered.clone(),
                name: "old-phone".to_owned(),
                platform: wire::Platform::Ios as i32,
                ignored: true,
            })
            .unwrap();
        store
            .put_introduction(&store::Introduction {
                told: peer_id.clone(),
                about: remembered,
                forget: false,
                stored: None,
                unpaired_at_ms: None,
            })
            .unwrap();
        store
            .put_host_providers(&peer_id, &wire::HostEntry::default().encode_to_vec())
            .unwrap();
        let review_id = vec![0xBB; 16];
        store
            .write_review(&keeper, |review| -> Result<(), store::StoreError> {
                review.begin(&review_id, "main", "0000000", "/repo/.git", 4_000)?;
                review.add_snapshot(
                    &review_id,
                    &store::reviews::Taken {
                        commit: "1111111".to_owned(),
                        base_commit: "0000000".to_owned(),
                        base_name: "main".to_owned(),
                        bases: vec!["0000000".to_owned()],
                        taken_ms: 4_100,
                        omitted: Vec::new(),
                        merging: false,
                    },
                )?;
                review.put_comment(
                    &review_id,
                    &store::reviews::Comment {
                        id: vec![0xCC; 16],
                        anchor: store::reviews::Anchor {
                            commit: "1111111".to_owned(),
                            path: "src/lib.rs".to_owned(),
                            start: 1,
                            end: 2,
                        },
                        text: "Looks good.".to_owned(),
                        snippet: Vec::new(),
                        scope: Vec::new(),
                        round: Some(1),
                        revision: 1,
                        sent_revision: Some(1),
                        updated_ms: 4_200,
                    },
                )?;
                review.add_round(
                    &review_id,
                    &store::reviews::Round {
                        n: 1,
                        snapshot: "1111111".to_owned(),
                        base_commit: "0000000".to_owned(),
                        input_id: b"round-1".to_vec(),
                        sent_ms: 4_300,
                    },
                )?;
                review.mark_file(&review_id, "src/lib.rs", Some("deadbeef"))?;
                review.set_row(Some(&wire::AgentReview {
                    review_id: review_id.clone(),
                    drafts: 0,
                    counter: 1,
                    moved: false,
                }))?;
                Ok(())
            })
            .unwrap();
        store.flush_to_drive().unwrap();
    }
    // Signed in once and signed out since: tied to its account, dialling
    // nothing.
    node::harness::write_signed_out_account(&install.profile_dir(), SERVICE, SUBJECT, EMAIL)
        .unwrap();
    copy_files(&install.data_dir, &out.join(DATA));
    std::fs::copy(install.path(SETTINGS), out.join(SETTINGS)).unwrap();
    copy_files(&repository, &out.join(REPOSITORY));
    rename_all(out, ".git", KEPT_GIT);
}

/// Waits until the profile's store answers `holds`.
async fn until_store(
    runtime: &Arc<ProfileRuntime>,
    what: &str,
    holds: impl Fn(&store::Sqlite) -> bool + Clone + Send + 'static,
) {
    until(what, || {
        let (runtime, holds) = (runtime.clone(), holds.clone());
        async move {
            match runtime.read_store(move |store| holds(store)).await {
                Ok(true) => Ok(()),
                Ok(false) => Err("not yet".to_owned()),
                Err(error) => Err(error.to_string()),
            }
        }
    })
    .await
    .unwrap();
}
