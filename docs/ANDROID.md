# The Android app

*For developers building, changing or testing the Android app.*

The Android app is native Kotlin with Jetpack Compose and Material 3, targeting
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

Android hosts the same embedded Rust daemon (`app-embedded`), session runtime
(`app-runtime`) and UniFFI bridge (`app-bridge`) as the [iPhone app](IOS.md).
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
`apps/android/libs.versions.toml`. Dependency injection is
manual constructor wiring in `Composition.kt` (no Hilt, Dagger, KAPT or
Retrofit), with OkHttp and `kotlinx.serialization` behind plain interfaces.

| Module | Plugin | Owns |
| --- | --- | --- |
| `:core:values` | Pure JVM | UniFFI-generated Kotlin value types mirroring `wire`, `ui-state`, `ui-view` and `app-values` (`uniffi-bindgen`), written by the build and never committed; zero Android imports |
| `:core:words` | Pure JVM | Wording (`ChatWords`, `ChatCard` and `LiveWork`, what the overview lists and what its tab says, `FleetWords`, `FleetRow`, `DeleteWords`, `SignInWords`, `PlaceNames`, `Elapsed`, `OpenableLink`, `RowState`, `RailJoin`, `Subagents`); zero Android imports, runs on the JVM. It parses no markdown: prose arrives parsed from the shared view layer as `Markdown` blocks and inline runs, which `:features`' `MarkdownView` draws |
| `:push` | Pure JVM | `Said.kt`, `OpenedPush`, `PushWords`, `PushAlert`, the HPKE opener (`Hpke`, `SealedPush`: `X25519` + `HKDF-SHA256` + `ChaCha20-Poly1305`, info `amux push 1`) and `PushKeyStore`; its tests open the sealed pushes the daemon's tests write (`apps/apple/Packages/AmuxPush/Tests/AmuxPushTests/Fixtures/sealed-pushes.json`, shared with the iPhone's); zero Rust and zero Android UI |
| `:core:runtime` | Android library | Generated UniFFI bridge bindings (`amux_bridge.kt`), `CoreLoop`, `Runtime`, `Profile`, `Chat`, `RuntimeCoordinator`, `StoreBundle`, `ChatModel`, `ReviewSession`, `Files` and `FilesModel`, `TerminalSession`, `FleetStore`, `HostsStore`, `PairingStore`, `NewAgentStore`, `AccountRegistry`, `SignInStore`, `SignInOffers`, `RemovalStore`, `DeletionStore`, `EntitlementWatch`, `AndroidLocalDiscovery`, `AndroidNetworkWatch`, `AppLifecycleObserver`, `AmuxCloudService`, `ReportStore` / `ReportAssembly`, and the `PushRegistrar` and `BillingStoreFront` seams |
| `:design` | Android library (Compose) | Light and dark neutral grey ramp (`ground`, `raised`, `sunken`, `hairline`, `ink`, `inkMuted`, `inkFaint`), single chromatic accent, code and diff colours after One Dark Pro and One Light, bundled Geist (words) and JetBrains Mono (code) fonts, a terminal's 16 colours and the contrast they are held to (`TerminalPalette`), tonal surfaces with `1.dp` hairlines (Material You Dynamic Color explicitly disabled), spacing, motion and 48 dp touch-target helpers (`thumbTarget`, `edgeTarget`, `spillTarget`) |
| `:features` | Android library (Compose) | Pure `@Composable` screens and components (`AgentsHome`, `FirstRun`, `HostsTab`, `HostPage`, `PairingSheet`, `ChatScreen`, `ChatRows`, `ChatComposer`, `AskCardView`, `OverviewCard`, `ChatSettingsSheet`, `ReviewScreen`, `ReviewRows`, `ReviewMap`, `ReviewRoundSheet`, `FolderScreen`, `FilesSearchScreen`, `FileScreen`, `TerminalScreen`, `NewAgentScreen`, `AgentDialogs`, `SettingsScreen`, `PaywallScreen`, `UsageScreen`, `AccountSheets`, `ReportSheet`, `StoreFailureScreen`) taking immutable state and action callbacks, and `CodeHighlighting`, the shared view's code colours fetched off the main thread and kept by content |
| `:shell` | Android library (Compose) | `Router`, `Route`, `Shell` (2-tab Material 3 `NavigationBar`, left-aligned `TopAppBar`, top-right account avatar menu, full-screen Settings route, Extended FAB, predictive back), `DeepLink`, `OAuthBrowser`, `AndroidSpeechDictation`, `ShellPlatform`, `NotificationChannels`, one route composable per screen (`AgentsRoute`, `HostsRoute`, `ChatRoute`, `ReviewRoute`, `FolderRoute`, `FilesSearchRoute`, `FileRoute`, `TerminalRoute`, `SettingsRoute`, `NewAgentRoute`) that collects its own stores, and pure per-screen mappers (`ChatMappers`, `AgentsMappers`, `HostsMappers` and the rest) |
| `:test-support` | Android library (debug/test only) | `Door` NDJSON protocol, `ScriptedChat`, `ScriptedCloudService`, `ScriptedBillingStoreFront` and `Stories` aligned with `tests/stories.json`; never linked into `release` |
| `:app` | Android application | `AmuxApplication`, edge-to-edge portrait `MainActivity`, `Composition.kt`, `ReportFreezer`, `FileProvider`; under `src/debug/`: `DoorServer`, `DoorHost`, `StorybookActivity` and debug hooks; under `src/release/`: no-op hooks |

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

