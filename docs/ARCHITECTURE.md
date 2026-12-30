# Architecture

*For developers who need the whole system in their head before changing any part of it.*

This page is the map. It states what amux has to get right, names the
pieces, and shows how data moves between them. Each subsystem has its own
page for depth: the [agent process](AGENT_PROCESS.md), the
[interpreters](INTERPRETERS.md), the [journal and store](JOURNAL_AND_STORE.md),
the [wire](WIRE.md), the [link protocol](PROTOCOL.md),
[attachments](ATTACHMENTS.md), [agent tools](AGENT_TOOLS.md), the
[supervisor](SUPERVISOR.md) and the [client](CLIENT.md).

## Problem and goals

amux runs coding agents of several kinds (Claude Code over its
stream-JSON interface, Codex over its app server, ACP agents) on one or
more machines, and shows them to clients that are equal
peers: the terminal client, the iPhone app, the Mac app, and clients
others write.
Machines pair with each other, update independently, crash independently,
and reach each other directly, over SSH or through a relay.

What the design holds itself to:

1. **A daemon crash or update never interrupts an agent's work.** An agent
   keeps working while a daemon comes back; only when none does may it stop,
   and then only at the end of a turn.
2. **Provider output is interpreted once, at the source,** into
   self-contained items any client can draw without knowing the provider.
3. **A client opens a chat with "the last N items"** and pages older
   history only if it needs it. There is no replay protocol.
