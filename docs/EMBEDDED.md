# The embedded runtime

*For developers working on the Rust side of the iPhone and Android apps, or building another rich client on the same layer.*

A rich client needs three things from Rust: the chats and fleet it draws, a
runtime to read them from, and a way to call both from its own language. The
app layer splits those across five crates:

| Crate | Owns |
| --- | --- |
| `app-runtime` | The chats and fleet over a local runtime: session and fleet drivers, views asked for by row key, changes gathered until the host's next main-thread turn, and the values a host passes in and gets back |
| `app-embedded` | The daemon hosted in the client's own process: one installation with one profile per account, each with its identity, trust, store of replica rows, pairing, direct links and relay link; and `Phone`, the driver that steps its cores on the client's queue and confines its transport to one thread |
| `app-bridge` | The language-neutral bridge over both: `AmuxRuntime`, `AmuxProfile`, `AmuxChat`, JSON in and out, the wake descriptor and step, and ticketed acts |
| `app-ffi` | The C ABI facade over `app-bridge` for Apple clients: exported `amux_*` functions, opaque handles, the `staticlib`, and the header `cbindgen` generates |
| `app-jni` | The JNI facade over `app-bridge` for the Android app and host JVM tests: monotonic 64-bit handle tables, a poll over the wake descriptor and a stop latch, `BridgeException` translation, and the `cdylib` (`libamux_app.so`) |

The [iPhone app](IOS.md) and the [Android app](ANDROID.md) both build on this
same embedded daemon (`app-embedded`) and session runtime (`app-runtime`),
differing only in their thin language facade (`app-ffi` vs `app-jni`).

## The dependency rule

Nothing in `app-runtime` reaches the daemon. It talks to its runtime only
through the client library's `Client`, the same one the terminal uses: the
generated stubs over a profile's local socket on a desktop, and over the
profile's routes called in memory on the phone, where the node's router
carries a call addressed to another host to it just as the daemon behind a
socket does. Profiles are managed through the library's `Installation` the
same way: over the daemon's front door socket, or over the embedded front
door's service called in memory. A desktop app
attaches to the daemon on its machine (`amux_runtime_attach`): the same
library, with `Phone` started without an installation (`Phone::attached`),
so there are no cores to step and the step only hands over what the
transport left. The phone hosts the installation (`amux_runtime_start`);
either way the C library reaches profiles only through the installation
seam.

`scripts/check-dependency-policy.py` (`just dependency-policy`) holds every
local edge to a fixed list:

| Crate | May depend on |
| --- | --- |
| `app-runtime` | `client`, `ui-runtime`, `ui-state`, `ui-view`, `wire` |
| `app-embedded` | `analytics`, `app-runtime`, `client`, `log-file`, `node`, `wire` |
| `app-bridge` | `app-embedded`, `app-runtime`, `client`, `installer` (not on iOS or Android), `node`, `ui-state`, `ui-view`, `wire` |
| `app-ffi` | `app-bridge` |
| `app-jni` | `app-bridge` |

`app-runtime` is also one of the UI crates, which may not reach `node`,
`store`, `interpret` or `agent` directly or through anything
else, and no production crate may depend on test support.
`app-embedded`, `app-bridge`, `app-ffi` and `app-jni` host the runtime in
process and are the deliberate exception to "no UI crate links the daemon".

What ships on a phone is checked from the other end too. `just
shipping-check` asks Buck2 for the graph of `app-ffi` and of `app-jni`, as
each ships and as a driven build carries it, and fails if
`agent`, `interpret`, `claude-protocol`, `codex-protocol`, `schemars` or a
crate that exists for tests appears. `just mobile-check`
checks `node`, `client`, `ui-state`, `ui-runtime`, `app-runtime`,
`app-embedded` and `app-bridge` for the iOS device and simulator targets, and
`just android check` checks the same graph plus `app-jni` for Android.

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
  value serialized as JSON, with a generated mirror in the client's language.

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
calling thread holds. Through both `app-ffi` and `app-jni`, a step answers JSON
with what moved in each open fleet and chat as a delta, the profile list when
it moved, and the results of acts, each under the ticket its act returned when
it started and after the deltas of what it moved. On Android, `app-jni` exposes
`runtimeWaitWake`, which calls `libc::poll` over `wake_fd` and a per-runtime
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

Pairing (`begin_pair`, `confirm_pair`, `abandon_pair`, `unpair`), the roster
of trusted machines and account state are per-profile calls too; creating,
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
- `app-bridge`'s `debug-tools` feature (forwarded by `app-ffi` and `app-jni`,
  never a default) is what a driving build links. It lets `StartConfig.lan_bind`
  keep direct links on loopback, lets `StartConfig.relay_tcp` dial a served
  test relay's plaintext carrier, and enables `offer_pairing`, which puts a
  profile into pairing mode so tests can pair two profiles. A shipping build
  ignores the two fields and refuses the call; `amux_version` /
  `NativeBridge.version` reports `+debug-tools` when the feature is on, and the
  apps' scope audits and measured runs check it.

