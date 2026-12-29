# Interpreters

*For developers adding or changing how a provider's output becomes chat items.*

An interpreter turns one provider's output into the items and snapshots a
chat shows. There is one per agent kind, in
[`crates/interpret`](../crates/interpret/src/lib.rs):

| Kind | Provider | Module |
|---|---|---|
| `claude` | Claude Code, headless, over stream-JSON | [`interpret::claude`](../crates/interpret/src/claude/mod.rs) |
| `codex` | The Codex app server over JSON-RPC | [`interpret::codex`](../crates/interpret/src/codex/mod.rs) |
| `acp` | Any agent that speaks the Agent Client Protocol over stdio (Antigravity, OpenCode, Grok, or one a person adds) | [`interpret::acp`](../crates/interpret/src/acp/mod.rs) |

No kind's interpreter takes anything from another kind's module: what every
kind composes (the person's queue, the asks, step assembly, replies to input) is in
[`shared`](../crates/interpret/src/shared.rs), and the one-line renderings
every kind's goldens print are in
[`describe`](../crates/interpret/src/describe.rs). Claude's own item body,
tool vocabulary and task list are in
[`claude/items.rs`](../crates/interpret/src/claude/items.rs), its
answers to asks in `claude/answers.rs`, and the one reader of a
conversation's thread, the agent's own or a subagent's, in
`claude/conversation.rs`.

The interpreters are the only place provider facts are read, and, with the
client's thin per-kind layer, the only code that decodes an item or snapshot
body. They run inside [the agent process](AGENT_PROCESS.md), which feeds
them events and carries out what they ask; what they emit is journaled,
committed by the daemon and served to clients unchanged (see
[the journal and the store](JOURNAL_AND_STORE.md)). The items themselves are
described from the client's side in [the chat vocabulary](CHAT_VOCABULARY.md).

Provider messages reach an interpreter only as types. Every fact is decoded
by its provider's protocol crate (`acp_protocol` for ACP agents, `codex_protocol` for Codex,
`claude_protocol::stream` for Claude) and every line an
interpreter writes is built from the same crate's types and encoded by it;
see [the provider crates](PROVIDER_CRATES.md). Decoding is tolerant, so a
provider update reads as `Unknown` where it is new rather than stopping the
agent. What stays JSON is what no protocol fixes: a tool's input and result,
which are whatever the tool wrote, and a tool server's form content; small
`Deserialize` structs read the fields an interpreter needs out of them.
`just typed-provider-check`, part of `just premerge`, fails on `json!`, a field
looked up by name or bytes parsed into a `serde_json::Value` anywhere else
in the interpreters or the agent's provider module.

## The interface

An interpreter is pure. It has no clock (time arrives as a tick), generates
no ids (they arrive on inputs and facts) and does no I/O. It implements
`interpret::Interpreter`:

