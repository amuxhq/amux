//! The agent verbs: each is one call on the agent's host, addressed to it
//! through the selected profile's node, and `ls` one read of the node's
//! inventory to its CaughtUp.

use std::collections::BTreeMap;
use std::path::PathBuf;

use anyhow::{Result, anyhow, bail};
use futures_util::StreamExt as _;
use settings::ChatInSetting;
use uuid::Uuid;
use wire::{
    Agent, ClaudePtyInput, ClaudeSdkInput, CodexInput, CreateAgentRequest, DumpRequest, Filing,
    HostEntry, Input, Kind, Lifecycle, Phase, PromptInput, PromptSubmission, Refusal,
    claude_pty_input, claude_sdk_input, codex_input, inventory_event, send_input_response,
};

type Client = client::Client;

/// Every host entry and agent row, read to the inventory's CaughtUp.
pub async fn inventory(client: &Client) -> Result<(Vec<HostEntry>, Vec<Agent>)> {
    let mut stream = client
        .inventory()
        .subscribe()
        .await
        .map_err(crate::refused)?;
    let mut hosts = BTreeMap::new();
    let mut agents = BTreeMap::new();
    while let Some(event) = stream.next().await {
        match event.map_err(crate::refused)?.of {
            Some(inventory_event::Of::Host(host)) => {
                hosts.insert(host.host_id().to_vec(), host);
            }
            Some(inventory_event::Of::HostRemoved(removed)) => {
                hosts.remove(&removed.host_id);
            }
            Some(inventory_event::Of::Agent(agent)) => {
                agents.insert((agent.host_id.clone(), agent.agent_id.clone()), agent);
            }
            Some(inventory_event::Of::AgentRemoved(removed)) => {
                agents.remove(&(removed.host_id, removed.agent_id));
            }
            Some(inventory_event::Of::CaughtUp(_)) => {
                return Ok((
                    hosts.into_values().collect(),
                    agents.into_values().collect(),
                ));
            }
            // The opening ends at CaughtUp, so a lag cannot come first; if
            // it did, the stream ends here.
            Some(inventory_event::Of::Lagged(_)) | None => {}
        }
    }
    bail!("the inventory ended before it caught up")
}

/// The agent a reference names: any form the daemon resolves (its id, the
/// short id `amux ls` prints, its name, or `name@host`).
pub async fn resolve(client: &Client, reference: &str) -> Result<Agent> {
    client
        .inventory()
        .resolve_agent(reference)
        .await
        .map_err(crate::refused)
}

fn short_id(id: &[u8]) -> String {
    Uuid::from_slice(id)
        .map(|id| id.simple().to_string()[..8].to_owned())
        .unwrap_or_default()
}

/// The agent a person chose, as the listing says it: its provider id, the
/// word `amux new` takes, whichever interface it runs for.
fn agent_word(agent: &Agent) -> &str {
    match agent.provider.as_str() {
        "" => "unknown",
        id => id,
    }
}

/// Why an exited agent ended, as `amux ls` says it after "exited", with
/// the cause's own words; None when the cause is unknown and has none.
fn exit_words(agent: &Agent) -> Option<String> {
    use wire::ExitCause;
    let words = match agent.exit_cause() {
        ExitCause::Unspecified => "",
        ExitCause::Finished => "finished",
        ExitCause::Stopped => "stopped",
        ExitCause::Killed => "killed",
        ExitCause::Quit => "quit",
        ExitCause::ProviderExited => "the provider exited",
        ExitCause::DaemonLost | ExitCause::EndedWhileAway => "while amux was stopped",
        ExitCause::Orphaned => "orphaned while waiting for you",
        ExitCause::CouldNotStart => "could not start",
        ExitCause::DirectoryFailed => "its directory failed",
        ExitCause::EndedUnexpectedly => "ended unexpectedly",
        ExitCause::Suspended => "suspended",
    };
    match agent.exit_detail().filter(|detail| !detail.is_empty()) {
        Some(detail) if words.is_empty() => Some(detail.to_owned()),
        Some(detail) => Some(format!("{words}: {detail}")),
        None => (!words.is_empty()).then(|| words.to_owned()),
    }
}

