//! amux's tool server: `amux internal mcp <dir>`, which the harness spawns from the
//! install path and speaks MCP to over stdio.
//!
//! Its identity is its agent's directory. Five fleet tools (list_agents,
//! list_hosts, message_agent, start_agent, stop_subagent) dial the daemon at
//! `<dir>/tools.sock`, the socket the daemon listens on for this agent alone, so whoever answers knows the
//! caller is this agent from the connection, and nothing in a request
//! claims an id. What the tools read (the fleet, and the agent or host a
//! name means) the daemon answers from what it holds. What they do (a
//! message, a new agent, a stop) is addressed to the host that owns the agent
//! it acts on, by that host's id as the call's authority: the daemon answers a
//! call for its own host and passes any other on, unread, to the host it
//! names, which applies every rule about the caller against its own row.
//!
//! start_subagent asks the agent process instead, on `<dir>/private/agent.sock`,
//! naming the host by the id the daemon resolved its name to, and the
//! agent process makes the create, addressed to that host, on the same
//! socket ([`create`]): an agent waits for the children it asked for, and
//! this way its process knows of each one before any daemon does, even one
//! made on another host. An agent start_agent makes is nobody's child, so
//! nothing waits for it and its create goes straight to the daemon. The
//! other two never reach the daemon:
//! set_working_on returns ok and is observed by the interpreter as the provider's
//! tool-call fact, and attach_file writes the file into `<dir>/blobs/` and
//! returns the element the model puts in its reply. Nothing here writes
//! the journal; the agent process is its one writer.
//!
//! A fleet call made while the daemon is being replaced retries for a few
//! seconds; with no daemon at all it says so plainly, and so does a spawn
//! whose agent process is not listening.

use std::path::{Path, PathBuf};
use std::time::Duration;

use agent_core::Spawn;
pub use agent_dir::TOOLS_SOCK;
use agent_dir::agent_sock::{self, Spawned};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tonic::transport::{Channel, Endpoint};
use tonic::{Code, Status};
use uuid::Uuid;
use wire::agent_service_client::AgentServiceClient;
use wire::approval_service_client::ApprovalServiceClient;
use wire::host_service_client::HostServiceClient;
use wire::inventory_service_client::InventoryServiceClient;
use wire::sandbox_service_client::SandboxServiceClient;
use wire::{
    Agent, AgentRef, Attachment, CreateAgentRequest, ExitCause, Filing, HostEntry, Lifecycle,
    PromptInput, PromptSubmission, ResolveAgentRequest, ResolveHostRequest, SendMessageRequest,
    SetFilingRequest, SpawnAsk, StartTaskRequest, SubscribeInventoryRequest, attachment,
    inventory_event,
};

use crate::dir;

/// What a fleet call answers when no daemon is listening.
pub const NOT_RUNNING: &str = "amux daemon isn't running";

/// What a spawn answers when its agent process is not listening on the
/// socket its tool server asks through.
pub const NOT_TAKING_SPAWNS: &str = "this agent's process is not taking spawn requests";

/// An update replaces the tool server of an agent that runs before it replaces
/// the agent's process.
const TOO_OLD_TO_ASK: &str = "amux was updated since this agent started, and it can ask for this \
                              only after this agent's next start. Nobody was asked. Tell your \
                              person to stop this agent and send it a message, and go on with \
                              what doesn't need the key.";

/// How long a fleet call keeps redialling a daemon that is not answering:
/// long enough to cover an update's restart.
pub const RETRY_WINDOW: Duration = Duration::from_secs(5);

/// What a call answers when the daemon's answer holds no agent row.
const NO_AGENT: &str = "the daemon's answer named no agent";

/// What a call answers when the daemon's answer names no host it could be
/// addressed to.
const NO_HOST: &str = "the daemon's answer named no host";

/// The authority of a call answered by the daemon serving the socket, for
/// itself: anything that is not a host id is.
const HERE: &str = "amux-tools";

const PROTOCOL_VERSION: &str = "2025-06-18";

/// Every tool this server offers, whether Claude may run it without asking,
/// and whether Claude lists it without a tool search. `attach_file` asks:
/// it reads any file the agent names and copies it into the blob folder,
/// which Claude may read without asking, so letting it through unasked
/// would read files the person's own permission rules deny. Claude's check
/// sees the call before the file is read, as for any read.
///
/// Claude defers a tool server's tools behind its tool search, so a model
/// knows a deferred tool by its name alone until it searches. Seven are
/// always loaded: an agent that never loads attach_file names a picture
/// or a document where it should show it, one that never loads list_secrets
/// and the two that use one asks for a key in the chat or looks for one in
/// files, and starting, messaging and finding agents is what the server is
/// for. stop_subagent is wanted only after a start, when the agent already has
/// the tools; set_working_on has the provider's own title to fall back on;
/// list_hosts is named in start_subagent's description, and so is start_agent,
/// which is wanted only when the person asks for an agent of their own.
pub(crate) const TOOLS: [Tool; 11] = [
    Tool::new(wire::START_TOOL, true, true),
    Tool::new(wire::MESSAGE_TOOL, true, true),
    Tool::new(wire::AGENTS_TOOL, true, true),
    Tool::new(wire::ATTACH_TOOL, false, true),
    Tool::new(wire::LIST_SECRETS_TOOL, true, true),
    // The person is asked by amux itself.
    Tool::new(wire::REQUEST_WITH_SECRET_TOOL, true, true),
    Tool::new(wire::RUN_WITH_SECRET_TOOL, true, true),
    Tool::new(wire::START_TOP_LEVEL_TOOL, true, false),
    Tool::new(wire::STOP_TOOL, true, false),
    Tool::new(wire::HOSTS_TOOL, true, false),
    Tool::new(wire::WORKING_ON_TOOL, true, false),
];

/// One of the server's tools as [`TOOLS`] lists it.
#[derive(Clone, Copy)]
pub(crate) struct Tool {
    pub(crate) name: &'static str,
    /// Claude may run it without asking.
    pub(crate) unasked: bool,
    /// Claude lists it without a tool search.
    pub(crate) always_loaded: bool,
}

impl Tool {
    const fn new(name: &'static str, unasked: bool, always_loaded: bool) -> Self {
        Self {
            name,
            unasked,
            always_loaded,
        }
    }
}

/// The tools Claude may run without asking.
pub(crate) fn unasked() -> impl Iterator<Item = &'static str> {
    TOOLS
        .into_iter()
        .filter_map(|tool| tool.unasked.then_some(tool.name))
}

const AGENTS: &str = "List the amux fleet: every agent the person has not settled, with its \
name, provider (the agent program it runs: claude, codex or an ACP agent's id), host, whether \
it is live, what it is doing, what it declared it is working on (else its conversation's title), \
its model, effort, permission (by its provider's own value) and branch when known, its \
parent, the agent that started it when that is not its parent, and which one is you.";
const HOSTS: &str = "List the hosts this fleet trusts: each one's name, whether it is online, \
which one is this host, and the agents each offers to start, with the models and efforts each \
takes, the permissions it can start on by its own values with how each behaves, its \
defaults, and whether it can fork your conversation; and your own permission. \
start_subagent and start_agent pick from this.";
const SEND: &str = "Send a message to another amux agent by name. It answers once the \
recipient's provider has the message, or says why it could not. A message to one of your own \
subagents continues it, whether it is working or has finished: that is how you give it more \
work. A subagent that was stopped is started again only by its parent. To answer an agent that \
wrote to you, send to its name. An agent in a sandbox reaches only the agents there and the one \
that started it: when the result says can_answer is false, or a message to you says that you can't \
answer it, no answer comes, so ask for none and wait for none.";
const SPAWN: &str = "Start a subagent: a child agent that does a task and reports back to you \
(for an agent of the person's own, which they asked for, use start_agent). \
Unlike your provider's own subagents, it shows in the person's fleet, can be claude, codex or \
another agent a host offers (list_hosts lists them with their models, efforts and \
permissions), can run on another paired host, and outlives your turn. It works in your working \
directory on this host unless you give a cwd; on another host, give a folder there, and ask the \
person which one if you do not know one. Choose its model and effort for the work. Its \
permission is one of its own provider's, as list_hosts lists them (claude's are default, \
acceptEdits, auto and bypassPermissions); left out, it is yours for your own provider (the \
start is refused if its model or host does not offer yours: pick a model that takes it, or name \
a narrower one), else the widest of its own that does no more than yours. It is never wider \
than yours; while you plan, yours is the one you go back to. It starts working, never planning. \
workspace new_worktree starts it in a new git worktree, on a branch named after it made from what \
its folder has checked out, or from the branch or pull_request you name; new_sandbox on a machine \
of its own, with a clone and any permission. fork starts it from a \
copy of your conversation so far, with task as its next message: only for the same provider \
as yours, on this host. When it finishes, its last message arrives as a new message in the \
main conversation of the amux agent these tools belong to (a provider subagent of yours that \
calls this starts the child for that agent, and fork copies that agent's conversation, not \
the provider subagent's). Do not poll or wait for it. A later message_agent to it continues \
it.";
const START_TOP_LEVEL: &str = "Start an agent of the person's own: one at the top level of their \
fleet, with no tie to you. Use it only when the person asks for a new or separate agent to work \
with themselves; to hand off work whose result you need, use start_subagent. It does not report \
to you, stop_subagent does not reach it, and it stays when you are settled or deleted; either of \
you can message the other by name with message_agent. It starts with nothing of your \
conversation, so task says all it needs to know. The rest is as start_subagent: the same agents, \
hosts, models, efforts and permissions, as list_hosts lists them, and a permission never wider \
than yours, which it gets when none is named. workspace, branch and pull_request are as there too. \
Tell the person the name it answers with.";
const STOP: &str = "Stop one of your own subagents now, done with it: its turn is \
cancelled, it ends, and so do the agents it started. Its history stays, and a later \
message_agent from you starts it again.";
const STATUS: &str = "Set what you are working on, so people and other agents can find the \
right collaborator. Until you set it, the fleet shows your conversation's title. Null clears \
it.";
const ATTACH: &str = "Attach a file from this host to your reply, to show it there: a picture, \
a document, or a file that may be gone or changed later. To point at a file in the code, write \
its path instead. Returns an amux attachment element; put that element in your reply exactly as returned.";

