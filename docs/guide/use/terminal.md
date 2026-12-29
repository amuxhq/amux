---
title: Terminal app
description: Run, watch and talk to every agent on every device from one terminal, and the amux commands worth knowing.
sidebar:
  order: 1
---

Run `amux` with nothing after it and the terminal app opens: every agent on
every device you've paired, and a chat with any of them. If amux isn't
running yet, the app starts it first.

```sh
amux                     # open the terminal app
amux --profile work      # open it on another profile
```

Press `?` at any time to see every key.

The terminal app isn't available on Windows: there, `amux` and
`amux attach` say so and stop. Use the
[Windows app](windows.md), your phone, or the commands at the end
of this page (`amux help` lists them all), which work on Windows as they do
elsewhere. The terminal app on a Mac or Linux machine shows a Windows PC's
agents like any other device's.

## Home

Home is your fleet. `+ New Agent` sits at the top, and the agents are below it
in up to five sections:

- **Pinned**: agents you pinned, kept at the top.
- **Needs you**: agents waiting on you, to approve a command, answer a
  question or decide on a plan, and agents that could not start.
- **Idle**: agents ready for the next prompt, and agents that have stopped
  but you haven't settled yet.
- **Working**: agents at work, a line each.
- **Settled**: agents you're done with. This section starts folded.