fn state(agent: &Agent) -> String {
    let exited = Lifecycle::try_from(agent.lifecycle) == Ok(Lifecycle::Exited);
    if exited && agent.filing() == Filing::Closed {
        return "settled".to_owned();
    }
    if exited {
        return match exit_words(agent) {
            Some(cause) => format!("exited: {cause}"),
            None => "exited".to_owned(),
        };
    }
    let phase = match agent.phase() {
        Phase::Unspecified => "unknown",
        Phase::Starting => "starting",
        Phase::Idle => "idle",
        Phase::Working => "working",
        Phase::NeedsYou => "needs you",
    };
    match agent.working_on() {
        Some(text) if !text.is_empty() => format!("{phase}: {text}"),
        _ => phase.to_owned(),
    }
}

/// `amux ls`: every agent, children beneath their parent.
pub async fn ls(client: &Client) -> Result<()> {
    let (hosts, agents) = inventory(client).await?;
    print!("{}", ls_table(&hosts, &agents));
    Ok(())
}

fn ls_table(hosts: &[HostEntry], agents: &[Agent]) -> String {
    use std::fmt::Write as _;
    if agents.is_empty() {
        return "No agents.\n".to_owned();
    }
    let host_name = |id: &[u8]| {
        hosts
            .iter()
            .find(|host| host.host_id() == id)
            .map(|host| host.name().to_owned())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| short_id(id))
    };
    let several_hosts = agents
        .iter()
        .any(|agent| agent.host_id != agents[0].host_id);
    let is_listed = |parent: &wire::AgentRef| {
        agents
            .iter()
            .any(|agent| agent.host_id == parent.host_id && agent.agent_id == parent.agent_id)
    };
    let mut roots: Vec<&Agent> = agents
        .iter()
        .filter(|agent| !agent.parent.as_ref().is_some_and(is_listed))
        .collect();
    roots.sort_by_key(|agent| agent.created_at_ms);
    let mut rows = Vec::new();
    fn walk<'a>(
        agent: &'a Agent,
        depth: usize,
        all: &'a [Agent],
        rows: &mut Vec<(usize, &'a Agent)>,
    ) {
        rows.push((depth, agent));
        let mut children: Vec<&Agent> = all
            .iter()
            .filter(|child| {
                child.parent.as_ref().is_some_and(|parent| {
                    parent.host_id == agent.host_id && parent.agent_id == agent.agent_id
                })
            })
            .collect();
        children.sort_by_key(|child| child.created_at_ms);
        for child in children {
            walk(child, depth + 1, all, rows);
        }
    }
    for root in roots {
        walk(root, 0, agents, &mut rows);
    }
    let names: Vec<String> = rows
        .iter()
        .map(|(depth, agent)| {
            let name = agent.name.clone();
            let name = if several_hosts {
                format!("{}/{name}", host_name(&agent.host_id))
            } else {
                name
            };
            format!("{}{name}", "  ".repeat(*depth))
        })
        .collect();
    let width = names.iter().map(String::len).max().unwrap_or(4).max(4);
    let agent_width = rows
        .iter()
        .map(|(_, agent)| agent_word(agent).len())
        .max()
        .unwrap_or(5)
        .max(5);
    let mut out = String::new();
    let _ = writeln!(
        out,
        "{:width$}  {:8}  {:agent_width$}  STATE",
        "NAME", "ID", "AGENT"
    );
    for (name, (_, agent)) in names.iter().zip(&rows) {
        let _ = writeln!(
            out,
            "{name:width$}  {:8}  {:agent_width$}  {}",
            short_id(&agent.agent_id),
            agent_word(agent),
            listed_state(agent, hosts, &host_name(&agent.host_id)),
        );
    }
    out
}

