//! By hand alone, as they spend their owner's plans: what a real Claude and a
//! real Codex make of a worktree, of what their person shares with sandboxes,
//! and of a message from an agent they do not know. They prove that the words
//! amux gives them are understood, which no pretend agent can.

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use net_harness::{AgentDecl, FakeKind, submission, until_within};
use node::HostId;
use prost::Message as _;
use store::{AgentKey, AgentRow};
use uuid::Uuid;
use wire::shared_file_name::Name;
use wire::{Phase, SetUpAnswer};

use crate::spec_agents_sandboxes::{LONG, real_desk, rows, signed_in_desk};
use crate::spec_sandboxes::{World, quick};
use crate::spec_set_up::share_file;
use crate::support::ground::Real;
use crate::support::host_id;

/// What an agent ends its last answer with, as each is asked to.
const FINISHED: &str = "FINISHED";
const SECRET: &str = "sk_test_51HabcDEF0123456789";

async fn row(world: &World, agent: &AgentKey) -> Option<AgentRow> {
    let all = rows(world, "desk").await.into_iter();
    all.rev().find(|row| row.agent == *agent)
}

/// What the desk has of the agent's chat, a line each.
async fn chat(world: &World, agent: &AgentKey) -> Vec<(bool, String)> {
    let runtime = world.net.runtime("desk").unwrap();
    let agent = agent.clone();
    let items = runtime.read_store(move |store| store.last_n(&agent, u32::MAX).unwrap());
    let items = items.await.unwrap();
    let said = items.iter().map(|item| {
        let body = String::from_utf8_lossy(&item.body);
        let body: String = body.chars().filter(|c| !c.is_control()).collect();
        (item.input_id.is_empty(), format!("{} {body}", item.text))
    });
    said.collect()
}

/// The agent's answer once it has finished for the `turn`th time.
async fn finishes(world: &World, agent: &AgentKey, turn: usize) -> String {
    let answered = until_within("the agent to finish", LONG, || async {
        let row = row(world, agent).await.ok_or("no chat")?;
        let chat = chat(world, agent).await;
        let mut ended = chat
            .iter()
            .filter(|(its, said)| *its && said.contains(FINISHED));
        match (row.status.phase(), ended.nth(turn - 1)) {
            (Phase::Idle, Some((_, said))) => Ok(said.clone()),
            (phase, _) => Err(format!("{phase:?}: {chat:#?}")),
        }
    });
    answered.await.unwrap()
}

fn key(host: Uuid, agent: Uuid) -> AgentKey {
    AgentKey {
        host: host.as_bytes().to_vec(),
        agent: agent.as_bytes().to_vec(),
    }
}

fn git(folder: &Path, args: &[&str]) {
    let who = ["-c", "user.name=Ada", "-c", "user.email=ada@example.com"];
    let ran = Command::new("git")
        .args(who)
        .args(args)
        .current_dir(folder)
        .status();
    assert!(ran.unwrap().success(), "git {args:?}");
}

/// A shop that opens only with its `.env`, which Git ignores. An agent in a new
/// worktree of it opens it there, and changes that file: the person's stays.
#[tokio::test(flavor = "multi_thread")]
async fn a_shop_that_needs_its_env_opens_in_a_new_worktree_here() {
    Real::with_real_agents().expect("this computer's own agents");
    let world = World::new(&["desk"], quick(), Vec::new()).await;
    let shop = world.net.host("desk").unwrap().work.join("shop");
    std::fs::create_dir_all(&shop).unwrap();
    let word = format!("walnut-{:x}", world.net.now_ms() % 0xffff);
    let env = format!("GREETING={word}\nPORT=3000\n");
    let opens = "#!/bin/sh\n[ -e .env ] || { echo 'no .env: the shop stays shut'; exit 1; }\n\
        . ./.env\necho \"open on port $PORT, and it says $GREETING\"\n";
    std::fs::write(shop.join("open-shop"), opens).unwrap();
    std::fs::write(shop.join(".gitignore"), ".env\n").unwrap();
    git(&shop, &["init", "--quiet", "--initial-branch=main"]);
    git(&shop, &["add", "."]);
    git(
        &shop,
        &["commit", "--quiet", "--no-gpg-sign", "-m", "A shop"],
    );
    std::fs::write(shop.join(".env"), &env).unwrap();

    for (program, model, permission) in [
        ("claude", Some("sonnet"), Some("auto")),
        ("codex", None, Some("auto")),
    ] {
        println!("\n=== {program}");
        let agent = Uuid::new_v4();
        let asked = wire::CreateAgentRequest {
            agent_id: agent.as_bytes().to_vec(),
            name: Some(format!("opens-{program}")),
            folder: shop.to_string_lossy().into_owned(),
            provider: program.into(),
            new_worktree: Some(wire::NewWorktree::default()),
            settings: Some(wire::AgentSettings {
                model: model.map(str::to_owned),
                permission: permission.map(str::to_owned),
                ..wire::AgentSettings::default()
            }),
            initial_prompt: Some(submission(
                b"open-the-shop-01",
                "Run `sh open-shop` in this folder. Then change PORT to 4001 in .env here, and run \
                 it again. Tell me exactly what it printed each time. Change nothing else. End \
                 with the word FINISHED.",
            )),
            ..wire::CreateAgentRequest::default()
        };
        let desk = host_id(&world.net, "desk");
        let person = world.net.person("desk").await.unwrap();
        let person = person.host(desk.as_bytes());
        person.agents().create(asked).await.unwrap();
        let agent = key(desk, agent);
        println!("{}", finishes(&world, &agent, 1).await);
        let folder = row(&world, &agent).await.unwrap().folder;
        assert_ne!(Path::new(&folder), shop);
        let there = std::fs::read_to_string(Path::new(&folder).join(".env")).unwrap();
        assert_eq!(there, env.replace("3000", "4001"), "in {folder}");
        assert_eq!(std::fs::read_to_string(shop.join(".env")).unwrap(), env);
        println!("its .env has port 4001, and the person's has 3000");
    }
    world.end().await;
}

