//! `amux internal catalogue <provider>`: runs the provider just long enough to ask
//! what it offers, whether it is signed in, to which account and how much of
//! that account's limits is used, writes the answer and exits.
//! The daemon starts it when it needs a host's copy, in the folder the copy
//! is kept in, with the environment it starts agents' providers with.
//! None of it spends the account's usage.
//!
//! `amux internal redeem <provider>` is its other half ([`redeem`]): it
//! redeems a reset the account was given, and nothing else does.
//!
//! The command line, which the daemon of the same build writes:
//!
//! ```text
//! amux internal catalogue <provider> --command <program> [--arg <arg>]... --out <file>
//! ```
//!
//! `<provider>` is `claude`, `codex`, or the id of an ACP agent: any other
//! word (`antigravity`, `opencode`, `grok`, or one a person added), which
//! picks the agent's quirks. `--command` is the program as the agent's spec
//! names it. `--arg`, repeated, gives an ACP agent's arguments in order
//! (`--arg acp`, or `--arg agent --arg stdio` for Grok), exactly the ones
//! its agents start with; nothing is taken from the built-in list, so a
//! person's entry with no arguments runs the program bare. `--arg` is
//! refused for Claude and Codex, whose arguments are the helper's own. An
//! ACP agent's configured environment is the caller's to set on this
//! process; the agent inherits it, less what a parent Claude session sets.
//!
//! On success the exit code is 0 and `<file>` holds an encoded
//! `ProviderOffer`. For an ACP agent the helper sends `initialize` and
//! nothing else, so nothing is left in the agent's history or its folders,
//! and then runs the agent's own listing command where it has one
//! (`interpret::acp::ModelListing`): `agy models` for Antigravity,
//! `opencode models` for OpenCode. Grok's `initialize` lists its models; an
//! agent a person added lists none before a conversation:
//!
//! - `provider_version`: the version `initialize` names (`agentInfo`, or
//!   Grok's `_meta.agentVersion`), empty when it names none;
//! - `catalogue`: what the agent lists without a conversation: Grok's
//!   models with their efforts and its commands; Antigravity's models with
//!   their efforts and OpenCode's models, each with the modes amux knows it
//!   has; nothing for an agent a person added;
//! - `acp`: its own name, whether a conversation can be reopened (resume,
//!   load or neither), whether prompts take images and embedded files, its
//!   sign-in methods with the hint each gives, and its sign-in state where
//!   `initialize` shows it (Grok), unspecified elsewhere;
//! - `signed_in`: false only when the agent is known to be signed out;
//! - `account` and `limits`: Antigravity's, which its program prints run
//!   with `login --status` and `usage --json`; no other agent says either;
//! - `capabilities`: what an agent started now can do, by that answer and
//!   the agent's known ways (whether it steers a running turn).
//!
//! The program not starting, exiting before it answers, or refusing
//! `initialize` exits non-zero with the reason on stderr, and writes no
//! file; the models or the limits not coming leaves the rest of the answer
//! standing. The helper waits as long as its caller lets it for
//! `initialize`, and at most ten seconds more for each of those.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use claude_protocol::stream::init::AccountInfo;
use claude_protocol::stream::{self as claude_stream};
use codex_protocol::client::{
    AccountReadParams, Capabilities, ClientInfo, ConfigReadParams, InitializeParams,
    ModelListParams, ResetCreditConsumeParams, SkillsListParams,
};
use codex_protocol::server::{
    AccountReadResponse, ConfigReadResponse, ModelListResponse, ResetCreditConsumeResponse,
    SkillsListResponse,
};
use codex_protocol::{ClientMessage, ClientNotification, ClientRequest, RequestId, ServerMessage};
use tokio::io::{AsyncWriteExt as _, BufReader};
use wire::ProviderOffer;

const INITIALIZE: &str = "amux-catalogue";
const SETTINGS: &str = "amux-settings";
const USAGE: &str = "amux-usage";