/// A live agent's state as this machine can vouch for it. One whose host
/// is out of reach reads as that, as the clients' rows do: the phase last
/// heard from the host is not what the agent is doing now.
fn listed_state(agent: &Agent, hosts: &[HostEntry], host_name: &str) -> String {
    let live = Lifecycle::try_from(agent.lifecycle) != Ok(Lifecycle::Exited);
    match hosts.iter().find(|host| host.host_id() == agent.host_id) {
        Some(host) if live && host.revoked() => {
            format!("{host_name} unpaired this device")
        }
        Some(host) if live && !host.reachable() => {
            format!("{host_name} is away")
        }
        _ => state(agent),
    }
}

/// What `--in` takes: the interface an agent is chatted with in, by the
/// words `ui.chat_in` is set with. The command line's own type, so the
/// settings crate, which the phone's bridge links too, carries no argument
/// parser.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum Interface {
    Amux,
    Native,
}

impl From<Interface> for ChatInSetting {
    fn from(interface: Interface) -> Self {
        match interface {
            Interface::Amux => ChatInSetting::Amux,
            Interface::Native => ChatInSetting::Native,
        }
    }
}

/// The agents a person chooses between: Claude, Codex, or another agent
/// the host offers, by its id (`antigravity`, `opencode`, `grok`, or one
/// added to the host's config).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CliAgent {
    Claude,
    Codex,
    Other(String),
}

impl std::str::FromStr for CliAgent {
    type Err = String;

    fn from_str(word: &str) -> Result<Self, String> {
        match word {
            "claude" => Ok(Self::Claude),
            "codex" => Ok(Self::Codex),
            id => match settings::agents::id_problem(id) {
                None => Ok(Self::Other(id.to_owned())),
                Some(problem) => Err(problem),
            },
        }
    }
}

/// What a new agent runs on. Claude runs as its host publishes, the kind
/// every client starts there; an interface named for this one agent
/// (`--in`) chooses for it instead: headless for amux's chat, in a terminal
/// for its own. Codex is the same agent for both, and so is every other
/// agent, which has amux's chat alone.
fn kind_for(agent: &CliAgent, named: Option<ChatInSetting>, published: Kind) -> Kind {
    match (agent, named, published) {
        (CliAgent::Codex, ..) => Kind::Codex,
        (CliAgent::Other(_), ..) => Kind::Acp,
        (CliAgent::Claude, Some(ChatInSetting::Amux), _) => Kind::ClaudeSdk,
        (CliAgent::Claude, Some(ChatInSetting::Native), _) => Kind::ClaudePty,
        (CliAgent::Claude, None, kind @ (Kind::ClaudeSdk | Kind::ClaudePty)) => kind,
        (CliAgent::Claude, None, _) => Kind::ClaudeSdk,
    }
}

/// The Claude kind this host publishes for a new agent.
async fn published_claude_kind(client: &Client, host: &[u8]) -> Result<Kind> {
    let (hosts, _) = inventory(client).await?;
    Ok(hosts
        .iter()
        .find(|entry| entry.host_id() == host)
        .and_then(|entry| entry.provider(wire::agents::CLAUDE))
        .map_or(Kind::Unspecified, wire::ProviderOnHost::kind))
}

/// A prompt in the input arm the agent's kind takes.
/// A first prompt for a create or a resume.
fn submission(text: &str) -> PromptSubmission {
    PromptSubmission {
        continued: false,
        input_id: Uuid::new_v4().as_bytes().to_vec(),
        prompt: Some(PromptInput {
            text: text.to_owned(),
            attachments: Vec::new(),
        }),
    }
}