Each row shows the agent's name, which agent it is (Claude or Codex), its
repository and, when it isn't this device, its device. The line under the
name says how the agent is getting on: the question it's asking, why it
failed, or the last thing it did or said. While it works that's only from its
current turn (a command by what Claude says it's for, when it says), so the
line stays empty until the turn has something to show. A blue `●` means
it needs you, and a `✓` that it finished and you haven't looked yet. Both
have their names in bold, as does an agent that finished but left something
running, such as a dev server. Open its chat, on any of your devices, and its
row goes quiet everywhere. `⋯` means it's working, a red `●` that it
failed, and `~` that you began a message to it and didn't send it. Agents are ordered by when they
last changed state, so a row doesn't jump around while its agent works.

Subagents aren't listed on home; open the agent that started them and press
Ctrl+O to see them, and click one to open its chat
([Agents working together](agents-working-together.md)). When one of
them needs you, its agent's row says so, with the question underneath.

On home:

| Key | What it does |
|---|---|
| ↑ ↓ or `k` `j` | Move |
| Enter | Open the agent's chat |
| `n` | Start a new agent |
| `/` | Filter by name, branch, folder or device |
| `r` | Rename the agent. Its new name replaces any title. |
| `x` | Settle the agent, asking first if that would cut work short or end a conversation that can't be resumed; on a settled agent, delete it, asking first |
| `p` | Pin or unpin the agent |
| `h` | Your devices, and how each one is reached: `direct`, `relayed` or `ssh`, or `away` or `offline`. **Enter** pairs with one that is ready to pair, or adds a machine you reach with SSH, and `a` shows a QR code for a phone |
| `w` | [Sandboxes](sandboxes.md): what they run on, your repositories and sign-ins |
| `v` | [Secrets](secrets.md): the keys and passwords your agents can ask to use |
| `u` | [Usage](usage.md): what's left of your limits, and what your agents used |
| `,` | Settings |
| `b` | Report a problem |
| `q` | Leave for the shell. Your agents keep running. |

## Starting an agent

Press `n`. Type what the agent should work on, and press Enter to start it and
open its chat, or Ctrl+Enter to start it and stay on home.

The bottom edge of the box shows what the agent will start with: its name,
which agent and model, the folder and the device. Press `ctrl+s` and then a
letter to change one:

| Key | Changes |
|---|---|
| `a` | The agent: Claude, Codex, or another agent set up on that device, such as OpenCode |
| `m`, `e` | The model and the reasoning effort |
| `p` | The permission and the mode, such as plan, in one list with a section for each the agent has |
| `d` | The folder. Your repositories come first, then folders your agents used lately. Type to narrow them, type a path (`~/…` or `/…`), or pick **Browse** to look through the device's folders. `ctrl+x` takes a folder off the list until an agent next starts there. |
| `h` | The device, to start the agent on another of your devices |
| `w` | Where it runs: in this folder, in a new worktree of its repository so your checkout stays as it is, or in a new sandbox on one of your computers or a provider. In a sandbox, `d` is its repository. |
| `f` | What a new worktree or a sandbox starts from: a branch or a pull request |
| `n` | The name, which is optional. Leave it and the agent goes by the title the agent gives the conversation. |

The models and permissions on offer are whatever that agent offers on the device
you picked. The newest version of each model comes first; the older versions it
still offers follow, marked "older", and typing finds any of them. Every agent
also offers **Yolo**, which runs it without asking for permission. If an agent
isn't signed in there, the picker says so, and you can sign in from here. Another
agent starts in its own mode unless you pick one with Shift+Tab. See
[other agents](other-agents.md) to add one.

A new agent starts on the model, effort and permission Claude or Codex is
already set to on that device, so amux and Claude's own terminal app agree until
you choose otherwise. When you pick a model, effort or permission in amux, for a
new agent or in a chat, later agents of that kind on that device start on it
too. Planning mode never sticks. An agent you use in Claude's own terminal app
always follows Claude's settings.

You can also start an agent from the shell, in the current folder:

```sh
amux new claude --prompt "Find out why the login test is flaky"
amux new codex --cwd ~/source/app --name reviewer
amux new claude --worktree --name fix-scroll
amux new claude --mode plan --permission acceptEdits
amux new claude --sandbox --prompt "Fix the flaky cart spec"
amux new claude --sandbox --pr 482 --prompt "Address the review comments"
```

`--worktree` starts the agent in a new worktree of the folder's repository, on
a new branch named after it. Once the worktree is made, amux says where it is
and which [files Git ignores](agents-working-together.md#worktrees) it copied
there from your checkout. `--sandbox` starts it in a [sandbox](sandboxes.md) of
that repository instead, so it needs its `--prompt` there and then, and `--on`
says what the sandbox runs on. With either, `--branch` or `--pr` says what the work starts from, and amux asks first
about a pull request written by someone who can't push to the repository, or
one it can't find. `--permission` and
`--mode` take the agent program's own values, and amux names the permissions it
has if you give another: `--mode plan` starts it planning,
and the permission is the one it goes back to when you approve the plan.

## Chatting

Press Enter on an agent to open its chat. The header shows the agent's name,
whether it works in your folder, a worktree or on another device, its branch and
folder, and `[Diff +42 −7]`: the lines it has changed.

- **Enter** sends your message. While the agent is working, it waits in a
  queue just above the box and goes in when the current turn ends. Press ↑ in
  an empty box to send a queued message straight away, where the agent can
  take one mid-turn, or take it back.
- **Ctrl+X** interrupts the turn. The agent stays ready for your next message.
- **Shift+Tab** steps through the agent's permissions and plan mode, as
  Claude's own Shift+Tab does: ask, accept edits, plan, and back. Stepping
  off plan goes to the next permission. For Codex it steps between planning
  and not. When a permission lets the agent act without asking you first,
  the box gets a heavy yellow border.
- **Ctrl+S** then `m`, `e` or `p` changes the agent's model, effort, or
  permission and mode. `p` lists the permissions and the modes in one list,
  each under its heading, with the current ones ticked. For an agent with
  only modes, such as OpenCode, the hint at the bottom reads `p mode`. If a
  change doesn't go through, the message box's edge says why, and a message
  you sent right after it comes back there instead of going to the old model.
- **Ctrl+V** attaches an image or file from the clipboard, in a new agent's
  first message too. An agent that can't take images or files says so at once. A long paste becomes a single chip rather than filling
  the box.
- **Ctrl+O** opens the overview beside the chat: the agent's tasks, its
  background jobs, its subagents, the files it changed, and how close it is to
  its usage limits. Each chat remembers whether you left its overview open.
- **/** at the start of a message lists the agent's commands, such as
  `/compact` or `/review`, with what each does. Keep typing to narrow the
  list, move with ↑ and ↓, and press Enter to run one or Tab to fill it in
  and add to it. A command that needs something after its name, such as
  `/rename <name>`, is filled in for you to finish. Esc hides the list, and
  so does moving the cursor back into what you wrote: Enter then sends it. In
  a Codex chat, **$** lists its skills the same way.
- **Shift+Enter** or **Ctrl+J** starts a new line.
- **Drag** over text to select it. It's copied when you let go, and the keys
  it offers appear under the box: **R** quotes it in your reply and **Esc**
  lets it go. Any other key lets it go and types as usual.

Text between `**` or `*` shows bold or italic as you type, and a `` ` `` pair
shows as code; the marks stay so you can edit them. A quote collapses once
you move out of it if it's long. Click the count to open it again, or press
Backspace just below it to remove the whole quote. Once sent, your message
renders as markdown, like the agent's replies.

Code blocks in the agent's replies, and the diff it asks permission to make,
are coloured as an editor colours them when they're in a common language:
Rust, Swift, TypeScript, JavaScript, Python, Go, C, C++, Java, Kotlin, shell,
HTML, CSS, JSON, YAML, TOML and Markdown. Code in any other language shows in
one colour. In a terminal limited to 16 colours, a diff's added and removed lines
stay in the diff's own green and red, so they still read as changes.

When the agent names a file, such as `src/main.rs:12`, it has a dotted
underline: click it to read the file beside the chat, on the line the agent
named. It works for an agent on another of your devices too. To look through
all of them, see [Looking through files](#looking-through-files).

Attachments in the chat are underlined: click one to open it. Pictures,
PDFs and plain text open in their usual app, and anything else is shown in its
folder so you can decide what to do with it. In a terminal that can draw images,
such as Ghostty, kitty or iTerm2, an image also shows a thumbnail, including
inside tmux, where amux turns on `allow-passthrough` for its own pane.

Each finished turn folds to your message, any messages you sent while it
worked, one line saying how it went, and the agent's last reply. The line reads
`Worked for 1m 31s ›` for a turn that ran to its end, `Stopped after 40s ›` for
one you stopped, with `Stopped` under a reply you cut off, `Failed after 3s ›`
in red for one that failed, with why under the reply, and `Ended after 3m ›` for one cut short when the agent's program
exited. Click the line to open the turn: what the agent said along the way,
messages other agents sent it and the steps it took appear between the line and the reply, which moves down to make room
while the line stays where it is. Click it again to fold it. A line without
`›` has nothing more to show. A turn that
finishes while you're scrolled up reading stays open, so nothing folds away
under you, and a turn you opened stays open when you scroll far back and
return. A turn from
another device that's offline can't be opened until the device is back, and its
line says so.

Open a chat while the agent is partway through a long turn and it starts at
your message and the agent's latest work, with `Earlier work ›` between them
standing for everything it did before. Click it
to read that work in place under it; nothing else on screen moves. Click it
again to fold it away.

The agent's tool steps fold into one line between its replies, such as
`▸ Read 4 files, edited 2 files, ran 3 commands`. Click it to see each step,
and click a step to see how it ended: the last lines of a command's output, or
an edit's diff. Clicking the file's name in a step opens the file itself. While the agent works, you see the step it's on now under a
line of what it has done so far. When Claude says what a command is for, the
step reads as Claude's words, with the command itself faint underneath.

Work the agent leaves running in the background, such as a long build, is
counted on the line above the message box while it runs, such as
`1 background job · ctrl+o`. When it finishes, the agent usually starts a
turn of its own to report on it.

To stop one, press **ctrl+o** to open the overview, then **x**, or click
`[Stop]` beside it. **↑** and **↓** move between several. amux asks before it
stops anything, and the agent itself keeps running. **ctrl+x** only interrupts
the agent and leaves its background work alone.

### Subagents

When Claude or Codex hands part of the work to a subagent of its own, such as
Claude's Agent tool, the subagent gets its own chat. In the agent's chat the
call that started it is one line saying how the subagent is doing right now:
`● Running subagent Survey the redraw paths`, `waiting on you` in blue when it
has a question for you, or `Ran subagent … · 1m 35s` once it's done.
Subagents started together share one line, such as
`▸ 4 subagents · 2 running · 1 waiting on you · 1 done`. Click it
to list each one.

Click a subagent's line to open its chat. There you can read everything it did and
answer its questions, which show up there and, on home, on the row of the
agent that started it, under **Needs you**.
You can't message a subagent: Claude or Codex talks to it for you, and the
box where you'd type says so. To stop it, press **Ctrl+X**, then Enter to
confirm. The agent that started it carries on without it. Claude's own
terminal app doesn't let amux stop a single subagent, so there it isn't
offered.

Home lists only the agent that started them, and they go with that agent:
settling it settles them.

Your unsent message belongs to the chat, not to the terminal. Close the
terminal, or pick the chat up on your phone, and it's still there.

### The leader key

The line at the bottom shows the keys for where you are: in the review, the
ones for the line or comment under the cursor; on a settings or devices row,
what that row does. Click any of them to press it. Nothing on screen is a
button you have to reach with the mouse: what a row can do is said there, once
you move to it.

In a chat, most of amux's own keys come after the leader, **Ctrl+A**. Press it
and pause for a panel: on the left, every key where you are (the review, a
file, the chat); on the right, the keys that follow Ctrl+A.

| Keys | What they do |
|---|---|
| Ctrl+A, then `s` | Back to home |
| Ctrl+A, then `n` | A new agent in the same folder, on the same device |
| Ctrl+A, then `r` | Review the agent's changes |
| Ctrl+A, then `f` | Look through the files where the agent works |
| Ctrl+A, then `x` | Settle the agent and go home, asking first if that would cut work short or end a conversation that can't be resumed |
| Ctrl+A, then `d` | Leave for the shell |
| Ctrl+A, then `?` | Every key |

If Ctrl+A clashes with something you use, choose another `ctrl+<letter>`:

```sh
amux config set keybinds.leader ctrl+b
```

## Answering an agent

When an agent needs you, its question takes over the message box, or stands
above it while there's a message in it. Choices are
numbered and worded as what will happen, such as `1. Yes`,
`2. Yes, and always allow cargo test in this project` and `3. No`. Press a
number, or move to a choice and press Enter. Where the agent takes a reason
with a refusal, Tab on `No` adds a note. Agents other than Claude and Codex
offer their own choices, such as `Always allow`, and take a note on `No` or on
`Decline` as what to do instead.

A question never interrupts a message you're writing: what you type goes on
into the message, and Tab turns to the question when you're ready to answer.
With nothing written, a question takes your keys half a second after it
appears, or three seconds after you last typed a letter, so a key you'd
already started pressing can't answer something you haven't read.

A plan offers to implement it, to implement it and switch to a mode that
asks less, or to keep planning with a note. Questions with several parts come
one at a time and end on a review of your answers.

## Reviewing changes

Press Ctrl+A then `r`, or click `[Diff]` in the header, to open the review; a
file in the overview opens it at that file. It opens beside the chat, set
apart by a line that brightens while the review has the keys; Tab hands the
keys between the review and your message. `f` gives it the whole width, with
the list of files and the functions changed in each at its side; click one to
go there. [Reviewing changes](reviews.md) explains how comments, rounds and
**Since your last review** work.

The review holds still while you read: if the agent changes code meanwhile,
the page says so and `r` refreshes it.

| Key | What it does |
|---|---|
| `j` `k` | Next or previous line |
| `J` `K` | Next or previous change |
| `]` `[` | Next or previous file |
| `/` | Search the change: file names, functions and changed lines, listed beside the review; Enter goes to the first, Esc back to the diff |
| `x` | Mark the file read and go to the next, or unread |
| `c` or Enter | Comment on the line; `c` on a file's heading comments on the whole file |
| `v` | Select several lines: `j` `k` stretch the selection, then `c` comments on all of them |
| Enter or `e` on a draft | Change its words; empty them to delete it |
| `d` | Delete the comment under the cursor |
| Enter on a file's heading | Fold or open the file |
| Enter on hidden lines | Show the whole function, or all of them, or the next twenty, as the line says |
| `+` on hidden lines | Show a few lines at both ends |
| `-` | Show only the file's changes again |
| `s` | Switch between All changes and Since your last review |
| `r` | Refresh to the code as it is now |
| `D` | Discard your draft comments, asking first |
| `S` | Start the review over, asking first |
| `w` | Write the message your comments go with |
| `f` | The whole width, or beside the chat |
| Tab | The keys to your message, the review left open; Tab again comes back |
| `R` on a review you sent | The review as it is now |
| `q` | Back to the chat |

While you have draft comments, a chip like `[review · 3 comments ✕]`
appears inside the message box above your text. Your next message sends
the comments with your text as the summary. Click the chip to reopen
the review or the ✕ to discard the drafts. When the agent has changed
code since you wrote them, the chip adds `written on older code`
([what that means](reviews.md#written-on-older-code)).

A review you sent shows in the chat as `[review · 3 comments]`. Click it
to see that round again
([Look back at a round](reviews.md#look-back-at-a-round)); Enter on a file
folds it, and `q` goes back to the chat.

The header counts what the review shows: everything since the agent's branch left its base, such as `main`, committed or
not. The count is of the agent's whole folder, so agents sharing one checkout count the same changes: it updates when any of them finishes a turn.

## Looking through files

Press Ctrl+A then `f` to look through the files where the agent works, on
whichever device that is. Folders open in place, and the files the agent
changed say how much. It opens beside the chat; `f` gives it the whole width.
[Looking through files](files.md) covers searching and what you can do from a
file.

| Key | What it does |
|---|---|
| `j` `k` | Move through the folders, or down a file |
| Enter | Open the file or folder; `h` folds it, and from a file goes back to the list |
| `/` | Find a file by a few letters of its name, or text in any file |
| `v`, or Shift+↓ ↑ | Select lines of the file |
| `a` | Add the file, or the lines you selected, to your message |
| `c` | Copy the lines you selected |
| `d` | See what the agent changed in it, in the review |
| `e` | Open it in your editor, when it's on this device |
| `m` | Switch a markdown file between the page and its source |
| `o` | Show it in its folder, when it's on this device |
| `r` | Refresh, to see files as they are now |
| Esc, `q` | Back a step; close |

## Settings

Press `,` on home for settings:

- this device's name, as your phone and other devices see it
- whether amux starts when you log in
- whether amux keeps this device awake, while it's plugged in and while an
  agent works on battery
- your repositories, the folders offered first when you start an agent
- whether selecting text copies it; turned off, press **C** to copy
- usage counts and automatic reports ([What amux sends](../understand/what-amux-sends.md))
- your account: who's signed in, and on which plan
- experiments (when a build has any): features still taking shape, which you
  can try before they settle. Each is on or off for the whole device. When you
  switch one, amux restarts itself to apply it, a few seconds later, or once
  it has finished making a worktree; the switch
  says `applying…` until then. Your agents keep running, as they do whenever
  amux restarts. An experiment may change or go in any release, and what it
  keeps may be lost when amux updates.

These settings belong to the device, so your phone and every other terminal
see a change at once. Copying when you select is the exception: it applies to
every terminal on this device and doesn't affect your phone.

A few more live only in the config file, `~/.config/amux/config.toml`.
`amux config edit` opens it.

```toml
[ui]
theme = "terminal"    # terminal (your terminal's own colours), dark or light

[agent]
suspend_after = "30m" # how long an idle top-level agent waits before suspending ("off" disables)
```

An agent you started yourself that sits idle for `agent.suspend_after`
(30 minutes by default; set to `off` or `0` to disable) closes its Claude or
Codex process to free the device. It still shows as idle and starts again on
its own when a message reaches it: one you send it, or a report from an agent
it started. Opening its chat doesn't wake it, and leaving the chat open
doesn't keep it awake. It doesn't suspend while it's working, waiting for
agents it started, running something in the background, or holding a wake-up
it scheduled or a permission you gave it for the session (a change of
permission mode, approving a plan included, doesn't count: it wakes up in the
mode it was in). A long conversation is first compacted while the provider
still has it cached, so it isn't read again in full when you come back: with
the 30-minute delay, a Codex agent compacts after 25 minutes and still
suspends at 30, and a Claude agent compacts after 55 minutes and suspends
right after. After the device restarts, agents that were idle stay that way
until something reaches them, and one that was working carries on where it
left off; its chat marks where with "Resumed · after the device restarted".

Agents other than Claude and Codex, the ones amux knows and ones you add,
are set up in the same file under `[agents.<id>]`; see
[Other agents](other-agents.md).

`amux config` reads and changes config-file settings too, such as
`amux config set agent.suspend_after 1h` and
`amux config get agent.suspend_after`. When a build carries experiments,
switching them with `amux config set experiments.enabled '[...]'` or editing
the file restarts amux in place to apply them.

To go back to following Claude or Codex after picking in amux, forget the
remembered value: `amux config unset new_agent.claude.model`, and likewise
`new_agent.claude.effort`, `new_agent.codex.model` and `new_agent.codex.effort`.
Another agent's picks are kept under its id, as `new_agent.<id>.model` and
`new_agent.<id>.effort`, for example `new_agent.opencode.model`.

## Commands

Everything the app does is also a command. Name an agent by its name, by
`name@host` when agents on two devices share a name, or by the short id
`amux ls` prints.

| Command | What it does |
|---|---|
| `amux ls` | List your agents, subagents beneath the agent that started them, each with the agent it runs (`claude`, `codex`, `opencode`, …) |
| `amux new claude`, `amux new codex`, or `amux new <agent>` for [another agent](other-agents.md) | Start an agent in this folder; `--worktree` starts it in a new worktree of the folder's repository, and `--sandbox` in a sandbox of it |
| `amux send <agent> <message>` | Send an agent a message |
| `amux attach <agent>` | Open an agent's chat in this terminal |
| `amux settle <agent>` | You're done with an agent: stops it if it's running, and settles its subagents. It can be resumed later. |
| `amux resume <agent> [message]` | Start a stopped or settled agent again |
| `amux rename <agent> <name>` | Rename an agent |
| `amux rm <agent>` | Delete an agent, its history and its subagents. A worktree with uncommitted changes stays, and amux says where; `--discard-changes` removes it too |
| `amux sandbox connect <where>` | Connect what [sandboxes](sandboxes.md) run on: `boat`, `sprites` or `e2b` |
| `amux sandbox disconnect <where>` | Disconnect it. Its sandboxes stay in your account there |
| `amux sandbox list` | Your sandboxes: the chat each is for, what it runs on and how it is |
| `amux secret add <name>` | Save a key or a password your agents can ask to use. amux asks for it without showing it, or reads it from a file, which a very long one needs: `amux secret add <name> < key.pem`. `--website` says where it may be sent, and `--description` what it's for. With a name you have, it replaces the key and keeps the rest |
| `amux secret run --env <VARIABLE>=<name> -- <command>` | Run a command with a secret, once you [allow it](./secrets.md#from-a-terminal) on one of your devices |
| `amux secret list` | Your saved secrets, and which of your devices can open each |
| `amux secret rm <name>` | Delete a secret |
| `amux pair [target]` | Pair with another device; with no target, answer one that is asking and show a QR code for a phone ([Add another device](../get-started/add-another-computer.md)) |
| `amux devices` | List what you've paired, and devices you could pair |
| `amux ignore <device>` | Stop being offered a device you don't want to pair; `--undo` offers it again |
| `amux unpair <device>` | Unpair a device or phone, here and on your other devices; `--alone` for here only |
| `amux forward <device> <port>` | Reach a port on a paired device's `localhost` from this one, named by its name, its id or an agent on it; `--socks` runs a proxy for a browser instead ([Previews](previews.md#from-the-terminal)) |
| `amux tunnel <device> <port>` | Join this terminal to a port on a paired device's `localhost`, for ssh's `ProxyCommand` |
| `amux login`, `amux logout` | Sign this device in or out of your amux account |
| `amux status` | Whether amux is running, its version, and each account |
| `amux update` | Install the latest release now ([Updates and channels](updates.md)) |
| `amux config get`, `set`, `unset`, `edit` | Read and change settings |
| `amux server start`, `amux server stop` | Start or stop amux. Stopping it leaves your agents running, and puts [sandboxes on this device](sandboxes.md#use-your-own-computer) to sleep. |
| `amux dump` | Save a report for troubleshooting ([Troubleshooting](troubleshooting.md)) |
| `amux uninstall` | Remove amux from this device |

`amux --help`, or `--help` after any command, lists the rest.