/// Asks `provider`, run as `command` (with `args` for an ACP agent), and
/// writes a `ProviderOffer` to `out`; the exit code says whether it could.
pub fn main(provider: &str, command: &str, args: &[String], out: &Path) -> i32 {
    // What the helper starts ends with it: an ACP agent npm installed runs
    // as its `.cmd` shim's child, which killing the shim leaves running.
    let family = crate::Family::contain_self();
    let program = crate::program::find(command, &Default::default());
    answered("catalogue", out, async {
        let own = wire::agents::own_provider(provider).map(|own| own.kind);
        if own.is_some() && !args.is_empty() {
            return Err(format!("{provider} takes no --arg"));
        }
        match own {
            Some(wire::Kind::Claude) => ask_claude(&program).await,
            Some(wire::Kind::Codex) => ask_codex(&program).await,
            _ => ask_acp(provider, &program, args, &family).await,
        }
    })
}

/// One reset to redeem, and the account it is redeemed for.
pub struct Redemption<'a> {
    /// The account's key and the id of the host that made it, both in hex
    /// (`wire::ProviderAccount::key`).
    pub account: &'a str,
    pub host: &'a str,
    /// The provider's id for the reset.
    pub credit: &'a str,
    /// The same for every try of one redemption.
    pub idempotency_key: &'a str,
}

/// Redeems one reset of the account `provider`, run as `command`, is signed
/// in to, and writes a `RedeemResetResponse` to `out`; the exit code says
/// whether the provider answered. The outcome is left unspecified, and
/// nothing redeemed, when the provider is signed in to another account than
/// the one named: the sign-in may have changed since a person read of the
/// reset. Only Codex gives resets.
pub fn redeem(provider: &str, command: &str, reset: &Redemption<'_>, out: &Path) -> i32 {
    let _family = crate::Family::contain_self();
    let program = crate::program::find(command, &Default::default());
    answered("redeem", out, async {
        if provider != wire::agents::CODEX {
            return Err(format!("{provider} gives no resets"));
        }
        let mut codex = CodexProbe::start(&program)?;
        let redeemed = async {
            codex.initialize().await?;
            let account = codex.account().await?;
            let host = interpret::from_hex(reset.host)?;
            let signed_in = interpret::codex::usage::account(&account)
                .map(|account| interpret::to_hex(&account.key(provider, &host)));
            if signed_in.as_deref() != Some(reset.account) {
                return Ok(wire::RedeemOutcome::Unspecified);
            }
            let answer: ResetCreditConsumeResponse = codex
                .ask(ClientRequest::ResetCreditConsume(
                    ResetCreditConsumeParams {
                        idempotency_key: reset.idempotency_key.to_owned(),
                        credit_id: Some(reset.credit.to_owned()),
                        extra: Default::default(),
                    },
                ))
                .await?;
            match answer.outcome.as_str() {
                // Redeemed already is this same redemption, tried again.
                "reset" | "alreadyRedeemed" => Ok(wire::RedeemOutcome::Reset),
                "nothingToReset" => Ok(wire::RedeemOutcome::NothingToReset),
                "noCredit" => Ok(wire::RedeemOutcome::NoCredit),
                other => Err(format!("Codex answered {other:?}")),
            }
        }
        .await;
        codex.end().await;
        Ok(wire::RedeemResetResponse {
            outcome: redeemed? as i32,
        })
    })
}

/// Runs one ask of a provider to its end and writes its answer to `out`:
/// zero when both worked, else one, with the reason on stderr.
pub(crate) fn answered<M: prost::Message>(
    word: &str,
    out: &Path,
    ask: impl Future<Output = Result<M, String>>,
) -> i32 {
    let written = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| error.to_string())
        .and_then(|runtime| runtime.block_on(ask))
        .and_then(|answer| {
            std::fs::write(out, answer.encode_to_vec())
                .map_err(|error| format!("writing {}: {error}", out.display()))
        });
    match written {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("amux {word}: {error}");
            1
        }
    }
}

