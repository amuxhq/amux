# The terminal client

*For people using amux from a terminal, and developers changing `crates/tui` or the `amux` command line.*

The terminal client is the fleet and the chat in a full-screen terminal interface. Running `amux` with no verb
opens it. It is a library ([`crates/tui`](../crates/tui/src/lib.rs)) that the `amux` binary
([`crates/amux`](../crates/amux/src/main.rs)) calls, never a second executable, and it is built on the shared
client library described in [CLIENT.md](CLIENT.md): it reads the local runtime only through the session and fleet
drivers, composes the view values (fleet rows, chat rows, asks, composer tokens) in its own layout, and owns only
the overview pane, the scroll anchor, opened rows and focus. A chat's unsent draft is the runtime's, kept in the
profile's store, so it follows the chat to another terminal or the phone. Nothing the client holds outlives the
process except its per-key persisted files under `<root>/tui/` (appearance, composer preferences,
and new-agent state), shared by every terminal on the installation and written atomically via
temporary file and rename.

The same binary carries the command-line verbs, listed [at the end of this page](#command-line-verbs).

## Starting it

```sh
amux                        # the terminal client on the first profile
amux --profile work         # on a profile named by label or id
amux --config path/to.toml  # with another installation config (or AMUX_CONFIG)
```

`amux` connects to the selected profile's local socket with the gRPC client, opens home, and draws. On a profile
still setting up it opens [setting up](#setting-up) first. If the daemon
is not running it starts it first, as every verb does: the supervisor on a desktop install, which starts the
daemon, and then waits for it (see [SUPERVISOR.md](SUPERVISOR.md)). On a server whose service manager runs the
daemon it starts nothing and waits.

### Not on Windows

The terminal client is not built for Windows. On Windows, `amux` with no command and `amux attach` print that the
terminal app is not available on Windows, point at the commands `amux help` lists, and exit non-zero; every other
command works as it does elsewhere. A Windows host is still a host like any other to the terminal client on a Mac or
Linux machine: an agent's folder there narrows at backslashes as at slashes.

It is left out because crossterm reads the Windows console through the console's own input API, not as the bytes a
Unix terminal sends: there is no bracketed paste, so a pasted newline arrives as Enter and sends the message, and no
kitty keyboard protocol, so Ctrl+Enter and Shift+Enter arrive as Enter; and the legacy console answers none of the
colour queries and prints them as text. Reading the console's input as escape sequences instead, which would fix the
keys, was estimated at two to four days; a client that half works there was not worth keeping while the commands
and the phone apps cover what a Windows machine needs.

So the `tui` crate is built for Unix alone: its Buck2 targets are incompatible with Windows, so are those of the
tools built on it alone (`shot`, `chat-bench`), `amux` and `testnet` take it on Unix only (`testnet` its renderer,
`shot`, too), and its OS calls, in [`src/platform.rs`](../crates/tui/src/platform.rs), are Unix's. `amux pair`
draws its QR code in `amux` itself, so it works on Windows too.

The client redraws only when something changed: a key, a change from the fleet or the open chat, or a finished
task. It ticks on a clock only while something on screen moves with time: every 250 ms while the open agent is
working (the running turn's elapsed time) or its chat is still empty, and at the end of the quit guard or a
notice. See [the two draw loops](CLIENT.md#the-two-draw-loops).

### Restarting into an update

An update installs the new `amux` in place of the old and then starts this machine's daemon from it, so a daemon
reporting another version than the client's means the binary on disk is new and runs. Once that holds and the
client has had no key, click, scroll or paste for ten minutes ([`crates/tui/src/update.rs`](../crates/tui/src/update.rs)),
it ends as a quit does, waiting for the composer's draft to reach the daemon, and `amux` execs the binary at the
path it was started from, with the same arguments. `AMUX_RESUME_CHAT` tells the new client the chat to open (the
agent id in hex, empty for home), overriding the chat `amux attach` names; a value it cannot read opens home. It
carries only where the person was, never the client's state, so it needs no compatibility between versions: the
draft is the daemon's, and what else was half typed (a rename, a filter, an ask's answer) is let go after ten
idle minutes.

The client restarts only when the file at its path has changed since it started (by device and inode). A daemon
of another version started from elsewhere, as a development build's client against the installed daemon, is not
this client's update, and restarting would only start the same binary again. `AMUX_TEST_IDLE_RESTART_SECS`
shortens the wait for tests.

## Screens

Every screen has a top line, its content and a line of keys. A margin of two columns runs down each side, and
every edge sits on it: tinted blocks (your messages, the highlighted row on home), the composer's box, the header,
the key line and the arrows of sections and runs. Text inside a block, the agent's text, labels and marks sit
two columns further in. One blank line sits above the top line and one below it. A block's half line of padding
is drawn only while its words are on screen, so a block scrolled half off leaves no band behind.

Ink goes by importance, in four steps mixed from the terminal's own text and ground: brightest for what the eye
should land on (names, the key in a legend), normal for what you act on, grey for what you read, faint for what
you look up (ages, folders, hosts, counts). Colour marks meaning only: the attention ink (the terminal's blue) for
what needs you, red for failure, a soft blue-violet mixed from the terminal's blue and magenta for code and paths inside
the agent's text (the terminal's cyan in sixteen colours), green and red for lines added and removed wherever you
read a diff or its counts, and the terminal's yellow for what is worth noticing, like a usage limit near. Headings
and links in the agent's text keep the reading inks: a heading bold, in the brightest ink for the first two levels, the text's ink for the next two and the muted ink below that (docs/PROSE.md), a link underlined, a file that opens underlined with dots. Your own messages sit on a plain grey
surface, a shade of the terminal's ground; a wash of the terminal's blue was tried and dropped because it clashed
with the blue-violet of code. An agent that acts without asking has a heavy yellow composer box, heavy so that it
shows in a scheme whose yellow is pale. Anything that looks like a control can be clicked, and every
key in a key line too.

### Setting up

While the profile has a step of setting up still to do that nobody skipped, bare `amux` opens it full screen before
home, at the first such step, and each step asks the daemon whether it is still needed, so a step finished on the
phone or another terminal is not asked again. The top line is home's, `amux` at the left, with the steps by name at
the right: `✓ Welcome ● Phone ○ Account ○ Repositories`, ticked once done and dotted on the one shown (a narrow window
names that one alone, `2 of 4`). Under it come the step's title and a sentence, then sections headed as home heads its
lists and small tables. A window of 30 rows or more gets more air. Esc on every step is `later`, which skips it, and
the last one goes home. Setting up ends on home: the first agent is home's business, not a step. The machine is `this
Mac` (`this device` off a Mac), or its name over SSH.

What the words say of an account follows what is true of one: a phone on the same network pairs and connects with no
account, so nothing before the account step asks for one, and signing in is called optional. What it adds is reaching
the machine from any other network, which goes through amux's relay, and the relay carries connections and pairing
only on Pro. The step says so before the person signs in, not after.

The steps, in order:

- **Welcome to amux.** `This Mac` holds the name the phone will see (`r` renames it in place). `Agents` has a row for
  Claude Code and Codex each, with its version: `✓ signed in`, `○ not signed in` with how to, `○ not installed` with
  where to get it, or `○ checking…` until the daemon has asked. Once every check is in and none is ready, `Install and
  sign in to one of them, then come back; this list updates by itself.` `Privacy` has `Send a report automatically
  when something goes wrong`, unticked, and says once that amux counts how it's used and that Settings turns that off.
- **Connect your phone.** A QR code on the left; on the right `Scan the QR code`, and what a phone that has amux does
  instead: press Pair on this machine, which shows its number here. The code holds an invitation's link, the device's
  name in it: scanned by a phone without amux it opens the store, with amux it asks whether to pair, with no number. It
  takes 45 columns by 23 rows with its margin, so it shows from 87 columns by 33 rows; a usual 80 by 24 window shows
  the code of the page alone instead, which still sends the phone to the store, under `Get the app`, and one too small
  even for that says how many columns and rows it needs. A phone that asks takes the code's place: its number, `y` they
  match, `n` not now. One that scanned is named while its person confirms. After half a minute with no phone, `Phone
  can't find this Mac?` says why (not on the same network; guest or office Wi-Fi, or a VPN) and `a` pairs through the
  account instead, which it says needs Pro. The code lasts as long as the step holds its call: leaving the step, or
  quitting, ends it.
- **Paired.** `✓ Paired with Jordan's iPhone`, then `Keep it reachable`: `Start amux when you log in` (only where a
  supervisor can) and `Keep this Mac awake while it's plugged in`, both ticked; Space changes one, Enter applies them.
  It is asked once: pairing a phone after it was answered goes on to the next step still to do, or home, which says
  `paired with Jordan's iPhone`. With pairing put off, the same choices show under `Keep this Mac reachable`.
- **Reach this Mac from anywhere.** The account step. A table says what a phone needs on this network (nothing) and
  anywhere else (amux's relay, so Pro and the same account on both), and a line that the relay can't read chats or
  code. When the phone just paired is signed out, `Also sign in Jordan's iPhone` is ticked and, once signed in, the
  phone is offered the account. Enter opens the browser at the approval page (`$BROWSER` when set, else the system's
  handler) and shows the code to check; Esc then cancels the sign-in and stays on the step. Over SSH, or when no
  browser opens, it says where to sign in on another device (`https://amux.sh/device`) and the code to enter there,
  beside a QR code of the link that does both; a window too small for the QR code shows the address and the code
  alone. When a paired host already signed in offers its account, the step asks `Sign in as jordan@example.com?`
  instead: Enter accepts, `n` declines and the browser sign-in is offered. On a machine already signed in, the step
  shows only after pairing a phone that is signed out, as `Sign in Jordan's iPhone too?`: Enter offers the phone the
  account, and the phone asks to confirm. The pairing screen waits up to three seconds for the phone to say whether it
  is signed in; one that says so later is asked about once setting up is over.
- **Where should agents work?** A table of the repositories the person's agents ran in lately, outside amux, ticked, each with its
  folder and how many recent chats it has, and `+ Add a repository…` for a typed path, which the daemon checks as it
  saves. A list longer than the window scrolls with the focus. Under it, when chats started outside amux were found,
  `Bring in 7 recent chats`, ticked: those from the last 30 days in the repositories ticked, the ten newest at most,
  counted again as repositories are ticked and unticked. They come in as sleeping agents, each on a copy of its
  chat and woken by a message; the originals stay as they were. Enter finishes from every row but the one that adds: it adds
  the ticked repositories to those already chosen and goes home.

Over SSH, and on a machine with no private network address, the account comes before the phone, since the phone is
probably on another network. Signed in, the phone pairs through the account: it lists this machine under Devices and
takes the digits. On the free plan the screen says instead that the relay can't connect the phone yet, what works on
the machine's own network, and where to get Pro. On Tailscale the QR code shows beside the steps too, for a phone on
the same Tailscale network, where there is room. With the account put off, the ordinary pairing screen shows, saying
that the phone has to be on the machine's network, and `a` goes back to signing in.

Home then offers what is left as cards under `+ New Agent`, each marked `◇`: `Start one from Jordan's iPhone: open
amux there and tap +` until an agent has been started from the phone, and, once an agent has finished a turn on a
Free account that has never subscribed, `Try Pro free for 7 days: your agents on your phone, on any network`, where Enter opens the browser at the account
service's offer page. `x` on a card puts it away for good. The first agent a phone starts here is selected on home
with `Started from Jordan's iPhone`.

Steps skipped stay on home as a quiet `Finish setting up (n)` row under `+ New Agent`: Enter walks the skipped and
needed steps again, and `x` dismisses it for good.

### Home

The client opens on home, and every chat returns to it. The top line is `amux` and the overall state at the
right: hosts it does not reach now, how many agents are working or starting and how many need you (agents, not
families, folded or not), a daemon running another build (`amux 0.8.0 running · restart to update`, until the
client restarts itself: [Restarting into an update](#restarting-into-an-update)) and, when
this machine's hosts are out of reach because it is signed out, `signed out · amux login`. After it stands the provider
account nearest its limit and what is left of it (`Codex 9% left`), faint until it is nearly out or spent, when it takes
the warning or the error ink; clicking it opens [Usage](#usage), and it is the first to go when the line is narrow. `/` turns the top line into a filter over names, folders and hosts; Enter keeps it, Esc
clears it, and it looks into folded sections too. It matches names, branches, folders and hosts.

Below it, `+ New Agent`, then the agents in sections drawn alike (a fold marker, the label, a count, a faint rule):
**Pinned**, **Needs you**, **Idle** (and exited but not yet settled), **Working** (and starting) and **Settled**,
folded until opened. Pinned and Settled hold the families the person filed there, newest filed first; within the
other sections agents are listed by when each last changed state (a turn starting or ending, an ask opening or
answered), newest first, so a row never moves while an agent streams. The sections, their order and each row's second line come from the shared
fleet view every client draws. Only the agents the person started are listed: each family's head, under
**Needs you** when any member does and otherwise where its own state puts it. Its children (agents it started, and subagents Claude or Codex runs for it) are its own business,
reached from its chat; there is no unfolding a family in the list. A settled member (one its parent stopped, or the
person settled) is not counted with its family: it is done with, and kept only so its parent can start it again.

Each row is the agent's mark (`✓` finished, not looked at yet and with nothing left running; `●` in the attention
ink when it or one of its family needs you, in red when it failed; `⋯` working; `○` on a host that is away; none for
an agent at rest), its name, bold when it needs you or finished with something you have not looked at and quiet
otherwise, then faint which agent it is,
by the name its host gives it (`Claude`, `Codex`, `OpenCode`), its folder from `~` and its host when that is not this machine. Short of room, the folder is cut from the left down to its last name,
then the host goes, then the agent. An agent at work takes that one line and no more, since it is
not news until it stops; a filter draws what it finds in full. The second line says what the agent's state calls for: what it asks (`wants to
run cargo test -p auth`), the newest thing it did or said this turn, at rest what it last said, or why it cannot go on (`signed out of
Codex`, `usage limit reached`); why it exited (`finished`, a crash in red). An agent on a host that is away keeps
the line it last had, its faint mark saying the host is out of reach. A head speaking for a member that needs you reads as needing you, and its second line says
what that member asks, without naming the member. The
highlighted row is tinted, with half a line of the tint above and below; under the pointer or the
keys alike, and it shows `[x]` at the right to settle the agent, or delete it once it is settled.
A terminal that gives no background to tint marks it with `›` instead. `+ New Agent` and the section headings
highlight the same way, tinted or marked, so a keyboard user always sees where Enter lands.

A subagent Claude or Codex runs for an agent (Claude's Agent tool, a Codex child thread) is listed only when its
parent is not in the fleet, by the title the provider gave it, with `Claude subagent` or `Codex subagent` where a
folder would be: it works in its parent's folder and has none of its own. It has no terminal, so `a` offers nothing
on it, and it goes with its parent, so once settled it shows no `[x]` and `x` does not delete it.

The chat on screen counts as looked at while the terminal has the focus, which the app asks the terminal to report
(`CSI ? 1004 h`). A terminal that never reports it counts as focused.

On a row, `r` renames it in place (Enter saves, Esc cancels), `p` pins or unpins an agent with no parent, and `x`
settles it, or deletes it once it is settled. Settling asks first in a small window (Enter confirms, Esc cancels)
only when it would cut work short, naming what: a turn under way or an ask open, background jobs, subagents.
Deleting always asks. A daemon that has not answered yet shows `connecting` at the
right of the top line.

### A new agent

`n`, `+ New Agent`, or the leader then `n` from a chat start a new agent, with the composer first. Type what the new
agent should work on and Enter starts it and opens its chat at once, the message drawn as sent while the host makes
the agent; a host that refuses brings back the draft with why (Ctrl+Enter starts it and stays home). The composer's bottom edge is the settings:
`+ Name │ Claude · Opus (High) · ask │ ~/source/amux │ laptop`, that is the name (named automatically
unless given one), the agent with its model, effort and permission (and Codex's mode when it is not the default),
the folder and the host. `ctrl+s` then a letter opens one in a small panel rising from its place on the edge: `n`
name, `m` model, `e` effort, `p` permission and mode, `d` folder, `h` host, `w` where it runs, `f` what it starts from, `a` agent (every agent the host offers, by name: Claude, Codex and the ACP agents set up there); clicking an item
does the same, and the key line names the letters once `ctrl+s` is pressed. The models, efforts, permissions and modes are what the chosen host says that agent offers there,
asked of the host before any agent runs on it; until it answers a model can be typed by name. Another model starts
at its own default effort, and a permission it does not take gives way to the normal one. An agent the host
says is signed out reads `Codex (not signed in)` on the edge, and in the agent panel with its host's words for
signing in (`not signed in · Run codex login.`). Long lists filter as you type; hosts that are away cannot be picked. Shift+Tab steps Codex's or an ACP agent's mode,
or Claude's permissions that still ask, as in a chat; an ACP agent starts on its own mode until one is picked.
`p` opens one panel for the permission and the mode, a headed section for each the agent offers (both for
Claude, Codex and Antigravity; the modes alone for OpenCode and Grok, whose modes are not permissions), and the
key line names it `p permission` where there is a permission section and `p mode` where there are only modes. A permission picked while the
agent is to plan, where plan shares the permission's cycle (Claude, Antigravity), starts it not planning. Once the host
has said, a setting it offers nothing for is left out of the letters and opens nothing: no model list for an ACP
agent before its first conversation on that host, which starts on its own model, and no Shift+Tab in the key line
for an agent with nothing to step, such as Grok.
`w` lists where it can run: this folder, a new worktree of it, or a new sandbox on each computer and provider there
is, so one press picks both. A new worktree or a sandbox adds what it starts from to the edge
(`shop · new sandbox on atlas · from main`), and `f` finds a branch or a pull request, or takes one
typed. In a sandbox `d` is its repository, and `h` names nothing. What a sandbox needs before it can start (something to run on, a sign-in, a word about
a pull request written outside) stands over the box with its buttons ([`face/sandboxes.rs`](../crates/tui/src/face/sandboxes.rs)).
Tab gives them the keys, as does an Enter that cannot start the agent yet: it never does what it lands on unseen.
The folder's panel ([`face/setup.rs`](../crates/tui/src/face/setup.rs)) has one field, **Search, or type a
path**: what is typed narrows the folders used on that host, allowing for gaps, and a path (`/…`, `~/…`) lists the
folders it leads to. `Browse Files` looks through the host's folders a level at a time, and **Use “…”** takes the one
being looked at. `n` there offers a new workspace only where the folder is in a repository. The same driver
(`Files::choose`) answers every client.
Each provider runs one way: Claude headless over stream-json, Codex on its app server, an ACP agent over ACP.

A new agent always shows the values it will start with, as the host's catalogue names them: `new_agent.claude`,
`new_agent.codex` and `new_agent.<id>` for an ACP agent hold a person's remembered model and effort (never a mode), and whatever they do not set is what the provider's own
settings resolve to. amux ships no values of its own and never writes the provider's settings. The leader then `n` from
a chat starts from that chat's agent, folder and host instead.

### Sandboxes

`w`, or the leader then `w` from a chat, opens the page about sandboxes where the daemon runs them, and Settings has
the way there too: what they run on and what could be connected, each repository with the size its new sandboxes get
and the files they are given, what they are signed in to, and machines in the person's accounts that no device
knows. It lists no sandbox, since each has its chat. What is asked about them (a provider's key, a sign-in's code,
whether to disconnect) takes the whole window: the keys begin in its field, or on its first button, or on the way out
where the first loses something for good, and a key's letters show as dots. What went wrong with a chat's own sandbox
stands over its message box, and what is wrong with all of them over the list on home, each reached with Tab.
Coming back to this page, or to any other that is a list of rows, is coming back to the row that was left.

### Secrets

`v`, or the leader then `v` from a chat, opens the page about secrets where the daemon keeps them, as Settings does: the
keys and passwords agents may ask for, and which devices open them.

### Hosts

`h`, or the leader then `h` from a chat, opens the devices window over home: this device, every paired host whatever
its presence, the ones **Ready to pair** and, folded into one row, the ignored ones, in the order every client lists
devices (`app_core::devices`). Each says how it is reached (`local` on a network both are on, `direct`, `relayed`,
`ssh`), why it is not (`offline · seen yesterday`, `offline · this device is signed out`, `unpaired this device`,
`hasn’t connected yet`, `away` and the free plan's words when the relay refused the host for the plan), or where a
host to pair was found (`on your account`, `nearby`, `through studio`, or `needs Pro` when only the relay reaches it
on the free plan). One nobody has looked at yet has a dot, which closing the window clears on every client. The
machines SSH reaches and nobody has paired follow under **Add over SSH**, each saying where it is known from
(`linux · tailscale`, `ssh config`); a Windows one says to install amux there.

Up and Down move the highlight, and the window's last line names what there is to do with the row under it: `i`
ignores a device ready to pair and restores an ignored one, `x` unpairs a paired one after Enter confirms it, Enter on
the ignored row shows and hides them, Enter on a device ready to pair asks it, and `a` adds one by a code. Esc, `q` or
`h` closes the window. [How amux works](guide/understand/how-amux-works.md) explains hosts, pairing and the relay.

Enter on a machine under **Add over SSH** opens the window that adds it: who it connects as, the name it is given, and
ticks for signing it in, pairing it with the person's other devices and starting amux when it restarts. `s` opens the
same window for a machine that is typed in, from the window `a` opens, and for a device that was asked to pair and had
nobody at it, when SSH reaches that one. Enter starts, and the window then shows each step as the daemon does it. What
`ssh` asks appears under the steps in its own words, a password as dots. Esc stops after the step under way; a step
that failed says why, and Enter tries again.

### Pairing

Asking a device opens the pairing window ([`face/devices.rs`](../crates/tui/src/face/devices.rs)) in the devices window's place: `Getting
a number to compare`, then `Does desk show this number?` with the digits in a block, then `Waiting for desk`, and how
it ended when it did not pair, with Enter to try again. Only `y` agrees; Enter does nothing there, so a key pressed a
moment too late cannot pair. Under the number, `Also pair it with iPhone and winvm` is ticked when those paired devices are
to pair with it too, and space changes it; the line after pairing names them. Unpairing asks the same way whether the
others are to forget the device as well. Esc withdraws the ask and goes back to the devices. `a` shows the QR code a phone scans,
held open as long as the window is.

A device asking to pair with this one is the first line of home, `laptop wants to pair · 731 206`, above New Agent and
whatever the profile it asked. Enter opens it: `y` they match, `n` not now, `i` ignore that device, Esc to leave it
waiting. An ask that ends, or that another client answers, goes by itself.

### The chat

Enter on a row opens its chat. From top to bottom:

- **The header**: the agent's name, a faint `│`, then faintly where it works: its branch and its folder
  (`main ~/source/amux`). The device comes first where agents run on more than one, or what it runs on for a sandbox
  (`atlas · main ~/source/amux`). A long path is cut. At the right, split by the same faint `│`: how much of its context is used
  (`41K / 200K`, in the warning ink near the limit), `[Diff +42 −7]`, which opens the review page, and `[Home]`.
  The change totals come from the agent's row, as of its last turn end, and count what the review shows:
  everything since the branch left its base, committed or not. The
  header says where the chat stands only when that is a problem: `ended`, `finished` or `stopped` once it exited (why
  one failed is at the end of the feed), `catching up` before the first CaughtUp, `reconnecting`, `refreshing` while a rebuilt history is on its way, or why the host is out of reach (not
  current, this device signed out, or the host unpaired this device).
- **The feed**, the shared feed of the chat (`app_core::feed`, [CLIENT.md](CLIENT.md)) laid out upward from the newest
  row or from wherever the reader scrolled; the chat reads its history by outline entries and draws only the rows
  the feed holds, each placed in its run:
  - a finished turn folds to what opened it, a person's steers as plain messages, its line and its final message. What the
    turn presented and its final message does not show (a generated picture, an attached file) stays under the
    line. The line
    says how it ended and for how long (`Worked for 1m 31s ›`, `Stopped after 40s ›`, `Failed after 3s ›` in the
    failure ink, `Ended after 3m ›`); a failure's words, `Claude exited: exit code 1`, or `Stopped`, sit under the final
    message, or under the line when the turn left none, where the feed puts them. A turn with nothing folded under its
    line has no `›` and opens nothing. Clicking the line opens the turn in place: its
    intermediate messages, other agents' messages and its runs, each folded to its line, between the line and the
    answer, the steers at their place with their mark. The line keeps its row on screen through the opening, each page of work landing
    and the close: the feed holds its top (or a short chat's blank lead) rather than following, so the work
    pushes the answer down past the bottom and nothing already on screen moves. Work the device does not hold is
    read as the turn opens (`· loading…` on the line); with the agent's device away the turn stays folded and its
    line says so, and a read that fails otherwise says `couldn't load this turn`. A Reset keeps the open turns
    open and reads their work again, and a turn opened stays open after the chat lets it go and pages it back in.
    The running turn's end folds it, unless the reader is scrolled back anywhere in the chat;
  - a chat opened while a turn runs draws what opened it, a person's steers and its newest items: between them its earlier
    work is one row, `Earlier work ›`, which opens and closes as a turn's line does (click, Enter, the leader then
    `o`), with the same loading, away and failure words, the work read in under it while the row keeps its screen
    row;
  - your message is a tinted block with the time at its right; pasted text shows in place, cut after eight lines
    with `… N more lines [Show All]`;
  - the message that started the turn owning the feed's top line stays pinned under the header, cut to one line,
    as you scroll through a long answer; as the next turn's message nears the top the pinned one fades, then that
    message takes the pin. Clicking it scrolls to the message;
  - everything the agent wrote is in one reading ink, across the chat's full width; code and paths wear the
    code ink, a blue-violet mixed from the terminal's blue and magenta, and code blocks are highlighted in its palette. A single line break in its text stays a line
    break, as Claude's and Codex's own interfaces draw it; a blank line parts paragraphs. Thinking is never drawn;
  - each run of tool steps between two pieces of its text folds to one faint line of what the steps did
    (`▸ Read 4 files, edited 2 files, ran 3 commands`), a file read or changed twice counted once. Clicking it, or
    the leader then `o`, opens it to one line per step, verb first (`Ran just lint · exit 1 · 22s`, `Edited
    session.rs · +0 −1`); a command Claude said what it is for reads as those words with the command faint under
    them (`Run the quick checks · 22s` over `$ just premerge`), its words as Claude wrote them, never re-tensed;
    Codex says nothing of the kind, so its commands keep the verb. Clicking a step opens its detail: a command's
    last lines of output, an edit's patch, a call's result;
  - a failure the turn ended without fixing stays in view in red where it ran, above its folded run's line; one
    fixed later in the turn folds away with the rest;
  - while the agent is at a run, its newest step shows, with any other step still running beside it, under a
    faint line of what the rest did so far; when the agent speaks again the run folds to its line. The step
    carrying the chat's live mark (`app_core::live_row`) is the bright `●` one: the call in flight, with how long it
    has run (`● Read src/a.rs · 4s`), or between steps the newest. Where no step carries it, the running turn ends
    in its own line (`Working · 33s`, `Thinking`), which folds to the turn's line when it ends;
  - a call that started another agent (a subagent Claude or Codex runs, or an agent amux started for it) is a line
    of its own, never folded into a run, and says how that agent stands now, from the fleet rather than from the
    call: `● Running subagent Survey the redraw paths`, `· waiting on you` in the attention ink while the subagent
    asks in its own chat, `Ran subagent … · 1m 35s` once done, `· stopped`, or `✗ … · failed`. Clicking it, or the
    leader then Enter on it, opens that agent's chat; the leader then `o` opens its answer in place. The calls of
    one turn that started several agents fold into one line, `▸ 4 subagents · 2 running · 1 waiting on you · 1
    done`; clicking it or the leader then `o` lists each call under `▾`, and the leader then Enter on the folded
    line opens it too, to pick one;
  - a plan is drawn as the agent's text under a landmark that folds like a run (`▾ Plan · Move the
    journal`), and once decided folds to `▸ Plan · Move the journal · approved` or `· sent back` with the note
    under it;
  - session boundaries (`started`, `resumed`, `exited · crashed`) read like home's headings: faint words and a
    hairline.
- **The queue**, just above the composer: prompts waiting behind the running turn, one line each, faint on your
  message's surface, saying how each waits (`queued`, `queued from relay` from another agent, `sending into this
  turn`, `waiting for desk…`, `may not have arrived`).
- **The row above the composer**, when there is something to say: the task in progress and `3 of 4 tasks`, the
  background jobs running, and `ctrl+o` for the overview.
- **Tool server failures** are told once in the footer, in the warning ink, while the terminal client runs (`tool
  server github needs sign-in · ctrl+o`): a failure is one host's server failing one way, so it is not told again
  in the next chat opened or on coming back to this one, and the overview keeps listing it for as long as it
  fails. A failure the chat showed and then saw ready is forgotten, so failing again is told; a namesake ready in
  another chat is not recovery, since agents in different folders can carry different servers under one name.
- **The composer**, boxed, with `Model (effort) · mode` on its bottom edge in the words a person reads (`Opus
  (high) · accept edits`). The model is the one running: Claude's `Default (recommended)` reads as the model it
  stands for (`Opus 5`). The mode is left out while it is the agent's normal one, which asks before acting
  (Claude's and Codex's `default`); otherwise it reads `auto`, `accept edits`, `plan`, `bypass permissions`
  (Claude) or `read only`, `full access`, `plan` (Codex), and `custom` for a Codex pair outside its presets. Its
  top edge says what stands in the way of sending, most pressing first: a prompt the
  agent refused (`not sent: its host is shutting down`, in red), the host offline (`desk is offline`), an exited agent (`Enter
  resumes`), a usage limit reached (`5-hour limit reached · resets 23:24`, in the warning ink; sending stays
  open). One blank line below it, the key line: `shift+tab permission · ctrl+a more` at rest
  (`shift+tab mode` for an agent with modes), `enter queue · ctrl+x
  interrupt` added while the agent works, `enter resume` once it has exited, `enter can't send until the host is
  back` while the host is away (or until caught up, until amux is back, until this machine signs in). What everyone knows (Enter sends, pasting attaches) is not said.

A subagent Claude or Codex runs has no composer to type in: in its place a box says `Claude runs this subagent ·
it takes no messages` (or Codex), with the model on its edge, and nothing typed lands and Enter sends nothing. Where
the provider stops one subagent on request (Claude and Codex, while it runs), the key line offers `ctrl+x
stop`, which asks first in the Stop window (`Stop <name>? The agent that started
it continues without it.`), as a background job's stop does; the box then reads
`Stopping…` until it ends, or the provider's refusal in red (`Could not stop it:
…`) with Stop offered again. A subagent's asks take the box as any ask does, with
`ctrl+x stop` in place of `ctrl+x interrupt`. Its header has no `[Diff]`: its
changes are its parent's.

The composer takes a draft at any time. Enter sends while the chat is current and the agent is live; while the
agent works it queues the prompt behind the running turn; when the agent has exited it resumes it with the draft as
its first prompt (an empty Enter just resumes). An exited ACP agent that cannot reopen its session has no text box:
in its place `Ended · OpenCode can't reopen this conversation`, and typing goes nowhere. A prompt to an idle agent shows at once in the feed, and one to a
busy agent at once in the queue. While the chat is not current (the host away, the chat catching up, this
machine's daemon reconnecting) Enter sends nothing: the words stay in the composer, whose top edge says why, and
nothing sends them later; once the chat is current, Enter sends them. A refused Enter, and a refusal that puts
words back, saves the draft to this machine's daemon at once, so a terminal killed before it closes the chat
still finds them. A draft left in a
chat for home or another chat waits in its composer until the chat opens again; one cleared before leaving stays
cleared, as the chat reopens only once this machine's daemon has its copy, and quitting waits for it too. A prompt the agent
refuses, an exited agent's included, comes back into the composer with the reason, worded from the typed reason
the view hands over, the same as the phone's; one this machine's daemon could not hand to the host reads `not
sent: its device is offline`. One whose connection dropped before a reply waits in the
queue as `may not have arrived`, to resend or discard, and nothing is resent by itself.

Scrolled back, a control floats at the bottom centre of the feed, `↓ Jump to Bottom  ctrl+end`, or `↓ 3 new` when
rows arrived meanwhile; clicking it or Ctrl+End returns to the newest. The terminal's own selection still works
with its modifier, Shift+drag or Option+drag in iTerm2 and Ghostty; [Selecting text](#selecting-text) covers amux's. A mouse-wheel
event scrolls one line, so a trackpad's stream of small events moves smoothly; events arriving close together in
one direction step up to two and then three lines (`tui::wheel`, shared by the chat, the review page and home).

An empty chat says it is loading after 300 ms. Scrolling up keeps the reader's place while rows arrive below; the
client asks for older rows by itself when fewer than 40 rows are held above the screen.

**Attachments.** Ctrl+V reads the clipboard: an image or a copied file is stored with the agent and inserted at the
cursor as a chip in the person's own words (`[screenshot.png · 240 KB]`); text is pasted. A paste of eight lines or
more, or of 1000 characters or more, becomes a pasted-text chip (`[pasted-1 · 23 lines]`). A chip keeps a space
after itself; one Backspace removes a chip with its attachment. [ATTACHMENTS.md](ATTACHMENTS.md) covers what happens
to attachments after that. In a new agent's first message the bytes wait with the draft, since a file is stored in
its agent's directory: Enter creates the agent, stores the files and then sends the message, and a file that cannot be
stored leaves the agent running with the message back in its composer and says why; Enter tries again. A file attached
in the chat while the host is still making the agent waits the same way, and comes back to the draft if the host
refuses.

The composer draws what it can of a draft's markdown without hiding a character, so the cursor and wrapping never
depend on it: a `>` line becomes a rail, on its wrapped rows too; `**bold**`, `*italic*` and `` `code` `` take their
style with the marks kept and faint, by the chat's own parser, so `2 * 3 * 4` stays plain and an unclosed `**` waits.
A quote of more than four rows folds to two and `… N more lines` while the cursor is outside it; a click on the count
puts the cursor inside and opens it, and one Backspace from just below removes it. Long lines wrap between words, and
only a word wider than the row is cut. A secret answer is neither styled nor folded, and is cut at the edge, so
nothing shows where its spaces are. A sent message renders as markdown, as the agent's words do; one with inline
attachment chips stays plain, with its `>` lines on the same rail, so the chips keep their places.

### Selecting text

A drag in the feed, the side pane or the review page highlights what it covers, and only the words: not margins,
rails, a sent message's time or a diff's gutter. In the feed the selection belongs to its rows, so it stays on the
words while the feed scrolls and streams, and a drag held past the feed's edge keeps scrolling; a change of width
clears it. Elsewhere it is held by screen cells and scrolling clears it.

Releasing copies, unless **Copy text when you select it** is off in Settings (kept with the client's layout), where
the hint line offers `c copy`. Copied text is the words as drawn with wrapped lines rejoined, a code block line for
line. A copy goes to the machine's clipboard directly unless the client is over ssh, and always through the terminal's
OSC 52.

While text is selected the hint line says so and offers `r reply` in the feed and `esc clear`. `r` quotes the
selection as `> ` lines at the cursor, on lines of their own with a blank line after and the cursor there. Any other
key lets the selection go and does what it does; paging keeps it. A click elsewhere lets it go. Whatever else has the
keys, an ask or the overview's list, keeps them. A press on a link or a fold acts on the release, so a drag from one
selects instead.

### Asks

When the agent waits on you, the ask takes over the composer's box, its edge in the attention ink. With words in the
draft it stands above the composer instead, which keeps the keys until Tab turns to the ask, so what is typed is never
lost and never answers. With an empty draft the ask takes the keys once it has stood for half a second with no key
pressed, and three seconds after the last letter typed, so a digit or Enter typed as it appears never answers what was
not read; until then letters go to the draft and other keys only keep it waiting. The caret, and the bar
before a field, show in the ask only once it has the keys, whatever has them until then. A paste that arrives while
an ask with a field stands in the empty draft's place goes nowhere, and the footer says to paste again: a key meant
for the ask would otherwise be a message the agent reads. A subagent's chat has no draft; nothing typed, pasted or
quoted there is kept anywhere. An ask the agent says must not
be approved by one stray key opens on its refusal and takes no digit. The plan or the call it is
about stays in the feed above. A typed answer or note shows its own line breaks, its last four lines at most.

- **A permission** (`● Wants to run`, `Wants to edit`, `Wants to create`, `Wants to use`): the command, the file
  with its diff and the line of its first change (relative to the agent's folder when it is inside it, and cut
  from the front when too long, so the file's name stays), or the tool and its arguments, then numbered choices worded as what happens (`1. Yes`, `2. Yes,
  and always allow cargo test in this project`, `3. Yes, and don't ask again this session`) and the way out last
  (`No`). Where the agent takes a reason with a refusal, Claude's, Tab on `No` adds a note that goes back with it;
  Codex's refusal carries no reason, so its `No` offers no note. A long diff or command is cut,
  with `[Full Diff]` or `[Show All]` (or `f`) opening the whole of it inside the box, its long lines wrapped. What
  is shown is as tall as leaves every answer in sight.
- **A plan** (`● Plan ready`): `Yes, implement this plan`, `Yes, and switch to <permission>` where the agent
  offers it (Claude's moves to auto mode where Claude offers it, to accept edits otherwise; Codex offers no switch), and `No, keep planning`, which takes a note.
- **Questions**: one at a time; several get a row of tabs (`‹ Layout   Entry   Review ›`), answered ones ticked,
  and end on a review that lists each answer and sends them all. Options read `label · recommended ·
  description`; several picks are `[ ]` boxes under `Select all that apply`; options with previews show the
  highlighted one's preview beside them. `Something else · enter to type` opens a field for an answer of your own.
  Secret answers type as dots. `Skip` leaves a question unanswered and Tab adds a note to it, each where the agent
  takes one; `Reply instead` sends your own words in place of the answers.
- **A tool server's form** (`● linear needs details`): its message, then each field as a step in the server's
  order (a choice, Yes / No, boxes, or a typed value), starting from the server's defaults with Yes / No on No,
  required ones marked, and a review with Submit; `Decline` is the way out. An ACP agent's own form reads
  `● OpenCode needs details`, and Tab on its `Decline` opens words to send instead. A value the form cannot take says
  why beside it (`needs a whole number`, `needs at least 1`), and the review names the first field that keeps the
  form back.
- **A tool server's link** (`● grafana sent a link`): the server's own message and the address, `1. Open the
  link` (the box stays), `2. Done`, and `Decline` (Tab there, for an ACP agent, opens words to send instead). The provider says nothing of what a link is for, so the
  record after it (`Opened grafana's link`) carries the message's first line. A link to `localhost` adds that
  the page is on the agent's machine, to open in a browser there.
- **Wider access** (Codex): what it wants and why, `Allow for this turn`, `Allow for this session`, `No`.
- **An ACP agent's permission**: the command, edit or tool, then exactly the choices the agent sent, in its
  order: `Yes`, any it names itself (`Always allow`), and `No`, where Tab adds what to do instead.
- **A request that takes a key** (`● Run a command with your Hetzner key?`): what it does and where, then a field for
  a key that is missing, and the answers. Where the screen is too short for all of it, it opens at its top; Enter, ↓
  and Page Down read on and answer nothing until the answers are in sight, and ↑ reads back. Typing or pasting goes
  to the field at once.
- **An ask this build cannot read** (one a newer amux added): `Can't answer this here` and why; ctrl+x stops
  the turn.

When the agent's account needs signing in again, a card above the composer says so (`Claude isn’t signed in on
desk.`) with the account and `[Sign In]`, which Tab reaches. It runs the tool's own sign-in on that computer; the page
opens here, and the sheet takes the code it ends with. An agent amux can't sign in has its own words for how instead,
its commands drawn as code. The card is not an ask and takes nothing over: the composer keeps sending, a send is the
retry, and the provider's next good answer clears it ([INTERPRETERS.md](INTERPRETERS.md) says when a running
provider sees a credential signed in elsewhere).

After an answer the box shows one sending line; if the connection dropped before a reply, `r` resends and `d`
discards. Answered, an ask becomes a step in the feed: `Answered 2 questions` with each question and `→ the
answer`, `Sent the form to linear` with the fields it carried, `Signed in to grafana`, `Granted … · for this
turn`.

### The overview

`ctrl+o` opens the overview beside the chat (over it on a narrow terminal): what the agent has in flight, in
sections like home's, each foldable: its tasks (`✓` done, `●` current, `○` to do); each background job still
running, its command with how long it has run, which opens the step that started it. A job that can be stopped has
`[Stop]` at its end: a click on it asks "Stop cargo test? The agent keeps running." in the composer's place, where
`enter` stops it and `esc` lets it run. While the overview has the keys, `↑` and `↓` move among those jobs and `x`
asks about the one marked. A command amux runs with a person's key is one of them, and this is its only stop. While
the question stands every key but the leader's is an answer to it, so what the agent asks meanwhile is not allowed
unseen. A job asked to stop reads `Stopping…` in place of its age until it ends, and a stop that was refused shows
why under the job, which can be stopped again. The agents it started are listed by name, those that are over last, and
a click on one opens its chat. Then the changed files the header counts, with what they are counted against (`Changes 6 since main`), root files first and then each folder with its files and their lines added and
removed, each opening the review page at that file; and its tool servers that need signing in or failed. The changed
files are asked for (`GetChanges`) while the overview shows, again when the row's totals move. Each chat keeps its
own: open or closed as it was left there, with its folds.

### Tools beside the chat

Review and Files are **tools**: each opens beside the chat, in the overview's place, taking half the terminal, or over
the chat where that would leave it under 60 columns. `f`, or the control at the tool's top right, gives it the full
width under the chat's header and back. Beside the chat a tool shows one thing at a time, its list or what was opened
from it; at full size the list stays at its side (from 110 columns). [`tool.rs`](../crates/tui/src/chat/tool.rs) draws
that frame once for both. Clicking in the message box gives it the keys and leaves the tool open; `esc` goes back a
step, from full size to beside the chat, then closes; `q` closes it from anywhere. The key line names the keys for
where the cursor is. `d` on a changed file in Files goes to its change in Review, `o` in Review goes to the whole file
in Files, and `esc` there comes back.

### Files

The leader then `f`, or a file's name in the chat opens **Files**: the folders of the agent's
repository, or of the folder it works in, on its own device. It reads and changes nothing. The tree, what search finds
and the files' marks are [`app-core::files`](../crates/app-core/src/files/mod.rs) ([the client](CLIENT.md#the-drivers)), the same for every client;
[`face/files.rs`](../crates/tui/src/face/files.rs) draws the list and the open file. Folders open in place, a file the agent changed says `+42 −7` and its folders show a dot, and what Git ignores
is faint. `/` searches: names match as each letter is typed, allowing for gaps, and once three letters stand still for a
moment the lines holding them follow, under the file each is in. With nothing typed it offers the files the agent
changed and those opened lately.

A file shows its place from the repository's top and the function being read, its size, and beside its line numbers
which lines the agent changed. It opens on the line asked for; long lines wrap under their own indentation. Markdown
opens as a page, even from a link to one of its lines, and `m` switches to its source; a picture opens in its usual
app with `o`. `a` puts a reference in the message being written: the lines selected, the line the link named, or the
file (`src/main.rs:12-18`), as plain text, since that is what the agent reads. Nothing is watched, so `r` reads the folder or
the file again; the open folders and what the agent changed in them are read again by themselves when its change totals move.

A file named in the agent's words, or in a step that read or changed it, has a dotted underline, and clicking it opens
it in Files. `ui-format` finds them: a markdown link to a file, and inline
code that names one with a folder or a line (`src/main.rs`, `main.rs:12`). A terminal without dotted underlines
draws a plain one. In an edit's step the name opens the file and the rest of the line opens the diff. A link in a
markdown page is from the file's own folder, and a path in its inline code from the agent's, as in a reply; `ui-format`
resolves both.

### The review page

The leader then `r`, or `[Diff]` in the header, opens the agent's review, and a changed file in the overview opens it
at that file. A subagent's chat
says its changes are reviewed from its parent. How the host keeps the review, its snapshots and rounds is in
[reviews](REVIEWS.md).

The page is `app-core`'s `review_page`, composed from what the core fetched from the agent's host
and the person's own choices, and drawn by [`crates/tui/src/face/review.rs`](../crates/tui/src/face/review.rs)
exactly as the rows are placed. The module owns only the cursor, the lines being selected, the scroll, the comment
editor and the windows that ask before discarding drafts or starting over; keys answer a `ReviewAction`, which the
app carries out against the review. At the top stand what is compared, how much changed and how many files are read.
Below come the banners
(the tree changed since the snapshot, drafts a refresh moved, a merge under way, a round's snapshot gone, or why
nothing could be opened), then every file in turn: its head, its lines
with the words an edited line changed marked, the breaks between them, and the
comments where they are placed. The file and the function at the top of the screen stay pinned there. Lock files,
generated, vendored and
large files start folded, as do files marked read. File bodies are fetched in batches as the page needs them.

A **break** says how many lines it hides and which function they are in, and offers what
[the rules](REVIEWS.md#showing-more-lines) do: Enter takes the first offer (the whole function where there is one,
else all of it, or the next twenty), `+` a few lines from both its ends, and `-` puts a file's extra lines away again.
The line the cursor was beside stays where it is on screen.

The **map** (`h`) lists the files with the functions each change touches, what is read and where comments are, and
goes where Enter is pressed; `/` searches the files' names, those functions and the changed lines. It is the
list at the side at full size, and follows the page. `x` marks the file read, folds it and goes to the next one
unread; the mark is kept with the review, so every device shows it.

The page shows one snapshot and holds still while the agent works; when the agent's row says the tree moved, the
page says so and `r` takes a new snapshot. With drafts waiting, opening keeps the page on their snapshot; `r` moves
them onto the new one, and a draft whose lines were edited becomes a comment on its file. `s` switches between **All changes** and, once a round has been sent,
**Since your last review**. Comments are saved on the agent's host as they are written. While the review holds
drafts the composer shows `[review · 3 comments ✕]`, read from the agent's row; a send then
reads the review again and carries its drafts as a sent review ([ATTACHMENTS.md](ATTACHMENTS.md#sent-reviews)),
with the typed words as the summary, and the ✕ discards the drafts after asking. A sent review in the feed reads
`[review · 3 comments]`; clicking it opens that round on the same page to
read only: its whole diff, from the base commit it was recorded with to its snapshot, every file open (a flagged one
too), with the comments it sent on their lines, or each with its stored code once the host no longer keeps the round's snapshot; or the text the agent
read once the host no longer holds the round, or can't be reached with none of it loaded.

### Usage

`u` on home, or `<leader> u` anywhere, opens what is left of each provider account and what the agents used. The
overview gives an account one block, its tightest window as a meter of what is left with a tick where even use would
stand, then Today, 7 days or 30 days (← and →, or a click) of activity: tokens, time working and their value at API
prices, bars stacked by provider, and lists by model and by repository, five lines each until the rest are asked for.
The pointer on a bar says what it holds. Enter on an account opens its own page: every window with its pace, the resets it
can redeem, its activity and the agents that used it, deleted ones included; Enter on one still here opens its chat.

Redeeming asks first, in a window that opens on Cancel, since a reset cannot be given back. Esc goes back a page. An
account paid by use says so where its limits would be. The limits are read from the fleet, so opening costs nothing but the
activity, which is asked of every host while the page shows and again when one says its totals moved; a host that did
not answer is named beside the range.

### Reporting a problem

`b` on home, or the leader then `b` in a chat, freezes the screen and opens a report over it: drag with the mouse
over anything that looks wrong to mark it, write a note on each mark and one overall, and Enter writes the report
into the installation's `reports/` directory and sends it to the profile's amux account, saying where the copy is
and, when it could not go, why; Esc leaves without writing. [DEBUGGING.md](DEBUGGING.md#a-report-from-the-terminal)
lists what the report holds.

### Settings

`,` on home, or the leader then `,`, opens the settings screen: this machine's name, starting amux at login (where
a supervisor can), keeping the machine awake while plugged in, the repositories (Enter on `+ Add a folder…` types one,
`x` removes the highlighted one), usage counts, automatic reports, and the account: who is signed in and on which plan, Enter to sign out, or to
sign in through the browser as on [setting up](#setting-up). These are the daemon's settings for the profile, so
the phone and every terminal see a change at once; Enter or Space changes the highlighted one, and Esc, `q` or
`,` goes back.

An agent's own settings come from its catalogue. Shift+Tab steps one cycle through the permissions that still
ask before acting and then plan where the agent holds both in one setting (Claude and Antigravity, as
Claude's own Shift+Tab: ask, accept edits, plan, and back, stepping off plan onto a permission); otherwise it moves
the agent to its next mode where it offers modes (Codex: default and plan), and otherwise to its next permission
that still asks before acting. Each step is a pick, sent as one setting. `ctrl+s` then `m` or `e` changes a
running agent's model or effort where its catalogue offers them, and `p` opens one picker for its permission
and mode, a section headed `Permission` and one headed `Mode` for each it can set from here, each marking its
current value, numbered through; it never filters, so every choice keeps its number. A pick sends that one
setting, and where the agent holds plan in its permission's cycle, picking a permission ends planning as it does
in the agent. The key line reads `p permission` where there is a permission section, `p mode` where there are only modes. Each model in the list carries the agent's own line on it, which says what an alias such as Claude's
Default stands for. The composer's edge names the permission and the mode when they are not the agent's normal
ones, and Codex settings that match no named permission read custom; the phone's model chip says the same. The
phone's settings sheet offers every model, effort, permission and mode the agent offers.

The terminal's appearance, its leader key and how new agents start come from the installation config file
(`~/.config/amux/config.toml` unless `--config` or `AMUX_CONFIG` names another), read by
[`crates/settings`](../crates/settings/src/lib.rs). A key this version does not know is ignored with a warning,
so one file serves an older or newer amux; a known key with a bad value is still refused:

```toml
[ui]
theme = "terminal"    # terminal, dark or light
color = "auto"        # auto, truecolor or ansi

[keybinds]
leader = "ctrl+a"     # ctrl+<a-z>

[new_agent.claude]    # unset until a person picks one in amux
model = "opus"
effort = "high"

[new_agent.codex]
model = "gpt-6.1-sol"
effort = "medium"

[new_agent.opencode]  # an ACP agent's, by its id
model = "anthropic/claude-sonnet"
```

`theme = "terminal"` asks the terminal for its own colours at startup and derives the palette from them, falling back
to the shipped dark palette when the terminal does not answer; `dark` and `light` pick a shipped palette. `color =
"auto"` reads `COLORTERM` and `TERM` to choose truecolor or ANSI, and `NO_COLOR` turns colour off.

## Keys

Keys come in three layers. **amux** keys are about amux itself (home, a new agent, hosts, reporting, leaving): on
home they are bare letters, and in a chat the leader then a letter, mostly the same one (`<leader> s` goes home,
while `s` on home stops an agent). **This chat** keys act on the open chat (review, files, settle), also under
the leader. **Local** keys belong to whatever has focus (an ask, a panel, the overview, home's list, a window) and
never leak out of it. Control chords are kept for speed and habit only: Ctrl+X stops the turn, Shift+Tab steps the mode or permission, Ctrl+C
clears the field, Ctrl+O opens the overview, Ctrl+S opens the settings letters. Esc backs out one level and never
stops the agent or answers an ask; clearing a field and stopping the agent are never the same key.

`?` on home, or the leader then `?`, shows every key; j/k or the wheel scroll it and any other key closes it.

### Everywhere

| Key | Action |
|---|---|
| Ctrl+C | Clears the field that has the keys, if it holds text (Ctrl+Y brings it back). On nothing, press it twice within three seconds to quit. |
| Ctrl+A, then a key | A leader chord; see [the leader key](#the-leader-key). |

### Home

| Key | Action |
|---|---|
| ↑ ↓ or `k` `j` | Move the highlight |
| Home End or `g` `G` | First or last |
| Enter | Open the chat; on a section heading, fold or unfold it |
| `/` | Filter by name, folder or host |
| `n` | A new agent |
| `r` | Rename, in place |
| `x` | Settle (asking first only when it cuts work short), or delete a settled agent, asking first |
| `p` | Pin or unpin an agent with no parent |
| `h` | Hosts |
| `w` | Sandboxes, where the daemon runs them |
| `v` | Secrets, where the daemon keeps them |
| `u` | Usage |
| `b` | Report a problem |
| `,` | Settings |
| Tab | To the buttons of what is said over the list |
| `x` on `Finish setting up` | Dismiss it |
| `q` | Leave for the shell; agents keep running |
| `?` | Every key |

### Setting up

| Key | Action |
|---|---|
| ↑ ↓ or `k` `j` | Move between choices |
| Space | Tick or untick the highlighted choice |
| Enter | The step's action: apply, sign in, accept, add a folder, finish |
| `r` | Rename this machine, on Welcome |
| `a` | Pair through the account, where the pairing step offers it |
| `y`, `n` | Say whether an asking phone shows the same number; `n` also declines an offered account |
| Esc | Later: skip the step; while signing in, cancel it |

### Chat

| Key | Action |
|---|---|
| Enter | Send; queue while the agent works; resume an exited agent |
| Shift+Enter, or Ctrl+J in any terminal | New line |
| Ctrl+V | Attach an image or file from the clipboard |
| ↑ in an empty composer | Into the queue |
| Ctrl+X | Stop the turn; the agent stays live and idle, and the draft is untouched. In a subagent's chat, stop the subagent, asking first |
| Shift+Tab | The agent's next mode, or where it has none its next permission |
| Ctrl+S then `m`, `e` or `p` | The agent's model, effort or permission, where it can change from here |
| Tab | To the buttons of what is said over the box, then to the tool beside the chat |
| Ctrl+O | The overview |
| Page Up, Page Down, mouse wheel | Scroll |
| Ctrl+Home, Ctrl+End | The oldest held row; follow the newest |
| Esc | Back out one level: a selection, a panel, a field, the overview's keys |
| Mouse drag | Select text; then `r` to quote it in the draft, `c` to copy where copying on select is off |

The draft editor takes readline keys: Ctrl+B and Ctrl+F move by character, Ctrl+Left and Ctrl+Right by word,
Ctrl+E and End to the line's end, Home to its start, Ctrl+P and Ctrl+N (or ↑ and ↓) between lines; Ctrl+W, Ctrl+U
and Ctrl+K kill the word before, the line before and the line after the cursor; Ctrl+D deletes forward; Ctrl+Y
yanks the last kill back.

In the queue, ↑ and ↓ move and the highlighted prompt shows its controls; Enter does the first and Backspace the
second: on a queued prompt, send it now into the running turn, or withdraw it back into the composer; on one that
may not have arrived, resend or discard it. Esc or typing returns to the composer.

### Asks

| Key | Action |
|---|---|
| ↑ ↓, `j` `k`, `1`–`9` | Move, or pick at once by number |
| Enter | Choose; on a text field, answer and move on |
| Space | Tick a box where several can be picked |
| ← →, Tab, Shift+Tab | The next or previous question or field, moving on without answering |
| Tab on a question | Add a note to it, where the agent takes notes; ← → still move between questions |
| Tab on a refusal | Add a note to it |
| Esc | In an open field, clear and close it; within a card's steps, a step back. It never answers |
| `f` | Open or close the whole diff or command inside the box |
| Ctrl+X | Stop the turn, from anywhere |

### Files

| Key | Action |
|---|---|
| `j` `k`, ↓ ↑; Page Down, Space, Page Up; `g` `G` | Move, a screen at a time, first or last |
| Enter, `l` | Open the file, or the folder in place |
| `h` | Fold the folder, or go to the one around it; from a file, back to the list |
| `/` | Find a file or text; ↑ ↓ and Enter go to it, Esc back to the folders |
| Tab | Between the list and the open file |
| `v`, Shift+↓ ↑ | In a file, start or end selecting lines |
| `a` | Add the file, or the selected lines, to the message |
| `r` | Refresh |
| `m` | Markdown's page or its source |
| `o` | Open a picture in its usual app |
| `d` | The file's change in Review |
| `f` | Full size, or beside the chat |
| Esc, `q` | Back a step; close |

### Review page

| Key | Action |
|---|---|
| `j` `k`, ↓ ↑ | Next or previous row |
| Page Down, Space, Page Up | A screen at a time |
| `g` `G`, Home End | First or last row |
| `J` `K` | Next or previous change |
| `]` `[` | Next or previous file |
| `h`, Tab | The map of files and functions, and back |
| `/` | Search the change: file names, functions and changed lines |
| `x` | Mark the file read and go on, or unread |
| `v`, Shift+↓ ↑ | Start or end selecting lines; Esc ends it |
| `c` | Comment on the selected lines, or the line; on a file's head, the whole file |
| Enter | On a break, show what it offers first; on a file's head, fold or open it; on a draft, change its words; on a folded or outdated comment, open or fold it; elsewhere, comment |
| `+` | On a break, show a few lines from both its ends |
| `-` | Show only the changes of the file again |
| `o` | The whole file, in Files |
| `d` | Delete the comment under the cursor |
| `s` | All changes or Since your last review |
| `w` | Write the message the drafts go with |
| `r` | Refresh to a new snapshot, moving drafts onto it |
| `D` | Discard the drafts, asking first |
| `S` | Start the review over, asking first |
| `f` | Full size, or beside the chat |
| Esc, `q` | Back a step; close |

While writing a comment, Enter saves it, Ctrl+J or Shift+Enter adds a line, and Esc cancels; a draft saved empty is
deleted. A sent round's page moves, folds and goes back, and changes nothing.

## The leader key

The leader is a control key, Ctrl+A unless `keybinds.leader` names another `ctrl+<letter>`. Pressed on its own it
waits for one more key. In a chat, after a pause of 400 ms the next keys rise in a panel from the key line's
`ctrl+a more`, in two groups, amux then this chat; a chord typed quickly never draws it, and each key in it can be
clicked.

| Chord | Action |
|---|---|
| `<leader> s` | Home |
| `<leader> n` | A new agent, starting from this chat's agent, folder and host |
| `<leader> h` | Hosts |
| `<leader> w` | Sandboxes |
| `<leader> v` | Secrets |
| `<leader> u` | Usage |
| `<leader> b` | Report a problem |
| `<leader> ,` | Settings |
| `<leader> d` | Leave for the shell; agents keep running |
| `<leader> ?` | Every key |
| `<leader> r` | Review the agent's changes |
| `<leader> f` | The files where the agent works |
| `<leader> x` | Settle the agent and go home |

The feed has no focused row and no keys that act on one. It is scrolled, clicked and selected with the mouse: a click
opens a turn, a run, a step, a file, an attachment or a subagent's chat, and a drag copies. The keyboard is for
writing, answering, and moving between screens.

## Command-line verbs

Every verb takes `--profile <label or id>`; without it, the first profile. An agent is named by its name,
`name@host`, or `host/name` as `amux ls` prints it, where agents on two hosts share a name, its id, or the short id `amux ls` prints. `amux --help` lists
these; the entries amux and service managers run are hidden from it and listed after the table.

| Verb | What it does |
|---|---|
| `amux` | Opens the terminal client. |
| `amux attach <agent>` | Opens the terminal client on the agent's chat. |
| `amux ls` | Lists the agents with children beneath their parent: name, short id, agent and state. |
| `amux new <agent>` | Starts an agent (`claude`, `codex` or an ACP agent's id) in the current directory (`--cwd` for another), Claude as its host runs it. `--name`, `--model`, `--effort`, `--permission`, `--mode` and `--prompt` for its first prompt, the permission and mode each by the provider's own value; the model and effort come from `new_agent` otherwise and the permission and mode from the provider. `--mode plan` starts it planning, with `--permission` the one it goes back to; `--permission plan` (or OpenCode's `build`) is refused, saying to use `--mode`. Extra arguments for Claude go after `--`. `--worktree` starts it in a new worktree of the folder's repository, and `--sandbox` in a sandbox of the repository the folder's origin names, with `--on` for what it runs on where there are several; `--prompt` is required there, since nobody waits for one. `--branch` or `--pr` says what either starts from. A pull request someone outside wrote, or one amux can't tell of, is asked about first, and with nobody to answer is not started. |
| `amux sandbox connect <where>` | Connects what sandboxes run on: `boat`, `sprites` or `e2b`, with a key made on the page it prints and read without showing it, or a paired server by its name |
| `amux sandbox list` | How many sandboxes each repository has awake and asleep, and what they run on |
| `amux secret add <name>` | Saves a key or a password an agent can ask to use, with `--description` and a `--website` for each it may be sent to. One of that name there already has its key replaced and keeps the rest. The key is typed without being shown or read from a pipe (`< file`, which a key needs that is over a thousand characters long, as macOS takes no longer line in a terminal, or has several lines and is no private key), and never taken as an argument. Refused until one of the person's devices can open secrets. |
| `amux secret run --env <VARIABLE>=<name> -- <command>` | Asks on every device of the person's, and becomes the program once one allows it, with the key in that variable. Refused below an agent's process: what the program prints isn't masked, and would be in the chat |
| `amux secret list` | The secrets with their websites and descriptions, and which devices open each |
| `amux secret rm <name>` | Deletes a secret by name or id, asking first unless `--force` |
| `amux send <agent> <text…>` | Sends a prompt and prints whether the agent took it, and if not, why in a sentence. |
| `amux settle <agent>` | Files the agent as done with, stopping it now when live, and every descendant is settled with it on its own host: its turn is cancelled the provider's own way (a question waiting on you is dismissed) and it exits, to be resumed later. |
| `amux resume <agent> [text…]` | Starts a stopped agent again, with an optional first prompt. |
| `amux rename <agent> <name>` | Renames an agent. |
| `amux rm <agent>` | Deletes an agent and its history; its children follow on their own hosts, a host that is away once it is back. |
| `amux dump` | Writes this host's debug report, with an optional `--reason`, and prints its path; `--send` also sends it to the profile's amux account. See [DEBUGGING.md](DEBUGGING.md). |
| `amux pair [target]` | Pairs with another device by name (one found nearby or announced by the relay or a paired host), an address, the link behind its QR code, or `user@host` over SSH, which also installs amux there when it is missing, as it does for a name only the SSH config or Tailscale knows ([PROTOCOL.md](PROTOCOL.md#over-ssh)). Both devices show one number, and the command asks whether it matches, then waits for the other's person. With no target it answers whichever device is asking, and meanwhile shows a QR code for a phone's camera: a link to amux.sh's pairing page, which opens the app, or the store when the app is not installed yet. It ends once a device paired. `--link` also prints the code's link (`https://amux.sh/p#…`), and `--secret-file <path>` shows a code made from the 64 hex digits in that file, the same each time, that pairs every device that scans it for as long as the command runs, and only with this one. Your other devices are paired with the new one too, as each is next on, unless `--alone`; a computer that is not on your account is left out while you are signed in, and the command says who will pair. |
| `amux devices` | Lists every device the window above does, with its id, how it stands with this one and the day it was paired, or the command that pairs it. |
| `amux ignore <device>` | Stops offering to pair with a device, on every client of this machine; `--undo` offers it again. |
| `amux unpair <host>` | Stops trusting a paired host, asking first unless `--force`, and has your other paired devices forget it too, as each is next on, unless `--alone`. |
| `amux tunnel <device> <port>` | Joins stdin and stdout to one TCP connection to `port` on the device's own loopback, through the link, for `ssh -o ProxyCommand='amux tunnel desk 22' desk`. The device is named by its name, by its id or the first four or more characters of it, or by an agent that is on it, as sandboxes of one provider share a name. See [tunnels](TUNNELS.md). |
| `amux forward <device> <port>` | Forwards a port on this machine's `127.0.0.1` to `port` on the device's loopback until interrupted: `--local-port N` (an error when it is taken), or else the same number when it is free, or else one the system picks, printed as `http://localhost:<local> forwards to localhost:<port> on <device>`. Each connection is printed on stderr as it opens or is refused, with the device's reason. |
| `amux forward <device> --socks` | Runs a SOCKS5 proxy on this machine's `127.0.0.1` (at `--local-port N`, else a port the system picks, printed) that opens every connection it is asked for on the device, every port included; the device refuses a name that is not itself. For a browser told to proxy names under `.localhost` through it. No `port` with `--socks`. |
| `amux login` | Signs the profile in to an amux account so its hosts reach each other through the relay. |
| `amux logout` | Signs the profile out; its agents and paired hosts stay. |
| `amux profile ls\|new [label]\|rename <profile> <name>\|rm <profile>` | Lists and manages the installation's profiles. |
| `amux status` | Says whether amux is running and under what, its version and this command's, how updates arrive, whether it starts at login, each profile's account and relay link, telemetry, and the config file's path. Starts nothing; exits 0 when the daemon answers and 3 when it does not. |
| `amux uninstall` | Stops this machine's running agents (asking first on a terminal; `--yes` without one), removes this installation's login item, stops amux, and deletes `~/.amux/bin/amux` and the PATH lines the install script added; with `--delete-data`, the installation's root and config file too. An installation named by `--config` keeps the installed binary, which serves the default one. |
| `amux update` | Asks the supervisor to install the channel's release now and says whether it started; `--retry` installs it even if it was rolled back here. |
| `amux config get\|set\|unset <key>` | Reads a setting (its default when the file does not set it), sets one, or removes one so its default applies. A key is dotted (`ui.theme`, `new_agent.claude.model`); a value is read as TOML where it is one and as a string otherwise. A write changes that key alone, comments and layout kept, and only when the file still reads after it; a running amux takes it up within seconds, and `start_at_login` writes or removes the login item at once. An unknown key is answered with the everyday settings; the deployment ones (`supervisor`, `updates`, `releases_url`, `discovery.scope`, `root`, `agent.*`) are still accepted. |
| `amux config edit\|path` | Opens the config file in `$VISUAL` or `$EDITOR` and checks it after, or prints where it is. |
| `amux server start` | Starts amux detached from the terminal: the supervisor where the install has one, the daemon otherwise. |
| `amux server stop` | Stops amux cleanly, the supervisor first where one runs; agents keep running. |

Hidden flags serve tests and demos: the global `--config <path>` (or `AMUX_CONFIG`) names another config file;
`amux login --cloud-url` signs in to another account service.

Hidden commands are for service managers and for amux itself. Each is called by another amux build — a login item,
a service unit, an agent's provider started by the last release, the far end of an SSH session — so one changes
only with all of its callers:

| Command | Who runs it |
|---|---|
| `amux supervise` | The login item: the daemon under a supervisor that restarts it and, under `updates = "auto"`, installs releases. See [SUPERVISOR.md](SUPERVISOR.md). |
| `amux daemon` | A service manager on a host with `supervisor = false`: the daemon in the foreground. |
| `amux relay` | The cloud relay's service unit: the relay in the foreground, from the configuration `--config` names. See [CLOUD.md](CLOUD.md). |
| `amux internal agent <dir>` | The daemon: one agent's process. |
| `amux internal catalogue <provider>` | The daemon: asks a provider what it offers on this host. |
| `amux internal chats <provider>` | The daemon: lists the chats a person had with a provider outside amux. |
| `amux internal mcp <dir>` | An agent's provider: amux's tool server. |
| `amux internal ssh-add` | SSH, on the machine being added: starts amux there, trades identities over its standard streams and does what it is given. `--installed` says the installer ran just before. |
| `amux internal ssh-ask <question>` | `ssh` on the near machine, as its `SSH_ASKPASS`: hands the question to the daemon and prints the reply. |
| `amux internal ssh-link` | SSH, on the far host of every SSH link after it. |

## Tests and evidence

| What | Where | Run |
|---|---|---|
| Behaviour: keys, effects, layout, paging, asks, the queue, home, the review page and Files | `crates/tui/src/tests.rs` | `just test-tui` |
| Setting up and the settings screen: each step's effects and words, the QR code at each size, a phone that asks and one that scans, home's `Finish setting up`, the new-agent folders | `crates/tui/src/tests/onboarding.rs` | `just test-tui` |
| Component goldens, text and style classes: every row kind as the feed draws it, each ask in its box, the queue, the composer's states and the row above it, the sign-in notice, the review page | `crates/tui/tests/golden.rs`, `crates/tui/tests/golden/` | `just test-tui`; rewrite with `UPDATE_GOLDENS=1 just test-tui` |
| Against served hosts: drafts across leaving a chat and the client closing, chats on agents a far host deleted or stopped linking | `crates/tui/tests/served.rs` | `just test-tui` |
| PNG renderings of the components | [`crates/shot`](../crates/shot/README.md) | `just shot -- render --out DIR` |
| The storybook: exactly the terminal stories of `tests/stories.json`, in its order, each drawing at every size in both palettes | `crates/shot/src/stories.rs` | `just test-crate shot` |
| The CLI and the binary against real daemons | `crates/amux/tests/` | `just test-crate amux` |
| Journeys through the real terminal client: deciding asks and plans, the queue, sending, the composer's states, starting and managing agents, attachments and review, reaching hosts, recovering, reporting a problem, a first run set up from pairing to the first agent | `journeys/`, `crates/testnet/src/journey` | `just journey terminal <name>` |

[TESTING.md](TESTING.md) says how each is run.

## Storybook

The storybook is this client's whole screens, each drawn from data by the real views. A story is one whole
screen a person reaches, in one state that changes how the screen is put together: each step of setting up and the settings
screen; the agent list first run, busy, filtered and narrowed to nothing, with the stop, delete and rename windows; the hosts window; the new-agent
composers and the folder picker; a chat loading, at work, finished, asking, proposing a plan, with prompts
queued, with its host away, exited, signed out, with the overview open and with a setting being changed; the
review page; and reporting a problem. One piece in one variant, such as a row kind, an ask card or a message
inside an otherwise identical screen, is a component golden instead (above).

The list of stories is `tests/stories.json`, which the phone's and the desktop app's storybooks are held to as well: each entry names
a story, says what it shows and which clients draw it, and says why when a client has no such screen. The
terminal's stories are drawn in `crates/shot/src/stories.rs` in the list's order and under its names, and take
what they show from it; a test fails when the two differ, and another draws every story at every size in both
palettes. Chats replay the recorded provider fixtures, so a screen shows what a real agent said.

```sh
just storybook                         # step through them in this terminal
just storybook --story chat.asking     # open on one
just storybook capture --out target/stories [--only chat.]
```

In the storybook, ← → step, ↑ ↓ jump to the first story of the previous or next group, and `/` finds a story
by name or by what it shows. `t` cycles the palette: this terminal's own colours, as the client draws by
default, then the shipped dark and light. `s` cycles the size: this terminal's, then 80x24, 110x34 and 60x24,
framed in the middle. It opens where it was left, and it rebuilds itself when a source file of `tui`,
`app-core`, `app-term`, `ui-format`, `ui-state` or `shot`, or `tests/stories.json`, changes, coming back on the same story; a failed build says so on the bottom
line and leaves its log in `target/storybook/build.log`.

`capture` draws each story at 80x24, 110x34 and 60x24 in dark and light, as text and PNG, with an `index.md`
naming each story and what it shows. A live world of real agents to drive the client against is an
[environment](TESTNET.md#environments).
