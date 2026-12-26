//! Setting a repository up once, so that every later sandbox starts ready:
//! a setup's chat and its trials run real daemons on pretend machines.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use prost::Message as _;
use provider_fakes::script::{Script, Step, Tool, ToolClass};
use sandbox_fakes::folders::Folders;
use support::ground::Ground;
use support::*;
use uuid::Uuid;
use wire::{SetUpPart, SetUpStanding, SetUpStep, SharedSandbox, SharedSetUp};

use crate::spec_sandboxes::{OPENED, SHOP, World, quick, until_said};
use crate::support;

/// What the setup's agent is called, and the stories' scripts for it.
const SETS_UP: &str = "set-up-shop";
/// Each run leaves a line.
const WORKS: &str = "echo ready >> node_modules";
const SECRET: &str = "sk_live_51HabcDEF0123456789";

fn opens() -> Vec<Step> {
    vec![text(OPENED), Step::TurnEnd]
}

/// The setup's agent writes `script` as `.agents/setup`, and has it checked.
fn offers(script: &str) -> Vec<Step> {
    let written = format!(".git/written-{}", Uuid::new_v4().simple());
    let command =
        format!("mkdir -p .agents && printf '%s\\n' '{script}' > .agents/setup && touch {written}");
    vec![
        Step::Spawn { command },
        Step::WaitFor {
            path: PathBuf::from(written),
        },
        Step::Tool(Tool {
            name: Some("mcp__amux__check_setup".into()),
            class: ToolClass::Consequential,
            input: Some(serde_json::json!({ "checks": ["test -s node_modules"] })),
            outcome: Default::default(),
            wait_for: None,
        }),
        text("It is being checked."),
        Step::TurnEnd,
    ]
}

fn says_it_is_done() -> Vec<Step> {
    vec![text("The shop is set up."), Step::TurnEnd]
}

struct Story {
    world: World,
    /// The tasks' sandboxes and agents.
    tasks: Vec<(Uuid, Uuid)>,
}

impl Story {
    /// A shop with `files`, whose setup's agent plays `steps`.
    async fn new(files: &[(&str, &str)], steps: Vec<Step>) -> Self {
        let world = World::with(&["desk"], quick(), opens(), files).await;
        let script = Script {
            steps,
            ..Script::default()
        };
        world.net.script_named(SETS_UP, &script).unwrap();
        Self {
            world,
            tasks: Vec::new(),
        }
    }

    /// Starts another task, whose sandbox and agent the world's are now.
    async fn start(&mut self) {
        (self.world.sandbox, self.world.agent) = (Uuid::new_v4(), Uuid::new_v4());
        self.tasks.push((self.world.sandbox, self.world.agent));
        self.world.start("desk").await;
    }

    async fn until_task_opens(&mut self, task: usize) {
        (self.world.sandbox, self.world.agent) = self.tasks[task];
        self.world.until_says("desk", OPENED).await;
    }

    fn known(&self) -> SharedSetUp {
        let runtime = self.world.net.runtime("desk").unwrap();
        let known = runtime
            .shared()
            .read(|list| node::shared::sandboxes::set_up(list, SHOP));
        known.unwrap_or_default()
    }

    fn standing(&self) -> SetUpStanding {
        self.known().run.unwrap_or_default().standing()
    }

    async fn until_stands(&self, wanted: SetUpStanding) {
        let what = format!("the setup to be {wanted:?}");
        let stood = self.world.until(&what, || async {
            let known = self.known();
            let run = known.run.unwrap_or_default();
            (run.standing() == wanted)
                .then_some(())
                .ok_or(format!("{run:?}"))
        });
        stood.await.unwrap();
    }

    fn sandboxes(&self) -> Vec<(Uuid, SharedSandbox)> {
        let runtime = self.world.net.runtime("desk").unwrap();
        runtime
            .shared()
            .read(|list| node::shared::sandboxes::sandboxes(list).collect())
    }

    fn folders(&self) -> Arc<Folders> {
        match self.world.ground.clone() {
            Ground::Pretend(folders) => folders,
            Ground::Boat(_) => unreachable!("these stories are of the pretend provider"),
        }
    }

    /// What `script` prints in the shop on the disk of a task's machine,
    /// which may be asleep.
    async fn in_task(&self, task: usize, script: &str) -> String {
        let id = self.tasks[task].0.simple().to_string();
        let machines = self.world.machines().await;
        let machine = machines.iter().find(|machine| machine.name.0.contains(&id));
        let home = self.folders().folder(&machine.unwrap().id).join("home");
        let ran = std::process::Command::new("sh")
            .args(["-c", script])
            .current_dir(home.join("work/shop"))
            .env("HOME", &home)
            .output();
        String::from_utf8(ran.unwrap().stdout).unwrap()
    }

