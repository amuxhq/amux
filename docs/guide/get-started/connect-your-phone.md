---
title: Connect your phone
description: Get amux for iPhone or Android, pair it with the device your agents run on, and reach your agents at home or away.
sidebar:
  order: 3
---

amux for [iPhone](https://apps.apple.com/us/app/amux/id6760197635) and
[Android](../use/android.md) shows the agents on your devices, lets you
answer them, and starts new ones. The agents run on your Mac or Linux
machines; the phone is where you follow and steer them.

## Pair your phone

Pairing is a one-time step that makes your phone and a device trust each
other. A paired phone can start agents on that device, which run as you, so
pair only your own devices.

**While setting up.** The **Connect your phone** screen shows a QR code. Either:

- **Scan it** with your phone's camera. With the app installed, it opens the
  app and asks **Pair with laptop?**; tap **Pair** and it's done. Without it,
  it opens the App Store or Google Play; install the app and scan again.
- **Pair from the app.** Open amux on your phone while it's on the same Wi-Fi
  as the device. The app lists the device; tap **Pair**. Both screens show the
  same six-digit number: tap **They Match** on the phone and say the same on
  the device.

Once it's paired, the device's agents appear in the app. If the device is
paired with other computers, it offers to pair your phone with them too,
and each does when it's next on.

**Any time later,** open amux on the device and press **Pair** on it in the
phone's **Devices** tab, or scan a code. On a Mac, click **+** in **Devices**, then
**Show QR Code**. In the terminal app, press **h** and then **a**. From the command line:

```sh
amux pair
```

If the device is signed in to an amux account and your phone isn't, it
then offers to sign your phone in to the same account, and your phone asks you
to confirm.

The first time the app looks for devices, iOS asks whether amux may find
devices on your local network. Allow it: that's how the phone finds your
Mac or Linux machine. If you said no, turn on **Local Network** for amux in
the iPhone's Settings.

A QR code works once, and only while it's on the screen. The number is
different every time and waits two minutes.

**If the numbers don't match,** don't pair. Something between the phone and
the device is interfering; move to a network you trust and try again.

**If your phone can't find the device.** Some networks keep devices apart: a
guest or office Wi-Fi, or a VPN on either one. Pair through your account
instead: sign in to the same amux account on both, and the device appears on
the phone's **Devices** tab, where you tap **Pair** and compare the number.
The phone offers **Pair Through My Account** when a code it scanned can't
reach the device. Pairing this way connects through amux's relay, which is
part of [Pro](https://amux.sh/docs/account/plans-and-billing/).

## At home and away

**On the same network,** your phone reaches your device directly, and the
connection reads **Local**. This is free and needs no account.

**Away from home,** your phone reaches your device through amux's relay, and
the app shows the connection as **Relayed**. Pro relays connections when your
phone and device aren't on the same network, so this needs both signed in to
the same amux account, with [Pro](https://amux.sh/docs/account/plans-and-billing/).
Your agents' traffic is encrypted end to end between your phone and your
device; the relay passes along data it can't read. See [Security and privacy](../understand/security-and-privacy.md).

You only sign in once. When you sign in on the device during setting up,
**Also sign in** your phone is ticked, and the phone then asks
**Sign in as you@example.com?**. Tap **Sign In** and it's done, with no second
trip through the browser. It works the other way too: a phone that's signed
in offers its account to a device it pairs with.

**With Tailscale,** your phone can reach your device directly wherever you
are, without the relay. Turn Tailscale on on the phone and pair by scanning
the QR code: it carries the device's Tailscale address. See
[Tailscale](add-another-computer.md#tailscale).

## Next

- [The iPhone app](../use/iphone.md): everything the iPhone app does.
- [The Android app](../use/android.md): everything the Android app does.
- [Add another device](add-another-computer.md): pair a second computer, and
  your phone along with it.
