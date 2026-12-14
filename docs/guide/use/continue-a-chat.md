---
title: Continue a chat
description: Bring in your recent chats when you set up, or continue one from a shell.
sidebar:
  order: 5
---

Chats you had with Claude Code, Codex, Antigravity or OpenCode before amux, or
outside it, can carry on in amux. amux continues a **copy**: the original is
left exactly as it was, so you can still open it where you started it. What
you do there afterwards doesn't come into amux.

## While setting up

The **Repositories** step offers to bring in your recent chats, ticked: those
from the last 30 days in the repositories you keep, up to the ten most recent,
whichever agent they were with. They join your other agents, in order of when
you last used them, on every device. Open one to read it. Each agent sleeps
until you write to it, then carries on from there, on this device or from your
phone.

An agent you aren't signed in to is left out. OpenCode lists one folder's chats
at a time, so amux asks it about the repositories you keep and the folders your
other agents worked in.

## Any time later

From a shell on the device that has the chat:

- `amux new claude --continue` continues the newest chat you had in the
  current folder.
- `amux new claude --resume <session id>` continues a particular one.

`amux new codex`, `amux new antigravity` and `amux new opencode` take both
too, as does any agent you've added that can copy a session and load it. The
agent starts at once, and from then on it's an agent like any other, on every
device. You can write to it while the chat is still loading; your message goes
below it.

Grok can't copy a session, so amux can't continue its chats.

## What comes across

- **Codex, Antigravity and OpenCode:** the whole chat, with the commands and
  edits each turn made.
- **Claude Code:** your prompts and its replies. Tool calls and their output
  stay in the original.

The agent remembers the whole conversation either way.
