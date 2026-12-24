# Debugging

*For anyone, person or agent, working out why amux did something wrong: start here.*

amux is built so that a wrong row on a screen can be traced back to the step that went wrong without anybody's
words leaving the machine. Each process keeps a bounded record of what it was fed, each stage between provider and
screen is a pure function that can be replayed from that record, and one command gathers what those stages
concluded into one directory: a report. This page says where things are on disk, what a report holds, where it goes,
and how to narrow a problem to one stage.

## Where to look first

1. **Save a report while the problem is visible.** `amux dump --reason "what looks wrong"` prints the bundle's
   directory. The bounded records it is built from roll over as the agents keep working.
2. **Read the bundle's `manifest.json`.** Its `errors` list says what could not be gathered (an agent process that
   did not answer, a record past the size limit), so a missing file is never a mystery.
3. **Replay it.** `just repro <the report's folder>` steps each agent's record, the daemon core and each chat on
   screen through their stages and names the step that broke ([reproducing a report](#reproducing-a-report)).
4. **Read the logs** for the moment it happened: the report carries the daemon's, the supervisor's and each agent's
   last minute; on the machine itself there is also the provider's `private/provider.log`, which no report carries.
   When amux or an app stopped altogether, read the crash instead ([reading a crash](#reading-a-crash)).
5. **Turn it into a test** at the boundary you found, before fixing it (see [Testing](TESTING.md)).

## Where things are

Every file amux keeps is in [the one on-disk listing](ARCHITECTURE.md#everything-else-on-disk), with the agent
directory [just before it](ARCHITECTURE.md#the-agent-directory-is-the-contract). For debugging, the installation
root (`<root>`, normally `~/.local/share/amux`) holds `daemon.log`, `supervisor.log` when amux runs under one, and
`reports/`; each agent's directory, `profiles/<profile id>/agents/<agent id>/`, holds `agent.log` and its
`private/provider.log`.

Every log is capped the same way: past its cap its contents move to `<name>.1`, replacing the previous one, and
the file starts again from empty, so a log and its `.1` are all there is. The caps are 8 MiB for `daemon.log`,
`supervisor.log` and the phone's log, and 1 MiB each for `agent.log` and `provider.log`. The move copies and
truncates in place rather than renaming, so a process's standard error and a provider's, which other handles hold,
keep landing in the live file; the daemon and the supervisor also move their own standard error onto their log, so
a panic is in it. On the phone the embedded runtime keeps the same layout inside the app's container; its log is
`runtime.log`.

What the agent directory is and who writes what is described in [the agent process](AGENT_PROCESS.md); the
journal and the store in [Journal and store](JOURNAL_AND_STORE.md).

## What each process keeps

![Rotate on size, not time. At the interpreter the checkpoint is not an addition: what it needs to resume is what a replay needs to start from. At the client there is no checkpoint, only the order of events.](figures/rotate-on-size.svg)

**The agent process** records every event it feeds its interpreter in the facts ring, `private/facts/`, before
stepping: provider output, inputs, agent messages, ticks, the provider's exit, the daemon going away, stop requests.
Each line is one JSON object:

```json
{"event":"tick","at_ms":1790524769870}
{"event":"fact","channel":"stream","text":"{\"type\":\"assistant\", …}"}
{"event":"input","hex":"0a10…"}
{"event":"agent_message","hex":"0a10…"}
```

Provider payloads are text (hex only if a payload is not UTF-8); inputs and agent messages are their encoded protobuf
in hex. The ring
is two segments named by byte offset, like the journal. A segment rotates when it reaches half the ring's size
(`agent.facts_ring_mib` in the installation config, 4 MiB by default), and the oldest is deleted. Rotation writes a
checkpoint beside the new segment: the interpreter's whole state, as JSON, before the segment's first entry. That
checkpoint is not extra machinery: it is exactly what a resume starts from (the newest checkpoint with its
segment's entries fed through the interpreter again), and so it is also what a replay starts from. Each
incarnation starts a new segment from the state it resumed.

For Codex the provider's own transcript is also a complete record of what it said; the ring adds what that
transcript lacks (inputs, ticks). For Claude the ring is the only record.

**The daemon** keeps each agent's journal and its rows in the store. Each profile's core takes a checkpoint a
minute after any step that changed a row: its state, serialized once the store's WAL is in its main file. Its
driver records every input the core steps in `core-ring/` beside the store, and starts the ring afresh at each
checkpoint, which heads the segment, so the checkpoint and the ring together are the core's state now. The daemon keeps
every agent's journal from the newest checkpoint's cursor on, and at least the last two segments, so a report's core
record always has every frame the recorded inputs read.

A call the daemon carries to another host for one of its clients (a prompt, a message, a stop for an agent there)
passes through no state machine, so the core's record never shows it. The link log does: when each carried call
ends, one INFO line under the `amux::link` target in `daemon.log` (the phone's `runtime.log`) names the host it was
carried to, by id, the method's path, how it ended (`answered`, `unreachable`, `payment_required`, `revoked`,
`aborted`, or `dropped` when the caller let go of it first), the gRPC status code the caller was given, and how
long it took:

```text
INFO amux::link: carried host=<this host> peer=<the host it went to> method=/amux.v1.AgentService/SendInput outcome=answered code=0 ms=41
```

The same log has a line each time a link comes up, goes down or changes path, which is where to look when a
carried call was `unreachable` or `aborted`. A call that arrived from a paired host is in that host's log, not
this one's.

**A client** keeps, in memory only, a driver trace per open chat and for the fleet: the session state as it stood
when the trace's older segment began, then every message and driver event since (subscribed, stream ended,
reopened with a tail, backoff, page, get, blob) in the order this client saw them. It holds between 200 and 400
events. The order is the one thing the store's rows cannot reproduce, which is why the trace exists. Nothing on a
client is persisted or checkpointed: its state is rebuilt from the runtime's rows.

## What a report holds

Every report holds the same parts, whatever asked for it: a person (`amux dump`, the terminal's report, the
phone's Report a Problem or Export Diagnostics) or one of amux's own checks. What asked is only a label, the
manifest's `trigger`: `person`, or the check's id. The parts are records, which say what each stage concluded and
never what anybody wrote: no message, prompt, tool input or output, file name, folder, branch or host name.

- **The daemon core's record**: its newest checkpoint, every input it stepped since and the store as of that
  checkpoint, as their structure alone (see [the core's record](#the-daemon-cores-record)), with each own agent's
  journal from the checkpoint's cursor on, its frames the same way.
- **Each own agent's record**, built by its process when the report is made (see [the agent's
  record](#the-agents-record)). An agent another host runs has its record in a report taken there.
- **The record of each chat the asking client shows** (see [a session's record](#a-sessions-record)), and the
  fleet's structure. `amux dump` from a terminal shows no chat, so it carries none. A chat whose transcript fails
  its own check includes its record, cut at the message that failed.
- **Our own logs**: the daemon's, the supervisor's when amux runs under one, and each own agent's `agent.log`, each
  with its `.1` for the minute before the report, at INFO and above, at most 1 MiB of each, with secrets, machine
  paths, email addresses and this machine's user and host names masked. A path is masked to its end, spaces and
  all, where a quote or the log's `key=value` field says where that is. The logs name other hosts by id, and no
  project folder. The provider's own log never goes.
- **For a person's report**, the note, the marks they drew and the frozen screen, beside the bundle (see [a report
  from the terminal](#a-report-from-the-terminal) and [from the phone](#a-report-from-the-phone)).

A whole report is held to 8 MiB once compressed. The logs always go; the records fill what is left, in order:
the record of what triggered the report (the core's for a daemon check, the agent's for an agent check, the chats'
for a person or a transcript check), then the chats on screen, the core's, and the other agents' records, the
most recently busy first. An agent builds its record to the room left when the daemon asks, leaving out its oldest
events to fit, and the record says how many under `events_left_out`. A record that still does not fit is left out:
its entry names its size and the room it had under `over_limit`, `errors` says why, and the manifest counts every
record left out under `left_out`. The core's record is measured whole, its checkpoint, inputs, store copy and
journals together; the store copy holds every row the profile keeps.

```text
reports/dump-<unix ms>-<id>/
  manifest.json                 dump id, time, trigger, reason (masked), profile, host, generation,
                                daemon version, one entry per own agent, the client's sessions, the
                                core's counts, and errors
  daemon.log                    the daemon's log and its .1 for the minute before, at INFO and above
  supervisor.log                the same of the supervisor's, when amux runs under one
  core/checkpoint               the daemon core's newest checkpoint
  core/inputs                   every input the core stepped since, and how far each ingest read
                                an agent's journal, one JSON line each
  core/store.sqlite             the profile's store as of that checkpoint
  core/journals/<agent id>/<segment>
                                each own agent's journal from the segment holding the checkpoint's
                                cursor on
  agents/<agent id>/record      each own agent's record (JSON)
  agents/<agent id>/agent.log   its own log for the minute before
  client/sessions/<agent id>/   each chat the asking client shows, as its record:
    checkpoint                  its state when its trace began (a wire.ClientSession)
    events                      every event its driver saw since, through the one that broke it when
                                one did (a wire.ClientSessionEvents)
  client/fleet/state.txt        the fleet's part: the structure of its state and its driver trace,
  client/fleet/trace.txt        with no names, paths, message text or dial errors; each host's
                                standing by its kind, flags and counts
```

The bundle is assembled under a dotted name beside its final one and renamed into place when complete, so a
directory without a leading dot is whole. Each agent's manifest entry names its kind, lifecycle and incarnation and
whether its record is there. Protobuf files are encoded without a length prefix; journal segments keep the
journal's own framing and every frame keeps its length, so an offset in the store or in `core/inputs` names the same
frame in the bundle. A frame still being written when the report was taken keeps only its length prefix.

The core's record reveals no pairing made after the report: every ask draws its values from fresh randomness the
bundle never holds. The secret of a code on show at the time is blanked, since the link of one shown with
`--secret-file` goes on working.

## Saving and sending a report

A report goes one of two ways, and is the same bundle either way:

- **Saved**: `amux dump` writes it into the installation's `reports/` and prints its directory; the phone's
  **Export Diagnostics**, under Help, writes it into the app runtime's `reports/` and hands that directory to the
  share sheet, so it can be AirDropped or saved to Files.
- **Sent** to amux.sh (see [sending reports](#sending-reports)): `amux dump --send`,
  a person's report from the terminal or the phone, and a check's report when automatic reports are on. What is
  sent is the saved bundle packed as one file, and a copy stays in `reports/`.

```sh
amux dump --reason "the reviewer's last answer never appeared"
amux dump --send
amux --profile Work dump
```

## Reports nobody asks for

When the daemon's core breaks one of its cheap invariants, or a step runs over its budget, the daemon writes a
report whose `reason` starts `the daemon core: `; a step over its budget names the kind of input it took (`the
daemon core: a Retain step took 412000 µs, over its budget of 100000 µs`). A chat whose transcript fails its own
check when the stream catches up or resets asks for one too, with the reason starting `the client's transcript: `
and that chat's record inside, its trace cut at the message the check failed at. An agent process whose core breaks
one of its invariants, or whose interpreter breaks one of its own checks, says so on its stderr (`the agent core: `)
and asks its daemon for a report over the control connection, sending its [record](#the-agents-record), built then,
with the ask; the daemon writes the report, reason starting `an agent's core: ` and naming the agent, with that
record, which it writes even when the agent has exited since. An agent process that takes a step over its budget
says so on its stderr too and tells its daemon, which counts it (below) and writes no report: the agent core keeps
no inputs, so its report could not say what made the step slow, and on a busy machine every agent's steps are
slow. Every interpreter is judged by the same checks
after every step, whatever its kind: every tool result answers a call the interpreter saw
(`agent.tool_result_without_call`), the provider's exit leaves no turn open and no item streaming
(`agent.exit_left_open`), an ask that closed is never answered later (`agent.closed_ask_answered`), and every item
key is opened before it is updated or closed, and never reopened (`agent.item_before_open`), and a provider
subagent's parts come between its start and its end, and it ends with no item streaming (`agent.subagent_run`).
A kind that keeps the turn contract is also judged on its turns: whatever opened a turn is its first item
(`agent.turn_opener_first`), and an item of a finished turn never changes after the turn ends
(`agent.turn_item_after_end`).
Every check has a stable id, its core's name and its own (`daemon.generation_fell`, `agent.taken_still_pending`,
`transcript.window`; a step over budget is `<core>.over_budget`), which is the manifest's `trigger`. The relay, the
path machine and the supervisor log the same kind of reason (`the relay core: `, `the supervisor core: `), and the
relay and the supervisor write a JSON file beside it: the reason, the core's state when the driver's window began,
every input stepped since (at least the last 256) and the state now. The supervisor writes
`<data_dir>/reports/supervisor-<unix ms>-<id>.json`; a relay writes `relay-<unix ms>-<id>.json` into `reports/` under its
`state_dir` (see [running the relay](CLOUD.md#running-the-relay)), and a daemon's own relay core into the
installation's `reports/`, on a thread of its own, since no device could connect while that core waited for it.
`just repro` replays either ([reproducing a report](#reproducing-a-report)). Each process
reports one per kind of reason (one per broken invariant, one for steps over budget) every ten minutes, and the
daemon writes one agent-asked report per broken invariant in the same interval, however many agents ask; the next
one of that kind says how many were held back since. The daemon's own steps over budget are the exception: one
report per kind of input a day, since a slow step is as much the machine's load as the code's, and the first
report of a kind already names the input. Every core times its steps against a budget of its own: the daemon's
100 ms, the relay's 1 ms, and the agent's and the supervisor's 10 ms. A step during which the machine slept, or
suspended the process, is not over its budget however long it measured: the core reads the wall clock beside the
monotonic one when a step starts, and a step over its budget whose wall clock moved on more than a second further
than its monotonic clock is taken to have spanned the pause.

Each check is also counted as a `check_failed` usage event at most once per check every ten minutes, whatever its
reports' limit, naming the core, the check's id, whether it was an invariant or a step over budget, and how many
were held back since: no reason text and nothing from the report (see [what amux sends](guide/understand/what-amux-sends.md)). It is sent whenever usage events are, so a check that breaks in
the field is seen without anybody sending its report.

## Records

A record is built when a report is made, from what each process already keeps, and holds what a stage concluded
rather than what anybody wrote.

### The daemon core's record

The daemon core reads no content: it acts on ids, kinds, order, sizes and time. So its record is its checkpoint,
inputs, store copy and the journals it reads with every value treated by the name of the field that holds it, from
one table in `crates/redaction/src/structure.rs`, and it still restores and replays as the original does:

- Bodies and free text (prompts, agent output, error text, item and snapshot bodies, kept blobs and patches)
  become zero bytes of their length, so every size and offset holds. Text that is only whitespace is kept, as the
  core treats it as empty. A pairing refusal's words are blanked too: the core tells refusals apart by their code
  and typed reason, which are kept.
- Identifiers the core compares (host and agent names, folders, branches, SSH destinations, accounts, tokens) become
  aliases of exactly their own length in bytes, the same value the same alias throughout the record: the class and
  a number padded with `x` (`host-1xx` for an eight-byte host name) where that fits, and the class's first letter
  and a base-36 number where it does not (`b001` for `main`). A one-byte value becomes one base-36 digit, so past
  36 of them in a record, or 1,296 two-byte values of a class, values share an alias. A trailing number is part of
  the value (`ENG-4521` keeps nothing of `4521`). A name the core assigns itself from its word pairs
  (`quiet-otter`, `quiet-otter-2`) is kept, as the core compares the names it assigns with those it holds.
- An attachment's or a patch's hash, the hash of the person's file, becomes an alias of its length, the same hash
  the same alias, so the blobs the record names still match.
- Ids, item keys, counts, revisions, error codes, timings, versions and settings (model, effort, permission mode)
  are kept, as are network addresses, which the core parses and dials, and public keys, which it compares.
- The core's randomness is kept, so a replay mints every id the live core did; and so are the values
  two devices compared a number from, which the core checks against each other. A code's secret and the proofs made
  with it are blanked, so a pairing by code is refused when the record is replayed.

The store copy is rewritten in place and rebuilt, so nothing replaced stays in a free page. As every alias and blank
has its value's length, each journal frame is written to its own length with everything it held, and the replayed
core ingests the rows the live one did; a frame that would not fit leaves the core's record out, with the reason in
`errors`, rather than one that says less.

### A session's record

A chat's rows reach a client already interpreted, so its session can be recorded as what the session model concludes
rather than what anybody wrote. A record is the session's history with every body emptied to its arm (prompt,
message, tool call, ask and so on) and the few fields the model reads from it: whether a message, thinking or
reasoning block is complete; a tool call's state, its parent's key, whether its subagent finished and whether its
input is a task list; an error's retry, attempt, limit and retry time; Claude's status; whether Codex's
safety check runs; and the kind of Codex's work. A snapshot keeps its envelope (phase, queue by input id, times,
catalogue hash) and of its body the open asks' keys and Claude's tasks by id and state. A row keeps its key, order, revision, kind,
input id, time and its attachments' hashes as aliases of their length, the same hash the same alias throughout the
record, so a row still matches the blob that arrives for it; an input its arm and the ask key or queued input it names; the agent and host
their ids, kind and states. Every text, name, path and an agent's own words for a refusal or an exit are emptied,
and each event keeps the size it had. The driver's own acts are kept as they are: they name keys, counts and the
kind of each error it met (its code and amux reason), never an error's words, which may be another host's. A record is marked
`structure_only`, and the daemon writes nothing else of a chat into a report.

A record replays through the same session model to the same windows, runs, inputs, activity and failed checks as the
whole history: `replay_support::record::replays_alike` replays both and names the first message after which they
differ, which would be a body field the model reads and the record leaves out. The replay-support suite holds every
interpreter fixture's session to that, healthy and with a row skipped, and a real node's chat in the app-driver / app-core
suites too. What a record cannot show is how the rows were drawn: wrapping, glyph widths and markdown depend on the
text, and a person's screenshot shows them.

### The agent's record

An agent's record is built only when a report is made, from the facts ring the agent already keeps: the agent process
runs the ring's events through its own interpreter again, from each segment's checkpoint, on the machine that wrote
them, and keeps what the interpreter concluded and each event's skeleton, never what was said. A skeleton keeps an
event's field names only where amux's types for the provider's protocol read them, at that place in that kind of
event, the provider's fixed vocabulary the interpreters branch on (a stop reason, an item's status, a permission mode
and similar closed sets), bools and timestamps, and writes every other value as an alias with its size; the subtrees
whose keys are the data's own (a tool's input, a change's files, a tool server's form) keep only the names the
protocol places there, every other key aliased. A field amux's types do not know, as a new provider version adds, is
aliased with everything under it, and the event's `untyped` lists where it sits (`params.item`, `message.content[]`),
so a report shows that the provider wrote something new, and where, without its name. Of a text that opens with one of
the provider's fixed phrases only the phrase is kept, never what follows it. For each event the record
also keeps what the interpreter concluded: each item opened, updated or closed by key and arm, appends by key and
size, the snapshot's phase and queue, turn ends, its effects by kind with their sizes and the ids they answer, what
its pending-messages query (`pending_messages`: the agent messages accepted but not yet taken by the provider)
answered after the step, and the check the step broke.
Each provider subagent's part of a step is kept the same way under the subagent's aliased id, with whether it started
or ended there; a person's input to a subagent is an event of its own (`child_input`) naming it.
Each segment starts from the interpreter's open items, queue, asks and pending inputs by key. Git facts are counts:
files and lines changed, and whether there is a branch, never its name. Of a shell command only the shell's name and
flag are kept. The record names the spec's kind; the provider's command when it is `claude` or `codex`, never a
wrapper's name; the model when it is named as the providers name theirs (`claude-…`, `gpt-…`, `o3`, `codex-…`, Claude's
`opus` and the like), never a cloud's model ARN or a gateway's route, here and wherever an event names a model; the
permission, mode and effort from their closed sets; and the launch flags without their values. Any other value of
these is aliased. It names the provider's version once it reports one, and carries the agent core's lifecycle as the
report found it, its states by name and its sets by size. Aliases are hashed with a salt that never leaves the process, so
equal values stay equal within one record and none can be looked up. A long session's record would not fit a report,
so it keeps its newest events, the step that asked for the report last among them, and leaves out the oldest until it
fits; `events_left_out` counts them, and the segment it then starts in starts from the interpreter's state at its first
kept event. The agent builds its record off its loop, so a report never stalls it; a build that fails leaves a record
that says so in its `errors`.

The interpreter's checks come out in the record as they did live, since they judge the same steps. Because every
event keeps its skeleton, a record can be turned back into a provider stream: made-up values of the recorded sizes
where the aliases stood, the same value for the same alias, run through the real interpreter. That stream reproduces
the check its original broke, at the same step (`replay_support::synthetic`; see [replaying a
report](#replaying-a-report)). The agent core's
own checks are named by the report's reason and trigger; the core's inputs are not kept, so they are not replayed,
and the lifecycle beside the record is where to look.

## Replaying a report

A report runs. `just repro` replays a bundle's records through their stages, in the order a row passes through
them, with the protocol's properties (the sentences the models in `crates/models` check) and the interpreters' checks
judged at every step, and prints one line per stage:

```sh
just repro reports/dump-<unix ms>-<id>
```

```text
== dump-<unix ms>-<id> ==
agent        holds   1 agent record as made-up streams, 38 events, each step judged
daemon core  holds   38 inputs from the checkpoint, each step judged
session      holds   1 client session from its checkpoint, 7 messages, each judged
kept target/repro/dump-<unix ms>-<id>
to make it a test: …
```

| Stage | Replays | Judged |
| --- | --- | --- |
| agent | each agent's record turned into a provider stream: every event made from its skeleton in order, a made-up value of the recorded size wherever an alias stood, the same value for the same alias, and the ids the interpreter chose learned from it as the stream is made; then that stream through the interpreter of the record's kind | after each event: the interpreter's checks (`agent.tool_result_without_call` and the rest), and whether the record says the live step broke the same check at the same event |
| daemon core | the core restored from `core/checkpoint` over a copy of `core/store.sqlite`, fed every input in `core/inputs` with each journal it reads cut to where the live step found it, and a commit the live step had refused refused again | after each input: the core asks for no dump, its store keeps every invariant it checks, every row it answers is committed, and every journal read finds what the live one found (a checkpoint plus the inputs since reproduces the state) |
| session | each chat's record restored from its `checkpoint` and fed every message in its `events` | at the checkpoint and after each message: the window is one block |

A stage that fails prints `FAILS`, the step (the event counted from one, for an agent; the input counted from one,
for the core; the message counted from one after the checkpoint, for a client session, with its place in the trace),
the property's sentence and what broke it, and the command exits non-zero. A client session the manifest names whose
files are missing or do not read fails the session stage as `unreadable`, never holds. The first stage that fails is
the culprit. A stage the bundle carries nothing for prints `absent` and why: a report from the command line shows no
chat. When every stage holds, the fault is in a driver or presentation: our logs are where to look.

A report the core asked for because one of its invariants broke replays to the step that broke it, naming the
invariant. A report an agent asked for because its interpreter broke a check replays its record to the event that
broke it. A report a chat asked for because its transcript failed its check replays that chat from its checkpoint to
the first message that left the window broken, which can come before the CaughtUp the client checked it at. Replay it
with the build that wrote it: a build with the bug fixed steps the same inputs through the fix and holds, unless the
state the checkpoint carries was already broken, in which case it fails at the same step. An agent's record replayed
by a build whose interpreter no longer breaks the check holds, and says that the live steps broke it.

`dump-show` prints everything in a bundle as text: the manifest, each agent's record, each chat's record, the core's
record with its store's rows and journals (each journal frame a line, with a line under it for each provider
subagent's part, naming the subagent by its id and by the provider's id for it), and every other file. Both tools open a report's bundle directory, a
report directory (its bundle is under `dump/`), or a report's `dump.pb.zst` as downloaded from the account service,
which they unpack first, refusing one that unpacks past 1 GiB. A file the manifest names is read only from inside
the bundle.

The same is a library, `replay-support` (`crates/replay-support/src/bundle.rs`, `replay.rs` and `synthetic.rs`):

```rust
let bundle = Bundle::open(path)?;
let verdicts = bundle.replay_all()?;            // one StageVerdict per stage, as repro prints them
let failing = bundle.replay_core()?;            // the core's first failing step and its property, or None
for agent in &bundle.agents {
    let reproduction = synthetic::reproduce(&agent.record)?;   // the made-up stream, its steps and checks broken
}
```

The simplest way to work on a bundle is a scratch test beside `crates/replay-support/tests/core_replay.rs`, which
replays bundles the same way: a real daemon's `amux dump` on a testnet net, written at test time by the build under
test, and that bundle with a broken core checkpoint or a chat's record missing a row planted in it
(`crates/replay-support/tests/support.rs`); `crates/replay-support/tests/synthetic.rs` does the same for an agent's
record, from a committed one.

### Narrowing a problem to one stage

Find the item that looks wrong by its key, then compare layer by layer:

| Compare | If they differ | The bug is in |
| --- | --- | --- |
| The agent's record replayed as a made-up stream (`just repro`), each event's skeleton beside what the interpreter concluded of it | The interpreter decided wrong for that order of events | the interpreter: write a fixture with the same events in the same order in `crates/interpret/fixtures` |
| The core's replay against its record | The core stepped wrong | `daemon-core`: the failing step is the test |
| A chat's record replayed (`just repro`, `dump-show` prints its events) | The order the client saw explains what it drew | `ui-state` or the session driver |
| The screen against the record | The renderer drew the right rows wrong | the terminal or the phone: the person's frozen screen shows how |

On the machine itself, with nothing leaving it, the facts ring, the journal and the store hold the words too: the
provider's output in the ring, the interpreter's steps in the journal and the rows in the store, each readable by the
person whose machine it is. `just repro` pointed at the installation replays the ring itself through the interpreter.

## Reproducing a report

`just repro` takes whatever a problem left behind, replays every stage it carries, keeps a copy under `target/repro/`
(ignored by git) and says how to make a test of it. It is a tool for developers, built from the repository; nothing
ships it.

```sh
just repro 0b1c…e9                          # a sent report, by the id the account service gave it
just repro reports/<user id>/<report id>    # a sent report, by the prefix its files are stored under
just repro ~/Downloads/dump.pb.zst          # a report's archive
just repro ~/.local/share/amux/reports/report-<unix ms>-<id>   # a saved report's folder
just repro ~/.local/share/amux              # an installation on this machine
just repro /var/lib/amux-relay/reports/relay-<unix ms>-<id>.json   # a relay's or the supervisor's report
```

**A sent report** is fetched from the bucket the account service stores reports in, under
`reports/<user id>/<report id>/`. A report id alone is found by listing `reports/`; a prefix must be exactly
`reports/<user id>/<report id>`, two plain names, as the report id names the folder it is kept in. Every
file of the report (`report.json`, the frame, `dump.pb.zst`) is downloaded into `target/repro/<report id>/` and the
archive is unpacked beside it as `dump/`. Where the bucket is and the key that reads it come from the environment,
and nothing else names them:

| Variable | Holds |
| --- | --- |
| `AMUX_REPORTS_S3_ENDPOINT` | the S3-compatible store's address, `https://` and host, without the bucket |
| `AMUX_REPORTS_S3_BUCKET` | the bucket's name |
| `AMUX_REPORTS_S3_ACCESS_KEY_ID` | a read-only access key's id |
| `AMUX_REPORTS_S3_SECRET_ACCESS_KEY` | its secret |
| `AMUX_REPORTS_S3_REGION` | the signing region; `auto` when unset, as R2 signs |

Each request is signed by `curl --aws-sigv4`, which reads its options, the key among them, on its standard input, so
the key never appears in a process listing. A report the bucket does not hold, or a refused key, says so and names
the request.

**A report** on this machine, its folder or its archive, is copied into `target/repro/<its folder's name>/` and
replayed as above.

**An installation**, the root of an amux installation on this machine (normally `~/.local/share/amux`), replays
from what each profile keeps rather than from a report, so nothing is turned into structure or made up:

| Stage | Replays | Judged |
| --- | --- | --- |
| interpreter | each agent's facts ring through the interpreter of its newest spec's kind, each segment from the checkpoint written at its start | after each event: the interpreter's checks; and the newest segment's steps against the end of the agent's journal, which a resume from that checkpoint must reproduce |
| daemon core | the core restored from the newest checkpoint in the profile's `core-ring/`, over a copy of the store's main file, fed every input recorded since, each journal laid out as the live step read it | as for a report |

While the daemon runs, or after it was killed, the store's main file holds what the ring's newest checkpoint saw
(the WAL beside it holds the rest), so the two replay together. A clean stop moves every commit into the main file,
past the checkpoint, and the core's stage then says it cannot be replayed. The copy under
`target/repro/installation-<profile id>/` holds what the agents and people said: it is for this machine, never for
the repository.

**A relay's or the supervisor's report** (a `relay-…` or `supervisor-…` JSON file) restores the core at the window's
start, steps it through every input, and names the first input after which one of the core's own invariants broke
(`relay.forwards_only_paid_pairs`, `supervisor.no_startable_binary` and the rest), or says that it held and ended in
the state the report ends with. A step over its budget is the replaying machine's timing and is not judged. The core's checkpoint is its own state as the build that wrote it laid it out, read by no other build: a report from another build whose checkpoint does not decode says so on the daemon core's line, and its agents and chats still replay.

```text
== relay-1793660261139-3f2a9c1d.json ==
relay core   FAILS   fails at step 2 (Packet { from: LinkId(1), dst: HostId([…]) }): "packets flow between two links only while both are up, on one account and paid, or both pinned": links 1 and 2 are paired while one is down, unpaid, expired or on another account
```

A report becomes a test where the stage that failed is tested: a report's folder under
`crates/replay-support/tests/fixtures/` replayed with `Bundle::open(..).replay_all()`, an agent's record alone with
`synthetic::reproduce` (as `crates/replay-support/tests/synthetic.rs` replays `claude_died_mid_message.json`), a
relay's or supervisor's report with `window::replay`, or, once the step is understood, the step itself as a test of
the core or a fixture of the interpreter.

## Reading a crash

A crash is a report with nothing to replay: where one of amux's programs was when it stopped, as offsets into its
files, and why. `just crash` turns the offsets into functions and lines:

```sh
just crash 0b1c…e9                          # a sent crash, by the id the account service gave it
just crash reports/signed-out/<report id>   # one sent with nobody signed in
just crash ~/.local/share/amux/reports/crash-<unix ms>-<id>   # one kept on this machine
```

```text
mac 0.10.14 (57), macOS 27.2.1 (26B131), Mac14,6, arm64e
exception code: 1
exception type: 6
signal: 5
termination: SIGNAL 0x5

  0  Table.place(Int) -> Double + 80 at Rows.swift:9:52
  1  closure #2 in main + 179 at main.swift:17:20
  2  libdispatch.dylib + 0x1b59f
```

It runs on a Mac with Xcode and `gh`: it downloads the symbols the crash's own version published on its GitHub release
into `target/crash/` ([which file that is](RELEASE.md)), checks that a Mac or iPhone build's are of the very build that
crashed, and reads them with `lldb`. A sent crash is fetched as `just repro` fetches a report. A call in the system's
libraries stays an offset. Without symbols, as for a development build, it prints every call that way and says why.

Where crashes come from:

- **The Mac and iPhone apps** hear of their own last crash from MetricKit, soon after they next open. Each is written
  to the app's `Crashes/` folder first, since there may be no profile open yet, and then handed to the runtime
  (`ProfileAdminService.ReportCrash`), which keeps what
  [`crates/node/src/crashes.rs`](../crates/node/src/crashes.rs) names of it and drops the rest. The runtime answers
  whether to ask; the app's question sends it with `SendCrash`. MetricKit needs a build signed by Apple's rules, so a
  simulator or an unsigned build reports none.
- **The Windows app** is told nothing by its system, so it writes down where it was and why as it stops
  (`crates/desk-app/src/windows.rs`), a panic as well as a fault in a library it uses, and hands that over the same
  way when it is next opened.
- **`amux`** writes its own panics from a panic hook ([`crates/amux/src/panics.rs`](../crates/amux/src/panics.rs)) into
  `<root>/crashes/`, at most ten: the daemon, an agent's process, a terminal's and the terminal client alike. The next
  daemon to start turns each into a report. A panic's message is kept only when it is text in the source;
  `panic!("no such file: {path}")` leaves its line alone, and `daemon.log` or `agent.log` on the machine has the words.
- **Android** has no such service; Google Play collects that app's crashes itself.

A crash that is not a panic, such as a fault in a C library, leaves nothing in `<root>/crashes/`.

## A report from the terminal

`b` on home, or the leader then `b` in a chat, freezes the screen as it was and opens a report over it; at the same
instant the client starts the report's bundle, with its own parts and the record of the chat on screen. Drag with the mouse over anything wrong to mark
it, and each mark takes a note of its own; one note covers the whole. Enter hands the report to the daemon, which
writes it into the installation's `reports/` directory and sends it to the profile's account; the terminal says it
was sent and where the copy is, or where it was kept and why it was not sent. Esc leaves without writing anything.

The bundle, `reports/report-<unix ms>-<id>/`, readable by its user only:

| File | Contents |
| --- | --- |
| `report.json` | The header (schema 1): build, time, note, marks in cells, the viewport in cells, and every part declared present or absent with a reason |
| `frame.txt` | The frozen screen as text, without the report's own panel |
| `frame.json` | The same cells with their colours and styles: each row as runs of one style from their first column, a colour as `#rrggbb`, `ansi:N` or `default` (the terminal's own ink or ground, whose values `default` records) |
| `dump/…` | The bundle, as above, with this client's fleet part and the record of the chat on screen under `client/` |

The client draws no picture itself, so as to carry no fonts: `just shot -- frame <bundle>` draws `frame.json` into
`frame.png` beside it, numbered colours in their conventional values. The client keeps no log of its own (the daemon's is in the
bundle) and records no view trace (its runtime's order of events is in the bundle's `client/` parts), and
`report.json` says so.

## A report from the phone

A phone gives up its diagnostics two ways, both under Help, as the same bundle. **Export Diagnostics** saves it, with
the app runtime's client parts and the record of the chat on screen, and hands its directory to the share sheet, so
it can be AirDropped or saved to Files and read as above. **Report a Problem** sends it to the person's amux account
with a note and the frozen screen.

Reporting a problem is in every build of the app. Taking a screenshot makes the app freeze its own composited
frame and offer to report it; Report a Problem under Help freezes the screen and opens the report directly. In the
same instant the app starts the report's bundle. The person marks rectangles on the frozen frame, writes a note
on each and one overall, and presses Send, which hands the report to the app's runtime to write beside its bundle and
send to amux.sh, under the account on screen when one is signed in. A failed send
keeps everything for a retry, which sends the same report again. A person's report is never sent in the background;
a check's report is, only when **Send Automatic Reports** under **You**, in **This phone**, is on.

The bundle, in the runtime's `reports/report-<unix ms>-<id>/`, holds:

| File | Contents |
| --- | --- |
| `report.json` | Build and git revision, time, note, marks in points with the frame's size and scale, and every part declared present or absent with a reason |
| `frame.png` | The frozen screen, without the status bar |
| `dump/…` | The bundle, as above, with the fleet's structure and the record of the chat on screen from the app runtime |

## Sending reports

A report leaves a machine one way: the runtime (the daemon, or the app's embedded runtime) uploads it as
`POST /api/reports`, multipart, to the account service its profile is bound to, with the profile's bearer while it is
signed in. A profile that never had an account sends to amux.sh with no bearer, and the report is filed under nobody;
a development build has no such default, so it sends only from a profile that has an account service.
The sections are `report.json` (schema 1), the client's frame files (`frame.png`, or `frame.txt` and `frame.json`),
`trace.jsonl` where there is one, and `dump.pb.zst`: the bundle packed as one `wire.DumpPart` and compressed with
zstd, byte for byte the bundle that was saved, which the replay tools open as it is. A failure the service might not repeat (a server error, a timeout, no
answer) is tried twice more, five and then ten seconds later; after that, or after a refusal, the bundle stays in
`reports/` and the client says why. A `429` is not retried, as the service counts reports by the hour.

Four things send:

- **A person's report** from the terminal (Enter) or the phone (Send), through `ProfileAdminService.SubmitReport`:
  the client names the bundle it took and hands its `report.json` and frame files; the runtime writes them with the
  bundle into a report directory and uploads it. Naming that report directory again sends it again.
- **`amux dump --send`**, the saved bundle sent with a header of its own.
- **A check's report**, sent right after it is written when the installation's `auto_reports` setting is on
  (`amux config set auto_reports true`, read at each report; on the phone, **Send Automatic Reports**). It is off
  by default. Its `report.json` says `kind: automatic`, names the core and the check's id, and carries the masked
  reason and no frame.
- **A crash** ([reading a crash](#reading-a-crash)), under the same setting, or when a person answers the app's question
  with Send. Its `report.json` says `kind: crash` and names the program as its check (`mac.crash`, `ios.crash`,
  `windows.crash`, `amux.crash`), and `crash.json` beside it is the crash. It has no bundle, frame or log. An app's crash is also counted
  as an `app_crashed` usage event, its version alone.

What the account service does with reports is on [Cloud](CLOUD.md); the report screen itself is on [the iPhone
app](IOS.md).
