# The iPhone app

*For developers building, changing or testing the iPhone app.*

The iPhone app is native SwiftUI, iPhone only, with iOS 26.0 as its minimum.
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
| `AmuxCore` | The Swift side of the bridge (`Runtime`, `Profile`, `Chat`), the observable stores screens read (`RuntimeCoordinator`, `StoreBundle`, `ChatModel`, `FleetStore`, `HostsStore`, `AccountRegistry`), the account service adapter (over the shared client in Rust) and the App Store's, web sign-in, local-network discovery, report assembly and signposts; builds for macOS too, for the [Mac app](MAC.md) |
| `AmuxCore/AmuxValues` | Swift mirrors of every value the bridge carries, generated from the Rust definitions; never edited by hand |
| `AmuxCore/AmuxWords` | How the Apple clients word and place those values: a fleet row's state (decided on the card) and second line, the chat's typed facts, how a run of tool steps folds and joins the rail, the agent's markdown blocks drawn as attributed text, places and ages. Shared with the [Mac app](MAC.md) so both say the same words, and free of the bridge so the Mac's storybook can link it |
| `AmuxCore/LaunchClock` | The one piece of C in the app: an image initialiser that marks the end of dynamic loading for the cold-start split |
| `AmuxDesign` | Light and dark tokens, bundled faces, type scaling, glass, motion and thumb-target geometry |
| `AmuxFeatures` | The screens, as functions of the state and actions they are handed, plus the registered UIKit leaves |
| `AmuxPush` | What opening a push takes: push keys in the keychain, opening and decoding what a daemon sealed, and the words a notification says. No Rust and none of the other packages, because the notification extension links it |
| `AmuxShell` | Tabs (Agents, Hosts) and the Settings sheet, routes, deep links and speech dictation |
| `AmuxTestSupport` | The driving door's protocol and the scripted account, App Store and chat stand-ins |
| `apps/apple/Amux` | The app target: entry point, `Composition` (which assembles every store and service), report capture, and under `Debug/` the door server and the component catalogue |
| `apps/apple/AmuxNotifications` | The notification service extension: opens a push on its way to the screen and writes what it says over the plain alert |

`AmuxCore` links the bridge as the module `AmuxApp`: the bridge's static
library for the platform being built and its generated header, both Buck2
outputs (see [building the bridge](EMBEDDED.md)).

`apps/apple/Tools/feature-lint.sh`, run by `just ios lint`, holds
`AmuxFeatures` to three rules: no UIKit outside a registered leaf, no
platform conditionals, and no spinners. A screen waits by showing what it
already has, marked as not yet confirmed, rather than covering it.
`apps/apple/Tools/test-waits-lint.sh`, run beside it, refuses a Swift test
that yields a fixed number of times and hopes a task has finished: an
action that waits on a host returns its task (`ChatModel.send()`,
`attach`, `reachedTop()`, an answer), and a test awaits that, or yields
until a condition holds.

## From the runtime to a screen

The shell draws the tab somebody is looking at. A tab is built when it is
first reached for and kept from then on, so coming back finds it as it was
left; the home's rows, grouped in `RowGroup`, are built as they come near
the screen. Both are what a cold launch's first frame is made of, and
building both tabs and every row for a launch that showed one tab and
ten rows was most of its time.

The fleet is the system's `List`, for the system's row actions: a row
swiped left settles (or, once settled, un-settles, beside Delete), swiped
right pins, and held offers the same with Rename. The settled agents sit
behind one row at the list's foot, on a page of their own; a search finds
them under the rest, and the narrowings (needs you, working, a host) are the
search field's scopes. Pushed pages keep the system's back button, chevron
only, so its edge swipe follows the finger and can be changed mid-way.

`Composition` builds one `RuntimeCoordinator` per process. The coordinator
starts the installation under Application Support (`amux/installation`),
reading the phone's own store before any network is dialled, so the first
frame after a launch is what the phone last held. It opens the fleet of the
profile on screen and feeds that profile's `StoreBundle`: the fleet, hosts,
pairing and New Agent stores one account's screens draw from.