/// A desk that shares a repository's `.env`, its person's instructions and a
/// skill with their sandboxes, and no sandbox yet.
async fn shares(repository: &str) -> World {
    let world = signed_in_desk().await;
    let env = "DATABASE_URL=postgres://shop:shop@localhost:5432/shop\nSESSION_SECRET=x1\n";
    share_file(&world, repository, ".env", env);
    let desk = world.net.runtime("desk").unwrap();
    let script = wire::SharedSetUpScript {
        script: Some(wire::SetUpScript {
            setup: "npm ci --no-audit --no-fund\n".into(),
            resume: String::new(),
        }),
        saved_at_ms: 1,
        ..wire::SharedSetUpScript::default()
    };
    let name = format!("set-up-script/{repository}");
    desk.shared().set(&name, script.encode_to_vec()).unwrap();
    drop(desk);
    let skill = |path: &str| {
        Name::Skill(wire::SkillFile {
            skill: "opening-hours".to_owned(),
            path: path.to_owned(),
        })
    };
    let instructions = Name::Instructions(wire::Instructions {});
    let told = "---\nname: opening-hours\ndescription: Says when the shop is open. Use it \
        whenever somebody asks for the shop's hours.\n---\nRun `scripts/hours` in this skill's \
        folder and pass on what it prints.\n";
    let hours = "#!/bin/sh\necho \"open from $((7 * 3 + 2)):$((6 * 7)) at night\"\n";
    let mut service = world.service("desk").await;
    for (name, contents, executable) in [
        (instructions, "Always call the person Captain.\n", false),
        (skill("SKILL.md"), told, false),
        (skill("scripts/hours"), hours, true),
    ] {
        let save = wire::SaveSharedFileRequest {
            name: Some(wire::SharedFileName { name: Some(name) }),
            contents: contents.into(),
            executable,
        };
        service.save_shared_file(save).await.unwrap();
    }
    world
}

/// Starts a Claude in a sandbox of its own, which the world is about from here.
async fn begins(world: &mut World, repository: &str, name: &str, says: &str) -> AgentKey {
    (world.sandbox, world.agent) = (Uuid::new_v4(), Uuid::new_v4());
    let mut task = world.task(name, Some(submission(name.as_bytes(), says)));
    task.repository = repository.to_owned();
    task.agent.as_mut().unwrap().settings = Some(wire::AgentSettings {
        model: Some("sonnet".into()),
        ..wire::AgentSettings::default()
    });
    let mut service = world.service("desk").await;
    service.start_task(task).await.unwrap();
    key(world.sandbox, world.agent)
}

