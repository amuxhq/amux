---
title: Security and privacy
description: Why it's safe to let your phone and other devices into the devices your agents run on. Pairing as the only way in, what a paired device can do, what the relay can and can't see, and how to unpair.
sidebar:
  order: 2
---

amux opens a door into your devices: your phone or another device can start agents there,
and agents run commands as you. This page explains who can use that door,
what the servers in the middle can see, and how to close it again.

In short:

- **Only what you paired gets in.** No account, server or
  token stands in for pairing, and one device vouches for another only when you
  tell it to.
- **Your chats stay on your devices.** Traffic between your devices and phone is
  encrypted end to end, including through amux's relay.
- **You can unpair at once,** on your own device, without asking
  anyone.

## Pairing is the only way in

Until two devices are paired, neither can see or touch the other's agents,
whatever account they share. Pairing happens once. One device asks, both show
the same six-digit number, and a person at each says it's the same one. Or a
phone scans a QR code the other device shows. Over SSH your SSH login to the
other device is the proof. If SSH asks for a password, amux hands your answer to
SSH and keeps it nowhere.

The number isn't a password, and it's no use to anyone who sees it. It's
worked out from both devices' keys and a random value from each, so if
something sat between the two and swapped in its own keys, the two screens
would show different numbers. It can't steer them to match: each side commits
to its random value before it sees the other's, which leaves one chance in a
million each time you're asked. That's why the number is worth reading, and
why a number you didn't start asking for is one to turn down. The exchange
rests on hashes alone, so a recording of it gives nothing away, to a quantum
computer either.

A QR code holds a secret too long to guess. It works once, and stops working
when the code leaves the screen.

A device can ask to pair only from a private network, over Tailscale, through
the relay on your own account, or through a device you've paired: requests
from a public address are refused. One request is shown at a time, and you can
ignore a device that keeps asking. Nothing is trusted until you say yes, and
phones are never asked: a phone only asks.

### Bringing your other devices along

When you pair a device, amux can pair it with your other paired devices too, so
you don't have to walk to each. The question names them: **Also pair it with
iPhone and winvm**. Leave it ticked and your device tells each of them about the
new one, over their encrypted links, the next time they're connected. The new
device then shows there with **Added by laptop** beside it.

This never happens without you. A device doesn't pass on who it trusts by
itself, only for a device you're pairing at that moment, and only if you leave
the tick on. It starts off for a computer that isn't on your account while
you're signed in, since that may be somebody else's. A device where you ignored
the new one refuses it, and then neither of the two trusts the other.

What pairing produces is small and stays on your devices: each device
remembers the other's public key. From then on, every connection between
them starts with both sides proving they hold the key the other remembers.
Nothing else grants that trust: not an account, and not a server.

## What a paired device can do

A paired device can do anything with your agents that you could through
amux. It can open chats, send prompts, and start, stop and delete agents in
any folder, with any permission settings. That means it can run commands as
you, so **pair only devices you control.**

A paired device can also tell yours about another device, or to forget one,
when the person at it says so. That gives it no power it didn't have: an agent
it starts here can already run any command you could. amux gives it no way to
answer a pairing question for you, or to stop your amux.

Two more things to keep in mind:

- Agents load a folder's own Claude settings and hooks, so start agents only
  in folders whose code you'd be happy to run.
