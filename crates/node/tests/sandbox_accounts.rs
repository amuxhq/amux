//! What a person gives sandboxes besides sign-ins: the account they run on,
//! by a pasted key, and a repository's `.env` files.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use node::shared::files::files_of;
use node::shared::providers::{Accounts, connected};
use node::{Launch, Role};
use sandbox_core::device::{APPLY, TOO_OLD, UPDATE};
use sandbox_core::provider::{
    Account, CopyName, CopyRef, Facts, From, Listing, Machine, MachineName, MachineRef, Power,
    ProviderError, RunOutput, SavedCopy, Since, Size, Usage,
};
use sandbox_providers::SandboxProvider;
use support::synthetic::quiet_launch;
use support::*;
use tokio::sync::mpsc;
use wire::connect_sandbox_provider_request::Step;
use wire::connect_sandbox_provider_response::Event;
use wire::shared_file_name::Name;
use wire::{
    ConnectSandboxProviderRequest, DisconnectSandboxProviderRequest, FindFileRequest,
    FindFilesRequest, SandboxProviderKind as Kind, ShareFilesRequest,
};

use crate::messaging::prompt;
use crate::push::{DELAY, Recording, trust_a_phone};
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
        Ok(Listing::default())
    }
    async fn create(
        &self,
        _: &MachineName,
        _: &From,
        _: Size,
        _: &str,
    ) -> Result<Machine, ProviderError> {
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

/// What a new sandbox is to be handed has its key in it, so none is kept for a
/// sandbox that never came to be: not after a start that failed, nor where amux
/// ended in the middle of one.
#[tokio::test(flavor = "multi_thread")]
async fn a_start_that_fails_leaves_no_key() {
    let install = Install::new();
    let tasks = install.profile_dir().join("sandbox-tasks");
    std::fs::create_dir_all(&tasks).unwrap();
    std::fs::write(tasks.join(uuid::Uuid::from_bytes([6; 16]).to_string()), "").unwrap();
    let launch = Launch {
        accounts: Accounts::new(|_, key| Some(Arc::new(Pretend(key.to_owned())))),
        ..quiet_launch()
    };
    let daemon = node::start(install.serving("boot-1", launch), None)
        .await
        .unwrap();
    let runtime = runtime(&daemon, &install);
    assert!(!runtime.starts_a_sandbox(), "nobody knows that one");

    let account = wire::SharedSandboxProvider {
        kind: Kind::Boat as i32,
        key: "key".into(),
        ..Default::default()
    };
    let name = format!("sandbox-provider/{}", uuid::Uuid::new_v4());
    let account = prost::Message::encode_to_vec(&account);
    runtime.shared().set(&name, account).unwrap();
    // A host of that id has another key, so the sandbox can't have it.
    let id = uuid::Uuid::from_bytes([7; 16]);
    let edge = runtime.edge().unwrap();
    let taken = wire::SharedDevice {
        pubkey: edge.public_key().to_vec(),
        ..Default::default()
    };
    edge.assign(id, taken, Role::Peer).await.unwrap();
    let task = wire::StartTaskRequest {
        sandbox_id: id.as_bytes().to_vec(),
        agent: Some(wire::CreateAgentRequest {
            agent_id: vec![8; 16],
            provider: "claude".into(),
            ..Default::default()
        }),
        ..Default::default()
    };
    let mut service = wire::sandbox_service_client(addressed(&runtime, "amux.local").await);
    let failed = service.start_task(task).await.unwrap_err();
    assert!(failed.message().contains("starting a sandbox"), "{failed}");
    assert!(!runtime.starts_a_sandbox());
    drop((service, edge, runtime));
    daemon.shutdown().await.unwrap();
}

/// A key the provider refuses is said to be, in its words, and another is
/// taken. An account connected again, disconnected in between or not, keeps its
/// id and the mark its machines are named by, with the new key.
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

    let mut ids: Vec<Vec<u8>> = Vec::new();
    for key in ["good-1", "good-2", "good-3"] {
        if key == "good-3" {
            let forget = |id: &[u8]| DisconnectSandboxProviderRequest {
                sandbox_provider_id: id.to_vec(),
            };
            service
                .disconnect_sandbox_provider(forget(&ids[0]))
                .await
                .unwrap();
            assert!(held().is_empty());
            let gone = service.disconnect_sandbox_provider(forget(&ids[0])).await;
            assert_eq!(gone.unwrap_err().code(), tonic::Code::NotFound);
        }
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
            Event::SandboxProviderId(id) => ids.push(id),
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
    for again in ids.chunks(2) {
        assert_eq!(again, &ids[..2]);
    }

    let forget = |id: &[u8]| DisconnectSandboxProviderRequest {
        sandbox_provider_id: id.to_vec(),
    };
    service
        .disconnect_sandbox_provider(forget(&ids[0]))
        .await
        .unwrap();

    // A task that names it isn't started on whatever is left, which may cost
    // money where the one named does not.
    let left = wire::SharedSandboxProvider {
        kind: Kind::Boat as i32,
        key: "key".into(),
        ..Default::default()
    };
    let left = prost::Message::encode_to_vec(&left);
    let name = format!("sandbox-provider/{}", uuid::Uuid::new_v4());
    runtime.shared().set(&name, left).unwrap();
    let task = wire::StartTaskRequest {
        sandbox_id: vec![7; 16],
        sandbox_provider_id: ids[0].clone(),
        agent: Some(wire::CreateAgentRequest {
            agent_id: vec![8; 16],
            provider: "claude".into(),
            ..Default::default()
        }),
        ..Default::default()
    };
    let refused = service.start_task(task).await.unwrap_err();
    assert!(
        refused.message().contains("no longer connected"),
        "{refused}"
    );
    drop((service, runtime));
    daemon.shutdown().await.unwrap();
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

/// The files a new worktree of a checkout gets are offered by name, one for
/// production not picked and none from an ignored folder of packages: its
/// `.env` files, or what it lists. Those the person picks are kept for the
/// repository's sandboxes.
#[tokio::test(flavor = "multi_thread")]
async fn a_checkouts_files_are_offered_and_the_picked_ones_kept() {
    let install = Install::new();
    let shop = install.path("shop");
    let write = |path: &str, text: &str| {
        let at = shop.join(path);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, text).unwrap();
    };
    // `.env.staging` would be offered, but for Git not ignoring it.
    let ignored = ".env*\n!.env.example\n!.env.staging\nnode_modules/\n.dev.vars\n\
                   config/*.key\n!config/taken.key\nbig\n";
    write(".gitignore", ignored);
    for path in [
        ".dev.vars",
        "config/master.key",
        "config/other.key",
        "config/taken.key",
        "vendor/lib/.env",
        ".env.staging",
        "plain.txt",
        "app.json",
    ] {
        write(path, "A=1");
    }
    write("big", &"x".repeat(65 * 1024));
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
        let found = service.find_files(FindFilesRequest { repository });
        let files = found.await.unwrap().into_inner().files;
        files
            .into_iter()
            .map(|file| (file.path, file.unpicked_because.is_empty()))
            .collect::<Vec<_>>()
    };
    git(&shop, &["add", "app.json"]);
    let submodule = format!("160000,{},vendor/lib", "1".repeat(40));
    let adds = ["update-index", "--add", "--cacheinfo", &submodule];
    git(&shop, &adds);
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
        ("config/master.key", false),
        ("web/.env.local", true),
    ];
    assert_eq!(
        found,
        expected.map(|(path, picked)| (path.to_owned(), picked))
    );

    write(".worktreeinclude", ".dev.vars\n.env.production\n");
    let expected = [
        (".dev.vars", true),
        (".env.production", false),
        ("config/master.key", false),
    ];
    assert_eq!(
        find().await,
        expected.map(|(path, picked)| (path.to_owned(), picked))
    );

    // Any other is named by where it is on this computer.
    let mut named = async |path: String| {
        let find = FindFileRequest {
            repository: repository.clone(),
            path,
        };
        let found = service.find_file(find).await;
        found.map(|found| found.into_inner().file.unwrap().path)
    };
    let outside = install.path("outside");
    std::fs::write(&outside, "A=1").unwrap();
    let at = |path: &str| shop.join(path).to_str().unwrap().to_owned();
    let other = named(at("config/other.key")).await;
    assert_eq!(other.unwrap(), "config/other.key");
    let typed = named("config/other.key".into()).await;
    assert_eq!(typed.unwrap(), "config/other.key");
    // Nothing ignores this one, which a sandbox sees to itself.
    assert_eq!(named(at("plain.txt")).await.unwrap(), "plain.txt");
    for (path, why) in [
        (at("app.json"), "Git has app.json"),
        (
            at("config/taken.key"),
            "because .gitignore says `!config/taken.key`",
        ),
        (at("vendor/lib/.env"), "in the submodule vendor/lib"),
        (at("big"), "too large"),
        (at("missing"), "there is no file"),
        (at("config"), "there is no file"),
        (at(".git/config"), "inside the repository"),
        (outside.to_str().unwrap().to_owned(), "there is no file"),
    ] {
        let said = named(path.clone()).await.unwrap_err();
        assert!(said.message().contains(why), "{path}: {}", said.message());
    }

    let kept = || {
        let files = runtime.shared().read(|list| files_of(list, &repository));
        files.into_iter().map(|file| file.path).collect::<Vec<_>>()
    };
    let named = |repository: &str, path: &str| {
        let file = wire::RepositoryFile {
            repository: repository.to_owned(),
            path: path.to_owned(),
        };
        Some(wire::SharedFileName {
            name: Some(Name::File(file)),
        })
    };
    let share = |paths: &[&str]| ShareFilesRequest {
        repository: repository.clone(),
        paths: paths.iter().map(|path| (*path).to_owned()).collect(),
    };
    let outside = service.share_files(share(&[".env", "../.env"])).await;
    assert_eq!(outside.unwrap_err().code(), tonic::Code::InvalidArgument);
    assert!(kept().is_empty());
    let taken = service.share_files(share(&[".env", "config/taken.key"]));
    let taken = taken.await.unwrap_err();
    assert_eq!(taken.code(), tonic::Code::FailedPrecondition);
    assert!(kept().is_empty());
    service
        .share_files(share(&[".env", "web/.env.local"]))
        .await
        .unwrap();
    assert_eq!(kept(), [".env", "web/.env.local"]);
    let name = named(&repository, ".env");
    let forget = wire::ForgetSharedFileRequest { name };
    service.forget_shared_file(forget).await.unwrap();
    assert_eq!(kept(), ["web/.env.local"]);

    // Its name would read as a file of `github.com/acme`.
    let doubled = "github.com/acme//shop".to_owned();
    let refused = [
        service
            .find_files(FindFilesRequest {
                repository: doubled.clone(),
            })
            .await
            .map(drop),
        service
            .save_shared_file(wire::SaveSharedFileRequest {
                name: named(&doubled, ".env"),
                contents: b"A=1".to_vec(),
                executable: false,
            })
            .await
            .map(drop),
    ];
    for answer in refused {
        let said = answer.unwrap_err();
        assert_eq!(said.code(), tonic::Code::InvalidArgument);
        assert!(said.message().contains("//"), "{}", said.message());
    }
    drop((service, runtime));
    daemon.shutdown().await.unwrap();
}