4. **Every surface tolerates version skew by field discipline,** because
   paired machines, pinned agent processes and long-lived clients never
   update together; from 0.11.0 `just proto-compat` holds the protocol to it
   against the latest release ([the wire](WIRE.md#compatibility)).
5. **Lean on the operating system.** Files, file locks, sockets closing on
   process death and inodes surviving a binary swap do the work before any
   protocol does.
6. **Every client is an equal client,** and every behaviour is judged by
   how it reads from a phone that has just opened.

Out of scope: the few things Windows leaves out (listed
[below](#windows-as-a-stated-cost)), semantic search, the daemon scheduling
or chaining agents (coordination is the agents' own job, through their
tools, or the person's), and a provider's own terminal interface: every
agent is a chat.

## Vocabulary

| Word | Meaning | Not to be confused with |
|---|---|---|
| **installation** | One data directory and the one daemon that holds its lock. It hosts any number of profiles. | a profile |
| **profile** | A complete amux inside an installation: its own host id, key, trust store, agents and store. One per account, plus unbound ones. | a user account |
| **host** | A profile as other machines see it, named by its host id. The phone is a host too; it runs no agents. | a machine |
| **agent** | One provider session hosted by one agent process, with a UUID that is amux's own and survives resume and `/clear`. | the provider's session id |
| **incarnation** | One run of an agent's process, started from one `spec.<n>` file. Resume starts the next incarnation. | a restart of the same process |
| **fact** | The provider's own data: a stream-JSON event, an app-server notification, an ACP message. Never leaves the agent process. | item |
| **interpreter** | The per-kind state machine in the agent process: a fact, an input or a tick in; a journal step and effects out. Pure. | a parser |
| **item** | A keyed, self-contained unit of a transcript, sent in full every time it is revised. | a row, an event |
| **append** | A revision that only adds text to one field of an item: the single kind of delta. | a patch |
| **snapshot** | The interpreter's current agent state: a kind-neutral envelope (queue, phase, what it is working on) and a per-kind body. Replaced whole. | the inventory row |
| **key** | The provider-derived identity of an item (a tool call id, a message uuid, a Codex item id). Opaque; carries no order. | a row id |
| **revision** | A per-agent integer the owning daemon assigns at commit. Answers "what changed since?" for a replica following its origin. Clients never see one. | order |
| **order** | An item's transcript position, assigned when its key is first committed and never changed. Answers "where does this sit?"; history is paged by it. | revision |
| **own / replica** | Rows for agents this profile hosts (truth) against rows copied from a paired host (a cache). | — |
| **source** | What feeds an agent's rows into a store: its journal for an own agent, one subscription to the origin for a replica. | — |
| **sandbox** | A machine made for one piece of work, at a provider's or on a person's own computer. It runs an ordinary daemon and is an ordinary host to the devices that look after it. | Codex's own sandbox around a command |
| **blob** | Content-addressed bytes (hash, MIME type, size) in an agent's directory. An attachment references one and carries its role and name. | — |
| **view** | A pure function of the client model returning content values: rows, cards, the fleet. Clients compose views; the view library never draws. | a screen |

## The mental model

![Structured data only ever flows agent → journal → daemon → client. Blue marks files whose deletion the daemon owns.](figures/mental-model.svg)

Structured data moves one way. An agent process appends records to its
journal; the daemon ingests them into its profile's store and fans each
committed record out to the clients subscribed to that agent; a client
reduces the records into its model and draws views of it. Nothing flows
back along that path except inputs, which the daemon forwards to the agent
over its control socket and the interpreter answers with a verdict.

There are two reduce loops with one contract between them. The interpreter
reduces provider facts into records. The UI reduces records into a model.
The daemon between them stores and forwards records and never opens a
per-kind body.

![Per-kind knowledge lives at both ends, in the interpreter and in the thin agent layer of the model, and nowhere in between. Unification happens once, at views.](figures/per-kind-ends.svg)

The principles that follow from that picture:

- **The daemon interprets nothing.** Item and snapshot bodies are bytes to
  it. A report's record of its core walks those bytes by the schema only to
  empty them (`redaction`'s structure walker), never to read them.
- **Commit before fan-out.** A client never sees a revision the store
  cannot serve, so catching up and going live join at one point.
- **Full state per revision.** Items are complete every time they are sent,
  except live appends to one text field, so a late arrival never needs a
  replay protocol.
- **The interpreter states turns; the store keeps them.** A turn is one
  stretch of the provider's work. The interpreter writes it as a `Turn`
  record, the same shape for every kind, when it opens and again whole
  when it ends, and stamps each item it emits meanwhile. When the daemon
  marks an agent exited with a turn still open (its process was killed or
  gone before its interpreter could end it), the store ends that turn in
  the same write. A finished turn's record never changes: a second end is
  not applied, and a new item stamped with it is filed outside it. See
  [turns](JOURNAL_AND_STORE.md#turns).
- **Pure functions with recorded inputs.** The interpreter's step, the
  model's update and every view read nothing from the world: ids, time and
  randomness arrive as inputs. That is what makes every layer replayable
  from a [debug bundle](DEBUGGING.md).
- **Ask the operating system first.** Existence is a directory, liveness is
  a held file lock, "the peer went away" is end of file on a socket. A
  protocol earns its place only where the kernel has no answer.
- **A core is a function of its inputs.** The daemon, the relay, the agent
  process, the terminal process and the supervisor each decide everything in
  one `step`: a typed input in, typed outputs appended, with no lock, task or
  await inside. Sockets, codecs, timers and disk belong to a driver around
  the core, which decodes what arrives into inputs and carries out the
  outputs. What only produces a result, such as an fsync or a token refresh,
  is a job the driver runs and reports back as an input.
- **The properties are the protocol spec.** Every promise the protocol
  makes is written once, as a sentence and a predicate over a core's state,
  in [`models`](../crates/models/README.md). A checker explores the real
  cores against them under `just test`. The code is the only
  implementation of a rule; a test that restates a rule a property already
  holds is a second copy, and goes.
- **A seed reproduces a run.** Nothing in a core reads the clock, the
  network or a random source, so a run is decided by its inputs, and a
  simulated run's inputs are decided by its seed. A failure is reported as
  the seed that produced it, and that seed alone replays it.
- **An invariant violation produces a report, and a report replays.** The
  cheap invariants are checked inside `step` in production, and a violation
  emits a dump with the violation as its reason instead of carrying on. A
  report holds, for each stage, a record of a checkpoint and the inputs
  since that keeps what the stage concluded and none of what anybody wrote,
  so replaying it re-runs the stage with every property checked and stops
  at the step that broke one.

## Processes

On a desktop, four kinds of process run, each with one job:

| Process | Started as | Job |
|---|---|---|
| **supervisor** | `amux supervise`, by the login item or `amux server start` | Parent of the daemon: restarts it whenever it exits and, under `updates = "auto"`, installs releases. See [the supervisor](SUPERVISOR.md). |
| **daemon** | `amux daemon`, by the supervisor (or by a service manager on a host without one) | The installation: every profile runtime, their stores, network edges and client sockets. |
| **agent process** | `amux internal agent <dir>`, by the daemon, detached into its own process group | One agent: holds its directory's lock, runs the provider child and the interpreter, writes the journal. See [the agent process](AGENT_PROCESS.md). |
| **provider child** | by the agent process | `claude` speaking stream-JSON on stdio, `codex app-server` on stdio, or an ACP agent on stdio. |

One small helper runs on the provider's behalf, from the installed `amux`
binary: `amux internal mcp <dir>`, the tool server the provider launches for amux's
[agent tools](AGENT_TOOLS.md).

A computer that holds [sandboxes](SANDBOXES.md) has more, from the same binary. On
Linux a root service, `amux vmd`, holds their machines, each a Firecracker process.
On a Mac the daemon does, and each machine is an `amux internal machine <folder>`
of its own, which outlives it as an agent process does.

The cloud relay is the same binary run as `amux relay`. It is
not an installation: no profiles, no agents, no supervisor.

On the phone, the app hosts the daemon's profile runtime inside its own
process ([`app-embedded`](../crates/app-embedded/src/lib.rs)), one profile
per account. It runs no agents; to the machines it pairs with it is a host
like any other, with its own identity, trust and store of replica rows.

Clients never talk to agent processes, and agent processes never talk to
clients: the journal and the control socket are an agent's only interface.

### Each process is a core and its driver

The supervisor, the daemon, the agent process, the relay and [the process a
terminal runs in](TERMINALS.md#the-terminal-process) decide what they do in a
state-machine core, and everything else in them is the core's driver. Inside
the daemon, and the relay, a second kind of core decides one thing per peer:

| Process | Core | Driver | What the driver holds |
|---|---|---|---|
| daemon | [`daemon-core`](../crates/daemon-core/README.md), one per profile | [`node::driver`](../crates/node/src/driver/mod.rs) | the profile's sockets, links, channels and calls in flight, its timers and the jobs it runs |
| relay | [`relay-core`](../crates/relay-core/README.md) | [`node`'s relay server](../crates/node/src/edge/relay_server.rs) and its [forwarder](../crates/link-layer/src/link/forwarder.rs) | accepted links, the pair table and the hold buffer for senders not yet admitted |
| daemon, per peer | [`path-core`](../crates/path-core/README.md), one per peer of a profile | [`link_layer::link::paths`](../crates/link-layer/src/link/paths.rs) | the profile's one link socket, the probes in flight and the route each peer's packets take |
| agent process | [`agent-core`](../crates/agent-core/README.md) | [`agent`](../crates/agent/src/lib.rs) | the provider child, the control socket, the journal writer and the tool sockets |
| terminal process | [`terminal-core`](../crates/terminal-core/src/lib.rs) | [`terminal::host`](../crates/terminal/src/host.rs) | the shell and its pseudo-terminal, the views' and the daemon's connections |
| supervisor | [`supervisor-core`](../crates/supervisor-core/README.md) | [`node::supervisor`](../crates/node/src/supervisor/mod.rs) | the daemon child, its readiness pipe and exit, the release feed and the binaries on disk |

A driver turns what arrives (a socket's bytes, a process exiting, a timer
firing, a job finishing) into one typed input, steps the core with it, and
carries out the outputs the step appended: frames to write, timers to arm,
jobs to run, calls to answer. Each core but the terminal's, whose inputs are
a person's keys and screen, records every input it steps in a ring beside
its newest checkpoint ([`core-ring`](../crates/core-ring/src/lib.rs)), which
is what a dump carries and what a replay steps again.

On a desktop the daemon steps each profile's core on a thread of its own.
On the phone `PhoneApp` hosts the installation in process: a dedicated thread
waits on the installation's wake descriptor and steps its profiles' cores, while
the transport (links, channels, the client streams) runs on one thread of its
own beside them, and the app's core (`PhoneCore`, stepped through `app-driver`)
sits above them; nothing in the library calls into the app. Suspending
checkpoints every core so a kill after it loses nothing; a relaunch starts
every core from its store and files, as every start does. While the runtime
runs, the app's network watch
([`NetworkWatch.swift`](../apps/apple/Packages/AmuxCore/Sources/AmuxCore/NetworkWatch.swift),
the system's path monitor) tells it of every change to the phone's network;
the runtime binds each profile's link socket afresh and has every path
machine try its paths again, as a desktop daemon does when its interface
addresses change. See [embedding](EMBEDDED.md).

## Who dials the daemon

![Everyone who needs something from the daemon uses its amux protocol, the MCP server included; the agent process itself dials it only for a spawn, because its directory and journal are otherwise its whole interface. ctl.sock and the journal remain the daemon's way in to an agent. Both surfaces live by the same field discipline; the only difference is that ctl.sock has no version integer at all.](figures/who-dials-daemon.svg)

| Caller | Where | What it speaks |
|---|---|---|
| CLI, terminal client, Mac app and any [other client](guide/build/build-a-client.md) | the front door (`<root>/amux.sock`), then the profile's `profiles/<id>/sock` | `InstallationService` on the front door; on the profile socket the local services (`InventoryService`, `SessionService`, `DraftService`), the host services (`AgentService`, `HostService`, `ReviewService`, `FileService`) and `ProfileAdminService` |
| phone UI | in memory, through [`client::Client::in_memory`](../crates/client/src/lib.rs) and the phone's entry | the same services as the profile socket |
| paired daemon | a link stream, after a pinned mutual-TLS handshake | the host services, carried for its people and agents and answered only for this host's own agents, and `PeerService`, asking for itself |
| an agent's tool server, and its agent process for a spawn | `agents/<id>/tools.sock`, which the daemon listens on for that agent alone | the local and host services, without administration; the socket it arrived on is the caller's identity |

A client reads from the daemon it is attached to, which answers from its own
agents and its copies of other hosts', and addresses every act to the host
that owns what it acts on, by that host's id. The daemon answers a call
addressed to itself and carries any other, unread, over its link to the host
it names: one hop, since a link's server passes nothing on. A paired daemon
never calls a local service; it keeps its copy through the peer service.

The daemon dials in the other direction exactly once per agent: it connects
to `ctl.sock`, reads a Hello, ingests the journal whenever a Nudge arrives,
and writes inputs and stops. The agent dials the daemon only to make the
spawns its tool server asks it for, on its own `tools.sock`.

Every surface is protobuf, and none carries a version integer. From 0.11.0,
the release that gave them their present shape, the schemas change only by
adding; [the wire](WIRE.md) has the calls, the records and the rule.

## Inside the daemon

![Inside one daemon. The two handle types are the only per-agent and per-client state the daemon holds; both are rebuilt from disk and from reconnecting clients after a restart.](figures/inside-daemon.svg)

One daemon process is one installation ([`node::start`](../crates/node/src/daemon.rs)).
It holds the installation lock, the profiles directory, the generation file
and the front door, and hosts one
[`ProfileRuntime`](../crates/node/src/runtime.rs) per profile. A profile
runtime is a complete amux: one daemon core, which owns the profile's store
and decides everything the protocol promises (the registry, ingest,
subscriptions, replication, families and deliveries, presence and routes,
pairing and trust), and the driver around it. The driver's work falls in
three groups:

- **Edges** ([`node::edge`](../crates/node/src/edge/mod.rs)): the profile's
  local socket, its LAN listener, its links to paired hosts and to the
  relay, discovery, the pairing streams and the account binding. The asks and invitations, the exchange and the trust store are the
  profile's core's
  ([`daemon_core::pairing`](../crates/daemon-core/src/pairing/mod.rs),
  [`daemon_core::trust`](../crates/daemon-core/src/trust.rs)).
- **Agent hosting**: the agent registry (spawn, stop, resume, delete,
  rename), one handle per agent, and journal ingest into the store.
- **Serving** ([`node::serve`](../crates/node/src/serve.rs), and the
  profile's core in [`daemon-core`](../crates/daemon-core/src/serve.rs)
  through its [driver](../crates/node/src/driver/mod.rs)): subscriptions, history
  pages, the inventory, messaging between agents, blob reads, and the two
  outboxes (deliveries to parents, and pushes).

What a service decides beyond the core (reviews, changed files, the file
browser, starting an agent, attachments, drafts, usage) is a function in its
own module of `node` that takes a
[`Host`](../crates/node/src/handle.rs): the core to ask, the store to read,
where the files are, the time and an id source. It speaks `amux.v1`'s types
and finishes without a tokio runtime, so a test calls the function the
daemon calls over a core it steps itself
([`without_a_runtime.rs`](../crates/node/tests/without_a_runtime.rs)). The
tonic services in `node::api` settle the caller, call it and turn its error
into a status. Signing in, and offering a paired device one's account, are
written the same way over the account service
([`AccountService`](../crates/node/src/account_service.rs)), which a test
answers for ([`signing_in.rs`](../crates/node/tests/signing_in.rs)).

### The two handles

The daemon holds exactly two kinds of per-thing state, and persists
neither.

**The agent handle** (`AgentHandle` in
[`runtime.rs`](../crates/node/src/runtime.rs)) exists for every agent whose
process is live. It holds the agent's directory, the write half of the
control connection, the inputs and dumps waiting for the agent's answer on
that connection, the last Hello, and the agent's process, pinned
(`os::process::ProcessRef`: the one this daemon started, or the one that
answered the dial), so a kill never reaches a process that took its pid
since. A write that overruns its patience closes the connection outright,
read half too, and the watcher dials again. One watcher task per
handle dials `ctl.sock` and feeds the core what it reads: the Hello, each
Nudge, the connection ending. The core ingests the journal on a Nudge, and
when the connection ends the driver tells it whether the process is gone
(its lock is free: the core ingests the remainder and marks the row exited)
or the connection merely dropped (dial again). The ingest cursor itself
lives on the agent's store row, committed in the same transaction as the
rows it produced.

**The call queue** (in [`driver/calls.rs`](../crates/node/src/driver/calls.rs))
exists for every open call the core is answering, a Subscribe stream among
them. The core cannot hold a response stream, so the driver holds it under
a call id and the core's answers land in its queue. The core takes a
stream's opening read in the step that registers it and appends each live
answer in the step that commits the row it carries. A queue holds a bounded
number of live answers; a stream that falls further behind is reported to
the core as lagged, told so, and reads the store again at once: a chat with
a fresh tail, a fleet with a fresh listing. The store is never a buffer for
a live stream.

After a restart both are rebuilt: agent handles from the directories on
disk and the store's rows, call queues from clients reconnecting. The core
starts from the store (which holds its paired hosts and drafts too), the
settings and the generation; its newest checkpoint, at the head of its input ring beside
the store, is what a dump and a replay start from.

## The agent directory is the contract

Everything the daemon and an agent process agree on is a path under
`profiles/<profile_id>/agents/<agent_id>/`. The names live in
[`agent-dir`](../crates/agent-dir/src/lib.rs), the one crate both sides
link for the contract; neither links the other.

```text
agents/<agent_id>/            the agent's UUID; ours, never the provider's
  spec.1, spec.2 …            one AgentSpec per incarnation, written by the daemon before that spawn, never rewritten
  lock                        held by the agent process for its life; the kernel releases it on death; holds its pid
  ctl.sock                    the agent listens; the daemon is its only client
  tools.sock                  the daemon listens; the agent's tool server and, for a spawn, the agent process are its only clients
  agent.log, agent.log.1      the agent process's stderr, and the part before its last move (1 MiB each)
  journal/0000000000          length-prefixed protobuf steps; the file name is the global offset of its first byte
  journal/0001048576          the next segment (1 MiB by default)
  blobs/<sha256>              bytes the agent references, and what it offers as an encoded Catalogue the snapshot names, each named by its hash
  review/objects/             a person's review's snapshots of the working tree, as git objects kept out of the repository
  review/indexes/<commit>     a git index of each snapshot the review keeps, which the diff command a sent review names reads
  private/                    the agent's own state; the daemon never reads it
    facts/                    the ring of recent provider facts and interpreter checkpoints
    provider-session          the provider's session or thread id, so a resume continues it
    provider.log, .1          the provider child's stderr, capped as agent.log is
    agent.sock                the agent listens; its tool server asks it here, for a child or for something that takes a key
```

A Unix socket's path must be short, and a socket under a deep root is often
too long: an agent's most of all, but the front door and a profile's `sock`
as well. Then a socket is bound and dialled through a link to its folder
(the root, `profiles/<profile_id>`, `agents/<agent_id>` or its `private/`)
under `$TMPDIR/amux-<uid>/`, named by a hash of the folder. The daemon
removes an agent's with the agent's directory.

| Path | Created by | Written by | Read by | Deleted by |
|---|---|---|---|---|
| the directory, `spec.<n>` | daemon | daemon, one file per incarnation | agent at start | daemon, on delete, a parent's delete, or retention; never on exit, because resume uses the directory again |
| `lock` | daemon | the agent, its pid, as it takes the lock; emptied as it lets go | held by the agent; the daemon try-locks it to probe liveness; `agent_dir::lock_holder` reads the pid of a holder, believed only when that process also serves `private/agent.sock` | with the directory |
| `ctl.sock` | agent | — | the daemon dials it | agent, at exit |
| `tools.sock` | daemon | — | the agent's tool server; the agent process, for a spawn | daemon, when the agent exits; bound again at resume |
| `journal/*` | agent | agent | daemon, from its cursor | daemon: segments wholly below a cursor that has reached the drive, keeping the newest two for debug bundles |
| `blobs/*` | agent or daemon | the agent for what the model attaches and for its catalogue, before the step whose snapshot names it; the daemon for what a person attaches; temp file then rename, so two writers are safe | the provider by path; the daemon to serve `GetBlob` | with the directory |
| `private/*` | agent | agent | agent, and its part of a debug bundle | with the directory |
| `review/*` | daemon | daemon | git, with the store as an alternate object directory: the daemon, and the agent running the command its sent review names | daemon: with the directory, and when the review is started over; never in a debug bundle |

### Everything else on disk

This is the one complete listing; other pages link here rather than keep
their own copies.

```text
~/.config/amux/config.toml    the installation config ($XDG_CONFIG_HOME/amux; on Windows %APPDATA%\amux
                              unless XDG_CONFIG_HOME is set; --config or AMUX_CONFIG name another)
~/.amux/bin/amux              the installed binary; an update stages amux.staged and keeps amux.prev beside it,
                              and the signed manifest that named the release as amux.manifest
                              (amux.exe.staged and amux.exe.prev on Windows); amux.rejected (amux.exe.rejected
                              on Windows) records a version rolled back so auto-update does not reinstall it
~/.amux/bin/amux-browser-host Unix only: tiny wrapper script browsers run as their native messaging host,
                              exec'ing `amux internal browser`
~/.amux/bin/amux-launch.exe   Windows only: the windowless launcher the login item runs, updated with amux
~/.amux/bin/amux.exe.old.<n>  Windows only: a build or launcher (amux-launch.exe.old.<n>) moved aside while a
                              process still ran it, each under a name of its own; swept once nothing does
~/Library/LaunchAgents/sh.amux.supervise.plist
                              the login item `start_at_login` writes on macOS; ~/.config/systemd/user/amux.service
                              on Linux, and the HKCU Run value amux (amux-<hash> for another root) on Windows
$TMPDIR/amux-<uid>/<hash>, <hash>.d
                              Unix only: short addresses for sockets whose paths are too long (see above)

<root>/                       the config's `root`; default ~/.local/share/amux ($XDG_DATA_HOME/amux; on Windows
                              %LOCALAPPDATA%\amux unless XDG_DATA_HOME is set)
  amux.sock                   the front door; on Windows a file naming the pipe the daemon listens on
  installation.lock           one daemon per installation; holds the daemon's pid, readable while it is held
  installation_id             what usage analytics count an install by; minted at the first start that sends them
  generation                  boot id, clean-shutdown flag and a counter a replica compares
  onboarding.json             the onboarding steps a person confirmed or skipped, and whether a paired
                              device made the first agent
  supervisor.lock             one supervisor per installation; holds the supervisor's pid, which `amux status` reads
  supervisor.sock             how the CLI reaches a running supervisor (`amux update`, `amux server stop`)
  supervisor.stopped          a stop that found no supervisor to tell where the install has one; a supervisor
                              the launcher restarts stops on it, any other start removes it
  daemon.log, daemon.log.1    the daemon's log, 8 MiB each; AMUX_LOG names another file
  daemon-startup.log          what a daemon `amux server start` ran without a supervisor said before its log
                              opened; made afresh at each such start
  supervisor.log, .1          the supervisor's log, when amux runs under one, capped the same
  reports/                    dumps, core reports and crashes, the newest 20 kept; .dump-* is one being written
  crashes/                    panics of amux's own, at most 10, until the next daemon start makes reports of them
  sandboxes/                  a Mac's own sandboxes: their settings, image, copies and machines. A Linux
                              computer's are root's, in /var/lib/amuxvm
  worktrees/<repository>/<agent name>/
                              the git worktrees amux makes for new agents; removed with
                              their last agent
  tui/                        per-key files persisted by the terminal client's `Effect::Keep` (appearance,
                              composer preferences, new-agent state), shared by every terminal on this install
  profiles/<profile_id>/      one per profile; its id is its host id; built under a dotted name
    profile                   what it is called and when it was made
    device.key                this profile's key; it never leaves the machine
    account                   the account binding and its credential, when bound
    relay-token               the week-long relay token the account service issued, so a launch dials at once
    sock                      the client socket, owner-only
    link.sock                 where `amux internal ssh-link` hands in a peer's link over SSH (not on Windows)
    store.sqlite              agents, items, paired hosts, drafts, recent directories, deliveries,
                              notifications; written only by this profile's core
    shared.sqlite             what the person's devices share: sign-ins, sandbox provider keys,
                              files; its values are nowhere else on disk, and never in a report
    core-ring/                the core's newest checkpoint and the inputs since, for dumps and replay
    tickets/                  TLS session tickets this profile's server issued, so a peer resumes
    client-tickets/           tickets other hosts and the relay gave this profile's dials
    client-tokens/            address-validation tokens other hosts gave this profile's dials
    lan_port                  the port this profile last listened on, so peers find it there again
    checked_in                when this profile last sent its daily usage event
    providers/<provider>      the newest copy of what each provider offers (models, modes)
    agents/<agent_id>/        as above
    terminals/<id>/           per-terminal directory (`spec`, `lock`, `sock`); terminals outlive the daemon
    replicas/<host_id>/agents/<agent_id>/blobs/<sha256>
                              bytes fetched for a peer's agent, deleted with its rows
```

Unpairing a host removes the tickets and tokens it gave, beside its store
row. A dump interrupted by a crash leaves a `.dump-*` folder under
`reports/` and an unredacted `.dump-*` store copy beside `store.sqlite`; the
daemon removes both at start.

Everything under `<root>` is its user's alone. The root, `reports/`, each
profile and its `agents/` are owner-only (mode 0700; on Windows a protected
DACL granting the user, SYSTEM and Administrators alone, which what is made
inside inherits), made so as each is created, and so are the files that
hold a secret, wherever they are made; a profile's device key and its
folder are made so again each time the key is loaded. Each start warns
when the root's volume is a poor home for one: on Windows, anything but a
local NTFS or ReFS drive. A file written whole
(`generation`, a spec, the device key, the account) goes through one
durable write in [`os::fs`](../crates/os/src/fs/mod.rs): a temporary file
beside it, flushed, put in place atomically, then the folder flushed; a
write that fails leaves no temporary file. A removal something else still
holds, such as an agent's folder a shell works in or a log a person
follows, is left with a warning for the next pass (the next start's sweep,
the next listing of profiles), never a failed start or a failed
`amux profile rm`. Paths amux stores, shows or sends (the root and
everything under it, pinned and recent folders, a checkout's root) are
canonical in the form people and programs take, never Windows' verbatim
`\\?\C:\…`; a pinned folder typed verbatim is kept plain. SQLite,
which opens its files without std, is handed the store's path in its
long form (`os::fs::long_form`: verbatim only when it is too long for a
plain one), so a deep root's store still opens.

The phone app keeps the same `<root>` layout in its container, under
`Application Support/installation/`, with no supervisor, worktrees or
terminal client; its log is `runtime.log`, capped at 8 MiB like the
daemon's. Beside it, `Application Support/accounts.json` records which
account is selected and, for each account, the host and attention counts
it last listed and the entitlement the account service last gave, which the
app draws from before the cloud answers. The Appearance and
Share Usage settings are in the app's UserDefaults.

The relay keeps its config in the one TOML file `--config` names (see
[Cloud](CLOUD.md)). Its `state_dir`, which defaults to systemd's
`$STATE_DIRECTORY`, holds `tickets/` and `reports/`, the newest 20 kept. It
logs to standard error, for journald.

The journal, ingest, the store's schema, durability and retention are on
[the journal and store](JOURNAL_AND_STORE.md) page. What happens inside the
agent process, its lifecycle, how it is stopped and the terminal socket are on
[the agent process](AGENT_PROCESS.md) page.

### An agent outlives its daemon

An agent process is started detached, in its own process group and with no
pipe to the daemon (on Windows also out of the daemon's job, with a hidden
console of its own), so neither the daemon's exit nor its terminal reaches
it. End of file on `ctl.sock` is the only way it learns the daemon went, and
it starts a grace timer (`agent.grace_secs`, five minutes by default). A
daemon that dials in cancels it. If none does, the agent drains: it
finishes the running turn, writes a final boundary item saying it lost its
daemon, and exits. An ask left open with nobody to answer it gets the drain
deadline (`agent.drain_secs`) and then exits as "orphaned while waiting for
you". Whichever daemon starts next ingests the journal remainder and shows
the agent exited with one-step resume.

A resume writes the next `spec.<n>` from the current configuration, with
the model, permission, mode and effort the agent last ran with (from its
newest snapshot) rather than the ones it was created with. The extra
arguments a person gave Claude are carried as given, a `--model` or
`--effort` of their own included, and the settings are kept apart from
them; the agent process gives Claude the settings as its own flags after
the person's, so where a setting is known it is the one that counts. The resume
starts the directory again with the same agent id, so family edges and
replicas keep pointing at the same thing. There is no automatic resume.

## One startup path

There is no "started by an update" or "recovering from a crash" mode.
[`node::start`](../crates/node/src/daemon.rs) runs the same steps every
time:

1. Take the installation lock.
2. Read `generation`. If the boot id changed and the last run did not shut
   down cleanly, bump the counter. Rewrite the file with this boot's id and
   the clean flag cleared, durably, before anything is served.
3. List the profiles directory. For each profile, open its store (creating
   it when there is none), then look at every
   `agents/<id>/` without writing: try the lock, dial the live ones, read
   their Hello.
4. **Activate.** Under a supervisor this is one exchange on the pipe it
   handed down: write `prepared`, wait for `go`. Without a supervisor, go
   at once. Everything before this point is read-only apart from the
   generation file and opening the store, which creates it or runs the
   migrations it lacks. Migrations only add, so the previous binary still
   reads the store, which is what makes rolling back to it safe. A
   migration that fails is undone: the error names the file, which is left
   as it was, and the daemon does not start.
5. Finish the sweep: resume ingest from each stored cursor, and mark
   exited, with the cause "while amux was stopped", every agent whose
   process is gone. A directory no row lists is removed; one something
   still holds (a shell working in it, a log open as `Get-Content -Wait`
   holds it on Windows) is left for the next start's sweep, with a
   warning, and never stops this one.
6. Refuse to start if another daemon answers on the front door. Otherwise
   bring each profile into service: its client socket, its network edge,
   its outboxes, which first run only once every own journal has been read
   to its end. An installation with no profile gets one named `default`.
7. Bind the front door.

Crash recovery, a daemon update and a reboot after power loss all run this
code. A clean shutdown (`Daemon::shutdown`) stops serving and every store
writer, flushes each store to the drive, and sets the clean flag as its very
last write; the agents keep running and wait out their grace for the next
daemon. It first waits for an agent process it has only just started to say
Hello, since the next daemon finds its agents by the locks they hold.

## Remote hosts and the cloud

Each profile holds one link to each host it trusts: one QUIC connection,
pinned at pairing, carrying a control stream and plain application
streams. Its handshake is the authority for every call on it, whichever way
its packets go: direct on the local network or across the internet, through
the relay over UDP or TLS on TCP, over SSH (`amux internal ssh-link` joining the SSH
session to the profile's `link.sock`), or through another paired daemon.
Every path, byte streams included, is on the profile's one dual-stack link socket
([`link/socket.rs`](../crates/link-layer/src/link/socket.rs)), which sits under
quinn: quinn sends to a stand-in address per peer, and the socket puts each
packet on that peer's carrying path, behind a header naming the other end
when a forwarder carries it; byte-stream paths frame the same packets. Who
each stand-in stands for and where each packet goes are decided in
[`socket-core`](../crates/socket-core/README.md), with no I/O. Which
path carries a link is the path machine's decision
([`path-core`](../crates/path-core/README.md), one per peer): it probes the
candidates, moves the link to a better path that answers, keeps the relay's
ready while the link is direct, and lets a paid account punch through
routers to an address the relay observed. A link moved between paths keeps
its streams. Pairing, the handshake, paths, routing and the forwarding rule
are on [the link protocol](PROTOCOL.md) page.

A launch costs one round trip to a host it has linked to before. The
profile keeps a TLS session ticket and an address-validation token from
each host and from the relay, and its relay token, so its first flight
resumes every remembered host's link on every candidate path at once with
the Hello and the inventory and session subscriptions sent as 0-RTT data;
the relay holds that flight's packets until it has admitted the sender's
own link.

**Paired daemons are replicas of each other.** A daemon follows each trusted
host's inventory, keeps replica rows for the agents it lists, and for each
of those agents holds one subscription to the origin: a tail when it holds
nothing, or what came after its revision cursor. What arrives is absorbed
into the local store before it is broadcast to local subscribers, all of it
decided in the daemon core
([`daemon_core::sources`](../crates/daemon-core/src/sources.rs)) while its
driver only carries the streams. So every client, including the terminal on
the same machine, reads through its own local runtime: the calls on the
local socket and on a peer link are one vocabulary. Untrusting a host drops its replicas and ends its followers;
nothing else drops one.

The remembered agents' subscriptions are opened in the same flight as the
inventory's, before it has caught up, so a fleet reconciles in one round
trip rather than two. A revision cursor is only meaningful under the
generation it was taken under: a host that came back from an unclean reboot
mints the same numbers again for different content. So every session stream
opens by naming the origin's generation, a source stores it on the block
and names it when it resumes, and an origin answers a cursor of another
generation with a fresh tail that replaces everything held, which the open
chats see as a Reset.
The reset happens on each replica's own stream, whichever of the two
catch-ups lands first; the inventory's only records the new generation.

**The relay** is the same binary run as `amux relay`
([`crates/amux/src/relay.rs`](../crates/amux/src/relay.rs)). A signed-in
profile keeps one cloud link to it, over QUIC with a TLS-over-TCP fallback,
authenticated by a week-long token from the account service that the
profile keeps across launches and renews hourly. Hosts of
one account hold links of their own through it, and the relay forwards their
packets, which it cannot read, per pair of hosts. A link whose account has no
subscription carries presence and control messages only: the relay forwards
nothing to or from it. Which pairs it forwards is the relay core's decision
([`relay-core`](../crates/relay-core/src/lib.rs)), one state machine for
every account; its driver
([`link/forwarder.rs`](../crates/link-layer/src/link/forwarder.rs)) moves the
packets. Every daemon forwards the same way for its own paired hosts, and a
link admitted by a pinned key has no tier to check: the
[forwarder](../crates/link-layer/src/link/forwarder.rs) and its core are the same
code on a daemon, with every link's tier none. The account service is a separate
deployment; [the phone and amux.sh](CLOUD.md) describes what the app asks of
it.

**Push notifications** come from an outbox the daemon core drains
([`notifications.rs`](../crates/daemon-core/src/notifications.rs)), handing
each push to a sender in [`node::outbox`](../crates/node/src/outbox.rs) as a
job. Each interpreter projects what its agent wants of the person into a small
kind-neutral notice on the snapshot's status, and in the transaction that
raises one, ingest writes a notifications row with a due time a short delay
away. The row is replaced or deleted unsent if the notice moves on first, or
when the agent exits or is deleted, and a top-level agent's process dying
raises its own. Only an ask pushes from a family member: a member blocked or
dead is its parent's to hear of. A drain hands due rows to a `PushSender` with
the paired hosts that want notifications. Holding and sending a notice
interprets nothing. The daemon never talks to a push service or holds a device
token: `HttpSender` seals the notice to each recipient's key and posts the
sealed copies to the account service with the profile's own session token, so
neither that service nor the platform's can read it. A host says it wants
notifications on its own inventory entry, which only hosts paired with it read
([the protocol](PROTOCOL.md#chapter-3-presence)).

### Windows, as a stated cost

A Windows machine is a host like a Mac or a Linux one: it installs, starts
with no window, starts at login, updates and rolls back, keeps its agents
through a daemon's crash or update, contains what they start, pairs and
links with other hosts and phones, and is held to the same tests, which run
on Windows in CI ([holding a test back on
Windows](TESTING.md#holding-a-test-back-on-windows)). This is the whole list
of what differs.

**Left out by choice**, each a module or test gated whole and saying so:

- **The browser extension's native host.**
- **SSH with a Windows machine at the far end.** A Windows host dials out
  over SSH with the system's `ssh.exe`, but binds no `link.sock`, so a host
  it adds or links with over SSH runs macOS or Linux, and one Windows adds
  has to let `ssh` in without a question.
- **Arm64 releases.** Arm64 is built and tested, and only x64 ships;
  Windows on Arm runs it emulated. `install.ps1` installs that one there, and
  the app does while its channel has none for Arm.
- **The terminal client.** It is not built for Windows: `amux` with no
  command and `amux attach` say so and exit non-zero, and every other
  command works as it does elsewhere
  ([the terminal client](TERMINAL.md#not-on-windows)); the terminal client
  on a Mac or Linux machine, and the phone apps, reach a Windows host like
  any other.

**Windows' own costs:**

- **No exec.** A daemon's restart for an experiment and a supervisor's own
  update start a successor and exit, so the process id changes
  (`os::process::EXEC_KEEPS_PID`).
- **Agents end at logoff**, as they do when a launchd or systemd user
  session ends: Windows ends every process in the session. The next start
  shows them exited, with one-step resume.
- **The firewall.** Devices nearby reach amux only through an inbound rule,
  which needs an administrator's approval once (`amux setup firewall`,
  `node::firewall`). Without it amux reaches them by dialling out and
  through the relay, and `amux status` says so. Windows asks the person
  about a program that binds a port by number and that no rule is for, as
  amux first starts and nobody knows why. So until one lets amux in, a
  profile's socket is on a port the system picks, which Windows doesn't ask
  about, and mDNS, whose port is 5353, waits (`firewall::may_listen`). The
  daemon looks again every five seconds. The app offers the rule where a
  nearby device matters.
- **The root** belongs on a local NTFS or ReFS volume; the daemon warns at
  start on any other.
- **One hidden console per agent:** one `conhost.exe` each.

**How the primitives differ.** Each is one API in
[`os`](../crates/os/src/lib.rs) or in one of the few other homes platform
code may live in, so callers write no `cfg`:

- **Consoles.** `amux.exe` is a console program, and a console program
  started without a console is given a visible one, so nothing amux starts
  in the background is started that way (`DETACHED_PROCESS` is used
  nowhere). The supervisor, the daemon and each agent start
  (`os::process::background`) with `CREATE_NO_WINDOW`, a console with no
  window, which everything they start shares, so `git`, `claude` and
  `codex` need no flags; with `CREATE_NEW_PROCESS_GROUP`, so a Ctrl+C in the
  starting console misses them; and with `CREATE_BREAKAWAY_FROM_JOB`, so a
  terminal's or an SSH session's job ending never ends them (a job that
  forbids it keeps the process, which the starter logs). Each agent has a
  console of its own, so closing a terminal that started a daemon by hand
  ends none of them. The start names every handle the child inherits
  (`PROC_THREAD_ATTRIBUTE_HANDLE_LIST`), and every `amux` first makes its
  own standard handles uninheritable (`os::process::harden_start`), so a
  pipe a desktop app hands `amux server start` reaches nothing it leaves
  running.
- **The agent's job.** An agent's first act is to put itself in a Job
  Object of its own (`os::process::Family::contain_self`), which kills on
  close and allows no breakaway. Its provider, the provider's tool server
  and shells, and git are born inside it and end with it however the agent
  ends, and the agent's kill ends the job's other members. Breakaway is
  refused because Git Bash asks for it on every command whenever a job
  allows it, which would contain nothing; the cost is that a build daemon a
  tool starts (buck2d, Gradle) ends with its agent on Windows, where on
  Unix one that starts a session of its own outlives it. The daemon holds
  each agent by its process handle, from the spawn or from the control
  socket's peer (`os::process::ProcessRef`), and kills with
  `TerminateProcess`, never by pid.
- **The polite stop.** No console control event is sent: most programs
  take Ctrl+Break as "exit now", a `.cmd` shim's `cmd.exe` answers it with
  "Terminate batch job (Y/N)?", and one aimed at anything but a live group
  leader reaches every process on the console. Claude, Codex and ACP agents
  end when their input closes, which is the ask; after the deadline the
  job's members are killed
  ([the agent process](AGENT_PROCESS.md#one-decision-one-way-out)).
- **Local sockets.** `ctl.sock`, `tools.sock`, `agent.sock`,
  the profile socket, the front door and `supervisor.sock`
  are named pipes. Each bind makes a fresh pipe and writes its name into
  the file at the socket's path, because a pipe lives on while any
  connection to it is open and a successor could not take its name
  ([`agent_dir::local_socket`](../crates/agent-dir/src/local_socket/mod.rs)).
  The pipe namespace is shared by every user, where a Unix socket sits in a
  private folder, so: a pipe's name is `\\.\pipe\amux-` and 128 random
  bits, which nobody can take first; it is created owned by its user,
  admitting that user alone and local clients only; and a client opens only
  a name of exactly that form, whatever the file says (never another host's
  pipe or a device), then refuses a pipe its own user doesn't own. The
  owner, not the serving process's token, is what's checked, so a client
  accepts an elevated daemon of the same user. The name file is read on a
  blocking thread within the connect's deadline, at most 256 bytes of it. A
  server keeps four instances listening, and a client finding them all
  busy, or the file naming a pipe that has gone, tries again with the file
  read afresh until a deadline (two seconds unless the caller chooses).
  Shutting down a pipe's write half does nothing, so a connection is ended
  by closing it (`LocalStream::close`, or a `Closer` for a split one).
- **Locks.** A Windows lock is mandatory over the bytes it covers, so
  `os::lock::FileLock` locks one byte far past a file's data, and the pid
  that the agent's `lock`, `installation.lock` and `supervisor.lock` hold
  stays readable while they are held.
- **Signals.** There are none: `amux server stop` asks the supervisor over
  `supervisor.sock`, as it does everywhere, and the supervisor stops its
  daemon by closing the activation pipe. What the OS sends instead (Ctrl+C,
  the console closing, logoff, shutdown) reaches the supervisor and the
  daemon through `os::signal::terminated`, and each shuts down cleanly
  before the OS ends it.
- **Login and restart.** The login item is a value under the `Run` key,
  which Windows starts in the person's session, in no job that ends what it
  starts. It runs `amux-launch.exe`, built with no console, which starts
  `amux supervise` with no window and starts it again when it dies, as
  launchd's `KeepAlive` and systemd's `Restart=` do; it knows only the pipe
  the line holds ([the launcher](SUPERVISOR.md#the-launcher-windows)).
  Keep-awake is `SetThreadExecutionState`.
- **Updates.** A running executable cannot be deleted or renamed over, and
  agents and tool servers keep the image they started from, so an update
  renames each retired binary aside to a fresh `amux.exe.old.<n>`, and a
  later sweep deletes it once nothing runs it
  ([binaries in use](SUPERVISOR.md#binaries-in-use-windows)).
- **Finding programs.** A provider is found by `PATHEXT` as well as by
  name, npm's `claude.cmd` shim included, on the `PATH` a newly logged-on
  process would see (`os::paths::current_path`, which adds the user's and
  the system's `Path` from the registry), so a tool installed after the
  daemon started is found without a restart. A `.cmd` runs through
  `cmd.exe`, which carries no line break, so behind one Claude's settings,
  tool configuration and system prompt go by file
  ([provider children](AGENT_PROCESS.md#provider-children)).
- **Files.** Owner-only is a protected DACL; a removal something still
  holds waits for the next sweep; and paths are stored without the
  verbatim `\\?\` prefix ([everything else on disk](#everything-else-on-disk)).

## The crate map

![The wire crate is the only thing every side shares. interpret reads provider events on the agent side, one module per kind; the UI lib never links a store.](figures/crate-layers.svg)

Every workspace member, grouped by layer. The figure draws the agent with
its provider hosts inside it, beside the two protocol crates that type
every message a provider sends or is sent.

**Shared values** — no dependencies on other layers.

| Crate | What it is |
|---|---|
| [`wire`](../crates/wire/src/lib.rs) | Committed protobuf types for every boundary: the journal's records, the agent spec and control frames, and every service: the local, host and peer services, pairing, profile administration and the installation. Sources in `proto/` (the public contract) and `crates/wire/proto/` (the dump schema only amux reads). The services and tonic sit behind its `grpc` feature, so crates that only speak the messages take no tokio from `wire`. |
| [`attachments`](../crates/attachments/src/lib.rs) | Attachments as positioned text, and the `<amux-attachment>` element the model sees. |
| [`preview`](../crates/preview/src/lib.rs) | The one line that stands for a reply or a step. The interpreter writes it onto the agent's record for its fleet row, and the views name a chat's steps with the same words. |
| [`settings`](../crates/settings/src/lib.rs) | Installation, profile and UI settings, and where their files live. |
| [`redaction`](../crates/redaction/src/lib.rs) | The structural redactor for free text and JSON in reports, logs and captures. |
| [`log-file`](../crates/log-file/src/lib.rs) | The capped log file every process writes, rotated to one `.1`, and the tail a dump reads. |
| [`os`](../crates/os/src/lib.rs) | The operating-system primitives several crates share, each one API with an implementation per OS, so callers write no `cfg`: starting a process in the background (no window, detached, breaking away from the starter's job), handle hygiene at start, an agent's `Family` (a Job Object on Windows; process groups, the tether and the census on Unix), a `ProcessRef` that a reused pid can't fool, handing files to a successor, `signal::terminated` (the OS asking a process to stop, a session's end included), blocking work and short programs that a future hands to tokio inside a runtime and does on its own thread outside one (`task::aside`, `process::finished`), the user's own PATH an uninstall takes amux's folder off (`paths::remove_from_user_path`), the system's version and the computer's name (`system::version`, `system::computer_name`), the calls a thread is in as offsets into the program (`stack::calls`), the wake descriptor an app's run loop watches (`wake::Descriptor`), and the smaller facts a caller would otherwise write `cfg` for: the signal mask a launcher left (`process::unblock_signals`), reaping what an exec'd image inherits (`process::reap_inherited`), a pipe as async streams, a file's identity and execute bit, signing a changed program again and clearing a download's quarantine (macOS), a path from the bytes a program printed, and the login shell. Its `testing` feature adds what only tests use: in-process stop events and `testing::faults`, the filesystem faults a test injects. Depends only on `libc` and `windows-sys`, plus tokio behind its `async` feature, and builds for every target, iOS and Android too. Agent-dir, agent, node, amux, analytics, app-embedded, installer, log-file, git-facts, settings, tui, the launcher and test crates may depend on it; no core, nor wire, interpret, the UI library or client. Desktop-platform conditionals (`cfg(unix)`, `cfg(windows)`, a desktop `target_os`, `libc::`, `windows_sys::`) live only here and in the few other homes named for platform code, which `just platform-check` holds ([holding a test back on Windows](TESTING.md#holding-a-test-back-on-windows)). |
| [`tls`](../crates/tls/src/lib.rs) | The cryptography amux's connections use: the one key exchange a link between hosts or to the relay offers (X25519 with ML-KEM-768), and the HTTPS client for servers amux does not run. |
| [`release`](../crates/release/src/lib.rs) | A release channel's signed manifest: signing, verification and the build a host installs, shared by the daemon, the installer and the release tool; the keys a build trusts and the target it was built for; and the version stamp in a built binary, with re-stamping a copy ([`version_stamp`](../crates/release/src/version_stamp.rs)). |
| [`exe-resource`](../crates/exe-resource/src/lib.rs) | What each Windows program amux ships is linked with besides its code: the application manifest (`asInvoker`, Windows 10 and 11, long paths, UTF-8, and the system's newer dialogs for a program with windows) and VERSIONINFO with its crate's version, written as a `.res` file the linker takes. The programs' build scripts call it under Cargo and its binary runs as Buck2's resource step (`windows_resource` in `build/rust.bzl`), so both builds embed the same bytes; it also reads them back out of a built program, for the test that checks they are there. |
| [`installer`](../crates/installer/src/lib.rs) | What every client calls first: finds amux at the front door, downloads the channel's build and checks it against the signed manifest when it is missing, and starts it. Does not link the daemon. |
| [`highlight`](../crates/highlight/src/lib.rs) | Zero-dependency, pure-Rust, line-stateful syntax highlighting across 35 languages: code and its language in, byte-range spans tagged with a kind of token out, which each client maps to its own palette. Runs synchronously with zero startup cost. The same token stream extracts a file's definitions across 25 code and schema languages, from which a diff says where a hunk sits and what a change touches. The view layer colours chat code and edit cards through it, and the agent's host a review's diffs. See [highlighting](HIGHLIGHTING.md). |
| [`analytics`](../crates/analytics/src/lib.rs) | The usage events a device may send, typed so nothing but enums, numbers and ids fits; the per-profile handle and the installation's uploader. See [what amux sends](guide/understand/what-amux-sends.md). |

**The agent side** — everything that reads a provider.

| Crate | What it is |
|---|---|
| [`agent-dir`](../crates/agent-dir/src/lib.rs) | The directory contract: names, the lock, local sockets, control-socket framing and the clock both sides' deadlines run on. |
| [`journal`](../crates/journal/src/lib.rs) | Append-only journal segments: writer, reader and reclaiming. |
| [`interpret`](../crates/interpret/src/lib.rs) | The per-kind interpreters (`claude`, `codex`, `acp`), their shared core, the agent's record, the structure walker a report's core record is written with, and the golden harness. See [interpreters](INTERPRETERS.md). |
| [`agent`](../crates/agent/src/lib.rs) | The agent process (`amux internal agent <dir>`) and the tool server (`amux internal mcp <dir>`), with Claude's host in a module of its own, [`claude`](../crates/agent/src/claude.rs) (launch settings and session files). Claude, Codex's app server and ACP agents all speak over the child's stdio. |
| [`git-facts`](../crates/git-facts/src/lib.rs) | An agent folder's branch, base branch, change totals and changed files, and the commits a branch holds alone, read by running git under one pinned configuration; shared by the agent process and the daemon. Also git as the person set it up, for what is done to a repository, and the commit a new branch starts from, fetched ([workspaces](WORKSPACES.md)); a repository's file names, what Git ignores and a search of its text ([files](FILES.md)), and a review's snapshots of a working tree, kept in a store outside the repository, with the comparisons between them ([reviews](REVIEWS.md)). |
| [`claude-protocol`](../crates/claude-protocol/src/lib.rs) | Claude Code's stream-JSON events as types, with a tolerant decoder. See [provider crates](PROVIDER_CRATES.md). |
| [`codex-protocol`](../crates/codex-protocol/src/lib.rs) | Codex's app-server messages as types, with a tolerant decoder. |
| [`acp-protocol`](../crates/acp-protocol/src/lib.rs) | The Agent Client Protocol's messages as types, with a tolerant decoder, checked against ACP's own schema. |

**The daemon.**

| Crate | What it is |
|---|---|
| [`store`](../crates/store/src/lib.rs) | The profile store: one SQLite file per profile holding own and replica rows, commit and absorb, retention decisions. |
| [`link-layer`](../crates/link-layer/src/lib.rs) | How a host reaches its peers: the link socket and its paths, carriers, the link runtime, the channel pool, the forwarder, tickets and early data, routing, discovery, the pairing exchange, the device identity and connection tokens. It drives the forwarding and path cores and reaches the profile's core through a trait `node` implements, so it knows no profile or agent, and a change to `node` above it rebuilds neither it nor its tests. It speaks to the profile's core in that core's own types (its inputs, link, host and channel ids, payloads and pairing trust), so it depends on `daemon-core`, and through it the `store` and `journal` crates are in its graph, though it uses neither: a change to any of the three rebuilds it. |
| [`node`](../crates/node/README.md) | The daemon around the cores: installation, profile runtimes and their core threads, agent processes, edges and links, the relay server, debug bundles and the supervisor; its README lists the policy it still owns, its tasks and its locks. |

**The state-machine cores** — each decides everything in one `step` over
typed inputs and outputs, with no runtime, socket or lock in its graph.

| Crate | What it is |
|---|---|
| [`daemon-core`](../crates/daemon-core/README.md) | The daemon as one function of its state and an input; it owns the profile store. |
| [`relay-core`](../crates/relay-core/README.md) | The relay's admission and forwarding decisions, naming hosts and links as the daemon core does. |
| [`path-core`](../crates/path-core/README.md) | Which path one link's packets take: candidates, probes, the carrying path, and which paths the account's plan allows. |
| [`socket-core`](../crates/socket-core/README.md) | Who the link socket's stand-ins stand for, where each peer's packets go, and where a dial's first flight goes again; the time is an input. |
| [`agent-core`](../crates/agent-core/README.md) | The agent process around its interpreter: incarnation, timers, queue and the open ask. |
| [`core-ring`](../crates/core-ring/src/lib.rs) | The bounded ring of a core's inputs since its last checkpoint, in segments beside their checkpoints; the agent process's facts ring is one. |
| [`supervisor-core`](../crates/supervisor-core/README.md) | The supervisor's update decisions: which binary to fetch, start, set aside, go with or roll back to. |
| [`terminal-core`](../crates/terminal-core/src/lib.rs) | One terminal: the emulator, the commands its shell marks, what each view is sent and who has the size, and when a close ends the shell. See [terminals](TERMINALS.md). |
| [`workspace-core`](../crates/workspace-core/README.md) | The workspace lifecycle: when a workspace is made and removed, and when a member may launch. Composed into `daemon-core`. |
| [`sandbox-core`](../crates/sandbox-core/README.md) | Every decision about sandboxes: what a device does next for one, when one sleeps, and what a provider is and says, as data. |
| [`sandbox-providers`](../crates/sandbox-providers/README.md) | The accounts and computers sandboxes run on, each behind one trait. |
| [`sandbox-guest`](../crates/sandbox-guest/README.md) | What runs only inside a sandbox and needs nothing of its daemon: the machine's disk, repository, files, sign-ins, programs and memory. |
| [`vm-core`](../crates/vm-core/README.md) | A computer's virtual machines for sandboxes: the next step for one, whatever went wrong before, and whether another fits. |
| [`vmd`](../crates/vmd/README.md) | The service that holds those machines, root's on Linux (`amux vmd`) and the daemon's own on a Mac, and turning it on and off. See [sandboxes on your own computer](SANDBOX_COMPUTERS.md) and [on a Mac](MAC_SANDBOXES.md). |
| [`vm-devices`](../crates/vm-devices/README.md) | What a virtual machine on a Mac has in place of hardware, without the Mac: disks, sockets, memory given back, and what is saved. |
| [`mac-vm`](../crates/mac-vm/README.md) | Runs one Linux virtual machine on a Mac and puts it to sleep, `amux internal machine`. |
| [`vm-net`](../crates/vm-net/README.md) | The network of such a machine, from inside it. |
| [`shared-values`](../crates/shared-values/README.md) | The named values a person's devices share, merging them, and the file they are kept in. |
| [`secret-core`](../crates/secret-core/README.md) | What an agent may use a person's key for: which calls an answer covers and when that ends, what a web request does, and hiding a key in what comes back. |
| [`secret-lock`](../crates/secret-lock/README.md) | The lock on the keys a person saves for their agents, and handing what opens them to another of their devices. |
| [`sign-ins`](../crates/sign-ins/README.md) | What a sandbox may have of a program's sign-in: reading it, when it is renewed, and where it goes in the sandbox. |
| [`sandbox-fakes`](../crates/sandbox-fakes/README.md) | A pretend provider whose machines are real daemons in folders, and a pretend computer for `vmd` to hold such machines on, for tests. |

**The UI library** — reaches the daemon only through `client`.

| Crate | What it is |
|---|---|
| [`client`](../crates/client/src/lib.rs) | The client library every client calls its node through: the generated stubs over the profile socket, or in memory on the phone. |
| [`ui-state`](../crates/ui-state/src/lib.rs) | The pure session and fleet model clients reduce their streams into, with the thin per-kind layer that decodes snapshot bodies, and the plain values the views and the phone bridge share ([`model.rs`](../crates/ui-state/src/model.rs)), from which the Swift mirrors are generated. |
| [`ui-format`](../crates/ui-format/src/lib.rs) | Feature-free formatting values shared across clients: markdown, code tokens, patch hunks, changed-word ranges, file links, terminal cells, message segments, draft runs, in-file search and code scopes. No highlighter, so it builds without a C compiler. |
| [`ui-code`](../crates/ui-code/src/lib.rs) | The colouring of those code values, for the code each client draws itself: a chat's fenced blocks and an edit card's hunks, through `highlight`. Linked by the clients that draw code, not by the browser extension. |
| [`app-core`](../crates/app-core/src/lib.rs) | What all four apps decide, as plain state stepped by inputs, with nothing in it that waits: chats, fleet, asks, reviews, files, previews, terminals, devices, settings, setup and usage. |
| [`app-desk`](../crates/app-desk/src/lib.rs) | The desktop app's core: window, sidebar, tabs, navigation history, menus and keyboard shortcuts over `app-core`. |
| [`app-phone`](../crates/app-phone/src/lib.rs) | The iPhone and Android apps' core: tabs, navigation stacks, sheets and back handling over `app-core`. |
| [`app-term`](../crates/app-term/src/lib.rs) | The terminal client's core over `app-core`. |
| [`app-driver`](../crates/app-driver/src/lib.rs) | Runs an app's core against a daemon: carries the calls it asks for through `client`, posts what comes back, and holds the core: on the one thread that draws it, for a client in Rust, or shared between a native app's main thread and the thread that steps it. |

**Clients and binaries.**

| Crate | What it is |
|---|---|
| [`tui`](../crates/tui/src/lib.rs) | The terminal client: the fleet and the chat, drawn from `app-term`. Built for Unix alone. See [the terminal client](TERMINAL.md). |
| [`amux`](../crates/amux/src/main.rs) | The one binary: CLI verbs, the terminal client (not on Windows), the daemon, the supervisor, the relay, and the hidden subcommands agents run. On Windows the launcher ships beside it. |
| [`launch`](../crates/launch/src/main.rs) | `amux-launch`, the program Windows' login item runs, built with no console: it starts the `amux` beside it with its own arguments and no window, and starts it again when the line dies. It shares only the lineage's pipe and two environment variables with amux, so a launcher of one release works with any release's amux ([the launcher](SUPERVISOR.md#the-launcher-windows)), and links `os` alone. |
| [`gui`](../crates/gui/src/lib.rs) | A small toolkit for windows drawn by us: describing a screen, layout, text in any script, fields to write in, selecting, input, and the list of what to paint. It knows nothing of amux, of any system or of the clock; `window.rs` and `paint.rs` are its boundary with a system. `cpu.rs` draws without a window, and `seen.rs`, `steps.rs` and `film.rs` say what is on screen, do what a script says and tell frames apart, for `look` and the unseen app. |
| [`guard-apple`](../crates/guard-apple/src/lib.rs) | What a Mac and an iPhone lock a person's secrets with: a key in the Secure Enclave, used once they showed that it is them. [Secrets](SECRETS.md#how-a-device-guards-its-copy) says how it is used. |
| [`gui-apple`](../crates/gui-apple/src/lib.rs) | What the Mac and the iPhone draw a frame with: Metal, letters by Core Text, and the system's fonts for what the app's have no sign for. |
| [`gui-mac`](../crates/gui-mac/src/lib.rs) | `gui`'s boundary on the Mac: windows drawn through `gui-apple`, and the keys, input methods, menus, clipboard, VoiceOver and web pages that come with them. Built for the Mac alone. `scripts/buck2 run //crates/gui-mac:sample` opens one to try by hand. |
| [`gui-ios`](../crates/gui-ios/src/lib.rs) | `gui`'s boundary on the iPhone: a page in a `UIView` of an app's, drawn through `gui-apple`, with its touches, the keyboard's coming and going, menus and VoiceOver, and the app's own native views where the page has room for them. Built for the iPhone alone; [the iPhone app](IOS.md#pages-drawn-by-the-toolkit) says how it is shown. |
| [`gui-android`](../crates/gui-android/src/lib.rs) | `gui`'s boundary on Android: a page in a view of an app's, packed for Kotlin to draw on its `Canvas`, with the system's fonts, touches, menus and TalkBack. Built for Android alone; its other half is [`apps/android/drawn`](../apps/android/drawn/src/main/kotlin/sh/amux/drawn/PageView.kt). |
| [`gui-windows`](../crates/gui-windows/src/lib.rs) | The same boundary on Windows: windows drawn with Direct3D and DirectWrite, and the keys, input methods, menus, clipboard, Narrator and web pages that come with them. Built for Windows alone. |
| [`page-proxy`](../crates/page-proxy/src/lib.rs) | What the desktop app's web pages send every request through, on the Mac and on Windows: names under `localhost` go to the device the page is of, and nothing reaches a server on this one from a page that may not. |
| [`desk-ui`](../crates/desk-ui/src/lib.rs) | The desktop app's screens over `gui`: functions from what `app-desk` shows to a description. `theme.rs` has its colours, type, spacing and corners, and `controls.rs` everything that is pressed, switched or opened. |
| [`ui-parts`](../crates/ui-parts/src/lib.rs) | What the desktop app and the phones draw alike over `gui`: prose, code, patches, pictures, icons and tiles, and a chat's rows with their words. The sizes and colours are given to it as a `Look`, and `shades.rs` has the colours both have. |
| [`phone-ui`](../crates/phone-ui/src/lib.rs) | A phone app's pages over `gui`, inside the app's own frame: functions from what `app-phone` shows to a description, as an iPhone or an Android phone has it. `look.rs` has the colours, type and spacing of both, and `fields.rs` says which fields the system draws on a page. |
| [`desk-app`](../crates/desk-app/src/lib.rs) | The desktop app: `app-desk`'s core, `desk-ui`'s screens and the system's windows on one thread, and what the core asks of the system carried out. `src/mac.rs` and `src/windows.rs` have what differs. See [the desktop app](DESKTOP_UI.md). |
| [`app-values`](../crates/app-values/src/lib.rs) | UniFFI value definitions shared across Swift and Kotlin (config, lifecycle, account requests and terminal helpers), plus re-exported scaffolding for `app-phone`, so tests and Android's storybook read its values without linking the runtime. |
| [`app-embedded`](../crates/app-embedded/src/lib.rs) | The daemon's profile runtime hosted in the phone's process. |
| [`app-bridge`](../crates/app-bridge/src/lib.rs) | The UniFFI bridge over `PhoneApp`, `ReadFile`, the embedded runtime, and the apps' stateless helpers ([embedding](EMBEDDED.md), [the cloud page](CLOUD.md)). Generates Swift bindings for iOS and Kotlin bindings for Android/JVM directly via [`uniffi-bindgen`](../crates/uniffi-bindgen/src/main.rs). |

**Verification and tools** — never linked by production code.

| Crate | What it is |
|---|---|
| [`app-test`](../crates/app-test/src/lib.rs) | Deterministic test driver (`TestApp`) and in-memory disk for stepping any `app-core` app (`DeskCore`, `PhoneCore`, `TermCore`) without a runtime or clock. |
| [`app-world`](../crates/app-world/src/lib.rs) | Whole devices in memory (`World`, `Machine`) running real daemon and agent cores over a seeded network so apps attach and run end-to-end deterministically. |
| [`desk-stories`](../crates/desk-stories/src/lib.rs) | Named screens made by `DeskCore` against `app-world`, each handed over live, for `look` and for `desk-ui`'s check over every screen. |
| [`look`](../crates/look/src/main.rs) | `just look STORY`: draws a desktop screen from `desk-ui`, or with `--iphone` or `--android` a phone's page from `phone-ui`, to a picture without a window, says what is on it, and presses or plays it. `--list` names the stories. |
| [`phone-stories`](../crates/phone-stories/src/lib.rs) | Named screens made by `PhoneCore` against `app-world`: written to files for the iPhone's and the Android shell's tests, or handed over live, for `look` and for `phone-ui`'s check over every page. |
| [`patience`](../crates/patience/src/lib.rs) | Waiting in tests: one deadline, one way to fail, and what was last seen. Every test crate waits through it; the harness builds its stream and cursor waits on it. |
| [`net-harness`](../crates/net-harness/src/lib.rs) | The many-daemons harness: topologies of production runtimes in one process, faults, observations and the served door, with the many-daemon specifications as its tests. The harness alone, so a test that only needs a net to talk to links no client and no model. See [testnet](TESTNET.md). |
| [`simnet`](../crates/simnet/src/lib.rs) | The simulated net: a topology's daemon and agent cores as values in one process, one schedule per seed, under the harness's verbs, with the stories that run on either net. |
| [`testnet`](../crates/testnet/src/lib.rs) | The `testnet` command: `serve`, the control verbs that drive a served net from a shell, and the client journeys. Above the harness, because it links the terminal client and its renderer. |
| [`provider-fakes`](../crates/provider-fakes/src/lib.rs) | Scripted stand-ins for the Claude and Codex binaries, playing authored scripts or recordings. |
| [`provider-script`](../crates/provider-script/src/lib.rs) | The script a fake plays, as types: below the fakes, so the models, which only write scripts, are not rebuilt when a fake's engine changes. |
| [`test-chats`](../crates/test-chats/src/lib.rs) | The chats the benchmarks play into every client: seeded, realistic turns, their JSON form, and the script a fake provider plays them from. |
| [`chat-bench`](../crates/chat-bench/src/main.rs) | The chat benchmarks of the terminal client and the daemon's wire: the benchmark chats played into a served net and measured through the client. See [performance](PERFORMANCE.md). |
| [`qualification`](../crates/qualification/src/lib.rs) | Environment-dependent checks: live providers and performance baselines on enrolled machines, and the probes (`claude-probe`, `codex-probe`) that record the live lane's provider traffic and join it to the corpora beside the interpreter goldens. |
| [`models`](../crates/models/README.md) | The protocol's promises as properties, explored by a checker over the real code. |
| [`replay-support`](../crates/replay-support/src/lib.rs) | `just repro`: replays a report's records (each agent's as a made-up stream, the daemon core's, each chat's), an installation's own rings, or a relay's or supervisor's report, with the protocol's properties and the checks judged at every step. `just crash`: reads a crash report by function and line, with the symbols its release published. |
| [`fake-website`](../crates/fake-website/src/lib.rs) | A made-up website that speaks HTTPS on this machine, and how an agent in another process finds it. |
| [`fake-amux`](../crates/fake-amux/src/main.rs) | A stand-in `amux` binary running the real supervisor over a scripted daemon. |
| [`shot`](../crates/shot/README.md) | Deterministic PNG renderings of the terminal client's named states, and its storybook of whole screens. |
| [`xtask`](../crates/xtask/src/main.rs) | Developer tasks: protobuf codegen and releases. |
| [`ios-tools`](../crates/ios-tools/src/main.rs) | The phone's developer tools: iOS verification. |
| [`source-tree`](../crates/source-tree/src/lib.rs) | Where a crate's files in the checkout are when its tests and developer tools read them at run time, under Cargo and Buck2 alike. |
| [`dev-only`](../third-party/rust/dev-only/Cargo.toml) | The third-party crates the workspace uses only in tests, listed as ordinary dependencies so Buck2's generated third-party build has them. Nothing links it. |

## The dependency policy

`just dependency-policy` runs
[`scripts/check-dependency-policy.py`](../scripts/check-dependency-policy.py)
in CI over `cargo metadata`. It enforces architectural boundaries (rather than
mirroring every crate's `Cargo.toml` edge list):

1. **Production never depends on test support.** `app-test`, `app-world`,
   `desk-stories`, `phone-stories`, `patience`,
   `net-harness`, `simnet`, `testnet`, `qualification`, `provider-fakes`,
   `provider-script`, `fake-amux`, `fake-website`, `shot`, `look`, `models`, `replay-support`,
   `test-chats` and `chat-bench` may be depended on only by each other.
2. **The UI never reaches the daemon or a provider.** `client`, `ui-state`,
   `ui-format`, `ui-code`, `app-core`, `app-desk`, `app-phone`, `app-term`,
   `app-driver`, `app-values` and `tui` may not reach `node`, `store`,
   `interpret`, `agent`, `acp-protocol`, `claude-protocol` or `codex-protocol`,
   directly or through any chain of dependencies.
3. **A core reaches no runtime.** Each state-machine core's edges stay
   within its listed set, an upper bound rather than an exact list, so a
   core takes in its machines one at a time. No core, and not the ring
   they record into, links tokio, itself or through a crate it is built
   from: the same policy follows each core's crates with the features the
   core asks of them, and third-party crates through the lockfile.
4. **Protocol crates stay pure.** `acp-protocol`, `claude-protocol` and
   `codex-protocol` may depend only on `serde` and `serde_json`.
5. **Raw OS FFI crates stay in platform homes.** Only `os` and approved
   platform-home crates may depend directly on `libc` or `windows-sys`. `just
   cores-check` adds what a dependency graph cannot say: none of their
   sources holds a lock, spawns a task or awaits.
5. **Every dependency comes from crates.io, but rustls.** The sources
   table in `deny.toml` holds it, and CI checks it: rustls may come from git
   only from the fork that carries the patch below, at whatever commit the
   lockfile pins.

The allowed sets encode the layering above:

| Crate | May depend on | Why |
|---|---|---|
| `wire`, `os`, `release`, `highlight`, `acp-protocol`, `claude-protocol`, `codex-protocol`, `exe-resource` | nothing in the workspace | leaves everything else builds on; the protocol crates are types and take in no process, socket or async code; `highlight` is one engine for every client's code; `exe-resource` writes the manifest and version information each Windows program is linked with, run by the build scripts and Buck2's resource step alike |
| `analytics` | `os`, `tls` | the system's version every request carries |
| `log-file` | `os` | moves standard error onto the log, and opens it owner-only |
| `git-facts` | `agent-dir`, `os`, `workspace-core` | the clock a fetch is waited for on, where a new branch starts and how long that waits, git run to its end inside a runtime or out of one, its scratch folders made owner-only and removed patiently, and a checkout's root in the one canonical path form, never Windows' verbatim one |
| `journal`, `store`, `attachments`, `redaction` | `wire` | |
| `settings` | `os`, `wire` | names each experiment's version by the wire's entry for it; the home folder from `os`, and the root in its one canonical path form |
| `agent-dir` | `os`, `wire` | `os` on Windows alone: the pipe name file's patient rename, and the user's SID a pipe is owned by |
| `preview` | `attachments`, `wire` | |
| `core-ring` | `journal`, `os`, `wire` | a core's input ring, in segments named as the journal's are; `os` only for how long a step's thread ran, which it judges a step's budget by: its drivers hand it the durable write (`os::fs::write_durably`) its checkpoints are put in place with, since a core touches no drive; it also holds what more than one core names the same way (a host, a link, where a candidate address came from), so the link cores share them with the daemon's core without depending on it |
| `interpret` | `acp-protocol`, `attachments`, `claude-protocol`, `codex-protocol`, `core-ring`, `preview`, `redaction`, `secret-core`, `wire` | the pure step, `secret-core` for what an agent asked its person to allow, the checks every kind's steps meet, the agent's record built from its facts ring, and the walker that writes a protocol message as its structure alone |
| `daemon-core` | at most `attachments`, `core-ring`, `journal`, `store`, `wire`, `workspace-core` | holds the store, reads journals, records its inputs, and composes the workspace core |
| `relay-core` | at most `core-ring`, `wire` | names hosts and links and reports dumps as the daemon core does, through the ring's crate, which holds what the cores share, so a change to the daemon's core does not rebuild it |
| `path-core` | at most `core-ring`, `wire` | names links and reports dumps the same way, and takes the forwarding refusal from the message types |
| `socket-core` | at most `path-core` | names links and paths as the path machine does |
| `agent-core` | at most `core-ring`, `interpret`, `journal`, `wire` | wraps the interpreter |
| `supervisor-core` | at most `core-ring`, `release` | reads release manifests and version stamps, and shares the cores' step budget and dump reasons from the ring's crate |
| `terminal-core` | at most `ghostty-vt`, `wire` | the emulator is part of its state; it names no host or link and has no dump |
| `workspace-core` | nothing in the workspace | the daemon core composes it and runs it inside its own step, so it needs no budget or dump reason of its own |
| `sandbox-core` | nothing in the workspace | `node` asks it what a device does next for a sandbox, and the apps what a sandbox's trouble means |
| `sandbox-providers` | `sandbox-core`, `wire` | a provider is asked in its terms, and knows nothing of chats; `wire` for a person's own computer, which is asked as any paired device is |
| `vm-core` | nothing in the workspace | what is next for a machine follows from what is seen of it |
| `vmd` | `agent-dir`, `installer`, `os`, `release`, `tls`, `vm-core`, `vm-devices`, `wire` | it runs as root, so it links nothing of agents, accounts or links; `release` for telling whether a newer amux handed to it is one, and `installer` for fetching the one a Mac's machines get |
| `shared-values` | nothing in the workspace | the list is the daemon's to keep, and never in what a report copies |
| `secret-core` | at most `wire` | the request it judges is the one kept on an agent's row, and read there by whoever allows it |
| `secret-lock` | nothing in the workspace | `client` locks and opens secrets with it for every app and command, and no daemon ever does |
| `sign-ins` | `wire` | it reads the one form a shared sign-in has; the helper that signs a program in, the sandbox and the daemon all read sign-ins by it |
| `sandbox-guest` | `agent-dir`, `git-facts`, `os`, `sandbox-core`, `sign-ins`, `wire`, `workspace-core` | the daemon runs it when it is a sandbox; `git-facts` and `workspace-core` for checking a repository out as a worktree starts, and finding what no remote has |
| `agent` | `acp-protocol`, `agent-core`, `agent-dir`, `attachments`, `claude-protocol`, `codex-protocol`, `core-ring`, `git-facts`, `interpret`, `journal`, `log-file`, `os`, `secret-core`, `sign-ins`, `terminal`, `tls`, `wire` | the agent core's driver with each provider's host inside it, what makes the web requests and runs the commands that take a person's key, and the only production crate that reads a provider |
| `link-layer` | `agent-dir`, `analytics`, `core-ring`, `os`, `path-core`, `relay-core`, `socket-core`, `tls`, `wire` | the driver of the relay and path cores and everything a link is made of; no settings or agent in its graph, and never `node`: what it asks of the profile's core is a trait the daemon implements, and where its dumps go is given to it. `daemon-core` for the types it speaks to that core in, which brings `store` and `journal` into its graph unused |
| `node` | `agent-dir`, `analytics`, `attachments`, `core-ring`, `daemon-core`, `git-facts`, `highlight`, `installer`, `journal`, `link-layer`, `log-file`, `os`, `redaction`, `release`, `sandbox-core`, `sandbox-guest`, `sandbox-providers`, `secret-core`, `settings`, `shared-values`, `sign-ins`, `store`, `supervisor-core`, `tls`, `vm-core`, `wire` | the driver of the daemon and supervisor cores, over the links `link-layer` runs; reaches agents only through the directory contract, never the `agent` or `interpret` crates, so the phone hosts a runtime with no interpreter or provider-protocol crates in its graph (only the cross-boundary provider types and Codex permission preset table in `wire`); `highlight` to colour a review's files and name each changed file's language by the rule the clients colour it by; `installer` for fetching a release, so the supervisor's update downloads and checks a build as a client's first install does |
| `client` | `agent-dir`, `secret-lock`, `wire` | the local socket and the clock come from the contract crate |
| `ui-state` → `wire`; `ui-format` → `attachments`, `preview`, `wire`; `ui-code` → `highlight`, `ui-format` | | the shared model and formatting library; `ui-format` stays free of highlighting and session/fleet state so clients that draw no code (such as the browser extension) do not pull them in; each client that draws code colours what it parses out of a chat through `ui-code` |
| `app-core` → at most `attachments`, `highlight`, `sandbox-core`, `ui-code`, `ui-format`, `ui-state`, `vm-core`, `wire`; `app-desk`, `app-phone`, `app-term` → at most `app-core`; `app-driver` → `app-core`, `client`, `os`, `wire` | | what all four apps decide, held to the cores' rule (no async runtime or locks); and the driver that waits on daemon calls for them, which may link the async runtime |
| `tui` | `app-core`, `app-driver`, `app-term`, `attachments`, `client`, `os`, `settings`, `ui-code`, `ui-format`, `ui-state`, `wire` | `os` for the home folder a path is shown from; its own OS calls (opening a link, the terminal's raw input) live in `src/platform.rs`; built for Unix alone |
| `gui` | nothing in the workspace | the toolkit; one with a system, an async runtime or amux in it could not be tested on made-up screens |
| `page-proxy` | nothing in the workspace | what keeps a page to its device, the same on every system |
| `guard-apple` | `app-driver` | the Secure Enclave for the Mac's app and the iPhone's; what is locked with it, `app-driver` says |
| `gui-apple` | `gui` | the painter the Mac and the iPhone share, which knows a Metal layer and no window |
| `gui-android` | `gui` | a page in an Android view; what is shown in it is the caller's |
| `gui-mac` | `gui`, `gui-apple`, `page-proxy` | the Mac's windows; what is shown in them is the caller's |
| `gui-ios` | `gui`, `gui-apple` | a page in a view on the iPhone; what is shown in it is the caller's |
| `gui-windows` | `gui`, `page-proxy` | Windows' windows; what is shown in them is the caller's |
| `ui-parts` | `app-core`, `gui`, `ui-code`, `ui-format`, `ui-state`, `wire` | what the desktop and the phones draw alike |
| `desk-ui` | `app-core`, `app-desk`, `gui`, `ui-format`, `ui-parts`, `ui-state`, `wire` | the desktop screens, described from the core's values |
| `phone-ui` | `app-core`, `app-phone`, `gui`, `ui-format`, `ui-parts`, `ui-state`, `wire` | the phone's pages, described from the core's values |
| `desk-app` | `app-core`, `app-desk`, `app-driver`, `attachments`, `client`, `desk-ui`, `exe-resource`, `guard-apple` (Mac only), `gui`, `gui-mac` (Mac only), `gui-windows` (Windows only), `installer`, `os`, `wire` | the app; it attaches to a daemon and never holds one, so nothing of `node` is in it |
| `app-values` | `app-core`, `app-phone`, `ui-format`, `ui-state`, `wire` | UniFFI value definitions shared across Swift and Kotlin; it carries the phone core's values too, so a storybook draws them without a runtime |
| `app-embedded` | `analytics`, `app-values`, `client`, `log-file`, `node`, `os`, `settings`, `wire` | the daemon in the phone's process; `os` for the wake descriptor an app's run loop watches |
| `app-bridge` | `app-core`, `app-driver`, `app-embedded`, `app-phone`, `app-values`, `client`, `guard-apple` (iPhone only), `gui`, `gui-android` (Android only), `gui-ios` (iPhone only), `node`, `phone-ui` (phones only), `tls`, `ui-format`, `wire` | the UniFFI bridge over `PhoneApp` and `ReadFile` (`libamux_app.a` on iOS, `libamux_app.so` on Android/JVM), and the apps' account-service client, over the HTTP stack the profile runtime already links |
| `uniffi-bindgen` | `app-bridge` | host-only build tool that generates the Swift and Kotlin UniFFI bindings from `build/uniffi.toml` |
| `amux` | `agent`, `agent-dir`, `analytics`, `app-core`, `app-term` (Unix only), `client`, `exe-resource`, `installer`, `log-file`, `node`, `os`, `sandbox-guest`, `settings`, `terminal`, `tui` (Unix only), `ui-state`, `vmd` (Unix only), `wire` | the one binary; `sandbox-guest` for making a machine a sandbox before its daemon starts, and cleaning one once it has stopped; `exe-resource` in its build script; `tui`, `app-term` and `vmd` on Unix only |
| `launch` | `exe-resource`, `os` | `amux-launch`, Windows' login item: starts `amux supervise` with no window and starts it again when its line dies; it shares only the lineage's pipe with amux ([Supervisor](SUPERVISOR.md#the-launcher-windows)), so a launcher of one release works with any release's amux; `exe-resource` in its build script |
| `models` | `agent-core`, `daemon-core`, `interpret`, `journal`, `path-core`, `provider-script`, `relay-core`, `release`, `socket-core`, `store`, `supervisor-core`, `ui-state`, `wire`, `workspace-core` | the properties, explored over the real cores, store and session state |
| `replay-support` | `core-ring`, `daemon-core`, `interpret`, `journal`, `models`, `provider-fakes`, `relay-core`, `source-tree`, `store`, `supervisor-core`, `ui-state`, `wire` | replays the core's and the sessions' records, judging the models' properties; an agent's record carries no provider's words, so it replays as a stream made up from it through the real interpreter, held to the provider's types by the fakes' conformance; an installation's facts rings replay through the interpreter as they are, and the relay's and supervisor's reports through their cores; `just repro`, a debugging tool nothing links |
| `qualification` | `link-layer`, `net-harness`, `node`, `os`, `provider-fakes`, `redaction`, `source-tree`, `tls`, `wire` | the live lane and the performance workloads over the harness, and the check of a deployed relay, which dials as a host does; its probe records a provider's stdio and sanitizes what it records; its OS readers (a process's memory, the machine's model, the load average, the open-file allowance) live in `src/platform/` |
| `xtask` | `os`, `release`, `source-tree` | signs releases; `os` for the release key's owner-only files |
| `installer` | `agent-dir`, `os`, `release`, `settings`, `tls` | finds the front door from the settings, checks a download against the manifest, and waits on the local socket, without the daemon; its `fetch` is the one download of a release, which the daemon's supervisor uses too |
| `ios-tools` | `source-tree` | runs iOS verification |
| `app-test` | `app-core` | deterministic test driver (`TestApp`) for stepping any `app-core` app without a runtime or clock |
| `app-world` | `agent`, `agent-core`, `app-core`, `app-driver`, `app-test`, `daemon-core`, `git-facts`, `interpret`, `models`, `node`, `settings`, `store`, `terminal-core`, `ui-state`, `wire` | whole devices in memory over real daemon and agent cores, for testing `DeskCore`, `PhoneCore` and `TermCore` deterministically |
| `desk-stories`, `phone-stories` | `app-core`, `app-desk` / `app-phone`, `app-test`, `app-world`, `ui-format`, `wire` (plus `os`, `ui-state` in `desk-stories`) | screens made by the real cores: the desktop's for `look` and `desk-ui`'s tests, the phones' written at build time for the iPhone's and the Android shell's tests |
| `look` | `app-core`, `app-desk`, `app-phone`, `app-test`, `app-world`, `desk-stories`, `desk-ui`, `gui`, `phone-stories`, `phone-ui`, `ui-parts` | draws a story's screen with the toolkit's own painter |
| `source-tree`, `patience`, `provider-script`, `dev-only` | nothing in the workspace | leaves: where a crate's files are when a test or tool reads them; the one wait every test crate shares; the script a fake plays; the third-party crates only tests use, listed so Buck2's build has them |
| `test-chats` | `provider-script` | the benchmark chats, as the script a fake plays them from |
| `provider-fakes` | `acp-protocol`, `claude-protocol`, `codex-protocol`, `os`, `provider-script` | speak each protocol from its recordings and check what they compose against the protocol crates' types, never through a host crate, so a host bug cannot hide behind shared host code; `os` for the session a scripted tool shell leads |
| `net-harness` | `agent-dir`, `client`, `daemon-core`, `journal`, `node`, `os`, `patience`, `provider-fakes`, `release`, `settings`, `store`, `test-chats`, `wire` | real daemons in process on the fake providers, acted on through the client library as a person's client is; no model and no terminal client |
| `simnet` | `daemon-core`, `interpret`, `models`, `net-harness`, `node`, `provider-fakes`, `source-tree`, `store`, `wire` | every core of a topology in one process, walked by seed over the composed-net model |
| `testnet` | `agent-dir`, `net-harness`, `node`, `os`, `provider-fakes`, `shot`, `source-tree`, `test-chats`, `tui` | drives a served net from outside: the control verbs and the client journeys, the terminal client in tmux and its screens drawn through `shot` |
| `shot` | `app-core`, `app-desk`, `app-term`, `app-test`, `app-world`, `os`, `provider-script`, `settings`, `source-tree`, `tui`, `ui-format`, `ui-state`, `wire` | the terminal client's named states and storybook, drawn to PNG |
| `fake-amux` | `agent-dir`, `node`, `os` | the real supervisor over a scripted daemon |
| `chat-bench` | `agent-dir`, `app-core`, `app-desk`, `app-driver`, `app-term`, `client`, `net-harness`, `os`, `test-chats`, `tui`, `ui-state`, `wire` | the terminal client's, the apps' core's and the wire's benchmarks over a served net, the machine named as the performance checks name it |

The phone bridge (`app-embedded`, `app-bridge`) links `node` on purpose: it
hosts the runtime in process. `just mobile-check` checks
that provider-free graph for iOS, and `just android check` for Android.

### Cryptography

`aws-lc-rs` is the one cryptography library, on every platform: rustls, quinn,
rcgen and amux's own code all use it, and `deny.toml` refuses `ring`, which has
no post-quantum algorithms. The `tls` crate says what connections use:

- A link (`tls::links`), between two hosts or from a host to the relay, has
  amux at both ends, so it offers one key exchange and takes no other:
  X25519 with ML-KEM-768. A recorded link stays unreadable unless both are
  broken.
- HTTPS to the account service and everywhere else (`tls::https`) prefers the
  same exchange and takes a classical one from a server without it. Every
  HTTPS client is built from it: reqwest is compiled with no provider of its
  own, so a client built any other way panics.

What signs is ML-DSA, with no classical signature beside it:

- A profile's device key, which its peers pin, and the account service's relay
  tokens ([Relay credentials](CLOUD.md#relay-credentials)) are ML-DSA-65.
- A channel's release manifest is ML-DSA-87
  ([Signing and verification](RELEASE.md#signing-and-verification)): an
  installed binary trusts that key until it is replaced, and nothing is
  signed or checked often enough for the larger signature to matter.

An ML-DSA-65 public key is 1,952 bytes and a signature 3,309, so a key is
too long for a file name; where one needs a short name it is its SHA-256. Pairing rests on hashes alone
([the exchange](PROTOCOL.md#the-exchange)). Push notifications are sealed with X25519.

The hybrid key share makes a QUIC client's first flight two packets. A listener
counts attempts by connection id, not by packet, so a dial still spends one.

Under Buck2, `aws-lc-sys` is compiled by its own build script
(`third-party/rust/fixups/aws-lc-sys`), which picks each target's C and
assembly and needs neither CMake nor, for Windows, an assembler.

### The rustls patch

rustls 0.23 cannot save a client's TLS 1.3 session ticket, so a process
that starts again (the phone above all, which the system ends between
launches) would begin every link with a full handshake and send nothing
early. The workspace takes rustls from a fork,
[`amuxhq/rustls`](https://github.com/amuxhq/rustls), through
one `[patch.crates-io]` line in `Cargo.toml`. The maintained diff is the
branch `amux/<version>`: the rustls release named in its `.amux-base` file
plus two commits:

- the save-and-load half of upstream's serializable client session
  (`Tls13ClientSessionValue::encode` and `from_slice`, the loaded value
  bound to the configuration it will resume under, since 0.23 ties a
  session to its configuration's verifier rather than to the peer);
- `StoresServerSessions::lifetime`, so a server keeping its own sessions
  advertises how long it keeps them. rustls advertises a day on every such
  ticket, and clients drop a ticket once that passes; hosts keep tickets
  for a week (`TICKET_LIFETIME`), so without it a phone not opened for a
  day would begin with a full handshake.

Two scheduled jobs keep it current. The fork's `follow.yml` replays the
patch onto each newer `v/0.23.*` release, runs rustls's tests and pushes
`amux/<version>`, or opens an issue in the fork when it cannot. This
repository's `rustls-bump.yml` notices a newer `amux/*` branch than the pin,
moves the pin, the lockfile and the third-party `BUCK` file reindeer writes
from it on a `rustls-bump/<version>` branch, opens a pull request to `main` and
starts CI on the branch.

Only `link_layer::link::client_tickets` uses the patched API: it saves each ticket
under `profiles/<id>/client-tickets/<peer>/<SHA-256 of its pinned key>/` (the relay's
under `client-tickets/relay/<relay name>/`) as it is given, loads a peer's
tickets when the peer's client configuration is first built
in a process, and hands each handshake a copy decoded from it, so one that
nothing answered can be presented again. Dropping the patch is removing the `Cargo.toml`
line and having that module keep tickets in memory only: links still
resume within a process, and a relaunch does a full handshake.

## Where to go next

- How an agent runs, stops and exits: [the agent process](AGENT_PROCESS.md).
- How provider output becomes items: [interpreters](INTERPRETERS.md).
- Segments, ingest, the schema and retention:
  [the journal and store](JOURNAL_AND_STORE.md).
- Every call and record: [the wire](WIRE.md); links, pairing and the relay:
  [the link protocol](PROTOCOL.md).
- Images and files in chats: [attachments](ATTACHMENTS.md); what the model
  can call: [agent tools](AGENT_TOOLS.md).
- Machines of their own for agents: [sandboxes](SANDBOXES.md), and how a person's
  [Linux computer](SANDBOX_COMPUTERS.md) or [Mac](MAC_SANDBOXES.md) holds them.
- Keys an agent uses and never sees: [secrets](SECRETS.md).
- Restarts and releases: [the supervisor](SUPERVISOR.md).
- Session state, views and drivers: [the client](CLIENT.md).
- How it is tested: [testing](TESTING.md).
