//! Setting a repository up once, so that every later sandbox starts ready:
//! what an agent proposes and its person answers, and the disk that is made
//! of it. Every agent and clean machine runs a real daemon on a pretend
//! machine.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use net_harness::submission;
#[cfg(feature = "live")]
use node::HostId;
use node::shared::sandboxes::{Sandbox, set_up};
use prost::Message as _;
use provider_fakes::script::{Script, Step, Tool, ToolClass};
use sandbox_core::provider::{CopyRef, MachineRef, Power};
use sandbox_core::setup;
use sandbox_fakes::folders::Folders;
use sandbox_fakes::rules::{Fault, Verb};
use support::ground::Ground;
#[cfg(feature = "live")]
use support::ground::Real;
use support::*;
use uuid::Uuid;
use wire::shared_file_name::Name;
use wire::{
    SandboxPurpose, SandboxRepositoryStatus, SandboxStatus, SetUpAnswer, SetUpScript, SharedSetUp,
    SharedSetUpScript,
};

use crate::spec_sandboxes::{OPENED, PHONE, SHOP, World, quick, until_said};
use crate::spec_secrets::{App, Pretend};
use crate::spec_shared::files_under;
use crate::support;

/// Each run leaves a line.
const WORKS: &str = "echo ready >> node_modules";
const SECRET: &str = "sk_live_51HabcDEF0123456789";
/// What an agent read of the machine as it started, once it has kept it.
const TOLD: &str = "cat .git/told";

/// Runs `command` in the shop, and goes on once it has.
fn runs(command: &str) -> Vec<Step> {
    let done = format!(".git/done-{}", Uuid::new_v4().simple());
    vec![
        Step::Spawn {
            command: format!("{command}; touch {done}"),
        },
        Step::WaitFor {
            path: PathBuf::from(done),
        },
    ]
}

/// Opens the shop, and keeps what it was told of the machine.
fn opens() -> Vec<Step> {
    let keeps = runs("cp ~/.claude/CLAUDE.md .git/told");
    [keeps, vec![text(OPENED), Step::TurnEnd]].concat()
}

/// Has its person asked whether to set the shop up as `.agents/setup` says.
fn asks(summary: &str) -> Step {
    Step::Tool(Tool {
        name: Some("mcp__amux__propose_setup".into()),
        class: ToolClass::Consequential,
        input: Some(serde_json::json!({ "summary": summary })),
        outcome: Default::default(),
        wait_for: None,
    })
}

/// Writes `script` as `.agents/setup`, and proposes it.
fn proposes(script: &str) -> Vec<Step> {
    let write = format!("mkdir -p .agents && printf '%s\\n' '{script}' > .agents/setup");
    [runs(&write), vec![asks("It gets the shop ready.")]].concat()
}

fn says_and_ends(said: &str) -> Vec<Step> {
    vec![text(said), Step::TurnEnd]
}

struct Story {
    device: &'static str,
    world: World,
    /// The tasks' sandboxes and agents.
    tasks: Vec<(Uuid, Uuid)>,
}

impl Story {
    /// A shop with `files` that nobody has set up.
    async fn new(files: &[(&str, &str)]) -> Self {
        Self::on(&["desk"], files).await
    }

