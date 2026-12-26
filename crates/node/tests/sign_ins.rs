//! Signing Claude, Codex and GitHub in for sandboxes, through the real
//! helper and pretend `claude`, `codex` and `gh`.

use std::sync::Arc;
use std::time::Duration;

use futures_util::StreamExt as _;
use node::{Daemon, Edge, Launch, ProfileRuntime, Role};
use prost::Message as _;
use provider_fakes::dispatch::{self, Plan};
use provider_fakes::sign_in::{
    CLAUDE_CODE, DEVICE_CODE, NEW_GITHUB_TOKEN, Vendor, claude_token, codex_pass,
};
use support::synthetic::quiet_launch;
use support::*;
use tokio::sync::mpsc;
use wire::program_sign_in_card::State;
use wire::sign_in_for_sandboxes_request::Step;
use wire::{
    ProgramSignInPage, SharedSignIn, SignInForSandboxesRequest, SignInForSandboxesResponse,
};

use crate::support;

const DAY_S: i64 = 24 * 60 * 60;

/// A device with pretend programs, and what the vendors know of it.
struct Device {
    install: Install,
    vendor: Vendor,
    daemon: Daemon,
    runtime: Arc<ProfileRuntime>,
    edge: Arc<Edge>,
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
        let edge = runtime.edge().unwrap();
        Device {
            install,
            vendor,
            daemon,
            runtime,
            edge,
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
            edge,
            ..
        } = self;
        drop((runtime, edge));
        daemon.shutdown().await.unwrap();
    }
}

/// The next card, as a person sees it.
async fn card(
    cards: &mut (
             impl futures_util::Stream<Item = Result<SignInForSandboxesResponse, tonic::Status>> + Unpin
         ),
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
    let mut service = wire::sandbox_service_client(addressed(&mac.runtime, "amux.local").await);
    let begin = |program: &str| {
        let (steps, asked) = mpsc::channel(4);
        let first = Step::Program(program.to_owned());
        steps
            .try_send(SignInForSandboxesRequest { step: Some(first) })
            .unwrap();
        (steps, tokio_stream(asked))
    };

    let (steps, asked) = begin("claude");
    let mut cards = service
        .sign_in_for_sandboxes(asked)
        .await
        .unwrap()
        .into_inner();
    let page = ProgramSignInPage {
        url: "https://claude.ai/oauth/authorize?abc".into(),
        wants_answer: true,
        ..Default::default()
    };
    assert_eq!(card(&mut cards).await, State::Page(page.clone()));
    let paste = |code: &str| SignInForSandboxesRequest {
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
    assert_eq!(kept.secret, claude_token());
    let year = 365 * DAY_S * 1000;
    let left = kept.ends_at_ms.unwrap() - jiff::Timestamp::now().as_millisecond();
    assert!((year - 600_000..=year).contains(&left), "{left}");

    let now = jiff::Timestamp::now().as_second();
    let pass = codex_pass(now - DAY_S, now + 9 * DAY_S);
    mac.vendor.signed_in_to_codex(&pass);
    mac.vendor.signed_in_to_github("gho_held");
    for (program, secret) in [("codex", pass.as_str()), ("github", "gho_held")] {
        let (_steps, asked) = begin(program);
        let cards = service.sign_in_for_sandboxes(asked).await.unwrap();
        assert_eq!(card(&mut cards.into_inner()).await, State::Done(true));
        assert_eq!(mac.kept(program).unwrap().secret, secret);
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
        secret: old,
        ends_at_ms: Some((now + 4 * DAY_S) * 1000),
        renewed_by_host_id: mac.runtime.host().as_bytes().to_vec(),
    };
    let shared = mac.runtime.shared();
    shared
        .set("sign-in/codex", sign_in.encode_to_vec())
        .unwrap();
    tokio::time::timeout(PATIENCE, async {
        while mac.kept("codex").unwrap().secret != next {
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

/// With only a phone, Codex and GitHub are signed in on a sandbox by a code
/// typed on the vendor's page. The phone keeps what comes of it; the sandbox
/// keeps nothing, and answers no device but the ones that control it.
#[tokio::test(flavor = "multi_thread")]
async fn a_phone_signs_in_on_a_sandbox_it_controls() {
    let (phone, sandbox) = (Device::start().await, Device::start().await);
    let now = jiff::Timestamp::now().as_second();
    let pass = codex_pass(now, now + 10 * DAY_S);
    sandbox.vendor.next_codex_pass(&pass);
    phone.edge.trust(&sandbox.edge).await.unwrap();
    sandbox.edge.trust(&phone.edge).await.unwrap();
    let link = phone.edge.link_in_process(&sandbox.edge).unwrap();
    let on = sandbox.runtime.host();
    assert!(wait_for_route(&phone.edge, on, PATIENCE).await);

    let nothing_typed = || futures_util::stream::pending().boxed();
    let begin = |program: &str| {
        phone
            .runtime
            .sign_in_on(on, program.to_owned(), nothing_typed())
    };
    let refused = begin("github").await.err().unwrap();
    assert_eq!(refused.code(), tonic::Code::PermissionDenied);
    let said = wire::SharedDevice {
        name: "phone".into(),
        pubkey: phone.edge.public_key().to_vec(),
        ..wire::SharedDevice::default()
    };
    sandbox
        .edge
        .assign(phone.runtime.host(), said, Role::Controller)
        .await
        .unwrap();

    let mut waiting = Vec::new();
    for (program, url) in [
        ("codex", "https://auth.openai.com/codex/device"),
        ("github", "https://github.com/login/device"),
    ] {
        let mut cards = begin(program).await.unwrap();
        let page = ProgramSignInPage {
            url: url.into(),
            code: DEVICE_CODE.into(),
            ..Default::default()
        };
        assert_eq!(card(&mut cards).await, State::Page(page));
        waiting.push(cards);
    }
    assert_eq!(phone.kept("codex"), None);
    sandbox.vendor.approve();
    for cards in &mut waiting {
        assert_eq!(card(cards).await, State::Done(true));
    }
    let codex = phone.kept("codex").unwrap();
    assert_eq!(codex.secret, pass);
    assert!(codex.renewed_by_host_id.is_empty());
    assert_eq!(phone.kept("github").unwrap().secret, NEW_GITHUB_TOKEN);
    for program in ["codex", "gh"] {
        assert!(!sandbox.vendor.0.join(program).exists());
        assert_eq!(sandbox.kept(program), None);
    }
    drop((waiting, link));
    phone.stop().await;
    sandbox.stop().await;
}
