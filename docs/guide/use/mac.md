---
title: The Mac app
description: See what an agent on your Mac is working through beside its chat, open its folder in your editor, and give a review or a terminal the whole window.
sidebar:
  order: 2
---

The Mac app shows your agents on every device: the list on the left, the open
chat beside it, and the tools for reviews, terminals and pages on the right
when you want them.

## The chat's card

A card at the top right of each chat says what's going on around it:

- **The branch** the agent works on and the branch it came from, then the files
  it has changed. Click the files to [review them](reviews.md). If another
  agent started this one, its name is here too; click it to go to its chat.
- **Tasks** is the agent's own list of steps, with the one it's on in bold.
- **Background** is what the agent left running, such as a dev server or a
  watch, and for how long. Point at a row and click **Stop** to end that one
  and leave the agent working. A tool server that failed shows in red; click it
  to read why. One that needs you to sign in is listed too.
- **Subagents** are the ones still going. One waiting for you comes first.
  Click a row to open its chat. They leave the list when they finish.
- **Tools** are the [terminals](terminals.md) and [pages](previews.md) you
  opened in this chat. Click one to go back to it.

A section shows only while it has something in it. Click a heading to fold the
section; it stays folded in every chat until you open it again, and a folded
section still shows a mark when something in it failed or needs you.

In a narrow window the conversation moves over to make room. When there isn't
enough for both, the card hides until you widen the window or hide the list of
agents (⌃⌘S).

## Open in your editor

For an agent on this Mac, the icon at the top of the card opens the agent's
folder in your editor, as does ⌘O. The arrow beside it lists the editors you
have, and Finder. amux remembers the one you pick and uses it everywhere,
including for files you open from a chat. The same menu copies the branch's
name or the folder's path.

## Tools

⌥⌘I shows and hides the tools beside the chat. Pick **Review**,
**Terminal** or **Browser**; each opens in a tab, and every chat keeps its own.

To give them the whole window, click the expand button beside the tools button
(⇧⌥⌘I), and again to bring the chat back. If the agent needs you while the
chat is hidden, a mark appears beside its name; click it to see what it's
asking.
