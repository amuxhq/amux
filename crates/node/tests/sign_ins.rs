//! Signing programs in, on the computer they are on and for sandboxes, and
//! updating them, through the real helper and pretend programs.

use std::sync::Arc;
use std::time::Duration;

use futures_util::StreamExt as _;
use node::harness::{Calling, InMemory, Served, served_as};
use node::{Daemon, HostId, Launch, ProfileRuntime};
use prost::Message as _;
use provider_fakes::dispatch::{self, Plan};
use provider_fakes::sign_in::{
    ANTIGRAVITY_PASS, DEVICE_CODE, GROK_PASS, NEW_GITHUB_TOKEN, NEXT_VERSION, NO_NEWER,
    PASTED_CODE, Vendor, claude_token, codex_pass, codex_pass_of,
};
use support::synthetic::quiet_launch;
use support::*;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::sync::mpsc;
use wire::program_sign_in_card::State;
use wire::shared_sign_in::SignIn;
use wire::sign_in_program_request::{Begin, Step};
use wire::update_program_response::State as Update;
use wire::{
    CheckProgramsRequest, HostEntry, ProgramSignInPage, SharedSignIn, SignInFor,
    SignInProgramRequest, SignInProgramResponse, UpdateProgramRequest,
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
        Device::with(|_| {}).await
    }

    async fn with(change: impl FnOnce(&mut Launch)) -> Device {
        let install = Install::new();
        let (vendor, bin) = (Vendor(install.path("vendor")), install.path("bin"));
        std::fs::create_dir_all(&vendor.0).unwrap();
        let plan = Plan::SignIn {
            dir: vendor.0.clone(),
        };
        let fake = provider_fakes::binaries::path(dispatch::BINARY);
        for name in ["claude", "codex", "gh", "agy", "grok"] {
            dispatch::install(&fake, &dispatch::program(&bin, name), &plan).unwrap();
        }
        let mut launch = Launch {
            install_path: amux_binary(),
            claude_command: "claude".into(),
            codex_command: "codex".into(),
            agents: node::agents::programs(&[]).0,
            provider_env: [("PATH".to_owned(), bin.display().to_string())].into(),
            ..quiet_launch()
        };
        change(&mut launch);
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

    /// A person at this device, or at another it is paired with.
    fn person(&self, away: bool) -> Client {
        let calling = match away {
            true => Calling::PersonAt(AWAY, analytics::Client::Ios),
            false => Calling::PersonHere(analytics::Client::Mac),
        };
        wire::host_service_client(served_as(&self.runtime, Served::Profile, calling))
    }

    /// This device's own entry, once `is_so` of it.
    async fn entry(&self, is_so: impl Fn(&HostEntry) -> bool) -> HostEntry {
        let own = self.runtime.host();
        until("this device's own entry", || async {
            let entry = self.runtime.host_entry_of(own);
            entry.filter(|entry| is_so(entry)).ok_or("not yet so")
        })
        .await
        .unwrap()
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

type Client = wire::host_service_client::HostServiceClient<InMemory>;

/// The device a person signs this one's programs in from.
const AWAY: HostId = HostId::from_u128(7);

fn typed(code: &str) -> SignInProgramRequest {
    SignInProgramRequest {
        step: Some(Step::Typed(code.to_owned())),
    }
}

/// Begins a sign-in; what the person types goes in the first.
async fn begins(
    service: &mut Client,
    program: &str,
    what_for: SignInFor,
    with_key: bool,
) -> (
    mpsc::Sender<SignInProgramRequest>,
    tonic::Streaming<SignInProgramResponse>,
) {
    let (steps, asked) = mpsc::channel(4);
    let first = Step::Begin(Begin {
        program: program.to_owned(),
        what_for: what_for as i32,
        with_key,
    });
    let first = SignInProgramRequest { step: Some(first) };
    steps.try_send(first).unwrap();
    let cards = service.sign_in_program(tokio_stream(asked)).await.unwrap();
    (steps, cards.into_inner())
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
    let mut service = mac.person(false);
    let for_all = SignInFor::Sandboxes;
    let (steps, mut cards) = begins(&mut service, "claude", for_all, false).await;
    let page = ProgramSignInPage {
        url: "https://claude.ai/oauth/authorize?abc".into(),
        wants_answer: true,
        opened: true,
        ..Default::default()
    };
    assert_eq!(card(&mut cards).await, State::Page(page.clone()));
    steps.send(typed("half")).await.unwrap();
    let said = "That doesn't look like the full code.".to_owned();
    assert_eq!(
        card(&mut cards).await,
        State::Page(ProgramSignInPage { said, ..page })
    );
    steps.send(typed(PASTED_CODE)).await.unwrap();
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
        let (_steps, mut cards) = begins(&mut service, program, for_all, false).await;
        assert_eq!(card(&mut cards).await, State::Done(true));
        assert_eq!(mac.kept(program).unwrap().sign_in, Some(sign_in));
    }
    let codex = mac.kept("codex").unwrap();
    assert_eq!(codex.ends_at_ms, Some((now + 9 * DAY_S) * 1000));
    assert_eq!(codex.renewed_by_host_id, mac.runtime.host().as_bytes());
    assert_eq!(mac.vendor.renewals(), 0);

    // Whoever signs in to GitHub again is after another than this computer's.
    assert_eq!(mac.kept("github").unwrap().account.as_deref(), Some("ada"));
    let (_steps, mut cards) = begins(&mut service, "github", for_all, false).await;
    assert!(matches!(card(&mut cards).await, State::Page(page) if page.code == DEVICE_CODE));
    mac.vendor.approve();
    assert_eq!(card(&mut cards).await, State::Done(true));
    let kept = mac.kept("github").unwrap();
    assert_eq!(kept.sign_in, Some(SignIn::Token(NEW_GITHUB_TOKEN.into())));
    assert_eq!(kept.account.as_deref(), Some("ada"));
    assert_eq!(mac.vendor.held_here("gh").as_deref(), Some("gho_held"));

    // These two get one of their own, and this computer's is left alone.
    let (steps, mut cards) = begins(&mut service, "antigravity", for_all, false).await;
    assert!(matches!(card(&mut cards).await, State::Page(page) if page.wants_answer));
    steps.send(typed(PASTED_CODE)).await.unwrap();
    assert_eq!(card(&mut cards).await, State::Done(true));
    let (_steps, mut cards) = begins(&mut service, "grok", for_all, false).await;
    assert!(matches!(card(&mut cards).await, State::Page(page) if page.code == DEVICE_CODE));
    mac.vendor.approve();
    assert_eq!(card(&mut cards).await, State::Done(true));
    for (program, pass) in [("antigravity", ANTIGRAVITY_PASS), ("grok", GROK_PASS)] {
        let kept = mac.kept(program).unwrap().sign_in;
        assert_eq!(kept, Some(SignIn::Pass(pass.into())));
        assert_eq!(mac.vendor.held_here(program), None);
    }
    drop(service);
    mac.stop().await;
}

/// From another device, each program signs in here by its own command and
/// keeps the sign-in: nothing is opened here, and nothing is shared.
#[tokio::test(flavor = "multi_thread")]
async fn a_computers_own_programs_are_signed_in_from_another_device() {
    let atlas = Device::start().await;
    let now = jiff::Timestamp::now().as_second();
    atlas
        .vendor
        .next_codex_pass(&codex_pass(now, now + 9 * DAY_S));
    atlas.vendor.approve();
    let mut service = atlas.person(true);
    for program in ["claude", "antigravity"] {
        let (steps, mut cards) = begins(&mut service, program, SignInFor::ThisHost, false).await;
        let State::Page(page) = card(&mut cards).await else {
            panic!("no page for {program}");
        };
        assert!(page.wants_answer && !page.opened, "{page:?}");
        // The phone's links go as its person opens the page; the code is for
        // the sign-in under way all the same.
        drop((steps, cards));
        let (steps, mut cards) = begins(&mut service, program, SignInFor::ThisHost, false).await;
        assert_eq!(card(&mut cards).await, State::Page(page));
        steps.send(typed(PASTED_CODE)).await.unwrap();
        assert_eq!(card(&mut cards).await, State::Done(true), "{program}");
    }
    for program in ["codex", "grok", "github"] {
        let (_steps, mut cards) = begins(&mut service, program, SignInFor::ThisHost, false).await;
        assert!(
            matches!(card(&mut cards).await, State::Page(page) if page.code == DEVICE_CODE),
            "{program}"
        );
        assert_eq!(card(&mut cards).await, State::Done(true), "{program}");
    }
    for program in ["claude", "antigravity", "grok", "gh"] {
        assert!(atlas.vendor.held_here(program).is_some(), "{program}");
    }
    for program in ["claude", "codex", "antigravity", "grok", "github"] {
        assert_eq!(atlas.kept(program), None, "{program}");
    }
    let github = atlas.entry(|entry| entry.github.is_some()).await.github;
    let github = github.unwrap();
    assert!(github.installed && github.signed_in);
    assert_eq!(github.account, "ada");
    drop(service);
    atlas.stop().await;
}

/// Nobody has unlocked the Mac, so nothing can be kept in its keychain.
#[tokio::test(flavor = "multi_thread")]
async fn a_locked_mac_is_said_to_be_locked() {
    let mac = Device::start().await;
    mac.vendor.keychain_is_locked();
    let mut service = mac.person(true);
    let (steps, mut cards) = begins(&mut service, "claude", SignInFor::ThisHost, false).await;
    card(&mut cards).await;
    steps.send(typed(PASTED_CODE)).await.unwrap();
    assert_eq!(card(&mut cards).await, State::Locked(true));
    drop(service);
    mac.stop().await;
}

/// A key in the environment is given to sandboxes only once a person says so.
#[tokio::test(flavor = "multi_thread")]
async fn a_key_found_here_is_offered_and_shared_when_it_is_wanted() {
    let mac = Device::with(|launch| {
        let key = ("XAI_API_KEY".to_owned(), "xai-planted".to_owned());
        launch.provider_env.extend([key]);
    })
    .await;
    let mut sandboxes = wire::sandbox_service_client(served_as(
        &mac.runtime,
        Served::Profile,
        Calling::PersonHere(analytics::Client::Mac),
    ));
    let asked = wire::SubscribeSandboxesRequest::default();
    let mut now = sandboxes
        .subscribe_sandboxes(asked)
        .await
        .unwrap()
        .into_inner();
    let now = now.message().await.unwrap().unwrap();
    let grok = now.keys_here.iter().find(|keys| keys.program == "grok");
    assert_eq!(grok.unwrap().variables, ["XAI_API_KEY"]);
    assert_eq!(mac.kept("grok"), None);

    let mut service = mac.person(false);
    let (_steps, mut cards) = begins(&mut service, "grok", SignInFor::Sandboxes, true).await;
    assert_eq!(card(&mut cards).await, State::Done(true));
    let Some(SignIn::Variables(keys)) = mac.kept("grok").unwrap().sign_in else {
        panic!("no key is kept");
    };
    assert_eq!(keys.values["XAI_API_KEY"], "xai-planted");
    drop((service, sandboxes));
    mac.stop().await;
}

/// As a person looks, newer versions are found once a day; an update is the
/// program's own.
#[tokio::test(flavor = "multi_thread")]
async fn a_newer_version_is_said_and_a_program_updates_itself() {
    let (npm, asked) = registry().await;
    let atlas = Device::with(|launch| launch.sites.npm = npm).await;
    let mut service = atlas.person(true);
    for _ in 0..2 {
        service
            .check_programs(CheckProgramsRequest {})
            .await
            .unwrap();
    }
    let newer = |entry: &HostEntry, program: &str| {
        let it = entry.providers.iter().find(|it| it.provider == program);
        it.is_some_and(|it| it.newest_version == NEXT_VERSION)
    };
    atlas.entry(|entry| newer(entry, "codex")).await;
    let mut updates = async || {
        let program = "codex".to_owned();
        let update = UpdateProgramRequest { program };
        let mut said = service.update_program(update).await.unwrap().into_inner();
        let mut all = Vec::new();
        while let Some(step) = said.message().await.unwrap() {
            all.push(step.state.unwrap());
            assert!(all.len() < 5, "{all:?}");
        }
        all
    };
    // One that ends well and leaves the program as it was did not update it.
    atlas.vendor.holds_updates_back(true);
    let no_newer = NO_NEWER.to_owned();
    assert_eq!(
        updates().await,
        [Update::Said(no_newer.clone()), Update::Failed(no_newer)]
    );
    atlas.entry(|entry| newer(entry, "codex")).await;
    atlas.vendor.holds_updates_back(false);
    assert_eq!(
        updates().await,
        [
            Update::Said(format!("Fetching {NEXT_VERSION}")),
            Update::Done(true)
        ]
    );
    let entry = atlas.entry(|entry| !newer(entry, "codex")).await;
    let codex = entry.providers.iter().find(|it| it.provider == "codex");
    let version = &codex.unwrap().descriptor.as_ref().unwrap().version;
    assert!(version.ends_with(NEXT_VERSION), "{version}");
    service
        .check_programs(CheckProgramsRequest {})
        .await
        .unwrap();
    let asked = asked.lock().unwrap().clone();
    let codex = asked.iter().filter(|path| path.contains("codex"));
    assert_eq!(codex.count(), 1, "{asked:?}");
    drop(service);
    atlas.stop().await;
}

/// npm's registry, where everything is at the pretend programs' next version;
/// where it is, and what it was asked.
async fn registry() -> (String, Arc<std::sync::Mutex<Vec<String>>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = format!("http://{}", listener.local_addr().unwrap());
    let asked = Arc::<std::sync::Mutex<Vec<String>>>::default();
    let heard = asked.clone();
    tokio::spawn(async move {
        for _ in 0..20 {
            let Ok((mut stream, _)) = listener.accept().await else {
                return;
            };
            let mut head = Vec::new();
            while !head.windows(4).any(|end| end == b"\r\n\r\n") && head.len() < 1 << 16 {
                if stream.read_buf(&mut head).await.unwrap_or(0) == 0 {
                    break;
                }
            }
            let head = String::from_utf8_lossy(&head).into_owned();
            let line = head.lines().next().unwrap_or_default();
            heard.lock().unwrap().push(line.to_owned());
            let body = format!(r#"{{"version":"{NEXT_VERSION}"}}"#);
            let length = body.len();
            let head = format!("HTTP/1.1 200 OK\r\ncontent-length: {length}");
            let answer = format!("{head}\r\nconnection: close\r\n\r\n{body}");
            let _ = stream.write_all(answer.as_bytes()).await;
        }
    });
    (at, asked)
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
    until("Codex to be asked", || async {
        (mac.vendor.renewals() > 0).then_some(()).ok_or("not yet")
    })
    .await
    .unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(mac.kept("codex").unwrap().sign_in, Some(shared_pass(&old)));
    mac.stop().await;
}