The machines on the other side of every test are the `net-harness` crate: real
daemons, one relay and a stand-in account service, driven in process by Rust
specs or out of process by `testnet serve`. See [the testnet page](TESTNET.md).

## Generated Swift and Kotlin types

Every value the bridge carries has Swift mirrors in `Values.swift` (which
the Apple build writes, `ios-tools swift-types --values`, rather than
committing it) and
`apps/apple/Packages/AmuxPush/Sources/AmuxPush/Said.swift`, and Kotlin
mirrors in `Values.kt` (which the Android build writes, `ios-tools
kotlin-types --values`, rather than committing it) and
`apps/android/push/src/main/kotlin/sh/amux/push/Said.kt`, generated from the
same Rust definitions:

```sh
cargo run -p ios-tools -- swift-types          # regenerate the committed Swift mirrors
cargo run -p ios-tools -- swift-types --check  # fail when they differ
cargo run -p ios-tools -- kotlin-types         # regenerate the committed Kotlin mirrors
cargo run -p ios-tools -- kotlin-types --check # fail when they differ
```

`crates/ios-tools/src/swift_types.rs` lists the root types, from `ui-state`'s
shared values, `ui-view` and `app-runtime::values`; `kotlin_types.rs` reads
the same list, and everything they hold comes along. The schemas come
from `schemars`. A struct becomes a Swift struct or `@Serializable` Kotlin
`data class` with the Rust field names as coding keys; a string-only enum
becomes a raw-value or `@Serializable` enum; any other enum is serde's
externally tagged form with its `Codable` or custom `KSerializer` written out;
a variant holding an optional value writes `null` for none, so the variant is
still named. A schema shape outside those fails the generation rather than
producing a mirror that decodes wrongly. Byte strings, such as agent and input
ids, are JSON arrays of numbers.

Tests in `ios-tools` keep both mirrors honest: the committed Swift and Kotlin
files must match what the generators produce, round-trip JSON identically to
Rust, and every public struct and enum in `ui-state`'s `model.rs`, `ui-view`
and `app-runtime::values` must have a mirror, apart from a short list that
never crosses (the answer body a choice sends, and borrowed option types).

Some view values hold wire types. Those protobuf types are generated with
serde and schema derives so they can be mirrored too: `VIEW_VALUES` in
`crates/xtask/src/main.rs` names them, and `just protobuf` (`xtask codegen`)
regenerates the committed wire code with those derives. Adding a wire type to
a view value means adding it there.

## The C ABI in outline

Everything crosses as JSON; every returned string is the caller's to free with
`amux_string_free`, and every `AmuxBytes` with `amux_bytes_free`. A null
return means the call failed. A panic aborts the app: every library built
for an app has `panic = "abort"`, so the boundary's `catch_unwind` only turns
a panic into a failure under `cargo test`, whose tests count them. Reads
return at once. An act that waits returns a ticket at once, and its JSON
result comes back from a later `amux_runtime_step` under that ticket; nothing
in the library calls into the client.

What a handle is asked is a typed value, not a function of its own. A handle
kind has a request call, `amux_<handle>_request(handle, request_json)`, which
takes a case of its `<Handle>Request` enum and answers at once, and an act
call, `amux_<handle>_act(handle, act_json)`, which takes a case of its
`<Handle>Act` enum and returns the ticket. What needs no handle goes through
`amux_request(request_json)` as a `StatelessRequest`. Every answer, at once
or under a ticket, is `{"Ok": answer}` or `{"Err": reason}`, and each case's
documentation says what its answer holds. A request the library cannot read
answers `Err` with why (under its ticket, for an act); a request on a handle
that is gone answers `{"Err":"the runtime has stopped"}`, and an act on one
answers ticket 0. The enums live in `app-runtime::values` and are mirrored into
Swift and Kotlin like every other value, so an app builds a case, sends it
through its one call and decodes the answer as the type the case names:
`request(_:as:)` and `act(_:as:)` in Swift, `request<T>` and `act<T>` in
Kotlin. A new operation is a new case and its arm in `app-bridge`; the C
exports, the JNI functions and the apps' bridge code stay as they are. Every
handle is asked this way: the runtime (`RuntimeRequest`, `RuntimeAct`), an
open profile and its fleet (`ProfileRequest`, `ProfileAct`), an open chat and
the review page open on it (`ChatRequest`, `ChatAct`), and what needs no
handle. What is not a question and its answer keeps a call of its own:
starting, attaching and stopping, the wake descriptor and the step, opening
and closing a handle and the ids deltas name it by, bytes in and out (an
attachment's, and a report's frozen frame), the version and the byte count,
and freeing what the library handed out.