- Profiles keep amux's own state apart, but they don't sandbox your agents.
  Every agent runs as your user, with your user's access to the device. To keep
  one away from your files and programs, run it in a
  [sandbox](../use/sandboxes.md#what-a-sandbox-can-and-cant-reach).

Agents can use the keys you save as [secrets](../use/secrets.md) only when you
allow it, and never see one. A saved secret opens only on a device you let in,
after your face, your finger or your passcode.

## What the relay can and can't see

When two of your devices can't reach each other directly, amux's relay
copies their encrypted traffic between them. A device connects to the relay
while its profile is signed in.

The relay sees the encrypted traffic, and the details it needs to route it:
device names and ids, which account each device belongs to, when devices come and
go, and how much traffic passes and when. It can't:

- **read your chats.** The traffic is encrypted end to end between your
  devices.
- **pretend to be one of your devices.** It holds no key that any of your devices
  trusts, so it fails the check that starts every connection.
- **start agents or run commands.** Those need a connection that ends inside
  a device you paired, which the relay can't form.

A relay that misbehaved could drop or delay your traffic. It would gain no
power to read your chats or operate your agents.

## Signing in a paired device

When you pair your phone with a signed-in device, the device can offer
the phone its account, so the phone doesn't have to sign in separately. This
is a convenience, and it's built so it can't become a way in:

- The offer travels only between devices that are already paired, over their
  encrypted link.
- The signed-in side has to choose to offer it, and the other side sees the
  account's email and the offering device's name before accepting.
- What it hands over is the account, meaning a route through the relay. It
  never hands over trust in another device.
- The sign-in ticket behind it works for that one device, once, for a minute,
  so a copy is worth nothing anywhere else.

## Unpairing

Unpairing can't take back what a device already has. If you use sandboxes, that
includes their keys and sign-ins:
[If you lose a phone](../use/sandboxes.md#if-you-lose-a-phone) says what to do.

Unpairing takes effect at once and needs no one's permission:

```sh
amux unpair <device>
```

If your other devices may trust the device too, as with a lost phone, they
forget it as well the next time each is connected. The question says which.
To unpair it here alone, untick that in an app, or add `--alone`.

Your device forgets the other device's key. Every connection with it closes at
once, later attempts fail, and its agents leave your fleet. On the device you
unpaired, the other device shows as offline, marked **unpaired this
device**, and its agents are out of reach there until the two pair again.
Each profile keeps its own pairings, so unpairing in one leaves the others as
they were. Unpairing starts a background disk flush right away rather than
waiting for the periodic checkpoint, so once that flush completes a reboot or
power cut does not restore the unpaired device.

**Signing out** doesn't untrust anything. It only takes the relay away. Devices
this device reaches directly or over SSH work as before. Devices that only the
relay reached are out of reach until you sign in again, and the fleet says
**this device is signed out**. A chat on one of those devices keeps your draft
until then.

To sign out every device at once, see
[Your account](https://amux.sh/docs/account/your-account/#signing-out-your-devices).

## Why this is trustworthy

- **Trust lives on your devices.** Each profile's private key never leaves
  its device, and the list of devices it trusts is a local file that no server
  holds or syncs.
- **One rule decides access.** Every connection starts with both devices
  proving their keys to each other. The route underneath, whether local,
  direct, SSH or relayed, never grants anything.
- **Some things are missing on purpose.** Trust is never passed along
  without you saying so for that device, there's no central authority that can vouch for a device, and no
  token that stands in for pairing. Each of those absences rules out a whole
  kind of attack.
- **Unpairing is local.** It takes effect on your device the
  moment you do it.

## What leaves your devices

Your prompts, your agents' output, your code and your file names stay on your
devices, or travel encrypted between your own devices and phone. What does reach
amux.sh:

- **Your account,** if you have one: your email, how you sign in, and your
  plan. See [Your account](https://amux.sh/docs/account/your-account/).
- **Usage counts,** which you can turn off. See
  [What amux sends](what-amux-sends.md).
- **Problem and crash reports,** only when you send one, or automatically if you
  turned that on. A crash report says where amux stopped and nothing it was
  working on. A problem report you send includes the screen you froze, with any chat text left
  visible on it (on Android you can black out areas before sending). See [What amux sends](what-amux-sends.md#problem-reports).

## The browser extension

The amux extension for Chrome and browsers built on it
([Browser extension](../use/browser.md)) reads a page only when
you ask it to: when you click its button, press its shortcut or use its menu
on that page. It has no access to any other site.

When you comment on a page, it keeps the address and title of the page, the
text of what you comment on, the phrase you select and a picture of any box
you drag, with your comments, in your browser until you send them or close the
tab. It also remembers which agent you last sent to from each site.

It sends nothing anywhere until you press Send, and then only to amux on the
same device, which delivers it to the agent you chose, the same way a
message you type does. That agent's AI provider (Anthropic for Claude, OpenAI
for Codex) receives it as part of your prompt. The extension makes no network
requests of its own, sends nothing to amux.sh, and doesn't sell or share what
it handles with anyone.

For how the connection itself works, see the [protocol](../../PROTOCOL.md).
