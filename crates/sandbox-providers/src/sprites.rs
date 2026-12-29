//! Fly Sprites, by its public HTTP API:
//! <https://docs.fly.io/sprites/api/2026-12-01>.

use std::time::Duration;

use async_trait::async_trait;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use reqwest::{Client, Method, RequestBuilder};
use sandbox_core::device::Ms;
use sandbox_core::provider::{
    Account, CopyName, CopyRef, Facts, From, Listing, Machine, MachineName, MachineRef,
    NAME_PREFIX, Plan, Power, ProviderError, RunOutput, SavedCopy, Since, Size, Usage,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::SandboxProvider;
use crate::base::{self, WITH_INPUT};
use crate::http::{self, ANSWERS_WITHIN, MOST_PAGES, Refused, ms};

/// Running or not, and the copies amux keeps are among them.
const FREE_PLAN_HOLDS: u32 = 3;
const API: &str = "https://api.sprites.dev/v1";
/// Without it the API is an older one, with other machines.
const VERSION: (&str, &str) = ("Sprites-Api-Version", "2026-12-01");

/// A Sprite sleeps by itself once nothing outside has used it for
/// [`UNUSED`], whatever runs in it, unless it is held awake: for this long
/// each time.
const HELD: Duration = Duration::from_secs(15 * 60);
/// Longer than a sandbox waits with nothing to do, so that one that works
/// always goes to sleep by its own hand.
const UNUSED: Duration = Duration::from_secs(5 * 60);
const IDLE: Duration = Duration::from_secs(2 * 60);
/// A fork is one deeper than what it is of, and none is deeper than eight.
/// The first copy is a machine of its own, and a sandbox is a fork of the last.
const UPDATES: u32 = 6;

const SLEEP: &str = "/.sprite/bin/sprite-env suspend";
const STAY_AWAKE: &str = "/.sprite/bin/sprite-env keep-awake --for 15m";

/// What is used is paid for, not what is asked for, up to 16 GB. One with
/// more also loses its memory as it sleeps.
const SIZES: [Size; 3] = [size(2, 4), size(4, 8), size(8, 16)];

/// The label of a machine kept as a copy, followed by the copy's name and the
/// machine's: a machine made from it is given its labels too.
const COPY: &str = "amux-copy=";
/// That of a machine, followed by the repository it is for.
const REPOSITORY: &str = "amux-repository=";
/// The longest a label may be, in bytes.
const LABEL: usize = 128;
/// The one checkpoint such a machine has.
const SAVED: &str = "amux";

/// The longest a command may run.
const RUN_WITHIN: Duration = Duration::from_secs(600);
/// Making a machine waits for its image, and sleeping for its memory.
const WORKS_WITHIN: Duration = Duration::from_secs(180);
/// The most of each output that is answered.
const MOST_OUTPUT: u32 = 10 << 20;

/// Fly's prices in dollars on 29 December 2026, from
/// <https://fly.io/pricing>: an hour of a CPU, of a GiB of memory, of a GiB
/// written to while it runs and of a GiB kept, and a write to what is kept.
const CPU_HOUR: f64 = 0.0385;
const MEMORY_HOUR: f64 = 0.021875;
const HOT_HOUR: f64 = 0.000683;
const KEPT_HOUR: f64 = 0.000027;
const WRITE: f64 = 0.005 / 1_000.0;

const fn size(cpus: u32, memory_gb: u32) -> Size {
    Size { cpus, memory_gb }
}

/// An organisation at Fly, opened with a token made for its Sprites.
pub struct Sprites {
    http: Client,
    api: String,
    key: String,
}

impl Sprites {
    pub fn new(key: &str) -> Self {
        Self::at(API, key)
    }

    /// One that answers somewhere else, as a test's does.
    pub fn at(api: &str, key: &str) -> Self {
        Sprites {
            http: http::client(),
            api: api.to_owned(),
            key: key.to_owned(),
        }
    }

    fn ask(&self, method: Method, path: &str) -> RequestBuilder {
        self.http
            .request(method, format!("{}/{path}", self.api))
            .header(VERSION.0, VERSION.1)
            .bearer_auth(&self.key)
            .timeout(ANSWERS_WITHIN)
    }

    async fn page(&self, prefix: &str, most: u32, from: Option<&str>) -> Result<Page, Refused> {
        let mut asked = self
            .ask(Method::GET, "sprites")
            .query(&[("prefix", prefix), ("max_results", &most.to_string())]);
        if let Some(from) = from {
            asked = asked.query(&[("continuation_token", from)]);
        }
        http::answer(WHO, asked).await
    }

    /// What every Sprite of amux's used since `from`, at Fly's prices.
    async fn spent(&self, from: Ms) -> Result<u64, ProviderError> {
        let asked = self
            .ask(Method::GET, "usage")
            .query(&[("start", &*http::time(from)), ("group_by", "sprite")]);
        let used: Measured = http::answer(WHO, asked).await.map_err(error)?;
        let ours = used.usage.iter().filter(|used| {
            // After what Fly calls the group it is in.
            let name = used.sprite_ref.rsplit('/').next();
            name.is_some_and(|name| name.starts_with(NAME_PREFIX))
        });
        Ok(http::micros(ours.map(Used::dollars).sum()))
    }

    async fn info(&self, name: &str) -> Result<Sprite, ProviderError> {
        let asked = self.ask(Method::GET, &format!("sprites/{name}"));
        let sprite: Sprite = http::answer(WHO, asked).await.map_err(error)?;
        match sprite.exists() {
            true => Ok(sprite),
            false => Err(ProviderError::Gone),
        }
    }

    /// Asks a Sprite for something it answers for with a line for each step.
    async fn act(&self, name: &str, verb: &str, asked: &Value) -> Result<Value, Refused> {
        let asked = self
            .ask(Method::POST, &format!("sprites/{name}/{verb}"))
            .timeout(WORKS_WITHIN)
            .json(asked);
        steps(asked).await
    }

    async fn change(&self, name: &str, change: &Value) -> Result<(), ProviderError> {
        let asked = self
            .ask(Method::PUT, &format!("sprites/{name}"))
            .json(change);
        steps(asked).await.map(drop).map_err(error)
    }

    async fn erase(&self, name: &str) -> Result<(), ProviderError> {
        let asked = self.ask(Method::DELETE, &format!("sprites/{name}"));
        match http::sent(WHO, asked).await.map_err(error) {
            Ok(_) | Err(ProviderError::Gone) => Ok(()),
            Err(error) => Err(error),
        }
    }
}

const WHO: &str = "Sprites";

#[derive(Deserialize)]
struct Page {
    sprites: Vec<Sprite>,
    has_more: bool,
    next_continuation_token: Option<String>,
    /// The organisation's name.
    name: String,
}

#[derive(Deserialize)]
struct Measured {
    usage: Vec<Used>,
}

/// What one Sprite used. What was not measured is null.
#[derive(Deserialize)]
struct Used {
    sprite_ref: String,
    cpu_time_sec: Option<f64>,
    reserved_memory_byte_sec: Option<f64>,
    hot_storage_byte_sec: Option<f64>,
    /// With the memory of a Sprite that sleeps.
    storage_byte_sec: Option<f64>,
    storage_write_requests: Option<f64>,
}

impl Used {
    fn dollars(&self) -> f64 {
        let hours = |seconds: Option<f64>| seconds.unwrap_or(0.0) / 3_600.0;
        let gib_hours = |bytes| hours(bytes) / f64::from(1 << 30);
        hours(self.cpu_time_sec) * CPU_HOUR
            + gib_hours(self.reserved_memory_byte_sec) * MEMORY_HOUR
            + gib_hours(self.hot_storage_byte_sec) * HOT_HOUR
            + gib_hours(self.storage_byte_sec) * KEPT_HOUR
            + self.storage_write_requests.unwrap_or(0.0) * WRITE
    }
}

#[derive(Deserialize)]
struct Sprite {
    name: String,
    status: String,
    #[serde(default)]
    labels: Vec<String>,
    config: Config,
    #[serde(default)]
    created_at: Option<String>,
    #[serde(default)]
    last_error: Option<String>,
    #[serde(default)]
    last_error_message: Option<String>,
}

#[derive(Deserialize)]
struct Config {
    max_cpus: u32,
    max_ram_gb: f64,
}

impl Sprite {
    /// One being deleted is still listed for a moment.
    fn exists(&self) -> bool {
        self.status != "deleting"
    }

    fn is(&self, size: Size) -> bool {
        self.config.max_cpus == size.cpus && self.config.max_ram_gb == f64::from(size.memory_gb)
    }

    fn power(&self) -> Power {
        match self.status.as_str() {
            "running" => Power::Running,
            // One that suspended itself is said to be cold too, and still
            // has its memory.
            "suspended" | "warm" | "cold" => Power::Asleep,
            "error" => Power::Broken,
            _ => Power::Starting,
        }
    }

    fn copy(&self) -> Option<SavedCopy> {
        let mut said = self.labels.iter().filter_map(|label| {
            let (copy, of) = label.strip_prefix(COPY)?.rsplit_once('/')?;
            (of == self.name).then_some(copy)
        });
        Some(SavedCopy {
            name: CopyName(said.next()?.to_owned()),
            id: CopyRef(self.name.clone()),
            // A Sprite that is left alone stays.
            idle_since: None,
            disk_bytes: None,
        })
    }

    fn machine(self) -> Machine {
        Machine {
            id: MachineRef(self.name.clone()),
            power: self.power(),
            made_at: ms(self.created_at.as_deref()),
            asleep_since: None,
            takes: None,
            repository: self
                .labels
                .iter()
                .find_map(|label| label.strip_prefix(REPOSITORY))
                .unwrap_or_default()
                .to_owned(),
            ran_out: false,
            said: self
                .last_error_message
                .or(self.last_error)
                .unwrap_or(self.status),
            name: MachineName(self.name),
        }
    }
}

#[derive(Deserialize)]
struct Ran {
    exit_status: i32,
    #[serde(default)]
    stdout: String,
    #[serde(default)]
    stderr: String,
}

/// Its own word for why it refused, and what it says about it. It writes both
/// in one of three ways.
fn told(refused: &Refused) -> (&str, &str) {
    let inner = &refused.body["error"];
    let code = inner["code"].as_str().unwrap_or(refused.text("code"));
    let said = [
        inner["message"].as_str(),
        inner.as_str(),
        refused.body["message"].as_str(),
    ];
    let said = said.into_iter().flatten().next();
    (code, said.unwrap_or(&refused.otherwise))
}

fn error(refused: Refused) -> ProviderError {
    let (code, said) = told(&refused);
    let said = said.to_owned();
    match (refused.status, code) {
        (_, "not_found" | "checkpoint_not_found" | "sprite_deleted") => ProviderError::Gone,
        // To write a file is refused without a word of its own.
        (404, "") if said == "sprite not found" => ProviderError::Gone,
        (_, "org_limit_exceeded" | "concurrent_sprite_limit_exceeded") => {
            ProviderError::TooManyAwake { said }
        }
        // Not for want of an account that works: those it has wake as ever.
        (_, "free_plan_limit") => ProviderError::Refused {
            said,
            plan: Some(Plan {
                dollars: None,
                holds: Some(FREE_PLAN_HOLDS),
            }),
        },
        (402, _) | (_, "sprite_spend_limit_reached") => ProviderError::Plan { said },
        // The second is a token that may only look.
        (401 | 403, _) => ProviderError::SignIn { said },
        (400 | 422, _) => ProviderError::Refused { said, plan: None },
        _ => refused.busy(said),
    }
}

/// Sends what is answered with a line for each step, and answers the last. A
/// step that failed is one of them: the answer is a success all the same.
async fn steps(asked: RequestBuilder) -> Result<Value, Refused> {
    let (_, body) = http::sent(WHO, asked).await?;
    let last = body
        .split(|byte| *byte == b'\n')
        .rfind(|line| !line.trim_ascii().is_empty());
    let last: Value = http::read(WHO, last.unwrap_or_default())?;
    if last["type"] != "error" {
        return Ok(last);
    }
    Err(Refused {
        status: 200,
        retry_after: None,
        body: last,
        otherwise: format!("{WHO} could not do it"),
    })
}

#[async_trait]
impl SandboxProvider for Sprites {
    fn facts(&self) -> Facts {
        Facts {
            deadline: Some(HELD),
            sleeps_itself: Some(SLEEP.to_owned()),
            stays_awake: Some(STAY_AWAKE.to_owned()),
            links_with: None,
            idle: IDLE,
            memory: None,
            touch_every: None,
            counts_refused: false,
            default_size: SIZES[2],
            sizes: SIZES.into(),
            resizes: true,
            base: Some(base::image().to_owned()),
            updates: Some(UPDATES),
        }
    }

    async fn check(&self) -> Result<Account, ProviderError> {
        let page = self.page(NAME_PREFIX, 1, None).await.map_err(error)?;
        Ok(Account { label: page.name })
    }

    async fn usage(&self, since: Since) -> Result<Usage, ProviderError> {
        let [today, week, month] = since.each(|from| self.spent(from));
        Ok(Usage {
            spent: [Some(today.await?), Some(week.await?), Some(month.await?)],
            is_reckoned: true,
            ..Usage::default()
        })
    }

    /// Its account is an organisation, by the name its page has.
    fn billing_page(&self, label: &str) -> Option<String> {
        Some(format!("https://fly.io/dashboard/{label}/billing"))
    }

    async fn list(&self) -> Result<Listing, ProviderError> {
        let mut listing = Listing::default();
        let mut from: Option<String> = None;
        for _ in 0..MOST_PAGES {
            let page = self.page(NAME_PREFIX, 500, from.as_deref()).await;
            let page = page.map_err(error)?;
            for sprite in page.sprites.into_iter().filter(Sprite::exists) {
                match sprite.copy() {
                    Some(copy) => listing.copies.push(copy),
                    None => listing.machines.push(sprite.machine()),
                }
            }
            from = page.next_continuation_token;
            if !page.has_more {
                return Ok(listing);
            }
            if from.is_none() {
                break;
            }
        }
        Err(ProviderError::busy("its list does not end"))
    }

    async fn create(
        &self,
        name: &MachineName,
        from: &From,
        size: Size,
        repository: &str,
    ) -> Result<Machine, ProviderError> {
        let made = match from {
            From::Base => {
                let config = json!({
                    "max_cpus": size.cpus,
                    "max_ram_gb": size.memory_gb,
                    "idle_timeout_ms": UNUSED.as_millis() as u64,
                    "image_url": base::image(),
                    "init": "systemd",
                });
                let asked = self
                    .ask(Method::POST, "sprites")
                    .timeout(WORKS_WITHIN)
                    .json(&json!({"name": name.0, "config": config}));
                http::sent(WHO, asked).await.map(drop)
            }
            From::Copy(copy) => {
                let asked = json!({"id": SAVED, "new_sprite_name": name.0});
                self.act(&copy.0, "fork", &asked).await.map(drop)
            }
        };
        match made {
            Ok(()) => {}
            // The name is taken: by this machine, asked for before.
            Err(refused)
                if matches!(told(&refused).0, "already_exists" | "idempotency_conflict") => {}
            Err(refused) => return Err(error(refused)),
        }
        let made = self.info(&name.0).await;
        let made = made.map_err(|error| match error {
            ProviderError::Gone => ProviderError::busy("it is being made"),
            error => error,
        })?;
        let label = format!("{REPOSITORY}{repository}");
        if !repository.is_empty() && label.len() <= LABEL && !made.labels.contains(&label) {
            // It works as well without.
            let _ = self.change(&name.0, &json!({"labels": [label]})).await;
        }
        // One made from a copy sleeps, and has the size of what was copied.
        if matches!(from, From::Copy(_)) && made.power() == Power::Asleep {
            self.start(&MachineRef(name.0.clone()), size).await?;
            return Ok(self.info(&name.0).await?.machine());
        }
        Ok(made.machine())
    }

    async fn start(&self, id: &MachineRef, size: Size) -> Result<(), ProviderError> {
        let there = self.info(&id.0).await?;
        // A change of size costs a sleeping machine its memory.
        if there.power() != Power::Running && !there.is(size) {
            let config = json!({"max_cpus": size.cpus, "max_ram_gb": size.memory_gb});
            self.change(&id.0, &json!({"config": config})).await?;
        }
        // To hold it awake would start it too, but where as many are awake as
        // may be that is answered as if it had.
        let started = self.act(&id.0, "start", &json!({})).await;
        started.map(drop).map_err(error)
    }

    async fn stop(&self, id: &MachineRef) -> Result<(), ProviderError> {
        // Asked of one that sleeps, it would let go of its memory.
        if self.info(&id.0).await?.power() == Power::Asleep {
            return Ok(());
        }
        let stopped = self.act(&id.0, "suspend", &json!({})).await;
        stopped.map(drop).map_err(error)
    }

    async fn delete(&self, id: &MachineRef) -> Result<(), ProviderError> {
        match self.info(&id.0).await {
            // It is a copy now, and whoever asks has not heard.
            Ok(sprite) if sprite.copy().is_some() => Ok(()),
            Err(ProviderError::Gone) => Ok(()),
            Ok(_) => self.erase(&id.0).await,
            Err(error) => Err(error),
        }
    }

    async fn set_deadline(&self, id: &MachineRef, from_now: Duration) -> Result<(), ProviderError> {
        let asked = json!({"duration_ms": from_now.as_millis() as u64});
        let held = self.act(&id.0, "keep-awake", &asked).await;
        held.map(drop).map_err(error)
    }

    async fn run(
        &self,
        id: &MachineRef,
        script: &str,
        input: &[u8],
    ) -> Result<RunOutput, ProviderError> {
        // A command here has no input of its own.
        let file = base::input_file();
        let written = self
            .ask(Method::PUT, &format!("sprites/{}/fs/write", id.0))
            .query(&[("path", file.as_str()), ("mode", "0600")])
            .header("Content-Type", "application/octet-stream")
            .body(input.to_vec());
        http::sent(WHO, written).await.map_err(error)?;
        let argv = ["/bin/sh", "-c", WITH_INPUT, "sh", script, &file];
        let asked = self
            .ask(Method::POST, &format!("sprites/{}/exec", id.0))
            .timeout(ANSWERS_WITHIN + RUN_WITHIN)
            .json(&json!({
                "argv": argv,
                "user": "root",
                "env": {"HOME": "/root"},
                "timeout_ms": RUN_WITHIN.as_millis() as u64,
                "stream": false,
                "output_encoding": "base64",
                "max_output_bytes": MOST_OUTPUT,
            }));
        let ran = steps(asked).await.map_err(error)?;
        let ran = serde_json::from_value::<Ran>(ran).ok().and_then(|ran| {
            Some(RunOutput {
                exit_code: ran.exit_status,
                stdout: STANDARD.decode(ran.stdout).ok()?,
                stderr: STANDARD.decode(ran.stderr).ok()?,
            })
        });
        ran.ok_or_else(|| ProviderError::busy("what the command did was not said"))
    }

    /// The copy is the machine itself, asleep, with its disk as it was now:
    /// a checkpoint goes with its machine.
    async fn save_copy(
        &self,
        id: &MachineRef,
        name: &CopyName,
    ) -> Result<SavedCopy, ProviderError> {
        match self.act(&id.0, "checkpoint", &json!({"id": SAVED})).await {
            Ok(_) => {}
            Err(refused) if told(&refused).0 == "checkpoint_already_exists" => {}
            Err(refused) => return Err(error(refused)),
        }
        let label = format!("{COPY}{}/{}", name.0, id.0);
        self.change(&id.0, &json!({"labels": [label]})).await?;
        let stopped = self.act(&id.0, "stop", &json!({"cold": true})).await;
        stopped.map_err(error)?;
        Ok(SavedCopy {
            id: CopyRef(id.0.clone()),
            name: name.clone(),
            idle_since: None,
            disk_bytes: None,
        })
    }

    async fn delete_copy(&self, copy: &CopyRef) -> Result<(), ProviderError> {
        self.erase(&copy.0).await
    }
}