pub fn prompt(kind: i32, text: &str) -> Input {
    let prompt = PromptInput {
        text: text.to_owned(),
        attachments: Vec::new(),
    };
    let of = match Kind::try_from(kind).unwrap_or(Kind::Unspecified) {
        Kind::Codex => wire::KindInput::Codex(CodexInput {
            of: Some(codex_input::Of::Prompt(prompt)),
        }),
        Kind::ClaudeSdk => wire::KindInput::ClaudeSdk(ClaudeSdkInput {
            of: Some(claude_sdk_input::Of::Prompt(prompt)),
        }),
        Kind::Acp => wire::KindInput::Acp(wire::AcpInput {
            of: Some(wire::acp_input::Of::Prompt(prompt)),
        }),
        Kind::ClaudePty | Kind::Unspecified => wire::KindInput::ClaudePty(ClaudePtyInput {
            of: Some(claude_pty_input::Of::Prompt(prompt)),
        }),
    };
    Input::new(Uuid::new_v4().as_bytes().to_vec(), of)
}

pub struct Create {
    pub agent: CliAgent,
    pub interface: Option<ChatInSetting>,
    pub name: Option<String>,
    pub cwd: Option<PathBuf>,
    /// In a new worktree of the cwd's repository, named after the agent.
    pub worktree: bool,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub permission: Option<String>,
    pub mode: Option<String>,
    pub prompt: Option<String>,
    pub args: Vec<String>,
}

impl CliAgent {
    /// The provider id the agent is created under.
    fn provider(&self) -> &str {
        match self {
            Self::Claude => wire::agents::CLAUDE,
            Self::Codex => wire::agents::CODEX,
            Self::Other(id) => id,
        }
    }
}

/// The settings `amux new` asks for, each by the provider's own value: the
/// permission as the permission and the mode as the mode, for every
/// provider. Whether an agent plans first is a mode, never a permission,
/// so a planning mode named as the permission is refused with the flag
/// that sets it; nothing else is checked here, since the host's
/// catalogue says what the provider offers.
fn new_settings(
    agent: &CliAgent,
    model: Option<String>,
    effort: Option<String>,
    permission: Option<String>,
    mode: Option<String>,
) -> Result<wire::AgentSettings> {
    if let Some(permission) = permission.as_deref() {
        let planning = wire::permissions::planning(agent.provider());
        // OpenCode's not-planning mode is no permission either, where
        // Claude's and Antigravity's share their value with one.
        let not_planning = planning
            .filter(|planning| !planning.shares_permission)
            .map(|planning| planning.normal);
        let name = wire::agents::name_or_id(agent.provider());
        if permission == wire::permissions::PLAN {
            bail!(
                "plan is a mode, not a permission: whether {name} plans is chosen with --mode plan"
            );
        }
        if Some(permission) == not_planning {
            bail!(
                "{permission} is one of {name}'s modes, not a permission: choose it with --mode \
                 {permission}"
            );
        }
    }
    Ok(wire::AgentSettings {
        model,
        effort,
        permission,
        mode,
    })
}

