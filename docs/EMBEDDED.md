# The embedded runtime

*For developers working on the Rust side of the iPhone and Android apps, or building another rich client on the same layer.*

A rich client needs three things from Rust: the chats and fleet it draws, a
runtime to read them from, and a way to call both from its own language. The
app layer splits those across four crates (plus `uniffi-bindgen` at build time):

| Crate | Owns |
| --- | --- |
| `app-values` | UniFFI value definitions for every app-layer request, reply, delta and settings type shared across Swift and Kotlin (alongside `wire`, `ui-state` and `ui-view`), and the code colouring an app draws with (`highlight_block`, `highlight_patch`, `highlight_file`), which needs no runtime |
| `app-runtime` | The chats and fleet over a local runtime: session and fleet drivers, views asked for by row key, changes gathered until the host's next main-thread turn, and the runtime values a host passes in and gets back |
| `app-embedded` | The daemon hosted in the client's own process: one installation with one profile per account, each with its identity, trust, store of replica rows, pairing, direct links and relay link; and `Phone`, the driver that steps its cores on the client's queue and confines its transport to one thread |
| `app-bridge` | The UniFFI bridge over both: `AmuxRuntime`, `AmuxProfile`, `AmuxChat`, typed methods and top-level stateless calls, `wake_fd` / `wait_wake` / `step`, ticketed acts, and the compiled library (`libamux_app.a` on Apple, `libamux_app.so` on Android and host JVM) |

The [iPhone app](IOS.md), the [Mac app](MAC.md) and the [Android app](ANDROID.md)
all build on this same embedded daemon (`app-embedded`), session runtime
(`app-runtime`) and UniFFI bridge (`app-bridge`), with `uniffi-bindgen`
generating typed Swift and Kotlin bindings from the same Rust API.

## The dependency rule

Nothing in `app-runtime` reaches the daemon. It talks to its runtime only
through the client library's `Client`, the same one the terminal uses: the
generated stubs over a profile's local socket on a desktop, and over the
profile's routes called in memory on the phone, where the node's router
carries a call addressed to another host to it just as the daemon behind a
socket does. Profiles are managed through the library's `Installation` the
same way: over the daemon's front door socket, or over the embedded front
door's service called in memory. A desktop app
attaches to the daemon on its machine (`runtime_attach`): the same
library, with `Phone` started without an installation (`Phone::attached`),
so there are no cores to step and the step only hands over what the
transport left. The phone hosts the installation (`runtime_start`);
either way the bridge reaches profiles only through the installation
seam.

`scripts/check-dependency-policy.py` (`just dependency-policy`) holds every
local edge to a fixed list:

| Crate | May depend on |
| --- | --- |
| `app-values` | `app-desk`, `ui-code`, `ui-state`, `ui-view`, `wire` |
| `app-runtime` | `app-values`, `client`, `ui-runtime`, `ui-state`, `ui-view`, `wire` |
| `app-embedded` | `analytics`, `app-runtime`, `client`, `log-file`, `node`, `os`, `wire` |
| `app-bridge` | `app-core`, `app-desk`, `app-driver`, `app-embedded`, `app-runtime`, `app-values`, `client`, `installer` (desktop only), `node`, `ui-state`, `ui-view`, `wire` |

`app-values` and `app-runtime` are also UI crates, which may not reach `node`,
`store`, `interpret` or `agent` directly or through anything
else, and no production crate may depend on test support.
`app-embedded` and `app-bridge` host the runtime in
process and are the deliberate exception to "no UI crate links the daemon".

What ships on a phone is checked from the other end too. `just
shipping-check` asks Buck2 for the graph of `app-bridge` on iOS and Android, as
each ships and as a driven build carries it, and fails if
`agent`, `interpret`, `acp-protocol`, `claude-protocol`, `codex-protocol`,
`installer`, `supervisor-core`, `uniffi_bindgen` or a
crate that exists for tests appears. `just mobile-check`
checks `node`, `client`, `ui-state`, `ui-runtime`, `app-runtime`,
`app-embedded` and `app-bridge` for the iOS device and simulator targets, and
`just android check` checks the same graph for Android.

## What a client reuses

- **Views.** Rows, ask cards, the overview, the composer, fleet cards and the
  review page are `ui-view` values, the same ones the terminal renders.
  A client draws them; it does not recompute grouping or phases. See
  [the chat vocabulary](CHAT_VOCABULARY.md) for what each one means.
