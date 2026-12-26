//! Setting a repository up once, so that every later sandbox starts ready:
//! a setup's chat and its trials run real daemons on pretend machines.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use net_harness::until_within;
use prost::Message as _;
use provider_fakes::script::{Script, Step, Tool, ToolClass};
use sandbox_fakes::folders::Folders;
use support::ground::{Ground, Real};
use support::*;
use uuid::Uuid;
use wire::{SetUpPart, SetUpStanding, SetUpStep, SharedSandbox, SharedSetUp};

use crate::spec_sandboxes::{OPENED, SHOP, World, quick, until_said};
use crate::support;

/// What the setup's agent is called, and the stories' scripts for it.
pub(crate) const SETS_UP: &str = "set-up-shop";
/// Each run leaves a line.
const WORKS: &str = "echo ready >> node_modules";
const SECRET: &str = "sk_live_51HabcDEF0123456789";

fn opens() -> Vec<Step> {
    vec![text(OPENED), Step::TurnEnd]
}

/// The setup's agent writes `script` as `.agents/setup`, and has it checked.
pub(crate) fn offers(script: &str) -> Vec<Step> {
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

    /// The device's word on the machine of the task it started last.
    async fn until_task_is_said(&self, what: &str, is: impl Fn(&wire::SandboxStatus) -> bool) {
        let mut service = self.world.service("desk").await;
        let asked = wire::SubscribeSandboxesRequest {};
        let said = service.subscribe_sandboxes(asked).await.unwrap();
        until_said(&mut said.into_inner(), what, |now| {
            let mut all = now.sandboxes.iter();
            let one = all.find(|one| one.sandbox_id == self.world.sandbox.as_bytes())?;
            is(one).then_some(())
        })
        .await;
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

    /// The sandbox and agent that work the setup out, once there are any.
    async fn setups_agent(&self) -> Result<(Uuid, Uuid), &'static str> {
        let mut all = self.sandboxes().into_iter();
        let chat = all.find(|(_, one)| one.part() == SetUpPart::Chat);
        let (id, one) = chat.ok_or("no chat")?;
        let agent = one.chat.ok_or("no agent")?.agent_id;
        Ok((id, Uuid::from_slice(&agent).unwrap()))
    }

    fn folders(&self) -> Arc<Folders> {
        match self.world.ground.clone() {
            Ground::Pretend(folders) => folders,
            _ => unreachable!("these stories are of the pretend provider"),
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

/// A script that writes a setting it needs in the `.env` of its person works
/// where it ran, and in no later sandbox, which gets that file as it is kept.
/// So it does not pass, and the reason says what to do instead.
#[tokio::test(flavor = "multi_thread")]
async fn what_a_script_adds_to_an_env_file_does_not_count() {
    let files = [
        (".gitignore", "node_modules\n.env\n"),
        (".agents/setup", "echo DATABASE=here >> .env\n"),
    ];
    let mut story = Story::new(&files, opens()).await;
    share_env(&story.world, SHOP, "PORT=3000\n");
    knows(&story.world, "", "grep DATABASE .env");
    story.start().await;
    let agent = story
        .world
        .until("a chat to be asked", || story.setups_agent());
    let (_, agent) = agent.await.unwrap();
    let task = std::mem::replace(&mut story.world.agent, agent);
    let hint = "Setup writes in .env, which a later sandbox gets as its person has it";
    story.world.until_says("desk", hint).await;
    story.world.agent = task;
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

/// A package was added since the copy was made. The next task sets that up on
/// its own machine and starts, and one more copy is made behind it, for those
/// after.
#[tokio::test(flavor = "multi_thread")]
async fn a_changed_lockfile_is_set_up_again_and_a_new_copy_made() {
    let files = [
        (".agents/setup", "cat package-lock.json >> node_modules\n"),
        ("package-lock.json", "tea\n"),
    ];
    let mut story = Story::new(&files, Vec::new()).await;
    story.start().await;
    story.until_task_opens(0).await;
    story.until_no_trial().await;
    let mut known = story.known();
    let old = known.copies[0].clone();

    let changed = [("package-lock.json", "coffee\n")];
    story.world.net.repository("acme/shop", &changed).unwrap();
    // A copy is made afresh once a day at most.
    let days = 2 * 24 * 60 * 60_000;
    known.copies[0].made_at_ms -= days;
    known.run.as_mut().unwrap().began_at_ms -= days;
    let desk = story.world.net.runtime("desk").unwrap();
    let known = known.encode_to_vec();
    desk.shared().set(&format!("set-up/{SHOP}"), known).unwrap();
    drop(desk);
    story.start().await;
    story.until_task_opens(1).await;
    let had = story.in_task(1, "cat node_modules").await;
    assert_eq!(had, "tea\ntea\ncoffee\n");

    let fresh = story.world.until("a new copy", || async {
        let known = story.known();
        let is_new = known.copies.len() == 1 && known.copies[0].id != old.id;
        is_new.then_some(()).ok_or(format!("{known:?}"))
    });
    fresh.await.unwrap();
    story.until_no_trial().await;
    story.start().await;
    story.until_task_opens(2).await;
    let had = story.in_task(2, "cat node_modules").await;
    assert_eq!(had, "coffee\ncoffee\n");
    assert_eq!(story.sandboxes().len(), 3, "no chat was asked");
    story.world.end().await;
}

/// Somebody deleted the copy in the provider's console. The next task finds
/// that out as it starts, and waits for another.
#[tokio::test(flavor = "multi_thread")]
async fn a_copy_that_is_gone_is_made_again() {
    let files = [(".agents/setup", "echo ready >> node_modules\n")];
    let mut story = Story::new(&files, Vec::new()).await;
    story.start().await;
    story.until_task_opens(0).await;
    story.until_no_trial().await;
    let old = story.known().copies[0].id.clone();
    let copy = sandbox_core::provider::CopyRef(old.clone());
    let provider = story.world.ground.provider();
    provider.delete_copy(&copy).await.unwrap();
    story.start().await;
    story.until_task_opens(1).await;
    assert_eq!(story.in_task(1, "cat node_modules").await, "ready\nready\n");
    let copies = story.known().copies;
    assert!(copies.len() == 1 && copies[0].id != old, "{copies:?}");
    story.until_no_trial().await;
    story.world.end().await;
}

/// The provider takes no more machines on the person's plan. The task has
/// asked for none itself, and says all the same why nothing happens.
#[tokio::test(flavor = "multi_thread")]
async fn a_task_that_waits_says_what_keeps_its_setup_from_going_on() {
    let files = [(".agents/setup", "echo ready >> node_modules\n")];
    let mut story = Story::new(&files, Vec::new()).await;
    let refused = sandbox_core::provider::ProviderError::Plan {
        said: "Your trial is over".into(),
    };
    story.folders().rules().refuse(Some(refused));
    story.start().await;
    let is = |one: &wire::SandboxStatus| {
        one.trouble() == wire::SandboxTrouble::Plan && one.said == "Your trial is over"
    };
    story.until_task_is_said("the plan to be named", is).await;
    assert_eq!(story.world.shared("desk").unwrap().machine, None);
    story.folders().rules().refuse(None);
    // As when the person comes back from the provider's page.
    story.world.net.stop_daemon("desk").await.unwrap();
    story.world.net.restart_daemon("desk").await.unwrap();
    story.until_task_opens(0).await;
    story.world.end().await;
}

/// The phone that began the setup is in a pocket when its next step is due.
/// Nothing else can take it, so the sandbox sends the phone a notification,
/// one, and the setup goes on when that is opened.
#[tokio::test(flavor = "multi_thread")]
async fn a_setup_that_needs_its_device_calls_for_it() {
    let looks = vec![
        text("Let me look."),
        Step::WaitFor {
            path: PathBuf::from(".git/go"),
        },
    ];
    let steps = [looks, offers(WORKS), says_it_is_done()].concat();
    let mut story = Story::new(&[], steps).await;
    let desk = story.world.net.runtime("desk").unwrap();
    let phone = desk.host();
    desk.want_notifications(Some(vec![5; 32]));
    drop(desk);
    story.start().await;
    let chat = story
        .world
        .until("a chat to be asked", || story.setups_agent());
    let (chat, agent) = chat.await.unwrap();
    let task = std::mem::replace(&mut story.world.agent, agent);
    story.world.until_says("desk", "Let me look.").await;
    story.world.agent = task;
    // The trial of what is known waits for the phone too, until it is gone.
    let alone = story.world.until("the trial to be gone", || async {
        let left = story.world.machines().await.len();
        (left == 1).then_some(()).ok_or(left)
    });
    alone.await.unwrap();
    story.world.net.stop_daemon("desk").await.unwrap();
    assert_eq!(story.world.net.relay().unwrap().pushes(), []);

    let machines = story.world.machines().await;
    let is_chat =
        |one: &&sandbox_core::provider::Machine| one.name.0.contains(&chat.simple().to_string());
    let machine = machines.iter().find(is_chat).unwrap();
    let shop = story.folders().folder(&machine.id).join("home/work/shop");
    std::fs::write(shop.join(".git/go"), "").unwrap();
    let called = story.world.until("the phone to be called", || async {
        let pushes = story.world.net.relay().unwrap().pushes();
        (!pushes.is_empty()).then_some(pushes).ok_or("not yet")
    });
    assert_eq!(called.await.unwrap(), [(Some(chat), vec![phone])]);

    story.world.net.restart_daemon("desk").await.unwrap();
    story.until_task_opens(0).await;
    story.world.end().await;
}

const LEFT: &str = "left-by-the-shop-on-purpose";

/// Everywhere on the disk of a real machine that has what is on standard
/// input in it, but for amux's own folder of what a sandbox was given, and
/// what of a trial still runs.
const LOOKS: &str = r#"what=$(cat)
grep -rlIaF --exclude-dir=proc --exclude-dir=sys --exclude-dir=dev -e "$what" / 2>/dev/null | head
ps -eo args | grep -c '[s]leep 5432' || true"#;

/// Makes a machine from the shop's copy, past amux, and answers what is on it
/// of `secret`.
async fn looks_through_copy(world: &World, known: &SharedSetUp, secret: &str) -> String {
    use sandbox_core::provider::{CopyRef, From, MachineName, Power};
    let provider = world.ground.provider();
    let from = From::Copy(CopyRef(known.copies[0].id.clone()));
    let Ground::Real(real) = &world.ground else {
        unreachable!("a pretend machine's disk is a folder to look in");
    };
    let name = MachineName::new(&real.mark, &[9; 16], Uuid::new_v4().as_fields().0);
    let size = provider.facts().default_size;
    let made = world.until("a machine of the copy", || async {
        provider.create(&name, &from, size).await
    });
    let made = made.await.unwrap();
    let up = world.until("it to run", || async {
        let machines = provider.list().await.map_err(|error| error.to_string())?;
        let machine = machines.machines.into_iter().find(|it| it.id == made.id);
        let power = machine.map(|it| it.power);
        match power {
            Some(Power::Running) => return Ok(()),
            Some(Power::Asleep) => drop(provider.start(&made.id, size).await),
            _ => {}
        }
        Err(format!("{power:?}"))
    });
    up.await.unwrap();
    let looked = world.until("it to be looked through", || async {
        provider.run(&made.id, LOOKS, secret.as_bytes()).await
    });
    let looked = looked.await.unwrap();
    provider.delete(&made.id).await.unwrap();
    String::from_utf8(looked.stdout).unwrap()
}

/// What the packed shop's own script comes to, which the stories' scripts are
/// tried instead of.
const PACKED: &str = "eda0f9f2fe9fdb4a44ef9402f107e89e7ead18fe8d6c91927608837c9a4cafcc";

/// Has the desk know `setup` as what sets the shop up.
fn knows(world: &World, setup: &str, check: &str) {
    let known = SharedSetUp {
        script: Some(wire::SetUpScript {
            setup: setup.into(),
            checks: vec![check.into()],
            instead_of: PACKED.into(),
            ..wire::SetUpScript::default()
        }),
        ..SharedSetUp::default()
    };
    let desk = world.net.runtime("desk").unwrap();
    let name = format!("set-up/{SHOP}");
    desk.shared().set(&name, known.encode_to_vec()).unwrap();
}

fn share_env(world: &World, address: &str, contents: &str) {
    let env = wire::SharedEnvFile {
        contents: contents.as_bytes().to_vec(),
    };
    let desk = world.net.runtime("desk").unwrap();
    let name = format!("env/{address}/.env");
    desk.shared().set(&name, env.encode_to_vec()).unwrap();
}

/// By hand, on real machines: the shop's own script passes, the disk is
/// cleaned and kept, and a machine made from it has nothing on it of what its
/// person gave, and nothing running of what the trial left.
#[tokio::test(flavor = "multi_thread")]
async fn a_real_disk_is_kept_with_nothing_of_its_persons() {
    if Real::asked_for().is_none_or(|real| real.real_agents) {
        return;
    }
    let mut story = Story::new(&[], Vec::new()).await;
    share_env(
        &story.world,
        SHOP,
        &format!("PORT=3000\nSTRIPE_KEY={SECRET}\n"),
    );
    // What it leaves on the disk on purpose shows that the look finds things.
    let leaves = format!(
        "echo ready >> node_modules\necho {LEFT} > /var/tmp/of-the-shop\n\
         (sleep 54321 >/dev/null 2>&1 &)\nsleep 1\npgrep -f 'sleep 5432[1]' > /var/tmp/ran\n"
    );
    knows(
        &story.world,
        &leaves,
        "test -s node_modules && test -s /var/tmp/ran",
    );
    let from = std::time::Instant::now();
    story.start().await;
    story.until_stands(SetUpStanding::Ready).await;
    println!("set up in {:.0?}", from.elapsed());
    story.until_task_opens(0).await;
    println!("the task opened after {:.0?}", from.elapsed());
    let known = story.known();
    let left = looks_through_copy(&story.world, &known, LEFT).await;
    assert_eq!(left.trim(), "/var/tmp/of-the-shop\n0");
    let found = looks_through_copy(&story.world, &known, SECRET).await;
    assert_eq!(
        found.trim(),
        "0",
        "files with it, and programs left running"
    );
    story.world.end().await;
}

/// By hand, on real machines: a script that works and writes the person's
/// secret in three places a setup may, one in base64. The disk is not kept,
/// and each place is named.
#[tokio::test(flavor = "multi_thread")]
async fn a_real_disk_with_a_secret_on_it_is_not_kept() {
    if Real::asked_for().is_none_or(|real| real.real_agents) {
        return;
    }
    let mut story = Story::new(&[], Vec::new()).await;
    share_env(
        &story.world,
        SHOP,
        &format!("PORT=3000\nSTRIPE_KEY={SECRET}\n"),
    );
    let leaks = "cp .env /var/tmp/of-the-shop\n. ./.env\n\
                 printf 'shop:%s' \"$STRIPE_KEY\" | base64 -w0 > /etc/of-the-shop\n\
                 mkdir -p ~/.cache/shop && printf '{\"key\":\"%s\"}' \"$STRIPE_KEY\" \
                 > ~/.cache/shop/settings.json\n";
    knows(&story.world, leaks, "true");
    story.start().await;
    let told = story.world.until("the disk to be refused", || async {
        let said = story.known().run.unwrap_or_default().said;
        said.contains("STRIPE_KEY")
            .then(|| said.clone())
            .ok_or(said)
    });
    let told = told.await.unwrap();
    for place in ["/var/tmp/of-the-shop", "/etc/of-the-shop", "settings.json"] {
        assert!(told.contains(place), "{place} is not in: {told}");
    }
    assert_eq!(story.known().copies, []);
    story.world.end().await;
}

/// How long all the story's machines have been up, looked at every few
/// seconds: what a provider asks money for.
fn awake(world: &World) -> Arc<std::sync::Mutex<Duration>> {
    const LOOK: Duration = Duration::from_secs(5);
    let provider = world.ground.provider();
    let up = Arc::new(std::sync::Mutex::new(Duration::ZERO));
    let told = Arc::downgrade(&up);
    tokio::spawn(async move {
        while let Some(up) = told.upgrade() {
            if let Ok(listing) = provider.list().await {
                let is_up = |one: &&sandbox_core::provider::Machine| {
                    one.power != sandbox_core::provider::Power::Asleep
                };
                *up.lock().unwrap() += LOOK * listing.machines.iter().filter(is_up).count() as u32;
            }
            drop(up);
            tokio::time::sleep(LOOK).await;
        }
    });
    up
}

/// What Claude's own record on the machine of `sandbox` has it do, say last
/// and use.
async fn did(world: &World, sandbox: Uuid) -> String {
    const ADDS_UP: &str = r#"python3 - <<'PY'
import glob, json, os
used, ran = {}, []
for path in glob.glob(os.path.expanduser("~/.claude/projects/*/*.jsonl")):
    for line in open(path):
        said = json.loads(line).get("message") or {}
        parts = said.get("content") if isinstance(said, dict) else None
        for part in parts if isinstance(parts, list) else []:
            if part.get("type") == "tool_use":
                ran.append(json.dumps(part["input"])[:400])
            elif part.get("type") == "text":
                ran.append(said["role"] + ": " + part["text"][:1500])
        if isinstance(said, dict) and said.get("usage"):
            used[said["id"]] = said
total = {}
for said in used.values():
    of = total.setdefault(said["model"], dict.fromkeys(("turns", "in", "written", "read", "out"), 0))
    use = said["usage"]
    of["turns"] += 1
    of["in"] += use.get("input_tokens", 0)
    of["written"] += use.get("cache_creation_input_tokens", 0)
    of["read"] += use.get("cache_read_input_tokens", 0)
    of["out"] += use.get("output_tokens", 0)
print(json.dumps(total), *ran, sep="\n  ")
PY"#;
    let provider = world.ground.provider();
    let id = sandbox.simple().to_string();
    let machines = world.machines().await;
    let machine = machines.iter().find(|one| one.name.0.contains(&id));
    let machine = machine.unwrap().id.clone();
    let size = provider.facts().default_size;
    let ran = world.until("what was spent", || async {
        match provider.run(&machine, ADDS_UP, b"").await {
            Ok(ran) => Ok(ran),
            Err(error) => {
                let _ = provider.start(&machine, size).await;
                Err(error)
            }
        }
    });
    String::from_utf8(ran.await.unwrap().stdout).unwrap()
}

/// By hand alone, as it spends its owner's plan: a real Claude works out how
/// a repository it never saw is set up, and a task starts from what it made.
#[tokio::test(flavor = "multi_thread")]
async fn a_real_claude_sets_a_repository_up() {
    let Some(real) = Real::with_real_agents().filter(|real| !real.repository.is_empty()) else {
        return;
    };
    let story = Story::new(&[], Vec::new()).await;
    let desk = story.world.net.runtime("desk").unwrap();
    let token = real.key("claude");
    let sign_in = wire::SharedSignIn {
        secret: token.clone(),
        ..wire::SharedSignIn::default()
    };
    let sign_in = sign_in.encode_to_vec();
    desk.shared().set("sign-in/claude", sign_in).unwrap();
    // A public one is set up with what anybody has, which is nothing.
    let is_ours = real.repository_key.is_some();
    if is_ours {
        let env = format!("PORT=3000\nSTRIPE_KEY={SECRET}\n");
        share_env(&story.world, &real.repository, &env);
    }
    let up = awake(&story.world);
    let agent = wire::CreateAgentRequest {
        agent_id: story.world.agent.as_bytes().to_vec(),
        name: Some("says-ready".into()),
        provider: "claude".into(),
        settings: Some(wire::AgentSettings {
            model: Some("sonnet".into()),
            ..wire::AgentSettings::default()
        }),
        initial_prompt: Some(net_harness::submission(
            b"what-is-in-there",
            "Run this repository's own tests, or its build where it has none, the way its own \
             documentation says to. If the whole suite takes over five minutes, run a large part \
             of it. Install nothing, start no server or database, and fix nothing: whether that \
             works at once here is what I want to know. Answer with the command, how many passed \
             and failed, and anything that was missing.",
        )),
        ..wire::CreateAgentRequest::default()
    };
    let asked = wire::StartTaskRequest {
        sandbox_id: story.world.sandbox.as_bytes().to_vec(),
        repository: real.repository.clone(),
        agent: Some(agent),
        ..wire::StartTaskRequest::default()
    };
    let mut service = story.world.service("desk").await;
    service.start_task(asked).await.unwrap();
    let from = std::time::Instant::now();
    let know = || {
        let known = desk
            .shared()
            .read(|list| node::shared::sandboxes::set_up(list, &real.repository));
        known.unwrap_or_default()
    };
    let mut last = String::new();
    let most = Duration::from_secs(20 * 60);
    let known = loop {
        let known = know();
        let run = known.run.clone().unwrap_or_default();
        let now = format!(
            "trial {:?} tried {} failed {} lost {} {:?} {}",
            run.trial.as_ref().map(|trial| (trial.of, trial.passed)),
            run.tried,
            run.failures,
            run.losses,
            run.standing(),
            run.said,
        );
        if now != last {
            println!("{:>4.0} s {now}", from.elapsed().as_secs_f32());
            last = now;
        }
        if run.standing() != SetUpStanding::Working && known.run.is_some() {
            break known;
        }
        if from.elapsed() > most {
            break known;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    };
    println!("{:#?}", known.script);
    let chat = known.run.clone().unwrap().chat_sandbox_id;
    let chat = Uuid::from_slice(&chat).unwrap();
    println!("the setup's chat: {}", did(&story.world, chat).await);
    assert_eq!(known.run.clone().unwrap().standing(), SetUpStanding::Ready);
    let agent = story.world.agent;
    let is_done = until_within("the task to be done", most, || async {
        let row = desk.read_store(move |store| store.agent_by_id(agent.as_bytes()).unwrap());
        let phase = row.await.unwrap().map(|row| row.status.phase());
        (phase == Some(wire::Phase::Idle))
            .then_some(())
            .ok_or(format!("{phase:?}"))
    });
    is_done.await.unwrap();
    println!("the task was done after {:.0?}", from.elapsed());
    println!("the task: {}", did(&story.world, story.world.sandbox).await);
    println!(
        "its machines were up for {:.0?} in all",
        *up.lock().unwrap()
    );
    let secrets = [Some(&*token), is_ours.then_some(SECRET)];
    for secret in secrets.into_iter().flatten() {
        let found = looks_through_copy(&story.world, &known, secret).await;
        assert_eq!(
            found.trim(),
            "0",
            "files with it, and programs left running"
        );
    }
    drop(desk);
    story.world.end().await;
}
