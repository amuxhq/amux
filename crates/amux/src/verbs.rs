//! The agent verbs: each is one call on the agent's host, addressed to it
//! through the selected profile's node, and `ls` one read of the node's
//! inventory to its CaughtUp.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Result, anyhow, bail};
use app_core::fleet::worktree;
use futures_util::StreamExt as _;
use uuid::Uuid;
use wire::create_agent_request::ContinueFrom;
use wire::{
    Agent, CreateAgentRequest, DumpRequest, Filing, HostEntry, Input, Kind, Lifecycle, Phase,
    PromptInput, PromptSubmission, Refusal, SandboxPower, inventory_event, send_input_response,
};

use crate::pairing::Typed;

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
/// word `amux new` takes, whichever kind it runs as.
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
    match agent.exit_words() {
        Some(detail) if words.is_empty() => Some(detail),
        Some(detail) => Some(format!("{words}: {detail}")),
        None => (!words.is_empty()).then(|| words.to_owned()),
    }
}

fn state(agent: &Agent) -> String {
    if agent.filing() == Filing::Closed {
        return "settled".to_owned();
    }
    let exited = Lifecycle::try_from(agent.lifecycle) == Ok(Lifecycle::Exited);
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
    let live = Lifecycle::try_from(agent.lifecycle) != Ok(Lifecycle::Exited)
        && agent.filing() != Filing::Closed;
    match hosts.iter().find(|host| host.host_id() == agent.host_id) {
        Some(host) if live && host.revoked() => {
            format!("{host_name} unpaired this device")
        }
        Some(host) if live && matches!(host.reach(), Some(wire::trusted::Reach::Away(_))) => {
            format!("{host_name} is away")
        }
        Some(host) if live && !host.reachable() => {
            format!("{host_name} is offline")
        }
        _ => state(agent),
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
            wire::agents::CLAUDE => Ok(Self::Claude),
            wire::agents::CODEX => Ok(Self::Codex),
            id => match settings::agents::id_problem(id) {
                None => Ok(Self::Other(id.to_owned())),
                Some(problem) => Err(problem),
            },
        }
    }
}

/// A prompt in the input arm the agent's kind takes.
/// A first prompt for a create or a resume.
fn submission(text: &str) -> PromptSubmission {
    PromptSubmission {
        input_id: Uuid::new_v4().as_bytes().to_vec(),
        prompt: Some(PromptInput {
            text: text.to_owned(),
            attachments: Vec::new(),
            experimental: Default::default(),
        }),
        ..Default::default()
    }
}

/// A prompt in the arm of the agent's kind. A kind this build has no name
/// for is refused here: sent in another kind's arm, the agent's host would
/// refuse it with words about the wrong thing.
pub fn prompt(kind: i32, text: &str) -> Result<Input> {
    let prompt = PromptInput {
        text: text.to_owned(),
        attachments: Vec::new(),
        experimental: Default::default(),
    };
    let kind = Kind::try_from(kind).unwrap_or(Kind::Unspecified);
    let of = app_core::act_input(kind, app_core::feed::inputs::Act::Prompt(prompt)).ok_or_else(
        || anyhow!("this amux is older than that agent's host and cannot send to it; update amux"),
    )?;
    Ok(Input::new(Uuid::new_v4().as_bytes().to_vec(), of))
}

pub struct Create {
    pub agent: CliAgent,
    pub name: Option<String>,
    pub cwd: Option<PathBuf>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub permission: Option<String>,
    pub mode: Option<String>,
    pub prompt: Option<String>,
    /// Continue a copy of this chat from outside amux.
    pub resume: Option<String>,
    /// Continue a copy of the working directory's newest chat from outside
    /// amux.
    pub continue_newest: bool,
    pub args: Vec<String>,
}

