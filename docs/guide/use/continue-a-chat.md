---
title: Continue a chat
description: Bring in your recent Claude Code and Codex chats when you set up, or continue one from a shell.
sidebar:
  order: 5
---

Chats you had with Claude Code, Codex or another agent before amux, or
outside it, can carry on in amux. amux continues a **copy**: the original is
left exactly as it was, so you can still open it where you started it.

## While setting up

The **Repositories** step offers to bring in your recent chats, ticked: the
Claude Code and Codex chats from the last two weeks in the repositories you
keep, up to the ten most recent. They join your other agents, in order of when
you last used them, on every device. Open one to read it. Nothing runs until
you write to it; when you do, the agent carries on from there, on this device
or from your phone.

## Any time later

From a shell on the device that has the chat:

- `amux new claude --continue` continues the newest chat you had in the
  current folder.
- `amux new claude --resume <session id>` continues a particular one.

`amux new codex` takes both too, and any other agent that can copy its
sessions takes `--resume`. The agent starts at once, and from then on it's an
agent like any other, on every device.

## What comes across

- **Claude Code:** your prompts and its replies. Tool calls and their output
  stay in the original.
- **Codex:** your prompts and its replies.
- **Other agents:** an agent that can copy its sessions carries the
  conversation across inside the agent, so amux shows an empty chat that the
  agent remembers. One that can't copy a session says so.

The agent has the whole conversation either way: what amux shows is a summary
of it, and the agent remembers the rest.