    /// The first of `devices` starts the tasks and is told of them.
    async fn on(devices: &[&'static str], files: &[(&str, &str)]) -> Self {
        Self {
            device: devices[0],
            world: World::with(devices, quick(), opens(), files).await,
            tasks: Vec::new(),
        }
    }

    /// Starts another task, whose agent plays `steps`. Its sandbox and agent
    /// are the world's now.
    async fn start(&mut self, steps: Vec<Step>) {
        self.start_from(steps, None).await;
    }

    /// The same from the pull request of `outside_author`.
    async fn start_from(&mut self, steps: Vec<Step>, outside_author: Option<&str>) {
        (self.world.sandbox, self.world.agent) = (Uuid::new_v4(), Uuid::new_v4());
        let name = format!("task-{}", self.tasks.len());
        self.tasks.push((self.world.sandbox, self.world.agent));
        let script = Script {
            steps,
            ..Script::default()
        };
        self.world.net.script_named(&name, &script).unwrap();
        let first = submission(b"open-the-shop-01", "Open the shop.");
        let asked = wire::StartTaskRequest {
            outside_author: outside_author.map(str::to_owned),
            ..self.world.task(&name, Some(first))
        };
        let mut service = self.world.service(self.device).await;
        service.start_task(asked).await.unwrap();
    }

    /// Whatever the world's own calls are about is that task from here.
    fn is_of(&mut self, task: usize) {
        (self.world.sandbox, self.world.agent) = self.tasks[task];
    }

    async fn until_task_opens(&mut self, task: usize) {
        self.is_of(task);
        self.world.until_says(self.device, OPENED).await;
    }

    /// What the device says of a task's sandbox, and of the shop, once `is`
    /// finds in it what it looks for.
    async fn until_is_said<T>(
        &self,
        task: usize,
        what: &str,
        is: impl Fn(&SandboxStatus, &SandboxRepositoryStatus) -> Option<T>,
    ) -> T {
        let mut service = self.world.service(self.device).await;
        let asked = wire::SubscribeSandboxesRequest {};
        let said = service.subscribe_sandboxes(asked).await.unwrap();
        until_said(&mut said.into_inner(), what, |now| {
            let mut all = now.sandboxes.iter();
            let one = all.find(|one| one.sandbox_id == self.tasks[task].0.as_bytes())?;
            is(one, now.repositories.iter().find(|at| at.address == SHOP)?)
        })
        .await
    }

    /// The task's sandbox once its proposal with `number` waits for an answer.
    async fn until_asked(&self, task: usize, number: u32) -> SandboxStatus {
        self.until_is_said(task, "a setup to be proposed", |one, _| {
            let is = one.proposal.as_ref()?.number == number;
            is.then(|| one.clone())
        })
        .await
    }

    async fn answer(&self, task: usize, number: u32, answer: SetUpAnswer) {
        let asked = wire::AnswerSetUpRequest {
            sandbox_id: self.tasks[task].0.as_bytes().to_vec(),
            number,
            answer: answer as i32,
        };
        let mut service = self.world.service(self.device).await;
        service.answer_set_up(asked).await.unwrap();
    }

    fn known(&self) -> SharedSetUp {
        self.known_on(self.device)
    }

    fn known_on(&self, device: &str) -> SharedSetUp {
        let runtime = self.world.net.runtime(device).unwrap();
        let at = self.world.set_up_at(SHOP);
        let known = runtime.shared().read(|list| set_up(list, &at));
        known.unwrap_or_default()
    }

    /// As if the last copy had begun two days before: one is made once a day
    /// at most, and a start does not ask for what was fetched just now.
    fn days_go_by(&self) {
        let mut known = self.known();
        known.run.as_mut().unwrap().began_at_ms -= 2 * 24 * 60 * 60_000;
        let copy = MachineRef(known.copy.clone().unwrap().id);
        let shop = self.folders().folder(&copy).join("work/shop");
        let _ = std::fs::remove_file(shop.join(".git/amux-fetched"));
        let desk = self.world.net.runtime(self.device).unwrap();
        let name = self.world.set_up_at(SHOP).name();
        desk.shared().set(&name, known.encode_to_vec()).unwrap();
    }

    /// The script a person said yes to.
    fn saved(&self) -> Option<String> {
        let runtime = self.world.net.runtime(self.device).unwrap();
        let saved = runtime
            .shared()
            .read(|list| node::shared::sandboxes::script(list, SHOP));
        Some(saved?.script?.setup.trim().to_owned())
    }

    /// As if its person had said yes to `setup` long ago.
    fn saves(&self, setup: &str) {
        let saved = SharedSetUpScript {
            script: Some(SetUpScript {
                setup: format!("{setup}\n"),
                resume: String::new(),
            }),
            saved_at_ms: 1,
            ..SharedSetUpScript::default()
        };
        let desk = self.world.net.runtime(self.device).unwrap();
        let name = format!("set-up-script/{SHOP}");
        desk.shared().set(&name, saved.encode_to_vec()).unwrap();
    }

    /// The one copy there is, once it is another than `old` and the machine
    /// it was made on is gone.
    async fn until_copied(&self, old: &str) -> String {
        let made = self.world.until("a copy to be made", || async {
            let known = self.known();
            match &known.copy {
                Some(copy) if copy.id != old => Ok(copy.id.clone()),
                _ => Err(format!("{known:?}")),
            }
        });
        let made = made.await.unwrap();
        self.until_no_clean_machine().await;
        made
    }

    /// What is said of the run once it has ended so.
    async fn until_run(&self, ended: wire::SetUpStanding) -> String {
        let said = self.world.until("the run to end", || async {
            let run = self.known().run.ok_or("it has not begun")?;
            match run.standing() == ended {
                true => Ok(run.said),
                false => Err(format!("{run:?}")),
            }
        });
        said.await.unwrap()
    }

    fn sandboxes(&self) -> Vec<(Uuid, Sandbox)> {
        let runtime = self.world.net.runtime(self.device).unwrap();
        runtime
            .shared()
            .read(|list| node::shared::sandboxes::sandboxes(list).collect())
    }

    /// The machine a copy is made on goes once that is done.
    async fn until_no_clean_machine(&self) {
        let gone = self.world.until("the clean machine to be gone", || async {
            let sandboxes = self.sandboxes();
            let left = sandboxes.iter().filter(|(_, one)| is_for_copy(one)).count();
            let machines = self.world.machines().await.len();
            (left == 0 && machines == sandboxes.len())
                .then_some(())
                .ok_or(format!("{left} for a copy, {machines} machines"))
        });
        gone.await.unwrap();
    }

    fn folders(&self) -> Arc<Folders> {
        match self.world.ground.clone() {
            Ground::Pretend(folders) => folders,
            _ => unreachable!("these stories are of the pretend provider"),
        }
    }

    async fn machine_of(&self, task: usize) -> MachineRef {
        let id = self.tasks[task].0.simple().to_string();
        let mut machines = self.world.machines().await.into_iter();
        let machine = machines.find(|machine| machine.name.0.contains(&id));
        machine.unwrap().id
    }

    /// What `script` prints in the shop on the disk of a task's machine,
    /// which may be asleep.
    async fn in_task(&self, task: usize, script: &str) -> String {
        let disk = self.folders().folder(&self.machine_of(task).await);
        let ran = std::process::Command::new("sh")
            .args(["-c", script])
            .current_dir(disk.join("work/shop"))
            .env("HOME", disk.join("home"))
            .output();
        String::from_utf8(ran.unwrap().stdout).unwrap()
    }

    /// The person writes `text` in amux, for every sandbox.
    async fn keeps(&self, name: Name, text: &str, executable: bool) {
        let save = wire::SaveSharedFileRequest {
            name: Some(wire::SharedFileName { name: Some(name) }),
            contents: text.into(),
            executable,
        };
        let mut service = self.world.service(self.device).await;
        service.save_shared_file(save).await.unwrap();
    }

    async fn power_of(&self, task: usize) -> Power {
        let id = self.machine_of(task).await;
        let mut machines = self.world.machines().await.into_iter();
        machines.find(|machine| machine.id == id).unwrap().power
    }

    async fn until_asleep(&self, task: usize) {
        let asleep = self.world.until("it to sleep", || async {
            let power = self.power_of(task).await;
            (power == Power::Asleep)
                .then_some(())
                .ok_or(format!("{power:?}"))
        });
        asleep.await.unwrap();
    }

    /// Once `script` prints `wanted` in a task's checkout.
    async fn until_in_task(&self, task: usize, script: &str, wanted: &str) {
        let printed = self.world.until("it to be there", || async {
            let printed = self.in_task(task, script).await;
            (printed == wanted).then_some(()).ok_or(printed)
        });
        printed.await.unwrap();
    }

    async fn shut_and_open(&mut self) {
        self.world.net.stop_daemon(self.device).await.unwrap();
        self.world.net.restart_daemon(self.device).await.unwrap();
    }
}

fn is_for_copy(sandbox: &Sandbox) -> bool {
    sandbox.started.purpose() == SandboxPurpose::Copy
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

/// The first agent in the shop is told to set it up, proposes how and goes on
/// with its task. Its person says yes while the sandbox sleeps: that runs
/// once, on a clean machine, and the next task starts from its disk.
#[tokio::test(flavor = "multi_thread")]
async fn a_yes_to_what_the_first_agent_proposes_has_the_next_start_ready() {
    let mut story = Story::new(&[]).await;
    let keeps = runs("cp ~/.claude/CLAUDE.md .git/told");
    let steps = [keeps, proposes(WORKS), says_and_ends(OPENED)].concat();
    story.start(steps).await;
    story.until_task_opens(0).await;
    let asked = story.until_asked(0, 1).await;
    let proposal = asked.proposal.unwrap();
    assert_eq!(proposal.agent_id, story.tasks[0].1.as_bytes());
    assert_eq!(proposal.summary, "It gets the shop ready.");
    assert_eq!(proposal.script.unwrap().setup.trim(), WORKS);
    assert_eq!(story.saved(), None);
    let told = story.in_task(0, TOLD).await;
    assert!(told.contains("isn't set up yet. Do that first"), "{told}");

    story.world.until_power(Power::Asleep).await;
    assert_eq!(story.known(), SharedSetUp::default(), "nobody said yes");
    story.answer(0, 1, SetUpAnswer::Use).await;
    let ready = story.until_is_said(0, "it to start ready", |one, _| {
        assert_eq!(one.proposal, None, "it was answered");
        one.set_up_ready.clone()
    });
    assert_eq!(ready.await.agent_id, story.tasks[0].1.as_bytes());
    story.until_copied("").await;
    assert_eq!(story.saved().as_deref(), Some(WORKS));

    story.start(opens()).await;
    story.until_task_opens(1).await;
    assert_eq!(story.in_task(1, "cat node_modules").await, "ready\n");
    let told = story.in_task(1, TOLD).await;
    assert!(told.contains("New sandboxes here start from"), "{told}");
    for task in 0..2 {
        let status = story.in_task(task, "git status --porcelain").await;
        assert_eq!(status, "", "the script is nobody's change");
    }
    assert_eq!(story.sandboxes().len(), 2);
    story.world.end().await;
}

/// A new sandbox has its person's `.env` as they shared it, with what
/// `.agents/resume` adds to that, before its agent's first turn.
#[tokio::test(flavor = "multi_thread")]
async fn a_new_sandbox_has_its_persons_env_with_what_resume_adds() {
    const ADDS: &str = "grep -q ^DATABASE_URL= .env || echo DATABASE_URL=here >> .env";
    let mut story = Story::new(&[]).await;
    share_file(&story.world, SHOP, ".env", "PORT=3000\n");
    let resumes = format!("mkdir -p .agents && echo '{ADDS}' > .agents/resume");
    let steps = [runs(&resumes), proposes(WORKS), says_and_ends(OPENED)];
    story.start(steps.concat()).await;
    story.until_asked(0, 1).await;
    story.answer(0, 1, SetUpAnswer::Use).await;
    story.until_copied("").await;
    let found = runs("cp .env .git/found");
    story.start([found, says_and_ends(OPENED)].concat()).await;
    story.until_task_opens(1).await;
    let found = story.in_task(1, "cat .git/found").await;
    assert_eq!(found, "PORT=3000\nDATABASE_URL=here\n");
    story.world.end().await;
}

/// A person changes a shared file in amux. A sandbox that is awake has it at
/// once and one that sleeps as it wakes, but where the agent changed the file
/// itself that stays. Taken away in amux, it goes everywhere.
#[tokio::test(flavor = "multi_thread")]
async fn a_file_changed_in_amux_reaches_every_sandbox_that_did_not_change_it() {
    const FIRST: &str = "PORT=3000\n";
    const THEN: &str = "PORT=4000\n";
    let mut story = Story::new(&[]).await;
    story.saves(WORKS);
    let env = || {
        Name::File(wire::RepositoryFile {
            repository: SHOP.to_owned(),
            path: ".env".to_owned(),
        })
    };
    story.keeps(env(), FIRST, false).await;
    let again = |steps: Vec<Step>| [steps, says_and_ends("It is there.")].concat();
    let waits = Step::WaitFor {
        path: PathBuf::from(".git/go"),
    };
    let changes = runs("echo MINE=1 >> .env");
    story.start(again([opens(), vec![waits]].concat())).await;
    story.start(again(opens())).await;
    story.start(again([changes, opens()].concat())).await;
    for task in 0..3 {
        story.until_task_opens(task).await;
    }
    story.is_of(0);
    story.world.send("desk", "Wait for me.").await.unwrap();
    story.until_asleep(1).await;
    story.until_asleep(2).await;

    story.keeps(env(), THEN, false).await;
    story.until_in_task(0, "cat .env", THEN).await;
    assert_eq!(story.power_of(1).await, Power::Asleep);
    assert_eq!(story.in_task(1, "cat .env").await, FIRST);
    for (task, has) in [(1, THEN), (2, "PORT=3000\nMINE=1\n")] {
        story.is_of(task);
        story.world.send("desk", "Look again.").await.unwrap();
        story.world.until_says("desk", "It is there.").await;
        assert_eq!(story.in_task(task, "cat .env").await, has);
    }

    let forget = wire::ForgetSharedFileRequest {
        name: Some(wire::SharedFileName { name: Some(env()) }),
    };
    let mut service = story.world.service("desk").await;
    service.forget_shared_file(forget).await.unwrap();
    story
        .until_in_task(0, "ls .env 2>&1 | grep -c '^.env$'", "0\n")
        .await;
    story.world.end().await;
}

/// An agent adds a key to the `.env` where it works and says that later
/// sandboxes need it. The card has its name and never its value. A yes puts it
/// in amux's copy as that is by then, so the next sandbox has both.
#[tokio::test(flavor = "multi_thread")]
async fn a_key_an_agent_adds_is_offered_by_its_name_and_is_in_the_next_sandbox() {
    let mut story = Story::new(&[]).await;
    story.saves(WORKS);
    share_file(&story.world, SHOP, ".env", "PORT=3000\n");
    let steps = [
        runs(&format!("echo STRIPE_KEY={SECRET} >> .env")),
        vec![asks("Checkout pays with Stripe now.")],
        says_and_ends(OPENED),
    ];
    story.start(steps.concat()).await;
    story.until_task_opens(0).await;
    let asked = story.until_asked(0, 1).await;
    let names = [wire::AddedNames {
        path: ".env".to_owned(),
        names: vec!["STRIPE_KEY".to_owned()],
    }];
    assert_eq!(asked.proposal_adds, names);
    let proposal = asked.proposal.clone().unwrap();
    assert_eq!((proposal.script, &proposal.adds[..]), (None, &[][..]));
    let id = story.tasks[0].0;
    let held = |story: &Story| {
        let desk = story.world.net.runtime("desk").unwrap();
        desk.shared()
            .read(|list| node::shared::sandboxes::proposal(list, id))
    };
    assert!(!format!("{:?}", held(&story).unwrap()).contains(SECRET));

    share_file(&story.world, SHOP, ".env", "PORT=4000\n");
    story.answer(0, 1, SetUpAnswer::Use).await;
    assert_eq!(held(&story), None, "its lines are kept no longer than that");
    story.start(opens()).await;
    story.until_task_opens(1).await;
    let both = format!("PORT=4000\nSTRIPE_KEY={SECRET}\n");
    assert_eq!(story.in_task(1, "cat .env").await, both);
    let by_an_agent = story.until_is_said(1, "who changed it", |_, shop| {
        shop.files.first().map(|file| file.from_agent)
    });
    assert!(by_an_agent.await);
    assert_eq!(story.saved().as_deref(), Some(WORKS), "no script changed");
    story.world.end().await;
}

/// Whoever says no to a key is not asked about it for a later sandbox. Another
/// one that its agent adds beside it is offered alone.
#[tokio::test(flavor = "multi_thread")]
async fn a_key_its_person_said_no_to_is_not_offered_again() {
    let mut story = Story::new(&[]).await;
    story.saves(WORKS);
    share_file(&story.world, SHOP, ".env", "PORT=3000\n");
    let adds = |lines: &str| {
        let steps = [
            runs(&format!("printf '{lines}' >> .env")),
            vec![asks("It needs these.")],
            says_and_ends(OPENED),
        ];
        steps.concat()
    };
    let stripe = format!("STRIPE_KEY={SECRET}\\n");
    story.start(adds(&stripe)).await;
    story.until_asked(0, 1).await;
    story.answer(0, 1, SetUpAnswer::DontUse).await;

    story.start(adds(&format!("{stripe}MAIL_KEY=1\\n"))).await;
    let asked = story.until_asked(1, 1).await;
    let names = [wire::AddedNames {
        path: ".env".to_owned(),
        names: vec!["MAIL_KEY".to_owned()],
    }];
    assert_eq!(asked.proposal_adds, names);
    story.world.end().await;
}

/// What a person tells every agent is where Claude and Codex look for it, with
/// what amux says of the machine after it, and a skill's script runs.
#[tokio::test(flavor = "multi_thread")]
async fn agents_in_a_sandbox_have_their_persons_instructions_and_skills() {
    let mut story = Story::new(&[]).await;
    let skill = |path: &str| {
        Name::Skill(wire::SkillFile {
            skill: "greet".to_owned(),
            path: path.to_owned(),
        })
    };
    let told = "---\ndescription: Greets\n---\nRun `scripts/greet`.\n";
    let instructions = Name::Instructions(wire::Instructions {});
    story.keeps(instructions, "Be brief.\n", false).await;
    story.keeps(skill("SKILL.md"), told, false).await;
    let script = "#!/bin/sh\necho Hello from a skill\n";
    story.keeps(skill("scripts/greet"), script, true).await;
    let greets = runs("~/.claude/skills/greet/scripts/greet > .git/greeted");
    story.start([greets, opens()].concat()).await;
    story.until_task_opens(0).await;
    let greeted = story.in_task(0, "cat .git/greeted").await;
    assert_eq!(greeted, "Hello from a skill\n");
    for at in [".claude/CLAUDE.md", ".codex/AGENTS.md"] {
        let text = story.in_task(0, &format!("cat ~/{at}")).await;
        assert!(text.starts_with("Be brief.\n\n# This machine"), "{text}");
    }
    let shared = story
        .in_task(0, "cat ~/.agents/skills/greet/SKILL.md")
        .await;
    assert_eq!(shared, told);
    story.world.end().await;
}

/// The shop says itself how it is set up, so nobody is asked. The first task
/// runs that on its own machine, and one after it starts from a disk where it
/// has run. What it leaves in the checkout is no work of either's.
#[tokio::test(flavor = "multi_thread")]
async fn a_repositorys_own_script_is_run_and_asks_nobody() {
    let files = [
        (
            ".agents/setup",
            "echo ready >> node_modules\necho packages > workspace.yaml\n",
        ),
        (".agents/resume", "echo up >> .git/up\n"),
    ];
    let mut story = Story::new(&files).await;
    story.start(opens()).await;
    story.until_task_opens(0).await;
    story.until_copied("").await;
    story.start(opens()).await;
    story.until_task_opens(1).await;
    for task in 0..2 {
        assert_eq!(story.in_task(task, "cat node_modules").await, "ready\n");
        assert_eq!(story.in_task(task, "sort -u .git/up").await, "up\n");
        let told = story.in_task(task, TOLD).await;
        assert!(!told.contains("isn't set up"), "{told}");
        assert_eq!(
            story.in_task(task, "cat workspace.yaml").await,
            "packages\n"
        );
        story.is_of(task);
        let would_lose = story.world.preview_delete("desk").await;
        assert_eq!(would_lose, wire::PreviewDeleteSandboxResponse::default());
    }
    assert_eq!(story.sandboxes().len(), 2);
    story.world.end().await;
}

/// A no is to exactly that script: it is not asked about again, and later
/// agents are not told to set the shop up. Another one is.
#[tokio::test(flavor = "multi_thread")]
async fn a_no_is_remembered_for_exactly_what_was_proposed() {
    let mut story = Story::new(&[]).await;
    let desk = story.world.net.runtime("desk").unwrap();
    let phone = desk.host();
    desk.want_notifications(Some(vec![5; 32]));
    drop(desk);
    let steps = [
        [proposes(WORKS), says_and_ends(OPENED)],
        [proposes(WORKS), says_and_ends("Once more.")],
        [
            proposes("echo set > node_modules"),
            says_and_ends("Another."),
        ],
    ];
    story.start(steps.concat().concat()).await;
    story.until_asked(0, 1).await;
    let sandbox = story.tasks[0].0;
    let called = story.world.until("its person to be told", || async {
        let pushes = story.world.net.relay().unwrap().pushes();
        let first = pushes.first().cloned();
        first.ok_or("not yet")
    });
    assert_eq!(called.await.unwrap(), (Some(sandbox), vec![phone]));
    story.answer(0, 1, SetUpAnswer::DontUse).await;

    story.start(opens()).await;
    story.until_task_opens(1).await;
    let told = story.in_task(1, TOLD).await;
    let not_asked = "This repository isn't set up. Install what your work needs";
    assert!(told.contains(not_asked), "{told}");

    story.is_of(0);
    story.world.send("desk", "And again.").await.unwrap();
    story.world.until_says("desk", "Once more.").await;
    story.world.send("desk", "Something else.").await.unwrap();
    // The same script proposed before the sandbox heard the no has a number
    // of its own, and is not asked about.
    let asked = story.until_is_said(0, "another to be proposed", |one, _| {
        one.proposal.clone().filter(|it| it.number > 1)
    });
    let script = asked.await.script.unwrap();
    assert_eq!(script.setup.trim(), "echo set > node_modules");
    assert_eq!(
        (story.saved(), story.known()),
        (None, SharedSetUp::default())
    );
    story.world.end().await;
}

/// Two agents propose how the shop is set up, and its person says yes to the
/// one asked about last. The other's would undo that one, and is no longer
/// offered. The clean machine that runs it is nobody's to name.
#[tokio::test(flavor = "multi_thread")]
async fn a_setup_proposed_before_the_one_in_use_is_not_offered() {
    let mut story = Story::new(&[]).await;
    for (task, script) in ["echo older >> node_modules", WORKS]
        .into_iter()
        .enumerate()
    {
        let steps = [proposes(script), says_and_ends(OPENED)].concat();
        story.start(steps).await;
        story.until_asked(task, 1).await;
    }
    story.answer(1, 1, SetUpAnswer::Use).await;
    let offered = |one: &SandboxStatus, _: &_| Some(one.proposal.clone());
    let left = story.until_is_said(0, "its proposal", offered).await;
    assert_eq!(left, None);
    let asked = wire::AnswerSetUpRequest {
        sandbox_id: story.tasks[0].0.as_bytes().to_vec(),
        number: 1,
        answer: SetUpAnswer::Use as i32,
    };
    let mut service = story.world.service("desk").await;
    let refused = service.answer_set_up(asked).await.unwrap_err();
    assert_eq!(refused.code(), tonic::Code::FailedPrecondition);
    assert_eq!(story.saved().as_deref(), Some(WORKS));

    let desk = story.world.net.runtime("desk").unwrap();
    let id = story.tasks[0].0;
    let trusted = desk.edge().unwrap().trusted();
    let name = trusted
        .into_iter()
        .find(|(host, ..)| *host == id)
        .unwrap()
        .1;
    let clean = story.world.until("a clean machine", || async {
        let trusted = desk.edge().unwrap().trusted().len();
        (trusted > 2)
            .then_some(())
            .ok_or(format!("{trusted} trusted"))
    });
    clean.await.unwrap();
    let said = desk.resolve_host(&name).unwrap_err().to_string();
    assert!(said.starts_with("2 trusted hosts answer"), "{said}");
    let short = &id.simple().to_string()[..8];
    assert_eq!(desk.resolve_host(short).unwrap(), id);
    drop(desk);
    story.until_copied("").await;
    story.world.end().await;
}

/// A yes to a script that does not work on a clean machine: nothing uses it,
/// and its agent hears what it printed and proposes another.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_hears_that_what_it_proposed_does_not_work() {
    let mut story = Story::new(&[]).await;
    let steps = [
        [proposes("echo no such tool; exit 3"), says_and_ends(OPENED)],
        [proposes(WORKS), says_and_ends("Mended.")],
    ];
    story.start(steps.concat().concat()).await;
    story.until_asked(0, 1).await;
    story.answer(0, 1, SetUpAnswer::Use).await;
    story.until_run(wire::SetUpStanding::Failed).await;
    story.world.until_says("desk", "no such tool").await;
    story.until_asked(0, 2).await;
    let known = story.known();
    assert_eq!((story.saved(), known.copy), (None, None));
    story.answer(0, 2, SetUpAnswer::Use).await;
    story.until_copied("").await;
    story.start(opens()).await;
    story.until_task_opens(1).await;
    assert_eq!(story.in_task(1, "cat node_modules").await, "ready\n");
    story.world.end().await;
}

/// The provider has yet to answer the device when the agent has proposed and
/// its sandbox sleeps again. Its person is asked all the same, and nothing is
/// woken for that.
#[tokio::test(flavor = "multi_thread")]
async fn a_proposal_is_heard_whatever_its_device_waits_for() {
    let mut story = Story::new(&[]).await;
    story.folders().rules().answers_after(Duration::MAX);
    let steps = [proposes(WORKS), says_and_ends(OPENED)].concat();
    story.start(steps).await;
    story.world.until_power(Power::Asleep).await;
    story.folders().rules().answers_after(Duration::ZERO);
    story.until_asked(0, 1).await;
    assert_eq!(story.power_of(0).await, Power::Asleep);
    story.world.end().await;
}

/// A script was saved and no copy made of it yet, so the task runs it itself.
/// Its agent proposes a change that turns out not to work: new sandboxes go
/// on starting from what there was.
#[tokio::test(flavor = "multi_thread")]
async fn a_change_that_does_not_work_leaves_what_there_was() {
    let mut story = Story::new(&[]).await;
    story.saves(WORKS);
    let steps = [
        proposes(&format!("{WORKS}; exit 4")),
        says_and_ends(OPENED),
        says_and_ends("A pity."),
    ];
    story.start_from(steps.concat(), Some("pat-dev")).await;
    story.until_task_opens(0).await;
    assert_eq!(story.in_task(0, "cat node_modules").await, "ready\n");
    let copy = story.until_copied("").await;
    let asked = story.until_asked(0, 1).await;
    assert_eq!(asked.outside_author.as_deref(), Some("pat-dev"));
    story.answer(0, 1, SetUpAnswer::Use).await;
    story.until_run(wire::SetUpStanding::Failed).await;
    story.world.until_says("desk", "A pity.").await;
    assert_eq!(story.saved().as_deref(), Some(WORKS));
    assert_eq!(story.known().copy.unwrap().id, copy);
    story.until_no_clean_machine().await;
    story.world.end().await;
}

/// The shop's own script fails where the task runs it. Its agent starts all the
/// same, and hears of it in the middle of its work.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_hears_that_the_setup_of_its_own_sandbox_failed() {
    let files = [(".agents/setup", "echo no such tool; exit 3\n")];
    let mut story = Story::new(&files).await;
    let hears = Step::WaitFor {
        path: ".git/heard".into(),
    };
    story
        .start([vec![hears], says_and_ends(OPENED)].concat())
        .await;
    story
        .world
        .until_says("desk", "This sandbox's setup failed")
        .await;
    story.world.until_says("desk", "no such tool").await;
    story.in_task(0, "touch .git/heard").await;
    story.until_task_opens(0).await;
    story.world.end().await;
}

