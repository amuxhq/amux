---
title: Continue a chat
description: Carry on with a Claude Code, Codex or other agent's chat you started outside amux, here or from your phone.
sidebar:
  order: 5
---

Chats you had with Claude Code, Codex or another agent before amux, or
outside it, can carry on in amux. amux continues a **copy** of the chat:
the new agent starts with the whole conversation so far, and the original is
left exactly as it was, so you can still open it where you started it.

## While setting up

The **Repositories** step offers **Bring in your recent chats**, ticked. It
brings in your ten most recent chats from the last two weeks, from the
repositories you keep, as agents on your home screen. They're stopped, so
nothing runs until you write to one; when you do, the copy is made and the
agent carries on from there, on the device or from your phone.

## Any time later

When you start a new agent, amux offers the Claude Code and Codex chats it
found on that device, newest first:

- **In the terminal,** the bottom edge of the box ends in **Continue a
  chat…**. Press **Ctrl+S** then **c** and pick one. The edge then reads
  **continues “…”**.
- **In the Mac app,** choose **Continue a Chat…** under the box.
- **On your phone,** pick the chat under **Continue a chat** on the New Agent
  screen.

Picking a chat picks its agent and folder for you. The chat you continue
opens with a line saying where it came from, such as **Continued from Claude
Code**. Chats amux's own agents already have aren't offered.

From a shell, `amux new claude --continue` continues the newest chat you had
in the current folder, and `amux new <agent> --resume <session id>` a
particular one.

## What comes across

- **Claude Code:** your prompts and its replies. Tool calls and their output
  stay in the original.
- **Codex:** your prompts and its replies.
- **Other agents:** an agent that can copy its sessions carries the
  conversation across inside the agent, and amux marks where it began. Start
  it with `amux new <agent> --resume <session id>`; an agent that can't copy
  a session says so.

The agent has the whole conversation either way: what amux shows is a summary
of it, and the agent remembers the rest.
