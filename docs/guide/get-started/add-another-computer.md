---
title: Add another device
description: Pair your devices so each one sees and runs the other's agents, on the same network, by address, over SSH, through amux's relay, or over Tailscale.
sidebar:
  order: 4
---

Pair two devices and each one sees the other's agents, opens their chats,
and starts new agents there. A desktop and a laptop, a home machine and a
server: once they're paired, you work with the agents on both from either.

First [install amux](install.md) on the new device. Then pair the two.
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
DEVICE  ID                                    STATUS       PAIRED
laptop  6a3f0c1e-5b7d-4f0a-9a51-2f7c1d0e8b42  this device
desk    0d9e4b27-1c68-4e53-8f1b-7a2c5e9d3f60  nearby       no: amux pair desk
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

If you can SSH into the other machine, you can pair through that login, with
nothing to compare:

```sh
amux pair you@server.example.com
```

amux must already be installed there, and SSH must log in without asking for
a password, for example with a key in your SSH agent. The two devices then
connect through SSH from then on. This is a good fit for a server you already
SSH into; see [Running amux on a server](../use/server.md).

From Windows, amux uses the `ssh` that comes with Windows. A key with a
passphrase works only once it's in the SSH agent, and Windows ships that
service turned off. In PowerShell as an administrator, turn it on once:

```powershell
Get-Service ssh-agent | Set-Service -StartupType Automatic
Start-Service ssh-agent
```

Then, as yourself, `ssh-add` your key. The machine you pair with must run
macOS or Linux: amux can't be reached over SSH on a Windows machine.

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
Pro. Tailscale doesn't carry the messages amux uses to find devices nearby,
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

To unpair a device, press **x** on it there, or run `amux unpair <name>`. Your
other devices forget it too as each is next on, unless you untick that, or add
`--alone`.

A device you don't want to be offered, such as a colleague's on the office
network, can be ignored: press **i** on it, or run `amux ignore <name>`.
Nothing on this device offers it again until you restore it, with **i** again
or `amux ignore --undo <name>`.

To understand what pairing and the relay can and can't do, see
[How amux works](../understand/how-amux-works.md).
