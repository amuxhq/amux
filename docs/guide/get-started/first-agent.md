---
title: Your first agent
description: Start a Claude Code or Codex agent, find it in your list, and answer it when it asks for you.
sidebar:
  order: 2
---

An agent is a Claude Code or Codex session that amux runs for you on one of
your devices. It keeps working when you close the terminal or put your
phone away, and you can pick it up again from anything you've paired.

## Start one

**From your phone.** Tap **+**, pick a repository, and say what the agent
should work on. The agent runs on your Mac, Linux or Windows machine, not on the phone; the phone
is just where you're steering it from.

**From the desktop app.** Press **⌘N** on a Mac or **Ctrl+N** on Windows, check the folder above the message, write
what the agent should work on and press **Return**.

**From the terminal.** Run `amux` and press **n** (or choose
**+ New Agent**). Type what the agent should work on and press **Enter**: the
agent's chat opens right away with your message in it, while the agent starts.
If it can't be started, you're back at your message with the reason. If the
connection drops before the answer, the chat stays and says it isn't known
whether the agent started.
**Ctrl+Enter** starts it and stays on the home screen. On Windows, where the terminal app isn't available, start one
from the app, your phone or with `amux new claude --prompt "what to do"`.

The bottom edge of the box shows what the agent will start with:

```text
+ Name │ Claude · Opus (High) · ask │ ~/source/amux │ laptop
```

That's its name, which agent with its model, effort and permission, the
folder, and the device it runs on. Press **Ctrl+S** and then a letter to
change one:

| Key | Changes |
| --- | --- |
| **a** | the agent: Claude or Codex |
| **d** | the folder |
| **h** | the device it runs on |
| **w** | a new worktree, so it works without touching your checkout |
| **m**, **e**, **p** | the model, the effort, the permission |
| **n** | the name, which is optional: leave it and the agent goes by the title Claude or Codex gives the conversation |

**From the command line.** In the folder you want it to work in:

```sh
amux new claude --prompt "find out why the login test is flaky"
amux new codex
amux new claude --worktree    # in a new worktree, as w does
```

## Find it

The home screen lists your agents in sections:

- **Pinned:** agents you pinned, kept at the top.
- **Needs you:** agents waiting on an answer from you, and any that could not start.
- **Idle:** agents at rest, ready for more.
- **Working:** agents at work, a line each. There's nothing to read until
  they stop.
- **Settled:** agents you're done with. It's folded until you open it.

Each row shows the agent's repository, with its device when your agents
are on more than one, and a mark when there's something to say: it needs
you, it failed, or a tick when it finished something you haven't looked at
yet. Under that is what the agent is called (the title of its conversation,
or the name if you gave one), and then the agent's own words: the question
it's asking, why it failed, or the last thing it said. A row is bright until
you open its chat, then quiet.

Press **Enter** on a row to open its chat. The phone shows the same list on
its **Agents** tab.

## Answer it

When an agent wants your permission to run a command or edit a file, has a
plan ready, or has a question, it moves to **Needs you**. Open its chat and
the question takes the place of the message box, with numbered choices such
as `1. Yes`, `2. Yes, and always allow cargo test in this project` and `No`.
Press the number, or move to a choice and press **Enter**. **Esc** never
answers for you. If you're in the middle of a message, it stays where it is:
finish it, or press **Tab** to answer first.

On the phone, the same question appears in the chat; tap your answer. An
agent waiting on you can be answered from whichever device is closest.

To send an agent more work, type in its chat and press **Enter**.

## Settle, resume and tidy up

On the home screen, **x** settles the highlighted agent: you're done with it,
so it stops if it's running and moves to **Settled**. It asks first if that
would cut work short, or if the agent can't be resumed, since settling then
ends its conversation for good. **x** on a settled agent deletes it, after asking. A
settled agent can be resumed later with `amux resume <name>`. `amux ls` lists your agents from the command line.

## Next

- [Connect your phone](connect-your-phone.md), if you skipped it while
  setting up.
- [The terminal app](../use/terminal.md) for every screen and key.
- [Agents working together](../use/agents-working-together.md): agents that
  start subagents of their own, on this device or another.
