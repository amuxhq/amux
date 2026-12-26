//! What a person gives sandboxes besides sign-ins: the account they run on,
//! by a pasted key, and a repository's `.env` files.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use node::Launch;
use node::shared::env_files::env_paths;
use node::shared::providers::{Accounts, connected};
use sandbox_core::provider::{
    Account, CopyName, CopyRef, Facts, From, Listing, Machine, MachineName, MachineRef, Power,
    ProviderError, RunOutput, SavedCopy, Size,
};
use sandbox_providers::SandboxProvider;
use support::synthetic::quiet_launch;
use support::*;
use tokio::sync::mpsc;
use wire::connect_sandbox_provider_request::Step;
use wire::connect_sandbox_provider_response::Event;
use wire::{
    ConnectSandboxProviderRequest, DisconnectSandboxProviderRequest, FindEnvFilesRequest,
    SandboxProviderKind as Kind, SetEnvFileRequest, ShareEnvFilesRequest,
};

use crate::peer_server::Pair;
use crate::support;

/// An account opened with a key, which here says whether it is a good one.
struct Pretend(String);

#[async_trait::async_trait]
impl SandboxProvider for Pretend {
    async fn check(&self) -> Result<Account, ProviderError> {
        match self.0.strip_prefix("good-") {
            Some(_) => Ok(Account {
                label: "acme".into(),
            }),
            None => Err(ProviderError::SignIn {
                said: "api key expired".into(),
            }),
        }
    }
    fn facts(&self) -> Facts {
        unreachable!()
    }
    async fn list(&self) -> Result<Listing, ProviderError> {
        unreachable!()
    }
    async fn create(&self, _: &MachineName, _: &From, _: Size) -> Result<Machine, ProviderError> {
        unreachable!()
    }
    async fn start(&self, _: &MachineRef, _: Size) -> Result<(), ProviderError> {
        unreachable!()
    }
    async fn stop(&self, _: &MachineRef) -> Result<(), ProviderError> {
        unreachable!()
    }
    async fn delete(&self, _: &MachineRef) -> Result<(), ProviderError> {
        unreachable!()
    }
    async fn set_deadline(&self, _: &MachineRef, _: Duration) -> Result<(), ProviderError> {
        unreachable!()
    }
    async fn run(&self, _: &MachineRef, _: &str, _: &[u8]) -> Result<RunOutput, ProviderError> {
        unreachable!()
    }
    async fn save_copy(&self, _: &MachineRef, _: &CopyName) -> Result<SavedCopy, ProviderError> {
        unreachable!()
    }
    async fn delete_copy(&self, _: &CopyRef) -> Result<(), ProviderError> {
        unreachable!()
    }
}

/// A key the provider refuses is said to be, in its words, and another is
/// taken. An account connected again keeps its id and the mark its machines
/// are named by, with the new key.
#[tokio::test(flavor = "multi_thread")]
async fn a_pasted_key_connects_an_account_once() {
    let install = Install::new();
    let launch = Launch {
        accounts: Accounts::new(|_, key| Some(Arc::new(Pretend(key.to_owned())))),
        ..quiet_launch()
    };
    let daemon = node::start(install.serving("boot-1", launch), None)
        .await
        .unwrap();
    let runtime = runtime(&daemon, &install);
    let mut service = wire::sandbox_service_client(addressed(&runtime, "amux.local").await);
    let held = || {
        runtime
            .shared()
            .read(|list| connected(list).collect::<Vec<_>>())
    };

    let mut ids = Vec::new();
    for key in ["good-1", "good-2"] {
        let (steps, mut asked) = mpsc::channel(4);
        let step = |step| ConnectSandboxProviderRequest { step: Some(step) };
        steps.try_send(step(Step::Kind(Kind::E2b as i32))).unwrap();
        let asked = futures_util::stream::poll_fn(move |cx| asked.poll_recv(cx));
        let mut events = service
            .connect_sandbox_provider(asked)
            .await
            .unwrap()
            .into_inner();
        let mut next = async || events.message().await.unwrap().unwrap().event.unwrap();
        let page = "https://console.e2b.dev/?tab=keys".to_owned();
        assert_eq!(next().await, Event::KeyPage(page));
        steps.send(step(Step::Key("old".into()))).await.unwrap();
        assert_eq!(next().await, Event::Refused("api key expired".into()));
        steps
            .send(step(Step::Key(format!(" {key}\n"))))
            .await
            .unwrap();
        match next().await {
            Event::ProviderId(id) => ids.push(id),
            other => panic!("{other:?}"),
        }
        let held = held();
        let [(_, account)] = &held[..] else {
            panic!("{} accounts", held.len())
        };
        assert_eq!((account.kind(), account.key.as_str()), (Kind::E2b, key));
        assert_eq!((account.label.as_str(), account.mark.len()), ("acme", 6));
        ids.push(account.mark.clone().into_bytes());
    }
    assert_eq!(ids[..2], ids[2..]);

    let forget = |id: &[u8]| DisconnectSandboxProviderRequest {
        provider_id: id.to_vec(),
    };
    service
        .disconnect_sandbox_provider(forget(&ids[0]))
        .await
        .unwrap();
    assert!(held().is_empty());
    let gone = service.disconnect_sandbox_provider(forget(&ids[0])).await;
    assert_eq!(gone.unwrap_err().code(), tonic::Code::NotFound);
    drop((service, runtime));
    daemon.shutdown().await.unwrap();
}