/// `amux new`: an agent as the terminal app starts one, made on `host`.
/// What is not given is left to the host, which starts it on the person's
/// remembered picks and otherwise on the provider's own settings.
pub async fn create(client: &Client, host: &[u8], create: Create) -> Result<()> {
    let cwd = match create.cwd {
        Some(cwd) => std::path::absolute(cwd)?,
        None => std::env::current_dir()?,
    };
    let settings = new_settings(
        &create.agent,
        create.model.clone(),
        create.effort.clone(),
        create.permission.clone(),
        create.mode.clone(),
    )?;
    let published = match create.agent {
        CliAgent::Claude if create.interface.is_none() => {
            published_claude_kind(client, host).await?
        }
        _ => Kind::Unspecified,
    };
    if !create.args.is_empty() && !matches!(create.agent, CliAgent::Claude) {
        bail!("only Claude takes extra arguments");
    }
    let kind = match &create.agent {
        CliAgent::Claude => match kind_for(&create.agent, create.interface, published) {
            Kind::ClaudePty => Kind::ClaudePty,
            _ => Kind::ClaudeSdk,
        },
        CliAgent::Codex | CliAgent::Other(_) => Kind::Unspecified,
    };
    let provider = create.agent.provider().to_owned();
    let agent = client
        .host(host)
        .agents()
        .create(CreateAgentRequest {
            agent_id: Uuid::new_v4().as_bytes().to_vec(),
            name: create.name,
            initial_prompt: create.prompt.as_deref().map(submission),
            cwd: cwd.to_string_lossy().into_owned(),
            provider,
            kind: kind as i32,
            settings: Some(settings),
            args: create.args.clone(),
            new_workspace: create.worktree,
            ..CreateAgentRequest::default()
        })
        .await
        .map_err(crate::refused)?;
    // The agent works in the worktree, so its folder is where the worktree
    // is, or will be once the host has made it.
    let place = if create.worktree {
        format!(" in a new worktree at {}", agent.cwd)
    } else {
        String::new()
    };
    println!(
        "Created {} ({}){place}: {}",
        agent.name,
        Uuid::from_slice(&agent.agent_id)?,
        state(&agent)
    );
    Ok(())
}

pub async fn send(client: &Client, reference: &str, text: &str) -> Result<()> {
    let agent = resolve(client, reference).await?;
    let response = client
        .agent(&agent)
        .send_input(prompt(agent.kind, text))
        .await
        .map_err(crate::refused)?;
    match response.of {
        Some(send_input_response::Of::Accepted(_)) => {
            println!("Sent to {}.", agent.name);
            Ok(())
        }
        Some(send_input_response::Of::Rejected(rejected)) => Err(anyhow!(
            "{} did not take it: {}",
            agent.name,
            rejected
                .detail
                .clone()
                .filter(|detail| !detail.is_empty())
                .unwrap_or_else(|| refusal_words(&agent.name, rejected.refusal()))
        )),
        None => Err(anyhow!("the daemon gave no verdict")),
    }
}

/// Why an agent did not take an input, as a sentence about it.
fn refusal_words(name: &str, refusal: Refusal) -> String {
    match refusal {
        Refusal::Unspecified => format!("{name} refused it"),
        Refusal::ClosedAsk => "the question it answers is no longer open".to_owned(),
        Refusal::NotQueued => "the message it names is no longer waiting".to_owned(),
        Refusal::Unsupported => format!("{name} cannot take that input"),
        Refusal::Draining => format!("{name} is finishing its last turn and takes nothing new"),
        Refusal::Exiting => format!("{name} is stopping"),
        Refusal::Exited => {
            format!("{name} has stopped; start it again with `amux resume {name} <text>`")
        }
        Refusal::ConversationElsewhere => format!(
            "Claude's own view switched to another conversation, so {name}'s conversation is \
             not the one on its screen"
        ),
        Refusal::TooLong => format!("the prompt is longer than {name} takes"),
        Refusal::AgentClosed => {
            format!("{name} is settled; start it again with `amux resume {name} <text>`")
        }
    }
}

pub async fn settle(client: &Client, reference: &str) -> Result<()> {
    let agent = resolve(client, reference).await?;
    client
        .agent(&agent)
        .set_filing(Filing::Closed)
        .await
        .map_err(crate::refused)?;
    println!("Settled {}.", agent.name);
    Ok(())
}

pub async fn delete(client: &Client, reference: &str, discard_changes: bool) -> Result<()> {
    let agent = resolve(client, reference).await?;
    client
        .agent(&agent)
        .delete(discard_changes)
        .await
        .map_err(crate::refused)?;
    println!("Deleted {}.", agent.name);
    Ok(())
}

pub async fn resume(client: &Client, reference: &str, text: Option<&str>) -> Result<()> {
    let agent = resolve(client, reference).await?;
    let resumed = client
        .agent(&agent)
        .resume(text.map(submission), false)
        .await
        .map_err(crate::refused)?;
    println!("Resumed {}: {}", resumed.name, state(&resumed));
    Ok(())
}