const LIST_SECRETS: &str = "The secrets the person has saved: names, descriptions and websites, \
never the keys. Look here before you ask for one. If what you need isn't here, or what's here can't \
do it, call run_with_secret or request_with_secret all the same, with the key as `new`: the person \
adds it as they answer.";

/// What the list says when it is empty. A model that reads only `[]` goes on
/// to search the person's files for the key, or asks for it in the chat.
const NO_SECRETS: &str = "There are none. Don't look for the key anywhere else, and don't ask \
for it in the chat: call run_with_secret or request_with_secret with the key as `new`, and the \
person adds it as they answer.";

/// What it says where the person's devices have not given it to this one.
const NOT_SHARED: &str = "The person's secrets aren't shared with this computer, so amux can't say \
which there are. Don't look for the key anywhere else, and don't ask for it in the chat: call \
run_with_secret or request_with_secret with the key as `new`, or as `saved` if the person said what \
it is called. They can allow it all the same.";

const REQUEST_WITH_SECRET: &str = "Makes a web request that needs a key you don't have. The \
person is asked to allow it, amux puts their key in, and you get the answer without ever seeing the \
key. Once they allow reading from a site, more GET requests there answer straight away until you \
finish. Anything that changes something is asked about each time.";

const RUN_WITH_SECRET: &str = "Runs a command that needs a key you don't have, such as a deploy. \
The person sees the exact command and allows it, amux gives the program their key, and you get its \
output with the key hidden. Use request_with_secret instead when a web request would do.";

const PROPOSE_SETUP: &str = "Propose to your person what new sandboxes of this repository start \
with: the `.agents/setup` and `.agents/resume` in your checkout, and the lines you added to a \
`.env` file or another file they share with sandboxes. They see both scripts whole, or what \
changed, and of each added line only its name, and answer when they like. It answers at once: \
carry on without waiting. Either can change without the other. With no `.agents/setup` there and \
no line added it says that the repository can't be set up, and the summary why. A later proposal \
takes the place of one nobody has answered.";

/// What the server tells the model at initialize. Claude defers some MCP
/// tools behind its tool search, naming them only, but always shows a
/// server's instructions: these say what each tool is for in the words a
/// search for it would use, and stay short, since Claude caps them.
const INSTRUCTIONS: &str = "amux runs a fleet of coding agents, and you are one. Use these \
tools to work with other agents: start a subagent of any provider a host offers, with the \
model, effort, permission and workspace the task needs (start_subagent); start an agent of \
the person's own when they ask for one (start_agent); message another agent, or answer one that messaged you (message_agent); stop a subagent (stop_subagent); \
list the agents in the fleet (list_agents) and the hosts they run on with what each offers \
(list_hosts); set what you are working on (set_working_on); and attach a file to your reply \
(attach_file).\n\nWhen a site answers 401 or 403, a program says it isn't signed in, or \
a key's variable is empty, look in list_secrets, then use request_with_secret or run_with_secret. \
amux does the request or runs the command with the person's key once they allow it, so you never \
see the key. Ask even if the key isn't in the list: they can add it as they \
answer. Don't ask for keys in the chat, and don't look for them in files. A detail that isn't \
secret, such as an account ID, you can ask for in the chat.";

/// How a person gets to open the files the agent names: their client reads a
/// relative path from the folder the agent started in, whatever folder its
/// shell is in when it writes one.
fn paths_rule(folder: &str) -> String {
    format!(
        "The person reading can open the files you mention. Write each as `path` or \
         `path:line` in backticks: relative to {folder}, where you started, or absolute for a \
         file anywhere else, such as another worktree."
    )
}

/// What the answer to a start tells the parent to do next: a subagent's
/// report arrives as a new message, so a parent that polls only burns its
/// own turns.
const NEXT: &str = "It works on its own and messages you when it finishes: its report \
arrives as a new message in your conversation. Do not poll or wait for it; carry on with \
other work or end your turn.";

#[derive(Debug, thiserror::Error)]
pub enum ToolsError {
    #[error("reading the harness: {0}")]
    Read(std::io::Error),
    #[error("writing to the harness: {0}")]
    Write(std::io::Error),
}

/// `amux internal mcp <dir>`: serves the harness on stdin and stdout until it
/// closes stdin.
pub async fn serve_tools(dir: PathBuf) -> Result<(), ToolsError> {
    serve_tools_on(dir, tokio::io::stdin(), tokio::io::stdout()).await
}

/// Serves one harness on `reader` and `writer`: newline-delimited JSON-RPC,
/// one response per request, in order.
pub async fn serve_tools_on<R, W>(dir: PathBuf, reader: R, mut writer: W) -> Result<(), ToolsError>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let server = Server::new(dir);
    let mut lines = BufReader::new(reader).lines();
    while let Some(line) = lines.next_line().await.map_err(ToolsError::Read)? {
        if line.trim().is_empty() {
            continue;
        }
        let Some(response) = server.handle(&line).await else {
            continue;
        };
        let mut bytes = serde_json::to_vec(&response).expect("JSON values serialize");
        bytes.push(b'\n');
        writer.write_all(&bytes).await.map_err(ToolsError::Write)?;
        writer.flush().await.map_err(ToolsError::Write)?;
    }
    Ok(())
}

struct Server {
    dir: PathBuf,
    /// This agent's id, from its newest spec; the directory's name is the
    /// same id, but the spec says it in the wire's own bytes.
    me: Vec<u8>,
    in_sandbox: bool,
    /// The agent's folder: where a spawn on this host starts when no cwd is
    /// given, and what a relative path is read from.
    folder: String,
}

/// Why a tool call failed, as the model reads it.
struct Refusal(String);

impl From<String> for Refusal {
    fn from(text: String) -> Self {
        Self(text)
    }
}

impl From<&str> for Refusal {
    fn from(text: &str) -> Self {
        Self(text.to_owned())
    }
}

type Answer = Result<String, Refusal>;

impl Server {
    fn new(dir: PathBuf) -> Self {
        let dir = std::path::absolute(&dir).unwrap_or(dir);
        let spec = dir::newest_spec(&dir).ok().flatten().map(|(_, spec)| spec);
        let folder = spec
            .as_ref()
            .map(|spec| spec.folder.clone())
            .filter(|folder| !folder.is_empty())
            .or_else(|| {
                std::env::current_dir()
                    .ok()
                    .map(|cwd| cwd.display().to_string())
            })
            .unwrap_or_default();
        Self {
            dir,
            in_sandbox: spec.as_ref().is_some_and(|spec| spec.in_sandbox),
            me: spec.map(|spec| spec.agent_id).unwrap_or_default(),
            folder,
        }
    }

    /// One JSON-RPC message in; the response, or nothing for a
    /// notification.
    async fn handle(&self, line: &str) -> Option<Value> {
        let request: Value = match serde_json::from_str(line) {
            Ok(request) => request,
            Err(error) => {
                return Some(rpc_error(
                    Value::Null,
                    -32700,
                    &format!("parse error: {error}"),
                ));
            }
        };
        let id = request.get("id")?.clone();
        let params = request.get("params").cloned().unwrap_or(Value::Null);
        Some(match request["method"].as_str().unwrap_or_default() {
            "initialize" => rpc_result(
                id,
                json!({
                    "protocolVersion": params["protocolVersion"]
                        .as_str()
                        .unwrap_or(PROTOCOL_VERSION),
                    "capabilities": { "tools": { "listChanged": false } },
                    "serverInfo": { "name": interpret::AMUX_TOOL_SERVER, "version": crate::VERSION },
                    "instructions": format!("{INSTRUCTIONS}\n\n{}", paths_rule(&self.folder)),
                }),
            ),
            "ping" => rpc_result(id, json!({})),
            "tools/list" => rpc_result(id, json!({ "tools": self.definitions() })),
            "tools/call" => {
                let name = params["name"].as_str().unwrap_or_default();
                let arguments = match &params["arguments"] {
                    Value::Null => json!({}),
                    arguments => arguments.clone(),
                };
                match self.call(name, &arguments).await {
                    Some(answer) => tool_result(id, answer),
                    None => rpc_error(id, -32602, &format!("no tool named {name}")),
                }
            }
            method => rpc_error(id, -32601, &format!("method not found: {method}")),
        })
    }

    async fn call(&self, name: &str, arguments: &Value) -> Option<Answer> {
        Some(match name {
            wire::AGENTS_TOOL => self.agents().await,
            wire::HOSTS_TOOL => self.hosts().await,
            wire::MESSAGE_TOOL => self.send(arguments).await,
            wire::START_TOOL => self.spawn(arguments).await,
            wire::START_TOP_LEVEL_TOOL => self.start(arguments).await,
            wire::STOP_TOOL => self.stop(arguments).await,
            wire::WORKING_ON_TOOL => status(arguments),
            wire::ATTACH_TOOL => self.attach(arguments),
            wire::LIST_SECRETS_TOOL => self.list_secrets().await,
            wire::REQUEST_WITH_SECRET_TOOL => self.asks_with_secret(website_of(arguments)).await,
            wire::RUN_WITH_SECRET_TOOL => self.asks_with_secret(command_of(arguments)).await,
            wire::PROPOSE_SETUP_TOOL if self.in_sandbox => self.propose_setup(arguments).await,
            _ => return None,
        })
    }

    // --- fleet tools -----------------------------------------------------