/// A server is connected by the paired host it is, which answers for itself
/// over the link: one that holds no machines says so, and one that isn't
/// paired is said to be out of reach.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_answers_for_itself_when_it_is_connected() {
    let pair = Pair::new().await;
    let laptop = &pair.laptop_runtime;
    let mut service = wire::sandbox_service_client(addressed(laptop, "amux.local").await);
    let stranger = node::HostId::from_u128(7);
    for (host, says) in [
        (pair.desk_runtime.host(), "aren't turned on"),
        (stranger, "cannot be reached"),
    ] {
        let step = Step::ServerHostId(host.as_bytes().to_vec());
        let asked = ConnectSandboxProviderRequest { step: Some(step) };
        let events = service
            .connect_sandbox_provider(futures_util::stream::iter([asked]))
            .await;
        let event = events.unwrap().into_inner().message().await.unwrap();
        match event.unwrap().event.unwrap() {
            Event::Refused(said) => assert!(said.contains(says), "{said}"),
            other => panic!("{other:?}"),
        }
    }
    let held = laptop.shared().read(|list| connected(list).count());
    assert_eq!(held, 0);
}

/// A machine used the whole way a device uses one: over the link to the
/// server, through its daemon, to the root service there.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "run alone on a server with sandboxes turned on: docs/SANDBOX_SERVERS.md"]
async fn a_servers_machines_are_used_over_the_link_to_it() {
    let pair = Pair::new().await;
    let laptop = &pair.laptop_runtime;
    let mut service = wire::sandbox_service_client(addressed(laptop, "amux.local").await);
    let step = Step::ServerHostId(pair.desk_runtime.host().as_bytes().to_vec());
    let asked = ConnectSandboxProviderRequest { step: Some(step) };
    let events = service
        .connect_sandbox_provider(futures_util::stream::iter([asked]))
        .await;
    let event = events.unwrap().into_inner().message().await.unwrap();
    assert!(
        matches!(event, Some(ref said) if matches!(said.event, Some(Event::ProviderId(_)))),
        "{event:?}"
    );
    let accounts = laptop
        .shared()
        .read(|list| connected(list).collect::<Vec<_>>());
    let (_, account) = &accounts[0];
    let server = laptop.open_account(account).expect("a server");

    let name = MachineName::new(&account.mark, &[7; 16], 1);
    let size = Size {
        cpus: 2,
        memory_gb: 2,
    };
    let made = server.create(&name, &From::Base, size).await.unwrap();
    let used = use_it(&*server, &made.id, &name, size).await;
    let gone = server.delete(&made.id).await;
    used.unwrap();
    gone.unwrap();
    assert_eq!(server.list().await.unwrap().machine(&name), None);
}

