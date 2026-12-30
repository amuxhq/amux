# The desktop app

*For anyone changing the desktop app that amux draws itself: what it is made
of, how to see and test a change, and why it is built this way.*

One app in Rust, drawn by us, for the Mac and Windows from the same code. It is
a client of the amux daemon on its machine and nothing more: it installs amux
when there is none, attaches to it, and from then on every profile, sign-in and
agent it shows is the daemon's. Quitting it, or deleting it, leaves amux running.

On the Mac only a release is "Amux", `sh.amux.desktop`. Any other build is an app
of its own, "amux dev" (`sh.amux.desktop.dev`), with the mark on a white tile and
its own window places and settings, so that it runs beside the installed one and
touches nothing that one keeps. The app is built for Apple silicon and macOS 26,
with the hardened runtime when it is released ([RELEASE.md](RELEASE.md#amux-and-the-mac-app))
and without the sandbox, since it reaches amux's sockets under `~/.amux` and
installs amux into `~/.amux/bin`.

## How it is put together

| Crate | What it holds | What it may not know |
|---|---|---|
| `app-desk` | What the app does: one input in, the whole screen out as a value | sizes, the clock, the system |
| `desk-ui` | The screens: functions from a part of that value to a description | the system, the daemon |
| `ui-parts` | What a phone draws as this app does: prose, code, patches, pictures, icons, and what a chat's rows are and say | which app it is in, or a size or colour of its own |
| `gui` | The toolkit: layout, text, fields, lists, focus, what a screen reader is told, and the list of what to paint | amux, any system, the clock |
| `gui-android`, `gui-ios` | A page in a phone app's own view | amux |
| `gui-mac`, `gui-windows` | A window: its painter, input methods, menus, clipboard and web pages | amux |
| `desk-app` | The app: joins the others, and does what the core asks of the system | |

**One thread** owns the core, the screens, layout and the paint list. The
daemon's news, files and colouring are worked on elsewhere, wait in one queue,
and wake that thread. It takes the person's own presses first and works on the
queue for at most 3 ms before it draws, so a flood of news never freezes a
window.

**A press** returns the very action the core offered on that screen. The app
hands it to the core, shows the new screen, and then carries out what the core
asked for. `Do` (`desk-ui/src/does.rs`) is that action, with the few things
only the app can do: open a link in prose, copy a path, ask which files to
attach. Something the core already asks for as an effect goes through the core.

**The keyboard** follows the core. `pages.keys` says what should have it, and
whatever is typed in is wrapped in `controls::typed_in` with the name the core
knows it by. The app tells the core where the keyboard went. What is no field
and still takes words, as a line picked in a review does, says what they do
with `El::types`; an input method and dead keys work there as in a field.

**What differs by system** is in `gui-mac` and `gui-windows` for windows, and
in `desk-app/src/mac.rs` and `windows.rs` for the rest: opening things,
dialogs, notices, starting again. The two files have the same functions.

**Which amux it is on.** With `AMUX_CONFIG` set the app attaches to that one,
keeps its own state in `desk-kept` beside the config, and installs nothing.
Without it, it installs amux where there is none and attaches to the person's
own. It carries no amux of its own: an app has no step that runs as it is put in
place, so its first launch is that step, and the build it fetches is the one the
supervisor would move a carried copy to anyway. It starts none under
`AMUX_CONFIG` because such an installation runs its own build, and the installed
amux started on its root would take the person's real installation's place.

**A newer app** is looked for as this one starts, before amux is reached, and
every hour after (`desk-app/src/updates.rs`). The installer fetches, checks and
unpacks it: the signed manifest of the installation's channel names the app
beside amux ([RELEASE.md](RELEASE.md#the-manifest)), and on the Mac what was
unpacked waits in `Updates` in the app's own folder. It pays no heed to a staged
rollout's share, which holds back only the daemons. It is looked for before amux
so that an app that cannot reach the amux it finds can still fetch the version
that can. It goes on looking while one waits, so that the app starts again as
the newest: the one that waits stays until a newer one is whole, and goes if the
channel no longer names anything newer. The core is told its version. The core
says when to start again: when the person presses the button, or once the app
was left alone behind others for ten minutes with nothing half written, and it
opens again on the chat it had. The newer app takes this one's place as this one
quits, whoever made it quit. What differs by system is `replaceable` and
`put_in_place`, and on Windows how the app came to be there at all. An app that
cannot be replaced, run from its disk image or from where macOS moved a
download, does not look.

**A device asking to pair while nobody looks** is told of by a notification,
which says the number to check and offers no button to pair, because the number
has to be checked. With the app quit, the daemon has macOS open it
(`crates/amux/src/mac_app.rs`), in the background and with `AMUX_OPENED_FOR_ASK`
set. The app then shows no window, posts the notification, and quits when nobody
is waiting any more, unless the person opened it meanwhile. Three things about
that opening:

- macOS puts back the windows of an app that last ended without quitting, which
  the variable cannot stop, so the app is opened fresh (`open -F`).
- An app already running is not opened again: that would bring back a window the
  person closed. It hears of the ask over its own stream.
- Only the installed `~/.amux/bin/amux` running the default installation opens the
  app, as the app opens that installation.

`just desk ask-launch` checks the opening on a real bundle against two daemons of
its own. The app is opened hidden, so only a Dock icon comes and goes.

**On Windows the download is the app.** A person gets one program, `Amux.exe`
for x64, which every PC runs. Started from anywhere but its own place, it
installs itself and goes on from there (`desk-app/src/installed.rs`):

- Its place is `%LOCALAPPDATA%\Programs\Amux`, so no administrator is asked. It
  writes itself there anew instead of copying, since a copy keeps the mark of a
  download and Windows would ask about the app again. It adds a line to the
  Start menu and an entry to Installed apps. An older download opened later
  installs nothing and opens the app that is there.
- Windows looks through a program it does not know as it is written and again
  before it runs, for ten seconds and more on some PCs. So a line, "Installing
  Amux…", shows from the start until the installed app has a window
  (`desk-app/src/installing.rs`).
- What the app keeps is in `%LOCALAPPDATA%\sh.amux.desk`. Never `Amux` there:
  that is `amux`, the daemon's own folder with the agents' records, since
  Windows takes the two names for one.
- Only a release installs itself, and none with `AMUX_CONFIG` set. A build being
  worked on says version 0.1.0 and runs where it is.
- Where the place cannot be written, it says so and runs where it is, without
  updates.
- A program that runs cannot be replaced, nor renamed over, but it can have a
  second name. So the old file is given one, `Amux.old.<n>`, and the new one is
  renamed over the first. A machine that stops at any moment has the old app or
  the new one, whole. The next start removes what is left.
- A newer download opened while the app runs takes its place the same way, and
  the app that runs then offers to start again.
- On an Arm PC the first update is the Arm build of the same version. Until then
  the x64 one runs emulated.
- Removing it takes away the app, its files, its line and its entry. `amux`, the
  agents and their records stay, as the question says: agents may be at work,
  and other devices reach them. A box in the question, never ticked beforehand,
  has `amux uninstall --delete-data` remove those too.

The program is not signed, so the browser and Windows warn about the download.
Smart App Control, where it is on, does not let it run at all.

**What it keeps between runs** is the core's, a file for each name under `Kept`
in the app's own folder, and a few files of the app's beside them: the columns'
widths, the editor chosen, and whose web pages have something remembered. On a
Mac the folder is `~/Library/Application Support/` and the app's identifier.
Installed apps hold a draft on the New Agent page, a comment half written, the
size of code and the chat to come back to under those names and in that form, so
an update opens with what the app before it left only while both stay as they
are. The windows' places and the notifications allowed are the system's, which
goes by the identifier.

**What the app adds.** `desk_ui::FromApp` is what the screens are given beside
the core's value: how the window stands, the columns' widths, the moment, and
the pictures read. A screen takes only the parts it draws. Every time of day is
written by `words::Now::clock`, in 12 or 24 hours as the system is set; the app
draws again when that setting changes.

**The menu bar** (`desk-ui/src/menus.rs`) holds every shortcut, on Windows too,
where the bar itself is never drawn. Keyboard Shortcuts lists what is in it, so
a new item with a key is in that list by itself. It is in the Help menu, the
profile's menu and Settings. While a sheet or a question is over a window its
items are off, all but Edit's, so that no key changes what is behind it.

**A report of a problem** is begun from the Help menu, or from the profile's
where there is no menu bar. The app photographs the window it was asked in and
keeps the picture until the report is gone. What the person hides is painted
over in the pixels before they are written to a file.

**What the phones share.** `ui-parts` has what looks the same in a window and
on a phone but for its sizes and colours. Those come as a value, `Look`; this
app's is `theme::LOOK`. A press in it that only an app can carry out, opening a
link or copying, comes back through `Does`, which `Do` is one of. What a row of
a chat says, `step::run` and `step::lines` give as values, a `Line` each, and
each app lays them out itself.

**The words are this client's own.** The core says what is so, as a typed
value: a limit is `Blocked`, a device is `Away`. Each client words that itself:
this one in `desk-ui/src/words`, the terminal in `tui/src/face/words.rs`, the
Apple and Android apps in their own languages. They have different room, one
says "press" where another says "tap", and an icon here is a word there. So a
new state is worded once in each, and nothing shares a sentence with another
client by reaching for it. The exception is what this app and the phones' drawn
pages both say, which reads the same on every screen we draw and is in
`ui-parts`: a chat's rows in `said`, what stands around them and the message
being written in `around` and `writing`, and an agent's row, its card and a new
agent in `fleet`, `card` and `new_agent`. What must read alike everywhere, such as a provider's
own refusal, comes from the core as text. So does everything about sandboxes
(`app-core/src/sandboxes/words.rs`): most of it explains what costs money, holds
secrets or loses work, and is right or wrong whatever the screen.

## Adding a screen

The Usage part is a small whole one to read along with: a list beside the
middle, a page in it, and a card that opens over the rail.

1. **The core decides what it shows.** `DeskScreen` has a value for it, here
   `pages.usage`, with everything in it that the screen says and an `Offer` for
   everything that can be pressed. Rules and their tests are in `app-core` and
   `app-desk`. A screen never works out whether something is allowed.
2. **A story puts it on screen.** `desk-stories/src/usage.rs` builds a world, has
   its agents and accounts do something, opens the page, asserts that the core
   got there, and calls `show(screens, "usage.overview")`. That call is the
   whole declaration. A story per state worth looking at: loading, empty,
   refused, crowded. A new file of stories is one line in `PARTS` in
   `desk-stories/src/lib.rs`.
3. **A function describes it.** `usage_middle(desk, now)` in
   `desk-ui/src/usage.rs` takes the part of the value it draws and returns an
   `El`. `screen.rs` says where it goes. Sizes and colours are in `theme.rs`,
   and the colours the phones have too in `ui-parts/src/shades.rs`: rows on a
   page are a `card`, whatever stands over the page is `RAISED` (the composer, a
   request, a notice, a sheet, a menu), and rows or code within that are set
   into it (`set_in`, `INSET`). A note only to be read stands on `WELL`, without
   a line. A phone's `RAISED` and `SUNKEN` are its own, in `phone-ui/src/look.rs`:
   lighter in the dark, since a chat scrolls behind them on black. What is
   chosen or on is in ink. The rest is there to use: buttons,
   switches and rows in `controls.rs`, pages of settings in `forms.rs`, and
   sentences in `words/usage.rs`; use what is there before making another.
4. **Something pressed** is `small_button("Redeem…", Tone::Quiet,
   offer(&line.redeem))`, or an element of its own with `.name(…).press(…)`. The
   offer says by itself whether it is there, off and why, or ready. The name is
   what a screen reader says and what a script presses.
5. **`just look usage.overview`** draws it. `just test //crates/desk-ui:` runs
   the check over every story, and this one is now among them.

**When something needs an `.id()`.** What the toolkit keeps for an element (a
caret, a list's place, a hover fading, a slide) it keeps by the element's place
among its siblings. That is right for whatever is always there. Give an id to
one of many that come, go or change places, so that what is kept goes with it:
`account_row` has its account's key, and the page itself has the open account's,
so that another account's page starts at its top. An id need only differ from
its siblings'. A list (`gui::list`) asks for a key for each row instead.

**Something typed in** goes through `controls::typed_in`, with the name the core
knows it by and what the core wants to have the keyboard. `fields.rs` has the
usual ones and does this for them. The key of a field says whose words they are,
such as one chat's draft. No two fields of a window may have the same one, even
if they are never on screen together: the second would take the first's caret and
undo.

**Work that takes a while** (reading a picture, colouring a file, taking prose
apart) is not done while describing. `Drawn` (`desk-ui/src/drawn.rs`) holds what
was made. After each step `Drawn::work` looks at the screen and says what it
needs that nobody is making; the app runs that on another thread and hands the
result to `Drawn::take`, and the window is described again. A screen reads what
is there and draws something of the same size until it is. For another kind,
add a `Work` and a `Made`. A file, a blob or an answer from a daemon is not such
work: the core asks for those.

Two smaller things to know. A card that `glances` over something needs a fill,
or the pointer is taken to be over what lies behind it. And what is given to
`by_hand` may depend on nothing that can change while the screen around it is
the same, since it is called again only as the layout needs it.

## On a phone

The toolkit also draws a page inside a phone app's own frame. What is a
finger's is in `gui/src/touch.rs` (what one means) and `coast.rs` (how what
scrolls goes on by itself, by each system's numbers and where those are from).
A window tells it of a touch with `Input::Touch`, and of the system's bars, the
keyboard's height at this moment and the person's text size in
`Around::phone`.

- **A page keeps clear of the bars and the keyboard** by padding its list with
  `around.clear()`: rows pass under a bar, and the first and last come out from
  it. A list that `follows` its end rises and falls with the keyboard, and in one
  that `lifts` so does what a reader further up is reading.
- **The field one types in is the system's.** `el::hosted(number)` keeps its
  place, as `el::page` does a web page's, and has the height the system's view
  asks for.
- **Nothing waits for a pointer to be over it.** A finger lights what it
  presses with `.held(shade)`. A control is hit from beside it, up to the size
  the system asks for, so it can be as small as it should look.
- **Holding on** opens a `second_menu`, which the system draws, or takes a word
  where words are `selects`. An item can say more under its name (`more`) and
  warn of what it does (`warns`), which a phone's menu shows.
- **A row can be swiped aside** to the buttons `el::swiped` puts at its ends. It
  stays open for one to be pressed, and a pull most of the way across does the
  first, on both phones alike: how far is what UIKit's lists were measured to
  ask. One row is open at a time. A swipe that starts at the screen's edge is
  the system's way back.
- **What scrolls sideways keeps the finger.** A swipe on it never goes back a
  page, even at its ends, unless it is as wide as the screen; a card marked
  `slides_whole` slides from anywhere on it. Words that are selected keep the
  lines they are on. The outer 20 points of the screen are the system's all the
  same.
- **The field with the keyboard stays in sight.** The window says which has it
  with `Input::PageHasKeys`, and what scrolls around it shows it whole as the
  keyboard comes up and as it grows.

The system asks what a hold opens and times that itself, since it lifts what
the menu is of from the page. The hold that takes a word is timed here.

A script has fingers too: `tap`, `hold`, `swipe` and `choose`.

**The pages** are in `phone-ui`, a function each: `chat(screen, id, app)` takes
the phone core's screen and returns an `El<Do>`. `page` gives the one for
a place, which is a tab, a page of the stack or the sheet, or nothing where the
app has one of its own. How one is written is at the top of
`phone-ui/src/lib.rs`. The app that shows one draws
its own bar over it, says how the phone is in `Around`, and carries out what
comes back, as `Do` (`phone-ui/src/does.rs`): what the core offered, and the few
things only an app can do. With a page comes what each field on it is of, by the
number the page gave its place.

`just look chat.asking --iphone` draws a page, with plain stand-ins for the
bars, the keyboard and the field; `--android`, `--dark`, `--screen small`,
`--text 2` and `--keyboard` say on what phone. `phone-ui/src/stories.rs` lays
out every story on both.

## Seeing it

- `just look STORY` draws one screen, made by the real core, to a picture and
  says what is on it in words. No window and no daemon: the quickest way to see
  a change to a screen. `just look --list` says what the stories are called.
- `just desk unseen STEPS` runs the whole app on a real daemon with its
  windows off every display. A small net of fake agents is made for the run.
  It never touches the person's clipboard, menus, apps or notices: it says
  what it would have done.
- `just desk run` opens the app on this checkout's amux, and `just desk run
  --net` on the net of fake agents. This one puts a window on the display.

```sh
just desk unseen "key alt+cmd+down; wait 500; type Hello; key enter; wait 500; see; picture sent"
```

`--first HOME` is the app as somebody first opens it: with that folder for
their home, and a feed made for the run that offers this checkout's amux. With
none in the folder yet the app installs it and opens on setting up; a second
run on the same folder finds it installed and starts it. It is stopped at the
end of each.

```sh
just desk unseen --first "$(mktemp -d)" "see; picture first"
```

`see` says what is on screen in words, `press NAME` presses a control by its
name, and `at X,Y` names the line of source that made what is there. With `-`
in place of the steps they are read a line at a time, so whoever drives it can
look before deciding. Running it with no steps lists them all. Pictures go to
`target/desk`.

`just look STORY --play STEPS` takes the same steps on a story, all but those
that need the whole app, and films them; time there is made up, so a run is the
same every time. What it asks of the system, such as opening a page, is said and
not done. `just look --help` has the rest: `--size`, `--dark`, `--windows` for how
it is on Windows, `--press NAME` and `--at X,Y`.

```sh
just look chat.conversation --play "press Show tools; wait 300; size 700x560; see"
```

What lasts a moment shows in a film. `film NAME` … `cut` writes every frame
drawn between them to `target/desk/NAME` (`look --play` to
`target/look/STORY.play`), numbered and with its time, but for
those like the one before. `frames.txt` beside them says how much of each
frame changed, how much was there for that frame only, and which words came,
went and moved; the five that flashed most are printed. `--fast` builds the app
as a release is compiled, which draws more of them.

```sh
just desk unseen --fast "press tide-tables; film send; type Hello; key enter; wait 3000; cut"
```

`bars always` and `motion less` stand in for the system's settings, `wear dark`
for its look, `moment 2027-01-04T15:04[Europe/Paris]` has the screens take it to be
then, so that a time or an age reads the same in every run, and `net JSON` has the net do something meanwhile, such as lose a
device.

`crates/desk-app/world.json` is the net it runs on: a
[testnet topology](TESTNET.md). `--world FILE` takes another, `--new` opens on
setting up, and `--here` uses this checkout's amux.

## Why is this frame wrong

Start from what is wrong with it.

- **Something is in the wrong place, or has the wrong colour or size.**
  `just look STORY --at X,Y`, in points, says what is there from the innermost
  out, each with its place, what pressing it does, and the file and line that
  made it. The first whose size is not what you meant is where to look; what is
  around it only gave it that room.
- **A press does nothing, or does the wrong thing.** `--at` again: it says
  `off:` and why, or the action. If nothing there has an action, something is
  over it. `look` marks what a reader of the picture might ask about with a `?`:
  a control covered at its middle, or words cut short. Many of those are meant.
- **It says the wrong thing.** The value is wrong, or its wording is. The story's
  asserts and the core's tests settle the first; `words/` has the second.
- **It is right in the end and wrong on the way.** Film it. In `frames.txt` find
  the frame where something `came`, `went` or `moved` that should not have, or
  the ones said to be there for one frame only, and then look at the pictures
  either side. `look --play` also says the first thing that moved when nobody
  had done anything and nothing was under way, with its line: something was laid
  out by a guess, and then by what it turned out to be.
- **It is right in `look` and wrong in the app.** The core was given something
  else: `just desk unseen` with the same steps and `see`. If it is right there
  too, what is left is the window: `gui-mac` or `gui-windows`.
- **It forgets, or remembers something of another's**: a caret, a list's place, a
  hover that jumps. An id is missing or is not whose it should be (above).

## Where a test goes

| What could break | Where it is tested |
|---|---|
| What amux does: rules, what is offered, what happens next | The core: `app-core`, or `app-desk/tests` for what only the desktop app has, against whole devices in memory. If it would be true in the terminal or on a phone, it goes in `app-core`. |
| Any screen: that it panics, that two things share an id, that a control has no name, that something in the title row is under Windows’ buttons | Nothing to write: `desk-ui/src/stories.rs` lays out every story at the window's smallest size and a usual one. Add the story. |
| How a state is worded, and what a screen makes of a value: which rows, what a press returns, what a screen reader is told | `desk-ui`, beside the function |
| Wrapping, editing, focus, lists holding still | `gui`, on made-up screens with no amux in them |
| The core run on a real daemon, and that a world in memory answers as one does | `app-driver/tests` (`attached.rs`, `seam.rs`) |
| Input methods, screen readers, web pages, drawing | `gui-mac` and `gui-windows`, on the real system |
| Files, the clipboard and dialogs, between the core and the system | `desk-app`, beside the function |
| The whole app on a daemon | `just desk unseen`, by hand; `just bench-desk` for [what it costs](PERFORMANCE.md) |

Work is counted, not timed. Pictures are for looking at, and none is compared.

## Trying an update

A build trusts the keys compiled into it, and one that is not a release trusts
none. For a test of the updater, build with `-c
amux.release_key_fingerprints=` and the test key's fingerprint
(`release::TEST_RELEASE_KEY`), name a feed on loopback as `releases_url` in the
config, and sign its manifest with `release::TEST_SEED`. Give the bundles an
identifier of their own and a `HOME` and `CFFIXED_USER_HOME` of their own, so
that they touch nothing of the installed app's.

## Building it

| What | Target |
|---|---|
| The Mac bundle, signed ad hoc | `//crates/desk-app:mac-app` |
| The Windows program, with its icon and manifest | `//crates/desk-app:desk-app-bin` for `windows` or `windows-arm64` |
| The Mac bundle as it is released | the same for `macos-shipping-release`; its program compiles on a Linux worker and links on a Mac, with its symbols as `[dsyms]` |
| The app nobody sees | `//crates/desk-app:desk-unseen` |

## Why it is this way

**Describe the screen again**, instead of building objects once and patching
them. Patching writes every screen twice, and a missed patch is a stale screen
nobody notices. The toolkit keeps, by id, only what a person would miss: a
caret, undo, a list's place, a web page. *Revisit if* describing a large
screen takes a noticeable part of a frame.

**Our own toolkit**, instead of SwiftUI, a web view or a library. What went
wrong with long chats before was machinery out of our sight: when it ran
again, how it laid out, how it guessed at the height of a list. This one is
small and does only what these screens need. *Revisit if* input methods or
screen readers cannot be made to work well; then the system's own field can
stand in ours.

**The system draws the letters**, though breaking lines and shaping words is
the same code everywhere. Text looks native, and lines break alike on every
machine. *Revisit if* the two disagree about widths.

**The system fades what breathes**, instead of a new frame for each step. An
agent may be at work for hours, and putting up even the smallest frame fifteen
times a second takes 3 % of a core. The dot is drawn once, and Core Animation
or DirectComposition changes how strong it is. *Revisit if* something has to
breathe under something else: there it holds still.

**The Windows app installs itself**, instead of coming in an installer. An
installer would be one more unsigned program to warn about, and would still
leave replacing a running app to us. *Revisit if* the app comes to need
something only an administrator may install.

**One thread, no lock**, instead of a core shared between threads. There is
nobody to share with, and no second copy of the screen to keep level.
*Revisit if* one step of the core takes longer than a frame.

**Handling a press only returns actions.** A press can remove the button that
was pressed, and a system can call a window in the middle of its own call. So
one place takes a turn at a time, and what is raised meanwhile waits
(`gui/src/turns.rs`).

**The core holds the words of a field; the field holds the caret, undo and
what an input method is composing**, and sends edits to a known version. Two
owners of the same words is how a draft comes back twice.

**The system draws nothing on the Mac's title row but its own buttons.** A
toolbar, even an empty one, is the only way the system makes a title bar taller,
but it takes every press over it as the window's, so the row's buttons light up
and do nothing, and it lays its glass over the row. A window movable by its title
bar takes the start of every press there as a move, for the same result. So the
title is hidden, the window is not movable by the system, and the row's empty
parts drag it.

**Usage is a bar chart on the rail**, with everything in the card that opens over
it. A ring that emptied as the account nearest its limit ran out was tried and
dropped, as was one ring for each provider: what is left is a glance away.

**Secrets is a page beside Usage, with a keyhole.** It is a place people go to by
itself, and not a setting of one device. The keyhole is where keys are kept; a
key stands for one of them.

**Where an agent runs is a menu, not a switch.** The shelf over a new message
reads as one line: the folder or repository, where in it (this folder, a new
worktree, a new sandbox on a computer or a provider), and what it starts from. Where they do not all fit the
widest name is cut and the others stay whole.

**A sandbox is not a device.** It has no row among the devices and no list of its
own: its agents are in the list of agents with what it runs on beside them, and
the Sandboxes page has only what all of them share.

**Pictures are not compared and overlaps fail nothing.** Many are meant, and a
check that cries wolf gets switched off.