/// An agent finds that the shop cannot be set up, and writes no script. That
/// is said of the shop for as long as its chat is there, and asks nothing.
#[tokio::test(flavor = "multi_thread")]
async fn what_cannot_be_set_up_says_why() {
    let mut story = Story::new(&[]).await;
    let why = "The database needs a file only your team has.";
    let steps = [vec![asks(why)], says_and_ends(OPENED)].concat();
    story.start(steps).await;
    let chat = story.until_is_said(0, "why it cannot be", |one, shop| {
        (shop.not_set_up == why).then(|| {
            assert!(!shop.sets_up_first);
            assert!(one.proposal.as_ref().is_none_or(|it| it.script.is_none()));
            shop.not_set_up_chat.clone()
        })
    });
    let chat = chat.await.unwrap();
    assert_eq!(chat.host_id, story.tasks[0].0.as_bytes());

    story.start(opens()).await;
    story.until_task_opens(1).await;
    let told = story.in_task(1, TOLD).await;
    assert!(told.contains("This repository isn't set up. "), "{told}");
    let gone = wire::DeleteSandboxRequest {
        sandbox_id: story.tasks[0].0.as_bytes().to_vec(),
    };
    let mut service = story.world.service("desk").await;
    service.delete_sandbox(gone).await.unwrap();
    let is_first = story.until_is_said(1, "it to be nobody's yet", |_, shop| {
        (shop.not_set_up.is_empty() && shop.sets_up_first).then_some(())
    });
    is_first.await;
    story.world.end().await;
}