async fn use_it(
    server: &dyn SandboxProvider,
    id: &MachineRef,
    name: &MachineName,
    size: Size,
) -> Result<(), ProviderError> {
    let became = async |wanted| {
        for _ in 0..600 {
            let all = server.list().await?;
            if all.machine(name).is_some_and(|found| found.power == wanted) {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("it never became {wanted:?}");
    };
    became(Power::Running).await?;
    server.run(id, "cat > /run/note", b"kept").await?;
    server.stop(id).await?;
    became(Power::Asleep).await?;
    server.start(id, size).await?;
    became(Power::Running).await?;
    // In memory only, so still there means it woke with its programs.
    let note = server.run(id, "cat /run/note; exit 3", b"").await?;
    assert_eq!((note.stdout.as_slice(), note.exit_code), (&b"kept"[..], 3));
    let copy = CopyName(format!("{name}-copy"));
    let copy = server.save_copy(id, &copy).await?;
    assert!(server.list().await?.copies.contains(&copy));
    server.delete_copy(&copy.id).await
}

fn git(at: &Path, args: &[&str]) {
    let ran = std::process::Command::new("git")
        .arg("-C")
        .arg(at)
        .args(args)
        .output()
        .unwrap();
    assert!(ran.status.success(), "{args:?}");
}

/// The files a checkout has and Git does not are offered by name, one for
/// production not picked and none from an ignored folder of packages; those
/// the person picks are kept for the repository's sandboxes.
#[tokio::test(flavor = "multi_thread")]
async fn a_checkouts_env_files_are_offered_and_the_picked_ones_kept() {
    let install = Install::new();
    let shop = install.path("shop");
    let write = |path: &str, text: &str| {
        let at = shop.join(path);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, text).unwrap();
    };
    write(".gitignore", ".env*\n!.env.example\nnode_modules/\n");
    for path in [".env", ".env.production", ".env.example", "web/.env.local"] {
        write(path, "A=1");
    }
    write("node_modules/dep/.env", "B=1");
    git(&shop, &["init", "-q"]);
    git(
        &shop,
        &["remote", "add", "origin", "git@github.com:acme/shop.git"],
    );
    let launch = Launch {
        repositories: vec![shop.clone()],
        ..quiet_launch()
    };
    let daemon = node::start(install.serving("boot-1", launch), None)
        .await
        .unwrap();
    let runtime = runtime(&daemon, &install);
    let mut service = wire::sandbox_service_client(addressed(&runtime, "amux.local").await);
    let repository = "github.com/acme/shop".to_owned();
    let mut find = async || {
        let repository = repository.clone();
        let found = service.find_env_files(FindEnvFilesRequest { repository });
        let files = found.await.unwrap().into_inner().files;
        files
            .into_iter()
            .map(|file| (file.path, file.picked))
            .collect::<Vec<_>>()
    };
    // The host looks its folders over in the background as it starts.
    let found = tokio::time::timeout(PATIENCE, async {
        loop {
            let found = find().await;
            if !found.is_empty() {
                return found;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the checkout found");
    let expected = [
        (".env", true),
        (".env.production", false),
        ("web/.env.local", true),
    ];
    assert_eq!(
        found,
        expected.map(|(path, picked)| (path.to_owned(), picked))
    );

    let kept = || runtime.shared().read(|list| env_paths(list, &repository));
    let share = |paths: &[&str]| ShareEnvFilesRequest {
        repository: repository.clone(),
        paths: paths.iter().map(|path| (*path).to_owned()).collect(),
    };
    let outside = service.share_env_files(share(&[".env", "../.env"])).await;
    assert_eq!(outside.unwrap_err().code(), tonic::Code::InvalidArgument);
    assert!(kept().is_empty());
    service
        .share_env_files(share(&[".env", "web/.env.local"]))
        .await
        .unwrap();
    assert_eq!(kept(), [".env", "web/.env.local"]);
    let forget = SetEnvFileRequest {
        repository: repository.clone(),
        path: ".env".into(),
        contents: None,
    };
    service.set_env_file(forget).await.unwrap();
    assert_eq!(kept(), ["web/.env.local"]);
    drop((service, runtime));
    daemon.shutdown().await.unwrap();
}

/// What a sandbox is to be handed is kept on the drive before anything is
/// said to have started: where it cannot be, there is no chat to open that
/// nothing would ever answer.
#[tokio::test(flavor = "multi_thread")]
async fn a_task_that_cannot_be_written_down_is_not_started() {
    let install = Install::new();
    let daemon = node::start(install.serving("boot-1", quiet_launch()), None)
        .await
        .unwrap();
    let runtime = runtime(&daemon, &install);
    let account = wire::SharedSandboxProvider {
        kind: Kind::Boat as i32,
        ..Default::default()
    };
    let name = format!("sandbox-provider/{}", uuid::Uuid::new_v4());
    let account = prost::Message::encode_to_vec(&account);
    runtime.shared().set(&name, account).unwrap();
    std::fs::write(runtime.dir().join("sandbox-tasks"), "in the way").unwrap();
    let mut service = wire::sandbox_service_client(addressed(&runtime, "amux.local").await);
    let asked = wire::StartTaskRequest {
        sandbox_id: vec![7; 16],
        repository: "example.com/acme/shop".into(),
        agent: Some(wire::CreateAgentRequest {
            agent_id: vec![8; 16],
            provider: "claude".into(),
            ..Default::default()
        }),
        ..Default::default()
    };
    let refused = service.start_task(asked).await.unwrap_err();
    assert!(
        refused.message().starts_with("starting a sandbox: "),
        "{refused}"
    );
    let kept = runtime.shared().read(|list| list.under("sandbox/").count());
    let chat = runtime.read_store(|store| store.agent_by_id(&[8; 16]).unwrap());
    assert_eq!((kept, chat.await.unwrap()), (0, None));
}

/// One machine that comes up with an empty disk, so it takes nothing it is
/// told.
#[derive(Default)]
struct Empty(std::sync::Mutex<Counted>);

#[derive(Default)]
struct Counted {
    up: bool,
    starts: usize,
    stops: usize,
}

const EMPTY: &str = "amux-abc123-07070707070707070707070707070707-00000001";

#[async_trait::async_trait]
impl SandboxProvider for Empty {
    async fn check(&self) -> Result<Account, ProviderError> {
        unreachable!()
    }
    fn facts(&self) -> Facts {
        let size = Size {
            cpus: 4,
            memory_gb: 8,
        };
        Facts {
            deadline: None,
            sleeps_itself: Some("sleep".into()),
            stays_awake: None,
            links_with: None,
            idle: Duration::from_secs(120),
            memory: None,
            touch_every: None,
            default_size: size,
            sizes: vec![size],
            resizes: false,
        }
    }
    async fn list(&self) -> Result<Listing, ProviderError> {
        let machine = Machine {
            id: MachineRef("m1".into()),
            name: MachineName(EMPTY.into()),
            power: match self.0.lock().unwrap().up {
                true => Power::Running,
                false => Power::Asleep,
            },
            said: String::new(),
            made_at: None,
            asleep_since: None,
        };
        Ok(Listing {
            machines: vec![machine],
            ..Listing::default()
        })
    }
    async fn create(&self, _: &MachineName, _: &From, _: Size) -> Result<Machine, ProviderError> {
        panic!("a second machine is asked for")
    }
    async fn start(&self, _: &MachineRef, _: Size) -> Result<(), ProviderError> {
        let mut counted = self.0.lock().unwrap();
        counted.up = true;
        counted.starts += 1;
        Ok(())
    }
    async fn stop(&self, _: &MachineRef) -> Result<(), ProviderError> {
        let mut counted = self.0.lock().unwrap();
        counted.up = false;
        counted.stops += 1;
        Ok(())
    }
    async fn delete(&self, _: &MachineRef) -> Result<(), ProviderError> {
        panic!("it is deleted")
    }
    async fn set_deadline(&self, _: &MachineRef, _: Duration) -> Result<(), ProviderError> {
        unreachable!()
    }
    async fn run(&self, _: &MachineRef, _: &str, _: &[u8]) -> Result<RunOutput, ProviderError> {
        Ok(RunOutput {
            exit_code: 1,
            stdout: Vec::new(),
            stderr: b"this disk is not the sandbox's".to_vec(),
        })
    }
    async fn save_copy(&self, _: &MachineRef, _: &CopyName) -> Result<SavedCopy, ProviderError> {
        unreachable!()
    }
    async fn delete_copy(&self, _: &CopyRef) -> Result<(), ProviderError> {
        unreachable!()
    }
}

/// A sandbox's machine comes back with nothing on its disk. It is given a
/// quarter of an hour, stopped once, and costs nothing from then on, though
/// somebody still waits. Somebody new who wants it has it tried again.
#[tokio::test(flavor = "multi_thread")]
async fn a_machine_back_with_an_empty_disk_is_let_go_until_it_is_wanted_again() {
    let install = Install::new();
    let provider = Arc::new(Empty::default());
    let opened = provider.clone();
    let launch = Launch {
        accounts: Accounts::new(move |_, _| Some(opened.clone() as Arc<dyn SandboxProvider>)),
        ..quiet_launch()
    };
    let clock = agent_dir::ManualClock::new(1_800_000_000_000);
    let options = node::StartOptions {
        clock: Arc::new(clock.clone()),
        ..install.serving("boot-1", launch)
    };
    let daemon = node::start(options, None).await.unwrap();
    let runtime = runtime(&daemon, &install);
    let account = uuid::Uuid::new_v4();
    let kept = wire::SharedSandboxProvider {
        kind: Kind::Boat as i32,
        mark: "abc123".into(),
        ..Default::default()
    };
    let kept = prost::Message::encode_to_vec(&kept);
    let list = runtime.shared();
    list.set(&format!("sandbox-provider/{account}"), kept)
        .unwrap();
    let id = uuid::Uuid::from_bytes([7; 16]);
    let sandbox = wire::SharedSandbox {
        provider_id: account.as_bytes().to_vec(),
        cloud: Some(wire::CloudToken::default()),
        machine: Some(wire::SandboxMachine {
            name: EMPTY.into(),
            seen: true,
            ..Default::default()
        }),
        told: true,
        ..Default::default()
    };
    let sandbox = prost::Message::encode_to_vec(&sandbox);
    list.set(&format!("sandbox/{id}"), sandbox).unwrap();

    // Time goes on by `step` at a time, `times` times.
    let pass = async |step: Duration, times: usize| {
        for _ in 0..times {
            clock.advance(step.as_millis() as i64);
            tokio::time::sleep(Duration::from_millis(3)).await;
        }
    };
    let counts = || {
        let counted = provider.0.lock().unwrap();
        (counted.starts, counted.stops, counted.up)
    };
    let mut service = wire::sandbox_service_client(addressed(&runtime, "amux.local").await);
    let wanted = wire::WantAwakeRequest {
        sandbox_id: id.as_bytes().to_vec(),
    };
    let mut first = None;
    for _ in 0..200 {
        // It is taken on in a moment.
        if let Ok(waits) = service.want_awake(wanted.clone()).await {
            first = Some(waits.into_inner());
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let mut first = first.expect("the sandbox is looked after");
    pass(Duration::from_secs(2), 6 * 30).await;
    assert_eq!(counts(), (1, 0, true), "after six minutes");
    pass(Duration::from_secs(2), 12 * 30).await;
    assert_eq!(counts(), (1, 1, false), "after eighteen");
    pass(Duration::from_secs(5 * 60), 5 * 12).await;
    assert_eq!(counts(), (1, 1, false), "five hours later");
    let never = async {
        while let Some(said) = first.message().await.unwrap() {
            if said.trouble() == wire::SandboxTrouble::NeverAnswered {
                return said.said;
            }
        }
        panic!("the wait ended");
    };
    let said = tokio::time::timeout(Duration::from_secs(10), never).await;
    assert!(said.unwrap().contains("this disk is not the sandbox's"));

    let _again = service.want_awake(wanted).await.unwrap();
    pass(Duration::from_secs(2), 30).await;
    assert_eq!(counts(), (2, 1, true), "wanted again");
}
