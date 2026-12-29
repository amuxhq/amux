//! Signing Claude, Codex and GitHub in for sandboxes, through the real
//! helper and pretend `claude`, `codex` and `gh`.

use std::sync::Arc;
use std::time::Duration;

use futures_util::StreamExt as _;
use node::{Daemon, Launch, ProfileRuntime};
use prost::Message as _;
use provider_fakes::dispatch::{self, Plan};
use provider_fakes::sign_in::{CLAUDE_CODE, Vendor, claude_token, codex_pass, codex_pass_of};
use support::synthetic::quiet_launch;
use support::*;
use tokio::sync::mpsc;
use wire::program_sign_in_card::State;
use wire::shared_sign_in::SignIn;
use wire::sign_in_program_request::{Begin, Step};
use wire::{
    ProgramSignInPage, SharedSignIn, SignInFor, SignInProgramRequest, SignInProgramResponse,
};

use crate::support;

const DAY_S: i64 = 24 * 60 * 60;

/// A device with pretend programs, and what the vendors know of it.
struct Device {
    install: Install,
    vendor: Vendor,
    daemon: Daemon,
    runtime: Arc<ProfileRuntime>,
}

impl Device {
    async fn start() -> Device {
        let install = Install::new();
        let (vendor, bin) = (Vendor(install.path("vendor")), install.path("bin"));
        std::fs::create_dir_all(&vendor.0).unwrap();
        let plan = Plan::SignIn {
            dir: vendor.0.clone(),
        };
        let fake = provider_fakes::binaries::path(dispatch::BINARY);
        for name in ["claude", "codex", "gh"] {
            dispatch::install(&fake, &dispatch::program(&bin, name), &plan).unwrap();
        }
        let launch = Launch {
            install_path: amux_binary(),
            claude_command: "claude".into(),
            codex_command: "codex".into(),
            provider_env: [("PATH".to_owned(), bin.display().to_string())].into(),
            ..quiet_launch()
        };
        let daemon = node::start(install.serving("boot-1", launch), None)
            .await
            .unwrap();
        let runtime = runtime(&daemon, &install);
        Device {
            install,
            vendor,
            daemon,
            runtime,
        }
    }

    /// What every sandbox may have of `program`'s sign-in.
    fn kept(&self, program: &str) -> Option<SharedSignIn> {
        self.runtime.shared().read(|list| {
            let value = list.get(&format!("sign-in/{program}"))?;
            Some(SharedSignIn::decode(value).unwrap())
        })
    }

    async fn stop(self) {
        let Device {
            install: _install,
            daemon,
            runtime,
            ..
        } = self;
        drop(runtime);
        daemon.shutdown().await.unwrap();
    }
}

/// `pass` as every sandbox is to have it.
fn shared_pass(pass: &str) -> SignIn {
    SignIn::Pass(sign_ins::pass::file(pass).unwrap())
}

/// The next card, as a person sees it.
async fn card(
    cards: &mut (impl futures_util::Stream<Item = Result<SignInProgramResponse, tonic::Status>> + Unpin),
) -> State {
    let next = tokio::time::timeout(PATIENCE, cards.next()).await;
    let card = next.expect("a card in time").expect("a card").unwrap();
    card.card.unwrap().state.unwrap()
}

