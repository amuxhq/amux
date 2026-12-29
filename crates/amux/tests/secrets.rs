//! `amux secret`: a key goes in without being shown or being an argument, is
//! locked for the devices that open it, and is never printed.

use std::process::{Output, Stdio};
use std::sync::{Arc, Mutex};

use client::secrets::{Guard, GuardFailed, Vault, VaultName, vault_to_save_to};
use support::desk::{Desk, LONG_GRACE_SECS};
#[cfg(unix)] // out of scope on Windows: tui, a real terminal driven through a pty
use support::term::Term;
use tokio::io::AsyncWriteExt as _;
use wire::approval_service_client::ApprovalServiceClient;
use wire::{ApprovalRequest, ErrorCode, answer_approval_request as answers};

use crate::support;

const PLANTED: &str = "sk_PLANTED_command";

/// An app's guard, which keeps its vaults in memory.
#[derive(Default)]
struct Pretend(Mutex<Vec<Vault>>);

impl Guard for Pretend {
    fn vaults(&self) -> Result<Vec<VaultName>, GuardFailed> {
        Ok(self.0.lock().unwrap().iter().map(Vault::name).collect())
    }

    fn person_shows(&self) -> wire::PersonShows {
        wire::PersonShows::TouchId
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
    let vault = vault_to_save_to(&*guard).await.unwrap();
    drop(client.secrets().guard(own, guard.clone()).await.unwrap());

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

    // Its key is replaced, and all it isn't told is kept.
    let again = with(&desk, &["secret", "add", "hetzner"], "another-key").await;
    assert!(again.status.success(), "{again:?}");
    let said = String::from_utf8(again.stdout).unwrap();
    assert_eq!(said, "✓ Replaced the key of Hetzner\n");
    let listed_again = desk.run(&["secret", "ls"]).await;
    assert_eq!(listed_again, listed);
    let now = client.secrets().now().await.unwrap();
    assert_ne!(now.secrets[0].secret.as_ref(), Some(secret));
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
    vault_to_save_to(&*guard).await.unwrap();
    drop(client.secrets().guard(own, guard).await.unwrap());

    let args = ["secret", "add", "Fly"];
    let no_programs = [("PATH", "/nowhere")];
    let mut term = Term::run_with(&desk, &desk.amux_path(), &args, &no_programs, 24, 80);
    term.shows("Paste the key:").await;
    term.type_keys(format!("{PLANTED}\r").as_bytes()).await;
    let said = term.exits().await;
    assert!(said.contains("Saved Fly"), "{said}");
    assert!(!said.contains(PLANTED), "the key was shown");
}

/// A desk with one secret, `Fly`, and its person's client. Its agents do
/// `steps`.
async fn with_a_secret(steps: Vec<provider_fakes::Step>) -> (Desk, client::Client) {
    let desk = Desk::new(
        false,
        LONG_GRACE_SECS,
        node::version(),
        "http://127.0.0.1:9/",
        steps,
    );
    desk.run(&["server", "start"]).await;
    let client = support::client(&desk.socket).await;
    let own = client.admin().get_device_identity().await.unwrap();
    let guard = Arc::new(Pretend::default());
    vault_to_save_to(&*guard).await.unwrap();
    let own = own.host_id[..].try_into().unwrap();
    drop(client.secrets().guard(own, guard).await.unwrap());
    let added = with(&desk, &["secret", "add", "Fly"], "another-key\n").await;
    assert!(added.status.success(), "{added:?}");
    (desk, client)
}

/// What the commands in this desk's terminals ask for, once there are `count`.
async fn typed(client: &client::Client, count: usize) -> Vec<ApprovalRequest> {
    let own = client.admin().get_device_identity().await.unwrap().host_id;
    let asked = support::until("what the terminals ask for", || async {
        let mut events = client.inventory().subscribe().await.unwrap();
        // Every host is told of before the stream has caught up.
        for _ in 0..1000 {
            let Some(event) = futures_util::StreamExt::next(&mut events).await else {
                break;
            };
            if let Some(wire::inventory_event::Of::Host(entry)) = event.unwrap().of
                && entry.host_id() == own
            {
                let asked = entry.approvals;
                return match asked.len() == count {
                    true => Ok(asked),
                    false => Err(format!("{asked:?}")),
                };
            }
        }
        Err("no entry".to_owned())
    });
    asked.await.unwrap()
}

async fn answers(
    client: &client::Client,
    request: &ApprovalRequest,
    allows: bool,
) -> Result<(), wire::ErrorCode> {
    let given = request.secrets.iter().map(|one| wire::GivenSecret {
        placeholder: one.placeholder.clone(),
        name: one.name.clone(),
        description: String::new(),
        key: PLANTED.as_bytes().to_vec(),
        unsaved: false,
    });
    let answer = match allows {
        true => answers::Answer::Allowed(wire::Allowed {
            given: given.collect(),
        }),
        false => answers::Answer::Refused(wire::Empty {}),
    };
    let own = client.admin().get_device_identity().await.unwrap().host_id;
    let there = client.carried_to(&own).unwrap();
    let origin = there.origin();
    let mut person = ApprovalServiceClient::with_origin(there, origin);
    let answer = wire::AnswerApprovalRequest {
        request_id: request.request_id.clone(),
        answer: Some(answer),
    };
    let went = person.answer_approval(answer).await;
    went.map(drop)
        .map_err(|why| client::RpcError::from(why).code().unwrap())
}

#[cfg(unix)] // Unix only by nature: lines for sh, in a terminal
fn runs(desk: &Desk, line: &str) -> Term {
    let args = [
        "secret",
        "run",
        "--env",
        "TOKEN=Fly",
        "--",
        "sh",
        "-c",
        line,
    ];
    Term::run(desk, &desk.amux_path(), &args, 24, 100)
}

/// It is the program that the person types to, with the key in its
/// environment and in nothing that amux keeps.
#[cfg(unix)] // Unix only by nature: lines for sh, in a terminal
#[tokio::test(flavor = "multi_thread")]
async fn a_command_runs_in_its_terminal_once_it_is_allowed() {
    let (desk, client) = with_a_secret(Vec::new()).await;
    let mut term = runs(
        &desk,
        "read line; echo \"$line: ${#TOKEN} letters\"; exit 3",
    );
    term.shows("Waiting for you to allow this").await;
    let asked = typed(&client, 1).await.remove(0);
    let Some(wire::approval_request::Wants::Run(run)) = &asked.wants else {
        panic!("{asked:?}");
    };
    assert_eq!(run.command[..2], ["sh", "-c"]);
    assert_eq!(run.script, None, "it names no file");
    assert!(
        run.folder
            .ends_with(desk.work.file_name().unwrap().to_str().unwrap())
    );
    assert_eq!((&*asked.secrets[0].placeholder, &*asked.why), ("TOKEN", ""));

    answers(&client, &asked, true).await.unwrap();
    let again = answers(&client, &asked, false).await;
    assert_eq!(again, Err(ErrorCode::NotFound), "the first answer counts");
    typed(&client, 0).await;
    term.type_keys(b"hello\r").await;
    let (status, said) = term.ends().await;
    assert_eq!(status.exit_code(), 3, "it ends as the program does");
    let letters = PLANTED.len();
    assert!(
        said.contains(&format!("hello: {letters} letters")),
        "{said}"
    );
    assert!(said.contains("✓ Allowed"), "{said}");
    let mut folders = vec![desk.root.path().to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let (entry, path) = entry
                .map(|it| (it.file_type().unwrap(), it.path()))
                .unwrap();
            if entry.is_dir() {
                folders.push(path);
            } else if entry.is_file() {
                let kept = std::fs::read(&path).unwrap();
                let mut parts = kept.windows(PLANTED.len());
                assert!(
                    !parts.any(|it| it == PLANTED.as_bytes()),
                    "it is in {path:?}"
                );
            }
        }
    }
}

