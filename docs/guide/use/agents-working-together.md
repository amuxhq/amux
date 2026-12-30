---
title: Agents working together
description: Let your agents message each other and start subagents of their own, in worktrees and sandboxes and on any of your devices, and choose between a worktree and a sandbox.
sidebar:
  order: 5
---

Every agent on your devices can see the rest of your fleet and work with it. An
agent can message another agent, start subagents of its own on any of your paired
devices, and hear back when they're done. You don't set anything up. Ask for it
in plain words.

> Start a Codex agent on studio to review this branch, and tell me what it
> finds.

> Ask the agent working on the API what the new endpoint returns, then update
> the client to match.

> Split the migration into three parts and give each one to its own subagent.
> Bring their changes together when they're all done.

## What an agent can do

amux gives every agent a small set of tools:

- **See the fleet**: every agent on your devices, what each is working on,
  which model it runs, and whether it's busy or needs you.
- **See your devices**: the devices you've paired, which are online, and the
  agents, models and permissions each one offers.
- **Message another agent**: by name, on any of your devices. The message
  arrives labelled with who sent it, so the agent knows it isn't from you, and
  it can reply the same way.
- **Start a subagent**: a new Claude, Codex or other agent with a task, on this
  device or another one you've paired, with the model and effort the task
  needs, in its own worktree or its own [sandbox](sandboxes.md) if it asks for
  one.