`Composition` builds one `RuntimeCoordinator` per process and starts the
embedded installation under `context.filesDir/amux/installation`, reading the
phone's local store before any network is dialled so the first frame shows what
the phone last held.

Kotlin owns the loop (`CoreLoop` in `:core:runtime`):

- One single-threaded daemon executor (`amux-core`) owns every blocking or
  stepping call (`runtimeStart`, `runtimeStop`, `profileOpen`, `sessionOpen`,
  `runtimeFeed`, `runtimeStep`).
- A dedicated wake-watcher thread blocks in `AmuxRuntime.waitWake`,
  which calls `libc::poll` over the bridge's `wake_fd` and a per-runtime stop
  latch. `interruptWake` and `stop` set the latch, which nothing
  ever reads, so the watcher leaves even when a step has just read the wake
  descriptor empty, on both Android and host JVM tests. Whenever the descriptor becomes readable, the
  watcher schedules `step()` on `amux-core` and waits for the step to drain the
  descriptor before polling again.
- Each step decodes fleet deltas, chat deltas, sign-in offers, onboarding
  state, pairing updates, profile list changes and ticketed act answers off the
  main thread, then delivers deltas and answers together in one ordered
  dispatch onto `Dispatchers.Main.immediate`. Any caller awaiting an act
  therefore always observes the post-delta UI state. The answers are read
  apart from the deltas, so a delta this build cannot read is logged and its
  step skipped, as on iPhone, while every act waiting on that step still
  answers.
- When the bridge itself fails and the runtime stops without being asked,
  `CoreLoop` tells `RuntimeCoordinator`, which lets the runtime go and raises
  the store failure, so the app shows the failure screen with Relaunch rather
  than a fleet that no longer moves.
- Nothing on the main thread waits for the core thread: opening a profile or
  a chat suspends, and stopping the runtime finishes off the main thread.

