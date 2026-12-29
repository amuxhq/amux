//! A person's day with sandboxes, from connecting a provider to deleting
//! everything, on whichever provider it is asked for (docs/SANDBOXES.md). By
//! hand alone: it takes a night, its machines cost their owner money, and it
//! spends their Claude plan.
//!
//! It asserts nothing. Each step is tried whatever became of the one before,
//! and what a person would have seen, when, is left in a folder for somebody
//! who was not there: `steps.json`, `story.txt`, the chats and what the
//! provider said of its machines.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::ops::AsyncFnOnce;
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::{FutureExt as _, StreamExt as _};
use net_harness::submission;
use prost::Message as _;
use provider_fakes::script::Script;
use provider_fakes::sign_in::NEW_GITHUB_TOKEN;
use sandbox_core::provider::{Machine, Power};
use serde_json::{Value, json};
use support::ground::{Ground, Real};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::sync::mpsc;
use uuid::Uuid;
use wire::connect_sandbox_provider_request::Step as Asks;
use wire::connect_sandbox_provider_response::Event as Says;
use wire::{Filing, Phase, SandboxPower, SandboxProviderKind as Kind};

use crate::spec_agents_sandboxes::{heard, lead, opens_after, starts};
use crate::spec_sandboxes::{PHONE, SHOP, World, many_turns, quick};
use crate::support;

const DESK: &str = "desk";
/// How long the phone's app goes on after it is put away, at most.
const PHONE_GOES_ON: Duration = Duration::from_secs(25);
/// The branch the test's repository has a pull request from.
const PULL_REQUEST: u32 = 1;

// --- the record ----------------------------------------------------------------

/// What came of a step. A slow one that a person would notice has a fault.
struct Tried {
    number: u32,
    title: &'static str,
    began: jiff::Timestamp,
    from: Instant,
    took: Option<Duration>,
    seen: Vec<(jiff::Timestamp, f32, String)>,
    faults: Vec<String>,
    /// Why it was not run, or did not get to its end.
    stopped: Option<String>,
    not_run: bool,
}

impl Tried {
    fn verdict(&self) -> &'static str {
        match () {
            () if self.not_run => "not run",
            () if self.stopped.is_some() => "did not work",
            () if self.took.is_none() => "under way",
            () if !self.faults.is_empty() => "worked, with a fault",
            () => "worked",
        }
    }
}

struct Record {
    folder: PathBuf,
    provider: String,
    steps: Vec<Tried>,
    /// What must be in no file of it.
    secrets: Vec<String>,
}

impl Record {
    fn now(&mut self) -> &mut Tried {
        self.steps.last_mut().expect("a step is under way")
    }

    fn sees(&mut self, what: impl Into<String>) {
        let what = self.clean(&what.into());
        let step = self.now();
        let after = step.from.elapsed().as_secs_f32();
        println!("  {after:>7.1} s  {what}");
        step.seen.push((jiff::Timestamp::now(), after, what));
        self.write();
    }

    fn fault(&mut self, what: impl Into<String>) {
        let what = self.clean(&what.into());
        self.sees(format!("FAULT: {what}"));
        self.now().faults.push(what);
        self.write();
    }

    fn clean(&self, text: &str) -> String {
        let hide = |text: String, secret: &String| text.replace(&**secret, "<secret>");
        self.secrets.iter().fold(text.to_owned(), hide)
    }

    fn write(&self) {
        let of = |step: &Tried| {
            json!({
                "step": step.number,
                "title": step.title,
                "verdict": step.verdict(),
                "began": step.began.to_string(),
                "ended": step.took.map(|took| (step.began + took).to_string()),
                "seconds": step.took.map(|took| took.as_secs_f32()),
                "faults": step.faults,
                "stopped": step.stopped,
                "seen": step.seen.iter().map(|(at, after, what)| {
                    json!({"at": at.to_string(), "after_seconds": after, "what": what})
                }).collect::<Vec<_>>(),
            })
        };
        let all: Vec<Value> = self.steps.iter().map(of).collect();
        let all = json!({"provider": self.provider, "steps": all});
        self.keep("steps.json", &serde_json::to_string_pretty(&all).unwrap());
        let mut story = format!("A person's day with sandboxes on {}\n", self.provider);
        for step in &self.steps {
            let (number, title) = (step.number, step.title);
            let (began, verdict) = (step.began, step.verdict());
            let _ = write!(
                story,
                "\n{number}. {title}\n   {verdict}; began {began:.0}\n"
            );
            for (_, after, what) in &step.seen {
                let what = what.replace('\n', "\n              ");
                let _ = writeln!(story, "   {after:>7.1} s  {what}");
            }
            if let Some(why) = &step.stopped {
                let _ = writeln!(story, "   stopped: {why}");
            }
        }
        self.keep("story.txt", &story);
    }

    fn keep(&self, name: &str, text: &str) {
        std::fs::write(self.folder.join(name), self.clean(text)).expect("the record is kept");
    }
}

// --- the day -------------------------------------------------------------------

#[derive(Clone, Debug)]
struct Chat {
    name: String,
    sandbox: Uuid,
    agent: Uuid,
}

/// What a device shows of a chat in a sandbox.
#[derive(Clone, Debug, Default, PartialEq)]
struct Shown {
    phase: Option<Phase>,
    power: SandboxPower,
    step: wire::SandboxStep,
    trouble: wire::SandboxTrouble,
    said: String,
    proposal: Option<u32>,
    replies: usize,
    last: String,
}

impl Shown {
    fn words(&self) -> String {
        let of = |word: String| word.split('_').next_back().unwrap_or_default().to_owned();
        let mut words = match self.phase {
            None => "not in the list".to_owned(),
            Some(phase) => format!("{phase:?}"),
        };
        let _ = write!(words, ", its sandbox {}", of(format!("{:?}", self.power)));
        if self.step != wire::SandboxStep::Unspecified {
            let _ = write!(words, " ({:?})", self.step);
        }
        if self.trouble != wire::SandboxTrouble::Unspecified {
            let _ = write!(words, ", trouble {:?}", self.trouble);
        }
        if !self.said.is_empty() {
            let _ = write!(words, ", saying {:?}", self.said);
        }
        if self.proposal.is_some() {
            words.push_str(", asks whether to set new sandboxes up so");
        }
        if self.replies > 0 {
            let _ = write!(
                words,
                "; {} from its agent, last {:?}",
                self.replies, self.last
            );
        }
        words
    }

    fn rests(&self) -> bool {
        matches!(self.phase, Some(Phase::Idle | Phase::NeedsYou))
    }
}

/// How long each machine has been up, by its name: what its provider asks
/// money for.
type Up = Arc<Mutex<BTreeMap<String, Duration>>>;

struct Day {
    world: World,
    real: Option<Real>,
    record: Record,
    /// The repository with a database.
    repository: String,
    /// What the run's agents, and so its branches, are named with.
    named: String,
    first: Option<Chat>,
    ten: Vec<Chat>,
    settled: Option<(Instant, Chat, PathBuf, wire::Agent)>,
    /// When what the night is for was left alone.
    asleep_since: Option<Instant>,
    /// All of a chat, before it was left for the night.
    before: Vec<Item>,
    pushed: Vec<String>,
    up: Up,
}

type Step = Result<(), String>;

/// What one entry of a chat is known by, and what it says.
type Item = (Vec<u8>, String, Vec<u8>);

fn words(error: impl std::fmt::Display) -> String {
    error.to_string()
}

impl Day {
    /// Tries one step, whatever comes of it.
    async fn tries(
        &mut self,
        number: u32,
        title: &'static str,
        step: impl AsyncFnOnce(&mut Self) -> Step,
    ) {
        let only = self.real.as_ref().map_or(&[][..], |real| &real.only);
        if !only.is_empty() && !only.contains(&number) {
            return;
        }
        println!("\n{number}. {title}");
        self.record.steps.push(Tried {
            number,
            title,
            began: jiff::Timestamp::now(),
            from: Instant::now(),
            took: None,
            seen: Vec::new(),
            faults: Vec::new(),
            stopped: None,
            not_run: false,
        });
        let ended = AssertUnwindSafe(step(self)).catch_unwind().await;
        let ended = ended.unwrap_or_else(|panic| {
            let text = panic.downcast_ref::<String>().cloned();
            let text = text.or_else(|| panic.downcast_ref::<&str>().map(|text| (*text).to_owned()));
            Err(text.unwrap_or_else(|| "it panicked".to_owned()))
        });
        let stopped = ended.err().map(|why| self.record.clean(&why));
        let step = self.record.now();
        step.took = Some(step.from.elapsed());
        step.stopped = stopped;
        println!("  {}: {:?}", step.verdict(), step.stopped);
        self.record.write();
        self.keep_chats().await;
    }