/// Claude's initialize answer lists its models and commands and
/// names the account. Claude starts no tool server and runs no hook for it,
/// except where the organization manages its MCP servers: Claude there
/// refuses to be told to start none, and starts the organization's.
async fn ask_claude(command: &Path) -> Result<ProviderOffer, String> {
    let managed = crate::claude::launch::managed_mcp(
        std::env::var_os(crate::claude::launch::MANAGED_SETTINGS_PATH_ENV)
            .as_deref()
            .map(Path::new),
    );
    let only_named = [
        "--strict-mcp-config",
        "--mcp-config",
        r#"{"mcpServers":{}}"#,
    ];
    let mut child = tokio::process::Command::new(command)
        .args([
            "--print",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--verbose",
            "--settings",
            r#"{"disableAllHooks":true}"#,
        ])
        .args(if managed { &[][..] } else { &only_named[..] })
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|error| format!("starting {}: {error}", command.display()))?;
    let mut stdin = child.stdin.take().expect("stdin is piped");
    let stdout = child.stdout.take().expect("stdout is piped");
    let mut output = BufReader::new(stdout);
    let answer = claude_asked(
        &mut stdin,
        &mut output,
        INITIALIZE,
        claude_stream::ControlRequestBody::Initialize(Default::default()),
    )
    .await?;
    // A Claude that cannot say leaves the new agent's values unnamed; what
    // it offers still stands.
    let applied = claude_asked(
        &mut stdin,
        &mut output,
        SETTINGS,
        claude_stream::ControlRequestBody::GetSettings(Default::default()),
    )
    .await
    .ok()
    .and_then(|response| response.result::<claude_stream::SettingsResult>())
    .and_then(Result::ok)
    .map(|settings| settings.applied);
    // Claude asks Anthropic for the account's limits, which can take a
    // while; one too old to know the question refuses it.
    let usage = claude_asked(
        &mut stdin,
        &mut output,
        USAGE,
        claude_stream::ControlRequestBody::GetUsage(Default::default()),
    );
    let usage = tokio::time::timeout(LISTING_PATIENCE, usage)
        .await
        .ok()
        .and_then(Result::ok)
        .and_then(|response| response.result::<claude_stream::UsageResult>())
        .and_then(Result::ok);
    drop(stdin);
    let _ = child.start_kill();
    let initialized = match answer.result::<claude_stream::InitializationResult>() {
        Some(Ok(initialized)) => initialized,
        Some(Err(error)) => return Err(format!("Claude's initialize answer: {error}")),
        None => {
            return Err(format!(
                "Claude refused initialize: {}",
                answer.response.error.unwrap_or_default()
            ));
        }
    };
    Ok(ProviderOffer {
        catalogue: Some(interpret::claude::host_catalogue(
            &initialized,
            applied.as_ref(),
        )),
        signed_in: claude_signed_in(&initialized.account),
        account: interpret::claude::usage::account(&initialized.account),
        limits: usage.and_then(|usage| interpret::claude::usage::limits(&usage, now_ms())),
        ..ProviderOffer::default()
    })
}

/// Asks Claude `body` under the id `id` and reads its answer to it.
async fn claude_asked(
    stdin: &mut tokio::process::ChildStdin,
    output: &mut BufReader<tokio::process::ChildStdout>,
    id: &str,
    body: claude_stream::ControlRequestBody,
) -> Result<claude_stream::ControlResponse, String> {
    let request = claude_stream::ControlRequest::new(id, body);
    let mut line = claude_stream::encode(&claude_stream::Input::ControlRequest(request));
    line.push(b'\n');
    stdin
        .write_all(&line)
        .await
        .map_err(|error| format!("writing to Claude: {error}"))?;
    loop {
        let line = crate::provider::read_line(output, crate::provider::MAX_LINE)
            .await
            .ok_or("Claude ended before it answered")?
            .map_err(|error| format!("reading Claude: {error}"))?;
        if let Ok(claude_stream::Output::ControlResponse(response)) = claude_stream::decode(&line)
            && response.request_id() == id
        {
            return Ok(response);
        }
    }
}

/// Signed out, Claude names no credential, only its backend; one other than
/// Anthropic's own takes no sign-in.
fn claude_signed_in(account: &AccountInfo) -> bool {
    account
        .api_provider
        .as_deref()
        .is_some_and(|backend| backend != "firstParty")
        || account.email.is_some()
        || account.subscription_type.is_some()
        || account.token_source.is_some()
        || account.api_key_source.is_some()
}