`StoreBundle` manages the open `FleetStore`, `HostsStore`, `PairingStore`,
`NewAgentStore`, `UsageStore`, `SignInOffers` and open `ChatModel` instances for one account.
`UsageStore` holds what is left of each provider account, read from the fleet
when the hosts move and every half minute while the list or the page shows (a
window resets with the clock alone), and asks every host what its agents used
only while a Usage page is open.
`HostsStore` keeps which paired computers the phone is still dialling since
the app came forward (12 seconds at most) and tells the runtime each time they
change; the runtime lists them as connecting, by name among the relayed
computers, so the Computers tab, the host page and the New
Agent picker draw the group and order they are handed.
`ChatModel` maintains the windowed row keys, `following` and `arrivalsHeld`
state, top-edge paging, reset reloads, per-key row invalidation, persisted
drafts as `Draft` values (words with each attachment where it was put among
them), attachment checks (the shared layer's `Chat::attachment_refusal`: one
too large, or of a kind the agent takes none of, is refused in its words before
anything is read or stored), slash-command autocomplete (`command_matches`),
held stops, subagent status stamping from
`ChatAgents`. A picked photo or file is named by the SHA-256 of its bytes, as
the agent's host names what it stores, so it goes into the draft at the caret
at once while `put_blob` runs behind; sending waits for it, and one that
cannot be stored leaves the draft with a notice saying why. A new agent's
first message goes with the request that starts it (`NewAgent.first`,
`NewAgent.files`; see [the shared start](ATTACHMENTS.md)). Active chats are retained
through refcounted viewer leases plus a five-minute cache so moving between a
chat and its Changes view never evicts a live chat. A route takes its lease in a `RememberObserver`, so a composition
that is abandoned before it commits releases it; a chat already open is leased
at once, and one that is not opens on the core thread while the route draws
its ground.

## The agents list

`AgentsHome` draws what the iPhone's does: Settled at the head, the agents
that have stopped or need the person as cards, then those at work, a line
each under a **Working** heading. A chat counts as looked at while its
route is resumed (`ChatRoute`), which is what quiets its card.

## Chat messages and the composer

