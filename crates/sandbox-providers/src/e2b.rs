//! E2B, by its public HTTP API, <https://e2b.dev/docs/api-reference>, and by
//! the program of theirs in each sandbox that files and commands go through.

use std::time::Duration;

use async_trait::async_trait;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use reqwest::{Client, Method, RequestBuilder};
use sandbox_core::device::Ms;
use sandbox_core::provider::{
    Account, CopyName, CopyRef, Facts, From, Listing, Machine, MachineName, MachineRef,
    NAME_PREFIX, Power, ProviderError, RunOutput, SavedCopy, Since, Size, Usage,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

use crate::SandboxProvider;
use crate::base::{self, WITH_INPUT};
use crate::http::{self, ANSWERS_WITHIN, MOST_PAGES, Refused, ms};

const WHO: &str = "E2B";
const API: &str = "https://api.e2b.app";
/// Where each sandbox's own program answers, told apart by a header.
const INSIDE: &str = "https://sandbox.e2b.app";
const PORT: &str = "49983";

/// E2B stops a sandbox this long after it was started or last asked to go
/// on. The free plan lets none run for longer without a sleep, however often
/// it is asked, and says nothing of it.
const DEADLINE: Duration = Duration::from_secs(60 * 60);
const IDLE: Duration = Duration::from_secs(2 * 60);

/// The free plan has none larger than 8 GB.
const SIZES: [Size; 3] = [size(2, 4), size(4, 8), size(8, 16)];

/// What amux made is found by what it was given to be found by: a sandbox has
/// no name.
const OURS: &str = "amux";
const NAME: &str = "amux-name";
const REPOSITORY: &str = "amux-repository";

/// The longest a command may run.
const RUN_WITHIN: Duration = Duration::from_secs(600);
/// Starting a sandbox from files alone waits for its boot.
const WORKS_WITHIN: Duration = Duration::from_secs(180);
/// A template takes about two minutes to build. One that says it is at it for
/// longer than this was never begun: whoever asked for it went away between
/// asking for it and saying what is in it.
const BUILT_WITHIN: Duration = Duration::from_secs(20 * 60);
const LOOK_AGAIN: Duration = Duration::from_secs(10);
/// How long a create asked for again is one with the last. After that it is
/// found in the list.
const KNOWN_FOR: Duration = Duration::from_secs(10 * 60);

/// E2B names no resolver to the machine, and the one Ubuntu comes with finds
/// none.
const RESOLVES: &str = "systemctl disable -q systemd-resolved; \
     rm -f /etc/resolv.conf && echo 'nameserver 8.8.8.8' > /etc/resolv.conf";

/// E2B's prices in dollars on 29 December 2026, from
/// <https://docs.e2b.dev/faq/calculate-sandbox-price>: an hour of a CPU and of
/// a GiB of memory, for as long as a sandbox runs, used or not.
const CPU_HOUR: f64 = 0.0504;
const MEMORY_HOUR: f64 = 0.0162;
/// What says how long a sandbox had run.
const ENDS: [&str; 2] = ["sandbox.lifecycle.paused", "sandbox.lifecycle.killed"];
/// The most events on a page.
const EVENTS: usize = 100;

const fn size(cpus: u32, memory_gb: u32) -> Size {
    Size { cpus, memory_gb }
}

/// A team at E2B, opened with a key made there.
pub struct E2b {
    http: Client,
    api: String,
    inside: String,
    key: String,
}

/// How a template stands.
struct Template {
    /// The team whose it is, by the name E2B gave it.
    team: String,
    ready: bool,
}

impl E2b {
    pub fn new(key: &str) -> Self {
        Self::at(API, INSIDE, key)
    }

    /// One that answers somewhere else, as a test's does.
    pub fn at(api: &str, inside: &str, key: &str) -> Self {
        E2b {
            http: http::client(),
            api: api.to_owned(),
            inside: inside.to_owned(),
            key: key.to_owned(),
        }
    }

    fn ask(&self, method: Method, path: &[&str]) -> RequestBuilder {
        let mut url = reqwest::Url::parse(&self.api).expect("an address");
        // A copy's id has slashes in it.
        url.path_segments_mut().expect("an address").extend(path);
        self.http
            .request(method, url)
            .header("X-API-Key", &self.key)
            .timeout(ANSWERS_WITHIN)
    }

    /// Everything at `path` that `query` asks for, over all its pages.
    async fn all<T: DeserializeOwned>(
        &self,
        path: &[&str],
        query: &[(&str, &str)],
    ) -> Result<Vec<T>, ProviderError> {
        let mut all = Vec::new();
        let mut from: Option<String> = None;
        for _ in 0..MOST_PAGES {
            let mut asked = self.ask(Method::GET, path).query(query);
            asked = asked.query(&[("limit", "100")]);
            if let Some(from) = &from {
                asked = asked.query(&[("nextToken", from)]);
            }
            let (headers, page) = http::sent(WHO, asked).await.map_err(error)?;
            let page: Vec<T> = http::read(WHO, &page).map_err(error)?;
            all.extend(page);
            let next = headers.get("X-Next-Token");
            let next = next.and_then(|next| next.to_str().ok());
            from = next.filter(|next| !next.is_empty()).map(str::to_owned);
            if from.is_none() {
                return Ok(all);
            }
        }
        Err(ProviderError::busy("its list does not end"))
    }

    /// Each stretch one of amux's sandboxes ran for that ended after `from`.
    async fn ended(&self, from: Ms) -> Result<Vec<Ran>, ProviderError> {
        let mut ended = Vec::new();
        for page in 0..MOST_PAGES {
            let asked = self
                .ask(Method::GET, &["events", "sandboxes"])
                .query(&ENDS.map(|end| ("types", end)))
                .query(&[("limit", EVENTS), ("offset", page * EVENTS)])
                .query(&[("orderAsc", false)]);
            let events: Vec<Event> = http::answer(WHO, asked).await.map_err(error)?;
            // The newest come first.
            let is_last = events.len() < EVENTS
                || events.last().and_then(Event::at).is_none_or(|at| at < from);
            ended.extend(events.into_iter().filter_map(Event::ran));
            if is_last {
                return Ok(ended);
            }
        }
        Err(ProviderError::busy("its list does not end"))
    }

    /// Those that run now, of which no event says so far how long they have.
    async fn running(&self) -> Result<Vec<Ran>, ProviderError> {
        let known = format!("{OURS}=1");
        let query = [("metadata", &*known), ("state", "running")];
        let running: Vec<Sandbox> = self.all(&["v2", "sandboxes"], &query).await?;
        let now = jiff::Timestamp::now().as_millisecond().unsigned_abs();
        Ok(running
            .into_iter()
            .filter_map(|it| {
                let from = ms(it.started_at.as_deref())?;
                Some(Ran {
                    from,
                    until: now.max(from),
                    cpus: it.cpu_count?,
                    memory_mb: it.memory_mb?,
                })
            })
            .collect())
    }

    async fn named(&self, name: &MachineName) -> Result<Option<Machine>, ProviderError> {
        let known = format!("{NAME}={name}");
        let found: Vec<Sandbox> = self
            .all(&["v2", "sandboxes"], &[("metadata", &known)])
            .await?;
        Ok(found.into_iter().find_map(Sandbox::machine))
    }

    async fn info(&self, id: &str) -> Result<Sandbox, ProviderError> {
        let asked = self.ask(Method::GET, &["sandboxes", id]);
        http::answer(WHO, asked).await.map_err(error)
    }

    /// Has the template machines of `size` are made from built, unless it is
    /// or is being.
    async fn template(&self, size: Size) -> Result<Template, ProviderError> {
        let name = template_name(size);
        let asked = self.ask(Method::GET, &["v2", "templates", &name]);
        match http::answer::<Built>(WHO, asked).await.map_err(error) {
            Ok(built) if built.default_build.is_some() || built.is_at_it() => {
                return Ok(Template {
                    team: team(&built.names),
                    ready: built.default_build.is_some(),
                });
            }
            Ok(_) | Err(ProviderError::Gone) => {}
            Err(error) => return Err(error),
        }
        let asked = self.ask(Method::POST, &["v3", "templates"]).json(&json!({
            "name": name,
            "cpuCount": size.cpus,
            "memoryMB": size.memory_gb * 1024,
        }));
        let begun: Begun = http::answer(WHO, asked).await.map_err(error)?;
        let path = [
            "v2",
            "templates",
            &begun.template_id,
            "builds",
            &begun.build_id,
        ];
        let asked = self.ask(Method::POST, &path).json(&contents());
        done(asked).await.map_err(error)?;
        Ok(Template {
            team: team(&begun.names),
            ready: false,
        })
    }

    /// Asks the program in the sandbox for something, as root.
    fn ask_inside(&self, sandbox: &Sandbox, path: &str) -> RequestBuilder {
        self.http
            .post(format!("{}/{path}", self.inside))
            .header("E2b-Sandbox-Id", &sandbox.id)
            .header("E2b-Sandbox-Port", PORT)
            .header(
                "X-Access-Token",
                sandbox.envd_access_token.as_deref().unwrap_or_default(),
            )
            .basic_auth("root", Some(""))
            .timeout(ANSWERS_WITHIN)
    }

    async fn erase(&self, path: &[&str]) -> Result<(), ProviderError> {
        match done(self.ask(Method::DELETE, path)).await.map_err(error) {
            Err(ProviderError::Gone) => Ok(()),
            other => other,
        }
    }
}

/// The base it is built from and what is done to that.
fn contents() -> Value {
    let run = |script: &str| json!({"type": "RUN", "args": [script, "root"]});
    json!({"fromImage": base::image(), "steps": [run(RESOLVES)]})
}

/// Named by what is in it, so that a newer amux builds a newer one and an
/// older one goes on with its own.
fn template_name(size: Size) -> String {
    let hash = Sha256::digest(contents().to_string());
    let hash: String = hash
        .iter()
        .take(4)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("{NAME_PREFIX}base-{}x{}-{hash}", size.cpus, size.memory_gb)
}

/// Whose a template or copy is: E2B writes `<team>/<name>`.
fn team(names: &[String]) -> String {
    let mut teams = names
        .iter()
        .filter_map(|name| Some(name.split_once('/')?.0));
    teams.next().unwrap_or_default().to_owned()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Built {
    names: Vec<String>,
    build_status: String,
    updated_at: String,
    /// The last build that came to an end well.
    #[serde(default)]
    default_build: Option<Value>,
}

impl Built {
    fn is_at_it(&self) -> bool {
        let now = jiff::Timestamp::now().as_millisecond().unsigned_abs();
        let long = BUILT_WITHIN.as_millis() as u64;
        self.build_status != "error"
            && ms(Some(&self.updated_at)).is_some_and(|began| now < began + long)
    }
}

#[derive(Deserialize)]
struct Begun {
    #[serde(rename = "templateID")]
    template_id: String,
    #[serde(rename = "buildID")]
    build_id: String,
    names: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Sandbox {
    #[serde(rename = "sandboxID")]
    id: String,
    state: String,
    #[serde(default)]
    metadata: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    started_at: Option<String>,
    #[serde(default)]
    envd_access_token: Option<String>,
    #[serde(default)]
    cpu_count: Option<f64>,
    #[serde(default, rename = "memoryMB")]
    memory_mb: Option<f64>,
}

impl Sandbox {
    fn power(&self) -> Power {
        match self.state.as_str() {
            "running" => Power::Running,
            _ => Power::Asleep,
        }
    }

    fn machine(mut self) -> Option<Machine> {
        Some(Machine {
            name: MachineName(self.metadata.remove(NAME)?),
            power: self.power(),
            id: MachineRef(self.id),
            made_at: ms(self.started_at.as_deref()),
            asleep_since: None,
            takes: None,
            repository: self.metadata.remove(REPOSITORY).unwrap_or_default(),
            ran_out: false,
            said: self.state,
        })
    }
}

/// A stretch a sandbox ran for, and what it had.
struct Ran {
    from: Ms,
    until: Ms,
    cpus: f64,
    memory_mb: f64,
}

impl Ran {
    /// What the part of it after `since` costs.
    fn dollars(&self, since: Ms) -> f64 {
        let hours = self.until.saturating_sub(self.from.max(since)) as f64 / 3_600_000.0;
        hours * (self.cpus * CPU_HOUR + self.memory_mb / 1_024.0 * MEMORY_HOUR)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Event {
    timestamp: String,
    #[serde(default)]
    event_data: Option<EventData>,
}

#[derive(Deserialize)]
struct EventData {
    #[serde(default)]
    execution: Option<Execution>,
    #[serde(default)]
    sandbox_metadata: std::collections::BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct Execution {
    started_at: String,
    /// In ms.
    execution_time: u64,
    vcpu_count: f64,
    memory_mb: f64,
}

impl Event {
    fn at(&self) -> Option<Ms> {
        ms(Some(&self.timestamp))
    }

    /// None for one amux did not make.
    fn ran(self) -> Option<Ran> {
        let said = self.event_data?;
        said.sandbox_metadata.get(OURS)?;
        let ran = said.execution?;
        let from = ms(Some(&ran.started_at))?;
        Some(Ran {
            from,
            until: from + ran.execution_time,
            cpus: ran.vcpu_count,
            memory_mb: ran.memory_mb,
        })
    }
}

#[derive(Deserialize)]
struct Made {
    #[serde(rename = "sandboxID")]
    id: String,
}

#[derive(Deserialize)]
struct Snapshot {
    #[serde(rename = "snapshotID")]
    id: String,
    names: Vec<String>,
}

impl Snapshot {
    fn copy(self) -> Option<SavedCopy> {
        let mut names = self.names.iter().map(|name| {
            // After its team, and before its version where it has one.
            let name = name.rsplit('/').next().unwrap_or_default();
            name.split(':').next().unwrap_or_default()
        });
        Some(SavedCopy {
            name: CopyName(names.find(|name| name.starts_with(NAME_PREFIX))?.to_owned()),
            id: CopyRef(self.id),
            // A snapshot stays until it is deleted.
            idle_since: None,
            disk_bytes: None,
        })
    }
}

/// E2B seldom has a word of its own for why it refused, only a sentence.
fn error(refused: Refused) -> ProviderError {
    let said = match refused.text("message") {
        "" => refused.otherwise.clone(),
        said => said.to_owned(),
    };
    match refused.status {
        401 => ProviderError::SignIn { said },
        402 | 403 => ProviderError::Plan { said },
        400 if said.contains("increase this limit") => ProviderError::Refused { said, plan: None },
        429 if said.contains("concurrent") => ProviderError::TooManyAwake { said },
        404 if refused.body["code"] == 404 => ProviderError::Gone,
        _ => refused.busy(said),
    }
}

async fn done(asked: RequestBuilder) -> Result<(), Refused> {
    http::sent(WHO, asked).await.map(drop)
}

/// What a command did, from the messages it is told in: each a byte of flags,
/// its length in four, and JSON.
fn ran(mut told: &[u8]) -> Result<RunOutput, ProviderError> {
    let mut ran = RunOutput::default();
    let mut ended = false;
    while let Some((head, rest)) = told.split_first_chunk::<5>() {
        let length = u32::from_be_bytes([head[1], head[2], head[3], head[4]]) as usize;
        let Some((message, rest)) = rest.split_at_checked(length) else {
            break;
        };
        told = rest;
        let message: Value = http::read(WHO, message).map_err(error)?;
        if let Some(why) = message["error"]["message"].as_str() {
            return Err(ProviderError::busy(why));
        }
        let event = &message["event"];
        for (name, output) in [("stdout", &mut ran.stdout), ("stderr", &mut ran.stderr)] {
            let part = event["data"][name].as_str().unwrap_or_default();
            let part = STANDARD
                .decode(part)
                .map_err(|why| ProviderError::busy(why.to_string()))?;
            output.extend(part);
        }
        if let Some(end) = event["end"].as_object() {
            ended = true;
            // It leaves out a zero.
            let code = end.get("exitCode").and_then(Value::as_i64).unwrap_or(0);
            ran.exit_code = code as i32;
        }
    }
    match ended {
        true => Ok(ran),
        false => Err(ProviderError::busy("what the command did was not said")),
    }
}

#[async_trait]
impl SandboxProvider for E2b {
    fn facts(&self) -> Facts {
        Facts {
            deadline: Some(DEADLINE),
            sleeps_itself: None,
            stays_awake: None,
            links_with: None,
            idle: IDLE,
            memory: None,
            touch_every: None,
            counts_refused: false,
            default_size: SIZES[1],
            sizes: SIZES.into(),
            resizes: false,
            base: Some(base::image().to_owned()),
            updates: None,
        }
    }

    /// E2B does not say whose a key is, but in the names of what it makes.
    /// Building what machines are made from is begun with that, so that it is
    /// there by the first task.
    async fn check(&self) -> Result<Account, ProviderError> {
        let template = self.template(self.facts().default_size).await?;
        Ok(Account {
            label: template.team,
        })
    }

    /// E2B keeps a week of what happened, so a month is not to be had.
    async fn usage(&self, since: Since) -> Result<Usage, ProviderError> {
        let mut ran = self.ended(since.week).await?;
        ran.extend(self.running().await?);
        let spent = |from| http::micros(ran.iter().map(|ran| ran.dollars(from)).sum());
        Ok(Usage {
            spent: [Some(spent(since.today)), Some(spent(since.week)), None],
            is_reckoned: true,
            ..Usage::default()
        })
    }

    fn billing_page(&self, _: &str) -> Option<String> {
        Some("https://console.e2b.dev/?tab=billing".into())
    }

    async fn list(&self) -> Result<Listing, ProviderError> {
        let ours = format!("{OURS}=1");
        let sandboxes: Vec<Sandbox> = self
            .all(&["v2", "sandboxes"], &[("metadata", &ours)])
            .await?;
        let snapshots: Vec<Snapshot> = self.all(&["snapshots"], &[]).await?;
        Ok(Listing {
            machines: sandboxes.into_iter().filter_map(Sandbox::machine).collect(),
            copies: snapshots.into_iter().filter_map(Snapshot::copy).collect(),
        })
    }

    async fn create(
        &self,
        name: &MachineName,
        from: &From,
        size: Size,
        repository: &str,
    ) -> Result<Machine, ProviderError> {
        // E2B does not say for how long it knows a create asked for again,
        // and knows it only at the same size.
        if let Some(machine) = self.named(name).await? {
            return Ok(machine);
        }
        let template = match from {
            From::Base if self.template(size).await?.ready => template_name(size),
            From::Base => {
                return Err(ProviderError::Busy {
                    retry_after: Some(LOOK_AGAIN),
                    said: "E2B is building what its sandboxes start from. That takes about two \
                           minutes, once."
                        .into(),
                    quoted: false,
                });
            }
            From::Copy(copy) => copy.0.clone(),
        };
        // A refusal is answered again to the same key, whatever has changed
        // since: the person may have paid, or made room.
        let now = jiff::Timestamp::now().as_second();
        let key = format!("{name}-{}", now / KNOWN_FOR.as_secs() as i64);
        let mut noted = json!({OURS: "1", NAME: name.0});
        if !repository.is_empty() {
            noted[REPOSITORY] = json!(repository);
        }
        let asked = self
            .ask(Method::POST, &["v2", "sandboxes"])
            .timeout(WORKS_WITHIN)
            .header("Idempotency-Key", key)
            .json(&json!({
                "templateID": template,
                "timeout": DEADLINE.as_secs(),
                // Not said, it is deleted when its time is up.
                "autoPause": true,
                "metadata": noted,
            }));
        let made: Made = match http::answer(WHO, asked).await {
            Ok(made) => made,
            // Another device asked for it at another size, just now.
            Err(refused) if refused.text("error_code") == "idempotency_request_mismatch" => {
                let there = self.named(name).await?;
                return there.ok_or_else(|| ProviderError::busy("it is being made"));
            }
            Err(refused) => return Err(error(refused)),
        };
        Ok(Machine {
            id: MachineRef(made.id),
            name: name.clone(),
            power: Power::Running,
            said: "running".into(),
            made_at: None,
            asleep_since: None,
            takes: None,
            repository: repository.to_owned(),
            ran_out: false,
        })
    }

    async fn start(&self, id: &MachineRef, _: Size) -> Result<(), ProviderError> {
        let asked = self
            .ask(Method::POST, &["v2", "sandboxes", &id.0, "connect"])
            .timeout(WORKS_WITHIN)
            .json(&json!({"timeout": DEADLINE.as_secs()}));
        done(asked).await.map_err(error)
    }

    async fn stop(&self, id: &MachineRef) -> Result<(), ProviderError> {
        let asked = self
            .ask(Method::POST, &["sandboxes", &id.0, "pause"])
            .timeout(WORKS_WITHIN)
            .json(&json!({}));
        match done(asked).await {
            Err(refused) if refused.status == 409 => Ok(()),
            other => other.map_err(error),
        }
    }

    async fn delete(&self, id: &MachineRef) -> Result<(), ProviderError> {
        self.erase(&["sandboxes", &id.0]).await
    }

    async fn set_deadline(&self, id: &MachineRef, from_now: Duration) -> Result<(), ProviderError> {
        let asked = self
            .ask(Method::POST, &["sandboxes", &id.0, "timeout"])
            .json(&json!({"timeout": from_now.as_secs()}));
        match done(asked).await.map_err(error) {
            // It says so of one that sleeps too.
            Err(ProviderError::Gone) => {
                self.info(&id.0).await?;
                Err(ProviderError::busy("it is asleep"))
            }
            other => other,
        }
    }

    async fn run(
        &self,
        id: &MachineRef,
        script: &str,
        input: &[u8],
    ) -> Result<RunOutput, ProviderError> {
        let sandbox = self.info(&id.0).await?;
        if sandbox.power() != Power::Running {
            return Err(ProviderError::busy("it is asleep"));
        }
        // Its input goes by a file: a command's own is written to in calls of
        // their own, once it runs.
        let file = base::input_file();
        let written = self
            .ask_inside(&sandbox, "files")
            .query(&[("path", file.as_str()), ("username", "root")])
            .header("Content-Type", "application/octet-stream")
            // Left out where there is nothing, and refused without.
            .header("Content-Length", input.len())
            .body(input.to_vec());
        done(written).await.map_err(error)?;
        let asked = json!({
            "process": {"cmd": "/bin/sh", "args": ["-c", WITH_INPUT, "sh", script, file]},
            "stdin": false,
        });
        let asked = asked.to_string().into_bytes();
        let mut message = vec![0];
        message.extend((asked.len() as u32).to_be_bytes());
        message.extend(asked);
        let asked = self
            .ask_inside(&sandbox, "process.Process/Start")
            .timeout(ANSWERS_WITHIN + RUN_WITHIN)
            .header("Content-Type", "application/connect+json")
            .header("Connect-Protocol-Version", "1")
            .header("Connect-Timeout-Ms", RUN_WITHIN.as_millis() as u64)
            // Seconds between signs of life, without which it is cut off.
            .header("Keepalive-Ping-Interval", "50")
            .body(message);
        let (_, told) = http::sent(WHO, asked).await.map_err(error)?;
        ran(&told)
    }

    /// The machine goes once its disk is kept: E2B would have it run on.
    async fn save_copy(
        &self,
        id: &MachineRef,
        name: &CopyName,
    ) -> Result<SavedCopy, ProviderError> {
        let asked = self
            .ask(Method::POST, &["sandboxes", &id.0, "snapshots"])
            .timeout(WORKS_WITHIN)
            // Of its files alone: what ran on it is no part of a copy.
            .json(&json!({"name": name.0, "memory": false}));
        let saved: Option<Snapshot> = match http::answer(WHO, asked).await.map_err(error) {
            Ok(saved) => Some(saved),
            // Saved before, and the answer lost.
            Err(ProviderError::Gone) => {
                let known = [("name", name.0.as_str())];
                self.all(&["snapshots"], &known).await?.pop()
            }
            Err(error) => return Err(error),
        };
        let saved = saved.and_then(Snapshot::copy).ok_or(ProviderError::Gone)?;
        self.delete(id).await?;
        Ok(saved)
    }

    /// Refused for as long as a machine made from it is there, asleep or not.
    async fn delete_copy(&self, copy: &CopyRef) -> Result<(), ProviderError> {
        self.erase(&["templates", &copy.0]).await
    }
}