    async fn agents(&self) -> Answer {
        let (hosts, agents) = self.inventory().await?;
        let host_name = |id: &[u8]| {
            hosts
                .iter()
                .find(|host| host.host_id() == id)
                .map_or_else(|| interpret::to_hex(id), |host| host.name().to_owned())
        };
        let agent_name = |parent: &AgentRef| {
            agents
                .iter()
                .find(|agent| agent.agent_id == parent.agent_id)
                .map_or_else(
                    || interpret::to_hex(&parent.agent_id),
                    |agent| agent.name.clone(),
                )
        };
        // The person is done with a closed agent, so it is not offered as
        // one to work with; naming it still answers why it will not take a
        // message. A provider subagent (Claude's Agent tool, a Codex child
        // thread) takes no messages at all: only its parent's model reaches
        // it, through the provider's own tools, so it is not listed.
        let rows = agents
            .iter()
            .filter(|agent| agent.filing() != Filing::Closed && agent.native.is_none())
            .map(|agent| {
                let mut row = json!({
                    "name": agent.name,
                    "id": interpret::to_hex(&agent.agent_id),
                    "provider": kind_word(agent),
                    "host": host_name(&agent.host_id),
                    "live": agent.lifecycle() == Lifecycle::Live,
                    "phase": word(agent.phase().as_str_name(), "PHASE_"),
                });
                // What it declared, else the title its provider gave the
                // conversation; never a prompt, which is the person's or
                // the parent's words.
                if let Some(working_on) = agent
                    .working_on()
                    .or(agent.title())
                    .filter(|said| !said.is_empty())
                {
                    row["working_on"] = json!(working_on);
                }
                settings_into(&mut row, agent.settings());
                if let Some(branch) = agent.git().and_then(|git| git.branch.as_ref()) {
                    row["branch"] = json!(branch);
                }
                if let Some(cause) = exit_words(agent) {
                    row["exit_cause"] = json!(cause);
                }
                if let Some(parent) = &agent.parent {
                    row["parent"] = json!(agent_name(parent));
                }
                if let Some(starter) = &agent.started_by {
                    row["started_by"] = json!(agent_name(starter));
                }
                if agent.agent_id == self.me {
                    row["you"] = json!(true);
                }
                row
            })
            .collect::<Vec<_>>();
        Ok(json!({ "agents": rows }).to_string())
    }

    async fn hosts(&self) -> Answer {
        let (hosts, agents) = self.inventory().await?;
        let me = agents.iter().find(|agent| agent.agent_id == self.me);
        let here = me.map(|agent| agent.host_id.clone());
        let mut rows = Vec::new();
        // Nothing is started on a sandbox by its name, nor by an agent in one
        // on the devices that control it.
        let devices = hosts.iter().filter(|host| {
            host.trusted()
                .is_some_and(|trusted| !trusted.sandbox && !trusted.controls)
        });
        for host in devices {
            let presence = match host.reach() {
                Some(wire::trusted::Reach::Here(_) | wire::trusted::Reach::Online(_)) => "online",
                Some(wire::trusted::Reach::Away(_)) => "away",
                _ => "offline",
            };
            let this_host = here.as_deref() == Some(host.host_id());
            // What the host lists itself is what a start there can name:
            // Claude and Codex, and the ACP agents installed there. What
            // each offers is asked only of a host that can answer now, and
            // asked even when its entry names no copy yet: a host lists
            // Claude and Codex before anyone has asked what they offer.
            let mut offers = Vec::new();
            for provider in &host.providers {
                let catalogue = match this_host || presence == "online" {
                    true => self.catalogue(host.host_id(), &provider.provider).await,
                    false => None,
                };
                offers.push(offered(provider, catalogue.as_ref()));
            }
            let mut row = json!({
                "name": host.name(),
                "presence": presence,
                "agents": offers,
            });
            if this_host {
                row["this_host"] = json!(true);
            }
            rows.push(row);
        }
        let mut answer = json!({ "hosts": rows });
        // Its own permission, by its provider's value: what a subagent of
        // the same provider gets when none is asked for, and what caps any.
        if let Some(permission) = me.and_then(|me| me.settings().permission.as_deref()) {
            answer["your_permission"] = json!(permission);
        }
        Ok(answer.to_string())
    }

    /// What `provider` offers on the host `host_id`, as that host's copy
    /// says; None when it cannot be read now. Asked of that host itself.
    async fn catalogue(&self, host_id: &[u8], provider: &str) -> Option<wire::Catalogue> {
        use prost::Message as _;
        let host = host_of(host_id).ok()?;
        let request = wire::GetCatalogueRequest {
            provider: provider.to_owned(),
        };
        let answer = dial(
            &self.dir,
            To::Host(host),
            |mut stubs| {
                let request = request.clone();
                async move { stubs.hosts.get_catalogue(request).await }
            },
            true,
        )
        .await
        .ok()?;
        wire::Catalogue::decode(answer.bytes.as_slice()).ok()
    }

    /// `{"id": "<hex>"}` once the recipient's provider has the message, and
    /// whether no answer can come: the shape the interpreters read. The message
    /// goes to the recipient's host, and names no sender: the caller is.
    async fn send(&self, arguments: &Value) -> Answer {
        let to = required(arguments, "to")?;
        let text = required(arguments, "text")?;
        let recipient = self.resolve(&to).await?;
        let host = host_of(&recipient.host_id)?;
        // A file the model attached (the attach tool's element) travels as
        // an attachment, not as text naming a path on this host: the
        // recipient's host fetches its bytes and its agent reads them at a
        // path of its own.
        let positioned = attachments::parse(&text).positioned;
        // Measured as stored, not as the element says: the model wrote the
        // element, and the recipient's host fetches every byte.
        for attachment in &positioned.attachments {
            self.within_limit(attachment)?;
        }
        let (hosts, agents) = self.inventory().await?;
        let can_answer = can_answer(&recipient, &self.me, &hosts, &agents);
        let request = SendMessageRequest {
            id: Uuid::new_v4().as_bytes().to_vec(),
            agent_id: recipient.agent_id,
            message: Some(wire::MessageBody {
                text: positioned.text,
                attachments: positioned.attachments,
            }),
        };
        let sent = once(
            &self.dir,
            To::Host(host),
            format!("the message to {to}"),
            |mut stubs| {
                let request = request.clone();
                async move { stubs.agents.send_message(request).await }
            },
        )
        .await
        .map_err(|refusal| refusal.or_else(|status| refused(&status, &to)))?;
        let wire::SendMessageResponse {} = sent;
        let mut answer = json!({ "id": interpret::to_hex(&request.id) });
        if !can_answer {
            answer["can_answer"] = json!(false);
            answer["note"] = json!(format!(
                "{to} works in a sandbox you didn't start, so it can't answer you. Don't wait for \
                 it: its chat says how it went."
            ));
        }
        Ok(answer.to_string())
    }

    /// Every tool this agent has.
    fn definitions(&self) -> Value {
        let mut tools = definitions();
        if self.may_propose_setup()
            && let Some(tools) = tools.as_array_mut()
        {
            tools.push(propose_setup_definition());
        }
        tools
    }

    /// It works in a sandbox, on a repository that does not have its setup in
    /// Git, where that is changed like any other file.
    fn may_propose_setup(&self) -> bool {
        // What the default branch has under that name, which may be nothing;
        // it fails where there is no clone.
        let mut git = std::process::Command::new("git");
        git.args(["ls-tree", "refs/remotes/origin/HEAD", "--full-tree", "--"])
            .arg(".agents/setup")
            .current_dir(&self.folder)
            .stdin(std::process::Stdio::null());
        self.in_sandbox
            && git
                .output()
                .is_ok_and(|ran| ran.status.success() && ran.stdout.is_empty())
    }

    async fn propose_setup(&self, arguments: &Value) -> Answer {
        let asked = wire::ProposeSetUpRequest {
            summary: required(arguments, "summary")?,
        };
        let what = "the proposal".to_owned();
        let answered = once(&self.dir, To::Here, what, |mut stubs| {
            let asked = asked.clone();
            async move { stubs.sandboxes.propose_set_up(asked).await }
        })
        .await
        .map_err(|refusal| refusal.or_else(|status| Refusal(plain(&status))))?;
        Ok(answered.said)
    }

    async fn list_secrets(&self) -> Answer {
        let listed = listed_secrets(&self.dir).await?;
        if listed.not_shared {
            return Ok(NOT_SHARED.to_owned());
        }
        if listed.secrets.is_empty() {
            return Ok(NO_SECRETS.to_owned());
        }
        let each = listed.secrets.into_iter().map(|one| {
            json!({ "name": one.name, "description": one.description, "websites": one.websites })
        });
        Ok(Value::Array(each.collect()).to_string())
    }

    /// The agent process asks the person, or makes the request where they
    /// allowed it already.
    async fn asks_with_secret(&self, asked: Result<wire::AskApprovalRequest, Refusal>) -> Answer {
        match agent_sock::approval(&self.dir, asked?).await {
            Ok(said) => said.map_err(|why| match why.as_str() {
                agent_sock::UNKNOWN_ASK => Refusal(TOO_OLD_TO_ASK.into()),
                _ => Refusal(why),
            }),
            Err(agent_sock::AskError::NotListening(_)) => Err(Refusal(
                "this agent's process takes no requests now, so nobody was asked".into(),
            )),
            Err(agent_sock::AskError::Lost(error)) => Err(Refusal(format!(
                "this agent's process went away before it answered ({error}); the request may \
                 have been made, so it was not sent again"
            ))),
        }
    }