/// What the limits read is stamped with.
pub(crate) fn now_ms() -> i64 {
    agent_dir::clock::Clock::now_ms(&agent_dir::clock::SystemClock)
}

/// Codex's app server lists its models (in pages) and skills before any
/// thread, and reads the account and its limits.
async fn ask_codex(command: &Path) -> Result<ProviderOffer, String> {
    let mut codex = CodexProbe::start(command)?;
    let asked = async {
        codex.initialize().await?;
        let mut models = Vec::new();
        let mut cursor = None;
        loop {
            let page: ModelListResponse = codex
                .ask(ClientRequest::ModelList(ModelListParams {
                    cursor: cursor.take(),
                    ..Default::default()
                }))
                .await?;
            let more = !page.data.is_empty();
            models.extend(page.data);
            match page.next_cursor.filter(|next| more && !next.is_empty()) {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        let skills: SkillsListResponse = codex
            .ask(ClientRequest::SkillsList(SkillsListParams::default()))
            .await?;
        let account = codex.account().await?;
        // A Codex that cannot say leaves the defaults to its model list.
        let config: Option<ConfigReadResponse> = codex
            .ask(ClientRequest::ConfigRead(ConfigReadParams::default()))
            .await
            .ok();
        // An account with no subscription has no limits to read.
        let limits = match account.account {
            Some(codex_protocol::server::Account::Chatgpt(_)) => codex.limits().await,
            _ => None,
        };
        Ok::<_, String>((models, skills, account, config, limits))
    }
    .await;
    codex.end().await;
    let (models, skills, account, config, limits) =
        asked.map_err(|error| format!("asking Codex: {error}"))?;
    let signed_in = account.account.is_some() || !account.requires_openai_auth;
    let config = config.map(|read| read.config);
    Ok(ProviderOffer {
        catalogue: Some(interpret::codex::host_catalogue(
            &models,
            skills,
            config.as_ref(),
        )),
        signed_in,
        account: interpret::codex::usage::account(&account),
        limits,
        ..ProviderOffer::default()
    })
}

/// How long Codex has to exit once the probe has closed its input.
const CODEX_EXIT_WAIT: Duration = Duration::from_secs(2);

/// The probe's one connection to Codex's server, asking one thing at a time.
pub(crate) struct CodexProbe {
    child: tokio::process::Child,
    /// None once closed.
    stdin: Option<tokio::process::ChildStdin>,
    stdout: BufReader<tokio::process::ChildStdout>,
    asked: i64,
}

impl CodexProbe {
    pub(crate) fn start(command: &Path) -> Result<Self, String> {
        Self::start_in(command, None)
    }

    /// Started with a Codex home of its own, rather than the person's.
    pub(crate) fn start_in(command: &Path, home: Option<&Path>) -> Result<Self, String> {
        let mut child = tokio::process::Command::new(command)
            .envs(home.map(|home| ("CODEX_HOME", home)))
            .args(["app-server", "--listen", "stdio://"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|error| format!("starting {}: {error}", command.display()))?;
        Ok(Self {
            stdin: child.stdin.take(),
            stdout: BufReader::new(child.stdout.take().expect("stdout is piped")),
            child,
            asked: 0,
        })
    }

    pub(crate) async fn initialize(&mut self) -> Result<(), String> {
        let _: serde_json::Value = self
            .ask(ClientRequest::Initialize(InitializeParams {
                client_info: ClientInfo {
                    name: "amux".into(),
                    title: None,
                    version: crate::VERSION.into(),
                    extra: Default::default(),
                },
                capabilities: Some(Capabilities {
                    experimental_api: Some(true),
                    opt_out_notification_methods: Vec::new(),
                    extra: Default::default(),
                }),
                extra: Default::default(),
            }))
            .await?;
        self.send(ClientMessage::notification(
            ClientNotification::Initialized(()),
        ))
        .await
    }

    async fn account(&mut self) -> Result<AccountReadResponse, String> {
        self.ask(ClientRequest::AccountRead(AccountReadParams {
            refresh_token: Some(false),
            ..Default::default()
        }))
        .await
    }

    /// The account's limits, which Codex asks OpenAI for; None where they
    /// don't come.
    async fn limits(&mut self) -> Option<wire::Limits> {
        let read = self.ask(ClientRequest::AccountRateLimitsRead(Default::default()));
        let read = tokio::time::timeout(LISTING_PATIENCE, read).await.ok()?;
        interpret::codex::usage::limits(&read.ok()?, now_ms())
    }

    /// The end of its input ends the server; one that lingers is killed.
    pub(crate) async fn end(mut self) {
        self.stdin.take();
        if tokio::time::timeout(CODEX_EXIT_WAIT, self.child.wait())
            .await
            .is_err()
        {
            let _ = self.child.start_kill();
        }
    }

    async fn send(&mut self, message: ClientMessage) -> Result<(), String> {
        let stdin = self.stdin.as_mut().ok_or("Codex's input is closed")?;
        let mut line = codex_protocol::encode(&message);
        line.push(b'\n');
        async {
            stdin.write_all(&line).await?;
            stdin.flush().await
        }
        .await
        .map_err(|error| format!("writing to Codex: {error}"))
    }

    /// Sends `request` and reads its answer as `R`; whatever else the
    /// server says meanwhile is passed over.
    pub(crate) async fn ask<R: serde::de::DeserializeOwned>(
        &mut self,
        request: ClientRequest,
    ) -> Result<R, String> {
        self.asked += 1;
        let id = RequestId::Integer(self.asked);
        self.send(ClientMessage::request(id.clone(), request))
            .await?;
        loop {
            if let Some(ServerMessage::Response {
                id: answered,
                result,
                ..
            }) = self.heard().await?
                && answered == id
            {
                let result = result.map_err(|error| error.message)?;
                return codex_protocol::result(&result).map_err(|error| error.to_string());
            }
        }
    }

    /// The next thing the server says; none for a line that is no message.
    pub(crate) async fn heard(&mut self) -> Result<Option<ServerMessage>, String> {
        let line = crate::provider::read_line(&mut self.stdout, crate::provider::MAX_LINE)
            .await
            .ok_or("Codex ended before it answered")?
            .map_err(|error| format!("reading Codex: {error}"))?;
        Ok(codex_protocol::decode(&line).ok())
    }
}

/// An ACP agent is asked `initialize`, and then its models by its own
/// listing command where it has one ([`interpret::acp::ModelListing`]):
/// `agy models`, `opencode models`. That failing leaves what `initialize`
/// said standing.
async fn ask_acp(
    agent: &str,
    command: &Path,
    args: &[String],
    family: &crate::Family,
) -> Result<ProviderOffer, String> {
    use interpret::acp::ModelListing;
    let quirks = interpret::acp::quirks(agent);
    let mut acp = AcpProbe::start(agent, command, args).await?;
    let init = acp.initialize().await;
    acp.end(family).await;
    let init = init?;
    let mut offer = interpret::acp::host_offer(agent, &init);
    if let ModelListing::Command { args, .. } = quirks.lists_models
        && let Some(printed) = listed(command, args).await
    {
        let listed = interpret::acp::listed_catalogue(agent, &printed);
        if !listed.models.is_empty() {
            offer.catalogue = listed;
        }
    }
    let (mut account, mut limits) = (None, None);
    if quirks.prints_usage {
        // Both say nothing signed out, and an Antigravity too old for
        // either fails.
        let (status, usage) = tokio::join!(
            listed(command, &["login", "--status"]),
            listed(command, &["usage", "--json"]),
        );
        account = status.and_then(|text| interpret::acp::usage::antigravity_account(&text));
        limits = usage.and_then(|text| interpret::acp::usage::antigravity_limits(&text, now_ms()));
    }
    Ok(ProviderOffer {
        signed_in: offer.signed_in(),
        catalogue: Some(offer.catalogue),
        provider_version: offer.version,
        acp: Some(offer.acp),
        capabilities: Some(offer.capabilities),
        asked_at_ms: 0,
        // The daemon, which knows what it launched, fills it.
        launched: Vec::new(),
        account,
        limits,
    })
}

/// A helper's one connection to an ACP agent, asking one thing at a time.
pub(crate) struct AcpProbe<'a> {
    agent: &'a str,
    child: tokio::process::Child,
    stdin: tokio::process::ChildStdin,
    stdout: BufReader<tokio::process::ChildStdout>,
    asked: u32,
}

impl<'a> AcpProbe<'a> {
    pub(crate) async fn start(
        agent: &'a str,
        command: &Path,
        args: &[String],
    ) -> Result<Self, String> {
        let mut child = tokio::process::Command::new(command);
        child
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        for key in crate::claude::launch::CHILD_SESSION_ENV_SCRUB {
            child.env_remove(key);
        }
        let mut child = child
            .spawn()
            .map_err(|error| format!("starting {}: {error}", command.display()))?;
        Ok(Self {
            agent,
            stdin: child.stdin.take().expect("stdin is piped"),
            stdout: BufReader::new(child.stdout.take().expect("stdout is piped")),
            child,
            asked: 0,
        })
    }

    pub(crate) async fn initialize(
        &mut self,
    ) -> Result<acp_protocol::agent::InitializeResponse, String> {
        let init = self
            .answer(INITIALIZE, crate::acp::initialize(INITIALIZE))
            .await?;
        interpret::acp::speaks(self.agent, &init)?;
        Ok(init)
    }

    pub(crate) async fn ask<R: serde::de::DeserializeOwned>(
        &mut self,
        request: acp_protocol::ClientRequest,
    ) -> Result<R, String> {
        self.asked += 1;
        let id = format!("amux-{}", self.asked);
        let request = acp_protocol::ClientMessage::request(
            acp_protocol::RequestId::String(id.clone()),
            request,
        );
        self.answer(&id, acp_protocol::encode(&request)).await
    }

    /// Writes the request `line` and reads the answer to its `id`. Whatever
    /// else the agent writes meanwhile is passed over.
    async fn answer<R: serde::de::DeserializeOwned>(
        &mut self,
        id: &str,
        mut line: Vec<u8>,
    ) -> Result<R, String> {
        let agent = self.agent;
        line.push(b'\n');
        self.stdin
            .write_all(&line)
            .await
            .map_err(|error| format!("writing to {agent}: {error}"))?;
        loop {
            let line = crate::provider::read_line(&mut self.stdout, crate::provider::MAX_LINE)
                .await
                .ok_or_else(|| format!("{agent} ended before it answered {id}"))?
                .map_err(|error| format!("reading {agent}: {error}"))?;
            if let Ok(acp_protocol::AgentMessage::Response {
                id: acp_protocol::RequestId::String(answered),
                result,
                ..
            }) = acp_protocol::decode(&line)
                && answered == id
            {
                let answer =
                    result.map_err(|error| format!("{agent} refused {id}: {}", error.message))?;
                return acp_protocol::result(&answer)
                    .map_err(|error| format!("{agent}'s answer to {id}: {error}"));
            }
        }
    }

    /// The end of its input ends an agent; one that lingers is killed.
    pub(crate) async fn end(self, family: &crate::Family) {
        let mut child = self.child;
        drop(self.stdin);
        if tokio::time::timeout(ACP_EXIT_WAIT, child.wait())
            .await
            .is_err()
        {
            // Behind npm's `.cmd` shim on Windows, the agent is the shim's
            // child, which killing the shim alone leaves running: the
            // family ends both.
            if !family.kill_others() {
                let _ = child.start_kill();
            }
        }
    }
}

/// What the agent's program prints run with `args` in place of its ACP
/// ones, in the helper's folder and environment; None where it cannot run,
/// fails, or takes longer than [`LISTING_PATIENCE`].
async fn listed(command: &Path, args: &[&str]) -> Option<String> {
    let mut listing = tokio::process::Command::new(command);
    listing
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    for key in crate::claude::launch::CHILD_SESSION_ENV_SCRUB {
        listing.env_remove(key);
    }
    let output = tokio::time::timeout(LISTING_PATIENCE, listing.output())
        .await
        .ok()?
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

/// How long a provider has to list its models or its limits once it has
/// answered `initialize`, inside the deadline the daemon gives the whole ask.
const LISTING_PATIENCE: Duration = Duration::from_secs(10);

/// How long an ACP agent has to exit once the probe has closed its input.
const ACP_EXIT_WAIT: Duration = Duration::from_secs(2);
