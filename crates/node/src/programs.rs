//! This host's own coding tools and `gh`: signing one in, having it update
//! itself, and what its entry says of both.
//!
//! The person may be anywhere. The program signs in here and keeps the
//! sign-in where it does; amux passes on its page and what its person brings
//! back from it.

use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Mutex;
use std::time::Duration;

use futures_util::StreamExt as _;
use futures_util::stream::BoxStream;
use serde_json::Value;
use sign_ins::{ANTIGRAVITY, CLAUDE, CODEX, GITHUB, GROK, version};
use tokio::io::{AsyncBufReadExt as _, BufReader};
use tokio::process::Command;
use tokio::sync::mpsc;
use wire::program_sign_in_card::State;
use wire::update_program_response::State as Update;
use wire::{ErrorCode, GitHubOnHost, SignInProgramResponse, SignInState, UpdateProgramResponse};

use crate::grpc::{EventStream, wire_error};
use crate::offers::Running;
use crate::runtime::{Launch, ProfileRuntime};
use crate::shared::sign_ins::{Answers, From, failed, state_of};

const DAY_MS: i64 = 24 * 60 * 60 * 1000;
/// How long asking for a newest version may take.
const ASKED_WITHIN: Duration = Duration::from_secs(20);
/// How long `gh` may take to say what it holds.
const GITHUB_WITHIN: Duration = Duration::from_secs(10);
/// How long a program may take to update itself.
const UPDATED_WITHIN: Duration = Duration::from_secs(10 * 60);
/// How old an answer may be when a person looks again.
const LOOKED_MS: i64 = 10_000;

/// Where each program says which version is its newest.
#[derive(Clone, Debug)]
pub struct Sites {
    /// npm's registry, for the programs that are published there.
    pub npm: String,
    pub antigravity: String,
    pub homebrew: String,
}

impl Default for Sites {
    fn default() -> Self {
        Self {
            npm: "https://registry.npmjs.org".to_owned(),
            // The address its own updater reads.
            antigravity: "https://antigravity-cli-auto-updater-974169037036.us-central1.run.app"
                .to_owned(),
            homebrew: "https://formulae.brew.sh".to_owned(),
        }
    }
}

/// What this host knows of its programs beyond what they offer.
#[derive(Default)]
pub(crate) struct Programs {
    github: Mutex<Option<GitHubOnHost>>,
    /// The newest version of each, and when it was asked for.
    newest: Mutex<HashMap<String, (Option<String>, i64)>>,
    updating: Mutex<HashSet<String>>,
}

impl Programs {
    pub(crate) fn github(&self) -> Option<GitHubOnHost> {
        let mut github = self.github.lock().unwrap().clone()?;
        github.newest_version = self.newer(GITHUB, &github.version);
        Some(github)
    }

    /// The newest version of `program` where `installed` is older.
    pub(crate) fn newer(&self, program: &str, installed: &str) -> String {
        let newest = self.newest.lock().unwrap();
        let newest = newest
            .get(program)
            .and_then(|(newest, _)| newest.as_deref());
        let newer = newest.and_then(|newest| version::newer(installed, newest));
        newer.unwrap_or_default().to_owned()
    }
}

/// A program as it is started here.
struct Tool {
    path: PathBuf,
    env: HashMap<String, String>,
}

impl Tool {
    fn command(&self) -> Command {
        let mut command = Command::new(&self.path);
        command.envs(&self.env).stdin(Stdio::null());
        if let Some(path) = os::paths::Lookup::new(&self.env).refreshed_path() {
            command.env("PATH", path);
        }
        command
    }

    /// The package manager that put it here, for one that is Homebrew's.
    fn homebrew(&self) -> Option<PathBuf> {
        let real = self.path.canonicalize().ok()?;
        let in_cellar = real.components().any(|part| part.as_os_str() == "Cellar");
        in_cellar.then(|| found(&self.env, "brew")).flatten()
    }
}

fn found(env: &HashMap<String, String>, command: &str) -> Option<PathBuf> {
    os::paths::Lookup::new(env).find(OsStr::new(command))
}

