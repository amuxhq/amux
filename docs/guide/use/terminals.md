---
title: Terminals
description: Open a shell in an agent's workspace from your Mac or your phone, pick it up on another device, and send a command's output into the chat.
sidebar:
  order: 4
---

Run the tests, check the branch or start a dev server in the folder your
agent is working in, from whichever device you have in front of you. The
shell runs on the agent's device, so it has that device's tools and files,
and it's the same terminal wherever you open it.

You open terminals from the Mac and Windows apps and from your phone. The terminal app
doesn't open them: you're in a terminal already.

## Open a terminal

- **Mac:** show the tools (⌥⌘I) and pick **Terminal** to start one. Each has
  a tab of its own, beside Review and your pages; start another with ⌘T, or
  **+** and **Terminal**. ⌃` goes back to the last one. Terminals without a
  tab, such as one you opened on your phone, are listed under **Terminal**
  there and on the [chat's card](mac.md#the-chats-card); click one to open it.
- **iPhone and Android:** choose **Terminal** from the chat's menu. You get
  the one you used last, or a new one if there isn't one. Tap its name (the
  list button on Android) to switch to another or start a new one.

The terminal's menu (**⋯** on the Mac) also ends it and, on the Mac and
iPhone, renames it. Agents that share a workspace share its terminals.

A terminal keeps running when you leave it. Close its tab on the Mac while
it's waiting at its prompt and it ends; close it while a command runs and the
command keeps running, and the chat's card still lists it. ⌃D at the prompt, or
`exit`, ends it and closes its tab or page. When you delete the last agent
in a folder, amux ends that folder's terminals too.

## Use it on another device

Open the same terminal on your phone and it reflows to fit. When you leave,
it goes back to the Mac's size by itself. While another device has it, the
Mac shows **Sized for** and that device's name, with **Use This Window** to
take it back.

If the connection drops, the last screen stays, dimmed, until it's back. What
you type while it's dimmed isn't sent, then or later, and the terminal says so.

## Type on a phone

Every key goes straight to the shell, so its suggestions and completion work.
A row above the keyboard has the keys a phone lacks:

- **Tab** completes, and **→** accepts the grey suggestion.
- **↑** brings back the last command.
- **^C** stops what's running.
- **Ctrl** applies to the next key; double-tap to lock it.

In a program that fills the screen, like the pager `git log` opens, the row
has **q**, **Space** and the arrows instead.

Tap anywhere in the command you're typing to put the cursor there. Pinch to
change the text size, and drag to scroll.

On a computer, Tab goes to the shell. Press **Control-Tab** to move to the
buttons around the terminal, and Control-Shift-Tab to move back.

## Copy and paste on a phone

- **Paste:** with the keyboard up, tap at the cursor or in the empty space
  after it, and tap **Paste**. You can also hold your finger anywhere on the
  terminal, or choose **Paste** from its **⋯** menu, which is how to paste
  into a program that fills the screen.
- **Copy some of it:** hold your finger on a word, drag the handles to take
  more, and tap **Copy**. A line the screen's edge wrapped is copied as one.
- **Copy what a command printed:** tap the mark beside the command and choose
  **Copy Output** or **Copy Command**. You get all of it, however long.

amux asks before it pastes several lines at a program that would run each one
as it arrives.

## Change the text size

On the Mac, press ⌘+ or ⌘- in a terminal, and ⌘0 for the usual size: these are
**Larger Code** and **Smaller Code** in the View menu. On a phone, pinch. The size applies to every terminal on that device, and to the
code in [Files](files.md) and [Review](reviews.md). It is remembered; your
other devices keep their own.

## Send output to your agent

Each command has a small mark beside it, red if it failed. Right-click the
command on the Mac, or tap its mark on a phone, and choose **Send to
Chat**. Its output goes into the message box as an attachment, with the
command and how it ended; add what you want to say and send. Nothing goes to
the agent until you do.

You can send a selection the same way, or the whole screen.

## Open what a command prints

⌘-click a web address or a file's path on the Mac, or tap it on a phone.

- **An address on `localhost`** opens the page from the agent's device, in a
  [preview](previews.md). Start a dev server in the terminal, then follow the
  address it prints.
- **A file** opens in amux, at the line the path names.

## Hear when a command finishes

With [notifications](iphone.md#notifications) on, a command that runs for 30
seconds or more and finishes while you don't have the terminal open sends
your phone a notification saying how it ended.

## Shells

Marks, Send to Chat for a single command and notifications need amux to know
where each command starts. That works by itself in zsh, fish, PowerShell and
bash 4.4 or later. The bash that comes with macOS is older: terminals work in
it, without those. PowerShell also goes without them on a Windows PC that is
set to run only signed scripts, or where your company allows none.