impl CliAgent {
    /// The provider id the agent is created under.
    pub fn provider(&self) -> &str {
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
/// that sets it, as is any other of the host's catalogue's modes that is no
/// permission there (OpenCode's build). So is one that neither the host offers
/// nor amux knows the provider to have, which the provider would end over once
/// started. The host decides the rest.
fn new_settings(
    agent: &CliAgent,
    catalogue: Option<&wire::Catalogue>,
    model: Option<String>,
    effort: Option<String>,
    permission: Option<String>,
    mode: Option<String>,
) -> Result<wire::AgentSettings> {
    if let Some(permission) = permission.as_deref() {
        let name = wire::agents::name_or_id(agent.provider());
        let modes = catalogue.map_or(&[][..], |catalogue| &catalogue.modes[..]);
        let mode_of = modes.iter().find(|mode| mode.value == permission);
        if permission == wire::permissions::PLAN || mode_of.is_some_and(|mode| mode.plans) {
            bail!(
                "{permission} is a mode, not a permission: whether {name} plans is chosen with \
                 --mode {permission}"
            );
        }
        // Claude's and Antigravity's mode that does not plan shares its
        // value with a permission; OpenCode's is no permission.
        let a_permission = catalogue.is_some_and(|catalogue| {
            catalogue
                .permissions
                .iter()
                .any(|offered| offered.value == permission)
        });
        if mode_of.is_some() && !a_permission {
            bail!(
                "{permission} is one of {name}'s modes, not a permission: choose it with --mode \
                 {permission}"
            );
        }
        let offered = wire::permissions::offered(agent.provider(), catalogue);
        let mut known = wire::permissions::known_of(agent.provider()).iter();
        if !(offered.is_empty() || a_permission || known.any(|known| known.value == permission)) {
            let offered: Vec<_> = offered.iter().map(|one| &*one.value).collect();
            bail!(
                "{permission} is not one of {name}'s permissions, which are {}",
                offered.join(", ")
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

impl Create {
    /// Its working directory, from the root.
    pub fn folder(&self) -> Result<PathBuf> {
        Ok(match &self.cwd {
            Some(cwd) => std::path::absolute(cwd)?,
            None => std::env::current_dir()?,
        })
    }

    /// The settings asked for, checked against what `host` offers.
    pub async fn settings(&self, client: &Client, host: &[u8]) -> Result<wire::AgentSettings> {
        if !self.args.is_empty() && !matches!(self.agent, CliAgent::Claude) {
            bail!("only Claude takes extra arguments");
        }
        // The host's catalogue says which of the provider's values are modes,
        // asked for only to check a permission; without it the host decides.
        let catalogue = match self.permission {
            Some(_) => client
                .host(host)
                .offered(self.agent.provider())
                .await
                .ok()
                .flatten(),
            None => None,
        };
        new_settings(
            &self.agent,
            catalogue.as_ref(),
            self.model.clone(),
            self.effort.clone(),
            self.permission.clone(),
            self.mode.clone(),
        )
    }

    /// The agent asked for, with no folder yet.
    pub fn request(self, settings: wire::AgentSettings) -> CreateAgentRequest {
        CreateAgentRequest {
            continue_from: match (self.resume, self.continue_newest) {
                (Some(session), _) => Some(ContinueFrom::Session(session)),
                (None, true) => Some(ContinueFrom::NewestSession(wire::Empty {})),
                (None, false) => None,
            },
            agent_id: Uuid::new_v4().as_bytes().to_vec(),
            name: self.name,
            initial_prompt: self.prompt.as_deref().map(submission),
            provider: self.agent.provider().to_owned(),
            settings: Some(settings),
            args: self.args,
            ..CreateAgentRequest::default()
        }
    }
}

/// `amux new`: an agent as the terminal app starts one, made on `host`, in a
/// new worktree of its folder's repository where one is given. What is not
/// given is left to the host, which starts it on the person's remembered
/// picks and otherwise on the provider's own settings.
pub async fn create(
    client: &Client,
    host: &[u8],
    create: Create,
    new_worktree: Option<wire::NewWorktree>,
) -> Result<()> {
    let folder = create.folder()?.to_string_lossy().into_owned();
    let settings = create.settings(client, host).await?;
    if let Some(new) = &new_worktree {
        let of = wire::list_start_points_request::Of::Folder(folder.clone());
        crate::in_sandboxes::check(client, host, of, new.start_from.as_ref()).await?;
    }
    let from = new_worktree.as_ref().map(|new| new.start_from.clone());
    let request = CreateAgentRequest {
        folder,
        new_worktree,
        ..create.request(settings)
    };
    let agent = client
        .host(host)
        .agents()
        .create(request)
        .await
        .map_err(crate::refused)?;
    if let Some(from) = from {
        return in_a_new_worktree(client, &agent, from).await;
    }
    println!(
        "Created {} ({}): {}",
        agent.name,
        Uuid::from_slice(&agent.agent_id)?,
        state(&agent)
    );
    Ok(())
}

/// `folder` as a person reads it, from their home folder where it is in that.
fn from_home(folder: &str) -> String {
    let folder = Path::new(folder);
    let home = os::paths::home_dir();
    let below = home.and_then(|home| Some(Path::new("~").join(folder.strip_prefix(home).ok()?)));
    below.as_deref().unwrap_or(folder).display().to_string()
}

/// Says where `agent` works once its host has made the worktree, and which
/// files that got.
async fn in_a_new_worktree(
    client: &Client,
    agent: &Agent,
    from: Option<wire::StartFrom>,
) -> Result<()> {
    use wire::start_from::At;
    let inventory = client.inventory().subscribe().await;
    let mut inventory = inventory.map_err(crate::refused)?;
    let made = loop {
        let Some(event) = inventory.next().await else {
            bail!("the inventory ended before the worktree was made");
        };
        let row = match event.map_err(crate::refused)?.of {
            Some(inventory_event::Of::Agent(row)) if row.agent_id == agent.agent_id => row,
            Some(inventory_event::Of::AgentRemoved(gone)) if gone.agent_id == agent.agent_id => {
                bail!("{} was deleted before its worktree was made", agent.name);
            }
            _ => continue,
        };
        if let Some(made) = row.worktree {
            break made;
        }
        if row.lifecycle() == Lifecycle::Exited {
            bail!("{} {}", row.name, state(&row));
        }
    };
    let from = match from.and_then(|from| from.at) {
        Some(At::PullRequest(number)) => format!(" from pull request #{number}"),
        _ if made.from_branch.is_empty() => String::new(),
        _ => format!(" from {}", made.from_branch),
    };
    println!(
        "✓ {} works in {}, on a new branch{from}",
        agent.name,
        from_home(&agent.folder)
    );
    if let Some(copied) = worktree::copied(&made) {
        println!("  {copied}");
    }
    if let Some((said, lines)) = worktree::not_copied(&made) {
        println!("  {said}");
        for line in lines {
            println!("    {line}");
        }
    }
    Ok(())
}

pub async fn send(client: &Client, reference: &str, text: &str) -> Result<()> {
    let agent = resolve(client, reference).await?;
    let response = client
        .agent(&agent)
        .send_input(prompt(agent.kind, text)?)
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
    if is_all_of_a_lost_sandbox(client, &agent).await? {
        let deleted = client.sandboxes().delete(&agent.host_id).await;
        deleted.map_err(crate::refused)?;
        println!("Deleted {}.", agent.name);
        return Ok(());
    }
    let its = client.agent(&agent);
    let preview = its.preview_delete().await.map_err(crate::refused)?;
    let (asks, stays) = match preview.filter(|_| !discard_changes) {
        Some(preview) => with_its_worktree(&agent, &preview),
        None => (None, None),
    };
    if let Some(asks) = asks {
        println!("{asks}");
        let question = format!("Delete {}?", agent.name);
        if !Typed::new().yes(&question).await? {
            bail!("Nothing was deleted. --discard-changes deletes it all without asking.");
        }
    }
    its.delete(discard_changes).await.map_err(crate::refused)?;
    println!("Deleted {}.", agent.name);
    if let Some(stays) = stays {
        println!("{stays}");
    }
    Ok(())
}

/// What a person is told of the agent's worktree as it is deleted: before it,
/// what goes with the worktree that Git shows no change to, and after it, that
/// the worktree stays for what is uncommitted there.
fn with_its_worktree(
    agent: &Agent,
    preview: &wire::PreviewDeleteResponse,
) -> (Option<String>, Option<String>) {
    let changed = preview.uncommitted.as_ref().map_or(0, |its| its.files);
    match (preview.removes_workspace, changed) {
        (false, _) => (None, None),
        (true, 0) => (worktree::copies_go(&preview.changed_copies), None),
        (true, changed) => {
            let files = if changed == 1 { "file" } else { "files" };
            let folder = from_home(&agent.folder);
            let stays =
                format!("Its worktree stays in {folder}, with {changed} uncommitted {files}.");
            (None, Some(stays))
        }
    }
}

/// Whether `agent` is the only chat of a sandbox whose machine its provider
/// no longer has. Nothing there answers a delete, and there is nothing left
/// to lose: what remains is on the person's devices.
async fn is_all_of_a_lost_sandbox(client: &Client, agent: &Agent) -> Result<bool> {
    let said = client.sandboxes().now().await.map_err(crate::refused)?;
    let lost = said.is_some_and(|said| {
        said.sandboxes.iter().any(|sandbox| {
            sandbox.sandbox_id == agent.host_id && sandbox.power() == SandboxPower::Gone
        })
    });
    if !lost {
        return Ok(false);
    }
    let (_, agents) = inventory(client).await?;
    // A subagent goes with the chat that started it there.
    let another = agents.iter().any(|other| {
        let there = |host: &[u8]| host == agent.host_id;
        there(&other.host_id)
            && other.agent_id != agent.agent_id
            && !other.parent.as_ref().is_some_and(|of| there(&of.host_id))
    });
    Ok(!another)
}

pub async fn resume(client: &Client, reference: &str, text: Option<&str>) -> Result<()> {
    let agent = resolve(client, reference).await?;
    let resumed = client
        .agent(&agent)
        .resume(text.map(submission))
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

pub async fn dump(admin: &client::Admin, reason: Option<String>, send: bool) -> Result<()> {
    let reason = reason.unwrap_or_default();
    let response = admin
        .dump(DumpRequest {
            reason: reason.clone(),
            // The command line shows no chat.
            ..DumpRequest::default()
        })
        .await
        .map_err(crate::refused)?;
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
        .map_err(crate::refused)?;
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

    /// A prompt goes in the arm of the agent's kind, and an agent of a kind
    /// this build has no name for is not sent one as if it were Claude.
    #[test]
    fn a_prompt_for_a_kind_this_build_does_not_know_is_refused() {
        for kind in [Kind::Claude, Kind::Codex, Kind::Acp] {
            let input = prompt(kind as i32, "go").unwrap();
            assert_eq!(input.kind(), kind, "{input:?}");
        }
        let refused = prompt(99, "go").unwrap_err().to_string();
        assert!(refused.contains("update amux"), "{refused}");
    }

    /// A worktree with uncommitted changes stays, its copies with it. One that
    /// goes takes what was changed in those along, which is asked first.
    #[test]
    fn what_becomes_of_an_agents_worktree_is_said_as_it_is_deleted() {
        let agent = Agent {
            folder: "/srv/worktrees/shop/fix".to_owned(),
            ..Agent::default()
        };
        let said = |removes_workspace, files, copies: &[&str]| {
            let preview = wire::PreviewDeleteResponse {
                removes_workspace,
                uncommitted: Some(wire::ChangeTotals {
                    files,
                    ..Default::default()
                }),
                changed_copies: copies.iter().map(|&path| path.to_owned()).collect(),
                ..Default::default()
            };
            with_its_worktree(&agent, &preview)
        };
        let goes = "Its .env differs from the one in your checkout, and will be deleted with it.";
        let stays = "Its worktree stays in /srv/worktrees/shop/fix, with 1 uncommitted file.";
        assert_eq!(said(true, 0, &[]), (None, None));
        assert_eq!(said(true, 0, &[".env"]), (Some(goes.to_owned()), None));
        assert_eq!(said(true, 1, &[".env"]), (None, Some(stays.to_owned())));
        assert_eq!(said(false, 1, &[]), (None, None), "it works in a checkout");
    }

    /// `--permission` is the permission and `--mode` the mode, for every
    /// provider; plan, and a mode the host's catalogue offers that is no
    /// permission there (OpenCode's build), named as the permission are
    /// refused, saying to use `--mode`.
    #[test]
    fn new_sends_the_permission_as_the_permission_and_plan_as_the_mode() {
        let agent = |id: &str| id.parse::<CliAgent>().unwrap();
        let mode = |value: &str, plans: bool| wire::OfferedMode {
            value: value.into(),
            plans,
            ..Default::default()
        };
        let permission = |value: &str| wire::OfferedPermission {
            value: value.into(),
            ..Default::default()
        };
        // As the hosts' catalogues list them: Claude's and Antigravity's
        // mode that does not plan is also a permission; OpenCode's is not.
        let catalogue = |id: &str| match id {
            "claude" => Some(wire::Catalogue {
                modes: vec![mode("default", false), mode("plan", true)],
                permissions: vec![permission("default"), permission("acceptEdits")],
                ..Default::default()
            }),
            "antigravity" => Some(wire::Catalogue {
                modes: vec![mode("default", false), mode("plan", true)],
                permissions: vec![permission("default"), permission("accept-edits")],
                ..Default::default()
            }),
            "opencode" => Some(wire::Catalogue {
                modes: vec![mode("build", false), mode("plan", true)],
                ..Default::default()
            }),
            _ => None,
        };
        let asked = |id: &str, permission: Option<&str>, mode: Option<&str>| {
            new_settings(
                &agent(id),
                catalogue(id).as_ref(),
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
        assert_eq!(
            asked("claude", Some("yolo"), None),
            Err(
                "yolo is not one of Claude's permissions, which are default, acceptEdits"
                    .to_owned()
            ),
        );
        assert_eq!(
            asked("codex", Some("yolo"), None),
            Err(
                "yolo is not one of Codex's permissions, which are read-only, default, auto, \
                 full-access"
                    .to_owned()
            ),
            "with no catalogue to read"
        );
        assert!(
            asked("claude", Some("auto"), None).is_ok(),
            "some models take it"
        );
        assert!(
            asked("my-agent", Some("careful"), None).is_ok(),
            "amux knows none of its"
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

    /// One settled before its sandbox had a machine never ran, and nothing
    /// there says that it ended.
    #[test]
    fn ls_says_a_settled_agent_is_settled_whatever_it_was_at() {
        let agent = Agent {
            agent_id: vec![1; 16],
            host_id: vec![2; 16],
            name: "big".into(),
            lifecycle: Lifecycle::Live as i32,
            filing: Filing::Closed as i32,
            status: wire::AgentStatus::in_phase(Phase::Starting),
            ..Agent::default()
        };
        for reach in [
            wire::trusted::Reach::Online(wire::Online::via(wire::RouteKind::Direct)),
            wire::trusted::Reach::Away(wire::Away {}),
        ] {
            let host = HostEntry::trusted_host(vec![2; 16], "E2B", reach);
            let table = ls_table(&[host], std::slice::from_ref(&agent));
            assert!(table.trim_end().ends_with("settled"), "{table}");
        }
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
                agent(1, "cl", Kind::Claude, "claude"),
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