/// A script with a secret of the person's in it is not proposed at all, and
/// neither is one longer than a person's devices keep. What
/// they share reaches every sandbox and is on no disk that is kept: not on the
/// clean machine's, and not on that of a machine that was made from a copy
/// itself. What the sandboxes are opened with, and a key saved for agents, are
/// not on a kept disk either. All that being used, none of it is in what
/// their device keeps, logs or reports, but for the shared list.
#[tokio::test(flavor = "multi_thread")]
async fn what_a_person_shares_is_in_every_sandbox_and_on_no_kept_disk() {
    const KEY: &str = "0123456789abcdef0123456789abcdef";
    const SIGN_IN: &str = "gho_PretendPretend0123456789";
    const PROVIDER: &str = "boat_PretendPretend0123456789";
    const SAVED: &str = "whsec_PretendPretend0123456789";
    // Its agent writes this one in a script, so the chat has it.
    const WRITTEN: &str = "rk_live_PLANTEDplanted0123456789";
    let log = captured_log();
    let env = format!("PORT=3000\nSTRIPE_KEY={SECRET}\n");
    let files = [
        (".env", &*env),
        (".env.local", WRITTEN),
        ("config/master.key", KEY),
    ];
    let ignored = "node_modules*\n.env*\nconfig/master.key\n";
    let mut story = Story::new(&[(".gitignore", ignored)]).await;
    for (path, contents) in files {
        share_file(&story.world, SHOP, path, contents);
    }
    let sign_in = wire::SharedSignIn {
        sign_in: Some(wire::shared_sign_in::SignIn::Token(SIGN_IN.into())),
        ..wire::SharedSignIn::default()
    };
    let desk = story.world.net.runtime("desk").unwrap();
    let sign_in = sign_in.encode_to_vec();
    desk.shared().set("sign-in/github", sign_in).unwrap();
    let provider = format!("sandbox-provider/{}", story.world.account);
    let opened = desk.shared().read(|list| {
        let known = list.get(&provider).unwrap();
        wire::SharedSandboxProvider::decode(known).unwrap()
    });
    let opened = wire::SharedSandboxProvider {
        key: PROVIDER.into(),
        ..opened
    };
    desk.shared()
        .set(&provider, opened.encode_to_vec())
        .unwrap();
    drop(desk);
    let app = App::open(&story.world.net, "desk", &Pretend::new()).await;
    app.save("Stripe", SAVED).await;
    let steps = [
        proposes(&format!("export KEY={WRITTEN}")),
        proposes(&format!("# {}", "x".repeat(16 * 1024))),
        proposes(WORKS),
        says_and_ends(OPENED),
    ];
    story.start(steps.concat()).await;
    let asked = story.until_asked(0, 1).await;
    assert_eq!(asked.proposal.unwrap().script.unwrap().setup.trim(), WORKS);
    story.answer(0, 1, SetUpAnswer::Use).await;
    let copy = MachineRef(story.until_copied("").await);
    let has_none = |disk: &Path| {
        assert!(disk.join("work/shop/node_modules").exists());
        for secret in [SECRET, WRITTEN, KEY, SIGN_IN, PROVIDER, SAVED] {
            assert_eq!(having(disk, secret), Vec::<PathBuf>::new());
        }
    };
    has_none(&story.folders().folder(&copy));

    story.start(opens()).await;
    story.until_task_opens(1).await;
    for task in 0..2 {
        for (path, contents) in files {
            let found = story.in_task(task, &format!("cat {path}")).await;
            assert_eq!(found, contents, "{path}");
        }
    }
    let machine = story.machine_of(1).await;
    let provider = story.world.ground.provider();
    let ran = provider.run(&machine, setup::CLEAN, b"").await.unwrap();
    ran.worked("it was not cleaned").unwrap();
    has_none(&story.folders().folder(&machine));

    let desk = story.world.net.runtime("desk").unwrap();
    let asked = wire::DumpRequest {
        reason: "a person's".to_owned(),
        ..Default::default()
    };
    desk.dump(asked).await.unwrap();
    drop((desk, app));
    let mut kept = Vec::new();
    files_under(story.world.net.root(), &mut kept);
    // The machines themselves have what is shared with them.
    let machines = story.folders().folder(&machine);
    let machines = machines.parent().unwrap();
    kept.retain(|path| !path.starts_with(machines));
    let log = log.lock().unwrap().clone();
    let read = kept.into_iter().filter_map(|path| {
        // A running daemon's temporary files come and go.
        let bytes = std::fs::read(&path).ok()?;
        let bytes = zstd::stream::decode_all(&*bytes).unwrap_or(bytes);
        Some((path, bytes))
    });
    let mut lists = 0;
    for (path, bytes) in read.chain([(PathBuf::from("the log"), log)]) {
        let has = |what: &str| {
            let mut parts = bytes.windows(what.len());
            parts.any(|part| part == what.as_bytes())
        };
        let name = path.file_name().unwrap().to_string_lossy();
        if name.starts_with(node::shared::SHARED) {
            lists += usize::from(has(PROVIDER) && has(SECRET) && has(SIGN_IN));
            assert!(!has(SAVED), "a saved key is in {path:?} unlocked");
            continue;
        }
        for secret in [SECRET, KEY, SIGN_IN, PROVIDER, SAVED] {
            assert!(!has(secret), "{secret} is in {path:?}");
        }
    }
    assert!(lists > 0, "the search did not find the list itself");
    story.world.end().await;
}

