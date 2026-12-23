# The desktop app in Rust

*For anyone changing the desktop app that amux draws itself: what it is made
of, how to see and test a change, and why it is built this way.*

One app in Rust, drawn by us, for the Mac and Windows from the same code. It
is not released: the Mac app people have is the Swift one ([MAC.md](MAC.md)).
On a Mac it has a name and an identifier of its own, so the two can be there
side by side.

## How it is put together

| Crate | What it holds | What it may not know |
|---|---|---|
| `app-desk` | What the app does: one input in, the whole screen out as a value | sizes, the clock, the system |
| `desk-ui` | The screens: functions from a part of that value to a description | the system, the daemon |
| `gui` | The toolkit: layout, text, fields, lists, focus, what a screen reader is told, and the list of what to paint | amux, any system, the clock |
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
knows it by. The app tells the core where the keyboard went.

**What differs by system** is in `gui-mac` and `gui-windows` for windows, and
in `desk-app/src/mac.rs` and `windows.rs` for the rest: opening things,
dialogs, notices, starting again. The two files have the same functions.

**Which amux it is on.** With `AMUX_CONFIG` set the app attaches to that one,
keeps its own state in `desk-kept` beside the config, and installs nothing.
Without it, it installs amux where there is none and attaches to the person's
own, as the Swift app does with the same code.

**What the app adds.** `desk_ui::FromApp` is what the screens are given beside
the core's value: how the window stands, the columns' widths, the moment, and
the pictures read. A screen takes only the parts it draws. Every time of day is
written by `words::Now::clock`, in 12 or 24 hours as the system is set; the app
draws again when that setting changes.

**The menu bar** (`desk-ui/src/menus.rs`) holds every shortcut, on Windows too,
where the bar itself is never drawn. Keyboard Shortcuts lists what is in it, so
a new item with a key is in that list by itself. It is in the Help menu, the
profile's menu and Settings.

**A report of a problem** is begun from the Help menu, or from the profile's
where there is no menu bar. The app photographs the window it was asked in and
keeps the picture until the report is gone. What the person hides is painted
over in the pixels before they are written to a file.

## Seeing it

- `just look STORY` draws one screen, made by the real core, to a picture. No
  window and no daemon: the quickest way to see a change to a screen.
- `just desk unseen STEPS` runs the whole app on a real daemon with its
  windows off every display. A small net of fake agents is made for the run.
  It never touches the person's clipboard, menus, apps or notices: it says
  what it would have done.
- `just desk run` opens the app on this checkout's amux, and `just desk run
  --net` on the net of fake agents. This one puts a window on the display.

```sh
just desk unseen "key alt+cmd+down; wait 500; type Hello; key enter; wait 500; see; picture sent"
```

`see` says what is on screen in words, `press NAME` presses a control by its
name, and `at X,Y` names the line of source that made what is there. With `-`
in place of the steps they are read a line at a time, so whoever drives it can
look before deciding. Running it with no steps lists them all. Pictures go to
`target/desk`.

What lasts a moment shows in a film. `film NAME` … `cut` writes every frame
drawn between them to `target/desk/NAME`, numbered and with its time, but for
those like the one before. `frames.txt` beside them says how much of each
frame changed, how much was there for that frame only, and which words came,
went and moved; the five that flashed most are printed. `--fast` builds the app
as a release is compiled, which draws more of them.

```sh
just desk unseen --fast "press tide-tables; film send; type Hello; key enter; wait 3000; cut"
```

`bars always` and `motion less` stand in for the system's settings, `wear dark`
for its look, and `net JSON` has the net do something meanwhile, such as lose a
device.

`crates/desk-app/world.json` is the net it runs on: a
[testnet topology](TESTNET.md). `--world FILE` takes another, `--new` opens on
setting up, and `--here` uses this checkout's amux.

## Where a test goes

| What could break | Where it is tested |
|---|---|
| What amux does: rules, words, what is offered, what happens next | The core. If it would be true in the terminal or on a phone, it goes there. |
| Wrapping, editing, focus, lists holding still | `gui`, on made-up screens with no amux in them |
| Input methods, screen readers, web pages, drawing | `gui-mac` and `gui-windows`, on the real system |

Work is counted, not timed. Pictures are for looking at, and none is compared.

## Building it

| What | Target |
|---|---|
| The Mac bundle, signed ad hoc | `//apps/apple:AmuxDesk` |
| The Windows program, with its icon and manifest | `//crates/desk-app:desk-app-bin` for `windows` or `windows-arm64` |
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

**Pictures are not compared and overlaps fail nothing.** Many are meant, and a
check that cries wolf gets switched off.

**The app does not update itself**, since the only feed names the Swift app and
would put that in its place. *Revisit when* it is released.