    /// How long something may take: a pretend machine is hurried.
    fn within(&self, secs: u64) -> Duration {
        Duration::from_secs(match self.real {
            Some(_) => secs,
            None => secs.min(30),
        })
    }

    fn not_run(&mut self, why: &str) -> Step {
        self.record.now().not_run = true;
        Err(why.to_owned())
    }

    async fn shown(&self, device: &str, chat: &Chat) -> Result<Shown, String> {
        let runtime = self.world.net.runtime(device).map_err(words)?;
        let key = store::AgentKey {
            host: chat.sandbox.as_bytes().to_vec(),
            agent: chat.agent.as_bytes().to_vec(),
        };
        let (row, items) = runtime
            .read_store(move |store| {
                let row = store.agent_by_id(&key.agent).unwrap();
                (row, store.last_n(&key, u32::MAX).unwrap_or_default())
            })
            .await
            .map_err(words)?;
        drop(runtime);
        let mut service = self.world.service(device).await;
        let asked = wire::SubscribeSandboxesRequest {};
        let said = service.subscribe_sandboxes(asked).await.map_err(words)?;
        let said = said.into_inner().message().await.map_err(words)?;
        let all = said.unwrap_or_default().sandboxes;
        let one = all
            .iter()
            .find(|one| one.sandbox_id == chat.sandbox.as_bytes());
        let mut replies = items.iter().filter(|item| {
            item.input_id.is_empty()
                && !item.text.trim().is_empty()
                && !item.from_person
                && wire::ClaudeItem::decode(&*item.body).is_ok_and(|item| {
                    matches!(item.kind, Some(wire::claude_item::Kind::Message(_)))
                })
        });
        let last = replies.next_back().map(|item| item.text.clone());
        Ok(Shown {
            phase: row.map(|row| row.status.phase()),
            power: one.map(wire::SandboxStatus::power).unwrap_or_default(),
            step: one.map(wire::SandboxStatus::step).unwrap_or_default(),
            trouble: one.map(wire::SandboxStatus::trouble).unwrap_or_default(),
            said: one.map(|one| one.said.clone()).unwrap_or_default(),
            proposal: one.and_then(|one| Some(one.proposal.as_ref()?.number)),
            replies: replies.count() + usize::from(last.is_some()),
            last: last.unwrap_or_default().chars().take(300).collect(),
        })
    }

