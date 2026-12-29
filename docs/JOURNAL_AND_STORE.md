# Journal and store

*For developers working on the journal, ingest or the store.*

Everything an agent does reaches a client along one path. The interpreter in
the agent process turns each provider event into a step and appends it to the
agent's journal. The daemon reads the journal, commits what it finds to the
profile's store and then broadcasts each committed record to the subscriptions
open on that agent. Clients read only through their local runtime, which
serves every call from the store (see [the wire](WIRE.md)).

This page covers the three crates on that path:

| Crate | What it holds |
| --- | --- |
| [`journal`](../crates/journal/src/lib.rs) | Segment files, frames, the `Writer` the agent appends with and the `Reader` ingest reads with |
| [`store`](../crates/store/src/lib.rs) | The schema, the `Sqlite` store the runtime calls, commit for own rows, absorb for replica rows, retention |
| [`daemon-core`](../crates/daemon-core/src/ingest.rs) | Ingest and fan-out, as steps of the daemon's core |
| [`node`](../crates/node/src/runtime.rs) | The watcher that nudges ingest (`ProfileRuntime::ingest`), the generation file, the retention sweeps, peer sources |

How the agent process produces steps is in [the agent process](AGENT_PROCESS.md)
and [interpreters](INTERPRETERS.md). How the daemon is laid out as a whole is in
[the architecture](ARCHITECTURE.md).

## On disk

