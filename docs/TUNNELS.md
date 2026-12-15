# Tunnels and previews

*For developers changing how a person's TCP connections reach another device's loopback, or how the apps show a page an agent serves.*

An agent runs a dev server on one device, at an address like
`http://localhost:5173`. The person is on another device, their phone or
the Mac app looking at another machine, where `localhost` is the device in
their hand. amux already holds an authenticated, encrypted link between a
person's devices; tunnels let ordinary TCP use it.

- **A tunnel** is one TCP connection from a person's client to a port on a
  paired device's own loopback, carried through the link as one streaming
  call. Nothing is declared in advance: any port, one call per connection.
- **A preview** is the apps' web view bound to one agent's workspace, in
  which `localhost` means the device the workspace lives on. Its pages go
  through a SOCKS5 proxy the app runtime runs on the viewing device's own
  loopback, which opens a tunnel for each connection.

Both are the `tunnels` experiment, version `tunnels/1`
([experiments](WIRE.md#experiments)): its shapes are `amux.experimental` and
keep no promise. The user guide's page is
[Previewing your app](guide/use/previews.md).

"Tunnel" is older in this codebase in two other senses, neither related: the
relay's relayed link between two hosts, and `TunnelDispatcher` in
`crates/link-layer/src/dispatcher.rs`, which hands a link's streams to the
services that answer them.

## Where it lives

| Concern | Where |
| --- | --- |
| The service and its messages | [`crates/wire/proto/amux/experimental/tunnels.proto`](../crates/wire/proto/amux/experimental/tunnels.proto); the typed entry, the service path and the window sizes in `wire::experimental` ([`crates/wire/src/lib.rs`](../crates/wire/src/lib.rs)) |
| The experiment | `TUNNELS` in [`crates/settings/src/experiments.rs`](../crates/settings/src/experiments.rs) |
| The device's side: mounting, the checks, the pump | [`crates/node/src/api/host/tunnels.rs`](../crates/node/src/api/host/tunnels.rs) |
| The entry on the device's own inventory entry | `experiments_said` in [`crates/node/src/hosts.rs`](../crates/node/src/hosts.rs); peers' entries kept in [`crates/daemon-core/src/host_set.rs`](../crates/daemon-core/src/host_set.rs) |
| The channel class, its priority and windows | `ChannelClass::Tunnels` in [`crates/link-layer/src/link/channels.rs`](../crates/link-layer/src/link/channels.rs), `LowerPriority` in [`crates/link-layer/src/transport/io.rs`](../crates/link-layer/src/transport/io.rs), the class chosen in [`crates/node/src/carry.rs`](../crates/node/src/carry.rs) |
| The listener every front end is made of | [`crates/client/src/tunnels.rs`](../crates/client/src/tunnels.rs); the socket's own tunnel channel in [`crates/client/src/transport.rs`](../crates/client/src/transport.rs) |
| `amux tunnel` and `amux forward` | [`crates/amux/src/tunnels.rs`](../crates/amux/src/tunnels.rs) ([command-line verbs](TERMINAL.md#command-line-verbs)) |
| The preview proxy, its problems and suspension | [`crates/app-driver/src/proxies.rs`](../crates/app-driver/src/proxies.rs); the phone's grace period in [`crates/app-bridge/src/lib.rs`](../crates/app-bridge/src/lib.rs) |
| What a preview is, its name, links and addresses | [`crates/app-core/src/previews/target.rs`](../crates/app-core/src/previews/target.rs); `.html` pages in [`crates/app-core/src/previews/page_file.rs`](../crates/app-core/src/previews/page_file.rs) |
| Apple's web view (Mac and iPhone) | `apps/apple/Packages/AmuxCore/Sources/AmuxPreview/`, `Previews.swift` beside it |
| Android's web view | `BrowserRoute.kt` and `PreviewRules.kt` in `apps/android/shell/` |
| The workspace id | [Workspaces](WORKSPACES.md#its-id) |

## The experiment and how a device says it

A device answers `Tunnels1` while it runs the experiment and runs agents. It
mounts the service on the profile socket and on links, never on an agent's
tools socket; the phone, which runs no agents and serves no pages, never
mounts it. Whether a device answers is fixed when the daemon starts, as
every experiment's switch is, and the daemon restarts itself to apply a
switch. A device that does not answer is answered `UNIMPLEMENTED` by the
router, as for any service it lacks.

A device that answers says so on its own inventory entry:
`HostEntry.experimental["tunnels/1"]` holds an empty `TunnelHostEntry`,
absent while it does not answer (`wire::experimental::TUNNELS`,
`HostEntry::answers_tunnels`). Every node keeps a trusted host's
`experimental` map as that host said it and passes it on whole, so a client
reads a desk's entry through any node, the phone's included. This is the
one experiment entry a host announces on its inventory entry; everything
else follows the convention of calling and reading `UNIMPLEMENTED`. The
preview needs the exception because tapping a link must decide, without a
round trip, whether to open it as a preview or in the system browser. The
CLI does not read the entry: it calls, and words `UNIMPLEMENTED` as "switch
the tunnels experiment on there".

Previews also need the workspaces experiment on the agent's device, since a
preview is keyed by the workspace id that experiment puts on the row. The
registry has no notion of one experiment requiring another, so a client
offers a preview when the agent's device answers tunnels **and** the row
carries a workspace id; tunnels alone gives the CLI. The experiment's
description in Settings says so.

## The call

`amux.experimental.Tunnels1` has one method:

```proto
rpc Connect(stream TunnelConnectRequest) returns (stream TunnelConnectResponse);
```

One call is one TCP connection. The caller addresses it to the device by
the device's id, as every host-service call is addressed
([the address](WIRE.md#the-address)); it names no agent.

- **Opening.** The first request is `open`, once: the host and port to
  connect to, as the device will read them. The device answers `connected`,
  once, when the connection is made. The opener may send data before it
  arrives.
- **Bytes.** Then `data` both ways, at most 64 KiB a message.
- **Finishing.** Ending the request stream is the opener's FIN, which the
  device passes on by shutting down its write half; the target's FIN is
  `finished`. The call ends `OK` once both sides have finished, in either
  order, and each side may keep sending after the other has finished.
- **Resets.** Cancelling the call resets the connection: the device sets
  zero linger and drops it, since what the opener sent last may not all
  have arrived. A reset by the target ends the call `ABORTED`, unless the
  target had finished: then what it wrote is whole. A target that only
  stops reading, as a server that answers early does, still has its answer
  carried. A request
  stream cannot fail in tonic, so the client signals a connection dropped
  any other way than in order by sending one message past its own encoding
  limit: the encoding fails, which resets the HTTP/2 stream, which the
  device reads as a reset rather than a FIN it would pass on as an orderly
  end.

What the device answers before `connected`:

| Code | When |
| --- | --- |
| `PERMISSION_DENIED` | The host is not this device, or the caller is an agent |
| `FAILED_PRECONDITION` | Nothing listens on the port, or the connect took more than 5 s (`CONNECT_PATIENCE`) |
| `ABORTED` | Something listened and reset the connection as it opened: the same as a reset once open, not an empty port |
| `INVALID_ARGUMENT` | The first message is not `open`, or the port is 0 or not a TCP port |
| `UNIMPLEMENTED` | The device does not run the experiment, or runs no agents |

A call carried from another device fails as any carried call does
([calls on another host's agents](PROTOCOL.md#calls-on-another-hosts-agents)):
`FAILED_PRECONDITION` with reason `HOST_UNREACHABLE` when no channel opens,
and `PERMISSION_DENIED` with reason `PAYMENT_REQUIRED` when only the relay
reaches the device and the account is on the free plan. A tunnel through the
relay is a call like any other and needs a paid plan.

## What the device checks

The answering device is the one place that decides what "this device" means
for a target. Nothing upstream (the preview's proxy, `amux forward`) checks
a name; each passes the device's refusal on.

- **`localhost` and every name under `.localhost`** are loopback without
  asking a resolver: `127.0.0.1`, then `::1`, each tried in turn.
- **A loopback address** is itself, IPv4-mapped IPv6 loopback included.
  `0.0.0.0`, `::` and every other address are refused.
- **Any other name** is resolved on the device and allowed only when every
  address it resolves to is loopback, so a developer's own name in
  `/etc/hosts` works and a name that also reaches the network does not.
- **People only.** An agent's call is refused `PERMISSION_DENIED`, which
  covers a call an agent's tools socket carries to another device; on its
  own device the tools socket does not mount the service at all. An agent
  running `amux tunnel` in its own shell reaches the profile socket as any
  command it runs there does, and is a person there; that is accepted.
- **No port is refused for being amux's.** amux listens on no loopback TCP
  port: its own sockets are Unix sockets and named pipes. A loopback TCP
  listener of amux's that trusted whoever connects would have to be refused
  here.

The link log writes one line per carried call; tunnel calls log at `debug`
instead (`CarriedCall::write` in `crates/link-layer/src/link/link_log.rs`),
since a page opens dozens of connections and a line each would bury every
other carried call.

## On the link: the `Tunnels` channel class

Carried tunnel calls ride a channel class of their own, `Tunnels`, beside
`Calls` and `Session` ([channel authority and classes](PROTOCOL.md#channel-authority-and-classes)):
one cached channel per peer and route, on a QUIC stream of its own, opened
on the first tunnel to that device and shared by every tunnel after it.
HTTP/2 separates the connections inside it, each a stream of that channel.
It is compressed like every channel.

The carrier reads no body, and knows one service by name for this alone:
a call whose path starts `/amux.experimental.Tunnels1/` (`TUNNELS1_PATH`)
rides `Tunnels`, and every other call rides `Calls` (`class_of` in
`crates/node/src/carry.rs`). The class goes through `Reach::channel`,
`ProfileRuntime::reach_on` and the edge to the channel pool.

Tunnel bytes never share a stream with calls or chat, for two reasons:

- **Priority.** A page load is bulk; a chat's next item and a person's
  input are not. The tunnel stream's QUIC send priority is lowered to
  `TUNNEL_PRIORITY` (-1) below every other stream's default (0), so when
  the link is busy its bytes give way. The opener lowers its stream as it
  opens it. The acceptor cannot tell classes apart from the stream, so the
  link dispatcher hands every link connection a `LowerPriority` handle in
  its connect info, and `Tunnels1`'s handler lowers the stream it arrived on
  as it answers. The new priority applies from the stream's next write.
- **Flow control.** With tonic's default windows, one connection whose
  reader stopped reading (a paused download, a server stopped at a
  breakpoint, a page in a suspended tab) fills the HTTP/2 connection window
  every stream on the channel shares, and every other connection on it
  freezes. The tunnel channel takes a 1 GiB connection window
  (`TUNNEL_CONNECTION_WINDOW`) and a 1 MiB stream window
  (`TUNNEL_STREAM_WINDOW`): what a stalled connection buffers is bounded by
  its stream window, so it holds back only itself, and 1 MiB a round trip
  keeps a download moving over a slow route. A link's server cannot tell
  classes apart either, so it serves every link stream with these windows;
  the other classes lose nothing by the larger shared window. With 64 KiB
  windows the stalled-reader test freezes.

The class costs one more of the link's 64 bidirectional streams. A stream
per tunnelled connection was measured against and not needed: at 2% loss and
50 ms delay on the test network, a small request on one tunnel connection
took 212 ms alone and 229 ms beside a bulk transfer on another, well within
the three times its time alone that would have justified it.

**The Mac's socket hop** has the same exposure as the link: the app's calls
reach its daemon over the profile socket, one HTTP/2 connection per host
addressed. The client keeps a separate channel per device for tunnels on the
profile socket (`Socket::tunnel_channel`), with the same windows, and the
daemon serves every client connection on its local sockets with them (the
profile socket and agents' tools sockets, `serve_client` in
`crates/node/src/grpc.rs`), so a stalled preview connection
never freezes the app's other calls. On the phone the runtime calls the node
in memory, with no HTTP/2 hop between them.

## One listener, four front ends

`amux tunnel`, `amux forward`, `amux forward --socks` and the preview's
proxy are the same thing: accept a connection, open a tunnel, pump bytes.
`client::tunnels` holds it once, over `client::Client`, so both the CLI and
`crates/app-runtime` reach it:

- `Client::tunnels(host_id)` gives the device's `Tunnels`, whose `connect`
  opens one connection and answers once the device has made it.
- `Connection::pump` carries bytes both ways until both sides have
  finished, each side's end passed on as the other's, and either side
  failing resets the other: a listener's TCP connection gets a reset too,
  since a browser takes a body that ends with its connection for a whole
  one. `amux tunnel` ends with the device's side, as nothing but a process
  ending closes its stdout, and `ssh` waits for that. It flushes after each write: stdout is
  line-buffered, and SSH's binary key exchange would wait there forever.
- `forward` accepts on a listener and opens each connection at one host
  and port; `socks` answers SOCKS5 on each connection and opens whatever it
  names. Both keep serving when one connection fails and stop only when the
  listening socket does. A `Watch` is told of every connection as it opens
  or is refused, counts those still open, and ends them when its owner is
  done (a preview closed).

The SOCKS5 server is the subset a browser needs: no authentication (the
listener is on loopback), `CONNECT` only (anything else is "command not
supported"), and IPv4, domain and IPv6 addresses, passed to the device
unchanged. The device's refusal becomes the reply: `PERMISSION_DENIED` with
no reason is "not allowed", `FAILED_PRECONDITION` with no reason is
"refused", `INVALID_ARGUMENT` is "address not supported", and anything else,
an unreachable device or a lapsed plan included, is "host unreachable". So
the proxy is never an open one, though it checks nothing itself.

Every listener binds `127.0.0.1` and has no password and no check of who
connects: other software on the same device, another account on a shared Mac
included, can use one while it is open, as with `ssh -L`. The guide says so.

The terminal client has no preview; the guide points terminal users at
`amux forward`.

## The preview proxy

The app runtime (`crates/app-runtime/src/previews.rs`, through
`crates/app-bridge` to Swift and Kotlin) opens a proxy for a device:
`open_preview(host_id)` binds a SOCKS5 listener on `127.0.0.1` at a port the
system picks and answers a `PreviewProxy` with the preview's number and the
port (`ActResult::Preview` on the bridge); `close_preview` stops it and the
connections it carries. On the Mac the runtime reaches its daemon over the
profile socket, on the tunnel channel above; on the phone, in memory.

**Problems, in words.** The runtime keeps each preview's last failed
connection, cleared once a later one opens, and a pane shows it in place of
the web view's own error page (`preview_problem`, a `PreviewProblem` with a
title and a detail):

| `PreviewProblemKind` | From | Says |
| --- | --- | --- |
| `NothingListening` | `FAILED_PRECONDITION` with no reason | Nothing is running on the port: start the server, or ask the agent to. The commonest, since a workspace's stop hook can stop the dev server when its agent sleeps |
| `Unreachable` | No code (the transport failed), `HOST_UNREACHABLE`, `UNAVAILABLE`, `UNAUTHENTICATED` | The device can't be reached; the preview loads again once it is back |
| `PlanLapsed` | `PERMISSION_DENIED`, `PAYMENT_REQUIRED` | The device is reachable only through the relay, which needs a subscription; on the same network it connects directly |
| `TunnelsOff` | `UNIMPLEMENTED` | Previews are off on the device: switch on the experiment there |
| `NotTheDevice` | `PERMISSION_DENIED` with no reason | The page asked for a name that is not the device |
| `Failed` | Anything else (a reset, a bad address) | The device's or transport's own words |

**Suspension.** A web view's data store holds the proxy setting, so a
preview's port must never change while it is open. The listener closes when
the app is suspended (`previews_suspend`) and binds the same port again when
it runs (`previews_resume`), alongside the links; a port something else took
meanwhile is tried again every 250 ms until it is free, since another port
would not reach a web view holding this one. A listening socket that fails
any other way is bound again on the same port too. The phone closes every
link when it is backgrounded; while any preview in the process has a
connection open (`previews_live`), it holds them first for up to 25 s
(`suspending()` in each app's `RuntimeCoordinator`), within the roughly 30 s
of background time iOS grants, so a trip to the password manager mid-form
keeps the page's connections. The app waits, not the runtime, whose one
queue the app needs the moment it is back; somebody back within the wait
finds nothing suspended. A longer absence closes them as any suspension
does, and the page's next requests open new ones.

## Naming

A preview belongs to a workspace, not an agent, because the dev server
does: agents sharing a checkout share the server, the name, the cookies and
the storage, so a person signs in to their app once per workspace. Which
tabs are open belongs to the agent's chat.

`ui_view::preview_target` decides whether an agent has a preview: its row
(for a provider subagent, which is no workspace member, its parent's row)
carries a workspace entry with an id that is not still `creating`, and the
row's device answers tunnels. The target holds the device, the workspace id
(what web data is kept under), the workspace's name and its folder as a
label.

**The name** (`preview_name`) is `<folder>-<4 characters of the id>.localhost`:
`eager-beaver-7c2e.localhost`. The folder is the last component of the
workspace's root, lowercased, every run of characters that are not ASCII
letters or digits made one hyphen, with no leading or trailing hyphen; the
whole label is at most 63 characters, the folder cut to fit. A folder with
nothing usable in it (non-ASCII, or only symbols) is `workspace`. The folder
rather than the branch, since it is fixed for the workspace's life. The
suffix keeps two checkouts of one repository apart in the developer's own
browser and logs; inside the app, isolation comes from the per-workspace
data store and the per-device proxy. The name is derived from the row's id
and root, never stored.

A name under `.localhost` is the only thing a preview invents. Apple's web
views never send the literal `localhost`, `127.0.0.1` or `[::1]` to a proxy,
so the preview needs a name it can steer; a `.localhost` name keeps the
secure context browsers give plain HTTP on `localhost`, the device reads it
as loopback without a resolver, and the same address works in the
developer's own browser on that device.

What a person sees and types (`crates/ui-view/src/preview.rs`):

- **Chat links.** A link to `localhost`, a loopback address, `0.0.0.0` or
  `[::]` (dev servers often print `http://0.0.0.0:8000`) opens in the
  preview with its host re-pointed to the workspace's name
  (`preview_link`); a link under `.localhost` opens as written. Any other
  web link has "Open as Preview on <device>" in its menu, for developers
  with names of their own; its host joins the names the proxy carries.
- **Typed addresses** (`typed_address`): a port alone, `localhost`, a
  loopback address or a name under `.localhost` opens in the preview;
  anything else opens in the system browser. This keeps the app from being
  a general web browser, which would change its App Store age rating.
- **The address bar** (`shown_address`) shows the workspace's name as the
  `localhost` it stands for, `localhost:5173`, beside the workspace's
  label; the menu copies the real address.

## The apps' web views

### Mac and iPhone

One implementation serves both (`AmuxPreview`):

- **Web data per workspace.** A `WKWebsiteDataStore` made with the
  workspace id as its identifier, shared by that workspace's tabs, so the
  proxy setting, which belongs to the store, is opened with the first tab
  and closed with the last. Stores are removed only once the fleet has
  loaded and no row carries their id (settled rows count), so an empty
  fleet at launch never wipes sign-ins, and all an account's go when the
  account is removed from the phone; WebKit is touched on the main thread
  before the stores are listed, which crashes otherwise on some systems.
- **The proxy setting.** SOCKS5 at `127.0.0.1` and the runtime's port, with
  failover off, so a page that cannot reach the device fails rather than
  loading from somewhere else. Its match domains are `localhost`, which
  covers every name under it, and any name of the developer's own a tab
  opened as written.
- **Navigation.** A top-level navigation to a literal loopback address is
  cancelled and re-opened at the workspace's name, or, in an `.html` file,
  which has no workspace, opened as the same link in the chat would be. A
  mail link leaves the app; a page cannot open any other app.
- **The observer.** A script runs in every frame before the page's own and
  reports requests to literal loopback addresses: `fetch`,
  `XMLHttpRequest`, `WebSocket`, `EventSource`, and scripts, images and
  stylesheets that failed to load. It only watches. The first one a page
  makes shows the notice "This page is calling localhost:3000 directly,
  which reaches this iPhone, not desk.", with a link to the guide's section
  on the developer's fix; on a Mac, which blocks the call, it says so. A Mac
  that is the agent's own device says nothing, since the call reaches the
  server it means.
- **The Mac's content rule.** When the workspace is on another device, a
  content rule blocks requests to `localhost`, `127.x.x.x`, `[::1]` and
  `0.0.0.0`, so a hard-coded `localhost:3000` fails cleanly, with the
  notice, instead of silently reaching the developer's own copy of the
  server on the Mac. A workspace on the Mac itself goes through the same
  proxy and tunnel as any other, to its own daemon: one path. The phone
  needs no rule, since nothing of the developer's listens there.
- **Failures.** A failed load shows the proxy's last problem when that was
  about the page's own host and port, else the web view's own error in a
  sentence. Reload and the quiet retries load the address that failed: the
  web view still holds the page before it. A page whose process the system
  took away loads again, unless it has only just done so.
- **Dialogs.** `alert`, `confirm` and `prompt` draw as the system's own over
  the page, and on the Mac a file field opens the system's file picker; a
  web view draws none of these for itself there. Android's draws the dialogs,
  and leaves the picker to the app (`PageFilePick`).
- **App Transport Security.** Both apps' `Info.plist` allow insecure HTTP
  for `localhost` and its subdomains (`NSExceptionDomains`), with
  `NSAllowsLocalNetworking`. `http://myapp.test` therefore needs HTTPS on
  Apple.

The Mac shows a preview as a Browser tab in the tool window beside Review and
File, several at once, with a new tab that takes an address. The iPhone
shows it as a full-screen Browser route beside Review and File, one at a
time.

### Android

- **Proxy rules.** Chromium's implicit bypass list sends `localhost`,
  `*.localhost` and loopback addresses direct, so a plain proxy rule would
  carry nothing. Where the web view supports a reverse bypass, the rules
  list only what the proxy carries: `*.localhost` and a name of the
  developer's own. Elsewhere everything goes through the proxy except the
  three literal names, which needs `removeImplicitRules()` before those
  names are added: Chromium lets a later rule override an earlier one, and
  the implicit `<-loopback>` added last would send the literal names to the
  proxy too. SOCKS5 rather than SOCKS4, so the device resolves the names.
- **One live preview.** The proxy override is process-wide, so one preview
  is live at a time; leaving the Browser route clears it and closes the
  proxy.
- **A profile per workspace** (`androidx.webkit` multi-profile), named by
  the workspace id and deleted once no fleet row carries it.
- **A page whose process is gone** leaves a web view that can do nothing
  more, so a new one takes its place and Reload loads the page there.
- **Cleartext.** Release builds block plain HTTP; a network security
  config allows it for `localhost` and its subdomains alone, the counterpart
  of Apple's exception. Debug builds allow it everywhere.
- The same re-pointing of chat links and navigations, the same observer
  (reporting once per page load) and notice, and the same problems.

### Why literal loopback is never proxied

Inside a preview, `localhost`, `127.0.0.1` and `[::1]` reach the viewing
device, never the workspace's. WebKit cannot proxy them at all, and Android
keeps the same behaviour so a page works the same on every phone. A page
that hard-codes `http://localhost:3000` for its API therefore needs the
developer's one-line fix (a relative URL, the dev server's proxy, or an
address built from the page's own host), which then works everywhere. The
notice exists so the developer sees which request it was.

## `.html` files from the chat

An `.html` file an agent names opens as a page the app serves itself, with
no tunnel (`opens_as_page`); a link that names a line of it opens the source
there, as any other file's does. Every request the page makes, relative images, styles and
scripts included, is answered with `FileService.ReadFile` against the
agent's device, with the person's full read access as that call already
gives; each is cut at 64 MiB. The page's address carries the file's
absolute path (`page_url`; Windows paths as `/C:/…`), so the web view
resolves a relative URL against the file's folder by itself, and
`page_path` reads the path back. A root-relative URL (`/assets/x.png`, as
build output writes) resolves against the device's root and is not found;
the guide says so. Each file is served as its extension says (`page_mime`).

- **Apple** registers a `WKURLSchemeHandler` for its own scheme,
  `amux-page://file/<path>`, in a web view with a non-persistent data store.
- **Android** intercepts a reserved `https` host, `amux-page.invalid`,
  instead: under a custom scheme Chromium gives relative fetches and
  modules an opaque origin. `.invalid` never resolves, so nothing but the
  app answers it.

## Measured costs

Measured on the phone's single transport thread, in a debug build with both
channel ends in one process (`crates/app-bridge/tests/bridge.rs`, which
holds them to loose bounds):

| What | Measured |
| --- | --- |
| An act's round trip to the desk and back, alone | 0.87 ms |
| The same while a page loads through the preview at 955 MiB/s | 3.1 ms median, 57 ms worst |
| Memory for the tunnel channel | +1.1 MiB |
| Memory per idle tunnelled connection | about 140 KiB |
| Memory for a connection nobody reads while its server writes 64 MiB | +1.5 MiB, bounded by the stream window |

## Tests

| What | Where |
| --- | --- |
| Bytes both ways with either side finishing first, resets both ways, nothing listening, names not the device, agent callers, the experiment off, through the relay and the lapsed plan's refusal, the entry written and cleared with the switch, the workspace id shared in one checkout and kept across a restart, stalled readers each way holding up no other connection or call, the loss threshold, and the CLI's three front ends with a real `ssh` | `spec_tunnels` in [`crates/net-harness/tests/`](../crates/net-harness/tests/spec_tunnels.rs) |
| The proxy over SOCKS, its port kept across suspension and freed on close, and its problems | `crates/app-runtime/tests/previews.rs` |
| The measurements above | `crates/app-bridge/tests/bridge.rs` |
| The device's name rules and the names, links and addresses | Unit tests in `crates/node/src/api/host/tunnels.rs` and `crates/ui-view/src/preview.rs` |
| A phone opening an agent's `localhost` link and an `.html` report from a desk | The `phone-preview` journey (`journeys/topologies/phone-preview.json`) |
| A real Vite app on both phones: signing in through its proxied API, cookies, a hot update, the page after time in the background, and the notice for a literal loopback call | The `preview-vite` journey (`journeys/topologies/phone-preview-vite.json`), run by hand |

## Rejected alternatives

- **A proxy for the literal `localhost`.** Impossible on Apple's web views;
  measured on macOS and a real iPhone.
- **Routing literal loopback names on Android only.** Chromium can, but the
  same page would then work on one phone and not another, and the
  developer's one-line fix works everywhere.
- **Previews per agent.** Agents in one workspace share the dev server, and
  per-agent names made a person sign in again for each agent.
- **A stored random workspace id now.** It needs somewhere to write it for
  folders amux never made, a mint race, and a store reset would change
  every preview's name. It becomes right when workspaces get rows of their
  own ([workspaces](WORKSPACES.md#its-id)).
- **A random short id or the raw UUID as the name.** Hostnames are
  lowercase and reject `_`, a random id must be stored, and a raw UUID is
  unreadable where the developer does see it.
- **One experiment requiring another.** The registry has no such notion,
  and the tunnel and the CLI are useful without workspaces.
- **A name check in the preview proxy.** It cannot know what a name
  resolves to on the other device; the device is the one check.
- **Skipping the tunnel for a workspace on the Mac itself.** A second path
  for no visible gain.
- **Confining `.html` pages to a folder.** A page can read any file on the
  device and send it elsewhere, but so can the agent that wrote it, with no
  page at all. A limit would break pages that share files with a folder
  above and protect nobody from an agent that was misled.
- **A tab container on the phones.** One live browser is the phone's
  limit, and a route beside Review and File is enough.
- **A rig here that runs real frameworks' dev servers through a preview.**
  One proved the starters in the [user guide](guide/use/previews.md) in
  December 2026, in Chrome and in WebKit. It needs every framework's
  toolchain and the network, so no check could run it, and its pinned
  versions would only go stale. The Vite journey on the phones stays.
- **Listeners on the viewing device's own ports** for each of the device's.
  It works, but needs the ports known in advance, serves one device at a
  time, and collides with the developer's own servers on a Mac. It is what
  `amux forward` is, for whoever wants it.
- **Mapping to a different port number.** A hard-coded second port can
  never work.
- **A stand-in name outside `.localhost`, swapped in the bytes.** It loses
  the secure context, fails on compressed or encrypted bodies and on
  matches split across reads, and alters every other occurrence.
- **Discovering ports** by scanning, environment markers, project files or
  mirroring every listener. Unnecessary once names carry every port, and
  mirroring exposes the device's other local services.
- **Agents declaring ports through a tool.** Agents will not reliably
  reach for it, and waiting on one when a preview opens is the wrong
  latency.
- **One proxy on one port routing on a header or a path.** The browser
  picks the port before any header is sent.
- **Embedding another browser engine.** Not available to App Store apps on
  iOS worldwide.
- **A link per tunnel.** A link is the one QUIC connection between a pair
  of devices.
- **A QUIC stream per connection.** It needs a budget below the link's 64
  streams that refuses past it rather than waits
  ([channel authority and classes](PROTOCOL.md#channel-authority-and-classes)
  explains why a wait would close every link), and the shared channel met
  the loss threshold that would have called for it.
- **The browser extension as a preview client.** Chrome's proxy setting is
  browser-wide and would steer the developer's own `localhost`.
