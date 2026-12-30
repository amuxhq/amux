# The Android app

*For developers building, changing or testing the Android app.*

The Android app is a Kotlin shell in Jetpack Compose and Material 3 around pages
drawn by amux's own [toolkit](DESKTOP_UI.md#on-a-phone) in Rust, targeting
portrait Android phones with API 34 (Android 14) as its minimum (`minSdk = 34`,
`compileSdk = 36`, `targetSdk = 36`). It is a full amux installation in its own
process: the daemon runs in the app, with one profile per account, and the chats
and fleet are read from that in-process runtime through the same client service
the terminal dials over a socket. The phone runs no agents of its own. It pairs
with the machines that do, reaches them directly on the local network or through
the relay, and keeps replica rows of their agents in its own store so a chat
draws before any machine answers.

The Rust side of that, and how Kotlin reaches it, is on the
[embedded runtime page](EMBEDDED.md). This page covers the Android app: how the
modules and UniFFI bridge are put together, what the app does with accounts, the
network, system integrations and the store, what is still behind a stand-in,
how the app is built, driven and tested, and what a first release still needs. Everything lives
under `apps/android/`, and every command goes through `just android <recipe>`
(`just --list android`).

## Rust core and UniFFI bridge

Android hosts the same embedded Rust daemon (`app-embedded`), shared phone core
(`app-phone` / `app-core` via `app-driver`) and UniFFI bridge (`app-bridge`,
exporting `PhoneApp` and `ReadFile`) as the [iPhone app](IOS.md).
Rather than maintaining a hand-written JNI wrapper, `crates/app-bridge` builds
as `libamux_app.so` (`cdylib`), and `crates/uniffi-bindgen` generates the
Kotlin value types and JNA bridge bindings from `build/uniffi.toml` at build
time (`//apps/android/core/values:uniffi-kotlin`). Recoverable failures cross
as typed `BridgeException` errors; a panic aborts the app, since every library
built for the app (the host JVM's included) has `panic = "abort"`.

Buck2 builds `app-bridge` for the app in three configurations
(`amux_jni_library` in `build/android.bzl`), each on a Linux worker:

- **Debug Android (`//apps/android/app:jni-debug`):** `arm64-v8a` for Android
  API 34 with `debug-tools` under the `phone-dev` profile, which the debug APK
  carries.
- **Release Android (`//apps/android/app:jni-release`):** without
  `debug-tools` under the `release` profile (fat LTO, one codegen unit,
  `panic = "abort"`), its debug information stripped, which the release APKs
  and the bundle carry.
- **Host JVM (`//apps/android/core/runtime:host-jni`):** the Linux worker's
  own `libamux_app.so`, which `:core:runtime`'s tests load via UniFFI library
  override properties (`HOST_UNIFFI_VM_ARGS`), so JVM unit tests exercise the
  real Rust runtime without booting an emulator.

Each build type names its library, so a debug library can never reach a
release APK, and Buck2's cache means a Kotlin-only edit builds no Rust.

## Modules

Buck2 builds the app (see [Building](#building)); each module is a package
with its own `BUCK` file, and the libraries' versions live in one catalog,
`apps/android/libs.versions.toml`. Dependency wiring is plain constructor
assembly in `PhoneHost` and `PhonePlatform` (no Hilt, Dagger, KAPT or
Retrofit).

| Module | Plugin | Owns |
| --- | --- | --- |
| `:core:values` | Pure JVM | UniFFI-generated Kotlin bindings for `wire`, `ui-state`, `ui-format`, `app-values`, `app-core`, `app-desk`, `app-phone` and `app-bridge` (`amux_bridge.kt`, `Values.kt`), written by the build and never committed; zero Android imports |
| `:push` | Pure JVM | `Said.kt`, `OpenedPush`, `PushWords`, `PushAlert`, the HPKE opener (`Hpke`, `SealedPush`: `X25519` + `HKDF-SHA256` + `ChaCha20-Poly1305`, info `amux push 1`) and `PushKeyStore`; its tests open the sealed pushes the daemon's tests write (`apps/apple/Packages/AmuxPush/Tests/AmuxPushTests/Fixtures/sealed-pushes.json`, shared with the iPhone's); zero Rust and zero Android UI |
| `:core:mirror` | Android library (Compose) | `PhoneCore` (drives `PhoneApp` across the main thread and `amux-core` wake thread), `PhoneMirror`, `SharedMirror` and `Part` (Compose-observable copy of the frame, and of what Kotlin reads of the pages and open chats, as `app-phone` hands them over) |
| `:core:runtime` | Android library | Android platform runtime helpers (`InstallationPaths`, `Identifiers`, `AndroidLocalDiscovery`, `AndroidNetworkWatch`) and `host-jni` (`libamux_app.so` for host JVM tests) |
| `:design` | Android library (Compose) | The look of what the app draws itself, around the pages: a light and dark neutral grey ramp and one accent (Material You Dynamic Color explicitly disabled), bundled Geist and JetBrains Mono, tonal surfaces with `1.dp` hairlines, spacing, motion, icons and the 48 dp touch target (`thumbTarget`) |
| `:drawn` | Android library | `PageView`, the view a page of `phone-ui` is shown in, over [`gui-android`](../crates/gui-android/src/lib.rs): `Painter` draws the toolkit's frame on the view's `Canvas`, and touches, the keyboard's height, menus and TalkBack go the other way. No Compose |
| `:features` | Android library (Compose) | What stands around and on the pages: `DrawnPages`, `DrawnScreen`, `DrawnSheets` and `DrawnPlace` put them in Compose with the app's own fields and menus; `PlaceBar`, `AmuxSheet`, `OverviewReveal`; the agent, chat, review and terminal questions; `CoreNotices`, `AttachmentPreview`, `TerminalInputView` and `StoreFailureScreen`. Immutable state in, callbacks out |
| `:shell` | Android library (Compose) | `PhoneShell` (the 2-tab Material 3 `NavigationBar`, New Agent, the stack, sheets and questions `PhoneMirror` says there are), `MovingPages` (one page over another, and Back), `CorePreview` (web pages), `OAuthBrowser`, `AndroidSpeechDictation`, `ShellPlatform`, `PreviewRules` and `NotificationChannels` |
| `:test-support` | Android library (debug/test only) | `Door` NDJSON protocol, `PhoneScreens` (`crates/phone-stories` snapshots), `PhoneVisit`, `ScriptedSignIn`; never linked into `release` |
| `:app` | Android application | `AmuxApplication`, edge-to-edge portrait `MainActivity`, `PhoneHost`, `PhonePlatform`, `PhoneStore` (Google Play Billing), `PickedFiles`, `AndroidPushKeyStore`, `AmuxMessagingService`, `FirebasePushBridge`, `ReportFreezer`, `FileProvider`; under `src/debug/`: `DoorServer`, `DoorHost`, `BenchDoor` and debug hooks; under `src/release/`: no-op hooks |

`just android lint` runs three checks, each a Buck2 test (`//apps/android:feature-lint`,
`:strings-lint` and `:test-waits-lint`) that the gate runs too:

- `apps/android/tools/feature-lint.sh` holds `:features` to pure state and
  callbacks: no `Activity`, `androidx.navigation`, `okhttp3` or `Toast` imports
  or fully-qualified references, and no `CircularProgressIndicator` or
  `LinearProgressIndicator` spinners (screens show cached state marked
  unconfirmed instead).
- `apps/android/tools/test-waits-lint.sh` refuses `Thread.sleep()` and bare
  `delay()` calls in Kotlin tests unless annotated with an explicit
  `// test-wait-exempt: <reason>`.
- `apps/android/tools/strings-lint.sh` checks every `values*/strings*.xml`
  resource against the punctuation and wording rules in
  [the copy standard](IOS_COPY.md), checks for duplicate or empty keys, and
  flags unreviewed raw UI literals in `:features` unless justified in
  `apps/android/tools/noncopy.json`.

`tests/` beside them holds each script to its rules with sources written to
break each one (`just android script-tests`). The UniFFI Kotlin bindings can't
drift, since the build generates them from Rust, and `:push`'s tests verify
`Said.kt` against the daemon's sealed-push fixtures.

## From the runtime to a screen

`AmuxApplication` owns one `PhoneHost` per process, which starts `PhoneApp`
(`phoneStart`) off the main thread under `context.filesDir/amux/installation`,
reading the phone's local store before any network is dialled so the first frame
shows what the phone last held.

`PhoneCore` in `:core:mirror` drives `PhoneApp` and keeps `PhoneMirror` level:

- On the main thread, `PhoneCore.send(PhoneIntent)` and `PhoneCore.host(HostNews)`
  step `PhoneCore` synchronously and return a `PhoneChanges` in the same turn,
  which `PhoneMirror.apply` commits to Compose state before `PhonePlatform.run`
  executes any returned `Effect`s.
- A dedicated daemon thread (`amux-core`) blocks in `PhoneApp.waitWake(-1)` and
  calls `PhoneApp.pump()`. When `pump()` returns `true` (daemon replies, stream
  updates or timers moved the core), it posts a single main-thread turn to call
  `PhoneApp.take()` and apply the coalesced `PhoneChanges`. Inside `PhoneApp`,
  a dedicated `amux-installation` thread steps the embedded installation's cores
  while one confined Tokio thread runs links, channels and gRPC.
- A separate single-threaded `amux-lifecycle` executor in `PhoneHost` runs
  blocking installation lifecycle calls (`phoneStart`, `PhoneApp.lifecycle`,
  `PhoneApp.warm`) in order without ever blocking the main thread.
- If `phoneStart` fails (for instance because the installation store cannot be
  opened), `PhoneHost.state` moves to `PhoneHost.State.Failed`, replacing
  `PhoneShell` with `StoreFailureScreen` and a **Relaunch** action.

All application state — fleet, devices, pairing, new agent, usage, sign-in
offers, accounts, reviews, files, previews, terminals and open chats — lives in
Rust (`app-phone` / `app-core`) and is mirrored into Compose state by
`PhoneMirror` and `SharedMirror`. `PhoneShell` renders the active tab, stack
pages, sheets and dialogs `PhoneMirror` names and sends every user
action back as a `PhoneIntent`, while `PhonePlatform` performs OS effects
(keeping state on disk, reading picked files off the main thread and calling
`PhoneApp.fileRead`, launching Custom Tabs OAuth, Google Play Billing via
`PhoneStore`, push tokens, dictation, and sharing/saving files) and posts
results back through `HostNews`.

For each open chat, `app-core` maintains the windowed row keys, `following` and
`newActivity` state, top-edge paging, reset reloads, per-key row updates,
persisted drafts (words with each attachment at its place), attachment checks,
slash-command autocomplete, held stops and subagent standing. A picked photo or
file is read off the main thread and hashed in Rust via `PhoneApp.fileRead`;
Active chats stay open in `app-core` as
long as their pages or tools remain on the stack, so moving between a chat and
its Changes, Files or Terminal views never evicts a live chat.

## The pages

Every page and sheet is drawn by [the toolkit the desktop app is drawn with](DESKTOP_UI.md#on-a-phone).
`PhoneApp.page(place, host)` makes the page of any place, and `DrawnScreen` in
`:features` puts its `PageView` in Compose under `PlaceBar`, the one bar, whose
title, buttons and menu the page tells. `DrawnSheets` shows the sheet the
screen has, as a page of its own where it is `whole` or `tall`. `just look
--android` draws one to a picture without a phone.

What stays the app's own is what a person knows from every other Android app,
or what only the system can do: the bars and tabs, how one page slides over
another and Back, sheets, menus and dialogs, text fields and the keyboard, the
selection's handles and its menu, web pages, the picture and video viewer,
dictation, sign-in in the browser, Play's purchase sheet, notifications and the
share sheet. The chat's overview card is a page in a drawer of the app's
(`OverviewReveal`), since a finger pulls it in from the edge.

What to know before changing it:

- **A frame is made as the window is about to be drawn**, in a pre-draw
  listener, for the moment `Choreographer` says it will be seen. By then the
  turn's touches, the keyboard's step and a field that grew have all happened,
  so the page moves with them. The keyboard's height is asked for there too:
  Compose lays out later, while the window is drawn.
- **A frame crosses as two arrays**, one of numbers and one of the glyphs'
  places, and none when nothing changed. Fonts and pictures cross once each.
- **`DrawnPages` keeps a page as long as its place is there**, so one come back
  to stands where it was left. A page is destroyed only once its view is off
  the window: Compose still speaks to it until then.
- **`MovingPages` slides one page over another** (`:shell`). The core says at
  once where the person is, so the page that is left stays, asleep, until it is
  out of sight. A finger pulling Back from the edge shows what it goes back to.
  The tabs' bar belongs to the page a stack stands on, and goes under with it.
- **What breathes** is a small view of its own whose alpha changes, so the page
  is not drawn again for it.
- **Fields are the app's.** `PageHost.writesIn` lists those on the page, and
  each stands where the page has the place of its number. The message's stays
  while an ask is open, for its caret.
- **`PhoneApp.levelPages()` comes last** in `PhoneCore.show`. A page answers a
  new screen at once, and what that changes has to find the mirror level.

## What the app draws itself

**The message field** (`DraftTextField`, over `CoreChipField`) holds each
attachment as a character of its own among the words, drawn as a chip (the
picture or the kind's icon, the name, the size and a cross), so the words
flow around it and a deletion, a cut or an undo takes it or brings it back as
it would a letter; TalkBack removes one by the field's action named for it. A
photo or file picked from `+` goes in at the caret, and a long paste (the
shared layer's `pastes_as_attachment`) becomes a chip where it was pasted. The
field grows to eight lines and then scrolls, keeping the caret in sight. Each
chip takes a character from Unicode's private use area, which no keyboard
types.

**A terminal's keyboard** writes to `TerminalInputView`, an invisible field
over the terminal's page that keeps nothing: what is typed goes to the shell,
and the suggestions shown are the shell's. It asks for a keyboard without
suggestions or autocorrect. [TERMINALS.md](TERMINALS.md) says how terminals
work.

**A web page** a chat has open is Android's `WebView`, laid over the place the
drawn page leaves for it (`DrawnHosted`, `CorePreview`).

## Android conventions

What the app draws itself has the pages' look: neutral grey surfaces, one
accent, Geist for words and JetBrains Mono for code, scaled via `sp`, and no
spinners. Material You Dynamic Color is explicitly disabled so wallpaper
tinting never washes neutral surfaces with colour.

- **Tonal surfaces and hairlines:** Material 3 neutral tonal surfaces with `1.dp`
  hairlines and subtle elevation replace iOS glass materials. Sheets and
  dialogs sit on `raised`, and a card inside one on `sunken`, or outlined on
  the inset where the page draws it; a card or text
  field reads the surface it sits on (`AmuxTheme.cardFill`,
  `AmuxTheme.backdrop`) rather than picking a fill.
- **Navigation and Back:** a 2-tab Material 3 `NavigationBar` (**Agents**,
  **Devices**), a left-aligned bar with the standard back arrow, the account's
  picture at the top right opening the account sheet, and an extended button on
  **Agents** for **New Agent**. Predictive back
  (`android:enableOnBackInvokedCallback="true"`) shows what a finger from the
  edge goes back to.
- **The overview's tab** alone is kept from the system's back gesture
  (`systemGestureExclusion`), so there is no swipe from the rest of the right
  edge: it goes back, as everywhere. Back with the card open puts the card
  away. A handle of a selection is kept from it too, while it stands at the
  edge.
- **List actions:** holding a row opens its menu, by the finger; a swipe does
  the first of them.
- **Edge-to-edge and IME:** `MainActivity` runs edge-to-edge with
  `windowSoftInputMode="adjustResize"`, and a page is told the keyboard's
  height frame by frame as it rises.
- **Touch targets:** every control answers to at least 48 dp, but is drawn
  at its own size: Material controls reserve the room themselves, and
  `thumbTarget()` does the same for custom ones.

## Accounts, lifecycle and backup exclusion

Startup requires no account. With nobody signed in, the installation holds one
unbound profile and reaches paired machines on the local network. The first
sign-in binds that profile; additional accounts get their own profiles, and
switching accounts swaps the active profile in `app-core` without restarting
the installation.

`AndroidManifest.xml` sets `android:allowBackup="false"`, and both
`data_extraction_rules.xml` and `backup_rules.xml` exclude `amux/installation`
so device keys and session tokens never leave the phone through cloud backup or
device-to-device transfer.

`PhoneHost` wires `ProcessLifecycleOwner` into `PhoneApp.lifecycle` inputs
(`Foreground`, `Background`, and `Suspending`, which closes links and
checkpoints every profile's SQLite WAL before returning). `Suspending` waits up
to 25 seconds while a preview is open or anything sent has yet to leave the
phone, as on [the iPhone](IOS.md). `AndroidNetworkWatch`
registers a `ConnectivityManager.NetworkCallback` and feeds `NetworkChanged`
whenever connectivity or link properties move, suppressing initial registration
bursts and signal-strength noise.

`app-core` refreshes the account's plan from `amux.sh` on foreground and when
Settings opens (at most once per 30 seconds), asking the relay link to re-read
its credential whenever entitlement changes.

`PhonePlatform` calls `amux.sh` through the shared client in Rust
(`accountRequest` in `app-bridge`), the one the iPhone app calls too, so the
requests, the answers and the choices between them (where a blocked deletion
sends the person, which store bought a subscription) are made once. What
Android keeps is the phone's own: the Custom Tabs sign-in (`OAuthBrowser`),
handing the result back to `PhoneCore` via `HostNews`, and wording account
failures. [The cloud page](CLOUD.md) has the calls.

## Platform integrations

- **Local-network discovery (`AndroidLocalDiscovery`):** While foregrounded,
  `NsdManager` browses `_amux._udp.` while holding a
  `WifiManager.MulticastLock` (`CHANGE_WIFI_MULTICAST_STATE`). API 34's
  `NsdManager.ServiceInfoCallback` resolves addresses and TXT records
  (the host's id, name, platform and scope) and feeds the full `Found` list into `runtime.discovered(...)`
  guarded by a browse generation token. Stopping discovery publishes an empty
  set. Android needs no iOS-style local-network pre-permission prompt.
- **Sign-in (`OAuthBrowser`):** Authorization code with PKCE in Chrome Custom
  Tabs (`androidx.browser:browser`, reusing `amux.sh` client `mobile` and
  redirect `amux://callback`). Sends `prompt=select_account` (and `login_hint`
  when signing back into a listed account). `MainActivity` uses
  `android:launchMode="singleTask"` so the redirect closes the Custom Tab
  without stacking a second activity. A sign-in returning a different account
  opens a confirmation dialog before binding any token.
- **App Links:** `MainActivity` claims `https://amux.sh/p` with
  `android:autoVerify="true"` for both cold and warm launches. Invitation
  payloads stay in the URL fragment (`https://amux.sh/p#<invitation>`), which no
  web server sees, and are forwarded to `PhoneCore` to open the pairing sheet.
- **Account offered across a pairing:** A paired machine can offer its `amux.sh`
  account over the encrypted link, raising a bottom sheet
  to accept or decline without another browser round trip; a signed-in phone can
  likewise offer its account to a signed-out computer it just paired.
- **Report a Problem (`ReportFreezer`, `PhonePlatform`):**
  `MainActivity` registers API 34's `Activity.ScreenCaptureCallback`
  (`DETECT_SCREEN_CAPTURE`). Taking a screenshot freezes the window via
  `PixelCopy` (one owner for each bitmap at a time, a `View.draw` fallback,
  `WindowInspector` overlay compositing and off-main-thread PNG encoding), and
  hands it to `PhoneCore` to begin a report (also reachable from Settings). Where
  the person hides an area, `PhonePlatform` burns opaque black rectangles directly into the
  uploaded `frame.png` off the main thread in response to `Effect.ReadPicture`
  and returns the redacted bytes through `PhoneApp.fileRead`.
- **Voice dictation (`AndroidSpeechDictation`):** Wraps Android's
  `SpeechRecognizer` (`RECORD_AUDIO` permission and `RecognitionService` query)
  behind `DictationController`, distinguishing user-initiated `stop()` (which
  calls `stopListening()` and waits for final results) from `cancel()` (leaving
  the chat or backgrounding the activity).
- **Attachments and diagnostics sharing (`ShellPlatform`):** Chat attachments
  use Android's `PickVisualMedia` and `OpenDocument` contracts with a pre-read
  check by the shared layer (its size and its kind, the read itself bounded by
  `wire::ATTACHMENT_SIZE_LIMIT`), image format allowlisting
  with byte sniffing, and cached downloads under `cacheDir/amux-attachments`.
  Non-image attachments and **Export Diagnostics** zip archives share through
  `FileProvider` (`${applicationId}.fileprovider`, scoped to `exports/` for
  diagnostics with old exports pruned) using `ClipData.newRawUri` and
  `FLAG_GRANT_READ_URI_PERMISSION`.

## The store

The store is the workspace's `store` crate with SQLite statically bundled into
`libamux_app.so`, so SQLite behaviour does not vary across Android vendors.
`just android scope-audit` checks that `libamux_app.so` links no external
`libsqlite*.so`. If the installation cannot start or its store cannot be opened,
the shell is replaced by `StoreFailureScreen` with a single **Relaunch** action.

## Push and billing

- **Push delivery (`FirebasePushBridge`, `AmuxMessagingService`):** when the
  build carries a `google-services.json`, `PhonePlatform` fetches the FCM token
  via `FirebasePushBridge` and reports it to `PhoneCore` via `HostNews`: each
  profile's key lives in `AndroidPushKeyStore` (Android Keystore AES-GCM under
  the backup-excluded `amux/installation/push-keys`), `app-core` registers the
  token with the profile, and `AmuxMessagingService` opens each push with
  `SealedPush` and posts it on a `NotificationChannels` channel
  (`POST_NOTIFICATIONS`). A tap opens the agent's chat, or the terminal whose
  command finished; that notice is posted over an open chat, and opening the
  chat does not clear it, since the chat does not say what it says. The file is
  not committed: put the Firebase console's copy at
  `apps/android/app/google-services.json`, and the build writes the resources
  Firebase starts from out of it (`apps/android/tools/google-services.py`).
  Without the file, `FirebasePushBridge.isAvailable` returns `false` cleanly.
- **Google Play Billing (`PhoneStore`):** `PhonePlatform` delegates store
  effects from `app-core` (fetching plans, launching the Play Billing sheet,
  restoring purchases, acknowledging finished purchases) to `PhoneStore` over
  `BillingClient`, reporting results back through `HostNews.Store`. When Play
  Billing is unavailable, users keep the Pro and trial entitlements read from
  `amux.sh` and can manage their plan on `amux.sh`.

## Building

Buck2 builds and tests the app, on a Linux worker (the build host's), from
any machine: every Android target is `linux-only`, and no Android action
runs on a Mac.
The SDK (platform 36, build-tools 36.0.0, NDK 28.2), the JDK and Google's
SDK licence come from Nix (`nix/android.nix`), the Kotlin compiler and its
Compose and serialization plugins from the Buck2 prelude's Kotlin 2.3.21
(`[kotlin] kotlin_version` in `.buckconfig`, kept at the catalog's version),
R8 from Google's Maven repository; `build/toolchains` puts them together
and `build/android.bzl` has the module macros. With no Linux worker in reach
the Android targets are skipped. A Mac needs its own Android SDK only for
the device recipes, which install what the build host built from the cache.

```sh
just android check         # the Rust bridge for Android, shipping and driving
just android lint          # feature, test-wait and string/copy checks
just android unit          # every Android test target (buck2 test //apps/android/...)
just android build         # the debug APK, printing its path
```

The app's targets, in `apps/android/app/BUCK`: `:debug` (the debug APK the
journeys install), `:release` (minified with R8, signed with the debug key so
it installs on an emulator), `:release-smoke` and `:release-smoke-test` (the
launch smoke test's build and its instrumentation APK), and `:bundle`, the
unsigned app bundle Google Play takes. `just test` runs `//apps/android/...`
with the workspace's tests, so the Android tests are in `just premerge` and
the landing gate.

**Libraries.** `apps/android/libs.versions.toml` is the only place a
library's version is edited. `scripts/android-deps.py` resolves its
`[bundles]` with Coursier, following Gradle's module metadata where a POM
says less (a Kotlin Multiplatform library's Android module, AndroidX's
version alignment), and writes `third-party/android/BUCK`, each artifact
pinned by SHA-256. Run it on a machine with Nix after editing the catalog,
and commit what it writes. The Kotlin version in the catalog is the
prelude's: its compiler plugins must match the compiler exactly.

**Release builds.** R8 shrinks the release builds through ProGuard's command
line (`build/android/r8`), with the SDK's optimizing defaults
(`build/android/proguard-android-optimize.txt`), the app's
`proguard-rules.pro` and the rules libraries carry in their jars. Resource
shrinking is not done.

## Driving a debug build

Debug builds include `DoorServer` and `DoorHost` under `apps/android/app/src/debug/`,
backed by the NDJSON `Door` protocol in `:test-support` and bridged over
`adb forward`. Release builds compile a no-op `DebugHooks` instead and never
link `:test-support` or `debug-tools`.

The door drives the real running app through Compose Semantics and platform
hooks (`query`, `tap`, `type`, `paste`, `scroll`, `back`, `pair`,
`open`, `settle`, `capture`, `connect`, `cloud`, `appearance`, `fontScale`),
scoped to a per-launch `amux_door_token` with data directories restricted inside
`filesDir/amux-door`.

## Testing and verification

Use the cheapest check that catches the regression:

| Layer | What it holds | Recipe |
| --- | --- | --- |
| Lints & scripts | Feature purity, no test sleeps, copy/strings inventory and tool script tests | `just android lint`, `just android script-tests` |
| Shipping check | `app-bridge` carries no provider, host, bindgen or test crate, as it ships and as a driven build carries it, and the Play bundle depends on no debug or test-support library: a query of Buck2's graph, in premerge | `just shipping-check` |
| Unit suites | Pure JVM (`:push`), real host-library UniFFI bridge (`:core:runtime`), Robolectric Compose (`:design`, `:features`, `:shell`, `:app`) and `:test-support`; Robolectric runs offline with its Android framework jar a declared input | `just android unit` |
| Release scope audit | Reads the bundle's R8 `mapping.txt` to prove no `DoorServer` or `:test-support` class survived (the DEX holds only R8's new names), and checks its `libamux_app.so` for `debug-tools` symbols and static SQLite (`//apps/android/app:scope-audit`). It reads the built bundle, so `just android release` runs it and `unit` and premerge leave it out | `just android scope-audit` |
| Release launch | On the minified release APK, in the app's process on an emulator or phone: the runtime starts, takes the step that lists its profiles, answers an act, and the bridge's refusal arrives as `BridgeException` (`ReleaseLaunchTest`), which is what proves the R8 rules. The test APK is compiled against the app's source names, so `release-smoke-rules.pro` keeps the names it calls | `just android release-smoke` |
| Journeys | Real daemons and relay (`testnet journey android`) driving the debug APK on the pinned AVD (`amux-android-1`) through `DoorServer`, asserting backend state and geometry goldens under `journeys/goldens/android/<story>/` | `just android journey` |
| Full verifier | In order: lint, script tests, unit suites, release launch, journeys | `just android verify` |

No unit test draws a page: the Rust library is not loaded there. What a page
holds and does is tested in Rust, in `crates/phone-ui` and `crates/gui`, once
for both phones, and `just look --android` draws one to look at.

### Journeys and emulator

`just android emulator` boots the pinned AVD (`amux-android-1`), first making
it with `avdmanager` from the pinned system image
(`system-images;android-36;google_apis;arm64-v8a`) and device (`pixel_9`)
when it is missing or was made from anything else, since the goldens are
geometry on that screen. It disables window/transition/animator scales for
deterministic settling and dismisses the keyguard. No `wt` pool leases the
emulator: one run at a time holds it through the journey's scratch lock.
`just android journey` fetches the debug APK Buck2 built on the build host
and builds the Rust test tools (`testnet`, `amux`, `provider-fakes`) for
the Mac, and runs `testnet journey android` (the APK named in `AMUX_ANDROID_APK`), which serves
`journeys/topologies/phone-*.json` and drives the app through `DoorServer`.

The stories are the iPhone's own: `phone_stories.rs` tells each shared story
once, through a driver trait the iPhone and Android drivers both implement,
and the Android app's door reports what TalkBack finds as the iPhone's reports
what VoiceOver does (`Heard`, over the nodes TalkBack reads itself), so a
story finds things on both by the names a person hears.
What the platforms do differently (reaching a tab or Settings, finding a
machine on the network, asking for large text) is the driver's. The iPhone's
own stories that Android does not tell, and why, are listed beside the shared
ones. Like [the iPhone app](IOS.md#journeys), journeys verify both
host-recorded backend outcomes and reviewed goldens of what each screen says,
under `journeys/goldens/android/<story>/` (with screenshots saved beside them
under `target/journeys/android/<story>/actual/` for review, never
pixel-diffed). `UPDATE_JOURNEY_GOLDENS=1`
rewrites those that differ for review before committing.

## Checks only a phone can make

Before a release, verify on a physical Android phone running a Release APK:

- System screenshot capture (`ScreenCaptureCallback` + `PixelCopy`): verify the
  offer banner appears, redaction boxes black out pixels in the uploaded report,
  and normal screenshots are not interrupted when dismissed.
- Voice dictation with `SpeechRecognizer` (grant, dictate, stop keeping text,
  cancel, and denied `RECORD_AUDIO` flow).
- Secrets: save the first one, and the phone asks once for a fingerprint or the
  screen lock. Change its note, and it asks again. Cancel that, and nothing
  changed. Take the screen lock off, and the phone opens no secrets until
  another device lets it in.
- TalkBack navigation, Android system font scaling (`1.3x`–`2.0x`), predictive
  back gesture, and system photo/document pickers.
- Local-network discovery (`NsdManager`) on real Wi-Fi and roaming between
  Wi-Fi and cellular (`ConnectivityManager` network change recovery).

## Before the first release

The app has not been released. `just android release` and `deploy` exist
([Releasing](RELEASE.md#the-android-app) has the pipeline and the one-time
setup); what is still missing is outside this repository or waits on it:

- **Signing.** `sh.amux.android` is not yet in Play Console. The bundle
  Buck2 builds is unsigned, and the upload key never enters the build:
  `just android release` signs the bundle with it, on the Mac that holds
  the key. The release APKs are signed with the debug key, so they install
  on an emulator.
- **The version.** `VERSION_NAME` and `VERSION_CODE` in
  `apps/android/app/version.bzl` (`0.1.0` and `1`) stand in until the
  first `just android release` writes them from its tags. Like the iPhone
  app's, they are numbered apart from the workspace's crates. What the app's
  runtime says of itself to the machines it pairs with is the workspace's
  version (`version()` from `app-bridge`), which the crates' release cut sets.
- **App links.** `MainActivity` claims `https://amux.sh/p` with
  `autoVerify`, but Android only opens the app for it once amux.sh serves
  `/.well-known/assetlinks.json` naming `sh.amux.android` and the SHA-256
  fingerprint of Play's app signing key (Play Console, App integrity). Until
  then an invitation link opens in the browser, and the `/p` page there says
  there is no Android app yet.
