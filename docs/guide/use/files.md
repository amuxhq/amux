---
title: Looking through files
description: Browse, search and read the files on any of your devices, from the terminal, the Mac or your phone, and point an agent at the lines you mean.
sidebar:
  order: 4
---

Look through the files an agent is working on, or any others on your devices,
without leaving amux or opening an editor. You can read them, search them and
put a reference to one in a message. Changing them is your agent's job: Files
never writes anything.

It works the same for a file on the device in front of you and one at home,
as long as that device is on and reachable.

## Open Files

- **From a chat**, to start where the agent works. In the terminal, press
  Ctrl+A then `f`. On the Mac, pick **Files** in the tools (⌥⌘I). On a phone,
  tap **Files** on the chat's card.
- **From a file the agent names**, such as `src/main.rs:12`: click or tap it,
  and it opens on that line.
- **From a device's page** on the Mac and your phone, with **Browse Files**, to
  start in your home folder there. **New Agent Here** starts an agent in the
  folder you're looking at.

Folders that hold nothing but another folder are joined into one line. Files the agent
changed say how many lines were added and removed, a dot marks a folder
with changes somewhere inside, and anything Git ignores is faint.

## Search

One field finds both files and text:

- **Files**, as you type. A few letters of the name are enough: `fpick` finds
  `FolderPicker.swift`. Type a folder first to narrow it, as in
  `setup/fold`.
- **Text**, once you pause after three letters or more: every line holding it,
  under its file. It looks for exactly what you typed, in capitals or not.

Before you type anything, it offers the files the agent changed and the ones
you opened lately. Search covers the files Git knows about and new ones, but
not those Git ignores. In a folder that isn't a repository, it only narrows the
names you can see.

## Read a file

The file's path stays at the top, with the function you're reading. A bar
beside the line numbers marks each line the agent changed; the file's counts
(`+42 −7`) open those changes in the [review](reviews.md).

A Markdown file opens as a page, and you can switch to its source. Pictures are
drawn. A text file over 8 MB is cut there; on the Mac you can save the whole
file.

Nothing moves while you're reading. If the agent may have changed the file
since, **Refresh** reads it as it is now.

### Find words in a file on the Mac

With a file in a tab of its own, press ⌘F to search it, then ⌘G for the next
match and ⇧⌘G for the one before. In the **Files** tab ⌘F searches the folders,
so use the magnifying glass above the file. To search for something you can see,
select it and press ⌘E, which works in a [review](reviews.md) too. ⌘J goes back
to what you selected.

### Change the size of code

Code is drawn at one size in Files, reviews and
[terminals](terminals.md), kept for each of your devices. On the Mac, press ⌘+
and ⌘−, or ⌘0 to go back; they're in the **View** menu too. On a phone, pinch.
The terminal app uses your terminal's own size.

## Point an agent at some code

Select a line or several, or just have the file open, and choose **Add to
Message**. A reference such as `src/setup.rs:120-134` goes into the message
you're writing, and you're back in the message box to say what you want. The
agent reads the file itself, as it is when it gets your message.

To comment on something the agent *changed*, do it in the
[review](reviews.md#comment) instead: the comment keeps the code it's on.

## When a file can't be read

- **The device is offline.** What you already opened is still there to read,
  and the rest waits until it's back.
- **amux can't read the folder.** Files shows you what your own account on that device can
  read, and nothing more.
- **macOS is asking.** The first time amux looks in Desktop, Documents,
  Downloads or another disk on a Mac, macOS asks for permission on that Mac's
  own screen. Files says so, and **Refresh** tries again once you've allowed it.
