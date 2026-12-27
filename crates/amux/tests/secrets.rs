//! `amux secret`: a key goes in without being shown or being an argument, is
//! locked for the devices that open it, and is never printed.

use std::process::{Output, Stdio};
use std::sync::{Arc, Mutex};

use client::secrets::{Guard, GuardFailed, Vault, VaultName};
use support::desk::{Desk, LONG_GRACE_SECS};
#[cfg(unix)] // out of scope on Windows: tui, a real terminal driven through a pty
use support::term::Term;
use tokio::io::AsyncWriteExt as _;

use crate::support;

const PLANTED: &str = "sk_PLANTED_command";

/// An app's guard, which keeps its vaults in memory.
#[derive(Default)]
struct Pretend(Mutex<Vec<Vault>>);

impl Guard for Pretend {
    fn vaults(&self) -> Result<Vec<VaultName>, GuardFailed> {
        Ok(self.0.lock().unwrap().iter().map(Vault::name).collect())
    }

    async fn open(&self, _: &[VaultName], _: &str) -> Result<Vec<Vault>, GuardFailed> {
        Err(GuardFailed::Failed("no command opens a vault".to_owned()))
    }

    async fn keep(&self, vaults: Vec<Vault>) -> Result<(), GuardFailed> {
        self.0.lock().unwrap().extend(vaults);
        Ok(())
    }
}

/// `amux` with `typed` piped in.
async fn with(desk: &Desk, args: &[&str], typed: &str) -> Output {
    let mut command = desk.command(args);
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut running = command.spawn().unwrap();
    let mut stdin = running.stdin.take().unwrap();
    // One that refuses before it reads closes this first.
    let _ = stdin.write_all(typed.as_bytes()).await;
    drop(stdin);
    running.wait_with_output().await.unwrap()
}

async fn refused(desk: &Desk, args: &[&str]) -> String {
    let output = with(desk, args, PLANTED).await;
    assert!(!output.status.success(), "{args:?} was not refused");
    String::from_utf8(output.stderr).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_key_is_saved_listed_and_deleted_and_never_printed() {
    let desk = Desk::new(
        false,
        LONG_GRACE_SECS,
        node::version(),
        "http://127.0.0.1:9/",
        Vec::new(),
    );
    desk.run(&["server", "start"]).await;
    assert_eq!(desk.run(&["secret", "list"]).await, "No secrets yet.\n");
    let said = refused(&desk, &["secret", "add", "Hetzner"]).await;
    assert!(said.contains("none of your devices can open"), "{said}");

    // The app is open once, which makes this a device that opens secrets.
    let client = support::client(&desk.socket).await;
    let own = client.admin().get_device_identity().await.unwrap();
    let guard = Arc::new(Pretend::default());
    let own = own.host_id[..].try_into().unwrap();
    let guarding = client.secrets().guard(own, guard.clone()).await.unwrap();
    let vault = guarding.vault_to_save_to().await.unwrap();
    drop(guarding);

    let wrong = ["secret", "add", "Hetzner", "--website", "hetzner"];
    let said = refused(&desk, &wrong).await;
    assert!(said.contains("hetzner isn't a website"), "{said}");
    let page = "https://api.hetzner.cloud/v1/servers";
    let add = [
        "secret",
        "add",
        "Hetzner",
        "--description",
        "Read-only",
        "--website",
        page,
    ];
    let added = with(&desk, &add, &format!("{PLANTED}\n")).await;
    assert!(added.status.success(), "{added:?}");
    let said = String::from_utf8([added.stdout, added.stderr].concat()).unwrap();
    assert!(said.contains("Saved Hetzner"), "{said}");
    assert!(!said.contains(PLANTED), "the key was printed");

    let listed = desk.run(&["secret", "ls"]).await;
    for part in ["Hetzner", "api.hetzner.cloud", "opens on", "Read-only"] {
        assert!(listed.contains(part), "no {part}: {listed}");
    }
    let now = client.secrets().now().await.unwrap();
    let secret = now.secrets[0].secret.as_ref().unwrap();
    assert_eq!(secret.vault, vault.as_bytes());
    let opened = {
        let held = guard.0.lock().unwrap();
        let id = now.secrets[0].id[..].try_into().unwrap();
        held[0].open(&id, &secret.about, &secret.locked).unwrap()
    };
    assert_eq!(opened.as_bytes(), PLANTED.as_bytes());

    let said = refused(&desk, &["secret", "add", "hetzner"]).await;
    assert!(said.contains("called hetzner already"), "{said}");
    let said = refused(&desk, &["secret", "rm", "Hetzner"]).await;
    assert!(said.contains("--force"), "{said}");
    desk.run(&["secret", "rm", "hetzner", "--force"]).await;
    assert_eq!(desk.run(&["secret", "list"]).await, "No secrets yet.\n");
    let said = refused(&desk, &["secret", "rm", "Hetzner"]).await;
    assert!(said.contains("no secret called Hetzner"), "{said}");
}

/// Whatever programs the person has: nothing but the terminal is needed to
/// keep it from showing the key.
#[cfg(unix)] // out of scope on Windows: tui, a real terminal driven through a pty
#[tokio::test(flavor = "multi_thread")]
async fn a_key_that_is_typed_is_not_shown() {
    let desk = Desk::new(
        false,
        LONG_GRACE_SECS,
        node::version(),
        "http://127.0.0.1:9/",
        Vec::new(),
    );
    desk.run(&["server", "start"]).await;
    let client = support::client(&desk.socket).await;
    let own = client.admin().get_device_identity().await.unwrap();
    let own = own.host_id[..].try_into().unwrap();
    let guard = Arc::new(Pretend::default());
    let guarding = client.secrets().guard(own, guard).await.unwrap();
    guarding.vault_to_save_to().await.unwrap();
    drop(guarding);

    let args = ["secret", "add", "Fly"];
    let no_programs = [("PATH", "/nowhere")];
    let mut term = Term::run_with(&desk, &desk.amux_path(), &args, &no_programs, 24, 80);
    term.shows("Paste the key:").await;
    term.type_keys(format!("{PLANTED}\r").as_bytes()).await;
    let said = term.exits().await;
    assert!(said.contains("Saved Fly"), "{said}");
    assert!(!said.contains(PLANTED), "the key was shown");
}