/// `program`, where it is installed.
fn tool(launch: &Launch, program: &str) -> Option<Tool> {
    let env = &launch.provider_env;
    let command = match program {
        CLAUDE => &launch.claude_command,
        CODEX => &launch.codex_command,
        GITHUB => "gh",
        agent => {
            let agent = launch.agents.iter().find(|known| known.id == agent)?;
            return Some(Tool {
                path: agent.find(env)?,
                env: agent.environment(env),
            });
        }
    };
    let path = found(env, command)?;
    Some(Tool {
        path,
        env: env.clone(),
    })
}

/// The helper's arguments and environment for `program`: what it is started
/// as, wherever that is found.
pub(crate) fn started_as(launch: &Launch, program: &str) -> (String, HashMap<String, String>) {
    let env = launch.provider_env.clone();
    match program {
        CLAUDE => (launch.claude_command.clone(), env),
        CODEX => (launch.codex_command.clone(), env),
        GITHUB => ("gh".to_owned(), env),
        agent => match launch.agents.iter().find(|known| known.id == agent) {
            Some(known) => (known.command.clone(), known.environment(&env)),
            None => {
                let known = wire::agents::built_in(agent);
                (known.map_or(agent, |known| known.command).to_owned(), env)
            }
        },
    }
}

/// Whether `program` can be run here at all.
pub(crate) fn is_installed(launch: &Launch, program: &str) -> bool {
    tool(launch, program).is_some()
}

impl ProfileRuntime {
    /// Signs `program` in on this host, for itself. `here`: its person is at
    /// it, and gives up by hanging up.
    pub(crate) fn sign_in_here(
        &self,
        program: &str,
        here: bool,
        answers: Answers,
    ) -> Result<EventStream<SignInProgramResponse>, wire::Error> {
        if !matches!(program, CLAUDE | CODEX | GITHUB | ANTIGRAVITY | GROK) {
            return Err(wire_error(
                ErrorCode::InvalidArgument,
                format!("amux doesn’t sign {program} in: run its own command"),
            ));
        }
        match here {
            true => Ok(self.run_here(program, true, answers).map(Ok).boxed()),
            false => self.sign_in_apart(From::Here, program, answers),
        }
    }

    /// Signs `program` in on this machine for somebody elsewhere, or goes on
    /// with that where it is under way.
    pub(crate) fn sign_in_apart(
        &self,
        from: From,
        program: &str,
        answers: Answers,
    ) -> Result<EventStream<SignInProgramResponse>, wire::Error> {
        let awake = match self.sandboxed() {
            Some(sandboxed) => Some(sandboxed.enter()?),
            None => None,
        };
        let begin = |answers| {
            let (me, name) = (self.me(), program.to_owned());
            let is_sandbox = awake.is_some();
            let steps = async move {
                if is_sandbox {
                    let program = name.clone();
                    let ready = os::task::aside(move || sandbox_guest::programs::ready(&program));
                    if let Ok(Err(why)) = ready.await {
                        return futures_util::stream::iter([failed(why)]).boxed();
                    }
                }
                let Some(me) = me.upgrade() else {
                    return futures_util::stream::empty().boxed();
                };
                match from {
                    From::Here => me.run_here(&name, false, answers),
                    from => me.run_sign_in(&name, from, false, answers).boxed(),
                }
            };
            let steps = futures_util::stream::once(steps).flatten();
            // Not asleep until it is over.
            let steps = steps.map(move |step| {
                let _awake = &awake;
                step
            });
            steps.boxed()
        };
        Ok(self.signings.follow(from, program, answers, begin))
    }

