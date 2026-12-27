# The client library

*For developers changing either client, or the shared crates both clients link.*

amux has two rich clients, the terminal client ([TERMINAL.md](TERMINAL.md)) and the iPhone app
([IOS.md](IOS.md)); the desktop app ([DESKTOP_UI.md](DESKTOP_UI.md)) and the browser extension ([BROWSER.md](BROWSER.md)) link the same crates. Both are thin shells over one Rust library: a pure model of an open chat and of the fleet,
a driver that owns the streams and does every piece of I/O, and a set of views that turn the model into plain
content values. Each client composes those values in its own layout and owns only what is ephemeral: panes,
scroll position, focus, drafts and which rows are expanded. A client hands its unsent drafts to the fleet driver, which keeps them
with its own machine's daemon (`UpdateDraft`, `GetDraft`) so a draft outlives the chat and the client; they never
leave that machine. The list of agents marks those with one (`FleetCard.draft`): it asks the daemon for them
(`ListDrafts`) as the person comes to the app, and the chats the client holds keep that current. Saves to one agent go in order, the newest winning, and a chat reads its draft only after them,
so one reopened at once finds what was left in it. A deleted
agent's draft goes with it: the daemon forgets it when the agent is deleted (its children too) or removed by
retention, here or on the host that ran it, and the terminal client saves nothing for a chat that closed because
its agent was deleted.

Three rules shape the library:

- **A client talks only to its local runtime.** It calls the services of the profile on its own machine: it reads
  from that node's copy of the fleet, and addresses every act to the host that owns the agent, which the node
  carries there unread. A client never opens a store, never dials another host, never holds a cursor, and never
  reads disk.
