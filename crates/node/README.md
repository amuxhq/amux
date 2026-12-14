# node

The daemon around the state-machine cores. Each profile's protocol
decisions are its daemon core's (`crates/daemon-core`): the store, the
registry, replication, families and deliveries, presence and routes (what a
host reads as from the links up to it, which route a call takes, and which
hosts to dial through a forwarder), pairing and trust, the host catalogue and the host set the inventory carries. Which
streams a relay carries, and the adjacency every link follows, are the
forwarding core's (`crates/relay-core`). node is their driver: it turns
sockets, files, processes and the clock into decoded inputs, carries out the
outputs each step asks for, and serves the calls clients and paired hosts
make. The cores never lock, spawn, await or read the world; node does all
four, and this page says where and why.

The links themselves are the `link-layer` crate (`crates/link-layer`): the
modules below under `link/`, `routing/`, `transport/`, `discovery/`,
`pairing/` and `auth/`, and `dispatcher.rs`, `identity.rs`,
`resource_limits.rs` and `trust.rs`, are its files. node gives it the profile's core as a
trait it implements (`driver/links.rs`) and stays its only driver, so its
policy, tasks and locks are listed here with node's own.

The boundary rule is the architecture's
([the mental model](../../docs/ARCHITECTURE.md#the-mental-model)): anything
whose interleaving with a core's state can matter is in the core; deadlines,
retries and streaming mechanics, transport and codec stay with the driver;
the driver performs a handshake with the key the core gave it, and token and
certificate checks are cryptographic mechanism.

## Driver policy

What node still decides is mechanism under that rule, not protocol state a
client is told. Each module below owns one such policy.

| Module | Policy | Why it is the driver's |
| --- | --- | --- |
| `services/reachability.rs` | Making the one attempt the core asks for (`Output::Dial`): its first flight on every path at once beside SSH where the host has a destination, the first answer taken, and how it ended reported (`Input::AttemptEnded`). Also the deadlines inside one handshake that nothing is decided on: the link's hello, the SSH handshake. | Which hosts to dial, on which paths, when, how long an attempt may run and how long to pause after failures are the core's (`daemon_core::reach`). Opening connections and reading a TLS alert as "revoked" is mechanism. |
| `edge/cloud.rs`, `edge/token.rs` | Making the relay attempt the core asks for (`Output::DialRelay`): the token, kept between launches and presented while more than five minutes from expiry, else fetched; the carriers the core chose, raced; the link run until it ends; how it ended, and what QUIC came to, reported. | When to dial the relay again, the carriers and the memory of a host that drops UDP are the core's (`daemon_core::reach::relay`), as are the credential's expiry and refresh (`Input::Credential`, `TimerId::Refresh`). |
| `edge/asking.rs` | Reaching a host to pair with on the plan the core gives (`Daemon::pairing_dial`): every address at once, handed out in its order, then the forwarders. | Which addresses, their order, the short try and the deadline, and the forwarders' order are the core's (`daemon_core::reach::pairing_dial`), as are which ask waits, the rest after one that failed, the exchange and every trust change. Waiting a rest out once, and an ask that crossed another, are this file's. |
| `link/run.rs` | The link handshake: refusing a peer that is not the one dialled or that claims this host's own id, a relay's token check and its same-user reauthentication. | The handshake is codec and cryptographic mechanism; the core is told the link once it is registered and what the peer's handshake said. |
| `dispatcher.rs`, `link/relaying.rs` | Which certificate class an arriving connection is (a paired host, a pairing client), and which links this host sends its own packets through a forwarder on. | Certificate checks are mechanism; which pairs a relay or daemon forwards between is the forwarding core's. |
| `api/`, `carry.rs`, `grpc.rs`, `edge/peer.rs`, `relay.rs` | Serving calls: settling who is calling from the entry a call arrived on, checking what that caller may do against this host's own row, carrying a call addressed to another host there unread and wording what happened on the way as statuses, mapping core answers to gRPC statuses, refusing a person's input to an agent that has exited. | RPC mechanics. The caller is a fact about the connection, and the rules about it read this host's own rows as the call arrives; a carried call passes through no core at all. A person's input goes straight to the agent's control connection and its interpreter's verdict is the answer, so the exited row is the only refusal there is, read before the write. |
| `create.rs` | Refusing a create for a kind this host's own announced capabilities do not list. | A check of the host's own announced word, worded for the person as the call arrives, before anything is made. |

Deadlines are the driver's too, by the same rule: how long a call waits to
reach a host before it closes the host's links, and for a carried call's answer to begin (`reach.rs`), how long a page asked of a peer may take (`driver/mod.rs`), how long one write
to an agent's control connection may take (`runtime.rs`); how long a message
waits for its verdict is the core's. So are the largest blob the driver will
send (`driver/mod.rs`) and the replica blob files' least-recently-used
eviction against their budget (`retention.rs`): the core decides which rows
are kept, and the files are the driver's.

The rules a service adds to the core's (`reviews/`, `changes.rs`, `files.rs`,
`create.rs`, `blobs.rs`, `drafts.rs`, `usage.rs`) are functions of a `Host`
(`handle.rs`), which start no task and need no runtime; `api/` calls them with
the profile's runtime. Signing in is too, over the two it needs: the account
service (`account_service.rs`, over HTTPS in the daemon) and the
installation's profiles (`sign_in.rs`), with a paired device's offer and its
ticket beside them (`edge/sign_in_offers.rs`). Where the work belongs to the
whole installation, what it decides is apart from doing it: which profile a
sign-in goes to and what a rename or a delete may do (`profiles.rs`), what an
onboarding answer changes and leaves to do (`onboarding.rs`), and what a
settings change writes (`host_settings.rs`).

## Tasks

Every task or thread node starts, by module, and why it is one. A core never
awaits, so whatever waits on a socket, a file, a process or the clock is a
task here.

| Module | Task | Why |
| --- | --- | --- |
| `driver/stepped.rs` | The `amux-core` thread stepping a profile's core, for a daemon whose caller steps none itself (the phone steps its cores on its app's own queue) | The core is synchronous: it waits on its bell and steps on one thread of its own. |
| `driver/mod.rs` | Two alarms: `alarm` for the core's earliest timer on the profile's clock, `link_alarm` for the earliest link timer; `rearm` replaces one when its deadline moves | A timer is an awaited sleep that wakes the core's loop; one per clock, however many timers are armed. |
| `driver/mod.rs` | One per job (fsync, WAL checkpoint, blob, relay credential refresh, push, next spec, kill agent, await unlocked, remove dir, make worktree, review); file writes on `spawn_blocking` | Jobs do file, process and network IO the core must not wait on; each result comes back as `JobDone`. |
| `driver/mod.rs` | Each workspace job on an `amux-workspace` thread | Workspace backends block on git, wt and their hooks. |
| `driver/mod.rs` | One per peer call the core makes, streaming or unary | A call to a peer awaits the network; the core's `HangUp` aborts it. |
| `driver/mod.rs` | Sending a blob's file to a call's stream (`Output::SendFile`) | The bytes never pass through the core. |
| `driver/mod.rs`, `driver/calls.rs` | Waiting for room on a full core input channel (`post`, a dropped call's cancel) | The caller is synchronous and the input must not be lost. |
| `driver/pairing.rs` | Reading a pairing conversation's stream into the core | Awaits the stream's next message. |
| `connection.rs`, `link/channels.rs` | One per closing of a host's links after a call found no channel, or of a link a stream would not open on | Closing a link awaits the link registry. |
| `runtime.rs` | Per agent: the control writer, the watcher reading its control connection, the reaper awaiting its exit, starting its process, awaiting a message's verdict, its tools socket's server | Each awaits the agent's socket or process. |
| `runtime.rs` | The folders refresh, when asked and every ten minutes; the daily check-in; asking a provider for its catalogue again once its sign-in is seen | A directory walk; a sleep until the check-in is due; the ask starts the provider's program. |
| `runtime.rs`, `retention.rs`, `dump.rs`, `reports.rs`, `changes.rs`, `offers.rs`, `onboarding.rs`, `front_door.rs`, `edge/mod.rs` | Blocking work on `spawn_blocking`: resolving a folder's workspace and its environment, keeping picks and pins, finding a directory lock's holder, removing directories, writing a core dump, archiving a report's dump, reading changed files' languages, writing a provider's offer copy, counting suggested folders, rereading and writing the settings, advertising on the local network | A blocking call must not hold one of tokio's workers. |
| `reviews/files.rs` | Highlighting a file on the blocking pool, two at a time | Each takes a core while it runs; a semaphore leaves the rest to the host's agents. |
| `retention.rs` | The retention sweep loop | Sleeps between sweeps and removes files. |
| `dump.rs` | One per dump the core asks for | A bundle reads the ring, journals and logs; a shutdown lets them finish for a moment. |
| `reports.rs` | Uploading an automatic report | A network upload. |
| `offers.rs` | Asking each provider and ACP agent for its offer, one ask of each at a time | Asking starts the agent's program and waits seconds for its answer. |
| `onboarding.rs`, `front_door.rs` | Each subscriber's stream of onboarding steps or of the profile list; finishing a device sign-in | Each awaits a watch or the account service. |
| `link/quic.rs`, `link/framed.rs` | Per link: accepting its inbound streams, its control stream, the close watcher, finishing the control stream before a close; per byte-stream path: its packet pump, and tying its connection to the stream | A carrier must be polled continuously. |
| `link/run.rs` | Per dialled link: running it (`spawn_connector`); per inbound stream: handing it to this host's server; leaving the registry when a registered link is dropped | A link lives as long as its carrier; a stream waits on its handshake; a drop cannot await. |
| `link/early.rs` | Per resumed dial: watching whether the far end took its early data, under a deadline | The handshake's outcome is awaited; a refusal sends every stream again. |
| `link/paths.rs` | The path driver stepping every peer's path machine | Awaits path events, probe answers and the machines' next tick. |
| `link/channels.rs` | The inbound stream loop and one per inbound stream; one per early call a first flight carries | Awaits streams and their handshakes; an early call's answer waits for the core to ask for it. |
| `routing/link_registry.rs` | Waiting for room on a full link output queue | Backpressure from a synchronous caller. |
| `dispatcher.rs`, `edge/relay_server.rs`, `link/accounts.rs` | Accept loops (QUIC, TCP, TLS) and one per accepted connection or stream; finishing a resumed handshake; per relay account, draining streams addressed to the relay itself | Each awaits accepts, a handshake under its deadline, or a link's life. |
| `edge/mod.rs` | The SSH link socket's accept loop and its links; an in-process loopback link; the pairing service; following the account's plan; giving trusted hosts their path machines | Each awaits a socket, a server, a watch or the core. |
| `edge/peer.rs`, `grpc.rs`, `front_door.rs` | The link's, the client sockets' and the front door's gRPC servers | Servers await connections for their lifetime. |
| `driver/mod.rs`, `edge/cloud.rs` | The relay attempt the core asks for; the losing QUIC dial after TCP won; reading the account after fetching relay credentials | A network dial and the link it runs; the losing dial is still in flight; the account read must not hold up the link. |
| `edge/first_flight.rs` | Letting go of a first flight's answers the core never asked for | A sleep for their patience. |
| `edge/sign_in_offers.rs` | Minting and sending a ticket for an accepted sign-in offer | Awaits the account service. |
| `services/reachability.rs` | The discovery event loop; one per dial attempt; keeping each link an attempt brought up until it ends | Each awaits discovery, a link's establishment or its end. |
| `discovery/mdns.rs` | The browse receiver thread and the wake monitor thread, one of each for every profile | The mDNS library's channel and the sleep detector block. |
| `transport/ssh.rs` | Draining the SSH process's stderr | The session must not stall on a full pipe; what it said explains a failure. |
| `workspaces/wt.rs` | A thread waiting on a wt tree's create hook | The hook runs on in the background and is reaped there. |
| `daemon.rs` | Following the config file for changes made beside the daemon; per profile, republishing the profile list when its relay status or account moves | A poll on an interval; awaits a watch. |
| `awake.rs` | Holding the keep-awake assertion while it is wanted; per profile, following whether its agents work | Each awaits a watch. |
| `relay_host.rs` | Accepting the links peers dial and handing each link's streams over | The relay measurement host awaits links and streams. |
| `supervisor/*` | The child's readiness pipe and its exit wait (threads), the control socket's accept loop and its connections, the update check and fetch, holding the machine awake on power, the Windows keep-awake thread | Blocking OS waits, a socket, network fetches, a poll; the sleep assertion belongs to one thread. |

## Locks

Every lock node holds as state, by module, and why. Most are mirrors of what
a core published, which the core thread writes and the shell reads, or
slots shared between the tasks above.

| Module | Lock | Why |
| --- | --- | --- |
| `trust.rs` (`SharedTrustStore`), held by `driver`, `edge`, `dispatcher.rs`, `identity.rs`, `link/quic.rs`, `link/resumption.rs`, `services/reachability.rs` | One `RwLock` per profile over the trust store as the core last published it | The core thread writes it on `ShellWork::Trust`; handshakes and certificate verifiers on tokio's workers read it at once. |
| `driver/mod.rs` | `reports`, `outgoing` | Links and channels queue reports the core thread drains, never waiting; the core thread registers peer calls it may hang up and the shell aborts them all at shutdown. |
| `driver/stepped.rs` | The cores' slots; each slot's core and the thread stepping it; the bell's count of rings | Whoever steps (the `amux-core` thread or the phone's queue) takes a core from its slot while inputs ring the bell from any task; the count, under a `Condvar`, lets the stepper sleep without missing a ring. |
| `driver/calls.rs` | The call table and each call's answer queue | The core thread answers and ends calls; gRPC handlers open them and their stream tasks take the answers. |
| `driver/pairing.rs` | The pairing streams carried | gRPC pairing handlers add them; the core thread's pairing outputs write to and close them. |
| `link/relaying.rs`, `link/forwarder.rs` | The forwarding core, one `Mutex` shared by `Relaying` and its `Forwarder`, and its recent inputs for a dump; the forwarder's pairs, refusals, allowances and hold buffer; on a relay, its links' admission and its looks for moved links | A relay shares one forwarding core across every account and every link task steps it; its step budget is 1 ms, so a short lock is cheaper than a thread to queue on, and a lapse reaches the pair table in the same step. The forwarder's state moves with the same steps. |
| `routing/link_registry.rs` | `state`, the live links; `last_refusals` | Link tasks register and remove them; channel openers, relaying and closing read them; a forwarder's last refusal of a host waits for the next dial to ask. |
| `routing/host.rs` | The live host's name | A person renames the host while it runs; each new link and pairing says the name it has then. |
| `link/channels.rs` | Cached channels, one opener lock per channel key, each channel's cancellation | Concurrent calls share a channel and wait on one opener; the core's route drops cancel what ran on a route. |
| `link/quic.rs`, `relay_host.rs` | The inbound stream receiver; the control stream halves and the request to finish them; the forwarder a link last went through; the neighbors its dial's Hello listed; the measurement host's link tasks | A carrier is shared, so its receiver is awaited and what is taken once is taken through `&self`. |
| `link/early.rs` | Per resumed connection: the early data's outcome and the streams that wrote it, each stream's bytes and halves; one opener at a time while the outcome is unknown | A refusal opens every stream again in its first order, so no other stream may open meanwhile; the streams' writers and the handshake's watcher reach them from their own tasks. |
| `link/socket.rs` | The substrate, swapped whole when the network changes; each peer's stand-in and route, the byte-stream paths and arrivals; the links waiting to send; the OS socket while it is bound afresh | quinn calls the socket from every connection's task while the path driver and the forwarder change routes. |
| `link/paths.rs` | Every peer's path machine; the dumps reported this interval | Links, addresses and the plan reach the machines from their own tasks while the driver's loop steps them. |
| `link/run.rs` | An accepted link's authenticated user; the establishment signal; the entitlement refresh receiver | The link's reauthentication writes what admission and the expiry timer read; the signal is taken once by whichever side ends first; the refresh receiver passes from one cloud link run to the next. |
| `link/resumption.rs`, `link/client_tickets.rs`, `link/validation.rs` | The session tickets this host issued; the client configurations by peer and relay, and each peer's tickets; the address-validation tokens servers gave and the ones this host has seen used | Handshakes on many tasks issue, redeem and keep them at once. |
| `link/accounts.rs` | Each relay account's registry | Accepting link tasks create and read accounts. |
| `resource_limits.rs` | QUIC retry admission's attempts per source | Every accept path admits addresses not yet validated against one count. |
| `transport/single_io.rs`, `transport/ssh.rs` | The one stream handed to tonic; what SSH wrote to stderr | tonic takes the stream from its own task; the drain task writes what a failure reads. |
| `auth/jwt.rs` | The signing keys and when they were fetched; one fetch at a time | Many link tasks validate tokens while one refreshes the keys over the network. |
| `services/reachability.rs` | The attempt running for each host; the links the attempts brought up | Attempt tasks, calls waiting on a wanted host's attempt, and the core's `Dial` and `Abandon` outputs meet here. |
| `discovery/*` | Hosts found, the advertised name, mDNS names resolved, the one mDNS daemon every profile shares, the wake monitor's last tick, the scripted bus | Browse threads write and dialers and listings read; the scripted bus is shared by every profile in a test. |
| `runtime.rs` | `launch`, `push_key`, `background`, `core_dumps`, `agent_dumps`, `agents`, `replicas` (source policy, open sources, when each replica was last used), `replica_blobs` | Settings, this host's notification key, the sweep and check-in tasks, the dumps under way and those already written, and live agent handles, read and written from gRPC handlers, the core thread and tasks; replica files and their recency are the driver's, handed to the core's retention as an input. |
| `runtime.rs` (`AgentHandle`) | The control connection; replies and dumps awaiting the agent; its pinned processes; why it failed to start; its tasks | The writer, the watcher, callers and kill paths each reach the one agent from their own task. |
| `offers.rs` | Each provider's offer; one helper run per provider | Refreshes, asks and the host entry read and write them; the run lock keeps one catalogue subprocess per provider. |
| `repositories.rs` | The folders this host offers, with the number of the refresh that found them | Refreshes run as tasks and finish out of order; only the latest asked is kept. |
| `edge/account.rs` | The account record; one change at a time | Admin handlers, the cloud link and the host entry share the record; a bind, a sign-out and the save of a renamed account must not interleave. |
| `edge/mod.rs`, `edge/cloud.rs` | The running cloud link and its attempt; the edge's tasks; the refresh receiver; what this host advertises nearby; whether the app is suspended; whether a relay dial has settled | Start, stop, refresh and the core's dial paths hold the link across its stop; a rename rewrites the advert while it is registered off the caller's task; a suspend and a resume take turns; an attempt finishing late must not take the forwarding link back from the one kept. |
| `edge/first_flight.rs` | The answers each host's first flight brought, locked while the flight is out | A call the core makes meanwhile waits for the flight rather than asking again. |
| `edge/sign_in_offers.rs` | The offers made and received, the dismissals, each peer's live links | Admin calls, link handshakes and arriving frames read and write them. |
| `edge/relay_server.rs` | The byte streams accepted and waiting for the connection on them | The stream accept loop adds them, the QUIC accept loop takes them, and each stream's task removes its own. |
| `carry.rs` | When a carried call's body last went to the link | The body writes it as the link takes more; the wait for the answer reads it. |
| `dump.rs` | The redactor's aliases while a core dump is written | The store's `Redactor` takes `&self`, and one dump names each value the same way throughout. |
| `daemon.rs` | `launch`, `edge`, `applied`, `hosted`, `profile_changes` | The settings as last applied, written by the settings follower and front-door calls and read as a profile opens; front-door handlers start and stop hosted profiles across awaits; one create, rename or delete at a time. |
| `host_settings.rs` | The config file as last read or written | The settings poll and front-door calls read and write it. |
| `onboarding.rs` | The onboarding answers kept | Front-door answers and the profiles' agents write them; each profile's steps read them. |
| `sign_in.rs` | Sign-ins waiting for their client to say whether to adopt a profile that holds data | The sign-in waits; the answer arrives on another call. |
| `reviews/` | One call at a time on each agent's review (a tokio `Mutex` per directory, in a map of them); the `#!` lines read for languages; the highlighting cache | A snapshot and the directory's removal must not interleave; calls on many tasks share what was read and highlighted. |
| `workspaces/wt.rs` | amux's hold on each wt tree | Workspace jobs on their own threads take and release them. |
| `telemetry.rs` | Turn counts since the last check-in | Ingest adds, the check-in takes. |
