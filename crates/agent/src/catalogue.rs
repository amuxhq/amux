//! `amux internal catalogue <provider>`: runs the provider just long enough to ask
//! what it offers and whether it is signed in, writes the answer and exits.
//! The daemon starts it when it needs a host's copy, in the folder the copy
//! is kept in, with the environment it starts agents' providers with.
//! Neither question spends the account's usage.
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
//! - `capabilities`: what an agent started now can do, by that answer and
//!   the agent's known ways (whether it steers a running turn).
//!
//! The program not starting, exiting before it answers, or refusing
//! `initialize` exits non-zero with the reason on stderr, and writes no
//! file; the models not coming leaves the rest of the answer standing. The
//! helper waits as long as its caller lets it for `initialize`, and at most
//! ten seconds more for the models.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use claude_protocol::stream::init::AccountInfo;
use claude_protocol::stream::{self as claude_stream};
use codex_protocol::client::{
    AccountReadParams, Capabilities, ClientInfo, ConfigReadParams, InitializeParams,
    ModelListParams, SkillsListParams,
};
use codex_protocol::server::{
    AccountReadResponse, ConfigReadResponse, ModelListResponse, SkillsListResponse,
};
use codex_protocol::{ClientMessage, ClientNotification, ClientRequest, RequestId, ServerMessage};
use prost::Message as _;
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};
use wire::{Catalogue, ProviderOffer};

const INITIALIZE: &str = "amux-catalogue";
const SETTINGS: &str = "amux-settings";

/// Asks `provider`, run as `command` (with `args` for an ACP agent), and
/// writes a `ProviderOffer` to `out`; the exit code says whether it could.
pub fn main(provider: &str, command: &str, args: &[String], out: &Path) -> i32 {
    // What the helper starts ends with it: an ACP agent npm installed runs
    // as its `.cmd` shim's child, which killing the shim leaves running.
    let family = crate::Family::contain_self();
    let program = crate::program::find(command, &Default::default());
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("amux catalogue: {error}");
            return 1;
        }
    };
    let asked = runtime.block_on(async {
        let own = [wire::agents::CLAUDE, wire::agents::CODEX].contains(&provider);
        if own && !args.is_empty() {
            return Err(format!("{provider} takes no --arg"));
        }
        let plain = |(catalogue, signed_in)| ProviderOffer {
            catalogue: Some(catalogue),
            signed_in,
            ..ProviderOffer::default()
        };
        match provider {
            wire::agents::CLAUDE => ask_claude(&program).await.map(plain),
            wire::agents::CODEX => ask_codex(&program).await.map(plain),
            agent => ask_acp(agent, &program, args, &family).await,
        }
    });
    let written = asked.and_then(|offer| {
        std::fs::write(out, offer.encode_to_vec())
            .map_err(|error| format!("writing {}: {error}", out.display()))
    });
    match written {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("amux catalogue: {error}");
            1
        }
    }
}

/// Headless Claude's initialize answer lists its models and commands and
/// names the account. Claude starts no tool server and runs no hook for it,
/// except where the organization manages its MCP servers: Claude there
/// refuses to be told to start none, and starts the organization's.
async fn ask_claude(command: &Path) -> Result<(Catalogue, bool), String> {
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
    let initialize = claude_stream::ControlRequest::new(
        INITIALIZE,
        claude_stream::ControlRequestBody::Initialize(Default::default()),
    );
    let mut line = claude_stream::encode(&claude_stream::Input::ControlRequest(initialize));
    line.push(b'\n');
    stdin
        .write_all(&line)
        .await
        .map_err(|error| format!("writing to Claude: {error}"))?;
    let mut lines = BufReader::new(stdout).lines();
    let answer = claude_answer(&mut lines, INITIALIZE).await?;
    let settings = claude_stream::ControlRequest::new(
        SETTINGS,
        claude_stream::ControlRequestBody::GetSettings(Default::default()),
    );
    let mut line = claude_stream::encode(&claude_stream::Input::ControlRequest(settings));
    line.push(b'\n');
    stdin
        .write_all(&line)
        .await
        .map_err(|error| format!("writing to Claude: {error}"))?;
    // A Claude that cannot say leaves the new agent's values unnamed; what
    // it offers still stands.
    let applied = claude_answer(&mut lines, SETTINGS)
        .await
        .ok()
        .and_then(|response| response.result::<claude_stream::SettingsResult>())
        .and_then(Result::ok)
        .map(|settings| settings.applied);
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
    Ok((
        interpret::claude_sdk::host_catalogue(&initialized, applied.as_ref()),
        claude_signed_in(&initialized.account),
    ))
}