    /// The program's own sign-in, done once this host's entry says so.
    fn run_here(
        &self,
        program: &str,
        in_front: bool,
        answers: Answers,
    ) -> BoxStream<'static, SignInProgramResponse> {
        let (me, program) = (self.me(), program.to_owned());
        self.run_sign_in(&program, From::Here, in_front, answers)
            .then(move |step| {
                let done = matches!(state_of(&step), Some(State::Done(_)));
                let me = me.upgrade().filter(|_| done);
                let program = program.clone();
                async move {
                    if let Some(me) = me {
                        me.rest_signed_out(Some(&program)).await;
                        me.look_at(&program, 0).await;
                    }
                    step
                }
            })
            .boxed()
    }

    /// Has the agents here that are signed out, of `program` or of any, start
    /// their provider afresh with their next message: one that runs may never
    /// look for a sign-in again.
    pub(crate) async fn rest_signed_out(&self, program: Option<&str>) {
        let own = self.host().as_bytes().to_vec();
        let rows = self.read_store(|store| store.agents()).await;
        let Ok(Ok(rows)) = rows else { return };
        let is_out = |row: &store::AgentRow| {
            let sign_in = row.snapshot.as_ref().and_then(|it| it.sign_in.as_ref());
            let state = sign_in.map(wire::SignIn::state).unwrap_or_default();
            matches!(state, SignInState::SignedOut | SignInState::Failed)
        };
        let ours = rows.into_iter().filter(|row| {
            row.agent.host == own
                && row.parent.is_none()
                && program.is_none_or(|program| row.provider == program)
                && is_out(row)
        });
        for row in ours {
            let id = crate::AgentId::from_slice(&row.agent.agent).ok();
            let Some(handle) = id.and_then(|id| self.handle(id)) else {
                continue;
            };
            let rest = wire::CtlFrame {
                of: Some(wire::ctl_frame::Of::Rest(wire::Rest {})),
            };
            let within = Duration::from_millis(self.launch().ctl_write_ms.unsigned_abs());
            handle.write_ctl(&rest, within).await;
        }
    }

    /// Reads again what `program` is signed in to, and which version it is,
    /// where that was read more than `fresh_ms` ago.
    async fn look_at(&self, program: &str, fresh_ms: i64) {
        if program == GITHUB {
            return self.look_at_github().await;
        }
        if !self.offers().ask_again(program, self.clock_now(), fresh_ms) {
            return;
        }
        match wire::agents::own_provider(program) {
            Some(_) => {
                self.signed_in_since(program).await;
            }
            None => self.ask_agent_now(program).await,
        }
    }

    /// This host's own sign-in to GitHub, as `gh` has it.
    pub(crate) async fn github_token_here(&self) -> Option<String> {
        github_token(&tool(&self.launch(), GITHUB)?).await
    }

    pub(crate) async fn look_at_github(&self) {
        let github = match tool(&self.launch(), GITHUB) {
            Some(gh) => github(&gh).await,
            None => GitHubOnHost::default(),
        };
        let before = self.programs.github.lock().unwrap().replace(github.clone());
        if before != Some(github) {
            self.tell_own_host();
        }
    }

    /// Looks at every program again, as a person does, in the background.
    pub(crate) fn check_programs(&self) {
        let launch = self.launch();
        let own = wire::agents::own().map(|own| own.id.to_owned());
        let agents = launch.agents.iter().map(|agent| agent.id.clone());
        for program in own.chain(agents).chain([GITHUB.to_owned()]) {
            if !is_installed(&launch, &program) {
                continue;
            }
            let me = self.me();
            tokio::spawn(async move {
                let Some(me) = me.upgrade() else { return };
                tokio::join!(me.look_at(&program, LOOKED_MS), me.look_for_newer(&program));
            });
        }
    }

    /// Asks which version of `program` is the newest, once a day.
    async fn look_for_newer(&self, program: &str) {
        let now = self.clock_now();
        let asked = |(_, at): &(Option<String>, i64)| now.saturating_sub(*at) < DAY_MS;
        {
            let mut newest = self.programs.newest.lock().unwrap();
            if newest.get(program).is_some_and(asked) {
                return;
            }
            newest.entry(program.to_owned()).or_default().1 = now;
        }
        let launch = self.launch();
        let Some(tool) = tool(&launch, program) else {
            return;
        };
        let found = tokio::time::timeout(ASKED_WITHIN, newest(&launch.sites, program, &tool));
        let Ok(Some(found)) = found.await else {
            tracing::info!(program, "its newest version could not be found out");
            return;
        };
        let mut newest = self.programs.newest.lock().unwrap();
        newest.insert(program.to_owned(), (Some(found), now));
        drop(newest);
        self.tell_own_host();
    }

    pub(crate) fn github_said(&self) -> Option<GitHubOnHost> {
        self.programs.github()
    }

    /// What this host's providers offer, each with the newer version there
    /// is of it.
    pub(crate) fn providers_said(&self) -> Vec<wire::ProviderOnHost> {
        let mut providers = self.offers().on_host(&self.launch());
        for offered in &mut providers {
            let installed = offered.descriptor.as_ref();
            let installed = installed.map(|it| it.version.as_str()).unwrap_or_default();
            offered.newest_version = self.programs.newer(&offered.provider, installed);
        }
        providers
    }

    /// The version of `program` this host last saw here.
    fn version_of(&self, program: &str) -> String {
        if program == GITHUB {
            return self.github_said().unwrap_or_default().version;
        }
        let providers = self.offers().on_host(&self.launch());
        let it = providers.into_iter().find(|it| it.provider == program);
        let said = it.and_then(|it| it.descriptor);
        said.unwrap_or_default().version
    }

    /// Has `program` update itself. It goes on without the call.
    pub(crate) fn update_program(
        &self,
        program: String,
    ) -> Result<EventStream<UpdateProgramResponse>, wire::Error> {
        let refused = |why: String| wire_error(ErrorCode::FailedPrecondition, why);
        let tool = tool(&self.launch(), &program)
            .ok_or_else(|| refused(format!("{program} is not installed here")))?;
        let command = update(&program, &tool)
            .ok_or_else(|| refused(format!("amux knows no way to update {program}")))?;
        if !(self.programs.updating.lock().unwrap()).insert(program.clone()) {
            return Err(refused("It’s being updated already.".to_owned()));
        }
        let (says, mut said) = mpsc::channel(16);
        let me = self.me();
        let before = self.version_of(&program);
        tokio::spawn(async move {
            let updated = tokio::time::timeout(UPDATED_WITHIN, updates(command, &says)).await;
            let mut updated = updated.unwrap_or_else(|_| Err("It took too long.".to_owned()));
            if let Some(me) = me.upgrade() {
                me.programs.updating.lock().unwrap().remove(&program);
                if let Ok(last) = &updated {
                    me.look_at(&program, 0).await;
                    // One held back by its channel or its installer ends well
                    // all the same.
                    if me.version_of(&program) == before {
                        updated = Err(last.clone());
                    }
                    me.tell_own_host();
                }
            }
            let state = match updated {
                Ok(_) => Update::Done(true),
                Err(last) if last.is_empty() => {
                    Update::Failed("It ended without updating.".to_owned())
                }
                Err(last) => Update::Failed(last),
            };
            let _ = says.send(state).await;
        });
        let said = futures_util::stream::poll_fn(move |cx| said.poll_recv(cx));
        let said = said.map(|state| Ok(UpdateProgramResponse { state: Some(state) }));
        Ok(said.boxed())
    }
}

