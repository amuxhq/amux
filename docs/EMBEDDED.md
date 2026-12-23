# The embedded runtime

*For developers working on the Rust side of the Mac, iPhone and Android apps, or building another rich client on the same layer.*

A rich client needs four things from Rust: the app state and screens it draws, a
driver to carry its daemon calls, an in-process daemon on mobile, and a UniFFI
bridge to call them from Swift or Kotlin. The app layer splits those across
seven crates (plus `uniffi-bindgen` at build time):

| Crate | Owns |
| --- | --- |
| `app-core` | What all four clients decide, as plain state stepped by inputs with nothing in it that waits: chats, fleet, asks, reviews, files, previews, terminals, devices, settings, setup and usage |
| `app-desk` | The Mac app's core (`DeskCore`) over `app-core`: window, sidebar, tool tabs, navigation history, menus and keyboard shortcuts |
| `app-phone` | The iPhone and Android apps' core (`PhoneCore`) over `app-core`: tabs, navigation stacks, sheets and system Back handling |
| `app-driver` | Runs any `app-core` app against a daemon: `Driver` makes the gRPC/in-memory calls through `client` and posts replies; `Runner` holds the core and driver behind one lock for main-thread intents and core-thread pumping, for native apps that keep a copy of the screen; `Owned` holds them on one thread, for clients in Rust that read the screen where it is |
| `app-values` | UniFFI value definitions shared across Swift and Kotlin (start/attach config, lifecycle, account requests, installer/update types, terminal helpers), the code colouring an app draws with (`highlight_block`, `highlight_patch`, `highlight_file`), and re-exported scaffolding for `app-desk` and `app-phone` so storybooks draw without linking the runtime |
| `app-embedded` | The daemon hosted in the phone's own process: one installation with one profile per account, each with its identity, trust, store of replica rows, pairing, direct links and relay link; and `Phone`, the driver that steps its cores on a wake descriptor and confines its transport to one thread |
| `app-bridge` | The slim UniFFI bridge over `DeskApp`, `PhoneApp` and `ReadFile`, top-level stateless calls (`version`, `bytes_received`, `previews_live`, `page_url`, `page_path`, `page_may_go`, `install`, `check_for_update`, `account_request`), and the compiled library (`libamux_app.a` on Apple, `libamux_app.so` on Android and host JVM) |

The [Mac app](MAC.md) runs `DeskApp` attached to the machine's daemon; the
[iPhone app](IOS.md) and [Android app](ANDROID.md) run `PhoneApp` over the
embedded daemon (`app-embedded`). All three link `app-bridge`, with
`uniffi-bindgen` generating typed Swift and Kotlin bindings from the same Rust
API.

## The dependency rule

Nothing in `app-core`, `app-desk`, `app-phone`, `app-driver` or `app-values`
reaches the daemon. The cores (`app-core`, `app-desk`, `app-phone`) are pure
state machines with no async runtime, socket or lock. `app-driver` talks to a
daemon only through `client::Installation` and `client::Client`, the same seam
the terminal client (`app-term` / `tui`) uses: generated stubs over the daemon's
front door and profile sockets on a desktop (`desk_start` / `attach_desk`), and
over the embedded installation's routes called in memory on a phone
(`phone_start`), where the node's router carries calls addressed to another host
to it just as a desktop daemon does.

`scripts/check-dependency-policy.py` (`just dependency-policy`) enforces these
architectural boundaries:

| Crate | Local workspace dependencies |
| --- | --- |
| `app-core` | at most `attachments`, `highlight`, `ui-code`, `ui-format`, `ui-state`, `wire` |
| `app-desk` | at most `app-core` |
| `app-phone` | at most `app-core` |
| `app-driver` | `app-core`, `client`, `wire` |
| `app-values` | `app-core`, `app-desk`, `app-phone`, `ui-code`, `ui-format`, `ui-state`, `wire` |
| `app-embedded` | `analytics`, `app-values`, `client`, `log-file`, `node`, `os`, `settings`, `wire` |
| `app-bridge` | `app-core`, `app-desk`, `app-driver`, `app-embedded`, `app-phone`, `app-values`, `client`, `installer` (desktop only), `node`, `tls`, `ui-format`, `wire` |