    /// A child's create is asked of the agent process, which asks the
    /// child's host.
    async fn spawn(&self, arguments: &Value) -> Answer {
        let fork = flag(arguments, "fork")?;
        let mut start = self.start_of(arguments).await?;
        start.agent().fork = fork;
        let made = match agent_sock::spawn(&self.dir, start.clone().ask()).await {
            Ok(made) => made,
            Err(agent_sock::AskError::NotListening(_)) => return Err(NOT_TAKING_SPAWNS.into()),
            Err(agent_sock::AskError::Lost(error)) => {
                return Err(Refusal(format!(
                    "this agent's process went away before confirming the new agent ({error}); it may have asked the daemon for it, so the call was not made again"
                )));
            }
        };
        let mut answer = made_words(made, &start)?;
        if fork {
            answer["forked"] = json!(true);
        }
        answer["next"] = json!(NEXT);
        Ok(answer.to_string())
    }

    /// An agent of the person's own is nobody's child, so the agent process
    /// has nothing to wait for and the create goes straight to its host.
    async fn start(&self, arguments: &Value) -> Answer {
        let mut start = self.start_of(arguments).await?;
        start.agent().top_level = true;
        let ask = start.clone().ask();
        let (made, _) = create(&self.dir, ask).await;
        Ok(made_words(made, &start)?.to_string())
    }

    /// What a start's arguments ask for, and of which host. The caller is not
    /// in it: the host knows this agent from the call, as it knows a
    /// message's sender, and holds the permission to this agent's own. What
    /// is checked here is only what can be said better here.
    async fn start_of(&self, arguments: &Value) -> Result<Start, Refusal> {
        let provider = required(arguments, "agent")?;
        let model = optional(arguments, "model");
        let effort = optional(arguments, "effort");
        agent_named(&provider)?;
        let prompt = required(arguments, "task")?;
        let name = optional(arguments, "name");
        let place = place(arguments)?;
        let in_sandbox = matches!(place, Place::Sandbox(_));
        // A name is never an address: the daemon resolves it against this
        // host and the hosts it trusts, and the create goes to the id.
        let host = match optional(arguments, "host").filter(|_| !in_sandbox) {
            Some(name) => Some(self.resolve_host(&name).await?),
            None => None,
        };
        // One of the provider's own permissions, which the host checks
        // against what that provider offers and holds to this agent's own,
        // as this agent's host states it on the call. Left out, the host
        // gives it the same as this agent's.
        let permission = optional(arguments, "permission");
        let folder = optional(arguments, "cwd").unwrap_or_else(|| match host {
            // A named host may be this one or another, and the host decides:
            // this agent's directory here, a refusal asking for a folder
            // elsewhere.
            Some(_) => String::new(),
            None => self.folder.clone(),
        });
        let prompt = PromptInput {
            text: prompt,
            attachments: Vec::new(),
            experimental: Default::default(),
        };
        let request = CreateAgentRequest {
            agent_id: uuid::Uuid::new_v4().as_bytes().to_vec(),
            name,
            folder,
            provider: provider.clone(),
            settings: Some(wire::AgentSettings {
                model,
                effort,
                permission,
                ..wire::AgentSettings::default()
            }),
            initial_prompt: Some(PromptSubmission {
                input_id: uuid::Uuid::new_v4().as_bytes().to_vec(),
                prompt: Some(prompt),
                ..Default::default()
            }),
            ..CreateAgentRequest::default()
        };
        Ok(match place {
            Place::Sandbox(start_from) => Start::InSandbox(Box::new(StartTaskRequest {
                sandbox_id: uuid::Uuid::new_v4().as_bytes().to_vec(),
                start_from,
                agent: Some(request),
                provider_name: optional(arguments, "host").unwrap_or_default(),
                ..StartTaskRequest::default()
            })),
            Place::Folder(new_worktree) => Start::On {
                host: host.map_or_else(Vec::new, |host| host.as_bytes().to_vec()),
                request: Box::new(CreateAgentRequest {
                    new_worktree,
                    ..request
                }),
            },
        })
    }

    /// A real stop, as a person's close: the child ends now, filed away as
    /// done with, and its host closes its descendants on every host with
    /// it. Only a direct child: the child's host checks the lineage against
    /// its own row and refuses the rest. Answers once the child has ended.
    async fn stop(&self, arguments: &Value) -> Answer {
        let name = required(arguments, "name")?;
        let child = self.resolve(&name).await?;
        let host = host_of(&child.host_id)?;
        let request = SetFilingRequest {
            agent_id: child.agent_id.clone(),
            filing: Filing::Closed as i32,
        };
        once(
            &self.dir,
            To::Host(host),
            format!("the stop for {name}"),
            |mut stubs| {
                let request = request.clone();
                async move { stubs.agents.set_filing(request).await }
            },
        )
        .await
        .map_err(|refusal| {
            refusal.or_else(|status| Refusal(format!("{name} did not stop: {}", plain(&status))))
        })?;
        Ok("{}".to_owned())
    }

    async fn resolve(&self, name: &str) -> Result<Agent, Refusal> {
        let request = ResolveAgentRequest {
            name: name.to_owned(),
        };
        self.daemon(|mut stubs| {
            let request = request.clone();
            async move { stubs.inventory.resolve_agent(request).await }
        })
        .await
        .map_err(|status| refused(&status, name))?
        .agent
        .ok_or_else(|| NO_AGENT.into())
    }

    /// The host a person's name for it means, among this host and the
    /// hosts the daemon trusts. The daemon's refusal names the hosts it
    /// knows.
    async fn resolve_host(&self, name: &str) -> Result<Uuid, Refusal> {
        let request = ResolveHostRequest {
            name: name.to_owned(),
        };
        let host = self
            .daemon(|mut stubs| {
                let request = request.clone();
                async move { stubs.inventory.resolve_host(request).await }
            })
            .await
            .map_err(|status| Refusal(plain(&status)))?
            .host
            .ok_or(NO_HOST)?;
        host_of(host.host_id())
    }

    /// The inventory read to CaughtUp: every host entry and agent row.
    async fn inventory(&self) -> Result<(Vec<HostEntry>, Vec<Agent>), Refusal> {
        self.daemon(|mut stubs| async move {
            let mut stream = stubs
                .inventory
                .subscribe_inventory(SubscribeInventoryRequest {})
                .await?
                .into_inner();
            let (mut hosts, mut agents) = (Vec::<HostEntry>::new(), Vec::<Agent>::new());
            while let Some(response) = stream.message().await? {
                match response.event.and_then(|event| event.of) {
                    Some(inventory_event::Of::Host(host)) => {
                        hosts.retain(|known| known.host_id() != host.host_id());
                        hosts.push(host);
                    }
                    Some(inventory_event::Of::HostRemoved(removed)) => {
                        hosts.retain(|known| known.host_id() != removed.host_id);
                    }
                    Some(inventory_event::Of::Agent(agent)) => {
                        agents.retain(|known| {
                            (&known.host_id, &known.agent_id) != (&agent.host_id, &agent.agent_id)
                        });
                        agents.push(agent);
                    }
                    Some(inventory_event::Of::AgentRemoved(removed)) => {
                        agents.retain(|known| {
                            (&known.host_id, &known.agent_id)
                                != (&removed.host_id, &removed.agent_id)
                        });
                    }
                    Some(inventory_event::Of::CaughtUp(_)) => {
                        return Ok(tonic::Response::new((hosts, agents)));
                    }
                    // The opening ends at CaughtUp, so a lag cannot come
                    // first; if it did, the stream ends here.
                    Some(inventory_event::Of::Lagged(_)) | None => {}
                }
            }
            Err(Status::unavailable(
                "the inventory ended before it caught up",
            ))
        })
        .await
        .map_err(|status| Refusal(plain(&status)))
    }

    /// Runs a read of what the daemon holds, dialling afresh each attempt.
    /// A daemon that is not there, or goes away mid-call, is retried until
    /// the window closes; then the call reports that no daemon is running.
    async fn daemon<T, F, Fut>(&self, call: F) -> Result<T, Status>
    where
        F: Fn(Stubs) -> Fut,
        Fut: std::future::Future<Output = Result<tonic::Response<T>, Status>>,
    {
        dial(&self.dir, To::Here, call, true)
            .await
            .map_err(|(status, _)| status)
    }

    // --- local tools -----------------------------------------------------

    /// Stores the file in this agent's directory under its hash and answers
    /// the element that refers to it.
    fn attach(&self, arguments: &Value) -> Answer {
        let path = PathBuf::from(required(arguments, "path")?);
        let path = if path.is_absolute() {
            path
        } else {
            Path::new(&self.folder).join(path)
        };
        let name = optional(arguments, "name").unwrap_or_else(|| {
            path.file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default()
        });
        let attachment = store_file(&self.dir, &path, name)?;
        let hash = attachments::blobs(&attachment)
            .first()
            .map(|blob| blob.hash.clone())
            .unwrap_or_default();
        let stored = self.dir.join(dir::BLOBS).join(interpret::to_hex(&hash));
        Ok(attachments::element(&attachment, Some(&stored)))
    }

    /// Refuses an attachment whose stored blob in this agent's directory is
    /// over [`wire::ATTACHMENT_SIZE_LIMIT`], in the words a person's
    /// over-large file gets.
    fn within_limit(&self, attachment: &Attachment) -> Result<(), Refusal> {
        for blob in attachments::blobs(attachment) {
            let stored = self
                .dir
                .join(dir::BLOBS)
                .join(interpret::to_hex(&blob.hash));
            let size = std::fs::metadata(&stored).map_or(0, |meta| meta.len());
            if size > wire::ATTACHMENT_SIZE_LIMIT as u64 {
                let name = if blob.name.is_empty() {
                    "the attachment"
                } else {
                    &blob.name
                };
                return Err(too_large_words(name).into());
            }
        }
        Ok(())
    }
}

/// What a start asks for: an agent in a folder on a host, or one with a
/// sandbox of its own, which this agent's host sees to.
#[derive(Clone)]
enum Start {
    On {
        /// None for this agent's own.
        host: Vec<u8>,
        request: Box<CreateAgentRequest>,
    },
    InSandbox(Box<StartTaskRequest>),
}