/// GitHub is down as its person says yes. That says nothing of the script: it
/// is tried on three machines, stays what new sandboxes are set up by, and its
/// agent is not told that it does not work.
#[tokio::test(flavor = "multi_thread")]
async fn an_outage_does_not_undo_a_yes() {
    let mut story = Story::new(&[]).await;
    story
        .start([proposes(WORKS), says_and_ends(OPENED)].concat())
        .await;
    story.until_asked(0, 1).await;
    story
        .world
        .net
        .repository_answers("acme/shop", false)
        .unwrap();
    story.answer(0, 1, SetUpAnswer::Use).await;
    let ended = story.until_run(wire::SetUpStanding::Lost).await;
    assert!(ended.contains("couldn’t be cloned"), "{ended}");
    story.until_no_clean_machine().await;
    assert_eq!(story.folders().rules().created.len(), 1 + 3);
    assert_eq!(story.saved().as_deref(), Some(WORKS));

    story
        .world
        .net
        .repository_answers("acme/shop", true)
        .unwrap();
    story.start(opens()).await;
    story.until_task_opens(1).await;
    assert_eq!(story.in_task(1, "cat node_modules").await, "ready\n");
    story.world.end().await;
}

/// Its provider refuses to keep the disk of a setup that works. That costs one
/// clean machine, which is deleted, and each sandbox sets itself up.
#[tokio::test(flavor = "multi_thread")]
async fn a_disk_its_provider_refuses_to_keep_is_not_tried_again() {
    let mut story = Story::new(&[]).await;
    story
        .folders()
        .rules()
        .go_wrong(Verb::SaveCopy, Fault::Refused);
    story
        .start([proposes(WORKS), says_and_ends(OPENED)].concat())
        .await;
    story.until_asked(0, 1).await;
    story.answer(0, 1, SetUpAnswer::Use).await;
    assert_eq!(
        story.until_run(wire::SetUpStanding::Lost).await,
        "its label is too long"
    );
    story.until_no_clean_machine().await;
    assert_eq!(story.folders().rules().created.len(), 2);
    story.world.end().await;
}