/// What `gh` says of itself, and of github.com.
async fn github(gh: &Tool) -> GitHubOnHost {
    let asked = async |args: &[&str]| {
        let mut command = gh.command();
        let asked = command.args(args).kill_on_drop(true).output();
        let answered = tokio::time::timeout(GITHUB_WITHIN, asked)
            .await
            .ok()?
            .ok()?;
        let said = String::from_utf8_lossy(&answered.stdout).trim().to_owned();
        answered.status.success().then_some(said)
    };
    let (version, token, account) = tokio::join!(
        asked(&["--version"]),
        github_token(gh),
        asked(&["config", "get", "user", "--host", "github.com"]),
    );
    let printed = version.unwrap_or_default();
    GitHubOnHost {
        installed: true,
        signed_in: token.is_some(),
        account: account.filter(|_| token.is_some()).unwrap_or_default(),
        version: version::number(&printed).unwrap_or_default().to_owned(),
        newest_version: String::new(),
    }
}

/// What `gh` is signed in to github.com with, which is told to nobody.
async fn github_token(gh: &Tool) -> Option<String> {
    let mut command = gh.command();
    let asked = command
        .args(["auth", "token", "--hostname", "github.com"])
        .kill_on_drop(true)
        .output();
    let said = tokio::time::timeout(GITHUB_WITHIN, asked)
        .await
        .ok()?
        .ok()?;
    let token = String::from_utf8_lossy(&said.stdout).trim().to_owned();
    (said.status.success() && !token.is_empty()).then_some(token)
}