- **Session and fleet drivers.** `ui-runtime`'s `Session` and `Fleet` hold the
  subscription, re-tail and reconnect, paging and acts. `AppRuntime` in
  `app-runtime` hosts them for one profile and adds what a host with its own
  main thread needs: a wake at most once per turn, and rows handed out by key.
- **The runtime.** `EmbeddedRuntime` in `app-embedded` is `node` started in
  process set to run no agents, so it hosts none and serves replicas of
  the agents on the machines it pairs with.
- **The values.** Everything a host passes in or gets back is a plain Rust
  value exported with UniFFI, with generated Swift and Kotlin bindings written
  at build time.

How a chat is opened and kept current against the local runtime is on
[the client page](CLIENT.md).

## Chats and the fleet

`AppRuntime::open` opens a profile's fleet and resolves once it has caught up
with the local runtime. `open_chat` resolves once the agent's snapshot and
the rows this device already holds are applied, so the host's first read is
correct even with the agent's host away.

A chat (`open_chat(agent)`) hands over the feed every client draws: only
the rows that draw, each placed in its run, finished turns folded to their
opener, steers, line and answer. Rows are handed out by id (an item's key, or
a turn's line or the running turn's earlier work), which never changes. It
reads the agent's chat by outline entries, opening with 24 of them, and the
window keeps at most 200 while the reader follows the newest row
(`CHAT_CAP`). It holds what the reader opened in one `FoldState`: turns by id
(`toggle_turn_id`, which reads a turn's work in behind when this device does
not hold it, and opens the running turn's `EarlierWork` row the same way),
runs and groups (`toggle_run`, `toggle_group`), and before each delta brings
that fold up to the session with `ui_view::settle_fold`, as every client
does: a turn that ends while the reader is in history stays open, and an
opened turn paged back in is read again. A turn opening or folding,
the running turn ending, and a page landing change the middle of the list, so
the ids move by splices (`KeysMoved::Splices`), each naming the row it
follows, the rows it removes and the rows it inserts, and a delta's rows are
every row inserted and every held row whose content moved. The host says
where its reader is with `Chat::follow`; while the reader is in history the
window stays put, arrivals are held apart and the frame's `arrivals_held`
says so. It reads the whole list again only when a delta hands over
`KeysMoved::Reload`, which a Reset does, and so does a return to the newest
row after more arrived than the window holds.

The host is told the fleet or a chat moved whenever it did, and at most once
until it takes that one's changes. However many updates land in between, the
host takes every changed key together on its next turn (`Coalescer`, in
`app-runtime/src/coalesce.rs`), so it reconfigures only the rows that
changed.

## The loop

The client owns the loop; Rust never calls into it. `Phone` in
`app-embedded` starts the installation with its profiles' daemon cores held
for stepping (`node::Cores`) rather than on threads of their own, and runs
links, channels, gRPC and the client streams on one confined tokio thread.
That thread posts what it decodes onto the cores' input queues, and every
input posted, like every view that moved and every act that ended, makes a
wake descriptor readable. The client watches the descriptor from one serial
queue and calls `step` there, which reads the descriptor empty and steps
every input waiting for every core, a batch per core at a time, on that
queue. So a core steps one thing at a time on the client's queue and
nowhere else, while its timers and jobs still run on the transport thread
and come back as inputs.

A call that waits for the cores to do something (starting, stopping, a
profile or chat opening) runs its work on the transport thread and steps the
cores on the calling thread meanwhile, so it never waits on a queue the
calling thread holds. `AmuxRuntime::step` answers a typed `Stepped` value
with what moved in each open fleet and chat as a delta, the profile list when
it moved, and the results of acts, each under the ticket its act returned when
it started and after the deltas of what it moved. On Android (and host JVM),
`AmuxRuntime::wait_wake` calls `libc::poll` over `wake_fd` and a per-runtime
stop latch that nothing reads, so Kotlin's wake watcher wakes on both updates
and shutdown without busy-polling, even when a step has just read the wake
descriptor empty.

## Profiles

`EmbeddedRuntime` is one installation with one profile per account, exactly
as a desktop daemon is. Its registry calls create, delete, bind and sign
out profiles by id, and every per-profile call names the profile it is for.

- **Bind** takes the opaque session token a sign-in produced, with the
  account service's address. From then on the profile holds that token,
  fetches relay credentials and keeps its relay link up. The client never talks to the account service on the
  profile's behalf; it borrows a bearer (`access_token`) for its own calls.
- **Source policy** (`set_source_policy`) says whether a profile keeps a
  source open for every agent it lists or only for the chats that ask.
- **Discovered** hands the whole set of machines the platform found on the
  local network to every profile. On iOS only the system may browse, and on
  Android discovery goes through `NsdManager`, so `EdgeOverrides::discovery`
  defaults to none on both mobile targets.

On Android, SELinux denies `link(2)` (`fs::hard_link`) on `app_data_file` for
untrusted apps. When `crates/link-layer/src/identity.rs` publishes a new `device.key`
on Android, it therefore uses `renameat2(RENAME_NOREPLACE)` instead of a hard
link to keep atomic create-without-overwrite semantics, falling back to an
OS-managed `flock(LOCK_EX)` lockfile check-and-rename on kernels or filesystems
that return `ENOSYS`, `EINVAL` or `EOPNOTSUPP`.

Pairing, unpairing and the list of devices go through the profile's
administration, as an attached app's do. Account state is a per-profile call; creating,
renaming, stopping and deleting agents on a paired machine go through the
profile's `AppRuntime`. `refresh_entitlement` asks the account
service what the account buys now, so a purchase lifts the relay's tier
without waiting for the next credential renewal.

A paired machine's offer of its account arrives in the step
(`sign_in_offers`); the profile's client accepts or declines it
(`answer_sign_in_offer`) and offers a machine this profile's account
(`offer_sign_in`). Each host's view lists each provider it has asked, by id
and name, with whether it is signed in and what an agent of it can do
(`providers`). A new agent names only its provider: the host picks which
Claude it runs, as its own settings choose.

## Seams

Nothing test-shaped is compiled into a product crate by default. Where a
harness needs to reach in, the crate exposes an ordinary, always-compiled
injection point:

- `EmbeddedRuntime::start_with` takes `EdgeOverrides` (where the relay link
  dials, local-network discovery, where direct links listen) and a clock.
  `start`, which the phone uses, passes the defaults and the system clock.
- `app-bridge`'s `debug-tools` feature (never a default) is what a driving
  build links. It lets `StartConfig.lan_bind` keep direct links on loopback
  and `StartConfig.relay_tcp` dial a served test relay's plaintext carrier. A
  shipping build ignores the two fields; `version()` reports `+debug-tools` when the feature is on, and the
  apps' scope audits and measured runs check it.

The machines on the other side of every test are the `net-harness` crate: real
daemons, one relay and a stand-in account service, driven in process by Rust
specs or out of process by `testnet serve`. See [the testnet page](TESTNET.md).

## Generated Swift and Kotlin bindings

Every value and object the bridge carries is derived with UniFFI across
`wire`, `ui-state`, `ui-view`, `app-values`, `app-core`, `app-desk` and
`app-bridge`. At build time,
`crates/uniffi-bindgen` reads `build/uniffi.toml` and generates the Swift and
Kotlin sources directly as Buck2 build outputs — neither generated binding set
is committed:

- **Apple (`//apps/apple/Packages/AmuxCore:uniffi-swift`):** splits the
  generated bindings into value types (`AmuxValues`, usable by storybooks and
  wording tests without linking Rust), what the apps' cores show and take
  (`AmuxAppCore`, the same way), and bridge wrappers (`AmuxBridge`, linked
  against `libamux_app.a`). `AmuxAppCore` is a module of its own because some
  of its names are also in `AmuxValues`.
- **Android (`//apps/android/core/values:uniffi-kotlin`):** generates the
  pure-JVM value types in `:core:values` and the JNA bridge bindings
  (`amux_bridge.kt`) in `:core:runtime`, loaded against `libamux_app.so`.

Push notifications decode small JSON payloads inside the standalone
notification extension (`apps/apple/Packages/AmuxPush/Sources/AmuxPush/Said.swift`)
and Android `:push` (`apps/android/push/src/main/kotlin/sh/amux/push/Said.kt`)
without linking Rust; both are verified against the daemon's sealed-push
fixtures (`apps/apple/Packages/AmuxPush/Tests/AmuxPushTests/Fixtures/sealed-pushes.json`).

Some view values hold wire types. Those protobuf types are generated with
UniFFI derives so they cross directly: `VIEW_VALUES` in
`crates/xtask/src/main.rs` names them, and `just protobuf` (`xtask codegen`)
regenerates the committed wire code with those derives. Adding a wire type to
a view value means adding it there.

## The UniFFI bridge in outline

Everything crosses in UniFFI's binary wire format rather than JSON strings,
with generated Swift and Kotlin classes and typed `Result` / `BridgeError`
error propagation. A panic aborts the app: every library built for an app has
`panic = "abort"`. Reads return at once. An act that waits returns a `u64`
ticket at once, and its typed `ActAnswer` comes back from a later
`AmuxRuntime::step` under that ticket (with `ActAnswer::Err` on failure);
nothing in the library calls into the client.

Every handle is a UniFFI `Object` (`Arc<AmuxRuntime>`, `Arc<AmuxProfile>`,
`Arc<AmuxChat>`) with typed methods directly on the object, and stateless
helpers are top-level UniFFI functions in `app-bridge`. Adding an operation
means adding a method or function to `crates/app-bridge/src/lib.rs`, and
`uniffi-bindgen` regenerates the Swift and Kotlin entry points on the next
build.

| Surface | Handle | What it covers |
| --- | --- | --- |
| Top-level functions | none | Shared rules applied to values the app holds (`agent_name_problem`, `new_agent_settings`, `new_agent_pick`, `form_problems`, `ask_init`, `ask_reduce`, `command_matches`, `pastes_as_attachment`, `attachment_limit`, `onboarding_next`, `version`, `bytes_received`; a preview's names and addresses, `preview_link`, `typed_address` and `shown_address`, and an `.html` page's, `page_url`, `page_path` and `opens_as_page`; [tunnels](TUNNELS.md)), a desktop app's first call (`install`, [the installer](../crates/installer/src/lib.rs)), the Mac app's `check_for_update`, and the phone apps' calls on the account service (`account_request`, `subscriptions_page`; [the cloud page](CLOUD.md)); those three block |
| `AmuxRuntime` | `Arc<AmuxRuntime>` | The installation: `runtime_start` (hosted) or `runtime_attach` (a daemon on this machine) and `stop`, `wake_fd` / `wait_wake` / `interrupt_wake` / `step`, `feed` (lifecycle: foreground, background, suspending, network changed; suspending closes every preview's listener, which binds its port again on resume), `open_profile`, source policy, discovered machines, product analytics, cancelling sign-in, and ticketed registry acts (`create_profile`, `delete_profile`, `bind`, `sign_in`, `sign_out`, bearers, host id, notifications, entitlement refresh, `trusting_profiles`, installation settings, web sign-in link) |
| `AmuxProfile` | `Arc<AmuxProfile>` | One profile open on screen and its fleet: `open_chat`, `close`, `id`, fleet snapshots/cards/headers/filters/folds/foreground/onboarding, and ticketed profile acts (`pair`, which asks a device and follows the ask, and `show_code`, which holds a code open, roster, sign-in offers, setting up, creating agents, pinning folders, catalogue, renaming, settling and deleting agents, dumps, and `submit_report` with its frozen frame bytes), and previews: `preview_target` (where an agent's pages are previewed, if anywhere), `preview_workspaces` (every workspace id a fleet row carries, for removing web data no workspace owns; none once the profile has shut), `open_preview` (ticketed, answered `ActResult::Preview` with the proxy's port), `close_preview` and `preview_problem` |
| `AmuxChat` | `Arc<AmuxChat>` | One open chat and its open review page: `close`, `id`, chat snapshots, rows by key, folding runs/groups/turns, `follow`, kept drafts, forgetting inputs, attachment refusals and retries, review choices/anchors/pages, ticketed chat acts (sending, commands, answering asks, settings, withdrawing, steering, resending, interrupting, stopping jobs, resuming, paging, review page edits and rounds, and `page_file`, a file an `.html` page asked for, answered `ActResult::PageFile`), and raw attachment bytes (`put_blob`, `blob`). Review page changes arrive in chat deltas, and the composer's review chip comes with the frame |
| `AmuxFiles` | `Arc<AmuxFiles>` | One look through a host's files, opened with `AmuxProfile::open_files` for an agent or for the host alone ([files](FILES.md)): `shutdown`, `id`, `begin`, opening and closing folders, `refresh`, `search` and `search_from`, reading a file, the choices for a new agent's folder, and the marks of what the agent changed. What moved arrives as `FilesDelta`s |
| `DeskApp` | `Arc<DeskApp>` | The desktop app's whole core ([`app-core`](../crates/app-core/src/lib.rs)), started on a daemon with `desk_start`; no app runs it yet. The main thread calls `send` and `host` and has what changed in the same turn, as a `DeskChanges`: the first `take` has the whole screen in `opened`, and each later one what moved of the window's frame and of what every app shows (`SharedMoved`), then the effects only the platform can carry out. One thread of the app's own loops over `wait_wake` and `pump`, and the main thread calls `take` when `pump` says so. `file_read`, `kept` and `blob` carry a file's bytes, what the app keeps on this device, and a picture's bytes, and `stop` ends the wait. The Swift side is `AmuxDesk` and its mirror `AmuxMirror` ([the iPhone page](IOS.md#packages)) |

The lifecycle nests: start or attach the runtime, open a profile, open chats on
it; close every chat before its profile and every profile before stopping the
runtime.

```rust
let rt = runtime_start(config)?;
// or, on a desktop: install(options)?, then let rt = runtime_attach(attach)?;
// watch rt.wake_fd() (Apple) or block in rt.wait_wake(timeout_ms) (Android);
// call rt.step() when readable
let profile = rt.open_profile(profile_id)?;
let chat = profile.open_chat(agent_key)?;
// ...
chat.close();
profile.close();
rt.stop();
```

Every call, its arguments and its threading are exported by
[`app-bridge`](../crates/app-bridge/src/lib.rs) via UniFFI.

## Building the bridge

The bridge is `app-bridge` built as `libamux_app.a` (Apple) or `libamux_app.so`
(Android/JVM), with Swift and Kotlin bindings generated by `uniffi-bindgen`. On
the Apple platforms Buck2
builds it in the configuration each app build needs, and the Swift that
imports it links the static library and its link arguments (ring's C
among them) directly, so no XCFramework is assembled
(`apps/apple/Packages/AmuxCore/BUCK`, `bridge()` in `apps/apple/defs.bzl`):

- A Debug or Measured app links the simulator's or the phone's build with
  `debug-tools` under the `phone-dev` profile (`release` without LTO, so a
  Rust edit rebuilds quickly), force-loaded so the driving tools' entry
  points stay in. The package suites link the same.
- A Release app links the build without `debug-tools` under the `release`
  profile (fat LTO, one codegen unit, `panic = "abort"`, optimised for
  speed), and the app links with `-no_exported_symbols` so the linker can
  dead-strip the bridge. `just ios scope-audit` refuses a Release app that
  loads SQLite from the system rather than carrying the bridge's.
- The Mac app links the macOS build the same way.

A simulator build and a device build are different configurations of the
same targets, so neither invalidates the other.

On Android, Buck2 builds `app-bridge` as `libamux_app.so` in the
configuration each build needs, on a Linux worker: with `debug-tools` under
`phone-dev` for the debug APK, without them under `release` for the release
builds and the bundle, and for the Linux host for the JVM unit tests (see
[the Android page](ANDROID.md#rust-core-and-uniffi-bridge), and `just android
scope-audit` for what the shipping library must not carry).

## Tests

| Command | What it proves |
| --- | --- |
| `just test-crate app-runtime` | The phone's report carries the records and no word of the chat on screen; the host is woken once however many updates land and hears them as one delta; a host's keys moved only by deltas follow the window through every seeded schedule of the client model, and through a trim to the cap; new rows arrive above the newest held and older ones below the oldest, each handed over with its row; folded runs and the chat frame read as the views say; a settings pick reaches the agent |
| `just test-crate app-embedded` | A phone pairs by comparing a number and reads a machine's agents from its own rows; relinks when its browser finds the machine again; each account is a profile and only the resumed one holds a relay link; a signed-in phone reaches its hosts over the relay; a report carries the runtime's log, masked |
| `just test-crate app-bridge` | Bridge handle lifecycle, `debug-tools` gating, and end-to-end flows over the UniFFI API (`tests/bridge.rs`): pairing by asking and by link, fleet and chat deltas, answering asks, paging, review page deltas, stop clean-mark, suspend checkpoint, network-change recovery, attached-mode reconnects, device-flow sign-in cancel, syntax-highlighted code rows, and core confinement |
| `just android unit` | Through `app-bridge` on the host JVM (`NativeBridgeJvmTest`): starting `EmbeddedRuntime`, watching `wake_fd` via `CoreLoop`, opening a profile, receiving initial deltas and resolving async tickets, alongside all Kotlin JVM and Robolectric suites |