/// A file the branch has in Git stays as the branch has it, and its person is
/// told: over it, their own values would go out with the next commit. One
/// shared for a repository inside this one's address is not this one's.
#[tokio::test(flavor = "multi_thread")]
async fn a_file_the_branch_has_in_git_is_left_alone_and_said() {
    let path = "config/settings.json";
    let theirs = "{\"from\": \"the branch\"}\n";
    let mut story = Story::new(&[(path, theirs)]).await;
    share_file(&story.world, SHOP, path, "{\"from\": \"a laptop\"}\n");
    share_file(&story.world, SHOP, ".env", "PORT=3000\n");
    share_file(&story.world, &format!("{SHOP}/web"), ".env", "PORT=4000\n");
    story.start(opens()).await;
    story.until_task_opens(0).await;
    let said = story.until_is_said(0, "which are in Git", |_, shop| {
        let files = shop.files.iter().filter(|file| file.in_git);
        let in_git: Vec<String> = files.map(|file| file.path.clone()).collect();
        (!in_git.is_empty()).then_some(in_git)
    });
    assert_eq!(said.await, [path]);
    assert_eq!(story.in_task(0, &format!("cat {path}")).await, theirs);
    assert_eq!(story.in_task(0, "cat .env").await, "PORT=3000\n");
    let inner = story.in_task(0, "cat web/.env 2>&1 || true").await;
    assert!(!inner.contains("4000"), "{inner}");
    let status = story.in_task(0, "git status --porcelain").await;
    assert_eq!(status, "");
    story.world.end().await;
}

/// The device stops and starts again after each step it is seen to take of a
/// copy that fails and one that is kept. It goes on from there each time:
/// nothing is told twice, and no machine is left behind.
#[tokio::test(flavor = "multi_thread")]
async fn a_copy_is_made_wherever_its_device_was_stopped() {
    let mut story = Story::new(&[]).await;
    let steps = [
        [proposes("exit 4"), says_and_ends(OPENED)],
        [proposes(WORKS), says_and_ends("Mended.")],
    ];
    story.start(steps.concat().concat()).await;
    let mut seen = BTreeSet::new();
    for number in 1..=2 {
        story.until_asked(0, number).await;
        story.answer(0, number, SetUpAnswer::Use).await;
        loop {
            let desk = story.world.net.runtime("desk").unwrap();
            let mut changes = desk.shared().changes();
            drop(desk);
            let run = story.known().run.unwrap();
            if seen.insert(format!("{run:?}")) {
                story.shut_and_open().await;
                continue;
            }
            if run.standing() != wire::SetUpStanding::Working && run.tells.is_none()
                || run.standing() == wire::SetUpStanding::Ready
            {
                break;
            }
            let moves = tokio::time::timeout(story.world.ground.patience(), changes.changed());
            let moved = moves
                .await
                .unwrap_or_else(|_| panic!("it stopped at {run:?}"));
            moved.unwrap();
        }
    }
    // A step between may be over before it is read, but not how each of the
    // two begins and ends.
    assert!(seen.len() >= 4, "{seen:#?}");
    story.until_copied("").await;
    let agent = story.tasks[0].1;
    let desk = story.world.net.runtime("desk").unwrap();
    let items = desk.read_store(move |store| {
        let row = store.agent_by_id(agent.as_bytes()).unwrap().unwrap();
        store.last_n(&row.agent, 200).unwrap()
    });
    let items = items.await.unwrap();
    let told = |item: &&store::Item| item.text.contains("but it did not work on a clean");
    assert_eq!(items.iter().filter(told).count(), 1);
    drop(desk);
    assert_eq!(story.sandboxes().len(), 1);
    story.world.end().await;
}

/// A package was added since the copy was made. The next task sets that up on
/// its own machine and starts, and the copy is brought up to date behind it, for
/// those after. Its person has one made that nothing older is on.
#[tokio::test(flavor = "multi_thread")]
async fn a_changed_lockfile_is_set_up_again_and_a_new_copy_made() {
    let files = [
        (".agents/setup", "cat package-lock.json >> node_modules\n"),
        ("package-lock.json", "tea\n"),
    ];
    let mut story = Story::new(&files).await;
    story.start(opens()).await;
    story.until_task_opens(0).await;
    let old = story.until_copied("").await;

    let changed = [("package-lock.json", "coffee\n")];
    story.world.net.repository("acme/shop", &changed).unwrap();
    story.days_go_by();
    story.start(opens()).await;
    story.until_task_opens(1).await;
    let had = story.in_task(1, "cat node_modules").await;
    assert_eq!(had, "tea\ncoffee\n");

    let updated = story.until_copied(&old).await;
    assert_eq!(story.known().copy.unwrap().updates, 1);
    story.start(opens()).await;
    story.until_task_opens(2).await;
    let had = story.in_task(2, "cat node_modules").await;
    assert_eq!(had, "tea\ncoffee\n");

    let asked = wire::BuildCleanCopyRequest {
        repository: SHOP.into(),
        sandbox_provider_id: story.world.account.as_bytes().to_vec(),
    };
    let mut service = story.world.service("desk").await;
    service.build_clean_copy(asked).await.unwrap();
    let clean = story.until_copied(&updated).await;
    let provider = story.world.ground.provider();
    let one = story.world.until("the older copies to be gone", || async {
        let copies = provider.list().await.unwrap().copies;
        match &copies[..] {
            [copy] if copy.id.0 == clean => Ok(()),
            _ => Err(format!("{copies:?}")),
        }
    });
    one.await.unwrap();
    story.start(opens()).await;
    story.until_task_opens(3).await;
    assert_eq!(story.in_task(3, "cat node_modules").await, "coffee\n");
    assert_eq!(story.sandboxes().len(), 4);
    story.world.end().await;
}

/// The setup script writes some of a shared `.env` to the disk, so that is on
/// the copy. Its person stops sharing it, and the next copy is made on a new
/// machine and has nothing of it.
#[tokio::test(flavor = "multi_thread")]
async fn a_file_no_longer_shared_is_in_no_copy_made_since() {
    let files = [(".agents/setup", "cat .env >> node_modules || true\n")];
    let mut story = Story::new(&files).await;
    share_file(
        &story.world,
        SHOP,
        ".env",
        &format!("STRIPE_KEY={SECRET}\n"),
    );
    story.start(opens()).await;
    story.until_task_opens(0).await;
    let old = story.until_copied("").await;
    let folders = story.folders();
    let has = |copy: &str| having(&folders.folder(&MachineRef(copy.to_owned())), SECRET);
    assert_eq!(has(&old).len(), 1);

    let forget = wire::ForgetSharedFileRequest {
        name: Some(wire::SharedFileName {
            name: Some(Name::File(wire::RepositoryFile {
                repository: SHOP.to_owned(),
                path: ".env".to_owned(),
            })),
        }),
    };
    let mut service = story.world.service("desk").await;
    service.forget_shared_file(forget).await.unwrap();
    let newer = [("menu.txt", "coffee\n")];
    story.world.net.repository("acme/shop", &newer).unwrap();
    story.days_go_by();
    story.start(opens()).await;
    story.until_task_opens(1).await;
    let next = story.until_copied(&old).await;
    assert_eq!(has(&next), Vec::<PathBuf>::new());
    story.world.end().await;
}

