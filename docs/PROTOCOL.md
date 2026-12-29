# The amux protocol

*For developers working on the network layer, the services a client or a paired daemon calls, or anything that crosses from one host to another.*

This page covers how amux hosts find, trust and reach each other, and the
`amux.v1` services that ride on those connections and on the local sockets.
The processes around it are described in [Architecture](ARCHITECTURE.md);
the session stream a client reads is described in [the wire](WIRE.md); the
user-facing behaviour is in [How amux works](guide/understand/how-amux-works.md).

The driver's code lives in the `link-layer` and `node` crates: `crates/link-layer/src/link/` (the link
socket and its paths, carriers, the link runtime, the channel pool, the
forwarder, tickets and early data), `crates/link-layer/src/routing/`
(adjacency and the routing table), `crates/link-layer/src/pairing/` and
`crates/node/src/services/pairing.rs` (pairing), `crates/link-layer/src/discovery/`
(mDNS), `crates/node/src/edge/` (a profile's network edge, the cloud link and
the relay server), and `crates/node/src/api/` (the services and who may call
them), `crates/node/src/carry.rs` (carrying a call to the host it is
addressed to) and `crates/node/src/front_door.rs` (the installation's front
door). The protobuf source is in
[`proto/amux/v1/`](../proto/amux/v1/): link control in
[`link.proto`](../proto/amux/v1/link.proto), pairing in
[`pairing_service.proto`](../proto/amux/v1/pairing_service.proto),
the front door in
[`installation_service.proto`](../proto/amux/v1/installation_service.proto),
and each profile's administration in
[`profile_admin_service.proto`](../proto/amux/v1/profile_admin_service.proto).
A paired host carries its people's and agents' calls to the host services
(such as [`agent_service.proto`](../proto/amux/v1/agent_service.proto)), and
its daemon asks for itself on
[`peer_service.proto`](../proto/amux/v1/peer_service.proto).

## The promises, as properties

The decisions this page describes are made in two state-machine cores, and
`node` is their driver: the daemon core
([`crates/daemon-core`](../crates/daemon-core/README.md)) decides pairing and
trust, presence and routes, replication, families and deliveries; the
forwarding core ([`crates/relay-core`](../crates/relay-core/README.md))
decides which pairs of hosts a relay or a daemon forwards packets
between; the path machine ([`crates/path-core`](../crates/path-core/README.md))
decides which path each link's packets take. The promises are written once, as
properties the checker explores over those cores in
[`crates/models`](../crates/models/README.md), and the sentences there are
the specification; this page explains them. `cargo run -p models --bin
properties` lists every one. The main machines:

| Chapter | Machine | Some of its promises |
| --- | --- | --- |
| [Presence](#chapter-3-presence), [routing](#chapter-4-routing-and-failover) | presence and routing | presence from links; a claimed host is dialled; a host with a working route eventually reads online |
| [Replica rows](JOURNAL_AND_STORE.md#own-rows-and-replica-rows) | replication | the block is contiguous; the block agrees with the origin; no row survives from another generation; the cursor is complete; a whole turn is the origin's; a finished turn never changes; a replica whose origin and link fall quiet becomes current |
| [The family rule](#the-family-rule) | family and deliveries | no child is deleted by a stale listing; an outbox row is deleted only on accept; each report reaches its parent exactly once; nothing is owed after unpair; every descendant of a stopped parent eventually stops on every reachable host |
| [Paths](#the-link-socket-and-its-paths) | the path machine | a path carries the link only after a probe on it was answered; the link leaves a working path only for a better kind, an address before a byte stream before a forwarder; the relay path stays ready while the link is direct; after a lapse no packet goes on a path across networks; if any path works the link eventually uses one |
| [Forwarding](#chapter-6-relay-forwarding-and-entitlement) | forwarding per pair | packets flow between two links only while both are up, on one account and paid, or both pinned; nothing is forwarded for a link not yet admitted, held packets included; a lapse or expiry removes every pair through the link and tells both ends |
| All of them at once | composed net | several daemons and their agents, every machine's promises judged together under link, crash and loss faults |

A test that restates one of these rules is a second copy and goes; what the
models do not reach (a real carrier, a handshake, a relay's token check)
keeps its tests.

## The mental model

> **Paths carry links. Links carry streams. Streams carry channels. One
> pinned handshake per link authenticates every channel on it, whatever path
> carried its packets.**

The layers have separate jobs:

- A **path** is one way a link's packets travel: straight to one of the
  peer's addresses, punched through the routers in between, through a
  forwarder (the relay or a paired daemon) behind a header naming the other
  end, or framed over a byte stream (TLS on TCP to the relay, SSH, an
  in-process pipe). One path carries a link at a time, and the link moves
  between paths without its streams noticing.
- A **link** is one QUIC connection between two hosts, and there is one per
  pair of hosts that trust each other, end to end whichever path carries
  it. Its handshake is pinned mutual TLS 1.3 with the keys exchanged at
  pairing; its control stream exchanges adjacency, addresses and link
  lifetime.
- A **stream** is one QUIC stream on the link. It carries no preface: it
  belongs to the host at the other end of its link.
- A **channel** is one HTTP/2 call connection inside a stream. The link's
  handshake, not its path or route, decides call authority.

A host's link to the relay is a link too, admitted by WebPKI TLS and a
token in `Hello` rather than a pin; it carries the relay's adjacency and
forwarding, and the links between hosts travel through it as packets the
relay cannot read.

## Chapter 0: Discovery

A listening profile advertises `_amux._udp` through DNS-SD, under an instance
named by its host id: the profiles of one machine share its name. Its SRV record
names the ephemeral or configured QUIC port; its TXT record carries `hid` (the
host id, hyphenated), `name` (the machine's name), `os` (its
platform, so a list can draw a machine nobody has paired yet as what it is)
and `scope` (the discovery scope). Resolving it produces a name, a platform and
socket-address dial hints. All of it is a claim, shown and never trusted. Browsing is a standing subscription: a goodbye or TTL expiry
removes a result, while a fresh resolution updates its addresses. On iOS the
app browses with `NWBrowser` and feeds the results in; `node` itself does
not run mDNS there.

The scope is the installation setting `discovery.scope`, empty by default,
matched exactly: a daemon lists only candidates whose scope equals its own.
Real machines leave it empty; a worktree's daemon and a test network each set
their own, so they never see a person's laptop or phone and never see each
other.

### What a device list offers

A candidate is what a person could pair with; whether it is worth their
attention is decided here, in the daemon, so every client shows the same mark
(`HostEntry.fresh`):

- A candidate nearby or on the account is new until the person looks at a
  device list, which a client reports with `DevicesSeen`. One only a paired
  host announces is listed and never new: the person did not bring it here.
- In an office, where more than three unpaired hosts are nearby, only those on
  the account are new. Ignored ones count towards the three, or ignoring one
  neighbor would make the next one news.
- A person can ignore a host (`SetIgnored`). It stays listed apart, around or
  not, so ignoring can be undone.

What was looked at or ignored is kept by host id in the store. Unpairing a host
leaves it looked at, since the person has just had it in front of them.

A paired host's entry carries when it was paired and when the two last had a
link of their own (`last_seen_ms`). Absent means never since pairing, which a
client words as not having connected yet rather than as offline. The time is
written when the first link to a host comes up and when the last one ends, so a
daemon killed with a link up leaves the moment that link came up.

Discovery is **never trust or presence**. An unpaired result is only a pairing
candidate, listed in the inventory as a host entry whose standing is
`Candidate`, carrying the addresses pairing will dial. A neighbor announcing an
unpaired host makes it a candidate the same way ([chapter 3](#chapter-3-presence)).
A result claiming a paired host's id is
only a dial hint; the pinned handshake must still present that host's key. A
paired host is online only after a link succeeds. Discovery is queried again
at startup, after the machine wakes (a monotonic gap of more than 30 seconds)
and when a direct link ends.

## Chapter 1: Profiles, identity and trust

A profile is one device on the wire. An installation may run several profiles,
but each has its own ML-DSA-65 keypair, random 128-bit `host_id`, trust store,
routing state and optional cloud link. A profile and its identity survive
restart. Binding or unbinding an account does not change them.

Trust is a public-key pin in a local store. Pairing adds pins, and so does an
[introduction](#introductions), which a person at a paired host asked for;
revocation, here or asked for at a paired host, removes one. Revocation closes the peer's links and their
streams immediately. Deleting a profile destroys its whole trust store.
Profiles never inherit another profile's pins, routes, asks or account.

A trusted peer carries its people's and agents' calls to this host's host
services, answered for this host's own agents, and its daemon asks for itself
on the peer service
([chapter 7](#chapter-7-the-front-door-and-the-amuxv1-services)).
Installation and profile lifecycle live on the installation front door;
a profile's trust, and asking and inviting other devices to pair, live on that
profile's own socket; the asks other devices make are watched and answered on
the front door, whichever profile they came to. Where the daemon is embedded, the app calls the same in
process. None of them is ever a peer call.

## Chapter 2: Pairing

### The exchange

Two hosts that trust nothing of each other yet run one exchange of four
messages, `PairMessage`, over `PairingService` on a link stream:

1. **Ask.** The host whose person pressed Pair sends its `PairingIdentity`
   (host id, public key, name, platform) and a commitment: the SHA-256 of 32
   random bytes it keeps to itself.
2. **Answer.** The other sends its own identity and 32 random bytes of its own.
3. **Reveal.** The asker sends the bytes it committed to.
4. **Accept**, from each side once its person said yes.

Both then derive one number and show it as six digits: SHA-256 over the ask,
the answer and the revealed bytes, modulo a million. The transcript is each
message's fields behind their lengths, not their encoding, so a field added
later does not change the number an older build shows. A host in the middle
must give the two sides different keys, so it must run two exchanges and make
both numbers match. It cannot: it has to send the second host's answer before
it sees what the first committed to, and has committed itself before it sees
the second's. That leaves one chance in a million for each ask a person looks
at. Nothing in the exchange is secret and nothing rests on a curve, so a
recording of it is worth nothing, to a quantum computer either.

A side stores the other's key only once its own person agreed and the other
said its person did, and syncs it to the drive before saying so. Either
person's no ends both. Each step has ten seconds, the people have two minutes,
and the person who said yes first waits for the other within them.

### Who may ask, and how often

A host takes an ask at any time, with nothing to open first, so the asks are
bounded instead:

- **From where.** An ask is taken from a private, link-local, loopback or
  Tailscale address, through the cloud relay (which joins one account's
  devices only) and through a paired host that forwards it. From any other
  address only a holder of an invitation is let in.
- **One at a time.** While an ask waits, another is refused as `BUSY`. After
  one that did not end in a pairing the host rests ten seconds; an ask then is
  refused as `RESTING` with how long is left, which the asker waits out once
  before it tells its person anything.
- **Not a phone.** A phone asks and is never asked.
- **Not an ignored host.** Its ask is refused as `DECLINED`, the same as a
  person's no, so being ignored is never given away.

Two people who press Pair on each other at once cross: the ask from the lower
host id stands and the other is refused as `CROSSED`, whose daemon then shows
the one that stands in its place. Pressing Pair on a host whose own ask
already waits here is a client's matter: it opens that ask.

Pairing never replaces a pinned key. Host ids are not secret (discovery
advertises them), so an ask that names a host this one already trusts under
another key is refused as `ALREADY_PAIRED`, with the sentence the person is
shown: `Already paired with <name>. Unpair it first.` SSH pairing refuses the
same way. A machine whose key changed is unpaired on the other side and paired
again.

### Invitations

An invitation is a QR code, or the link it holds, that pairs whoever has it
without a number: `https://<cloud>/p#<invitation>`, on the profile's cloud, or
amux.sh when it has none. The payload is bytes in URL-safe base64 with no
padding: a version byte, the host id (16 bytes), a 256-bit secret (32), the LAN
listener's port (2, big-endian; 0 with no listener), the host's name behind its
length, and then zero or more IPv4 addresses (4 bytes each), all at that port.
A link of another version, with a partial address, or with addresses at port 0
is refused. There is no cloud field: the link's origin is the cloud. The
payload is a fragment, so it never reaches the server: a phone with the app
opens the link in the app, and one without lands on the page, which sends it
to the store.

The exchange is the same four messages with a proof in the first two: an
HMAC-SHA-256 under the secret, over the ask in the ask and over both in the
answer. Each side checks the other's before it goes on, so neither needs a
number, and the inviting side, whose person agreed by showing the code, sends
its accept at once. Only the person who scanned is asked. An ask that proves
an invitation skips the queue and the rest, and is taken from any address
while the invitation stands.

`Invite` holds an invitation open for as long as its call does: letting go of
the stream closes it, so a code no screen shows opens nothing, and none
survives a restart. It is used up when the pairing is stored, not when it is
first tried. A reusable one, for a machine that pairs whoever comes, takes a
32-byte secret from its caller and stays the same across restarts.

For a listener on every interface, the addresses in the link are at most one
private home-network IPv4 address (RFC 1918; the one the default route leaves
by when it is one of them, else the first listed) and at most one Tailscale
address (100.64.0.0/10), and nothing else: no loopback, link-local or IPv6
address. A listener bound to one IPv4 address answers there alone and is named
at it, as a test network's hosts and a driven phone on loopback are. The home
address is for a network that blocks discovery's multicast, and the Tailscale
address travels in the code because Tailscale carries no multicast.

### Reaching the other host

`AskToPair` names a device on the list by its host id, or one address, or a
link. A device's found addresses are dialled first, then the link's, each with
a two-second QUIC dial, so a silent address does not prevent trying the next
one. After them, each neighbor announcing the other host is tried, paired
hosts before the cloud relay: a paired host forwards a pairing on any plan,
and the cloud relay only for a paid account, refusing a free one with
`PAYMENT_REQUIRED`, which the asker's person hears as `NEEDS_PRO`. A host that
answers a pairing forwarded by a paired host keeps no address for it: that
host announcing it is the route. When nothing answers the ask ends
`UNREACHABLE`, never `UNAVAILABLE`, which means this daemon is not answering.

A host that will not take an ask, or ends one, closes the stream with a status
whose details carry a `PairingError` naming its reason; the other side tells
refusals apart by that, never by the status message. `BAD_INVITATION` covers a
secret used, closed or never valid, and does not say which.

Each ask and invitation is a stream of news to the client that started it
(where it stands, the number to compare, who was paired), and letting go of
the stream withdraws it. `SubscribeAsks` on the front door gives every client
every ask made to any profile here, now and on each change, and `AnswerAsk`
answers one by its token, on either side: the first answer counts, and the ask
then leaves every client. A yes returns once the two are paired, or fails with
the `PairingError` saying why they are not.

### Introductions

A person pairing one device usually wants their others paired with it too, and
would otherwise walk to each. So the question that pairs two hosts also offers
the person's paired hosts by name (`PairOthers`), and a yes with `introduce`
pairs the new host with them as well. Trust is passed along only then: a host
tells another of a third because a person at it said so for that device, never
by itself.

The offer leaves out phones where the new device is a phone, since a phone
takes no calls and two of them could never meet. It is ticked unless the new
device is a computer that is not on the profile's account while the profile is
signed in, which may be somebody else's or from work. An invitation is shown
before anyone knows who scans it, so it offers computers only; a reusable one
introduces nobody.

A yes writes two rows for each of the others (`introductions`): tell the other
of the new host, and tell the new host of the other. Each is sent on the peer
service (`Introduce`, carrying the third host's identity and key) once a link to
whom it tells is up, now or after a restart days later. A host told stores the
key with who introduced it, and answers `STORED`, or `ALREADY_PAIRED`, or
`REFUSED` when its person ignores that host, when it holds another key for it,
when the host is another profile of its own machine, or when both are phones.
It is not asked again by its person: a paired host can already run anything
there, so the word adds nothing it could not have taken.

The two end up paired both ways or not at all. A row that was stored stays
until its other half is stored too; if that half is refused, or one of the two
is unpaired here first, the host that stored a key is told to forget it
(`UnpairPeer`), and one that held the key already, or whose person has paired
the two by hand since, keeps it. The one case left is
a host that stored a key and was then unpaired here: nothing is left to tell it
over.

Either half may arrive first. A host that knows the new one dials it and is
refused until the new one has been told, which reads as "not yet" and is
retried, because the two have never had a link
([chapter 3](#chapter-3-presence)).

Unpairing can be passed on the same way: `Unpair` with `others_too` has every
other paired host that could be paired with the device forget it
(`UnpairPeer`), each once it is linked. Rows are known by who is told and who
it is about, and a newer one replaces an older one, so unpairing a lost phone
everywhere and pairing it again ends with it paired. The word may arrive days
later, so it says when the person unpaired the device, and a host that has
paired with it since keeps it.

### The list a person's devices share

A phone can start a sandbox with every computer off only if it holds what the
sandbox needs, so a person's devices share a small list of names and values:
sign-ins, sandbox provider keys, files Git does not have, and what is known of each
sandbox and repository
([`shared_values.proto`](../proto/amux/v1/shared_values.proto)). The rule for
merging it is [`shared-values`](../crates/shared-values/README.md)'s: the
newest change to a name wins, and a deletion is kept.

While two devices are linked each follows the other's (`SyncShared`): it says
the stamp of every name it holds, is sent what is newer, and then every
change. Values are sent before deletions: a secret (`secret/<id>`, locked to
its person's own devices) is replaced by writing another and then deleting it,
so a device cut off between the two has both for a while, and never neither. The
list never passes through the profile's core or store, because a
report carries the core's inputs and a copy of the store.

**Who is given it.** A phone or a person's computer on the same account is. A
Linux server, and any device off the account, is asked about once, on the
device that would give it (`Trusted.yours` is unset until then, and
`ProfileAdminService.SetDeviceYours` is the answer); the answer is itself on the list
(`standing/<host id>`), so one answer does for all. A device that is given
nothing hears nothing: its call stays open and silent, and it is sent the list
if the answer changes. A Linux server signed in to no account has nobody at
it to ask, so it believes a paired device that follows its list; any other
device waits for its own person. A sandbox is never given the list, only the
few values it needs.

**Losing a device.** Unpairing one with `others_too`, when it was given the
list, also marks it removed there. Every other device unpairs it as it hears,
one it alone was paired with included, and no sandbox lists it as a device
that controls it. The answer names every secret the device had that has not
been replaced since: nothing takes back what it already holds. Pairing with it
again clears the mark.

**What a person puts in it** goes through `SandboxService`, each a call only a
person makes, but for signing in. That is `HostService.SignInProgram`, which
says what for: the host that is asked, or every sandbox. For sandboxes a client
asks its own device. A computer runs the vendor's own program in the `amux
internal sign-in` helper and gives what it is signed in with already; a phone
makes the same call to a sandbox, which keeps nothing and hands the sign-in to
the device that controls it, and to nobody else. For the host itself nothing is
shared: the vendor's program signs in there and keeps what it gets, while the
page opens on the device in the person's hand. That device may be a phone that
closes its links to show the page, so the sign-in belongs to the host for half
an hour, and a call that asks for the same program goes on with it. Each
step is a card: a page to open, a code to type there, or a box to paste into.
What may be kept of each sign-in, and why no more, is in
[`sign-ins`](../crates/sign-ins/README.md). `ConnectSandboxProvider` takes a
key pasted from the provider's own page and asks the provider whose it is
before keeping it. `FindFiles` names the files a checkout has that Git ignores
and the project needs, by [the rule new worktrees go
by](WORKSPACES.md#ready-to-work-in), each with why it starts unpicked if it
does, so that no app keeps a list of names. `FindFile` looks at any other the
person names, and `ShareFiles` reads those they picked. What a person writes
themselves goes through `SaveSharedFile`, with `ReadSharedFile` and
`ForgetSharedFile` beside it: a repository's file, the one text they tell every
agent (`instructions`), or a file of a skill (`skill/<name>//<path>`). All
three are the same value, a `SharedFile`, and `SubscribeSandboxes` tells of
each without what is in it. `FindPersonal` reads the instructions and skills the
agents on the device itself have, and `ImportPersonal` copies those the person
picked. The lines an agent adds to a file travel with what it proposes
(`SetUpProposal.adds`) between the person's own devices; a client is told their
names (`SandboxStatus.proposal_adds`).

**The secrets a person saves for their agents** (`secret/<id>`) go through
`SecretService`, which only a person at the device they are attached to
reaches. The key of each is locked to a vault: a key pair whose public half is
its name, and whose private half an app guards on each device that was let in,
in that device's own way. The client locks a key before the daemon is given it
([`secret-lock`](../crates/secret-lock/README.md)), so no daemon ever holds a
key, or the half that opens one. Its name and its websites, which say where the key may go, are locked with the
key: saving another in place of a secret deletes the first, and an id is used
once. Its description lies beside the lock, so any of the person's devices can
change that alone.

An app that can guard a vault keeps `GuardVaults` open and says which it
guards. Letting another device in is one call to it, `HostService.TakeVaults`,
while amux is open on both:

1. The app there makes a key pair for this once and answers with its public
   half.
2. The person says yes on the device that opens the vaults, and its app seals
   the private half of each to that key, bound to both devices' ids.
3. The app there opens them, guards them and says so. Only then is it done; cut
   off before, a device keeps the copies it had.

Both daemons carry this and can read none of it. It is refused to an agent,
and to a paired device that is not one of the person's own.

`SharedDevice.guards` says on the list who opens what, and is believed
([what one's own devices trust each other with](SECRETS.md#what-ones-own-devices-trust-each-other-with)). A device
that can guard a vault saves to the first it opens. One that can't saves to the
one most devices open, and between equals to the smaller name, so that all of
them choose the same. A link says only whether amux is open there to be let in
(an arm of `SyncShared`'s answers, and no value on the list), which is so for as
long as that call is open.

**What a sandbox is given of it** is decided in one place,
`node::shared::sandboxes::sandbox_values`: the devices that control it, the
sign-ins, the files shared for its own repository, and what its agent may ask
to use a secret by. That last is a value of its own for each secret
(`listed-secret/<id>`): the name, the description and the websites, never the
vault or the locked key, and it goes when the secret does. Never a provider
key: an agent can read all its sandbox holds.

**How a repository is set up** is on it too: what agents proposed
(`set-up-proposal/<sandbox>`), what its person answered
(`set-up-answered/<sandbox>`), since when new sandboxes start ready because of it
(`set-up-ready/<sandbox>`), the script a person said yes to
(`set-up-script/<address>`) and those they said no to
(`set-up-no/<address>//<hash>`, or `//<path>//<setting>` for what an agent
added to a file), and the copy made with it at each provider,
with how far the next one there is (`set-up/<address>//<provider>`). Each is a value of its own,
so an answer on one device and progress on another never write over each other.
An agent proposes with `ProposeSetUp`, which its sandbox says of itself
(`SandboxState.proposal`), and `AnswerSetUp` is the person's answer, by the
proposal's number. `BuildCleanCopy` has a copy made that begins as a new
machine does. A clean machine says what came of the script
(`SandboxState.outcome`), and the device that made it has the agent told of a
failure with `SandboxControlService.TellSetUp`. See
[sandboxes](SANDBOXES.md#how-a-repository-is-set-up).

### Over SSH

`AddOverSsh` adds a machine nobody is at: one SSH session installs amux where
it is missing, starts it, pairs the two and signs the machine in, and the SSH
login is the proof in place of a number. `ListSshMachines` is what a person
chooses from: the names in the SSH config and the devices on the Tailscale
network, merged, without code hosts, phones, other people's devices and
machines already paired. Reading the list contacts none of them, so being on
it says nothing about whether SSH works.

The near daemon runs `ssh` with a short `sh` script that runs the public
installer if amux is missing and then becomes `amux internal ssh-add`. The
installer's own output goes to the error stream, so the far end's standard
streams carry only the exchange (`SshReady`, `SshAdopt`, an `SshStep` for
each stage, and an `SshNext` asking for each stage after the first, in
`pairing_service.proto`, each behind its length):

1. The far end starts amux, with the PATH of the person's login shell. The
   PATH an SSH command is given is bare, and amux keeps the one it was started
   with, so its agents would not find `claude` or `codex` otherwise.
2. `SshReady` says who it is, its addresses, whether it was installed just
   now and the account it is signed in to, if any.
3. `SshAdopt` answers with the near device's identity and addresses, what to
   call the machine, whether to start at boot and, when the machine is signed
   in to nothing, the same short-lived ticket a paired device's offer of its
   account uses. It is asked for after `SshReady`, so it is fresh.
4. The far end trusts the near device first and says so, and the near device
   then trusts it, so a session cut short never leaves a device trusting one
   that does not know it.

Both ends keep the other's addresses and dial those. A link over SSH never
asks a question, so a machine that took a typed password to add could not be
reached through SSH afterwards; SSH stays as a route where it works without
asking. A name is used only where amux was never set up: a machine that has
peers or a name of its own keeps it, as one signed in keeps its account.

What `ssh` asks (a password, a passphrase, whether a host key is right)
reaches the person through `ssh`'s own hook: it runs `amux internal ssh-ask`
to ask, which hands the text to the daemon and waits for the reply. The reply
goes to `ssh` and is kept nowhere. The hook is a shell script, which the `ssh`
on Windows can't run, so a Windows machine adds only those its `ssh` reaches
without asking.

An amux too old to have the command exits at once, which the near end reports
as `TOO_OLD`. Letting go of the call stops after the stage under way: the far
end does no stage it was not asked for with an `SshNext`, so it is never left
trusting a device that stopped. Every stage is safe to run again.

## Chapter 3: Presence

Presence comes from the link control protocol. `Hello` and `HelloAck` each
carry the sender's current adjacent-neighbor snapshot. Later `NeighborUp` and
`NeighborDown` messages are deltas from that snapshot. A cloud relay scopes
these claims to one account; a direct or self-hosted link scopes them to that
adjacent peer.

A route is a derivation, not an independent assertion: a host is reachable
through a relay when that relay says it has an adjacent link to the host. This
makes an untrusted host a pairing candidate, but does not grant authority or
make a discovery result online. A trusted host stays in the inventory whatever
its presence, and only untrusting it removes it.

The cloud relay and a paired daemon announce the same way and forward the
same way; they differ only in how they admit a link (a token with a plan, or a
pinned key) and so in whether a plan decides what they carry. Every untrusted
host a neighbor announces is a candidate whose entry lists those neighbors in
`announced_by`, paired hosts first, so a client can say how pairing would reach
it: nearby, through a paired host on any plan, or only through the cloud relay,
which needs a paid account. Whether an announcer is the cloud relay comes from
how this host admitted the link, not from the capabilities the neighbor
claimed. A cloud relay a neighbor names is never a candidate, and nor is a
phone, which asks to pair and is never asked. Announcements go
one hop: a neighbor lists only the hosts it holds links to.

A trusted host's presence follows from the links up to it, decided in one
place, the daemon core's presence state (`crates/daemon-core/src/presence.rs`):

- **Online:** a link of the host's own is up, whether its packets go on the
  network, over SSH or through a forwarder end to end. The kind of path that
  link takes is the one the host entry's `online` reach names.
- **Away:** no such link is up, the relay last refused to forward to the host
  with `PAYMENT_REQUIRED`, because the account's free plan carries no
  connection between hosts, and nothing else is still being tried. Upgrading
  reaches the host; nothing else reads away. The relay refuses within a round
  trip, long before a dial on the local network, over SSH or through a paired
  host has ended, so while an attempt to the host is out the refusal says
  nothing yet: the host reads offline until that attempt ends without a link,
  and online if one comes up. Once a host reads away it goes on reading away
  through every retry after, without a gap, until the refusal stops being the
  relay's last word: a link of the host's own comes up, the relay says it
  holds no link to the host, or the relay no longer claims it. A paired host
  refusing to forward says nothing of what the relay carries. A client may
  therefore offer the subscription the moment a host reads away and withdraw
  it the moment it stops; no client needs to wait out a refusal of its own.
- **Offline:** everything else. A host that said it no longer trusts this one
  is offline, with `revoked` set on its entry, if the two have linked since
  they were paired. Before that its refusal means it has not been told of this
  one yet, and it is dialled again on the usual schedule.

A host with no link of its own that a relay or a paired daemon claims to reach
is dialled through it: when the claim comes up, when the host's own last link
goes while the claim is listed, and, for a host refused for the plan, when the
account's plan changes. The dialler keeps trying, one second after a failure
and doubling to thirty seconds between tries, until a link of the host's own
is up or no host claims it. A host this profile does not trust, or one that
said it no longer trusts this one, is not dialled.

Each `Host` in a handshake or neighbor message carries the host's name, its
build version, its `HostCapabilities` (whether it serves as a cloud relay),
whether it is signed in to an account, and `platform`, the operating
system it was built for: macOS, Linux, Windows or iOS. A host that announces
none (`PLATFORM_UNSPECIFIED`) is shown as unknown rather than as a guess. Nothing
routes or authorizes on these fields; they exist so a client can tell one
device from another and say why a host is out of reach.

A host that wants notifications says so on its own `HostEntry` in the inventory
it serves, with the public key they are sealed to. That is not on `Host`, which
neighbors repeat: this stream carries only the serving host's entry, on a link
its pin authenticated, so a key reaches exactly the hosts paired with it. A
daemon keeps the key with its trust in the host, because a phone closes its links
as it sleeps, which is when a push is due. Unpairing forgets it.

## Chapter 4: Routing and failover

Routing has two rules:

1. **Advertise only adjacency.** A node tells its neighbors only about hosts
   to which it has a direct live link. It never repeats a neighbor learned from
   someone else.
2. **Forward only to adjacency.** A relay, or a daemon forwarding for its
   paired hosts, forwards a packet only when it has a live link to the host
   the packet's header names, and only between the pairs its core installs.

A route is therefore direct or via one adjacent forwarder. Either way the two
hosts hold one link of their own, pinned at pairing: through a forwarder its
packets travel behind a header naming the other end, and the forwarder reads
nothing else of them. A link through a forwarder lists no neighbors of its
own, so forwarding never takes a second hop. Non-recursive
forwarding makes routes loop-free and limits them to one relay without route
lists, hop counts or split horizon. Presence follows from the first rule; it
is not a separate wire claim. Direct routes win over relayed routes. Route
changes are make-then-break for later calls; existing channels stay attached
to their original link until that link or channel ends.

The routes are listed by the daemon core from the links it is told of
(`crates/daemon-core/src/links.rs`): a host's own links newest first, since a
second link to a peer is a crossed dial whose newer link both sides keep, then
each neighbor whose link claims the host. The adjacency discipline on the wire,
which link of a crossed dial stays and what each link is told of its
neighbors, is the forwarding core's (`crates/relay-core`), which every host's
link registry steps. What each host said of itself and which hosts said they
no longer trust this one are the daemon core's too (`crates/daemon-core/src/catalogue.rs`),
and so is the host set the inventory carries
(`crates/daemon-core/src/host_set.rs`).

A link that displaces others, a crossed dial's winner or a link from a peer's
later life, takes their place in the registry at once, but the links it
displaced are asked to close only once the core has heard the new link come
up (`Displaced` in `crates/link-layer/src/routing/link_registry.rs`). The core
thus never reads the peer as unlinked between the two; if it did, it would
dial the peer at once, and that dial would cross the link just accepted. On a
phone's resumed relaunch, a host whose dial won that crossing displaced the
phone's own link and the catch-up its first flight carried, costing a round
trip. Teaching the core to ignore a displaced link's going instead was
rejected: it still reads the host as offline for that moment, and calls in
that gap find no link.

## Chapter 5: Carriers, links, streams and channels

### Carriers

Every link is one QUIC connection (`QuicCarrier`,
`crates/link-layer/src/link/quic.rs`): one control stream, open and accept for
additional streams, finish and typed reset, and link close.

| Link | Paths it may take | Link admission |
| --- | --- | --- |
| Between two paired hosts | direct, punched, through the relay over UDP or TCP, through a paired daemon, SSH | pinned mutual TLS, ALPN `amux/1` |
| A host's link to the relay | UDP, or framed inside TLS over TCP | WebPKI certificate, then the `Hello` token |

Device QUIC permits only bidirectional application streams, at most 64
concurrently. Every endpoint uses 1,200-byte datagrams with path MTU
discovery off, so a packet fits every path, the forwarding header included,
and no endpoint offers to grease QUIC's fixed bit. The keepalive and
idle timeout are 20 and 60 seconds on iOS, 10 and 30 seconds elsewhere, so a
desktop notices a link that died silently within about forty seconds (the
shorter timeout of a link's two ends applies).

Presence says whether a link to a host is up, so a link that cannot carry
calls must not stay up until that timeout. A call whose stream will not open on
a link that claims to be up, or that finds no channel within its patience,
closes the link at once; the host reads as the links that remain say, and
redialling and discovery bring the link back as they do any lost link. The
call then tries one other route the core lists, if any. A call refused while
the link is fine, by the far host or by a forwarder, closes nothing and says
nothing of the host. A link that comes back and still carries no call reads
online until its next call fails, and the redial backoff paces any repeat. A
client releases what it held for the host when it reads online again.

An SSH link reaches the far daemon through `amux internal ssh-link`, a hidden command the
SSH session runs, which joins its stdio to the profile's `link.sock`. At both
ends the stream is a path of the profile's own socket, below, so the link is
like any other: it moves to the local network once that reaches the peer, and
a paired host is reached through it. The QUIC handshake pins both hosts' keys
as a direct one does. What arrives on `link.sock` is a paired host's link or
nothing: it never reaches pairing, even while a code is on show, since a
program that can open the socket is not thereby one that may ask to pair.

A sandbox on a person's own computer links to that computer the same way, over a
line inside the computer ([Sandboxes on your own computer](SANDBOX_COMPUTERS.md#the-line-to-the-computers-amux)).
The sandbox dials, as nothing can dial it, and goes on trying while only the
relay links the two. The socket can't tell the line from an SSH session, so
which it is follows from who the peer proved to be: a link between a sandbox
and the computer it runs on reads as local.

How much a link may have on its way is each end's own choice, and no part of
the wire. Both use Copa (`crates/link-layer/src/link/congestion.rs`), which reads the
queue its packets build at the slowest hop from the round trip and keeps it a
few packets long, so a chat on the link does not wait behind an upload on it,
and a packet lost to a poor radio does not slow it. Cubic, QUIC's usual
choice, fills that queue before it slows. The socket tells the control when
the link's packets move to another path, or the network under it changes, so
the new path is not judged by the old one's round trip.

### The link socket and its paths

Every link of a profile, over UDP or a byte stream, is on its one socket. The
socket is UDP, bound to `[::]` dual-stack (`0.0.0.0` where the
OS has no IPv6) on the port it had last (`crates/link-layer/src/link/socket.rs`). quinn
never sees the network: it sends to a stand-in address, one per peer in the
unique-local prefix `fd61:6d75:7800::/48`, and the socket puts each packet on
the path carrying that peer's link. Arrivals are mapped back to the peer's
stand-in whichever path brought them, so a path change is invisible to quinn
and to every stream on the link. A send or receive error on the socket is a
lost packet, never a dead link.

Where the system can (Linux), one send holds several packets for a peer and
one receive several from an address, each still a datagram on the wire behind
its own header. A forwarder rewrites the headers of a run for one host where
they lie and sends it on whole. One receive may hold several peers' packets,
since a forwarder delivers them all from its own address; quinn is given each
peer's separately and in order.

The socket tells its own datagrams from QUIC by the fixed bit, which QUIC sets
in every packet's first byte; ours clear it and name their kind there:

| Kind | Datagram | Meaning |
| --- | --- | --- |
| QUIC | fixed bit set | a link's packet, for this host |
| `0x00` Forwarded | kind, the destination's 16-byte host id, a QUIC packet | to a forwarder: send this to that host |
| `0x01` Probe | kind, the sender's host id, an 8-byte nonce | does this path reach you? |
| `0x02` Probe answer | kind, the answerer's host id, the nonce | it does |
| `0x03` Delivered | kind, the sender's host id, a QUIC packet | from a forwarder: this came from that host |
| `0x04` Sent | kind, the sender's host id, a QUIC packet | straight from that host |

A daemon sends every QUIC packet bound straight for another host's address as
Sent, naming itself, so the receiver knows whose it is from the first packet,
whichever of the sender's addresses it left from and whichever path it took:
quinn hears every packet of a connection at the one stand-in it knows the host
by, a first flight's copies arriving on several paths included, and a host
whose NAT gives it a new port is followed there by its packets (a connection's
own packet from a new address moves the host's packets to it; a handshake's do
not, since a first flight leaves from every address at once). Raw QUIC is left
to the relay, which names its peers by the account their link signed in to and
reads a Sent packet as any packet from its address, and to whoever has no host
to name yet (a pairing's first contact).

An Initial from a connection the socket has not seen begin (it reads the
sender's connection id, which every Initial and Handshake packet of one side
carries) is answered on the path it came on, even while the host's packets go
elsewhere for its last link, and its handshake is answered on every path its
Initials arrive on: a first flight goes out on every path at once, and a path
that brings the host's packets may not take this host's back. The path machine
hears that the connection began and probes its paths afresh. A later Initial
of the same connection (a copy on a slower path, a retransmission, the rest of
a first message too long for one packet) moves nothing, and nor does one that
answers this host's own dial: a host's last run, refusing the dial at an
address it has left, says nothing of where the host dialled in from.

A byte-stream path carries the same datagrams, each behind a two-byte
big-endian length, so a frame holds at most 65,535 bytes. Each path gathers
its frames into 64 KiB writes and reads its stream 64 KiB at a time. A stream
that ends takes the link with it, unless the link has moved to another path.

Which path carries a link is the path machine's decision, one per peer of the
profile (`crates/path-core`, driven by `crates/link-layer/src/link/paths.rs`). Its
candidates are the addresses discovery finds, the addresses the peer lists
(below), the last address that worked, the address the relay observed the peer
at, and every forwarding link that reaches the peer. While the link is up the
machine probes each candidate every five seconds, the one carrying the link
too however busy it is: packets arriving on a path say the peer reaches this
host there, not that this host reaches the peer. A probe unanswered within
two seconds is sent again at once, and a second miss in a row marks the path
failed, so one lost probe moves nothing. The path carrying the link need not
wait for its next probe: when what the link sends on it has gone unanswered
for half a second, with nothing arriving on it either, the socket says so and
the machine probes it at once, twice if need be, half a second each (longer on
a path whose round trips are). So a link whose path dies while it is in use is
on another within three seconds. Only an answered probe lets a path
carry the link, whose packets arriving on another path only prompt a probe
there. Among working paths, one of the peer's addresses beats a byte stream,
which beats a forwarder, then the lowest round trip, then IPv6 over IPv4. The
link moves off a working path only to a better kind, as soon as one answers;
a path that stops working is left at once. Since a better path is left only
after two missed probes, two paths cannot trade the link back and forth faster
than those take. While the
link is direct the relay's path keeps being probed, so it is ready the moment
the direct one fails. An address that falls silent is kept and probed until
the peer stops listing it, so a link returns to it after an outage of any
length. A move to a path of another kind is told to the daemon core, which
reads the host by its new route kind.

When the host's network changes (the phone's path monitor reports it, a
desktop daemon reads its interface addresses every two seconds) the profile
binds its socket afresh on its port, lists its addresses again and tells
every path machine, which probes its paths again; the link stays on whatever
still answers, the relay's path if nothing else, and moves back when a
better path answers. On Windows the addresses read are only those of
adapters that are up, and none of a tunnel (Teredo, 6to4, IP-HTTPS), of a
Hyper-V switch with no gateway (WSL's, the Default Switch), at 169.254, or
an IPv6 temporary address beside a stable one, so the temporary address's
daily replacement is no network change (`node::platform::interface_ips`).

The profile's socket is its port's alone (`SO_EXCLUSIVEADDRUSE` on
Windows, where a socket asking to share a port could otherwise bind it
too), and an ICMP unreachable a send brings back is no receive error
(`SIO_UDP_CONNRESET` off on Windows, which otherwise reports it on the next
receive). On Windows, devices nearby reach the socket only through a
firewall rule; `amux setup firewall` adds it, and `amux status` says
whether there is one (`node::firewall`).

**Punching** is for paid accounts. A host on a paid account learns from the
relay the public address its packets arrive from (`observed_addr`,
`ObservedAddress`) and passes it to its peers with its addresses; a peer's
probes to it open the routers on both sides when they allow it, and the
link goes direct across networks. A host on a free account is told no
observed address and never probes one. When the account lapses, the link
stays on the punched path carrying it for as long as that path answers;
every other punched path is dropped, and so is that one once the link is
off it (an address the peer also lists stays, as a direct path). After a
lapse no new path is punched until the account pays again. amux never asks
a router for a port mapping.

### Launch: tickets, tokens and early calls

A launch costs one round trip to a host this profile has linked to before.

**Tickets.** Every listener issues a TLS 1.3 session ticket at each handshake
from a store kept across restarts (`crates/link-layer/src/link/resumption.rs`): a
profile's in `profiles/<id>/tickets`, the relay's beside its certificate.
Each ticket is single-use, honoured for seven days, and sealed under a key
replaced daily. A client keeps the tickets it is given on disk too, per peer
and pinned key under `profiles/<id>/client-tickets/` (the relay's per relay
name). A dial presents the newest it has not presented yet. One presented is
kept until the peer gives a new one, and presented again when nothing else is
left, since a host that is asleep, or no longer at the address dialled, never
saw it; one the host has seen before costs nothing over a dial with none. A
ticket from a key the profile no longer pins is never offered, and a host
that makes itself a new device key drops every ticket the old one left. The
listener sends a link's tickets once the client's Finished reaches it: two
round trips into a resumed link, one after its early calls are answered. A
link that ends sooner, because the process does or because two hosts dialled
each other at once and kept the other's link, has spent a ticket and brings
none, so a host gives two at each handshake. The relay gives one. Client
tickets are written and read through a patched rustls
([architecture](ARCHITECTURE.md#the-rustls-patch)).

**Tokens.** A listener with more than half its handshakes free takes a dial
from any address at once. A busier one first asks an address it does not know
to prove itself with a QUIC Retry, a round trip. A listener gives each client
two address-validation tokens that skip it, which the client keeps beside its
tickets and by the same rule (`client-tokens/`). A token is good from the
address it was given to, so it is no help to a phone that changed networks;
taking the dial at once is. The profile
keeps its relay token across launches and renews it hourly (see
[the cloud](CLOUD.md)), so a launch does not wait on the account service.

**The first flight.** At launch the profile dials every remembered host at
once, on every candidate path: the addresses it knows, the forwarders a
route names and, for a host on the account, the relay, including a relay
connection that comes up later or is not admitted yet. The socket sends the
link's opening packets on all of them until a packet from the host arrives
on one, which then carries the link; a path that joins late is sent the
first flight's packets again. The dial resumes with the host's ticket, so
the `Hello` and the calls the profile's core makes of a host as it begins
following it go as 0-RTT data, and their answers wait until the core makes
those calls. A dial with no ticket, or one whose resumed handshake has not
finished, gives up after two seconds.

**The early-call rule.** Only reads go in 0-RTT data, because the far end may
see early data more than once. The channel pool writes early only calls of
one type (`EarlyCall` in `crates/link-layer/src/link/channels.rs`): the peer
service's two follows, `FollowAgents` and `FollowSession`, which read and
change nothing. A send, a stop or a pairing call has no constructor there, so
it cannot be early data, and a call carried for a client rides only a link
whose handshake has finished.
If the far end refuses the early data (it lost the ticket, or the ticket was
spent), the dialler opens the same streams again in the same order, control
first, and writes the same calls as ordinary data once the handshake
completes.

**Through the relay.** The relay reads a host's `Hello` as it arrives, before
that link's handshake finishes, and lets go on the packets for other hosts it
held behind it. A launch through the relay therefore waits one round trip to
the far host, and none for the relay's own link.

**Where a dial has no early data.** The first to a host, and the first after
a week apart. A link over SSH does a full handshake: its bytes wait on ssh
signing in and starting the far end, several round trips, before the one a
ticket would save. A relay reached over TCP carries the `Hello` as early data
inside TCP's and TLS's own two round trips. Pairing sends none, as neither
side knows the other yet.

**The resumed identity.** A resumed handshake presents no certificate: the
ticket names the key the host proved when it was issued. The listener holds
the link's early streams until its daemon core has decided that key is still
the one pinned for the host the `Hello` names; a host whose pin was removed
is refused with the revocation close (`USER_REVOKED`) before any early call
is served, and the dialler reads it as the revocation.

### Link control

The connector opens the first bidirectional stream as control. Each control
message is protobuf encoded after a big-endian `u32` byte length and is bounded
by `MESSAGE_SIZE_LIMIT` (16 MiB), save the first in each direction, the `Hello`
or the `HelloAck`, which is read before anything has checked its sender and is
bounded by `HELLO_SIZE_LIMIT` (64 KiB). Every host a handshake or a
`NeighborUp` describes has a non-nil id, a host name and a version of at most
64 bytes, or the link is closed as a protocol error. A host
name is printable text of 1 to 64 characters, trimmed, with no control
characters (C0, C1, DEL) and no invisible formatting ones (Unicode's category
Cf, such as bidirectional overrides and zero-width characters); pairing and
local discovery refuse any other name, and a configured `host_name` is held to
the same rule, while a name taken from the system or a phone is cut and cleaned
to one. The complete control vocabulary is:

- `Hello`: this host, the current neighbor
  snapshot, the sender's runtime instance id, every interface address the
  sender can be reached at with its listener's port (`addrs`, as `host:port`,
  never loopback or link-local), the address the relay last told it its
  packets come from (`public_addr`, only a paid host has one), and an
  authentication token only for a cloud link. A host lists no addresses on its
  link to the relay.
- `HelloAck`: the acceptor's own `Hello` (no token), and nothing else: an
  acceptor that refuses sends `LinkClose` instead. A relay accepting a paid
  host also fills that `Hello`'s `observed_addr`, the address it saw that
  host's packets come from.
- `NeighborUp` and `NeighborDown`: adjacency deltas after the handshake.
- `Addresses`: the sender's whole new address list and public address,
  replacing the ones its `Hello` or an earlier `Addresses` carried; sent
  whenever either changes.
- `ObservedAddress`: a relay telling a paid host that the address its packets
  come from has changed. The relay looks every two seconds; a free host and a
  host linked over TCP are never told one.
- `ForwardRefused`: a forwarder could not deliver packets naming `dst`, with
  one `ForwardRefusal` reason: `NO_ROUTE`, `PAYMENT_REQUIRED` or
  `RATE_LIMITED`. The packets themselves are dropped.
- `Reauth`: a fire-and-forget replacement token for a cloud link.
- `RefreshCredential`: a relay asking a link on the free plan for a fresh
  token, because another link of the same account has just presented a paid
  one. The host fetches one and sends it as `Reauth`, as its own refresh
  would; nothing else answers it.
- `SignInOfferMade`, `SignInOfferAnswer` and `SignInTicket`: one-tap sign-in
  between paired hosts, only ever on a link between the two. A signed-in host
  whose person offered a peer its account (`ProfileAdminService.OfferSignIn`)
  keeps that offer in memory until the peer dismisses it, a link from the
  peer says it is signed in, or the peer is unpaired, and sends `SignInOfferMade` (the account's email and name, and
  the account service it is at) on each link to the peer whose handshake says
  the peer is signed out (`Host.account_signed_in`). The peer shows it to its
  clients (`SubscribeSignInOffers`) while it is signed out; its person answers
  with `AnswerSignInOffer`, which sends `SignInOfferAnswer`. Declining ends the
  offer; a peer that declined answers any later offer from that host, such as
  one that crossed its answer on a fresh link, by declining again rather than
  showing it, until it restarts. Accepting makes the offerer ask the account service for a one-time
  ticket bound to the peer's host id (`POST /api/auth/tickets`) and answer
  `SignInTicket` with it, or with the status of why it could not; the peer
  redeems the ticket at once under its own sign-in client and binds the
  profile the offer reached. Accepting ends nothing by itself: the offer
  stands on both hosts until the peer is signed in, so an acceptance that
  failed anywhere (the account service, the link, the redemption) can be made
  again. An acceptance with no offer standing is answered with
  `FAILED_PRECONDITION`, and the peer drops that offer.
- `LinkClose`: an immediate close with a reason and optional error.

After the handshake a receiver ignores a control message it does not know,
and the link carries on: a later version may add one only when a host that
predates it loses nothing by ignoring it, and the two ends need not update
together. A neighbor outside this build's limits is logged and skipped, in a
`Hello` or a `NeighborUp`, since a later build may widen them; a host's own
`Hello` is held to them. A second `Hello` or `HelloAck`, or a frame that does not decode,
closes the link as a protocol error. Before the handshake is done, anything but
the `Hello` or `HelloAck` expected is a protocol error.

A host keeps what each trusted peer listed, tagged by where it came from:
listed over a direct link, over a forwarded one, or the peer's public address,
which only the relay's observation gave. The profile's store keeps the list
beside the address the peer last answered at.

A runtime instance id is 16 random bytes a host's runtime draws when it
starts and keeps until it stops; it is not an agent's incarnation, which
counts that agent's process runs. A process that is killed or crashes closes
nothing, so its peers keep its direct links until QUIC's idle timeout. When
two direct links to the same host are live, the runtime instance ids decide
which stays:

- A link from a different runtime instance than the one already held means the
  host restarted. The held link is dead, and the later link takes its place
  whichever direction either was dialled in.
- Two links from the same runtime instance are a crossed dial. Both peers keep the
  link dialled by the lower host id and refuse the other. A second link in the
  same direction is refused too.

While a paired peer has no direct link, a host keeps dialling it: at the
addresses discovery lists for it and at the last direct address that worked,
waiting a second after a failed dial and doubling the wait each time up to
thirty seconds, whether or not discovery finds it, so peers paired by address
across a network discovery cannot see come back on their own. Each side has an
address to dial: the dialler stores the one it reached, and the side that
answered a pairing stores the address the dialler was seen at, since a host
dials from the same QUIC endpoint it listens on. A dialler whose direct link
closes within a second of coming up waits out that second before dialling
again, so a refused link is not redialled in a loop.

No version number crosses a link: protobuf carries compatibility, and builds
of different versions speak to each other. A later relay can refuse a build
too old for it, by its `Host.version`, closing with `VERSION_MISMATCH`, which
the dialler reads as the error reason `VERSION_MISMATCH`; clients show that
host as "the other machine needs updating", never as a silent absence. A
method a host does not have reads as "that device needs updating to do this".
A failed or expired cloud token closes
the link with `AUTH_EXPIRED`. Reauthentication is not acknowledged; success is
silence and failure is a close.

### Streams

A stream after the control stream carries no preface: it belongs to the
host at the other end of its link, whom the link's handshake authenticated,
and no stream on a link reaches any other host. There is no source,
destination, stream id, payload, data message or close message in the
control vocabulary. Graceful stream finish is close; a reset abandons the
stream. A forwarder that will not carry a pair says so on the sender's link
with `ForwardRefused` (chapter 6), not on a stream.

### Channel authority and classes

The link is the authority for every call on it. Its QUIC handshake is
mutual TLS 1.3: the acceptor reads the live trust store and the dialler pins
the key paired for the host it dialled. That is the same handshake on every
route, the same network, SSH or through a forwarder, so a channel's stream
carries no handshake of its own and its first bytes leave at once. A host
presenting no certificate is admitted for pairing only, on any route, when the
address it comes from may ask ([chapter 2](#chapter-2-pairing)); through the relay that is the same exchange as
on the same network.

A host that revoked another closes any link it held with `USER_REVOKED`,
and refuses the revoked host's certificate in every later handshake with
TLS's `certificate_revoked` alert. Only a host that pins this one presents
its certificate, so the revoked host reads either as the revocation, on any
route: one whose links were down when it was revoked learns it at its next
dial. It records the revocation, closes its other links to the host, lists
the host as revoked and offline, and fails the call as `UNAUTHENTICATED`
("the host no longer trusts this machine").

The channel pool (`crates/link-layer/src/link/channels.rs`) selects a live link by
peer and route, dialling one through the forwarder when the route is a
forwarder's and none is up, opens a stream, and gives it to tonic as one
HTTP/2 channel. A channel's calls name the peer's id as their authority, as a
call carried there for a client does, so a capture reads the same at both
ends; nothing on a link routes on it. It has three channel classes:

- `Calls`: one cached channel per peer and route. `FollowAgents`, the peer
  service's one-shot calls (`FetchItems`, `FetchMessages`, `FetchBlob`, `DeliverReport`) and
  every call carried for a client ride it. A cached channel whose connection
  ended is dropped, and the next call opens a fresh stream.
- `Session`: one cached channel per peer and route for the replica agents'
  `FollowSession` streams, so they neither wait behind nor hold up the host's
  calls, and a host with many agents costs one stream, not one per agent.
- `Tunnels`: one cached channel per peer and route for the tunnels
  experiment's calls, one call per TCP connection a person opens to the
  peer's loopback ([tunnels](TUNNELS.md)), opened on the first and shared by
  every one after it. Its stream's QUIC send priority is below the others',
  so bulk bytes give way to calls and chat when the link is busy: the opener
  lowers it as it opens the stream, and the acceptor, which cannot tell
  classes apart, when the tunnels service answers a call on it (the link
  dispatcher hands every link connection a `LowerPriority` handle in its
  connect info). Its HTTP/2 windows are 1 GiB for the connection and 1 MiB
  per stream, so a connection whose reader stopped holds back only itself
  rather than filling the window every connection on the channel shares. A
  link's server cannot tell classes apart either and serves every link
  stream with those windows, which costs the other classes nothing.

Separate streams give separate flow control, so a long subscription does not
queue behind calls at the amux layer. Channel payloads are bounded by
`CHANNEL_MESSAGE_SIZE_LIMIT` (65 MiB): the largest attachment,
`ATTACHMENT_SIZE_LIMIT` (64 MiB), with room for the `PutBlobRequest` framing
around it.

A link allows 64 bidirectional streams (`quic_transport_base` in
`crates/link-layer/src/identity.rs`), and the three classes use three. A call that
finds no channel to a host within 10 s (`REACH_PATIENCE` in
`crates/node/src/reach.rs`) closes the host's links it had to use and
redials: on a link that looks up but has gone silent, as one does just after
a laptop sleeps or a phone wakes, that is noticed in 10 s rather than at the
idle timeout (40 s on a desktop, 80 s on the phone). It is right only because
opening a stream on a live link never waits. A class that opens a channel per
call, as tunnels would if each connection had a stream of its own, must keep
its streams within a budget below the link's limit and refuse a call past it
as too busy; a wait for a free stream counted against `REACH_PATIENCE` would
read a busy host as gone and close every link to it, ending every call on
them. Tunnels share one stream for that reason: under 2% loss and 50 ms of
delay, a small request beside a bulk transfer on the shared channel took
229 ms against 212 ms alone, so a stream each would buy nothing.

### Compression

Every channel to a paired host is compressed, in every class, on every
route: one streaming zstd compressor each way, between HTTP/2 and the stream,
inside the link's encryption, so a forwarder carries it without knowing it is
there (`crates/link-layer/src/transport/compress.rs`). The opener wraps its end in
`ChannelPool::channel_over`; the acceptor wraps its
end as `TunnelDispatcher` hands a paired host's stream to the services a link serves.
Pairing channels, the link's control stream and local sockets are not
compressed. Nothing on the wire announces it: both ends always compress.

A channel's messages are small and mostly repeat each other (every snapshot is
the whole snapshot again), so compressing each message alone finds almost
nothing. One compressor per channel keeps its history across every message
and every call on the channel, which removes most of it: about 5x on replayed
agent journals, twenty agents to a channel. Every HTTP/2 flush ends a
zstd block, so each message reaches the other end as bytes it can decompress
at once and a live append never waits in the compressor. Bytes that do not
compress, such as an image's, pass through as zstd's raw blocks; a blob keeps
its hash, since only the bytes in transit are compressed. Level, window and
table sizes are on [Parameters](PARAMETERS.md).

## Chapter 6: Relay forwarding and entitlement

Packets are forwarded per pair of hosts. A host reaching a peer through a
forwarder sends its link's QUIC packets to the forwarder behind a 17-byte
header (the kind byte `0x00`, then the destination's host id); the forwarder
rewrites the header to the kind `0x03` and the sender's host id and sends the
packet on its own link to the destination, which sees it arrive from the
sender (`crates/link-layer/src/link/socket.rs`). The two kinds keep the directions
apart: a daemon both forwards for its paired hosts and sends through them, so
which link a packet arrived on cannot say whether it is to be forwarded or
was delivered. The first packet for a pair the
forwarder has not judged asks its core (`crates/relay-core`), which installs
the pair when both links are up on one account and both paid, or both
pinned; the driver forwards from its table without asking again until the
core removes the pair (`crates/link-layer/src/link/forwarder.rs`). A link going
down, a lapse to the free plan or a token's expiry removes every pair
through it, and both ends are told. Packets from a host whose own link to
the relay is not admitted yet, as a launch's first flight is, are held for up
to a second (at most 32 packets or 64 KB per sender, 64 MB in all) and
released the moment it is; nothing is forwarded for a sender before then. A
packet that arrives while its sender's link gives way to a later one from the
same address, as a host killed and started again brings, goes on the later
link once that is admitted, rather than being dropped with the earlier. A
link may send at most 56,000 packets and 64 MiB a second through a
forwarder; past that its packets are dropped, as a congested router would.
The forwarder reads no packet beyond its header.

A forwarder that will not carry a pair answers on the sender's control link
with `ForwardRefused`, naming the destination and why, at most once per
destination every five seconds: `NO_ROUTE` when it holds no link to the
destination, `PAYMENT_REQUIRED` when the account's plan carries no
connections between hosts, `RATE_LIMITED`. The host closes
its links to that destination through the forwarder before its core hears
why, so presence reads the host away on a payment refusal while no other
route carries it, and offline at once on no route.

A daemon forwards the same way for its own paired hosts: it is a forwarder
with one account and no plan, whose pairs are between pinned links. A phone
reaching desktop B through desktop A sends to A with a header naming B, and
A forwards over its own link with B. A host's link to the relay over TCP is a
path of the same socket as its UDP links, so the relay forwards to and from
it as to any other.

A forwarded arrival needs neither a Retry nor a place under the per-source
handshake limit at the host answering it: the forwarder names the sender and
carries only hosts it admitted. Arrivals with an address of their own get
both, and a returning host's address-validation token skips the Retry but
still counts against the limit. A host keeps the tokens hosts and the relay
give it in its profile, so a relaunch presents them too. While a host has a link of its own on a path
of its own to a peer, that link carries the peer's calls ahead of one a
forwarder carries.

The cloud relay is the same code run as `amux relay`
(`crates/amux/src/relay.rs` and `crates/node/src/edge/relay_server.rs`). It is
not an installation: no profiles, no agents, no supervisor. It accepts every
host of an account over QUIC and a TLS-over-TCP fallback on one socket, checks
each host's connection token against the account service's signing keys,
advertises each host's adjacency to the others, and forwards packets between
them, across UDP and TCP alike. The account
service that mints those tokens is a separate deployment; see
[the cloud](CLOUD.md).

Every link records how it was admitted. A tier belongs to a token-admitted
link on the cloud relay only: `CloudToken { free | pro }`. Direct device and
SSH links are `PinnedKey`. A daemon forwarding between paired peers therefore
never consults an account or tier.

The cloud relay forwards nothing between two hosts when either link was
token-admitted as free. Neighbor control continues, so a free account
receives presence but no call or pairing connection through the relay.
Reauthentication may change a link's tier, and a pair refused while free is
installed as soon as both are paid.

The cloud listener serves QUIC on UDP beside the TCP fallback using the same
WebPKI certificate and key. Devices try QUIC immediately and begin TCP after a
300 ms fallback delay; the first completed link wins, with QUIC winning a tie.
A TCP-only win records that relay host as UDP-blocked for one hour, suppressing
QUIC attempts until the memory expires. The memory is process-local.

The fallback's limits are honest. Over TCP a link's QUIC packets are framed,
each behind its length, on one ordered byte stream: a lost segment holds up
every stream of every link it carries, and losing the connection loses the
path. TCP is only a cloud-relay fallback. A direct LAN whose UDP is blocked
is offline unless another route, such as the relay or SSH, is available.

## Chapter 7: The front door and the amux.v1 services

Chapters 0 to 6 move bytes between hosts. What rides on them, and on the
daemon's local sockets, is one set of gRPC services in the `amux.v1` protobuf
package, generated into the `wire` crate. A terminal client, the CLI, an
agent's tool server and a paired daemon all speak it; the agent process itself
speaks it only to make the spawns its tool server asks it for, because its
directory and journal are otherwise its whole interface (see
[the agent process](AGENT_PROCESS.md)).

### Who listens where

| Endpoint | Services | Who dials it |
| --- | --- | --- |
| The installation front door, `<root>/amux.sock` | `InstallationService` | every client on this machine, to find profiles, sign them in and follow them |
| A profile's client socket, `<data_dir>/profiles/<id>/sock` | The local services (`InventoryService`, `SessionService`, `DraftService`, `SandboxService`, `SecretService`), the host services (`AgentService`, `ApprovalService`, `HostService`, `ReviewService`, `FileService`) and `ProfileAdminService`; a call addressed to another host is carried there | the terminal client, the CLI, the Mac app and third-party clients, at the path the front door reports as `Profile.socket_path` |
| An agent's `agents/<id>/tools.sock` | The same, without `ProfileAdminService`, with that agent as the caller | the agent's MCP tool server and, for the child a spawn asks for, its agent process; nothing else |
| A profile's `link.sock` (not on Windows) | a link, not a service | `amux internal ssh-link`, carrying an SSH link |
| A link stream whose handshake presented a pinned key | The host services, for that host's people and agents, and `PeerService`, for its daemon | paired daemons, including a phone's embedded daemon |
| A link stream of a host that presented no certificate | `PairingService` | a host pairing with this one |

The front door is `amux.sock` in the installation's root (default
`~/.local/share/amux`, or `$XDG_DATA_HOME/amux`); the config's `root` moves it,
and nothing else does, so whoever finds the root finds the daemon. Local
sockets are Unix domain sockets on Unix and named pipes on Windows
(`crates/agent-dir/src/local_socket/`). A path too long for a Unix socket
address is reached through a short symbolic link in the per-user runtime
directory, and on Windows the file at the path holds the name of the pipe the
daemon listens on, so both ends derive the same address from the same path.

No local socket carries a credential: who may dial it is decided by the
operating system, so each is its user's alone. On Unix a socket sits under
the owner-only root, and a profile's `sock` is owner-only itself. Windows'
pipe namespace is shared by every user, so a pipe is made to be as private:

- **Its name can't be taken first.** Each bind makes a fresh pipe named
  `\\.\pipe\amux-` and 32 random hex digits, and writes the name into the file
  at the socket's path, which is under the owner-only root.
- **Only its user reaches it.** The pipe is owned by its user and admits
  that user alone, and no client on another machine.
- **A client trusts nothing it reads.** It opens a name only of exactly that
  form, whatever the file says, so never another machine's pipe or a
  device, and before it writes a byte checks that the pipe it opened is
  owned by its own user. It checks the owner rather than the serving
  process's token, so a client accepts an elevated daemon of the same user.

On every OS a dial has a deadline: a server that is busy, or between binds
(on Windows a file naming a pipe that has gone), is tried again for two
seconds, unless the caller gives another bound, and on Windows the file is
read afresh each time. A listener never stops accepting: an error is logged
and retried with backoff, and a connection already made is never dropped.
Unbinding removes the file only while it still names this listener, so a
successor that bound the path since keeps it. A connection is ended by
closing it, both halves at once, since shutting down a pipe's write half
does nothing on Windows.

An agent's `ctl.sock` is not part of this surface. The daemon dials it to
hand the agent its inputs, and it never crosses a link.

On a phone the same daemon runs in the app's process (`crates/app-embedded`).
It serves no sockets: the app calls the profile `Registry`, each profile's
`Edge` for its pairing and peers, and its node's services in memory, and it is an
ordinary peer to the desktops it pairs with.

A client that finds nothing on the front door does not start a daemon itself.
Under a supervisor (`supervisor = true`, the default) it starts `amux supervise` if none is
running, which starts the daemon; otherwise it says the daemon belongs to the
service manager and waits for it.

### The front door

`InstallationService` lists, creates, binds, renames and deletes
profiles. A bind names its profile or lets the installation pick the one
already bound to that account, else one that holds nothing, else a new one.
A call about one profile names it by id, and profile and host ids travel as
their 16 bytes; the CLI reads and prints their text form. It also answers `GetInstallation` (the daemon's version) and
`Shutdown`.

`SubscribeProfiles` sends the whole list at once and again whenever any
profile changes: one created or deleted, a sign-in or sign-out, its relay
link, its account's name or picture. A client draws its profiles from
this stream alone.

Two ways sign a profile in. `BindProfile` takes the opaque session token a
client got itself in a browser (the phone), and the client forgets it.
`SignIn` is for every other client, the Mac app included: the daemon runs the
device sign-in, streams the code and the page to open
(`verification_uri_complete` has the code filled in), and ends the stream
with the signed-in profile once the person approves. A profile named for
either that already holds agents or paired hosts is not adopted silently:
`BindProfile` refuses with `FAILED_PRECONDITION`, and binding again with the
same token and `adopt_non_pristine` adopts it, since a session token signs in
as often as it is presented; `SignIn` sends an `adopt` event and waits for
`AnswerSignIn`. Closing the `SignIn` stream abandons it. `WebSignInLink` answers a
one-time link (from `POST /api/auth/web-links`) that signs a browser in to
a signed-in profile's account and opens a page of its account service, such
as the after-sign-in offer page (`/offer`); a path that is not that
service's own is refused. The rules behind these calls are `node::Registry`'s and
`node::sign_in`'s; the front door (`crates/node/src/front_door.rs`) converts.

`ProfileAdminService`, on each profile's own socket, is that profile's
administration, so none of its calls names a profile: it signs the profile
out (`SignOut`); asks a device to pair and shows an invitation (`AskToPair`,
`Invite`, [chapter 2](#chapter-2-pairing));
offers a paired host the profile's account and answers the offers paired
hosts made it (`OfferSignIn`, `SubscribeSignInOffers`, `AnswerSignInOffer`,
[link control](#link-control));
reports this device's identity; lists the machines SSH reaches and adds one
(`ListSshMachines`, `AddOverSsh`, [chapter 2](#over-ssh)), whose far end
records the peer and signs in through the same socket (`TrustSshPeer`,
`RedeemSignIn`); lists and unpairs peers; ignores a host it is
not paired with and takes word that the device list was looked at
(`SetIgnored`, `DevicesSeen`, [chapter 0](#chapter-0-discovery)); and
writes the profile's debug report, sends a person's report, and keeps and
sends an app's crash (`Dump`, `SubmitReport`, `ReportCrash`, `SendCrash`, [chapter 8](#chapter-8-diagnostics)). The
implementation is `crates/node/src/profile_admin.rs`.

None of this is reachable from a link or from an agent's tools socket. No
client retries one of these calls. A call whose reply is lost, which on a
local socket means the daemon went away, fails, and the person runs the
command again.

### The services

The services are sorted by who answers them, so a client reads from its own
node and acts on the owner ([the wire](WIRE.md#where-clients-call) has the
calls in full):

| Kind | Services | Answered by | Served on |
| --- | --- | --- | --- |
| Local | `InventoryService` (hosts, agent rows, names resolved), `SessionService` (conversations and their files), `DraftService` (unsent drafts), `SandboxService` (what sandboxes run on, and starting work in one), `SecretService` (the keys a person saved for their agents; refused to an agent) | The node the client is attached to, from what it holds, its own agents and its copies alike, whether or not any other host is reachable | The profile socket, the phone's entry in memory, an agent's tools socket; never a link |
| Host | `AgentService` (an agent's lifecycle, input, messages, files put), `ApprovalService` (an agent asking for the use of a key, and a person allowing it), `HostService` (catalogues, pinning folders, what its agents used, its accounts' limits and resets, turning sandboxes on and off there, signing a program in, being let in to a person's secrets), `ReviewService` (an agent's changes and a person's review of them), `FileService` (the host's folders and files, and the text in them) | The host the call is addressed to, for what it owns, the same however the call arrived apart from the rules about the caller | Every entry; a client's entry carries a call addressed to another host there |
| Peer | `PeerService` (`FollowAgents`, `FollowSession`, `FetchItems`, `FetchEntries`, `FetchMessages`, `FetchBlob`, `DeliverReport`, `Introduce`, `UnpairPeer`, `SyncShared`) | A host, to a paired daemon asking for itself | Link streams only |
| Of some hosts | `SandboxControlService` (what a sandbox says of itself, and holding it awake), `MachineService` (the virtual machines a person's own computer holds for sandboxes) | A sandbox, to the devices that control it; a computer with sandboxes on, to a paired daemon asking for itself | Link streams only |

Each local read has its feed in the peer service: a node keeps its copy of
another host's inventory from `FollowAgents`, a conversation from
`FollowSession`, older pages from `FetchEntries`, a turn's
items from `FetchItems`, previews of messages it does not hold from
`FetchMessages`, and files from `FetchBlob`.
Replication is a daemon calling the peer service of its peer. A page older
than the copy holds, and a file not fetched yet, make the node ask the owner
while a client waits; that is the copy filling itself, asked as the node, and
the client's call is never passed on.

The implementation is the services in `crates/node/src/api`, a thin mapping
onto the profile runtime: one handler set for each service, mounted on every
entry that serves it, with the caller settled by the entry and handed to the
handler as a value. It holds the runtime weakly, so a connection that
outlives its runtime is answered `UNAVAILABLE` and the client redials.

### Calls on another host's agents

Only the host that owns an agent can act on it. A client addresses a call on
another host's agent to that host, by naming the host's id as the call's
authority (the UUID in its lowercase hyphenated form, the only form that
addresses a host), and the node it is attached to carries the call there
unread over the link, unary calls and streams alike, and passes back what the
owner answered untouched (`crates/node/src/carry.rs`). The router in front of
a client's entry (the profile socket, an agent's tools socket, the phone's
entry) makes that choice on the authority alone: another host's id goes to
the carrier, and anything else is answered here. The carrier knows one service by its path, and only to choose a channel: a
call to `amux.v1.TunnelService` rides the `Tunnels` class, every other call
`Calls` ([channel authority and classes](#channel-authority-and-classes)), so
a call this build has never heard of is carried too. The only
thing the carrying node adds is who the call is for, in the `amux-caller-bin`
header, from the caller its entry settled; a client cannot say who it is.
Each carried call writes one line to the link log when it ends (the host,
the method, how it ended, its status and how long it took), since it passes
through no state machine and is seen nowhere else. A tunnel's line is
written at `debug`, since a page opens a connection, and a call, for each of
dozens of requests. A carried call fails in
one of two ways, and they are kept apart because only the second may have
reached the owner:

- **Not sent.** The call never left: no link to the owner, or no channel
  opened within 10 seconds, is `FAILED_PRECONDITION` with reason
  `HOST_UNREACHABLE`; the owner no longer trusting this host is
  `UNAUTHENTICATED`. When only the relay reaches the owner and the account is
  on the free plan (its subscription lapsed), the relay carries no calls
  between hosts, and the call is refused at once as `PERMISSION_DENIED` with
  reason `PAYMENT_REQUIRED`.
- **Uncertain.** The call went out and no answer began within 30 seconds
  (enough for a spawn, which waits for the child's process to start on the
  far side), or the link failed under it, mid-stream included. That is `ABORTED` for every call: the
  sender holds an input as uncertain and settles it at its next catch-up, and
  nothing sends it again.

The shared client runtime holds an input or a close that was not sent
because the host was unreachable or the plan lapsed, and sends it when the
host is back; one refused by a host that no longer trusts this machine is
not held. The owner's own answers pass through as it gave them; a host whose
build lacks the call answers `UNIMPLEMENTED` with no words, which clients
read as that host needing an update. A call naming an agent the answering
host holds only a copy of is `NOT_FOUND`, naming the host that owns it.

A carried call goes one hop. A call that arrives on a link is answered by the
host it arrived at, for its own agents only, and never carried on, so no two
hosts can bounce a call between them, and no host reaches a third host's
agent, or speaks for one, through another.

`CreateAgent` names no host: a create is made on the host it is addressed
to, its kind's settings reaching it as the bytes they were sent as. A name a
person uses for a host is resolved first, with `InventoryService.ResolveHost`
against this host and the trusted hosts, an exact match first and then one
ignoring case; no match is `NOT_FOUND` listing the known names, and several
are `FAILED_PRECONDITION` saying how many answer. Whether the host runs the
kind asked for is its own word, checked there.

#### New workspaces

`CreateAgent` with `new_worktree` starts the agent in a new git worktree
(`worktrees/<repository>/<agent name>`), made after the agent's row rather
than before it:

- The host checks the name first, cheaply and without making anything: a
  name whose branch or folder is taken gets the next free suffix, as a name
  another agent holds does, and a folder outside a repository, or with an unborn
  `HEAD`, fails the call with no agent made. Every agent
  name is valid as a branch and a folder (lowercase letters, digits and
  hyphens, `wire::agent_name_problem`, and never a Windows device name such as
  `con`, `nul`, `aux`, `prn`, `com0`–`com9` or `lpt0`–`lpt9`).
- It writes the row at the workspace's final folder (marking `agents.creating`
  in the local store while the make is in flight) and answers with it.
- It makes the workspace in the background, then launches the process.
  Messages wait in the agent's lane meanwhile, as do a stop and a delete.
  A workspace that cannot be made ends the agent as
  `EXIT_CAUSE_COULD_NOT_START`, saying why, and so does a daemon restart
  that finds it still being made.
- The new branch starts where `start_from` says, or else from what the
  creating folder has checked out.

A git worktree made this way carries this host's id in
`<repository>/.git/worktrees/<name>/amux-owner`. It goes with its last
agent: a clean one is
removed, with its branch when that has no commits of its own. One with
changes stays and stops being amux's, unless a delete agreed to lose them via
`DeleteAgentRequest.discard_changes`, which a client sends only after warning
the person (`AgentService.PreviewDelete`). A delete's consent covers its own
agent and the descendants that follow it, so it counts only when every other
agent left in the workspace descends from it, which is when a client warns of
the loss. It then holds until the workspace goes or gains an agent, so a parent
deleted with consent still discards when its child, sharing the folder,
follows by the family rule without it; a delete with other agents still
working there agrees to lose none of their work. Retention and the
family rule never discard. The host checks for changes itself when it removes
the workspace, whatever the rows said. [Workspaces](WORKSPACES.md) has the lifecycle in full.

### On a link

A link stream whose handshake presented a trusted key serves the host
services and the peer service, and no local service
(`crates/node/src/edge/peer.rs` serves those of `crates/node/src/api` there).
The calling host is the one the handshake authenticated; a stream not from a
trusted link is refused `UNAUTHENTICATED`. Whom a call is for, the caller
header says:

- **With a header**, the call was carried for a person at that host or one
  of its agents, as the header names them. Only host services answer it. The
  header never names a host, so a host speaks only for its own people and
  agents, and its word is taken as given: paired hosts are trusted to say
  what is true of their own callers.
- **Without one**, it is that host's daemon asking for itself, which only
  `PeerService` answers. A host service refuses it, and `PeerService` refuses
  a call with a header (`PERMISSION_DENIED` both ways), so a client cannot
  reach the peer service through its node, and a daemon never acts as a
  person.

What a paired host may reach follows from that, with no list of refusals:

- It is answered only for this host's own agents. `FollowAgents` carries
  this host's entry and this host's agents, never what this host knows of
  other hosts, and a host-service call naming an agent this host only
  replicates is `NOT_FOUND`, naming its owner, even when this host holds
  that agent's rows or files.
- Nothing that arrives on a link is carried on: a link's server has no
  router.
- Only `FollowSession` resumes from a cursor (a revision the copy holds through): that is
  how a replica catches up ([the wire](WIRE.md) describes it). A client's
  `SubscribeSession` has only a tail.
- A message's sender and a create's parent are the caller, never the
  request; a child's report travels on `PeerService.DeliverReport`, which
  only the child's daemon calls.
- Names, drafts and other hosts are local services, not served on a link: a
  peer resolves names itself, and a draft stays on the machine it was typed
  on.
- `PinFolder` and `RemoveFolder` answer for this host only, and only for a
  person.

### Filing

Every agent row carries how the person filed it, apart from its lifecycle:
`FILING_OPEN`, `FILING_PINNED` or `FILING_CLOSED`, with `filed_at_ms`, when
that last changed on the agent's host. The agent's host owns it and the
inventory replicates it, as it does the name. Clients call a closed agent
"settled"; that word is the product's and appears nowhere in the protocol.

- **Open** is the default. An agent that exited without being closed is
  still open, and reads as an ordinary agent that a message resumes.
- **Pinned** keeps it at the top of the fleet, in the order pinned. Only an
  agent with no parent is pinned (`FAILED_PRECONDITION` otherwise). Pinning
  changes nothing about the process.
- **Closed** is the person being done with it. Closing a live agent stops
  it, resumable; its children are closed with it by the family rule. A
  parent's stop tool closes its child, and a one-shot child that finishes
  closes itself, unless it waits for its person to allow something. Retention removes only closed agents, and the agents'
  own listing leaves them out. Clients list no closed child under its
  family, nor count it there.
- **Resuming** a closed agent files it open again.

A message to an exited agent resumes it, with the message as the next
incarnation's first input: one from the person or from the agent's own
parent always, one from any other agent unless it is closed, by the
person, by its parent's stop, or by finishing as a one-shot child (refused
`REFUSAL_AGENT_CLOSED`), and a child's report never.

### Seen turns

Every agent row carries `unseen_turn`: the newest turn of the agent's own that
ended with something for the person and that no client has shown them, by its
turn id, or 0. The agent's host keeps it and the inventory replicates it, so
looking at a chat on one device quiets its row on every other.

- **Set** in the transaction that stores the turn's end. A turn that completed
  or failed counts, and so does one cut short because the agent's process
  died. One the person interrupted, or that stopping the agent ended, does
  not: they know. Nor does one the daemon killed, as a stop that overran its
  deadline does. Nor do a provider's housekeeping, which is no turn, and a
  subagent's turns, which are its parent's business.
- **Cleared** by `MarkSeen`, which names the turn shown. A turn that ended
  since stays unseen, so a call that arrives late never hides news. Only a
  person's client may call it.
- **Seen** means the agent's chat was in front of the person: in the window in
  use on a computer, which one minimised is not, or with the app in front on a
  phone. Scrolling to the end is not asked for, and neither is proof that
  somebody was there: walking away from a chat left in front counts.

A client treats the chat in front as seen at once, without waiting for the
answer. When the agent's host is out of reach the client holds the call until
it is back, and a client that quits first forgets it.

`unseen_failed` says that the turn failed or was cut short: the row asks to be
read, but is not ticked off as done.

One field answers whether there is news. The alternative, the last turn that
ended beside the last one seen, is two columns that say the same thing only
when read together, and needs its own rule for the turns that do not count.

### The family rule

A host enforces family rules only for its own agents, from the parent's row as
it holds it (an own row, or a replica kept by the inventory stream), and only
on what that row actually says (`ParentSays` and `parent_changed` in
`crates/daemon-core/src/families.rs`):

- **The parent's row says it was closed**: the child is closed, and so
  stopped when live. Only the change counts, so a child the person filed
  open again under a closed parent stays so.
- **The parent's row says it exited**, whatever the cause: the child is
  stopped.
- **But a late word stops nothing.** A child's row keeps the newest
  incarnation of its parent that has spoken to it (`parent_incarnation`,
  from the caller header of the parent's own calls). A close or exit of an
  older incarnation than that is word of a life the child no longer serves:
  the parent was resumed and engaged the child again before this host
  heard of the earlier exit, and the child carries on.
- **The parent is gone from its host's listing**: the child is stopped and
  deleted. A parent's absence counts only when the host said so: an
  `AgentRemoved` on its inventory stream, or a listing read to `CaughtUp`
  that no longer has it. A row not yet replicated is not a deleted one.
- **Anything else does nothing**: the parent's host out of reach, this host
  still catching up with it, or the hosts unpaired. The child carries on, and
  the report it owes its parent waits in the
  [deliveries outbox](AGENT_TOOLS.md#completion-and-exit) until the parent's
  host is reachable again. Unpairing drops the reports owed to that host's
  agents, which can never be delivered.

A child on the parent's own host follows the same path: there the parent's
row is a local one. The rule is checked when a parent's row changes (an own
agent exits or is deleted or removed by retention; a replica row arrives
saying the agent has just exited, or is removed), and when this host finishes
catching up with a peer after a (re)connect, which settles every own agent
whose parent lives there against that complete listing: whatever happened
while the hosts were apart is acted on then. A parent the listing shows
exited stops every own child of it, however lately the child was made, since
an exited row is definitive. A parent missing from the listing deletes only
the agents that existed before that listing was asked for; a child made since
may belong to a parent made so lately the listing predates it, and the live
stream speaks for that parent (`inventory_caught_up` in
`crates/daemon-core/src/sources.rs`). A child made under a parent on another
host before this host caught up with it may so outlive a parent deleted
meanwhile: orphans are acceptable. Such a child finishes its work and exits,
and a later clean-up of leftover agents collects what remains.

A create's parent is its caller: an agent of this host on its tools socket,
or an agent of a paired host whose call that host carried here. If this host
already sees that parent as exited, or as deleted (its own agent with no
row), the create is refused as `FAILED_PRECONDITION`. An exited copy counts
only when it is of the incarnation the caller header states or a later one:
a copy older than the parent that is calling is out of date, not an end. The parent check and
the child's row are written under one hold of the store, so a parent that ends after the check finds the child
and stops it. A parent on another host is checked only against a caught-up
row: while this host has not caught up with that host's listing since they
last connected, or holds no row for the parent yet, the create is made, and
the family rule above closes the child once the parent's row speaks.

A close's or delete's answer covers the named agent only; it never confirms
the children, which may be on hosts that are away.

### The tools socket

Each agent's `tools.sock` serves what the profile socket serves, and not
`ProfileAdminService`, with one difference: the socket is the caller's
identity. The daemon binds it when it starts the agent's process, and
whatever arrives on it is from that agent, so no request carries an agent id
or a token claiming one. A call it addresses to another host is carried
there as from that agent, and the agent's own host is never asked to check
it: the rules about an agent caller are the owner's, so they hold the same
for an agent here and for one of a paired host.

- `CreateAgent` makes the caller the child's parent, or with `top_level` makes
  an agent with none, whose row says who asked for it (`started_by`); what
  follows holds for both. One of this host's
  agents that names no folder starts its child where it works itself; on
  another host it names one. The create may choose the child's mind, its
  authority and its isolation, and nothing else:
  - `settings.model` and `settings.effort` are checked against this
    host's catalogue for the provider, refused when it does not list them
    or cannot be read, and never kept as the person's picks
    (`remember_model` and `remember_effort` are refused).
  - `settings.permission` is one of the child provider's own permissions,
    which this host's catalogue for the provider must offer (refused
    naming the ones it does). Left absent it is the same as the parent's:
    for a child of the parent's own provider, the parent's own permission,
    refused with `FAILED_PRECONDITION` where the child's model or this host
    does not offer it, naming the models that take it and the narrower
    ones to name instead; for another, the widest the provider offers that
    does no more. A wider one than the parent's is refused with
    `PERMISSION_DENIED`, naming the parent's and the widest the child may
    have. The parent's provider and permission are the ones the caller
    header states, and this host compares them with its own ordering. A
    parent whose permission is not known or cannot be compared gets a child
    that changes nothing, and may ask for nothing wider. A provider with no
    permission that can be compared (Grok, an ACP agent a person added) is
    refused with `PERMISSION_DENIED` unless the parent may do anything, and
    then starts on its own default. `settings.mode` and `args` are refused with
    `PERMISSION_DENIED`: they are the person's to choose.
  - `new_worktree` is taken as from a person.
  - `fork` starts the child from a copy of the caller's own conversation,
    refused for a caller on another host, a child of another provider, a
    provider that cannot fork (`AgentCapabilities.forks`), and a caller
    with no conversation yet. The host puts the conversation in the child's
    first spec as `AgentSpec.fork`.
  - From a person, `fork` is refused with `INVALID_ARGUMENT`: a person has
    no conversation to copy.
  [Agent tools](AGENT_TOOLS.md#start_subagent) has the ordering and how each
  provider forks.
- `SendMessage`'s sender is the caller, and an agent may message any agent.
- Every other call naming an agent (`SendInput`, `SetFiling`, `RenameAgent`,
  `ResumeAgent`, `DeleteAgent`, `PutBlob`, `GetChanges` and `PreviewDelete`)
  the owner answers only for one of the caller's own direct children,
  refused with `PERMISSION_DENIED` otherwise, and the node lets an
  agent read only its own children's conversations, files and drafts. `SetFiling`
  for an agent only closes: pinning and filing open are the person's, and so
  are `MarkSeen`, `PinFolder` and `RemoveFolder`. An agent reaches any other agent by messaging it.
- `ApprovalService` keeps the two sides apart: only one of the host's own
  agents makes `ListSecrets`, and only a person `AnswerApproval` and
  `StopApprovals`, each refused to the other with `PERMISSION_DENIED`.
  `AskForCommand` is for a person at that host: the node refuses a caller
  whose process, by the socket's word, is an agent of any of its profiles or
  descends from one, and one it can't tell.
  [Agent tools](AGENT_TOOLS.md#request_with_secret) says what an answer covers.
- A review's calls (`OpenReview`, `GetReviewFiles`, `EditReview`) and every
  `FileService` call refuse an agent with `PERMISSION_DENIED`, even for its own
  children: a review is a person's, and an agent reads what it is sent; and an
  agent reads files with its own tools, under its own permissions.

[Agent tools](AGENT_TOOLS.md) describes the tool server that dials it.

### Agent messaging across hosts

`SendMessage` is addressed to the recipient's host, and names the recipient
by its id there; a message to an agent on another host is a carried call
like any other. The recipient's host builds the stored envelope's sender
from the caller (a person, or the calling agent with its host's id and its
name), and delivers through the recipient's lane exactly as it would for a
local sender. A message's attachments name files on the sender's host, which
the recipient's host fetches with `PeerService.FetchBlob` before it hands the
message over. A child's "finished" or "failed" report to a parent on another
host is not a message: the child's daemon calls the parent's host's
`PeerService.DeliverReport` for itself, carrying the parent incarnation the
child last heard from. Only the parent's own daemon judges it: it drops the
report when the parent is gone, has exited, or is in a run that incarnation
is not of.
[Agent tools](AGENT_TOOLS.md#across-hosts) describes the whole path.

### Errors

A refusal is a `google.rpc.Status`, gRPC's richer error model (Rust:
`wire::Error`): a gRPC code, a message, and details packed as `Any`. It
travels whole in the gRPC status details, its
code on the status itself (`crates/node/src/grpc.rs`, `status`), so generic
gRPC tooling reads it. What the code alone does not say, a
`google.rpc.ErrorInfo` detail names: domain `amux.sh`, reason an
`ErrorReason` value's name without its prefix. `UNAVAILABLE` means this
daemon is not answering, which a caller retries; another host being
unreachable is `FAILED_PRECONDITION` with reason `HOST_UNREACHABLE`, because
it is an answer, not an outage. A lapsed plan is `PERMISSION_DENIED` with
reason `PAYMENT_REQUIRED`. A message to an agent that the agent or its
host refused is `FAILED_PRECONDITION` with reason `REFUSED`, its `ErrorInfo`
metadata `refusal` naming the `Refusal` value without its prefix. A refused
input is no error: `SendInput` answers it.
The googleapis files are vendored under
`proto/google/`.

The protobuf files change only as
[their README](../proto/amux/v1/README.md) and
[the wire](WIRE.md#compatibility) allow: from 0.11.0 on, added to, never
renumbered, with a removed field's number reserved; `just proto-compat`
checks it against the latest release. What a profile has stored is migrated
from one release to the next already
([the store](JOURNAL_AND_STORE.md)). No link or local socket carries a version number.

## Chapter 8: Diagnostics

`ProfileAdminService.Dump` on the profile socket writes a debug report on this host (the daemon
core's record, each agent process's record, the records of the chats the
asking client has on screen and the last minute of our logs: the same parts
whatever asked for it) and answers with its path. An agent another host
runs appears only as its row in this host's store: no host asks another for
its side. `ProfileAdminService.SubmitReport` writes a
person's report around a dump the client took, with the client's
`report.json` and frame, and sends it to the account service,
answering where it is kept and the receipt or why it was not sent.
`ReportCrash` takes the calling app's last crash as the system, or on Windows
the app itself, described it,
and `SendCrash` sends it once its person agrees.
Diagnostics use the ordinary calls; they create no link messages or
authority path. A call this host carried to another passes through no state
machine, so the core's record has no trace of it; its line in the link log,
in the daemon's log, is where it shows. [Debugging](DEBUGGING.md) covers
reading a report.

## Chapter 9: Blob routing

`PutBlob` for another host's agent, and `GetCatalogue` of
another host's provider, are carried calls like any other, on the `Calls`
channel. `GetBlob` is a local read: the node answers from its copy, and
fetches a file it does not hold yet from the owner's `PeerService.FetchBlob`
as itself, on the same channel, checks it against its hash and keeps it under
the replica for the next reader. The bytes are content-addressed, so a relay
never needs to understand them and the reader verifies them against the hash
it asked for. An agent's
catalogue is one of its blobs, so it is never decoded on the way and keeps its
hash through a daemon of any version. Where blobs live and how long they last
is described in [attachments](ATTACHMENTS.md).

## What the wire deliberately does not have

There are no transitive neighbor advertisements, route lists, source routes,
hop caps, split horizon, stream prefaces, stream data messages, housekeeping
acknowledgements, a second pairing protocol, transitive trust, transitive
presence, multi-hop forwarding, a handshake inside a stream, router port
mapping, or multipath: one path carries a link at a time. A path change keeps
the link and its streams; link loss closes its streams, and callers reconnect
over the best current route.

That small vocabulary is the point: adjacency chooses where packets may go,
the link carries them, and its pinned handshake decides who may call.