impl Start {
    fn agent(&mut self) -> &mut CreateAgentRequest {
        match self {
            Self::On { request, .. } => request,
            Self::InSandbox(task) => task.agent.get_or_insert_default(),
        }
    }

    fn ask(self) -> SpawnAsk {
        match self {
            Self::On { host, request } => SpawnAsk {
                request: Some(*request),
                host_id: host,
                task: None,
            },
            Self::InSandbox(task) => SpawnAsk {
                task: Some(*task),
                ..Default::default()
            },
        }
    }

    /// Whether the agent has a branch of its own, named after it.
    fn branches(&self) -> bool {
        match self {
            Self::On { request, .. } => request.new_worktree.is_some(),
            Self::InSandbox(_) => true,
        }
    }
}

/// What a start answers of the agent `start` made, or why there is none.
fn made_words(made: Spawned, start: &Start) -> Result<Value, Refusal> {
    let agent = match made {
        Spawned::Created(response) => response.agent,
        Spawned::Started(response) => response.agent,
        Spawned::Refused(why) => return Err(Refusal(why)),
    };
    let agent = agent.ok_or(NO_AGENT)?;
    let mut answer = json!({
        "name": agent.name,
        "id": interpret::to_hex(&agent.agent_id),
        "provider": kind_word(&agent),
    });
    if !agent.folder.is_empty() {
        answer["cwd"] = json!(agent.folder);
    }
    settings_into(&mut answer, agent.settings());
    // A new workspace's branch is named after the agent, as its host made
    // it.
    if start.branches() {
        answer["branch"] = json!(agent.name);
    }
    Ok(answer)
}

/// Stores the file at `path` in the blob directory of the agent in `dir`
/// under its hash, as the attachment named `name` that refers to it: an
/// image where the bytes are one a provider reads natively, else a file.
fn store_file(dir: &Path, path: &Path, name: String) -> Result<Attachment, String> {
    let bytes = read_bounded(path, &name)?;
    let image = attachments::native_image(&bytes);
    let mime = image
        .map(str::to_owned)
        .or_else(|| attachments::video_type(&path.to_string_lossy(), ""))
        .unwrap_or_else(|| mime_type(path).to_owned());
    let blob = stored(dir, path, name, mime, &bytes)?;
    Ok(Attachment {
        of: Some(if image.is_some() {
            attachment::Of::Image(blob)
        } else {
            attachment::Of::File(blob)
        }),
        ..Default::default()
    })
}

/// Stores the picture at `path` in the blob directory of the agent in
/// `dir`. A file that is not a picture is left where it is.
pub(crate) fn store_picture(dir: &Path, path: &Path) -> Result<wire::BlobRef, String> {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let bytes = read_bounded(path, &name)?;
    let mime = attachments::native_image(&bytes)
        .ok_or_else(|| format!("{} is not a picture", path.display()))?;
    stored(dir, path, name, mime.to_owned(), &bytes)
}

fn stored(
    dir: &Path,
    path: &Path,
    name: String,
    mime: String,
    bytes: &[u8],
) -> Result<wire::BlobRef, String> {
    use sha2::Digest as _;

    let hash = sha2::Sha256::digest(bytes).to_vec();
    dir::write_blob(dir, &hash, bytes)
        .map_err(|error| format!("storing {}: {error}", path.display()))?;
    Ok(attachments::blob_ref(hash, name, mime, bytes))
}

/// The bytes of the file at `path`, called `name` in a refusal.
/// Only a regular file is read, its links followed first: a device or a
/// pipe may never end, or may block the call until something writes it. A file over
/// [`wire::ATTACHMENT_SIZE_LIMIT`] is refused unread, and one that grows
/// past it while read is refused at the limit, so memory stays bounded.
fn read_bounded(path: &Path, name: &str) -> Result<Vec<u8>, String> {
    use std::io::Read as _;

    let reading = |error: std::io::Error| format!("reading {}: {error}", path.display());
    let not_regular = || format!("{} is not a regular file", path.display());
    let limit = wire::ATTACHMENT_SIZE_LIMIT as u64;
    // What the path is comes first, links followed, before anything else
    // resolves it: resolving a device or a pipe fails on Windows, in words
    // that don't say why it isn't read.
    let missing = |error: &std::io::Error| {
        matches!(
            error.kind(),
            std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied
        )
    };
    let metadata = match std::fs::metadata(path) {
        Ok(metadata) => metadata,
        // A link to nothing (on Windows, a link to `NUL`, which a link
        // can't reach) is no regular file either.
        Err(error)
            if error.kind() == std::io::ErrorKind::NotFound
                && std::fs::symlink_metadata(path).is_ok() =>
        {
            return Err(not_regular());
        }
        Err(error) if missing(&error) => return Err(reading(error)),
        // Something is there, but it has no file's metadata to give: a
        // device such as `NUL`, or a pipe.
        Err(_) => return Err(not_regular()),
    };
    if !metadata.is_file() {
        return Err(not_regular());
    }
    // A regular file resolves; what has no final path to give is not one,
    // whatever its metadata said.
    let resolved = std::fs::canonicalize(path).map_err(|error| {
        if missing(&error) {
            reading(error)
        } else {
            not_regular()
        }
    })?;
    if metadata.len() > limit {
        return Err(too_large_words(name));
    }
    let mut bytes = Vec::new();
    std::fs::File::open(&resolved)
        .map_err(reading)?
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(reading)?;
    if bytes.len() as u64 > limit {
        return Err(too_large_words(name));
    }
    Ok(bytes)
}

/// Why a file is not attached: it is over the limit, in the unit a person
/// reads (the limit is 64 MiB of the file's own bytes).
fn too_large_words(name: &str) -> String {
    format!(
        "{name} is too large to attach: files can be at most {} MB",
        wire::ATTACHMENT_SIZE_LIMIT / (1024 * 1024)
    )
}

/// The status call is the provider's fact; there is nothing to do but
/// accept it.
fn status(arguments: &Value) -> Answer {
    match arguments.get("working_on") {
        Some(Value::String(_) | Value::Null) => Ok("ok".to_owned()),
        _ => Err("working_on must be a string, or null to clear it".into()),
    }
}

/// Makes an agent: the child the tool server asked its agent process for, or
/// the agent with no parent it makes itself. The create is addressed to the
/// host the ask names by id (this one when it names none, and for one in a
/// sandbox) on the socket of the agent in `dir`, under the rule of any call that acts. The daemon passes a create for another host
/// on to it, so the answer comes from the child's own host, which knows
/// the caller, this agent, from the call. The answer is the tool server's, in
/// the words the model reads; beside it, what the agent's core is to hear of
/// a child.
pub(crate) async fn create(dir: &Path, asked: SpawnAsk) -> (Spawned, Spawn) {
    let to = if asked.host_id.is_empty() {
        To::Here
    } else {
        match host_of(&asked.host_id) {
            Ok(host) => To::Host(host),
            Err(Refusal(why)) => return (Spawned::Refused(why), Spawn::Refused),
        }
    };
    let made = once(dir, to, "the new agent".to_owned(), |mut stubs| {
        let SpawnAsk { request, task, .. } = asked.clone();
        async move {
            match task {
                Some(task) => {
                    let made = stubs.sandboxes.start_task(task).await?;
                    Ok(made.map(|made| (made.agent.clone(), Spawned::Started(Box::new(made)))))
                }
                None => {
                    let request = request.unwrap_or_default();
                    let made = stubs.agents.create_agent(request).await?;
                    Ok(made.map(|made| (made.agent.clone(), Spawned::Created(Box::new(made)))))
                }
            }
        }
    })
    .await;
    match made {
        Ok((Some(agent), made)) => {
            let incarnation = agent.incarnation;
            (made, Spawn::Created { incarnation })
        }
        Ok((None, _)) => (Spawned::Refused(NO_AGENT.to_owned()), Spawn::Refused),
        Err(Settled::Refused(status)) => (Spawned::Refused(plain(&status)), Spawn::Refused),
        Err(Settled::Unconfirmed(text)) => (Spawned::Refused(text), Spawn::Unconfirmed),
    }
}

/// What the agent in `dir` may know of its person's secrets, as its daemon
/// has them now, or why not, in the words the model reads.
pub(crate) async fn listed_secrets(dir: &Path) -> Result<wire::ListSecretsResponse, String> {
    let listed = |mut stubs: Stubs| async move {
        let asked = wire::ListSecretsRequest {};
        stubs.approvals.list_secrets(asked).await
    };
    let listed = dial(dir, To::Here, listed, true).await;
    listed.map_err(|(status, _)| plain(&status))
}

/// The host an id names, as a call to it is addressed.
fn host_of(host_id: &[u8]) -> Result<Uuid, Refusal> {
    Uuid::from_slice(host_id).map_err(|_| NO_HOST.into())
}

/// Whom a call on the tools socket is addressed to.
#[derive(Clone, Copy, Debug)]
enum To {
    /// The daemon serving the socket, for what it holds and for its own
    /// host.
    Here,
    /// A host by its id: the daemon's own answers it, and any other is
    /// passed the call by the daemon.
    Host(Uuid),
}

impl To {
    fn authority(self) -> String {
        match self {
            To::Here => HERE.to_owned(),
            To::Host(host) => wire::authority(&host),
        }
    }
}

/// The services a tool calls, on one connection to the tools socket whose
/// calls are all addressed to one host.
#[derive(Clone, Debug)]
struct Stubs {
    inventory: InventoryServiceClient<Channel>,
    agents: AgentServiceClient<Channel>,
    hosts: HostServiceClient<Channel>,
    sandboxes: SandboxServiceClient<Channel>,
    approvals: ApprovalServiceClient<Channel>,
}

