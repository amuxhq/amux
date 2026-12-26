---
title: Agents working together
description: Let your agents message each other and start subagents of their own, with the model, permission and worktree each task needs, on any of your devices.
sidebar:
  order: 5
---

Every agent amux runs, Claude or Codex, can see the rest of your fleet and work
with it. An agent can message another agent, start subagents of its own on any of
your paired devices, and hear back when they're done. You don't set anything
up. Ask for it in plain words.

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
  needs, in its own worktree if it asks for one.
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
the agent that started it; that agent's chat shows its family above the
messages, and you open a subagent from there. A subagent is an ordinary agent
in every other way. You can open its chat, read what it's doing, and message it
yourself.

When a subagent needs you, for example to approve a command, it asks in its own
chat, and the agent that started it moves to **Needs you** with the question
on its row.

A subagent does one job. When it finishes its task and has nothing left to do,
it exits, and its last message goes back to the agent that started it, which
carries on from there. If that agent sends it more work later, the subagent
starts again where it left off, with everything it knew. Only the agent that
started a subagent can wake it this way, though you can always resume it
yourself.

To start a subagent on another device, the agent needs a folder on that
device. If it doesn't know one, it asks you.

A subagent never gets more permission than the agent that started it. An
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

## Settling and deleting

Settling or deleting an agent does the same to its subagents, and to their
subagents in turn, on every device. A subagent on a device that's offline
follows as soon as that device is back.

An hour after you settle the last agent in a worktree amux made, amux removes
the worktree to give you the disk space back. The chats stay, and so does the
branch if it has commits of its own. Write to one of the agents and the
worktree comes back where it was, on the same branch. Only what gets made
again, such as build output and installed packages, is lost. A worktree stays
while anything in it is changed or untracked, while it has files Git ignores
that are nowhere else, such as notes or an edited `.env`, or while a terminal
is open in it. Unsettling an agent within the hour keeps it too.

If the worktree can't come back, the agent says why. Usually its branch is
checked out somewhere else: switch that folder to another branch and write
to the agent again.

Deleting the last agent in a worktree amux made removes the worktree too.
Before you confirm, the terminal and the iPhone and Mac apps ask the agent's
device what the delete takes with it, and say they're checking until it
answers. When the worktree goes, they say so, with how many files have
uncommitted changes and what becomes of its branch: it keeps its commits,
or, when it has none that another branch doesn't hold, it goes too, so a
branch you've merged elsewhere goes. Confirming discards the changes they
named. If the device can't be asked, they say so, and a worktree with
changes stays. A worktree whose changes weren't shown to you stays on disk,
no longer amux's, and so does one you delete from an older app or with
`amux rm` without `--discard-changes`. A worktree that other agents still
use stays until the last of them goes; its subagents count as going with it.