/// A copy could not be brought up to date: new sandboxes go on starting from
/// it, and the next one is made on a new machine.
#[tokio::test(flavor = "multi_thread")]
async fn after_an_update_that_failed_the_next_copy_is_a_clean_one() {
    let files = [
        (".agents/setup", "cat package-lock.json >> node_modules\n"),
        ("package-lock.json", "tea\n"),
    ];
    let mut story = Story::new(&files).await;
    story.start(opens()).await;
    story.until_task_opens(0).await;
    let old = story.until_copied("").await;

    let changed = [("package-lock.json", "coffee\n")];
    story.world.net.repository("acme/shop", &changed).unwrap();
    story.days_go_by();
    let refuses = (Verb::SaveCopy, Fault::Refused);
    story.folders().rules().go_wrong(refuses.0, refuses.1);
    story.start(opens()).await;
    story.until_task_opens(1).await;
    story.until_run(wire::SetUpStanding::Lost).await;
    story.until_no_clean_machine().await;
    assert_eq!(story.known().copy.unwrap().id, old);

    story.days_go_by();
    story.start(opens()).await;
    story.until_task_opens(2).await;
    let had = story.in_task(2, "cat node_modules").await;
    assert_eq!(had, "tea\ncoffee\n");
    story.until_copied(&old).await;
    assert_eq!(story.known().copy.unwrap().updates, 0);
    story.start(opens()).await;
    story.until_task_opens(3).await;
    assert_eq!(story.in_task(3, "cat node_modules").await, "coffee\n");
    story.world.end().await;
}

/// A script that says at `begun` that it runs, and waits for `goes_on`.
fn waits_to_work(begun: &Path, goes_on: &Path) -> String {
    let (begun, goes_on) = (begun.display(), goes_on.display());
    format!("touch {begun}; until [ -e {goes_on} ]; do sleep 0.1; done; {WORKS}")
}

/// With no computer at all, a phone has a repository worked on and set up. Its
/// app is put away while the copy is made, and keeps it as it is opened next.
#[tokio::test(flavor = "multi_thread")]
async fn a_phone_alone_has_a_repository_set_up() {
    let mut story = Story::on(&[PHONE], &[]).await;
    let gate = tempfile::tempdir().unwrap();
    let (begun, goes_on) = (gate.path().join("begun"), gate.path().join("goes-on"));
    let script = waits_to_work(&begun, &goes_on);
    let steps = [proposes(&script), says_and_ends(OPENED)].concat();
    story.start(steps).await;
    story.until_task_opens(0).await;
    story.until_asked(0, 1).await;
    story.answer(0, 1, SetUpAnswer::Use).await;
    let runs = story.world.until("the script to run", || async {
        begun.exists().then_some(()).ok_or("it does not yet")
    });
    runs.await.unwrap();
    story.world.net.stop_daemon(PHONE).await.unwrap();
    std::fs::write(&goes_on, "").unwrap();
    story.world.net.restart_daemon(PHONE).await.unwrap();
    story.until_copied("").await;

    story.start(opens()).await;
    story.until_task_opens(1).await;
    assert_eq!(story.in_task(1, "cat node_modules").await, "ready\n");
    story.world.end().await;
}

/// Its person says yes and shuts the computer. The machine finishes, and their
/// other computer keeps its disk.
#[tokio::test(flavor = "multi_thread")]
async fn a_copy_is_finished_by_whichever_device_is_on() {
    let mut story = Story::on(&["desk", "laptop"], &[]).await;
    let gate = tempfile::tempdir().unwrap();
    let (begun, goes_on) = (gate.path().join("begun"), gate.path().join("goes-on"));
    let script = waits_to_work(&begun, &goes_on);
    story
        .start([proposes(&script), says_and_ends(OPENED)].concat())
        .await;
    story.until_asked(0, 1).await;
    story.answer(0, 1, SetUpAnswer::Use).await;
    let runs = story.world.until("the script to run", || async {
        begun.exists().then_some(()).ok_or("it does not yet")
    });
    runs.await.unwrap();
    story.world.net.stop_daemon("desk").await.unwrap();
    std::fs::write(&goes_on, "").unwrap();
    let kept = story.world.until("the laptop to keep it", || async {
        let known = story.known_on("laptop");
        known.copy.clone().ok_or(format!("{known:?}"))
    });
    kept.await.unwrap();
    assert_eq!(story.folders().rules().created.len(), 2);
    story.world.net.restart_daemon("desk").await.unwrap();
    story.until_copied("").await;
    story.world.end().await;
}

/// Somebody deleted the copy in the provider's console. The next task finds
/// that out as it starts, sets itself up, and another is made.
#[tokio::test(flavor = "multi_thread")]
async fn a_copy_that_is_gone_is_made_again() {
    let mut story = Story::new(&[(".agents/setup", "echo ready >> node_modules\n")]).await;
    story.start(opens()).await;
    story.until_task_opens(0).await;
    let old = story.until_copied("").await;
    let provider = story.world.ground.provider();
    provider.delete_copy(&CopyRef(old.clone())).await.unwrap();
    story.start(opens()).await;
    story.until_task_opens(1).await;
    assert_eq!(story.in_task(1, "cat node_modules").await, "ready\n");
    story.world.end().await;
}

/// Everywhere on the disk of a real machine that has what is on standard
/// input in it, but for amux's own folder of what a sandbox was given, and
/// what a clean machine's script left running.
#[cfg(feature = "live")]
const LOOKS: &str = r#"what=$(cat)
grep -rlIaF --exclude-dir=proc --exclude-dir=sys --exclude-dir=dev -e "$what" / 2>/dev/null | head
ps -eo args | grep -c '[s]leep 5432' || true"#;

