# Agent tools and messaging

*For developers changing the tools amux gives agents, how agents message each other, or how parent and child agents behave.*

Every agent, of every kind, gets the same tools from amux's MCP tool
server. With them an agent can list the fleet and its hosts, message another
agent, start a subagent of any kind on any paired host with the model,
effort, permission and workspace the work needs, start an agent of the
person's own when they ask for one, stop its own subagents, say what it is working on, and show a person a file it made. What
the tools read, the agent's daemon answers from what it holds; what they do
is addressed to the host that owns the agent it acts on, which sets every
message's sender and every new agent's parent or starter from who called. No daemon has
kind-specific code for any of it: the recipient's own agent
process decides how a message reaches its provider.

The tool server is [`crates/agent/src/tools.rs`](../crates/agent/src/tools.rs).
The daemon's side is the services in
[`crates/node/src/api`](../crates/node/src/api), which take the caller from
the tools socket the call came in on, the sender and
attachments a message needs before it is handed over in
[`crates/node/src/relay.rs`](../crates/node/src/relay.rs), and the message
lanes and the parent outbox in the daemon core's
[`crates/daemon-core/src/deliveries.rs`](../crates/daemon-core/src/deliveries.rs). The
per-kind carriers are in the interpreters (`crates/interpret`) and in
`crates/agent/src/provider.rs`.

## The tool server

The harness starts the tool server itself, as `amux internal mcp <dir>` run from the
install path, so a process already started stays the version it started as,
and a server a provider starts later is whatever is at that path. The agent
process registers it when it launches the provider:
Claude gets it through `--mcp-config` as a server named `amux`, with every
tool but `attach_file` allowed by name in its settings (`mcp__amux__list_agents`
and so on) so they run without a permission prompt. `attach_file` goes through Claude's own
permission check like any read: it copies any file it is given into the blob
folder Claude may read without asking, so an unasked attach would read files
the person's own rules deny. In default mode it asks once per call; auto mode
applies its own check; bypass mode runs it. Codex gets it through
`--config mcp_servers.amux.command=…` and `mcp_servers.amux.args=…`, and when
Codex asks to approve a call to it, the interpreter approves at once, for the
session, without opening an ask; Codex's sandbox already reads any file. The server speaks MCP as
newline-delimited JSON-RPC on stdin and stdout.

Claude defers a tool server's tools behind its tool search, so a model knows
a deferred tool by its name alone until it searches. Four tools carry
Claude's `anthropic/alwaysLoad` metadata in their `_meta`, so Claude lists
them without a search: `start_subagent`, `message_agent`, `list_agents` and
`attach_file`. An agent that never loads `attach_file` names a picture
or a document where it should show it. The others stay deferred:
`stop_subagent` is needed only after a start, when the agent has the tools
already; `set_working_on` has the conversation's title to fall back on; and
`list_hosts` and `start_agent`, wanted only when the person asks for an agent
of their own, are named in `start_subagent`'s description. Other providers
ignore the metadata. The names say what each tool reaches and does, since a
deferred tool is often known by its name alone.

The server's instructions, which both providers put before the model from the
start, say what the tools are for and how to write a path. A person's client
opens the files an agent names, and reads a relative path from the folder the
agent started in (`Agent.folder`), so the instructions name that folder and
ask for an absolute path to anything outside it. An agent that made itself a
worktree and went on writing relative paths would otherwise open the other
copy of each file.