| Member | Purpose |
|---|---|
| `type State: Checkpoint` | Everything it holds; serialized as the checkpoint |
| `const KIND` | The kind tag its items and snapshots carry |
| `initial(spec)` | The starting state and the first journal frame: a snapshot with phase starting and every field at its explicit unknown |
| `step(state, event)` | One event in; a `Stepped` out: the journal `Step` and the `Effect`s to perform |
| `reincarnate(state, spec)` | Continues a checkpointed state in the agent's next incarnation |
| `unknown_snapshot()` | The snapshot body with every field unknown |
| `pending_messages(state)` | Agent messages the provider accepted and has not consumed yet; a one-shot agent waits for this to be empty |
| `wake_at(state)` | When it next wants a `Tick` that no event would bring; the agent process arms a timer for it. None by default |
| `holds(state)` | What the provider process holds that ending it would lose or cut short: its background jobs (for Codex, also a command known to run on past its turn before Codex lists it), Codex's subagent threads still running, a turn it owes for a job that ended between turns (Claude reports one in a turn it starts itself), its scheduled wake-ups (Claude's, kept from ScheduleWakeup, CronCreate and CronDelete), an ACP session the agent cannot reopen in a new process, and a grant amux sent for the session (a rule or a directory: a permission mode for the session, as approving a plan sends Claude, is the agent's permission from then on, recorded on its snapshot at once, and a resume starts in it). An agent suspends only while it holds nothing; each new process starts holding nothing |
| `housekeeping(state)` | Where the housekeeping it does on its own while idle (an idle compaction) stands: due, running or settled. Settled by default |
| `fact_shape(fact)`, `input_shape(input)`, `item_shape(body)`, `structure(state)` | What the agent's record keeps of a fact, an input, an item body and the state: shapes and keys, never content. `fact_shape` has no default, so a new kind says which reader its provider needs |
| `describe_item`, `describe_snapshot`, `fixture_input`, `recording` | What the golden harness needs to render bodies, build authored inputs and read recorded corpora |

An `Event` is a provider `Fact`, a person's `Input`, a person's input to one
of the agent's [provider subagents](#provider-subagents) (`ChildInput`), an
agent message with the envelope its daemon set, the daemon's word that a Codex agent was renamed,
a `Tick`, the provider's exit, the daemon being lost, a stop request, a new sign-in
(`SignedIn`), the process exiting, or the agent folder's git facts (`Git`, none outside a repository),
which the shared core publishes on the snapshot. A fact carries its `Channel`: `Stream` for Claude, `Rpc` for Codex
and ACP agents, and `Agent` for the agent process's own facts.

An `Effect` is something the agent process does on the interpreter's behalf,
in order: write bytes to the provider (`ProviderWrite`), reply to an input
(`Reply`), hand an agent message to the provider's own injection channel
(`Inject`), send Claude a user message (`UserMessage`), send a Codex turn whose input carries attachments
(`CodexTurnInput`), send an ACP prompt whose content carries attachments
(`AcpPrompt`), save the provider's session or thread id for the next incarnation
(`ProviderSession`), log a line for amux's developers (`Log`), write a blob an item refers to (`WriteBlob`), read
the picture an item names into a blob (`ReadPicture`, answered by the `Picture` event), end the
process (`Exit`), or end it as one whose provider never answered what opens its conversation (`Unstarted`).

A Codex image generation step (`imageGeneration`) names the file Codex saved
and nothing else, so the interpreter asks for it with `ReadPicture` when the
step finishes and writes the step again with the picture attached. The agent
process answers before it takes anything else, so the picture is there before
the turn can end, after which the item could not change. Only the path Codex's
item names is read, and only a picture within the attachment limit is kept.
Steps copied from another chat stay a line, since the file may have changed. A
viewed image (`imageView`) is never read: only what an agent presents becomes
an attachment ([attachments](ATTACHMENTS.md)).

## Idle compaction

Claude Code's own terminal compacts a long conversation left idle just
before its hour-long prompt cache expires, so the summary is written from the
cache and the next prompt sends the summary instead of the whole
conversation uncached. Claude Code in the print mode amux runs it in does
not, and neither does Codex, so their interpreters do it:
each asks `wake_at` for the moment the agent has been idle long enough, and
the tick that reaches it starts a compaction.

| Kind | Idle for | Only if | Cache it beats |
|---|---|---|---|
| `claude` | 55 minutes | 200k tokens or more, and the newest request that wrote to the cache wrote its hour-long kind | The hour Claude's subscription cache lives |
| `codex` | 25 minutes | 100k tokens or more | The half hour OpenAI's cache keeps a thread by default |

Idle means a turn ended and nothing has happened since: no ask, nothing
queued or in flight, no message waiting, one compaction per idle stretch.
None starts once the cache's lifetime has passed (a machine that slept
through it), when it would save nothing. Each interpreter reports where the
stretch's compaction stands (`Interpreter::housekeeping`): due at its time,
running, or settled (done, or nothing to do). A suspending agent waits for
it to settle, so it never goes cold uncompacted
([suspension](AGENT_PROCESS.md#one-decision-one-way-out)). A turn that ends
long after its last request can leave a compaction due at a time the
interpreter's clock has passed: it asks to be woken a millisecond on, and
starts it then.

The compaction is nobody's turn (`Shared::housekeeping_started`): no prompt
is drawn and no turn is opened or reported, so no parent hears a report and no
one-shot rule fires; the phase reads working and the queue waits until it
ends. Claude's is a `/compact` user message under a uuid of
amux's, whose result ends it; Codex's is `thread/compact/start`, whose turn
is recognised by id and swallowed, with agent messages held until it
completes. Neither holds the queue for ever: one with no result after ten
minutes (Claude), or no turn started after two (Codex), stops
holding it. The row says so: `Compaction.idle`, on Claude's
compaction item and on Codex's.

## The row line

A fleet row says what its agent last did or said, and the interpreter picks it
([`line.rs`](../crates/interpret/src/line.rs)), as it alone sees every item, whole
and in order. Each item written through `Shared::item` may have a line: a finished
message, working note or plan its first line of words, a tool call its step as
[`preview`](../crates/preview/src/step.rs) names it. Thinking, asks, subagents and
amux's own tools have none. While a turn runs the snapshot's `status` carries the
turn's newest, so a new step or message is a snapshot of its own; at rest, the newest words of
any turn. Two rules keep the line from going back or flickering:

- An item written again after a newer one (a long command that ends) doesn't
  return to the line.
- A call whose input hasn't arrived is not named by its bare tool name, which
  would say `Read` for a moment and then the file. It gets that name only once it
  ends with nothing better.

Words still streaming aren't quoted: a line that grew with every word would be a
snapshot for each.

## Notices

Each interpreter projects its state into a notice, what the agent wants of the
person, on the snapshot's `status` every time it builds one
([`notice.rs`](../crates/interpret/src/notice.rs)). A push and the agent's fleet
row both say it, so they can't disagree. The daemon holds and sends it without
decoding anything, so this is where a provider's asks and failures become the
few shapes both readers have: an ask's run, change, tool, question, plan, access
or provider sentence, or why the agent can't go on (signed out, a spent usage
limit with its reset, or the provider's failure).

Blocked means a turn was stopped and that still stands. An idle agent with a
spent limit or a lapsed sign-in that no turn ran into has nothing it can't go on
with, so it says nothing; the chat shows that state. A block lasts until the next
turn starts, or for a sign-in, until the provider reports it is signed in, which
only a report made after the failure can say: the sign-in and usage state held
from before it can't. Nothing blocks while a turn runs, because a provider may
carry on after an error. Each kind recognises
its own.

A sign-in problem never takes the composer away: the person signs in outside
amux and sends again, and that send is the retry. A running provider sees the
new credential without a restart in the common cases, measured against a local
stand-in for each API in November 2026 (Claude 2.1.327, Codex 0.166):

- Claude rereads its stored credential on the request after a refused
  one. From a `.credentials.json` file the next send carries the new one; from
  the macOS Keychain it reads through a cache of about 30 seconds, so a send in
  that window fails once more.
- Codex signed out (no `auth.json`) picks up a `codex login` on its next turn.
  A ChatGPT token it was refused is reloaded from `auth.json` on the next 401
  only when the account is the same one (`UnauthorizedRecovery` in Codex's
  `login/src/auth/manager.rs`). A replaced API key, or another ChatGPT
  account, is not read until Codex restarts: settling and resuming the agent
  does that.

## The step rule

Every event yields exactly one step: zero or more items, the snapshot when it
changed, the records of the turns it opened or ended, a report
(`Step.report`) when the step ended a turn a parent hears of, and what it
learned of the provider account and spent on it
([`Step.usage`](#accounts-limits-and-use)). The agent appends the step to the
journal as one frame; a step with nothing in it writes nothing.

- **Items are self-contained.** Each item is emitted at its full current
  state under a stable key. Emitting the same key again is a revision; a key
  never changes its body's arm. A client never needs an earlier revision to
  understand a later one.
- **One appendable field.** An item that is still streaming is emitted open,
  and later steps extend its `text` with appends. Once it is emitted
  complete, no append follows. Any item still open may be appended to, so a
  command running below newer items streams its output as appends of the
  new text alone.
- **Command output is bounded.** A running command keeps only its newest
  output (`Shared::append_output`): past twice `OUTPUT_CAP` (64 KiB) the
  kept text is cut to its last cap's worth at a line boundary, the item is
  sent again whole with the bytes dropped in its body, and appends continue
  from there. A command that prints without end costs bounded state.
- **Order is journal order.** The interpreter numbers nothing. The daemon
  gives a key its place in the chat when the key first commits, in the order
  frames were written and items sit in a step, and a revision number on
  every commit; a later revision keeps the key's place.
- **Turns are the provider's.** `Shared`'s turn counter numbers each
  agent's turns from 1, never reusing an id, and writes a turn's record
  (`Step.turns`) when it opens, again in each step an input joins it (so
  the running turn's record names what opened and steered it so far) and,
  whole, when it ends: its outcome, the
  input items that opened it (`Shared::opened_by`), its steers
  (`Shared::steered`), its answer, the incarnation end it exited under
  (`Turn.exit`) and, in its body, the failure's words. Every item carries the turn running when it was first
  written (`Item.turn`), 0 between turns. The answer is the turn's last
  stretch of replies the kind noted (`Shared::note_message`) with nothing
  between them but thinking and what no client draws. A turn the provider
  never ends still ends: as stopped when an agent's stop ends the provider
  under it, as exited when the provider exits under it otherwise (with the
  end itself, such as its exit code, which clients word) or
  a new incarnation finds it open, as completed when it was a local command
  (`turn_abandoned`) or a person replied to its question instead
  (`replied_instead`). A provider subagent's run is one turn of its own,
  in its part of the step, opened by the prompt its parent's model gave it
  and answered by its replies as the agent's own are; the kind gives the
  run's outcome with its end (`RunEnd`), as the provider reported the run,
  apart from the cause its row takes (a Codex child whose turn failed
  finishes, a Claude subagent that failed ends as its provider exiting, and
  each run reads failed). Whatever opened a turn is its first item, and
  nothing is written into a turn after its end: the `agent.turn_opener_first`
  and `agent.turn_item_after_end` checks, and the goldens' invariants, judge
  every kind.
- **The snapshot rides along when it changed.** `Shared::finish` builds the
  snapshot from the kind-neutral state and the kind's body and includes it
  only when something other than its timestamp differs from the last one
  emitted.
- **A refusal is a reply and nothing else.** An input the interpreter
  rejects produces a `Reply` effect with the reason and no item and no
  snapshot change.

The kind-neutral part every interpreter composes is `interpret::Shared`
([`shared.rs`](../crates/interpret/src/shared.rs)): the person's queue, the
open asks, the set of accepted but unconsumed agent messages, `working_on`,
the turn counter, the prompts awaiting their reflection, the items still
open, and the last snapshot. A person's prompt goes to the provider at once
when it is ready (started, no turn running, no ask open) and nothing waits ahead of it, and is answered accepted. An incarnation's first
prompt, given before its provider can take input with nothing ahead of it, is
that first turn already, whether it creates the agent, resumes it or wakes it
from suspension: it is answered accepted, drawn by the incarnation's first
event under the boundary the provider's start will fill in (started for a new
agent, resumed for a later incarnation), and held out of the queue until the
provider is ready; a slash or shell command is queued instead. Anything else waits in
the queue, answered accepted and queued, and goes when the provider next becomes
ready. An agent message is accepted as it is handed over, and again each
time it is handed over again, and the step says so (`Step.accepted`, by
envelope id), as does the first step of an incarnation whose spec begins
with one: its row is drawn only when the provider takes it into a turn,
which for a busy agent can be long after, so the daemon answers its sender
from the step.
An agent message takes one path whether it reaches a running agent or wakes
one: one that comes before the provider takes input, the one an incarnation
begins with included, waits in `Shared` as its whole envelope, and is handed
over and drawn when the provider starts. A provider that ends without having
been given it leaves it for the next incarnation; one that ends having been
given it took it, and it is never given again.
An input is taken once, by its id. `Shared` keeps the ids of the last 256
inputs and agent messages it accepted, and one that comes again is accepted
again, saying so (`Accepted.repeated`), and does nothing more, wherever its
prompt is by then: running, queued, answered or taken back. A provider that
ends without having taken a prompt it was given (Claude and Codex name the
prompt they take; an ACP agent has taken it once it says anything) leaves that
prompt as if never sent, so it can be sent again. Each kind asks
`Shared::input_repeated` before it reads an input.
An item drawn from an input says whether a person sent it
(`ItemDraft.from_person`, from `Shared::from_person`): a prompt, a command or
a steer whose sender is not an agent, and an agent message whose sender is a
person's client. It is decided by who sent the input, which the daemon
authenticated, and never from the words, since a kind files what another
agent or amux itself sent it as the same row a person's prompt is. Set it
wherever an interpreter draws an input as an item; `from_person.rs` in the
crate's tests holds every kind to each case.
`Shared` also derives the phase: needs you whenever an ask is open; starting
until the provider accepts input; working while a turn runs; idle otherwise.

The first frame is always a snapshot with phase starting and every body field
at its unknown. [`unknown.rs`](../crates/interpret/src/unknown.rs) builds
those unknowns with exhaustive struct literals, so a field added to a
snapshot body does not compile until someone decides what its unknown is.

amux's own tools are recognised in the provider's record, never drawn as tool
calls: a `set_working_on` call sets `working_on` in the next snapshot, and a
`message_agent` call becomes the agent message it sent. Each snapshot's envelope carries the agent's status, its
settings among them (model, effort, permission and mode), which
the daemon copies onto the inventory row whole.

## Checkpoints

The state is the checkpoint. Every `State` implements `Checkpoint`: it
serializes as JSON (protobuf values and byte ids inside it as hex, through
`serde_pb`) so a person reading it can, and `resume` returns the state with
the step a resume starts with: every open item again in full on its existing
key, and the snapshot.

The agent process writes a checkpoint at the start of each facts-ring segment
and at the start of every incarnation (see
[the facts ring](AGENT_PROCESS.md#the-facts-ring)). Rebuilding the state is
the newest checkpoint plus the ring's entries after it, fed through `step`
again, so everything a kind needs to continue must live in `State`: open
asks, the queue and the prompts awaiting reflection, streaming accumulators,
the provider's session or thread, counters behind item keys.

`reincarnate` continues that state under the next spec: the spec's prompt
joins the queue, what belonged to the previous provider process starts over,
and every counter behind an item key carries on, so a later incarnation never
reuses a key.

The golden harness holds every interpreter to this: for every fixture, it
checkpoints after every prefix of the events (of a script longer than 96
events: the first 24, evenly spaced ones up to 48 in all, the end, and both
sides of every event that is not a provider fact), resumes, runs the rest, and
requires the same items and final snapshot as the uninterrupted run, with a
resume that re-emits only keys readers already have, at their current
content.

## Provider subagents

Claude's Agent tool and Codex's child threads start subagents inside the
agent's own provider process. Each is an amux agent of its own, with a row
and a chat but no process; the agent whose process runs it is its host. The
host's interpreter reads the one provider stream as ever, sorts what it reads
by the agent it belongs to, and writes each subagent's part into the host's
own steps: `Step.agents`, one `AgentStep` per subagent the step touched, in
the order the step first touched them, in the same journal frame as the
host's own part, which is unchanged. One frame per step keeps a subagent's
start and the call row in its parent's chat together across a crash.

**Identity.** A subagent's agent id is `interpret::subagent_id(host,
provider_child_id)`: a UUIDv5 of the host's agent id and the provider's id
for it (Claude's `agent_id`, Codex's thread id), under a fixed namespace. It
is the same across restarts, replays and continuations, so nothing records
it, and the derivation never changes: ids already stored depend on it.
`Shared::subagent_id` derives it under the agent's own id, for the call row
that opens the subagent's chat.

**Writing a subagent's part.** `Shared::subagent(&mut emit,
provider_child_id)` is a view of that one subagent for the step in hand
(`interpret::Subagent`). It offers what `Shared` offers for the agent's own
part, and keeps that subagent's open items, last snapshot and asks in the
checkpointed state:

```rust
// The Agent call row names the chat it opens.
let child_agent_id = state.shared.subagent_id(&provider_id);
let mut sub = state.shared.subagent(&mut emit, &provider_id);
sub.start(NativeStart { title, ..Default::default() });
sub.item(ItemDraft { key, text, body, ..Default::default() });
if !sub.append(&key, delta) { /* not open: emit the item whole */ }
sub.open_ask(ask);
sub.snapshot(Snapshot { phase: sub.phase() as i32, body, ..Default::default() });
sub.end(IncarnationEnd { cause: ExitCause::Finished as i32, detail: None });
```

- `start` is written where the subagent starts and again where its parent's
  model continues it, in the step that writes the call row naming it. Its
  `provider_child_id` is the view's own. The call that started or continued
  the run is tied to the subagent by that call's own row, which names the
  chat it opens; the start says nothing of it.
- `item`, `append`, `append_output`, `open_item` and `open_keys` follow the
  [step rule](#the-step-rule) within the subagent's own chat: its keys are
  its own, apart from the host's.
- `snapshot` takes what the interpreter knows (phase, the kind's body, the
  subagent's own stoppable job in the envelope's `jobs` and its count in
  `status.background_jobs`, a notice) and stamps the kind, the clock and when the phase began; the step
  carries it only when it changed. `phase` is needs-you while one of its asks
  is open, working otherwise: a running subagent takes no prompts. It leaves
  the title out: the start carries it, and the daemon keeps it from there.
- `open_ask`, `close_ask`, `close_asks_for_item`, `close_all_asks`, `asks`
  and `answer` keep its asks as `Shared` keeps the agent's, with the same
  stale-answer rule; `accept`, `reject` and `effect` reply and write to the
  provider without letting go of the view.
- `end` consumes the view: close its items and asks and write its final
  snapshot first. A step that ends the incarnation ends every subagent still
  running, for the incarnation's cause, since the provider process running
  them is going. A resume re-emits a running subagent's open items and
  snapshot, with no start. A new incarnation runs none of the last one's:
  one it never ended takes that incarnation's end, which the journal holds.
- `Shared::subagent_child(agent_id)` finds the provider's id of a running
  subagent from its agent id, and `Shared::running_subagents` lists them.

A part written outside a subagent's run (before its first start, or after
its end with no new start), and an end with an item still streaming, break
the `agent.subagent_run` check, as `agent.item_before_open` guards the
agent's own items.

**Only a finished subagent's turn counter is kept.** An interpreter lets go
of its record of a subagent once its end is journaled and nothing more can
arrive that needs it; what stays is the one number its turns are counted
by, so a continuation's turn takes the next id. (Codex keeps an ended child's thread id, until `/clear`
or the next incarnation, to unsubscribe from it.) A continuation after that starts it afresh: the same
agent, as its id is derived, under the call that continued it, which the
daemon reads as a continuation of the row that ended. Whatever else
arrives later for it (a late frame, a stop, an answer, a notice) is treated
as for any subagent not running. Keeping a bounded window of recent
finished subagents was considered and rejected: no reader needs a
finished subagent's record, and a window only moves the growth's limit.

**A person's input to a subagent.** The daemon passes it to the host's
process as `CtlFrame.child_input`, and the interpreter gets
`Event::ChildInput { agent_id, input_id, of }`: either an `Input` answering
one of the subagent's asks, whose body is of the agent's own kind, or the
shared `StopJob { key }` for the subagent's own job, which the daemon sends
the same way for every kind. The interpreter answers the provider the provider's way
for that subagent, and replies by the input id with a `Reply` effect, as it
does an `Input`. An interpreter that does not run its provider's subagents
as agents yet refuses every one as `REFUSAL_UNSUPPORTED`; so does one whose
subagent is not running.

### Claude's subagents

A Claude subagent's chat holds its prompt, thinking, replies, and calls
with their results, keyed as the agent's own are; its snapshot body is a
`ClaudeSnapshot`.

Claude writes a subagent's frames as it writes the agent's own, so one
reader (`claude::conversation::Thread`) draws both threads' blocks, calls,
results and decisions, with the thread as its parameter. A subagent's thread
reads differently only where its chat must:

- Its prompt is drawn from its own user frame (or its `task_started`), where
  the agent's own prompts are drawn as amux hands them to Claude.
- A call it launched in the background stays running until that work ends,
  since its run is one turn still open; the agent's own finishes as
  launched with its turn, and its work's end is a notification of its own.
- A finished call is dropped, where the agent's own stay until its turn
  ends, for a later notification or subagent frame to be matched to.
- Its calls are not read under a permission mode, and its `status` call
  sets its own row's work. A reply of its own is not the line the agent's
  row quotes.
- Only the agent's own thread streams, and only it reads Claude's commands,
  usage, sign-in and turn results; an error on a subagent's request is its
  row, not the agent's sign-in or turn.

Claude keeps one task list for a session, its subagents included: a task a
subagent creates is listed by its host's `TaskList`. So a subagent's
`TaskCreate` and `TaskUpdate` change the agent's own task list, and, like
the agent's own task calls, draw no row.

Claude forwards each subagent's frames on its own stream, tagged with the subagent's `agent_id` (the task id) and the call that
started it.

- A `task_started` of type `local_agent` starts the subagent, in the step
  that draws its call's row, which gains `child_agent_id`: under the agent
  for one the agent started, under its parent subagent for one whose
  `parent_task_id` names another. Its title is the call's description. A
  tagged frame of a subagent no `task_started` began starts it under the
  call the frame names, in the chat that holds it. One of a subagent that
  ended is dropped, as a stopped task still flushes the refused result of
  the call it was in: a call that already opens its chat, or that no chat
  holds, is the call of a run that ended.
- A `task_started` naming a SendMessage call, for a task id that ended,
  continues it: a new start on the same agent, under the SendMessage call,
  whose row opens its chat.
- Each run's prompt is its `task_started`'s `prompt`, drawn as a prompt
  item keyed `prompt:<call id>`, the first run's and each continuation's:
  Claude streams a subagent's prompt as a frame of its own only for some
  runs (one in the foreground), and never for a continuation. A streamed
  frame with the same text before the run's first reply is that prompt
  again, and draws nothing.
- Its `task_notification` ends it: completed is finished, stopped or killed
  is stopped, failed is the provider's exit with the reason. Claude answers
  a notification with a turn of its own, so the agent reads working from
  that step on. A resumed Claude's notice for a subagent of an earlier
  process ends nothing, as that process's end ended it; the notice is
  still written as its item.
- Its record lasts while it runs and while a call row still waits on it: an
  Agent call in the foreground until its result hands back the subagent's
  last words, and a call inside a running subagent's own chat that launched
  it in the background until its notice. The agent's own background call
  waits on nothing: it finished as launched.
- An interrupt that cuts a subagent run in the foreground gets no notice:
  the Agent call that started it returns refused. That result ends a
  subagent still running, as stopped (failed for another error, finished
  for an answer). A notice that does come arrives before the result, so
  the result ends nothing more. A result saying only that the subagent was
  launched in the background ends nothing.
- A `can_use_tool` naming the subagent's `agent_id` opens the ask in its
  chat, and the person's answer, a `ChildInput`, goes back as Claude's
  control response to that request.
- Its snapshot lists its own job (kind subagent, key its task id, stopping
  and any stop error), foreground or background, and the shells it started
  (`owned_by_subagent`). A `ChildInput` stopping that job sends Claude's
  `stop_task`. The agent's own list names neither.
- A call it makes to amux's status tool sets its own working-on line.

**What a call hands back.** The result of a call that ran a subagent is
written for the parent's model, not a reader: Claude frames the report
(`[Subagent hand-back] … The report follows:`), indents every line of it,
lists the tools the subagent used in a tag above the frame, and puts the
subagent's id and usage below. The call's row carries the report itself:
Claude sends a subagent's last frame before the result of the call that ran
it, so the row takes the subagent's own last words. The agent's own background Agent call
finishes as launched, with no words, final with its turn: the subagent's
chat and Claude's notification at its end say how it went. A SendMessage
that resumes a stopped subagent returns at once with JSON for the model
(`{"success":true, "message":"Resuming agent …","resumedAgentId":…}`) and
finishes as launched too. Inside a subagent's own chat, a call that
launched work in the background stays running until that work's end
finishes it with what it said: the write lands while the subagent's run is
open, so no finished turn changes. No call that opens a subagent hands back
a JSON object; it hands back nothing instead.

A tool server's form goes to the one agent, of the host and its subagents,
with a call to that server open; with more than one, or none, it is the
agent's own.

## Background jobs

Every snapshot body carries `BackgroundJobs`: each command or task the
provider runs past the call that started it, with the key of that call's
item, the command (or the task's description), when it started, and its
kind (shell, subagent, monitor or other, unspecified while the interpreter
does not say), and its key: the provider's own id for it (Claude's task id,
the process id Codex lists), which a stop names. The snapshot envelope carries how many there are, which the daemon
puts on the fleet row. The shared part holds the list and publishes it; each
interpreter sets it from what its provider says:

- **Claude** states its jobs: `background_tasks_changed` replaces
  the list, and a `task_started` or `task_updated` that marks a task
  backgrounded (a task sent to the background after it started says so only
  in `task_updated`'s `is_backgrounded`) adds it with its call's key,
  command and start. A task that finishes leaves the list. Tasks Claude
  marks ambient (its own housekeeping, such as memory consolidation) are
  nothing the person started: they are neither listed nor drawn.
- **Codex** is asked: at a turn's end with a command still running, the
  interpreter sends `thread/backgroundTerminals/list` (ids
  `amux-jobs-<n>-<page>`, following `nextCursor`) and publishes the commands
  it names. A listed command whose item completes later, outside any turn,
  leaves the list and is written as an item of its own (`ended:<item id>`,
  the command's work as it ended: outcome, exit code and its output's
  tail), in the turn running then, or between turns when none is, since
  Codex runs no turn for it; a turn's end with nothing still running
  empties it.

A subagent is an agent of its own, never one of its host's jobs: a Claude
subagent and a shell it started are listed in its own snapshot (see
[Claude's subagents](#claudes-subagents)).

A listed job no call is known to have started shows by its description, from
when it was first listed. The list is emptied when the provider exits, and a
new incarnation starts with none. A clean exit of Codex or Claude ends their
jobs; a provider killed alone can leave them running, orphaned. Once the
provider has exited nothing reports on
such jobs, so amux lists none.

**Stopping one job.** `StopJob` names a job by its key and leaves the agent
running. Claude sends `stop_task` with the task id; Codex sends
`thread/backgroundTerminals/terminate` with the thread and process id (ids
`amux-stop-<key>`). The job reads `stopping` until the provider says it
ended (Claude's task notification or a list without it; Codex's item
completing); a refusal (Claude's error, Codex's error or `terminated:
false`) clears `stopping` and sets `stop_error` in the provider's words,
and the job can be stopped again. A key no running job has is refused
unsupported. `app-core` offers the stop on Claude and Codex agents.

## The catalogue

What an agent offers to pick from (models with their efforts, commands,
permissions, modes) is its `Catalogue`, kept out of the snapshot because it
is large and rarely changes. An interpreter builds it whenever its provider
states or restates what it offers; the shared part encodes it, hashes the
bytes with SHA-256, and when the hash differs from the last one emits
`WriteBlob` with those exact bytes and publishes the hash as
`Snapshot.catalogue`. The agent process writes the bytes to
`blobs/<hex of hash>` in the agent's directory before it journals the step,
so a snapshot never names a catalogue that is not on disk, and a client
reads it with `GetBlob` like any other blob. What a new agent on the host
starts with, `Catalogue.new_agent`, is the host's to fill; an agent's own
catalogue leaves it out. An unchanged list writes
nothing.

- **Claude** offers what its `initialize` answer lists; a plugin
  reload's answer and Claude's unasked `commands_changed` event replace the
  commands.
- **Codex** offers what `model/list` and `skills/list` answer. Codex sends
  `skills/changed` (empty params) when a skill appears or goes; the
  interpreter asks `skills/list` again with the same parameters (ids
  `amux-skills-<n>` after the first) and rebuilds from the answer. Notices
  that arrive while an ask is out cost one more ask after its answer. Codex
  says nothing when its models change, so they are asked once per server.

Each snapshot also states the running model's display name: the catalogue
entry amux chose the model as, while that entry stands for the reported
model; else the entry whose value is the model's id; else the id tidied by
the kind's interpreter ("claude-opus-4-1-20250805" reads "Opus 4.1",
"gpt-5-codex" reads "GPT-5 Codex").

## Accounts, limits and use

A step says what it learned of the provider account its agent works on, once,
as `Step.usage`: who the account is where the provider names it, its limits
where they differ from the last stated, what each model spent and how long
the turns that ended had worked, at the interpreter's clock. It is not in the
snapshot, because it is the account's and not the agent's: the daemon files it
in its own records ([the store](JOURNAL_AND_STORE.md#schema)) without reading
any kind's body, and an account ten agents share is held once. Codex and the
ACP agents name no account to their sessions, and the host takes theirs for
the one the provider is signed in to.

`usage::Account` in [`usage.rs`](../crates/interpret/src/usage.rs) is the
shared part. Each window carries when it was observed, and one rule
(`Limits::absorb` in [`wire`](../crates/wire/src/usage.rs)) says which of two readings stands, the same for the
interpreter, the daemon and the clients, so a partial reading never undoes a
whole one. What stops the agent is still the agent's: a spent window is a
notice on its snapshot.

With no agent running, the host asks each provider itself
([`catalogue.rs`](../crates/agent/src/catalogue.rs), the helper that also
asks what it offers), when it starts, every half hour while signed in, and
when a client opens its usage:

| Provider | Asked | Answers |
| --- | --- | --- |
| Claude | `get_usage` after `initialize` | Every window, the ones that belong to one model included; no turn runs |
| Codex | `account/read`, `account/rateLimits/read` | The account and its workspace, the windows, and the resets to redeem |
| Antigravity | `agy login --status`, `agy usage --json` | The email, and the windows by model group |

A program too old to know the question leaves its limits unread. A window
nobody has used yet has no start, and Codex and Antigravity give it a reset
time that slides with the clock, so such a window is kept with none.

## Plans

A plan the agent puts to the person is an item of its own, kind `plan`: the
item's text is the plan and its body says how it was decided (undecided,
approved, approved switching to the permission it names, sent back with
the person's note, or dismissed). Its ask, `PlanAsk`, lists the choices the
provider takes and, where one switches permission, which permission; the
answer names one, with a note when it keeps the agent planning, and a
switch names the permission it agrees to, so an answer that agreed to
something other than what the provider would do is refused. Clients
draw both from these facts alone.

- **Claude.** `ExitPlanMode` is drawn as its plan, keyed by the
  call, once its input carries the plan. The choices are start building,
  start switching permission, and keep planning. The switch is the one
  Claude's own plan menu makes: never ask where Claude was launched
  allowing it, else auto mode where Claude offers it for the running
  model, else accept edits. The ask names the switch when
  it opens; an answer agreeing to it names no permission, so it can only
  agree to the one the person was shown. While Claude is in plan mode,
  its `Write`, `Edit`, `MultiEdit` and `NotebookEdit` calls draw nothing:
  plan mode lets Claude write only its plan file, and the declaration
  carries the whole plan. The ask closes on the person's answer, when the
  agent leaves plan (an approval, read by the permission it left for), when
  the next turn starts, or when a prompt is sent instead, which dismisses
  the plan: Claude has the call refused and its turn ended, so the prompt
  starts the next turn. Claude leaves plan with the plan
  waiting only through amux's own permission or mode change, which answers
  the call as approved with that permission.

  Claude holds plan and its permission in one setting, its permission
  mode; amux reports them apart. Plan is a mode (`plan`, beside `default`,
  which does not plan), and while Claude plans, however it got there (a
  mode input, Claude moving itself, a launch in plan), the agent reports mode `plan` and, as its permission, the one it
  goes back to: the last permission it was in, else the one it was created
  with. Approving the plan goes back to that permission, or to the switch
  the ask offered, which is then the one remembered; a mode input of
  `default` does the same; and a permission chosen while planning leaves
  plan for that permission, as Claude Code's own permission key does
  (`OfferedMode.holds_permission`).
- **Codex** streams its plan item as a plan. Codex asks nothing about a
  plan, so when a turn in plan mode completes with one the interpreter opens
  a plan ask of its own (key `plan:<item id>`) and the agent needs you. The
  choices are implement, which sets the mode to default, leaves the
  permission alone and starts a turn with "Implement the plan." (what
  Codex's own app sends), and stay, which sends the note, if any, as the
  next prompt in plan mode. Whoever decides, the ask closes when the agent
  leaves plan (approved; Codex reports the new mode before the turn it
  starts) or when the next turn starts (sent back if it runs in plan mode,
  approved otherwise). A prompt typed in amux instead dismisses the plan, as
  a stop or the provider's exit does. The plan's item carries the decision,
  and an item never changes once its turn ended, so the turn that proposed
  the plan stays open until it is decided, as a turn waiting on any other
  ask does, and ends then.

## Questions

A question the agent asks is an ask item of its own, keyed by the call or
request that asked it, whose record lists each question's answer. An answer
gives one response per question: the options picked, typed text, and a
note. A response with nothing picked and no text skips its question. The
record reads answered N of M, each skipped question marked, with its notes.

Instead of answering, the person can reply: the answer carries their words
and any answers given so far, and the record reads replied instead with the
words.

- **Claude.** `AskUserQuestion` is drawn as its ask item rather than
  a tool row. A skipped question is left out of the answers handed back to
  the tool, as Claude's own form leaves it, and each note goes in the input's
  `annotations` under its question's text. A reply refuses the call with
  the words as the reason and leaves the turn running, so the model reads
  them as the call's result. A question answered or dismissed elsewhere
  takes its record from the call's result.
- **Codex.** `item/tool/requestUserInput` is the ask. A skipped question goes
  back with no answers, as Codex's own form sends it, and a note is one more
  answer, `user_note: <note>`. A reply interrupts the turn and sends the
  words as the next prompt.

## What a report carries

No body leaves the machine in a report. What a report carries of an agent is its
record ([`record.rs`](../crates/interpret/src/record.rs)): the facts ring run
again through the kind's interpreter when the report is made, keeping each
event's kind and size and what the interpreter concluded, with every id and
key aliased (see [the agent's record](DEBUGGING.md#the-agents-record)). What it
carries of the daemon core's protocol messages, `structure_message`
([`message.rs`](../crates/redaction/src/message.rs)) writes as their structure
alone, walked by descriptor: every text and body zero bytes of its length,
each value treated by its field's name.

Free text that does leave, our own logs, goes through
[`crates/redaction`](../crates/redaction/src/lib.rs) (`redact_text`), which
masks secret-named assignments, known token shapes, machine paths, emails and
the local user and host. The provider recordings qualification commits use it
too.

## Claude

`claude` reads the stream-JSON lines Claude Code writes on stdout when
run headless (`claude --print` with stream-JSON input and output),
events and control requests alike, each decoded as a
`claude_protocol::stream::Output`. Asks arrive as named control requests, so
nothing is inferred.

- **Streaming.** Text and thinking stream: `content_block_start` opens an
  item keyed `<message id>:<block index>`, each delta is an append, and
  `content_block_stop` completes it. Tool calls are keyed by their tool-use
  id and land on their `tool_result`. A call opens at its
  `content_block_start`, drawn from its name, except a Bash call: its input
  streams as pieces of JSON, read as far as they go, and the call opens only
  once its description has arrived whole, with the command's first line as
  far as it has arrived under it, growing with that line until its end. The
  finished call brings the whole command. A row that opened before its
  description would change shape when the description came; a call that
  writes its command first opens when the description arrives, a moment
  before the call is complete. The record keeps no words, so a replay of
  one opens the call with the finished call instead.
- **Correlation by id.** Every user message the interpreter hands Claude
  carries a UUID derived from its input or envelope id (`client_uuid`).
  Claude echoes it on the message's replay and on its `command_lifecycle`
  frames, so a reflection is matched to what was sent by id. Messages
  written while a turn runs join that turn, so arrival order would mismatch
  them. The prompt's item is written when it is submitted.
- **Asks.** A `can_use_tool` control request opens a permission ask (with its
  scope suggestions, reason and description), a question ask for
  `AskUserQuestion`, or a plan ask for `ExitPlanMode`, pointing at the call
  it names. The reason is Claude's own, else "outside the allowed
  directories" when the path it blocked is beyond the agent's folder;
  Claude names the path a command would write inside the folder too, and
  that ask has no reason. A request marked `suppress_always_allow_rule`
  offers no scope, though it carries suggestions: Claude would narrow or
  drop a rule sent back, so amux neither offers nor records one. One marked
  `default_to_no` says so on the ask (`default_to_no`), and keyboard views
  open it on its refusal. An `elicitation` request opens a tool server's form or link, with
  an item of its own. Answers go back as control responses. A control
  request of any other subtype is answered with an error.
- **Offers.** The answer to the agent process's `initialize` request lists
  the models, each with its effort levels, and the slash commands, which
  make the agent's catalogue; `commands_changed` rebuilds it. Its
  permissions are Claude's own: ask (`default`), accept edits, auto
  (naming the models whose `supportsAutoMode` is set, and left out when
  none is), and never ask (`bypassPermissions`) only when Claude was
  launched allowing it (`--dangerously-skip-permissions`,
  `--allow-dangerously-skip-permissions`, or that permission mode). Its
  modes are not planning (`default`, "Normal") and plan (`plan`, "Plan"),
  set with `SetMode`.
- **Inputs.** Prompt, withdraw, send now (a message at default priority,
  which joins the running turn at its next tool boundary), interrupt (a
  control request), clear (sent as `/clear`), permission (a value the
  catalogue offers, sent as `set_permission_mode`; any other is refused)
  and model (control requests), effort (`apply_flag_settings` with `effortLevel`), and
  answer. The effort Claude runs at comes from `get_settings`, asked once
  Claude answers `initialize` and again after a model change: its
  `applied.effort` is what Claude applied from every settings source and
  the session's own change.
- **Built-in commands.** A command Claude runs itself (`/context`, `/cost`
  and the like) answers as the `<synthetic>` model with text only. That
  answer is the command's output, drawn as the slash command's item, not
  a reply; the command's replay names it when it arrives later. Output of
  a local command that no command typed through amux asked for (Claude's
  note on a setting amux changed) draws nothing.
- **Turns.** A turn starts with a submission or a `message_start`, and ends on
  the `result` line: completed, interrupted, or failed (with an error item
  for a non-success subtype), on the turn's record.
  While a message amux handed Claude is unanswered, a result naming none
  of amux's messages (`user_message_uuids`, `user_message_uuid`), or naming
  none and not of a person's origin, ends work of Claude's own (a peer's
  message, a task's notification) and changes nothing of the person's turn,
  its asks or its calls; one naming amux's message ends the turn whatever
  began it. The result dismisses the main thread's asks still open. A
  subagent's asks and calls are its own and outlive the turn.
- **Boundaries.** Claude repeats its `init` at every turn; only a process
  start, a reset or a changed session id is a boundary. A
  `conversation_reset` (a `/clear`, leaving plan mode with its context
  cleared, a fresh session, onboarding) draws a cleared boundary at once,
  but its `new_conversation_id` is an id Claude makes up before it makes the
  session, so nothing takes it: the next `init` names the new session, which
  the boundary then shows, and which the agent saves (`ProviderSession`)
  for the next incarnation to resume. A session id that changes with no
  reset before it is a fork.
- **Tasks.** A shell in the background is reported as task events naming
  the call that started it. The call finished with its own result, final
  with its turn; the task's progress goes to the active tasks and the
  background list only, and its notification at its end is an item of its
  own, the first of the turn Claude runs to report it when nothing else
  runs.
- **Claude's words.** Claude says several of its fields may carry terminal
  escapes. Every field made of its words (the status word, a fallback's
  and a refusal's reason, a command's output, an ask's reason, description
  and title, a denial's note, a tool server's message) goes through one
  cleaner, which drops CSI and OSC sequences in either form, the other
  escapes and every control character but a newline and a tab.
- **Subagents' frames.** A frame naming an `agent_id` or a
  `parent_tool_use_id` is a subagent's, and is checked for that first: it
  goes to that subagent's chat, starts no turn, sets no model or context of
  the agent's, and its stream events are skipped. So a subagent working in
  the background holds no turn open, and the person's next prompt goes in at
  once.
- **Usage.** `initialize` names the account. A `rate_limit_event`, about one
  a turn, states one window's status (its `rateLimitType`) and the general
  windows' use (`unifiedWindows`), never every window, so it is merged into
  what is held. What a turn used is its result's
  `model_usage_since_last_result`: by model, subagents' work included, with
  Claude's own cost, and started again on a resume. An interrupted turn's
  result can carry none, and then nothing is counted. Windows are five-hour or
  weekly, and a weekly window that belongs to one model carries the model as
  Claude's own labels name it (`seven_day_opus` Opus, `seven_day_sonnet`
  Sonnet, `seven_day_overage_included` Fable).
- **Agent messages** go as a user message on stdin, an immediate hand-off to
  Claude's own queue, or once Claude has started for one that came before.
  The agent-message item is written as it is handed over, and
  the message is consumed when Claude reports taking that UUID.

## Codex

`codex` reads the JSON-RPC messages the app server writes, each decoded as a
`codex_protocol::ServerMessage`: notifications about the thread, its turns and
their items, requests that ask the person something, and responses to the
requests the interpreter sent, read as the response type of the request they
answer.

- **Requests.** The agent process sends `initialize`; the interpreter
  opens the thread from its answer (`thread/start`, `thread/fork` or
  `thread/resume`, see [the agent process](AGENT_PROCESS.md#codex)),
  asking again while another server holds it, reads the thread from the
  answer or from `thread/started`, and from then on writes every request
  with ids of its own (`amux-<n>`), so each acknowledgement is matched to
  what it acknowledges.
- **Permissions and modes.** Codex has two settings of its own, when to
  ask and how tightly commands are sandboxed, plus who answers approvals
  (the person, or its `auto_review` model). The catalogue names four
  combinations as permissions: read only (on-request, read-only), default
  (on-request, workspace-write), auto (default with the reviewer answering)
  and full access (never, danger-full-access). Its modes are Codex's
  collaboration modes, default and plan. A permission or mode input names a
  catalogue value, and the next `turn/start` carries the settings it names
  (a mode with the model and effort in force); any other value is refused.
  The snapshot reports the named permission, absent when the settings match
  none (custom), the mode, and the raw settings, read from the opening's
  thread answer and from every `thread/settings/updated`. A mode chosen when
  the agent was created is set by its first turn.
- **The thread's name.** When the opening's thread answer arrives, in
  every incarnation, the interpreter names the thread with the agent's name
  from the spec (`thread/name/set`, ids `amux-name-<n>`), and again on the
  `rename` frame the daemon sends when the agent is renamed, so Codex's own
  app shows the name amux does. A thread nobody named waits for its title
  and takes that instead.
- **The title.** Codex's app server titles nothing; its terminal asks a hidden
  thread. The interpreter does the same at the first prompt of a thread that
  wants one: `config/read`, for the MCP servers to shut off, then an
  `ephemeral`, read-only `thread/start` with every tool off, and one
  `turn/start` with an `outputSchema`, on Codex's small title model where
  `model/list` offers it. Everything the hidden thread says stops at the
  interpreter.
- **The thread on disk.** Codex writes a thread to disk at its first turn
  or when it is named (codex-cli 0.161 onwards), and Codex's own app lists
  threads from there, so a thread amux named shows in the app under that
  name before its first turn. Nothing reads a thread back with its turns
  (`thread/read` with `includeTurns`): Codex answers that with a
  `deprecationNotice` and pages history with `thread/turns/list` instead.
  An answer to a request the interpreter does not track (`amux-persist`, in
  older recordings) is ignored.
- **Usage.** `account/rateLimits/updated` gives up to two windows, each
  described only by its length: 300 minutes is the five-hour limit, 10080 the
  weekly one, and any other length is carried as it is. It names no account.
  `thread/tokenUsage/updated` totals the thread's whole life and is said
  again on a resume, so a step spends the difference from the total last
  seen, each child thread against its own.
- **Offers.** Once the thread is known, the interpreter asks `model/list`
  (following `nextCursor` to the last page, leaving hidden models out) and
  `skills/list`, once per server, and asks `skills/list` again on
  `skills/changed`; the catalogue carries the models with their reasoning
  efforts, the slash commands amux runs as its commands, and the skills
  apart from them. A refused or missing answer leaves its list empty.
- **Slash commands.** Codex's server has no commands: each command Codex's
  own view offers is client code calling a server method, so amux runs the
  ones it offers itself, from a table in the interpreter (`COMMANDS`):

  | Command | What amux sends |
  |---|---|
  | `/compact` | `thread/compact/start`, which runs as a turn of its own |
  | `/clear` | `thread/start` (ids `amux-clear-<n>`) in the agent's folder with the model and permission in force; the thread it answers becomes the agent's conversation, marked by a cleared boundary, named, and recorded for the next incarnation to resume. The agent then unsubscribes from the old thread and the child threads it spawned in this incarnation, running or ended (`thread/unsubscribe`), which Codex otherwise keeps loaded with their tool servers. Of an ended child the interpreter keeps only its thread id, for this: unsubscribing a child at its end would free nothing while its parent is loaded, and a follow-up's turn on it would then reach amux only by subscribing again in time, which races the child's first events. The new thread's first turn carries the mode and effort the agent ran with |
  | `/review [instructions]` | `review/start` on the thread: the uncommitted changes, or the instructions given. The review runs as a turn |
  | `/init` | A turn with the prompt Codex's own `/init` sends (as Codex 0.161 words it), which writes an `AGENTS.md` unless one exists |
  | `/plan [prompt]` | Plan mode from the next turn, as choosing the mode does; the words after it, if any, are that turn's prompt |

  The prompt's item shows what was typed. Any other `/word` (Codex's `/new`
  among them, which means another conversation, so another agent) is refused
  as unsupported rather than sent to the model as words; a skill's name after
  a slash is refused with the mention to type instead. A command's name is a
  word with no further slash, so a prompt that starts with a path
  (`/Users/me/src/lib.rs has a bug`) is words and goes to the model.
- **Skills** are mentioned, as in Codex's own app: `$name` anywhere in a
  message or steer, the name a run of letters, digits, `_`, `-` and `:`. The
  text goes as typed, followed by a `skill` input item (`name` and the
  `path` of its `SKILL.md` from `skills/list`) for each skill it mentions,
  once per name. Codex resolves a skill item by its path, so of two skills
  that share a name (a user's and a repository's), the first `skills/list`
  answers is the one selected; text alone would select neither.
- **Asks** are the server's requests:

  | Request | Ask |
  |---|---|
  | `item/commandExecution/requestApproval` | Command approval, with the decisions Codex offers. Codex runs a model's command through the user's shell and asks about the wrapped form (`/bin/zsh -lc "…"`); the ask, like the command's step, shows the script inside, as Codex's own view does |
  | `item/fileChange/requestApproval` | File-change approval |
  | `item/permissions/requestApproval` | Access grant |
  | `item/tool/requestUserInput` | Question |
  | `mcpServer/elicitation/request` | A tool server's form or link, or, when Codex marks it as a tool-call approval, approval of the running tool server call. An approval for amux's own tool server is answered approved at once (for the session when Codex offers it) and opens no ask: amux's own tools never ask, on any kind |

  Any other request is answered with a method-not-found error and drawn as
  an unrecognized item; `item/tool/call` would be one, but Codex sends it
  only for dynamic tools a client declares, and amux declares none.
- **Turns.** `turn/started` begins one and records its id; `turn/completed`
  ends it with its status (completed, interrupted or failed, with an error
  item when the turn carries one and the error's words as the turn's
  failure) and dismisses every ask still open. A `turn/start` Codex refuses
  ends the turn begun for it as failed, with Codex's words. A command still
  running when a turn completes or is interrupted carries on as a background
  terminal (Codex's interrupt ends the turn, not its unified exec commands;
  one Codex did end reports its own end): its item is final then, still
  reading running in the background, and the interpreter asks Codex for its
  background terminals, whose list (the snapshot's jobs) is all that its
  later output changes. Its end is an item of its own (see
  [background jobs](#background-jobs)). An agent message Codex takes while idle
  begins the empty turn that answers it before its item is written, so it
  opens that turn; one taken mid-turn is a steer of it. A
  prompt starts a turn with `turn/start`, and its item is written then, keyed
  by its input id; Codex's own reflection of it is left out. Send now steers
  the running turn with `turn/steer`. Both carry the input id (in hex) as
  `clientUserMessageId`, which Codex echoes as the user message's
  `clientId`, so the echo is matched to what amux sent by id; a user message
  without an id is matched by order (the oldest prompt awaiting its
  reflection, then the oldest steer). A steer Codex refuses, or one still
  unanswered when the turn ends, goes back to waiting in the queue. An
  interrupt is `turn/interrupt`, held until `turn/started` names the turn
  when it has not yet; a held interrupt is dropped when that `turn/start`
  fails or Codex exits, so it never lands on a later turn.
- **Model, effort, approval.** These inputs are accepted at once and ride on
  the next `turn/start` as overrides.
- **Asks Codex resolves itself.** The agent is the only client of its
  Codex server, which runs on the agent's stdio. An approval Codex resolves
  (`serverRequest/resolved`) without amux's answer, as when amux interrupts
  the turn, closes as dismissed.
- **Child threads.** Codex's `spawn_agent` runs a subagent in a child
  thread on the agent's own server; each child thread is a [provider
  subagent](#provider-subagents) whose id is derived from its thread id
  (`codex/children.rs`).
  - **Its start.** Codex 0.166.0 reports the spawn, and each follow-up the
    parent sends it, as a `subAgentActivity` item (`started`,
    `interacted`) on the parent's thread: that item is the call row in the
    parent's chat, a collab `spawnAgent` or `sendInput` row naming the
    child's agent in `agent_ids`, and it starts or continues the subagent.
    The start names the chat holding the call (the agent's, or a
    child's for a child's own child) and the call's key: the spawn's, or
    the follow-up's that continued it, since nothing of a child is kept
    past its end. An older Codex's collab `spawnAgent` and follow-up calls start
    their receivers the same way; a child thread first heard from by a
    turn, an item or a request that no call named starts with its call
    unknown. No child sends `thread/started`.
  - **Its prompt.** Where Codex says what the parent asked, as an older
    Codex's collab call does in `prompt`, the child's chat opens with it as
    a prompt item (`prompt:<call id>`), a follow-up's when it continues the
    chat. Codex 0.166.0 says it nowhere a client can read: the
    `spawn_agent` and `followup_task` message, and the child's copy of it,
    are encrypted even in Codex's raw events, and the child's history holds
    no prompt. Only the task name is plain, as the activity's `agentPath`
    (`/root/<task>`).
  - **Its title.** The row takes its title from the subagent's first start
    alone, and Codex's nickname for the child (`agentNickname`) comes only
    from `thread/read` on it, asked at each start. So the first start waits for the
    read's answer, and every request and notification naming the child
    waits with it, to be read in order once the start is out; Codex answers
    within milliseconds, before the child's first word. If the answer has
    not come 3 seconds after the spawn (on the next tick or fact), or the
    parent's turn ends first, the start goes out titled by the task name,
    or untitled where Codex gave none: a one-shot host's subagents have
    their rows by its turn end, and a recording with no answer still
    replays. A follow-up's start does not wait: the read's answer gives
    its snapshot the thread's model and effort, which a follow-up's
    activity does not name. The subagent's snapshot carries no title.
  - **Its chat.** Each child keeps its own copy of the per-thread item
    state; a child's notifications are read by the same rules as the
    agent's, with that copy swapped in and what they write going to the
    child's part of the step. Its token use, settings, tool servers and
    status draw nothing. amux's `set_working_on` called on a child's thread sets the
    subagent's own working-on line; amux's other tools act as the agent.
  - **Its asks.** A request naming a child's thread opens in that
    subagent's snapshot and points at its own work (a file-change ask shows
    its own changes; a tool server's approval belongs to that server's
    running call of the tool Codex names, from codex-cli 0.163, else to the
    newest running call). A person answers it with `ChildInput`, which sends
    Codex's JSON-RPC response; `serverRequest/resolved` closes it as for the
    agent's own, and the child's turn end dismisses what is still open. The
    agent's turn end leaves a child's asks alone. A child's request amux
    cannot answer is refused without a row. A recording's answer to a
    child's request reads back as `ChildInput`.
  - **Its end.** A child ends at its own `turn/completed`: completed is
    finished, interrupted (an interrupted child gets no `subAgentActivity
    completed`) is stopped, and failed is finished with Codex's words. A
    command its turn left running carries on in the background, listed on
    the child (`thread/backgroundTerminals/list` on its thread) beside its
    own job, and the subagent ends once the last such command does. A
    `/clear` ends every running child, and the agent's process ending ends
    them with its cause.
  - **Its stop.** A running subagent's snapshot lists its own job, kind
    `SUBAGENT`, keyed by its thread id; `StopJob` on that key stops it in
    the three steps Codex 0.166.0 needs (`turn/interrupt` on its turn, which
    leaves its command running; its background terminals listed on its
    thread and each terminated; then a note steered into the parent's
    running turn, or injected into its thread when none runs, since
    otherwise the parent's `wait` waits out its own timeout). A subagent
    stopped before Codex names its turn is interrupted when it does; one
    that ends with nothing left running before its list answers tells the
    parent as it ends. The job reads stopping until the subagent ends; a
    refused interrupt leaves it running, its job carrying Codex's reason,
    and it can be stopped again. `StopJob` on one of its commands' process
    ids ends just that command. A child's child's parent is not told: only
    the agent's own thread takes input.
- **Streaming.** Agent-message, plan and reasoning deltas and command output
  are appends to their open items.
- **Other notices.** A web search that opens a page or looks within one
  carries the page's address, as the step's text too, since Codex says
  nothing else about it. Codex's warnings are error items of the kind Codex
  sent them as, in Codex's words, as its own app shows them: `configWarning`
  (configuration Codex found and did not apply),
  `warning` (among them the one that says a request was routed to another
  model; `model/rerouted` itself changes nothing, since a reroute covers one
  request), `guardianWarning` (except an approved review's, which repeats
  its verdict row), `model/verification`'s cybersecurity check (in Codex's
  fixed words) and `autoApprovalReview/strictReviewRequired`.
  A `deprecationNotice` is not drawn: Codex is telling amux it will stop
  supporting something amux sends, which is news for amux's developers and
  nothing the person chatting can act on, and Codex's own app keeps it out
  of the chat too. The interpreter writes it to the agent's log
  (`Effect::Log`, "Codex deprecation notice: …"), which a debug report
  carries, and the live Codex run fails on one, naming its words, so the
  next deprecation is heard before it becomes a removal. Earlier builds
  kept the notice as an error item; a history's one draws nothing.
  `model/safetyBuffering/updated` is a safety-check item, hidden, which makes
  the turn's activity "Running safety checks" while the check runs. A
  review's `enteredReviewMode` and `exitedReviewMode` items are command-output
  lines ("Code review started: …", "Code review finished"). A
  goal's progress (`thread/goal/updated`) draws nothing, like its clearing,
  and neither does a turn's moderation verdict (`turn/moderationMetadata`)
  or which turn Codex's own app last showed (`thread/readState/changed`).
  Hook runs (`hook/started`, `hook/completed`) and hook-prompt items draw
  nothing: a hook's effect reaches the conversation itself (a blocked call's
  output names the hook), as for Claude. Nor do sleep and
  function-call-output items, nor a subagent's `completed` activity: its own
  turn end ends it. The notifications amux never draws
  (`DROPPED_NOTIFICATIONS`: hooks, tool-call progress, patch updates, app
  and environment changes, and the rest) are opted out of at `initialize`
  (`optOutNotificationMethods`) and dropped should Codex send them anyway.
- **Agent messages** go to Codex with `thread/inject_items`. Codex reports
  nothing about an injected item, so the interpreter writes the agent-message
  item itself, as it injects it. A probe of codex-cli 0.157.0 settled when the
  message counts as consumed: a running turn
  answers items injected into it before it ends, so a message injected
  mid-turn is consumed at the inject's acknowledgement; an inject into an idle
  thread is answered by an empty turn the interpreter starts for it, and is
  consumed at that turn's acknowledgement. A message that arrives before the
  thread is running is held until it is; if a prompt is waiting for the
  thread as well (a spawn's task), the held messages are injected and ride
  that prompt's turn instead of an empty one, so the model reads its task
  with them.

## ACP agents

One interpreter serves every agent that speaks the
[Agent Client Protocol](https://agentclientprotocol.com): JSON-RPC over the
agent's stdio, one session per agent. Its envelope (`AcpItem`,
`AcpSnapshot`, `AcpInput`, in `proto/amux/v1/acp.proto`) is its own and is
shared by no other kind. Which agent runs is a plain string id
(`CreateAgentRequest.provider`, the spec's `provider`), never a closed list.
[ACP agents](ACP.md) ties this interpreter to the protocol crate, the host
and the registry, and says how to add a built-in.

**Quirks.** Where agents differ inside the protocol, `interpret::acp::quirks`
picks a `Quirks` by the agent's id, each field citing the recording that
shows it; an agent a person adds gets the default, which assumes nothing
beyond ACP.

| Agent | Quirk | Recording |
|---|---|---|
| `antigravity` | A prompt sent mid-turn is folded into the running turn, so only it is offered send-now | `agy-mid_turn` |
| `antigravity` | Its task checklist arrives as `update_steps` tool calls rather than ACP `plan` updates; its `steps` input fills the plan and no tool row is drawn | |
| `grok` | `initialize` lists the `cached_token` auth method only while signed in | `grok-catalogue`, `grok-signed_out` |
| `grok` | `initialize`'s `_meta` lists the models with their efforts, and the commands, so the host's copy has them without a session | `grok-catalogue` |
| `grok` | Its question tool asks in Grok's own `_x.ai/ask_user_question`, answered with the labels picked (or the words typed) by question text | `grok-question` |
| `grok` | No `usage_update`: the context in use is `totalTokens` in each `session/update`'s `_meta`, against the running model's `totalContextTokens` from the models `initialize`, the session answer and `_x.ai/models/update` list | `grok-allow`, `grok-catalogue` |
| `grok` | Its tool servers come in `_x.ai/mcp/server_status`, each ready or unavailable with why; one whose words say it wants a sign-in ("Auth required") needs one, and the snapshot envelope's `tool_servers` carry them to the overview as Claude's and Codex's do | `grok-allow`, `grok-elicitation` |
| `grok` | Its own reviewer decides on a call between `pending_interaction` (kind `permission`) and `interaction_resolved`: meanwhile the call waits and its content, the call's description, is not its output; a call it blocks fails in words saying so, and is drawn denied | `grok-allow` |
| each | How a call to a tool server's tool is named: `mcp_<server>_<tool>` and `Run …` (`antigravity`), `<server>_<tool>` (`opencode`), `<server>__<tool>` in `use_tool`'s input (`grok`); an added agent any of these | `agy-elicitation`, `opencode-elicitation`, `grok-elicitation` |

What is generic, though only one agent shows it: a setting change's
answer is authoritative and `config_option_update` is ignored while one is
in flight (Antigravity echoes the old value first, `agy-config`);
`session/set_mode` is called only where the agent offers modes (Grok
accepts it without, `grok-config`); a thought level is found by its
option's category, not its id; a command's exit code is read from the
call's `rawOutput` under the names agents give it (`exit_code` in
Antigravity's and Grok's, `metadata.exit` in OpenCode's, with
`metadata.truncated` when OpenCode cut the output, `agy-allow`,
`opencode-allow`); a change's start line comes from Grok's diff `_meta`
(`old_line`, `new_line`, `grok-edit`) or the first hunk of OpenCode's
`rawOutput.metadata.filediff` patch (`opencode-edit`), and a change with
neither is drawn unnumbered.

**What a call keeps.** A change keeps only the lines its texts do not
share at their start and end, since no row draws the rest and OpenCode
sends the whole file on every update. When a side left is over twice
`OUTPUT_CAP`, both sides keep the same number of first lines, as many as
fit the cap on each, so what is kept is still a true part of the change,
and the diff is marked `truncated`, which the terminal draws as "… change
cut short" under the patch. Each string in a call's input over twice the
cap keeps its first cap's worth and ends in "…". A turn's end settles every call
still running, and an update the agent sends afterwards for a call it
settled is dropped rather than opening a blank running row.

**Opening and reopening.** The agent process tells the interpreter what
it launched (`Launch`: the session the last incarnation saved, the blob
folder, amux's tool server) and sends `initialize` under a fixed id
(`INITIALIZE_REQUEST`); its answer is a fact like everything else. From
it the interpreter checks the agent speaks amux's version of ACP, and
sends the session request under fixed ids of its own
(`NEW_SESSION_REQUEST`, `RESUME_REQUEST`, `LOAD_REQUEST`), as `opening`
picks how a new process opens the agent's session, the one it knows or
else the one saved: `session/resume` where offered, else `session/load`;
a fork for the first process of an agent forked from its parent's session,
where the agent offers `session/fork`, or continuing a chat from outside
amux, where it offers `session/load` too; a new session only when there is none to
reopen. Each request of the opening has 60 seconds (`ANSWER_WAIT_MS`,
from the first tick heard for `initialize`) to be answered, after which
the agent is unstarted (`Unstarted`) in words naming the request. A fresh
conversation is never passed off as a reopened one: an agent offering
neither cannot continue a conversation in a new process, so `holds` reports
it (`unresumable`) once it has a session and it never suspends, and should
its process end anyway, the next one exits at its `initialize` answer
(`Opening::Unresumable`) with `UNRESUMABLE` as the cause, and sends no
session request. Likewise a refused resume or load ends the
incarnation and opens nothing in its place, so an agent's session never
changes under it. A refused or unreadable `initialize`, a refused session,
or a new session's answer naming no session, ends the incarnation with the
agent's words, except a session refused `AUTH_REQUIRED`: the agent does not
end but waits, idle and signed out (the snapshot's sign-in and a blocked
notice say so, as for Claude), holding every prompt and message in its
queue. Each prompt that arrives while it waits asks again, one ask at a
time; a prompt that arrives while an ask is in flight has it asked once
more if refused, since the person may have signed in after it went. The
interpreter sends the very request that was refused, so a refused resume
or load is asked again as itself and never becomes a new session. Once the session opens, the agent is signed in and
the queue drains in order. The agent's host takes the sign-in its agents
meet as its word on the provider (a conversation's newer than the helper's
last ask), and publishes its entry as soon as an ingest step brings an ACP
snapshot whose sign-in disagrees with it.

**What the agent process does.** It starts the agent's command and
arguments over stdio and sends `initialize` (elicitation forms and links,
no files or terminals). Each session the interpreter opens is given amux's
tool server as a stdio MCP entry and, where the agent takes more folders,
the agent's blob folder. A prompt with attachments is an `AcpPrompt`
effect, carrying what `initialize` said the prompt takes: the agent
process puts each attachment's element at its place in the text, then an
image's bytes as an image block and a file's contents as an embedded
resource where the agent takes them. The interpreter refuses an image
at once for an agent that said it takes none (Grok before 1.0.89,
`grok-image`); the answer is read again from each process, as it changes
with the agent's version. A line the agent writes on stderr reaches the
interpreter as an `Agent`-channel fact, which is logged and never drawn:
agents write there freely.

**What a reply presents.** A non-text block in an agent's message is
something the agent shows: an image or audio block is decoded and written
as a blob with the step, and an embedded resource is stored the same way as
a file, each an attachment at its place in the message's text. A
`resource_link` goes in as its name and URI, a local file's too: storing a
file the agent only names would read it unasked into blobs the agent reads
and every device is sent. When a message completes, the words
between its attachments go through the element reader, so an element the
model wrote is an attachment too. A call to amux's `attach_file` tool carries the
attachment its element names. What a tool call holds is never an
attachment ([Attachments](ATTACHMENTS.md#bytes-and-metadata)).

**Replay.** `session/load` replays the whole conversation before it
answers, with no marker (`agy-load`, `opencode-load`, `grok-load`). Until
this process's session answer comes, the interpreter draws nothing of the
conversation (messages, thoughts, calls, notices, compactions) and applies
only what describes the session: commands, settings, usage, title, plan.
`session/resume` replays nothing. The exception is an agent continuing a
chat from outside amux (`agy-fork`, `opencode-fork`): it forks the chat and
loads the copy, and that replay is its history. It is drawn as live updates
are, a turn to each of the person's messages, dated to when the chat was last
used where that is known, since ACP gives no times, and a plan in it is ignored. OpenCode replays during the
fork too; only the load's is drawn.

**Settings.** The create config's model, effort and mode, and every pick a
person makes, are what amux wants the session to have. When a session opens
(new or reopened), each one it lacks is sent again under
`amux-apply-<option>`, since Antigravity reopens on its defaults
(`agy-load`) where Grok keeps them (`grok-load`). They go one at a time,
model first, then effort, then mode, each checked against the options in
the previous answer, since the efforts offered change with the model; a
value no longer offered is dropped. The agent starts, and the first prompt
goes, only once they have settled. A person's change goes as
`amux-set-<n>`; one before the session opens waits for it. The latest pick
for a setting is the one wanted: a refusal of an older pick leaves a newer
one standing, and a refused pick with none newer falls back to the
session's value. A pick of none returns to the value the first session
started with. The permission is the
agent's own; amux sets none and remembers no permission answer.

**Queue.** The interpreter holds the queue. A prompt is `session/prompt`
under `amux-prompt-<input id>`, and its row is drawn as it is sent, since
ACP reflects no prompt. A prompt typed while one runs waits for that
prompt's answer. Send-now is refused for an agent not known to steer; for
one that is, the queued prompt is sent at once, and the earlier prompt's
answer, coming first, draws the steer while the turn goes on under the
later one. A send-now the agent refuses goes back to waiting, with an error
row giving the agent's words. Agent messages are queued and sent as prompts the same way,
labelled with their sender, their row drawn as their prompt is sent (so a
message that waited behind a running turn opens the next one, as a
person's prompt does), and consumed at their prompt's answer, or
when the process ends before it. An accepted agent message cannot be
withdrawn; only a person's queued prompt can.

**Turns.** A turn ends at the answer to its last prompt: `end_turn`
completes it, `cancelled` interrupts it (stopped, after a stop), `refusal`
completes it with a refusal notice, `max_tokens` and `max_turn_requests`
complete it with a notice saying which limit stopped it (a stop at a limit
is not a failure), an error fails it with an error row and the error's
words on the turn's record. The prompt or agent message sent is the
turn's opener, and each steer the agent took into it is named on its record. The context
meter comes from `usage_update`, and what the turn spent from the `usage` on the prompt's answer.
Antigravity counts thoughts inside the output there and OpenCode beside it, so output is the total
less input and cache. Calls still running at the turn's end are cancelled and
its asks dismissed.

**Cancel.** An interrupt or stop sends `session/cancel`, a notification,
and answers every open ask of the turn cancelled at once, as ACP requires;
an ask that arrives while the turn is cancelling is answered cancelled and
never opened.
Chunks keep arriving until the `cancelled` answer (`agy-cancel`,
`grok-cancel`) and are drawn.

**Asks.** An ask's key is amux's own (`ask-<n>`, counted across the
agent's processes) and its JSON-RPC request id is kept beside it for the
reply and for cancelling: a later process may reuse a request id, and an
answer meant for an ask of an earlier process must never reach it.
`session/request_permission` opens an ask on the call's own row
offering exactly the agent's options; an answer names one by id, and an
allow-always one is a session grant (`opencode-allow_always`). A request
for one of amux's own tools is answered allow once at once and opens no
ask (an agent offering no allow once is asked as for any call, since an
allow always nobody chose would be a session grant), recognised by the agent's naming quirk from the call's earlier title
and the request's title, name and input (OpenCode retitles a call in its
request, `opencode-allow`); `attach_file` asks, as it does in Claude, since it
copies a file the agent names to where the agent reads unasked.
`elicitation/create` opens a form or link ask row. A field whose choices
are a `oneOf` of constants with titles (as Antigravity's questions are,
`agy-question`), or an array whose `items` are an `anyOf` of them (ACP's
titled multi-select), is offered as a choice of the titles, one or several,
and the answer sends the agent the constant of each title picked, so no
client reads such a field as typed text. Each option's constant is its
identity: two titled alike read apart, and a default starts on its titles. Grok's `_x.ai/ask_user_question` opens a question ask on
the tool's row, one question per question it sends, each taking one answer
or several as it says, with typed words allowed. The answer is Grok's own
shape, `{"outcome": "accepted", "answers": {<question>: <label> | [<labels>]}}`,
read from what Grok 1.0.92 accepted live since it is not published; a
question nobody answered is left out, and an ask with every question
skipped is answered `cancelled`, which Grok tells its model as declined.
(Grok's `skip_interview` ends its plan interview, a different thing, and
is never sent.) A form, link or question names the call it comes from
(`toolCallId`), a question tool's: that call is emitted naming the ask's
item (`AcpTool.ask_item_key`), from the ask on, and clients draw the ask's
row alone for both (`agy-question`, `grok-question`). The call's item stays
a tool item, since an item's key never changes arm. Replying instead
withdraws the ask, cancels the turn and queues the words; the turn ends
completed, the ask's item its answer.

**What is not read.** A vendor method (`_` prefix) that is any other
request is answered "method not found" at once, Grok's tool-server forms
included (`grok-elicitation`, `_x.ai/mcp/elicit`), since the answer they
would take was never recorded. A vendor notification on
`acp_protocol::EXTENSIONS` is dropped by name, except Grok's automatic
compaction report (`grok-compact`), which draws a compaction; one not on the
list is logged and never drawn. Requests for files or terminals, which amux
does not offer, are refused and logged. Anything else unknown draws an
unrecognized row, and a request is refused. A test replays every recording
and fails on an unrecognized row or a vendor method off the list.

## Provider transport

The messages themselves are in the protocol crates, described with these in
[the provider crates](PROVIDER_CRATES.md).

| Where | What it holds | Who uses it |
|---|---|---|
| [`agent::claude`](../crates/agent/src/claude.rs) | Hosting Claude Code: launch settings and the environment scrub (`launch`), and whether a session exists to resume (`history`) | The agent process |
| [`agent::provider`](../crates/agent/src/provider.rs) | Starting each provider child; Claude, the Codex app server and ACP agents on its stdin and stdout, each message a line carried as bytes | The agent process, and the catalogue probe |
| [`agent::acp`](../crates/agent/src/acp.rs) | Hosting an ACP agent over its stdio: `initialize`, and prompts with their attachments as content blocks | The agent process, and the catalogue helper (`amux internal catalogue`), which sends `initialize` only |

## Recordings and re-recording

The interpreters are tested against real provider traffic, recorded in the
live lane with amux's own agent driving the provider, and sanitized so it
replays offline:

Each kind's corpus sits beside the goldens that replay it, under
`crates/interpret/fixtures/<kind>/`:

| Folder | Recordings |
|---|---|
| [`claude/live/<scenario>/`](../crates/interpret/fixtures/claude/live/README.md) | The whole Claude corpus |
| [`codex/live/<scenario>/`](../crates/interpret/fixtures/codex/live/README.md) | The whole Codex corpus |
| [`acp/live/<agent>-<scenario>/`](../crates/interpret/fixtures/acp/live) | Each built-in ACP agent's corpus, prefixed by its id (`agy`, `opencode`, `grok`) |

The probes that record and join them, `claude-probe`, `codex-probe` and
`acp-probe`, are
binaries of [`qualification`](../crates/qualification/src/lib.rs), with
the recording manifests and sanitizer they share in its `recording` module.

A recording is a directory holding `manifest.json` (the provider, version and
model it was recorded with, its content hashes, the fields it observed, and
its verifications), `io.jsonl` (every line in both directions, with its time)
and `spawn.jsonl`. Captures are sanitized with the shared redaction rules:
machine paths, credentials and personal identifiers become placeholders, while
provider ids, timestamps, payloads and ordering are kept.

A recording may be edited after it was made when amux renames something of
its own that the provider only echoes back, such as one of amux's tools: the
edit is a plain rename, the content hashes are taken again, and
`provider_extra.edited` in the manifest says what changed. Anything the
provider itself decides is only ever re-recorded.

An interpreter fixture names its recording by a relative path and a format
(`claude_io`, `codex_io` or `acp_io`), so the same bytes feed the provider fakes' conformance tests, the protocol crates'
corpus checks and the interpreter goldens.

### Re-recording

The probes run the real provider under your own login, so they are never
part of an ordinary test run.

```sh
# Claude: run its live scenarios, then join each passing capture.
just live claude <scenario>...
cargo run -p qualification --bin claude-probe -- join target/live/recordings/claude/<scenario> <name>

# Codex, the same way.
just live codex <scenario>...
cargo run -p qualification --bin codex-probe -- join target/live/recordings/codex/<scenario> <name>

# ACP agents by id and scenarios, each a comma-separated list or `all`: a
# scenario that runs to its end joins the corpus itself.
just live acp <agent>[,<agent>...] <scenario>[,<scenario>...]
```

The probe stands in for the provider on the lane's `PATH` and runs the real
one past it: a hard link to the probe (or a copy, where the volume takes no
link) named as the provider with the platform's executable suffix, which the
daemon finds as it finds any provider, so nothing is a symbolic link or needs
an execute bit. On Windows `just live` runs the lane as a Buck2 test, in
`forge`'s non-interactive session under your own profile, so the daemon
and agents it starts open no windows on the desktop. A live Codex agent runs on your account's default model
in a Codex home holding only your login, with a config of its own where its
scenario names one (a tool server, a provider, web search). A live Claude
agent reads only project settings and the tool servers its scenario names
(`--setting-sources project --strict-mcp-config`), so your own plugins,
skills, agents, permission rules and connected accounts stay out of the
recording.

After re-recording, run the corpus checks and review the diffs:

```sh
just test-crate claude-protocol
just test-crate provider-fakes
just test //crates/codex-protocol:
INTERPRET_UPDATE_GOLDENS=1 just test-crate interpret   # then review the golden diff
```

## Goldens

A fixture under `crates/interpret/fixtures/<kind>/` is a JSON file: what it
shows (`about`), a spec, an optional recording, authored events (facts,
inputs, ticks, checkpoints, with expected replies, phases, queues and asks),
and what may be left over at the end. Recorded events run first; authored
events that must come before them go in a `prelude`. The rendered emission is
the golden beside it, `<name>.golden`, written only when
`INTERPRET_UPDATE_GOLDENS=1` is set. The format is documented at the top of
[`golden.rs`](../crates/interpret/src/golden.rs).

Every run also checks the invariants every journal obeys
(`interpret::check_invariants`): the first frame is a starting snapshot with
the unknown body and no items; a key appears once per step and never changes
arm; no item reopens after its final revision; appends go only to the newest
open item; every open ask points at an item that exists; the queue drains
and every stream ends complete, unless the fixture says otherwise. Each
provider subagent's items are held to the same, within its own chat, and its
run too: its first part has a start, it ends with no item streaming, and
nothing follows its end unless a new start continues it. And it checks the
checkpoint property described [above](#checkpoints), for the agent and for
each of its subagents.

A golden prints each subagent's part after the agent's own, every line under
`agent sub-<first eight hex digits of its id>`: its start (the provider's id
for it, the call that started it as `host/<key>` or `sub-…/<key>`, and its
title), its items, appends and snapshot as the agent's own are printed, and
its end. A fixture addresses a subagent with a `child_input` action, which is
an `input` naming the subagent by the provider's id for it:
`{"child_input": {"child": "a1b2", "id": "ans1", "answer": {...}}}`. The test
kind's [`subagents` fixture](../crates/interpret/fixtures/core/subagents.json)
shows both.

```sh
just test //crates/interpret:
```

## The coverage test

[`crates/interpret/tests/coverage.rs`](../crates/interpret/tests/coverage.rs)
ties the interpreters to the chat vocabulary's catalogue of what a chat can
show. The catalogue is encoded in
[`vocabulary.toml`](../crates/interpret/tests/vocabulary.toml) beside it: one
entry per catalogue row, with each kind's availability mark (`full`,
`partial`, `none` or `na`), the carriers that hold the row, and the pattern a
golden line must match. The test enforces that:

- the file holds all 31 catalogue rows, in order;
- a row a kind can show (`full` or `partial`) names at least one carrier, as
  `item:<arm>[.<field>…]` in the kind's item body, `snapshot:<field>` in its
  snapshot body, `envelope:<field>[.<field>…]` in the `Snapshot` envelope
  every kind shares (`envelope:jobs`, `envelope:status.settings.model`) or
  `ask:<arm>` in its ask, and each carrier is a real field,
  checked against the wire schema's descriptors;
- such a row has a golden pattern, and some line of some golden under
  `fixtures/<kind>/` contains every string in it and none of the strings
  prefixed with `!`;
- a row a kind cannot show (`none` or `na`) names no carriers and no goldens.

A change to what a kind can show is therefore a change to `vocabulary.toml`,
to the kind's bodies and to a golden, together. Run it on its own with
`scripts/buck2 run //crates/interpret:integration -- ^coverage::`.

## Adding or changing an interpreter

- Keep every rule about a provider's facts in its module, and state the
  inference rules in the module's documentation.
- Read and write provider messages through the protocol crate. When the
  interpreter needs something the crate does not type yet, add it there
  first, with the recording corpus still decoding strictly.
- Put everything a restart must continue from in `State`; the checkpoint
  property will catch what is missing.
- Give every item a key derived from the provider's own ids, stable across
  re-emission and across incarnations.
- When a snapshot body gains a field, give it an unknown in `unknown.rs`.
- Record the behaviour you depend on in a live scenario and join it (see
  [Re-recording](#re-recording)), point a fixture at the recording, and author fixtures only for what no recording
  can show.
- Update `vocabulary.toml` and a golden when the change affects what a chat
  can show, and the client's per-kind layer when a body changes (see
  [the client](CLIENT.md)).
