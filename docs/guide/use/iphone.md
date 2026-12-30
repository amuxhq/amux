---
title: iPhone app
description: Start agents, answer them, review their work and keep an eye on every device from your iPhone.
sidebar:
  order: 2
---

The amux iPhone app is your fleet in your pocket. It shows every agent on every
device you've paired. You can start new agents from it, answer their
questions, review what they changed and keep the conversation going. Your
agents run on your computers or in [sandboxes](sandboxes.md), never on the phone,
so they keep working when you put it away.

The app is free on the [App Store](https://apps.apple.com/us/app/amux/id6760197635)
and needs iOS 26. You don't need an account to use it.

To pair it with a device, see
[Connect your phone](../get-started/connect-your-phone.md). With no computer to
pair, choose **Use the Cloud Instead** on the first screen and
[start with only a phone](sandboxes.md#with-only-a-phone).

## Agents

The Agents tab lists your agents: the ones you pinned, then the
ones that need you, then the rest. **Settled**, at the top, holds the ones
you're done with. Each agent goes by the name you gave it or, if you left the
optional Name field empty when you started it, the title Claude or Codex gives
the conversation. The line under it says what the agent is doing or what it's
waiting for. A settled agent keeps the last thing it said, unless it failed,
when the line says why. Pull down for search, by name, title, folder or device.

An agent stands out when it has something for you: it needs you (a blue
mark), or it finished and you haven't looked yet (a tick, or just a bright
name if it left something running, such as a dev server). Open its chat, on
any of your devices, and its row goes quiet everywhere. An agent you began a
message to and didn't send it shows a small scribble with a cursor after it,
until you send or clear the message.

Agents that are working are at the end of the list under **Working**, a line
each, since there's nothing to do for them yet.

Tap your picture at the top left to switch accounts, or to open **Settings** or
[**Usage**](usage.md), which shows how much of your Claude, Codex or
Antigravity limits is left. [**Sandboxes**](#sandboxes) and
[**Secrets**](#secrets) are there too.

Cards above the list offer things to do, such as turning on notifications, or
say something is wrong, such as a device being out of reach. Tap **✕** to put
one away. An offer you put away stays away (notifications are still in
Settings); a notice stays away until the problem clears, and comes back if it
returns.

Swipe a row right to pin it, or left to settle it: it stops if it's running,
and asks first if that would cut work short. A settled agent can be un-settled
or deleted the same way, and sending it a message starts it again. An agent
that can't reopen its conversation is the exception: settling it ends the
conversation for good, so amux asks first, and a settled one takes no more
messages (see [Other agents](other-agents.md)).

Tap **+** at the bottom right to start an agent. Pick the device and the folder (your repositories
come first, then folders your agents used lately, then ones you used with Claude
Code or Codex). Type part of a name to find one or a path to go straight there,
or tap **Browse** to go through the device's folders. Touch and hold a folder
to keep it among that device's repositories, or to take it out of them or of the
recent ones; it comes back there the next time an agent starts in it. Then pick the
agent, its model, effort and permission. **Runs In** says where in the folder
it works: **This Folder** is your checkout itself, and **New Worktree** gives the
agent its own copy of the repository, so it can work without touching your
checkout. **Start From** picks the branch or pull request a new worktree starts
from. **New Sandbox** gives the agent
[a machine of its own](#sandboxes), and you pick a repository instead of a
folder. The device says which agents are signed in there,
and the app offers to sign in one that isn't. The agent's
chat opens as soon as you start it, with the keyboard up for your first message.

## Chats

Tap an agent to open its chat.

- **Sending:** type a message, or tap the microphone to dictate one, and send
  it. While the agent is working, your message waits in a queue and goes in
  when the turn ends. You can send a queued message right away instead.
- **Interrupting:** while the agent works, the send button becomes a stop
  button that interrupts the turn. The agent stays ready for your next
  message.
- **Attachments:** tap **+** beside the message box to add a photo or a file.
  It goes in where the cursor is, as a chip you can remove with its cross, and
  stays in that place when the message is sent; undo takes it out again. A long
  paste becomes one chip. In the chat, pictures show where they were put, and
  so do videos, with a play button on them. A long paste shows its first lines
  with **Show all** to read the rest. Tapping an image or a file opens it, and
  tapping a video plays it.
- **Files:** when the agent names a file, such as `src/main.rs:12`, it has a
  dotted underline: tap it to read the file, on the line the agent named. The
  file's name in a step that read or changed it opens it too. To look through
  the rest, tap **Files** in the **Overview**.
  [Looking through files](files.md) covers searching, adding lines to your
  message and changing the text size.
- **Agent settings:** the model chip under the message box changes the
  agent's model, effort, permission or mode, wherever that agent allows it.
  The newest version of each model is listed first; older versions the agent
  still offers are under **Older models**. Every agent also offers **Yolo**,
  which runs it without asking for permission, and the permission you pick is
  remembered for later agents of that kind. Planning is a mode, beside the
  permission: for Claude and Antigravity, picking a permission while the agent
  plans stops planning, and switching planning off goes back to the permission
  it planned under. If a change doesn't go
  through, the app says why above the message box, and a message you sent right
  after it comes back there instead of going to the old model.
- **Code:** code blocks in the agent's replies are coloured as an editor
  colours them when they're in a common language: Rust, Swift, TypeScript,
  JavaScript, Python, Go, C, C++, Java, Kotlin, shell, HTML, CSS, JSON,
  YAML, TOML and Markdown. Code in any other language shows in one colour.
- **Finished turns:** each finished turn folds to your message, any messages
  you sent while it worked, one line saying how it went and the agent's last
  reply. The line reads **Worked for 1m 31s**, **Stopped after 40s** with
  **Stopped** under a reply you cut off, **Failed after 3s** in red with why
  under the reply, or **Ended after 3m** when the agent's program exited. Tap the line to open the turn: what the
  agent said along the way, messages other agents sent it and the steps it took
  appear under the line, which stays where you tapped it. Tap it again to fold it. A line without an arrow
  has nothing more to show. A turn that finishes
  while you're scrolled up reading stays open, so nothing folds away under
  you. A turn from a device
  that's out of reach can't be opened until the device is back, and its line
  says so. A long turn still running shows its newest steps under
  **Earlier work**; tap that to see the rest of what it did.
- **Steps:** the agent's tool steps fold into one line, such as **Read 4 files,
  ran 3 commands**; tap it to see each step, and tap a step to see how it
  ended: the last lines of a command's output, or an edit's diff. When Claude
  says what a command is for, the step reads as Claude's words with the
  command faint underneath. What the agent is doing shows in one place: the
  step running now has a pulsing dot and its time counting up, and between
  steps the dot stays on the last one. Thinking says so on its own line, with
  the dot. When the agent is doing something no step shows, such as
  compacting, a line with the same dot at the end of the chat says so. Work left running in the background is
  counted there too, such as **1 background job running**, and when it
  finishes the agent usually starts a turn of its own to report on it.
- **Reading back:** scroll up and an arrow above the message box takes you back
  to the newest message. It says **New activity** once something has arrived.
- **Overview:** a card of what's going on around the chat: the branch the agent
  works on, how much it has changed (tap to review it), its task list, what it
  left running in the background (which you can stop), its subagents (tap one to
  open its chat), tool servers that failed, and the terminals open in its folder.
  While something is under way, a small tab at the right edge says what, such as
  **3 of 7 tasks**, then shrinks to a handle. Drag the tab to pull the card in, or
  tap it. The tab turns blue when a subagent needs you. When there's no tab, swipe
  in from the right edge of the screen, tap the agent's name, or choose
  **Overview** in the **…** menu. Swipe the card to the right, or tap the chat
  behind it, to put it away. Press and hold the branch to copy its name or its
  folder's path.
- **Selecting text:** press and hold the agent's words, or your own, to
  select them in place. When you lift your finger, the menu offers
  **Reply**, which quotes the selection into the message box, and **Copy
  Message**, which copies the whole message as Markdown, beside the usual
  **Copy**. A selection stays within one paragraph run, code block or table.
  To copy a whole code block, tap the copy button in its top corner.
- **Stopped agents:** an agent that stopped or was suspended keeps its
  usual message box. Sending a message starts it again where it left off.
  Why it stopped, if it failed, stays in the chat.
- **Subagents:** when Claude or Codex hands work to helpers of its own, the
  chat folds them into one line, such as **4 subagents** with how many are
  running, waiting on you or done. Tap it to list them, and tap one to open
  its chat. A helper's chat has no message box, since only the agent that
  started it can talk to it, but it has **Stop** while it runs, which asks
  first. The
  Agents list shows only the agent that started them. See
  [Agents working together](agents-working-together.md#claudes-and-codexs-own-subagents).

If you lose the connection, the chat says so (for example
`Reconnecting · your draft is kept`) and holds on to what you typed until it
can send it.

## Answering

A dot on the Agents tab says an agent needs you. Its question appears as a card
at the bottom of the chat. A permission shows the command or the diff, its code
coloured as in the chat, with choices worded as what will happen, such as
**Allow once** or **Always allow**. A plan offers to start building or to send
it back with a note. Questions come one at a time, and you can always reply in
your own words instead.

## Terminals

Choose **Terminal** from a chat's menu to open a shell in the folder that
agent works in. [Terminals](terminals.md) covers switching them on, the keys
above the keyboard, and sending a command's output into the chat.

## Sandboxes

An agent in a [sandbox](sandboxes.md) has a Linux machine of its own, on one of your
computers or in the cloud. In the cloud it keeps running when your computers are
off.

- **Start one:** in New Agent, tap **Runs In** and choose where under **New
  Sandbox**. Pick the repository, one of yours on GitHub or any other you type, and
  what to start from, and tap **Start in a New
  Sandbox**. Its chat opens for your first message. If something is missing, such
  as a sign-in, the page has the button for it.
- **Set up:** open **Sandboxes** from your picture. You can turn them on for a
  computer you've paired, connect a provider, and sign in to Claude, Codex or
  GitHub in the phone's browser.
- **Change what they get:** the files you share, your instructions and your skills
  can all be edited here. To share a file for the first time, use the computer
  that has it.

A message to a sandbox that's asleep goes once it's awake. You can lock the phone
meanwhile: amux keeps running for up to 25 seconds, which is usually enough.

## Secrets

When an agent needs a key, its card in the chat says what for. Allow it, and prove
it's you with Face ID, Touch ID or your passcode. The agent never sees the key.
**Secrets**, from your picture, has the ones you saved. See [Secrets](secrets.md).

## Reviewing changes

Open an agent's changes from its chat: the changes count at the top, the
changes in its **Overview**, or the review chip in the message box.
[Reviewing changes](reviews.md) explains how comments, rounds and **Since your
last review** work. On the phone:

- **Reading:** the review holds still while you read. If the agent changes
  code meanwhile, the page says so and **Refresh** brings it up to date;
  pulling the page down does the same. The file you're in stays at the top with
  the function you're reading; tap its name to fold it. The switch at the top
  changes between **Since your last review** and **All changes**.
- **Getting around:** the list button at the top is a map of the change, with
  the functions each file touches and a search. Tap one to go there.
- **Showing more:** between changes, tap **Whole Function**, or an arrow for
  twenty more lines. A file's menu opens it whole in [Files](files.md).
- **Keeping track:** mark a file read to fold it and move to the next.
- **Text size:** pinch. Files and terminals follow.
- **Commenting:** tap a line to select it, and tap another line in the same
  file to stretch the selection to it. Or hold a line for a moment and drag,
  the way you select text: hold your finger near the top or bottom of the
  screen and the page scrolls to take the selection further. A quick swipe
  still scrolls. Then tap **Comment** at the bottom. To comment on a whole
  file, hold its name and choose **Comment on the File**.
- **Changing a comment:** tap it to change its words or delete it.
- **Sending:** while you have drafts, the message box shows a
  **Review · 3 comments** chip, and whatever you send next carries them, with
  your message as the summary; you can send the chip alone. **Write Message**
  at the bottom of the review takes you there, and going back returns to the
  review. Tap the chip's **✕** to discard the drafts instead.
- **Starting over:** the **…** menu discards your drafts, or deletes the
  whole review so the next look is a first look. Both ask first.

A review you sent shows in the chat as a chip. Tap it to see that round
again ([Look back at a round](reviews.md#look-back-at-a-round)).

## Devices

The Devices tab lists your paired devices, and says how the phone reaches each
one, as in **macOS · Local**:

- **Local**: the phone and the device are on the same network, with nothing
  in between.
- **Direct**: nothing is in between, but they're on different networks and
  reach each other without the relay: over Tailscale, or straight through both
  networks' routers.
- **Relayed**: they're apart, and amux's relay connects them. Pro relays
  connections when your phone and device aren't on the same network; see
  [Pro](https://amux.sh/docs/account/plans-and-billing/).
- **Away**: the device is only reachable through the relay, and your account
  is on the free plan. The app says **Relayed connections need Pro**.
- **Offline**: nothing reaches the device right now. Its agents stay in your
  list as they last were, and catch up when it's back.

**Ready to pair**, below them, lists devices running amux that you haven't
paired yet: ones on your network, ones signed in to your account, and ones a
device you've paired can see. A dot on the Devices tab says a new one has
turned up, and goes once you've looked. Tap **Pair** to pair one and compare
the number both devices show; leave **Also pair it with…** on and your other
computers pair with it too. Or swipe it left to ignore it if it isn't yours. Ignored devices stay at the bottom of the
list under **Ignored**, where **Restore** brings one back.

Tap a device to see its details, including when you paired it, when your phone
last reached it and the fingerprint of its key. **Unpair This Device** stops it reaching
your phone, and your phone reaching it, until you pair again;
**Unpair Everywhere** has your other devices forget it too. If a device
unpairs your phone, its page offers **Pair Again**.

The first time the app looks for devices, iOS asks for permission to use
your local network. If you said no, turn it back on in the iPhone's
**Settings** app, under **Privacy & Security** → **Local Network**.

## Accounts

Tap the account picture at the top left of the Agents list to switch account,
add another account, or open Settings. Each account keeps its own paired
devices and agents. **Remove from This Phone** takes an account off the phone
and leaves it on amux.sh. Adding it back means pairing its devices again.

If one of your devices is already signed in, the phone offers to sign in as
the same account when you pair, so there's no need to go through the browser
again. [Your account](https://amux.sh/docs/account/your-account/) covers
signing in and the rest.

## Notifications

With [Pro](https://amux.sh/docs/account/plans-and-billing/), the app notifies
you when an agent needs you, wherever you are and whether or not the app is
open. Turn them on from the card on the agent list (or tap its **✕** if you'd rather not) or from **Notifications** in
**Settings**. Your phone and the device your agents run on have to be signed in to the same
account.

A notification names the agent and says what it needs:

- It wants to do something: "Wants to run deploy --prod", or to edit a file or
  use a tool, and how many more requests are waiting.
- It has a question, or a plan for you to decide.
- It can't continue: it reached a usage limit, with the time it resets, it needs
  signing in on its device, or its turn failed.
- It stopped unexpectedly.
- Its [sandbox](sandboxes.md#when-something-goes-wrong) can't start until you do
  something: "boat needs you to reconnect it".
- It wants to use a [key of yours](secrets.md), or proposes how new sandboxes of a
  repository start.

It also tells you when a long command you left running in one of your
[terminals](terminals.md#hear-when-a-command-finishes) finishes.

Tap one to open the chat. You won't get one for the chat you're reading.

The device an agent runs on encrypts each notification for your phone before it leaves, so
neither amux.sh nor Apple can read it. If your phone can't decrypt one, as just
after a restart until you first unlock it, it says only "An agent needs you",
and a tap opens your agents.

Signing out, or the account leaving Pro, stops that account's notifications. To
turn them all off, use the phone's own **Settings**.

## Settings and help

Settings holds your accounts and subscription, this phone's name and
fingerprint, **Share Usage** and **Send Automatic Reports**
([What amux sends](../understand/what-amux-sends.md)), and **Help**.

If something looks wrong, take a screenshot. The app offers to report it: you
can draw boxes around anything that's wrong, add a note, and send it. Help also
has **Report a Problem** and **Export Diagnostics**, which saves the same report
to share yourself. You don't need an account to send a report. See
[Troubleshooting](troubleshooting.md).
