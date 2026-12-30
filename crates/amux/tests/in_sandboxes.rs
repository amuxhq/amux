//! `amux sandbox` and `amux new --sandbox`: what is refused before anything
//! is started, in words that say what to do, and what a person has read back
//! and let go of.

use std::path::PathBuf;
use std::sync::Arc;

use node::shared::providers::Accounts;
use prost::Message as _;
use support::desk::{Desk, LONG_GRACE_SECS, say};

use crate::support;

async fn refused(desk: &Desk, args: &[&str]) -> String {
    let output = desk.amux(args).await;
    let said = String::from_utf8_lossy(&output.stderr).into_owned();
    say(format!("$ amux {}\n  {said}", args.join(" ")));
    assert!(!output.status.success(), "{args:?} was not refused");
    said
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sandbox_that_cannot_be_is_refused_before_anything_starts() {
    let desk = desk();
    desk.run(&["server", "start"]).await;
    let work = desk.work.to_string_lossy().into_owned();
    let new = |agent: &'static str| {
        let work = work.clone();
        let desk = &desk;
        async move {
            let args = ["new", agent, "--sandbox", "--cwd", &work, "--prompt", "fix"];
            refused(desk, &args).await
        }
    };

    let said = new("goose").await;
    assert!(said.contains("sandboxes don’t run goose"), "{said}");

    let git = |args: &[&str]| {
        let git = std::process::Command::new("git")
            .args(args)
            .current_dir(&desk.work)
            .status();
        assert!(git.unwrap().success(), "git {args:?}");
    };
    git(&["init", "-q", "-b", "main"]);
    let nowhere = "origin a sandbox can clone";
    let said = new("claude").await;
    assert!(said.contains(nowhere), "no origin: {said}");
    git(&["remote", "add", "origin", "/srv/shop.git"]);
    let said = new("claude").await;
    assert!(said.contains(nowhere), "an origin on this disk: {said}");

    let said = refused(&desk, &["sandbox", "connect", "nova"]).await;
    assert!(said.contains("nova is not boat, sprites or e2b"), "{said}");
    assert_eq!(desk.run(&["ls"]).await, "No agents.\n");
}

fn desk() -> Desk {
    Desk::new(
        false,
        LONG_GRACE_SECS,
        node::version(),
        "http://127.0.0.1:9/",
        Vec::new(),
    )
}

/// A daemon on the desk that opens no account: nothing here reaches a
/// provider.
async fn daemon(desk: &Desk) -> (node::Daemon, Arc<node::ProfileRuntime>) {
    let profile = node::create_profile(&desk.data).unwrap();
    let options = node::StartOptions {
        settings: node::SettingsOptions {
            home: Some(desk.root.path().join("home")),
            ..Default::default()
        },
        data_dir: desk.data.clone(),
        boot_id: Some("boot-1".to_owned()),
        launch: node::Launch {
            install_path: PathBuf::from("/nonexistent/amux"),
            accounts: Accounts::new(|_, _| None),
            ..node::Launch::default()
        },
        clock: Arc::new(agent_dir::SystemClock),
        push: Arc::new(node::NoopSender),
        daemon_log: None,
        supervisor_log: None,
        front_door: Some(desk.socket.clone()),
        edge: node::EdgeOptions::default(),
        analytics: node::Telemetry::Off,
        reporting: node::Reporting::off(),
    };
    let daemon = node::start(options, None).await.unwrap();
    let runtime = daemon.profile(profile).unwrap().clone();
    (daemon, runtime)
}

#[tokio::test(flavor = "multi_thread")]
async fn an_account_is_let_go_of_once_its_person_knows_what_stays_there() {
    let desk = desk();
    let (daemon, runtime) = daemon(&desk).await;
    let set = |name: String, value: Vec<u8>| runtime.shared().set(&name, value).unwrap();
    let account = uuid::Uuid::new_v4();
    let fly = wire::SharedSandboxProvider {
        kind: wire::SandboxProviderKind::Sprites as i32,
        key: "key".into(),
        label: "ada".into(),
        mark: "abc123".into(),
    };
    set(format!("sandbox-provider/{account}"), fly.encode_to_vec());
    for (title, commits) in [("Upgrade to Next 17", 1), ("Fix the totals", 0)] {
        let id = uuid::Uuid::new_v4();
        let sandbox = wire::SharedSandbox {
            repository: "github.com/acme/shop".into(),
            sandbox_provider_id: account.as_bytes().to_vec(),
            purpose: wire::SandboxPurpose::Chat as i32,
            pubkey: vec![7 + commits as u8; 1952],
            ..Default::default()
        };
        let folder = wire::UnpushedCount {
            folder: "/work/shop".into(),
            commits,
            ..Default::default()
        };
        let said = wire::SharedSandboxSaid {
            chat: Some(wire::SharedChat {
                agent_id: uuid::Uuid::new_v4().as_bytes().to_vec(),
                provider: "claude".into(),
                name: "shop".into(),
                title: Some(title.into()),
                created_at_ms: 1,
                ..Default::default()
            }),
            unpushed: Some(wire::UnpushedCounts {
                folders: vec![folder],
                said_at_ms: 1,
            }),
            ..Default::default()
        };
        set(format!("sandbox-said/{id}"), said.encode_to_vec());
        set(format!("sandbox/{id}"), sandbox.encode_to_vec());
    }
    let listed = support::until("both chats are listed", async || {
        let listed = desk.run(&["sandbox", "list"]).await;
        let both = ["Upgrade", "Fix"].iter().all(|word| listed.contains(word));
        both.then_some(listed).ok_or("one is missing")
    });
    // This device never heard from either, so since when they sleep is not
    // said.
    assert_eq!(
        listed.await.unwrap(),
        "REPOSITORY  CHAT                RUNS ON      STATE\n\
         shop        Fix the totals      Fly Sprites  asleep\n\
         shop        Upgrade to Next 17  Fly Sprites  asleep, 1 commit not pushed\n"
    );

    let said = refused(&desk, &["sandbox", "disconnect", "boat"]).await;
    assert!(said.contains("boat is not connected"), "{said}");
    let asked = desk.amux(&["sandbox", "disconnect", "sprites"]).await;
    assert!(!asked.status.success(), "nobody said yes");
    let words = String::from_utf8(asked.stdout).unwrap();
    assert_eq!(
        words,
        "2 sandboxes stay in your Fly account. You may still be paying Fly for them, and amux can’t \
         reach them until you connect again.\nDisconnect Fly Sprites? [y/N] "
    );
    let done = desk
        .run(&["sandbox", "disconnect", "sprites", "--yes"])
        .await;
    assert!(done.ends_with("✓ Disconnected Fly Sprites\n"), "{done}");
    let said = refused(&desk, &["sandbox", "disconnect", "sprites"]).await;
    assert!(said.contains("sprites is not connected"), "{said}");
    let still = desk.run(&["sandbox", "list"]).await;
    assert!(still.contains("Fix the totals"), "{still}");

    drop(runtime);
    daemon.shutdown().await.unwrap();
}
