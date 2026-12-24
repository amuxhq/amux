# The iPhone app

*For developers building, changing or testing the iPhone app.*

The iPhone app is native UIKit, iPhone only, with iOS 26.0 as its minimum.
It is a full amux installation in its own process: the daemon runs in the
app, with one profile per account, and the chats and fleet are read from
that in-process runtime through the same services and the same client
library the terminal uses over a socket. The phone runs no agents of its own. It pairs with the
machines that do, reaches them directly on the local network or through the
relay, and keeps replica rows of their agents in its own store so a chat
draws before any machine answers.

The Rust side of that, and how Swift reaches it, is on the
[embedded runtime page](EMBEDDED.md). This page covers the Swift app: how it
is put together, what it does with accounts, the network and the store, and
how it is built, driven and tested. Everything lives under `apps/apple/`, and
every command goes through `just ios <recipe>` (`just --list ios`).

## Packages

| Component | Owns |
| --- | --- |
| `AmuxCore` | Platform adapters shared across Apple apps: `AppStoreFront` (StoreKit), `WebSignIn` (`ASWebAuthenticationSession`), `LocalDiscovery` (`NWBrowser`), `SystemNetworkWatch`, `PushPayload`, `Signposts`, identifiers and UniFFI value/bridge helpers; builds for macOS too, for the [Mac app](MAC.md) |
| `AmuxCore/AmuxAppCore` & `AmuxValues` | Swift mirrors of every core screen, intent, effect and value type (`wire`, `ui-state`, `ui-format`, `app-core`, `app-desk`, `app-phone`, `app-values`), generated from Rust via `uniffi-bindgen`; never edited by hand |
| `AmuxCore/AmuxWords` | How the Apple clients word and place those values: a fleet row's state (decided on the card) and second line, the chat's typed facts, how a run of tool steps folds and joins the rail, the agent's markdown blocks drawn as attributed text, places and ages. Shared with the [Mac app](MAC.md) so both say the same words, and free of the bridge so storybooks can link it |
| `AmuxCore/AmuxTerminal` | The terminal both Apple apps draw: its screen kept from the core's updates, the 16 colours in light and dark, box drawing as shapes, the painter of cells, cursor, selection and command marks, the card a sent command makes in a message, and the `TerminalSurface` protocol an app's terminal page drives. Free of the bridge, so both storybooks draw it. How terminals work is [TERMINALS.md](TERMINALS.md) |
| `AmuxCore/LaunchClock` | The one piece of C in the app: an image initialiser that marks the end of dynamic loading for the cold-start split |
| `AmuxDesign` | Light and dark tokens, bundled faces, type scaling, glass, motion and thumb-target geometry, and the UIKit primitives every screen is built from (`UIKit/`: `AmuxView`, `AmuxViewController`, `AmuxLabel`, `AmuxButton`, `AmuxMenuButton`, stacks, surfaces, `AmuxEnvironment`) |
| `AmuxFeatures` | The screens: UIKit view controllers and views that read the core's mirror and tell the core what the person did through `PhoneDoing` |
| `AmuxPush` | What opening a push takes: push keys in the keychain, opening and decoding what a daemon sealed, and the words a notification says. No Rust and none of the other packages, because the notification extension links it |
| `AmuxMirror` | A native copy of the screen an app's Rust core decides, brought level in order by what the core hands over (`PhoneMirror`, `DeskMirror`, and the pages and chats every app shares in `SharedMirror` / `ChatMirror`), each kept as observable parts (`Parts<Whole>`) so a view that read one part is updated when that part changes and for no other; and the adapters for what a toolkit owns itself: the words being written (`CoreField`, over `NSTextView` and `UITextView`, input methods included) and who has the keys (`FocusFollower`). Free of the bridge, so storybooks draw from it. `AmuxPhone` (`Phone`) and `AmuxDesk` (`Desk`) run `PhoneApp` and `DeskApp` with it, and `AmuxPhoneScreens` / `AmuxDeskScreens` hold screens those cores made at build time (`crates/phone-stories`, `crates/desk-stories`) for stories and tests |
| `AmuxShell` | `PhoneShellController` (driven by `PhoneMirror`): the stack of pages over the two tabs (`Agents`, `Devices`), sheets for New Agent / Settings / Accounts / Pairing / a sign-in offer, global alerts, and the page controllers for files, previews, terminals and usage |
| `AmuxTestSupport` | The driving door's protocol and the scripted account, App Store and chat stand-ins |
| `apps/apple/Amux` | The app target: `AppDelegate` and `SceneDelegate` (`AmuxApp.swift`), `RootController` (the shell, or the store's failure in its place), `PhoneHost` (which starts `PhoneApp` over the embedded installation and forwards lifecycle, pushes and local discovery), `PhonePlatformImpl` (which runs `Effect`s only iOS can carry out), report capture, and under `Debug/` the door server and visible tree |
| `apps/apple/AmuxNotifications` | The notification service extension: opens a push on its way to the screen and writes what it says over the plain alert |

`AmuxCore` links `app-bridge` via UniFFI (`AmuxBridge` / `AmuxAppCore` / `AmuxValues`): the
bridge's static library for the platform being built and the Swift bindings
generated by `uniffi-bindgen`, both Buck2 outputs (see
[building the bridge](EMBEDDED.md)).

## Writing a screen

Every screen is UIKit built in code; the base classes refuse `init(coder:)`,
so there are no storyboards or nibs. Every screen has the same shape:

- **Build once, then apply.** A screen is an `AmuxViewController` (a part of
  one, an `AmuxView`) that makes its views once, in `init` or `viewDidLoad`,
  and sets what they show in `updateProperties()`. iOS 26 tracks the
  `@Observable` values read there (the mirror's `Parts`, `AmuxEnvironment`)
  and runs `updateProperties()` again when one of them changes, so a screen
  neither subscribes to the core nor compares its screens itself. Because it
  runs again for any change to what it read, it sets values idempotently: it
  keeps the views it made, and checks before redoing anything costly, such as
  applying a list's snapshot. A change of appearance, text size or contrast
  calls `applyAppearance()`, for `CGColor`s, which do not follow the traits,
  and runs `updateProperties()` again.
- **An action is an intent.** A tap, a swipe or a menu item tells the core
  what was done (`PhoneDoing.press(_:)` for an offer the core drew,
  `send(_:)` otherwise) and does not change what the core decides itself;
  what follows comes back through the mirror: a page pushed, a sheet raised, a row gone.
  The shell pushes, pops and presents what the frame's `stack` and `sheet`
  hold, reconciling them by their ids. Where a screen shows a page or sheet
  of its own (a device's page in the Devices tab, a chat's settings card, a
  question the core asks as an alert), it does so in `updateProperties()`
  from what the core says is open, and tells the core when the person puts
  it away. On a tap alone a screen presents only what the system owns (a
  photo or document picker, a share sheet) or a view that changes nothing,
  such as the review's map of files.
- **Offers decide controls.** A control drawn from an `Offer` is hidden when
  the offer is hidden, and disabled, saying why, when it is disabled. A screen
  never works out for itself whether something can be done.
- **Build from the primitives** in `AmuxDesign/Sources/AmuxDesign/UIKit/`:
  `AmuxLabel` (a role of the type ramp, following Dynamic Type in the bundled
  faces); `AmuxButton`, which requires an identifier and a VoiceOver name,
  enforces a 44-point target and gives under the thumb, and whose
  `onTap(owner:)` holds its owner weakly; `AmuxMenuButton` with `AmuxMenuItem`
  rows, a `UIButton` whose primary action is its `UIMenu` and which carries
  its own name and identifier, so VoiceOver and the accessibility audit read
  a menu control as what it is; `VStackView` and `HStackView` (which can turn
  vertical at accessibility sizes); `FieldRowView` and `RowGroupView` for
  settings rows; `GroundView`, `SurfaceView`, `HairlineView` and
  `FrostedView`, the glass or frosted panel that turns solid under Reduce
  Transparency; and the layout helpers (`addPinnedSubview`, `pin`, `center`,
  `constrainSize`). Icons are `AmuxIconView` (`AmuxFeatures/Icon.swift`).
  Motion goes through `Motion.animateStandard` and `animateQuick`, which
  finish at once when `AmuxEnvironment.current.motionDisabled` (Reduce
  Motion, or a screen held still to be photographed).
- **A list is a collection view** with a diffable data source: the system's
  list layout (`UICollectionLayoutListConfiguration`) where rows take swipe
  actions and context menus, or a layout of the screen's own where it
  measures its rows ([the transcript](#the-transcript-list)). Items are ids,
  and a cell takes its content from the latest values as it is configured; a
  row whose values changed is reconfigured rather than replaced.
- **Name what the door finds.** A control's `accessibilityIdentifier` is how
  the door and the journeys find it. A container that is no VoiceOver element
  says what it shows through `setAmuxReport(_:value:)`
  (`AmuxReported.swift`), which the door reads beside the accessibility tree.
- **Copy** is `String(localized:)` or a primitive's copy argument, checked
  against the catalogue ([Copy](#copy)).

`apps/apple/Tools/feature-lint.sh`, run by `just ios lint`, refuses SwiftUI
and its bridges anywhere under `apps/apple` (`import SwiftUI`, the hosting
controllers and views, the representables): a SwiftUI view inside a UIKit
screen brings its own layout pass, its own idea of when to redraw and a
second accessibility tree, and the seams between the two were where layout,
input and lifetime bugs lived. In `AmuxFeatures` it also refuses spinners
(`UIActivityIndicatorView`) and table views. A screen waits by showing what
it already has, marked as not yet confirmed, rather than covering it with a
symbol that says only "wait"; and with one kind of list, every list's rows,
separators, swipes and selection behave alike. The lint first runs its rules
against files written to break them, so a rule that can no longer fail says
so. `apps/apple/Tools/test-waits-lint.sh`, run beside it, refuses a Swift test
that yields a fixed number of times and hopes a task has finished: tests drive
synchronous core turns or yield until a condition holds.

A screen, from the shell (`apps/apple/Packages/AmuxShell/Sources/AmuxShell/PhoneShell.swift`,
trimmed): the banner for an agent that could not be started is built once, its
button presses the core's offer, and `updateProperties()` shows it from the
frame.

```swift
// In viewDidLoad: built once.
notMadeOpenButton = AmuxButton(
    identifier: "not-made.open", label: String(localized: "Open"),
    design: design, content: openLabel)
notMadeOpenButton.onTap(owner: self) { vc in
    vc.phone.press(vc.mirror.frame.offers.newAgent)
}

// Run again whenever what it read changes.
public override func updateProperties() {
    super.updateProperties()
    let frame = mirror.frame
    if let notMade = frame.notMade {
        notMadeDetail.text = notMadeReason(notMade.why)
        notMadeOpenButton.isHidden = frame.offers.newAgent.intent == nil
        notMadeContainer.isHidden = false
    } else {
        notMadeContainer.isHidden = true
    }
}
```

A list, from the home (`apps/apple/Packages/AmuxFeatures/Sources/AmuxFeatures/AgentsHome.swift`,
trimmed): the system's list layout, with swipe actions made from each row's
offers, and a snapshot applied from `updateProperties()` only when the items
or a row's values changed.

```swift
var config = UICollectionLayoutListConfiguration(appearance: .plain)
config.trailingSwipeActionsConfigurationProvider = { [weak self] indexPath in
    self?.trailingSwipeActions(for: indexPath)  // the row's menu offers
}
let layout = UICollectionViewCompositionalLayout.list(using: config)

// Later, with `items` and `toReconfigure` worked out from the mirror:
if items != dataSource.snapshot().itemIdentifiers || !toReconfigure.isEmpty {
    var snapshot = NSDiffableDataSourceSnapshot<ListSection, HomeListItem>()
    snapshot.appendSections([.main])
    snapshot.appendItems(items, toSection: .main)
    snapshot.reconfigureItems(toReconfigure)
    dataSource.apply(snapshot, animatingDifferences: hasAppliedInitialSnapshot && !motionDisabled)
}
```

## From the runtime to a screen

The shell draws the tab somebody is looking at. A tab's view is loaded when
it is first shown and kept from then on, so coming back finds it as it was
left; the home's rows are collection-view cells, made as they come near the
screen. Both are what a cold launch's first frame is made of, and building
both tabs and every row for a launch that showed one tab and ten rows was
most of its time.

The tabs are the bottom page of one stack, and every page is pushed over
them: it covers the tab bar, New Agent and the list's title bar, and a swipe
back uncovers them together. That stack is a `UINavigationController` whose
root is the `UITabBarController`; each tab is a navigation controller of its
own, for its title bar, and in Devices for a device's page too. `app-phone` owns the
`StackPage` path, `PhoneMirror` mirrors it in `frame.stack`, and
`PhoneShellController` brings the stack level with it in `updateProperties()`,
keeping each page's controller by its `StackPage.id` so a page that stays is
never rebuilt. A page the person pops with Back or a swipe is told to the core
as `PhoneIntent.leave`. Each page dresses the stack's navigation bar through its
own navigation item.

The stack's navigation bar is never hidden, and stands empty over the tabs
(`StackBar`). When a navigation or tab bar appears or disappears as part of a
push, UIKit drops the navigation bar's scroll edge effect until the push ends. A
chat opens already scrolled, so its rows showed sharp behind the title for as
long as the page slid in. `hidesBottomBarWhenPushed` and an unanimated
`setTabBarHidden` do the same; an animated one keeps the blur, but the tab bar
then fades on its own clock instead of moving with its page.

New Agent is a glass button of the app's own laid above
the tab bar's trailing end, since the system moves the tabs to the leading
edge for a prominent tab.

The list holds its search field open while it is in use or narrowed
(`hidesSearchBarWhenScrolling` off then), so a swipe back from a chat never
folds it out of view.

The fleet is a collection view in the system's list layout, for the system's
row actions: a row
swiped left settles (or, once settled, un-settles, beside Delete), swiped
right pins, and held offers the same with Rename. The settled agents sit
behind one row at the list's head, on a page of their own; a search finds
them under the rest, and the narrowings (needs you, working, a host) are the
search field's scopes. The agents at work are last, a line each under a
**Working** heading. Rows say no time, and only one that needs the person or
finished with something they have not looked at has its name in full ink; a
chat counts as looked at while it is on screen with the app in front. **Usage**, in the account menu beside **Settings**,
pushes `UsageScreenController`: what is left of each provider account, then what the
agents used, with an account's own page pushed from its row. Pushed pages keep the system's back button, chevron
only, so its edge swipe follows the finger and can be changed mid-way.

Rows under a chat's title are blurred by the system's scroll edge effect; those
under its reply box, which is no bar, fade out through `FootFadeView`.

A chat's overview is a card over it (`OverviewCardView`), listing what the Mac's
card does: both read `ChatCard` in `AmuxWords`. `LiveWork`, beside it, decides
whether the overview's tab shows and what it says: a subagent waiting for the
person, else the agent's tasks while it works, its subagents still going, or
its background jobs. Changed files, servers and open terminals never bring the
tab up, so a tab always means something is under way. The first time the tab
shows in a chat the card leans in with it, to teach the drag; it does so in
three chats at most, and never again once the overview has been opened
(`OverviewLesson`). The tab, the card and the screen's right edge each take a
drag (`OverviewTabView`, `OverviewDrawerView`, and an edge pan on the chat in
`ChatScreenController`), and the card settles open past a third of the way or on a quick
flick (`OverviewReveal`); while the card is open the system's swipe back is
off, so the left edge puts the card away and not the chat.

`PhoneHost` starts one `PhoneApp` (`phone_start`, wrapped in `AmuxPhone.Phone`)
per process under Application Support (`amux/installation`), reading the
phone's own store before any network is dialled, so the first frame after a
launch is what the phone last held. `Phone` owns one `PhoneMirror` (holding the
`PhoneFrame` and `SharedMirror` for all shared pages and open `ChatMirror`s)
and runs every `Effect` returned by `PhoneApp` through `PhonePlatformImpl`
(conforming to `PhonePlatform`).

The main thread hands user gestures to `Phone.send(_:)` (`PhoneApp.send`) and
platform news to `Phone.host(_:)` (`PhoneApp.host`), receiving a `PhoneChanges`
in the same turn to apply to `PhoneMirror` and run as effects. A background
thread in `AmuxPhone.Phone` loops on `PhoneApp.waitWake(timeoutMs: -1)` and
`PhoneApp.pump()`: whenever daemon replies, streams or timers move `PhoneCore`,
it schedules a single main-actor turn to call `PhoneApp.take()` and apply the
coalesced `PhoneChanges`. Inside `PhoneApp`, a dedicated `amux-installation`
thread steps the embedded installation's cores and one confined Tokio thread
runs links, channels and gRPC; nothing in Rust ever calls into Swift.

The initial `take()` opens the whole screen (`PhoneOpened`), and every later
`PhoneChanges` hands over only the parts of `PhoneFrame`, `Pages` and each open
chat that changed (`SharedMoved`). Rust keeps what it last handed over, so
nothing is read back or compared on the main thread. Each open chat is mirrored
in a `ChatMirror` (`AmuxMirror`):

- It holds the feed's rows (`rows`), oldest first, updated incrementally by
  `ChatPart` / splice moves from `app-core`. Row ids never change and rows
  never trade places, so every move is a splice: newer rows at the bottom,
  older ones at the top when the reader scrolls up, the oldest the window drops
  as it trims to its cap of 200 entries while the reader follows, and a turn's
  work going in under its line or out again as it opens and folds.
- `following` is sent to the core whenever it changes: leaving the newest row,
  and returning to it by reaching the bottom, New activity, or a send. In
  history the core holds arrivals apart from the window, and New activity shows
  from `FeedView.newActivity`; returning releases them, or reloads the newest
  rows when more arrived than the window holds.
- The list lays out only the rows near the screen, so the whole sequence is
  its data and nothing bounds what it draws. A page of older entries is
  asked for when one of the 20 oldest rows comes on screen and the reader
  is in history or the whole chat fits the screen (`FeedFollowing.asksOlder`);
  the core picks the page's size. New activity, a send and a Reset show the
  newest rows again.
- `ChatMirror` tracks per-row revisions (`revisions`) and `lastChangedIds`, so
  one changed item redraws and re-measures only that row. Opening or closing a
  run is handed over the same way, in the next `PhoneChanges`.
- The whole list is handed over again only on a reload, such as a Reset's swap
  or returning to a head that moved past the window: the rows on screen stay
  until the rebuilt transcript replaces them.
- `app-core` keeps the head ask's unsent answers for as long as the chat is
  open, so leaving the page loses none of them; a review's comments are saved on
  the agent's host as they are written. The draft and its attachments last
  longer: the core hands each one, as it changes, to the profile's own daemon
  on the phone, as the terminal hands its drafts to its machine's
  ([CLIENT.md](CLIENT.md)), so a draft outlives its chat's session and the app
  being closed, and the chat opens with it again. Drafts never leave the
  device, and removing an account deletes its profile and its drafts with it.
  The daemon forgets a deleted agent's draft, wherever it was deleted, and
  nothing typed into its chat while the page leaves is kept.
- A file the agent named is a link inside the app only: the run carries a
  private `amux-open-file` address that `NativeText` writes and
  `OpenableLink` refuses, so an agent cannot write one itself. A tap pushes
  `Route.file` over the chat, or over a file that links to it
  ([Files](#files)). Ask cards link no files, since a tap there picks an
  answer.
- An attachment is checked against the stated limit, 64 MB of content
  (`wire::ATTACHMENT_SIZE_LIMIT`, which the phone asks the library for),
  before anything is read or uploaded, and one over it is refused in words
  naming the file and the limit. One that fails to store is named with the
  reason in the chat's notice.
- While the chat is not current (catching up, reconnecting, or its host out
  of reach) Send is off: the message stays in the composer, the empty field
  says why ("desk is out of reach · your draft is kept"), and nothing sends
  it later; once the chat is current, Send sends it. A prompt refused
  because its host could not be reached comes back into the composer with
  "Not sent: its device is away", as any refused prompt does with its reason.
  A stop is the exception: one whose host cannot be reached is held, shown
  under the chat's header and on the agent's home row, and the chat's menu
  offers Cancel Stop.
- A draft starting with `/` goes to the library's client commands first:
  what the library runs itself (opening settings, renaming, choosing a
  model) happens on the phone, a word the agent does not take is refused in
  words naming what it does take, and anything else is sent to the agent as
  typed.
- While a draft ends in a "/word" or a Codex "$word", up to five of the
  agent's matching commands are offered above the composer, and a tap puts
  one in the draft. Which commands match, and what the draft becomes, is the
  shared view's `command_matches`; a paste becomes a text attachment by its
  `pastes_as_attachment`, the rule the terminal follows too. Every
  attachment, a paste, a photo or a file, is a chip inside the field at the
  caret, sent there with the draft's words on both sides of it; a photo or
  file picked while the field is not showing goes after the words.
- A multi-select question sends the options ticked and any words typed as
  "Something else" together; typing does not untick anything. A
  single-choice question sends one or the other.
- A call that started one of Claude's or Codex's own subagents names that
  agent in the row's `opens`, and where it stands (running, waiting on you,
  done, stopped) is read from the fleet row the delta's `agents` carries for
  it, not from the call, which can return while the agent runs on and never
  sees the agent's asks. The call's own state stands in only when this
  phone's fleet does not hold the agent. When `agents` changes, only cells
  whose row opens an agent or heads a group are re-stamped.
- Calls the shared view folds into a `group` draw one row at the group's
  first call, "4 subagents" with what they come to ("2 running · 1 waiting
  on you · 1 done"); the feed leaves the others out. A tap on that row asks
  the session to open or close the group (`toggleGroup`), which comes back
  in the next delta as a run's does; a tap on a call that opens an agent
  pushes that agent's chat. The two gestures never share a target.
- A provider subagent's own chat has `Composer.native` in place of a text
  field: the provider lets only the parent's model talk to it, so the
  composer says who runs it ("Claude runs this subagent") and offers Stop
  while the frame's `JobStop` is offered or refused, stopping the job that
  runs it (`stopJob`). Its menu has no address to copy and no Delete, as the
  fleet offers no pin or delete for it: it goes with its parent.

A bundle keeps every chat a page shows open, plus chats viewed in the last
five minutes, plus a chat a push is bringing current.

Code is coloured by the shared view's pure-Rust highlighting, the terminal's
own: fenced blocks in the agent's markdown and the patch on an edit card. A
row's markdown arrives parsed by the shared view layer, the same blocks every
client draws, and each code block asks `app-values` for its runs
(`CodeHighlighting.shared`, carried into the chat's cells) away from the main thread, and
draws them in the design's `syntax` colours (`Design.ink(_:)`, in `AmuxFeatures`:
the design package holds the colours and no bridge values). Every answer is
final on the first call and kept by content, so a block scrolled back into view
draws coloured at once, and while a newer answer for a streaming block is on
its way the last one keeps colouring the lines that still read the same.
`SyntaxContrastTests` holds every token colour to 4.5:1 on the code well and
under an edit card's green and red; the Mac's palette is held to the same rule,
by the same checking code (`CodeContrast`), in the Mac's own tests.

## Pages drawn by the toolkit

A page can be drawn by the core's own toolkit ([Desktop UI](DESKTOP_UI.md))
rather than by this package's views. It is off unless the app is launched with
`-drawnPages YES`, and every page not drawn is this package's own, as before.

The app asks `PhoneApp.page(place:host:)` for a `PhonePlace`: a tab, a page of
the stack, or the sheet. It gives a `DrawnPage`, whose view goes where the
page's own would, or nothing. `DrawnPages.swift` in the app turns that into the
`DrawnPage` of `AmuxFeatures`, which knows nothing of the bridge.

- `DrawnPageScreen` shows every drawn page and sheet, a chat among them. It
  has no screen of this package's behind it.
- **The bar is the system's.** `PageHost.bar` says what is in it: the title and
  the line under it, the buttons at each end, and their menus. `DrawnBar.swift`
  puts that into the navigation item.
- **The core says which sheet is up.** `PhoneApp.sheet()` is asked after every
  change, since a sheet can come from any page, and `PhoneShell` follows it. It
  is as tall as its page, which `Scroll` gives as its own size. One with a list
  in it takes the whole height (`SheetNow::tall`): a list has none of its own.
- **Fields are native.** The page says which it has and where; `PageFields`
  makes a view for each and gives it back its height. A message keeps the
  composer's own field, and any other is a `PlainPageField`.
- **A page takes a new screen after Swift's mirror has it.** `Phone.show`
  calls `levelPages()` last. A page told sooner would have the app act on what
  the mirror does not know yet.
- **`Scroll` in `gui-ios` stands around the page's view.** The page scrolls
  itself. UIKit folds a large title, pulls a search field in, fades what is
  under a bar, answers a tap on the status bar and drags the keyboard away only
  for a scroll view. It takes the offset below zero for how far down the screen
  the content begins, so that is what this one always says, also while the page
  is pulled past its beginning. It takes no finger from the page, and its own
  coasting is stopped as it begins: it would never get to where it goes.
- **The page knows the bar's heights beforehand.** UIKit tells only the height
  a bar has at the moment. `DrawnPageScreen` has the scroll view stand far past
  either end of the page for the length of one layout and reads what the bar
  comes to there. The page begins where the bar rests, and what scrolls under it
  comes to rest with all or none of the title folded, and all or none of the
  search field in sight (`Phone.title` and `Phone.above` in `gui`).
- **Search in the list of agents is the system's** (`AgentSearch`), with what
  narrows the list as its scopes. While it is open the bar does not fold, and
  the page begins at whatever height it has. Its navigation item is left alone
  while the field opens or closes: UIKit leaves the bar half way if it changes.
- **Pull to refresh is the system's too** (`PagePull`). The bar's description
  says what a pull does and whether it is under way (`DrawnBar.pulls`), and the
  scroll view then has a `UIRefreshControl`. It keeps room open over what
  scrolls, which the page is told as `Phone.kept`. The page also follows a
  finger freely as far as the spinner is tall (`Phone.free`), as UIKit's own
  lists do once they have one.
- **A page stays on the keyboard between its frames.** Where all of a page moves
  as the keyboard does, Core Animation carries its view along the keyboard's own
  curve from where the last frame was laid out (`Keyboard::goes_on`). The
  keyboard waits for no frame of ours, and the first ones are late while the
  system brings it up. Under a finger the page is laid out after UIKit has moved
  the keyboard, in the same frame.
- **The + of a drawn message box puts up `AttachCards`** over the screen. The
  page says where the box stands and turns the + into a cross until they go.

## Accounts and profiles

App startup does not require an account. The phone is one installation of
the daemon with one profile per account, as a desktop is; the daemon's
profile registry creates, binds, signs out and deletes them. The installation
directory is excluded from iCloud and computer backups: it holds each
profile's device key and tokens, which would let whoever has the backup act
as the phone, so a new or restored phone pairs again.

- With nobody signed in, the installation holds one unbound profile and the
  app shows its fleet. The first sign-in binds that profile, keeping its key,
  pairings and store. A further account gets a profile of its own.
- Signing out keeps the profile tied to its account, with its local
  relationships; it stays on screen and still reaches machines on the local
  network, and signing back in binds the same profile.
- Only the profile on screen has its fleet open. Switching account opens the
  other profile's fleet without stopping the installation.
- Every bound profile keeps its relay link, on screen or not, so a push or
  a switch of account finds it already linked.
- The profile on screen keeps a source open for every agent it lists while
  the app is in front of somebody. Every other profile, and the one on screen
  while the app is in the background, opens sources only for the chats that
  ask.

Remove from This Phone (an account's section in Settings, or the menu on
any account row) asks first in the system's dialog, pointing at the row it
was asked from, then takes an account off the phone and leaves it on amux.sh. The
registry deletes the account's profile: its key, its trust store, the hosts
it paired and its store. The installation keeps at least one profile, so
removing the last account first creates a fresh unbound one. The hosts keep
their record of the old key until it is revoked there, and adding the
account back means pairing again. Deleting the account takes the same path.
When the account on screen is removed, it is replaced by one still signed
in, then any account, then the unbound profile.

`app-core`'s accounts feature tracks which profile is on screen and keeps its
persisted selection through the platform's `kept` storage. Which accounts
exist, their addresses and whether they are signed in come from the daemon's
profile registry. A profile alone holds its account's session token; the app
borrows it as a bearer for its own calls to amux.sh.

The account disc at the top left of the Agents list opens a menu of the
accounts, Add Account and Settings, a sheet with its own navigation stack.
The disc shows the account's profile picture: amux.sh names it in the
`picture` of its `/api/me` answer, the daemon keeps it with the account
when it binds the profile, and the embedded runtime's account view carries
it to the app. Initials stand in until it loads, and where there is none.

What the account buys changes away from the phone: bought on amux.sh,
cancelled in the App Store, lapsed. `app-core` refreshes entitlement from
amux.sh as the app comes to the front and as Settings opens, no more than once
in any 30 seconds, and at once after a purchase. When the answer changed, or
disagrees with what the relay link last said, the profile's relay link is
asked to read it too, rather than carrying the old answer until its
credential next renews.

## Signing in

Sign-in is an authorization code with PKCE in the system browser
(`WebSignIn`, an `ASWebAuthenticationSession`). The app has no password field.
Every sign-in opens amux.sh with `prompt=select_account`, which lists the
accounts that browser has used and offers another; signing back into a
listed account also sends `login_hint` with its address. The browser session
is not ephemeral, because the chooser is made of what it remembers.

Every Sign In opens the browser straight away; the app has no sign-in page of
its own. iOS asks before the browser opens, naming amux.sh, and the browser
shows its address above the page, which is everything a page of the app's
own would have said. While the browser is up, and while the account that came
back is kept, the control that was pressed says it is signing in; the account
menu closes as it is pressed, so it has nothing left to say it with. A kept
account appears where the person pressed Sign In. Closing the browser shows
nothing; a refusal is an alert in amux.sh's own words with Try Again.

When signing back in returns a different account from the one asked for, a
dialog names both and adds nothing until the person continues as the returned
account or cancels. A sign-in's session stays in memory until the account is
kept: only then is its session token handed to the account's profile
(the runtime's `Bind` act), so an account that was turned down writes nothing
down, and cancelling revokes its session and lets it go.

The calls on amux.sh, their answers and the choices between them (where a
blocked deletion sends the person, which store bought a subscription) are the
shared client's in Rust (`account_request` in `app-bridge`), which Android
calls too; `PhonePlatformImpl` handles what is the phone's own: launching
`WebSignIn` for OAuth, handing the session back to `PhoneCore` via `HostNews`,
and wording account failures. What the app asks of amux.sh, and how purchases
reach it, is on [the cloud page](CLOUD.md).

## The local network

`LocalDiscovery` in `AmuxCore/Discovery.swift` is the app's only network
browser. On iOS only the system may browse, so the Rust runtime does not:
while the app is active, `LocalDiscovery` browses `_amux._udp` with
`NWBrowser`, resolves what it finds, and hands the whole found set to every
profile. Discovery only supplies candidates and addresses; pairing and the
pinned handshake establish trust.

The app declares `_amux._udp` in `NSBonjourServices` and explains the
local-network permission as "amux finds devices on your network so this phone
can pair and connect to them directly." When access is denied, the Devices tab
says so, lists no machine and offers the Settings route.

iOS asks for local network access the first time anything browses, so a fresh
install does not browse at once. The empty Agents list (and the empty Devices
tab) first says in one line that amux looks for devices on this network and
that iOS asks next, with **Look for Devices**; pressing it starts the browser,
and the system's alert follows. The answer is kept in the app's defaults
(`localNetworkExplained`). A profile that already trusts a machine counts as
explained, so an existing install never sees the line.

The Devices tab lists the paired machines, then the ones **Ready to pair**,
in the runtime's order, each saying in words of the phone's own what the
runtime gave it as a place and a line ([CLIENT.md](CLIENT.md)): "macOS ·
Local", "macOS · Direct", "macOS · over SSH", "macOS · Relayed", "macOS ·
Nearby", "macOS · On your account". A row to pair has its Pair button at the
end, or Get Pro when only the relay reaches it on the free plan. Swiping one
left ignores it; ignored machines fold into one row at the foot that opens a
list with Restore on each. While the phone is paired with nothing, home lists
the same rows, so a first pairing starts where the app opens; once something is
paired, home says nothing of machines found and the Devices tab carries a dot
for new ones instead. Looking at the tab clears the dot, and the rows keep
their marks until it is left.

Coming forward, the phone dials
every machine again, and for up to 12 seconds tells the runtime which ones it
is still waiting on and has not heard fail; the runtime lists those as
connecting, by name among the relayed ones, so a machine that answers through
the relay does not move. Tapping a host opens its page: how the phone reaches it and,
when it is away or offline, what that means for its agents; its platform,
version, providers and addresses; when it was paired and last seen; that its
last dial failed while it is offline (in words, not the dial's raw error); and
its key's fingerprint in full. One not paired yet offers Pair and Ignore there.
A host that unpaired this phone offers Pair Again, which opens pairing with
that host. Unpairing asks in a system dialog, which can hold no switch, so
where other devices could forget the host too its buttons are **Unpair
Everywhere** and **Unpair This Phone Only**.

Pairing is a sheet raised over whichever tab asked for it. Pair on a device
opens it asking that device; it shows the number both devices show, big
enough to read across a desk, with **They Match**, and then waits for the
other device's person. A switch above the button offers to pair it with the
person's computers too, and the sheet says which will once the two are paired. A link opens it without a number, since the code
already proved the device, asking only whether to pair. Every way it can end
says why in a sentence (`PairingWords`), with Try Again where asking again
could come out differently. Closing the sheet withdraws the ask. Signing in or
subscribing from it opens on the tab beneath, and the sheet comes back when
that is put away.

An invitation reaches the app as `https://amux.sh/p#<invitation>`, the address
a machine's QR code holds, which the Camera app opens; the app reads the
invitation's bytes only to refuse a malformed link before it becomes a screen,
and hands the link whole to the runtime. The app claims `applinks:amux.sh` in its
Associated Domains, so the web address opens the app when it is installed,
whether it is running (the scene delegate's `scene(_:continue:)`) or not; the payload stays in
the fragment, which no web server sees. The same `/p#` page on another host
(a self-hosted relay's site) reads the same way.

### An account offered across a pairing

The relay joins only devices on one account, so a phone paired with a
signed-in computer would otherwise sign in a second time before it reached
that computer from anywhere. A paired machine can offer its account: the
runtime lists standing offers in each step (`sign_in_offers`), and the shell
raises a sheet over the tab, "Sign in as ada@example.com?", saying which
machine offers it. **Sign In** answers yes
(`ProfileAct::AnswerSignInOffer`), which signs the phone in with a token
of its own; **Not Now** turns it down and the offer ends. When the offering
machine is away, the sheet says to open amux there and try again, and the
offer stands. It works the other way too: a signed-in phone that just paired a
machine that says it is signed out asks "Sign in laptop as ada@example.com
too?" and offers its account on yes (`ProfileAct::OfferSignIn`). Pairing
stays the only trust decision; the offer only adds the relay as a route, with
the account's address in front of the person deciding.

Revoking is the page's last row and asks first,
saying the phone stops reaching the machine and only pairing again brings it
back. This phone's own name and fingerprint are in Settings, under This
phone. Every route the shell can push has a built page; `PhoneShellTests`
mounts each group of screens from a screen the core made and presses its
controls.

## Starting an agent

New Agent lists the host's repositories (the folders its person pinned)
first, then the folders its agents worked in lately that are not among them,
then where the person's chats outside amux ran there, all read from the host's entry in
the inventory, and prefills where an agent worked last. The folder is chosen on
its own page with one field, which searches them all, completes a path as it is
typed, or starts from the host's folders from home (`CoreFolderPickerController`). A folder's
menu keeps it among the host's repositories or lets it go; the host's entry
then says so.

The agents offered are the ones the host's entry lists (`HostView.providers`):
Claude and Codex, each built-in agent that speaks ACP whose program the host
found, and any a person added under `[agents.<id>]` in its config, each named
as the host names it. The one most recently at work leads, where the host
offers it. A signed-out agent says so, with its own words for what to do
there (its descriptor's sign-in hint). The pickers under it are built from
what the host says that agent offers (`new_agent_settings` over the host's
catalogue): an agent that has listed no models yet, as an ACP agent before
its first conversation on the host, gets no model picker and starts on its
own defaults, and an agent whose modes name no normal one starts in its own
mode unless one is picked. The request names the agent by its id
(`NewAgent.provider`), and the host starts the one kind that provider runs,
so the phone starts what amux on that host would.

A first message can be written on the page, with photos and files among its
words as in a chat's composer. The files are held on the phone until the
agent exists, and the message goes with the agent as it starts, its files
stored first, so closing the sheet while it starts loses nothing and
nothing the person sends can come before it. If a file fails to store, or
the agent refuses the message, it waits in the chat's draft, files and all,
and the chat's notice says why.

Words and controls never follow an agent's kind. A chat names its program
from `ChatFrame.provider` (the host's name for it), its sign-in notice says
how to sign in in the program's own words, and it offers what
`ChatFrame.capabilities` says it can do: photos and files to attach, while
send-now and resume come from the agent's capabilities as the shared views
give them. Whether an attachment may go is the shared layer's to say
(`Chat::attachment_refusal`): one too large, or of a kind the agent takes
none of, is refused in its words before anything is stored, and a prompt
refused for one all the same comes back into the draft with why. An ACP
agent's ask, whatever it asks, offers Reply instead. An agent whose program cannot reopen its conversation has no field
once it ends, only a line saying so. A fleet row names its program from its
card.

## Terminals

A terminal is a page over its agent's chat (`TerminalPageController`), opened from the
chat's menu or from the notification of a finished command.
[TERMINALS.md](TERMINALS.md) says how terminals work; this is what is the
iPhone's own.

`TerminalGridView` is a scroll view as tall as the scrollback, drawing only
the rows in view, so history scrolls, flings and rubber-bands as any page
does. In a full-screen program there is no history: the same scroll turns the
program's wheel, or sends it arrow keys. The page opens no terminal until the
grid has been laid out, because a terminal is opened at a size.

The view takes text itself, without suggestions or autocorrect, and holds no
text of its own: what is typed goes to the shell, and the suggestions shown
are the shell's. Dragging the space bar moves the shell's cursor, with the
arrow keys that takes. VoiceOver reads the screen's text as the grid's value,
and has an action for each command on it, to copy its output or send it to
the chat.

## Files

The folders, the search and the file pages of one agent, or of one device,
draw one look through its files ([FILES.md](FILES.md)), driven by `app-core`
and adapted for the views through `CoreFilesModel` (`AmuxShell`) and `FilesModel`
(`AmuxWords`). Folder and file pages (`PhonePage.tool` / `PhonePage.deviceFiles`)
are pushed on the core's stack over what opened them: the chat card, a device's
page, the review, or another file. A folder's page (`FolderScreenController`) pushes the
folders in it, its trail goes to the ones above, and the search at its foot
covers the page while it is in use.

A file's page (`FileScreenController`) reads when it opens and when the person asks, and
keeps showing the page read before meanwhile. Its code is one text view
(`FileTextView`), so its words can be selected and searched across lines, and
it lays out and colours only what is about to show. Only the numbers pick
lines. Both it and the review measure and wrap code with `CodeMetrics` and
`CodeWrap` (`AmuxReview`), as the Mac does.

**One size for code.** `CodeSize` is the size code is drawn at in files,
reviews and terminals. Until a person pinches it follows the phone's text
size, up to 20 points, past which a line holds too few columns to read; a
pinch over any code (`CodePinch`) sets it for all three.

## Foreground, background and pushes

`SceneDelegate` tells `PhoneHost` whether the scene is in the background. In
front of somebody, the browser runs and the profile on screen lists every
agent's source. Put away, the browser stops and forgets what it found, and
only the chats a push opens keep a source. Coming back to the front starts
the browser again and lists every agent again.

The installation is told of each moment as a `Lifecycle` input through
`Phone.lifecycle(_:)` on `PhoneHost`'s serial `lifecycleQueue`: Foreground on
coming to the front, Background on going to the back, Suspending when the app
is put away and the system is about to suspend it (and when a push that woke it
in the background is done, if nobody has brought the app to the front while it
waited), and Woken when a push wakes it in the background. `PhoneHost` hands
them over one at a time, in the order it decided them, so coming to the front
just after a suspend dials everything again rather than being overtaken by it. Suspending closes every link saying the phone
is going to sleep (`LINK_CLOSE_REASON_SUSPENDED`), so no peer dials it until it
links again or is heard to be back, then closes the relay link, stops dialling and takes no connection
until it runs again, so a host that redials the phone at once on a path of
its own is refused rather than given a link the phone sleeps holding; then
it makes every profile's store whole on the drive before it returns, under
background time the app asks for, so a phone the system ends while suspended
opens next time on what it last showed. Foreground and Woken bind the link socket afresh and
dial the relay and every host at once, each first flight carrying its calls
on a session ticket.

Links are let go rather than left for the system to freeze because a
suspended phone cannot tell that its connections died. Its peers drop a
silent connection after their idle timeout (thirty seconds on a desktop),
but the phone's own timers do not count the time the device sleeps, and the
far end's socket still answers path probes whatever it has forgotten. A
phone that kept its links would find each dead only when it next wrote to
it, and a link through the relay not even then until the relay link came
back; dialling afresh costs one round trip.

The same moments drive [product analytics](guide/understand/what-amux-sends.md), which the
runtime keeps and sends: coming to the front counts the app as opened (at
most once an hour), and going to the back sends what is waiting before the
system may suspend the app. The paywall opening and a purchase starting are
recorded through `app-core` on the account on screen. The App Store privacy label says what is
collected. **Share Usage** in **Settings** turns it off; the
choice is kept in the app's defaults and handed to the runtime at start and
on every change. Only the App Store build sends. **Send Automatic Reports**
beside it, off by default, is handed over the same way: with it on, the
runtime sends the report one of amux's checks takes
([sending reports](DEBUGGING.md#sending-reports)).

A push arrives sealed to one profile: an alert saying only "An agent needs
you", and under its `amux` key the host id of the profile it is for (`to`) and
what the daemon sealed (`sealed`; [the service's side](CLOUD.md#push-notifications)
has the format). The notification extension picks that profile's key, opens it,
and writes the agent's name over the title and what it wants over the body,
in the same words as its fleet row, because both call `PushWords`. It leaves `amux` naming the host and
agent, which is what the rest of the app reads (`PushPayload`), and sets a
thread per agent. A push it can't open stays the plain alert, as it does between
a restart and the first unlock. The extension has a few megabytes to live in, so
it links `AmuxPush` and nothing else; `just ios scope-audit` checks that none of
the Rust bridge reached it.

When one wakes the app in the background, the system hands over the raw
payload rather than the extension's rewrite, so `PushPayload` opens `sealed`
itself, and `Phone.warm` (`PhoneApp::warm`) brings the notified agent's replica
current on the profile that trusts that host without pulling other agents,
waits for it to catch up, and returns. A tap on the notification opens the chat
via `PhoneHost`. One the extension couldn't open is tried again then, since the
phone may have been unlocked since, and one that still names nobody opens the
fleet. A push for a host no profile trusts is left alone. In front of somebody
the account on screen never changes under them; a tap on a notification for
another account's host brings that account forward. A push about the chat on
screen shows nothing, since the chat already says it (checked against
`PhoneMirror`'s top page), and a sheet over the chat means it isn't on screen.

A notification only opens its chat; it carries no Allow or Deny, since the
request makes sense only beside what the agent was doing. The app asks for
permission from a card on the agent list ("Get notified", with Not Now) and
from **Notifications** in **Settings**, which asks if nobody has yet and
otherwise opens the system's settings for the app. Not Now is kept in the
app's defaults. Whenever the app comes to the front, and whenever the set of
agents waiting on somebody changes, it removes the delivered notifications
whose agent no longer needs anyone (`PushPayload.stale`). The tap is handled
with the completion-handler form of `didReceive`, on the main actor: its
async form ran off the main thread and crashed the app as it came forward.
Both are offered only to an account on screen that is signed in with Pro, since
a push is sent for nobody else; Debug and Measured builds offer them to anybody,
for a push handed to the simulator.

`app-core`'s notifications feature and `PhonePlatformImpl` keep each profile's
notifications as they should be. A profile wants them when iOS allows them and
its account is signed in with Pro, by the relay link's word or else what the
account service last said. It then has a dedicated Curve25519 key, never the
identity key, kept in a keychain group the
extension shares, on this device only and readable after the first unlock so a
locked phone can open a push. The public half is said to the runtime
(`want_notifications`), which puts it on the profile's own inventory entry, and
the token goes to the account service (`PUT /api/devices/{hostId}`), `sandbox`
from a Debug build and `production` otherwise.

The runtime keeps the key in memory only, so it is said at every start, and
before anything else is known: a host that reads this phone's entry without it
forgets the key. Holding a key is also how the app knows, across launches, that
a profile was registered. The token is registered at every launch, since it can
change. The permission being turned off, signing out, leaving and losing Pro all
take the key back, delete it and `DELETE` the row, signing out and leaving first,
while there is still a bearer. A profile nothing is known about yet keeps what it
has: a phone just started has heard nothing of an account not on screen. If the
`DELETE` fails, the row stays, and receives nothing once the phone's next link
tells its hosts the key is gone.

## The store

The store is the workspace's `store` crate, built with SQLite bundled rather
than the system library, on the device and in the simulator alike. SQLite
fixes therefore reach installed phones through an amux update, not an iOS
update. The packaging recipe's linkage check proves the linked app carries
SQLite rather than loading it, and `just test-store-ios` runs the store's own
suites on the pinned simulator.

A missing store is an ordinary empty cache and opens as an empty fleet. If
the installation cannot start or its store cannot be used, the whole shell is
replaced with `StoreFailureController`: the cause and one Relaunch action, with
no fleet or chat left usable behind it. Relaunch stops and starts the
installation again.

## Reporting a problem

Reporting is in every build, Release included. After a system screenshot,
or from Report a Problem, the app freezes its own frame and opens a report
over it; the person can mark rectangles and write a note. There is no shake
gesture. The shell lays the offer and the report over its tabs and pages
(`ReportOverlayView`), drawn from the core's report page; a question the
report asks is an alert over whatever is presented on top. `PhoneHost.beginReport()` freezes the frame and hands its
source to `PhoneCore` (`app-core`'s reports feature), which requests the
profile's diagnostic dump and, on Send, asks `PhonePlatformImpl` to redact any
hidden boxes out of `frame.png` (`Effect.readPicture`, answered via
`PhoneApp.fileRead`) before submitting the report through `app-driver`. The
bundle carries the minute of the installation's `runtime.log` before it,
masked. The build stamps its checkout revision into the app, and each report
carries it as `git_sha`.

A report is filed under the account on screen when it is signed in, and under
nobody otherwise. A failed send keeps the same bytes and creation time, and Retry
names the report the runtime kept so the same one goes again. Captured
reports are read with [the debugging guide](DEBUGGING.md).

A crash of the app itself is told by MetricKit (`PhoneCrashes` in `PhoneHost`)
at the next launch and forwarded to `app-core`'s crashes feature. The app asks
whether to send it, or sends it without asking when **Send Automatic Reports**
is on; its answers are Send, Always Send, which turns that on, and Don't Send
(the same words as the Mac app's). What is sent is on
[reading a crash](DEBUGGING.md#reading-a-crash).

## Building

Use an Apple silicon Mac on macOS 26.6 or later with Xcode 27.2 (27B52),
the iOS 27.2 simulator runtime, Rust with the `aarch64-apple-ios` and
`aarch64-apple-ios-sim` targets, and `just`.

```sh
just ios simulator     # create and boot the pinned simulators
just ios build         # the debug app, bridge and all
just ios unit          # package and app-hosted unit suites
just ios lint          # feature rules and the copy inventory
```

### Builds

Buck2 builds the app, like the rest of the workspace
([building](BUILD.md)): every package, the app, its notification extension
and every test bundle is a target in `apps/apple/BUCK` and the packages'
own `BUCK` files, built by the rules in `build/apple.bzl` through this Mac's
`forge` worker, so a change rebuilds only what it reaches and another
tree's build of the same inputs is a cache hit. There is no Xcode project
and no `Package.swift`. To debug, attach Xcode to the running app (Debug →
Attach to Process); Instruments runs through `xcrun xctrace`, as `just ios
profile` does.

`just ios build` builds the app for the golden simulator and copies it to
`target/ios/Debug-iphonesimulator/Amux.app`, where every recipe that installs
it looks. `--configuration measured` builds the optimised app the
performance suite drives (`target/ios/Measured-iphonesimulator`), and
`--device` builds for the phone plugged into this Mac and signs it for
development under the Team ID in `apps/apple/Signing.local.xcconfig`. A
target platform picks the configuration:

| Platform | Configuration |
| --- | --- |
| `//build/platforms:ios-sim-shipping-phone-dev` | Debug, the default: the driving tools compiled in (`AMUX_DEBUG_TOOLS`) and the bridge built with them |
| `//build/platforms:ios-sim-shipping-measured` | Measured: optimised Swift, the same bridge |
| `//build/platforms:ios-sim-shipping-release` | Release: no `Amux/Debug/`, no `AmuxTestSupport`, the shipping bridge |
| `//build/platforms:ios-shipping-...` | The same three for a phone |

A build for a phone comes out of Buck2 unsigned, since a signature names a
certificate in this Mac's keychain, which no build can declare as an input;
`build/apple/sign.py` signs it, inside out, with an installed profile. The
generated Swift mirrors of the bridge's values (`AmuxValues`) are a build
output too, written from the Rust definitions on every build that needs
them. `just ios scope-audit` opens a built Release bundle and refuses one
that carries a debug surface or an excluded platform; there is no Mac,
Catalyst or iPad target.

The unit suites are Buck2 tests: `build/apple/xctest.py` writes the
`.xctestrun` Xcode would have written for the bundle and runs `xcodebuild
test-without-building`. A suite that needs the simulator leases one from
`wt`'s `iphone` pool inside its own action, so two trees never drive one
device, and a passing result is cached like any other: a second tree's run
of the same inputs is a hit. On CI, which has no `wt`, the job boots the golden simulator after compiling
and passes its udid dynamically to `forge` via `forge.py set-env` ([The macOS
jobs](CI.md#the-macos-jobs)).

Recipes name a kind of device, never a device. `golden` is an iPhone 17 Pro
on iOS 27.2 at 3×, the device every budget and baseline is pinned to;
`small` is the iPhone SE (3rd generation) on the same runtime, for the
narrowest supported width. `apps/apple/Tools/ios_simulators.py` decides which device a
kind means: inside a `wt` worktree it is the one leased for the command
(`scripts/with iphone -- ...`), so two checkouts never drive one device;
elsewhere, including CI, it is `amux-iphone-1` or `amux-small-1`. The
recipes pin en_US, a 12-hour clock, 9:41, a full battery and the requested
appearance. A simulator change means reviewed baseline changes, with the new
pin and its reason in the commit message.

## Driving a debug build

A build with the driving tools opens a door: newline-delimited JSON on
loopback, one request per line, defined in `AmuxTestSupport/Door.swift`. The
door drives the running app itself. It never opens a screen with invented
state behind it; every picture it takes is of the app. `query` returns what
is drawn, with accessibility identifiers, labels, values, frames and enabled
states; `tap`, `type`, `paste` and `scroll` act the way a finger does, and
`tap` with `after` finds its element and holds the screen still first, then
presses that many seconds later, so a measurement begun meanwhile sees only
the app's answer;
`search` makes the system search field on show hold some text, since that
field takes no name from the screen; `choose` picks an item by its title
from a dialog or a menu the system drew, whose items carry no names;
`perform` runs an element's named accessibility action, which is how a hold
or a drag that has one is driven;
`pair` pairs with a machine by the link of the code it shows;
`appearance`, `dynamicType` and `assist` change how the app draws; `geometry`
says whether identified elements report their frames, which a tap needs and a
measurement leaves off; `settle` waits for the app to stop drawing and for
the system to finish moving a sheet, a page or the keyboard;
`capture` photographs it. `connect`
signs the app into a served relay, and `cloud` and `store` script what the
account service and the App Store answer, for journeys about accounts and
purchases.

By hand, `testnet ctl phone` speaks the door to the app on a leased
simulator ([TestNet](TESTNET.md)).

The door reads the window's own view and accessibility tree
(`VisibleTree` in `Amux/Debug/`), sheets and pushed pages included, so what
it reports is what VoiceOver reaches, and it acts only on what a touch at that
point would reach: a hidden tab or the page under a pushed one holds elements
too, and is passed over. A container that is no VoiceOver element is reported
by the `amuxReport` a screen gives it. Windows the system draws over the app,
a menu or a dialog, are read too, topmost first.

Two gestures have no in-process way in: drawing a box on a report, and
swiping back from the screen's edge. They have no accessibility action
either, so they are checked by eye. A range on the review page is
selected in process through each line's "Select line" action, which acts as
a tap does.

`open` goes where a person would tap to: a tab (`home`, `hosts`, `you`), or
a page (`conversation`, `pin`, `new-agent`, ...) about a machine or agent the
runtime lists, named in the request's `fixture` field. A page about something
the runtime does not list is refused. On its own the app has no machines, so
anything beyond the tabs is reached against a served test network, which is
what the journey and accessibility recipes set up.

## Testing

Use the cheapest test that can see the regression:

| Layer | What it holds | Recipe |
| --- | --- | --- |
| Unit suites | Model state, decisions and projections, without rendering; and each group of screens mounted from a screen the core made (`PhoneScreens`), its controls pressed, and the intents they send recorded (`PhoneShellTests`) | `just ios unit` |
| Journeys | Real taps and typing, routing, persistence, where each element of a screen is drawn, and the machines on the other side | `just ios journey` |
| Accessibility audit | Every control on every drawn state has a VoiceOver name and a 44 pt target | `just ios accessibility` |

Journeys prove actions; a picture of a final state proves nothing about the
actions that produce it. How the phone's suites fit the rest of the testing
is on [the testing page](TESTING.md), and the served networks they run
against are on [the testnet page](TESTNET.md).

### No picture is compared

No check compares a picture of the phone. The app once compared 446
photographs of its components, exactly, on every push. A photograph of a live
screen is finished by the simulator's render server on its own schedule, so
the comparison kept failing with nothing wrong: a screen still changing when
it was photographed, or a baseline an intended change had left behind. It
caught no bug in the weeks before it was removed, took a third of the gate's
time, and nobody reviewed pictures a nightly run made. A change to colour,
spacing or type is therefore seen only by someone looking at the screen.

The phone journeys draw the app's own frosted surfaces flat, as a person who
turned Reduce Transparency on sees them (`FrostedView`, in
`AmuxDesign/UIKit/SurfaceView.swift`): the journey driver turns the app's flag on at
every launch, including the reopens a story makes, so the picture each screen
leaves for review shows the screen finished. The system's bars keep their
glass there; a journey compares element geometry, never those pictures.

### Screens the core made

The screens the unit suites mount are not built by hand. `crates/phone-stories`
runs the phone's core in front of devices held in memory as the tests build,
does what each story says to them (the fleet empty or busy, filtered, a chat
with an ask, a review with comments, large text), and writes each screen as
the bytes the bridge would hand the app. `PhoneScreens` (`AmuxPhoneScreens`)
reads one into the same mirror the app keeps, without linking the bridge, and
a test mounts the real controllers over it with a `PhoneDoing` that records
what they send. A story is a screen a person reaches in one state that changes
how that screen is put together; the list every client's storybook is held to
is `tests/stories.json`, and nothing checks the phone's screens against it.

### Journeys

`journeys/manifest.json` declares the stories every client is held to, each
with a claim, the clients it runs on and the served topology it runs against
(`phone_topology` for the phone where it differs). `just ios journey` runs
every story written for the phone; name stories to run some, or pass
`--native` for the ones only the phone runs:

```sh
just ios journey
just ios journey reach-host manage-agent
just ios journey -- --native
just ios journey -- --device preview-localhost preview-vite
```

`--device` tells the stories on the phone plugged into this Mac instead of
a simulator, as `just ios perf --device` does: the debug app is built for
the phone and signed with the local signing file's Team ID, and the served
network listens on the Mac's side of the phone's USB link. The phone must be
unlocked. Stories that reach into the simulator itself (its keychain, its
push service, its pasteboard) need a simulator; the preview stories do not.

`testnet journey phone` starts the story's topology with `testnet serve`,
installs the debug app fresh on the leased simulator with the
reduce-transparency flag on and the system's application accessibility
switched on (the system otherwise turns it on by itself partway through a
run, and with it on the app exposes more elements, so a screen's geometry
would depend on which journeys ran first), and acts only as a person would, through the
door: tap, type, paste, pair by asking a machine or by the link it printed. It judges
by what the machines recorded (the served network's chat, inventory and
provider-input reads) and by screens compared with reviewed goldens under
`journeys/goldens/phone/<story>/`. A screen's golden is its element geometry,
`<screen>.elements.txt`: one line per element the door reports, with its words
and its frame in whole points, compared word for word and frame for frame. A
line with a name is what the app declared; one without is an element of the
real accessibility tree, so it is what VoiceOver reaches and reads. Nothing
inside an element is reported, as VoiceOver reaches nothing there: words
missing from a recording are words the screen never says aloud.
Ages, keys, durations and the phone's own name are masked, an element a
story names volatile keeps only its name, and tab pages covered by a pushed
page are left out. The chat's header and composer stand around every screen of
a chat, so a screen records only that they are there and in what state
(`chat.model | <bar> |`); their words and frames are recorded by the stories
that take `bars`: at rest, with the agent working, with its machine away, and
at an accessibility text size. A change to the composer then moves those few
files, and what else a change moved is there to be read. Both phones record
through one module (`crates/testnet/src/journey/golden.rs`).
Each compared screen is photographed too, into
`target/journeys/phone/<story>/actual/` beside its geometry, for a person to
look at; the picture is never compared. `UPDATE_JOURNEY_GOLDENS=1` rewrites
the geometry that differs; review it before committing. Every launch starts
with the local-network line answered (`-localNetworkExplained YES`), as a
person past their first run would; a story that is a first run asks for it.

The machines in a journey are real daemons with scripted providers, and the
relay is a real relay beside a stand-in account service that mints its
credentials. Account and purchase journeys script the account service and the
App Store through the door. None of this is production sign-in, billing or a
live provider; the by-hand recipes on [the cloud page](CLOUD.md) are.

### The accessibility audit

`just ios accessibility` serves `journeys/topologies/phone-audit.json`,
pairs with its desk by comparing the number and taps to each page a person
reads: pairing, hosts, the fleet, an answered chat, a question, the way out of
an ask the phone cannot answer, a draft holding two files at an
accessibility text size, Settings and New Agent. At each one it asks a
running UI test (`AmuxUITests/AccessibilityAuditTests`) to audit what is on
screen: every control has a name VoiceOver can read and at
least a 44 pt target, and a bar's menu opens for a touch. It is a UI test because XCUITest is the only
accessibility client an app cannot be for itself. Links inside an agent's
prose are judged on their name only and listed in the record, which lands in
`target/ios/accessibility/`.

### Verification recipes

| Recipe | Runs |
| --- | --- |
| `just ios gate` | Lint, script tests, simulator, one build of the app and every suite, then the unit suites. CI's iPhone app job runs the same suites on every push ([CI](CI.md)). |
| `just ios captures` | The store suite on the simulator, journeys and the accessibility audit. On demand in CI. |
| `just ios shipping` | The Release scope audit. `just ios release` audits the bundle it signs the same way. |
| `just ios measured` | The phone measured on this Mac: `just ios perf`, on an enrolled Mac only ([Performance](PERFORMANCE.md)). |
| `just ios verify` | The workspace's format, lint, tests and specs, then all four of the above. A failing build stage ends it; any other failure lets the rest run and is named at the end ([CI](CI.md)). |

## Large text

At accessibility text sizes the phone reflows rather than cuts:

- A docked ask card is never taller than the chat less its header and a
  48-point glimpse of the feed. Past that, its subject and choices scroll
  under its answer buttons, which stay pinned at the foot of the card. Two
  buttons that do not fit side by side stack.
- A settings row (`FieldRowView`) puts its value under its label and wraps it.
  The Appearance control goes under its label, one choice under another if
  it must, and never breaks a word.
- An agent's row gives its second line two lines, and its place keeps one
  line and loses its middle.
- New Agent is a sheet with the system's bar, so its title and Cancel need
  nothing of their own; its rows are settings rows, and its last row always
  scrolls clear of the Start bar, whose height it measures.
- The chat header pill stops growing at the largest ordinary size, as the
  system's own bars do. A tap opens the overview, which gives the branch and
  its place in full. The composer's model
  chip gets a line of its own and wraps.
- A step row stacks its verb, its subject (two lines, cut in the middle) and
  its counts, so a file keeps its name.

## Copy

[The copy standard](IOS_COPY.md) sets wording, case, terms and punctuation.
`just ios lint` runs `apps/apple/Tools/strings_lint.py`, which finds the copy
in the app and its packages (`String(localized:)`, an `AmuxLabel`'s words, an
`AmuxButton`'s or `AmuxMenuButton`'s `label:`, a menu item's title, an
alert's title, message and buttons) and checks each against the English
catalogue, `apps/apple/Amux/Resources/Localizable.xcstrings`, or an exact
non-copy exemption. The Mac's screens are not checked yet. A copy change
includes the journey geometry that names the words.

## The app icon

The icon is the amux mark from [the logo's master](BRAND.md), committed in
`apps/apple/Amux/Assets.xcassets/AppIcon.appiconset/` as three 1024×1024
images, one per home-screen appearance: `AppIcon.png` on black,
`AppIcon-Dark.png` with a transparent ground for the system's dark backdrop,
and `AppIcon-Tinted.png`, the white silhouette the system recolours. The
asset catalogue compiler derives every size from them, and nothing in the
build regenerates them. `just logo` writes all three to `target/brand/` as
`app-icon.png`, `app-icon-dark.png` and `app-icon-tinted.png`; changing the
icon means re-exporting and copying those over the committed files.

The App Store enforces three rules that a simulator build never shows:

- **No alpha channel** in the default icon. An icon with one is rejected
  outright; the dark and tinted icons keep theirs.
- **A 120×120 iPhone icon in the bundle.** The catalogue compiler writes
  `AppIcon60x60@2x.png`; an upload without it fails with code 90022.
- **A top-level `CFBundleIconName`.** The bundle rule writes it
  (`build/apple/apple.py`).
  The compiler writes its own copy nested inside `CFBundleIcons`, which is not
  where Apple looks; without the declared one an upload fails with code 90713.

`scripts/tests/icon_test.py` checks the committed default icon has no alpha
channel, and `just ios scope-audit` refuses a built bundle with no top-level
`CFBundleIconName` or no `AppIcon60x60@2x.png`.

## Checks only a phone can make

The simulator cannot stand in for these; they are done by hand on a physical
iPhone running a Release build before a release:

- Take a system screenshot with the thumbnail preview enabled, and again with
  the full-screen preview. Each time the app's Report prompt appears and opens
  the frozen frame, without a Share step or Photos permission. The report
  journey covers the notification and the app's side of it; it cannot post a
  real system screenshot.
- Dictation: with the caret inside a draft, tap Dictate, grant speech and
  microphone access, and speak. The words appear at the caret as spoken, the
  composer says it is listening, and Stop Dictation keeps the draft. Denied
  access offers Settings, and unavailable on-device recognition leaves the
  draft intact. The simulator covers the denied state only.
- VoiceOver navigation, Dynamic Type, Reduce Motion, Reduce Transparency and
  the system pickers, on supported phones.
- Timing on the oldest supported phone: cold start, reaching a paired host's
  fleet, scrolling a long chat while it streams on ProMotion and standard
  displays, thermal state and battery. `just ios perf --device`
  ([performance](PERFORMANCE.md)) measures the launch, reaching the fleet,
  streaming and idle on an enrolled phone plugged in over USB; battery and a
  standard display stay by hand.

The notification extension is one of these. `xcrun simctl push` adds its request
straight to SpringBoard, past the delivery path service extensions run on, so a
simulator never starts it, whatever the payload says. From iOS 27 the
simulator also refuses a push to an app without notification authorization,
and the alert that grants it is out of the journey driver's reach, so the
`push-wake` journey has the app take provisional authorization, which iOS
gives without asking, through the debug door first. A build embeds it and the
system registers it there, and its opening and words are tested in `AmuxPush`
against what the daemon's own code sealed, but it reading the app's key from
another process and rewriting a live notification happen only on a phone, as does
getting a real token. On a phone: turn notifications on with a Pro account and
leave an agent asking on a host; check the lock screen says who and what, that a
tap opens the chat, and that a restarted phone shows the plain alert until its
first unlock.

## How the larger views work

Most screens only lay out what the mirror holds. A few measure, draw or take
input themselves, for reasons measured on a phone or argued from what they
must do; each is described here with its reason.

### The transcript list

The transcript is the longest list, the only one that grows while somebody
reads it, and the one people scroll for minutes. It is a `UICollectionView`
(`FeedView`, in `AmuxFeatures/TranscriptList.swift`) with a layout of its own
(`FeedLayout`) and a diffable data source over the rows `ChatMirror` holds,
the notices around them, the activity line and a prompt on its way. Each row
is a native cell of its kind (`NativeTranscriptCells.swift`: prose, a fold's
line, a grid of steps, a prompt, a rule, a notice, the activity line),
configured from the row's value and re-measured only when
`ChatMirror.revisions` advances for that row. The cells read one
`CellEnvironment` (the design, the reduce flags, the text size, the code
highlighting, the chat's host, whether the screen is being photographed),
handed down by the chat screen. The list's data is every row `ChatMirror`
holds; nothing bounds what it draws, because it lays out only the cells in
view.

The rows' heights are the list's own, not UIKit's self-sizing. `FeedLayout`
stacks the rows by height (the arithmetic is `FeedStack` in `AmuxFeed`, and
when the reader follows is `FeedFollowing`, both shared with the Mac's feed),
measures a row when it first comes within a screen of view, with the cell
showing it or else a cell of its kind kept off screen, and forgets a height
only when the model says that row was read again (its closing words are part
of the row), its rail's join to the row below changes, its pictures arrive,
the width changes or the cells' environment does. Rows are measured one at a
time, nearest the reader first, the rows below each moved by what it
measured: at the estimate far more rows stand within a screen than fit once
measured, and a finished turn's answer is a tall row. The heights stay with
the chat (`MeasuredRows`, for the twelve chats opened last, holding only rows
the chat still holds), so opening the chat again measures only the rows that
changed since. The list reports no safe area to its cells: it runs under the
status bar, the header and the home indicator, and a cell passing under them
took their insets as padding and drew taller than it was placed, over the row
below.

UIKit's self-sizing was tried first and measured out: it measures from
estimates on demand, keeps what it measured by index path, animates each
result, and measures every cell on screen again whenever one moves, which
under the stream at the window's cap (every arrival also drops the oldest
row) cost most of a frame per arrival; and three times a row was drawn in
another row's frame after rows landed above it. With heights known before a
row is placed, an arrival is one insert and one re-stack.

Two stacks of SwiftUI rows were measured failing before it. A `LazyVStack`
over every held row froze for over 90 s placing the whole list when a reader
jumped to the top of about 1,100 rows, and forgot the heights it had measured
when rows were inserted above, so no correction could hold the reader's
place. A plain `VStack` over a bounded run of 240 rows kept the place, but
placed all 240 rows again on every arrival: under `just ios perf`'s stream
(fifty rows a second into the chat on screen) the main thread sat at 99.9%,
about 60 ms of layout per frame, eighteen frames a second and a hitch time of
650-720 ms/s against a budget of 5. The list lays out only the visible cells
and keeps the reader's place itself, and the suite's streaming numbers
([performance](PERFORMANCE.md), "The phone") are its measurement.

What the list owns, and what stays in `app-core` / `ChatMirror`:

- The reader's place. On every change to the sequence while the reader is
  in history (a page landing, a notice above the oldest row coming or
  going, the window dropping rows), and in every layout pass that measures
  rows above the screen, the row crossing the top of the view is put back
  at the same position on screen before anything is drawn, so nothing the
  reader is looking at moves. A reader following the newest row is kept at
  the bottom in every layout pass instead: rows arriving, rows measured,
  the keyboard, a notice or a card changing the space under the rows. In
  history the same changes keep the reader's distance from the bottom, so
  the keyboard lifts the rows being read instead of covering them, except
  under a finger. `FeedFollowingTests` (in `AmuxCore`) holds these rules and
  the stacking.
- When heights change. Only at the start of a layout pass, with the move
  that answers them, before the cells are placed. UIKit asks for rows at
  other moments, among them while a finger moves the list, ahead of the
  scroll callback that judges where the reader is: a row above the reader
  measured shorter than its estimate there shrank the list with the offset
  not yet answering it, and the reader read as past the bottom. Rows under
  a finger are held even while following. No test holds this: only real
  touches bring those moments about, setting the list's offset never does,
  and a test that dragged the list with synthetic touches on the CI
  simulator failed about one run in four with its first drag undelivered.
- Where the reader is. Following is read from the scroll view at each
  move, never from the callbacks that end one, which UIKit skips whenever
  something else stops the movement. The reader moving the list away from
  the bottom stops following at once, so a glass arrow back to the newest
  row stands over the rows, and rows arriving meanwhile are held by the
  session and it becomes New activity; the reader bringing the bottom
  within 24 pt follows again at once, mid-flick included. Any other move
  follows only by landing on the bottom, as UIKit does when the rows under
  a reader shrink, so the status bar's scroll to the top is not held back.
  The list's own moves change neither. The core is told each time that changes
  via `PhoneIntent.act`. A cell among the first twenty coming on screen asks
  the core for the page before the oldest row.
- Going to the newest row. The feed's `toNewest` counter is bumped by
  `app-core` when somebody asks for it (a send, a resume, a reset, the way
  back), never on an arrival; the list goes to the bottom at once with the
  move that keeps it, which is nothing when the list is already there.
- What the door reads. The cells' accessibility elements, read from the
  window's tree like every other screen's; only rows with a cell (on screen
  or prepared) are there.

### The composer's field

A draft's attachments stand in its words where they were put, as on the
Mac: a paste, a photo or a file goes in at the caret as a chip, moves with
the words typed around it, is copied and pasted back as the attachment it
is (elsewhere it reads as its name in brackets), and goes with one
backspace. The field is a `UITextView` (`DraftTextView`, in
`AmuxFeatures/TokenTextField.swift`) whose chips are text attachments
(`IOSAttachmentChip`, in `AttachmentChips.swift`): the text system lays an
attachment out among the words, the caret steps over it as one character,
and undo, copying and selection treat it as the one thing it is. The field
grows to eight lines, then scrolls, keeping the caret in view as it grows.
Putting a chip in and taking one out are each an undo step of their own.

The composer's field and the New Agent page's first message field are driven
by `AmuxMirror.CoreField` over their text views. A picked file's bytes are
read off the main thread and handed to `PhoneApp.fileRead`, and the chip goes
in at the caret. An overlay (`DraftChipOverlayView`) lays an element over each
chip, where the text view says it stands: VoiceOver reads a chip by its name
and offers Remove on a target of at least 44 points, and the door finds a chip
as `chat.attachment`.

The + beside the message box puts up two cards, Photo and File (`AttachCards`).
They are a view over the screen's own, told only where the box stands, so any
screen can put them up, whoever draws its box. They are no part of the
screen's layout: the box and the keyboard stay as they are, the cards appear
and go in place above the box, and the system's picker comes up once they are
gone.

A chip names the file cut in its middle, so the extension stays, with its
size beside it in a fainter face. What it sends is a `Draft`: the words and
attachments as ordered parts. The parts become text with one placeholder
per attachment only in Rust, so the phone cannot send an attachment without
its place.

A sent message draws the same parts where they were written (the parts are
cut into pieces by `MessagePiece` in `AmuxWords`, shared with the Mac): a
file as a chip in its line, a picture alone on its line as a picture up to
260 by 200 points, one inside a sentence as a small picture in the line,
and a pasted text as a raised well in the monospaced face cut at eight
lines, with "Show all N lines" to open it. A picture whose bytes have not
arrived draws a placeholder of its size and is drawn again when they land.

### The review page

The review's code is drawn, not laid out as views. `ReviewFeedView`
(`AmuxFeatures/ReviewScrollView.swift`) is a scroll view that places its rows
from one index of the files' sections (`ReviewSectionIndex`, in
`AmuxReview`, shared with the Mac) and draws code, breaks, files' heads and
notices with CoreText into strips 128 points tall that stay where they are in
the page (`CodeStrips`), so a scroll moves what is drawn and draws only the
strips it uncovers. Each strip is an 8-bit opaque layer the width of the
screen, inside Metal's limit on a layer's size and clear of the blending a
16-bit one costs. Only the comments, the comment being written and what
stands above the files are views, made for the rows near the screen. On a
120-file, 18.6k-row review, a lazy stack of row views measuring every line
dropped 40 of 40 frames on a scroll and froze for 562 ms (930 ms at worst) on
a large jump; the drawn page drops one frame in 40 and jumps in 8.4 ms.

The page lets a finger draw across a run of lines to comment on them, as text
is selected: a line held for 0.3 s starts the selection, the selection follows
the finger through the lines of the file it began in, and a finger held in the
56-point band at the list's top or bottom edge runs the list under it, faster
the deeper in, stretching the selection as lines come under it. A tap selects
one line and a tap on another line of the file stretches it; VoiceOver selects
with an action on a line. Because the page draws its own rows, it knows which
line is under a finger from the rows' places, however far the reader has
scrolled. A `UILongPressGestureRecognizer` fails as soon as the finger moves
before the hold is up, which leaves the touch to the scroll view, and once
held it reports where the finger is until it lifts.

Two fingers on code, in a file, a review or a terminal, set the size of all
code on the phone as they move (`CodePinch`, a pinch recognizer on the views
that draw code), without taking the scroll's touches.

### Opened attachments

An opened attachment covers the screen and is pulled down to go
(`AttachmentViewer`). The system's preview draws a file in another process
that keeps every drag from the app, and its own swipe down never fires for a
picture; on a sheet, its pan took the sheet's swipe. So a picture is drawn by
the app, zoomable, a video plays in the page, and other files keep
the system's preview inside a page of the app's own, under its bar, and the
page takes the pull.

### Working motion is run by Core Animation

The mark beside each working agent moves while nothing else changes. Redrawn
on the main thread at every display frame, as the marks and the chat's
activity line once were, the motion kept the main thread busy with nothing
arriving: on an iPhone 14 Pro (`just ios perf --device`), a working chat held
it at about 31%, and about 16% once the line was a fixed canvas capped at
60 Hz; home with a working fleet the same. And the motion stopped whenever the
main thread was busy, as it is for the moment a chat opens.

`WorkingMotionView` (in `AmuxFeatures/WorkingMotion.swift`, drawn by
`StateMarkView`) runs the marks as layer animations, which the render server
plays without the app: `MarkMotion`'s functions are sampled at 120 a second
over one period into keyframes, and each animation begins as far into its
period as the wall clock is, so every mark on a screen keeps the same phase.
A reader who asked for less motion still sees which agents are at work: each
mark keeps its shape and place and only fades in and out on its period. A
screen being photographed gets a still frame drawn from the same functions.
The main thread idles at about 2% in a working chat and 4% on home, and the
motion keeps its pace while a chat opens.
