---
title: Running amux on a server
description: Put amux on an always-on machine, such as a Linux box, a Mac mini or a Windows PC, so your agents keep working while your laptop sleeps.
sidebar:
  order: 6
---

amux runs just as well on a machine you never sit at: a Linux server, a cloud
VM, a Mac mini in a cupboard, or a Windows PC under a desk. Your agents run there, and you start them,
talk to them and review their work from your laptop and your phone. Your laptop
can sleep, or leave the house, and the agents keep running.

## Set it up

From your laptop, add the server over SSH. If you can `ssh` to it, this
installs amux there, pairs the two, signs the server in to your account, and
has amux start whenever the server does:

```sh
amux pair you@build-box
```

In the Mac app it's **Add over SSH**, under **Devices** > **+**. See
[Add another device](../get-started/add-another-computer.md#over-ssh).

A Windows server can't be reached over SSH. Install amux on it yourself, with
`irm https://amux.sh/install | iex` in PowerShell, run `amux setup firewall` so
the devices on its network can reach it, then run `amux pair` there, press
**Pair** on it from your laptop, and compare the number on both.

Your agents run Claude Code and Codex on the server itself, so install
whichever you use there. Then
[sign in to it](../get-started/add-another-computer.md#sign-in-its-coding-tools)
from your laptop or your phone: the page opens in front of you, and the server
keeps the sign-in. amux uses what's on that device, the same as you would.

You can tell the server which folders to offer when you start an agent there:

```sh
amux config set repositories '["~/source/app", "~/source/api"]'
```

## Keep it running

A server you added over SSH starts amux again when it restarts. If that needed
`sudo`, the page for the server said so, with the command to run there.

One you set up by hand keeps running after you close your SSH session, but
won't come back by itself after a restart. Ask it to start at login:

```sh
amux config set start_at_login true
```

On Linux this adds a systemd user service. A user service normally starts only
when you log in, so on a server you never log in to, let it start at boot as
well:

```sh
sudo loginctl enable-linger "$USER"
```

Lingering also stops systemd from ending your processes when you log out, on
systems set up to do that.

On Windows this adds amux to the apps that start when you sign in (it shows
in Task Manager's Startup apps), with no window. If amux stops unexpectedly,
it starts again by itself within a minute; `amux server stop` stops it
until you next sign in. Windows won't start one whose command is longer
than 260 characters, so when amux or your config file sits at a very long
path, amux names them by their short (8.3) names, such as `C:\PROGRA~1`.
Only if that is still too long, on a drive with short names turned off,
does amux say so instead of turning it on; move the file somewhere shorter.

Windows starts amux only once you sign in, and signing out ends it and the
agents running on the PC. So on a Windows PC you keep as a server, stay
signed in: locking the screen is fine. A restart (for Windows Update, say)
starts amux again when you next sign in, and the agents it ended show as
stopped, ready to resume.

Agents find their tools through your `PATH`, and the service remembers the
`PATH` of the shell you turned it on from. Turn it on from a normal login
shell, where `claude`, `codex` and the tools your agents use are all found.
Windows starts amux with your own environment, and amux also reads your
user and system `Path` afresh, so a program you install there later is
found by the next agent that starts
([Troubleshooting](troubleshooting.md#an-agent-cant-continue)).

`amux status` tells you whether amux is running and whether it starts at
login.

### Sleep

amux keeps a Mac or a PC awake while it's plugged in, and on battery while an
agent works, in a sandbox there too. A Mac has to have its lid open. A desktop
with no battery counts as plugged in. Turn that off with
`amux config set keep_awake false`. On Linux, amux leaves power settings to you,
so make sure the machine doesn't suspend on its own.

## Running amux under your own service manager

If you'd rather run amux as a system service you manage yourself, stop it,
turn off starting at login if you turned it on, and tell it there's no
supervisor:

```sh
amux server stop
amux config set start_at_login false
amux config set supervisor false
```

Then have your service manager run `amux daemon`. With systemd, a unit along
these lines works:

```ini
[Unit]
Description=amux

[Service]
User=you
ExecStart=/home/you/.amux/bin/amux daemon
Environment=PATH=/home/you/.local/bin:/usr/local/bin:/usr/bin:/bin
Restart=on-failure
KillMode=process

[Install]
WantedBy=multi-user.target
```

Two lines matter:

- `KillMode=process` stops only amux when the service stops, and leaves your
  agents running. Without it, a restart takes your agents down with it.
- `Restart=on-failure`, not `always`. Otherwise `amux server stop` can never
  stop amux, because the service manager starts it straight back up.

Switching an [experiment](terminal.md#settings) restarts amux in place: it
stops cleanly and starts again as the same process, so your service manager
sees nothing happen and your agents keep running. On Windows it starts
again as a new process, and the one your service manager started exits
cleanly.

Without a supervisor, amux doesn't update itself. To update, run the install
script again, which installs the latest stable release, and restart the
service ([Updates and channels](updates.md)).

## Stopping amux

`amux server stop` stops amux, and your agents keep running. Each one waits a
while for amux to come back, five minutes by default. If amux isn't back by
then, the agent finishes the turn it's on and exits, and you can resume it
later from where it stopped ([How amux works](../understand/how-amux-works.md)).

[Sandboxes](sandboxes.md#use-your-own-computer) on the server go to sleep first,
and wake when you next write to them. An update of amux leaves them running.