/// Runs a call that acts (a send, spawn or stop) at most once. Only
/// dialling is retried over the window: once the call has gone out, the
/// daemon or the host it passed the call to may have acted on it even if
/// the answer never came, so it is never made again on the model's behalf.
async fn once<T, F, Fut>(dir: &Path, to: To, what: String, call: F) -> Result<T, Settled>
where
    F: Fn(Stubs) -> Fut,
    Fut: std::future::Future<Output = Result<tonic::Response<T>, Status>>,
{
    match dial(dir, to, call, false).await {
        Ok(answer) => Ok(answer),
        Err((status, true)) if lost(&status) => Err(Settled::Unconfirmed(format!(
            "the daemon went away before confirming {what}; it may have taken it, so the call was not made again"
        ))),
        Err((status, _)) => Err(Settled::Refused(status)),
    }
}

/// Dials the daemon serving the agent in `dir` afresh each attempt, until
/// the window closes, and makes `call` addressed `to`. The error says
/// whether the call reached the daemon.
async fn dial<T, F, Fut>(dir: &Path, to: To, call: F, resend: bool) -> Result<T, (Status, bool)>
where
    F: Fn(Stubs) -> Fut,
    Fut: std::future::Future<Output = Result<tonic::Response<T>, Status>>,
{
    let deadline = tokio::time::Instant::now() + RETRY_WINDOW;
    let mut backoff = Duration::from_millis(50);
    loop {
        let failed = match connect(&dir.join(TOOLS_SOCK), to).await {
            Ok(channel) => {
                let stubs = Stubs {
                    inventory: wire::inventory_service_client(channel.clone()),
                    agents: wire::agent_service_client(channel.clone()),
                    hosts: wire::host_service_client(channel.clone()),
                    sandboxes: wire::sandbox_service_client(channel.clone()),
                    approvals: wire::approval_service_client(channel),
                };
                match call(stubs).await {
                    Ok(response) => return Ok(response.into_inner()),
                    Err(status) if resend && lost(&status) => (status, true),
                    Err(status) => return Err((status, true)),
                }
            }
            Err(_) => (Status::unavailable(NOT_RUNNING), false),
        };
        if tokio::time::Instant::now() + backoff > deadline {
            return Err(failed);
        }
        tokio::time::sleep(backoff).await;
        backoff = (backoff * 2).min(Duration::from_millis(500));
    }
}

/// A connection to the socket at `sock` whose calls are addressed `to`.
/// A channel gives every call on it the authority it was built for, so a
/// call to another host takes a channel of its own on the same socket.
async fn connect(sock: &Path, to: To) -> std::io::Result<Channel> {
    let sock = sock.to_owned();
    Endpoint::from_shared(format!("http://{}", to.authority()))
        .map_err(std::io::Error::other)?
        .connect_with_connector(tower::service_fn(move |_| {
            let sock = sock.clone();
            async move {
                crate::local_socket::connect(&sock)
                    .await
                    .map(hyper_util::rt::TokioIo::new)
            }
        }))
        .await
        .map_err(std::io::Error::other)
}

/// How a call the daemon acts on ended without an answer.
enum Settled {
    /// The daemon refused it.
    Refused(Status),
    /// It went out and no answer came back.
    Unconfirmed(String),
}

impl Settled {
    fn or_else(self, refused: impl FnOnce(Status) -> Refusal) -> Refusal {
        match self {
            Settled::Refused(status) => refused(status),
            Settled::Unconfirmed(text) => Refusal(text),
        }
    }
}

/// The daemon went away: it said it is unavailable, or the connection
/// failed under the call.
fn lost(status: &Status) -> bool {
    status.code() == Code::Unavailable
        || std::error::Error::source(status)
            .is_some_and(|source| source.is::<tonic::transport::Error>())
}

/// A daemon refusal as the model reads it. The daemon's own words say
/// which name was unknown, or for a name agents on two hosts share, the
/// `name@host` forms that pick each.
fn refused(status: &Status, name: &str) -> Refusal {
    match (status.code(), status.message()) {
        (Code::NotFound, "") => Refusal(format!("no agent named {name}")),
        _ => Refusal(plain(status)),
    }
}

fn plain(status: &Status) -> String {
    if status.code() == Code::Unavailable {
        return NOT_RUNNING.to_owned();
    }
    match status.message() {
        "" => status.code().description().to_owned(),
        message => message.to_owned(),
    }
}

/// An enum value as the tools say it: its protobuf name without the enum's
/// prefix, in lowercase, so the tools' words are the wire's own.
fn word(name: &str, prefix: &str) -> String {
    name.trim_start_matches(prefix).to_ascii_lowercase()
}

/// The agent program a row runs, as the tools say it: its provider id, the
/// one a start names. Both ways of driving Claude are `claude`, for the same
/// reason a parent cannot pick one.
fn kind_word(agent: &Agent) -> String {
    match agent.provider.as_str() {
        "" => "unknown".to_owned(),
        id => id.to_owned(),
    }
}

/// How an exited agent ended, as the tools say it: the cause's wire name,
/// then its own words when it has any (`provider_exited: exit code 1`).
/// None while it runs, and for a cause this build does not know with no
/// words of its own. A row still live can already hold the cause its
/// journal ended with, until its daemon marks it exited.
fn exit_words(agent: &Agent) -> Option<String> {
    if agent.lifecycle() == Lifecycle::Live {
        return None;
    }
    let cause = match agent.exit_cause() {
        ExitCause::Unspecified => None,
        known => Some(word(known.as_str_name(), "EXIT_CAUSE_")),
    };
    let detail = agent.exit_words();
    match (cause, detail) {
        (Some(cause), Some(detail)) => Some(format!("{cause}: {detail}")),
        (cause, detail) => cause.or(detail),
    }
}

/// Refuses a provider id no agent can have. Claude's and Codex's ids are
/// shaped as any other, which is an ACP agent's: only the host it runs on
/// knows whether it offers one, so that host refuses one it does not. The
/// host checks the model and effort against what it offers.
fn agent_named(id: &str) -> Result<(), Refusal> {
    match wire::agents::shape_problem(id) {
        None => Ok(()),
        Some(_) => Err(format!(
            "no agent {id:?}; use claude, codex or another agent a host offers, by the id list_hosts lists"
        )
        .into()),
    }
}

/// How an agent runs, into a listing's row or a start's answer: its
/// model, effort and permission, each by its provider's own value.
fn settings_into(row: &mut Value, settings: &wire::AgentSettings) {
    if let Some(model) = &settings.model {
        row["model"] = json!(model);
    }
    if let Some(effort) = &settings.effort {
        row["effort"] = json!(effort);
    }
    if let Some(permission) = &settings.permission {
        row["permission"] = json!(permission);
    }
}

/// One agent a host offers, as list_hosts says it: its id and name, and
/// from the host's catalogue, when it could be read, its models with their
/// efforts, the permissions it can start on and what it starts on.
fn offered(provider: &wire::ProviderOnHost, catalogue: Option<&wire::Catalogue>) -> Value {
    let id = provider.provider.as_str();
    let mut row = json!({ "id": id });
    if let Some(descriptor) = &provider.descriptor
        && !descriptor.name.is_empty()
    {
        row["name"] = json!(descriptor.name);
    }
    if provider.signed_in == Some(false) {
        row["signed_in"] = json!(false);
    }
    let forks = provider
        .capabilities
        .as_ref()
        .is_some_and(|capabilities| capabilities.forks);
    row["forks"] = json!(forks);
    row["permissions"] = json!(permissions(id, catalogue));
    let Some(catalogue) = catalogue else {
        return row;
    };
    let models: Vec<Value> = catalogue
        .models
        .iter()
        .map(|model| {
            let mut entry = json!({ "model": model.value });
            if !model.efforts.is_empty() {
                entry["efforts"] = json!(model.efforts);
            }
            if let Some(effort) = &model.default_effort {
                entry["default_effort"] = json!(effort);
            }
            entry
        })
        .collect();
    row["models"] = json!(models);
    if let Some(defaults) = &catalogue.new_agent {
        if let Some(model) = &defaults.model {
            row["default_model"] = json!(model);
        }
        if let Some(effort) = &defaults.effort {
            row["default_effort"] = json!(effort);
        }
    }
    row
}

/// The permissions `id` can start a subagent on, as list_hosts says them:
/// each by its provider's own value, with how it behaves where amux knows
/// (else the name its catalogue gives it), and the models it is limited to
/// where it is. With no catalogue, the ones amux knows it always offers.
fn permissions(id: &str, catalogue: Option<&wire::Catalogue>) -> Vec<Value> {
    wire::permissions::offered(id, catalogue)
        .into_iter()
        .map(|offered| {
            let mut entry = json!({ "value": offered.value });
            let named = catalogue
                .into_iter()
                .flat_map(|catalogue| &catalogue.permissions)
                .find(|listed| listed.value == offered.value)
                .map(|listed| listed.display_name.as_str())
                .filter(|name| !name.is_empty());
            if let Some(does) = wire::permissions::does(id, &offered.value).or(named) {
                entry["does"] = json!(does);
            }
            if !offered.models.is_empty() {
                entry["models"] = json!(offered.models);
            }
            entry
        })
        .collect()
}

/// A yes-or-no argument; absent is no.
fn flag(arguments: &Value, name: &str) -> Result<bool, Refusal> {
    match &arguments[name] {
        Value::Null => Ok(false),
        Value::Bool(value) => Ok(*value),
        _ => Err(Refusal(format!("{name} is true or false"))),
    }
}

/// Where a start has its agent work.
enum Place {
    /// In the folder it names, or in a worktree made from that.
    Folder(Option<wire::NewWorktree>),
    /// In a sandbox of its own, with a clone that starts from this; none for
    /// the default branch.
    Sandbox(Option<wire::StartFrom>),
}