- **Per-kind knowledge lives in one thin layer.** The model knows an agent's kind (Claude, Codex, an ACP
  agent) only where it decodes a snapshot or item body, or builds the input in a kind's
  arm. Everything above that works on kind-neutral facts; the views read the decoded bodies to produce typed rows
  and cards. What an agent can do is its `AgentCapabilities` (on its snapshot, else what its host's
  `ProviderOnHost` lists for its provider), and how a provider is named, started and signed in to is that host's `ProviderDescriptor`
  ([the wire](WIRE.md#capabilities)); a client never decides either by matching a kind or a provider id.
  `just client-kind-check` holds the client crates to this: it lists every place in them that still matches a
  kind or a provider's name, each with why, and fails on any other.
- **Nothing is persisted.** Every value the model holds can be re-served by the runtime, so the model is never
  saved, checkpointed or restored. Closing a chat narrows its session to the few rows the fleet keeps, or drops it
  for an exited agent; opening it again pages or rebuilds the rest from the runtime's rows.

## The crates

| Crate | What it owns |
|---|---|
| [`client`](../crates/client/src/lib.rs) | The client library every client calls its node through: the generated stubs, over the profile socket on the desktop or in memory on the phone, sorted by who answers. |
| [`ui-state`](../crates/ui-state/src/lib.rs) | `SessionState` (one open chat) and `FleetState` (the inventory), updated by messages. No I/O, no clock, no handles. Also the plain shared values ([`model.rs`](../crates/ui-state/src/model.rs)): `Key`, `AgentKey`, `Attention`, `Connection`, `BlobStatus`, `Composer`, `Waiting`, `JobStop`, `PhaseView`, `Activity`, `InputState`, from which the Swift mirrors are generated. |
| [`ui-format`](../crates/ui-format/src/lib.rs) | Feature-free formatting values: parsed markdown, code tokens, patch hunks, changed-word ranges, file links, terminal cells, message segments, draft runs, in-file search and code scopes. |
| [`app-core`](../crates/app-core/src/lib.rs) | Pure state and view projection shared across all four apps: chat rows, asks, composer, overview, settings, fleet, files, reviews, previews, terminals, devices, setup and usage. |
| [`app-driver`](../crates/app-driver/src/lib.rs) | Runs an app's core (`app-desk`, `app-phone`, `app-term`) against a daemon: subscribes, reconnects, pages, sends, fetches blobs, and posts results back into the core. |
| [`replay-support`](../crates/replay-support/src/lib.rs) | Replaying a report's records through the daemon core and the session state. |
| [`redaction`](../crates/redaction/src/lib.rs) | The structural redactor for free text and JSON in our logs and in provider recordings. |

The terminal client ([`tui`](../crates/tui/src/lib.rs)) and the native app bridge
([`app-bridge`](../crates/app-bridge/src/lib.rs)) sit on top. The dependency policy
(`scripts/check-dependency-policy.py`, run by `just dependency-policy`) holds the shape: `client`,
`ui-state`, `ui-format`, `app-core`, `app-desk`, `app-phone`, `app-term`, `app-driver` and `tui` may not link the daemon (`node`), its `store`, the
interpreters (`interpret`), the agent process (`agent`) or any provider crate, directly or through another crate.
Among amux's own crates, `ui-state` links only `wire`; `ui-format` adds `attachments` and `preview`; `app-core`
stays pure and runtime-free; `app-driver` adds `client`.

Every value the views return for drawing derives UniFFI types, and `uniffi-bindgen` generates the Swift and Kotlin
bindings at build time from the Rust definitions, so there is one definition of each. [EMBEDDED.md](EMBEDDED.md)
covers the bridge.

## The client seam

[`client::Client`](../crates/client/src/lib.rs) is attached to one node, over the profile's socket
(`Client::connect(path, surface)`) or called in memory (`Client::in_memory(service, surface)`, the phone's
runtime, whose entry routes and carries a call as a socket's does). Both ride the same generated stubs, so a
call reads the same either way. What it offers is sorted by who answers:

- **Local services**, answered from the node's own copy of the fleet: `inventory()` (the fleet, names resolved),
  `sessions()` (the conversations this node holds), `drafts()` (what this machine's person has typed and not
  sent) and `admin()` (the profile's administration: its identity, pairing and its paired hosts, sign-in
  offers, sign-out, dumps and reports).
- **Host services**, answered by the host that owns what they act on: `host(id)` (what it offers, pinning a
  folder, making an agent there) and `agent(row)` (every act on one agent, addressed to its host with its id
  taken from the same row). There is no other way to build a host service's stub, so no call is made without
  saying which host. The node passes a call addressed to another host on to it unread.
- **Tunnels**, TCP connections to a device's own loopback: `tunnels(host_id)` gives
  that device's [`client::tunnels::Tunnels`](../crates/client/src/tunnels.rs), whose `connect` opens one
  connection and whose `Connection::pump` carries it, and the module's `forward` and `socks` listeners serve
  every front end, `amux tunnel`, `amux forward` and the apps' preview proxy alike. On a socket, a device's
  tunnels ride a channel of their own with large flow-control windows, so a connection nobody reads stalls none
  of the client's other calls ([tunnels](TUNNELS.md)).

Every call names the client it is (`Surface`), which the node counts and the owning host records as where the
act came from. The socket's channel redials on the next call after the connection drops, so a client outlives a
daemon restart; an open stream ends and its reader subscribes again. Streams come back as `EventStream<T>`, a
boxed stream of `Result<T, RpcError>`.

The installation has its own, [`client::Installation`](../crates/client/src/installation.rs): the
`InstallationService` calls (what is running, stopping the daemon, listing, streaming, creating, binding,
renaming and deleting profiles, the daemon-run sign-in and its answer, the everyday settings, the onboarding steps and their answers, and a
one-time web sign-in link), over the front door (`<root>/amux.sock`) or called in memory where
the installation runs in the client's own process, and `open_profile`, which hands back a `Client` of that
profile's node. A client manages profiles the same way whichever runtime it has.

The command line is a client like the others: every command that reaches the daemon opens the front door as an
`Installation` and the selected profile as a `Client`, both naming the terminal, and says a failed call in the
words `RpcError` gives it. Three paths stay outside the library because none is a client's call.
`amux internal browser` forwards the browser extension's calls unread, as raw gRPC to the socket and authority
each names ([BROWSER.md](BROWSER.md)); only its own question, which socket a profile has, goes through
`Installation`. `amux server stop` and `amux update` ask the supervisor on its own socket, which is not the
daemon's. And `amux internal mcp` is the agent's tool server, which calls on that agent's own `tools.sock` from
the `agent` crate, the socket being the caller's identity.

`RpcError` has two cases, and the difference matters for inputs:

| Case | Meaning |
|---|---|
| `Transport(String)` | The runtime could not be reached, or the connection failed before the answer. Whether the call took effect is unknown. |
| `Refused(wire::Error)` | The runtime answered with an error, a `google.rpc.Status`; `code()` returns its gRPC code and `reason()` the amux reason its `ErrorInfo` names, if any. |

A gRPC status that carries the runtime's error in its details is that error. A failure with no status from
the server (the connection could not be made, or broke under the call) is a transport failure, and so is a
server saying it is unavailable, as a stopping profile does. Any other status the server sent without the details
keeps its own code and words.

## Session state

![Composition, not inheritance: the state never knows a kind except through the thin layer that decodes its snapshot body; nothing in it is persisted, because the runtime can re-serve every input it was built from.](figures/fleet-and-session.svg)

[`SessionState`](../crates/ui-state/src/session.rs) is one open chat. It is built from the agent's inventory
entry and the window's cap with `SessionState::new(agent, cap)` and changes only through `update(msg)`. Its
parts:

- **The entry and host.** The agent's inventory row (lifecycle, phase, incarnation, exit cause and its detail)
  and its host's entry, both fed from the fleet.
- **`AgentState`**, the newest snapshot decoded. What every kind says the same way (phase, working-on, the
  settings, the model's display name, sign-in, background jobs, the catalogue's hash, capabilities, the context
  meter, tool servers) is read from the snapshot's envelope. [`body.rs`](../crates/ui-state/src/body.rs) is the
  thin per-kind layer: `decode_snapshot` reads a `ClaudeSnapshot`, a `CodexSnapshot` or an `AcpSnapshot` into one
  shape for the rest (open asks, tasks, usage, Codex's approval policy).
  The offered
  models and commands come from the catalogue the snapshot names. The driver reads it as a blob, `GetBlob` with the
  agent and the hash the snapshot names, only while a chat shows the session, never for a session held for a
  fleet row, and keeps every catalogue it fetched under the hash it asked for, for the fleet's sessions, so each
  version is fetched once; it reaches the state as `Msg::Catalogue` with that hash. A fetch that failed, as one
  does while the agent's host cannot be reached, is asked again when the stream says `CaughtUp` or the chat is
  opened again, not at every event in between. Fetches can answer out of order, so the state never replaces a held catalogue the newest
  snapshot names with one it does not name; any other catalogue is kept as it arrives. A field the provider has not
  reported stays at its explicit unknown. Open asks keep the provider's own shape as `OpenAsk::Claude`,
  `OpenAsk::Codex` or `OpenAsk::Acp`.
- **`Transcript`**, the window of items by order, and the rows that arrived above it while the reader was in
  history. See [the transcript window](#the-transcript-window).
- **Whether the reader follows** the newest row, as the client last said. It is the one fact about the view the
  state is told, because the window's rules depend on it.
- **`Inputs`**, what this client sent during this open and what became of each input. Only the sender can know
  this, so it is the one thing the state holds that is not in the runtime's rows.
- **Connection flags**: `caught_up`, whether the stream is detached, and the `Connection` to the local runtime
  (`Connecting`, `Live`, `Reconnecting`).
- **Blob status** for each attachment hash the driver fetched.

It holds no other view state, no rows and no effects, and it never reads a clock: anything timed takes the
caller's `now_ms`.

### Messages

The driver forwards everything as a [`Msg`](../crates/ui-state/src/session.rs):

| Message | Effect |
|---|---|
| `Event(SessionEvent)` | A Snapshot overwrites `AgentState`; an Item or Append goes into the transcript; CaughtUp, Lagged, Reset and Detached move the connection flags. |
| `Entries { entries, exhausted, .. }` | An older page of outline entries (items, and finished turns as their records) merged under the window. A page requested before a Reset's swap is dropped. |
| `Connection(Connection)` | The driver's connection to the runtime. `Reconnecting` clears `caught_up`. |
| `Send(Input)` | This client is sending an input; its optimistic row exists from now. |
| `Sent(id, InputOutcome)` | The verdict (`Reply(SendInputResponse)`), or `Lost` when the transport failed first. |
| `Discard(id)` | The person dropped an input that was not confirmed. |
| `Entry(Agent)` / `Host(HostEntry)` | The agent's inventory row and its host, from the fleet. |
| `Blob { hash, status }` | An attachment's bytes changed state in the driver's cache. |
| `Following(bool)` | The reader left the newest row (`false`) or returned to it (`true`). A session starts following. |
| `Reloading` | The driver reopened the stream for the reload a return asked for; a fresh tail follows. |

`update` returns an `Outcome`: `changed` lists every row key whose row may differ (including every member of a
run whose attributes moved, and nothing else), `need_get` names an Append to a held item at another revision than its base,
`reloaded` says a Reset's or a reload's transcript was swapped in, `session` says something outside the rows
moved, and `reload` asks the driver to reopen the stream with a fresh tail.

### The transcript window

A [`Transcript`](../crates/ui-state/src/transcript.rs) is a contiguous window: every item the client holds with
order in `[oldest_held, head]`. Each item is decoded once per revision into a `Held` (the item, its decoded
`ItemBody`, and its kind-neutral `ItemClass`). The rules:

- An item above the head appends. Inside the window it overwrites the held item with the same key only if its
  revision is higher, and is otherwise ignored; that absorbs the overlap between the runtime's store read and its broadcast.
  An item below `oldest_held` is dropped, because a page brings the current version if the reader ever scrolls
  there.
- Pages only extend the low edge.
- While the reader follows, the window keeps the newest rows up to its cap and drops older rows from its top as
  live rows arrive, so a chat left open under a flood holds a bounded set. The dropped rows' key, input-id
  and run entries go with them, a later revision of a dropped key is ignored like any row below the
  window, and the run at the new low edge reads `open_below`. The rows stay in the runtime's store and come back
  only by paging from the low edge.
- While the reader is in history, nothing is dropped and the window's head does not move. A row above the head
  is held by the session apart from the window; revisions and appends to rows inside the window still apply,
  and appends to a held row apply to it. The snapshot, asks, queue and inputs stay live, and the activity line
  reads the held rows, so the composer and ask cards stay current. `arrivals_held()` reports that rows are held,
  and both clients show their new-activity affordance from it. The held rows continue the window without a gap
  and are bounded by the cap: past it, or past a gap, the session stops holding and remembers only that the
  head moved on.
- Returning to the newest row releases the held rows into the window when they are all held, and trims the
  window back to the cap, which fetches nothing; a window grown past the cap by paging with few rows held is
  released and trimmed the same way. When the head moved on instead, the return sets `reload`: the driver
  reopens the subscription with a fresh tail, the fresh window is built apart and swapped in at CaughtUp exactly
  as a Reset's is, the old window stays on screen until then, and the swap reports `reloaded`.
- Nothing is paged downward, and no live row lands outside the window except into the held rows.
- `has_older()` is true while the oldest held order is above 1 and neither a page came back exhausted nor the
  window was trimmed since. Orders start at one and are dense, so a window that reaches order one has everything.
- The window also indexes items by input id (a prompt's reflection).
- **The marks** (`Transcript::marks`) are the orders of the person's messages over the whole chat, the window or
  not: what the opening said, with each item from a person added as it arrives, held ones among them.
  `message_preview(order)` reads one the window holds. A Reset's or a reload's marks are swapped in with its
  rows, and once a page comes back exhausted the marks below the oldest row held go: those messages were trimmed
  while the chat was open. `None` is a copy that was never told, and a client then shows none.
- **The running turn is one unit**, as an opening carries it: what opened and steered it, its earlier
  work, and its newest items. A chat that opened on it mid-way holds a gap where the earlier work is: between the
  turn's first order and the head the orders not held form at most one stretch (`Transcript::running_gap`), and
  the only items held inside it are the turn's steers; above it every order is held. `check()` checks this. The
  feed draws the gap as one row (below); expanding it reads the earlier work from the turn's top with
  `open_turn` as opening a finished turn does, each page landing in the gap, and from the first page the window
  keeps all of the turn (`HeldTurn::kept`) until the reader closes it, which lets the earlier work go again,
  keeping the turn's newest 24 items (`wire::RUNNING_TURN_TAIL`). A live revision of an item in the gap (a command
  that began before the tail and ends now) is kept apart only while a page of that work is on its way (the driver
  sends `Msg::TurnAsked` before each `ListItems`), for the page to merge where its owner answered before the
  revision, even when the turn ends before the page lands; with no page out it is dropped, since a page asked for
  later carries it, and the page landing, failing or the reader closing the turn lets go of what was kept for it.
  While the reader follows, the cap counts each
  held item of the running turn and trims its oldest work into the gap, never its first item or what opened and
  steered it; a turn the reader expanded is not trimmed. The trim gives up that work before the last 24 entries
  below the running turn and keeps the turn's newest 24 items before any of those, the shape a chat opens with,
  so a long turn streaming in never trims away the turns above it for steps a run under way does not draw (a
  client paging for rows above the screen would fetch them again for the next item to trim). When the turn ends it folds as any turn, unless the reader is in history (below, under Finished turns fold). No run spans
  a gap. A re-tail lets go of the running turn's work below its newest items, which may have been revised while
  the stream was down (a step that was running then and has ended since), whether or not those items meet the
  window: it holds then what a chat opening now would. While the reader is in history the window stays as they
  see it, and their return reloads it.

**Runs.** A run is two or more consecutive held tool items whose class says they only looked (a read, search,
listing, fetch or web search, each by its verb). [`RunIndex`](../crates/ui-state/src/transcript.rs) keeps run
membership current on every message rather than rediscovering it per frame: an item at the head extends the
last run in place; a change inside the window rebuilds only the runs around it. `RunIndex::rebuild` is the
oracle the incremental upkeep is tested against. A run whose oldest member is the oldest held item while older
history exists is `open_below`: it may continue below the window.

A call's class, including the verb a look is drawn with, is a per-kind fact the interpreter sets from native
tool kinds, never a text rule in a view; once it is set, run detection and the rows are kind-independent. So is
a Claude call's input: the interpreter reads Claude's JSON once into a `ClaudeToolInput`, which names what the call is
about (its file, pattern, address, command line) and has an arm for each tool a view draws its own way (a
shell command, a file edit or write with its replacements, a subagent, task-list bookkeeping, a web fetch or
search), with Claude's JSON kept only for any other tool. A finished edit carries the hunks Claude reported. No
view parses a call's JSON or matches on its tool's name.

### Reading the state

The state answers the questions every client asks, so no client re-derives them:

| Method | Answer |
|---|---|
| `can_send()` | Caught up, the entry does not say exited, and the agent is not a provider subagent. Drafting is never gated. |
| `composer()` | `Send`; `Resume` for an exited agent that can be resumed (`capabilities().resumable`; the draft becomes the next incarnation's first prompt), `Ended` for one that cannot (no text box, and a fresh conversation is never passed off as a resume); `Waiting(Waiting)` with `CatchingUp`, `Detached` or `Reconnecting`: the chat is not current, so nothing sends and the draft stays in the composer; or `Native { stop }` for a provider subagent (see below). |
| `native()`, `native_stop()` | Whether the agent is a subagent its parent's provider runs (`Agent.native`), and its Stop: a `JobStop` from its own job in its snapshot's background jobs, the one of kind `SUBAGENT` keyed by the provider's id for it. Offered while listed and not stopping, `Stopping` once a stop went, `Refused` with the provider's words, and `Unavailable` once it ended or when it is not listed. |
| `phase()` | `PhaseView`: lifecycle from the entry, everything else from the snapshot. |
| `open_asks()` | The asks to draw, head first. Before CaughtUp an ask is drawn only if the entry says needs-you, so an ask answered on another device does not flash from a cached snapshot and vanish. |
| `activity()` | The activity line, derived from the newest items and the phase, with when what it names began and when the turn began; each client counts the elapsed time from those with its own clock (see [the chat vocabulary](CHAT_VOCABULARY.md)). |
| `queue()` | The agent's shared queue, each entry marked `mine` and `steered`. An entry this client holds as uncertain is drawn once, as not confirmed, instead. |
| `sending()`, `not_confirmed()` | This client's prompts in flight, and those whose connection dropped before a verdict. |
| `answering(ask_key)` | This client's newest answer to an ask, while its card shows it. |
| `oldest_entry()` | The page-older cursor: the oldest order the outline covers. |

The rule for which stream to believe is by owner. For what the agent is doing (phase, open asks, queue, model,
mode) the chat believes the snapshot, the interpreter's own state. For whether the process exists it believes
the entry's lifecycle, a daemon fact: a clean exit ends with a boundary item, but a killed agent writes nothing,
and only the daemon sees its lock released.

### Inputs

Each input this client sends becomes a `SentInput` with an `InputState`:

| State | Meaning |
|---|---|
| `Sent` | In flight, or accepted and waiting for its reflection. The optimistic row exists. |
| `Queued` | Accepted into the agent's queue; every snapshot lists it until it is submitted or withdrawn. |
| `Settled` | Accepted and, for a prompt, reflected by an item carrying its input id. |
| `Rejected(refusal)` | The verdict was a rejection: a `Refusal` holding the typed reason and the provider's own words when it gave any. A rejection never touches the transcript. |
| `Uncertain` | The connection dropped before a reply. |

An uncertain input is resolved from the next CaughtUp on: found in the snapshot's queue it is queued; found among
the items it is settled; this holds at CaughtUp and for each snapshot or item that arrives live after it, since
CaughtUp does not wait for the host to read all the agent wrote. Until one is found it stays uncertain and the
person decides to resend or discard it. In the chat of a sandbox that sleeps they are asked at once, since the
chat is current only when something wakes it.
By then the device's own node has sent it again three times (every input is marked as harmless to repeat,
[wire](WIRE.md)). Resend sends the same input under the same id: an agent that has it does nothing more.

Nothing is sent later on the client's own initiative, with the one exception below: a message to a sandbox
that is not up. While the chat is not current a client sends
nothing: the words stay in the composer, whose top edge says why, and the daemon-kept draft keeps them as it
keeps anything typed. A send whose host could not be reached never left either: the shared client runtime
reports it as not sent (`InputOutcome::NotSent`, with the lapse's words when a lapsed plan was why), which the
model holds as a refusal like any other, its words go back to the composer, and the composer says the host is
away; it goes when the person sends it again. A rejection with the refusal `REFUSAL_EXITED`
flips the composer to Resume for that incarnation, so a send that raced the exit keeps its draft.

Messages and settings go one at a time, in the order they were made, so a message goes to the model picked before
it. When a setting is refused, or nobody knows whether it was taken, nothing behind it goes: the messages return to
the composer ahead of what was written since, the settings behind it are dropped, and the composer says what did not
change.

**A sandbox that is not up.** A message or a setting for an agent there waits in the app, behind the same turn as
any other, and is handed to the daemon once the sandbox is awake. Handed over before, it would be a call the
daemon holds for as long as the wake takes, and an app closed meanwhile would lose it without a word. While one
waits the app wants the sandbox awake, whatever chat is in front. The chat shows it as on its way, and it is
part of the chat's draft on disk from the moment Send is pressed: an app killed at any moment opens with the
words in the box, and one that is not killed takes them out as they go. A sandbox no waiting would wake (it is
gone, or its provider refuses the key or the plan) does not hold a message: it goes, is refused at once, and its
words come back. The rule is `holds` in `app-core/src/sandboxes/chat.rs`.

An app that is ending tells the core (`HostNews::Quitting`). Every draft is then saved at once, and a message still
waiting its turn becomes part of its draft again, since it was never sent. The app ends when the core says all of it
is with the daemon (`App::saved`), or after two seconds. A phone may be ended at any time after it is put away, so
its drafts are saved as that happens. It is not suspended while anything sent is unanswered or waits
(`Core::sends`), for 25 seconds at most; then the core is told (`HostNews::Suspending`), and what still waits
goes back into the box as it does when an app ends. So nothing is sent once its person has left.

### The fleet state

[`FleetState`](../crates/ui-state/src/fleet.rs) is the inventory: hosts by id, agent rows by `AgentKey` (host
and agent id, since a parent may live on another host), and `Families` derived from parent edges. `update`
takes a `FleetMsg` (an `InventoryEvent` or a `Connection`) and returns the agent keys whose card or family
attention may differ, including every ancestor whose family ranking may move. `attention(agent)` ranks a row
`Exited < Idle < Starting < Working < NeedsYou`, and a family is as loud as its loudest member
(`family_attention`). A child whose parent is removed heads its own family until the parent returns.

After a reconnect the fleet re-lists: rows not listed again by the next CaughtUp are dropped. Agent rows stay
small (phase, since-when, git facts); what an agent is saying or running comes from its session, which the fleet
driver keeps open for every live agent (see [the fleet](#the-fleet)).

## The drivers

[`app-driver`](../crates/app-driver/src/lib.rs) and [`app-core`](../crates/app-core/src/kit/session.rs) own each agent's Subscribe stream and `Client` handle and
feed everything into `SessionState` inside the app core. It is the only place a chat does I/O. Every client gets
sessions through the shared core and driver, which hold one per live agent, so home and a chat on the same agent read the same
state and the agent is subscribed to once.

```rust
let fleet = Fleet::connect(client, SystemClock).await?;
let session = fleet.open(&agent, Window { tail: 24, cap: 200 }).await?;
let state = session.state();          // a guard; never hold it across an await
let mut changed = session.changed();  // level-triggered watch channel
// ...
fleet.close(&agent);                  // the chat left the screen
```

`Session::open(client, agent, tail, cap, clock)` subscribes with `tail` outline entries and resolves
once the Snapshot and the rows the runtime already holds are applied, up to the first CaughtUp or Detached marker
already in hand. The first render is therefore correct at once: from the runtime's own rows for an agent on this
host, and from its replica for another host's agent even while that host is away. For a replica whose source
is still taking its origin's replay, CaughtUp follows once it has.
A finished turn is one entry, its record and the items its fold draws; the running turn is one entry, its
record, what opened and steered it, and its newest items; `tail` and `cap` count entries. A chat opens with
`OPEN_TAIL_ENTRIES` (24).

| Method | What it does |
|---|---|
| `state()` | A `StateGuard` dereferencing to `SessionState`. |
| `changed()` | A `watch::Receiver<()>` marked on every change. |
| `take_changes()` | `Changes { keys, turns, reloaded, session }` since the last take, each key and turn once: what a retained list needs to reconfigure only changed cells (a turn's record moving changes the line a feed draws for it without changing an item). |
| `set_entry(agent)`, `set_host(host)` | Feed the chat its inventory row and host from the fleet. |
| `page_older()` | Fetch a page of older entries; see [paging](#paging). |
| `page_to(order)` | Stop following and page down to the person's message at `order`, 500 entries at a time, until the window holds it; false when the chat no longer goes back that far. |
| `message_previews(orders)` | What those messages and their answers start with: from the window where it holds them, the rest asked of the node at once. One nobody can give now is missing. |
| `open_turn(turn)`, `close_turn(turn)` | Read a finished turn's work the reader opened, or the running turn's earlier work, or stop; see [opening a turn](#opening-a-turn). |
| `send(input)`, `send_prompt(text, attachments)` | Send under a fresh input id; returns `Sent { id, outcome }`. |
| `resume_with(draft)` | ResumeAgent with the draft as the next incarnation's first prompt; on failure the draft is discarded from the state and handed back to the composer. |
| `withdraw(queued)`, `send_now(queued)` | Take a queued prompt back, or steer it into the running turn; send-now is refused at once for an agent whose capabilities say it does not take a prompt into a running turn. |
| `answer(input)` | Answer an ask with the input `app_core::answer_input` built. Any open ask can be answered. |
| `interrupt()` | Interrupt the turn; the agent stays live and idle. |
| `rename(name)` | amux's rename: an unreachable host fails it at once with its reason. |
| `discard(id)` | Forget an input that was not confirmed. |
| `blob(hash)`, `fetch_blob(hash)`, `put_blob(name, mime, bytes)` | Attachment bytes; see [attachments](#attachments). |
| `reviews()` | The agent's review (`app_core::review`), for its review page: `open` (a person's look, which may begin the review or take a snapshot), `read` (read-only, what following the row and sending use), file bodies of one `Comparison` (from, snapshot, view, and for since-last the base each side was shown against, so one comparison always answers the same) fetched 16 at first (`FIRST_FILES`) and then 64 at a time (`BATCH_FILES`), a comparison's file list, more lines of a file, edits all or none, read marks shown at once and put back if the host refuses, a sent review's `round` (its whole diff, every file open and fetched, found by the comments the message sent at the revisions the agent took them), and `follow(row)`, handed each row whose review id, counter or moved changed: a new review or counter reads the review again read-only, a tree that only moved marks the page stale. What it fetched is kept by request in a bounded cache, so a review already loaded reads with the host asleep, and apart from it for as long as the open page shows it, so the page never loses what it draws. |
| `ended()` | Set when the runtime refuses to serve the chat again, as when the agent was deleted. |
| `suspended()` | Whether the stream is dropped because the phone left the foreground. |
| `trace()`, `history()`, `record()` | The bounded trace, the same as wire values, and that with nothing anybody wrote: the form a report carries it in. |
| `close()` | Drops the stream. Nothing is flushed; results of calls still in flight change nothing. |

The acts that wait on the agent return `InputError::Rejected(refusal)` or `InputError::Uncertain` when they do
not take effect. `page_older` returns `PageError::OriginUnreachable` when older history is held only by the
agent's host and that host cannot be reached; the chat says so rather than showing an empty page.

**The pump.** A background task reads the stream. `Lagged` means the runtime closed the stream because this
client fell behind: the pump reopens it with a tail at once. Any other end of the stream marks the connection
`Reconnecting`, waits (250 ms, doubling to at most 5 s, back to 250 ms once a stream catches up; see
`RECONNECT_FIRST_MS` and `RECONNECT_MAX_MS`), and subscribes again with the same tail. A refusal that is not a
transport failure ends the session (`ended()`). An Append to a held item at another revision is answered with a
`GetItem` for that key before the next event is applied, so later appends meet it. The origin's presence is not the
driver's concern: Detached and CaughtUp on the stream say whether the chat is current, and the runtime's source
reconnects to the origin on its own.

[`app-core::fleet`](../crates/app-core/src/fleet/mod.rs) and [`app-driver`](../crates/app-driver/src/lib.rs) follow the same shape one level up: the driver
subscribes to the inventory and resolves once it has caught up (or once the stream ended first, in which case
the pump reconnects). Its pump treats the inventory as the session's treats a chat: after `Lagged` it subscribes
again at once, without reading as `Reconnecting`, and drops what the fresh listing no longer names at its
`CaughtUp`; any other end reconnects with the same backoff. `take_changed()` returns the agent keys that moved and `take_hosts_changed()` whether any
host did. It also holds the sessions:

| Method | What it does |
|---|---|
| `session(agent)` | The live agent's session, held off screen with 8 entries; `None` for an exited agent no chat shows, or while the session is still opening. |
| `open(agent, window)` | The same session widened to a chat's `Window { tail, cap }`: older history pages in from the local runtime up to the tail. An exited agent's session opens here. |
| `close(agent)` | The chat left the screen. The last close narrows a live agent's session back to its few rows and drops an exited agent's. Every `open` is paired with a `close`. |
| `start(host, request, first)` | Starts an agent with its first message and holds its session from then, so `open` opens its chat before its host has made it ([Starting an agent](#starting-an-agent)). |
| `set_foreground(foreground)` | The phone leaving or returning to the foreground: every session's stream is dropped, or reopened with a tail. |
| `sessions()` | Every session held. |
| `on_screen_records()` | The record of every chat on screen, which a report carries. |
| `stop(agent)` | A person's stop, addressed to the agent's host. One whose host cannot be reached (`UNAVAILABLE`, or reason `HOST_UNREACHABLE` or `PAYMENT_REQUIRED`: the node sent nothing) never left: it is held, `FleetState::stop_held` and the card's `stop_held` say so, and it goes the next time the agent's host is listed online, the failed call counting as the host away even while its row still read online (as when this client's own daemon restarts). `Stop::Held` says it was held. Rename and delete are never held. |
| `cancel_stop(agent)` | Takes a held stop back. |

**The trace.** Each driver keeps a bounded trace (between 200 and `TRACE_EVENTS` = 400 events, memory only) of
every message it applied and every act of its own (`DriverEvent`: subscribed, stream ended, backoff, re-tail,
page requested, Get, blob fetch), together with a clone of the state taken when the trace's oldest segment
began. `DriverTrace::replay()` rebuilds the final state from that start, which is what makes a report replayable
rather than only inspectable: the order this client saw things in is the one thing the runtime's rows cannot
reproduce. `history()` is that trace as wire values (`wire.ClientSessionHistory`): the start state with the rows
its window held and every value the session model keeps, each message, and each driver act as it describes itself.
`SessionState::to_wire` and `from_wire`, and the same pair on `Msg`, convert both ways, and every index over the
rows is rebuilt on the way back, so a replay starts where the client stood. A client hands its open chats'
histories to the daemon inside the dump call, and the daemon redacts each through its agent's kind and writes it
into the bundle under `client/sessions/<agent id>/` before the bundle is complete. When a transcript fails its
check, the trace is taken under the same lock as the failing message, so the dump ends at it. The fleet writes
only the structure of its state and trace (`client/fleet/state.txt`, `trace.txt`), never names, paths or status
text. See [DEBUGGING.md](DEBUGGING.md).

## Views

![Views are content values computed on demand from the state and what the reader opened; no view takes a size. The feed holds only the rows that draw, and a row's id never changes.](figures/views.svg)

Every view function in [`app-core`](../crates/app-core/src/lib.rs) takes a `SessionState` or `FleetState` plus explicit
arguments (an order range, a set of keys, an option struct, an expansion set) and returns a value. No view takes
a size, a width or a theme. Views carry typed facts; wording, wrapping, geometry, colour and animation belong to
each renderer.

A view decides; a client presents. Any judgement both clients must agree on (whether an agent needs you, how a
session ended, why a prompt was refused, what a model is called, how a setting can change, which settings the
composer mentions, what a new agent's pickers hold and what a pick there does, where a tool call stands, what a plan's
title is, which lines an edit changes, whether a form's answers can go and what they send) is computed once in a view and handed over as a
typed value, never as text: each client words it. Where a client's own choice changes what a view returns, such
as folding tool steps, the client passes the choice in as an argument. A client may read plain facts from the state
directly (a name, a path, a count the state holds), but never works out a judgement from them.

| Function | Returns |
|---|---|
| `feed(state, fold)`, `feed_changes(before, after)` | The chat as the reader has it folded: the rows that draw, in order. Every client's call. How one feed became another: the splices between the rows both hold, and the rows whose content moved. |
| `ask_card(state)` | The head ask as an `AskCard`, with its count, or `None`. |
| `answer_input(card, answer, note)`, `question_answer(card, responses)`, `reply_answer(card, words, responses)` | The input that answers the card in its kind's arm; a question's response carries its picks and its typed "Something else" words together; the person's own words instead of an answer, on a question that takes them or on any ask whose card says `reply_instead`. |
| `act_input(kind, act)`, `create_request(provider, chosen)` | The input for a prompt, withdraw, send-now, interrupt or job stop in the kind's arm (None for an act the kind has no input for), and a new agent's create request: the picked provider and the chosen settings. The runtimes and the browser bridge build their inputs here, so no client holds a kind arm of its own. |
| `form_problems(fields, values)`, `form_answer(card, values)` | A tool server's form, checked and encoded once for every client: given one `FormValue` per field (typed text, a toggle, a choice or picks by position), each field's `FieldProblem` (required and empty, not a number or not a whole one, out of the schema's range, too short or long, too few or many picked), or the Submit carrying the JSON object the schema describes. |
| `composer(state)`, `waiting(state)` | The composer mode and the activity line inside it; the waiting reason. |
| `composer_tokens(draft, attachments)`, `segments(text, attachments)` | Text runs and attachment chips at their placeholder positions. |
| `queue_rows(state)`, `sends_to_feed(state)`, `prompts_underway(state, in_feed)`, `refused_prompts(state)` | Queued prompts (withdraw, and send now only where the agent's capabilities say `sends_now`); whether a new prompt lands at the feed's end or in the queue; this client's prompts on their way, each where it was first drawn, sending or may not have arrived; the prompts the agent refused, with why. |
| `overview(state)`, `changes(changed)`, `change_totals(state)`, `lists_changes(state)` | The `Overview`: tasks, background jobs (each with its `JobStop`: unavailable where the agent's capabilities say it stops no one job, or for a job with no key, offered with its key, stopping, or refused with the provider's words), failed tool servers and the limit that stopped the agent; for a client that lists them, the changed files by folder (root files first, renames with their old path) as the agent's host answered `GetChanges`, with the base it used; how much the agent has changed since its branch left its base, from its row (the uncommitted work with no base), None when nothing has. |
| `usage_view(fleet, local_host, now_ms)`, `activity_edges(range, now_ms, zone)`, `activity_view(…)` | What is left of every provider account: each once however many hosts are signed in to it, its windows with pace, the resets it can redeem and the host to ask, and the account nearest its limit among those used this week. The edges of a person's hours or days to ask a host about, and what the hosts' agents used, folded from their `GetActivity` rows by stretch, provider, model, repository and agent, for everything and for each account, with the hosts that did not answer. |
| `sign_in(state)` | A sign-in problem, with the provider's name and its host's words for signing in (the descriptor's `sign_in_hint`, which may mark commands in backticks). |
| `untaken(state, attachments)`, `untaken_file(state, mime)` | The first attachment the agent's capabilities say it does not take (`Untaken::Images`), so a client refuses it before storing the file; by type, only PNG, JPEG, GIF and WebP go as images (`attachments::native_image_type`), so an SVG goes as a file; files, pasted text and page comments always go. |
| `settings(state)`, `setting_input(kind, change)` | What the agent offers to change (models, efforts, permissions, modes, commands), each choice named and its current one marked; whether each setting is offered, which the catalogue alone decides; and the input a pick sends. |
| `controls(state)` | The `ControlsSummary` beside the composer: the running model by its one name, the effort in force, and the permission and mode only while they are not the agent's normal ones. |
| `new_agent_settings(catalogue, chosen)`, `new_agent_pick(catalogue, chosen, pick)` | A new agent's settings from its host's catalogue, in the settings view's own choices (what can be set at start, the chosen ones marked, the normal mode in force when none is chosen, a chosen value the host does not list kept); and what is chosen after a pick: another model starts at its default effort and gives up a permission it does not take for the normal one, and picking the normal mode leaves the mode unchosen. |
| `fleet_view(fleet, local_host, keep)` | Home's sections (pinned, needs you, live, working, settled), each listing family heads only, newest since-when first; whether each starts folded; every row's second line, and its card's state (`NeedsYou` when the head speaks for a member that asks); each card's place, with its device when the listed rows span devices; the fleet-wide counts of agents that need you and that are working. |
| `fleet_card(fleet, local_host, agent_id)`, `family_header(fleet, local_host, agent_id)` | One agent's card (name, branch, host and its reach, its place (repository, else folder, else device) with its device when the whole fleet spans devices, its row state, how it ended, family counts, whether it is a provider subagent, its provider id and the name its host's descriptor gives it, else the name `wire::agents::display_name` knows the id by (Claude, Codex, a built-in ACP agent), else the id), and a chat's family header with how many of the family need you. |
| `opened_agent(fleet, agent_id)`, `group_state(fleet, agents)`, `chat_agents(state, fleet)` | The agent a call row opens as its fleet row has it (its key to open, its title else its name, its kind, its `PhaseView`), or None when the fleet does not hold it; what a group's agents come to (`GroupState`: running, needing you, idle, finished, ended, failed, unknown); and every agent a chat's held rows open with each group's state, which the phone is handed when the fleet moves. |
| `toggle_group(state, member, open)`, `toggle_run(state, member, open)` | Opens or closes the group a call belongs to, or the run a step belongs to, in the set the client's `FoldState` holds for it. |
| `reach(fleet, local_host, host)` | How this machine reaches a host: online over a route; away, meaning only that the relay refused it for the account's free plan and upgrading reaches it; or offline, for a reason this machine can name (this machine is signed out, or the host no longer trusts it) or for none. |
| `devices(fleet, local_host, dialling)`, `device_words(device)` | Every device this machine knows, in the one order each client lists them: this device, the paired ones, the ones ready to pair, then the ignored; nearest route first within each, then by name regardless of case. Each comes with its `DevicePlace` (which of those four it is) and its `DeviceLine`, what its row says: for a paired one its route (`Local`, `Direct`, `Ssh`, `Relayed`, `Online` for a route it did not name) or why it is out of reach (`Connecting`, `Away`, `NotYet` while the two have never had a link since pairing, `SignedOut`, `Unpaired`, `Offline`); for one to pair with, `OnAccount`, `Nearby`, `Through` the paired device that announces it, or `NeedsPro`; and `NotAround` for an ignored one nobody sees now. `dialling` is the client's own: a phone drops its links while it is put away and dials every paired device again when it comes back, so for up to 12 seconds, until each answers or its dial fails, it passes the ones it is still waiting on (`ProfileRequest::Dialling`); the Mac and the terminal, whose daemon keeps its links, pass none. A device still being dialled lists by name among the relayed ones, so the list does not reorder when it answers through the relay. The terminal and the command line word a line with `device_words`; the phones and the Mac get place and line on each `HostView` and word them in their own languages. |
| `FleetState::device_name(host)`, `name_taken(fleet, host, name)`, `name_taken_words(name)` | What a device is called wherever it is named: its name, and where another device has the same one, what sets it apart, its system ("laptop · Windows") or, when that is the same too, the first four digits of its id ("laptop · 3f9a"). Names count as the same regardless of case and of a Mac's `.local`. A paired device is told apart from this one and the other paired ones only, so a stranger's laptop on the same network does not change what the person's own is called; one not paired yet is told apart from every device. The name as given (`HostEntry::name`) is for comparing with what a person typed or what `ssh` knows. A pairing that ends with the name taken says so in its view, and each client suggests renaming one. The rule itself is `wire::told_apart`, since the daemon names a device's others by it too. |
| `Adding`, `ssh_offers(machines, devices)`, `ssh_words(machine)` | A machine being added over SSH, from what `AddOverSsh` says: each step as it reads now, what `ssh` waits to be told, and how it ended, with the reason as a sentence. The machines to offer beside the device list, and where each is known from. |
| `review_page(summary, files, context, state)`, `anchor(page, from, to)`, `review_chip(agent)` | The review page as rows (file heads, lines with their changed words, breaks that show more lines, comments where they are placed), banners and the files still to fetch, from the summary and bodies the agent's host answered and the person's choices; the commit and lines a selection of rows comments on; and the composer's chip from what the agent's row says of the review while it holds drafts. |
| `patch_head(state, key, max)` | The first lines of an edit's patch. |

A few facts exist so that a client can say what happened without reading further: an edit's ask says whether it
`created` the file (so it reads "Wants to create"); a plan's row carries its `verdict` (approved, approved switching to
the permission it names from then on, sent back) and `writing` (the plan still streaming in); pasted text's chip carries the `text` itself, so
a sent message can show what was pasted in place of the chip; a command's row keeps its `output_tail` and
`output_lines`, for a step opened to show how it ended; and a background command's row its `duration_ms` once it has ended.

**Prose arrives parsed.** The agent's words, a prompt's, an agent message's and a plan's body are
[`Markdown`](../crates/ui-format/src/markdown.rs): the source and the blocks one parser (pulldown-cmark, read
CommonMark's and GitHub's way, with a single newline kept as a line break) made of it. Blocks are headings,
paragraphs, lists (ordered or not, their start number, their items holding blocks, task state), quotes holding
blocks, tables with their column alignments, rules and code with its language and whether its fence has closed; their
words are inline runs (strong, emphasis, strikethrough, code, links with their target). A question's, an option's
and a picked answer's words come as inline runs too. Parsing happens when the row is built, kept by source, so a
streaming reply is parsed once per revision; while it streams, a last line of pipes waits for its delimiter row.
Clients only draw the blocks: which links to open, how to colour code and how to set a list's markers is theirs.

**The feed is the chat.** [`feed`](../crates/app-core/src/feed/fold.rs) walks the transcript's outline and returns only
the rows that draw, each placed, so a client draws what it is handed and decides nothing about folding. What the
reader opened is one value, `FoldState`: the finished turns opened by id, the runs and the groups of subagent calls
by any of their members, and the rows opened to their detail by key (the feed reads none of the last: the
terminal keeps them there, and the native apps in their own models). A [`Row`](../crates/app-core/src/feed/rows.rs) is an
item, its id the item's key, or one of the two rows the feed makes itself: a finished turn's line
(`turn-line:<turn>`) and the running turn's earlier work (`earlier-work:<turn>`). A `Row` carries its `kind` (a
`RowKind`), its `run` (a `Run`, when it is in one) and its `placement` in it, the permission `decision` drawn on a
tool call's own row, `attention` (an open ask points at it, or it failed), `closing` (a finished turn's closing
words, below) and `opens` and `group` for a call that opens an agent (below). The row kinds and what each draws are in [CHAT_VOCABULARY.md](CHAT_VOCABULARY.md).

**Calls open their agents.** A call that started or continues an agent names it in `opens`, by its id: Claude's
Agent call and a SendMessage continuing it (`ClaudeToolCall.child_agent_id`), a Codex spawn or follow-up of a child
thread (`CollabWork.agent_ids`), and amux's own spawn from either (`ClaudeToolCall.child_agent_id`,
`McpToolCall.child_agent_id`). Every client opens that agent's chat from the row (a tap or a click), a gesture apart from expanding the row. How the agent
stands (running, waiting on you, done, stopped) is never the call's: a call can return while its subagent runs
on, and only the fleet row knows of an ask the subagent waits on. A client reads it from the fleet it already
holds, with `opened_agent`. The row carries only the reference, so rows still change only with their items. A call from before amux knew the agent
opens nothing and reads its own state. Such a call is not a step: it ends a run rather than folding into one.
Codex's calls on children that start none (waiting on, closing, interrupting, listing
them) draw nothing.

**Groups are attributes.** The calls of one turn that opened more than one agent fold into one row, "4 subagents ·
2 running · 1 waiting on you". The turn is the one each item names (`Item.turn`), so a turn with no prompt (one the
provider began on its own, or an agent's message or a background task's notice opened) groups only its own calls,
and a call between turns is in no group. Each call carries `group` (`SubagentGroup`: its `first` held call, each agent it opened
once, in order, and whether it is `open`). Folded, the first call draws the group's row, from `group_state` over
its agents, and the feed leaves the rest out; open, each call draws its own row under it. A client holds a group
open by any of its calls (`FoldState.groups`): `toggle_group` holds its newest call, which no trim at the low edge
takes first. A call joining a group and a cut taking a group's first call change rows
the change does not touch; `feed_changes` finds them by comparing the rows.

**Runs are attributes.** There is one fold for tool steps: a run is every tool step between two pieces of what
the agent or the person put in the transcript. Thinking, retry notices, a subagent's own steps from history and
items that draw nothing pass through a run; an ask, the agent's text, a prompt, a turn's end or a call that opens
an agent ends it. The session's run index
keeps membership current on every message (and marks every member changed when its run moves), and `Run` on each
member row carries what a client words from it: the run's `last` step (which `toggle_run` holds), `steps`, `live`
(nothing has ended it yet), `open_below`, `gap_below` and `recent` (for one of its two newest steps, how many
follow). Where each step draws is its `placement`, which the feed decides. Folded, a finished run draws one
row, its newest step as the run's line (`Folded`, counting what its steps did, each file read or changed counted
once); any step that failed, whose turn has ended and that nothing later in the turn with the same subject fixed, is
kept in view, on its own row (`Kept`) or under the line when it is the newest (`Folded { kept }`). While live a run
shows its newest step and any step still running, so calls made side by side all show, the oldest of them under a
line of what the steps it no longer shows did (`Under`). A run the reader opened (any step of it in
`FoldState.runs`) shows every step, its oldest under the line that folds it again (`Under { open }`). A client
draws each step where it is placed and works out none of it. shows every step. When a page merges older steps into a run, the
newest step the reader is looking at keeps its id and the run grows its count; when a live step extends a run, the
newest step moves to it, where nothing is anchored.

A run's ends move with the window, so neither names it: a page merges older steps in below, and a window following
the newest row trims its oldest steps. A client therefore holds an open run by one of its steps, and a run is open
when the client's set holds any member (`run_is_open`, a lookup per held key, never a walk of the run).
`toggle_run` opens a run by holding its newest step, which no page moves, and closes it by forgetting every member the
set holds; `settle_fold` (below), which every client calls before it reads the feed, moves each hold on a run or a
group to its current newest member, so a growing run stays open while the window trims it. What the client holds survives both merges and trims, and a hold whose step left the window opens
the run again when it pages back in.

**Finished turns fold.** A finished turn draws, as Codex's desktop app draws one, what opened it, what a person
sent into it as it ran (`from_person`, as plain bubbles), its line (`TurnLine`: how long it took and how it ended, `Completed`, `Stopped`, `Failed`
or ended with its provider) and its final message. Nothing else of it draws, however the turn went: what other agents
sent into it is part of its work, since an agent working with others takes dozens of messages in one turn. A turn that
failed, whose provider exited or whose answer was cut off by a stop closes with words, which the feed hands over ready to draw as `closing` (the
words, and whether the turn failed) on the row they draw under: the final message, or the line when the turn left
none, opened or not. Which words, and where, is the feed's; a client draws `closing` under the row that carries it
and words the line itself from its outcome and duration. Where that closing is why the agent ended,
`ChatProblem`'s `AgentExit::Failed` comes without a detail, so that no client says it again around the feed: what
stands over the message box says what can be done. An agent that failed between turns has no turn to say it in,
and its detail comes there. The reader opens a turn by its id
(`FoldState.turns`, `toggle_turn_id` on the phone's chat), and its work draws between the line and the answer,
each run folded as in the running turn, steers at their place with their mark. The running turn's items draw as
they arrive; a chat that opened on a turn already under way draws its earlier work as one row (below, under
Opening a turn).

Which turns are open is decided once for every client, by
[`settle_fold(state, fold)`](../crates/app-core/src/feed/fold.rs), which each client calls before it reads the feed
whenever the session or the fold moved. The fold stays the client's own value, passed in; the function reads only
the session and that value. Three rules hold:

- The running turn ending while the reader is in history (`SessionState::following` is false) joins the open set,
  wherever in the chat they are reading, so nothing they read folds away under them; following the newest row,
  they see it fold to its line. The fold remembers which turn was running (`FoldState.running`) to see it end.
- A turn the reader opened stays in the set while it is out of the window, and reads open again when a page
  brings it back.
- It answers every opened turn the window holds without all its work and whose read has not failed, and the
  client starts `open_turn` for each: one just opened, one paged back in, one that ended in history after the chat
  opened on it mid-way, one whose work a Reset or a re-tail let go. The session reads a turn once however often it
  is asked, so a client keeps no record of what it asked; a failed read waits for the reader to toggle the turn.

Two guarantees follow, and any list technique, including the inverted list chat apps use, can rely on them: a
row's id never changes, and the rows two feeds both hold stand in the same order. Opening or closing a turn, the
running turn ending and a page landing change the middle of the sequence, so a client follows the feed by the
splices `feed_changes` finds between two of them.

## Flows

![One call opens a chat, against the local runtime on every client; on the phone that runtime is in-process. The runtime answers from its block at once and keeps that block current through the agent's one source, so the client never sees the origin, never holds a cursor, and CaughtUp only ever restates the origin's.](figures/open-chat.svg)

### Opening a chat

`Fleet::open` widens the agent's session to a tail of outline entries, 24 on every client
(`OPEN_TAIL_ENTRIES` in `app-core`), a finished turn being one entry. A live agent's session is
already open with its few rows, and the rest of the tail pages in below them from the local runtime; an exited
agent's opens with the whole tail. Either way the Snapshot and the newest rows come from the runtime's own rows,
so the first render is correct at once. CaughtUp ends the opening for an agent of the runtime's own host; for
another host's agent it does so if the runtime's source for that agent is current, and follows the delta if it is
catching up. Live events follow.

- The header always paints from the inventory entry and host presence.
- The composer takes a draft at any time. While the chat is not current (before CaughtUp, after Detached, or
  reconnecting to the runtime) the composer is `Waiting`: Send sends nothing, the draft stays where it is, and
  the composer's edge says why; once the chat catches up the same Send sends it.
- An agent with no rows yet arrives as a Snapshot with no items. The client shows a loading hint after 300 ms
  (`LOADING_HINT_MS` in the terminal) until the tail lands.
- Losing the host mid-chat arrives as Detached: the header changes, sending waits, the rows stay. When the
  runtime's source reconnects, the delta or a Reset follows under the same rules; the client does nothing.
- A deleted agent's session reports `ended()`, and the client closes it to the fleet. The fleet is home: no
  client reopens a chat on its own.
- A provider subagent's chat (Claude's Agent tool, a Codex child thread; `Agent.native` is set) opens like any
  other, from its fleet row under its parent or from the call row in its parent's chat that opens it. Its
  composer is `Native { stop }`: no text box, only that Claude or Codex runs this subagent and it takes no
  messages, and the Stop `stop` offers, which asks first and then sends `StopJob { key }` to the subagent's own id. Its asks are
  answered as any ask is, to its id; the daemon passes answers and stops to the process that runs it and refuses
  the rest. Nothing keyed on a folder, a terminal or a composer applies to it: `settings` offers nothing to pick
  and no command, `lists_changes` is false (its files are its parent's), the runtime fetches no catalogue and keeps no
  draft for it, and its fleet card says `native`, so no client offers it a resume, a
  delete or a pin. Its overview leaves out its own job, which the composer stops.

### Starting an agent

Every client starts an agent through `app-core`'s new-agent flow, which chooses the
agent's id, asks its host to make it and answers its key at once. The client opens the chat on that key like any
other, so the person is in it at the press.

- The session exists from the press. It draws the first message as a prompt already sent, at the feed's end, and
  tracks it as it tracks every input, so the agent's own row takes its place without a jump. Pictures in it draw
  from the bytes this client holds. Until the fleet lists the agent, the session's entry is the one the request
  describes: starting, and with no name, so a client titles the chat "New agent".
- It subscribes once the create has answered and the fleet lists the agent. Either can come first, and until both
  have there is nothing to subscribe to.
- The composer sends from the press (`composer()` is `Send`), since there is nothing yet to catch up on. Anything the
  person sends before the first message has gone waits behind it.
- A host that refuses the agent ends the session. `start_answer` gives the reason with what was asked for, message,
  files and choices; the client closes the chat and brings its New Agent screen back as it was sent. The message it
  gives back goes on with what the person wrote in the chat meanwhile, the prompts that waited and then the draft in
  the composer, and holds the files attached there, so nothing is lost with the chat. Each start is answered by its own key, so two under way do
  not mix.
- A create whose answer was lost is not a refusal, since the host may have made the agent and a second start would be
  a second agent. `start_answer` says started, and nothing is handed back or sent again. If the fleet lists the agent,
  the chat goes on as from any start. Until it does, `Session::start_unknown` has the chat
  say above its composer that it is not known whether the agent started, what is sent in it waits, and the draft goes to
  the daemon. A create that never left (no connection to the daemon, or none from it to the host) is a refusal.
- A file attached before the agent exists is held by the session (`Session::put_blob` answers at once) and stored
  once it is made, before any message that carries it goes.
- The composer's draft is held by the client until the start is over, and only then kept with the daemon.
- A first message that did not go, because the agent refused it or a file in it could not be stored, is a refused
  prompt in the chat that shows it, so it goes back to the composer whole, with the reason. With no chat showing it,
  it is kept as the agent's draft. [ATTACHMENTS.md](ATTACHMENTS.md) covers the order files are stored in.

### Sending

`send_prompt` puts the text and attachments in the kind's prompt input (`app_core::act_input`), refuses it at
once when it carries an attachment the agent does not take (recorded as a refused prompt, so its words and
attachments go back to the composer like any refusal's), gives it a fresh input id, applies `Msg::Send` so the optimistic row exists at once, and calls `SendInput`. The reply is the
interpreter's verdict: accepted (possibly `queued`), or rejected with a reason. A prompt sent while a turn runs
waits in the agent's queue, which every snapshot lists, so other clients see it too; `queue_rows` offers
withdraw and send-now on it, and send-now steers it into the running turn, where it reads "steered" until its
reflection lands. `stop_job` sends the kind's `StopJob` for a background job's key, only where the agent's
capabilities say `stops_job`; the job's `JobStop` says how it stands from then on.

This client's own prompts on their way are one rule for every client. `sends_to_feed` says where a new prompt
lands: at the feed's end while the agent is idle with nothing queued, otherwise in the queue. The client
remembers that place, and `prompts_underway` draws each prompt there until the agent's queue or transcript
holds it, so it does not jump as the agent starts work. It is drawn as sent, saying nothing more, unless the
link to the agent's host is down, which it then says it waits for. A prompt the connection dropped, which catching up
found neither queued nor in the transcript, reads "may not have arrived" with resend and discard.
`refused_prompts` lists the ones the agent or its host refused; the words go back to the composer with the
reason, which for a host that could not be reached is that the host is away.

When the entry says exited, the composer is `Resume` where the agent can be resumed: the draft goes through
`resume_with` as the next incarnation's first prompt, one tap. An ACP agent that offered no way to reopen a
session is `Ended` instead.

### The client's own commands

Some commands are the client's, the same on every client, and never reach the agent: `/model` and `/effort` (bare,
they open amux's picker; with a value, they set it through the kind's typed input) and `/rename` (amux's rename).
`settings(state).commands` lists them first, `/model` only with two models to choose between and `/effort` only
with two efforts, and a provider command of the same name gives way to them (Claude lists all three
itself). `slash(state, text)` says what a typed draft is: `Prompt` (send it as typed; Claude runs its own commands
from the text), `Pick`, `Set(input)`, `Rename(name)`, `Unknown` for a value the agent does not offer, and
`Refused` for a command Codex does not run: Codex runs only the commands amux implements for it, and any other `/…`
would reach its model as words; for a skill's name `hint` carries the `$name` mention to type. Only a first word of
a slash and a name is a command, so a path is words. Each `CommandView` says how it is typed: `sigil` is `/` for a
command and `$` for a Codex skill, and `anywhere` marks a skill, which may be mentioned anywhere in a message
rather than only at its start. Claude lists its skills among its commands, as Claude reports them. The phone's runtime runs the same rule through `Chat::command`, which answers a `CommandOutcome`.

The commands a message matches are listed only while the caret is at its end with nothing selected. Each client's
field says `ComposerAct::CaretAway` when that changes; away from the end the list goes, the arrows are the field's
again and Return sends.

### Answering an ask

`ask_card` builds the card for the head ask. Each `Choice` carries its `ChoiceOutcome` and the answer body it
sends; the client passes the chosen answer (with a note, for choices that take one) to `answer_input`, then to
`Session::answer`. An ACP agent's permission ask offers exactly the options the agent sent, the ones amux has no
outcome for as `ChoiceOutcome::Offered` with the agent's name for them; its own forms and links are named as the
agent; and every ACP ask takes the person's words instead (`reply_instead`), which a refusal's or a decline's note
becomes. A form's values go to `form_answer` instead, which refuses them with each field's problem or
builds the Submit; both clients say what keeps a form back from the same `form_problems`. An answer names its ask by key, so any queued ask can be answered from any client. While the
answer is in flight the card's `CardState` is `Sending`; a rejection brings it back as `Rejected(refusal)`; a lost
connection leaves it `NotConfirmed` with resend and discard; an exited agent's asks are `Dismissed`. On the phone,
answers never carry a provider's answer body across the bridge: the phone names a choice by position, gives one
`Pick` per question, or gives a form one `FormValue` per field, and the answer is built in Rust.

### Attachments

To attach bytes, the client calls `put_blob(name, mime, bytes)`, which stores them in the agent's directory on
its host and returns a `BlobRef` (hash, name, mime, size, and a picture's width and height). A prompt on the wire is text with one placeholder
character (U+FFFC, `attachments::PLACEHOLDER`) per attachment and the attachments in order; `composer_tokens` and
`segments` split it into text runs and chips. The phone's bridge takes a `Draft` instead, an ordered list of
word runs and attachments, and writes the placeholders itself, so a draft cannot carry an attachment without
its place.

Rows that show an attachment draw a placeholder from the reference's name, type and size. The first
`Session::blob(hash)` for a missing hash starts a `GetBlob`; when the bytes land (or fail), `Msg::Blob` marks
every row referencing that hash as changed, and the rows redraw. Bytes are cached for the life of the session
only. [ATTACHMENTS.md](ATTACHMENTS.md) covers blobs, sent reviews and delivery to providers.

### The fleet

`Fleet::connect` subscribes to the inventory; `FleetState` holds hosts, agent rows with their phase,
since-when and git facts, and families. `fleet_view` lists each family's head only: pinned or settled as the person
filed it, needing the person when any member does, else working or live by what the head itself is doing, so a
head waiting on its subagents is not among those at work. Families are ordered by since-when, newest first. A family's members are never listed: they are reached from the head's
chat. Since-when moves only when an agent's state does, so rows never move while an agent streams. A head that
does not need the person speaks for the newest member that does: its card's state is `NeedsYou` and its second
line is what the member asks, and `member_asks` is set only so a client can word it (a screen reader's "a
subagent needs you").

Every client draws a card's news by two fields. `unseen` is an agent at rest with a finished turn the person
has not been shown: its row reads bright, as one that needs the person does, and every other row quiet. `done` is
the same with nothing of its left running (no background job, no agent it started at work), and its row carries
the tick. The fleet decides what is seen: a client says which chat is in front with `Fleet::set_front`, the rows
go by it at once, and the fleet tells the agent's host, holding the call while the host is out of reach
([seen turns](PROTOCOL.md#seen-turns)). Rows say no time: what is new reads bright and the order says the rest,
where a count in seconds had every row moving and none of them standing out.

Each row's second line is read from the agent's inventory row alone, whose `status` carries it: the agent's own host
picks what the agent last did or said, as only its interpreter sees everything the agent wrote, whole and in order
([INTERPRETERS.md](INTERPRETERS.md#the-row-line)). A client doesn't work the line out from the chat it holds: that
copy can be behind the row, trimmed, or held still for a reader who scrolled up, and a line read from it said what the
agent had moved on from. The line is the notice, the same one a push says, when the agent needs you or something stops
it (signed out, a spent usage window, a failed turn). Otherwise, while it works, it is the newest thing it did or said in the
running turn: a step (`LastStep`: what it said a command is for, else the command, file or query, drawn as code),
held after the step ends so the line stays still while the agent thinks, or the first line of its words, their
markdown read as words. It is blank until the turn has one, so a row never shows the last turn's answer as this turn's.
At rest it is the first line of what the agent last said. Its thinking, how it is getting on (compacting, retrying)
and its subagents are its chat's to show, not the list's. It is blank while starting; once exited, it is the failure,
else what the agent last said, else how it ended, whatever its host is doing; or it says that its host no longer
trusts this machine (`HostRevoked`), which only pairing again undoes. A host out of reach otherwise changes nothing in the line: the row says what this machine last held,
and each client marks the host's reach from the card's `host_reach`. The header's working and needs-you
counts leave out agents whose host is out of reach, as their rows do. Names reach the row without direction
controls, so a right-to-left override cannot make one read as something else. How an agent ended is typed from the row's `exit` (an `IncarnationEnd`: its `ExitCause` and the cause's words)
(`ui_state::exit_cause`): finished for `FINISHED`; ended for a stop, for `UNSPECIFIED` and for a cause this build
does not know, since unknown is not failure; failed for every other cause, carrying the cause's words followed by
its own ("the provider exited: exit code 1"), as on the chat's phase. What an agent is working on is how agents find each
other and is not shown.

What a row says about its agent is one `RowState` on its card, read in one order so no client recombines the
facts behind it: a kind this build cannot read (`Unsupported`) first, since nothing on it can be acted on from
here; then how it ended (`Exited` with its cause, or `Settled` when the person settled it and it did not fail);
then its host out of reach (`HostAway` for the relay's refusal on the free plan, `HostOffline` for any other
reason), above needing the person, since an ask on a host nobody can reach cannot be answered; then what it is
doing (`NeedsYou`, `Working`, `Starting`, `Idle`). Each client words and marks it; the terminal's marks, the
apps' marks and words, and the Mac's status all draw from it, and a folded head speaks for its member that
needs the person only through `loud`.

The fleet keeps one live session per live agent, and it is the only session that agent has, so one agent never has
two subscriptions. It is held before a chat needs it so that opening one draws at once.

- **Off screen** a session holds 8 outline entries while its reader follows, enough to draw something the moment its
  chat opens, and gathers no changes for a list. Opening a chat widens it and pages
  older entries in from the local runtime; closing the chat narrows it again and lets go of the work read for the
  turns its reader opened (`Msg::Left`): which turns were open was the chat's to know, so that work is held for no one.
- **An exited agent has no session** until a chat opens it, and loses it when that chat closes. An agent that
  exits while no chat shows it loses its session at once; one going live again gets a new one.
- **Home is woken by the inventory.** A session's rows streaming in redraw its chat and never home: a new step or
  new words reach the row as a change of its `status`. A step's age moving is not a change; a client redraws home on
  a wake, never on a tick. A wake marks the agent changed in `take_changed()` and fires the
  fleet's change signal.
- **The foreground.** `set_foreground(false)` drops every session's stream, an open chat's included, leaving
  its rows and reading as reconnecting; `set_foreground(true)` reopens each with a tail at once and starts
  sessions for agents that went live meanwhile.

The fleet feeds each session its entry and host (`set_entry`, `set_host`) whenever the inventory moves them,
which is how the chat's header and its exited rule stay current. The two streams can disagree for one round trip, and the ownership rule above decides who wins:
the entry on lifecycle, the snapshot on everything else.

### Usage

The limits are on each host's entry, so `Fleet::usage` is a read of the fleet that asks no one: a client calls it
when the hosts move and on its own slow tick, since a window resets with the clock alone. `Fleet::activity` calls `GetActivity` on this host and every paired one at once, with the edges of the person's own hours or days,
and answers with what came back inside a few seconds, naming the hosts that did not answer. `UsageView.activity_mark`
moves when a host says its totals did, which is when an open page asks again; with no page open nothing asks.

### Streaming

The interpreter streams a reply as Appends: a key, the base revision it extends, the revision it produces, and
text. The transcript applies an Append only when the held item's revision equals its base; an Append the held
revision already covers is stale and ignored; a held item at any other revision returns `need_get`, and the
driver fetches the full item with `GetItem`. An Append for a key the session holds nothing for is dropped. Appends
are only ever sent live, after CaughtUp, so their base is what the client holds. The final full item closes the
stream: a `Prose` row reads `streaming: false` once its item is complete.

Dropping is safe because an item always reaches the stream before its first Append. A session that holds
nothing for a key has let that item go: it is below the window (a session off screen keeps only a few rows), or
it arrived while the reader was away and was released for the reload. The row comes back whole from the store
the next time it is read, by a page or the reload. Fetching it instead would cost a `GetItem` per running item below
the window, and with appends going to any open item, a long command below a small window would fetch on every
chunk of its output.

### Paging

`page_older()` sends `ListEntries { before_order: oldest_entry, page_size }` below the
outline's low edge (`Transcript::oldest_held`) and applies the response as `Msg::Entries`; the session picks the
size: `PAGE_ENTRIES` (24). Older than any opening are finished turns and loose items only (the running turn's earlier
work is never an entry), and a finished turn always draws its line, so a page draws and one size serves. A client
passes no size of its own. Opening a chat (`Fleet::open`) is the exception: it knows how many
entries its tail lacks below a warm session's and asks for exactly that many, once.
Rows merge downward below the window, keep their ids, and never land above the head; a page that comes back
`exhausted` rules out older history and clears the `open_below` mark of the run at the low edge. Scrolling back
down fetches nothing: in history the window only grows, and the rows paged in stay.

When to page is the client's decision, never the model's: a client pages when the reader nears the oldest row
it holds (within 40 rows in the terminal, 20 on the iPhone and the Mac, 12 on Android) and `has_older()` is true;
how much a page holds is the runtime's (`PAGE_ENTRIES`). While the reader follows, `page_older` fetches only what
fits under the cap (`SessionState::page_room`) and nothing once the window is full, so a following client never
fetches rows the next live row would trim. A run never reaches below the running turn's gap, whose work the
reader expands instead.

### Opening a turn

A finished turn a session holds only what its fold draws, and a running turn the chat opened on
mid-way only what opened and steered it and its newest items. `open_turn(turn)` reads the rest from the turn's
top, for the running turn up to the newest item held while new ones go on arriving live: `ListItems { turn, after_order, page_size: TURN_PAGE_ITEMS }` (200) after the items held from its
top (`Work::Folded { through }`), each page applied as `Msg::TurnItems` as it lands, until the answer says `done`
or the window holds the turn whole (`Work::Whole`). A turn already whole, already being read, or not a finished
turn the window holds reads nothing. A read that fails marks the turn unread with why (`Msg::TurnUnread`,
`HeldTurn::unread`): `Unread::Unreachable` on a copy whose owner is out of reach (`HOST_UNREACHABLE`; `open_turn`
returns `PageError::OriginUnreachable`), and `Unread::Failed` for anything else, such as an owner whose retention
no longer keeps the turn, or an answer that says `done` yet leaves the turn short. Either way it stays folded and
its line says so (the feed's `TurnLine.unreachable` or `TurnLine.failed`, never `loading`), and it is not asked
again until `close_turn(turn)`, which also stops a read after the page in flight; a failure that answers after
the close marks nothing. Closing a finished turn keeps its items while it is in the window; closing the running
turn's earlier work lets it go back into the gap.

The feed draws the running turn's gap as one row, `RowKind::EarlierWork { turn, open, loading, unreachable,
failed }` (id `earlier-work:<turn>`), worded "Earlier work" with no count (the runtime counts items, not the
steps and runs a reader sees): under what opened the turn and a person's steers from its earlier work (plain bubbles; other agents' messages are among the work),
above its newest items. A client opens and closes it as it does a turn's line (`toggle_turn_id(turn)` on a feed
chat), and the same rules hold: the row stays where it is, reading open at once and `loading` until the work is
whole; each page's rows go in under it, above the newest items, without moving anything on screen; closing
collapses them; an owner out of reach or a failed read keep it closed, saying so. A running turn the window holds
from its first item draws its items as they came, with no such row.

### Resets and reconnects

A Reset means the origin's history changed under the chat (a rewind, for example). The state keeps the rows on
screen and builds a fresh transcript from the events that follow; at the next CaughtUp it swaps the fresh one in
and reports `reloaded`, one of the two times a client reloads its whole list; the other is the reload of a head
that moved on while the reader was in history. A re-tail after a reconnect whose rows do not meet the held
window is handled the same way while the reader follows; in history it only marks the head as moved on. A
re-tail that meets the window and brings the end of a turn the window held running lets go of that turn's work
but what it draws folded: it may have been revised while the stream was down, and the tail carries only the
folded turn, so opening it reads its work from the owner. So is a
re-tail whose `Opening` names another generation than the window was built under, since the gap may have
carried a Reset. The window is built under the generation of the stream's first `Opening` and then of each
Reset, which names the block it brings, so a re-tail after a Reset the stream carried continues the window; and a transcript being built apart starts over when the stream reopens, the re-tail being its
whole. Detached
clears `caught_up`; the rows stay.

## The two draw loops

Every client redraws on change and never on a clock, except while something on screen moves with time. Whatever
lands while one is busy is in its next frame, so a flood of records costs whatever draw rate the machine sustains.

**The terminal is immediate mode, on one thread.** [`tui::run`](../crates/tui/src/run.rs) holds the core, its screen
and the drawing. The core is run by [`app_driver::Owned`](../crates/app-driver/src/owned.rs), which knows nothing of
terminals: any client in Rust can hold its core this way. The daemon's calls, colouring an open file, making
thumbnails and reading attached files happen on other threads, and what they bring waits in a queue that wakes the
loop. Each turn of the loop is a frame:

1. what the person did, all of it that is waiting;
2. what came back, for 4 ms at most (`WORK`), so a flood never holds up typing; what is left goes in the next frame;
3. the screen, built once if the core was stepped, and drawn if it differs from the last.

There is one screen value and no copy of it kept level by changes, and no lock, because nobody shares the core. A
client that draws only what moved keeps the last screen beside the new one and compares the parts it draws. That is
cheap: a part of a screen is a plain value, and a long list in it is the same shared one until a row of it changes.
The price is that one long step holds up the person, so slow work belongs on another thread; `bench-tui` and
`bench-core` measure the longest steps.

A frame comes every second while something on screen moves with time. [`chat/feed.rs`](../crates/tui/src/chat/feed.rs)
lays rows out from the anchor (a row key and line offset, or pinned to the bottom) at the known width until the feed is
full, so heights are exact before anything is painted and the cost is the visible rows; ratatui then writes only the
cells that differ. When fewer than `LOOKAHEAD` (40) rows held sit above the
screen and older history exists, layout asks for a page. The "new
activity" line under a scrolled-back feed reads `arrivals_held()`.

**The phones and Mac are retained mode.** [`app-bridge`](../crates/app-bridge/src/core.rs) and [`app-driver`](../crates/app-driver/src/lib.rs) step `app-phone` and `app-desk` and coalesce changes so the host wakes once per turn, however many updates land. On the host's step it hands over one `PhoneChanges` or `DeskChanges` diff computed against what it last handed over (the splices that move the feed's rows, the rows that changed, the kept draft, and only the pane parts that native code reads and that moved); the pages are drawn in Rust from the screen itself. [IOS.md](IOS.md) and [EMBEDDED.md](EMBEDDED.md) cover the phone side.

The splices are computed once, in Rust, and every native mirror only applies them.
[`app-world`](../crates/app-world/src/lib.rs) walks seeded schedules across all four app cores and, at every cut, checks the screen the core kept against one built afresh, and a native copy brought level by the changes against what it stands for.

## Replay and redaction

[`replay-support`](../crates/replay-support/src/lib.rs) replays reports.
[`bundle.rs`](../crates/replay-support/src/bundle.rs) opens a bundle the daemon wrote: the daemon core's record,
each agent's record and each chat's record. `Bundle::replay_all` (in `replay.rs`, and `just repro`) replays each
agent's record as a made-up stream through its interpreter, the core from its checkpoint and each chat's record
through `SessionState`, with the properties judged at every step; see [Debugging](DEBUGGING.md#replaying-a-report). `record::replays_alike` holds a chat's record to
replaying as its whole history does.
Recorded provider traffic (the recording manifests, sanitizing and the capture plumbing both probes share) is the
live lane's, in `qualification::recording`.

[`redaction`](../crates/redaction/src/lib.rs) masks what is left of free text: `redact_value` for JSON and
`redact_text` for text replace secrets, machine paths, emails and the local user and host with fixed placeholders
and count what they replaced in a `RedactionSummary`. Our logs in a report and the provider recordings
qualification commits go through it; a report's records carry no text to mask.

## Tests

| Where | What it holds | Run |
|---|---|---|
| `crates/ui-state/tests/spec/` | The session and fleet model: window rules, runs against `RunIndex::rebuild`, inputs and uncertainty, asks before CaughtUp, the activity line, opening, snapshots, the fleet, and properties: arrival-order independence, and catch-up plus live equal to uninterrupted delivery at every cut. | `just test //crates/ui-state:` |
| `crates/app-core/tests/` | View goldens replayed from every interpreter fixture of all three kinds (`goldens.rs`), authored goldens, row invariants over random windows (`views.rs`), review goldens (`reviews.rs`), and the interpreter accepting each card's answers (`answers.rs`). Rewrite goldens with `just goldens //crates/app-core:integration` and review the diff. | `just test-crate app-core` |
| `crates/app-driver/tests/`, `crates/app-desk/tests/`, `crates/app-phone/tests/`, `crates/app-term/tests/` | The app cores stepped deterministically against `app-world` (opening, reconnect and re-tail, uncertain inputs, paging, blobs, reviews, files, previews, terminals, devices, traces and reports), and `app-driver` against real daemons in process. | `just test-crate app-driver` / `app-desk` / `app-phone` / `app-term` |
| `crates/client/tests/seam.rs` | Both `Client` implementations answer alike against one real daemon. | `just test-crate client` |
| `crates/replay-support/tests/` | Reports a test net writes, replayed through the core and session stages and printed by the dump printer. | `just test-crate replay-support` |

[TESTING.md](TESTING.md) says how each is run.