| Family | Handle | What it covers |
| --- | --- | --- |
| `amux_request` | none | `StatelessRequest`: the shared rules applied to values the app holds (an agent's name, a new agent's pickers, a form's problems, matching commands, what a paste becomes, the attachment limit, coloured code, the next setup step), and a desktop app's first request, which finds amux, installs the app's copy or a checked download when it is missing, and starts it ([the installer](../crates/installer/src/lib.rs)), the Mac app's update check, and the phone apps' calls on the account service (`Account`: sign-in, the entitlement, purchases, devices for notifications, deleting the account; [the cloud page](CLOUD.md)); those three block |
| `amux_runtime_*` | `AmuxRuntime` | The installation: start (hosted) or attach (a daemon on this machine) and stop, the wake descriptor and the step, lifecycle inputs (foreground, background, suspending, network changed), the profile list; `amux_runtime_request` takes a `RuntimeRequest` (source policy, discovered machines, product analytics: the setting and the app's own events, cancelling a sign-in) and `amux_runtime_act` a `RuntimeAct` (the registry: create, delete, bind, sign in and out; bearers, the host id, notifications, entitlement refresh, which profiles trust a host, the installation's settings, a web sign-in link) |
| `amux_profile_*` | `AmuxProfile` | One profile open on screen and its fleet: open, close and the number its deltas name it by; `amux_profile_request` takes a `ProfileRequest` (the fleet whole, cards, family headers and what settling costs, the filter and folded families, the foreground, following setting up) and `amux_profile_act` a `ProfileAct` (pairing and the pairing window, the roster, sign-in offers, setting up, creating agents, where a host offers to start one and pinning its folders, a host's catalogue, renaming, settling and deleting agents and the host's delete warning, the dump); `amux_profile_submit_report` sends a report with its frozen frame as bytes |
| `amux_session_*` | `AmuxChat` | One open chat: open, close and the number its deltas name it by; `amux_session_request` takes a `ChatRequest` (the chat whole, rows by key, folding runs, groups and turns, where the reader is, the kept draft and a prompt's draft, forgetting an input, an attachment's refusal, a failed fetch and fetching again, and on the review page open on the chat: a choice, the page as it is now, the anchor a selection of rows comments on, closing it) and `amux_session_act` a `ChatAct` (sending, commands, answering asks, settings, withdrawing, steering and resending, interrupting, stopping a job, resuming, paging, the overview's files, and the review page: opening it, fetching file bodies, more context, edits made all or none, a sent review's round); `amux_session_put_blob` and `amux_session_blob` carry an attachment's bytes. The page itself moves in the chat's deltas, and the composer's review chip comes with the frame |

The lifecycle nests: start the runtime, open a profile, open chats on it;
close every chat before its profile and every profile before stopping the
runtime.

```c
AmuxRuntime *rt = amux_runtime_start(config_json, &error);
/* or, on a desktop: amux_request("{\"Install\":{...}}"), then
   rt = amux_runtime_attach(attach_json, &error) */
/* watch amux_runtime_wake_fd(rt); call amux_runtime_step(rt) when readable */
AmuxProfile *p = amux_profile_open(rt, profile_id, &error);
AmuxChat *chat = amux_session_open(p, agent_key_json, &error);
/* ... */
amux_session_close(chat);
amux_profile_close(p);
amux_runtime_stop(rt);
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

On Android, Buck2 builds `app-jni` as `libamux_app.so` in the
configuration each build needs, on a Linux worker: with `debug-tools` under
`phone-dev` for the debug APK, without them under `release` for the release
builds and the bundle, and for the Linux host for the JVM unit tests (see
[the Android page](ANDROID.md#rust-core-and-jni-bridge), and `just android
scope-audit` for what the shipping library must not carry).

## Tests

| Command | What it proves |
| --- | --- |
| `just test-crate app-runtime` | The phone's report carries the records and no word of the chat on screen; the host is woken once however many updates land and hears them as one delta; a host's keys moved only by deltas follow the window through every seeded schedule of the client model, and through a trim to the cap; new rows arrive above the newest held and older ones below the oldest, each handed over with its row; folded runs and the chat frame read as the views say; a settings pick reaches the agent |
| `just test-crate app-embedded` | A phone pairs by PIN and reads a machine's agents from its own rows; relinks when its browser finds the machine again; each account is a profile and only the resumed one holds a relay link; a signed-in phone reaches its hosts over the relay; a pairing lockout is told in words from its typed reason; a report carries the runtime's log, masked |
| `just test-crate app-bridge` | Language-neutral bridge handle lifecycle, JSON dispatch, and `debug-tools` gating |
| `just test-crate app-ffi` | Through the C functions, with the phone's state held only from openings and deltas: pairing by PIN, the fleet, a chat's rows by key, a permission answered by position and a question by picks, paging (handed over before its answer) and a dump; and nothing closed is handed over while its acts are in flight |
| `just android unit` | Through `app-jni` on the host JVM (`NativeBridgeJvmTest`): starting `EmbeddedRuntime`, watching `wake_fd` via `CoreLoop`, opening a profile, receiving initial deltas and resolving async tickets, alongside all Kotlin JVM and Robolectric suites |