A message's attachments stay where they were put among its words. The
composer's field holds each one as a character of its own, drawn as a chip
(the picture or the kind's icon, the name, the size and a cross), so the words
flow around it and a deletion, a cut or an undo takes it or brings it back as
it would a letter; TalkBack removes one by the field's action named for it. A
photo or file picked from `+` goes in at the caret, and a long paste (the
shared layer's `pastes_as_attachment`) becomes a chip where it was pasted. The
field grows to eight lines and then scrolls, keeping the caret in sight.

A sent message draws the same chips in its line of words, a tap opening the
file, the picture, or a sent review's round. A picture of 16 MB or less is
drawn itself: a thumbnail in the line where words go on after it, and larger
on a line of its own where every picture in the message ends its line. A video
is drawn the same way by one of its frames, with a play button and its length
on it, and a tap plays it. A long
paste stands where it was pasted, cut to its first eight lines with "Show all
N lines" to open it. Selected words copy each chip as its name in brackets.

The New Agent page opens on the first message, written as in a chat, its
files held in memory until the agent runs. The message goes with the agent
when it starts, and the agent's chat opens at the press with the message
drawn as sent ([Starting an agent](CLIENT.md#starting-an-agent)), so the
person leaving the page loses nothing and nothing they send can come before
it. A host that refuses the agent brings the page back as it was sent. A file that cannot be stored keeps the message
from going without it: it waits in the agent's composer, which says why. A
chip taken out keeps its file's bytes until the page closes, so an undo puts
it back whole; only the files the message still names go. The field gives
each chip a private-use character the text does not hold, and any other
private-use character, such as an icon font's symbol pasted from a terminal,
stays a character like the rest.

The working step's dot breathes on its own clock, at fifteen steps a second,
so it keeps moving when the system's animator duration scale is off (a still
dot would say nothing is happening), and holds still only in screenshots. It
sits on the middle of its first line's lowercase at every text size. A fleet
row's working mark keeps its breath of opacity and drops its scaling under
reduced motion.

## Terminals

A terminal is a page over its agent's chat, opened from the chat's menu or
from the notification of a finished command. [TERMINALS.md](TERMINALS.md) says
how terminals work; this is what is Android's own.

The page opens no terminal until it has been laid out, because a terminal is
opened at a size and the first one would otherwise reflow at once.
`TerminalSession` applies the runtime's deltas, and `TerminalRoute` leaves the
terminal when the page goes; the shell runs on at its device.

`TerminalGrid` is one canvas, and `TerminalPainter` puts each character in its
cell. Box lines, blocks and the separators of a prompt's coloured segments are
drawn as shapes that fill the cell, since a font's stop short of it. Text is
held to the contrast floor; blocks and separators keep the colour they were
given, which has to match the cells beside them.

The system keyboard writes to `TerminalInputView`, an invisible field that
keeps nothing: what is typed goes to the shell, and the suggestions shown are
the shell's. It asks for a keyboard without suggestions or autocorrect. The
grid's description is the screen's text, and it offers TalkBack a "Send to
Chat" action for each command on the screen, whose marks are only places to
touch.

## Visual design and Android conventions

The app keeps amux's visual identity: neutral grey surfaces, one chromatic
accent, code and diff colours after One Dark Pro and One Light, bundled Geist
for words and JetBrains Mono for code, as on the Mac, scaled via `sp`, and no
spinners. Code is set with
contextual alternates and ligatures off, so `->` and `!=` read as typed, and
inline code a step smaller than the words around it, since a monospace's
lowercase stands taller at one size. As on iOS, the accent is the
interactive tint (the account disc, New Agent, a callout's action pill,
switches, links, Sign In, chosen chips and the chosen-account check) and the
mark of what needs you and what failed. It never marks a count: "2 need you"
is set in muted ink, and the rows that need you carry the accent.
Material You Dynamic Color is explicitly disabled so wallpaper tinting never
washes neutral surfaces with colour.

Platform chrome follows Android conventions:

- **Tonal surfaces and hairlines:** Material 3 neutral tonal surfaces with `1.dp`
  hairlines and subtle elevation replace iOS glass materials. Sheets and
  dialogs sit on `raised`, and a card inside one on `sunken`; a card or text
  field reads the surface it sits on (`AmuxTheme.cardFill`,
  `AmuxTheme.backdrop`) rather than picking a fill.
- **Bars:** every screen uses `AmuxTopBar` (an inline title, or a large one on
  a tab's root) and every sheet `AmuxSheetHeader`. Neither draws a rule under
  it; its fill steps off the page once content scrolls under it. The chat
  header's text stops growing at 1.15×, where iOS caps it.
- **Navigation and Back:** 2-tab Material 3 `NavigationBar` (**Agents**, **Computers**),
  left-aligned `TopAppBar` with standard back arrow, top-right account avatar
  opening an account switcher sheet, **Settings** pushed as a full-screen route,
  and an Extended FAB on **Agents** for **New Agent** (collapsing on scroll).
  Predictive back (`android:enableOnBackInvokedCallback="true"`) and
  `BackHandler` dismiss sheets, close search, step back through multi-step asks
  and pop routes.
- **Overview:** a card over the chat (`OverviewCard`), with the tab that pulls
  it in (`OverviewLayer`, `OverviewTab`); `ChatCard` and `LiveWork` in
  `:core:words` decide what it lists and when the tab shows, by the iPhone's
  rules ([the iPhone app](IOS.md#from-the-runtime-to-a-screen)). The tab alone is
  kept from the system's back gesture (`systemGestureExclusion`), so there is
  no swipe from the rest of the right edge: it goes back, as everywhere.
  Back with the card open puts the card away.
- **List actions:** Avoiding left-edge swipe (which conflicts with Android's
  system back gesture), holding an agent row opens a `ModalBottomSheet` with
  Pin/Unpin, Rename, Settle/Un-settle and Delete. Destructive confirmations use
  `AlertDialog`.
- **Edge-to-edge and IME:** `MainActivity` runs edge-to-edge with
  `windowSoftInputMode="adjustResize"`, and `ChatScreen` follows the soft
  keyboard through `WindowInsets.navigationBars.union(WindowInsets.ime)`.
- **Touch targets:** every control answers to at least 48 dp, but is drawn
  at its own size: Material controls reserve the room themselves, and
  `thumbTarget()` does the same for custom ones. `edgeTarget()` and
  `AmuxEdgeIconButton` let a trailing cross or a composer disc sit on the
  content edge while its target spills into the padding. Full-width rows take
  a 48 dp minimum height instead; a diff line, as wide as the screen, is drawn
  its text's height.
- **Selecting lines in a review:** a tap selects a line and a tap on another
  line of its file stretches the selection; a hold then drag draws one, as
  text is selected. The drag is a pointer handler on the review's
  `LazyColumn` watching the `Initial` pass: it takes nothing until the hold's
  time is up with the finger still, so a swipe that moves first scrolls, and
  a hold that finds no line under it (a file's head) leaves the press to the
  row's own long-press menu. Lines are found by the list's visible items,
  the selection stays in the file it began in, and a finger in the 56 dp band
  at either edge runs the list, faster the deeper in. TalkBack selects with a
  custom action on each line.
- **The review over its chat:** `Route.Review` is pushed over the chat, whose
  route leaves composition; `ReviewRoute` takes its own lease on the chat, so
  the chat stays open and its deltas keep carrying the page, and closes the
  page when it leaves.
- **A file the agent named:** an inline run with `file` set has a dotted
  underline, which `FileMarkedText` draws from the text's layout because
  Compose's `TextDecoration` has no dots. A tap goes to `LocalOpenFile`; where
  nothing provides one, the run is plain words. In a Read step, or an edit
  that landed, the name opens the file and the rest of the row does what it
  did; TalkBack has an **Open File** action on the row. Ask cards link no
  files, since a tap there picks an answer.
- **One size for code:** `CodeSize` holds the size code is drawn at in Files,
  Review and terminals, in sp so that the system's text size still applies on
  top. `Shell` provides the one the phone keeps as `LocalCodeSize`, and a
  pinch over code sets it in steps of half a point, because each step lays out
  what is on screen again.

## Files

The folders, the search and the file pages of one agent, or of one device,
draw one look through its files ([FILES.md](FILES.md)). `OpenFiles` in
`:core:runtime` opens a look when a screen first needs it and leases it to
every screen that shows a part, so going back shows what was there; one that
nobody shows stays a while, with the files opened lately. `FilesModel` turns
what moves in it into state, and `FileSession` is one file on its page: it
reads as the page opens and when the person asks, and shows the page read
before meanwhile. The last few files read are kept, since a file can be
megabytes.

`Route.Folder`, `Route.FilesSearch` and `Route.File` are pushed over what
opened them: the chat card, a device's page, the review, or another file. A
file the review opens is named from the top of the repository, which the look
says once it has begun.

Both ways of drawing a file are lazy: prose is a markdown block to a row, and
source is a line to a row, found by its offset in the text (`FileLines`). A
line over 2,000 characters runs over several rows and is drawn plain, and a
text over 1,000,000 characters is not coloured, since the colours cross the
bridge as several boxed numbers a word. A row of code, in a file or a review,
is one text with its number, bars and tints drawn behind it (`CodeText`), so a
screenful of code is a screenful of nodes rather than four times that.

Only the number column picks lines, so holding the text still selects it.

## Accounts, lifecycle and backup exclusion

Startup requires no account. With nobody signed in, the installation holds one
unbound profile and reaches paired machines on the local network. The first
sign-in binds that profile; additional accounts get their own profiles, and
switching accounts swaps the active `StoreBundle` without restarting the
installation.

`AndroidManifest.xml` sets `android:allowBackup="false"`, and both
`data_extraction_rules.xml` and `backup_rules.xml` exclude `amux/installation`
so device keys and session tokens never leave the phone through cloud backup or
device-to-device transfer.

`AppLifecycleObserver` wires `ProcessLifecycleOwner` into runtime lifecycle
inputs (`Foreground`, `Background`, and `Suspending`, which closes links
and checkpoints every profile's SQLite WAL before returning). `AndroidNetworkWatch`
registers a `ConnectivityManager.NetworkCallback` and feeds `NetworkChanged`
whenever connectivity or link properties move, suppressing initial registration
bursts and signal-strength noise.

`EntitlementWatch` refreshes the account's plan from `amux.sh` on foreground
and when Settings opens (at most once per 30 seconds), asking the relay link to
re-read its credential whenever entitlement changes.

`AmuxCloudService` calls `amux.sh` through the shared client in Rust
(`StatelessRequest::Account`), the one the iPhone app calls too, so the
requests, the answers and the choices between them (where a blocked deletion
sends the person, which store bought a subscription) are made once. What it
keeps is the phone's own: the Custom Tabs sign-in, a sign-in's session token
until the runtime keeps it, and the app's words for each `AccountFailure`.
[The cloud page](CLOUD.md) has the calls.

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
- **App Links (`DeepLink`):** `MainActivity` claims `https://amux.sh/p` with
  `android:autoVerify="true"` for both cold and warm launches. Invitation
  payloads stay in the URL fragment (`https://amux.sh/p#<invitation>`), which no
  web server sees, and are validated before opening the pairing sheet.
- **Account offered across a pairing (`SignInOffers`):** A paired machine can
  offer its `amux.sh` account over the encrypted link, raising a bottom sheet to
  accept or decline without another browser round trip; a signed-in phone can
  likewise offer its account to a signed-out computer it just paired.
- **Report a Problem (`ReportFreezer`, `ReportSheet`, `ReportStore`):**
  `MainActivity` registers API 34's `Activity.ScreenCaptureCallback`
  (`DETECT_SCREEN_CAPTURE`). Taking a screenshot freezes the window via
  `PixelCopy` (one owner for each bitmap at a time, a `View.draw` fallback,
  `WindowInspector` overlay compositing and off-main-thread PNG encoding), starts
  the profile's diagnostic dump bound to the active account/profile ID, and shows
  a dismissible banner offering to open **Report a Problem** (also reachable from
  Settings). In the report overlay, the user can drag boxes to mark areas or tap
  **Hide** on a box; `BitmapReportImageRedactor` burns opaque black rectangles
  directly into the uploaded `frame.png` off the main thread before
  `ReportAssembly` hands `report.json`, `frame.png` and the dump to
  `Profile.submitReport`.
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

- **Push delivery (`PushRegistrar`):** when the build carries a
  `google-services.json`, `Composition` wires `FcmPushRegistrar`: each
  profile's key lives in `AndroidPushKeyStore` (Android Keystore AES-GCM under
  the backup-excluded `amux/installation/push-keys`), the FCM token is
  registered with `amux.sh`, and `AmuxMessagingService` opens each push with
  `SealedPush` and posts it on a `NotificationChannels` channel
  (`POST_NOTIFICATIONS`). A tap opens the agent's chat, or the terminal whose
  command finished; that notice is posted over an open chat, and opening the
  chat does not clear it, since the chat does not say what it says. The file is not committed: put the Firebase
  console's copy at `apps/android/app/google-services.json`, and the build
  writes the resources Firebase starts from out of it
  (`apps/android/tools/google-services.py`). Without the file,
  `NoOpPushRegistrar` takes its place.
- **Google Play Billing (`BillingStoreFront` / `StubBillingStoreFront`):**
  `PaywallStore` and `PaywallScreen` speak only to `BillingStoreFront`.
  `StubBillingStoreFront` reports in-app purchases unavailable while keeping
  the Pro and trial entitlements read from `amux.sh`, and sends people to
  `amux.sh` to subscribe or manage their plan.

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
| Unit suites | Pure JVM (`:core:words`, `:push`), real host-library UniFFI bridge (`:core:runtime`), Robolectric Compose (`:design`, `:features`, `:shell`, `:app`, which includes the accessibility audit) and `:test-support`; Robolectric runs offline with its Android framework jar a declared input | `just android unit` |
| Headless storybook | Robolectric + Roborazzi PNG gallery (light and dark) with a geometry report of alignment near-misses per story at `target/android/storybook/index.html` for visual inspection — never a pixel-diff CI gate; also interactive via debug `StorybookActivity` | `just android storybook` |
| Accessibility audit | Robolectric Compose semantics sweep verifying TalkBack names, unclipped horizontal bounds, ≥ 48 dp touch targets, headings and static WCAG contrast tokens across every registered story (`AccessibilityAuditTest`); also part of `unit` | `just android accessibility` |
| Release scope audit | Reads the bundle's R8 `mapping.txt` to prove no `DoorServer`, `StorybookActivity` or `:test-support` class survived (the DEX holds only R8's new names), and checks its `libamux_app.so` for `debug-tools` symbols and static SQLite (`//apps/android/app:scope-audit`). It reads the built bundle, so `just android release` runs it and `unit` and premerge leave it out | `just android scope-audit` |
| Release launch | On the minified release APK, in the app's process on an emulator or phone: the runtime starts, takes the step that lists its profiles, answers an act, and the bridge's refusal arrives as `BridgeException` (`ReleaseLaunchTest`), which is what proves the R8 rules. The test APK is compiled against the app's source names, so `release-smoke-rules.pro` keeps the names it calls | `just android release-smoke` |
| Journeys | Real daemons and relay (`testnet journey android`) driving the debug APK on the pinned AVD (`amux-android-1`) through `DoorServer`, asserting backend state and geometry goldens under `journeys/goldens/android/<story>/` | `just android journey` |
| Full verifier | In order: lint, graph check, script tests, unit suites (with the accessibility audit and the scope audit), one storybook story, release launch, journeys | `just android verify` |

### Headless storybook

`just android storybook` builds `//apps/android/app:storybook`, which runs
`StorybookCaptureTest` under Robolectric and Roborazzi on a Linux worker,
rendering every story registered in `Stories` in Light and Dark appearances;
it copies the pictures into `target/android/storybook/png/` and generates a filterable
static gallery at `target/android/storybook/index.html`. Pass one or more story
ids or prefixes (for example `just android storybook ask.permission-command`)
to render a single slice for quick visual checks. The gallery is strictly for
human and agent visual review and is never compared pixel-for-pixel in CI.
Debug builds also expose `StorybookActivity` for live scroll, animation and IME
checks on an emulator or physical phone.

The stories are drawn for comparison with iOS's. Every phone story in
`tests/stories.json` is registered under its name, and the rest are the iOS
catalogue's examples under the iOS ids (each ask card state is an `ask.*`
story, docked over a chat). They draw the iOS catalogue's own data, ported
value for value into `CatalogFixtures` and `StoryFleet` in `:test-support`, so
a difference between two pictures of one name is the app's, not the data's;
a change to those fixtures belongs on both sides. Large-text stories draw at
2.0×, Android's largest text size. Sheets draw over the screen they rise
from, with the chrome of Material's `ModalBottomSheet`.

Beside each picture the capture writes a geometry report,
`geometry/<id>.<appearance>.json`: every text, described glyph and control in
the story's semantics tree with its bounds in dp, and the alignment near-misses
among them (`StoryGeometry`). It flags two pieces on one row whose vertical
centres differ by more than 1 dp, an edge 1–12 dp off a column at least two
other pieces share, a one-label control whose drawn shape (its background or
border, not its touch target) is taller than 40 dp, and a leading or trailing
glyph inset 1–12 dp inside the column its neighbours keep. The gallery lists the
flags under each story and totals them at the top. Like the pictures, the
report is for reading and never fails a run; rails and other drawn connectors
have no semantics and are not in it.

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
and the Android app reports the same element identifiers, words and values
as the iPhone app (a value is a node's `stateDescription`), so a story reads
both. What the platforms do differently (reaching a tab or Settings, finding a
machine on the network, asking for large text) is the driver's. The iPhone's
own stories that Android does not tell, and why, are listed beside the shared
ones. Like [the iPhone app](IOS.md#journeys), journeys verify both
host-recorded backend outcomes and reviewed element geometry goldens under
`journeys/goldens/android/<story>/` (with screenshots saved beside them under
`target/journeys/android/<story>/actual/` for review, never pixel-diffed).
The chat's header and composer are recorded whole only where a story takes
`bars`, as on the iPhone. An element says its own words, else those inside it
that no other named element says. `UPDATE_JOURNEY_GOLDENS=1` rewrites
differing geometry for review before committing.

## Checks only a phone can make

Before a release, verify on a physical Android phone running a Release APK:

- System screenshot capture (`ScreenCaptureCallback` + `PixelCopy`): verify the
  offer banner appears, redaction boxes black out pixels in the uploaded report,
  and normal screenshots are not interrupted when dismissed.
- Voice dictation with `SpeechRecognizer` (grant, dictate, stop keeping text,
  cancel, and denied `RECORD_AUDIO` flow).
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