    /// The trials' machines go once what they are for is done.
    async fn until_no_trial(&self) {
        let gone = self.world.until("the trials to be gone", || async {
            let trial = |(_, one): &(Uuid, SharedSandbox)| one.part() == SetUpPart::Trial;
            let left = self.sandboxes().into_iter().filter(trial).count();
            let machines = self.world.machines().await.len();
            match left == 0 && machines == self.sandboxes().len() {
                true => Ok(()),
                false => Err(format!("{left} trials, {machines} machines")),
            }
        });
        gone.await.unwrap();
    }
}

/// Files under `folder` that have `text` in them.
fn having(folder: &Path, text: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut folders = vec![folder.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap().map(Result::unwrap) {
            let kind = entry.file_type().unwrap();
            if kind.is_dir() {
                folders.push(entry.path());
            } else if kind.is_file() {
                let bytes = std::fs::read(entry.path()).unwrap();
                if bytes
                    .windows(text.len())
                    .any(|part| part == text.as_bytes())
                {
                    found.push(entry.path());
                }
            }
        }
    }
    found
}

/// Nothing says how the shop is set up. Two tasks wait, and say so, while a
/// chat works that out; both start from the disk of the machine that showed
/// it works, where the script ran twice and nowhere else.
#[tokio::test(flavor = "multi_thread")]
async fn a_chat_works_the_setup_out_and_every_waiting_task_starts_from_it() {
    let steps = [offers(WORKS), says_it_is_done()].concat();
    let mut story = Story::new(&[], steps).await;
    let mut service = story.world.service("desk").await;
    let asked = wire::SubscribeSandboxesRequest {};
    let said = service.subscribe_sandboxes(asked).await.unwrap();
    let mut said = said.into_inner();
    story.start().await;
    story.start().await;
    let chat = until_said(&mut said, "both to wait for the chat", |now| {
        let shop = now.repositories.first()?;
        let chat = shop.set_up_sandbox_id.clone();
        let waits = |one: &&wire::SandboxStatus| one.waits_for_sandbox_id == chat;
        let waiting = now.sandboxes.iter().filter(waits).count();
        (!chat.is_empty() && waiting == 2).then_some(chat)
    })
    .await;
    let steps = RefCell::new(BTreeSet::new());
    until_said(&mut said, "the shop to be set up", |now| {
        let shop = now.repositories.first()?;
        steps.borrow_mut().insert(shop.set_up_step);
        (shop.set_up_standing() == SetUpStanding::Ready).then_some(())
    })
    .await;
    for step in [SetUpStep::WorkingOut, SetUpStep::Trying, SetUpStep::Keeping] {
        assert!(steps.borrow().contains(&(step as i32)), "never {step:?}");
    }
    for task in 0..2 {
        story.until_task_opens(task).await;
        assert_eq!(
            story.in_task(task, "cat node_modules").await,
            "ready\nready\n"
        );
        let status = story.in_task(task, "git status --porcelain").await;
        assert_eq!(status, "", "the script is nobody's change");
    }
    story.until_no_trial().await;
    let known = story.known();
    assert_eq!(known.copies.len(), 1);
    assert_eq!(known.script.unwrap().setup.trim(), WORKS);
    let chats = story.sandboxes();
    assert!(
        chats
            .iter()
            .any(|(id, one)| { one.part() == SetUpPart::Chat && id.as_bytes() == &*chat })
    );
    assert_eq!(chats.len(), 3);
    story.world.end().await;
}

/// The shop says itself how it is set up, so nobody is asked, and a task
/// that comes later starts from the same disk.
#[tokio::test(flavor = "multi_thread")]
async fn a_repositorys_own_script_is_tried_and_needs_no_chat() {
    let files = [
        (".agents/setup", "echo ready >> node_modules\n"),
        (".agents/resume", "echo up >> .git/up\n"),
    ];
    let mut story = Story::new(&files, Vec::new()).await;
    story.start().await;
    story.until_task_opens(0).await;
    story.until_no_trial().await;
    let copies = story.known().copies;
    story.start().await;
    story.until_task_opens(1).await;
    for task in 0..2 {
        assert_eq!(
            story.in_task(task, "cat node_modules").await,
            "ready\nready\n"
        );
        // Once in the trial, and once as the task's own machine started.
        assert_eq!(story.in_task(task, "cat .git/up").await, "up\nup\n");
    }
    assert_eq!(story.known().copies, copies);
    assert_eq!(story.sandboxes().len(), 2);
    story.world.end().await;
}

/// Three scripts fail on a fresh machine: the task starts all the same, and
/// its agent is told what did not work.
#[tokio::test(flavor = "multi_thread")]
async fn after_three_failures_work_starts_without_the_setup() {
    let fails = |why: &str| offers(&format!("echo {why}; exit 3"));
    let steps = [fails("first"), fails("second"), fails("third")].concat();
    let mut story = Story::new(&[], [steps, says_it_is_done()].concat()).await;
    story.start().await;
    story.until_stands(SetUpStanding::Failed).await;
    story.until_task_opens(0).await;
    let run = story.known().run.unwrap();
    assert_eq!((run.failures, run.tried), (3, 3));
    let told = story.in_task(0, "cat ~/.claude/CLAUDE.md").await;
    assert!(
        told.contains("given up") && told.contains("third"),
        "{told}"
    );
    assert_eq!(story.in_task(0, "ls node_modules 2>/dev/null").await, "");
    story.until_no_trial().await;
    assert_eq!(story.known().copies, []);
    story.world.end().await;
}