pub async fn rename(client: &Client, reference: &str, name: &str) -> Result<()> {
    let agent = resolve(client, reference).await?;
    let renamed = client
        .agent(&agent)
        .rename(name)
        .await
        .map_err(crate::refused)?;
    println!("Renamed {} to {}.", agent.name, renamed.name);
    Ok(())
}

pub async fn dump(
    admin: &mut crate::pairing::Admin,
    reason: Option<String>,
    send: bool,
) -> Result<()> {
    let reason = reason.unwrap_or_default();
    let response = admin
        .dump(DumpRequest {
            reason: reason.clone(),
            // The command line shows no chat.
            ..DumpRequest::default()
        })
        .await
        .map_err(crate::plain)?
        .into_inner();
    if !send {
        println!("{}", response.report_path);
        return Ok(());
    }
    let header = serde_json::json!({
        "build": node::release::version(),
        "note": reason,
        "parts": {
            "frame": {"absent": {"reason": "sent from the command line, which has no screen"}},
            "trace": {"absent": {"reason": "sent from the command line, which has no screen"}},
        },
    });
    let sent = admin
        .submit_report(wire::SubmitReportRequest {
            dump_path: response.report_path,
            files: vec![wire::DumpFile {
                name: "report.json".to_owned(),
                contents: serde_json::to_vec_pretty(&header)?,
            }],
        })
        .await
        .map_err(crate::plain)?
        .into_inner();
    println!("{}", sent.report_path);
    if sent.not_sent.is_empty() {
        eprintln!("Sent as report {}.", sent.id);
        Ok(())
    } else {
        anyhow::bail!("not sent: {}", sent.not_sent)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `--permission` is the permission and `--mode` the mode, for every
    /// provider; plan, and OpenCode's build, named as the permission are
    /// refused, saying to use `--mode`.
    #[test]
    fn new_sends_the_permission_as_the_permission_and_plan_as_the_mode() {
        let agent = |id: &str| id.parse::<CliAgent>().unwrap();
        let asked = |id: &str, permission: Option<&str>, mode: Option<&str>| {
            new_settings(
                &agent(id),
                None,
                None,
                permission.map(str::to_owned),
                mode.map(str::to_owned),
            )
            .map(|settings| (settings.permission, settings.mode))
            .map_err(|refused| refused.to_string())
        };
        let some = |value: &str| Some(value.to_owned());
        for id in ["claude", "antigravity", "opencode", "codex"] {
            assert_eq!(
                asked(id, None, Some("plan")),
                Ok((None, some("plan"))),
                "{id}"
            );
        }
        assert_eq!(
            asked("claude", Some("acceptEdits"), Some("plan")),
            Ok((some("acceptEdits"), some("plan"))),
            "planning, with a permission to go back to"
        );
        assert_eq!(
            asked("antigravity", Some("accept-edits"), None),
            Ok((some("accept-edits"), None)),
            "Antigravity's accept-edits is a permission, not a mode"
        );
        assert_eq!(
            asked("claude", Some("default"), None),
            Ok((some("default"), None))
        );
        for (id, name) in [
            ("claude", "Claude"),
            ("antigravity", "Antigravity"),
            ("codex", "Codex"),
        ] {
            assert_eq!(
                asked(id, Some("plan"), None),
                Err(format!(
                    "plan is a mode, not a permission: whether {name} plans is chosen with \
                     --mode plan"
                )),
            );
        }
        assert_eq!(
            asked("opencode", Some("build"), None),
            Err(
                "build is one of OpenCode's modes, not a permission: choose it with --mode build"
                    .to_owned()
            ),
        );
        assert_eq!(
            asked("opencode", Some("plan"), None),
            Err(
                "plan is a mode, not a permission: whether OpenCode plans is chosen with --mode \
                 plan"
                    .to_owned()
            ),
        );
    }

    /// Claude runs as its host publishes unless the command names the
    /// interface for this one agent.
    #[test]
    fn a_new_claude_runs_the_kind_its_host_publishes() {
        use ChatInSetting::{Amux, Native};
        let claude = &CliAgent::Claude;
        assert_eq!(kind_for(claude, None, Kind::ClaudePty), Kind::ClaudePty);
        assert_eq!(kind_for(claude, None, Kind::ClaudeSdk), Kind::ClaudeSdk);
        assert_eq!(kind_for(claude, None, Kind::Unspecified), Kind::ClaudeSdk);
        assert_eq!(
            kind_for(claude, Some(Native), Kind::ClaudeSdk),
            Kind::ClaudePty
        );
        assert_eq!(
            kind_for(claude, Some(Amux), Kind::ClaudePty),
            Kind::ClaudeSdk
        );
        assert_eq!(
            kind_for(&CliAgent::Codex, None, Kind::ClaudePty),
            Kind::Codex
        );
    }

    /// An agent whose host is out of reach reads as its host away, as the
    /// clients' rows do: the last phase this machine heard ("working") is
    /// not what the agent is doing now.
    #[test]
    fn ls_says_an_agent_on_an_away_host_is_away_not_its_last_phase() {
        let host = |id: u8, name: &str, reach: wire::trusted::Reach| {
            HostEntry::trusted_host(vec![id; 16], name, reach)
        };
        let agent = |id: u8, host: u8, name: &str| Agent {
            agent_id: vec![id; 16],
            host_id: vec![host; 16],
            name: name.into(),
            kind: Kind::Codex as i32,
            lifecycle: Lifecycle::Live as i32,
            status: Some(Box::new(wire::AgentStatus {
                phase: Phase::Working as i32,
                working_on: Some("Reply with only the word hello.".into()),
                ..wire::AgentStatus::default()
            })),
            ..Agent::default()
        };
        let table = ls_table(
            &[
                host(
                    1,
                    "pdesk",
                    wire::trusted::Reach::Online(wire::Online::via(wire::RouteKind::Direct)),
                ),
                host(2, "plap", wire::trusted::Reach::Away(wire::Away {})),
            ],
            &[agent(1, 1, "here"), agent(2, 2, "c1")],
        );
        let line = |name: &str| {
            table
                .lines()
                .find(|line| line.contains(name))
                .unwrap_or_else(|| panic!("{name} is not listed:\n{table}"))
                .to_owned()
        };
        assert!(
            line("pdesk/here").ends_with("working: Reply with only the word hello."),
            "{table}"
        );
        assert!(line("plap/c1").ends_with("plap is away"), "{table}");
    }

    /// The listing names each agent's program as `amux new` takes it: an
    /// ACP agent by its own id.
    #[test]
    fn ls_names_each_agents_program() {
        let agent = |id: u8, name: &str, kind: Kind, provider: &str| Agent {
            agent_id: vec![id; 16],
            host_id: vec![1; 16],
            name: name.into(),
            kind: kind as i32,
            provider: provider.into(),
            lifecycle: Lifecycle::Live as i32,
            status: wire::AgentStatus::in_phase(Phase::Idle),
            created_at_ms: i64::from(id),
            ..Agent::default()
        };
        let table = ls_table(
            &[],
            &[
                agent(1, "cl", Kind::ClaudeSdk, "claude"),
                agent(2, "open", Kind::Acp, "opencode"),
                agent(3, "cx", Kind::Codex, "codex"),
            ],
        );
        let words: Vec<Vec<&str>> = table
            .lines()
            .map(|line| line.split_whitespace().collect())
            .collect();
        assert_eq!(words[0], ["NAME", "ID", "AGENT", "STATE"], "{table}");
        assert_eq!(words[1][2], "claude", "{table}");
        assert_eq!(words[2][2], "opencode", "{table}");
        assert_eq!(words[3][2], "codex", "{table}");
    }
}