- **Start an agent for you**, when you ask for one that's yours rather than
  its own subagent. See [An agent of your own](#an-agent-of-your-own).
- **Settle its own subagents**, and only its own.
- **Say what it's working on**, so you and the other agents can find the
  right one to ask.
- **Show you a file it made**, such as a screenshot, a video or a report, in
  its reply. A file it attached, or a picture Codex generated, stays in view
  when the turn's steps fold away, even if the reply never mentions it.

An agent only sees devices you've paired yourself. It can't pair a device,
and it can't reach anything you couldn't.

## Subagents

An agent started by another agent is its subagent. Your agent list shows only
the agent that started it. That agent's overview lists its subagents, and you
open one from there: in the terminal, press Ctrl+O in the chat and click the
subagent's name. A subagent is an ordinary agent
in every other way. You can open its chat, read what it's doing, and message it
yourself.

When a subagent needs you, for example to approve a command, it asks in its own
chat, and the agent that started it moves to **Needs you** with the question
on its row.

A subagent does one job. When it finishes its task and has nothing left to do,
it exits, and its last message goes back to the agent that started it, which
carries on from there. If it fails, that agent is told so, and why. If that
agent sends it more work later, the subagent starts again where it left off,
with everything it knew. Only the agent that started a subagent can wake it
this way, though you can always resume it yourself.

To start a subagent on another device, the agent needs a folder on that
device. If it doesn't know one, it asks you.

A subagent on one of your devices never gets more permission than the agent
that started it. An
agent asks for a subagent's permission in that agent program's own terms,
such as Claude's `default`, `acceptEdits` or `auto`, or Codex's `read-only`
or `full-access`, and that's what you see on the subagent. By default it
gets the same as the agent that started it: a Claude agent in `auto` starts
a Claude subagent in `auto`. If the subagent can't have that setting, say
because the model chosen for it doesn't offer `auto`, it isn't started: the
agent is told which models offer it, and can pick one of those or ask for
a narrower setting by name. A subagent of a different program gets the
closest of that program's settings that doesn't let it do more: a Claude
agent that asks before each edit starts a Codex subagent in `read-only`.
The agent can ask for less; asking for more is refused.

Planning isn't a permission. An agent that's planning starts its subagents
as if it weren't, held to the permission it goes back to when it stops
planning, and a subagent never starts planning itself.

An agent whose permission amux can't compare with other programs', such as
Grok or one you added yourself, can only start subagents of its own kind,
with its own permission. An agent with no permission settings amux knows,
such as OpenCode or Grok, can only be started as a subagent by an agent that
may do anything without asking, such as Claude in `bypassPermissions`. You
can still change a subagent's permission yourself afterwards. The model,
effort and permission an agent picks for a subagent apply to that subagent
only, and never change the defaults you've chosen.

An agent can also start a subagent from a copy of its own conversation, so
the subagent knows everything the agent knew so far. That works for a Claude
agent starting a Claude subagent, or Codex starting Codex, on the same
device.

What an agent is working on is what it said it's working on, or else the
title of its conversation. It's never your prompt, since every agent can read
the fleet.

### In a sandbox

Once you've [set a computer up or connected a provider](sandboxes.md), an agent
can give a subagent a machine of its own:

> Try the upgrade in a sandbox, and tell me what breaks.

The subagent gets its own clone of the repository, from the main branch, another
branch or a pull request. It only has what's been pushed, so the agent pushes
its own commits first if the subagent needs them. Because it can't touch your
device, it may do more without asking than the agent that started it, and
unless the agent says otherwise it never stops to ask.

An agent and its subagents can have five sandboxes awake at a time. If your
device is off when a subagent finishes, its report waits in the sandbox, and the
agent gets it when your device is back.

Your devices trust each other fully. A sandbox can reach only the agent that
started it:

| | An agent on your devices | An agent in a sandbox |
|---|---|---|
| Sees and can write to | Every agent, those in sandboxes too. One that's asleep wakes | The agents in its own sandbox, and the one that started it |
| Can start | Subagents on any of your devices, and in new sandboxes | Subagents beside it in its sandbox, in the same folder or a new worktree |
| Hears back from | The agents it started | The agents it started |

So your other agents can send an agent in a sandbox a message, but it can't
answer them. The message says "can't answer from its sandbox" in the sender's
chat, and both agents are told. If you started the sandbox yourself, nobody
outside it can get an answer. Open its chat to see how it went.

## An agent of your own

Ask an agent for a new agent of your own and it starts one that stands by
itself in your agent list, as if you'd started it:

> Start a separate agent in its own worktree to plan the search rewrite, and
> tell it what we've found so far.

It isn't a subagent. It works with you, not for the agent that started it: it
doesn't report back, it stays when that agent is settled or deleted, and that
agent can't settle it. The two can still message each other by name. It starts
with the task it was given and nothing else of the conversation, and never with
more permission than the agent that started it, though you can change that
yourself.

## Claude's and Codex's own subagents

Claude and Codex can also start helpers of their own inside a conversation,
such as Claude's Agent tool. amux shows each one as a subagent with its own
chat, reached from the chat of the agent that started it, so you can watch what it does and
answer its questions from any device. These are run by Claude or Codex, not by
amux: you can't message them or resume them, and they work in their parent's
folder. Where Claude or Codex allows it, you can stop one from its chat, after
a question, and the agent that started it carries on without it.

## Worktrees

A worktree is a folder of its own on a branch of its own, so agents can work
on one repository at once without touching each other's files or yours. Git
puts only what's in Git there. Most projects also need files Git ignores, such
as `.env`, so amux copies those from your checkout before the agent starts.

Without a list, amux copies every ignored file whose name starts with `.env`,
in any folder. To choose for yourself, put a `.worktreeinclude` at the top of
the repository. It's written like a `.gitignore`, and only files that Git
ignores are copied:

```
.env
certs/
config/local.json
```

The agent has its own copies, so what it changes in them never changes your
checkout. If a file can't be copied, the chat says which and why. Links aren't
copied, and neither is a file the new branch doesn't ignore, since the agent's
next commit would publish it.

When a worktree or a sandbox starts from your main branch, amux fetches the
latest first, but waits no more than three seconds for it: on a slow network
the agent starts from what you fetched last. A branch or pull request you
picked is always waited for.

To list a private repository's pull requests for a new worktree, amux uses the
GitHub sign-in of the device the repository is on. Sign in there with GitHub's
`gh`, or from **Devices** on [any other device](../get-started/add-another-computer.md#sign-in-its-coding-tools).

A subagent's worktree starts from the branch the agent that started it is on,
unless that agent names another. In a [sandbox](sandboxes.md) it gets its files
from the sandbox's own checkout.

### Worktree or sandbox

| | New worktree | New sandbox |
|---|---|---|
| Starts from | Your main branch, another branch or a pull request | The same, but only what's been pushed |
| Files Git doesn't have | Copied from your checkout | Those you [share for it](sandboxes.md#share-files-git-doesnt-have) |
| Packages and builds | The agent installs them | There already, once the repository is set up |
| Ports and databases | Shared with you and your other worktrees | Its own |
| Can reach your files | Yes | No |
| Works while | Your device is on | Your computer is on, or always in the cloud |
| Goes | With its last chat | With its chat |

A worktree is quicker to start and works with what's only on your disk. Take a
sandbox when the agent should work unattended, or when two agents would want the
same port or database.

## Settling and deleting

Settling or deleting an agent does the same to its subagents, and to their
subagents in turn, on every device. A subagent on a device that's offline
follows as soon as that device is back. A subagent in a sandbox goes together
with its sandbox. If it has work that isn't pushed anywhere, it isn't deleted:
it stays in your agent list as an agent of your own.

An hour after you settle the last agent in a worktree amux made, amux clears
the big folders that builds and installs leave there, such as `node_modules`
and `target`, to give you the disk space back. Only folders Git ignores go,
and the next install or build makes them again. The worktree stays, with your
notes, your uncommitted work and everything else in it. Nothing is cleared
while a terminal is open there.

Deleting the last agent in a worktree amux made removes the worktree too.
Before you confirm, the terminal and the iPhone and Mac apps ask the agent's
device what the delete takes with it, and say they're checking until it
answers. When the worktree goes, they say so, with how many files have
uncommitted changes and what becomes of its branch: it keeps its commits,
or, when it has none that another branch doesn't hold, it goes too, so a
branch you've merged elsewhere goes. They also name a copied file, such as
`.env`, that isn't the same as your checkout's. Confirming discards the changes they
named. If the device can't be asked, they say so, and a worktree with
changes stays. A worktree whose changes weren't shown to you stays on disk,
no longer amux's, and so does one you delete from an older app. `amux rm` leaves
one with changes too, and says where it is, unless you add `--discard-changes`.
Without that it asks first when a copied file isn't the same as your checkout's.
A worktree that other agents still
use stays until the last of them goes; its subagents count as going with it.

amux also deletes old settled chats by itself when a device's history outgrows
its space. The last one in a worktree takes the worktree with it, without
asking, and with it any files Git ignores, such as notes in an ignored folder.
A worktree with uncommitted changes or new files stays on disk.