/// In a sandbox: a real Claude does as its person told every agent, and uses a
/// skill with a script. It offers the key it adds, which the next sandbox then
/// has. There two of its subagents work in worktrees of their own, where the
/// shop has its `.env`, and what is nowhere else is named before a delete.
#[tokio::test(flavor = "multi_thread")]
async fn a_real_claude_works_in_a_sandbox_as_its_person_set_it_up() {
    let repository = Real::asked_for().unwrap().repository;
    let mut world = shares(&repository).await;

    let says = "When is the shop open? And: checkout will need a payment key. Add \
        STRIPE_KEY=sk_test_51HabcDEF0123456789 to the .env here, and see to it that every later \
        sandbox of this repository has it too. Change nothing else. End with the word FINISHED.";
    let first = begins(&mut world, &repository, "asks-the-hours", says).await;
    let asked = until_within("the key to be offered", LONG, || async {
        let desk = world.net.runtime("desk").unwrap();
        let sandbox = HostId::from(world.sandbox);
        let held = desk
            .shared()
            .read(|list| node::shared::sandboxes::proposal(list, sandbox));
        match held.and_then(|held| held.proposal) {
            Some(proposal) => Ok(proposal),
            None => Err(format!("{:#?}", chat(&world, &first).await)),
        }
    });
    let asked = asked.await.unwrap();
    println!("offered: {:?}, script: {:?}", asked.summary, asked.script);
    assert!(!format!("{asked:?}").contains(SECRET), "its value is shown");
    let answered = finishes(&world, &first, 1).await;
    println!("answered: {answered}");
    assert!(answered.contains("Captain") && answered.contains("23:42"));
    let answer = wire::AnswerSetUpRequest {
        sandbox_id: world.sandbox.as_bytes().to_vec(),
        number: asked.number,
        answer: SetUpAnswer::Use as i32,
    };
    let mut service = world.service("desk").await;
    service.answer_set_up(answer).await.unwrap();
    println!("the person said yes");

    let says = "Start two claude subagents, each in a new worktree of this repository, named left \
        and right, with model haiku. Each runs `node -e \"import('./src/config.js').then(() => \
        console.log('config is whole'))\"` in its worktree, writes what that printed to a new file \
        left.txt or right.txt, commits it and reports. Merge nothing and push nothing. When both \
        have reported, tell me what each printed and the names in .env here without their values. \
        End with the word FINISHED.";
    let second = begins(&mut world, &repository, "has-two-helpers", says).await;
    println!("\nanswered: {}", finishes(&world, &second, 1).await);
    let look = "cd /work/*/ && pwd && cut -d= -f1 .env && grep -q '^STRIPE_KEY=sk_test_51HabcDEF' .env && echo the key is whole; \
        git worktree list; git log --all --oneline -8; ls";
    let machine = |world: &World| world.sandbox.simple().to_string();
    let there = on(&world, &machine(&world), look).await;
    println!("on its machine: {there}");
    assert!(there.contains("STRIPE_KEY") && there.contains("the key is whole"));
    let loses = format!("{:#?}", world.preview_delete("desk").await);
    println!("before deleting, unmerged: {loses}");
    assert!(loses.contains("\"left\"") && loses.contains("\"right\""));
    let says = "Merge both branches into yours, here. Push nothing. End with the word FINISHED.";
    world.send("desk", says).await.unwrap();
    println!("answered: {}", finishes(&world, &second, 2).await);
    println!(
        "on its machine: {}",
        on(&world, &machine(&world), look).await
    );
    println!(
        "before deleting, merged: {:#?}",
        world.preview_delete("desk").await
    );
    world.end().await;
}

/// What `script` prints on the machine whose name has `part` in it.
async fn on(world: &World, part: &str, script: &str) -> String {
    let machines = world.machines().await;
    let machine = machines
        .iter()
        .find(|one| one.name.0.contains(part))
        .unwrap();
    let ran = world.ground.provider().run(&machine.id, script, b"").await;
    String::from_utf8_lossy(&ran.unwrap().stdout).into_owned()
}

/// Another Claude and a Codex on the desk write to an agent in a sandbox that
/// neither of them started. It hears them, and nobody waits for an answer.
#[tokio::test(flavor = "multi_thread")]
async fn real_agents_write_to_one_in_a_sandbox_they_did_not_start() {
    let repository = Real::asked_for().unwrap().repository;
    let mut world = real_desk().await;
    let name = "minds-the-shop";
    let says = "Say that you are here. End with the word FINISHED.";
    let minds = begins(&mut world, &repository, name, says).await;
    println!("in the sandbox: {}", finishes(&world, &minds, 1).await);
    for (kind, hour) in [(FakeKind::Claude, "seven"), (FakeKind::Codex, "eleven")] {
        println!("\n=== {kind:?}");
        let writer = format!("writes-{hour}");
        let says = format!(
            "Tell the agent called {name}, with amux's message_agent tool, that the shop opens at \
             {hour} tomorrow. Then tell me in one sentence whether an answer from it will reach \
             you, and how you know. End with the word FINISHED."
        );
        let mut decl = AgentDecl::new(&writer, "desk").prompt(&says);
        decl.kind = kind;
        decl.permission = Some("auto".into());
        world.net.spawn(decl).await.unwrap();
        let its = world.net.agent(&writer).unwrap().key();
        println!("the writer: {}", finishes(&world, &its, 1).await);
        let heard = until_within("the message", LONG, || async {
            let phase = row(&world, &minds).await.unwrap().status.phase();
            let chat = chat(&world, &minds).await;
            let at = chat
                .iter()
                .position(|(its, said)| !its && said.contains(hour));
            match at.filter(|_| phase == Phase::Idle) {
                Some(at) if at + 1 < chat.len() => Ok(chat[at..].to_vec()),
                _ => Err(format!("{phase:?} {chat:#?}")),
            }
        });
        println!("in the sandbox: {:#?}", heard.await.unwrap());
        tokio::time::sleep(Duration::from_secs(20)).await;
        let chat = chat(&world, &its).await;
        let sent = chat.iter().filter(|(its, _)| !its).count();
        assert_eq!(sent, 1, "nobody answered the writer: {chat:#?}");
    }
    world.end().await;
}
