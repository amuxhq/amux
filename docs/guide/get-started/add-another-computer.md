---
title: Add another device
description: Pair your devices so each one sees and runs the other's agents, on the same network, by address, over SSH, through amux's relay, or over Tailscale.
sidebar:
  order: 4
---

Pair two devices and each one sees the other's agents, opens their chats,
and starts new agents there. A desktop and a laptop, a home machine and a
server: once they're paired, you work with the agents on both from either.

[Install amux](install.md) on the new device, then pair the two. For a server
or another machine you reach with SSH, amux [does both](#over-ssh) from here.
Pairing is a one-time step, and a paired device can run agents on the
other as you, so pair only devices you control.

You only do this once for a new device. The question that pairs it also offers
to pair it with your phone and your other devices, **Also pair it with iPhone
and winvm**, and each of them does when it's next on. Untick it to pair the two
alone. On the command line, add `--alone`.

## On the same network

With amux open on both devices, each lists the other under **Ready to pair**:
in the Mac app's **Devices**, or in the terminal app, where **h** opens the
devices. On either one, press **Pair** (**Enter** in the terminal).

Both devices then show the same six-digit number. Check that it matches, and
say so on each: **They Match** in the app, **y** in the terminal. That's it. If
amux isn't open on the other Mac, a notification there says who is asking.

From the command line, `amux devices` lists the devices this one can see, each
with the command that pairs it:

```text
DEVICE  STATUS       PAIRED              ID
laptop  this device                      6a3f0c1e-5b7d-4f0a-9a51-2f7c1d0e8b42
desk    nearby       no: amux pair desk  0d9e4b27-1c68-4e53-8f1b-7a2c5e9d3f60
```

```text
$ amux pair desk
Does desk show 482 913? [y/N] y
Waiting for desk. Nothing there? Open amux on it.
✓ Paired with desk
```

On a device with no app open, such as a server, run `amux pair` with nothing
after it: it shows the number and takes the answer.

If the numbers differ, say no on both. Something between the two devices is
interfering; move to a network you trust and try again.

Nobody needs to be quick: the number waits two minutes. Asking again gets a
new number.

## By address

Some networks, such as many office and hotel ones, stop devices finding each
other. Pair by address instead. `amux pair` on the device you want to reach
prints it:

```text
Or press Pair on the other device, or run `amux pair 192.168.1.24:53122` there. Ctrl+C stops.
```

Run the address version on the other device and compare the number.

amux takes pairing requests only from private networks, Tailscale, its relay
and devices you've paired, never from a public address.

## Over SSH

If you can SSH into a machine, amux can do the rest: install itself there,
pair, sign the machine in to your account, and start again whenever it
restarts. Nobody has to be at the other end.

In the Mac app, open **Devices** and click **+**. **Add over SSH** lists the
machines in your SSH config and on your Tailscale network; click **Add…**
beside one, or type `user@host`. In the terminal app they're at the foot of
the devices window (**h**). Nothing is contacted until you press **Add**.

From the command line:

```text
$ amux pair you@server.example.com
Add server.example.com over SSH as you? This installs amux if it isn’t there, pairs, and signs in as you@example.com.
Name [server]
Go ahead? [Y/n]
✓ Connected over SSH as you
✓ Installed amux 0.11.0
✓ amux is running
✓ Paired
✓ Signed in as you@example.com
```

- If SSH asks for a password or a passphrase, or whether it trusts the
  machine, you see its question and answer it there. amux passes your answer
  to SSH and keeps it nowhere.
- A machine that already has amux keeps its name, its settings and the account
  it's signed in to.
- amux finds the tools your login shell finds there. If one isn't signed in
  yet, [sign it in from here](#sign-in-its-coding-tools).
- If a step doesn't work, the list stops with the reason. Try again: the steps
  already done are safe to repeat.
- If the machine can run [sandboxes](../use/sandboxes.md#use-your-own-computer),
  amux says so at the end, and how to set that up.

The machine must run macOS or Linux. amux can't be reached over SSH on a
Windows machine: install amux there, then press **Pair**.

From Windows, amux uses the `ssh` that comes with Windows. A key with a
passphrase works only once it's in the SSH agent, and Windows ships that
service turned off. In PowerShell as an administrator, turn it on once:

```powershell
Get-Service ssh-agent | Set-Service -StartupType Automatic
Start-Service ssh-agent
```

Then, as yourself, `ssh-add` your key. From Windows, amux can't pass on SSH's
questions, so `ssh you@server` has to log in without asking anything first.

## Sign in its coding tools

Claude, Codex and the others each sign in on the device their agents run on.
You don't have to sit at it: do it from any device you've paired, your phone
included.

Open **Devices** and choose the device. **Coding tools** lists what it has:
Claude Code, Codex, [the other agents](../use/other-agents.md) amux knows, and
GitHub's `gh`, each with the account it's signed in to. If `gh` isn't there,
**Install…** opens the page to get it from. In the terminal app, press **tools**
beside the device.

Press **Sign In** beside one. The page to sign in on opens on the device you're
holding, and the other device waits:

- **Codex, Grok and GitHub** show you a code. **Copy Code and Open Page**, enter
  it there, and the other device signs in by itself.
- **Claude and Antigravity** may show you a code at the end. Paste it into amux
  and press **Sign In**.

amux runs the tool's own sign-in, and what comes of it stays on that device. You
have half an hour, and your phone may lose its connection meanwhile: press
**Sign In** again and it continues where it was.

[Sandboxes](../use/sandboxes.md#sign-in) have sign-ins of their own, one for all of
them. You give those on the **Sandboxes** page.

OpenCode signs in only in a terminal. **Copy** gives you the command to run on
that device.

New Agent offers the same **Sign In** when the agent you picked isn't signed in
there, and so does a chat whose agent is signed out. Send your message once
it's done.

If a Mac says its keychain is locked, unlock the Mac. A Mac that restarted with
nobody at it keeps its keychain locked until somebody logs in there.

When a newer version of a tool is out, its row says so. **Update** has the tool
update itself, with its own command. amux looks at most once a day, and only
while you have the page open. For `gh`, only one installed with Homebrew has
such a command.

## Through amux's relay

With [Pro](https://amux.sh/docs/account/plans-and-billing/), devices signed
in to the same account reach each other through amux's relay, wherever they
are. `amux devices` lists your account's other devices as
**on your account**.

Press **Pair** on it, or run `amux pair studio`, and compare the number on
both. Without Pro, `amux devices` still lists them, and says they
need Pro.

A device that one of your paired devices can see shows up as
**through desk**. Pair it the same way.

## Tailscale

If your devices are on the same [Tailscale](https://tailscale.com) network,
they can pair and connect directly, wherever they are, with no relay and no
Pro. One you can SSH into is listed under [Add over SSH](#over-ssh).

For the others, Tailscale doesn't carry the messages amux uses to find devices nearby,
so pair by address, using the device's Tailscale address:

1. On the device you want to reach, run `amux pair` and leave it running.
   Note the port at the end of the address it prints, `53122` in
   `192.168.1.24:53122`.
2. Find that device's Tailscale address, with `tailscale ip -4` or in the
   Tailscale app. It starts with `100.`.
3. On the other device, run `amux pair` with the Tailscale address and that
   port, and compare the number on both:

   ```sh
   amux pair 100.101.102.103:53122
   ```

Use the address itself: a Tailscale machine name doesn't work here.

Once paired, the two keep connecting directly over Tailscale.

**Your phone** can use Tailscale too. With Tailscale on on the phone, scan
the device's QR code (from setting up, **Devices** on the device, or
`amux pair`): the code carries the device's Tailscale address.

## Checking a connection

Press **h** on the terminal's home screen to see every paired device and
how it's reached: `local` on the same network, `direct` across networks
without the relay, `relayed` through amux's relay, or `ssh`, or why it
can't be reached right now, such as `away` or `offline`.

Two devices of the same name are told apart by what they are, **laptop · Mac**
and **laptop · Linux**, or by the start of their ids when they're the same,
**laptop · 3f9a**. Pairing a device whose name another one has suggests
renaming one of them, which you do in the settings of the device itself; you
don't have to.

To unpair a device, press **x** on it there, or run `amux unpair <name>`. Your
other devices forget it too as each is next on, unless you untick that, or add
`--alone`.

A device you don't want to be offered, such as a colleague's on the office
network, can be ignored: press **i** on it, or run `amux ignore <name>`.
Nothing on this device offers it again until you restore it, with **i** again
or `amux ignore --undo <name>`.

To understand what pairing and the relay can and can't do, see
[How amux works](../understand/how-amux-works.md).
