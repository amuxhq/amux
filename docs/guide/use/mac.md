---
title: The Mac app
description: Start an agent on any of your devices, see what it is working through beside its chat, open its folder in your editor, and give a review or a terminal the whole window.
sidebar:
  order: 2
---

The Mac app shows your agents on every device: the list on the left, the open
chat beside it, and the tools for reviews, terminals and pages on the right
when you want them.

## Start an agent

Click **New agent** at the top of the list, or press ⌘N. Write the first
message and press **Return**: the page becomes the agent's chat.

The chip above the message says which folder the agent works in, and on which
device. Click it to choose another. It opens on the folders you've started
agents in lately, on every device; pick a device on the left to see all of
its folders. Type part of a name to find one, or a path to go straight there, or
click **Browse** to go through the device's folders. Dragging a
folder from Finder onto the page works too.

To attach something to a message, here or in a chat, paste it, drag it onto the
message box, or click the paperclip. Files work, and so does a picture dragged
from another app, such as one on a web page. Text you drag in lands where you
let go.

Beside the folder, choose where in it the agent works. **This Folder** is your
checkout itself. **New Worktree** gives the agent its own copy of the repository on
a new branch, so your checkout stays as it is; choose the branch or pull request
it starts from beside it. **New Sandbox** gives it
[a machine of its own](sandboxes.md), on this Mac, another computer of yours or in
the cloud. The first time, a card says what it still needs.

You can leave the page at any time. Your message waits in the list, marked
**Draft**, and is still there if you quit the app. Click it to carry on. If the
agent can't be started, the message comes back with the reason. If the
connection drops before its device answers, the chat stays open and says it isn't
known whether the agent started; if it did, the chat carries on by itself.

## The list of agents

An agent stands out in the list when it has something for you: it needs you (a
blue mark), or it finished and you haven't looked yet (a tick, or just a bright
name if it left something running, such as a dev server). Open its chat, on any
of your devices, and its row goes quiet everywhere. A chat left open in a
minimised window doesn't count as looked at. An agent you began a message
to and didn't send it shows a small scribble with a cursor after it, until you
send or clear the message.

Agents that are working are at the bottom under **Working**, a line each, since
there's nothing to do for them yet. Click the heading to fold them away. They
fold by themselves while a card needs the room. Point at any agent to see how
long it has been since it started or stopped.

## Go back to something you said

The small marks down the left edge of a chat are your messages, oldest at the
top. The brighter one is the message you're reading. Point at a mark to see
what you wrote and how the answer starts, and click it to go there, however far
back it is. In a long chat the marks show the part around where you are; scroll
over them to see the rest.

From the keyboard, ⌃⌘↑ goes to your previous message and ⌃⌘↓ to the next. Part
way through a long answer, ⌃⌘↑ first takes you to the question it answers.

The marks appear once you've sent three messages. In a chat on another device
that can't be reached, they still show, but a message this Mac doesn't have
yet has to wait until the device is back.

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
agents (⌃⌘S). A window too narrow for the list hides that as well: ⌃⌘S or ⌘F
then shows it in place of the conversation, until you pick an agent or press
Escape.

## Open in your editor

For an agent on this Mac, the icon at the top of the card opens the agent's
folder in your editor, as does ⌘O. The arrow beside it lists the editors you
have, and Finder. amux remembers the one you pick and uses it everywhere,
including for files you open from a chat. The same menu copies the branch's
name or the folder's path.

With none of those editors on this Mac, a file opens in the app you use for files
like it, or in the one you edit text in where that app would run the file.

## Tools

⌥⌘I shows and hides the tools beside the chat. Pick **Review**, **Files**,
**Terminal** or **Browser**; each opens in a tab, and every chat keeps its own.
Switch tabs or chats and come back, and a tab is as you left it, a comment
you were writing included. It stays until you close it (⌘W) or settle the agent.
With no tab showing, ⌘W closes the window, and your agents carry on.

To give them the whole window, click the expand button beside the tools button
(⇧⌥⌘I), and again to bring the chat back. If the agent needs you while the
chat is hidden, a mark appears beside its name; click it to see what it's
asking.

Code in Review, Files and terminals is one size: ⌘+ and ⌘− change it and ⌘0 puts
it back, also from the **View** menu. In a browser tab the same keys zoom the
page.

[Looking through files](files.md) and [Reviewing changes](reviews.md) cover the
first two.

## Sandboxes and secrets

Click the box on the bar at the left to open [Sandboxes](sandboxes.md). A Mac with
Apple silicon can run them itself: click **Set Up** beside **This Mac**. The same
page has your other computers, the providers in the cloud, each repository's setup
and shared files, and what sandboxes are signed in to.

Click the keyhole, or press ⌘5, to open [Secrets](secrets.md): keys your agents may
use once you allow it, without seeing them. When an agent asks for one, its card
in the chat asks for Touch ID or your password.

## Devices

Click the devices button on the rail at the left to see this Mac, the devices
you've paired and how this Mac reaches each one. Click a device for its
details: its coding tools and whether they're signed in, when you paired it, when
it was last connected, and its addresses. You can
[sign a tool in](../get-started/add-another-computer.md#sign-in-its-coding-tools)
on any of them from here, and update one that has a newer version out. A computer
that can run [sandboxes](sandboxes.md) and isn't set up for them offers
**Set Up** here too.

**Ready to pair** lists devices running amux that you haven't paired yet. A dot
on the devices button says a new one has turned up, and goes once you've
looked. If one isn't yours, click it and then **Ignore**; it moves to
**Ignored** at the foot of the list, where **Restore** brings it back.

To pair one, click **Pair**. Both devices show the same six-digit number; check
that it matches, click **They Match**, and confirm it on the other device too.
Leave **Also pair it with…** ticked and your other devices pair with it too,
as each is next on.

When another device asks to pair with this Mac, its number shows at the top of
the list, and a notification appears if amux isn't in front. Click it to see
the question. The notification comes with the app quit, too: amux opens without
a window to show it, and quits again if you don't click. The app asks to send
notifications once you've paired a phone or saved a secret; change it later in
**System Settings** > **Notifications**.

To pair a phone, click **+**, then **Show QR Code**, and scan it with the
phone. See
[Connect your phone](../get-started/connect-your-phone.md) and
[Add another device](../get-started/add-another-computer.md).

To add a server or another machine you reach with SSH, click **+**, then
**Add…** beside it under **Add over SSH**. amux installs itself there, pairs,
and signs the machine in. See
[Over SSH](../get-started/add-another-computer.md#over-ssh).

To unpair a device, click **Unpair** at the end of its page. It can no longer
reach this Mac, and this Mac can no longer reach it, until you pair them again.
For a lost phone, leave **Unpair it from … too** ticked so your other devices
forget it as well.