fn place(arguments: &Value) -> Result<Place, Refusal> {
    use wire::start_from::At;
    let branch = optional(arguments, "branch").map(At::Branch);
    let pull_request = match &arguments["pull_request"] {
        Value::Null => None,
        number => Some(At::PullRequest(
            number
                .as_u64()
                .and_then(|number| u32::try_from(number).ok())
                .filter(|number| *number > 0)
                .ok_or_else(|| Refusal("pull_request is a pull request's number".to_owned()))?,
        )),
    };
    if branch.is_some() && pull_request.is_some() {
        return Err(Refusal(
            "its work starts from a branch or a pull request, not both".to_owned(),
        ));
    }
    let at = branch.or(pull_request);
    let from = at.map(|at| wire::StartFrom { at: Some(at) });
    match optional(arguments, "workspace").as_deref() {
        None | Some("here") if from.is_some() => Err(Refusal(
            "branch and pull_request say where new work starts: name them with workspace \
             new_worktree or new_sandbox"
                .to_owned(),
        )),
        None | Some("here") => Ok(Place::Folder(None)),
        Some("new_worktree") => Ok(Place::Folder(Some(wire::NewWorktree { start_from: from }))),
        Some("new_sandbox") => Ok(Place::Sandbox(from)),
        Some(_) => Err(Refusal(
            "workspace is here, new_worktree or new_sandbox".to_owned(),
        )),
    }
}

/// The web request a request_with_secret asks for.
fn website_of(arguments: &Value) -> Result<wire::AskApprovalRequest, Refusal> {
    let headers = object(arguments, "headers")?.into_iter();
    let headers = headers.map(|(name, value)| {
        let value = value.as_str().map(str::to_owned);
        let value = value.ok_or_else(|| Refusal(format!("the header {name} is text")))?;
        Ok(wire::HttpHeader { name, value })
    });
    let basic = (!arguments["basic"].is_null()).then(|| wire::BasicAuth {
        username: optional(&arguments["basic"], "username").unwrap_or_default(),
        password: optional(&arguments["basic"], "password").unwrap_or_default(),
    });
    let website = wire::UseWebsite {
        method: required(arguments, "method")?,
        url: required(arguments, "url")?,
        headers: headers.collect::<Result<_, Refusal>>()?,
        basic,
        body: match &arguments["body"] {
            Value::Null => String::new(),
            Value::String(body) => body.clone(),
            // Models give JSON as it is, whatever the schema says.
            json => json.to_string(),
        },
        ..wire::UseWebsite::default()
    };
    let secrets = object(arguments, "secrets")?.into_iter();
    let secrets = secrets.map(|(name, secret)| wanted(name, &secret));
    Ok(wire::AskApprovalRequest {
        wants: Some(wire::ask_approval_request::Wants::Website(website)),
        secrets: secrets.collect::<Result<_, Refusal>>()?,
        why: required(arguments, "why")?,
    })
}

/// The command a run_with_secret asks for.
fn command_of(arguments: &Value) -> Result<wire::AskApprovalRequest, Refusal> {
    let text = |what: &str, value: &Value| {
        let value = value.as_str().map(str::to_owned);
        value.ok_or_else(|| Refusal(format!("{what} is text")))
    };
    let words = arguments["command"].as_array().ok_or_else(|| {
        let shape = "command is a list: the program, then each of its arguments";
        Refusal(shape.to_owned())
    })?;
    let words = words.iter().map(|word| text("each word of command", word));
    let env = object(arguments, "env")?.into_iter().map(|(name, value)| {
        let value = text(&name, &value)?;
        Ok((name, value))
    });
    let run = wire::RunCommand {
        command: words.collect::<Result<_, Refusal>>()?,
        folder: optional(arguments, "folder").unwrap_or_default(),
        env: env.collect::<Result<_, Refusal>>()?,
        ..wire::RunCommand::default()
    };
    let secrets = object(arguments, "secrets")?.into_iter();
    let secrets = secrets.map(|(name, secret)| {
        let give = match optional(&secret, "give").as_deref() {
            None | Some("variable") => wire::GiveSecret::Variable,
            Some("file") => wire::GiveSecret::File,
            Some("input") => wire::GiveSecret::Input,
            Some(_) => return Err(Refusal("give is variable, file or input".to_owned())),
        };
        // A key that is read from a variable is known by that from here on.
        let placeholder = match (give, optional(&secret, "env")) {
            (wire::GiveSecret::Input, _) => name,
            (_, Some(env)) => env,
            (_, None) => {
                return Err(Refusal(format!(
                    "Say which environment variable `{name}` goes in, as `env`."
                )));
            }
        };
        Ok(wire::WantedSecret {
            give: give.into(),
            ..wanted(placeholder, &secret)?
        })
    });
    Ok(wire::AskApprovalRequest {
        wants: Some(wire::ask_approval_request::Wants::Run(run)),
        secrets: secrets.collect::<Result<_, Refusal>>()?,
        why: required(arguments, "why")?,
    })
}

/// The secret a call asks for under `placeholder`.
fn wanted(placeholder: String, secret: &Value) -> Result<wire::WantedSecret, Refusal> {
    let new = &secret["new"];
    match (optional(secret, "saved"), new.is_object()) {
        (Some(name), false) => Ok(wire::WantedSecret {
            placeholder,
            name,
            ..wire::WantedSecret::default()
        }),
        (None, true) => Ok(wire::WantedSecret {
            placeholder,
            name: required(new, "name")?,
            description: required(new, "description")?,
            new: Some(wire::NewSecret {
                get_it_at: optional(new, "get_it_at").unwrap_or_default(),
                advice: optional(new, "advice").unwrap_or_default(),
            }),
            ..wire::WantedSecret::default()
        }),
        _ => Err(Refusal(format!(
            "`{placeholder}` has to be either `saved` or `new`, and not both."
        ))),
    }
}

fn object(arguments: &Value, name: &str) -> Result<serde_json::Map<String, Value>, Refusal> {
    match &arguments[name] {
        Value::Null => Ok(serde_json::Map::new()),
        Value::Object(object) => Ok(object.clone()),
        _ => Err(Refusal(format!("{name} is an object"))),
    }
}

fn required(arguments: &Value, name: &str) -> Result<String, Refusal> {
    optional(arguments, name).ok_or_else(|| Refusal(format!("{name} is required")))
}

fn optional(arguments: &Value, name: &str) -> Option<String> {
    arguments[name]
        .as_str()
        .filter(|value| !value.trim().is_empty())
        .map(str::to_owned)
}

/// The type a viewer opens a file that is neither a native image nor a
/// video as, from its extension.
fn mime_type(path: &Path) -> &'static str {
    let extension = path
        .extension()
        .map(|extension| extension.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    match extension.as_str() {
        "svg" => "image/svg+xml",
        "pdf" => "application/pdf",
        "json" => "application/json",
        "html" | "htm" => "text/html",
        "csv" => "text/csv",
        "md" => "text/markdown",
        "diff" | "patch" => "text/x-diff",
        "txt" | "log" | "rs" | "py" | "js" | "ts" | "swift" | "go" | "toml" | "yaml" | "yml"
        | "sh" | "c" | "h" | "cpp" | "java" | "kt" | "rb" | "css" | "xml" => "text/plain",
        _ => "application/octet-stream",
    }
}

fn tool_result(id: Value, answer: Answer) -> Value {
    let (text, is_error) = match answer {
        Ok(text) => (text, false),
        Err(Refusal(text)) => (text, true),
    };
    rpc_result(
        id,
        json!({ "content": [{ "type": "text", "text": text }], "isError": is_error }),
    )
}