Swift owns the loop. The library's cores step on one serial queue,
`CoreLoop`'s in `Runtime.swift`; links, channels and gRPC run on one confined
Rust thread, which never calls into Swift. Whenever something waits for a
step, the library makes a descriptor readable, and a dispatch source watching
it from the core queue steps there. A step hands back what to do: what moved
in each open fleet and chat, as deltas decoded on the core queue and applied
on the main actor; the answers to acts, each to whoever awaits its ticket,
after the deltas of what the act moved; and the profile list when it moved.
The cores' timers sleep on the confined Rust thread
and come back as ordinary inputs that make the descriptor readable, so Swift
arms none. Reads return at once on the main thread. Every call that blocks
until the cores have done something (starting and stopping, opening a profile
or a chat, the profile list, a moment of the app's life) steps them on the
thread that makes it, so it is made on the core queue, never on the main
thread, even when the main thread waits for it.

The fleet and each chat open whole, and after that the runtime hands over only
what moved in them, each field of a delta only when it changed: home's
sections and the hosts for the fleet; for a chat its keys, the rows that
changed, the frame, the head ask, the overview and the settings. Rust keeps
what it last handed over, so nothing is read back or compared on the main
thread. A chat is a `ChatModel` over an open `Chat`:

- It holds the feed's row ids, oldest first, as the deltas move them. An id
  never changes and rows never trade places, so every move is a splice:
  newer rows at the bottom, older ones at the top when the reader scrolls
  up, the oldest the window drops as it trims to its cap of 200 entries
  while the reader follows, and a turn's work going in under its line or
  out again as it opens and folds.
- `following` is told to the session whenever it changes: leaving the newest
  row, and returning to it by reaching the bottom, New activity, or a send.
  In history the session holds arrivals apart from the window, and New
  activity shows from the frame's `arrivalsHeld`; the return releases them,
  or reloads the newest rows when more arrived than the window holds.
- The list lays out only the rows near the screen, so the whole sequence is
  its data and nothing bounds what it draws. A page of older entries is
  asked for when one of the 20 oldest rows comes on screen and the reader
  is in history or the whole chat fits the screen
  (`FeedFollowing.asksOlder`); the runtime picks the page's size. New
  activity, a send and a Reset show the newest rows again.
- Each row is a `RowCell`. A delta hands over the row of every id a splice
  inserts and of every id it held that changed, so one changed item redraws
  one cell.
  Opening or closing a run is handed over the same way, by the next delta.
- The whole list is handed over again only when a delta reloads it, which is
  what a Reset's swap and the reload of a head that moved on do: the rows on
  screen stay until the rebuilt transcript replaces them, and the cells kept
  are read again in place.
- It keeps the head ask's unsent answers for as long as the chat is open,
  so leaving the page loses none of them; a review's comments are saved on
  the agent's host as they are written. The
  draft and its attachments last longer: the chat hands each one, as it
  changes, to the profile's own daemon on the phone, as the terminal hands
  its drafts to its machine's (docs/CLIENT.md), so a draft outlives its
  chat's session and the app being closed, and the chat opens with it again.
  Drafts never
  leave the device, and removing an account deletes its profile and its
  drafts with it. The daemon forgets a deleted agent's draft, wherever it
  was deleted, and nothing typed into its chat while the page leaves is
  kept.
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
  `pastes_as_attachment`, the rule the terminal follows too. The pasted text
  is sent where the cursor was, with the draft's words on both sides of it,
  and its place moves with the words typed around it, by the edit the field
  made: the field's caret after each edit says which of a run of repeated
  characters was typed or deleted, and only a caret that does not fit the
  edit leaves the model to compare the two texts. Its chip still sits above
  the field. A paste keeps its place when a draft is put back, at the end of
  the words too. Photos and files have no place in the field and follow
  every word.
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

Code is coloured by the shared view's highlighting, the terminal's own:
fenced blocks in the agent's markdown and the patch on an edit card. A
row's markdown arrives parsed by the shared view layer, the same blocks
every client draws, and each code block asks the bridge for its runs (`CodeHighlighting`, read from the environment, which the app
and the catalogue set to the bridge's) away from the main thread, and draws
them in the design's `syntax` colours (`Design.ink(_:)`, in `AmuxFeatures`:
the design package holds the colours and no bridge values). Only the open fence
of a message still streaming is asked for as streaming, which the shared
view colours at a bounded rate. An answer that is not settled yet (a grammar
building on first use, a streaming pass under way) is drawn as it is and
asked for again 50 ms later; settled answers are kept by content, so a
block scrolled back into view draws coloured at once, and while a newer
answer is on its way the last one keeps colouring the lines that still read
the same. `SyntaxContrastTests` holds every token colour to 4.5:1 on the
code well and under an edit card's green and red; the Mac's palette is held
to the same rule, by the same checking code (`CodeContrast`), in the Mac's
own tests.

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

`AccountRegistry` remembers only which account is on screen and, per account,
what it last listed and what the account service last said. Which accounts
exist, their addresses and whether they are signed in are the registry's to
say. A profile alone holds and spends its account's refresh token; the app
borrows a bearer from it for its own calls to amux.sh.

The account disc at the top left of the Agents list opens a menu of the
accounts, Add Account and Settings, a sheet with its own navigation stack.
The disc shows the account's profile picture: amux.sh names it in the
`picture` claim of its userinfo answer, the daemon keeps it with the account
when it binds the profile, and the embedded runtime's account view carries
it to the app. Initials stand in until it loads, and where there is none.

What the account buys changes away from the phone: bought on amux.sh,
cancelled in the App Store, lapsed. `EntitlementWatch` asks amux.sh again as
the app comes to the front and as Settings opens, no more than once in
any 30 seconds, and at once after a purchase. When the answer changed, or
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
kept: only then is its refresh token handed to the account's profile
(the runtime's `Bind` act), so an account that was turned down writes nothing
down, and cancelling lets its session go.

The calls on amux.sh, their answers and the choices between them (where a
blocked deletion sends the person, which store bought a subscription) are the
shared client's in Rust, which Android calls too; `AmuxCloudService` holds
what is the phone's own: the browser sheet, a sign-in's session token until it
is kept, and the app's words for each `AccountFailure`. What the app asks of
amux.sh, and how purchases reach it, is on [the cloud page](CLOUD.md).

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

A machine running `amux pair` (or onboarding's pairing step) advertises an
open pairing window: `pair=1` in its TXT record. `LocalDiscovery` reads it
into `Found.pairing_open`, and a change of it alone is handed over without
resolving again. A machine found with its window open is offered as "Pair
with laptop?", and while the Agents list is empty or the Devices tab is in
front, the phone raises the keypad for it by itself, so a first pairing is
opening amux there and typing six digits here. Putting the keypad away is
remembered for that window: the phone does not raise it again until the
window closes and another opens. A machine found with no window open says
"Open amux on laptop to pair" and has no button.

The Devices tab is one list of paired machines in the runtime's order (nearest
route first, then those still being dialled, then away, then offline, by name
within each), each saying how the phone reaches it from the group the runtime
gave it (a row reads "macOS · Local", "macOS · Direct", "macOS · over SSH",
"macOS · Relayed" or "macOS · connecting"). Coming forward, the phone dials
every machine again, and for up to 12 seconds tells the runtime which ones it
is still waiting on and has not heard fail; the runtime lists those as
connecting, by name among the relayed ones, so a machine that answers through
the relay does not move. Machines found and not yet paired are offered as
cards above it. Tapping a host opens its page: how the phone reaches it and,
when it is away or offline, what that means for its agents; its platform,
version, providers and addresses; that its last dial failed while it is
offline (in words, not the dial's raw error); and its key's fingerprint in
full. A host that unpaired this phone offers Pair Again, which opens
pairing with that host.

Pairing is a sheet raised over whichever tab asked for it. By code, it takes
the six digits `amux pair` printed in the system's number pad (a code pasted
as "418 207" fills all six) and tries them once the sixth lands; by link, it
opens straight onto checking the invitation. Either way the machine's name
and how it would be reached (the header reads "Local" for a machine found on
this network, "Relayed" for one reached through the relay) are shown before
anything is trusted, with its
key's fingerprint underneath, and the sheet closes itself once the machine
is trusted. Signing in or subscribing from it opens on the tab beneath, and
the sheet comes back with its pairing where it was when that is put away.

An invitation reaches the app as `https://amux.sh/p#<invitation>`, the address
a machine's QR code holds, which the Camera app opens; the app reads the
invitation's bytes only to refuse a malformed link before it becomes a screen,
and hands the link whole to the runtime. The app claims `applinks:amux.sh` in its
Associated Domains, so the web address opens the app when it is installed,
whether it is running (`onContinueUserActivity`) or not; the payload stays in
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
phone. Every route the shell can push has a built page; `RoutePagesTests`
opens each one.

## Starting an agent

New Agent lists the host's repositories (the folders its person pinned)
first, then the folders its agents worked in lately that are not among them,
then where Claude Code and Codex ran there, all read from the host's entry in
the inventory, and prefills where an agent worked last. Typing searches them
all. A pin beside each folder keeps it among the host's repositories or lets it
go; the host's entry then says so.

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

## Foreground, background and pushes

`RootView` tells the coordinator whether the scene is in the background. In
front of somebody, the browser runs and the profile on screen lists every
agent's source. Put away, the browser stops and forgets what it found, and
only the chats a push opens keep a source. Coming back to the front starts
the browser again and lists every agent again.

The runtime is told of each moment as a lifecycle input, fed on the core
queue: Foreground on coming to the front, Background on going to the back,
Suspending when the app is put away and the system is about to suspend it
(and when a push that woke it in the background is done, if nobody has
brought the app to the front while it waited), and Woken when a push wakes
it in the background. The coordinator hands them over one at a time, in the
order it decided them, so coming to the front just after a suspend dials
everything again rather than being overtaken by it. Suspending says goodbye on every link,
closes them and the relay link, stops dialling and takes no connection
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
seen only by the app, which records them on the account on screen
(`RuntimeCoordinator.record`). The App Store privacy label says what is
collected. **Share Usage** in **Settings** turns it off; the
choice is kept in the app's defaults and handed to the runtime at start and
on every change. Only the App Store build sends. **Send Automatic Reports**
beside it, off by default, is handed over the same way: with it on, the
runtime sends the report one of amux's checks takes to the account on screen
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
itself, and `RuntimeCoordinator.warm` brings the account whose profile trusts
that host on screen, opens that one chat, waits for it to be current, and
returns. A tap on the notification opens the chat. One the extension couldn't
open is tried again then, since the phone may have been unlocked since, and one
that still names nobody opens the fleet. A push for a host no profile trusts is
left alone. In front of somebody the account on screen never changes under
them; a tap on a notification for another account's host brings that account
forward. A push about the chat on screen shows nothing, since the chat already
says it (`Router.chatOnScreen`), and a sheet over the chat means it isn't on
screen.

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

`PushRegistrar` keeps each profile's notifications as they should be. A profile
wants them when iOS allows them and its account is signed in with Pro, by the
relay link's word or else what the account service last said. It then has a
dedicated Curve25519 key, never the identity key, kept in a keychain group the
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
replaced with `StoreFailureScreen`: the cause and one Relaunch action, with
no fleet or chat left usable behind it. Relaunch stops and starts the
installation again.

## Reporting a problem

Reporting is in every build, Release included. After a system screenshot,
or from Report a Problem, the app freezes its own frame and opens a report
over it; the person can mark rectangles and write a note. There is no shake
gesture. The offer and the report are drawn over whichever surface is on
top, a sheet included: the app hands them down as `ReportLayers`, every
surface that can be on top carries `surface()`, and the last of those to
appear draws them. The app takes the report's bundle (the same one Export
Diagnostics saves) the moment the frame freezes, and on Send hands the runtime what only it has
(`ReportAssembly`): a `report.json` declaring the frame present and the
trace absent (the phone records none), and the frozen `frame.png`. The runtime
writes them beside the bundle and uploads the report (`Profile.submitReport`), as
it does the terminal's; the bundle carries the minute of the installation's
`runtime.log` before it, masked. The build stamps its checkout revision into the app, and each report carries it as
`git_sha`.

A report is sent to the account on screen; with nobody signed in, Send is
unavailable. A failed send keeps the same bytes and creation time, and Retry
names the report the runtime kept so the same one goes again. Captured
reports are read with [the debugging guide](DEBUGGING.md).

## Building

Use an Apple silicon Mac with Xcode 26.6 (17F113), the iOS 26.5 simulator
runtime, Rust with the `aarch64-apple-ios` and `aarch64-apple-ios-sim`
targets, and `just`.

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
NativeLink worker, so a change rebuilds only what it reaches and another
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
of the same inputs is a hit. On CI, which has no `wt`, the job makes the
golden simulator before anything builds and every suite runs on it, by the
udid the runner's NativeLink worker hands it ([The macOS
jobs](CI.md#the-macos-jobs)).

Recipes name a kind of device, never a device. `golden` is an iPhone 17 Pro
on iOS 26.5 at 3×, the device every budget and baseline is pinned to;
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
`pairByCode` and `pair` pair with a machine by the code or link it printed;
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

A sheet is a presentation of its own, and SwiftUI hands what a sheet's
views declare up only as far as the sheet. So every surface that can be on
top, the tabs and each sheet, carries `surface()`, which hands its
elements to the door as well as drawing the report over the top one; a
named element is looked for on the top surface first.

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
| Unit suites | Model state, decisions and projections, without rendering | `just ios unit` |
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
turned Reduce Transparency on sees them (`Frosted` in
`AmuxDesign/Glass.swift`): the journey driver turns the app's flag on at
every launch, including the reopens a story makes, so the picture each screen
leaves for review shows the screen finished. The system's bars keep their
glass there; a journey compares element geometry, never those pictures.

### The component catalogue

The debug-only `ComponentCatalog` in `Amux/Debug/` supplies named examples to
Xcode's previews. Each builds production views from typed values and a
scripted chat with inert actions, on a fixed canvas, traits, locale and time
zone. In Xcode's canvas (`Previews.swift` beside the catalogue) each family's
gallery preview scrolls through every example of that family.

Some examples are whole screens: the phone's storybook. A story is a screen a
person reaches in one state that changes how that screen is put together
(empty or busy, filtered, an ask taking over the chat, a sheet raised, large
text); one piece in one variant is an ordinary example. The stories are the
ones `tests/stories.json` gives the phone. That list is shared with the
terminal's storybook, so the two clients show the same screens by the same
names, and a story only one client has says why. Nothing checks that the
catalogue draws every story the list gives the phone.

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
```

`testnet journey phone` starts the story's topology with `testnet serve`,
installs the debug app fresh on the leased simulator with the
reduce-transparency flag on and the system's application accessibility
switched on (the system otherwise turns it on by itself partway through a
run, and with it on the app exposes more elements, so a screen's geometry
would depend on which journeys ran first), and acts only as a person would, through the
door: tap, type, paste, pair by the code or link a machine printed. It judges
by what the machines recorded (the served network's chat, inventory and
provider-input reads) and by screens compared with reviewed goldens under
`journeys/goldens/phone/<story>/`. A screen's golden is its element geometry,
`<screen>.elements.txt`: one line per element the door names, with its words
and its frame in whole points, compared word for word and frame for frame.
Ages, keys, durations and the phone's own name are masked, an element a
story names volatile keeps only its name, and tab pages covered by a pushed
page are left out. Each compared screen is photographed too, into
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
pairs with its desk by the code it printed and taps to each page a person
reads: pairing, hosts, the fleet, an answered chat, a question, the way out of
an ask the phone cannot answer, a draft holding two files at an
accessibility text size, Settings and New Agent. At each one it asks a
running UI test (`AmuxUITests/AccessibilityAuditTests`) to audit what is on
screen: every control has a name VoiceOver can read and at
least a 44 pt target. It is a UI test because XCUITest is the only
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
- A settings row (`FieldRow`) puts its value under its label and wraps it.
  The Appearance control goes under its label, one choice under another if
  it must, and never breaks a word.
- The Agents header puts the account disc and New Agent on a line above the
  title, with the subtitle's facts one to a line. A row's second line keeps
  two lines, and its place keeps one line and loses its middle.
- New Agent is a sheet with the system's bar, so its title and Cancel need
  nothing of their own; its rows are settings rows, and its last row always
  scrolls clear of the Start bar, whose height it measures.
- The chat header pill stops growing at the largest ordinary size, as the
  system's own bars do. A tap opens the overview, which gives the place in
  full. The composer's model
  chip gets a line of its own and wraps.
- A step row stacks its verb, its subject (two lines, cut in the middle) and
  its counts, so a file keeps its name.

## Copy

[The copy standard](IOS_COPY.md) sets wording, case, terms and punctuation.
`just ios lint` checks every Swift literal in the app and its packages
against the English catalogue or an exact non-copy exemption. A copy change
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
simulator never starts it, whatever the payload says. A build embeds it and the
system registers it there, and its opening and words are tested in `AmuxPush`
against what the daemon's own code sealed, but it reading the app's key from
another process and rewriting a live notification happen only on a phone, as does
getting a real token. On a phone: turn notifications on with a Pro account and
leave an agent asking on a host; check the lock screen says who and what, that a
tap opens the chat, and that a restarted phone shows the plain alert until its
first unlock.

## Registered UIKit leaves

`RegisteredLeaves` in `AmuxFeatures` names the only places the screens
package may contain UIKit. A leaf is one file under `Leaves/`, wrapped in one
representable, named there and justified by a written measurement or
argument; `feature-lint.sh` refuses UIKit anywhere else. A name with no file
behind it is a candidate: the question was asked and answered without a
leaf. There are five names and four leaves.

| Name | Status | Why |
| --- | --- | --- |
| `transcriptList` | Leaf, `Leaves/TranscriptList.swift` | A SwiftUI stack placed every drawn row again on every arrival, about 60 ms a frame under the stream; a lazy one could not hold the reader's place. Its heights are its own: UIKit's self-sizing cost most of a frame per arrival too |
| `tokenTextField` | Candidate | Attachments are chips beside the field, so the field is SwiftUI's own |
| `diffSelection` | Leaf, `Leaves/DiffSelection.swift` | SwiftUI's hold-then-drag on the review's lines kept a swipe that began on a line from scrolling the page |
| `menuButton` | Leaf, `Leaves/MenuButton.swift` | SwiftUI's `Menu` does not pass its name or identifier to the button VoiceOver reaches |
| `workingMotion` | Leaf, `Leaves/WorkingMotion.swift` | The activity line's rule and the working marks, animated by SwiftUI, kept a phone's main thread about 16% busy with nothing arriving and froze while it was busy |

A leaf costs a file outside the platform-neutral package, a representable to
wrap it, a second layout system to keep in step with the design tokens, and a
screen that cannot be captured the way every other screen is. Each section
below says what would reopen its question.

### The transcript is a UIKit leaf hosting SwiftUI rows

The transcript is the longest list, the only one that grows while somebody
reads it, and the one people scroll for minutes. Its rows are SwiftUI: one
`ChatRowView` per row, drawn from the row's value, observing its own
`RowCell` so that a change to one row redraws one cell. What holds them is
a `UICollectionView` (`Leaves/TranscriptList.swift`), each cell a
`UIHostingConfiguration` around the same row view, with the app's own
environment (design, photographed, reduce flags, the driving door's
identification) carried into the cell because a hosted cell sits under the
window's traits rather than the screen's environment. The list's data is
every key `ChatModel` holds; nothing bounds what it draws, because it lays
out only the cells in view.

The rows' heights are the leaf's own, not UIKit's self-sizing. Its layout
stacks the rows by height (the arithmetic is `FeedStack` in `AmuxFeed`, and
when the reader follows is `FeedFollowing`, both shared with the Mac's
feed), measures a row with one hidden hosting view
when it first comes within a screen of view (as if photographed, so a row
that loads anything on a background task is measured at its final
shape), and forgets a height only when the model says that row was read
again (its closing words are part of the row), its rail's join to the
row below changes, the width changes or the environment does. Rows are measured one
at a time, nearest the reader first, the rows below each moved by what
it measured: at the estimate far more rows stand within a screen than fit
once measured, and a finished turn's answer is a tall row. The heights
stay with the chat's model (`MeasuredRows`, holding only rows the chat
still holds), so opening the chat again measures only the rows that
changed since. The list reports no safe
area to its cells: it runs under the status bar, the header and the home
indicator, and a hosted cell passing under them took their insets as
padding and drew taller than it was placed, over the row below. UIKit's self-sizing was
tried first and measured out: it measures from estimates on demand, keeps
what it measured by index path, animates each result, and measures every
cell on screen again whenever one moves, which under the stream at the
window's cap (every arrival also drops the oldest row) cost most of a
frame per arrival; and three times a row was drawn in another row's frame
after rows landed above it. With heights known before a row is placed, an
arrival is one insert and one re-stack.

It replaced two SwiftUI designs the phone's performance suite measured
failing. A `LazyVStack` over every held row froze for over 90 s placing
the whole list when a reader jumped to the top of about 1,100 rows, and
forgot the heights it had measured when rows were inserted above, so no
correction could hold the reader's place. A plain `VStack` over a bounded
run of 240 rows kept the place, but placed all 240 rows again on every
arrival: under `just ios perf`'s stream (fifty rows a second into the chat
on screen) the main thread sat at 99.9%, about 60 ms of layout per frame,
eighteen frames a second and a hitch time of 650-720 ms/s against a
budget of 5, with the app's own code under 2% of the samples. The leaf
lays out the visible cells, keeps the reader's place itself, and the
suite's streaming numbers ([performance](PERFORMANCE.md), "The phone")
are its measurement.

What the leaf owns, and what stays in `ChatModel`:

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
  under a finger. `ChatFeedTests` holds rows
  still to the pixel under a landing page and under arrivals, holds the
  bottom while following, and shows a streamed chat exactly as the same
  rows open.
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
  The list's own moves change neither. `ChatModel` is told each time that changes and
  tells the session. A cell among the first twenty coming on screen asks
  the model for the page before the oldest row.
- Going to the newest row. `ChatModel.toNewest` is bumped when somebody
  asks for it (a send, a resume, a reset, the way back), never on an
  arrival; the leaf goes to the bottom at once with the move that keeps
  it, which is nothing when the list is already there.
- What the door reads. Each hosted cell reports the elements it declared
  to the leaf, which moves their frames from the cell to the window and
  publishes the union in row order as the same preference the door reads
  from every screen. Only rows with a cell (on screen or prepared) report.

What would reopen it: SwiftUI's `List` or lazy stacks keeping visible
content still when rows are inserted above, at the streaming budget.

### The composer's field is SwiftUI

The composer keeps a draft's attachments as chips in a row above the field,
not as tokens inside its text. The field is SwiftUI's own
`TextField(_:text:axis:)`, and nothing in it needs a run of text to be one
object to the caret. `ChatModel` holds the draft and its attachments; the
chips are the same `AttachmentChip` view wherever an attachment is drawn.
A chip names the file cut in its middle, so the extension stays, and its
size apart, never cut; at an accessibility text size the name may take two
lines and the size goes under it, and the remove mark grows with the text
inside a target of at least 44 points, which the accessibility audit checks
on a draft holding two files at accessibility3.
What it sends is a `Draft`: the words followed by the attachments, as
ordered parts, which is where a sent message draws them. The parts become
text with one placeholder per attachment only in Rust, so the phone cannot
send an attachment without its place.

What would reopen it: putting attachment tokens inline in the text. SwiftUI's
text editors bind a `String` or an `AttributedString`, and neither has an
attribute that makes a run atomic to the caret or renders an
`NSTextAttachment`, so inline tokens would need a `UITextView` leaf.

### Selecting a range in a diff is a UIKit hold

The review page lets a finger draw across a run of lines to comment on them,
as text is selected: a line held for 0.3 s starts the selection, the
selection follows the finger through the lines of the file it began in, and a
finger held in the 56-point band at the list's top or bottom edge runs the
list under it, faster the deeper in, stretching the selection as lines come
under it. A tap selects one line and a tap on another line of the file
stretches it; VoiceOver selects with an action on a line.

The hit test is SwiftUI's. Each line reports its frame in the list's named
coordinate space through a preference key as it lays out, into a dictionary
keyed by row that the page holds without observing; the finger's place is
looked up there. Because the stack is lazy, that is the screenful plus
whatever the reader has scrolled past, not the whole change. The edge run moves the
list through `ScrollPosition`, whose `scrollTo(y:)` measures from the top of
what the list shows under the bar rather than from its content offset.

The gesture is UIKit's. SwiftUI's `LongPressGesture` sequenced before a
zero-distance `DragGesture` selected, but driven in the simulator it kept a
swipe that began on a line from scrolling the page at all, whether attached
as the content's gesture or as a simultaneous one, and it reports no place
until the finger moves, so a still hold selected nothing. A
`UILongPressGestureRecognizer` brought in through
`UIGestureRecognizerRepresentable` fails as soon as the finger moves before
the hold is up, which leaves the touch to the scroll view, and once held it
reports where the finger is until it lifts. It recognizes alongside every
recognizer but the scroll view's pan, so holding a file's head still opens
its menu.

What would reopen it: SwiftUI's sequenced gesture leaving a scroll view's
pan alone, which a swipe from a line on the review page shows at once.

### Menus are presented by a UIKit button

Every control that opens a menu, the chat's More, the ask card's More and the
review page's file list, is a `MenuButton`. SwiftUI's `Menu` presents through a UIKit button it lays over
its own label, and that button is what VoiceOver and XCUITest reach. The name
and identifier given to the `Menu` stay on SwiftUI's side and never reach it,
so the accessibility audit read those controls as buttons with nothing to
say. `accessibilityLabel`, `accessibilityRepresentation`, and a `Label` in
place of a bare image were each tried on the `Menu`, and none reached the
button.

The leaf keeps that button but owns it: a `UIButton` that shows its `UIMenu`
as its primary action, laid transparent over a label SwiftUI still draws and
hides from accessibility, carrying the control's name and identifier itself.
It gives under the thumb the way every other discrete control does. Its rows
are plain values (a title, a symbol, whether it destroys, an action), so a
screen still describes its menu from its state.

What would reopen it: a SwiftUI `Menu` whose accessibility modifiers reach the
button it presents through.

### Working motion is run by Core Animation

Two things move while nothing else changes: the rule under a working chat's
activity line, and the mark beside each working agent. Drawn by SwiftUI on a
timeline, every frame of either was an update of the view graph on the main
thread. On an iPhone 14 Pro (`just ios perf --device`), a working chat with
nothing arriving held the main thread at about 31%, while the moving rule
also re-laid out the composer around it, and about 16% once the rule was a
fixed one-point canvas capped at 60 Hz; home with a working fleet the same.
A time profile put most of what was left in SwiftUI's own per-frame update
rather than in the drawing. And the motion stopped whenever the main thread
was busy, as it is for the moment a chat opens.

The leaf runs the same curves as layer animations, which the render server
plays without the app: `ActivityLine.segment(at:)` and `MarkMotion`'s
functions are sampled at 120 a second over one period into keyframes, and
each animation begins as far into its period as the wall clock is, so the
motion is the one SwiftUI drew and every mark on a screen keeps the same
phase. A still picture, for a camera or a reader who asked for less motion,
is still drawn by SwiftUI from the same functions. With it, the main thread idles at about 2% in a working
chat and 4% on home, and the motion keeps its pace while a chat opens.

What would reopen it: a SwiftUI animation that runs without updating the view
graph on every frame.