/// On a computer, Claude shows its page and takes the code pasted back, a
/// wrong one said to be; Codex and GitHub give what they are signed in with
/// and are left as they were.
#[tokio::test(flavor = "multi_thread")]
async fn a_computer_signs_its_programs_in_for_sandboxes() {
    let mac = Device::start().await;
    let mut service = wire::host_service_client(addressed(&mac.runtime, "amux.local").await);
    let begins = |program: &str, what_for: SignInFor| {
        let (steps, asked) = mpsc::channel(4);
        let first = Step::Begin(Begin {
            program: program.to_owned(),
            what_for: what_for as i32,
        });
        steps
            .try_send(SignInProgramRequest { step: Some(first) })
            .unwrap();
        (steps, tokio_stream(asked))
    };
    let begin = |program: &str| begins(program, SignInFor::Sandboxes);

    // Its own programs are not signed in this way yet, and it says so.
    let (_steps, asked) = begins("claude", SignInFor::ThisHost);
    let refused = service.sign_in_program(asked).await.unwrap_err();
    assert_eq!(refused.code(), tonic::Code::FailedPrecondition);

    let (steps, asked) = begin("claude");
    let mut cards = service.sign_in_program(asked).await.unwrap().into_inner();
    let page = ProgramSignInPage {
        url: "https://claude.ai/oauth/authorize?abc".into(),
        wants_answer: true,
        ..Default::default()
    };
    assert_eq!(card(&mut cards).await, State::Page(page.clone()));
    let paste = |code: &str| SignInProgramRequest {
        step: Some(Step::Typed(code.to_owned())),
    };
    steps.send(paste("half")).await.unwrap();
    let said = "That doesn't look like the full code.".to_owned();
    assert_eq!(
        card(&mut cards).await,
        State::Page(ProgramSignInPage { said, ..page })
    );
    steps.send(paste(CLAUDE_CODE)).await.unwrap();
    assert_eq!(card(&mut cards).await, State::Done(true));
    let kept = mac.kept("claude").unwrap();
    assert_eq!(kept.sign_in, Some(SignIn::Token(claude_token())));
    let year = 365 * DAY_S * 1000;
    let left = kept.ends_at_ms.unwrap() - jiff::Timestamp::now().as_millisecond();
    assert!((year - 600_000..=year).contains(&left), "{left}");

    let now = jiff::Timestamp::now().as_second();
    let pass = codex_pass(now - DAY_S, now + 9 * DAY_S);
    mac.vendor.signed_in_to_codex(&pass);
    mac.vendor.signed_in_to_github("gho_held");
    for (program, sign_in) in [
        ("codex", shared_pass(&pass)),
        ("github", SignIn::Token("gho_held".into())),
    ] {
        let (_steps, asked) = begin(program);
        let cards = service.sign_in_program(asked).await.unwrap();
        assert_eq!(card(&mut cards.into_inner()).await, State::Done(true));
        assert_eq!(mac.kept(program).unwrap().sign_in, Some(sign_in));
    }
    let codex = mac.kept("codex").unwrap();
    assert_eq!(codex.ends_at_ms, Some((now + 9 * DAY_S) * 1000));
    assert_eq!(codex.renewed_by_host_id, mac.runtime.host().as_bytes());
    assert_eq!(mac.vendor.renewals(), 0);
    drop(service);
    mac.stop().await;
}

fn tokio_stream<T: Send + 'static>(
    mut asked: mpsc::Receiver<T>,
) -> impl futures_util::Stream<Item = T> + Send + 'static {
    futures_util::stream::poll_fn(move |cx| asked.poll_recv(cx))
}

/// A pass past its half is got afresh once by the computer whose Codex it
/// is, and every device then has the next.
#[tokio::test(flavor = "multi_thread")]
async fn the_owning_computer_renews_codexs_pass_once() {
    let mac = Device::start().await;
    let now = jiff::Timestamp::now().as_second();
    let old = codex_pass(now - 6 * DAY_S, now + 4 * DAY_S);
    let next = codex_pass(now, now + 10 * DAY_S);
    mac.vendor.signed_in_to_codex(&old);
    mac.vendor.next_codex_pass(&next);
    let mut changes = mac.runtime.shared().changes();
    let sign_in = SharedSignIn {
        sign_in: Some(shared_pass(&old)),
        ends_at_ms: Some((now + 4 * DAY_S) * 1000),
        renewed_by_host_id: mac.runtime.host().as_bytes().to_vec(),
        account: None,
    };
    let shared = mac.runtime.shared();
    shared
        .set("sign-in/codex", sign_in.encode_to_vec())
        .unwrap();
    tokio::time::timeout(PATIENCE, async {
        while mac.kept("codex").unwrap().sign_in != Some(shared_pass(&next)) {
            changes.changed().await.unwrap();
        }
    })
    .await
    .expect("the next pass");
    // Nothing more is due, so nothing more is asked of OpenAI.
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(mac.vendor.renewals(), 1);
    mac.stop().await;
}

/// Its person signed this computer's Codex in to another account since, which
/// they never gave sandboxes.
#[tokio::test(flavor = "multi_thread")]
async fn another_accounts_pass_is_never_shared_by_a_renewal() {
    let mac = Device::start().await;
    let now = jiff::Timestamp::now().as_second();
    let old = codex_pass(now - 6 * DAY_S, now + 4 * DAY_S);
    let works = codex_pass_of("work", now - 6 * DAY_S, now + 4 * DAY_S);
    mac.vendor.signed_in_to_codex(&works);
    let next = codex_pass_of("work", now, now + 10 * DAY_S);
    mac.vendor.next_codex_pass(&next);
    let sign_in = SharedSignIn {
        sign_in: Some(shared_pass(&old)),
        ends_at_ms: Some((now + 4 * DAY_S) * 1000),
        renewed_by_host_id: mac.runtime.host().as_bytes().to_vec(),
        account: None,
    };
    let shared = mac.runtime.shared();
    shared
        .set("sign-in/codex", sign_in.encode_to_vec())
        .unwrap();
    tokio::time::timeout(PATIENCE, async {
        while mac.vendor.renewals() == 0 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("Codex to be asked");
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(mac.kept("codex").unwrap().sign_in, Some(shared_pass(&old)));
    mac.stop().await;
}