/// Each way that nothing is run: a no, one that is ended while it waits, and
/// amux going away.
#[cfg(unix)] // Unix only by nature: lines for sh, in a terminal
#[tokio::test(flavor = "multi_thread")]
async fn a_command_that_is_not_allowed_runs_nothing() {
    let (desk, client) = with_a_secret(Vec::new()).await;
    // One that nobody saved is asked for all the same: it can be pasted.
    let missing = ["secret", "run", "--env", "TOKEN=Flyy", "--", "true"];
    let mut term = Term::run(&desk, &desk.amux_path(), &missing, 24, 100);
    term.shows("No secret is called Flyy").await;
    let asked = typed(&client, 1).await.remove(0);
    assert_eq!(asked.secrets[0].name, "Flyy");
    answers(&client, &asked, false).await.unwrap();
    let (_, said) = term.ends().await;
    assert!(said.contains("you said no"), "{said}");

    let term = runs(&desk, "touch ran");
    let asked = typed(&client, 1).await.remove(0);
    answers(&client, &asked, false).await.unwrap();
    let (_, said) = term.ends().await;
    assert!(said.contains("you said no"), "{said}");

    let term = runs(&desk, "touch ran");
    let asked = typed(&client, 1).await.remove(0);
    term.type_keys(b"\x03").await;
    assert!(!term.ends().await.0.success());
    typed(&client, 0).await;
    let late = answers(&client, &asked, true).await;
    assert_eq!(late, Err(ErrorCode::NotFound));

    let term = runs(&desk, "touch ran");
    typed(&client, 1).await;
    desk.run(&["server", "stop"]).await;
    let (_, said) = term.ends().await;
    assert!(said.contains("nothing was run"), "{said}");
    assert!(!desk.work.join("ran").exists());
}

