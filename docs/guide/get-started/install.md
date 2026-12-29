---
title: Install
description: Install amux on your Mac, Windows PC or Linux machine, then let its first run set it up and pair your phone.
sidebar:
  order: 1
---

amux runs your Claude Code and Codex agents on your own devices, keeps them
running, and lets you follow and answer them from a desktop app, a terminal or
your phone. Install it on every device you want agents to work on.

## Before you start

- A Mac with Apple silicon, a PC with Windows 10 or 11, or Linux on x86-64.
- Claude Code or Codex, installed and signed in on that machine. amux runs
  the agents you already use, on your own subscription to them.

You don't need an amux account. Everything on this page works without one.

## Install the desktop app

On a Mac or a Windows PC the app is the quickest way in. It installs amux itself
too, and walks you through setting up.

**On a Mac:** [download amux for Mac](https://amux.sh/releases/Amux.dmg), open the
disk image and drag amux to Applications.

**On Windows:** [download amux for Windows](https://amux.sh/releases/Amux.exe) and
open it. It installs itself for you alone, with no administrator needed, and adds
itself to the Start menu. It runs on Intel, AMD and Arm PCs.

amux isn't signed for Windows yet, so Windows warns about the download:

1. Your browser may say it isn't commonly downloaded. In Edge, open the **…** menu
   beside the download and choose **Keep**, then the arrow beside **Delete** and
   **Keep anyway**.
2. If you see **Windows protected your PC** when you open it, choose **More
   info**, then **Run anyway**.

It asks only for the download: the installed app opens without a warning. On a PC
with Smart App Control turned on, Windows may block amux outright until it is
signed.

[The Mac app](../use/mac.md) and [the Windows app](../use/windows.md) say what each
can do.

## Install from a terminal

**On a Mac or Linux:**

```sh
curl -fsSL https://amux.sh/install | sh
```

The script downloads the current release, checks it against the release's
signed checksum, installs it as `~/.amux/bin/amux`, and adds that folder to
your `PATH`. Open a new terminal afterwards, or run the line it prints, so
your shell finds `amux`.

**On Windows, in PowerShell** (no administrator needed):

```powershell
irm https://amux.sh/install | iex
```

The script installs `amux.exe` in `%USERPROFILE%\.amux\bin`, beside
`amux-launch.exe`, the small program that starts amux when you sign in, and
adds that folder to your user `Path`. Open a new terminal afterwards so it
finds `amux`. If amux was already running, the script stops it first, and
tells you to run `amux server start` to start the new version. Windows on
Arm gets the x64 build, which Windows runs for you.

Windows may warn about this one too the first time it runs, as it does about
the app.

### Let devices nearby reach a Windows PC

Windows' firewall keeps your phone and your other computers on the same
network from reaching amux until it has a rule for it. Add one once: in the
Windows app, press **Allow…** beside **Let nearby devices reach this PC**, as
you connect your phone or in **Devices**. In a terminal:

```powershell
amux setup firewall
```

Windows asks for an administrator's approval, then the rule lasts across
updates. Without it, your PC still reaches your other devices, because it
dials them, but they can't dial it, and your phone doesn't find it nearby.
[Troubleshooting](../use/troubleshooting.md#devices-nearby-cant-reach-a-windows-device)
has more.

## Set it up

The desktop app takes you through this when you first open it. In a terminal,
run:

```sh
amux
```

The first time, amux starts itself in the background and walks you through
setting up, one screen at a time. Every screen can wait: **Esc** skips it for
now, and whatever you skip stays on the home screen as **Finish setting up**
until you do it or dismiss it.

1. **Welcome to amux.** This device's name, which your phone will show
   (**r** renames it), and whether Claude Code and Codex are installed and
   signed in here. If neither is, install and sign in to one; the list
   updates by itself. Here too: whether to send a report automatically when
   something goes wrong (off unless you turn it on), and a line saying amux
   counts how it's used, which you can turn off in Settings. Neither ever
   includes your chats, code or file names. See
   [What amux sends](../understand/what-amux-sends.md).
2. **Connect your phone.** A QR code that pairs your iPhone or Android phone
   with this device. Scan it with your phone's camera; if you don't have the
   app yet, it takes you to the App Store or Google Play. With the app
   already open on the same Wi-Fi, tap **Pair** there instead and check that
   both show the same number. If your phone can't find this device, amux says
   why that usually happens and offers to pair through your amux account
   instead, from any network, which needs
   [Pro](https://amux.sh/docs/account/plans-and-billing/). See
   [Connect your phone](connect-your-phone.md).
3. **Paired.** **Start amux when you log in**, and keep the device awake
   while it's plugged in (on battery it stays awake only while an agent
   works). Both are ticked; **Space** changes one and **Enter** applies them.
   This is what lets your phone reach the device whenever you need it.
4. **Your account.** Optional. On the same network your phone connects
   without one. Signing in to amux lets it connect from anywhere else too,
   through amux's relay, which is part of
   [Pro](https://amux.sh/docs/account/plans-and-billing/). The relay can't
   read your chats or code.
5. **Repositories.** The folders your agents worked in lately, ticked. New
   agents offer these first. **+ Add a repository…** adds another; **Enter**
   finishes. Below them, ticked, is an offer to bring in your most recent
   chats from the repositories ticked, up to ten, whichever agent they were
   with, so you can carry on with them here or from your phone. See
   [Continue a chat](../use/continue-a-chat.md).

Over SSH your phone may well be on another network, so the account step comes
before connecting your phone. It's still optional: skip it, and a phone on
that machine's own network pairs with the code.

Setting up then lands on the home screen, which suggests trying it from your
phone: tap **+** in the app and pick a repository. The agent runs on this
device, and amux selects it here, saying which phone started it.

That's it. Next, [start your first agent](first-agent.md).

### On Windows without the app

The terminal app isn't available on Windows, so `amux` doesn't walk you
through setting up there. Use the [Windows app](../use/windows.md), or do the
same from PowerShell: start amux, have it start when you sign in, and pair your
phone.

```powershell
amux server start
amux config set start_at_login true
amux pair
```

`amux pair` shows a QR code to scan with your phone's camera, and answers a
phone or computer that asks to pair. To reach the PC
through the relay when you're away, sign in with `amux login`. To choose
the folders new agents offer, see
[Running amux on a server](../use/server.md#set-it-up).

## Leaving and coming back

Press **q** to leave the terminal app. Your agents keep running, and so does
amux, in the background. Run `amux` again at any time to pick up where you
left off.

To change any of the setup choices later, press **,** on the home screen for
Settings. `amux status` shows whether amux is
running, which version, whether it starts at login, which account each
profile is signed in to and, on Windows, whether the firewall lets devices
nearby reach it.

amux keeps itself up to date. See [Updates and channels](../use/updates.md).

## Uninstalling

To remove only the Windows app, open **Settings** > **Apps** > **Installed apps**.
amux and its agents stay unless you tick the box in the question. To remove the
Mac app, drag it to the Trash. To remove amux itself:

```sh
amux uninstall
```

This stops the agents running on this device (it asks first), removes the
login item, stops amux, deletes what the install put in `~/.amux/bin` (and
the old builds updates kept there), and takes that folder off your `PATH`.
Your agents' history stays, in case you install again; add `--delete-data`
to remove that too. If this device has
[sandboxes](../use/sandboxes.md#use-your-own-computer), that deletes them as well:
it first says how many there are, and which have work that isn't pushed.

On Windows a program can't be deleted while it runs, and `amux uninstall`
is one, so it leaves itself behind as `amux.exe.old.1` (or the next free
number) and says so. Delete that file once the command has finished. If amux
had stopped unexpectedly and was about to start again, `amux-launch.exe` may
be left the same way, until it notices amux is gone and exits.