/// What the person tells every agent is one text, and a skill a folder of
/// files that goes as a whole. Both are told of without what is in them.
#[tokio::test(flavor = "multi_thread")]
async fn a_person_keeps_instructions_and_skills_for_every_sandbox() {
    let install = Install::new();
    let daemon = node::start(install.serving("boot-1", quiet_launch()), None)
        .await
        .unwrap();
    let runtime = runtime(&daemon, &install);
    let mut service = wire::sandbox_service_client(addressed(&runtime, "amux.local").await);
    let skill = |path: &str| {
        Name::Skill(wire::SkillFile {
            skill: "ship".into(),
            path: path.into(),
        })
    };
    let named = |name: Name| Some(wire::SharedFileName { name: Some(name) });
    let told = "---\ndescription: Ship it\n---\n";
    let files = [
        (
            Name::Instructions(wire::Instructions {}),
            "Be brief.",
            false,
        ),
        (skill("SKILL.md"), told, false),
        (skill("scripts/check"), "#!/bin/sh", true),
    ];
    for (name, contents, executable) in files.clone() {
        let save = wire::SaveSharedFileRequest {
            name: named(name),
            contents: contents.into(),
            executable,
        };
        service.save_shared_file(save).await.unwrap();
    }
    for (name, contents, executable) in files {
        let read = wire::ReadSharedFileRequest { name: named(name) };
        let read = service.read_shared_file(read).await.unwrap().into_inner();
        let expected = (contents.as_bytes(), executable);
        assert_eq!((&*read.contents, read.executable), expected);
    }
    let personal = || runtime.shared().read(node::shared::files::personal);
    let now = personal();
    assert!(now.has_instructions && now.changed_at_ms > 0);
    let ship = wire::SharedSkill {
        name: "ship".into(),
        description: "Ship it".into(),
        files: 2,
        scripts: 1,
    };
    assert_eq!(now.skills, [ship]);

    let forget = wire::ForgetSharedFileRequest {
        name: named(skill("")),
    };
    service.forget_shared_file(forget).await.unwrap();
    let now = personal();
    assert!(now.skills.is_empty() && now.has_instructions);
    let gone = wire::ReadSharedFileRequest {
        name: named(skill("SKILL.md")),
    };
    let gone = service.read_shared_file(gone).await.unwrap_err();
    assert_eq!(gone.code(), tonic::Code::NotFound);

    let ship = install.path("home/.agents/skills/ship");
    std::fs::create_dir_all(&ship).unwrap();
    std::fs::write(ship.join("SKILL.md"), told).unwrap();
    std::fs::create_dir_all(install.path("home/.codex")).unwrap();
    std::fs::write(install.path("home/.codex/AGENTS.md"), "Be kind.").unwrap();
    let find = service.find_personal(wire::FindPersonalRequest {});
    let found = find.await.unwrap().into_inner();
    let text = &found.texts[0];
    assert!(!format!("{text:?}").contains("kind"));
    let import = wire::ImportPersonalRequest {
        text: text.path.clone(),
        skills: vec![found.skills[0].name.clone()],
    };
    service.import_personal(import).await.unwrap();
    assert_eq!(personal().skills[0].description, "Ship it");
    let read = wire::ReadSharedFileRequest {
        name: named(Name::Instructions(wire::Instructions {})),
    };
    let read = service.read_shared_file(read).await.unwrap().into_inner();
    assert_eq!(read.contents, b"Be kind.");

    let large = "x".repeat(60 * 1024);
    let save = |n: u32| wire::SaveSharedFileRequest {
        name: named(Name::File(wire::RepositoryFile {
            repository: "github.com/acme/shop".into(),
            path: format!("{n}/.env"),
        })),
        contents: large.clone().into(),
        executable: false,
    };
    for n in 0..17 {
        service.save_shared_file(save(n)).await.unwrap();
    }
    let over = service.save_shared_file(save(17)).await.unwrap_err();
    assert_eq!(over.code(), tonic::Code::InvalidArgument);
    service.save_shared_file(save(0)).await.unwrap();
    drop((service, runtime));
    daemon.shutdown().await.unwrap();
}