`app-core`, `app-desk`, `app-phone`, `app-driver` and `app-values` are UI
crates, which may not reach `node`, `store`, `interpret` or `agent` directly or
through anything else, and no production crate may depend on test support
(`app-test`, `app-world`, `desk-stories`, `phone-stories`, etc.). `app-embedded`
and `app-bridge` host the runtime in process and are the deliberate exception to
"no UI crate links the daemon".

What ships on a phone is checked from the other end too. `just shipping-check`
asks Buck2 for the graph of `app-bridge` on iOS and Android, as each ships and
as a driven build carries it, and fails if `agent`, `interpret`, `acp-protocol`,
`claude-protocol`, `codex-protocol`, `installer`, `supervisor-core`,
`uniffi_bindgen` or a crate that exists for tests appears. `just mobile-check`
checks `app-bridge` and every crate beneath it (`node`, `client`, `ui-state`,
`ui-format`, `app-core`, `app-desk`, `app-phone`, `app-driver`, `app-values`,
`app-embedded`) for the iOS device and simulator targets, and `just android check`
checks the same graph for Android.

## What a client reuses

- **Core state and views.** `app-core` owns the fleet, chats, rows, folds, ask
  cards, composer, overview, review pages, file trees, previews, terminals,
  devices, settings, setup and usage. Clients mirror the screen parts it hands
  over (`AmuxMirror` on Apple, `:core:mirror` on Android) rather than
  recomputing state or grouping. See [the chat vocabulary](CHAT_VOCABULARY.md)
  for what each chat place means.
- **Formatting and highlighting.** `ui-format` provides feature-free formatting
  values (markdown blocks, code tokens, patch hunks, file links, terminal cells,
  message segments, draft runs, in-file search and code scopes), and `ui-code` /
  `app-values` provide syntax highlighting (`highlight_block`, `highlight_patch`,
  `highlight_file`).
- **The driver.** `app-driver`'s `Driver` and `Runner` carry every daemon call
  and stream subscription the core asks for, coalesce pending changes until the
  native main thread takes them, and wake the native core thread when replies
  arrive.
- **The embedded daemon.** `EmbeddedRuntime` in `app-embedded` is `node` started
  in process set to run no agents, so it hosts none and serves replicas of the
  agents on the machines it pairs with.
- **The values.** Everything a host passes in or gets back is a plain Rust
  value exported with UniFFI, with generated Swift and Kotlin bindings written
  at build time.

How a chat is opened and kept current against the local runtime is on
[the client page](CLIENT.md).

## Screens, changes and the loop

Every native app follows the same two-thread model, driven by
[`app_driver::Runner`](../crates/app-driver/src/lib.rs); Rust never calls into
Swift or Kotlin:

- **The main thread** hands user gestures to `send` (`DeskApp::send` /
  `PhoneApp::send`) and platform news to `host` (`DeskApp::host` /
  `PhoneApp::host`). Both return everything that changed in the same turn
  (`DeskChanges` or `PhoneChanges`): either the whole initial screen (`opened`)
  or incremental updates to the window/phone frame and shared pages/chats
  (`SharedMoved`), followed by platform `Effect`s only the OS can carry out
  (reading a picked file, writing kept state, opening a URL or system settings,
  playing a sound, talking to the app store, etc.).
- **One background core thread**, owned by the native side (`AmuxDesk` /
  `AmuxPhone` on Apple, `PhoneCore` in `:core:mirror` on Android), loops over
  `wait_wake(timeout_ms)` and `pump()`. When `pump()` returns `true` (daemon
  replies, streams or timers moved the core), it posts a turn to the main thread
  to call `take()` and apply the returned changes to the mirror (`DeskMirror` /
  `PhoneMirror`).
- **Any thread** may answer asynchronous platform reads (`file_read`, `kept`),
  read cached attachment/image bytes (`blob`), or fetch a `ReadFile` handle
  (`file`) whose `code()`, `prose()`, `scopes()` and `find()` run off the main
  thread.

