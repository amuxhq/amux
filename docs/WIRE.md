# The wire

*For developers writing a client or changing the amux.v1 services.*

The wire is the protobuf package `amux.v1`, in
[`proto/amux/v1/`](../proto/amux/v1/), with
generated Rust committed under `crates/wire/src/generated/`. This page covers
the client-facing surface: the services clients call and who answers them,
the records their streams carry, how inputs are answered, and the discipline that keeps binaries of
different versions talking. Host-to-host links, pairing and the relay are in
[the protocol](PROTOCOL.md).

| File | Holds |
| --- | --- |
| [`inventory_service.proto`](../proto/amux/v1/inventory_service.proto) | `InventoryService`: the hosts and agent rows the node holds, and names resolved against them |
| [`session_service.proto`](../proto/amux/v1/session_service.proto) | `SessionService`: the conversations the node holds, their older pages and items, and the files they reference |
| [`draft_service.proto`](../proto/amux/v1/draft_service.proto) | `DraftService`: the composers' unsent drafts, kept on this machine |
| [`secret_service.proto`](../proto/amux/v1/secret_service.proto) | `SecretService`: the keys a person saved for their agents, already locked, and what an app that opens them says and is handed |
| [`agent_service.proto`](../proto/amux/v1/agent_service.proto) | `AgentService`: one host's own agents: making, naming, filing, resuming and deleting them, their input and messages, and files put in their directories |
| [`approval_service.proto`](../proto/amux/v1/approval_service.proto) | `ApprovalService`: which keys an agent may ask to use, and a person's answer to what one asked |
| [`approval.proto`](../proto/amux/v1/approval.proto) | What an agent's row and a host's entry say waits to be allowed |
| [`host_service.proto`](../proto/amux/v1/host_service.proto) | `HostService`: what a host's providers offer with no agent running, and pinning its folders |
| [`review_service.proto`](../proto/amux/v1/review_service.proto) | `ReviewService`: the files an agent changed against a base, and a person's review of them |
| [`review.proto`](../proto/amux/v1/review.proto) | What an agent's row and a sent message say of its review |
| [`file_service.proto`](../proto/amux/v1/file_service.proto) | `FileService`: a host's folders, a repository's files, the text in them and one file whole, for a person to look through |
| [`terminal.proto`](../proto/amux/v1/terminal.proto) | Terminal summaries, screen frames, inputs and views |
| [`terminal_service.proto`](../proto/amux/v1/terminal_service.proto) | `TerminalService`: listing, creating, attaching to, capturing and ending shells on a host |
| [`terminal_process.proto`](../proto/amux/v1/terminal_process.proto) | The terminal process's spec and daemon↔terminal IPC frames |
| [`tunnel_service.proto`](../proto/amux/v1/tunnel_service.proto) | `TunnelService`: TCP tunnels to ports on a paired host |
| [`sandbox_service.proto`](../proto/amux/v1/sandbox_service.proto) | `SandboxService`: the providers sandboxes run on, starting work in one, the files and texts they are given, and what a person decides about one ([sandboxes](SANDBOXES.md)) |
| [`sandbox_control_service.proto`](../proto/amux/v1/sandbox_control_service.proto) | `SandboxControlService`: what a sandbox answers the devices that control it |
| [`sandbox.proto`](../proto/amux/v1/sandbox.proto) | What a sandbox is told as it starts or wakes, and what it says of itself |
| [`machine_service.proto`](../proto/amux/v1/machine_service.proto) | `MachineService`: the virtual machines a person's own computer holds for sandboxes ([sandboxes on your own computer](SANDBOX_COMPUTERS.md)). `MachineAdminService`: what only that computer's own daemon asks of them |
| [`shared_values.proto`](../proto/amux/v1/shared_values.proto) | The list of named values a person's devices share, and what each name holds |
| [`peer_service.proto`](../proto/amux/v1/peer_service.proto) | `PeerService`: what a paired daemon asks for itself, the feeds of its copy and a child's report |
| [`caller.proto`](../proto/amux/v1/caller.proto) | `Caller`: who a call carried to another host is for |
| [`session.proto`](../proto/amux/v1/session.proto) | What a conversation is streamed and driven with: `SessionEvent`, `Input` and `SendInputResponse`, the composer's `Draft` |
| [`inventory.proto`](../proto/amux/v1/inventory.proto) | Hosts and agent rows, as the inventory streams them |
| [`records.proto`](../proto/amux/v1/records.proto) | The kind-neutral records: `Step`, `Item`, `Append`, `Snapshot` and the `AgentStatus` the row repeats, `AgentSettings`, `AgentCapabilities`, sign-in and background jobs, `Kind`, `ExitCause`, agent messages, attachments, blobs, and the streams' `CaughtUp` and `Lagged` |
| [`chat.proto`](../proto/amux/v1/chat.proto) | What the kinds share inside a body: item bodies, snapshot pieces, asks, input and answer pieces, the catalogue |
| [`claude.proto`](../proto/amux/v1/claude.proto), [`codex.proto`](../proto/amux/v1/codex.proto), [`acp.proto`](../proto/amux/v1/acp.proto) | The per-kind item, snapshot and input bodies |
| [`agent_process.proto`](../proto/amux/v1/agent_process.proto) | The agent spec and what seeds its queue, the `ctl.sock` frames, and what an agent's tool server asks its agent process on `private/agent.sock` |
| [`error.proto`](../proto/amux/v1/error.proto) | `ErrorReason`, the amux reasons an error's `google.rpc.ErrorInfo` names |
| [`link.proto`](../proto/amux/v1/link.proto), [`pairing_service.proto`](../proto/amux/v1/pairing_service.proto) | Host-to-host link control, and pairing |
| [`installation_service.proto`](../proto/amux/v1/installation_service.proto) | `InstallationService`: the installation and its profiles |
| [`profile_admin_service.proto`](../proto/amux/v1/profile_admin_service.proto) | `ProfileAdminService`: one profile's account, pairing, peers and dump |
| [`dump.proto`](../proto/amux/v1/dump.proto) | The debug report's request, answer and parts |
| [`amux/dump/session.proto`](../crates/wire/proto/amux/dump/session.proto) | `amux.dump`: a chat's session record as a report carries it, outside the wire's promises |
| [`google/rpc/`](../proto/google/rpc/) | `google.rpc.Status`, `Code` and `ErrorInfo`, vendored from googleapis |

## Where clients call

The services are sorted by who answers them, and a client learns one rule:
to show something, ask your node; to do something, address the owner.