/// Makes a machine from the shop's copy, past amux, and answers what is on it
/// of `secret`.
#[cfg(feature = "live")]
async fn looks_through_copy(world: &World, known: &SharedSetUp, secret: &str) -> String {
    use sandbox_core::provider::{CopyRef, From, MachineName, Power};
    let provider = world.ground.provider();
    let from = From::Copy(CopyRef(known.copy.clone().unwrap().id));
    let Ground::Real(real) = &world.ground else {
        unreachable!("a pretend machine's disk is a folder to look in");
    };
    let name = MachineName::new(&real.mark, &[9; 16], Uuid::new_v4().as_fields().0);
    let size = provider.facts().default_size;
    let made = world.until("a machine of the copy", || async {
        provider.create(&name, &from, size, "").await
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

pub(crate) fn share_file(world: &World, address: &str, path: &str, contents: &str) {
    let file = wire::SharedFile {
        contents: contents.as_bytes().to_vec(),
        ..wire::SharedFile::default()
    };
    let desk = world.net.runtime("desk").unwrap();
    let name = format!("file/{address}//{path}");
    desk.shared().set(&name, file.encode_to_vec()).unwrap();
}

/// How long all the story's machines have been up, looked at every few
/// seconds: what a provider asks money for.
#[cfg(feature = "live")]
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
#[cfg(feature = "live")]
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
PY
echo "whose name Git has: $(git config --get user.name), $(git config --get user.email)"
for made in /work/*/.git; do git --git-dir "$made" log -1 --format='last commit by %an <%ae>'; done"#;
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

/// By hand alone, as it spends its owner's plan: a real Claude is given each
/// of the tasks in a sandbox of its own, one after the other. Whatever setup
/// one proposes is said yes to, and the next starts once that was tried.
#[cfg(feature = "live")]
#[tokio::test(flavor = "multi_thread")]
async fn a_real_claude_sets_a_repository_up() {
    let real = Real::with_real_agents().expect("a provider, for real agents");
    assert!(!real.tasks.is_empty(), "it is given no task");
    let mut story = Story::new(&[]).await;
    let desk = story.world.net.runtime("desk").unwrap();
    let token = real.key("claude");
    let sign_in = wire::SharedSignIn {
        sign_in: Some(wire::shared_sign_in::SignIn::Token(token.clone())),
        ..wire::SharedSignIn::default()
    };
    let sign_in = sign_in.encode_to_vec();
    desk.shared().set("sign-in/claude", sign_in).unwrap();
    // A public one is set up with what anybody has, which is nothing.
    let is_ours = real.repository_key.is_some();
    if is_ours {
        let env = format!("PORT=3000\nSTRIPE_KEY={SECRET}\n");
        share_file(&story.world, &real.repository, ".env", &env);
    }
    let up = awake(&story.world);
    let most = tokio::time::Instant::now() + Duration::from_secs(20 * 60);
    let mut known = SharedSetUp::default();
    'tasks: for (at, words) in real.tasks.iter().enumerate() {
        println!("\n=== task {at}: {words}");
        (story.world.sandbox, story.world.agent) = (Uuid::new_v4(), Uuid::new_v4());
        let (sandbox, agent) = (story.world.sandbox, story.world.agent);
        story.tasks.push((sandbox, agent));
        let mut asked = story
            .world
            .task("does-it", Some(submission(b"the-task", words)));
        asked.repository.clone_from(&real.repository);
        asked.agent.as_mut().unwrap().settings = Some(wire::AgentSettings {
            model: Some("sonnet".into()),
            ..wire::AgentSettings::default()
        });
        let mut service = story.world.service("desk").await;
        let from = std::time::Instant::now();
        let took = |what: &str| println!("{:>5.0} s {what}", from.elapsed().as_secs_f32());
        service.start_task(asked).await.unwrap();
        let mut last = String::new();
        let mut answered = 0;
        loop {
            let row = desk.read_store(move |store| store.agent_by_id(agent.as_bytes()).unwrap());
            let phase = row.await.unwrap().map(|row| row.status.phase());
            let place = story.world.set_up_at(&real.repository);
            let run = desk.shared().read(|list| set_up(list, &place));
            known = run.unwrap_or_default();
            let run = known.run.clone().unwrap_or_default();
            let copying = known.run.is_some() && run.standing() == wire::SetUpStanding::Working;
            let ends = run.said.lines().last().unwrap_or_default();
            let seen = service.subscribe_sandboxes(wire::SubscribeSandboxesRequest {});
            let seen = seen.await.unwrap().into_inner().message().await.unwrap();
            let seen = seen.unwrap_or_default().sandboxes;
            let mut of_it = seen.iter().filter(|it| it.sandbox_id == sandbox.as_bytes());
            let seen = of_it.next().map(|it| (it.step(), it.trouble(), &it.said));
            let now = format!(
                "{phase:?}, shown {seen:?}, copy {:?}, ran {}: {ends}",
                run.standing(),
                run.ran
            );
            if now != last {
                took(&now);
                last = now;
            }
            let held = desk
                .shared()
                .read(|list| node::shared::sandboxes::proposal(list, HostId::from(sandbox)));
            let proposal = held.and_then(|held| held.proposal);
            if let Some(proposal) = proposal.filter(|it| it.number > answered) {
                answered = proposal.number;
                took(&format!("proposed: {}", proposal.summary));
                if let Some(script) = proposal.script {
                    println!(
                        "--- setup\n{}--- resume\n{}---",
                        script.setup, script.resume
                    );
                    story.answer(at, answered, SetUpAnswer::Use).await;
                }
                continue;
            }
            // Its agent hears of one that does not work, and has another turn.
            let telling = run.tells.is_some() && run.standing() == wire::SetUpStanding::Failed;
            // One that asks its person about the task is done with the setup.
            let done = [Some(wire::Phase::Idle), Some(wire::Phase::NeedsYou)].contains(&phase);
            if done && !copying && !telling {
                break;
            }
            if tokio::time::Instant::now() > most {
                took("stopped here: all its tasks together had twenty minutes");
                println!("what it did: {}", did(&story.world, sandbox).await);
                break 'tasks;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        println!("what it did: {}", did(&story.world, sandbox).await);
    }
    let up = *up.lock().unwrap();
    println!(
        "\nits machines were up for {up:.0?} in all, copy: {:?}",
        known.copy
    );
    let secrets = [Some(&*token), is_ours.then_some(SECRET)];
    for secret in secrets.into_iter().flatten() {
        if known.copy.is_none() {
            break;
        }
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

/// By hand alone: how long a copy takes on a new machine, and how long from the
/// last one once a lockfile changed. The pack's shop has a script of its own
/// that installs from the lockfile, and another lockfile on a branch `later`.
#[cfg(feature = "live")]
#[tokio::test(flavor = "multi_thread")]
async fn a_real_copy_is_brought_up_to_date() {
    const MOVES_ON: &str = "git -C /opt/amux-test/origins/acme/shop.git \
        update-ref refs/heads/main refs/heads/later; rm -f /work/shop/.git/amux-fetched";
    const HAS: &str = "cd /work/shop && git log -1 --format=%s && du -sm node_modules | cut -f1 && \
        ls node_modules | wc -l && test -e node_modules/recharts && echo has it || echo has it not";
    Real::with_real_agents().expect("a provider, at its usual size");
    let mut story = Story::new(&[]).await;
    let Ground::Real(real) = story.world.ground.clone() else {
        unreachable!("it was asked for")
    };
    real.pretends(Script {
        steps: opens(),
        ..Script::default()
    });
    let mut old = String::new();
    for what in ["on a new machine", "from the last one", ""] {
        let from = std::time::Instant::now();
        let took = |what: &str| println!("{:>6.1} s {what}", from.elapsed().as_secs_f32());
        println!("\n=== a copy {what}");
        story.world.sandbox = Uuid::new_v4();
        story.world.agent = Uuid::new_v4();
        story.tasks.push((story.world.sandbox, story.world.agent));
        let first = submission(b"open-the-shop-01", "Open the shop.");
        let task = story.world.task("opens", Some(first));
        let mut service = story.world.service("desk").await;
        service.start_task(task).await.unwrap();
        let task = story.tasks.len() - 1;
        let mut opened = false;
        let mut last = String::new();
        let mut began = None;
        loop {
            let known = story.known();
            let run = known.run.clone().unwrap_or_default();
            let copy = known.copy.clone().unwrap_or_default();
            let now = format!(
                "{:?}, from a copy: {}, ran: {}, updates: {}, {}",
                run.standing(),
                !run.from_copy.is_empty(),
                run.ran,
                copy.updates,
                run.said
            );
            if now != last {
                took(&now);
                last = now;
            }
            if run.standing() == wire::SetUpStanding::Working {
                began.get_or_insert_with(std::time::Instant::now);
            }
            if !opened {
                let desk = story.world.net.runtime("desk").unwrap();
                let agent = story.world.agent;
                let row =
                    desk.read_store(move |store| store.agent_by_id(agent.as_bytes()).unwrap());
                let row = row.await.unwrap();
                opened = row.is_some_and(|row| row.status.phase() == wire::Phase::Idle);
                if opened {
                    took("its agent answered");
                    let machine = story.machine_of(task).await;
                    let provider = story.world.ground.provider();
                    let ran = provider.run(&machine, HAS, b"").await.unwrap();
                    println!("{}", String::from_utf8_lossy(&ran.stdout));
                }
            }
            if opened && (what.is_empty() || copy.id != old) {
                if let Some(began) = began {
                    println!("the copy took {:.1} s", began.elapsed().as_secs_f32());
                }
                old = copy.id;
                break;
            }
            assert!(from.elapsed() < Duration::from_secs(900), "{last}");
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        story.until_no_clean_machine().await;
        if what == "on a new machine" {
            real.then_runs(MOVES_ON);
            let mut known = story.known();
            known.run.as_mut().unwrap().began_at_ms -= 2 * 24 * 60 * 60_000;
            let desk = story.world.net.runtime("desk").unwrap();
            let name = story.world.set_up_at(SHOP).name();
            desk.shared().set(&name, known.encode_to_vec()).unwrap();
        }
    }
    story.world.end().await;
}