    /// Notes what `device` shows of `chats` as it changes, until `enough` is
    /// true of each. Those it never was are named.
    async fn follows(
        &mut self,
        device: &str,
        chats: &[Chat],
        within: Duration,
        enough: impl Fn(&Shown) -> bool,
    ) -> Result<Vec<Shown>, String> {
        let until = Instant::now() + within;
        let mut last: Vec<Shown> = vec![Shown::default(); chats.len()];
        loop {
            let mut waits = Vec::new();
            for (chat, last) in chats.iter().zip(&mut last) {
                let now = self.shown(device, chat).await?;
                if now != *last {
                    let words = now.words();
                    self.record
                        .sees(format!("{device}, {}: {words}", chat.name));
                    *last = now;
                }
                if !enough(last) {
                    waits.push(chat.name.clone());
                }
            }
            if waits.is_empty() {
                return Ok(last);
            }
            if Instant::now() > until {
                return Err(format!(
                    "after {within:?} still waiting on {}",
                    waits.join(", ")
                ));
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    /// Sends a message, and says why where it is not taken.
    async fn sends(&self, device: &str, says: &str) -> Step {
        let answer = self.world.sends(device, says).await.map_err(words)?;
        match answer.of {
            Some(wire::send_input_response::Of::Accepted(_)) => Ok(()),
            refused => Err(format!("{refused:?}")),
        }
    }

    async fn is_stopped(&self, device: &str, agent: &[u8]) -> Result<bool, String> {
        let runtime = self.world.net.runtime(device).map_err(words)?;
        let agent = agent.to_vec();
        let row = runtime.read_store(move |store| store.agent_by_id(&agent).unwrap());
        let row = row.await.map_err(words)?.ok_or("its row is gone")?;
        Ok(row.lifecycle == wire::Lifecycle::Exited as i32)
    }

    async fn machine_of(&self, chat: &Chat) -> Result<Machine, String> {
        let id = chat.sandbox.simple().to_string();
        let listing = self.world.ground.provider().list().await.map_err(words)?;
        let mut machines = listing.machines.into_iter();
        let found = machines.find(|machine| machine.name.0.contains(&id));
        found.ok_or_else(|| format!("the provider has no machine for {}", chat.name))
    }

    /// What `script` prints on the chat's machine, asked of the provider.
    async fn on(&self, chat: &Chat, script: &str) -> Result<String, String> {
        let machine = self.machine_of(chat).await?;
        let ran = self.world.ground.provider();
        let ran = ran.run(&machine.id, script, b"").await.map_err(words)?;
        let failed = String::from_utf8_lossy(&ran.stderr).into_owned();
        match ran.exit_code {
            0 => Ok(String::from_utf8_lossy(&ran.stdout).trim().to_owned()),
            code => Err(format!("{script:?} ended with {code}: {failed}")),
        }
    }

    /// What the provider itself says of all the run's machines.
    async fn provider_says(&mut self, when: &str) {
        let said = match self.world.ground.provider().list().await {
            Ok(listing) => {
                let mut said = format!(
                    "{} machines, {} copies",
                    listing.machines.len(),
                    listing.copies.len()
                );
                for machine in &listing.machines {
                    let _ = write!(said, "\n{} {}", machine.name, machine.said);
                }
                for copy in &listing.copies {
                    let _ = write!(said, "\na copy, {}", copy.name.0);
                }
                said
            }
            Err(error) => format!("it does not answer: {error}"),
        };
        self.record
            .sees(format!("the provider's own list, {when}: {said}"));
    }

    fn task(&self, chat: &Chat, says: &str) -> wire::StartTaskRequest {
        wire::StartTaskRequest {
            sandbox_id: chat.sandbox.as_bytes().to_vec(),
            repository: self.repository.clone(),
            agent: Some(wire::CreateAgentRequest {
                agent_id: chat.agent.as_bytes().to_vec(),
                name: Some(chat.name.clone()),
                provider: "claude".into(),
                initial_prompt: Some(submission(Uuid::new_v4().as_bytes(), says)),
                settings: self.real.is_some().then(|| wire::AgentSettings {
                    model: Some("sonnet".into()),
                    ..wire::AgentSettings::default()
                }),
                ..wire::CreateAgentRequest::default()
            }),
            ..wire::StartTaskRequest::default()
        }
    }

    fn new_chat(&self, what: &str) -> Chat {
        Chat {
            name: format!("{}-{what}", self.named),
            sandbox: Uuid::new_v4(),
            agent: Uuid::new_v4(),
        }
    }

    fn looks_at(&mut self, chat: &Chat) {
        (self.world.sandbox, self.world.agent) = (chat.sandbox, chat.agent);
    }

    /// Types to `chat` on `device` as a person does: it is wanted awake from
    /// the first letter, and sent four seconds later.
    async fn types(&mut self, device: &str, chat: &Chat, says: &str) -> Step {
        let replies = self.shown(device, chat).await?.replies;
        let first = Instant::now();
        let mut service = self.world.service(device).await;
        let wants = wire::WantAwakeRequest {
            sandbox_id: chat.sandbox.as_bytes().to_vec(),
        };
        let wants = service.want_awake(wants).await.map_err(words)?;
        self.record
            .sees(format!("{device}: the first letter of {says:?}"));
        let awake = async {
            let mut wants = wants.into_inner();
            while let Ok(Some(now)) = wants.message().await {
                if now.power() == SandboxPower::Awake {
                    return (first.elapsed(), wants);
                }
            }
            std::future::pending().await
        };
        self.looks_at(chat);
        let stopped = self.is_stopped(device, chat.agent.as_bytes()).await?;
        let person = self.world.net.person(device).await.map_err(words)?;
        let address = self.world.chat();
        let sends = async {
            tokio::time::sleep(Duration::from_secs(4)).await;
            let sent = match stopped {
                true => Err("Exited".to_owned()),
                false => self.sends(device, says).await,
            };
            let mut refused = false;
            if let Err(why) = sent {
                if !why.contains("Exited") {
                    return Err(why);
                }
                refused = !stopped;
                // The app starts one that was settled, or that it was just
                // told has ended, with the message.
                let first = submission(Uuid::new_v4().as_bytes(), says);
                let resumed = person.agent(&address).resume(Some(first)).await;
                resumed.map_err(words)?;
            }
            Ok::<_, String>((first.elapsed(), refused))
        };
        let pressed = first + Duration::from_secs(4);
        let within = self.world.ground.patience();
        let both = tokio::time::timeout(within, async { tokio::join!(awake, sends) });
        let ((woke, _wanted), sent) = both.await.map_err(|_| "it never woke".to_owned())?;
        let (sent, refused) = sent?;
        if refused {
            self.record.fault(
                "the first press was refused, as its agent had ended with the machine's amux; a \
                 second one started it again",
            );
        }
        self.record.sees(format!(
            "awake {:.1} s after the first letter; the message was taken after {:.1} s",
            woke.as_secs_f32(),
            sent.as_secs_f32()
        ));
        let chats = [chat.clone()];
        let works = |now: &Shown| now.phase == Some(Phase::Working) || now.replies > replies;
        self.follows(device, &chats, within, works).await?;
        let working = first.elapsed();
        if working > Duration::from_secs(6) {
            let took = working.as_secs_f32();
            self.record
                .fault(format!("Working only {took:.1} s after the first letter"));
        }
        let answered = |now: &Shown| now.replies > replies && now.rests();
        self.follows(device, &chats, self.within(300), answered)
            .await?;
        self.record.sees(format!(
            "Working {:.1} s after the first letter; the whole answer {:.1} s after sending",
            working.as_secs_f32(),
            pressed.elapsed().as_secs_f32()
        ));
        Ok(())
    }

    /// Everything `device` has of `chat`, by the chat's own id.
    async fn items(&self, device: &str, chat: &Chat) -> Result<Vec<Item>, String> {
        let runtime = self.world.net.runtime(device).map_err(words)?;
        let key = store::AgentKey {
            host: chat.sandbox.as_bytes().to_vec(),
            agent: chat.agent.as_bytes().to_vec(),
        };
        let items = runtime.read_store(move |store| store.last_n(&key, u32::MAX));
        let items = items.await.map_err(words)?.map_err(words)?;
        Ok(items
            .into_iter()
            .filter(|item| !item.text.trim().is_empty())
            .map(|item| {
                (
                    item.key.clone().into(),
                    item.text.clone(),
                    item.body.to_vec(),
                )
            })
            .collect())
    }

    /// Notes whether both devices have all that was in `chat` before, and the
    /// same after it.
    async fn compares(&mut self, chat: &Chat) -> Step {
        let before = self.before.clone();
        let from = Instant::now();
        loop {
            let (phone, desk) = (
                self.items(PHONE, chat).await?,
                self.items(DESK, chat).await?,
            );
            let has = |all: &[Item]| before.iter().filter(|item| all.contains(item)).count();
            let is_whole = |all: &[Item]| has(all) == before.len();
            let agree = is_whole(&phone) && is_whole(&desk) && phone == desk;
            if agree || from.elapsed() > Duration::from_secs(30) {
                let said = format!(
                    "of the {} entries from before, the phone has {} and the desk {}; now they \
                     have {} and {}, {} after {:.1} s",
                    before.len(),
                    has(&phone),
                    has(&desk),
                    phone.len(),
                    desk.len(),
                    if phone == desk {
                        "the same"
                    } else {
                        "not the same"
                    },
                    from.elapsed().as_secs_f32()
                );
                match agree && !before.is_empty() {
                    true => self.record.sees(said),
                    false => self.record.fault(said),
                }
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }

    /// Sleep Now, and until it does.
    async fn sleeps(&mut self, chat: &Chat) -> Step {
        let sandbox_id = chat.sandbox.as_bytes().to_vec();
        let mut service = self.world.service(DESK).await;
        let asked = service.sleep_now(wire::SleepNowRequest { sandbox_id });
        asked.await.map_err(words)?;
        let asleep = |now: &Shown| now.power == SandboxPower::Asleep;
        let chats = [chat.clone()];
        self.follows(DESK, &chats, self.within(300), asleep).await?;
        Ok(())
    }

    /// Puts the phone away as its app does: it goes on for a while where a
    /// sandbox it started has yet to be handed its work, closes its links,
    /// and is frozen. A frozen app does nothing, so here it is ended, and
    /// opened again in [`Self::unlocks`].
    async fn locks(&mut self) -> Step {
        let phone = self.world.net.runtime(PHONE).map_err(words)?;
        let mut went_on = Duration::ZERO;
        const LOOK: Duration = Duration::from_millis(250);
        while phone.starts_a_sandbox() && went_on < PHONE_GOES_ON {
            tokio::time::sleep(LOOK).await;
            // What only a test has a machine do is not held against it.
            if !matches!(&self.world.ground, Ground::Real(real) if real.is_stocking()) {
                went_on += LOOK;
            }
        }
        let left = phone.starts_a_sandbox();
        let went_on = went_on.as_secs_f32();
        self.record.sees(format!(
            "the phone is locked, and its app goes on for {went_on:.1} s"
        ));
        if left {
            self.record.fault(
                "the phone was frozen before the sandbox had its task: nothing more happens \
                 until its app is opened",
            );
        }
        let edge = self.world.net.edge(PHONE).map_err(words)?;
        edge.suspend().await;
        phone.checkpoint().await?;
        drop((edge, phone));
        self.world.net.kill_daemon(PHONE).await.map_err(words)?;
        Ok(())
    }

    async fn unlocks(&mut self) -> Step {
        self.world.net.restart_daemon(PHONE).await.map_err(words)?;
        self.record.sees("the phone's app is opened again");
        Ok(())
    }

    /// Keeps every message of the chats, as the desk or else the phone has it.
    async fn keep_chats(&mut self) {
        let mut said = String::new();
        let chats: Vec<Chat> = self.first.iter().chain(&self.ten).cloned().collect();
        for chat in chats {
            let device = match self.world.net.is_up(DESK) {
                true => DESK,
                false => PHONE,
            };
            let Ok(runtime) = self.world.net.runtime(device) else {
                return;
            };
            let key = store::AgentKey {
                host: chat.sandbox.as_bytes().to_vec(),
                agent: chat.agent.as_bytes().to_vec(),
            };
            let items =
                runtime.read_store(move |store| store.last_n(&key, u32::MAX).unwrap_or_default());
            let _ = write!(said, "\n==== {}\n", chat.name);
            for item in items.await.unwrap_or_default() {
                let who = if item.from_person { "person" } else { "agent" };
                let body: String = String::from_utf8_lossy(&item.body)
                    .chars()
                    .take(400)
                    .collect();
                let body = body.escape_debug();
                let _ = match item.text.trim().is_empty() {
                    true => writeln!(said, "[{:?}] {body}", item.kind),
                    false => writeln!(said, "{who}: {}", item.text.trim()),
                };
            }
        }
        if !said.is_empty() {
            self.record.keep("chats.txt", &said);
        }
        let up = self.up.lock().unwrap().clone();
        let up: BTreeMap<_, _> = up.iter().map(|(name, up)| (name, up.as_secs())).collect();
        self.record.keep(
            "up-seconds.json",
            &serde_json::to_string_pretty(&up).unwrap(),
        );
    }

    /// The agents of the sandboxes started from now on, by one of these
    /// names, play `steps`.
    fn pretends(&self, names: &[String], steps: Vec<provider_fakes::script::Step>) {
        let script = Script {
            steps,
            ..Script::default()
        };
        if let Ground::Real(real) = &self.world.ground {
            real.pretends(script);
        } else {
            for name in names {
                self.world.net.script_named(name, &script).unwrap();
            }
        }
    }
}

/// Counts how long each machine is up: often while any is, and seldom while
/// all sleep.
fn counts(world: &World) -> Up {
    let provider = world.ground.provider();
    let up = Up::default();
    let told = Arc::downgrade(&up);
    tokio::spawn(async move {
        let mut looked = Instant::now();
        while let Some(up) = told.upgrade() {
            let since = std::mem::replace(&mut looked, Instant::now()).elapsed();
            let mut any = false;
            if let Ok(listing) = provider.list().await {
                for machine in listing.machines {
                    let mut up = up.lock().unwrap();
                    let up = up.entry(machine.name.0).or_default();
                    if machine.power != Power::Asleep {
                        *up += since;
                        any = true;
                    }
                }
            }
            drop(up);
            tokio::time::sleep(Duration::from_secs(if any { 5 } else { 30 })).await;
        }
    });
    up
}

// --- the steps -----------------------------------------------------------------

/// The key pasted on the phone, wrong at first, and what the desk hears.
async fn connects(day: &mut Day) -> Step {
    let phone = day.world.net.runtime(PHONE).map_err(words)?;
    let set = format!("sandbox-provider/{}", day.world.account);
    phone
        .shared()
        .delete(&set)
        .map_err(|error| error.to_string())?;
    let (kind, key) = match &day.real {
        None => (Kind::Boat, "key".to_owned()),
        Some(real) => {
            let kind = match &*real.provider {
                "e2b" => Kind::E2b,
                "sprites" => Kind::Sprites,
                "boat" => Kind::Boat,
                _ => return day.not_run("a server is connected by pairing with it, not by a key"),
            };
            (kind, real.provider_key())
        }
    };
    let mut service = day.world.service(PHONE).await;
    let (steps, mut asked) = mpsc::channel(4);
    let step = |step| wire::ConnectSandboxProviderRequest { step: Some(step) };
    steps.try_send(step(Asks::Kind(kind as i32))).unwrap();
    let asked = futures_util::stream::poll_fn(move |cx| asked.poll_recv(cx));
    let said = service
        .connect_sandbox_provider(asked)
        .await
        .map_err(words)?;
    let mut said = said.into_inner();
    let mut next = async || {
        let said = said.message().await.map_err(words)?;
        said.and_then(|said| said.event)
            .ok_or("it ended".to_owned())
    };
    match next().await? {
        Says::KeyPage(page) => day.record.sees(format!("the phone: make a key on {page}")),
        other => return Err(format!("{other:?} and no page")),
    }
    let mut keys = vec![key];
    if day.real.is_some() {
        keys.insert(0, "not-a-key-0000".to_owned());
    }
    let mut connected = None;
    for key in keys {
        let from = Instant::now();
        steps.send(step(Asks::Key(key))).await.map_err(words)?;
        let answered = next().await?;
        let took = from.elapsed().as_secs_f32();
        match answered {
            Says::Refused(why) => day
                .record
                .sees(format!("a wrong key is refused after {took:.1} s: {why}")),
            Says::SandboxProviderId(id) => {
                day.record
                    .sees(format!("the right one is taken after {took:.1} s"));
                connected = Uuid::from_slice(&id).ok();
            }
            Says::KeyPage(_) => return Err("it asks for a key twice".into()),
        }
    }
    let id = connected.ok_or("no account was connected")?;
    // The machines of a test are named so that nobody takes them for theirs.
    let name = format!("sandbox-provider/{id}");
    let held = phone
        .shared()
        .read(|list| list.get(&name).map(<[u8]>::to_vec));
    let held = held.ok_or("the account is not in the list")?;
    let mut account = wire::SharedSandboxProvider::decode(&*held).map_err(words)?;
    account.mark = day.world.ground.mark();
    let account = account.encode_to_vec();
    phone
        .shared()
        .set(&name, account.clone())
        .map_err(|error| error.to_string())?;
    day.world.account = id;
    drop(phone);
    let from = Instant::now();
    loop {
        let desk = day.world.net.runtime(DESK).map_err(words)?;
        if desk
            .shared()
            .read(|list| list.get(&name) == Some(&*account))
        {
            break;
        }
        if from.elapsed() > Duration::from_secs(60) {
            return Err("the desk never heard of the account".into());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let took = from.elapsed().as_secs_f32();
    day.record
        .sees(format!("the desk has the account {took:.1} s later"));
    day.record.sees(
        "not tried here: the half-written message, which the app keeps and no device's service",
    );
    day.provider_says("before anything is made").await;
    Ok(())
}

/// With the desk off and the phone locked straight after Start.
async fn starts_and_locks(day: &mut Day) -> Step {
    day.world.net.stop_daemon(DESK).await.map_err(words)?;
    day.record.sees("the desk is off");
    let chat = day.new_chat("first");
    let says = match &day.real {
        Some(real) => real.tasks.first().cloned().unwrap_or_default(),
        None => "Open the shop.".to_owned(),
    };
    let asked = day.task(&chat, &says);
    day.first = Some(chat.clone());
    let mut service = day.world.service(PHONE).await;
    let from = Instant::now();
    service.start_task(asked).await.map_err(words)?;
    drop(service);
    let took = from.elapsed().as_secs_f32();
    day.record.sees(format!(
        "the phone: Start, and the chat is open {took:.1} s later: {says:?}"
    ));
    day.locks().await?;
    let away = match day.real.is_some() {
        true => Duration::from_secs(240),
        false => Duration::from_secs(5),
    };
    tokio::time::sleep(away).await;
    match day.machine_of(&chat).await {
        Ok(machine) => day.record.sees(format!(
            "with every device off for {away:?}, the provider says its machine is {}",
            machine.said
        )),
        Err(why) => day.record.fault(why),
    }
    day.unlocks().await?;
    let opened = Instant::now();
    let chats = [chat.clone()];
    let within = day.within(900);
    let now = day
        .follows(PHONE, &chats, within, |now| {
            now.replies > 0 && (now.rests() || now.proposal.is_some())
        })
        .await?;
    let took = opened.elapsed().as_secs_f32();
    if took > 15.0 {
        day.record.sees(format!(
            "its work was done {took:.0} s after the phone was opened"
        ));
    }
    if let Some(number) = now[0].proposal {
        let answer = wire::AnswerSetUpRequest {
            sandbox_id: chat.sandbox.as_bytes().to_vec(),
            number,
            answer: wire::SetUpAnswer::Use as i32,
        };
        let mut service = day.world.service(PHONE).await;
        service.answer_set_up(answer).await.map_err(words)?;
        day.record.sees("the phone: Use for New Sandboxes");
        day.follows(PHONE, &chats, within, Shown::rests).await?;
        let from = Instant::now();
        loop {
            let phone = day.world.net.runtime(PHONE).map_err(words)?;
            let at = day.world.set_up_at(&day.repository);
            let known = phone
                .shared()
                .read(|list| node::shared::sandboxes::set_up(list, &at));
            let known = known.unwrap_or_default();
            let run = known.run.clone().unwrap_or_default();
            if known.copy.is_some() {
                let took = from.elapsed().as_secs_f32();
                day.record.sees(format!(
                    "new sandboxes start ready, {took:.0} s after the yes"
                ));
                break;
            }
            if run.standing() == wire::SetUpStanding::Failed || from.elapsed() > within {
                let said = format!("no copy was made: {:?} {}", run.standing(), run.said);
                day.record.fault(said);
                break;
            }
            drop(phone);
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }
    let by = "cd \"${PRETEND_MACHINE:-}\"/work/*/; \
              echo $(git config user.name) \"<$(git config user.email)>\"";
    match day.on(&chat, by).await {
        Ok(by) => day.record.sees(format!("its commits are by {by}")),
        Err(why) => day.record.sees(format!("its Git was not asked: {why}")),
    }
    day.world.net.restart_daemon(DESK).await.map_err(words)?;
    day.record.sees("the desk is on again");
    day.follows(DESK, &chats, day.within(60), |now| now.replies > 0)
        .await?;
    Ok(())
}

/// Puts each sandbox that is done to sleep, as a chat that waits for a place
/// offers, until every one of `chats` has been answered.
async fn makes_room(day: &mut Day, chats: &[Chat]) -> Step {
    const LOOKS: u32 = 240;
    let mut service = day.world.service(DESK).await;
    let all: Vec<Chat> = day.first.iter().chain(chats).cloned().collect();
    for _ in 0..LOOKS {
        let mut waiting = 0;
        for chat in &all {
            let now = day.shown(DESK, chat).await?;
            if now.replies == 0 {
                waiting += 1;
            } else if now.power == SandboxPower::Awake && now.phase == Some(Phase::Idle) {
                let sandbox_id = chat.sandbox.as_bytes().to_vec();
                let slept = service
                    .sleep_now(wire::SleepNowRequest { sandbox_id })
                    .await;
                let said = slept.map_or_else(|why| why.message().to_owned(), |_| "asleep".into());
                day.record.sees(format!("{}: Sleep Now, {said}", chat.name));
            }
        }
        if waiting == 0 {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_secs(5)).await;
    }
    Err("some never got a place".into())
}

async fn starts_ten(day: &mut Day) -> Step {
    day.pretends(&[], many_turns());
    let more = day.real.as_ref().and_then(|real| real.more);
    let chats: Vec<Chat> = (1..=more.unwrap_or(10))
        .map(|at| day.new_chat(&at.to_string()))
        .collect();
    let mut service = day.world.service(DESK).await;
    for (at, chat) in chats.iter().enumerate() {
        let mut asked = day.task(chat, "Say that you are there.");
        if at + 1 == chats.len() {
            let from = wire::start_from::At::PullRequest(PULL_REQUEST);
            asked.start_from = Some(wire::StartFrom { at: Some(from) });
        }
        if more.is_some() {
            let last = match at {
                0 => day.first.clone(),
                at => Some(chats[at - 1].clone()),
            };
            if let Some(last) = last {
                day.sleeps(&last).await?;
            }
        }
        service.start_task(asked).await.map_err(words)?;
        if more.is_some() {
            let one = [chat.clone()];
            let answered = |now: &Shown| now.replies > 0 && now.rests();
            // The plan's starts may be used up for up to an hour.
            day.follows(DESK, &one, day.within(3700), answered).await?;
        }
    }
    day.ten.clone_from(&chats);
    day.record.sees(match more {
        None => "the desk: ten more started at once, the last from the pull request".to_owned(),
        Some(more) => format!(
            "the desk: {more} more started one after the other, the last from the pull request"
        ),
    });
    let from = Instant::now();
    let answered = |now: &Shown| now.replies > 0;
    let all = match day.real.as_ref().map_or(0, |real| real.places) {
        0 => day.follows(DESK, &chats, day.within(900), answered).await,
        places => {
            let left = day.follows(DESK, &chats, day.within(180), answered).await;
            if let Err(why) = left {
                day.record
                    .sees(format!("with {places} at once in the plan, {why}"));
                makes_room(day, &chats).await?;
            }
            day.follows(DESK, &chats, day.within(60), answered).await
        }
    };
    let took = from.elapsed().as_secs_f32();
    day.record
        .sees(format!("all had answered after {took:.0} s"));
    let at = "cd \"${PRETEND_MACHINE:-}\"/work/*/; git log -1 --format='%h %s'";
    let there = day.on(&chats[chats.len() - 1], at).await;
    day.record
        .sees(format!("the pull request's sandbox is at {there:?}"));
    let from = Instant::now();
    let there = |now: &Shown| now.phase.is_some() && now.replies > 0;
    let phone = day.follows(PHONE, &chats, day.within(60), there).await;
    let took = from.elapsed().as_secs_f32();
    match phone {
        Ok(_) => day
            .record
            .sees(format!("the phone shows them all {took:.1} s later")),
        Err(why) => day
            .record
            .fault(format!("the phone does not show them all: {why}")),
    }
    day.provider_says("with ten more").await;
    all.map(drop)
}

/// A shell on the machine, as a view on the desk draws it.
struct Terminal {
    attached: client::terminals::Attached,
    screen: Vec<String>,
}

impl Terminal {
    fn types(&self, text: &str) {
        let input = wire::terminal_input::Of::Text(text.into());
        let input = wire::TerminalInput { of: Some(input) };
        let of = Some(wire::attach_terminal_request::Of::Input(input));
        let _ = self
            .attached
            .to_host
            .send(wire::AttachTerminalRequest { of });
    }

    async fn until(&mut self, within: Duration, wanted: &str) -> Step {
        let shows = async {
            while let Some(said) = self.attached.from_host.next().await {
                let said = said.map_err(words)?;
                let Some(wire::attach_terminal_response::Of::Frame(frame)) = said.of else {
                    continue;
                };
                let rows = frame.size.map_or(0, |size| size.rows as usize);
                if frame.full || self.screen.len() != rows {
                    self.screen = vec![String::new(); rows];
                }
                for row in &frame.rows {
                    if let Some(line) = self.screen.get_mut(row.y as usize) {
                        *line = row.runs.iter().map(|run| &*run.text).collect();
                    }
                }
                let of = Some(wire::attach_terminal_request::Of::Ack(frame.number));
                let _ = self
                    .attached
                    .to_host
                    .send(wire::AttachTerminalRequest { of });
                if self.screen.iter().any(|line| line.contains(wanted)) {
                    return Ok(());
                }
            }
            Err("the terminal ended".to_owned())
        };
        let shown = tokio::time::timeout(within, shows).await;
        shown.unwrap_or_else(|_| Err(format!("{wanted:?} was not shown: {:?}", self.screen)))
    }
}

async fn works_in_one(day: &mut Day) -> Step {
    let chat = match day.first.clone() {
        Some(chat) => chat,
        None => return day.not_run("there is no first chat"),
    };
    let desk = day.world.net.person(DESK).await.map_err(words)?;
    let runtime = day.world.net.runtime(DESK).map_err(words)?;
    let id = chat.agent;
    let row = runtime.read_store(move |store| store.agent_by_id(id.as_bytes()).unwrap());
    let folder = row.await.map_err(words)?.ok_or("its row is gone")?.folder;
    drop(runtime);
    day.looks_at(&chat);
    let address = day.world.chat();

    // A terminal.
    let terminals = desk.agent(&address).terminals(folder);
    let size = wire::TerminalSize {
        cols: 100,
        rows: 30,
    };
    let from = Instant::now();
    let made = terminals.create(Some(size)).await.map_err(words)?;
    let open = wire::TerminalOpen {
        terminal_id: made.id.clone(),
        size: Some(size),
        appearance: wire::TerminalAppearance::Dark as i32,
        device: "Mac".into(),
        ..wire::TerminalOpen::default()
    };
    let mut terminal = Terminal {
        attached: terminals.attach(open).await.map_err(words)?,
        screen: Vec::new(),
    };
    terminal.types("echo there-$((40+2))\r");
    terminal.until(Duration::from_secs(60), "there-42").await?;
    let took = from.elapsed().as_secs_f32();
    day.record.sees(format!(
        "a terminal in the first sandbox, asleep before: a command's answer after {took:.1} s"
    ));
    let mut each = Vec::new();
    for at in 0..5 {
        let from = Instant::now();
        terminal.types(&format!("echo again-$(({at}+100))\r"));
        let shown = format!("again-{}", at + 100);
        terminal.until(Duration::from_secs(20), &shown).await?;
        each.push(from.elapsed().as_millis());
    }
    day.record
        .sees(format!("five more commands, each answered in ms: {each:?}"));

    // A preview of what is started in it.
    let port = 8124;
    terminal.types(&format!("python3 -m http.server {port} --bind 127.0.0.1\r"));
    terminal.until(Duration::from_secs(20), "Serving").await?;
    let tunnels = desk.tunnels(chat.sandbox.as_bytes()).map_err(words)?;
    let from = Instant::now();
    let connection = tunnels.connect("localhost", port).await.map_err(words)?;
    let (mut mine, theirs) = tokio::io::duplex(1 << 18);
    let pump = tokio::spawn(connection.pump(theirs));
    mine.write_all(b"GET / HTTP/1.0\r\n\r\n")
        .await
        .map_err(words)?;
    let mut page = Vec::new();
    let read = mine.read_to_end(&mut page);
    let read = tokio::time::timeout(Duration::from_secs(20), read).await;
    pump.abort();
    let page = String::from_utf8_lossy(&page).into_owned();
    let first = page.lines().next().unwrap_or_default().to_owned();
    let (took, bytes) = (from.elapsed().as_secs_f32(), page.len());
    match read.is_ok() && first.contains("200") {
        true => day.record.sees(format!(
            "a preview of a server started there: {first:?}, {bytes} bytes in {took:.1} s"
        )),
        false => day
            .record
            .fault(format!("no preview: {first:?} after {took:.1} s")),
    }
    let _ = terminals.end(&made.id).await;

    // A review.
    let from = Instant::now();
    let review = desk.agent(&address).reviews().open(None, false).await;
    let review = review.map_err(words)?;
    let files: Vec<_> = (review.files.iter())
        .map(|file| format!("{} +{} -{}", file.path, file.added, file.removed))
        .collect();
    let took = from.elapsed().as_secs_f32();
    day.record.sees(format!(
        "a review against {}: {} files in {took:.1} s: {}",
        review.base_branch,
        files.len(),
        files.join(", ")
    ));

    // An agent that starts seven.
    if day.real.as_ref().is_some_and(|real| real.more.is_some()) {
        day.record
            .sees("no agent starts seven here: the plan has too few starts in a day");
        return Ok(());
    }
    let names: Vec<String> = (1..=7).map(|at| format!("scout-{at}")).collect();
    let works = if day.real.is_some() { 90_000 } else { 9_000 };
    day.pretends(&names, opens_after(works));
    let mut asks: Vec<_> = names.iter().map(|name| starts(name)).collect();
    asks.push(support::text("That was seven."));
    for device in [PHONE, DESK] {
        day.world.makes_no_copy(device, SHOP);
    }
    lead(&mut day.world, asks).await;
    let from = Instant::now();
    let refused = loop {
        let heard = heard(&day.world).await;
        let refused = heard.matches("5 sandboxes at work").count();
        if heard.contains("That was seven.") {
            break refused;
        }
        if from.elapsed() > day.within(300) {
            return Err(format!("the agent never got through seven: {heard}"));
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    };
    let took = from.elapsed().as_secs_f32();
    day.record.sees(format!(
        "an agent on the desk asks for seven sandboxes: {refused} refused, after {took:.1} s"
    ));
    if refused != 2 {
        day.record
            .fault(format!("{refused} were refused, and not two"));
    }
    let done = loop {
        let heard = heard(&day.world).await;
        let reports = (1..=5)
            .filter(|at| heard.matches(&format!("scout-{at}")).count() > 1)
            .count();
        if reports == 5 || from.elapsed() > day.within(400) {
            break reports;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    };
    let took = from.elapsed().as_secs_f32();
    day.record.sees(format!(
        "{done} of the five are heard of again after {took:.0} s"
    ));
    day.provider_says("with the agent's five").await;
    Ok(())
}

async fn leaves_it_and_types(day: &mut Day) -> Step {
    let chat = match day.first.clone() {
        Some(chat) => chat,
        None => return day.not_run("there is no first chat"),
    };
    let away = match day.real.is_some() {
        true => Duration::from_secs(15 * 60),
        false => Duration::from_secs(5),
    };
    let from = Instant::now();
    let asleep = |now: &Shown| now.power == SandboxPower::Asleep;
    let chats = [chat.clone()];
    day.follows(DESK, &chats, day.within(300), asleep).await?;
    let took = from.elapsed().as_secs_f32();
    day.record
        .sees(format!("asleep after {took:.0} s with nothing to do"));
    tokio::time::sleep(away.saturating_sub(from.elapsed())).await;
    let machine = day.machine_of(&chat).await?;
    day.record.sees(format!(
        "{away:?} later, its provider says it is {}",
        machine.said
    ));
    day.types(PHONE, &chat, "In one line: what did you change?")
        .await
}

/// The machine goes behind everybody's back, and a new sandbox goes on from
/// the branch it had pushed.
async fn loses_a_machine(day: &mut Day) -> Step {
    let Some(chat) = day.ten.first().cloned() else {
        return day.not_run("there are none of the ten");
    };
    if day.real.is_none() {
        return day.not_run("the pretend repository cannot be pushed to");
    }
    day.pretends(&[], many_turns());
    day.looks_at(&chat);
    // Awake, as what follows is asked of the machine itself.
    day.types(DESK, &chat, "Say it again.").await?;
    let branch = chat.name.clone();
    let push = format!(
        "cd /work/*/ && git switch -q {branch} 2>/dev/null; echo kept > kept.txt && \
         git add kept.txt && git commit -q -m 'Keep a note' && \
         git push -q origin HEAD:refs/heads/{branch} && git log -1 --format='%h by %an <%ae>'"
    );
    let pushed = day.on(&chat, &push).await?;
    day.pushed.push(branch.clone());
    day.record
        .sees(format!("its agent's branch {branch} is pushed: {pushed}"));
    let machine = day.machine_of(&chat).await?;
    day.world.ground.vanish(&machine.id).await;
    day.record
        .sees("its machine is deleted in the provider's console");
    let chats = [chat.clone()];
    let gone = |now: &Shown| now.power == SandboxPower::Gone;
    let from = Instant::now();
    if let Err(why) = day.follows(DESK, &chats, day.within(120), gone).await {
        day.record.fault(format!("the chat does not say so: {why}"));
    }
    let took = from.elapsed().as_secs_f32();
    day.record
        .sees(format!("the chat says so after {took:.0} s"));
    let sent = tokio::time::timeout(Duration::from_secs(60), day.sends(DESK, "Are you there?"));
    match sent.await {
        Ok(Ok(())) => day
            .record
            .fault("a message to it was taken as if it were there"),
        Ok(Err(why)) => day
            .record
            .sees(format!("a message to it is refused: {why}")),
        Err(_) => day
            .record
            .fault("a message to it is held for over a minute"),
    }
    let again = day.new_chat("again");
    let mut asked = day.task(&again, "Go on.");
    let from = wire::start_from::At::Branch(branch);
    asked.start_from = Some(wire::StartFrom { at: Some(from) });
    let mut service = day.world.service(DESK).await;
    service.start_task(asked).await.map_err(words)?;
    let from = Instant::now();
    day.ten.push(again.clone());
    let chats = [again.clone()];
    day.follows(DESK, &chats, day.within(300), |now| now.replies > 0)
        .await?;
    let took = from.elapsed().as_secs_f32();
    let there = "cd /work/*/ && cat kept.txt && git log -1 --format=%s";
    let there = day.on(&again, there).await?;
    day.record.sees(format!(
        "a new sandbox from that branch answers after {took:.1} s, and has {there:?}"
    ));
    Ok(())
}

/// One sandbox, asleep for the night and then for two minutes at a time.
async fn wakes_again(day: &mut Day) -> Step {
    let times = day.real.as_ref().map_or(1, |real| real.wakes);
    day.pretends(&[], many_turns());
    let chat = day.new_chat("wakes");
    let asked = day.task(&chat, "Say that you are there.");
    let mut service = day.world.service(DESK).await;
    service.start_task(asked).await.map_err(words)?;
    day.first = Some(chat.clone());
    let all = [chat.clone()];
    let answered = |now: &Shown| now.replies > 0 && now.rests();
    for device in [DESK, PHONE] {
        let within = day.within(300);
        day.follows(device, &all, within, answered).await?;
    }
    for at in 0..times {
        day.before = day.items(DESK, &chat).await?;
        day.sleeps(&chat).await?;
        let from = Instant::now();
        if at == 0 {
            day.asleep_since = Some(from);
            the_night(day).await;
        } else {
            tokio::time::sleep(day.within(120)).await;
        }
        let slept = from.elapsed().as_secs_f32() / 60.0;
        day.record.sees(format!("asleep for {slept:.1} minutes"));
        day.types(PHONE, &chat, "Still there?").await?;
        day.compares(&chat).await?;
    }
    Ok(())
}

fn git(folder: &Path, args: &[&str]) -> Step {
    let who = ["-c", "user.name=Ada", "-c", "user.email=ada@example.com"];
    let ran = std::process::Command::new("git")
        .args(who)
        .args(args)
        .current_dir(folder)
        .output()
        .map_err(words)?;
    match ran.status.success() {
        true => Ok(()),
        false => Err(String::from_utf8_lossy(&ran.stderr).into_owned()),
    }
}

/// What the settled worktree has in it: changed, new and ignored.
const IN_WORKTREE: [(&str, &str); 3] = [
    ("shop.txt", "open on Sundays\n"),
    ("new.txt", "nobody has seen this\n"),
    ("private.env", "KEY=made-up\n"),
];

async fn settles(day: &mut Day) -> Step {
    let Some(chat) = day.ten.get(1).cloned() else {
        return day.not_run("there are none of the ten");
    };
    let desk = day.world.net.person(DESK).await.map_err(words)?;
    let site = day.world.net.host(DESK).map_err(words)?.work.join("site");
    std::fs::create_dir_all(&site).map_err(words)?;
    std::fs::write(site.join("shop.txt"), "open on Mondays\n").map_err(words)?;
    std::fs::write(site.join(".gitignore"), "private.env\n").map_err(words)?;
    git(&site, &["init", "-q", "--initial-branch=main"])?;
    git(&site, &["add", "."])?;
    git(&site, &["commit", "-q", "--no-gpg-sign", "-m", "A site"])?;
    let host = desk.host(support::host_id(&day.world.net, DESK).as_bytes());
    let agent = wire::CreateAgentRequest {
        agent_id: Uuid::new_v4().as_bytes().to_vec(),
        name: Some(format!("{}-tree", day.named)),
        folder: site.display().to_string(),
        provider: "claude".into(),
        initial_prompt: Some(submission(Uuid::new_v4().as_bytes(), "Say so.")),
        new_worktree: Some(wire::NewWorktree::default()),
        ..wire::CreateAgentRequest::default()
    };
    let agent = host.agents().create(agent).await.map_err(words)?;
    let id = agent.agent_id.clone();
    let from = Instant::now();
    let tree = loop {
        let runtime = day.world.net.runtime(DESK).map_err(words)?;
        let id = id.clone();
        let row = runtime.read_store(move |store| store.agent_by_id(&id).unwrap());
        let row = row.await.map_err(words)?.ok_or("the agent is gone")?;
        let tree = PathBuf::from(&row.folder);
        if row.status.phase() == Phase::Idle && tree != site && tree.join("shop.txt").exists() {
            break tree;
        }
        if from.elapsed() > Duration::from_secs(60) {
            return Err(format!("no worktree was made: {row:?}"));
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    };
    for (name, text) in IN_WORKTREE {
        std::fs::write(tree.join(name), text).map_err(words)?;
    }
    desk.agent(&agent)
        .set_filing(Filing::Closed)
        .await
        .map_err(words)?;
    day.record.sees(format!(
        "the desk: an agent in a worktree with a changed, a new and an ignored file is settled \
         ({})",
        tree.display()
    ));
    day.looks_at(&chat);
    let mark = "cd \"${PRETEND_MACHINE:-}\"/work/*/; echo left-overnight > note.txt";
    day.types(DESK, &chat, "One more thing.").await?;
    day.on(&chat, mark).await?;
    let address = day.world.chat();
    desk.agent(&address)
        .set_filing(Filing::Closed)
        .await
        .map_err(words)?;
    day.record
        .sees("the desk: a sandbox's chat is settled, with a file nobody committed");
    let chats = [chat.clone()];
    let asleep = |now: &Shown| now.power == SandboxPower::Asleep;
    let slept = day.follows(DESK, &chats, day.within(600), asleep).await;
    day.before = day.items(DESK, &chat).await?;
    day.settled = Some((Instant::now(), chat, tree, agent));
    day.asleep_since = Some(Instant::now());
    slept?;
    day.provider_says("as everything is left for the night")
        .await;
    Ok(())
}

async fn writes_the_next_day(day: &mut Day) -> Step {
    let Some((since, chat, tree, agent)) = day.settled.take() else {
        return day.not_run("nothing was settled");
    };
    let tree_is = |tree: &Path| match tree.join("shop.txt").exists() {
        true => "still there",
        false => "cleared away",
    };
    let hours = since.elapsed().as_secs_f32() / 3600.0;
    day.record.sees(format!(
        "{hours:.1} hours later, the worktree's folder is {}",
        tree_is(&tree)
    ));
    day.provider_says("the next day").await;
    day.types(PHONE, &chat, "Good morning. Still there?")
        .await?;
    day.compares(&chat).await?;
    let note = "cd \"${PRETEND_MACHINE:-}\"/work/*/; cat note.txt";
    match day.on(&chat, note).await {
        Ok(note) => day
            .record
            .sees(format!("the file nobody committed: {note:?}")),
        Err(why) => day
            .record
            .fault(format!("the file nobody committed is lost: {why}")),
    }
    let phone = day.world.net.person(PHONE).await.map_err(words)?;
    let from = Instant::now();
    let first = submission(Uuid::new_v4().as_bytes(), "Good morning.");
    let resumed = phone.agent(&agent).resume(Some(first)).await;
    resumed.map_err(words)?;
    loop {
        let whole = IN_WORKTREE.iter().all(|(name, text)| {
            std::fs::read_to_string(tree.join(name)).is_ok_and(|is| is == *text)
        });
        let desk = day.world.net.runtime(DESK).map_err(words)?;
        let id = agent.agent_id.clone();
        let row = desk.read_store(move |store| store.agent_by_id(&id).unwrap());
        let row = row.await.map_err(words)?.ok_or("the agent is gone")?;
        if whole && row.status.phase() == Phase::Idle && !row.is_closed() {
            break;
        }
        if from.elapsed() > Duration::from_secs(120) {
            return Err(format!("the worktree is not back whole: {whole}, {row:?}"));
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let took = from.elapsed().as_secs_f32();
    day.record.sees(format!(
        "the phone writes to the agent in the worktree: it has answered, with the changed, the \
         new and the ignored file as they were, {took:.1} s later"
    ));
    Ok(())
}

/// Nothing is left that could stop the machine but its provider.
async fn kills_amux(day: &mut Day) -> Step {
    if day.real.is_none() {
        return day.not_run("a pretend machine's amux is this computer's");
    }
    let chat = match day.ten.get(2).cloned() {
        Some(chat) => chat,
        // This step is done without those before it.
        None => {
            day.pretends(&[], many_turns());
            let chat = day.new_chat("alone");
            let asked = day.task(&chat, "Say that you are there.");
            let mut service = day.world.service(DESK).await;
            service.start_task(asked).await.map_err(words)?;
            day.first = Some(chat.clone());
            let all = [chat.clone()];
            let answered = |now: &Shown| now.replies > 0 && now.rests();
            day.follows(DESK, &all, day.within(300), answered).await?;
            chat
        }
    };
    day.types(DESK, &chat, "Say it again.").await?;
    // Whatever starts it again is ended with it.
    let kills = "for try in 1 2 3 4 5; do pkill -9 -x amux; sleep 1; done; \
                 pgrep -x amux | wc -l";
    let left = day.on(&chat, kills).await?;
    day.record.sees(format!(
        "amux is killed on the machine; {left} of its processes are left"
    ));
    let machine = match day.real.as_ref().is_some_and(|real| real.limit_now) {
        true => Some(day.machine_of(&chat).await?),
        false => None,
    };
    for device in [DESK, PHONE] {
        day.world.net.stop_daemon(device).await.map_err(words)?;
    }
    day.record.sees("every device is off");
    let told = match &machine {
        None => Ok(()),
        Some(machine) => {
            let provider = day.world.ground.provider();
            let told = provider.stop(&machine.id).await.map_err(words);
            day.record.sees(format!(
                "the provider is told to stop it, as at its limit: {told:?}"
            ));
            told
        }
    };
    let limit = day.world.ground.provider().facts().deadline;
    let from = Instant::now();
    let within = limit.unwrap_or(Duration::from_secs(3600)) + Duration::from_secs(600);
    let stopped = loop {
        if let Err(why) = &told {
            break Err(why.clone());
        }
        let now = day.machine_of(&chat).await;
        if let Ok(machine) = &now
            && machine.power != Power::Running
        {
            break Ok(machine.said.clone());
        }
        if from.elapsed() > within {
            break Err(format!("it still runs after {within:?}: {now:?}"));
        }
        tokio::time::sleep(Duration::from_secs(10)).await;
    };
    let minutes = from.elapsed().as_secs_f32() / 60.0;
    if let Ok(said) = &stopped {
        day.record.sees(format!(
            "the provider has it {said} after {minutes:.0} minutes; its limit is {limit:?}"
        ));
    }
    for device in [DESK, PHONE] {
        day.world.net.restart_daemon(device).await.map_err(words)?;
    }
    day.record.sees("the devices are on again");
    stopped?;
    day.types(DESK, &chat, "And now?").await
}

async fn removes_the_phone(day: &mut Day) -> Step {
    let Some(chat) = day.ten.get(1).cloned() else {
        return day.not_run("there are none of the ten");
    };
    // Awake, and the phone has a link to it.
    day.types(PHONE, &chat, "Before.").await?;
    let phone = support::host_id(&day.world.net, PHONE);
    let desk = day.world.net.runtime(DESK).map_err(words)?;
    let unpaired = desk.unpair(wire::UnpairRequest {
        host_id: phone.as_bytes().to_vec(),
        others_too: true,
    });
    let unpaired = unpaired.await.map_err(|error| error.message)?;
    drop(desk);
    let from = Instant::now();
    day.record.sees(format!(
        "the desk: the phone is unpaired, everywhere; to replace: {:?}",
        unpaired.to_replace
    ));
    day.looks_at(&chat);
    let mut refused = None;
    while refused.is_none() && from.elapsed() < Duration::from_secs(60) {
        let sent = day.sends(PHONE, "I am still here.");
        refused = match tokio::time::timeout(Duration::from_secs(20), sent).await {
            Ok(Ok(())) => None,
            Ok(Err(why)) => Some(why),
            Err(_) => Some("no answer for 20 s".to_owned()),
        };
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    let took = from.elapsed().as_secs_f32();
    match refused {
        Some(why) => day.record.sees(format!(
            "the awake sandbox takes nothing from the phone {took:.1} s later: {why}"
        )),
        None => day
            .record
            .fault("a minute later the sandbox still takes the phone's messages"),
    }
    let places = day.real.as_ref().map_or(0, |real| real.places);
    if places == 1 {
        day.sleeps(&chat).await?;
    }
    let asleep = day.ten.iter().rev().find(|one| one.sandbox != chat.sandbox);
    if let Some(asleep) = asleep.cloned() {
        day.looks_at(&asleep);
        let sent = day.sends(PHONE, "Wake up for me.");
        let sent = tokio::time::timeout(Duration::from_secs(90), sent).await;
        let said = match sent {
            Ok(Ok(())) => {
                day.record
                    .fault("a sleeping sandbox woke and took the phone's message");
                "it was taken".to_owned()
            }
            Ok(Err(why)) => why,
            Err(_) => "no answer for 90 s".to_owned(),
        };
        day.record
            .sees(format!("a sleeping one, written to from the phone: {said}"));
    }
    let left = day.world.net.runtime(PHONE).map_err(words)?;
    let left = left.shared().read(|list| {
        let kinds = ["sandbox-provider/", "sign-in/", "sandbox/", "file/"];
        kinds.map(|kind| format!("{} {kind}", list.under(kind).count()))
    });
    day.record.sees(format!(
        "what the phone's own list still has, keys included: {}",
        left.join(", ")
    ));
    Ok(())
}

async fn deletes_everything(day: &mut Day) -> Step {
    let desk = day.world.net.runtime(DESK).map_err(words)?;
    let all: Vec<(Uuid, String)> = desk.shared().read(|list| {
        node::shared::sandboxes::sandboxes(list)
            .map(|(id, one)| (id, one.said.chat.map(|chat| chat.name).unwrap_or_default()))
            .collect()
    });
    drop(desk);
    let mut service = day.world.service(DESK).await;
    for (id, name) in &all {
        let sandbox_id = id.as_bytes().to_vec();
        let from = Instant::now();
        let asked = wire::PreviewDeleteSandboxRequest {
            sandbox_id: sandbox_id.clone(),
        };
        let would = service.preview_delete_sandbox(asked);
        let would = match tokio::time::timeout(Duration::from_secs(120), would).await {
            Ok(Ok(would)) => {
                let would = would.into_inner();
                match would.unreachable {
                    Some(why) => format!("it cannot be asked: {why}"),
                    None => format!("{} places with unpushed work", would.unpushed.len()),
                }
            }
            Ok(Err(why)) => format!("refused: {}", why.message()),
            Err(_) => "no answer for two minutes".to_owned(),
        };
        let took = from.elapsed().as_secs_f32();
        let asked = wire::DeleteSandboxRequest { sandbox_id };
        let deleted = service.delete_sandbox(asked).await;
        let deleted = deleted.map_or_else(|why| why.message().to_owned(), |_| "deleted".into());
        day.record.sees(format!(
            "{name}: {would}, said after {took:.1} s; {deleted}"
        ));
    }
    let from = Instant::now();
    let left = loop {
        let listing = day.world.ground.provider().list().await.map_err(words)?;
        if listing.machines.is_empty() || from.elapsed() > Duration::from_secs(300) {
            break listing;
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    };
    let took = from.elapsed().as_secs_f32();
    day.record.sees(format!(
        "{} sandboxes deleted; the provider has {} machines left after {took:.0} s",
        all.len(),
        left.machines.len()
    ));
    if !left.machines.is_empty() {
        day.record.fault("machines are left");
    }
    if !left.copies.is_empty() {
        let copies = left.copies.len();
        day.record.sees(format!(
            "{copies} prepared copies stay, as the repository's next sandbox starts from one"
        ));
    }
    let up = day.up.lock().unwrap().clone();
    let hours = up.values().sum::<Duration>().as_secs_f32() / 3600.0;
    day.record.sees(format!(
        "by our own count {} machines were made and up for {hours:.2} hours in all",
        up.len()
    ));
    Ok(())
}

/// Waits for the next day, and for whoever runs this to say that it has come.
/// Somebody who uses the desk by hand turns its devices off with a file `off`
/// beside the one that ends it, and on again by taking that away.
async fn the_night(day: &mut Day) {
    let Some(real) = day.real.clone() else {
        return;
    };
    let since = match day.asleep_since {
        Some(since) => since,
        None if real.by_hand => Instant::now(),
        None => return,
    };
    let most = Duration::from_secs(24 * 3600);
    let least = Duration::from_secs(real.next_day_secs);
    let has_come = || real.next_day.as_ref().is_none_or(|path| path.exists());
    let off = real.next_day.as_ref().filter(|_| real.by_hand);
    let off = off.map(|path| path.with_file_name("off"));
    let mut are_off = false;
    loop {
        let is_over = since.elapsed() >= most || since.elapsed() >= least && has_come();
        let to_be_off = !is_over && off.as_ref().is_some_and(|path| path.exists());
        if to_be_off != are_off {
            for device in [DESK, PHONE] {
                let turned = match to_be_off {
                    true => day.world.net.stop_daemon(device).await,
                    false => day.world.net.restart_daemon(device).await,
                };
                turned.unwrap();
            }
            are_off = to_be_off;
            println!("the devices are {}", if are_off { "off" } else { "on" });
        }
        if is_over {
            return;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_ten_steps_of_a_persons_day() {
    let real = Real::asked_for().filter(|real| real.record.is_some());
    let pretend = std::env::var_os("AMUX_TEST_TEN_STEPS").map(PathBuf::from);
    let folder = real.as_ref().and_then(|real| real.record.clone());
    let Some(folder) = folder.or(pretend) else {
        return;
    };
    std::fs::create_dir_all(&folder).unwrap();
    let world = World::with(&[PHONE, DESK], quick(), many_turns(), &[]).await;
    let mut secrets = Vec::new();
    if let Some(real) = &real {
        secrets.extend([real.provider_key(), real.session_token.clone()]);
        secrets.push(real.key("claude"));
    } else {
        let shop = world.net.root().join("origins/acme/shop.git");
        let pull_request = format!("refs/pull/{PULL_REQUEST}/head");
        git(&shop, &["update-ref", &pull_request, "HEAD"]).unwrap();
    }
    let claude = real.as_ref().map(|real| ("claude", real.key("claude")));
    let github = ("github", NEW_GITHUB_TOKEN.to_owned());
    let phone = world.net.runtime(PHONE).unwrap();
    for (program, secret) in claude.into_iter().chain([github]) {
        let sign_in = wire::SharedSignIn {
            sign_in: Some(wire::shared_sign_in::SignIn::Token(secret)),
            ..wire::SharedSignIn::default()
        };
        let name = format!("sign-in/{program}");
        phone.shared().set(&name, sign_in.encode_to_vec()).unwrap();
    }
    drop(phone);
    let mut day = Day {
        up: counts(&world),
        record: Record {
            folder,
            provider: real
                .as_ref()
                .map_or("pretend".into(), |real| real.provider.clone()),
            steps: Vec::new(),
            secrets,
        },
        repository: match &real {
            Some(real) => real.repository.clone(),
            None => SHOP.to_owned(),
        },
        named: format!("amux-test-{:x}", world.net.now_ms() / 1000),
        world,
        real,
        first: None,
        ten: Vec::new(),
        settled: None,
        asleep_since: None,
        before: Vec::new(),
        pushed: Vec::new(),
    };
    day.tries(1, "Connect the provider from New Agent", connects)
        .await;
    day.tries(
        2,
        "Start the first task and lock the phone",
        starts_and_locks,
    )
    .await;
    day.tries(3, "Start ten more, one from a pull request", starts_ten)
        .await;
    day.tries(
        4,
        "A terminal, a preview, a review, and seven at once",
        works_in_one,
    )
    .await;
    day.tries(
        5,
        "Leave it a quarter of an hour, then type",
        leaves_it_and_types,
    )
    .await;
    day.tries(
        6,
        "Lose a machine, and start again from its branch",
        loses_a_machine,
    )
    .await;
    day.tries(7, "Settle a sandbox and a worktree", settles)
        .await;
    day.tries(
        8,
        "Kill amux in a machine and turn everything off",
        kills_amux,
    )
    .await;
    let only = day.real.as_ref().map(|real| real.only.clone());
    if only.is_some_and(|only| only.contains(&11)) {
        day.tries(11, "Write to one after every sleep", wakes_again)
            .await;
    }
    the_night(&mut day).await;
    day.tries(
        7,
        "The next day: write to both from the phone",
        writes_the_next_day,
    )
    .await;
    day.tries(9, "Remove the phone", removes_the_phone).await;
    day.tries(
        10,
        "Delete everything, and account for it",
        deletes_everything,
    )
    .await;
    println!("\nbranches to delete: {:?}", day.pushed);
    day.world.end().await;
}