Its identity is its agent's directory. The daemon listens on
`<dir>/tools.sock` for that agent alone, from the agent's start and again
from the moment a restarted daemon adopts the still-running agent, and the
tool server finds the socket
by its own directory, so the daemon knows which agent is calling from the
connection it arrived on. No environment variable or token carries an id, and
nothing in a request can claim one. The socket serves the ordinary local and
host services, without the profile's administration, and carries a call
addressed to another host there as from this agent. Every rule about an
agent caller is applied by the host that answers, against its own row;
[the protocol](PROTOCOL.md#the-tools-socket) describes them.

Six tools are fleet tools; two never reach the daemon, and three are about keys:
`list_secrets` asks it which there are, and `request_with_secret` and
`run_with_secret` ask the agent's own process for the use of one. Five of the six
(`list_agents`, `list_hosts`, `message_agent`, `start_agent`,
`stop_subagent`) dial the daemon themselves. The sixth, `start_subagent`, asks its own agent process, which asks the daemon for it: the agent
process listens on `<dir>/private/agent.sock` for its tool server alone,
takes the `CreateAgentRequest` the tool server would have sent and the id of
the host it is for, or the `StartTaskRequest` for a subagent in a new sandbox,
makes that call on `<dir>/tools.sock` itself, addressed
to that host, and hands the answer back. So the daemon still learns who is spawning from the socket the call
arrives on, the model reads what it would have read, and the agent process
knows of every child it asked for from before the daemon does, which is what
lets it wait for them ([one-shot](#families)). The socket carries one ask
and one answer per connection, in the control socket's framing (a varint
length, then the protobuf message): an `AgentAsk`, then an `AgentAnswer`.
Each says which kind it is. Spawn is the only ask today: an `AgentAsk`
whose `spawn` arm holds a `SpawnAsk` carrying the create request and the target
host's id (`host_id`, empty for the agent's own host), or the task for a new
sandbox, which its own host starts. Either is answered with the
`CreateAgentResponse` or the words of the refusal. A later build can add another ask, and an agent
process from before it refuses it in words.
The socket carries no gRPC, because an ask has one answer and the tool
server turns every refusal into words for the model anyway. A tool server
whose agent process is not listening on the socket answers `this agent's
process is not taking spawn requests`; it does not go to the daemon in its
place.

The tool server never writes the journal: the agent process is its one
writer, and the interpreter reads amux's own tool calls from the provider's
record like any other fact.

A fleet call that cannot connect redials with backoff (50 ms doubling to
500 ms) for up to five seconds, which covers the daemon restarting for an
update. With no daemon after that, the call answers `amux daemon isn't
running`. Reads (`list_agents`, `list_hosts`, the catalogues they read,
`list_secrets`, and resolving a name) also redial when the connection drops under them. A call
the daemon acts on (`message_agent`, `start_subagent`, `start_agent`, `stop_subagent`) is made at most once: if the daemon goes away after the call went
out, the tool answers that the daemon went away before confirming, that it
may have taken the call, and that the call was not made again. The agent
process makes a spawn's call under the same rule, and what the tool server
asks of the agent process itself, a spawn, `request_with_secret` or
`run_with_secret`, is asked once too.

## The tools

| Tool | Arguments | Answer | Reaches |
| --- | --- | --- | --- |
| `list_agents` | none | `{"agents": [...]}`, one row per agent the person has not settled | `InventoryService.SubscribeInventory`, read to `CaughtUp` |
| `list_hosts` | none | `{"hosts": [...]}`, the trusted hosts and what each offers | the same inventory, then `HostService.GetCatalogue` addressed to each host that can answer |
| `start_subagent` | `agent`, `task`, `name?`, `host?`, `cwd?`, `model?`, `effort?`, `permission?`, `workspace?`, `branch?`, `pull_request?`, `fork?` | the child's name, id and settings, and a `next` line | `ResolveHost` for a named host, then `CreateAgent` addressed to it, made by the agent process |
| `start_agent` | as `start_subagent`, but no `fork` | the agent's name, id and settings | `ResolveHost` for a named host, then `CreateAgent` with `top_level` addressed to it |
| `message_agent` | `to`, `text` | `{"id": "<envelope id>"}` once the recipient has the message, with `"can_answer": false` and a `note` where no answer can come | `ResolveAgent`, then `SendMessage` addressed to the recipient's host |
| `stop_subagent` | `name` | `{}` once the child has ended | `ResolveAgent`, then `SetFiling` (closed) addressed to the child's host |
| `list_secrets` | none | the name, description and websites of every secret the person saved | `ApprovalService.ListSecrets` on its own host |
| `request_with_secret` | `secrets`, `method`, `url`, `headers?`, `basic?`, `body?`, `why` | the website's answer, or that the person has to allow it | its own agent process |
| `run_with_secret` | `secrets`, `command`, `folder?`, `env?`, `why` | that the person has to allow it | its own agent process |
| `set_working_on` | `working_on`: a string, or null | `ok` | nothing |
| `attach_file` | `path`, `name?` | the attachment element | nothing |
| `propose_setup` | `summary` | a line that says to carry on | `SandboxService.ProposeSetUp` on its own host |

A refusal comes back as the tool's error text, in words a model can act on:
`no agent named <name>`, `<name> names more than one agent; pick one with
<name>@<host> or <name>@<host>` (agents on two hosts sharing a name),
`the recipient has stopped; only a message from its parent starts it
again` (a message to an exited agent that is not the sender's child),
`<name> did not stop: <why>` (a stop the daemon refused, such as one aimed at
an agent that is not the caller's child), `<host> cannot be reached`, the
start refusals [below](#start_subagent), or the daemon's own message.

### list_agents

Every agent in the fleet, own and replicated from paired hosts. Each row has
`name` (the id in hex when the agent has no name), `id`, `provider` (the
agent program's provider id: `claude` however Claude is driven, `codex`, or
an ACP agent's id such as `opencode`), `host` (the host's name), `live`, and
`phase` (`starting`, `idle`, `working` or `needs_you`); and, when they are
known, `working_on`, `model`, `effort`, `permission`, `branch`, `exit_cause`
(how an exited agent ended: the cause's name, then its own words when it has
any, as `finished`, `stopped` or `provider_exited: exit code 1`), `parent`
(the parent's name), `started_by` (the name of the agent that made it with
`start_agent`), and `you: true` on the caller's own row.

`working_on` is what the agent declared with `set_working_on`, else the title
its provider gave the conversation, else absent. It is never a prompt: a
prompt is the person's or the parent's words, and the fleet listing is read
by every agent. `model`, `effort` and `permission` are what the agent runs
with as its provider last reported them (the row's `status.settings`), each
by the provider's own value (a Claude agent's permission is `acceptEdits` or
`auto`, a Codex agent's `default` or `full-access`). An agent that is
planning lists the permission it goes back to when it stops: plan is a mode,
not a permission. `branch` is the git branch its folder is on.

Provider subagents (Claude's Agent tool, Codex's child threads) are left out:
neither provider lets anything but the parent's model reach one, so none can
be messaged. Both listing tools are marked with MCP's `readOnlyHint`.

### list_hosts

The hosts this profile trusts, one row each with `name`, `presence`
(`online`, `away` or `offline`), `agents`, and `this_host: true` on the
caller's host; and beside the hosts, `your_permission`, the caller's own
permission by its provider's value, which a subagent of the same provider
gets by default and which caps what any subagent can be given, except in a
new sandbox. Sandboxes are left out: each is for the one chat it was started
for, and a start names the provider of a new one instead. In a sandbox, so are
the devices that control it, since it starts nothing on them. Discovery candidates are left out: a model starts subagents only on
hosts a person has paired. Agents and hosts are separate tools so each
answers one question.

Each entry in `agents` is one provider the host lists itself as offering
(`claude`, `codex` and each ACP agent installed there), what a start there
can name: its `id` and `name`, `forks` (whether it can start a subagent from
a copy of a conversation, from the provider's `AgentCapabilities.forks`),
`permissions` (the permissions a subagent of it can start on, each with its
`value`, as the provider names it, `does`, a few words on how it behaves, and
`models` when only some models take it), `signed_in: false`
when its host says it is signed out, and from the host's catalogue, read with
`GetCatalogue` addressed to that host when it is this host or online,
`models` (each with its `efforts` and `default_effort`), `default_model` and
`default_effort`. A host that cannot be asked lists only what its entry
says; its permissions then are the ones amux knows the provider always
offers.

### start_subagent

Starts a subagent, a child agent that does `task` and reports back. `agent`
is a provider id from `list_hosts`: `claude`, `codex`, or an ACP agent's id.
Any other well-formed id is created as that ACP agent, and the host it runs on
refuses one it does not offer, in its own words; an id no agent can have is
refused by the tool. The create carries `task` as its first input, a prompt
submission, which can hold nothing but a prompt. `name` names it. `host` is
a trusted host's name, as a person would say it; the tool server resolves
it with `ResolveHost`, the create is addressed to the id that answers, and
omitted it means the caller's own host. `cwd` is a path on the host the
child runs on, where `~` and a path not from the root start at that host's
home: omitted on the caller's host (named or not, by any of its names) it is
the caller's own working directory, and omitted on another host the start is
refused in words that name that host and ask for a folder on it: no folder
there is a safe guess, so the caller asks the person or uses a path it
knows. The caller becomes the child's parent; the request cannot name any
other parent. The tool server knows its caller only by the socket the call
came on, so a provider subagent that calls it starts the child as the agent
whose process runs it: the new agent is that agent's child, its report
reaches that agent's main conversation, and a fork copies that agent's
conversation, as the tool's description says. [Families](#families)
describes what a child is.

What a parent may choose is kept in three kinds, because they differ:

- **The mind.** `model` and `effort` go in the provider's create config, and
  the child's host checks them against its catalogue for that provider: a
  model it does not list (by value, or by the model an alias stands for) is
  refused listing the ones it does, and so is an effort the model does not
  take. A model or effort asked of a provider whose catalogue the host cannot
  read is refused too, since nothing can say it exists. They are never kept
  as the person's picks (`remember_model` and `remember_effort` are refused
  from an agent), so the person's own defaults do not drift because an agent
  chose something. Left out, the child starts on the model and effort the
  host starts a new agent on (its catalogue's `new_agent`), named in the
  start as a person's client names them, since the provider's own default
  may be another.
- **Authority.** `permission` is one of the child provider's own
  permissions, by the value its catalogue lists (`list_hosts` lists them):
  for Claude `default`, `acceptEdits`, `auto` or `bypassPermissions`, for
  Codex `read-only`, `default`, `auto` or `full-access`, for Antigravity
  `default`, `accept-edits` or `auto`; OpenCode has none amux can set. Plan
  is none of them: it is a mode. The create carries it as
  `settings.permission`. Left out, the child gets the
  same as its parent at the moment of the start: for a child of the
  parent's own provider, the parent's very permission, with nothing
  translated, so a Claude parent in `auto` starts a Claude child in `auto`;
  for another provider, the widest of that provider's permissions that does
  no more than the parent's (below). A child is never wider than its parent:
  a wider one is refused with `PERMISSION_DENIED`, in words naming the
  parent's permission and the widest the child may have (`permission
  bypassPermissions is wider than yours, acceptEdits: an agent you start gets
  at most your own; the widest claude permission you can give is acceptEdits`). A
  value the provider does not offer is refused naming the ones it does. The
  child's host takes the parent's provider and permission from the caller
  header, which the parent's own host fills from the parent's row, never
  from its own copy of that row, which may be missing or out of date on
  another host, and compares them itself. A parent that is planning is held
  by the permission it goes back to, which is the one its row reports. A
  parent whose own permission cannot be compared (Grok, an ACP agent a
  person added) or that states none starts only a child of its own
  provider, on exactly its own permission (its provider's default where it
  states none), and may name no other; a child of another provider is
  refused with `PERMISSION_DENIED` in words saying to start one of its own
  provider instead, since nothing could hold that child to it. A permission
  the catalogue offers only on some models (Claude's `auto`) is offered to a
  child only on one of them. A child of the parent's own provider that
  names no permission and cannot have the parent's (its model does not take
  it, or its host does not offer it) is refused with `FAILED_PRECONDITION`,
  not started on a narrower one, which would leave it asking a person for
  what its parent does unasked: the refusal names the models that take the
  parent's permission where only some do, and the narrower ones the parent
  may name instead (`your own permission, auto, cannot be given to a claude
  agent on haiku: claude on laptop offers auto only on sonnet; name one
  of those models, or ask for a narrower permission by name: default or
  acceptEdits`). A narrower one named is started on. The ceiling
  binds only the parent's request: the person can change the child's
  permission afterwards. A top-level agent still takes its default from the
  provider's own config. Provider arguments and a mode are refused from an
  agent, and no child starts planning: it starts on its provider's mode that
  does not plan (Claude's and Antigravity's `default`, OpenCode's `build`),
  since only a person makes an agent wait for a plan's approval.
- **Isolation.** `workspace` is `here` (the default), `new_worktree` or
  `new_sandbox`. `new_worktree` starts the child in a new worktree of its
  folder's repository, on a branch named after the child, exactly as
  `CreateAgentRequest.new_worktree` does for a person
  ([new workspaces](PROTOCOL.md#new-workspaces)); `branch` or
  `pull_request` says where that branch starts, else it is what the folder
  has checked out. It widens nothing. `new_sandbox` starts it on a machine of
  its own ([in a sandbox](#in-a-sandbox)).

To compare permissions across providers, the child's host orders them by
how much each lets an agent do without a person, by what each does rather
than what it is called. The order is the host's own, used for the ceiling
and the cross-provider default; nobody asks in it, and nothing shows it.
Narrowest first:

| Does | Claude | Codex | Antigravity |
| --- | --- | --- | --- |
| Asks a person before each edit and command, or before anything but reading | `default` | `read-only` | `default` |
| Edits in its workspace without asking; asks before commands | `acceptEdits` | | `accept-edits` |
| Edits and runs commands in its workspace sandbox without asking; asks to go beyond it | | `default` | |
| Works unattended: something other than a person approves or blocks what is risky | `auto` | `auto` | `auto` |
| Does anything without asking | `bypassPermissions` | `full-access` | |

Codex's `read-only` asks a person to do anything but read, as Claude's
`default` asks before each edit and command, so they share a step. Codex's
`default` runs commands inside its sandbox without asking, which Claude's
`default` and `acceptEdits` ask before, so a Claude parent in either starts
a Codex child in `read-only`, and a Codex parent in `default` starts a
Claude child in `acceptEdits`. Plan has no step: whether an agent plans
first is a mode beside its permission (Codex's collaboration mode, Claude's
and Antigravity's plan, OpenCode's plan beside `build`), which stays out of
a start. OpenCode's `build` and `plan` are its only modes and neither is a
permission, and Grok's modes choose how hard it thinks, so OpenCode and
Grok, like an ACP agent a person added, have no permissions to compare.
Nothing could hold such an agent to its parent, so a subagent of it is
started only by a parent at the widest step, which its own default cannot
exceed, and starts on that default; from any other parent the start is
refused in words saying why. With every permission offered and none named,
a subagent starts on:

| Parent's permission | Claude child | Codex child | Antigravity child | OpenCode child |
| --- | --- | --- | --- | --- |
| Claude `default`, Codex `read-only`, Antigravity `default` | `default` | `read-only` | `default` | refused |
| Claude `acceptEdits`, Antigravity `accept-edits` | `acceptEdits` | `read-only` | `accept-edits` | refused |
| Codex `default` | `acceptEdits` | `default` | `accept-edits` | refused |
| `auto`, any provider's | `auto` | `auto` | `auto` | refused |
| Claude `bypassPermissions`, Codex `full-access` | `bypassPermissions` | `full-access` | `auto` | its own default |

A built-in ACP agent's modes known to be permissions are listed among its
catalogue's permissions, and `wire::permissions` holds the permissions amux
knows each provider has, with the words `list_hosts` says them in; a
provider whose catalogue the host cannot read offers the ones it always
has.

`fork` starts the child from a copy of the parent's conversation, with `task`
as its next prompt. The child's host refuses it for a parent on another host
(the conversation lives on the parent's), for a child of another provider
than the parent's (one provider cannot read another's conversation), for a
provider that cannot fork (`AgentCapabilities.forks`: Antigravity does not
offer `session/fork`), and before the parent has a conversation. The parent's
host reads the conversation's id from the parent's newest snapshot and puts
it in the child's first spec (`AgentSpec.fork`, with the parent's folder);
each provider then copies it its own way:

- **Claude**: `--resume <parent session> --fork-session --session-id <child
  session>`. Claude finds the parent's session by its id from any folder, so a
  fork into a new workspace works, and it tells the model the folder
  changed. The parent's own call to `start_subagent` is still unanswered when
  the copy is taken; Claude closes it in the copy as interrupted, with its
  outcome unknown, and the parent is untouched.
- **Codex**: `thread/fork` on the child's own app server, in place of
  `thread/start`, with the child's folder, model, approval, sandbox and
  effort given explicitly: a fork otherwise takes Codex's configured default
  model and the parent's approval and sandbox. Codex accepts a running
  thread, and the running turn reads as interrupted in the copy. A forked
  thread's history points into the parent's rollout file rather than copying
  it, so it reads back only while that file stays where it is. amux never
  removes or archives a provider's rollouts, but archiving or deleting the
  parent's conversation in Codex itself may break the child's history.
- **ACP agents**: `session/fork`, which is still unstable in ACP and
  advertised as `sessionCapabilities.fork`, sent in place of `session/new`
  and answered as a new session is. Of the built-ins only OpenCode offers it.

A later incarnation of a forked child reopens its own conversation, not its
parent's.

The answer is a JSON object: `name`, `id`, `provider`, `cwd`, and the
settings the child starts on as its host resolved them (`model`, `effort`,
`permission`, each by the provider's own value), `branch` for a new workspace, `forked: true` for a
fork, and `next`, which tells the parent that the child messages it when it
finishes, its report arriving as a new message, and that it should not poll
or wait. The answer comes once the child's process says hello, before its
provider has started, so it reports the model the host resolved;
`list_agents` shows the one the provider reports once it is known.

#### In a sandbox

With `workspace: "new_sandbox"`, `start_subagent` and `start_agent` start the
agent on a machine of its own at a sandbox provider the person connected
([sandboxes](SANDBOXES.md)). The call is `SandboxService.StartTask` on the
caller's own host, which settles everything it can refuse before there is a
machine to pay for (`crates/node/src/sandboxes/by_agent.rs`):

- **The repository** is the one `cwd` is in, by the address of its `origin`. A
  repository without an origin is refused, and a folder in none gives a sandbox
  with no repository.
- **Where it starts** is the default branch, or `branch` or `pull_request`. The
  sandbox has only what is pushed, so a branch with commits here that no
  remote has is refused saying how many, and so is one the remote lacks. The
  agent's own commits are never carried over for it.
- **The provider** is `host`, by the name `list_hosts` would show for one of
  its sandboxes or by its label. Left out, it is the one the repository last
  used, else the one used last at all, else the only one.
- **The permission** has no ceiling. The parent's says what may be done to the
  person's computer without asking, and a sandbox is another machine. Left
  out, the agent works unattended, as one a person starts there does.
- **The model and effort** are checked against what the caller's host lists for
  the provider, but a model it does not list goes through as asked, as any does
  where it has no list: the sandbox's own copy of the program may be newer.

The answer is the new agent's row, with the branch named after it. From then on
it is a subagent like any other: it reports, a message to it wakes its sandbox,
and `stop_subagent` closes it, which lets the sandbox sleep.

**A repository that is not set up yet** holds up no subagent: it installs what
its own work needs. Setting the repository up is for the agent a person talks
to ([sandboxes](SANDBOXES.md#how-a-repository-is-set-up)).

**At most five awake.** An agent and everything below it, counted from the head
of the family on its host, may have five sandboxes awake
(`sandbox_core::limit`). Asleep ones do not count, nor do ones that cannot be
woken. Those that are up with nothing left to do are put to sleep to make room.
Where all five are at work the next start is refused, naming them and saying to
wait for a report or stop one. A message that would wake a sixth is refused the
same way; stopping one and collecting a report never are.

**An agent in a sandbox** starts subagents beside it, and is refused a sandbox.
It can write by name to the agent that started its own chat and to nobody else
outside: that agent's host takes messages and reports from a sandbox only for
the agent it was started for, by its own record of who that is.

**A message from any other agent is one-way,** and both sides say so, or the one
would wait for an answer and the other write one that is refused. Each knows it
by itself. The sender's tool server reads who started the sandbox off its own
host's rows, and answers `can_answer: false` with what to do instead. The
sender's interpreter keeps that on the message's row, where the person reads
"can’t answer from its sandbox". The sandbox compares the caller with the agent
it was started for as it makes the envelope (`Envelope.cannot_answer`), and the
label the recipient's model reads says that it can't answer. A sandbox its person
started has no such agent, so every message from outside it is one-way.

A name an agent gives must be free among the person's sandboxes: they share
their provider's name as hosts, so `name@host` would not tell two apart.

### start_agent

Starts an agent of the person's own: one at the top level of their fleet,
for when they ask an agent to make them another rather than to hand off part
of its own work. It takes what `start_subagent` takes except `fork`, settled
by the same rules: the same hosts and folders, models and efforts, the same
limit on the permission and the same default. What differs is that the two
are no [family](#families):

- The agent has no parent. It stands in the fleet by itself, lives on when
  the one that started it is settled or deleted, and is not one-shot.
- It reports to nobody, so the answer has no `next`, and its own process
  asks the daemon for it directly: the agent process is told only of
  children, which are what it waits for.
- `stop_subagent` does not reach it. Either agent messages the other by
  name, as any two in the fleet do.

`CreateAgentRequest.top_level` asks for it, and the new agent's row says who
did (`Agent.started_by`), which `list_agents` shows. It is a tool of its own
rather than an argument of `start_subagent` because an agent picks a tool by
its name and description, and the two are wanted in different situations.

### message_agent

Sends `text` to the agent named `to`, with an optional `context`, a thread
label the recipient sees with the message. `to` is resolved as `ResolveAgent`
resolves a reference (a name, `host/name`, `name@host`, or an id in any form amux prints),
across the fleet, own and replica rows alike; an unknown name is refused
before anything is sent, and a name agents on two hosts share is refused
offering the `name@host` forms that pick each. An attachment element in
`text` (what `attach_file` answered) travels as an attachment: the
recipient's host fetches the file, and the recipient reads it at a path on
its own host ([attachments](ATTACHMENTS.md)). Each attachment is measured as
stored in the sender's blobs, not as its element says; one over the 64 MB
attachment limit is refused in words naming the limit, and nothing is sent.
The answer is the envelope id, once the recipient's provider has the
message; [delivery](#delivery) describes what that means. The tool's
description says that a message to one of the caller's own subagents
continues it, working or finished, and that a stopped subagent is started
again only by its parent; and that an answer to an agent that wrote goes to that
agent's name, unless none can come ([in a sandbox](#in-a-sandbox)).

### stop_subagent

Stops one of the caller's own direct children, exactly as a person's close
does: `SetFiling` with `FILING_CLOSED`, addressed to the child's host. That
host checks the lineage against its own row for the child and refuses any
other agent with `PERMISSION_DENIED`. The child's
turn is cancelled the provider's own way, the child ends as stopped and filed
as closed, out of the agents' listing, and the stopped child's own
descendants are closed with it on their hosts (see [families](#families)).
The child's history stays, and a later message from its parent resumes it.
There is no separate interrupt tool: an agent reaches another agent's queue
only by messaging it.

### set_working_on

Declares what the agent is working on, so people and other agents can find
the right collaborator; `null` clears it. The tool server only checks the
argument's type and answers `ok`. The call is a provider fact: the interpreter
sees the `amux` server's `set_working_on` call in the provider's record and sets `working_on` in its next snapshot,
and the daemon copies it onto the agent's inventory row at commit. Nothing
else sets or clears it: an idle agent's last declared work is exactly what
another agent may want to know. An agent that never calls it has no
`working_on`; `list_agents` shows its conversation's title instead.

### attach_file

Attaches a file from the agent's host to the agent's reply. The tool server
reads the file (a relative path is taken from the agent's working directory),
hashes it, writes it into `<dir>/blobs/<sha256>`, and returns the canonical
`<amux-attachment>` element naming it, with `name` as the name viewers see
(the file's own name when omitted) and a mime type from the file's extension.
PNG, JPEG, GIF, WebP and SVG are images; everything else is a file. Only a
regular file is read, its links followed first: a pipe or a device such as
`/dev/zero` is refused. A file over the 64 MB attachment limit is refused,
naming the limit, before it is read, and one that grows past it while being
read is refused at the limit, so the read is bounded. No daemon
call is made, so it works while the daemon is away. The model is told to put
the element in its reply exactly as returned; when the reply completes, the
interpreter makes the element an attachment on the reply's item, which both
clients draw as the image or file. [Attachments](ATTACHMENTS.md) describes
blobs and the element syntax.

### list_secrets

The secrets the person saved, as JSON: each one's name, description and
websites, never a key. On a host that wasn't given the list, as one its person
did not say is theirs, it says that instead, and that a secret can be asked for
by a name the person gave. An agent asks for one by its name, in whatever capitals. In a sandbox
the list is what the devices that control it told it, a value for each secret
with those three things and nothing else.

With none to list it answers in words: that the key is asked for with either
tool below, as a new one. Told only `[]`, a small model went on to search the
person's configuration folders for the key, and then asked for it in the chat.

### request_with_secret

A web request that takes a key the agent never sees. The agent
writes `{{name}}` where each key goes, in a header's value or in `basic`, and says
which secret that is: `saved`, by its name on the list, or `new`, with
the name and the description it suggests and where to make one. Nothing is ever
matched by a name that is only like it, or by the website: a near miss would put
a key where it does not belong at one press. It always answers at once: with the website's answer
where the person has allowed it already, and otherwise that a person has to,
which may take hours. Told only that a message would come, a model slept in its
turn waiting for it, so the words say to end the turn.

The rules are [`secret-core`](../crates/secret-core/README.md)'s:

| The request | It is | Allowing it covers |
| --- | --- | --- |
| `GET` or `HEAD` | reading | every read at the same host and port |
| `POST` of a GraphQL document with no mutation or subscription | a query | every query at that same address |
| anything else, GraphQL that can't be read whole included | a change | that request, once, and then reading there |

What an answer opens stays open until the turn in which the agent took up the
result has ended. It ends at once when the person stops it, when the agent's
process ends and before a sandbox sleeps. A provider's own subagents share
their parent's tools, and so what it may do.

**The request is the agent's, as a question it asks is.** Its process takes it
from the tool server, its interpreter (`interpret/src/requests.rs`) keeps what
waits, what is being done and what is open, and its driver
(`agent/src/requests.rs`) makes the request and holds the keys. The interpreter
names the answer that brought a key and never has the key, and the driver keeps
exactly the keys it names. All of it is on the agent's snapshot, from which the
daemon copies it to the agent's row.

The daemon only carries. It hands a person's answer to the process of the agent
whose row says that it waits, starting one where there is none, and forgets it
(`node/src/approvals.rs`). A daemon that restarts costs nothing. What came of a
request that waited reaches the model as an [outcome](WIRE.md#messages) from
amux. The answer is used up before the request goes out. A connection that ends
without an answer, or an agent process that ended meanwhile, is told as "may
have gone through", and the request is never made again. A chat
draws the call and the outcome as rows of their own (`app-core`'s
`approvals/past.rs`), from what the provider was handed and from the outcome's
fields, never from the words the agent is told. It goes
over HTTPS to exactly the host it names, and a redirect is handed back.

Whatever amux filled in is replaced by `••••` wherever it comes back: each key,
and the encoded `basic` sign-in, also where JSON or an address writes some of
its characters another way (`\/`, `\u002f`, `%2F`). Text over 20 KB, and anything that isn't text,
is in a file among the agent's own, hidden the same way before it is written. A
body that comes compressed although nobody asked for that is left out, because a
key in it couldn't be seen.

A subagent finishes when its turn ends, unless something it asked for is not
over. Then it stays, and its parent hears that it waits, not that it is done. A
refusal and a Stop let it go on as well as a yes, and it reports when it has
finished.

The Stop of a chat and the one beside what is open do the same
(`Shared::stop_asking`): what waits is taken back, reading is over, and a web
request that a tool waits for ends. A command runs on, with a stop of its own.

An agent whose process ends keeps what waits where the answer may start it
again: one that was suspended, and one of the person's own that nobody meant to
end. An idle agent is suspended while something waits for its person, and never
while something they allowed is being done. A stop, a kill, a settling and a subagent's end drop it in the write that
says the agent is over, so a late answer finds nothing and starts nothing.

An agent process from before an update doesn't know the ask. The tool then says
that the agent can ask after its next start.

A key is in memory only, in the agent's process. Before a sandbox sleeps, its
daemon has every agent drop its keys (`DropKeys`) and end what runs with one,
and it sleeps once none has any. A provider that pauses a sandbox by itself in the middle of a turn, as E2B does after an hour or
a day, saves that memory in the person's own account with it, with any key that
is held for reading then.

### run_with_secret

A command that takes a key the agent never sees, such as a deploy. The agent
names the program and its arguments, never a line for a shell, and for each key
how the program takes it (`give`): in the variable `env`, in a file whose path
is in that variable, or typed to its standard input. Each run is asked for by
itself. It is the agent's request as a web request is, and the same process
keeps it and carries it out (`agent/src/requests/commands.rs`).

It runs in the agent's folder with the agent's environment, and starts the
program the agent would start by that name. The person is shown that program's
path where a terminal of their own would start another.

Where the command names a file of the project (`agent/src/script.rs`), the host
compares that file with the main branch at GitHub
(`git_facts::against_main`), as an agent can commit to its own branch, and the
person is told where it is another one there, where Git has it nowhere, or where
it couldn't be compared. Only the file that is named is looked at, never what it
calls. A script that was the same as on the main branch when the agent asked and
has been changed since isn't run.

It is one of the agent's background jobs. The job's stop ends it with all it
started, and so does the agent's end. The chat's Stop leaves it running, as it
leaves every command. How it ended and what it printed reach the model as an
outcome, with `••••` for each key as in a website's answer; long output is in a
file among the agent's own. A file with a key is
readable by its owner alone and is deleted as the command ends. The agent's next
process deletes one that a kill left.

What gets past this: a program that prints only a part of a key, such as one
line of a key file. A program that prints it in base64. A program that leaves
its process group on Unix, which a stop doesn't reach.

### propose_setup

Offered to every agent in a sandbox. It reads the `.agents/setup` and `.agents/resume` in the
agent's checkout and has the person asked whether new sandboxes should start
from them, with the agent's `summary` of what the setup does and what won't
work. It answers at once and the agent carries on: a yes is not something to
wait for, and what comes of one that doesn't work arrives later as a message
from amux. It also offers the keys the agent added to `.env` files where it
works, by their names and without a script having changed: that is how a later
sandbox gets one. With neither a script nor a key the repository can't be set up,
and the summary is why. It refuses a script with one of the sandbox's secrets in
it, and a proposal of more than 16 KB: the script, `.agents/resume`, the summary
and what was added to `.env` files. Where the repository has its own
`.agents/setup` in Git only keys are offered.
See [sandboxes](SANDBOXES.md#how-a-repository-is-set-up).

## What the interpreter makes of the calls

The interpreters recognise two of amux's own tools by server and tool name
(`interpret::is_status_tool`, `interpret::is_send_tool`):

- `set_working_on` becomes `working_on` in the snapshot, as above.
- `message_agent` is drawn as an agent-message item on the sender's
  side, on the tool call's own key: the text sent, the recipient as the model
  named it, the context, and a send state that moves from sending to sent
  (with the envelope id) or rejected (with the reason the tool returned), and
  whether its recipient can answer. An ACP agent's call becomes one once it has
  sent the message, and is a call like any other until then and where it failed.

Every interpreter also writes the agent's settings on its snapshot's envelope
(`Snapshot.status.settings`: model, effort, permission and mode, by the
provider's own values), which the daemon copies onto the inventory row with the rest
of the status, for `list_agents`. The views
draw a start or stop of a subagent, by either name, as what it did, and hide
the listing calls.

## Messaging lanes

Each of a host's own agents has one agent-message lane in its daemon. The lane
opens once the daemon has read every own agent's journal to its end after
start, and takes one `SendMessage` at a time, in order. For each message it:

1. Looks up the envelope id among the recipient's items. An item whose input
   id is the envelope id means the message was already accepted and taken,
   and the answer is accepted again without handing anything over.
2. Drops a child's report the recipient can no longer take: one for an
   incarnation outside its current run, or for a recipient that has exited,
   since resuming it begins a new run (only the outbox's reports carry an
   incarnation).
3. Hands the message to the recipient's process as an `agent_message` frame
   on its control socket, or resumes it first if it has exited and the sender
   is its parent.
4. Answers accepted only after the recipient's step that says it accepted the
   message (`Step.accepted`, which names the envelope id) has committed to
   the store. It waits up to 60 seconds for that.

Accepting a message and drawing it are apart. A recipient takes a message
into its queue at once, busy or not, and its step says so; the message's
row, the item whose input id is the envelope id, is drawn when the provider
takes the message into a turn, which for a busy recipient is when that turn
starts. So a lane is never held by a recipient that is busy, or waiting on
the very agent that sent the message.

A retry that comes after the original's row is drawn finds it, so the store
lookup deduplicates every message the recipient has taken. A retry before
that, and a message handed over whose answer never came back (the lane's
patience ran out, or the daemon restarted and adopted the still-running
process), is handed over again, and the recipient's interpreter answers it
accepted without injecting it or writing a second item, since it remembers
every envelope id it took in this incarnation. A message accepted and not
yet taken when its recipient's process ends was never seen by its provider,
so a later retry hands it to the next incarnation. The cost is that the
answer waits for ingest, which is milliseconds. A person's
`SendInput` never uses the lane.

## Delivery

![The daemon fills from and routes; the recipient's own process chooses the carrier, because it is the one thing that knows its harness.](figures/send-path.svg)

A send goes from the model to the recipient's provider like this:

1. The harness calls `message_agent` on the tool server, which resolves `to` with
   `ResolveAgent` and calls `SendMessage` on `tools.sock`, addressed to the
   recipient's host: a fresh id, the recipient's id, the text and the
   context. It names no sender.
2. For a recipient on another host the daemon carries the call there, with
   the agent as its caller ([across hosts](#across-hosts)). The recipient's
   host makes the `Envelope`: an ordinary message whose `from` is the agent
   that called (its id, host and name), and runs the recipient's lane.
3. A recipient that has exited is resumed with the message as its first
   input, unless it is closed (by the person, by its parent's `stop_subagent`, or
   by finishing as a one-shot child): then only its parent's message
   resumes it, and any other sender is refused in words, that the
   recipient is closed and only the person or its parent start it again.
4. The recipient's interpreter receives the `agent_message` frame, writes the
   agent-message item with the envelope id as its input id, marks the message
   pending, answers accepted, and emits an inject effect naming its carrier.
   The agent process carries the effect out after the step is in the journal.
5. The daemon sees the item commit and answers the tool, which returns
   `{"id": …}`.

The carrier is the provider's own injection channel wherever one exists, so
the provider queues the message and amux's queue for people never sees it.
Every carrier hands over the same text, labelled with its sender
(`[message from agent <name>]` before the message's words, or `[message from
agent <name>, which you can't answer from this sandbox]`), worded by the
interpreters' shared code. A message that resumes an exited child becomes
that child's first prompt instead, and is labelled the same way; its row
keeps the words alone:

| Kind | Carrier | Consumed when |
| --- | --- | --- |
| `claude` | A user message on Claude's stream-JSON stdin, carrying a uuid derived from the envelope id. Claude takes it into its own queue, joining a running turn. | Claude reports taking the message with that uuid. |
| `codex` | `thread/inject_items` on the agent's thread. Before the thread is running the message is held and injected once it is; when a prompt is waiting for the thread too (a spawn's task), the held messages ride that prompt's turn. Into an idle thread the interpreter otherwise starts an empty turn so the message is answered. | The inject's acknowledgement for a running turn, which drains injected items before it ends; the acknowledgement of the turn that carries it (the empty turn, or the waiting prompt's) for an idle thread. |

Codex reports nothing about an injected item, which is why every interpreter
writes the agent-message item itself at acceptance rather than waiting for a
reflection. The pending set, accepted messages the provider has not yet
consumed, is what keeps a one-shot child from exiting on a message it was
just handed ([families](#families)).

Where the guarantees stop: amux promises what the providers promise and
closes only the windows it opened itself. A send is at most once. The
recipient's provider owns the message from the moment it is accepted; a
sender that needs an answer waits for one and may send again; nothing is
retried on its behalf. The outbox below exists because amux puts a daemon
between child and parent, and its rules restore the behaviour of a single
process rather than exceed it.

## Families

A provider subagent is a child too: its parent is always the agent whose
process runs it, its host, so every parent edge points at an agent with a
process. It counts under its host, closes and is deleted with it, and ends
with its host's process; it sends no report, so its host is never told of it
as a child to wait for, and a one-shot host waits for it from its own
journal instead ([one-shot](#families) below).

An agent spawned by an agent is its child. The edge is the child's `parent`,
a host id and an agent id, on its inventory row and in every spec the daemon
writes for it, so a restart or a resume keeps it. The child never acts on its
parent edge: it talks to its user, and the daemon knows who that is.

![Spawn returns once the child's process has started and said hello. The first prompt is the first input in the child's queue. The child is one-shot because it has a parent: it exits when its turn ends with an empty queue and no accepted message pending, and the parent hears "finished" from the daemon, once, through the outbox. A parent's later send resumes the child with that message as its prompt.](figures/spawn-sequence.svg)

**Spawn.** A `CreateAgent` an agent makes makes that agent the parent, unless
it asks for an agent with none ([`start_agent`](#start_agent)), on whichever host the create is addressed to. The call is the agent process's,
made for its tool server's `start_subagent` ([the tool server](#the-tool-server)).
The child's host writes the child's row first, so a crash leaves a row the next
start marks exited rather than a directory nothing lists; then the directory
and `spec.1` with the kind, working directory, parent and the first prompt;
then it binds the child's `tools.sock` and starts `amux internal agent <dir>`. It
answers once the process has taken its lock and sent its hello on
`ctl.sock`, or has exited, within the start deadline (20 seconds). It does
not wait for the provider to be ready: the child seeds its queue from the
spec's prompt when it starts, so no daemon crash can leave a child without its
task, and no rollback is needed. A child that never comes up exits, and the
parent hears that it failed.

**One-shot.** An agent with a parent exits when a turn ends with nothing
queued, nothing running, no accepted message still pending, no child it
asked for still unsettled, no child of its still to send its last
report, and no provider subagent of its own (Claude's Agent tool, a Codex
child thread) still running; its exit cause is `FINISHED`, which its journal's last step
records, and that turn's report is marked `last`. A subagent whose own child
still works therefore stays: each report the child sends starts its next
turn, and it reports up as usual. It waits for each child incarnation's last
report: a mid-way report from a child that waits on its own child, or the
report of an earlier child, never stands in for it. A provider subagent
hands its answer back through the provider, as a later turn of its host (a
Claude task notification) or within the running one (a Codex wait), so the
host stays until every subagent it started has ended, and the turn on the
last answer is its last; a last end that leaves it idle with no such turn
ends it there. An unreachable child's
host leaves it waiting, and stopping it (or its own parent's exit) ends it.
Input that arrives while it exits is answered `REFUSAL_EXITING`. Its
transcript and its parent edge stay.

The agent process knows of its children from two sides, and each side owns
what it alone can know. What the agent asked for, the agent process knows
itself, because `start_subagent` goes through it: it holds the child from the moment
the request arrives, before the daemon has heard of it, and the tool server
gets the daemon's answer only once the process has taken it, so no turn can
end on a spawn the process has not heard of. What exists, the daemon knows:
its answer to the create, and the `children` control frame, which names the
agent's live children with their incarnations. It names only the children
the agent's current run engaged: a child whose newest word from its parent
came from an earlier life (see the resume below) owes that life its
reports, and the parent in its new life does not wait for it.

| The daemon's answer | The child |
| --- | --- |
| It made the child (the answer carries the row, and the row its incarnation) | owes its last report from then on |
| It refused, or no daemon was there to ask | is dropped: there is none |
| It took the request and went away before answering | stays asked for until a `children` frame settles it: one that names the child says it was made, and it owes its last report; one that leaves it out, from a daemon that connected after the one that went away, says it never was |

A frame that names a child always counts. A frame that leaves one out
counts only when it cannot have been written before the child was made: the
daemon may write a frame, then make the child, and the agent read them in
that order or with the answer between. So a child still being asked for is
never dropped for being left out, and neither is one whose daemon went
away, until the frame is a later daemon's, which read its children from the
store the first one left. The frame remains how the agent hears of
children it did not ask for in this incarnation, and how a daemon that finds
the agent already running (after a restart, an update) tells it where it
stands. Such a daemon sends the frame even when the agent has no live
children, since that is the word that settles a spawn its predecessor never
answered. A subagent left idle by that word, with nothing else to wait for,
exits `FINISHED` then; no turn end marked `last` preceded it, so its parent
hears that it exited. A refusal does the same when it arrives after the
turn that spawned was cut short and has already ended.

Every child an agent has went through its own process: a create names no
parent, so nothing outside the agent can give it one.

The one child the process cannot settle itself is one on another host whose
create went out and whose answer was lost on the way: the daemon answers that
the host stopped answering, which the process takes as a refusal, and a
daemon that takes over mid-way does not hold the child until its host lists
it. If that host made the child, the parent waits for it once a `children`
frame names it or its report arrives, and not before.

Three other ways to close the gap between a turn's end and the daemon's word
of a new child were considered and turned down. Having the agent ask its
daemon whether it may finish makes an agent's exit wait on a daemon's
answer, and leaves what the agent itself asked for in the other process's
keeping. Reading the spawn out of the provider's own record of the tool
call makes the lifecycle depend on each provider's format. Letting a
subagent exit before its child changes what every parent hears, and when.

**Resume.** A parent's send to its exited child, or to one answering
`exiting`, resumes it: same identity, same provider session, the next spec
with the message as its first input, still one-shot, because one-shot is a
property of having a parent and not a flag. The sender's answer is the same
as for a live child. Any other sender is told the child has exited. A person
resuming the child from the fleet or with `amux resume` starts the same next
incarnation.

**Which life of its parent a child serves.** A parent can itself be resumed,
and a child reports to the life of its parent that last spoke to it. Every
call a parent makes on its own child (the create, a message, input, a
resume) states the parent's incarnation, provider and permission in the
caller header, which the parent's host reads from the parent's own row. The child's
host keeps the newest incarnation it has been told on the child's row
(`parent_incarnation`), never lowers it, and takes it from no one else: a
person's call or another agent's states nothing about the parent. Each
report the child writes is for that incarnation, stamped in the same
transaction as the turn end or exit. So a resumed parent that messages its
child hears back, the children it leaves alone report to a life that has
ended and are dropped, and a child that a person or a third agent resumes
under a parent since resumed reports to the parent's earlier life, which
takes nothing.

**Stop and delete.** The `stop_subagent` tool reaches direct children only. A stop
or a delete, by the tool or by a person, acts on the agent it names; its
family follows by one rule, which each host enforces for its own agents from
the parent's row as that host holds it. A parent whose row says it exited,
however it ended (stopped, crashed, or finished), stops its children; a parent
gone from its host's caught-up listing (deleted, or removed by retention)
stops and deletes them. Each child's stop is a row change its own children's
hosts see in turn, so the whole family follows, a child on the parent's own
host by exactly the same path. A child whose host is away hears nothing until
it is back and has caught up with the parent's host, and then follows; a
child whose parent's host is merely out of reach, or no longer paired, carries
on, and its report waits for the parent's host (or, once unpaired, is
dropped). A resumed parent hears nothing extra about stopped children.
Word of an exit reaches a child's host late when the hosts were apart, and
by then the resumed parent may have spoken to the child again: an exit (or
close) of an incarnation older than the one the child last heard from stops
nothing.
A `start_subagent` call an agent makes once its host sees it as exited is refused ("agent …
has ended and starts no more agents"). A start onto another host that has
not yet caught up with the parent's host since they reconnected, or has not
yet heard of the parent, is made: should the parent turn out to have been
deleted meanwhile, the child finishes its work and exits. One made just as it
stops is stopped as
soon as the child's host sees the stop, since the parent check and the child's
row are written together. [The protocol](PROTOCOL.md#the-family-rule) gives
the rule's exact terms.

**In the clients.** The fleet lists each family's head only, among those that
need the person when any member does (`app_core::fleet_view`); its children are reached from the
head's chat, which shows its family in a header. `amux ls` lists
children beneath their parents. A child's question to its person is answered
in the child's own chat.

**In a sandbox**, the rule above has nobody to enforce it: the sandbox hears
nothing of the agents on the person's devices. So the host of the parent
carries it out (`crates/node/src/sandboxes/family.rs`), waking the sandbox for
it. A parent that stopped or was closed has its subagent closed. A parent that
was deleted has it deleted, and the sandbox goes with it; where that would lose
work that is nowhere else, the subagent stays instead, as an agent of the
person's own. What has yet to follow is read from the rows each time, so a host
that was off does it when it is back.

The host also speaks for a subagent that cannot. When its machine is gone, or
its sandbox cannot be started until the person does something, the parent gets
the report of an exit that says so.

## Completion and exit

A parent hears one thing per event, from the daemon, through an outbox: the
`deliveries` table in the store.

- **Finished.** When the daemon commits a step whose `report` is set for an
  agent with a parent, the same transaction inserts a deliveries row keyed by
  child, incarnation, which report it is and turn. Its text is a copy of the turn's last
  message, taken when the row is written, so retention removing the child's
  transcript later cannot empty a delivery still waiting for a parent on an
  away host. The row also keeps how the turn ended (completed, interrupted,
  stopped or failed), which the report carries as `outcome`. A turn the
  daemon's stop cut short (a stop, the stop tool, or a delete, which stops
  first) ends stopped, never completed, so a deleted or stopped child never
  reports that it finished.
- **Waits.** The same report from a child that waits for its person to allow
  something says so (`waits`) and is never marked last, although its process
  ends. The incarnation that the answer starts reports for it: a last report
  is also that of every earlier incarnation of the same child. A child that is
  settled before it was answered sends an exit report.
- **Exited.** When a child's process ends while a turn is open (a crash, a
  stop, a child that never came up) the daemon writes an exit report's row
  carrying how the incarnation ended as data, the cause and its own words
  when it has any. So does a child whose process ends idle without having
  marked a turn its last, as a subagent stopped while it waits for its own
  child does. A one-shot exit after a turn marked last sends nothing more:
  each child incarnation sends exactly one last report, the finished turn's
  report marked `last` or the exit report, which always is.

A row records the parent incarnation the child last heard from, as the
child's row holds it when the row is written.

The drain runs once after start, only after every own journal has been read to
its end, and again whenever a row may have become deliverable: a turn end, a
lifecycle or incarnation change, a paired host coming into reach. While rows
wait it retries every 30 seconds. For each row it:

- drops it when the parent's host is no longer paired, the one thing the
  child's host judges for itself;
- keeps it while the parent's host is away;
- otherwise sends it as an `Envelope` from the child whose body is a
  `ChildReport`: a turn that ended (the turn's answer as its text) or
  an incarnation that exited (how it ended as data, which the parent's
  interpreter words for its model, as "the provider exited: exit code 1"),
  carrying the parent's incarnation and the child's, with an id derived from
  the child, incarnation, which report it is and turn, so every re-send of
  one row has the same id. A local parent gets it through its lane; a remote
  parent's host is handed it with `PeerService.DeliverReport`, which this
  daemon calls for itself, and runs the parent's lane the same way. The row
  is deleted once the parent has accepted, and dropped when the parent's
  host answers that it is stale: the parent is gone, has exited (resuming
  it begins a new run, waiting for nothing from the old one), or is in a
  run the row's incarnation is not of.

The fixed envelope id is what makes a crash harmless. A daemon that dies
between the hand-off and the deletion re-sends the row on its next start, and
the parent's own daemon finds the envelope id already among the parent's
items and answers accepted without handing it over again. Every check on the
parent is made where the parent lives, against its own row, so it holds for
a parent whose host was away when the child finished and that was resumed
before the row reached it, and a child's host never acts on a copy of the
parent that is out of date.

The parent receives the report like any agent message, through its own
carrier, labelled `[agent <name> finished its turn]` (or, by how the turn
ended, `was stopped before it finished`, `was interrupted before it finished
its turn` or `failed before it finished its turn`) or
`[agent <name> stopped: <cause>]` for every kind of agent, so its model can
tell a child's words from its person's. A turn a stop cuts short ends
stopped, whatever the provider calls its end. A failed turn's report ends with
why, in the provider's words. The item in the parent's transcript keeps the
words alone; its sender, and whether the child finished, failed or was stopped,
are on the item.

## Across hosts

Messages, spawns and stops reach agents on paired hosts the way any act
does: the tool server addresses the call to the host that owns what it acts
on, by that host's id, and the daemon carries it there over the link unread,
with the calling agent as its caller. The host that answers applies every
rule about the caller against its own rows; nothing about this is specific
to messaging.

- **Send.** `ResolveAgent` finds a remote agent by its replica row, which
  carries its host's id. `SendMessage` is addressed to that host, which
  makes the envelope as from the calling agent, of this host, brings the
  message's files from this host with `PeerService.FetchBlob`, and runs the
  recipient's lane as for a local sender. A call that arrived on a link is
  never carried on, so a message reaches no third host through another. A
  message resumes an exited recipient on another host the same way it does
  locally, a closed one only for its parent, since the parent edge names
  the parent's host.
- **Spawn.** `host` names a trusted host; the tool server resolves the name
  with `ResolveHost` (an exact match, then one ignoring case, and otherwise
  `NOT_FOUND` listing the known names, or `FAILED_PRECONDITION` when several
  answer) and asks its agent process for the create on that host's id. The
  child's host makes the child with the calling agent as its parent. A
  carried call waits up to 30 seconds for its answer to begin, which covers
  the child's start there.
- **Stop.** `SetFiling` is addressed to the child's host, which checks the
  lineage against its own row for the child: the row's parent edge names
  the calling agent and its host. A stop or delete of a parent is never sent
  to its children: each child's host sees the parent's row change and
  follows by the [family rule](PROTOCOL.md#the-family-rule), whenever it
  next hears from the parent's host.
- **Reports to a parent.** A deliveries row for a parent on another host is
  handed to that host with `PeerService.DeliverReport`, the child's daemon
  asking for itself. An answer of not found means the parent is gone, has
  exited, or is in another run, and the row is dropped; an unreachable host keeps the
  row until the host is back, and a host no longer paired has its rows
  dropped.

[The protocol](PROTOCOL.md#calls-on-another-hosts-agents) describes the
carried call, the one-hop rule and the links underneath.

## Tests

- [`crates/agent/tests/tools.rs`](../crates/agent/tests/tools.rs): the tool
  list, each tool against a scripted daemon, a spawn's way through the agent
  process (asked of the daemon once; refused, unconfirmed and with no agent
  process listening), a subagent staying for a child its daemon has not
  named, the retry window over a daemon restart, and `attach_file` without a
  daemon.
- [`crates/agent-core/src/tests.rs`](../crates/agent-core/src/tests.rs) and
  `awaited.rs` beside it: the one-shot rule for each way a spawn can end.
- [`crates/node/tests/messaging.rs`](../crates/node/tests/messaging.rs): the
  lane's acceptance and deduplication, lineage checks, resume on a parent's
  message, and the outbox across daemon crashes, resumed parents and failed
  children.
- [`crates/net-harness/tests/spec_families.rs`](../crates/net-harness/tests/spec_families.rs):
  families across three hosts: spawning by host name, lineage-checked stop
  and send, the family rule (a far child following a stop or delete made
  while its host was away, a child made during a catch-up not judged by the
  older listing, unpairing dropping owed reports), rows waiting for an away
  parent, and duplicate sends yielding one item.
