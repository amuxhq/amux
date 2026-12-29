# ACP agents

*For developers changing how amux runs agents that speak the Agent Client Protocol, or adding one it knows by
name.*

Besides Claude Code and Codex, amux runs any agent program that speaks the
[Agent Client Protocol](https://agentclientprotocol.com) (ACP): JSON-RPC over the program's stdin and stdout, the
protocol editors such as Zed use to drive coding agents. Antigravity (`agy acp`), OpenCode (`opencode acp`) and Grok
(`grok agent stdio`) are built in; a person adds any other under `[agents.<id>]` in the config
([the user guide](guide/use/other-agents.md)). This page ties the pieces together; the interpreter's rules in
detail are in [Interpreters](INTERPRETERS.md#acp-agents), and how each row reaches a client is in
[Chat vocabulary](CHAT_VOCABULARY.md#acp-agents).

## The problem it solves

Every bespoke integration is written against one program's own protocol, and there are dozens of agent programs.
ACP lets one integration serve all of them, including ones amux has never heard of. The goals that shaped it:

- A person picks an agent, never a protocol. The word ACP appears only where a person adds their own agent and
  needs to know it must speak it.
- One interpreter, one wire envelope and one set of chat rows serve every ACP agent. Where agents differ, the
  difference comes from what the agent says at `initialize`, plus a short table of known ways for the built-ins.
- An ACP agent is an amux agent on every client, with the chat, asks, settings and lifecycle Claude and Codex
  have wherever the agent supports them, and visibly without them where it does not.
- Clients decide what to offer from typed capabilities and a descriptor the host sends, never by matching the
  agent's kind or name.

## The three layers

As for Claude and Codex ([Provider crates](PROVIDER_CRATES.md)), ACP is a protocol crate, a pure interpreter and a
host module, plus the registry that says which programs a host offers.

| Layer | Where | Holds |
|---|---|---|
| Protocol | [`acp-protocol`](../crates/acp-protocol/src/lib.rs) | Every ACP v1 message in both directions as types, with a tolerant decoder for production, a strict one for the recording checks, and encoders. A test generates every message from ACP's JSON schema, vendored in the crate's `schema/`, and holds the types to it. |
| Interpreter | [`interpret::acp`](../crates/interpret/src/acp/mod.rs) | What each message means and what to send: whether the agent speaks amux's version, opening, forking or reopening its session (with amux's tool server given as an MCP entry), items, asks, the queue, settings, the turn, sign-in. No clock, no IO. |
| Host | [`agent::acp`](../crates/agent/src/acp.rs), with the start in [`agent::provider`](../crates/agent/src/provider.rs) | Starting the program over stdio on every platform, `initialize`, and prompts with their attachments as content blocks. |
| Registry | [`wire::agents`](../crates/wire/src/agents.rs) (every provider amux knows: Claude, Codex and the built-ins, each with its id, kind, name, program and sign-in hint), [`settings::agents`](../crates/settings/src/agents.rs) (`[agents.<id>]`), [`node::agents`](../crates/node/src/agents.rs) (merging them and finding each command) | Which programs a host can run, by id, and which it offers: those whose command is found. |

On the wire an ACP agent is one kind, `KIND_ACP`, with its own envelope (`AcpItem`, `AcpSnapshot`, `AcpInput`,
`AcpAsk`, `AcpAnswer` in [`acp.proto`](../proto/amux/v1/acp.proto)). Which agent it is travels as a plain string, the
provider id (`antigravity`, `grok`, `my-agent`), in `CreateAgentRequest.provider`, the spec's `provider` and
every message that names a provider; a create names only the provider, since each provider runs as one kind
and the host runs every ACP agent as `KIND_ACP`. Claude and Codex have provider ids too (`claude`, `codex`), so no client keeps a
closed list of providers.

amux offers an agent no file-system and no terminal client capabilities, so the agent does its own I/O. It does
offer elicitation forms and links, which become asks, and Grok's own question request
(`_x.ai/ask_user_question`), which becomes a question ask.

What an agent presents in its reply as bytes it sent itself becomes an attachment at its place in the reply: an
image, audio or an embedded file ([Attachments](ATTACHMENTS.md#bytes-and-metadata)). A link stays words, a local
file's too: amux never reads a file the agent only names, which would get around the permission `attach_file` asks for. A call to amux's `attach_file` tool carries the attachment it made, as
Claude's does. What a tool call holds (an image a tool read, a file's contents) is what the tool saw, so it is never
an attachment, and a tool call's images stay hidden.

## Quirks by agent id

The interpreter assumes only what ACP says. Where a built-in agent does something the protocol leaves open,
`interpret::acp::quirks` returns a `Quirks` for that id, and each quirk names the recording that shows it, under
`crates/interpret/fixtures/acp/live/`. An agent a person adds gets the default, so it is driven by what it
advertises alone. The table of quirks is in [Interpreters](INTERPRETERS.md#acp-agents); what each built-in did in
every recorded scenario is the evidence behind it.

The rule for a new quirk: first check whether the behaviour can be read from what the agent advertises, or handled
generically without harm to other agents (a setting change's answer is authoritative; a thought level is found by
its option's category, not its id; `session/set_mode` is called only where the agent offers modes). Only what
cannot goes in the table, with its recording.

## Resumability

Whether an agent can continue a conversation in a new process is decided by what its own `initialize` says, not
by its id: `session/resume` where it offers it, else `session/load` (whose replay of the conversation is swallowed
until the load's answer, except in an agent continuing a chat from outside amux, whose history it is), else nothing. The answer is kept in the agent's capabilities on its snapshot
(`resumable`), from each process's own `initialize`, since it can change with the agent's version.

An agent that offers neither cannot be resumed at all, and amux never pretends it can:

- It never suspends, because the interpreter's `holds` reports its open session.
- When its process ends for any reason (it exits, it is killed, the machine restarts), the agent has ended for
  good. Its next process stops after `initialize`, opens no session, and exits saying the agent cannot reopen
  its conversation in a new process (`interpret::acp::UNRESUMABLE`).
- No client offers a resume: the composer reads `Ended · <agent> can't reopen this conversation` and takes no text.

Starting a fresh conversation in its place is never passed off as a resume, and a refused resume or load ends the
incarnation rather than falling back to a new session, so an agent's session never changes under it.

## Sign-in

An agent's own command signs a person in, and amux runs that command for them where it can be driven
(`Provider::signs_in` in [`wire::agents`](../crates/wire/src/agents.rs)): Antigravity's and Grok's, not OpenCode's,
which is a menu in a terminal. What amux knows of whether it worked comes from the agent:

- **At `initialize`**, where a built-in shows it (Grok lists the `cached_token` auth method only while signed in).
- **From a refused session**: a session refused `AUTH_REQUIRED` does not end the agent. It waits, idle and signed
  out, holding every prompt, and each prompt that arrives asks again with the very
  request that was refused, so a refused resume is asked again as a resume. The daemon's word that the program was
  signed in asks again too, so what waits needs no further prompt. Once the session opens, the prompts go in order.

The words a person sees for how to sign in, carried as the descriptor's `sign_in_hint`, are the agent's own where
an auth method's description names a command to run ("Run `opencode auth login` in the terminal"). Where none does
(Antigravity's "Log in with your Google account", Grok's "Cached token from ~/.grok/auth.json"), a built-in's hint in
the registry says what to run instead, each checked against the program's own help: "Run `grok login`." and
"Run `agy login`.". An agent a person added keeps its first
description. The host takes the
sign-in its agents meet as its word on that agent and republishes its entry when a conversation disagrees with
what the host last said, so New Agent marks the agent not signed in everywhere.

## The host's catalogue

A host tells clients what each agent offers (models, efforts, modes, commands) before anyone starts one, so New
Agent can offer pickers. For an ACP agent, asking must leave nothing behind in the agent's own history:

- The catalogue helper (`amux internal catalogue <id>`, in [`agent::catalogue`](../crates/agent/src/catalogue.rs))
  runs the agent's command and sends `initialize`. It learns the version, resumability, the prompt capabilities and
  the sign-in methods. Then it asks for the models the way the agent's quirks say leaves nothing behind
  (`ModelListing` in [`interpret::acp`](../crates/interpret/src/acp/mod.rs)): Grok lists its models and commands in
  `initialize`'s `_meta`; Antigravity and OpenCode list them only in a session, so the helper runs their own listing
  commands instead, `agy models` (a line per model and effort, `gemini-3.8-flash-low`, read back into the model and
  its efforts) and `opencode models` (a model id per line), and adds the modes amux knows each has: its permissions (`wire::permissions`) and how it plans (`planning` in
  [`interpret::acp`](../crates/interpret/src/acp/mod.rs)), marked on the catalogue's plan mode.
  The modes amux knows to be permissions are listed among the catalogue's permissions, and set with
  `SetPermission`; the rest, and every mode of an agent a person added, are modes, set with `SetMode`. Plan is
  never a permission. Antigravity holds plan in the one ACP mode that holds its permission, as Claude does: its
  catalogue lists a mode that does not plan (`default`, "Normal") beside `plan`, and while it plans the agent
  reports mode `plan` and the permission it goes back to, which that mode sets again; a permission chosen while
  planning leaves plan for it (`OfferedMode.holds_permission`). OpenCode's `build` and `plan` are both
  modes, and it has no permission amux can set.
- What the helper cannot list comes from the agent's most recent conversation on that host: each conversation
  publishes its catalogue, and [`node::offers`](../crates/node/src/offers.rs) keeps the newest (`Learned`). For an
  agent a person added that is everything; for the built-ins it is the commands Antigravity and OpenCode say only
  in a prompted session. The helper's listing stands over a conversation's: it is asked in the host's own folder
  and kept fresh, while a conversation's may be old or show what its project's own config adds. Before any
  conversation, New Agent offers no models for an agent a person added, and the agent starts on its own defaults.
- A model named at an agent's start, by a person or by an agent starting a subagent, is matched onto the values
  the copy lists before the agent starts (`name_acp_model` in [`node::delegation`](../crates/node/src/delegation.rs)):
  ignoring case, by value or display name, and in `agy models`' spelling of a model and effort together
  (`gemini-3.8-flash-low`). An ACP agent drops a config value it does not offer and runs on its default without a
  word, so a name that matches nothing is refused with the values it takes. A copy that lists no models passes the
  name through.
- The copy is served at once however old it is; one that is due is asked again in the background, and the host's
  entry is published again when the answer moves it.
- A person's model and effort picks are remembered per agent id (`new_agent.<id>`), as for Claude and Codex; a mode
  pick never is, since the default comes from the agent's own settings.

## Capabilities and descriptors

A client never matches on kind or provider to decide what to offer. Each host entry lists every provider it offers
as a `ProviderOnHost` with:

- a `ProviderDescriptor`: the name people see (the built-in's, or the `name` of a person's entry, else its id),
  the sign-in hint and the version;
- its `AgentCapabilities` there (`capabilities`): whether it stops one background job, is resumable (and so
  suspendable), takes a queued prompt into a running turn, takes images, passes slash commands it does
  not list, and forks.

Every Claude agent can do the same, as can every Codex agent, so the interpreter and the host fill the same values
([`wire::capabilities`](../crates/wire/src/capabilities.rs)).
For an ACP agent they come from its `initialize` and its quirks (`AgentCapabilities::acp`): send-now only for an
agent known to fold a prompt into its running turn (Antigravity), images from its prompt capabilities, files always
(to an agent that takes no embedded contents, a file goes named by its path for it to read), resumable from its
session capabilities, and never a job stop. A running agent's own snapshot carries its capabilities
too, which is what a client reads for that agent; until its first snapshot a client reads the host's.
`just client-kind-check` fails a client crate that decides by
kind outside the decode boundary.

Analytics name a built-in by its id and every agent a person added as `custom`, since an id is the person's own
words.

## Adding a built-in agent

1. **Record it.** Add the agent to the live lane's list in
   [`crates/qualification/tests/acp/mod.rs`](../crates/qualification/tests/acp/mod.rs) and record every scenario
   under the owner's sign-in: `just live acp <agent> all`. Write what it did in each scenario beside the others'
   and look for what it does that the protocol leaves open.
2. **Name it.** Add a `Provider` of kind `Acp` to `wire::agents::PROVIDERS`: its id, the name people see, the
   command and the arguments that make it serve ACP on its stdio, taken from what the agent's makers publish for ACP
   clients, and what a person runs to sign in. A built-in is offered only where its command is found, and amux never
   installs it.
3. **Read it.** Run its recordings through the interpreter with goldens (`crates/interpret/fixtures/acp/`, prefixed
   by the agent), add a quirk only for what step one showed that nothing advertised tells, and keep the test that
   replays every recording with nothing unrecognized passing.
4. **Count it.** Give it an analytics kind of its own in [`analytics`](../crates/analytics/src/event.rs) and map
   its id in [`node::telemetry`](../crates/node/src/telemetry.rs); otherwise it counts as `custom`.
5. **Show it.** Add it to the table in [the user guide](guide/use/other-agents.md). A client draws a
   built-in's own glyph only where its licence allows bundling it, else its name (see
   [the notice](../apps/icons/providers/NOTICE.txt), which `just icons` copies into each app).

## Testing

| What | Where |
|---|---|
| The protocol against the schema and the recordings | `acp-protocol`'s tests ([Provider crates](PROVIDER_CRATES.md#who-checks-what)) |
| The interpreter, recording by recording, and the rules no recording shows | `crates/interpret/tests/acp.rs`, `crates/interpret/fixtures/acp/` |
| A scripted agent built only from recorded shapes, with flags for an agent that cannot reopen a session, one signed out until a file exists, the three mid-turn behaviours and more | `fake-acp` in [`provider-fakes`](../crates/provider-fakes/src/acp.rs) |
| The agent process hosting it | `crates/agent/tests`, against `fake-acp` |
| Across hosts: created and driven from a paired host, its offers read there | `crates/net-harness/tests/spec_acp.rs` |
| The terminal app end to end: create from config, permissions, interrupt, queue, an agent that ends for good, sign-in | the `acp-*` terminal journeys ([Testing](TESTING.md#journeys)), on `journeys/topologies/terminal-acp.json`, whose host adds its agents in its own config |
| The real agents, scenario by scenario | `just live acp <agent> <scenario>` ([Testing](TESTING.md#lanes), qualification lane) |

## Decisions and what was rejected

| Decision | Rejected, and why |
|---|---|
| One kind, `KIND_ACP`, with one envelope; the agent is a string id | A kind per agent reusing ACP's types: the same switch in every client N times, and an agent a person adds could never have a kind, since proto enums are fixed at build time. This is not merging two providers' envelopes: it is one protocol. |
| The provider is a plain string id for every agent, Claude and Codex included | Keeping the provider enum and adding values: it cannot name an agent a person adds. |
| Clients read capabilities and a descriptor | Branching on kind in clients: new kinds fell through to "Claude" or "Codex" silently. |
| An agent that cannot reopen a conversation never suspends and its exit is final | Starting a fresh conversation and calling it a resume: that is still presenting a different conversation as the same one. |
| amux holds the queue for every agent; send-now only where the agent is known to steer | Sending concurrent `session/prompt`s: ACP does not define it, and the three built-ins do three different things with it. |
| The host's catalogue comes from `initialize`, a built-in's own listing command, then the last conversation | Opening a throwaway session to ask any agent: OpenCode keeps every session it opens as a stray "New session" in its own history, and none of the built-ins offers a way to delete one. Antigravity lists no session it was never prompted in, but writes a file of about 400 KB for each one that it never removes, even after `session/close`; asked every half hour, that is some 18 MB a day. |
| A hand-typed protocol crate checked against the vendored schema | The official `agent-client-protocol` crate: barred by the dependency policy, and not tolerant in the way amux decodes. |
| No file-system or terminal client capabilities | Running the agent's files and terminals through amux: more surface for no gain to a person now. |
| Built-ins curated in code, commands taken from the official ACP registry; a person's own in config | Installing agents from the registry at runtime: it downloads code, and its Antigravity entry runs a separate bundled binary rather than the `agy` people have. |
| Config `[agents.<id>]` with `name`, `command`, `args`, `env` | `[acp.<id>]`: it puts the protocol in front of people. |
| What an agent presents in its reply, as bytes it sent itself, is an attachment; what a tool saw is not | Attaching what tool calls carry: a read file or a screenshot a tool took is the agent's input, not something it shows a person, and every device would fill with them. Storing a local file a `resource_link` names: amux would read the file unasked into blobs the agent reads and every device is sent, around the permission `attach_file` asks for. |
| A titled choice in an agent's form (`oneOf` of constants) is offered by its titles, and the agent is answered with the constant | Leaving it to the client's form: it read such a field as typed text, and Antigravity took a typed title for no answer. |