- **Local services** (`InventoryService`, `SessionService`, `DraftService`,
  `SecretService`, `SandboxService`, beside the profile's `ProfileAdminService`) are answered by the node a
  client is attached to, a desktop daemon or the phone's runtime, from what it
  holds: its own agents and its copies of other hosts'. They answer whether
  or not any other host can be reached, so a client never needs to know where
  an agent lives to read it. They are never served on a link.
- **Host services** (`AgentService`, `ApprovalService`, `HostService`, `ReviewService`,
  `FileService`, `TerminalService`, `TunnelService`) are answered by the host a call is addressed to, for what
  that host owns: only an agent's own host acts on it, makes an agent, or
  says what it offers. A call addressed to the node itself goes no further.
- **The peer service** (`PeerService`) answers a paired daemon asking for
  itself, and is served on links only: the feeds a node keeps its copy of
  that host with, and a child's report to its parent.
- **What only some hosts serve.** A sandbox answers the devices that control
  it with `SandboxControlService` ([sandboxes](SANDBOXES.md)), and a computer
  that holds sandboxes answers `MachineService` for its virtual machines
  ([sandboxes on your own computer](SANDBOX_COMPUTERS.md)).

| Caller | Transport | Services |
| --- | --- | --- |
| Terminal client, CLI, Mac app, a third-party client | gRPC over the profile's local socket (`PROFILE_SOCKET` in [`crates/node/src/profiles.rs`](../crates/node/src/profiles.rs)) | The local services and `ProfileAdminService`; the host services of this host and, addressed to it, of every host it reaches |
| Phone app | The same generated stubs, called in memory on the embedded runtime's entry | The same services, through the same router |
| An agent's tool server, and its agent process for a spawn | gRPC over the agent's `tools.sock`; the socket is the caller's identity | The local and host services, for that agent; no administration |
| A paired host's daemon | An application stream on the link | The host services, for this host's own agents, carried for that host's people and agents; `PeerService` for itself |
| Profile and installation management | gRPC over the installation's front-door socket | `InstallationService` |
| A host pairing with this one | A link stream with no certificate presented | `PairingService` |

The [`client`](../crates/client/src/lib.rs) crate is the one library every
client calls its node through: the same generated stubs over the profile
socket on the desktop and in memory on the phone, so the session and fleet
drivers above them are written once (see [the client](CLIENT.md)). Its host
services are reached only through a host or an agent, so no call goes
unaddressed.

### The address

A host-service call is addressed by its authority (HTTP/2's `:authority`),
which holds the host's id: the UUID in its lowercase hyphenated text form, as
`wire::authority` writes it (`0192f0c8-7a51-7c3e-9d2f-3b1c5e6a7d80`), with no
braces, suffix or port. A host's id is on its `HostEntry` and on every agent
row, beside the agent's own id. That form is promised, since a client in any
language builds it, and it is the only one that addresses a host: the
router in front of a client's entry carries a call whose authority is
another host's id to that host, and answers anything else itself
(`localhost`, `amux.local`, this host's own id, any other spelling of an id,
a name). No request names a host, so a call's address and the agent it acts
on cannot disagree, and a name is never an address: a name a person uses for
a host is resolved with `InventoryService.ResolveHost`, and the id it
answers with is what the call is addressed to.

A gRPC channel sends the one authority it was built for, so a client opens a
channel per host it acts on, on the same socket and connected on first use,
beside the one its node's own calls ride. The client library does this in
`Client::host` and `Client::agent`.

The node carries a call addressed elsewhere unread, over its link to that
host: unary calls and streams alike, each message as it is sent, a caller
dropping a stream cancelling it at the owner (`crates/node/src/carry.rs`).
It reads no body, and knows one service by its path only to put it on a
channel of its own (`TunnelService`, [tunnels](TUNNELS.md)), so a call this
build has never heard of is carried too, and the owner answers `UNIMPLEMENTED`
if it does not have it. A call goes one hop: a link's server has no router, so
a call that
arrived from a paired host is answered there or not at all, and no host
reaches a third host's agent through another. What a carried call can meet
on the way is under [errors](#errors).

A client marks a call that does no more when it arrives twice than once with
an `amux-repeatable` header, as every client marks `SendInput`, whose agent
knows an input by its id. When the link fails under a marked call, the node
that carried it sends it again, three times at most, before it answers
`ABORTED`; to a sandbox, which may be stopped with its link still up, also when
no answer begins in time. It sends any call again that a sandbox falling asleep refused,
since that one never began.

### The caller

Who a call is for is a fact about the connection it arrived on, never about
the request:

| Arrived on | The caller |
| --- | --- |
| The profile socket, or the phone's entry | A person at this machine, on the client its `amux-surface` header names (`terminal`, `mac`, `ios`, `android`, `browser`; with none or another word, `other`) |
| An agent's `tools.sock` | That agent |
| A link, with an `amux-caller-bin` header | A person at, or an agent of, the paired host the link's handshake authenticated, as the header says |
| A link, with none | The paired daemon itself, which only `PeerService` answers |

A node that carries a call writes the caller beside it in `amux-caller-bin`:
a `Caller` ([`caller.proto`](../proto/amux/v1/caller.proto)), encoded as
gRPC encodes a binary header. It replaces any such header a client sent, so a
client cannot say who it is. It never names a host: the caller's host is
whoever the link authenticated, so a host speaks only for its own people and
agents. An agent's caller also states the agent's current incarnation, the
provider it runs and its permission by that provider's value, which its own
host reads from its own row: the host a call reaches may hold no copy of the
caller, or one out of date, and it settles a child's permission, compared
with its own ordering, the life of its parent a child
reports to, and whether a parent it sees as exited is the one calling, from
these. The header is promised as the address is. A host service refuses a
link call with no header, and the peer service one with a header, so a
client cannot reach the peer service through its node.

The owner applies every rule about the caller, against its own row for the
agent:

- A person may make every call, from any client on any paired host.
- An agent may message any agent. Every other call naming an agent it makes
  only on its own direct children, refused `PERMISSION_DENIED` otherwise, and
  it reads the conversations, files and drafts of its own children only.
- An agent chooses its children's model, effort, permission (one of the
  child provider's own, never wider than its own), new workspace and fork, nothing else of their
  settings, files them only as closed, and pins no folder: the rest is the
  person's ([the tools socket](PROTOCOL.md#the-tools-socket)).
- A new agent's parent is the agent that made it, and a person's agent has
  none; a message's sender is its caller. No request can say otherwise.

A person's act is counted where it lands: the owning host records it, and
says whether it came from a person there or at a paired host.

### Errors

Every refusal is a `google.rpc.Status` (a gRPC code, a message and details
packed as `Any`), gRPC's richer error model, encoded in the gRPC status
details. `client::RpcError` decodes it: `Refused` when the runtime answered
with an error, `Transport` when the connection failed and whether the call
took effect is unknown. Where the code alone does not say what happened, a
`google.rpc.ErrorInfo` detail names an amux reason (domain `amux.sh`, reason
an `ErrorReason` value's name without its prefix). Codes and reasons a client
meets often:

| Code | When |
| --- | --- |
| `NOT_FOUND` | No agent with that id or name, no item with that key, no blob with that hash. A host-service call naming an agent the addressed host holds only a copy of is `NOT_FOUND` too, naming the host that owns it |
| `FAILED_PRECONDITION` | An ambiguous name; the message offers the forms that pick each candidate |
| `FAILED_PRECONDITION`, reason `REFUSED` | An agent's interpreter or its host refused a message sent to the agent (`SendMessage`); a refused input is answered by `SendInput` instead, not raised; the `ErrorInfo` metadata `refusal` names the `Refusal` value without its prefix (`AGENT_CLOSED`), so a caller reads which without parsing words |
| `FAILED_PRECONDITION`, reason `HOST_UNREACHABLE` | A carried call that never left: no link to the host, the host not trusted, or no channel within 10 seconds. Also older history on a host that cannot be reached, with nothing held locally |
| `PERMISSION_DENIED`, reason `PAYMENT_REQUIRED` | A carried call that never left because only the relay reaches the host and the account's subscription lapsed to the free plan, which carries no calls between hosts |
| `UNAUTHENTICATED` | A carried call that never left because the host no longer trusts this machine |
| `ABORTED` | A carried call that left and got no answer within 30 seconds of the last of its request being sent, or whose link failed under it, and which was not marked `amux-repeatable` or went unanswered each time; or input handed to the agent whose answer was lost. Either may have taken effect |
| `UNIMPLEMENTED` | The answering host has no such call: its build predates it, or it does not run the experiment the call belongs to. With no message, the client library words it as that host needing an update |
| `RESOURCE_EXHAUSTED` | An attachment over the 64 MB limit |
| `PERMISSION_DENIED` | An agent caller acted on an agent that is not its own direct child, or asked for what only a person may |
| `RESOURCE_EXHAUSTED` | A blob could not be written, most often a full disk |

The shared client runtime holds an input or a close that never left because
its host could not be reached or the plan lapsed, and sends it when the host
is back. One refused because the host no longer trusts this machine is not
held, since that host will not be back, and nor is one that may have
arrived.

A link refused because a build is too old reads as `FAILED_PRECONDITION`,
reason `VERSION_MISMATCH`; see [Versions](#versions).

## The calls

Every call takes its own `FooRequest` and answers its own `FooResponse`, so
either can grow. A response around one value holds it in one field, as
`ResolveAgentResponse.agent` holds an `Agent`, and each response on a stream
holds one event. The tables name what a response holds.

### Local services

`service InventoryService` in [`inventory_service.proto`](../proto/amux/v1/inventory_service.proto):

| Call | Answers with | Meaning |
| --- | --- | --- |
| `SubscribeInventory` | stream of `InventoryEvent` | Every host this node trusts or could pair with, and every agent row it holds, its own and its copies: the current set, `CaughtUp`, then changes |
| `ResolveAgent` | `Agent` | Fleet-wide reference to row: an id in any form amux prints (with or without dashes, or the short id's eight or more leading hex digits), a name, `host/name` as `amux ls` has it, or `name@host`. Names are unique on a host, so those pick one unless several hosts share a name; a bare name matching agents on two hosts is ambiguous, and the message offers those forms. Every other call takes an agent id. |
| `ResolveHost` | `HostEntry` | A host by the name a person uses for it, among this host and the hosts it trusts: an exact match first, then one ignoring case, then the one whose id starts so. Sandboxes on one provider share its name, so each answers to `provider/agent` too, by its agent. `NOT_FOUND` names the hosts it knows, and `FAILED_PRECONDITION` says more than one answers. The entry's id is the address a host service there is called with |

`service SessionService` in [`session_service.proto`](../proto/amux/v1/session_service.proto):

| Call | Answers with | Meaning |
| --- | --- | --- |
| `SubscribeSession` | stream of `SessionEvent` | One agent's conversation from this node's copy: opening, snapshot, a tail of outline entries, then live |
| `ListEntries` | a page of entries | Older outline entries: finished turns and loose items |
| `ListItems` | a page of items | One turn's items: what opening a turn reads |
| `ListMessages` | message previews | What the person's messages at given orders say, each with the start of its answer |
| `GetItem` | `Item` | One item in full |
| `GetBlob` | the bytes | A file a conversation references, from this node's copy; one it does not hold yet it fetches from the agent's host, checks against its hash and keeps |

`service DraftService` in [`draft_service.proto`](../proto/amux/v1/draft_service.proto):

| Call | Answers with | Meaning |
| --- | --- | --- |
| `UpdateDraft` | `Draft` | Keeps the unsent draft of an agent's composer on this machine, for its clients; an empty draft forgets it. Never synced to other machines |
| `GetDraft` | `Draft` | The draft this machine keeps for an agent |
| `ListDrafts` | agent ids | The agents this machine keeps a draft for; to an agent, those of its own children |

A page older than the copy holds, and a file it has not fetched yet, make the
node ask the owner while the caller waits. Both are the copy filling itself:
the node asks the owner's `PeerService` as itself, checks what arrives, keeps
it and answers from its copy, so the caller's call is never passed on.

### Host services

`service AgentService` in [`agent_service.proto`](../proto/amux/v1/agent_service.proto):

| Call | Answers with | Meaning |
| --- | --- | --- |
| `CreateAgent` | `Agent` | Spawn, optionally with a first prompt (see [Creating and resuming](#creating-and-resuming)). Names are unique on a host, counting exited agents: a given name another agent on the host holds gets the next free suffix (`worker-2`), and the returned `Agent` says the name it got. Without a name the daemon gives a word pair (`quiet-otter`) that no other agent on the host and no branch in the folder's repository has. With `new_worktree` the host checks the plan first, answers with the row at its final folder, and makes the worktree after ([new workspaces](PROTOCOL.md#new-workspaces)) |
| `RenameAgent` | `Agent` | A name outside the rule (lowercase letters, digits and hyphens, starting with a letter or digit, at most 64), or one Windows reads as a device's (`con`, `nul`, `aux`, `prn`, `com0`–`com9`, `lpt0`–`lpt9`, refused by every host so a name works on every one), is refused `INVALID_ARGUMENT`, as it is for `CreateAgent`; a name another agent on the host holds, exited ones included, is refused `ALREADY_EXISTS` saying so. The agent's branch keeps the name it was made with |
| `SetFiling` | `Agent` | Files the agent open, pinned or closed, apart from its lifecycle ([filing](PROTOCOL.md#filing)). Closing ends a live agent now: its running turn is cancelled the provider's own way and it exits, resumable, answered once it has ended. There is no "stop when done". The terminal, the phone and an agent's stop tool all close; the interrupt input is what ends only the turn. Its children follow on their own hosts by [the family rule](PROTOCOL.md#the-family-rule). Pinning is refused for an agent with a parent |
| `MarkSeen` | nothing | The person has been shown the agent's turns up to the one named, so its row's `unseen_turn` clears unless a later one ended since ([seen turns](PROTOCOL.md#seen-turns)). Refused to an agent |
| `ResumeAgent` | `Agent` | Start the agent's directory again, optionally with a first prompt |
| `PreviewDelete` | `PreviewDeleteResponse` | Says what deleting an agent would remove beside its row: whether the workspace goes, its branch, commits only that branch holds, and uncommitted totals against HEAD |
| `DeleteAgent` | nothing | Stops the agent if live and removes it for good. Its children follow on their own hosts by [the family rule](PROTOCOL.md#the-family-rule). `discard_changes` agrees to lose uncommitted changes in a workspace the delete removes ([new workspaces](PROTOCOL.md#new-workspaces)); without it, they are kept |
| `SendInput` | a verdict | The interpreter's verdict on one input |
| `SendMessage` | nothing | Agent messaging: who it is from is the caller, never the request (see [Messages](#messages) and [agent tools](AGENT_TOOLS.md)) |
| `PutBlob` | `BlobRef` | Bytes into an agent's directory, for a prompt or message to reference |

`service ApprovalService` in [`approval_service.proto`](../proto/amux/v1/approval_service.proto):

| Call | Answers with | Meaning |
| --- | --- | --- |
| `ListSecrets` | the name, description and websites of each secret | What an agent may ask to use, by name: never a key, its vault or what is locked. In a sandbox it is what the sandbox was told. `not_shared` where the person's devices have not given this host their list. Refused to a person, and to another host's agent |
| `AskForCommand` | a key for each secret, and the name of the device that allowed it | What `amux secret run` asks on its own host. The request is on the host's entry (`HostEntry.approvals`) for as long as the call lasts. It names its secrets, and whether there is one is for the device that allows it to find: a host may not know the list. The caller runs the command with what the person allowed. A no is `PERMISSION_DENIED` |
| `AnswerApproval` | nothing | Allows or refuses what waits on an agent's row (`Agent.approvals`) or in a terminal of the host, by its id alone. An agent's process takes it, and is started for it where there is none. Allowing brings the keys, so nothing without them can allow anything. The first answer counts: a later one is `NOT_FOUND`. Refused to an agent |
| `StopApprovals` | nothing | Ends what an agent may read with a key and takes back what it waits for. Refused to an agent |

`service HostService` in [`host_service.proto`](../proto/amux/v1/host_service.proto):

| Call | Answers with | Meaning |
| --- | --- | --- |
| `GetCatalogue` | a catalogue and its hash | What a provider on the host offers with no agent running: the encoded `Catalogue` and its hash. An agent's catalogue is a blob, read with `GetBlob` |
| `PinFolder` | nothing | Pins a folder among the host's repositories, or unpins it: a person's act, refused to an agent. The folders themselves replicate on the host's entry |
| `GetActivity` | rows and the agents they name | What the host's own agents used, deleted ones included, between the edges the caller names: n + 1 times, each on a quarter of an hour, which is what activity is kept by, so a caller asks for its person's own hours and days. What the host heard from sandboxes is among it, each agent with its `sandbox_id`. A row is one agent's use of one model on one account in one stretch: tokens, time worked, and the cost where the model has a price ([usage](#usage)) |
| `RefreshLimits` | nothing | Reads the limits of every account the host's providers are signed in to again. Answered as soon as the reads are asked for; what they find shows on the host's entry |
| `RedeemReset` | what came of it | Spends a reset the provider granted the account, which cannot be undone: a person's act, refused to an agent, and refused `FAILED_PRECONDITION` when the host's provider is no longer signed in to that account. One idempotency key goes with every try of one redemption, so a try whose answer was lost spends nothing twice |
| `RemoveFolder` | nothing | Takes a folder off the recent ones the host offers, and off those its person's chats outside amux ran in, until an agent starts there again: a person's act, refused to an agent. A pinned folder stays pinned |
| `ListStartPoints` | a stream of whole answers: the default branch, other branches and open pull requests | Where new work in a repository can start. For a new worktree it names a folder and is asked of that folder's host, which asks GitHub with its own `gh` sign-in; for a sandbox it names the repository and is asked of the host the client is attached to, which uses the sign-in sandboxes have and needs no other device on. A host with a checkout answers at once with what git knows, then again with what GitHub says or why it says nothing; each answer replaces the one before, and the stream ends with the last. Refused to an agent |
| `SetUpSandboxes`, `ChangeSandboxes`, `TurnOffSandboxes` | to the first, how it went with root; nothing to the others | Has the host hold sandboxes for its person, with how much memory and disk, or no more ([sandboxes on your own computer](SANDBOX_COMPUTERS.md)) |
| `TakeVaults` | a stream, as the two devices agree | Lets the host in to the vaults the person's secrets are locked to, while amux is open on both ([the shared list](PROTOCOL.md#the-list-a-persons-devices-share)) |
| `SignInProgram` | a stream of cards: a page to open, a code, a box to paste into | Signs an agent's program or GitHub in, on the host that is asked or for every sandbox, as the first message says; later ones are what the person typed. Where the person is at another device the sign-in outlives the call, and asking again goes on with it. A person's act, refused to an agent |
| `CheckPrograms` | nothing | Reads again whether each coding tool and `gh` is signed in and, at most once a day, whether a newer version is out. Asked as a person looks at them; what it finds is on the host's entry |
| `UpdateProgram` | a stream: lines it wrote, then done or why not | Has a program update itself by its own command. A person's act, refused to an agent |

`service ReviewService` in [`review_service.proto`](../proto/amux/v1/review_service.proto):

| Call | Answers with | Meaning |
| --- | --- | --- |
| `GetChanges` | the files and the base | What changed in the agent's working tree against a base, and which base that was. Stores nothing ([changes](#changes)) |
| `OpenReview` | the review | A person's review of the agent's changes, begun on the first look and on a new snapshot of the working tree when it moved and no drafts wait; read-only, the review as it stands ([reviews](REVIEWS.md)) |
| `GetReviewFiles` | a stream of files | The bodies of files of one comparison the review handed out: hunks, the file's definitions, which of them changed, and more lines on request |
| `EditReview` | the review | Puts, deletes and discards comments, marks files read, or starts the review over: all of the edits or none |

An agent may ask `GetChanges` about its own direct children; the review's own
calls are a person's alone.

`service FileService` in [`file_service.proto`](../proto/amux/v1/file_service.proto):

| Call | Answers with | Meaning |
| --- | --- | --- |
| `ListFolder` | the folder's entries | One level down, at most 10,000, each with its kind, size, time, whether Git ignores it and whether it is itself a repository. In a repository, folders that hold nothing but one folder are joined ("main/kotlin/app") |
| `ListRepositoryFiles` | every file's name | The files of the repository a path is in, tracked or not, without what Git ignores: at most 100,000 names and 12 MiB of them. A client keeps them and matches names itself, as they are typed |
| `SearchText` | a stream of matches | The lines holding some text in those files, sent as they are found: at most 1,000, and 100 of one file, each cut to 256 bytes around the match. Found as typed, not as a pattern, with `git grep`, so a host needs nothing installed |
| `ReadFile` | a stream: the head, then the bytes | A file on the host as it is now, whole, in pieces of at most 256 KiB. The head has its canonical path, size, time and repository. A client that has enough ends the call, and the host stops reading |

Nothing is watched: an answer is the disk as it was when asked. Every path is
absolute on the answering host or from its home (`~/…`); a client joins a
relative path an agent wrote to the agent's `folder` first. A person may read
anything the host's account can, since they could start an agent there that
does; an agent is refused, and so is everyone on a host that runs no agents,
as a phone. A path the account may not read is `PERMISSION_DENIED`, with the
reason `SYSTEM_PERMISSION` when macOS is keeping Desktop, Documents, Downloads
or another disk from amux until its person allows it on that machine: the disk
is waited for at most 5 s, since macOS holds the read open for as long as its
question is on a screen nobody may be at.

### The peer service

`service PeerService` in [`peer_service.proto`](../proto/amux/v1/peer_service.proto),
served on link streams only and answered for this host's own entry and agents,
never for its copies of others:

| Call | Answers with | Meaning |
| --- | --- | --- |
| `FollowAgents` | stream of `InventoryEvent` | This host's own entry and its own agents: the current set, `CaughtUp`, then changes |
| `FollowSession` | stream of `SessionEvent` | One of this host's conversations, from a tail or from the cursor the caller's copy holds |
| `FetchEntries` | a page of entries | Older outline entries of one of this host's conversations |
| `FetchItems` | a page of items | One turn's items of one of this host's conversations |
| `FetchMessages` | message previews | What the person's messages of one of this host's conversations say |
| `FetchBlob` | the bytes | A file in one of this host's agents' directories |
| `DeliverReport` | nothing | A child's report to its parent here. The child is one of the calling host's agents; the report is for one incarnation of the parent, dropped when the parent is gone, has exited, or is in a run that incarnation is not of, and never wakes it |
| `Introduce` | `STORED`, `ALREADY_PAIRED` or `REFUSED` | The caller's person had this host paired with the device named too, by its identity and key ([introductions](PROTOCOL.md#introductions)) |
| `UnpairPeer` | nothing | The caller's person had this host forget the device named too. One it does not trust is done already |
| `SyncShared` | stream of `SharedValue`, and of whether this host can be let in to a vault | What is newer in the list the person's devices share than the caller holds, then every change ([the shared list](PROTOCOL.md#the-list-a-persons-devices-share)) |

Each local read has its feed here: the inventory from `FollowAgents`, a
conversation from `FollowSession`, older pages from `FetchEntries` and
`FetchItems`, previews of the person's messages from `FetchMessages` and files from
`FetchBlob`. The two follows are the only calls that may go out on a link
before its handshake finishes.

A debug bundle is `ProfileAdminService.Dump(DumpRequest)`, answered with where it was written; it carries the records of the chats the asking client has on screen, and the daemon writes them into the one report beside its own records (see [debugging](DEBUGGING.md)). `SubmitReport(SubmitReportRequest)` writes a person's report around such a bundle and sends it to the account service. `ReportCrash(ReportCrashRequest)` takes what the system told the Mac or iPhone app of its own last crash, keeps it as a report and says whether to ask about it, and `SendCrash(SendCrashRequest)` sends it on a yes. All four are served only on the profile's socket, never on an agent's.

There are no unary list calls: a listing is `SubscribeInventory` read to
`CaughtUp`. There is no status call: what an agent is working on is a field of
its snapshot.

### Creating and resuming

```proto
message CreateAgentRequest {
  bytes agent_id = 1;
  optional string name = 2;
  string folder = 3;
  string provider = 4;                        // "claude", "codex", an ACP agent's id
  AgentSettings settings = 5;                 // model, effort, permission, mode
  repeated string args = 6;                   // a person's only
  optional PromptSubmission initial_prompt = 7;
  bool remember_model = 9;
  bool remember_effort = 10;
  bool remember_permission = 11;
  bool fork = 12;
  oneof continue_from {
    string session = 13;
    Empty newest_session = 14;
  }
  bool top_level = 15;
  optional NewWorktree new_worktree = 16;     // where its branch starts
  map<string, bytes> experimental = 1000;
}

message AgentSettings {
  optional string model = 1;
  optional string effort = 2;
  optional string permission = 3;             // a permission the catalogue lists, never a mode
  optional string mode = 4;
}

message PromptSubmission {
  bytes input_id = 1;
  PromptInput prompt = 2;
  bool continuation = 3;
  map<string, bytes> experimental = 1000;
}
message ResumeAgentRequest { bytes agent_id = 1; optional PromptSubmission initial_prompt = 2; }
```

A create names no host: it is made on the host it is addressed to, so a
client that has a person's name for a host resolves it with `ResolveHost`
first. Nor does it name a parent: an agent that calls is the new agent's
parent, a person's agent has none, and a create from an agent that has
already exited, or is gone, is refused `FAILED_PRECONDITION`. `folder` is a
folder on that host as the person typed it: the host reads `~` and a path not
from the root as starting at its own home. One of the host's own agents that
leaves it empty starts its child where it works itself; an agent of another
host names one.

A create names the agent program by `provider`, the id the host lists it
under (`ProviderOnHost.provider`), and the host picks the interpreter from
that provider's descriptor. A create naming no provider is refused
`INVALID_ARGUMENT`, and one naming a provider the host does not list
`FAILED_PRECONDITION` in words; a host that runs no agents at all, as a
phone, says so ("phone runs no agents"). Each provider runs exactly one
kind, so a create never names one.

`settings` are the values to start on, as the provider's catalogue lists
them, and each one left absent is the host's remembered pick, else the
provider's own. A person picks the model, effort, permission and mode, and
`args`, extra arguments for the provider's program exactly as typed; `args`
for an ACP agent are refused `INVALID_ARGUMENT`, since its command and
arguments are in the host's config. A calling agent picks only the model,
the effort and its child's permission, one of the child provider's own;
absent, the permission is the same as the calling agent's, which the host
reads from the caller header and holds the child to ([the
caller](#the-caller)); a mode or `args` from an agent is refused
`PERMISSION_DENIED`.
`remember_model` and `remember_effort` say the model and effort are the
person's picks, so the host starts its later agents of that provider on them
too. `fork` starts the agent from a copy of its calling parent's
conversation, for a provider that can (`AgentCapabilities.forks`).
`initial_prompt` is a prompt with its
attachments and the client's input id; with nothing ahead of it, it is the
agent's first turn, drawn at once and written to the provider when the
provider takes input. A resume takes the same, as the new incarnation's first
turn: the exited chat's composer sends its draft that way. Input sent to a
suspended agent wakes it with no first turn, and goes to the new process
once it connects, whose interpreter answers it as it answers any input.

## Subscribe

```proto
message SubscribeSessionRequest { bytes agent_id = 1; uint32 tail = 2; }

message FollowSessionRequest {               // PeerService: a paired daemon's copy
  bytes agent_id = 1;
  uint32 tail = 2;
  Cursor cursor = 3;                         // { revision, generation }; absent with no block
}
```

A client sends one integer, `tail`: how many of the newest outline entries it
wants. It has no way to send a revision. The runtime caps the tail at K, 48
entries (`Settings.tail_entries` in
[`crates/daemon-core/src/io.rs`](../crates/daemon-core/src/io.rs)). The tail is
a minimum: a client that cannot fill its screen pages older at once with
`ListEntries`. A paired daemon's copy follows its origin with
`PeerService.FollowSession` instead. It says what it holds and what it would
take afresh, and the origin decides which to send: `cursor` is the revision
the copy holds everything through and the origin generation that revision was
taken under, absent for a copy that holds no block, and `tail` is how many
entries a fresh tail should hold. The events are the same on both.

A chat's outline is its turns, each one entry, and its loose items, each an
entry of its own. A finished turn arrives as one `Turn` event whose `shown`
carries in full the items a folded turn draws (its openers, steers and
answer); its other items are read only when the turn is opened
(`ListItems`). The running turn is the newest entry, however long it has run:
its `Turn` event, whose `shown` carries what opened and steered it so far
(those its newest items do not already carry), then its newest items as
`Item` events, at most 24 (`wire::RUNNING_TURN_TAIL`) and within the page's
byte budget, always at least the newest. The work between them is its
earlier work, read only when the reader asks for it, with `ListItems` of the
turn from its top as opening a finished turn reads; it is never an entry, so
`ListEntries` never returns it. A running turn with no items yet is its
record alone. Everything after the opening streams live as below. A finished
turn with no items is no entry. A copy that names a cursor is sent the outline
records revised since: a turn that ended since arrives as its entry, not as
its items, and an item no finished turn holds as itself. It is sent them
however many they are, as long as they weigh no more than a tail may (256
KiB, `store::PAGE_BYTES`): a long turn revises hundreds of small items, and a
copy that takes them keeps the block it holds, earlier work and all. When
they weigh more, or the cursor was taken under another generation, the copy
gets a `Reset` and the opening above, and starts its block over.

Live, every stream carries each turn record as it is committed: the turn's
open before its first item, its record again as each input joins it (its
opener, a steer), and its end after its last item and before anything of the
next turn, so a reader always holds a turn's record before an item stamped
with it and never two unfinished turns. A running turn's record comes with
no `shown` live (each of its items is an event of its own); its end carries
the items its fold draws, so a reader that joined the turn late folds it
without a fetch. A running turn's record says where its items begin
(`first_order`, once it has one: a record written before the turn's first
item is sent again when that item is committed) and not where they stop:
`last_order` is zero until the turn's end says it, and until then the turn's
newest item is the newest the reader holds. A record therefore reads the
same at one revision wherever it is held.

A stream is `SessionEvent`s:

| Event | Meaning |
| --- | --- |
| `Opening` | The origin generation the stream's rows belong to. Always first; a client that reopens under another generation than its last `Opening` or `Reset` named rebuilds as at a `Reset`. |
| `Snapshot` | Everything needed to draw the agent without items. Second. |
| `Marks` | The order of every item a person sent, over the whole chat. Third, before any entry. |
| `Item` | One item, full state at its revision |
| `Turn` | A turn's record, with the items its fold draws: what opened and steered it, and once it has ended its answer |
| `Append` | Text added to an item the client holds |
| `CaughtUp` | The replay is complete: everything the stream opened with has been sent, and what follows is live |
| `Detached` | The origin is not being followed; rows may be stale |
| `Reset` | Forget the transcript; a fresh tail of the block under its `generation` follows, then `CaughtUp` |
| `Lagged` | This stream fell behind and closes after this event; subscribe again |

### What a stream carries

1. **The opening**, read from the runtime's store in one cut: `Opening`,
   the snapshot, the [marks](#where-the-persons-messages-are), then the newest `tail` outline entries of the agent's
   block, oldest first, each once in its latest state (a finished turn with
   the items its fold draws, a loose item, and last the running turn with
   its newest items), then the marker that ends
   the replay: `CaughtUp`, or `Detached` for a replica nobody is following.
   A replica whose source is still taking the origin's replay sends neither
   yet; the one that applies follows live.
2. **Live events**, forwarded verbatim in commit order: every `Snapshot`,
   `Item`, `Turn` and `Append` committed after the cut, and on a replica's
   stream its markers as they come.

![Catch-up is always full state, so a client that opens after missing anything still holds complete items. Appends are only ever sent live, after the opening, so their base is exactly what the client holds.](figures/subscription-stream.svg)

An agent whose interpreter has not written a snapshot yet opens with a
`Snapshot` holding only the kind tag and an empty body, which every per-kind
decoder renders as "starting, nothing known yet".

The profile's core reads the cut and registers the stream in one step
(`daemon_core::serve`), and every commit is a step of the same core that
publishes as it commits, so every record is either in the opening or arrives
live, and the marker describes the same point as the rows beside it.
A client still absorbs by key and ignores an equal or older revision, so an
overlap would be harmless.

![Replay and live tail come from the same place with no state per subscription. Scroll-back is an ordinary paged read and never touches the agent. A phone that opens the app does exactly this with "last N" and has a correct chat before it renders the first frame.](figures/tail-subscribe.svg)

### Where the person's messages are

`Marks` lists the orders of the items a person sent this agent
(`Item.from_person`), oldest first, over all the history its origin keeps
and not only what the opening carries. A client draws from it where the
person's messages are in a chat it holds the end of, in the same frame as
the chat's first rows: the marks are read in the same cut as the tail, and
come before any entry. About two bytes a message, so a chat of 160 of them
adds some 320 bytes to its opening.

It is full state: one replaces what the reader held. It comes in every
opening and after every `Reset`, on `SubscribeSession` and `FollowSession`
alike. Live there is no event of its own: a reader adds the order of each
`from_person` item as it arrives, and adding one twice changes nothing. A
copy's readers are sent it once more when a catch-up that was not a `Reset`
moved what the copy holds, since what came while the origin was away may
have left the marks by the time it answers. An opening without it is a
copy that was never told, and a reader then shows nothing rather than a part.

`from_person` is set by the interpreter when it first emits an item, from who
sent the input, and never changes. It is true of a person's prompt or slash
command, of one sent into a running turn, of a message a person sent
with `SendMessage`, and of the prompt Codex is sent when they choose to
implement its plan, which draws as theirs. It is false of another agent's
messages and reports, and of everything the agent's kind also files as
a prompt but nobody typed: the first
prompt of an agent another agent started (`Bootstrap.prompt_from` tells the
agent's process who wrote it), the prompt
that carries on a suspended agent, the note that tells Codex a subagent was
stopped, a provider subagent's task, and a background task finishing. Clients
draw what they are given and filter nothing.

### Markers

`CaughtUp` means one thing on every stream: the replay is complete.
Everything the stream opened with has been sent, its `revision` is where the
replay stands, and what follows is live.

- For an agent this host runs, it ends the opening, always. It says nothing
  of how far the host has read what the agent wrote: after a daemon restart
  with a backlog, a chat opens on what the store holds and the rest flows in
  live. Sending needs no more than that: an input's fate is the
  interpreter's verdict on the send call, and one whose verdict was lost is
  judged from the queue and items at `CaughtUp` and again as they arrive
  after it (see [States a client observes](#states-a-client-observes)).
- For a replica, it comes once the replica's source has absorbed the origin's
  replay: with the opening if it already has, live if it is still taking it,
  and again after each reconnect to the origin and after each `Reset`. Its
  `revision` is what a peer source stores as its cursor; clients ignore it.

`Detached` follows the held rows at once when the agent's host is away, and is
sent whenever the runtime's source for that agent loses its stream. The rows
are served as they stand, stale and honestly, until the source reconnects and
`CaughtUp` arrives.

`Reset` comes from a replica's source when the origin answered with a fresh
tail rather than a delta: what was revised since the source's cursor weighed
more than a tail may, or the cursor was taken under a generation the origin no
longer runs (an unclean
reboot mints the same revisions again for different content). A replica's
first catch-up is one too: it takes a tail into an empty block. `Reset` names
the generation the fresh block belongs to, so a client whose stream opened
under the old block, or under none (`0`, a replica no source had caught up
yet), holds the new generation from here and a later reopen under it
continues the window. The client keeps drawing what it has, builds the fresh
transcript beside it, and swaps it in at the next `CaughtUp`.

`Opening` carries the origin's generation: its own for an agent the host
runs, and for a replica the one its source last caught up under. A peer
source stores it beside its revision and sends both back as its `cursor`. A client
resumes with a tail, and needs it only to notice a `Reset` it missed: a
stream that lagged or dropped may have carried one, so a reopened stream
under another generation than the window was built under is treated as a
`Reset`, built apart and swapped in at `CaughtUp`.

`Lagged` means the stream fell more than the fan-out ring's capacity behind
the agent's broadcast. The stream closes; the client subscribes again with a
tail, the same way it arrived. The runtime never buffers for a slow reader: the
store is where late arrivers catch up.

The stream never ends for host reasons. It ends after `Lagged`, when the agent
is deleted, and when the runtime stops listing the agent; a client then
returns to the fleet.

## Records

The records are defined once in
[`records.proto`](../proto/amux/v1/records.proto), and the bodies
the kinds share in [`chat.proto`](../proto/amux/v1/chat.proto). The
journal frames them, the store keeps them and every stream carries them.

### The envelope

```proto
message Item {
  string key = 1;             // from the interpreter
  uint64 order = 2;           // assigned once per key by the owning daemon
  uint64 revision = 3;        // assigned on every upsert by the owning daemon
  bytes input_id = 4;         // on a prompt's reflection and an agent message
  string text = 5;            // the one appendable field
  repeated Attachment attachments = 6;
  Kind kind = 7;              // which per-kind item `body` holds
  bytes body = 8;             // the per-kind item, encoded
  int64 at_ms = 9;            // when it happened
  uint64 turn = 10;           // the turn it was first committed in; 0 between turns
  bool from_person = 11;      // a person sent these words to this agent
}
```

`Snapshot` carries the same split. What every kind says the same way is in
the envelope, once (the context meter and the tool servers among it); the
per-kind `body` holds only what is that kind's own (its asks, plan and the
like):

```proto
message Snapshot {
  uint64 revision = 1;
  repeated QueuedInput queue = 2;
  Kind kind = 3;                         // which per-kind snapshot `body` holds
  bytes body = 4;
  int64 at_ms = 5;
  AgentStatus status = 6;                // copied onto the agent row
  optional bytes catalogue = 7;          // the hash of the Catalogue blob
  AgentCapabilities capabilities = 9;
  optional string model_name = 10;       // the running model as a person reads it
  SignIn sign_in = 11;
  optional string conversation = 12;     // the provider's session or thread id
  BackgroundJobs jobs = 13;
  ContextMeter context = 14;             // how full the context window is
  repeated ToolServer tool_servers = 15; // the provider's tool servers, where it reports them
  optional AgentApprovals approvals = 16; // what it asked its person to allow
  map<string, bytes> experimental = 1000;
}

message AgentStatus {
  Phase phase = 1;
  int64 phase_since_ms = 2;
  optional string working_on = 3;
  optional Git git = 4;
  uint32 background_jobs = 5;            // how many `jobs` holds; zero while unknown
  optional string title = 6;
  oneof line {                           // what its row says it last did or said
    string said = 7;                     // the first line of its words
    StepLine step = 9;                   // a step it took
  }
  AgentSettings settings = 8;            // what the agent runs with now
  optional Notice notice = 10;           // what it wants of the person now
  int64 newest_job_at_ms = 11;           // when the newest background job began; zero with none
}

message StepLine {
  string words = 1;                      // what a command is for, else the command, file or query
  bool code = 2;                         // drawn as code
}
```

`status` is what the inventory row repeats: the daemon copies it onto the
row, so a fleet list says how every agent stands without a stream or a
body. `Phase` is `PHASE_STARTING`, `PHASE_IDLE`, `PHASE_WORKING` or
`PHASE_NEEDS_YOU`. `settings` are the model, effort, permission and mode the
agent runs with, by its catalogue's values. `line` is the newest thing the
agent did or said in the running turn, absent until there is one, and at rest
its newest words; an absent `line` or `notice` says there is none, so a client
draws the row from `status` alone. A provider subagent has no line.
`conversation` is the provider's
own id for the conversation (Claude's session, Codex's thread, an ACP
agent's session), absent until the provider names it: a fork copies it and
a later process reopens it. `jobs` lists what the provider runs in the
background, which a stop would cut. `context` is exact whenever the agent is
not working. While it works the meter moves with nearly every reply, so it
is as of the newest snapshot something else called for, and is written for
itself only once it has moved five hundredths of the window (ten thousand
tokens where the provider gives no window). `capabilities` says what this agent can
do (see [capabilities](#capabilities)).

### Capabilities

What one agent can do and another cannot is said as data, so a client
decides what to offer from `AgentCapabilities` and never from the agent's
kind or provider id. The interpreter fills them on the agent's snapshot, from
what the agent's program said; a host fills them for each `ProviderOnHost` it
lists, for an agent of that provider started there now, and a client reads the
ones for an agent's provider until its first snapshot says its own. Both are
said on the agent's own host, for that host's platform, so a client never
works them out from its own. False and unspecified are the safe
reading of each: a client that leaves a control out loses only that control.

| Field | Means | Claude | Codex | An ACP agent |
| --- | --- | --- | --- | --- |
| `stops_job` | one background job can be stopped (`StopJob`) | yes | yes | no |
| `resumable` | a later process reopens its conversation, so it can suspend and be resumed after it exits | yes | yes | when its `initialize` offered `session/resume` or `session/load`; unknown is no |
| `sends_now` | a queued prompt can go into the running turn (`SendQueuedNow`) | yes | yes | only an agent known to fold a prompt into its turn (Antigravity) |
| `images` | a prompt may carry images | yes | yes | when its prompt capabilities take them |
| `passes_unknown_commands` | a slash command it does not list goes to it as typed | yes | no | yes |
| `forks` | a create can start a child from a copy of its conversation (`CreateAgentRequest.fork`) | yes | yes | where its `initialize` offered `session/fork` |

Settings are not a capability. Every setting a client changes is a pick: a
`Set` input naming a value the agent's catalogue lists. The catalogue alone
says which settings are offered: the model whenever it lists one, the effort
when the current model takes some, the permission when it lists any, and the
mode when it lists two to choose between.

`phase_since_ms` is the interpreter's clock when `phase` last changed. The
part every interpreter shares stamps it, so streamed output and other changes
within one phase leave it alone; it is what a row's "working for 3m" or "idle
since 10:42" counts from. `git` is the branch, base branch and change totals
of the agent's folder, absent outside a repository:

```proto
message Git {
  optional string branch = 1;          // absent on a detached head
  optional string base_branch = 2;     // the branch amux made the worktree from, else the default
  optional ChangeTotals uncommitted = 3;  // working tree against HEAD
  optional ChangeTotals on_branch = 4;    // from where the branch left its base to the working tree
  optional Checkout checkout = 5;         // the working tree the agent's directory is in
  bool pushed = 6;                        // origin has a branch of this name too
}
message ChangeTotals { uint32 files = 1; uint32 added = 2; uint32 removed = 3; }
```

On the base branch itself `on_branch` runs from where the branch left its
upstream, so commits not yet pushed count; with no upstream it equals
`uncommitted`. It is absent only without a base or a commit, or when the
branch shares no history with its base.

The daemon and the store read only the envelope. A `body` is bytes to them,
stored and forwarded without decoding, so a body written by a later agent
binary passes through an earlier daemon intact. Bodies are decoded only at the
two ends: the interpreter that wrote them and the client's per-kind layer. The
`kind` tag says which message a body holds (`ClaudeItem` for Claude,
`CodexItem`, `AcpItem` for every ACP agent, and the matching
snapshots), as a `Kind`. A kind the reader has
no name for is still a number it keeps: a replica of an agent of a newer kind
is listed with that kind, and its items carry it. The item vocabulary itself is
described in [the chat vocabulary](CHAT_VOCABULARY.md) and
[interpreters](INTERPRETERS.md).

A `Step` also carries `agents`: one `AgentStep` per provider subagent the
step touched, each naming the subagent's agent id and holding its items,
appends, snapshot and end, with a `NativeStart` where the subagent starts or
is continued. The daemon files each part under the subagent's own row, so a
subagent's records reach clients on its own session like any agent's. An
`AgentStep` has no turn end: the provider hands a subagent's answer back to
its parent itself. How the frame holds them is in [the journal and
store](JOURNAL_AND_STORE.md#frames).

A snapshot is sufficient on its own. Phase, open asks, queue, model and mode
live in it, so a client holding a snapshot and no items still renders the agent
correctly, and every change to that state arrives as a later snapshot on the
same stream. Every field of a snapshot body is present in every snapshot, at an
explicit unknown value until the interpreter learns it.

### The rules

- An item is full state at its revision. There are no deletes. An older
  revision never overwrites a newer one, in the store or in a client.
- `order` places an item in the transcript and never changes; `revision`
  orders versions. Clients sort by order and merge by key.
- Durations are differences of two `at_ms` values ("Thought for 8s");
  no item's body carries a duration. A finished turn's line ("Worked for
  1m 42s") is the turn record's: the provider's own measure where it gives
  one (`TurnBody.duration_ms`: Claude's result, Codex's completed turn),
  else the interval between the record's start and end; a record that starts
  and ends at once, as the turns of an ACP agent's earlier chat do, has no
  duration, and its line is "Worked". The interpreter
  sees a turn begin and end only as the provider's rows reach it.
- A prompt yields exactly one item carrying its `input_id`: the provider's
  reflection of it. Every other input is answered by the `SendInput` reply and
  shows in the next snapshot. There are no rejection items.

### Appends

Exactly one field is appendable: `Item.text`.

```proto
message Append { string key = 1; uint64 base_revision = 2; uint64 revision = 3;
                 string text = 4; }
```

A client applies an append when the item it holds for `key` is at
`base_revision`: it adds `text` and takes `revision`. If it holds a newer
revision it ignores the append. If it holds an older revision it calls `GetItem`
for the item. If it holds nothing for the key it drops the append. Appends are
only sent live, never in an opening, and every stream of appends ends with a
full item, so a client that subscribes late receives the full item and never
an append it cannot apply.

Dropping is safe because the stream sends an item before any append to it, so
a client that holds nothing for a key has let the item go: it is below the
window the client keeps, or behind a reload it is waiting for. Whenever the
client reads that row again (a page, a reload) the store gives it whole.
Appends go to any item still open, not only the newest, so fetching instead
would cost a client with a small window a `GetItem` for every running command
below it.

![Exactly one appendable field, catch-up always full, every stream ends full. Those three rules are what keep streaming from needing per-kind code anywhere but the interpreter.](figures/appends.svg)

## Paging: Fetch and Get

```proto
message ListEntriesRequest  { bytes agent_id = 1; optional uint64 before_order = 2; uint32 page_size = 3; }
message ListEntriesResponse { repeated Entry entries = 1; bool exhausted = 2; }
message ListItemsRequest  { bytes agent_id = 1; uint64 turn = 2; uint64 after_order = 3; uint32 page_size = 4; }
message ListItemsResponse { repeated Item items = 1; bool done = 2; }
message ListMessagesRequest  { bytes agent_id = 1; repeated uint64 orders = 2; }
message ListMessagesResponse { repeated MessagePreview messages = 1; }
message MessagePreview {
  uint64 order = 1;
  string key = 2;
  int64 at_ms = 3;
  string text = 4;            // the message's start, at most 400 bytes
  uint64 turn = 5;            // 0 between turns
  string answer = 6;          // the start of its turn's answer, at most 200 bytes
}
```

`ListEntries` returns a chat's outline entries wholly below `before_order`,
newest first, or the newest `page_size` of them when it is absent: an entry
is a loose item or a finished turn with its shown items. It never returns the
running turn or its items: older than any opening is finished turns and
loose items only. `exhausted` means no older history exists anywhere. A page
is capped at 500 entries (`MAX_PAGE` in
[`crates/daemon-core/src/serve.rs`](../crates/daemon-core/src/serve.rs)); a client asks
again below the oldest entry it got.

`ListItems` reads one turn's items, oldest first above `after_order` (zero
from its first), with `done` once the turn's last item is in the page. A turn
the node holds no record of is `NOT_FOUND`, and so is one whose work the
agent's own host no longer keeps, asked of a copy: the owner's refusal is
passed on, not reported as the host being out of reach. Either page is cut at 256 KiB of
rows as well as at its count (`PAGE_BYTES` in
[`crates/store/src/lib.rs`](../crates/store/src/lib.rs)), always holding at
least one entry or item.

Both are store reads and never touch the agent. For a paired host's agent
the part of a `ListEntries` page below what this machine holds comes from the
origin and is kept for next time. An origin that cannot be reached is an
error (reason `HOST_UNREACHABLE`) when nothing is held, never an empty page;
when some entries are held they are returned with `exhausted` false, and the
next page asks again. A copy holds each finished turn whole or as its
outline, and the running turn whole from its first item to its newest or,
having opened on it mid-way, as an opening carries it; opening a whole one is
answered from the copy, opening an outline one asks the origin and keeps the
answer, so the turn is whole from then on, and with the origin out of reach
it is the same error, never the outline passed off as the turn. The running
turn's earlier work is asked of the origin every time and not kept: a page
read while the turn runs can be older than what the stream has said since.

`ListMessages` says what the person's messages at `orders` say, oldest first:
the start of each and of its turn's answer, which is empty while the turn
runs. An order that is none of their messages, or that the chat no longer
keeps, is missing from the answer. One call answers the first 64 orders it
names (`MAX_PREVIEWS` in
[`crates/daemon-core/src/serve.rs`](../crates/daemon-core/src/serve.rs)). A
copy answers those it holds itself and asks the origin for the rest, and
with the origin out of reach answers with what it holds. Nothing it
fetches is kept: a preview is not an item.

To go to a message above what it holds, a client pages down to it with
`ListEntries`, so what it holds stays one unbroken stretch.

`GetItem(agent_id, key)` returns one held item in full. It is how a client
recovers when an append's base does not match the revision it holds.

## Messages

`SendMessage` is addressed to the recipient's host, and its request names no
sender:

```proto
message SendMessageRequest {
  bytes id = 1;                 // the caller's, 16 bytes, for dedupe
  bytes agent_id = 2;           // the recipient, one of the answering host's agents
  MessageBody message = 3;      // text, attachments
}
```

The recipient's host builds the message's `Envelope` from the request and the
caller: the person, here or at a paired host, or the calling agent with its
host's id and its name. No caller can speak for anyone else. An id of any
length but 16 bytes is refused `INVALID_ARGUMENT`, and so is a request with no
message. From there a message is an `Envelope`, stored and delivered as one:

```proto
message Envelope {
  bytes id = 1;
  Sender from = 2;              // stamped by the sending daemon
  AgentRef to = 3;
  oneof body {
    MessageBody message = 4;    // text, attachments
    ChildReport report = 5;
  }
  bool cannot_answer = 6;       // no answer can reach the sender: the recipient is in a sandbox
}

message ChildReport {
  uint32 to_incarnation = 1;    // the parent incarnation the child last heard from
  uint32 from_incarnation = 2;  // the child's own
  oneof end {
    TurnEnded turn_ended = 3;   // text, outcome, last, waits
    Exited exited = 4;          // ended
  }
}
```

The daemon carries a message, and a child's report to its parent, in one
`Envelope`: it goes where a message goes (the agent's `agent_message` frame, a
resumed agent's bootstrap), is deduped by `id` and routed by `to`, and only
its body differs. A message's body is its text and its `attachments`, which
reference blobs in the sender's directory on the sender's host as the request
gave them; the recipient's host brings their bytes before it delivers the
message. Reports are the daemon's own, sent when a child's turn or
incarnation ends, and no caller can submit one: `SendMessageRequest` has no
place for it. A child's daemon hands a report to a parent on another host
with `PeerService.DeliverReport`, which only a link serves and only a paired
daemon asking for itself may call. A report names the parent incarnation it
is for (`to_incarnation`, the newest the child heard from its parent; the
recipient's daemon drops it when the parent has exited or is in a run that
incarnation is not of) and
the child incarnation it is from (`from_incarnation`). Its end is one of two:

- `TurnEnded`: the child's turn ended. Its `text` is the child's last
  message, its `outcome` how the turn ended (a `TurnOutcome`: completed,
  interrupted, stopped or failed), taken from the turn's record, and its
  `last` says the turn was the incarnation's last (the step's `TurnReport`
  was marked `last`: the child exits after that turn). `waits` says that the
  child waits for its person to allow what it asked for: it goes on by itself
  once that is answered, so the report is not its last, although its process
  ends.
- `Exited`: the child's incarnation ended without a turn end marked last
  (its turn open, or ended idle, as a stopped subagent waiting on its own
  child is). It carries how as `ended` (an `IncarnationEnd`: the `ExitCause`
  and its own words), which the parent's interpreter words for its provider,
  and it is always the incarnation's last report.

What came of a request that takes a key reaches the agent the same way, but
no daemon carries it: the agent's own process makes the request, and writes
the message itself. Its item has an `ApprovalOutcome` beside the words: the
request as its person was asked, how it ended (`ALLOWED`, `REFUSED`,
`STOPPED`, or `CUT_OFF` where the process ended while it was making it), and
what allowing it opened for reading. That stays open until the turn in which
the outcome reaches the agent has ended, unless the person stops it before.

Each child incarnation ends with exactly one last report, but for one that
waits for its person, whose last report is that of the incarnation that goes
on. A subagent waiting
on its children waits for each incarnation's last report, matching reports to
incarnations by `from_incarnation`, so it does not matter whether a report or
its daemon's word that the incarnation is live comes first. The recipient's
daemon dedupes by `id` against the recipient's items, so a resend after a lost
answer is one message. The answer comes once the recipient has accepted it. A
message from a paired host arrives as a carried call, and its sender is the
person or agent there that the caller header names.

A received envelope becomes an `AgentMessage` item in the recipient's
transcript, whose `EnvelopeKind` says what its body was: `MESSAGE`, `FINISHED`
for a turn report, `WAITS` for that of a child that waits for its person,
`STOPPED` for that of a turn stopped or interrupted, `FAILED` for that of a turn
that failed and for an exit report, and `OUTCOME` for what came of a request, whose
item holds the outcome; its words are the item's text.

## Inputs

```proto
message SendInputRequest { bytes agent_id = 1; Input input = 2; }

message Input {
  bytes input_id = 1;                    // generated by the client
  Kind kind = 2;
  bytes body = 3;                        // ClaudeInput, CodexInput or AcpInput
}
```

A client sends semantic inputs in the agent's kind: a prompt, an answer to an
open ask, a withdrawal or send-now of a queued prompt, an interrupt, a model,
effort, permission or mode setting. The shared pieces (`PromptInput`, `WithdrawQueued`,
`SendQueuedNow`, `Interrupt`, `Clear`, `SetModel`, `SetEffort`) and the
answer pieces are in `chat.proto`; each kind's input
oneof, with its own settings and its answer message (`ClaudeAnswer`,
`CodexAnswer`, each carrying the key of the ask it answers), is in
`claude.proto` and `codex.proto`. A Codex approval is a `CodexAnswer` whose
decision must be one the ask offered.

The body is the kind's input message encoded, and it crosses daemons as bytes:
a node carrying the call to the agent's host never reads it, and the host
hands it to the agent without decoding and re-encoding it, so an arm or field
a daemon does not know reaches a newer agent intact. Only the agent of that
kind decides it. The host reads a copy for its analytics and passes on an
input whose copy it cannot read.

An `Input` is only ever a person's. What else reaches an agent comes from its
own daemon over `ctl.sock`: an agent message with the envelope the daemon
stamped, a dump request, and a Codex agent's new name (see
[AGENT_PROCESS.md](AGENT_PROCESS.md#the-control-socket)). An agent may send
input only to its own children, and amux's own tools send none: an agent
reaches another agent's queue only by messaging it.

### The verdict

The runtime hands the input to the agent over its control socket, and the
interpreter answers at once:

```proto
message SendInputResponse { oneof of { Accepted accepted = 1; Rejected rejected = 2; } }
message Accepted { bool queued = 1; }
message Rejected { Refusal refusal = 1; optional string detail = 2; }
```

The reply is the interpreter's verdict, not a receipt for a handover. A prompt
is submitted or queued; an answer's ask is open or closed; a withdrawal's
target is queued or not; a setting is applied or
unsupported.

![The reply is the interpreter's verdict, so a rejection never touches the transcript. The Snapshot's queue is how a queued prompt exists for other clients and for the sender after it reconnects.](figures/input-verdict.svg)

The agent sends the verdict only after the step that explains it is in its
journal, and it nudges the daemon before it replies. The daemon ingests on
each nudge before it reads the next frame from the agent, so by the time a
`SendInput` reply reaches the client, the snapshot that lists a queued prompt
has already been committed and broadcast.

The `Refusal` says why:

| Refusal | Given by | When |
| --- | --- | --- |
| `REFUSAL_CLOSED_ASK` | interpreter | The answer names an ask that is not open, for example one already answered on another device |
| `REFUSAL_NOT_QUEUED` | interpreter | The withdrawal or send-now names an input that is not waiting in the queue |
| `REFUSAL_UNSUPPORTED` | interpreter | This agent version, kind or state cannot take the input, or send-now with no turn running, or the prompt holds an attachment this build cannot read; a message whose body or attachment this build cannot read is refused the same way by the recipient's daemon, and so is any message to a provider subagent; the subagent's host's interpreter refuses any input to one but an answer or a job stop |
| `REFUSAL_DRAINING` | the agent | The agent is finishing up because its daemon went away or it was stopped |
| `REFUSAL_EXITING` | the agent | A one-shot child decided to exit |
| `REFUSAL_EXITED` | the owning daemon | The agent has exited; the composer offers Resume |
| `REFUSAL_AGENT_CLOSED` | the owning daemon | The agent is closed: only the person or its own parent resume it |
| `REFUSAL_TOO_LONG` | interpreter | The prompt is longer than the agent takes: Codex takes at most 1,048,576 characters (2^20), and would refuse a longer one only after amux had taken it; the detail names the limit and the prompt's length |

`detail` carries a sentence for a person when the refusal depends on the
provider rather than the protocol. A client shows the
detail when there is one and its own words for the refusal otherwise; a
refusal it has no words for reads as a plain refusal.

No `Refusal` says the agent's host could not be reached: only a client
knows that, so it makes the state up itself. When the agent's host cannot be
reached, or only through a relay the lapsed plan will not carry, the shared
client runtime reports the input as not sent, with the lapse's words when
that was the reason, and the composer holds it. One that left and lost its
answer is uncertain instead.

### States a client observes

| State | Observed when |
| --- | --- |
| sent | `SendInput` is in flight. The optimistic row exists. |
| queued | The reply was `accepted { queued: true }`; every snapshot lists the input id in its `queue` until it is submitted. |
| settled | The reply was `accepted`, and for a prompt an item carries the input id, or the reply was `accepted { repeated: true }` and not queued. |
| rejected | The reply was `rejected`, carrying its `Refusal` and any `detail`. |
| not sent | The input never left, because the agent's host could not be reached. The composer holds it. |
| uncertain | The connection dropped before a reply, or the runtime answered `ABORTED`. Shown as "not confirmed". |

An uncertain input is judged from the next `CaughtUp` on: found in the
snapshot's queue it is queued, found as an item it is settled, whether at
`CaughtUp` or in a snapshot or item that arrives live after it. What came
before `CaughtUp` is not judged, since a `Reset` may replace it. `CaughtUp`
does not wait for the agent's host to read everything the agent wrote, so
after a daemon restart what the agent did with the input can arrive after
it. Until then the input stays uncertain and the client offers resend and
discard. A resend is the same input under the same id, so an agent that had it
does nothing more, and answers `accepted { repeated: true }`, which settles it
at once: what became of it may lie outside the held tail. The
state machine is `SessionState` in
[`crates/ui-state/src/session.rs`](../crates/ui-state/src/session.rs).

The queue lives in the interpreter, not in the provider. Another client's
prompt lands in the same queue, and every client sees it in the snapshot. It
holds what waits behind something: a new agent's first prompt, with nothing
ahead of it, is accepted unqueued and is in the transcript while the provider
starts.
Editing a queued prompt is `WithdrawQueued` followed by a fresh prompt; nothing
is edited in place. `SendQueuedNow` delivers one queued prompt into the running
turn through the provider's own steering path.

## Blobs, changes and diffs

```proto
message PutBlobRequest  { bytes agent_id = 1; string name = 2; string mime = 3; bytes bytes = 4; }  // AgentService
message GetBlobRequest  { bytes agent_id = 1; bytes hash = 2; }                                     // SessionService
message GetBlobResponse { bytes bytes = 1; }
message BlobRef         { bytes hash = 1; string name = 2; string mime = 3; uint64 size = 4; uint32 width = 5; uint32 height = 6; }  // pixels, 0 when not a picture
```

`PutBlob` writes an attachment into the named agent's directory on the
agent's own host, named by its SHA-256, and returns the `BlobRef`. An
attachment is at most `wire::ATTACHMENT_SIZE_LIMIT` (64 MiB, which clients
word "64 MB") of its own bytes; `wire::CHANNEL_MESSAGE_SIZE_LIMIT`, the cap
on any one RPC message, is 1 MiB above it so a file at the limit still fits
in one `PutBlobRequest` with its framing. Clients check the limit before
uploading; the owning host refuses a larger one `RESOURCE_EXHAUSTED` in words
naming the limit ("big.bin is … bytes, over the 64 MB limit for an
attachment"), however the bytes reached it. The client
then sends the input whose `Attachment` carries that reference. The same bytes
twice are one file. A person may put a file into any agent's directory, and
an agent only into its own children's; an agent writes its own blobs
directly into its directory.

`GetBlob` reads the bytes by agent and hash from the node's copy and answers
the bytes alone: the caller named the hash, and the name and mime type belong
to the attachment that referenced the blob. For a paired host's agent the
node reads its replica copy, or fetches the bytes from the origin's
`PeerService.FetchBlob`, checks their hash, keeps them under `replicas/` exactly
as the origin sent them and returns them.

### Changes

`ReviewService.GetChanges(agent_id, base)` answers, for one of the answering
host's agents, the files that differ between a base and the working tree,
untracked files included, and which base it used. It stores nothing. The
base is one of three:

- `head`: the uncommitted work alone, against HEAD.
- `branch`: everything since the merge base with that branch, here or at
  origin, whichever is later: a local base not pulled lately does not count
  what landed since.
- none: the default rule, which reviews share so the two never disagree
  about what an agent changed. An agent with a branch of its own counts
  everything on it since it left its base branch, commits and uncommitted
  work together; the base branch is the one its worktree was made from, as
  its spec records it, else what `origin/HEAD` names, else
  `init.defaultBranch`, else `main` or `master`, whichever exists. An agent
  working on the base branch itself counts from the merge base of that
  branch and its upstream, so commits not yet pushed count; with no
  upstream, it counts the uncommitted work against HEAD.

The answer's `base_branch` is the branch the comparison was made against (the
one asked for, the upstream when the default rule ran from it, or the base
branch), empty only when HEAD was asked for or no base branch was found, and
`base_commit` is the commit it ran from, empty in a repository with no
commits. Each `ChangedFile` has its path, `old_path` for a rename, its status
(changed, created, deleted or renamed), the lines added and removed (none for
a binary file), whether it is binary, the `language` its code is highlighted
as, by the lowercase name a code fence uses ("rust", "tsx"; empty when none
is known), and `flags`: generated, a lock file, vendored, or large, which is
over 1 MiB on either side of the comparison. A file named in `lines_of` also
has its changed stretches (`ChangedLines`: where each starts in the working
tree, how many lines, and how many it replaced), which a client marks beside
the file when it shows it whole. It runs from the repository's
top folder, so an agent working in a subfolder still sees every change. A
person may ask about any agent, and an agent about its own direct children.
Every client's overview of an agent's changes is this answer.

`AgentService.PreviewDelete` is what a delete warning shows, from the host
that would do the removing. It says whether the delete removes the agent's
workspace (its host made it, and no agent outside this one's family still
works in it), the branch checked out there, how many commits only that branch
holds (no other branch, tag or remote-tracking ref, its own upstream aside, by
the same function the removal reads, so zero is exactly when the branch goes
with the workspace), and the working tree's totals against HEAD, untracked
files included.

### Catalogues

What an agent offers to pick from (the models, commands, permissions and modes)
is a `Catalogue` its agent process writes as a blob of its directory, before
the step whose snapshot names it. `Snapshot.catalogue` is the blob's hash, the
SHA-256 of exactly the bytes written, so identical catalogues are one. A
client reads it with `GetBlob(agent_id, snapshot.catalogue)`, decodes it and
keeps it under the hash it asked for, once per hash. Because the bytes are
never re-encoded on the way, a catalogue written by a newer agent passes
through a daemon that does not know all its fields with its hash intact. For a
paired host's agent the replica's copy is a blob like any other, kept while
the replica's current snapshot names it (see [attachments](ATTACHMENTS.md)),
so the picker still reads with the origin away. A hash that names no blob is
`NOT_FOUND`.

A permission is how much the agent may do without asking, by the provider's
own value; it is what an agent starting a subagent asks for. A mode is how
the agent works apart from that: Codex's plan, and an ACP agent's other
modes. An ACP agent's modes known to be permissions are listed among its
`permissions` and set with `SetPermission`, never among its `modes`; every
mode of an agent a person added stays a mode. `AgentSettings.permission`
never holds a mode.

`HostService.GetCatalogue(provider)`, addressed to a host, names a provider
by its id (`claude`, `codex`, or an ACP agent's: `antigravity`, `opencode`,
`grok`, or one a person added under `[agents.<id>]` in that host's config)
and answers what that provider offers there with no agent running,
as a `GetCatalogueResponse`: the encoded `Catalogue` and the SHA-256 of exactly
those bytes, which is the hash the host's entry names for that provider. The
daemon holds no provider code: it runs the hidden helper `amux internal catalogue <provider>`, which
starts the provider just long enough to ask what it offers and whether it is
signed in, and keeps the answer per provider under the profile's `providers/`
folder. It asks again when the copy is half an hour old, when the provider's
`--version` prints something new (read at most once a minute, in a process
tree of its own, `os::process::Tree`, ended whole when ten seconds pass
without an answer, so a wrapper whose `--version` hangs leaves nothing
running), and for a copy
that says signed out once a minute has passed. A caller is answered with the
copy the host holds, however old, and never waits on the provider while there
is one: a copy that is due is asked again in the background, one ask at a time
per provider, and when the answer moves what the host's entry says (the hash,
the sign-in or the version) the entry is published again, so every client
fetches the new copy by the hash it already follows. Only a host that holds no
copy yet waits for the helper. An ACP agent is asked with
`initialize`, and then for its models in a way that leaves nothing behind
in the agent's history or folders: Grok lists them in `initialize` itself,
and Antigravity and OpenCode, which list them only in a session, by their
own listing commands, `agy models` and `opencode models`, beside the modes
amux knows each has. Where the helper lists no models (an agent a person added), the
copy is what the host's newest conversation with the agent published, and
nothing before the first; a conversation's commands fill in too where the
helper lists none. A helper's listing stands over a conversation's, since a
conversation's catalogue may be old or show what its own project adds. A
conversation that publishes a catalogue the copy was not made from has the
copy made again at once. The daemon asks Claude and Codex as it starts, and
each ACP agent its config names as it starts and whenever that list changes,
all at once and in the background, so its entry lists every agent it offers
without a client asking. Each joins the entry as its answer comes, so a
client's list of agents follows the entry while it is open. A helper that
fails answers with the copy when there is one, else
`UNAVAILABLE`; a request that names no provider, or one the host does not
know, is `INVALID_ARGUMENT`, and an ACP agent whose program is not found there
`FAILED_PRECONDITION`. Each host keeps the model and effort a person last
picked per provider id (`new_agent.<id>.model` and `.effort` in its config)
and lays them over what a new agent starts with in the copy it serves
(`Catalogue.new_agent`, an `AgentSettings`). A pick
made in a chat is kept once it holds: Codex's as its input is accepted, and
Claude's or an ACP agent's once the program took it, which the
interpreter says on that step (`Step.picked`, an `AgentSettings` holding
only the model and effort); a pick the program refuses is
never kept, and a mode or permission never is.

A blob lives as long as its agent's directory. See
[attachments](ATTACHMENTS.md) for the attachment types and lifetimes.

## Inventory

`SubscribeInventory` streams `InventoryEvent`s: `HostEntry` for every trusted
host and every discovered candidate, `Agent` for every agent row the runtime
holds (its own and its paired hosts'), then `CaughtUp`, then changes as they
happen (`HostEntry`, `HostRemoved`, `Agent`, `AgentRemoved`). A paired
daemon keeps its copy from `PeerService.FollowAgents`, the same events
carrying only the answering host's own entry and agents.

A host's own entry says where it offers to start an agent, as `folders`:
the folders its person pinned (the `repositories` key of its config) in their order,
then those its agents started in, newest first, then the repositories its
person's chats outside amux ran in lately, each path once and at most 50,
each with its `kind`. After those come the folders `ListStartPoints` was asked
about since the daemon started, as `recent`: the one a person opened amux in is
offered, with its repository, before any agent has worked there. A folder in Git carries its `Checkout`: the working tree's
`root`, the `main` clone's root when it is a linked worktree, and the origin
`remote`. An agent row's `git.checkout` is the same shape, so a client
matches an agent to a folder by `root` and groups checkouts of one
repository by `remote`, else by `main` (or `root`) on that host. A client
searches the list itself; `HostService.PinFolder`, addressed to that host,
is the only call that changes the pinned part, `HostService.RemoveFolder`
takes a folder off the rest, and the host's entry says either.
The host works the list out again when its pins change, when an agent starts
somewhere, when a folder is asked about for the first time or removed, when the chats outside amux are listed,
and every ten minutes, for folders that went.

A host's entry also says which accounts each of its providers works on, as
`providers[].accounts`: the one it is signed in to, the ones its agents run
on and the ones activity it still keeps is filed under, each with its limits
as last read and the tokens its agents used on it in the last seven days
([usage](#usage)).

A `CreateAgentRequest` with `continue_from` starts the agent on a copy of a
chat its person had outside amux: the one named by its provider's session id,
or the newest in the folder. Any agent that can both copy a chat and show it
takes either (Claude, Codex, and an ACP agent offering `session/fork` and
`session/load`); the rest are refused. What the chat already held is drawn as
the agent starts, before anything new
([the agent process](AGENT_PROCESS.md#a-chat-from-outside-amux)).

Setup brings in recent chats the same way, without a create from the client.
`Onboarding.recent_chats` counts the last 30 days' chats by repository, and
`AnswerOnboardingRequest.repositories_kept` asks for the ten newest in the
repositories pinned. Each is created as any agent is, with its chat's title
and when it was last used, so its row appears at once, named and in its
place, and reads idle since then. It starts, draws the chat and suspends;
writing to it wakes it.

The host learns which chats there are from the agents themselves, through the
short-lived helper `amux internal chats <provider>`: Codex's `thread/list`, an
ACP agent's `session/list`, and Claude's transcripts, since Claude lists
nothing. An ACP agent may list only the folder it is asked about (OpenCode
does), so Claude's and Codex's chats are listed first, and an ACP agent is
asked about the folders those ran in, the host's pinned ones and the ones it
offers, stopping at the first answer that names other folders' chats. amux's
own agents' chats are left out, and so is a provider that is not installed or
signed out. Listing starts every agent, so it runs as the daemon starts and as
setup and its Repositories step open, and what it finds is held until the next
time; the import uses what is held, and lists again only for a repository
nobody asked about; `newest_session` asks the one agent afresh.

A chat belongs to the repository its folder is in, a linked worktree's to the
main clone, as the host's entry offers it. Matching by folder path instead
would leave out every chat had in a worktree kept elsewhere.

A reader that falls more than the inventory ring's capacity behind is sent
`Lagged`, and the stream closes. The reader subscribes again at once, with no
backoff, since nothing is wrong with the connection, and reconciles against
the fresh listing: what that listing no longer names at its `CaughtUp` is
gone. A stream that ends without `Lagged` is an outage, and the reader backs
off between attempts. A paired host following this host's inventory does the
same: on `Lagged` it follows again under the same session, and its sources
for that host's agents keep running.

`Agent` is the inventory row. It carries `kind`, `provider` (the agent
program's id, as the host's `providers` name it), `name` (always set, unique
on its host), `folder`, `parent` (a host and an id, since families cross hosts),
`lifecycle` with `exit` (an `IncarnationEnd`: how the newest incarnation
ended, absent while it runs), `incarnation`, `parent_incarnation` (for an
agent with a parent, the newest incarnation of the parent that has spoken to
it, which its reports are for and which
[the family rule](PROTOCOL.md#the-family-rule) weighs a parent's exit
against), `started_by` (the agent that asked for one with no parent), `filing`, `native`, `unseen_turn` (the newest finished turn the person has not been shown, 0 for none: [seen turns](PROTOCOL.md#seen-turns)), `unseen_failed` (that turn failed or was cut short), `status` and `descendants`. `status` is the `AgentStatus` of the agent's newest
snapshot: its phase (idle, written by its host, once its process has gone),
`phase_since_ms` (on the origin host's
clock; the row's creation time until its first snapshot), `working_on`,
`git` (see [git facts](AGENT_PROCESS.md#git-facts)), `background_jobs`,
`title` (what a person reads it as when present: its provider's title for a
conversation nobody named, or one a person gave in the provider's own
interface; a rename clears it on the row, and a provider subagent's is the
description its parent's provider gave it), its `line`, `settings` and `notice`. Two
counts say what a stop or delete would cut: `status.background_jobs` and
`descendants`, the live agents below it. The agent's own host counts `descendants` over the rows
it holds, walking into its own agents and taking each paired host's agent's
own count for what lies below it, so the count reaches every host that host
knows of; it is best effort, and a host out of reach may be undercounted. A
replica row carries its origin's count. It never carries a snapshot: a client
reads an agent's conversation from the agent's own session, opened with its
chat (see [the client library](CLIENT.md#the-fleet)), so the row stays small.

`native` is set on a provider subagent: an agent that Claude's Agent tool or a
Codex child thread started inside its parent's provider process, carrying the
provider's id for it (`NativeChild.provider_child_id`). Such an agent has no
process, directory or composer of its own, its `parent` is always the agent
whose process runs it, and it takes no messages. Absent on every agent amux
started.

What a client may do to one: answer its asks and send `StopJob` for the job
its own snapshot lists (one of kind `BACKGROUND_KIND_SUBAGENT` keyed by
`provider_child_id`), both through `SendInput` to its id, which its host's
daemon hands to the host's process as `ChildInput`; every other input,
prompts included, is answered `REFUSAL_UNSUPPORTED` with a detail, and so is
a message to it. Closing it while it runs sends that job stop and answers
once it has ended, and is refused (`FAILED_PRECONDITION`) when its snapshot
lists no such job; closing it after it ended files it. Resuming, deleting,
killing and pinning it are refused: it goes with its host. Renaming it works
as for any agent.

`exit.cause` is an `ExitCause`, `exit.detail` the cause's own words when it
has any (why a provider could not start), and for `PROVIDER_EXITED`
`exit.exit_code` or `exit.signal` the provider's exit status, typed; a client
words those itself ("exit code 1", "killed by signal 15"). Most causes
are the agent's own, written in its journal as the last step's
`incarnation_end` (see [the agent process](AGENT_PROCESS.md#lifecycle)):
`FINISHED` (a child's one-shot exit), `STOPPED` (a stop: its turn cancelled the
provider's own way, then the exit), `PROVIDER_EXITED`,
`DAEMON_LOST`, `ORPHANED`, `COULD_NOT_START`, `DIRECTORY_FAILED` and
`SUSPENDED` (an idle agent without a parent stopped its provider after
`agent.suspend_after`; the next message resumes it). A suspended agent's
row stays live, with `SUSPENDED` on it and phase idle, so every build reads
it as an idle agent; only its own host knows it has no process. The
daemon copies that onto the row when it ingests the step, reads the journal
to its end before it marks the agent exited, and records its own cause only
where the journal has none: `COULD_NOT_START` when the agent process cannot
be spawned, `DIRECTORY_FAILED` when the agent's directory is gone, `KILLED`
when it killed the process (a stop that overran its deadline, or a runtime
being torn down), `ENDED_WHILE_AWAY` for a process found dead when
a daemon starts, and `ENDED_UNEXPECTEDLY` otherwise. `UNSPECIFIED` is a live
agent's (a row still live can briefly hold the cause its journal ended with,
until the daemon marks it exited, so a client reads the cause only on an
exited row), and a cause a client does not know reads as an ordinary end,
not a failure: clients draw `FINISHED` as finished,
the stops, `SUSPENDED` and unknown causes as ended, and every other cause as a failure in
its words followed by its own. The `Boundary` that ends an incarnation in the
journal carries the same `IncarnationEnd`, and so does the `DiedNotice` a
notification says it with.

An agent the machine restarted under in its turn is resumed with a prompt
saying so, which nobody sent: its `PromptSubmission` sets `continuation = true`,
and the interpreter carries it to the prompt's item (`Prompt.continuation`) and
its queue entry (`QueuedInput.continuation`). Only a daemon writes it, on the
resume's bootstrap. A client draws that prompt's item as a line saying the
agent carried on after the restart, and offers no withdraw or send-now for it
in the queue.

`HostEntry` carries the host's own word (its `Host`: name, version, platform,
capabilities and whether it is signed in), its `generation`, which changes
only after an unclean reboot of that host (see
[the journal and store](JOURNAL_AND_STORE.md)), and its `providers`: each
agent program the host runs, Claude and Codex always and then each ACP agent
it offers once it has asked it, as a `ProviderOnHost`. That names the
provider by its id (`provider`, a string because a person can add an agent
no build knows), and once asked, the hash of what it offers there and
whether it is signed in (both absent until then). Its `descriptor` is what a client needs to offer it without knowing
it: the name people call it, what a person does to sign in, and its
version. Its `capabilities` are what an agent of it started there now can do,
which a client reads until the agent's first snapshot (see
[capabilities](#capabilities)). A paired host's come from that host's own entry, and so does its
`experimental` map, passed on whole ([experiments](#experiments)).
Its `standing` is one of two arms. A pairing candidate is `Candidate`,
carrying the addresses discovery found it at and `announced_by`, the
neighbors that announce it, nearest route first, each a `Host` whose
`capabilities.cloud_relay` says whether this machine admitted that link as
the cloud relay. `needs_pro` says that only the cloud relay reaches it and this
machine's account does not pay for what the relay would carry; `ignored`, that
its person asked not to be offered it. A paired host is `Trusted`, with when it
was paired (`paired_at_ms`), when the two last had a link (`last_seen_ms`,
absent until their first) and the paired host that introduced it, if one did.
Either may be `fresh`: new on the device list and not looked at
([discovery](PROTOCOL.md#chapter-0-discovery)). A paired host's
`reach` is one of four: `here` for this machine itself; `online` once a
channel to it has opened on a route still listed, naming that route
(`route`: `LOCAL` for a direct path on a network both machines are on, which
clients word as Local, else `DIRECT`, `RELAY` or `SSH`); `away` while the
relay refuses its channel because the account's free plan carries no
connection between hosts; and `offline` otherwise, carrying the last dial
error and whether the host said it no longer trusts this machine
(`revoked`). `current` says whether this machine's copy of the host's agents
has caught up. A host whose route has just
come up keeps its reach until the first channel on it opens or fails
([presence](PROTOCOL.md#chapter-3-presence)).

`AgentRemoved` says the row left this daemon's view, which is not always
deletion at the origin: a delete or retention here, a paired host that stopped
listing the agent, and every row of a host this machine stopped trusting all
send it. A client subscribed to that agent sees its stream end. A delete stops a live agent first, and nothing of that stop is published:
the agent's row and session say nothing more until `AgentRemoved`, so no client reads
the stop as an exit it could resume.

An inventory stream that falls behind sends `Lagged` and closes; the client
subscribes again at once for a fresh current set. `amux ls`-style one-shot listings read to `CaughtUp`
and close.

### Usage

What is left of a person's provider accounts, and what their agents used on
them, is in [`usage.proto`](../proto/amux/v1/usage.proto). The two travel
differently, because one is small and always wanted and the other is neither.

**Limits are on the host's entry.** An account is told apart by
`AccountOnHost.key`, which a host works out from the provider, the email and
the provider's own id for the workspace, so one account signed in on three
hosts has one key and a client shows it once, window by window from whichever
host read it last. An account with no email (an API key, a cloud platform's
credentials) is its host's own, so two hosts' are never taken for one. The
entry is sent again at once when a provider answers its host's own reading and
when a person would act on what an agent said (a window reaches its limit or
resets, a reset is granted, another sign-in), and otherwise at most once a
minute, so a busy agent does not stream its limits
to every phone.

**Activity is asked for.** The host that ran an agent holds what it used and
answers `GetActivity` with it; a client asks every host it can reach and adds
the answers up, saying which did not answer. It asks while a page shows the
answer and again when a host's entry says its totals moved.

**A sandbox is never asked.** It is asleep most of the time and gone in the
end, so while it is awake each device that looks after it follows
`FollowActivity`, and keeps what it hears. Each message stands in place of
everything that sandbox said from `from_ms` on, so a device that was away, or
hears a stretch again as it grows, counts nothing twice. Several devices may
hold the same sandbox's rows, and one that was away less of them: of each row a
client takes the larger figures, and counts it once. A sandbox signed in with a
token has no email to file its work under. The key it uses is then the same in
every sandbox, and a client files it under the account the person's devices are
signed in to where there is one, and by itself where there are several or none.

**What a provider of sandboxes charged is on its status,**
`SandboxProviderStatus.usage`, and is read only when a client asks with
`ReadProviderUsage`: as its page opens and every few minutes while it is open.
A daemon asks a provider at most once a minute, however many clients ask it. A
figure is absent where a provider does not say it, and all of them are after a
reading that failed, which is no trouble of any sandbox's.

Costs are what the same work would cost bought by the token: the provider's
own word where it gives one (Claude), else the price compiled into the
answering host. A model neither knows has no cost at all, rather than
nothing.

Two things were turned down. **Replicating activity** as sessions are would
put ninety days of rows on every phone for a page opened now and then, with a
feed, cursors and retention of its own; asking costs one call per host, and
only a host out of reach is missed, which the page says. **Reading what the
providers leave on disk** (Claude's credentials to call its private usage
endpoint, either program's history files) would count work done outside amux,
but it borrows a person's sign-in for calls they never made, and follows
formats nobody promised; every figure here is one a provider's program said
to amux when asked.

## Compatibility

`amux.v1` is the released protocol. From amux 0.11.0 on, paired machines,
long-running agent processes and long-lived clients run different versions at
once, and stores and journals outlive the build that wrote them. So every
surface in `amux.v1` (the services, the link and pairing
messages, the `ctl.sock` frames and the journal's records) only adds:

- Fields, oneof arms, enum values, messages and calls are added freely.
- A number is never renumbered, retyped or reused. A field or enum value that
  goes leaves its number `reserved`.
- A field never moves into, out of or between oneofs.
- Names are frozen too. Three kinds are on the wire: a service's and a
  method's name, which are its gRPC path, an error detail message's, which is
  its `Any` type URL, and an `ErrorReason` value's, which is
  `ErrorInfo.reason`. The rest are what every client's generated code calls
  these things.
- A new field's zero value means what builds without it did.
- Existing data never moves to a new arm. An agent row in an arm an older host
  cannot read is a row its next listing no longer names, so it drops the
  replica and stops the children.
- A new kind of message adds a field to `MessageBody`, keeping `text`, rather
  than an arm to `Envelope.body`. An older host then still delivers the words.
- New meaning goes in the per-kind body where it fits: bodies pass through a
  daemon byte for byte, and a new envelope field is lost at any older daemon.

Every call has its own `FooRequest` and `FooResponse`, so either can grow.

Two things a call carries outside any message keep the same promise: the
[address](#the-address), a host's id in its one text form as the call's
authority, and the [caller header](#the-caller), `amux-caller-bin` holding
a `Caller`. So do the statuses a carried call fails with ([errors](#errors)),
which every client reads the same way whatever the service.

`amux.v1` took its present shape in 0.11.0, and the promise starts there.
Builds before it spoke an earlier shape of the same package and do not work
with later builds: a link between the two comes up, and then neither
answers what the other asks. Hosts, clients and the iPhone app on either
side of that release are updated together. A person's profile is no part of
that: it is opened by every later build, whose migrations bring its store
forward from 0.10.44 on ([the store](JOURNAL_AND_STORE.md)).

`just proto-compat`, which CI runs, lints the schemas with buf's `STANDARD`
rules and checks them against the newest release tag at or after 0.11.0 (until
that tag exists there is nothing to check against) with its `PACKAGE` rules, which `buf.yaml` changes in one way: a field or enum value
may go if both its number and its name stay `reserved`. `just proto-compat <ref>` checks against
any other ref.

A change that cannot be made this way, or a sweeping clean-up, is the next
protocol: a new ALPN, `amux/2`, served beside `amux/1`, which TLS settles
before any amux message.

To add to the protocol:

1. Add the field, arm, value, message or call to its `.proto`, with the next
   unused number, and say in its comment what an absent or zero value means:
   it must be what builds without the field did. A new call goes in the
   service whose kind fits. A read a node can answer from a faithful copy
   (journal records, content-addressed bytes, rows) is a local service,
   with its feed in `PeerService` so the copy can hold it. Anything that
   needs the owner's process, disk, working tree or network at the moment of
   the call is a host service. A host-service request never names a host
   (the address does) nor who is calling (the caller does), and its handler
   applies the caller rules against its own rows.
2. Run `just protobuf` and commit the regenerated Rust with the schema.
3. Decide what each side does when the other is older. A reader treats the
   field's absence as the old behaviour. A writer cannot assume an older
   reader saw the field, and the recipient's host builds a message's
   envelope from the request, so a new envelope field is lost at an older
   host; meaning that must survive goes in the per-kind body.
4. Run `just proto-compat`. To take something away, delete it and leave both
   its number and its name `reserved`.
5. Update this page and, when a client would notice,
   [build a client](guide/build/build-a-client.md).

Strings builds agree on outside any schema, such as the ALPN and the pairing
labels, are each held to their value by a test beside their definition;
`crates/wire/src/pinned.rs` says where.

What a client writes into a dump is `amux.dump`, outside these promises:
`DumpRequest.sessions` carries each session's record as bytes, and only the build that
wrote it reads it back.

Experiments are outside them too; see [experiments](#experiments).

After any edit to a `.proto`, run `just protobuf` to regenerate the committed
Rust; `just codegen-check`, which CI runs, fails on stale output.

What the design already relies on:

- A body is decoded only by the interpreter that wrote it and by clients, so
  the daemon and store pass bodies through without reading them.
- An input arm an interpreter does not know is answered `Rejected` with
  `REFUSAL_UNSUPPORTED`.
- A phase a client does not know decodes as `PHASE_UNSPECIFIED`, which the
  views draw as idle.
- A link control message a host does not know is ignored once the handshake
  is done, and the link carries on (see [link control](PROTOCOL.md#link-control)).

### Versions

No version integer crosses a link: protobuf carries compatibility, and an
equality check could only refuse one. A host names its build in
`Hello.host.version`. A later relay can refuse a build too old for it on that,
closing the link with `LINK_CLOSE_REASON_VERSION_MISMATCH`, which the
connecting host reads as the error reason `VERSION_MISMATCH` and words as
needing an update. No build does this yet.

Nothing else carries a version integer either:

- **Local clients** call the services with no handshake. A client may
  compare its own version with its host's `HostEntry.host.version`; the terminal
  client shows "amux *version* is running · restart to update" when they
  differ.
- **`ctl.sock` and the journal** have no version integer at all.
- **The store**'s stamp counts the migrations it has had, and no build
  refuses a store for it: a build runs the ones a store lacks and opens a
  store that has had more as it is, because migrations only add (see
  [the journal and store](JOURNAL_AND_STORE.md#schema-and-migrations)).

### Experiments

An experiment is a feature shipped while its shape still moves, switched on
per installation (`experiments.enabled`) and read by the daemon when it
starts; the daemon restarts itself to apply a switch. Its wire shapes keep
none of the promises above:

- **Its messages are `amux.experimental`**, in
  `crates/wire/proto/amux/experimental/`.
  Like `amux.dump`, the files sit outside the buf module, so buf neither
  lints them nor checks them against a release, and they change freely.
  `crates/xtask` compiles them with the rest (`INTERNAL_PROTO_FILES`), and
  each type encoded into a map entry is a root of the reachability test in
  `crates/wire/src/lib.rs`.
- **They travel in an `experimental` map.** An amux.v1 message an
  experiment extends carries, once and for good, `map<string, bytes>
  experimental = 1000`. `Agent`, `HostEntry`, `Snapshot`, `AgentSpec`,
  `Attachment`, `CreateAgentRequest`, `DeleteAgentRequest`, `Prompt`,
  `PromptInput`, `PromptSubmission` and `QueuedInput` do now; `Host` gets one
  when an experiment first needs it.
  Each entry is keyed by an experiment's version (for example `sample/1`) and
  holds an encoded `amux.experimental` message. Its values are bytes because a
  file in the buf module cannot import one outside it, and bytes keep buf from
  seeing the experimental types at all. The map is promised; its entries are
  not.
- **An experiment may add a service**, a host service in `amux.experimental`
  with the experiment's version in its name (for example `Sample1`), answered
  only where the experiment is on ([experimental services](#experimental-services)).
- **Each entry has a typed key** (`wire::experimental::Entry`) beside the
  generated types in the wire crate, whose `get`, `put` and `clear` are the one
  way code reads and writes it; an entry that does not decode reads as none.
  Shared types never grow experiment fields: a consumer decodes the entry into
  a view of its own.
- **What a row says to everyone rides on the row; a host's working state
  stays home.** A host writes entries only on its own rows, specs and
  inventory entry, and only for the versions it runs, and clears its own rows
  of every other version's when it opens its store. An attachment's entry is
  journaled with the message like any attachment and never rewritten: a
  journal is promised and the entry is not, so an attachment whose entry a
  build cannot read still carries its text or file. A replica's map is its
  origin's, stored and passed on whole and undecoded whatever the host in
  between runs, entries of versions it has never heard of included, and
  replaced whole by the origin's next row. So a client reads an entry whatever
  its own node runs. State only the host reads lives in experiment tables of
  its own ([the store](JOURNAL_AND_STORE.md#experiment-tables)).
- **Builds meet without knowing what the others run.** A build ignores
  every key it does not read, as an older build ignores field 1000, so
  hosts, clients and agent processes running any mix of versions, or none,
  meet and nothing is announced. Every node keeps a trusted host's
  `HostEntry.experimental` as that host said it and passes it on whole;
  otherwise a caller learns whether a host runs an experiment by calling it.
- **Enum values cannot be experimental**, since an enum lives in one
  package. An experiment that needs a value on an amux.v1 enum adds it to
  amux.v1 for good, and dropping it later reserves it.

The switch itself is promised: `Settings.experiments` lists every
experiment a build implements with its name, version, description, whether
the config switches it on (`enabled`) and whether the daemon is still
restarting to apply that (`applying`), and `UpdateSettingsRequest.experiments`
replaces the list of names switched on, keeping any the build does not
know. A client shows an experiment that is `applying` as neither on nor off,
and reads the settings again once the daemon is back.

A person switches an experiment by its **name** (lowercase letters only, so a
store table's name says whose it is). A build implements at most one
**version** of each (e.g. `sample/1`), and everything sent or stored is keyed
by the version. The registry,
[`crates/settings/src/experiments.rs`](../crates/settings/src/experiments.rs),
lists each with its description and its own settings (empty when no
experiments are active). In the config file the switch is the `[experiments]`
table:

```toml
[experiments]
enabled = ["sample"]

[experiments.sample]
flag = true
```

- **`experiments.enabled` is the one key the config promises.** A name this
  build has no experiment by is ignored with a warning, and kept when a
  client switches experiments, since no client of this build can see it.
  The daemon makes the new list from the file as it reads under the
  settings' write lock, not from its last poll, so a hand edit made just
  before is neither undone nor lost.
- **Each `[experiments.<name>]` table belongs to its experiment.** The config
  reader keeps it raw and the experiment's module reads it; a value the module
  cannot use is a warning and the default, so an experiment's settings never
  stop amux starting. The module lists its keys (`Experiment.keys`), and
  `amux config get`, `set` and `unset` reach `experiments.<name>.<key>`
  through them. The table stops being read when the experiment graduates or
  goes.
- **The switch is per installation,** so an experiment is on for every
  profile: experiments change what the daemon does, and an installation runs
  one daemon. The daemon reads the switch once, as it starts
  (`Launch.experiments`, logged with the serving line). Switching while it
  runs was rejected: every experiment would have to handle being turned off
  while its work is under way, which none needs.
- **The daemon restarts itself to apply a switch, and an experiment's own
  settings.** Whichever way the change came (a client's `UpdateSettings`,
  `amux config set` or `unset`, an edit of the file, which the daemon reads
  again every two seconds), `amux daemon` restarts when, all at once, what
  the config asks is not what it runs, has stayed the same for three
  seconds (`RESTART_DEBOUNCE` in `crates/node/src/daemon.rs`; any change
  starts the quiet over), the config reads as a start would read it (a
  named file that is gone does not, and the quiet starts over once it
  does), and none of its own work a restart would cut off is under way: a
  workspace being planned, made or removed, a resumed agent's spec being built, an agent's directory being waited
  on or removed (`holds_a_restart` in `crates/node/src/driver/mod.rs`). The
  decision is made again whenever any of that moves. Work stops holding it
  five minutes after the config first asked otherwise
  (`RESTART_SETTLE_WITHIN`). Under a supervisor it asks the supervisor to
  restart it, which stops it and starts it again as onto an update; without
  one it shuts down and execs itself in place
  ([the supervisor](SUPERVISOR.md#restarting-to-apply-an-experiment-switch)).
  Agents keep running, as across any restart, and clients reconnect. What
  the config asks is the experiments switched on, each with its settings as
  its module reads them (`Experiment.in_effect`, `InEffect` in the
  registry), so a value the module cannot use reads as the default it uses
  instead, a key it does not read is nothing, and the settings of an
  experiment that is off are nothing: none of those changes what a daemon
  runs. A daemon never restarts for the settings it started with, since it
  runs what they ask: a name this build does not have changes nothing it
  runs, so it restarts nothing, and a change undone within the three
  seconds restarts nothing either. `Settings.experiments` says an
  experiment is `applying` while the config asks otherwise of it than the
  daemon runs, and the serving line lists each running experiment's
  settings (`experiment_settings`). Only `amux daemon` restarts; an embedder
  such as the phone runs what it was started with.
- **An experiment's data may be lost at any upgrade,** so it keeps nothing
  there it cannot afford to lose; what must survive lives in a promised
  place or with the thing it describes, as a workspace's maker is recorded
  on disk ([workspaces](WORKSPACES.md#who-made-it)). A file a release
  promises, such as an agent's spec, carries an experiment's data only as
  entries in its map.

To change an experiment's shape, edit its `.proto` and run `just protobuf`.
A change a build at the same version could misread moves the experiment to
its next version (`sample/2`, under a key of its own, in the registry in
`crates/settings/src/experiments.rs`). To graduate one, design the settled
shape in amux.v1 from first principles, as if the experiment had never
existed, and delete the experiment's files; its entries simply stop being
written, and nothing in amux.v1 changes.

Rejected: a field number per version (`sample_experimental = 1000`, then
`sample_experimental_2 = 1001`). Every version would edit amux.v1 and
leave a reserved number behind at graduation, the trail experiments exist
to avoid.

#### Experimental services

An experiment whose clients need calls of their own, not only data on a
row, adds a service. Nothing between a client and the answering host knows
it exists, so it needs no code anywhere but its own handler, its client and
its messages:

- **Declared** in a file of its own under
  `crates/wire/proto/amux/experimental/`, listed in `INTERNAL_PROTO_FILES` in
  `crates/xtask/src/main.rs` and generated with `just protobuf`. It is a host
  service whose name ends in its experiment's version (`Sample1` for
  `sample/1`), so a shape a build at the same version could misread is a new
  version and a new name, and a mismatch anywhere answers `UNIMPLEMENTED`
  rather than being misread. Its messages and enums carry the experiment's
  name, since every experiment shares the package. The wire crate gives it
  sized client and server constructors (`sized_service!` in
  `wire::experimental`), so its messages may be as large as the channel
  carries.
- **Registered** in the experiment registry,
  [`crates/settings/src/experiments.rs`](../crates/settings/src/experiments.rs),
  whose `Experiment` gives the name a person switches on and the version, the
  same string the experiment's map entries are keyed by.
- **Served** by a module under `crates/node/src/api/host/` whose `mount`
  `api::routes` calls for each entry a profile serves. It mounts the service
  only when the daemon's launch has the experiment on, which is read once as
  the daemon starts, and never on an agent's tools socket (`Entry::Tools`):
  on the profile socket, the phone's entry and links. Off, nothing is
  mounted, so the router answers `UNIMPLEMENTED` as for any service a build
  lacks. The phone's embedded runtime starts with no experiment on, so it
  never answers one. The handler reads the caller with `Caller::of`, as
  every host service does, and applies the service's own rules against the
  host's own rows.
- **Routed** as any host service is: addressed by the authority of the host
  that owns the resource, carried there unread by any node in between, the
  caller header written by the carrier ([the address](#the-address)).
- **Called** through the client library, only through `Client::host` or
  `Client::agent`, so no call goes unaddressed. A client reads `UNIMPLEMENTED`
  as "not offered on that host" and says so; it never decides from its own
  node's settings.
- **Switched on** only at the answering host, by `experiments.enabled`
  there; the daemon restarts itself to apply the switch, as for any
  experiment. What the service keeps follows the experiment's rules: its
  tables are dropped and its entries cleared from the host's own rows when
  the host opens the profile with the experiment off, and files it keeps
  under a name of its own in an agent's directory it removes itself then
  ([experiment tables](JOURNAL_AND_STORE.md#experiment-tables)). Any of it
  may be lost at an upgrade.

The service's name, methods and messages are not promised. The address, the
caller header and the statuses a carried call fails with are, as the maps
are. Graduating a service is adding its settled calls to a service in
`amux.v1`, designed afresh, and deleting the experimental one; nothing in
between changes.

## Writing a client

A checklist for a client of the services:

1. Subscribe to the inventory and draw the fleet from `Agent` rows; treat the
   first `CaughtUp` as "the list is complete". On `Lagged`, subscribe again at
   once and drop what the fresh listing no longer names at its `CaughtUp`.
   Read everything from your node; address every act to the agent's host,
   by the `host_id` on its row, on a channel built for that authority.
2. To open a chat, `SubscribeSession` with a tail. Draw from the snapshot at once;
   merge items by key, keep the highest revision, sort by order.
3. Apply appends only on a matching base; `GetItem` an item held at another
   revision; drop an append for a key you hold nothing for.
4. On `Reset`, build a fresh transcript and swap it in at `CaughtUp`, and
   hold its generation as the window's. On
   `Lagged`, re-tail at once: subscribe again with a tail. On a dropped
   stream, subscribe again with a tail and back off between attempts.
5. Page older history with `ListEntries` below the oldest held entry until
   `exhausted`; open a finished turn with `ListItems` of that turn, from its
   top, until `done`. To show where the person's messages are, hold the
   `Marks`, add each `from_person` item that arrives, and once a page says
   `exhausted` drop the marks below the oldest entry held: those messages
   were trimmed while the chat was open.
6. Give every input a fresh `input_id`, keep an optimistic row, and settle it
   from the verdict, the snapshot's queue and the reflection item. Judge an
   input whose reply was lost only from `CaughtUp` on, by its listing or
   reflection then or as either arrives, and otherwise let the person
   decide.
7. Upload attachment bytes with `PutBlob` before sending the input that
   references them; fetch bytes lazily with `GetBlob`.
8. Decode bodies with the per-kind messages named by `kind`, and draw an
   unknown kind or arm as a fixed fallback rather than failing.

The shared implementation of all of this is `ui-state`, `app-core`, `app-driver` and the
kind-aware layer they use; see [the client](CLIENT.md).