/// Claude's answer to the control request named `id`.
async fn claude_answer(
    lines: &mut tokio::io::Lines<BufReader<tokio::process::ChildStdout>>,
    id: &str,
) -> Result<claude_stream::ControlResponse, String> {
    loop {
        let Some(line) = lines
            .next_line()
            .await
            .map_err(|error| format!("reading Claude: {error}"))?
        else {
            return Err("Claude ended before it answered".to_owned());
        };
        if let Ok(claude_stream::Output::ControlResponse(response)) =
            claude_stream::decode(line.as_bytes())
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

/// Codex's app server lists its models (in pages) and skills before any
/// thread, and reads the account.
async fn ask_codex(command: &Path) -> Result<(Catalogue, bool), String> {
    let mut child = tokio::process::Command::new(command)
        .args(["app-server", "--listen", "stdio://"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|error| format!("starting {}: {error}", command.display()))?;
    let mut codex = CodexProbe {
        stdin: child.stdin.take(),
        stdout: BufReader::new(child.stdout.take().expect("stdout is piped")),
        asked: 0,
    };
    let asked = async {
        let _: serde_json::Value = codex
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
        codex
            .send(ClientMessage::notification(
                ClientNotification::Initialized(()),
            ))
            .await?;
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
        let account: AccountReadResponse = codex
            .ask(ClientRequest::AccountRead(AccountReadParams {
                refresh_token: Some(false),
                ..Default::default()
            }))
            .await?;
        // A Codex that cannot say leaves the defaults to its model list.
        let config: Option<ConfigReadResponse> = codex
            .ask(ClientRequest::ConfigRead(ConfigReadParams::default()))
            .await
            .ok();
        Ok::<_, String>((models, skills, account, config))
    }
    .await;
    // The end of its input ends the server; one that lingers is killed.
    codex.stdin.take();
    if tokio::time::timeout(CODEX_EXIT_WAIT, child.wait())
        .await
        .is_err()
    {
        let _ = child.start_kill();
    }
    let (models, skills, account, config) =
        asked.map_err(|error| format!("asking Codex: {error}"))?;
    let signed_in = account.account.is_some() || !account.requires_openai_auth;
    let config = config.map(|read| read.config);
    Ok((
        interpret::codex::host_catalogue(&models, skills, config.as_ref()),
        signed_in,
    ))
}

/// How long Codex has to exit once the probe has closed its input.
const CODEX_EXIT_WAIT: Duration = Duration::from_secs(2);

/// The probe's one connection to Codex's server, asking one thing at a time.
struct CodexProbe {
    /// None once closed.
    stdin: Option<tokio::process::ChildStdin>,
    stdout: BufReader<tokio::process::ChildStdout>,
    asked: i64,
}

impl CodexProbe {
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
    async fn ask<R: serde::de::DeserializeOwned>(
        &mut self,
        request: ClientRequest,
    ) -> Result<R, String> {
        self.asked += 1;
        let id = RequestId::Integer(self.asked);
        self.send(ClientMessage::request(id.clone(), request))
            .await?;
        loop {
            let line = crate::provider::read_line(&mut self.stdout, crate::provider::MAX_LINE)
                .await
                .ok_or("Codex ended before it answered")?
                .map_err(|error| format!("reading Codex: {error}"))?;
            if let Ok(ServerMessage::Response {
                id: answered,
                result,
                ..
            }) = codex_protocol::decode(&line)
                && answered == id
            {
                let result = result.map_err(|error| error.message)?;
                return codex_protocol::result(&result).map_err(|error| error.to_string());
            }
        }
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
    let listing = interpret::acp::quirks(agent).lists_models;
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
    let mut stdin = child.stdin.take().expect("stdin is piped");
    let stdout = child.stdout.take().expect("stdout is piped");
    let mut line = crate::acp::initialize(INITIALIZE);
    line.push(b'\n');
    stdin
        .write_all(&line)
        .await
        .map_err(|error| format!("writing to {agent}: {error}"))?;
    let mut lines = BufReader::new(stdout).lines();
    let answer = acp_answer(&mut lines, agent, INITIALIZE)
        .await?
        .map_err(|error| format!("{agent} refused initialize: {}", error.message));
    let init = answer.and_then(|answer| {
        let init: acp_protocol::agent::InitializeResponse = acp_protocol::result(&answer)
            .map_err(|error| format!("{agent}'s initialize answer: {error}"))?;
        crate::acp::speaks(agent, &init)?;
        Ok(init)
    });
    // The end of its input ends an agent; one that lingers is killed.
    drop(stdin);
    if tokio::time::timeout(ACP_EXIT_WAIT, child.wait())
        .await
        .is_err()
    {
        // Behind npm's `.cmd` shim on Windows, the agent is the shim's
        // child, which killing the shim alone leaves running: the family
        // ends both.
        if !family.kill_others() {
            let _ = child.start_kill();
        }
    }
    let init = init?;
    let mut offer = interpret::acp::host_offer(agent, &init);
    if let ModelListing::Command { args, .. } = listing
        && let Some(printed) = listed(command, args).await
    {
        let listed = interpret::acp::listed_catalogue(agent, &printed);
        if !listed.models.is_empty() {
            offer.catalogue = listed;
        }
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
    })
}

/// The agent's answer to the request `id`: its result, or its refusal.
/// Whatever else it writes meanwhile is passed over.
async fn acp_answer(
    lines: &mut tokio::io::Lines<BufReader<tokio::process::ChildStdout>>,
    agent: &str,
    id: &str,
) -> Result<Result<serde_json::Value, acp_protocol::RpcError>, String> {
    loop {
        let Some(line) = lines
            .next_line()
            .await
            .map_err(|error| format!("reading {agent}: {error}"))?
        else {
            return Err(format!("{agent} ended before it answered {id}"));
        };
        if let Ok(acp_protocol::AgentMessage::Response {
            id: acp_protocol::RequestId::String(answered),
            result,
            ..
        }) = acp_protocol::decode(line.as_bytes())
            && answered == id
        {
            return Ok(result);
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

/// How long an agent has to list its models once it has answered
/// `initialize`, inside the deadline the daemon gives the whole ask.
const LISTING_PATIENCE: Duration = Duration::from_secs(10);

/// How long an ACP agent has to exit once the probe has closed its input.
const ACP_EXIT_WAIT: Duration = Duration::from_secs(2);
