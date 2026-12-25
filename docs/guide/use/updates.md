---
title: Updates and channels
description: How amux keeps itself up to date without interrupting your agents, and how to choose between stable and nightly builds.
sidebar:
  order: 7
---

amux updates itself. About once an hour it checks for a new release, and when
there is one it downloads it, checks it, and restarts onto it. Your agents keep
running throughout: each agent is its own process, so it carries on with its
turn while amux restarts, and your devices catch up a moment later.

You don't need to do anything. If you want to know where things stand, run:

```sh
amux status
```

It says which version is running, how updates arrive, and which channel you're
on.

## Updating now

```sh
amux update
```

This installs the latest release on your channel straight away and waits for
it to start. If you're already up to date, it says so.

A terminal app you opened before an update keeps working, and shows
`restart to update` at the top of home. Once you've left it untouched for ten
minutes, it restarts onto the new version by itself, open on the chat you
had open. A message you were writing is still in the box; anything else you
had half typed, such as a rename, is not.

## Updating before 0.11.0

Until 0.11.0, a release can change how your devices and your phone talk to
each other, as 0.10.6 does. Update all of them to it together: every device
you've paired, and the amux app on your phone. Until they match, a device or
phone on the new version and one on an earlier version can still show each
other as online, but neither keeps up with the other's agents, and neither
can start, message or stop agents on the other. Updating the one left behind
fixes it: run `amux update` on that device, or update the app. From 0.11.0
on, newer and older versions work together.

An agent that was running when its device updated carries on with its
conversation and its work, but its amux tools stop working: it can't list
the fleet, message another agent, or start or settle subagents. It gets them
back when it's resumed, so settle it and resume it:

```sh
amux settle <agent>
amux resume <agent>
```

It picks up the same conversation where it left off. An agent that has
already stopped needs nothing: it starts with its tools the next time it
resumes.

The browser extension updates itself from the Chrome Web Store, a little
after amux does. If the extension stops connecting after an amux update (or
prompts you to update), update the extension at once: open
`chrome://extensions`, turn on Developer mode and click Update.

## Channels

There are two channels:

- **stable**, which everyone is on unless they choose otherwise.
- **nightly**, the newest build that passed all of amux's tests, published
  every few hours when something changed. Stable releases are nightly builds
  that have proven themselves.

Nightly builds send usage counts and reports automatically: that is how a
problem in one is found before it reaches stable. So nightly needs both
turned on, and keeps them on while you follow it
([What amux sends](../understand/what-amux-sends.md)).

To follow nightly, turn on **Nightly builds** under **Help improve amux** in
Settings, in the terminal app or the desktop app. If usage counts or reports are
off, it asks before turning them on. From the command line:

```sh
amux config set telemetry true
amux config set auto_reports true
amux config set channel nightly   # get nightly builds
amux config set channel stable    # go back
```

While you're on nightly, `amux config set telemetry false` and `amux config
set auto_reports false` are refused; switch back to stable first. The desktop app
follows the same channel as amux on that device, so it moves to nightly with
it.

The change applies at the next check, or at once with `amux update`. amux
never installs an older version, so going back to stable keeps the nightly
build you have until stable passes it.

New releases can reach devices gradually, so a device next to yours may
update a little before or after it.

## If an update doesn't start

If a new version fails to start three times in a row, amux puts the previous
version back by itself and carries on with it. It won't try that release again
on its own. `amux status` says when this has happened, and
`amux update --retry` tries the release again.

## Turning automatic updates off

To install releases only when you ask for them:

```sh
amux config set updates manual
```

amux then updates only when you run `amux update`. `amux config unset updates`
turns automatic updates back on.

On a device where your own service manager runs amux, amux never updates
itself ([Running amux on a server](server.md#running-amux-under-your-own-service-manager)).

## How releases are checked

Every release is signed. Before installing anything, amux checks the release's
signature against a key built into the version you already have, then checks
the download's size and checksum against the signed release. A download that
doesn't match is never installed.

The very first install is the one step that can't be checked this way, because
there's no amux on the device yet to do the checking. The install script
downloads amux from amux.sh over HTTPS, and checks the download's checksum
before installing it.

## The apps

The Mac and Windows apps update themselves. When one has downloaded a new version it shows
**Restart to Complete Update**. You can click it, or leave the app to
restart by itself: once it has been in the background, or behind a locked
screen, for ten minutes without you touching it. It never restarts while
it's in front of you. It reopens on the chat you had open, behind your other
windows if it was behind them, and a message you were writing is still in
the box.

The iPhone app updates through the App Store, like any other app.