fn rpc_result(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn rpc_error(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

/// The tools as MCP lists them. A tool Claude lists without a tool
/// search carries Claude's `anthropic/alwaysLoad` metadata; other
/// providers ignore it.
fn definitions() -> Value {
    let object = |properties: Value, required: &[&str]| {
        json!({
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false,
        })
    };
    let read_only = json!({ "readOnlyHint": true });
    // What a start of either kind takes.
    let start = json!({
        "agent": { "type": "string", "description": "The agent to start: claude, codex, or the id of another agent the host offers (list_hosts lists them)." },
        "task": { "type": "string", "description": "What it is to do: its first message." },
        "name": { "type": "string", "pattern": "^[a-z0-9][a-z0-9-]*$", "maxLength": wire::AGENT_NAME_MOST, "description": "Lowercase letters, digits and hyphens; one is chosen when omitted." },
        "host": { "type": "string", "description": "A trusted host's name; this host when omitted. With new_sandbox: the sandbox provider to use, such as E2B, when the person has several." },
        "cwd": { "type": "string", "description": "A path on the host it runs on; required when that is another host." },
        "model": { "type": "string", "description": "A model the agent offers on that host, as list_hosts names it; the host's default when omitted. In a new sandbox it may be one the host does not list." },
        "effort": { "type": "string", "description": "An effort the model takes, as list_hosts names it; the host's default when omitted." },
        "permission": { "type": "string", "description": "How much it may do without asking: one of the agent's own permissions, as list_hosts names them. When omitted, yours for your own provider (refused if its model or host does not offer yours), else the widest that does no more than yours; never wider than yours. In a new sandbox it may be any the agent offers, and one that works unattended when omitted." },
        "workspace": { "type": "string", "enum": ["here", "new_worktree", "new_sandbox"], "description": "Where it works: in cwd itself (here, when omitted), in a new git worktree of cwd's repository on a branch named after it, or in a new sandbox: a separate Linux machine with its own clone of cwd's repository, on a branch named after it, where it can run anything without touching this host. It has only what is pushed, none of your local commits or changes, so have it push its work or put it in its report. At most five are awake at a time for you and your subagents." },
        "branch": { "type": "string", "description": "With new_worktree or new_sandbox: the branch its own starts from. When omitted, a worktree starts from what cwd has checked out, and a sandbox from the repository's default branch. For a sandbox it must be pushed." },
        "pull_request": { "type": "integer", "minimum": 1, "description": "With new_worktree or new_sandbox: the number of the pull request its branch starts from, instead of a branch." },
    });
    let mut child = start.clone();
    child["task"]["description"] =
        json!("What it is to do: its first message, or with fork its next one.");
    child["fork"] = json!({ "type": "boolean", "description": "Start it from a copy of your conversation, with task as its next message. Only for your own provider, on this host." });
    // How a call names the keys it needs, with what each tool says of where
    // they go.
    let secrets = |words: &str, more: Value| {
        let mut one = json!({
            "saved": { "type": "string", "description": "For one in list_secrets: its name there." },
            "new": {
                "type": "object",
                "description": "For one that isn't in list_secrets. The person adds it as they answer.",
                "properties": {
                    "name": { "type": "string", "description": "A short name to save it under: \"Hetzner\", \"Crash reports bucket\"." },
                    "description": { "type": "string", "description": "What the key is and can do, for whoever needs one next: \"Read-only key for the crash reports bucket\". Not what you want it for now: that goes in `why`." },
                    "get_it_at": { "type": "string", "description": "A link to where they can make one." },
                    "advice": { "type": "string", "description": "What to pick there, in a few words: \"Security, API tokens. Read is enough\"." },
                },
                "required": ["name", "description"],
                "additionalProperties": false,
            },
        });
        if let (Value::Object(one), Value::Object(more)) = (&mut one, more) {
            one.extend(more);
        }
        json!({
            "type": "object",
            "description": format!("{words} Each is either `saved` or `new`."),
            "additionalProperties": { "type": "object", "properties": one, "additionalProperties": false },
        })
    };
    let why = json!({ "type": "string", "description": "For the person, in one short sentence: what you want to find out or do." });
    let with_secret = json!({
        "secrets": secrets("The keys it needs, under short names you choose and write as {{name}} below.", json!({})),
        "method": { "type": "string" },
        "url": { "type": "string", "description": "https only" },
        "headers": { "type": "object", "additionalProperties": { "type": "string" }, "description": "Write {{key}} where the secret called `key` goes: {\"Authorization\": \"Bearer {{key}}\"}." },
        "basic": { "type": "object", "properties": { "username": { "type": "string" }, "password": { "type": "string" } }, "description": "For services that take a user name and password. Either may be a placeholder." },
        "body": { "type": "string" },
        "why": why,
    });
    let run_with_secret = json!({
        "secrets": secrets("The keys it needs, under short names you choose.", json!({
            "env": { "type": "string", "description": "The environment variable the program reads it from." },
            "give": { "type": "string", "enum": ["variable", "file", "input"], "description": "How the program takes it. \"variable\" (the usual): in `env`. \"file\": in a temporary file, with its path in `env`, for programs that want a key file. \"input\": typed to its standard input, for programs that store a secret somewhere, such as `gh secret set NAME`. So you never need a shell for this." },
        })),
        "command": { "type": "array", "items": { "type": "string" }, "description": "The program and its arguments, not a shell line." },
        "env": { "type": "object", "additionalProperties": { "type": "string" }, "description": "Other variables it needs. No secrets." },
        "folder": { "type": "string", "description": "Yours, unless you say another." },
        "why": why,
    });
    let mut tools = json!([
        { "name": wire::START_TOOL, "description": SPAWN,
          "inputSchema": object(child, &["agent", "task"]) },
        { "name": wire::MESSAGE_TOOL, "description": SEND, "inputSchema": object(json!({
            "to": { "type": "string", "description": "The recipient agent's name." },
            "text": { "type": "string" },
          }), &["to", "text"]) },
        { "name": wire::AGENTS_TOOL, "description": AGENTS, "inputSchema": object(json!({}), &[]),
          "annotations": read_only },
        { "name": wire::ATTACH_TOOL, "description": ATTACH, "inputSchema": object(json!({
            "path": { "type": "string" },
            "name": { "type": "string", "description": "The name viewers see; the file's own name when omitted." },
          }), &["path"]) },
        { "name": wire::LIST_SECRETS_TOOL, "description": LIST_SECRETS,
          "inputSchema": object(json!({}), &[]), "annotations": read_only },
        { "name": wire::REQUEST_WITH_SECRET_TOOL, "description": REQUEST_WITH_SECRET,
          "inputSchema": object(with_secret, &["secrets", "method", "url", "why"]) },
        { "name": wire::RUN_WITH_SECRET_TOOL, "description": RUN_WITH_SECRET,
          "inputSchema": object(run_with_secret, &["secrets", "command", "why"]) },
        { "name": wire::START_TOP_LEVEL_TOOL, "description": START_TOP_LEVEL,
          "inputSchema": object(start, &["agent", "task"]) },
        { "name": wire::STOP_TOOL, "description": STOP, "inputSchema": object(json!({
            "name": { "type": "string" },
          }), &["name"]) },
        { "name": wire::HOSTS_TOOL, "description": HOSTS, "inputSchema": object(json!({}), &[]),
          "annotations": read_only },
        { "name": wire::WORKING_ON_TOOL, "description": STATUS, "inputSchema": object(json!({
            "working_on": { "type": ["string", "null"] },
          }), &["working_on"]) },
    ]);
    for (definition, tool) in tools.as_array_mut().into_iter().flatten().zip(TOOLS) {
        if tool.always_loaded {
            definition["_meta"] = json!({ "anthropic/alwaysLoad": true });
        }
    }
    tools
}

/// Only for an agent in a sandbox.
fn propose_setup_definition() -> Value {
    json!({
        "name": wire::PROPOSE_SETUP_TOOL,
        "description": PROPOSE_SETUP,
        "inputSchema": {
            "type": "object",
            "properties": {
                "summary": { "type": "string", "description": "For the person, in a sentence or two: what it sets up, or what changed and why, and what won't work." },
            },
            "required": ["summary"],
            "additionalProperties": false,
        },
        "_meta": { "anthropic/alwaysLoad": true },
    })
}

/// Whether what `to` writes to the agent `me` gets there. One in a sandbox
/// reaches the agents there and the one the sandbox was started by, which its
/// chat names as its parent or as who started it.
fn can_answer(to: &Agent, me: &[u8], hosts: &[HostEntry], agents: &[Agent]) -> bool {
    let is_sandbox = hosts
        .iter()
        .filter(|host| host.host_id() == to.host_id)
        .any(|host| host.trusted().is_some_and(|trusted| trusted.sandbox));
    let mut there = agents.iter().filter(|agent| agent.host_id == to.host_id);
    let is_me = |of: &AgentRef| of.agent_id == me;
    !is_sandbox
        || there.any(|agent| {
            agent.agent_id == me
                || agent.parent.as_ref().is_some_and(is_me)
                || agent.started_by.as_ref().is_some_and(is_me)
        })
}

#[cfg(test)]
mod tests {
    use wire::{Agent, AgentRef, HostEntry, Trusted, host_entry};

    use super::can_answer;

    /// Who is in which sandbox, and who started it, decide it together.
    #[test]
    fn an_agent_in_a_sandbox_answers_only_who_is_there_or_started_it() {
        let host = |id: &str, sandbox| HostEntry {
            host: Some(wire::Host {
                host_id: id.into(),
                ..wire::Host::default()
            }),
            standing: Some(host_entry::Standing::Trusted(Trusted {
                sandbox,
                ..Trusted::default()
            })),
            ..HostEntry::default()
        };
        let hosts = [host("laptop", false), host("box", true)];
        let agent = |host: &str, name: &str, by: Option<(&str, &str)>| Agent {
            host_id: host.into(),
            agent_id: name.into(),
            parent: by.map(|(host, agent)| AgentRef {
                host_id: host.into(),
                agent_id: agent.into(),
            }),
            ..Agent::default()
        };
        let started = |by| {
            [
                agent("box", "chat", by),
                agent("box", "helper", Some(("box", "chat"))),
            ]
        };
        let lead = Some(("laptop", "lead"));
        let answers = |to: &str, me: &str, by| {
            let mut agents = started(by).to_vec();
            agents.extend(["lead", "other"].map(|name| agent("laptop", name, None)));
            let to = agents
                .iter()
                .find(|agent| agent.agent_id == to.as_bytes())
                .unwrap();
            can_answer(to, me.as_bytes(), &hosts, &agents)
        };
        for to in ["chat", "helper"] {
            assert!(answers(to, "lead", lead));
            assert!(answers(to, "chat", lead), "it is there too");
            assert!(!answers(to, "other", lead));
            assert!(!answers(to, "lead", None), "its person started it");
        }
        assert!(answers("other", "lead", lead), "it is in no sandbox");
    }

    /// The table names exactly the tools the server lists, in its order,
    /// so a new tool cannot be offered without deciding whether it asks
    /// first and whether Claude loads it unsearched.
    #[test]
    fn every_listed_tool_is_tabled_and_attach_asks() {
        let definitions = super::definitions();
        let listed: Vec<&str> = definitions
            .as_array()
            .unwrap()
            .iter()
            .map(|tool| tool["name"].as_str().unwrap())
            .collect();
        let tabled: Vec<&str> = super::TOOLS.iter().map(|tool| tool.name).collect();
        assert_eq!(listed, tabled);
        assert!(!super::unasked().any(|name| name == wire::ATTACH_TOOL));
        let loaded: Vec<&str> = definitions
            .as_array()
            .unwrap()
            .iter()
            .filter(|tool| tool["_meta"]["anthropic/alwaysLoad"] == true)
            .map(|tool| tool["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            loaded,
            [
                wire::START_TOOL,
                wire::MESSAGE_TOOL,
                wire::AGENTS_TOOL,
                wire::ATTACH_TOOL,
                wire::LIST_SECRETS_TOOL,
                wire::REQUEST_WITH_SECRET_TOOL,
                wire::RUN_WITH_SECRET_TOOL
            ]
        );
    }
}