/// The newest version of `program`, from its own update check where it has
/// one, or from where it is published.
async fn newest(sites: &Sites, program: &str, tool: &Tool) -> Option<String> {
    let npm = |package: &str| format!("{}/{package}/latest", sites.npm);
    let (url, at) = match program {
        CLAUDE => (npm("@anthropic-ai/claude-code"), "/version"),
        CODEX => (npm("@openai/codex"), "/version"),
        "opencode" => (npm("opencode-ai"), "/version"),
        ANTIGRAVITY => {
            let system = match std::env::consts::OS {
                "macos" => "darwin",
                other => other,
            };
            let machine = match std::env::consts::ARCH {
                "aarch64" => "arm64",
                _ => "amd64",
            };
            let site = &sites.antigravity;
            let url = format!("{site}/manifests/{system}_{machine}.json");
            (url, "/version")
        }
        GITHUB => {
            tool.homebrew()?;
            (
                format!("{}/api/formula/gh.json", sites.homebrew),
                "/versions/stable",
            )
        }
        GROK => {
            let mut check = tool.command();
            check.args(["update", "--check", "--json"]);
            let said = check.kill_on_drop(true).output().await.ok()?;
            let said: Value = serde_json::from_slice(&said.stdout).ok()?;
            return Some(said["latestVersion"].as_str()?.to_owned());
        }
        _ => return None,
    };
    let client = tls::https().user_agent("amux").build().ok()?;
    let asked = client.get(url).send().await.ok()?.error_for_status().ok()?;
    let said: Value = serde_json::from_slice(&asked.bytes().await.ok()?).ok()?;
    Some(said.pointer(at)?.as_str()?.to_owned())
}

/// The command that updates `program`: its own, or Homebrew's for `gh`,
/// which has none.
fn update(program: &str, tool: &Tool) -> Option<Command> {
    if program == GITHUB {
        let brew = Tool {
            path: tool.homebrew()?,
            env: tool.env.clone(),
        };
        let mut command = brew.command();
        command.args(["upgrade", "gh"]);
        return Some(command);
    }
    let mut command = tool.command();
    command.arg(wire::agents::provider(program)?.update);
    Some(command)
}

/// Runs an update to its end, each line it writes on `says`; why it failed,
/// in its last words.
async fn updates(mut command: Command, says: &mpsc::Sender<Update>) -> Result<String, String> {
    command
        .env("NO_COLOR", "1")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    os::process::own_group(&mut command);
    let mut child = command
        .spawn()
        .map_err(|error| format!("It could not be started: {error}"))?;
    let _running = Running(os::process::ProcessRef::of_child(&child).ok());
    let mut out = BufReader::new(child.stdout.take().expect("stdout is piped")).lines();
    let mut err = BufReader::new(child.stderr.take().expect("stderr is piped")).lines();
    let (mut out_open, mut err_open) = (true, true);
    let mut last = String::new();
    while out_open || err_open {
        let line = tokio::select! {
            line = out.next_line(), if out_open => {
                let line = line.ok().flatten();
                out_open = line.is_some();
                line
            }
            line = err.next_line(), if err_open => {
                let line = line.ok().flatten();
                err_open = line.is_some();
                line
            }
        };
        let line = line.unwrap_or_default();
        if !line.trim().is_empty() {
            last = line.trim().to_owned();
            // Nobody may be listening any more.
            let _ = says.try_send(Update::Said(last.clone()));
        }
    }
    let ended = child.wait().await.map_err(|error| error.to_string())?;
    match ended.success() {
        true => Ok(last),
        false => Err(last),
    }
}