On the phone, `PhoneApp` additionally owns the embedded installation:
`phone_start` starts `app_embedded::Phone` (which confines links, channels,
gRPC and client streams to one tokio thread) and spawns an internal
`amux-installation` thread that waits on `Phone::wake_fd()` beside a `StopLatch`
and calls `Phone::step()`. Nothing native has to drive the installation's cores;
the native side only drives `PhoneApp::wait_wake` / `PhoneApp::pump` and
forwards OS lifecycle, background push wakes, and local-network discovery
(`lifecycle`, `warm`, `discovered`).

A chat opened by `app-core` hands over the feed every client draws: only the
rows that draw, each placed in its run, finished turns folded to their opener,
steers, line and answer. Rows are identified by stable keys, paged by outline
entries (opening with 24 and keeping a bounded window while following), and
updated incrementally when turns fold, end, or page in. While the reader is in
history, arrivals are held apart until they return to the newest row.

## Profiles

`EmbeddedRuntime` is one installation with one profile per account, exactly as a
desktop daemon is. Its registry calls create, delete, bind and sign out profiles
by id, and every per-profile call names the profile it is for. `app-core`'s
accounts and devices features drive those calls through `app-driver` and
`client::Installation`.

- **Bind** takes the opaque session token a sign-in produced, with the account
  service's address. From then on the profile holds that token, fetches relay
  credentials and keeps its relay link up.
- **Source policy** (`list_sources`) says whether a profile keeps a source open
  for every agent it lists or only for the chats that ask. During a background
  push wake (`PhoneApp::warm`), the phone switches to on-demand sources so only
  the notified agent's replica is pulled, and restores listed sources on the
  next `Lifecycle::Foreground`.
- **Discovered** (`PhoneApp::discovered`) hands the whole set of machines the
  platform found on the local network to every profile. On iOS only the system
  may browse, and on Android discovery goes through `NsdManager`, so
  `EdgeOverrides::discovery` defaults to none on both mobile targets.

On Android, SELinux denies `link(2)` (`fs::hard_link`) on `app_data_file` for
untrusted apps. When `crates/link-layer/src/identity.rs` publishes a new
`device.key` on Android, it therefore uses `renameat2(RENAME_NOREPLACE)` instead
of a hard link to keep atomic create-without-overwrite semantics, falling back
to an OS-managed `flock(LOCK_EX)` lockfile check-and-rename on kernels or
filesystems that return `ENOSYS`, `EINVAL` or `EOPNOTSUPP`.

Pairing, unpairing, sign-in offers across paired devices, provider catalogues,
entitlement refreshes, creating/renaming/settling/deleting agents, and debug
reports all flow through `app-core` and `app-driver` over the profile's
services, identically on desktop and mobile.

## Seams

Nothing test-shaped is compiled into a product crate by default. Where a
harness needs to reach in, the crate exposes an ordinary, always-compiled
injection point:

- `EmbeddedRuntime::start_with` takes `EdgeOverrides` (where the relay link
  dials, local-network discovery, where direct links listen) and a clock.
  `start`, which the phone uses, passes the defaults and the system clock.
- `app-bridge`'s `debug-tools` feature (never a default) is what a driving
  build links. It lets `StartConfig.lan_bind` keep direct links on loopback,
  `StartConfig.relay_tcp` dial a served test relay's plaintext carrier, and
  `StartConfig.relay_quic` / `relay_root` dial a served test relay over QUIC. A
  shipping build ignores those fields; `version()` reports `+debug-tools` when
  the feature is on, and the apps' scope audits and measured runs check it.

The machines on the other side of live-daemon tests are the `net-harness` crate:
real daemons, one relay and a stand-in account service, driven in process by
Rust specs or out of process by `testnet serve`. See [the testnet page](TESTNET.md).
Deterministic core tests run `DeskCore`, `PhoneCore` and `TermCore` in memory
against `app-world` (`crates/app-world`).

## Generated Swift and Kotlin bindings

Every value and object the bridge carries is derived with UniFFI across `wire`,
`ui-state`, `ui-format`, `app-values`, `app-core`, `app-desk`, `app-phone` and
`app-bridge`. At build time, `crates/uniffi-bindgen` reads `build/uniffi.toml`
and generates the Swift and Kotlin sources directly as Buck2 build outputs —
neither generated binding set is committed:

- **Apple (`//apps/apple/Packages/AmuxCore:uniffi-swift`):** splits the
  generated bindings into core types (`AmuxAppCore`, covering `wire`,
  `ui-state`, `ui-format`, `app-core`, `app-desk`, `app-phone`), app-layer
  value types (`AmuxValues`, usable by storybooks and wording tests without
  linking the runtime), and bridge wrappers (`AmuxBridge`, linked against
  `libamux_app.a`).
- **Android (`//apps/android/core/values:uniffi-kotlin`):** generates the
  pure-JVM value and bridge bindings (`amux_wire.kt`, `amux_ui_state.kt`,
  `amux_ui_format.kt`, `amux_values.kt`, `amux_app_core.kt`, `amux_app_desk.kt`,
  `amux_app_phone.kt`, `Values.kt`, `amux_bridge.kt`) in `:core:values`, with
  `libamux_app.so` loaded by `:core:runtime` / `:app`.

Push notifications decode small JSON payloads inside the standalone
notification extension (`apps/apple/Packages/AmuxPush/Sources/AmuxPush/Said.swift`)
and Android `:push` (`apps/android/push/src/main/kotlin/sh/amux/push/Said.kt`)
without linking Rust; both are verified against the daemon's sealed-push
fixtures (`apps/apple/Packages/AmuxPush/Tests/AmuxPushTests/Fixtures/sealed-pushes.json`).

Some core and view values hold wire types. Those protobuf types are generated
with UniFFI derives so they cross directly: `VIEW_VALUES` in
`crates/xtask/src/main.rs` names them, and `just protobuf` (`xtask codegen`)
regenerates the committed wire code with those derives. Adding a wire type to
an exported value means adding it there.

## The UniFFI bridge in outline

Everything crosses in UniFFI's binary wire format rather than JSON strings,
with generated Swift and Kotlin classes and typed `Result` / `BridgeError`
error propagation. A panic aborts the app: every library built for an app has
`panic = "abort"`. Nothing in the library calls into the client.

Every stateful handle is a UniFFI `Object` (`Arc<DeskApp>`, `Arc<PhoneApp>`,
`Arc<ReadFile>`) with typed methods directly on the object, and stateless
helpers are top-level UniFFI functions in `app-bridge` (plus formatting and
highlighting helpers in `ui-format`, `app-core` and `app-values`). Adding an
operation means adding a method or function to
[`crates/app-bridge/src/lib.rs`](../crates/app-bridge/src/lib.rs) or
[`crates/app-bridge/src/core.rs`](../crates/app-bridge/src/core.rs), and
`uniffi-bindgen` regenerates the Swift and Kotlin entry points on the next
build.

| Surface | Handle | What it covers |
| --- | --- | --- |
| Top-level functions | none | Build and transport counters (`version`, `bytes_received`, `previews_live`), `.html` page address rules (`page_url`, `page_path`, `page_may_go`; [tunnels](TUNNELS.md)), the Mac app's installer and self-updater (`install`, `check_for_update`; [the installer](../crates/installer/src/lib.rs)), and the apps' account-service client (`account_request`; [the cloud page](CLOUD.md)); the last three block on a shared Tokio runtime |
| `DeskApp` | `Arc<DeskApp>` | The desktop app's core (`DeskCore`, powering the [Mac app](MAC.md)), started against the local daemon with `desk_start(config, opened_for_ask)`. Main thread: `send(DeskIntent)`, `host(HostNews)`, `take()` (each returning `DeskChanges`). Core thread: `wait_wake(timeout_ms)` and `pump()`. Any thread: `file_read`, `kept`, `blob`, `file` (returning `Arc<ReadFile>`), and `stop`. Wrapped on Apple by `AmuxDesk` (`Desk`) and `DeskMirror` in `AmuxMirror` |
| `PhoneApp` | `Arc<PhoneApp>` | The phone app's core (`PhoneCore`, powering the [iPhone](IOS.md) and [Android](ANDROID.md) apps) over the embedded installation, started with `phone_start(StartConfig, PhoneConfig)`. Main thread: `send(PhoneIntent)`, `host(HostNews)`, `take()` (each returning `PhoneChanges`). Core thread: `wait_wake(timeout_ms)` and `pump()`. Any thread: `lifecycle(Lifecycle)`, `warm(host, agent, in_background, timeout_ms)`, `discovered(Vec<Found>)`, `file_read`, `kept`, `blob`, `file`, and `stop`. Wrapped by `AmuxPhone` (`Phone`) / `PhoneMirror` on iOS and `PhoneCore` / `PhoneMirror` in `:core:mirror` on Android |
| `ReadFile` | `Arc<ReadFile>` | A read file's handle returned by `DeskApp::file` / `PhoneApp::file`: `text()`, `bytes()`, `code()` (`HighlightedCode`), `prose()` (`Markdown`), `scopes()` (`Vec<CodeScope>`), and `find(words)` (`FoundInFile`). Holding it costs nothing, so apps run highlighting, prose parsing and search off the main thread |