/// The person would rather not wait: that task starts bare, and the other
/// goes on waiting.
#[tokio::test(flavor = "multi_thread")]
async fn a_task_starts_without_the_setup_when_its_person_says_so() {
    let steps = vec![text("Let me look."), Step::Pause { ms: 600_000 }];
    let mut story = Story::new(&[], steps).await;
    story.start().await;
    story.start().await;
    let mut service = story.world.service("desk").await;
    let asked = wire::StartWithoutSetupRequest {
        sandbox_id: story.tasks[0].0.as_bytes().to_vec(),
    };
    service.start_without_setup(asked).await.unwrap();
    story.until_task_opens(0).await;
    let told = story.in_task(0, "cat ~/.claude/CLAUDE.md").await;
    assert!(told.contains("wanted to start at once"), "{told}");
    assert_eq!(story.standing(), SetUpStanding::Working);
    let other = story.tasks[1].0;
    let (_, waits) = story
        .sandboxes()
        .into_iter()
        .find(|(id, _)| *id == other)
        .unwrap();
    assert_eq!(waits.machine, None);
    story.world.end().await;
}

/// A script that works, and writes a secret of the person's where every
/// later sandbox would have it: that disk is not kept, the chat hears where
/// the secret was, and the next one has none of it.
#[tokio::test(flavor = "multi_thread")]
async fn no_disk_is_kept_with_a_secret_on_it() {
    let leaks = format!("{WORKS}; cp .env node_modules.log");
    let steps = [offers(&leaks), offers(WORKS), says_it_is_done()].concat();
    let mut story = Story::new(&[(".gitignore", "node_modules*\n")], steps).await;
    let desk = story.world.net.runtime("desk").unwrap();
    let env = wire::SharedEnvFile {
        contents: format!("PORT=3000\nSTRIPE_KEY={SECRET}\n").into_bytes(),
    };
    let sign_in = wire::SharedSignIn {
        secret: "gho_PretendPretend0123456789".into(),
        ..wire::SharedSignIn::default()
    };
    let (env, sign_in) = (env.encode_to_vec(), sign_in.encode_to_vec());
    desk.shared().set(&format!("env/{SHOP}/.env"), env).unwrap();
    desk.shared().set("sign-in/github", sign_in).unwrap();
    drop(desk);
    story.start().await;
    story.until_task_opens(0).await;
    let run = story.known().run.unwrap();
    assert_eq!((run.failures, run.tried), (1, 2), "{run:?}");
    let chat = Uuid::from_slice(&run.chat_sandbox_id).unwrap();
    let chat = story.sandboxes().into_iter().find(|(id, _)| *id == chat);
    let agent = chat.unwrap().1.chat.unwrap().agent_id;
    story.world.agent = Uuid::from_slice(&agent).unwrap();
    story
        .world
        .until_says("desk", "`STRIPE_KEY` of `.env` is in")
        .await;

    let copy = sandbox_core::provider::MachineRef(story.known().copies[0].id.clone());
    let disk = story.folders().folder(&copy);
    assert!(disk.join("home/work/shop/node_modules").exists());
    for secret in [SECRET, "gho_Pretend"] {
        assert_eq!(having(&disk, secret), Vec::<PathBuf>::new());
    }
    // The task's own has what the person gave it.
    assert!(story.in_task(0, "cat .env").await.contains(SECRET));
    story.world.end().await;
}

/// The device stops and starts again after every step it writes down, and
/// the setup goes on from there: one chat, no machine left behind.
#[tokio::test(flavor = "multi_thread")]
async fn a_setup_goes_on_wherever_its_device_was_stopped() {
    let steps = [offers("exit 4"), offers(WORKS), says_it_is_done()].concat();
    let mut story = Story::new(&[], steps).await;
    story.start().await;
    let mut seen = BTreeSet::new();
    let mut chats = BTreeSet::new();
    let until = tokio::time::Instant::now() + Duration::from_secs(150);
    while story.standing() != SetUpStanding::Ready {
        let run = story.known().run.unwrap_or_default();
        assert!(tokio::time::Instant::now() < until, "it stopped at {run:?}");
        chats.extend(Some(run.chat_sandbox_id.clone()).filter(|chat| !chat.is_empty()));
        if seen.insert(format!("{run:?}")) {
            story.world.net.stop_daemon("desk").await.unwrap();
            story.world.net.restart_daemon("desk").await.unwrap();
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(seen.len() >= 6, "it was stopped at each step: {seen:#?}");
    story.until_task_opens(0).await;
    assert_eq!(story.in_task(0, "cat node_modules").await, "ready\nready\n");
    assert_eq!(chats.len(), 1);
    story.until_no_trial().await;
    assert_eq!(story.sandboxes().len(), 2);
    story.world.end().await;
}