/// Windows has no way for one program to become another: amux stays, and ends
/// as the program does. This one is a batch file, as npm's programs are.
#[cfg(windows)] // Windows only by nature: batch files
#[tokio::test(flavor = "multi_thread")]
async fn a_batch_file_runs_once_it_is_allowed_and_amux_ends_as_it_does() {
    let (desk, client) = with_a_secret(Vec::new()).await;
    let program = desk.work.join("deploy.cmd");
    let lines = [
        "@echo off",
        "set /p LINE=",
        "echo %LINE%: %TOKEN% %~1",
        "exit 3",
    ];
    std::fs::write(&program, lines.join("\r\n")).unwrap();
    let program = program.to_str().unwrap();
    let args = [
        "secret",
        "run",
        "--env",
        "TOKEN=Fly",
        "--",
        program,
        "to the shop",
    ];
    let allows = async {
        let asked = typed(&client, 1).await.remove(0);
        answers(&client, &asked, true).await.unwrap();
    };
    let (ran, ()) = tokio::join!(with(&desk, &args, "hello\r\n"), allows);
    assert_eq!(ran.status.code(), Some(3), "{ran:?}");
    let said = String::from_utf8(ran.stdout).unwrap();
    assert!(
        said.contains(&format!("hello: {PLANTED} to the shop")),
        "{said}"
    );
    typed(&client, 0).await;
}

/// What the program prints would be in the agent's chat, with the key in it.
#[tokio::test(flavor = "multi_thread")]
async fn an_agents_own_shell_is_asked_for_by_nobody() {
    // Even from a session of its own.
    let line = "AMUX_CONFIG=../config.toml ../bin/amux secret run --env TOKEN=Fly -- touch ran \
                > said 2>&1; touch over";
    let runs = provider_fakes::Step::Spawn {
        command: line.to_owned(),
    };
    let (desk, client) = with_a_secret(vec![runs, provider_fakes::Step::TurnEnd]).await;
    let work = desk.work.to_str().unwrap();
    desk.run(&["new", "claude", "--cwd", work, "--prompt", "go"])
        .await;
    let over = support::until("the command to end", || async {
        let over = desk.work.join("over").exists();
        over.then_some(()).ok_or("it runs")
    });
    over.await.unwrap();
    let said = std::fs::read_to_string(desk.work.join("said")).unwrap();
    assert!(said.contains("run_with_secret"), "{said}");
    typed(&client, 0).await;
    assert!(!desk.work.join("ran").exists());
}