/// A task started from a folder no agent was in, and that nobody added: its
/// checkout has the files the task's sandboxes may want, so they are found.
#[tokio::test(flavor = "multi_thread")]
async fn the_folder_a_task_is_started_from_is_one_files_are_found_in() {
    let install = Install::new();
    let shop = install.path("shop");
    std::fs::create_dir_all(&shop).unwrap();
    std::fs::write(shop.join(".gitignore"), ".env\n").unwrap();
    std::fs::write(shop.join(".env"), "A=1").unwrap();
    git(&shop, &["init", "-q"]);
    let origin = "https://github.com/acme/shop.git";
    git(&shop, &["remote", "add", "origin", origin]);
    let daemon = node::start(install.serving("boot-1", quiet_launch()), None)
        .await
        .unwrap();
    let runtime = runtime(&daemon, &install);
    let mut service = wire::sandbox_service_client(addressed(&runtime, "amux.local").await);
    let repository = "github.com/acme/shop".to_owned();
    let agent = wire::CreateAgentRequest {
        agent_id: vec![7; 16],
        provider: wire::agents::CLAUDE.into(),
        folder: shop.display().to_string(),
        ..wire::CreateAgentRequest::default()
    };
    let task = wire::StartTaskRequest {
        sandbox_id: vec![8; 16],
        repository: repository.clone(),
        agent: Some(agent),
        ..wire::StartTaskRequest::default()
    };
    // Nothing is connected for it to run on, and it was asked for from there
    // all the same.
    service.start_task(task).await.unwrap_err();
    let found = tokio::time::timeout(PATIENCE, async {
        loop {
            let repository = repository.clone();
            let found = service.find_files(FindFilesRequest { repository }).await;
            let files = found.unwrap().into_inner().files;
            if let [file] = &files[..] {
                return file.path.clone();
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    });
    assert_eq!(found.await.unwrap(), ".env");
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
        key: "key".into(),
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
    /// Its amux is too old for what it is told, until it is brought up to date.
    is_old: bool,
    /// What was run on it.
    ran: Vec<String>,
    /// What it says it charged, each time it is asked, and how often it was.
    charges: Vec<Result<Usage, ProviderError>>,
    asked: usize,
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
            counts_refused: false,
            default_size: size,
            sizes: vec![size],
            resizes: false,
            base: None,
            updates: None,
        }
    }
    async fn usage(&self, _: Since) -> Result<Usage, ProviderError> {
        let mut counted = self.0.lock().unwrap();
        counted.asked += 1;
        counted.charges.remove(0)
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
            takes: None,
            repository: String::new(),
            ran_out: false,
        };
        Ok(Listing {
            machines: vec![machine],
            ..Listing::default()
        })
    }
    async fn create(
        &self,
        _: &MachineName,
        _: &From,
        _: Size,
        _: &str,
    ) -> Result<Machine, ProviderError> {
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
    async fn run(
        &self,
        _: &MachineRef,
        script: &str,
        _: &[u8],
    ) -> Result<RunOutput, ProviderError> {
        let mut counted = self.0.lock().unwrap();
        counted.ran.push(script.to_owned());
        let exit_code = match (counted.is_old, script) {
            (true, UPDATE) => 0,
            (true, _) => TOO_OLD,
            (false, _) => 1,
        };
        counted.is_old &= exit_code != 0;
        Ok(RunOutput {
            exit_code,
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

/// A device that has one sandbox, whose machine is [`Empty`], on a driven
/// clock.
struct WithEmpty {
    install: Install,
    provider: Arc<Empty>,
    clock: agent_dir::ManualClock,
    daemon: node::Daemon,
    runtime: Arc<node::ProfileRuntime>,
    account: uuid::Uuid,
    id: uuid::Uuid,
}

impl WithEmpty {
    async fn start(install: Install, push: Arc<dyn node::PushSender>) -> Self {
        let provider = Arc::new(Empty::default());
        let opened = provider.clone();
        let mut launch = Launch {
            accounts: Accounts::new(move |_, _| Some(opened.clone() as Arc<dyn SandboxProvider>)),
            ..quiet_launch()
        };
        launch.core.notify_delay_ms = DELAY;
        let clock = agent_dir::ManualClock::new(1_800_000_000_000);
        let options = node::StartOptions {
            clock: Arc::new(clock.clone()),
            push,
            ..install.serving("boot-1", launch)
        };
        let daemon = node::start(options, None).await.unwrap();
        let runtime = runtime(&daemon, &install);
        let account = uuid::Uuid::new_v4();
        let kept = wire::SharedSandboxProvider {
            kind: Kind::Boat as i32,
            key: "key".into(),
            mark: "abc123".into(),
            ..Default::default()
        };
        let kept = prost::Message::encode_to_vec(&kept);
        let name = format!("sandbox-provider/{account}");
        runtime.shared().set(&name, kept).unwrap();
        let with = Self {
            install,
            provider,
            clock,
            daemon,
            runtime,
            account,
            id: uuid::Uuid::from_bytes([7; 16]),
        };
        with.is_shared(None);
        with
    }

    /// Writes the sandbox to the list the person's devices share.
    fn is_shared(&self, chat: Option<wire::SharedChat>) {
        use prost::Message as _;
        let machine = wire::SharedSandboxMachine {
            cloud: Some(wire::CloudToken::default()),
            machine: Some(wire::SandboxMachine {
                name: EMPTY.into(),
                seen: true,
                ..Default::default()
            }),
            told: true,
        };
        let said = wire::SharedSandboxSaid {
            chat,
            ..Default::default()
        };
        let started = wire::SharedSandbox {
            sandbox_provider_id: self.account.as_bytes().to_vec(),
            purpose: wire::SandboxPurpose::Chat as i32,
            ..Default::default()
        };
        for (of, value) in [
            ("sandbox-machine", machine.encode_to_vec()),
            ("sandbox-said", said.encode_to_vec()),
            ("sandbox", started.encode_to_vec()),
        ] {
            let name = format!("{of}/{}", self.id);
            self.runtime.shared().set(&name, value).unwrap();
        }
    }

    /// Time goes on by `step` at a time, `times` times.
    async fn pass(&self, step: Duration, times: usize) {
        for _ in 0..times {
            self.clock.advance(step.as_millis() as i64);
            tokio::time::sleep(Duration::from_millis(3)).await;
        }
    }
}

/// What a company charged is asked for as a person looks, however many of their
/// clients look at once. That it won't say is no trouble of the sandboxes there.
#[tokio::test(flavor = "multi_thread")]
async fn what_a_company_charged_is_read_for_whoever_looks_and_a_refusal_is_no_trouble() {
    let with = WithEmpty::start(Install::new(), Arc::new(node::NoopSender)).await;
    let refused = ProviderError::SignIn {
        said: "this key may not see bills".into(),
    };
    let charged = Usage {
        spent: [Some(600_000), Some(4_100_000), None],
        is_reckoned: true,
        ..Usage::default()
    };
    with.provider.0.lock().unwrap().charges = vec![Err(refused), Ok(charged)];
    let mut service = wire::sandbox_service_client(addressed(&with.runtime, "amux.local").await);
    let subscribe = wire::SubscribeSandboxesRequest {};
    let said = service.subscribe_sandboxes(subscribe).await.unwrap();
    let mut said = said.into_inner();
    let first = said.message().await.unwrap().unwrap().providers.remove(0);
    assert_eq!(first.usage, Some(wire::SandboxProviderUsage::default()));
    for clients in [2, 1] {
        for _ in 0..clients {
            let read = wire::ReadProviderUsageRequest::default();
            service.read_provider_usage(read).await.unwrap();
        }
        with.clock.advance(60_000);
    }
    let read = loop {
        let at = said.message().await.unwrap().unwrap().providers.remove(0);
        assert_eq!(at.trouble(), wire::SandboxTrouble::Unspecified);
        match at.usage {
            Some(usage) if usage.read_at_ms > 0 => break usage,
            _ => {}
        }
    };
    let spent = (read.spent_today_micros, read.spent_week_micros);
    assert_eq!(spent, (Some(600_000), Some(4_100_000)));
    assert_eq!((read.spent_month_micros, read.is_reckoned), (None, true));
    assert_eq!(with.provider.0.lock().unwrap().asked, 2);
    drop((said, service));
}

/// A sandbox's machine comes back with nothing on its disk. It is given a
/// quarter of an hour, stopped once, and costs nothing from then on, though
/// somebody still waits. A call that waited is told so. Somebody new who wants
/// it, or another call, has it tried again.
#[tokio::test(flavor = "multi_thread")]
async fn a_machine_back_with_an_empty_disk_is_let_go_until_it_is_wanted_again() {
    let with = WithEmpty::start(Install::new(), Arc::new(node::NoopSender)).await;
    let (runtime, provider, id) = (&with.runtime, &with.provider, with.id);
    let pass = |step, times| with.pass(step, times);
    let counts = || {
        let counted = provider.0.lock().unwrap();
        (counted.starts, counted.stops, counted.up)
    };
    // What its device does as time goes by it does a moment later.
    let comes_to = |when: &'static str, wanted: (usize, usize, bool)| {
        until(when, move || async move {
            let now = counts();
            (now == wanted).then_some(()).ok_or(format!("{now:?}"))
        })
    };
    let sandbox_calls = addressed(runtime, &id.to_string()).await;
    let mut first = is_looked_after(runtime, id).await;
    // Any call that uses it: it never gets there.
    let calls = || {
        let mut agents = wire::agent_service_client(sandbox_calls.clone());
        let asked = wire::PreviewDeleteRequest::default();
        tokio::spawn(async move { agents.preview_delete(asked).await })
    };
    let called = calls();
    pass(Duration::from_secs(2), 6 * 30).await;
    comes_to("after six minutes", (1, 0, true)).await.unwrap();
    pass(Duration::from_secs(2), 12 * 30).await;
    comes_to("after eighteen", (1, 1, false)).await.unwrap();
    pass(Duration::from_secs(5 * 60), 5 * 12).await;
    assert_eq!(counts(), (1, 1, false), "five hours later");
    let never = async {
        while let Some(said) = first.message().await.unwrap() {
            if said.trouble() == wire::SandboxTrouble::NeverAnswered {
                return;
            }
        }
        panic!("the wait ended");
    };
    let within = Duration::from_secs(10);
    tokio::time::timeout(within, never).await.unwrap();

    let refusal = tokio::time::timeout(Duration::from_secs(10), called).await;
    let refusal = refusal.expect("the call ends").unwrap().unwrap_err();
    assert!(
        refusal.message().contains("this disk is not the sandbox's"),
        "{refusal}"
    );

    let again = is_looked_after(runtime, id).await;
    pass(Duration::from_secs(2), 30).await;
    comes_to("wanted again", (2, 1, true)).await.unwrap();
    pass(Duration::from_secs(2), 18 * 30).await;
    comes_to("given up again", (2, 2, false)).await.unwrap();
    let called = calls();
    pass(Duration::from_secs(2), 30).await;
    comes_to("called again", (3, 2, true)).await.unwrap();
    assert!(!called.is_finished(), "it waits for this try");
    drop(again);
}

/// The amux in a sandbox is older than what it is told: the newest is put there,
/// once, and it is told again.
#[tokio::test(flavor = "multi_thread")]
async fn an_amux_too_old_for_what_it_is_told_is_brought_up_to_date() {
    let with = WithEmpty::start(Install::new(), Arc::new(node::NoopSender)).await;
    with.provider.0.lock().unwrap().is_old = true;
    let wanted = is_looked_after(&with.runtime, with.id).await;
    with.pass(Duration::from_secs(2), 30).await;
    let ran = with.provider.0.lock().unwrap().ran.clone();
    assert_eq!(ran[..3], [APPLY, UPDATE, APPLY]);
    assert_eq!(ran.iter().filter(|ran| *ran == UPDATE).count(), 1);
    drop(wanted);
}

/// Waits until the sandbox just shared is taken on, which is in a moment, and
/// wants it for as long as what it answers is held.
async fn is_looked_after(
    runtime: &node::ProfileRuntime,
    id: uuid::Uuid,
) -> tonic::Streaming<wire::WantAwakeResponse> {
    let mut service = wire::sandbox_service_client(addressed(runtime, "amux.local").await);
    let wanted = wire::WantAwakeRequest {
        sandbox_id: id.as_bytes().to_vec(),
    };
    for _ in 0..200 {
        if let Ok(waits) = service.want_awake(wanted.clone()).await {
            return waits.into_inner();
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("nobody looks after the sandbox");
}

/// Its person is told on their phone, though the message they sent was refused
/// as soon as the device gave up: once, however often they write, and not where
/// they settled the chat meanwhile.
#[tokio::test(flavor = "multi_thread")]
async fn a_phone_is_told_once_of_a_sandbox_that_never_answered() {
    for settled in [false, true] {
        let install = Install::new();
        trust_a_phone(&install);
        let pushes = Arc::new(Recording::default());
        let with = WithEmpty::start(install, pushes.clone()).await;
        let chat = wire::SharedChat {
            agent_id: vec![8; 16],
            provider: "claude".into(),
            name: "open-the-shop".into(),
            filing: wire::Filing::Open as i32,
            ..Default::default()
        };
        with.is_shared(Some(chat.clone()));
        drop(is_looked_after(&with.runtime, with.id).await);
        let chats = addressed(&with.runtime, &with.id.to_string()).await;
        let writes = async |id: &[u8]| {
            let mut chats = wire::agent_service_client(chats.clone());
            let asked = wire::SendInputRequest {
                agent_id: chat.agent_id.clone(),
                input: Some(prompt(id, "Sweep the floor.")),
            };
            let sent = tokio::spawn(async move { chats.send_input(asked).await });
            // Until it is given up, and a little of the wait.
            for _ in 0..20 * 30 {
                if sent.is_finished() {
                    break;
                }
                with.pass(Duration::from_secs(2), 1).await;
            }
            assert!(sent.is_finished(), "it is never given up");
            let refused = sent.await.unwrap().unwrap_err();
            assert!(
                refused.message().contains("this disk is not the sandbox's"),
                "{refused}"
            );
        };
        writes(b"i1").await;
        with.pass(Duration::from_secs(2), 5).await;
        assert!(pushes.sent().is_empty(), "{:?}", pushes.sent());
        if settled {
            with.is_shared(Some(wire::SharedChat {
                filing: wire::Filing::Closed as i32,
                ..chat.clone()
            }));
        }
        with.pass(Duration::from_secs(2), 30).await;
        assert_eq!(pushes.sent().len(), usize::from(!settled));
        if !settled {
            writes(b"i2").await;
            with.pass(Duration::from_secs(2), 30).await;
            let sent = pushes.sent();
            assert_eq!(sent.len(), 1, "{sent:?}");
            let said = wire::Said::SandboxStopped {
                runs_on: "boat".into(),
                why: wire::SandboxStop::NeverAnswered,
            };
            let about = with.id.as_bytes().to_vec();
            assert_eq!(sent[0].what, node::Pushed::Sandbox { about, said });
            assert_eq!(sent[0].agent_id, chat.agent_id);
        }
        let WithEmpty {
            install,
            daemon,
            runtime,
            ..
        } = with;
        drop((runtime, daemon, install));
    }
}