```rust
// Phone (iOS / Android):
let app = phone_start(start_config, phone_config)?;
// On the main thread: take() returns the initial PhoneChanges (`opened`),
// then send(intent) / host(news) return synchronous changes and effects.
// On a background thread: loop on app.wait_wake(-1) and app.pump(); when
// pump() returns true, schedule main thread to call app.take().
app.stop();

// Desktop (Mac):
install(install_options)?;
let app = desk_start(attach_config, opened_for_ask)?;
// Same main-thread send/host/take + core-thread wait_wake/pump loop.
app.stop();
```

Every call, its arguments and its threading are exported by
[`app-bridge`](../crates/app-bridge/src/lib.rs) via UniFFI.

## Building the bridge

The bridge is `app-bridge` built as `libamux_app.a` (Apple) or `libamux_app.so`
(Android/JVM), with Swift and Kotlin bindings generated by `uniffi-bindgen`. On
the Apple platforms Buck2 builds it in the configuration each app build needs,
and the Swift that imports it links the static library and its link arguments
directly, so no XCFramework is assembled (`apps/apple/Packages/AmuxCore/BUCK`,
`bridge()` in `apps/apple/defs.bzl`):

- A Debug or Measured app links the simulator's or the phone's build with
  `debug-tools` under the `phone-dev` profile (`release` without LTO, so a
  Rust edit rebuilds quickly), force-loaded so the driving tools' entry
  points stay in. The package suites link the same.
- A Release app links the build without `debug-tools` under the `release`
  profile (fat LTO, one codegen unit, `panic = "abort"`, optimised for
  speed), and the app links with `-no_exported_symbols` so the linker can
  dead-strip the bridge. `just ios scope-audit` refuses a Release app that
  loads SQLite from the system rather than carrying the bridge's.
- The Mac app links the macOS build the same way; bridge-free targets such as
  the Mac storybook link `AmuxValuesArchive` (`app-values` alone, with the code
  highlighter and no runtime).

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
| `just test-crate app-core` | Pure core state, feed folding, view goldens, asks, reviews, subagents, runs and usage across all agent kinds |
| `just test-crate app-desk` | Every Mac app feature and workflow (`DeskCore`) stepped deterministically against `app-world` (chats, fleet, sidebar, tabs, reviews, files, previews, terminals, devices, settings, setup, updates, usage, reports, crashes) |
| `just test-crate app-phone` | Phone app stack navigation, tabs, sheets, notices, files, previews and background/service flows (`PhoneCore`) against `app-world` |
| `just test-crate app-driver` | `Driver` and `Runner` wiring against real daemons, hosted installations and preview proxies (`tests/daemon.rs`, `driver.rs`, `hosted.rs`, `node.rs`, `proxy.rs`) |
| `just test-crate app-embedded` | A phone pairs by comparing a number and reads a machine's agents from its own rows; relinks when its browser finds the machine again; each account is a profile and only the resumed one holds a relay link; a signed-in phone reaches its hosts over the relay; a report carries the runtime's log, masked |
| `just test-crate app-bridge` | `DeskApp` wake-driven loop against a real `net-harness` daemon (`tests/desk.rs`), and end-to-end seam parity checks (`tests/seam.rs`) asserting identical observable outcomes between `app-world` (`TestApp<DeskCore>`) and real `net-harness` daemons via `attach_desk` |
| `just android unit` | Kotlin mirror and core-loop tests (`PhoneCoreTest`, `MirrorTest` in `:core:mirror`), `PhoneShellTest` in `:shell`, and all Kotlin JVM and Robolectric suites |
