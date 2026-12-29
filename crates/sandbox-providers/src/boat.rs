//! boat.dev, by its public HTTP API: <https://docs.boat.dev/api/v1>.

use std::time::Duration;

use async_trait::async_trait;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use reqwest::{Client, Method, RequestBuilder};
use sandbox_core::device::Ms;
use sandbox_core::provider::{
    Account, Allowance, CopyName, CopyRef, Facts, From, Listing, Machine, MachineName, MachineRef,
    Plan, Power, ProviderError, RunOutput, SavedCopy, Since, Size, Usage,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::json;

use crate::SandboxProvider;
use crate::http::{self, ANSWERS_WITHIN, MOST_PAGES, Refused, ms};

const API: &str = "https://boat.dev/api/v1";

/// boat stops a machine this long after it was started or last asked to go
/// on: the most a trial allows, and what a machine that lost its daemon costs
/// at most.
const DEADLINE: Duration = Duration::from_secs(2 * 60 * 60);
/// Longer than at a provider that wakes one as it was within seconds: boat is
/// slow to wake one that slept long, and what was running there is lost about
/// ten minutes into its sleep.
const IDLE: Duration = Duration::from_secs(10 * 60);
/// Not promised: boat may let a stopped machine go sooner.
const MEMORY: Duration = Duration::from_secs(10 * 60);
/// boat keeps a stopped machine's disk for at least fourteen days.
const TOUCH_EVERY: Duration = Duration::from_secs(10 * 24 * 60 * 60);

/// boat gives its command the machine's own key only in the shell of the
/// machine's user, where a service has none.
const SLEEP: &str = "runuser -l user -c 'boat stop self --exact'";
const STAY_AWAKE: &str = "runuser -l user -c 'boat extend self --ttl 7200'";

/// boat's machines, by its words for them, smallest first.
const SIZES: [(&str, Size); 4] = [
    ("small", size(2, 4)),
    ("default", size(4, 8)),
    ("large", size(8, 16)),
    ("xlarge", size(16, 32)),
];

/// What amux made is found by its labels: a machine made from another takes
/// labels with it as it is made, and a name only afterwards.
const OURS: &str = "amux";
const NAME: &str = "amux-name";
const COPY: &str = "amux-copy";
const REPOSITORY: &str = "amux-repository";

/// The longest boat lets one command run.
const RUN_WITHIN: u64 = 600;

const fn size(cpus: u32, memory_gb: u32) -> Size {
    Size { cpus, memory_gb }
}

/// An account at boat, opened with a key made there.
pub struct Boat {
    http: Client,
    api: String,
    key: String,
}

impl Boat {
    pub fn new(key: &str) -> Self {
        Self::at(API, key)
    }

    /// One that answers somewhere else, as a test's does.
    pub fn at(api: &str, key: &str) -> Self {
        Boat {
            http: http::client(),
            api: api.to_owned(),
            key: key.to_owned(),
        }
    }

    fn ask(&self, method: Method, path: &str) -> RequestBuilder {
        self.http
            .request(method, format!("{}/{path}", self.api))
            .bearer_auth(&self.key)
            .timeout(ANSWERS_WITHIN)
    }

    async fn limits(&self) -> Result<Limits, ProviderError> {
        let asked = self.ask(Method::GET, "limits");
        answer(asked).await.map_err(error)
    }

    /// What everything amux made cost since `from`, at boat's list price.
    async fn spent(&self, from: Ms) -> Result<u64, ProviderError> {
        let label = format!("label:{OURS}");
        let asked = self
            .ask(Method::GET, "usage")
            .query(&[("groupBy", &*label), ("since", &*http::time(from))]);
        let used: Used = answer(asked).await.map_err(error)?;
        let ours = used
            .groups
            .iter()
            .find(|group| group.value.as_deref() == Some("1"));
        Ok(http::micros(ours.map_or(0.0, |ours| ours.dollars)))
    }

    async fn info(&self, id: &str) -> Result<Sandbox, ProviderError> {
        let asked = self.ask(Method::GET, &format!("sandboxes/{id}"));
        let one: One = answer(asked).await.map_err(error)?;
        Ok(one.sandbox)
    }

    /// Everything with the label `label`, over all its pages.
    async fn labelled(&self, label: &str) -> Result<Vec<Sandbox>, ProviderError> {
        let mut all = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..MOST_PAGES {
            let mut asked = self
                .ask(Method::GET, "sandboxes")
                // Oldest first, so one made meanwhile is on a later page.
                .query(&[("limit", "200"), ("sort", "asc"), ("label", label)]);
            if let Some(cursor) = &cursor {
                asked = asked.query(&[("cursor", cursor)]);
            }
            let page: Page = answer(asked).await.map_err(error)?;
            all.extend(page.sandboxes.into_iter().filter(Sandbox::exists));
            cursor = page.page_info.next_cursor;
            if !page.page_info.has_more {
                return Ok(all);
            }
            if cursor.is_none() {
                break;
            }
        }
        Err(ProviderError::busy("its list does not end"))
    }

    async fn named(&self, name: &MachineName) -> Result<Option<Machine>, ProviderError> {
        let found = self.labelled(&format!("{NAME}={name}")).await?;
        Ok(found.into_iter().find_map(Sandbox::machine))
    }

    /// Why boat would not start one. A size its plan has not says nothing of
    /// the next, and its refusal does not say which plan that is.
    async fn refuses(&self, refused: Refused) -> ProviderError {
        let too_large = [
            "machine_class_plan_required",
            "trial_machine_class_not_allowed",
        ];
        if !too_large.contains(&code(&refused)) {
            return error(refused);
        }
        let dollars = self.limits().await.ok().and_then(|it| it.dollars());
        ProviderError::Refused {
            said: refused.text("message").to_owned(),
            plan: Some(Plan {
                dollars: dollars.map(|it| it as u32),
                holds: None,
            }),
        }
    }

    async fn stop_whole(&self, id: &str) -> Result<(), ProviderError> {
        // Not exact, a stop leaves out what was written through memory, as
        // SQLite writes.
        let asked = self
            .ask(Method::POST, &format!("sandboxes/{id}/stop"))
            .json(&json!({"exact": true}));
        done(asked).await.map_err(error)
    }

    async fn erase(&self, id: &str) -> Result<(), ProviderError> {
        let asked = self
            .ask(Method::DELETE, &format!("sandboxes/{id}"))
            .header("X-Ascii-Confirm-Delete", id);
        match done(asked).await.map_err(error) {
            Err(ProviderError::Gone) => Ok(()),
            other => other,
        }
    }
}

#[derive(Deserialize)]
struct Me {
    user: User,
}

#[derive(Deserialize)]
struct User {
    login: String,
    email: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Limits {
    /// `trial` before anything was paid.
    sandbox_plan_key: Option<String>,
    sandbox_plan_dollars: Option<f64>,
    #[serde(default)]
    plan_included: Option<Included>,
    #[serde(default)]
    machine_types: Vec<MachineType>,
}

impl Limits {
    /// What the plan costs a month, where the account pays for one.
    fn dollars(&self) -> Option<f64> {
        let is_trial = self.sandbox_plan_key.as_deref() == Some("trial");
        self.sandbox_plan_dollars
            .filter(|dollars| *dollars > 0.0 && !is_trial)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Included {
    vm_hours: f64,
    vm_hours_remaining: f64,
    period_end: Option<String>,
}

#[derive(Deserialize)]
struct MachineType {
    r#type: String,
    available: bool,
}

#[derive(Deserialize)]
struct Used {
    groups: Vec<Group>,
}

#[derive(Deserialize)]
struct Group {
    value: Option<String>,
    dollars: f64,
}

#[derive(Deserialize)]
struct One {
    sandbox: Sandbox,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page {
    sandboxes: Vec<Sandbox>,
    page_info: PageInfo,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageInfo {
    next_cursor: Option<String>,
    has_more: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Sandbox {
    id: String,
    state: String,
    #[serde(default)]
    r#type: Option<String>,
    #[serde(default)]
    labels: Option<std::collections::BTreeMap<String, String>>,
    /// Why it is in error.
    #[serde(default)]
    error: Option<String>,
    /// Its disk was cleared, though it is still listed.
    #[serde(default)]
    data_expired_at: Option<String>,
    #[serde(default)]
    created_at: Option<String>,
    #[serde(default)]
    stopped_at: Option<String>,
}

impl Sandbox {
    fn exists(&self) -> bool {
        self.state != "cancelled" && self.data_expired_at.is_none()
    }

    fn label(&self, label: &str) -> Option<&String> {
        self.labels.as_ref()?.get(label)
    }

    fn power(&self) -> Power {
        match self.state.as_str() {
            "ready" | "idle" | "running" => Power::Running,
            "archiving" => Power::Stopping,
            "archived" => Power::Asleep,
            "error" => Power::Broken,
            // It has a machine before it has its files, and runs nothing
            // until it has both.
            _ => Power::Starting,
        }
    }

    /// None for a copy.
    fn machine(self) -> Option<Machine> {
        if self.label(COPY).is_some() {
            return None;
        }
        Some(Machine {
            name: MachineName(self.label(NAME)?.clone()),
            power: self.power(),
            repository: self.label(REPOSITORY).cloned().unwrap_or_default(),
            id: MachineRef(self.id),
            made_at: ms(self.created_at.as_deref()),
            asleep_since: ms(self.stopped_at.as_deref()),
            takes: None,
            ran_out: false,
            said: self.error.unwrap_or(self.state),
        })
    }

    fn copy(&self) -> Option<SavedCopy> {
        Some(SavedCopy {
            id: CopyRef(self.id.clone()),
            name: CopyName(self.label(COPY)?.clone()),
            idle_since: ms(self.stopped_at.as_deref()),
            disk_bytes: None,
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Ran {
    exit_code: Option<i32>,
    stdout: String,
    stderr: String,
    timed_out: bool,
}

/// boat's own word for why it refused; empty where something else on the way
/// answered.
fn code(refused: &Refused) -> &str {
    refused.text("code")
}

fn error(refused: Refused) -> ProviderError {
    let mut said = refused.text("message").to_owned();
    if said.is_empty() {
        said.clone_from(&refused.otherwise);
    }
    match (refused.status, code(&refused)) {
        // A key that has ended, or was made for something narrower.
        (401, _) => ProviderError::SignIn { said },
        (403, code) if code.starts_with("api_key_") => ProviderError::SignIn { said },
        (402 | 403, code) if !code.is_empty() => ProviderError::Plan { said },
        (_, "trial_auto_stop_required" | "trial_compute_limit_reached" | "type_too_small") => {
            ProviderError::Plan { said }
        }
        (429, "limit_reached" | "member_limit_reached") => ProviderError::TooManyAwake { said },
        (404, "not_found") | (409, "snapshot_data_expired") => ProviderError::Gone,
        (400 | 422, _) => ProviderError::Refused { said, plan: None },
        _ => {
            let details = &refused.body["error"]["details"];
            let within = [&details["retryAfterSeconds"], &details["retryAfter"]];
            let seconds = within.iter().find_map(|seconds| seconds.as_u64());
            let retry_after = refused.retry_after.or(seconds.map(Duration::from_secs));
            // Of its refusals only that of a start says which window is full.
            match retry_after.filter(|_| details["window"].is_string()) {
                Some(retry_after) => ProviderError::StartsUsed { retry_after, said },
                None => ProviderError::Busy {
                    retry_after,
                    quoted: said != refused.otherwise,
                    said,
                },
            }
        }
    }
}

async fn done(asked: RequestBuilder) -> Result<(), Refused> {
    http::sent("boat", asked).await.map(drop)
}

async fn answer<T: DeserializeOwned>(asked: RequestBuilder) -> Result<T, Refused> {
    http::answer("boat", asked).await
}

/// The smallest of boat's machines with the memory asked for.
fn word(wanted: Size) -> &'static str {
    let fits = SIZES
        .iter()
        .find(|(_, size)| size.memory_gb >= wanted.memory_gb);
    fits.unwrap_or(&SIZES[SIZES.len() - 1]).0
}

/// `text` as one word of a shell's.
fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

#[async_trait]
impl SandboxProvider for Boat {
    fn facts(&self) -> Facts {
        Facts {
            deadline: Some(DEADLINE),
            sleeps_itself: Some(SLEEP.to_owned()),
            stays_awake: Some(STAY_AWAKE.to_owned()),
            links_with: None,
            idle: IDLE,
            memory: Some(MEMORY),
            touch_every: Some(TOUCH_EVERY),
            counts_refused: true,
            default_size: SIZES[1].1,
            sizes: SIZES.map(|(_, size)| size).into(),
            resizes: true,
            base: None,
            updates: None,
        }
    }

    async fn check(&self) -> Result<Account, ProviderError> {
        let me: Me = answer(self.ask(Method::GET, "me")).await.map_err(error)?;
        Ok(Account {
            label: me.user.email.unwrap_or(me.user.login),
        })
    }

    async fn sizes(&self) -> Result<Vec<Size>, ProviderError> {
        let types = self.limits().await?.machine_types;
        let has = |word: &str| types.iter().any(|it| it.r#type == word && it.available);
        let sizes = SIZES.iter().filter(|(word, _)| has(word));
        Ok(sizes.map(|(_, size)| *size).collect())
    }

    async fn usage(&self, since: Since) -> Result<Usage, ProviderError> {
        let limits = self.limits().await?;
        let [today, week, month] = since.each(|from| self.spent(from));
        let plan = limits.dollars().map(|cost| format!("${cost} plan"));
        let left = limits.plan_included.and_then(|has| {
            Some(Allowance {
                hours_left: has.vm_hours_remaining,
                hours: has.vm_hours,
                renews_at: ms(has.period_end.as_deref())?,
            })
        });
        Ok(Usage {
            plan,
            spent: [Some(today.await?), Some(week.await?), Some(month.await?)],
            is_reckoned: false,
            left,
        })
    }

    fn billing_page(&self, _: &str) -> Option<String> {
        Some("https://boat.dev/dashboard?tab=billing".into())
    }

    async fn list(&self) -> Result<Listing, ProviderError> {
        let all = self.labelled(&format!("{OURS}=1")).await?;
        Ok(Listing {
            copies: all.iter().filter_map(Sandbox::copy).collect(),
            machines: all.into_iter().filter_map(Sandbox::machine).collect(),
        })
    }

    async fn create(
        &self,
        name: &MachineName,
        from: &From,
        size: Size,
        repository: &str,
    ) -> Result<Machine, ProviderError> {
        // boat knows a create asked for again only for a day, and only at
        // the same size.
        if let Some(machine) = self.named(name).await? {
            return Ok(machine);
        }
        let mut asked = json!({
            "type": word(size),
            "ttlSeconds": DEADLINE.as_secs(),
            "labels": {OURS: "1", NAME: name.0},
        });
        if !repository.is_empty() {
            asked["labels"][REPOSITORY] = json!(repository);
        }
        let path = match from {
            From::Base => {
                asked["name"] = json!(name.0);
                "sandboxes".to_owned()
            }
            From::Copy(copy) => {
                // A copy of one that still runs lacks its last minute.
                if self.info(&copy.0).await?.power() != Power::Asleep {
                    self.stop_whole(&copy.0).await?;
                    return Err(ProviderError::busy("the copy is still being saved"));
                }
                format!("sandboxes/{}/fork", copy.0)
            }
        };
        let asked = self
            .ask(Method::POST, &path)
            .header("Idempotency-Key", &name.0)
            .json(&asked);
        let made: One = match answer(asked).await {
            Ok(made) => made,
            // Another device asked for it at another size, just now.
            Err(refused) if code(&refused) == "idempotency_key_reused" => {
                let there = self.named(name).await?;
                return there.ok_or_else(|| ProviderError::busy("it is being made"));
            }
            Err(refused) => return Err(self.refuses(refused).await),
        };
        if matches!(from, From::Copy(_)) {
            // For whoever looks at boat's own page. Nothing here reads it.
            let path = format!("sandboxes/{}", made.sandbox.id);
            let _ = done(
                self.ask(Method::PATCH, &path)
                    .json(&json!({"name": name.0})),
            )
            .await;
        }
        Ok(Machine {
            name: name.clone(),
            power: made.sandbox.power(),
            id: MachineRef(made.sandbox.id),
            made_at: ms(made.sandbox.created_at.as_deref()),
            asleep_since: None,
            takes: None,
            repository: repository.to_owned(),
            ran_out: false,
            said: made.sandbox.state,
        })
    }

    async fn start(&self, id: &MachineRef, size: Size) -> Result<(), ProviderError> {
        let there = self.info(&id.0).await?;
        if matches!(there.power(), Power::Running | Power::Starting) {
            return Ok(());
        }
        let mut asked = json!({"ttlSeconds": DEADLINE.as_secs()});
        // Named at all, a size may cost the machine its memory.
        if there.r#type.as_deref() != Some(word(size)) {
            asked["type"] = json!(word(size));
        }
        let asked = self
            .ask(Method::POST, &format!("sandboxes/{}/resume", id.0))
            .json(&asked);
        match done(asked).await {
            Err(refused)
                if matches!(
                    code(&refused),
                    "sandbox_running_stop_first" | "sandbox_resuming"
                ) =>
            {
                Ok(())
            }
            Err(refused) => Err(self.refuses(refused).await),
            Ok(()) => Ok(()),
        }
    }

    async fn stop(&self, id: &MachineRef) -> Result<(), ProviderError> {
        self.stop_whole(&id.0).await
    }

    async fn delete(&self, id: &MachineRef) -> Result<(), ProviderError> {
        // One saved as a copy is that copy, and goes with it.
        match self.info(&id.0).await {
            Ok(there) if there.copy().is_some() => Ok(()),
            Ok(_) => self.erase(&id.0).await,
            Err(ProviderError::Gone) => Ok(()),
            Err(error) => Err(error),
        }
    }

    async fn set_deadline(&self, id: &MachineRef, from_now: Duration) -> Result<(), ProviderError> {
        let asked = self
            .ask(Method::PATCH, &format!("sandboxes/{}", id.0))
            .json(&json!({"ttlSeconds": from_now.as_secs()}));
        done(asked).await.map_err(error)
    }

    async fn run(
        &self,
        id: &MachineRef,
        script: &str,
        input: &[u8],
    ) -> Result<RunOutput, ProviderError> {
        // boat takes its input as text, and keeps the command it was given
        // for a day, though not the input.
        let asked = json!({
            "command": format!("base64 -d | sh -c {}", quoted(script)),
            "stdin": STANDARD.encode(input),
            "user": "root",
            "timeoutSeconds": RUN_WITHIN,
        });
        let asked = self
            .ask(Method::POST, &format!("sandboxes/{}/commands", id.0))
            // boat waits up to a minute for a machine that is starting.
            .timeout(ANSWERS_WITHIN + Duration::from_secs(RUN_WITHIN))
            .json(&asked);
        let ran: Ran = answer(asked).await.map_err(error)?;
        if ran.timed_out {
            return Err(ProviderError::busy("it took longer than boat waits for"));
        }
        Ok(RunOutput {
            exit_code: ran.exit_code.unwrap_or(-1),
            stdout: ran.stdout.into_bytes(),
            stderr: ran.stderr.into_bytes(),
        })
    }

    /// boat keeps disks by name only on its dearer plans, so the copy is the
    /// machine itself, stopped.
    async fn save_copy(
        &self,
        id: &MachineRef,
        name: &CopyName,
    ) -> Result<SavedCopy, ProviderError> {
        let asked = self
            .ask(Method::PATCH, &format!("sandboxes/{}", id.0))
            .json(&json!({"name": name.0, "labels": {OURS: "1", COPY: name.0}}));
        done(asked).await.map_err(error)?;
        self.stop_whole(&id.0).await?;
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