A profile's store is `profiles/<profile-id>/store.sqlite` under the
installation root, in WAL mode, and each own agent's journal, raw terminal
bytes and blobs are under `profiles/<profile-id>/agents/<agent-id>/`; bytes
fetched for a paired host's agent are under
`profiles/<profile-id>/replicas/<host-id>/agents/<agent-id>/blobs/`. The
generation file is `<root>/generation`. Everything else is in
[the one on-disk listing](ARCHITECTURE.md#everything-else-on-disk).

The names are constants: `GENERATION`, `STORE`, `AGENTS` and `REPLICAS` in
[`crates/node/src/install.rs`](../crates/node/src/install.rs), and `JOURNAL`,
`BLOBS`, `PRIVATE` and `REVIEW` in
[`crates/agent-dir/src/lib.rs`](../crates/agent-dir/src/lib.rs).

## The journal

The journal is a queue between two processes that needs no acknowledgements
and no shared memory, survives either side dying and can be read from any
offset later. It is a directory of append-only files.

### Segments

Each segment file is named by the global byte offset of its first byte, zero
padded to ten digits (`segment_name`). A reader's whole state is one integer,
a global offset: it opens the segment whose name is the largest at or below
that offset and seeks to the difference.

The writer closes a segment before it creates the next one. A segment is
therefore final, never written again, exactly when a later segment exists.
Nothing else needs to record which files are complete.

![Segment naming makes a reader's state a single integer and makes "is this file final?" answerable by the existence of the next file. The writer closes a segment before it creates the next, so once 0002097152 exists, 0001048576 never changes again.](figures/journal-segments.svg)

The writer rotates when a frame would take a non-empty segment past the
segment size; frames never span segments. The size is 1 MiB
(`JOURNAL_SEGMENT_BYTES` in [`crates/agent/src/lib.rs`](../crates/agent/src/lib.rs)).
The facts ring under `private/facts/` uses the same naming and the same
`journal::segments` listing.

### Frames

A frame is a varint length prefix followed by one protobuf `Step`
(`journal::encode_frame`). A `Step` is everything one interpreter step
produced:

| `Step` field | Meaning |
| --- | --- |
| `items` | Full items, keyed by the interpreter. The durable payload. Each carries the turn open when it was first emitted (`Item.turn`), or 0 between turns |
| `appends` | Text appended to an item already held |
| `snapshot` | The agent's snapshot, when this step changed it |
| `report` | Set when the step ended a model turn a parent hears of: the turn's id, whose ended record is in the same step's `turns`, and whether it is the incarnation's `last` |
| `incarnation_end` | Set on the last step of an incarnation: why it ended (an `ExitCause`) and the cause's own words. The daemon copies it onto the row when it commits the step |
| `turns` | The turns the step opened or ended, each a `Turn` record in full, in the order they happened: a step may end one turn and open the next |
| `accepted` | The agent messages the step accepted, by envelope id. A message's row is drawn when the provider takes it into a turn, which for a busy agent comes later; its sender is answered once this step has committed (see [messaging lanes](AGENT_TOOLS.md#messaging-lanes)). Commit stores nothing of it |
| `agents` | The parts of the step that belong to provider subagents, the agents Claude's Agent tool or Codex's child threads start inside this agent's provider process: one `AgentStep` per subagent the step touched, each naming the subagent's agent id and carrying its own items, appends, snapshot, turns and end, and a `NativeStart` where the subagent starts or is continued. An `AgentStep` has no turn end, since a subagent owes nobody a report |

A subagent's parts share its host's frame rather than taking frames of their
own, because one step often touches two agents (a subagent's start and the
call row in its parent's chat) and the frame is the unit that survives a crash
whole. A journal from before subagents were agents has no `agents` parts and
reads as it did.

The snapshot rides in the same frame because it costs nothing, but nothing
depends on it being there: after a restart the interpreter re-derives and
re-emits it. The fields are in
[`records.proto`](../proto/amux/v1/records.proto); their meaning on
the wire is in [the wire](WIRE.md).

`journal::decode_frame` answers one of three things about the front of a
buffer: a whole frame, an incomplete one (more bytes may complete it), or
corruption (a zero length, a length above `MAX_FRAME_BYTES` = 64 MiB, or bytes
that are not a `Step`). A zero length is how the zero-filled tail a file system
can leave after power loss is recognised.

A reader never returns a partial frame. `Reader::read_up_to` reports bytes at
the end of a segment that do not make a whole frame as `Torn`:

- In the newest segment the writer may still be completing the frame, so the
  reader's cursor stays at the last whole frame and a later read picks it up.
- In a final segment the bytes can never complete. The reader skips them,
  reports `Torn { skipped: true }` and continues at the next segment.

`Writer::open` cuts a torn tail off the newest segment, so a restarted agent
appends after its last whole frame. A failed append truncates back to the last
whole frame for the same reason.

### Writing

The agent writes with plain `write` calls and never calls `fsync`. A process
crash loses nothing, because the kernel's page cache survives it. Only an
operating system going down loses unsynced journal bytes, which is what the
generation file below exists for.

The agent appends a step, then sends `Nudge` over `ctl.sock`. If no daemon is
connected the nudge is dropped and the journal simply grows. Within one step
the agent writes blobs first, then the journal, then carries out effects: an
input's verdict is sent and the provider is written to only once the step that
explains it is in the journal (`Host::apply` in
[`crates/agent/src/host.rs`](../crates/agent/src/host.rs)).

A failed journal write, which in practice is a full disk, ends the
incarnation: nothing the provider does from then on could be recorded. The
agent stops the provider, writes its final boundary item if the disk takes it,
and exits with the write failure as its cause (`Host::write_failed`).

## Ingest

Ingest is a step of the profile's core, in
[`crates/daemon-core/src/ingest.rs`](../crates/daemon-core/src/ingest.rs).
Each live agent has one watcher task in
[`crates/node/src/runtime.rs`](../crates/node/src/runtime.rs). It dials
`ctl.sock`, keeps the agent's `AgentHello`, tells the core it arrived, and calls
`ProfileRuntime::ingest` on every `Nudge`, which feeds the core a `Nudge`
input and waits until the journal has been read to its end. It also ingests
when it first adopts a connection, when the startup sweep finds an agent, and
once more when the process is gone, so a journal that ran ahead of the daemon
is always read to its end.

![Revisions are assigned at commit, monotonically per agent. Journal order is item order. The agent never learns its revisions and never needs to.](figures/item-path.svg)

One ingest step:

1. If the core is taking a checkpoint, hold the batch until the checkpoint
   job is done; it is read then.
2. Read the agent's `ingest_cursor` from its row.
3. Read whole frames from that offset with `journal::Reader::read_up_to`, at
   most `INGEST_BATCH` (256) frames.
4. Make a row for each provider subagent whose part starts it and that has
   none ([provider subagents](#provider-subagents)).
5. Commit them in one transaction (`Sqlite::commit`), which also writes the
   advanced cursor, and arm the checkpoint timer if it is not armed.
6. Answer each committed record once to every stream open on the agent it
   was filed under, and that agent's inventory row to every inventory stream
   if a snapshot of it was committed: it carries the snapshot's status,
   copied whole. Then apply what the parts said of
   each subagent's life: continued, or ended.
7. If the batch was full, arm a timer for the next one, so every other
   input is stepped between batches.

Answering in the step that commits makes commit order the answer order, and a
stream's opening, answered in a step of its own, reads a cut that is wholly
before or wholly after a batch. What the profile's shell still commits itself
(replica rows, the registry, the host set) it hands to the core before
letting go of the store, and the core steps those changes before anything
that reads the store after them. Batching bounds how long a backlog holds
every other input off: at the measured cost of tens of microseconds a frame,
256 frames take several milliseconds. Each stream's queue holds four batches
of live answers: a batch's records go out in one burst, so a reader's slack
is counted in batches, and a subscriber that has read everything when a batch
lands is closed with `Lagged` only after four whole batches arrive without it
reading any. The queue is sized from the batch; the batch is sized from the
step's length alone.

A torn frame in the newest segment means a write is still under way; the
next nudge brings the rest. Streams are not told how far the journal has been
read: an opening ends with `CaughtUp` as it is answered, and what ingest
commits afterwards reaches it live.

### Commit and revisions

`Sqlite::commit` ([`crates/store/src/sqlite.rs`](../crates/store/src/sqlite.rs))
processes the frames in journal order, inside one transaction:

| Record | What commit does |
| --- | --- |
| Item | Assigns the agent's next revision. A key the agent already holds keeps its order and its turn; a key not held yet takes the next order above the highest committed and the turn it is stamped with. Upserts by key. |
| Append | Appends the text to the held item and assigns it the next revision. The broadcast `Append` carries the item's previous revision as `base_revision`. An append naming a key the store does not hold is skipped and counted. |
| Snapshot | Assigns the next revision, stores the snapshot on the agent row and copies its envelope's `status` (an `AgentStatus`) onto the row whole, its title into the row's own `title` column. |
| Snapshot changing what its status's `notice` owes the person | Deletes the agent's pending `notifications` rows and, for a notice a top-level agent raised or any agent's ask, inserts one due after the push delay. Another ask is a change; another ask behind the same one is not. |
| Turn record | Filed at its place among the step's items, in the step's order: one that opens or restates a turn before the first item of that turn the step carries, one that ends a turn after the last item and append of it. Upserted by its id with the next revision and the orders of the first and newest item stamped with it as it is written (see [turns](#turns)). The snapshot is filed after them. |
| `report` on an agent with a parent | Inserts a `deliveries` row carrying a copy of the turn's answer (its ended record's `answer` items' text in order; the interpreter writes that record in the report's own step), the record's outcome and whether it is the incarnation's `last`, for the parent incarnation the agent's row holds (`parent_incarnation`); a report marked last clears `owes_report`. A report whose process marked that the agent waits for its person is written as one that `waits`. |
| `incarnation_end` | Copies the cause, its words and a provider's exit status onto the row as `exit_cause`, `exit_detail`, `exit_code` and `exit_signal`. The row stays live until the daemon marks the agent exited, which keeps this cause, so a daemon that stops in between leaves it for the next one. |
| A subagent's part (`agents`) | Files its items, appends and snapshot under the subagent's own row, with the subagent's own orders and revisions, as the host's are filed under the host. Its starts and ends are its lifecycle, written in the same transaction as the host's cursor, since there is no process whose exit the registry could see later: a start on a row that has ended makes it live and open again and clears its exit cause, and an end on a live one marks it exited with its cause, filing a finished one closed. The commit returns these in journal order for the registry. It never makes a delivery or sets `owes_report`. A snapshot leaves the row's title alone: a subagent's title is the registry's. A part naming no row, or a row that is not one of this agent's own subagents, is skipped and returned. |

Then the row's `ingest_cursor` is set to the offset just past the last frame
and the row is written, in the same transaction as the records it describes.

Three consequences follow:

- Revisions are per agent and strictly increasing, assigned only by the daemon
  that owns the agent. The agent writes zero for `order` and `revision` and
  never learns the values.
- Journal order is item order. An item keeps the order its key was first
  committed at, forever, so a revised item stays where readers saw it.
- Nothing is deleted by commit. An older revision never overwrites a newer one
  in the store or in a client.

The unique index `items_by_position` holds one key per order (the store keeps
the wire `order` in its `position` column), so a bug that would place two keys
at one order fails the transaction instead of corrupting the transcript.

### Turns

A turn is one stretch of the provider's work, as the interpreter states it:
a `Turn` record when it opens and again, whole, when it ends, and a stamp on
every item it emits while the turn is open. Orders are assigned in journal
order and items are stamped while their turn is open, so a turn's items are
contiguous: exactly the orders from its row's `first_position` to its
`last_position`. Items stamped 0 are loose, between turns. At commit:

- A turn's record takes its revision where the turn's life puts it: before
  the turn's first item, and its end after the last item and append of the
  turn, before anything of the next. So every reader of an agent's revisions
  meets a turn before its items, an agent has one unfinished turn at any
  revision, and a turn's end is the newest revision of everything it holds,
  which is what lets a copy that heard the end keep the turn for good. A
  step that ends a turn can still carry its last items: they are filed
  before the end.
- A turn's record says where its items begin, and with its end where they
  stop. While it runs it says no last order: that moves with every item,
  and a record says nothing that changes without a revision of its own, so
  the owner and every copy hold the same record at the same revision. A
  running turn's newest item is whatever the reader holds. A record written
  just before the turn's first item names the order that item takes; one
  written earlier than that is written again, with a new revision, in the
  commit that files the turn's first item.
- A finished turn never changes. A new key stamped with a turn that has ended
  is filed loose; a revision or append to an ended turn's item is committed.
  An end record for a turn that has already ended is not applied: the first
  end stands, as when a new incarnation ends a turn its killed predecessor
  left open and the daemon already ended. The step that says it is that
  incarnation closing what the kill cut off (a streaming text, a running
  call, an open ask): its changes to the turn's items are not filed either,
  and are not reported, so the turn reads as the kill left it.
- Only an agent's newest turn is unfinished. A record with a higher id while
  the newest is unfinished ends that one first, outcome unspecified, at its
  newest item's time.
- When the daemon marks an agent exited (`Sqlite::put_agents`), its
  unfinished turn ends in the same write, outcome exited, with the row's exit
  as its `exit` and at its newest item's time: its process was killed or
  gone before its interpreter could end it. The store leaves the body, which
  only clients read, as the interpreter wrote it. So does each provider subagent's
  that ends with it. The store names the inputs such an end never stated: the
  items the turn began with that carry an input id opened it, and any later
  one steered it.

Each of the three breaks, a new key or a change in an ended turn and an
older turn left unfinished, is an interpreter's bug: the check at the end of
the step names it, with a dump, and nothing is dropped. Ingest tells the
agent's streams of each turn record in commit order, an ended turn with the
items a folded turn draws (its openers, steers, answer and what it presented), a running one
alone, since its items follow as items.

### Provider subagents

A provider subagent is an agent that Claude's Agent tool or a Codex child
thread started inside one of this host's agents' own provider process, its
host. It has a row, a chat and a fleet entry, and no process, directory or
journal. Its host's interpreter writes its parts into the host's journal
(`Step.agents`), and ingest files them under it
([`crates/daemon-core/src/subagents.rs`](../crates/daemon-core/src/subagents.rs)):

- **Its row comes first.** Before a batch commits, a part with a start for an
  agent with no row makes one: `native` set to the provider's id for it, the
  host as its parent, the host's kind and folder, live and working, named
  `sub-` and the first eight hex digits of its id (with the next free suffix
  if taken), and titled with the provider's description. It is published and
  counted as a spawned child is, so a subscriber hears of it before anything
  in it.
- **Its starts and ends commit with its host's cursor.** A start on a row
  that had ended is its parent's model continuing it: live and open again,
  its chat carrying on, its incarnation still 1. An end marks it exited and
  files a finished one closed. The commit writes both, so a daemon that
  stops right after it leaves no row its next start would have to read the
  step again to move. After the commit the registry publishes the change,
  and an end goes through the exit path every agent's takes; it makes no
  delivery, since a subagent's answer goes back to its parent through the
  provider. An end for a row that has already
  ended changes nothing: a resumed Claude reports the subagents the last
  process left as stopped.
- **It ends with its host.** When the host's process ends, every subagent of
  it still live is marked exited in the same write as the host, with its own
  cause if a part already gave one and the host's otherwise; a journal cut
  short gives both the daemon's cause.
- **Its chat opens like any other** of this host's agents: the replay, then
  `CaughtUp`. The start's sweep looks for no directory or process of a
  subagent.
- **Its host is never told of it** as a child to wait for: it sends no report.
  The host's own process follows its subagents from the parts it journals.
- **Two checks** at the end of the step name an interpreter that breaks the
  shape, with a dump: a part that gives a subagent items after its end with
  no start to continue it (the items are kept), unless the part carries an
  end of its own, as a resumed host's does when it closes the steps of a
  subagent its killed process left; and a part naming an agent
  that has a row but is not one of the host's own subagents (skipped). A part
  naming no row at all, with no start, is skipped and counted
  (`Ingested.skipped`) but is no fault, since a resumed provider may report
  the end of a subagent this store never held, such as one started before
  the session ran under amux.

Blobs a subagent attaches live in its host's directory, and `GetBlob` for a
subagent reads them there. A push for a subagent's ask names it by its title.

### At-least-once emission

The agent can re-emit records the journal already holds: after a crash it
resumes from its checkpoint and re-derives from the provider's own record. This
is accepted rather than deduplicated. Items are keyed by the provider's own
identifiers, so a re-derived item has the same key and content. Commit gives it
a fresh revision and keeps its order, and clients merge by key with no visible
change.

Appends cannot double, because re-derivation after a restart always emits full
items: every stream ends with a full item, at every restart boundary too.

The `deliveries` primary key includes the child's incarnation, kind and turn
id, and the insert is an upsert, so a turn end committed twice is one row.
Agent messages are deduplicated by the recipient's daemon against the
recipient's items by envelope id, using the `items_by_input` index, once
the message's row has committed; a message handed over again before that
(a busy recipient draws the row only when a turn takes the message, though
its step says it accepted it at once) is answered by the recipient's
interpreter, which takes each envelope id once per incarnation.

### Checkpoints and reclaiming segments

The profile's core checkpoints an interval (`Launch.checkpoint_interval_ms`,
a minute) after any commit to the store, and when its input ring fills
first. A checkpoint is one job. The step that takes it reads the cursor of
every agent committed since the last checkpoint and asks for a WAL job: a
passive WAL checkpoint on a connection to the store of the job's own
(`Sqlite::checkpoint_wal`), which SQLite syncs, run off the core's thread
because moving the WAL can take tens of milliseconds. Until that job ends,
every input that may write (ingest, the registry, deliveries, trust,
drafts, blobs, replica absorbs) waits in the core in the order it came;
reads, subscriptions, presence, routing and peers' reads step on. The step
that hears the WAL job is done serializes the core, with what waits still
waiting, and hands the state to the driver, which starts a ring segment at
it and feeds one input back; that step lets what waited through, so the
new segment records it, and marks the checkpoint's cursors durable. A WAL
job that cannot move the whole WAL (a reader held it) lets go of what
waited at once, and the next checkpoint is tried an interval on.

Every write to the store is the core's, and SQLite's own automatic
checkpoints are off (`wal_autocheckpoint=0`): the WAL job and the clean
shutdown's flush are the only times the WAL reaches the main file. So the
main file holds exactly what was committed before the hold, whatever the
core commits after it stays in the WAL, and the main file and the state are
the daemon as of one step. The driver records every input the core steps in
`core-ring/` before stepping it, and starts a new ring segment at each
checkpoint: the newest checkpoint and the inputs since rebuild the core.

A segment is deleted only when it lies entirely below an agent's cursor as of
the last checkpoint that reached the drive, so the journal is never the only
copy of something the store might lose. When a checkpoint job is done the core
asks `journal::reclaimable` for the segments wholly below each cursor it
holds, keeps the newest `KEPT_SEGMENTS` (2) of them for dumps, and deletes the
rest; a failed checkpoint deletes nothing and the next is tried an interval
on. Journal therefore waits up to a checkpoint interval to be reclaimed.

## Durability

| Rule | Where |
| --- | --- |
| The agent writes its journal with plain writes and no fsync. | `journal::Writer` |
| The store runs WAL with `synchronous=NORMAL`: no fsync per commit; SQLite syncs at its checkpoints. | `Sqlite::open` in [`crates/store/src/sqlite.rs`](../crates/store/src/sqlite.rs) |
| A journal segment is deleted only below the cursor of the last checkpoint on the drive. | `Daemon::checkpoint_done` in [`crates/daemon-core/src/checkpoints.rs`](../crates/daemon-core/src/checkpoints.rs) |
| `<data_dir>/generation` holds the boot id seen at the last start, a clean-shutdown flag and a counter. | [`crates/node/src/generation.rs`](../crates/node/src/generation.rs) |
| At start, before anything is served: if the boot id differs and the flag is clear, bump the counter; then rewrite the file with the current boot id and the flag cleared. | `daemon_core::generation::at_start` decides; `Generation::start`, called from `node::start`, writes |
| At clean shutdown, last: stop links, background work and watchers, flush every store with `fullfsync`, then set the flag. | `Daemon::shutdown` in [`crates/node/src/daemon.rs`](../crates/node/src/daemon.rs) |
| Both generation writes, and the core's checkpoint, are temp file, fsync, rename, fsync of the directory: the fsync and checkpoint jobs. | `driver::fsync` in [`crates/node/src/driver/mod.rs`](../crates/node/src/driver/mod.rs) |

Why the file exists: revisions are published to other machines, and the store
commits without syncing. A power cut can roll the store back to before
revisions a peer has already seen, and the host would then mint the same
numbers again for different content. Only an unclean reboot loses the page
cache. A daemon crash, an agent crash, an update and a clean reboot lose
nothing committed, so none of them change the counter.

The counter is the host's generation. It travels on the host's inventory entry
(`HostEntry.generation`) and opens every session stream the host serves
(`Opening.generation`). A peer source stores it on the block its Reset begins
(`source_generation`) and names it when it resumes after its cursor; the
origin answers a cursor of another generation with a Reset and a fresh tail,
which forgets every row held under the old one, so each replica is reset on
its own stream. The inventory's `CaughtUp` records the new
generation (`Sqlite::record_host_generation`) for the host entry this machine
publishes. That invalidation restores consistency between machines; it cannot
recover work whose only copies were lost.

After power loss on the origin:

- The store opens at its last durable transaction, with the cursor and
  `next_revision` that go with it.
- Ingest finds the cursor either still inside the journal, and re-reads the
  same frames from there, producing the same revisions with the same content;
  or beyond the journal's end (`journal::end`), because the unsynced journal
  lost its tail. In that case `Sqlite::rewind_cursor` moves the cursor back to
  the last whole frame and keeps `next_revision`, so whatever the agent writes
  again takes revisions every reader has not seen.
- Raw terminal bytes from those seconds are gone.

The Windows boot id is the boot time rounded to ten seconds. A reading that
lands across a rounding edge looks like a reboot, which bumps the counter only
after an unclean shutdown, the safe direction.

## The store

One SQLite file per profile, `profiles/<profile-id>/store.sqlite`. It is the
truth for this host's own agents, a cache of paired hosts' agents, and the only
history any client on the machine reads.

### Writer and readers

The profile runtime is the store's only writer and only reader: the daemon on
a desktop, and the embedded runtime in the phone app. No client opens the file,
not even the terminal client on the same machine. Every client reads through
`SubscribeSession`, `ListEntries`, `ListItems`, `ListMessages` and `GetItem` against its local runtime; on the phone that is
an in-process call. The profile's core thread owns the open store: every
write is made in the core step that decides it, and every read the runtime
serves runs on that thread in one read transaction, so each read sees one
commit point and no lock is needed. The one other connection is the passive
WAL checkpoint, which the driver runs as a job off the core thread (see
Durability). Every store write—including pairing, unpairing, and trust updates—runs as a
fast SQLite WAL transaction under `synchronous=NORMAL` with no synchronous
`F_FULLFSYNC` inside `Daemon::step()`. Unpairing immediately starts an
off-thread WAL checkpoint so revocations sync to disk right away without
blocking the core thread. Process crashes and clean reboots are 100% durable;
sudden whole-machine power loss before the next WAL checkpoint (scheduled up to
60 seconds after other commits) may roll back recent writes cleanly with zero
database corruption.

The runtime's interface is `store::Sqlite`, in
[`crates/store/src/sqlite.rs`](../crates/store/src/sqlite.rs):

| Method | Use |
| --- | --- |
| `agent`, `agents` | Agent rows, own and replica |
| `agent_by_id`, `agents_of_parent`, `agent_by_name` | The row an agent id names (this host's own first), a parent's children on any host, and every row with a name |
| `cut(agent, n, budget)` | The snapshot, the marks, the newest `n` outline entries of the block within `budget` bytes and the marker, read together: what a subscription opens with |
| `marks(agent)`, `message_previews(agent, orders)` | The orders of the items a person sent: an own row's from its index, a copy's as its origin gave them; and the start of each of those messages with the start of its turn's answer |
| `entries(agent, before_order, limit, budget)` | Older outline entries, newest first, from the block only; says whether it ended at the limit, at the block's boundary, or at the end of history |
| `turn_items(agent, turn, after_order, limit, budget)`, `turn_whole` | One turn's items, oldest first; whether a copy holds a finished turn whole |
| `get(agent, key)` | One held item, in the block or not |
| `after(agent, revision, budget)` | The outline records a peer holding everything through `revision` is missing, or `None` when they weigh more than `budget` bytes |
| `commit` | Journal frames into an own row |
| `absorb` | Records from a peer into a replica row |
| `item_by_input`, `last_n`, `cursor`, `live_descendants` | The item carrying an input (for an agent message, proof its recipient took it), the newest rows of the block, a row's cursor (ingest for an own row, source for a replica), and the live agents below a parent across hosts |
| `mark_seen` | Clears an own row's unseen turn, unless a later one than the turn named ended since |
| `set_approvals` | Leaves on an own row what its agent still asks once its process is gone |
| `put_agent`, `put_agents`, `set_descendants`, `delete_agent`, `set_marker` | A row whole, or the columns its role owns (several rows in one write, each own row written exited with its unfinished turn ended); an own row's count of live descendants; an agent removed whole, with its items, turns, deliveries and notifications; the in-memory CaughtUp and Detached markers |
| `rewind_cursor`, `record_host_generation`, `host_generation` | Power-loss recovery on this host; the generation a peer last reported |
| `trusted_hosts`, `put_trusted_host`, `set_last_seen`, `remove_trusted_host` | Paired hosts, and when each last had a link; a removal forgets the host's generation too |
| `known_devices`, `put_known_device`, `remove_known_device` | The unpaired hosts a person has looked at or ignores |
| `introductions`, `put_introduction`, `remove_introduction` | What paired hosts are still to be told of each other |
| `draft`, `put_draft`, `delete_draft`, `drafted` | The unsent draft for an agent, as the client encoded it, and the agents that have one |
| `record_recent_directory`, `remove_recent_directory`, `recent_directories` | The folders agents were started in, newest first, the 200 most recent kept, and those their person took off the list |
| `put_delivery`, `deliveries`, `remove_delivery` | Completion reports a child owes its parent on another host |
| `turn` | One turn's row |
| `notifications`, `remove_notifications`, `remove_notification` | Pushes owed for an agent's attention |
| `pool_bytes`, `sweep_own`, `sweep_replicas` | Retention |
| `flush_to_drive`, `checkpoint_wal` | Clean shutdown's synced checkpoint; the passive checkpoint on a connection of its own |

Each call is one transaction, and SQL does the work: an item is one upsert
that keeps a held key's order, a replica's item is written only over an older
revision, and a pool's bytes are a running total triggers keep. Every write to `agents` and `items`
but one is an `INSERT ... ON CONFLICT DO UPDATE` that names the columns its
writer owns, and a commit's writes must stay so, because the daemon's
crash-injection tests fail a commit with a `BEFORE INSERT` trigger, which a
bare `UPDATE` would slip past. The exceptions are bare `UPDATE`s run
outside any commit: `rewind_cursor`, in power-loss recovery, and the
clearing of an own row's experimental entries as the store opens. Each
upsert's columns are its writer's: an own row's registry columns come from
the daemon and its experimental map from the experiments it runs, a
replica's registry columns and map from its origin's inventory row, and the
snapshot envelope and cursors from commit or absorb. The conformance suite in
[`crates/store/tests/conformance.rs`](../crates/store/tests/conformance.rs)
holds the store to its answers against a temporary database file.

A replica's CaughtUp and Detached markers are not persisted. They live in
memory beside the connection and are rebuilt as sources run. An agent of this
host has no marker: its opening always ends with `CaughtUp`.

### Schema

The schema is the text in
[`crates/store/src/schema.rs`](../crates/store/src/schema.rs).

`agents`: one row per agent, own or replica, keyed by `(origin_host, agent_id)`.

| Column | Meaning |
| --- | --- |
| `origin_host`, `agent_id` | This host for own rows; the owning host for replicas |
| `kind` | The agent's `Kind`, as its wire integer |
| `provider` | The agent program's provider id: `claude`, `codex`, or an ACP agent's |
| `name`, `folder` | As the registry holds them; every agent has a name, given or chosen by the daemon |
| `parent_host`, `parent_id` | A child records its parent as host and id, because families cross hosts |
| `started_by_host`, `started_by_id` | The agent that asked for this one with no parent, when an agent did: where it came from, never an edge of a family |
| `lifecycle`, `exit_cause`, `exit_detail`, `exit_code`, `exit_signal` | Live or exited, and why: the `ExitCause` as its wire integer, so a cause from a newer host is kept and served as it came, the cause's own words, and a provider's own end's exit code or signal. Owned by the daemon: commit copies the agent's own cause from its journal's `incarnation_end`, and marking the agent exited records the daemon's own cause only where the row has none. A resume clears them. |
| `status` | An encoded `amux.v1.AgentStatus` (phase, since-when, working-on, git facts, background job count, row line, settings, notice), copied from the newest snapshot's envelope at commit, and on a replica row when absorb takes a snapshot from the origin. The snapshot's own `at_ms`, never commit time, orders own rows' retention. A replica row also takes it from the origin's inventory row, which carries no last activity, so replica retention orders by its `phase_since_ms`, which every replica row has. One column for the whole status, so a field the status gains needs no migration |
| `title` | What a person reads the agent as when it is not the name: the status's title, kept in a column of its own because a rename clears it and the registry sets a provider subagent's |
| `unseen_turn` | The newest turn the person has not been shown, 0 for none ([seen turns](PROTOCOL.md#seen-turns)). Commit sets it in the write that stores the turn's end, and marking an agent exited sets it for the turn that ends; `mark_seen` clears it. A registry write leaves it alone, and a replica row takes its origin's from the inventory row |
| `unseen_failed` | That turn failed or was cut short. Written, cleared and copied with it |
| `descendants` | Live agents below this one. An own row's is counted by its daemon whenever a row below it is written or removed, walking into its own agents and taking each replica's count for what lies below it; a replica row takes its origin's count from the inventory row. A registry write leaves it alone |
| `filing`, `filed_at_ms` | `amux.v1.Filing` as its wire integer (open, pinned, closed), apart from lifecycle, and when the filing last changed on the origin's clock (pins list in this order) |
| `name_given` | 1 when a person or parent chose the agent's name rather than the daemon generating one |
| `snapshot` | The newest snapshot, body opaque; it carries its own revision |
| `ingest_cursor` | Own rows: the journal offset committed through |
| `next_revision` | Own rows: the revision the next record takes |
| `source_cursor` | Replica rows: the origin revision this agent's source is complete through |
| `source_generation` | Replica rows: the origin generation the block was taken under, from the `Opening` of the stream whose `Reset` began it |
| `complete_from_order` | The order from which the held rows are known to be contiguous up to the newest (see below) |
| `exhausted` | No older history exists: the origin said so, or retention trimmed it |
| `marks` | Replica rows: the origin's `Marks`, encoded, with those that came live since; NULL until the origin has said, and once eviction has taken the block. An own row's is always NULL: its items answer |
| `owes_report` | Own rows: the incarnation has not yet sent its parent its last report, from its start until a turn end marked `last` (and again should a later turn start). An incarnation that exits still owing one, its turn open or ended idle, tells its parent it failed. |
| `created_at_ms`, `incarnation` | Creation time and the `spec.<n>` it is running |
| `parent_incarnation` | For an agent with a parent, the newest incarnation of the parent that has spoken to it, as the caller header of the parent's own calls states it: the create, a message, input or a resume. An own row keeps the larger of the stored and the written value, so no write lowers it; a replica takes its origin's. A child's reports are stamped with it, and its parent's exit is weighed against it. 0 for an agent with no parent |
| `native` | An encoded `amux.v1.NativeChild` on a provider subagent, the provider's id for it; NULL on an agent amux started. Owned by the registry; a replica copies its origin's |
| `review` | An encoded `amux.v1.AgentReview` summarizing the person's review of this agent's working tree; NULL without one |
| `approvals` | An encoded `amux.v1.AgentApprovals`: what the agent asked its person to allow that takes a key, without the key; NULL for nothing. An own row's is its newest snapshot's, less what `set_approvals` took away since, and a registry write leaves it; a replica copies its origin's |
| `creating` | Own rows: 1 while a new workspace is still being created for the agent |
| `worktree` | What the worktree made for the agent got of its checkout (`MadeWorktree`), once it is made |
| `run_incarnation` | Own rows: the incarnation the current run began at; NULL when not running |
| `experimental` | What the row says to everyone under each experiment: the wire's `Agent.experimental` map, version to encoded message, which the store never decodes. Held as a message whose one field is that map, so the column holds the entries as the wire encodes them; NULL holds none. A replica's is its origin's, replaced whole by each inventory row whatever this host runs, so a host with an experiment off still stores and serves a peer's entries, and those of versions it has never heard of. An own row's is written by the experiments this host runs (`Sqlite::set_experimental`); a registry write leaves it. See [experiment tables](#experiment-tables) |

Kind, lifecycle and exit cause are stored as their wire integers, and the phase inside the encoded status, so a value from
a newer peer is stored and served rather than refused.

`items`: one row per item, keyed by `(origin_host, agent_id, key)`.

| Column | Meaning |
| --- | --- |
| `key` | The interpreter's key |
| `position` | The wire `order`: transcript position, assigned once per key |
| `revision` | Assigned on every upsert |
| `at_ms` | When it happened, from the envelope |
| `input_id` | Set on a prompt's reflection and on an agent message's item |
| `text` | The one appendable field |
| `kind` | The envelope's `Kind`, as its wire integer: which per-kind body this is |
| `attachments` | The envelope's attachment list, encoded |
| `body` | The per-kind body, never decoded or re-encoded by the store |
| `turn` | The turn it was first committed in, kept on every revision; 0 between turns |
| `from_person` | 1 where a person sent these words to the agent |

Three indexes sit on `agents` beside its key, because provider subagents
multiply its rows: `agents_by_parent` (a family, by `parent_host` and
`parent_id`), `agents_by_id` (an agent by its id alone, which is unique
across hosts) and `agents_by_name` (`(name, origin_host, agent_id)`, for
fleet-wide name lookup and prefix queries).

Five indexes sit on `items`: `items_by_position` (unique: one key per order),
`items_by_revision` (what `after` reads), `items_by_input` (partial, where
`input_id` is set: the agent-message dedupe), `items_by_turn` (a turn's
items by order) and `items_from_person` (partial, where `from_person` is set:
the orders of the person's messages, read for every opening from the index
alone, without a message's row).

`turns`: one row per turn of an agent the store holds, keyed by
`(origin_host, agent_id, turn)`, the interpreter's id from 1.

| Column | Meaning |
| --- | --- |
| `revision` | The revision of its newest record |
| `first_position`, `last_position` | The orders of its first and last item: `first_position` NULL until it has one, `last_position` NULL until it ends |
| `started_at_ms`, `ended_at_ms` | When it opened and ended; `ended_at_ms` NULL while unfinished |
| `outcome` | How it ended, a `TurnOutcome` as its wire integer |
| `opened_by`, `steers`, `answer` | Item keys, each list length-delimited, oldest first: the inputs that opened it, those delivered into it, and its last stretch of the agent's reply |
| `body` | An encoded `amux.v1.TurnBody` (the failure's words, and how long the provider measured the turn to work), never decoded or written by the store; a dump redacts it |
| `exit_cause`, `exit_detail`, `exit_code`, `exit_signal` | For a turn that ended exited, the `IncarnationEnd` it went with, as the row's columns hold one; NULL otherwise. A dump redacts `exit_detail` |

Three indexes sit on `turns`: `turns_by_position` (turns by their first order),
`turns_by_revision`, and `turns_unfinished`, a partial index of the turns not
yet ended, so an outline finds the running turn without reading every turn.

The rest:

| Table | Rows |
| --- | --- |
| `deliveries` | The daemon's outbox to parents: a child's report that a turn ended (`text` is its answer, `outcome` how the turn ended, `last` whether it was the incarnation's last, `waits` whether the child waits for its person) or, with `exited` set, that the incarnation ended without a last report (`exit_cause`, `exit_detail`, `exit_code` and `exit_signal` say how, as the row's do; always the incarnation's last), so each child incarnation sends exactly one last report. Keyed by child, incarnation, `exited` and turn id; the parent is the one the child's row names, and `parent_incarnation` the incarnation of it the report is for, copied from the child's row in the transaction that writes the report. Holds a copy of the message, because retention may remove the child's transcript while a parent is offline. |
| `notifications` | The push outbox: one row per turn into `needs_you`, keyed by agent and snapshot revision, with a due time (`due_at_ms`), the agent's `name`, and `notice` (an encoded `amux.v1.Notice` built from the status alone). Deleted unsent if the phase leaves `needs_you` first, and with the agent. |
| `hosts` | One row per peer host: the generation its inventory last reported, for the host entry this machine publishes. |
| `trusted_hosts` | One row per paired host: its pinned key, name, when it was paired, whether it is on the account, what it last said of itself (signed in, platform), its SSH target, the addresses it last answered at and the addresses it listed with their sources (both JSON), when a link of its own was last up (`last_seen_ms`, null until the first since it was paired, 0 when nobody kept the time), the paired host that introduced it, and whether a person has looked at the device list since. Written under normal WAL commits, with unpairing kicking off an immediate off-thread WAL checkpoint so revocation reaches the main file promptly. |
| `known_devices` | One row per host this profile is not paired with that its person has looked at on the device list or ignores: the name and platform it last gave, and `ignored`. A host with no row is new to the list. |
| `introductions` | One row per paired host to be told of another: who is told, who it is about, whether to pair with it or forget it, and what it answered while the other half waits ([introductions](PROTOCOL.md#introductions)). Gone once both halves are told, or undone. |
| `drafts` | This machine's clients' unsent draft per agent, an encoded `amux.v1.Draft`. Deleted when it is emptied and when the agent goes. |
| `recent_directories` | The directories agents were started in, with when each was last used: the 200 newest are kept, and a directory stays after the agents that ran there are deleted. One its person took off the list is kept, marked `removed`, until an agent starts there again, so the same folder found in Claude Code's and Codex's own sessions stays off too. |
| `reviews`, `review_snapshots`, `review_bases`, `review_rounds`, `review_comments`, `review_read_files` | Each own agent's one review ([reviews](REVIEWS.md)): the base it began with; the snapshots it keeps, with the base commit each is compared against and every other base each has been shown against; the rounds sent; every comment with its anchor, snippet, round and revision; and the files marked read, each with the content it was read at. Written and read in [`reviews.rs`](../crates/store/src/reviews.rs), and gone with the agent. |
| `accounts` | The provider accounts this host knows: who each is and its limits as last stated, window by window, with `current` on the one the provider is signed in to here. |
| `activity` | What this host's own agents used, one row per quarter of an hour, agent, account and model: tokens by how they were read and written, the time their turns worked, and the cost where the provider said one. A quarter of an hour, because every time zone's hours and days start on one. Filed from a step's `usage` in the transaction that commits the step and moves `ingest_cursor`, so whatever stops the daemon, each step counts once. |
| `activity_agents` | The agents activity is filed under, as they were last known (provider, name, repository). They outlive their rows in `agents`, so what a deleted agent used still has a name. |
| `sandbox_activity`, `sandbox_activity_agents` | The same of the agents in each sandbox this host looks after, as the sandbox said over the link to it. The sandbox is part of both keys, and is the one the link is to, so what one says of its agents never stands in place of this host's own or another sandbox's. What it says of a stretch replaces what it said before. |
| `host_providers` | What each paired host last said its providers offer, its accounts among them, so a phone that starts while its hosts sleep still shows what is left. Replaced when the host says more, and gone when it is unpaired. |
| `item_pools` | Running byte totals of `items` and `turns` per `origin_host`, maintained by triggers for retention sweeps (see [Retention](#retention)). |

The schema's own text comments every column.

There are no blob tables. A blob is a file in its agent's directory; its name,
mime type and size are on the attachment in the item that references it, and it
lives as long as that directory. See [attachments](ATTACHMENTS.md).

The outbox drains are in [`crates/node/src/outbox.rs`](../crates/node/src/outbox.rs).
The shipped daemon installs `HttpSender` as the push sender, which posts each
notification row that falls due to the account service. The phone runtime
installs `NoopSender`, so its rows fall due and are deleted without a push
being sent.

### Schema and migrations

The schema is an ordered list of SQL texts, `MIGRATIONS` in
[`crates/store/src/schema.rs`](../crates/store/src/schema.rs). Opening a store
runs the entries the file has not had and stamps its `user_version` with how
many it now holds, all in one transaction that takes the write lock first. A
fresh file has had none, so it is given them all, and its `application_id` is
set to mark it an amux store; any other SQLite file is refused as foreign.
The daemon opens every profile's store when it starts, so a change to the
schema reaches every store the next time amux starts. Every table is
`STRICT`, so a value of the wrong type is refused rather than stored.

A migration that fails is undone with the rest of its transaction: the error
names the file and the migration's number (`OpenError::Migration`), the daemon
does not start, and the file is left exactly as it was.

Two rules keep every build able to open every store:

- **A migration only adds.** A table, an index, or a column that is nullable
  or has a default; it may fill what it added. Nothing is dropped, renamed or
  retyped. A build from before the migration names its own columns in every
  statement, so it still reads and writes the file. That is what a rollback
  does: a store stamped higher than a build knows is opened as it is, with no
  migration run and the stamp left alone.
- **A released migration never changes.** A store that ran it is never given
  it again, so an edit would reach fresh stores only.

`just store-check`, which CI runs, holds both against the latest release.
Nothing carries a store from before 0.10.44 forward.

To change the schema:

1. Append an entry to `MIGRATIONS`, written as the others are, a raw string
   `r#"..."#`, with a comment saying what it is for. `just store-check`
   refuses a list holding anything else, since it could not read it. Never
   edit an entry a release shipped.
2. Read and write the new column or table in
   [`rows.rs`](../crates/store/src/rows.rs). Take a new column's default, or
   NULL, to mean what builds before the migration did: a row an older build
   wrote after a rollback holds nothing else, even when the migration filled
   the column for the rows it found.
3. Run `just store-check` and the store's tests (`just test -- -p store`).
   The upgrade test (`crates/node/tests/upgrade.rs`) opens a profile each
   release wrote, so the migration also runs there against a real store.

A change that cannot be made by adding, such as a column whose meaning must
change, gets a new column or table that the code fills as it goes, and the old
one is left in place unread.

### Experiment tables

An experiment keeps up to three kinds of data, and they live in different places:

- **What a row says to everyone** rides on the row, in the agents table's
  `experimental` column. The column is promised like every other; the entries
  in it are not. Only agents rows carry a map (on the wire `Agent`,
  `HostEntry`, `Snapshot`, `AgentSpec`, `QueuedInput`, `PromptSubmission`,
  `Prompt` and `Attachment` do); a host row gets one when an experiment first
  needs it.
- **A host's own working state**, which nobody else reads, lives in tables
  of the experiment's own, named with the version's prefix (for example
  `exp_sample_1_*` for `sample/1`).
- **Files outside the store**, when an experiment needs them, sit in the
  agent's directory under a name of the experiment's own, and are
  experiment data like its tables: the daemon removes them when it next
  opens the profile with the experiment off. An older build leaves them
  alone, as it does any file it does not know.

Experiment tables are outside both rules: their shape may change in any
release, and losing them is the price of shipping early. Each version of an
experiment has tables of its own, declared in
[`crates/store/src/experiments.rs`](../crates/store/src/experiments.rs)
rather than in `MIGRATIONS`, each named with its version's prefix. They have
real columns and indexes, and are `STRICT` like every other table.

When the daemon opens a profile's store (`Sqlite::open_with`), it creates the
tables of the experiments it runs and drops every `exp_` table that does not
belong to one of them at the version this build implements, rows and indexes
with it. So a new version never reads an old version's rows, switching an
experiment off frees its space. In the same
transaction it clears from its **own** rows every experimental entry of a
version it does not run, so switching an experiment off, or moving to a
build at another version, takes back what this host's rows said under it. A
host speaks only for its own rows: replica rows keep what their origins
wrote. Every other opener (`Sqlite::open`, which the dump and replay tools
use) touches no `exp_` table and no entry. A dump's redacted copy drops
every `exp_` table and clears every row's `experimental` column, since no
experiment says how its data redacts and a workspace's entry names a folder.
No migration may name an `exp_` table; `just store-check` reads only
`MIGRATIONS`, and a store test fails on one that does.

Graduating an experiment converts none of its rows: the settled design gets
a migration of its own, written as if the experiment had never existed, the
experiment's tables are dropped the next time a store opens, and its
entries are cleared from own rows like any version the build does not run.

Rejected: keeping a row's experimental entries in experiment tables. A node
with the experiment off dropped them from the replicas it stored, so a
client whose node cannot switch the experiment on (the phone's, which runs
none) never saw them: the phone could not warn that deleting an agent takes
its worktree, nor send consent to discard its changes.

Rejected: one generic table of encoded records for every experiment's
working state. Tables of their own cost a create and drop when the store
opens, and in return an experiment gets queries, indexes and joins, tables
`sqlite3` reads, and a graduation whose table can become the real migration.
This is about state only the host reads; what a row says to everyone rides
on the row.

### Own rows and replica rows

One table and one `origin_host` column hold both, with two write paths and two
retention policies.

Own rows are the truth. Only `commit` writes their records; they are removed
only by delete and by retention.

Replica rows are a cache of a paired host's agent. Only `absorb` writes their
records, copying the origin's revisions and orders as received. Each replica
agent has one source in [`crates/daemon-core/src/sources.rs`](../crates/daemon-core/src/sources.rs):
one `PeerService.FollowSession` to the origin, naming a tail of K outline entries and, when it holds a
block, its cursor: its `source_cursor` and `source_generation`. With no cursor the origin sends the tail;
with one it sends what was revised since when that weighs no more than a tail may, and otherwise
`Reset` and the tail. The source holds
the origin's replay until the `CaughtUp` that ends it and then absorbs it in
one go, so a stream that dies midway never leaves the block half-replaced.
The origin sends that `CaughtUp` as soon as the replay is out, so the copy
waits on nothing but the bytes. An exited agent has no source once its copy is
whole. Its row in the origin's inventory says the revision its conversation
ends at (`Agent.ended_at_revision`), so a daemon that starts again, or whose
link comes back, asks only after those its copies fall short of, and once the
listing is in. Live agents' sources open with the listing.

**The block.** A replica's rows for an agent are either empty or one
contiguous block ending at the origin's newest row, and only the agent's source
writes the top of it. `complete_from_order` records where the block starts.
That is what lets many subscriptions and any number of pages share one cache
with no reconciliation: a page inside the block is served from it; a page below
it is fetched from the origin and extends the block.

**Outline entries.** A chat is read by outline entries
(`Sqlite::entries`, `cut`, `after`): each finished turn with
items is one entry, at its first item's order, carrying the items a folded
turn draws (its openers, steers, answer and what it presented), and every loose item is an entry
of its own. The running turn is one entry too, the newest, and only an
opening (`cut`) carries it: its record with what opened and steered it, then
its newest items (at most `wire::RUNNING_TURN_TAIL`, 24); its earlier work is
read with `turn_items`, never paged. With no items yet it rides beside the
count: it has no order, so a tail of n entries that it took a place in would
leave a copy no item or turn to say where its block begins. A page
(`entries`) holds finished turns and loose items only: walks down the
indexes (loose items by `items_by_turn`, finished turns by
`turns_by_position`), each at most the page's length, merged, then cut at its
count or before the entry that would pass its byte budget
(`store::PAGE_BYTES`, 256 KiB), never below one entry, so a page always
holds an order to page below. A page below an order holds the entries wholly
below it: a finished turn reaching the order is not among them.
`turn_items` reads one turn's items, oldest first. A catch-up
is every record revised since, as an outline holds it: an item no
finished turn holds, the unfinished turn's record alone, and each turn that
ended since as its entry. Since a finished turn never changes, a turn that ended
before the copy's cursor is never in it.

The block counts from `complete_from_order` in outline form too: every entry
at or above it is held, a finished turn at least as its outline. One finished
turn may reach across it from below: a copy that joined while the turn ran
holds its items from where it joined, and, from its end, the items it draws
folded, which is all an outline holds of it. The outline's block then starts
at that turn's first order, and only the outline's: below `complete_from_order`
the turn's items may have gaps an item reader must not page over. A page of
entries joins the block anywhere from that first order up to
`complete_from_order`.

What a copy holds of a finished turn is always in its final state, so the turn
is **whole** when the copy holds every item of it (as many stamped with it as
its orders span; no column records it) and otherwise **outline** (its record,
the items it draws, and any a fetch has brought so far). A stream carries every
item revised since the copy last heard, so a turn whose end it carries after
its items is whole. A turn's entry carries only the items it draws, so a turn
the copy did not hear end, in a catch-up, a tail or a page, keeps
those alone: any other item of it the copy heard while it ran may have changed
since. A Reset under the same generation drops what the copy heard of turns
still running, their records with their items, for the same reason: its tail
says again the one turn that runs now. A fetch of a turn's items is kept only
when the copy held the turn finished as it asked: it then brings them in
their final state, and makes the turn whole once every one is held. One
asked for while the turn ran is answered to its reader and not kept, since
text the stream added meanwhile to an item the copy does not hold is not
kept either, and the page's copy of that item would stay short of it. The owning host
holds every turn whole.

**Absorb.** Every write into a replica goes through `Sqlite::absorb`:

| `Absorb` | Effect |
| --- | --- |
| `Delta { events, shown, live }` | Joins the block above its newest row. Items are upserted unless a newer revision is held; an append applies only when its base matches; a snapshot only when newer; a turn record only when newer. Live records advance `source_cursor`; a catch-up does not. `shown` are the items the ended turns' events carry, kept wherever their orders fall without moving the block, so a copy that joined a turn late folds it with its opener. |
| `Outline { entries, marks }` | A catch-up, absorbed as a delta that is not live; a turn that ended since keeps only the items its entry brought. |
| `Reset { tail, turns, snapshot, generation, marks }` | Starts the block again from the tail under the origin's `generation`: `complete_from_order` moves to the tail's oldest entry, a finished turn's first order among them. Rows below stay stored and are served by `GetItem`, but do not count as contiguous; the items of turns not held finished go. Under a generation other than the block's, every held row is forgotten first: the origin numbers orders and revisions afresh after an unclean reboot, so nothing held compares with the tail. |
| `Entries { before_order, entries, exhausted }` | Extends the block downward by an origin's page of entries wholly below `before_order`, only where `before_order` meets the outline's block. A page that does not join is served to its requester and not stored, because only a source starts a block. |
| `TurnItems { items }` | Keeps a page of one finished turn's items fetched from the origin; the turn is whole once every item of it is held. |
| `CaughtUp(revision)` | Sets `source_cursor` to the revision the origin's replay is complete through |

A `Reset` and an `Outline` also bring the origin's marks, which replace the
copy's whole; a live item from a person adds its own, and an `exhausted` page
takes those below it, which the origin has trimmed since. The copy cannot read
them from its items, as it holds only part of the chat.

Absorb is idempotent by key, and an older revision never overwrites a newer
one, so pages and a live source need no coordination. The row's snapshot and
`source_cursor` are written in the same transaction as the items they describe.

A replica row is dropped when its origin's inventory, read to `CaughtUp`, does
not list the agent, and when its host is untrusted. A change of the origin's
generation resets the block instead, on the agent's own stream.

### Retention

Retention runs when the runtime's background work starts and then every ten
minutes (`ProfileRuntime::start_retention` in
[`crates/node/src/retention.rs`](../crates/node/src/retention.rs)). The store
decides what goes; the daemon then closes the removed agents' streams, tells the
fleet (`AgentRemoved`) and deletes their
directories, which takes their blobs with them. An item costs the bytes of the
envelope's variable fields, 4 bytes for its kind and a fixed 48 bytes a row,
and a turn row its key lists, its body and 48 bytes, counted in the store's
SQL. History is weighed and cut in entries: a loose item, or a turn with every
item of it held, the running turn included. A cut never splits a turn, and a
turn's row goes with the last of its items.

A sweep starts from each pool's bytes, and summing them reads every page of
`items`, which on a store of tens of megabytes takes about a hundred
milliseconds cold. So the store keeps them as running totals in a persisted
`item_pools` table (keyed by `origin_host`) maintained by triggers on `items`
and `turns` (`crates/store/src/schema.rs`). Keeping `item_pools` persisted
avoids a cold full-table scan on open on the single daemon-core thread (a
`TEMP` table rebuilt on every open was rejected for that startup latency). The
triggers rely on `items` and `turns` being written only via upserts and
deletes (never `INSERT OR REPLACE`, which removes the replaced row without
firing `AFTER DELETE` triggers).

**Own rows** (`Sqlite::sweep_own`, in
[`crates/store/src/retention.rs`](../crates/store/src/retention.rs)), against
the profile's own budget:

1. Remove closed agents that have exited whole, least recent activity first.
   An agent the person has not closed is never removed whole, live or not:
   an exited one they never looked at stays in their fleet. A closed child
   whose parent is live is skipped, because its parent can still send to
   it; under an exited parent it goes, even one the person kept, so a
   long-lived agent's finished one-shot children are reclaimed. A provider
   subagent that has ended loses its rows in the same order, whether or not
   the person closed it and while its host lives: a long-lived agent may
   start hundreds, and the call row in its parent's chat keeps each one's
   result. Its agents row stays, with its block emptied and starting above
   everything it held, because its parent's model may continue it under the
   same id: what it says then is filed above that, with revisions going on
   from the row's, so a replica or subscriber holding the earlier rows takes
   it rather than seeing numbers it already passed. The row goes with its
   host. A parent goes together with its descendants, and one with a
   descendant still kept stays.
2. If still over, trim the other agents in rounds: each round takes the
   largest and deletes its oldest entries until about one chunk of bytes is
   gone, then measures again. No agent is taken below its newest K entries.
3. When every such agent is at K and the pool is still over, the sweep stops;
   from there the budget is soft.

A trim sets the agent's `complete_from_order` and `exhausted`, so `ListEntries`
truthfully reports no older history. Trimmed own history is gone for good,
since the journal below the cursor was already deleted.

**Replica rows** (`Sqlite::sweep_replicas`), against the replica budget:

1. Agents with no open source lose all their rows, least recently used first:
   by when this host last read them, or, for one it has not read, by when its
   phase began.
   Their agents row stays, with an empty block, because it is the origin's
   registry entry: it says whether a parent is live, which the family rule
   reads.
2. If still over, sourced agents first lose any rows a Reset left below their
   block, and the turns that held them.
3. If still over, their old finished turns held whole are trimmed to their
   outline, the largest agent first and its oldest turn first, never the
   newest K entries: a turn nobody opened lately keeps what a folded turn
   draws, and opening it again asks its origin.
4. If still over, they are trimmed to their newest K entries, largest first,
   keeping the block contiguous. A sweep that removes every entry moves the
   block past the newest it removed: past a turn's last order, which a turn
   held as its outline need not hold, so its record goes with its items.

**Replica blob files** have their own byte budget, evicted least recently read
first (`store::BlobLru`), independent of rows: they are disposable and
refetchable. The one exception is the catalogue blob each remaining replica's
snapshot names, which the sweep never evicts, so a chat can still offer its
agent's models and commands while the agent's host is away. Own blobs have no budget of their own; they go with their agent's
directory, and the own budget counts rows, not blob files.

**Activity** is kept 90 days, three times the longest range a client shows,
and takes neither budget. Deleting an agent, or a sweep taking it, leaves what
it used; its row in `activity_agents` goes with the last of its activity, and
an account nobody is signed in to goes the same way. What sandboxes used
is kept as long, whether they are there still or not.

The budgets and K are listed in [parameters](PARAMETERS.md).

### Disk full

- **Agent journal write**: the incarnation ends, as described under
  [Writing](#writing). The next incarnation writes any missing boundary when it
  starts.
- **Blob write**: `PutBlob` fails with `RESOURCE_EXHAUSTED` and leaves nothing
  behind. A blob the agent writes itself fails like a journal write and ends
  the incarnation the same way.
- **Store commit**: the transaction fails and the cursor does not move. Ingest
  logs the error and the next nudge reads the same frames again.
- **A process's own log**: the line is lost and the process goes on. Its
  standard error is the same file, so nothing may panic for failing to write
  there: a release aborts on a panic, and each restart would meet the same
  full disk.

## Tests

The rules on this page are promises of the daemon core, written once as
properties in [`crates/models`](../crates/models/README.md) and checked by
exploring the real core over a real store in memory, under crashes, power
loss and unclean reboots:

| Machine | Its promises about the journal and the store |
| --- | --- |
| single daemon | commit before broadcast; the open is one cut; a segment is reclaimed only below the last checkpoint's cursor; the generation bumps after an unclean reboot, and only then; a checkpoint plus the inputs since reproduces the state |
| replication | a replica's block is contiguous (a finished turn held as its outline counting as its shown items) and agrees with the origin; no row survives from another generation; the cursor is complete; a turn held whole holds exactly the origin's items of it, each in its final state; at most one turn is unfinished; a turn's items are contiguous; a finished turn never changes |

Each is written in full in the models' `src/single_daemon.rs` and
`src/replication.rs`. What the models do not reach, the files themselves (a
torn tail, a frame cut at a byte, a store a newer build added to, the SQLite file
on another platform), is held by named tests. The main ones:

| Where | What it holds |
| --- | --- |
| [`crates/journal/tests/journal.rs`](../crates/journal/tests/journal.rs) | Segment naming, rotation, torn tails, reclaim below a cursor |
| [`crates/store/tests/conformance.rs`](../crates/store/tests/conformance.rs) | Commit, absorb, pages, cuts, lookups and deletes |
| [`crates/store/tests/sqlite.rs`](../crates/store/tests/sqlite.rs) | Opening a store a newer build added to, one transaction per commit, reopening |
| [`crates/store/tests/retention.rs`](../crates/store/tests/retention.rs) | Own and replica sweeps |
| [`crates/node/tests/single_daemon.rs`](../crates/node/tests/single_daemon.rs) | Ingest, re-derivation, power loss and the generation bump |

Power loss is tested without cutting power: the test truncates the WAL to its
last checkpoint and the journal to an arbitrary byte, then restarts the daemon
under a different boot id. See [testing](TESTING.md).
