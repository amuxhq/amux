# Sandboxes on your own computer

*For anyone changing how a person's own Linux computer holds sandboxes: the
root service, its machines, and what survives what. [A Mac](MAC_SANDBOXES.md) goes
by the same rules, and has a page for what differs.*

Each sandbox on a computer is a virtual machine run by Firecracker. An agent has
the run of its machine and starts Docker in it, so a container would be too
thin a wall. Three parts share the work:

- `vm-core` decides, from what is seen of one machine, the next step for it,
  and whether another machine fits. It does nothing itself.
- `vmd` is the root service, `amux vmd`. It does the steps, and answers
  `MachineService` on `/run/amux-vmd.sock`, which only the computer's own amux
  may open. `MachineAdminService` beside it changes the limits, turns sandboxes
  off and takes a newer amux.
- The computer's ordinary daemon passes `MachineService` calls from paired
  devices to that socket unread, and says beside each where the profile takes
  links. It passes on nothing of `MachineAdminService`: the person's other
  devices ask it to change what sandboxes have, and it asks. It runs agents, so
  it never has root.

`sandbox-providers`' `Device` is the other end: `MachineService` as one more
sandbox provider.

## Whether a computer can

A Linux host's own amux finds out as it starts, without root, and says so on
its entry (`HostEntry.sandboxes`), which every device of its person's
holds. So all of them show the same line and follow it with no call or stream
of its own. `vm-core`'s `Computer` has the rules: what is in the way, else how
much to offer: by what the computer has, not by what is free just then, and never
more than half of the disk that is free. That is looked at every few minutes, so
that an offer doesn't move with each file that is written, and at once where
root's part moved or the answer is no: the disk sandboxes had can come back a
while after they are off. Virtual machines turned off in the firmware show only
once root tries, and are a failed setup then.

How the account gets root is told from its groups before `sudo` is run:
`sudo` writes to the administrator about an account it doesn't know. Where it
may know it, it is asked once whether it wants a password.

Once root has begun, the entry says what root wrote down:

| In `/var/lib/amuxvm`, for anybody there to read | |
| --- | --- |
| `state.json` | For which account sandboxes are, how much they have, whether they are on or being set up, or why that failed |
| `setup.lock` | Held while root sets them up or turns them off, so that a setup cut off is told from one under way |

A `state.json` that can't be read says nothing. It is not taken for "off", which
would delete the computer's sandboxes from every device.

## Being a place to run them

There is nothing to connect. While sandboxes are on, the computer keeps an entry
for itself on the list the person's devices share (`sandbox-provider/` and its
own host id), and takes it off when they are not. It alone writes that, so
there can't be two of one computer. A host nobody has said is this person's
shares no list with them, so it is none of their providers.

A computer its person took off their devices is left out where the list is read
and stays on it: its machines are named by the mark kept there, and would be
strangers under a new one.

## What parts of different versions say to each other

A computer's amux, root's part of it, the machines and the person's other devices
are each updated in their own time, so what they say to each other outside
protobuf may only be added to:

| | Between |
| --- | --- |
| `amux setup sandboxes` with `--begin`, `--update` and `--off`, and `granted` as the first line of `--begin` | The computer's amux and root's, either of which may be the newer |
| `amux vmd` | The unit that was installed and the program put in its place |
| `state.json` | Root's part, which writes it, and the computer's amux |
| `amux-link-socket-bin`, beside a `MachineService` call: the path of the socket that a machine's line leads to | The computer's amux and root's part |
| Port 1025 of the machine's own socket to its computer, which takes the word `sleep` and a line's end, and port 1026, which is a line into the link socket | A machine, by commands a device of any version gave it, and root's part |
| `amux internal sandbox apply`, `whose` and `clean` | A device of any version and the amux in the machine |

The commands are pinned in the tests of `crates/amux/src/main.rs`.

## Turning it on

| Asked from | How |
| --- | --- |
| Any of the person's devices | `HostService.SetUpSandboxes`. The computer's amux runs `amux setup sandboxes --begin` through `sudo` |
| A shell on the computer | `amux setup sandboxes`, which asks for the amounts and then goes through `sudo` |
| An administrator, for an account | `scripts/install/install.sh` with `sandboxes --for <account>` |

A password goes to `sudo` on its standard input and nowhere else, and `sudo`
is told (`-k`) neither to use nor to keep what it remembers of passwords. The
root side says `granted` first, so what goes wrong before that is `sudo`'s
doing. A wrong password is known by the words both programs called `sudo` have
for it. Any other refusal means this account isn't let in, and every device
then offers the administrator's command.

Before root runs or writes anything in the folder its programs are in, it looks
at that folder, at those above it as they are named, and at what is in it. It
refuses while an account other than root can write to one of them, as after
`sudo chown -R $USER /usr/local`, or where one is a link: an agent there could
swap the program. It looks each time: setting up, updating and turning off.

Setting up isn't done before the service answers. One that fails takes away all
it made but `state.json`. Only a first setup can: where `config.json` can't be
read, or is missing beside the disk sandboxes have, setting up ends there and
touches nothing, since those may be somebody's work. A first setup that was cut
off is known by its `state.json`, and gone on with.

The rest takes minutes and goes on by itself, in a systemd scope of its own:
the amux that asked may be updated meanwhile. It isn't a service, because
systems with SELinux don't let systemd run a program out of a home folder.

The administrator's command runs the amux it downloads, not the account's
copy, which that account's agents could have changed, and leaves none behind.
An app that turned a computer on, or gave its person the administrator's
command, also says that the computer is theirs. Only a device said to be theirs
gets their list of providers, and the computer puts itself on that list. The
computer takes the device that got root there for its person's too: on an account
of its own, nobody else would say so there. Until
it is there the app says that it is setting up.

A computer that is on may still be getting its image. A sandbox asked for there
is then left alone (`DEVICE_GETTING_READY`) by the device that looks after it:
asking again and again would only space the asking out. That device looks when
the computer's entry changes, so the machine is made within seconds of the computer
being ready.

What an administrator set up only an administrator changes or turns off.
`vmd` refuses it too, as those agents can reach its socket. Run again with the
same amounts and the same amux, it changes nothing.

Setting up tries whether virtual machines run and installs:

| Where | What |
| --- | --- |
| `/usr/local/libexec/amux` | A copy of amux that only root can change, and Firecracker |
| `/var/lib/amuxvm` | The settings, the image and every machine |
| `amux-vmd.service` | Runs `amux vmd` |
| user `amux-vm` | What Firecracker runs as |

It takes up the amux it is run from, unless the service is a newer one: then
that stays, and only what was asked for changes.

## Updating root's part

Once amux on the computer has updated, it hands `vmd` the new program and the
manifest that named it (`MachineAdminService.UpdateMachineService`), which the
supervisor keeps beside the program. Nobody is asked for a password.

Agents run as that account, so what hands it over is not trusted. `vmd` copies
the program where only root can write, and takes it only if

- the manifest is signed by a key this amux was built with, and is for the
  channel sandboxes were set up with;
- it names a build for this computer, newer than the one that runs;
- the copy has the size and the hash the manifest gives.

The copy gets the name it is run by after that, so what is unchecked never has
it. A nightly's key signs nightlies only, so a computer set up with stable takes
none. When its amux moves to the other channel, `amux setup sandboxes` is run
there once more.

The new program then runs as `amux setup sandboxes --update`, in a unit of its
own: it installs what it needs, takes the service's place and starts it again,
as setting up does. Awake machines go on, as when the service is killed. If the
service doesn't answer as that version within a minute, the one before is put
back with its settings and its unit, which a later version may have written its
own way. Copies of those are made beside them before anything is changed, and
an update that has no room for them isn't begun. Going back is then renames,
which a full disk doesn't stop, and a restart. Only after that is the version
that failed written down, not to be taken again: a service that is down could
be handed no better one.

Where it was refused, the computer's amux tries again after an hour. A build that
isn't a release has no keys, so it takes no updates.

## Changing it and turning it off

`vmd` already does what the account it is for says, so neither takes a
password: `HostService.ChangeSandboxes` and `TurnOffSandboxes` pass
through the computer's amux to it. `vmd` can't turn itself off,
as it ends with its unit, so it has systemd run `amux setup sandboxes --off`
from root's copy. That removes `state.json` first and all of the above after it.

`amux uninstall --delete-data` does the same first, while there is an amux to
ask. It says how many sandboxes go and which have work nobody else has, by the
question every device asks before it deletes one, so those asleep are woken for
it. It leaves what an administrator set up and says how they turn it off.

When they are off, whoever turned them off, the computer marks its sandboxes
deleted on the shared list and forgets their machines, which went too. The
other devices drop their chats as for any deleted sandbox.

Disks are cloned whole, which takes a filesystem with reflinks. Where the
computer's has none, a file is formatted as XFS and mounted at
`/var/lib/amuxvm/store`. It starts at 40 GB, or what was given if that is less,
and grows by tens of GB up to that as sandboxes fill it. Each part is allocated
in full as it is added, so that nothing else on the computer can fill the room
machines count on. It never shrinks, so what was given can't be made less than
it is.

## The image

`sandbox/` makes an ordinary container image, the same one for every provider
that takes an image. `vmd` downloads the one named in `sandbox/image.txt` by
digest, unpacks it, adds what a machine of its own needs (`sandbox/machine/`),
makes a disk of it, and takes Ubuntu's kernel out to start machines with. amux,
Claude Code and Codex come on a second, read-only disk the computer makes, so a
newer amux needs no new image; a machine takes the newest one when it starts
from disk. While a newer image downloads, new machines start from the one
before.

## One machine's steps

A machine's folder is all that is known of it: `disk`, `memory/` when it has
been saved, `disk.before` while it wakes. Every operation and every recovery is
the same loop: look at the folder and the process, ask `vm-core` for the next
step, take it. There is no journal of steps, so a service killed anywhere goes
on from what it finds.

**Sleeping:** drop what the machine keeps of its files in memory, stop writes
to the disk, pause, write memory to a new folder, swap it with the old one, end
the process. Firecracker writes only the pages in use, over a clone of the last
memory file.

- Linux fills all the memory it has with files it read, which would be most of
  what is saved. About 500 MB of them stay. The machine gives back some 500 MB
  every two seconds, so an 8 GB one full of files takes 15 to 20 seconds longer
  to fall asleep. The wait ends when nothing came back for a while, after 30
  seconds at most, at once when the machine is wanted, and at once when another
  was refused for want of room: until this one is asleep it counts for what it
  has. If the dropping fails, it sleeps all the same.
- An awake machine gives back memory it stops using, through a balloon device
  that only ever reports (`free_page_reporting`). It is given one as it boots,
  so one that has slept since before it had one gives nothing back until it
  next starts from its disk.
- What a woken machine gave back is still in the clone of its last memory file,
  and Firecracker doesn't write there. Those parts are emptied before it saves.
  `/proc/<pid>/maps` says which they are: they are mapped from the file no
  longer.

**Waking:** clone the disk, start an empty Firecracker, mark the memory used,
load it, wait for an answer, drop the clone, connect the network. The network
comes last: while the clone exists nobody has seen what the machine did since,
so going back to the clone loses nothing anyone knows of. The memory is marked
before it is loaded, because the same memory loaded twice against a disk that
moved on corrupts it.

**What is kept:**

| What happens | Programs | Files |
| --- | --- | --- |
| The service is killed or updated | Kept | Kept |
| Sleep and wake | Kept | Kept |
| The computer restarts, with the machine asleep or put to sleep on the way down | Kept, if the kernel, Firecracker and processor are the same | Kept |
| The computer loses power while a machine is awake | Start again | As after a power cut on any computer: what was synced |
| Memory can't be saved or loaded | Start again | Kept |

## When amux or the computer stops

| What happens | Its sandboxes |
| --- | --- |
| amux is updated, started again by itself, or crashes | Run on |
| Somebody stops amux | Are put to sleep, then amux ends |
| The computer shuts down or restarts | Are put to sleep, as far as time allows |

What an awake sandbox does is lost with the computer it is on, and nobody
reaches it while amux there is stopped. So the last thing a daemon does that is
stopped for good is to ask `vmd` to put all to sleep (`MachineAdminService.SleepMachines`).
Its supervisor tells it which of the two a stop is
([Activation](SUPERVISOR.md#activation)). It waits 20 seconds at most, so that
the supervisor doesn't end it first. On Linux `vmd` goes on with what is left.
On a Mac the daemon is what holds them, so it ends those that still run: they
start from their disks next, as after a power cut. A machine
that was stopped for want of memory sleeps on then, in whatever room the others
leave.

A computer that goes down stops its units in the reverse of the order they are
in. Each machine's unit is ordered before `amux-vmd.service`, so the service is
stopped first, sees by `systemctl is-system-running` that this is no restart of
its own, and has 60 seconds to put the machines to sleep. It ends their
processes itself then, as `systemctl stop` would wait for the service to have
ended.

Put to sleep this way, a machine is saved as it stands, so a key in use at that
moment is in its memory file, as with a full disk (below).

## Limits

The person gives sandboxes an amount of memory and of disk. Both are ceilings,
and what counts is what machines really hold. `vm-core`'s `limits` decides all
of this; `vmd` measures each second, and does it.

**Memory.** Another machine starts where

> what all of them hold + the most any single one could still grow

fits in what the person gave, and in what the computer has beside its other
programs with half a GB to spare. So whichever works hardest can always reach
its full size, and an idle one costs about 1 GB whatever its size. What a
machine holds is the `anon` of its own cgroup: pages it only read from its
memory file are not among it, since the kernel takes them when it needs them.
One that only just started counts for what it last slept with, or 2 GB, for its
first minute. One machine may be as large as all that was given.

Several that grow at once can pass that. One step a second is then taken, the
least harm first:

| When | What happens |
| --- | --- |
| One more wouldn't fit | The largest gives back what it only keeps of its files. Each does so once a minute at most |
| One could no longer reach its full size, or somebody waits for room | One is asked to sleep (`amux internal sandbox rest`). It does if nothing has gone on in it for a minute, which it alone can tell. The next is asked a second later |
| Under 1 GB is left | The one growing fastest is stopped where it is, in milliseconds, and saved. This is looked at ten times a second while it is near |
| The limit itself | The kernel slows them all (`MemoryHigh` of the slice) |
| 1 GB more | The kernel ends one of them (`MemoryMax`), and nothing else on the computer |

A machine the kernel ends starts again from its disk, at once where its agent
was at work and otherwise when next woken, and its chat says that it ran out of
memory. The kernel only counts what it ended, so `vmd` takes a machine that
ended by itself as that count grew for one of them, and says so of the machine
until it next sleeps. A Mac keeps no such count.

One that was stopped is `paused` in its folder, and goes on by itself where it
was. It waits a minute at least, so that nothing comes and goes, and goes before
any new one. Never stopped are the last one awake, and one that somebody looks
at: a device holds `MachineService.HoldMachine` open for as long as its
person has a use for the sandbox, or a chat in it open. An open chat neither
wakes the sandbox nor keeps it awake: it may still be asked to sleep. A phone
that is put away has none open.

**Disk.** What machines, copies and images have on it counts, each block once,
and nothing else on the computer does. Beside that there is always room to save
every awake machine, by the sum above; a tenth of what was given, to go on
writing to; and 5 GB free for the computer itself. Where one more doesn't fit, the
memory files of those asleep longest go, once they are an hour old; those
machines then start from their disks. When half of that tenth is gone all the
same, every awake machine is put to sleep, while there is still room to save
them: a full disk would fail under all of them at once, whichever filled it.
`DescribeMachines` says how much has to go before one more fits, and
`ListMachines` what each has, for a device to choose what it deletes.

What was given can be changed both ways, but not to less than sandboxes have on
the disk.

A machine that sleeps because its work is over forgets the secrets its agents
used first. One put to sleep by a full disk is saved as it stands, so a key in
use at that moment is in its memory file, which only root can read, until the
machine next falls asleep.

## Network

Each machine has a link of its own to the computer and a private address. It
reaches the internet and nothing else: not the network the computer is on, not
another machine, and of the computer only what the next section says. Names are
resolved by the computer's own resolver, through an address on the machine's
link.

A laptop is taken to another network, and a firewall that starts again takes the
rules of other programs away with its own. So each minute `vmd` looks at which
resolver the computer uses and at every rule that names its machines, and sets them
again where either isn't as it left it.

## The line to the computer's amux

A sandbox here links to the amux on its computer, and the person's devices reach
it through that link, which a paired host forwards on any plan. Nothing listens
on a network for it: the sandbox runs `socat` to port 1026 of its computer over
vsock, the socket Firecracker puts between the two. The connection comes out
as a file in that machine's folder, so which machine calls follows from where
it calls, and `vmd` copies its bytes to the `link.sock` of the profile that
made or last started the machine. What is on it proves itself there, as any
paired host does ([the link socket](PROTOCOL.md#the-link-socket-and-its-paths)).

- `vmd` runs as root and is told by the computer's amux where that socket is. It
  passes nothing to a socket another user listens on.
- A machine has four connections open at most; it needs one.
- A sleeping machine's connections end. The sandbox closes its links before
  it sleeps, and dials again when it wakes.
- One that is stopped to make room can't, so `vmd` ends its connections as it
  stops it. The person's devices see the link go at once, look how it stands
  and say that it is paused. A device linked to it over the relay sees that
  only once its own link gives up, after half a minute.
- When `vmd` or the computer's amux restarts, the link ends and the sandbox
  dials again, after a second at first and then more slowly.

With Pro a sandbox is on the relay too, with a token as on any provider.
Without, none is asked for, and it is told one as soon as the account pays.

## Trying it on a computer

`vmd-proof` (`crates/vmd/src/bin`) is not shipped. On a computer with sandboxes
on, `vmd-proof cycles` puts machines to sleep and wakes them while it kills
the service at random; `cuts` kills everything at once; `many` keeps many
asleep; `gives-back` says what a machine full of files takes of the memory and
the disk over three sleeps, and how long one waits that needs its room, where
it gets more than half of what machines may have; `fills` has one machine fill
the disk beside a busy one. In
`crates/node`, `sandbox_computers::a_computers_machines_are_used_over_the_link_to_it`
is ignored elsewhere and goes the whole way a device does.

The checks and stories every provider is held to run against a computer too
([Trying it for real](SANDBOXES.md#trying-it-for-real)). They ask `vmd`
directly, so bring its socket to this computer, as the account that ran
`amux setup sandboxes`, which is the only one that may open it:

```sh
ssh -N -L /tmp/vmd.sock:/run/amux-vmd.sock <computer>
```

Give that path as the provider's key, on a line `device: /tmp/vmd.sock` in the
file of keys. Then:

```sh
just live sandboxes device <file of keys>
```

For the stories, `"provider"` is `device` in the file that names what they
need. Allow sandboxes at least 5 GB of memory. Run
`amux setup sandboxes` again with the amux being tried first: `vmd` is part of
what is tested, and the pack only changes what runs inside the machines.

To try an image that isn't published, name it in `sandbox/image.txt` for one
build, by digest. Either push it to a registry the computer reaches, or make it
on the computer, under a name no registry answers:

1. Build with `ghcr.io/amuxhq/sandbox@sha256:` and 64 zeros in
   `sandbox/image.txt`, and don't commit that. Use this build on the computer
   alone: Sprites and E2B would look for the image too.
2. On the computer, build the image from `sandbox/` with Docker, unpack it as root
   into a folder's `root`, and run `vmd-proof image <folder>`, which makes `disk`
   and `kernel` in the folder.
3. Turn sandboxes on, and copy the folder to
   `/var/lib/amuxvm/store/images/<64 zeros>` as soon as `images` is there: under
   another name first, then renamed, so that `vmd` never sees half of it.

`vmd` tries to download the image first and says that it failed. It looks again
after a minute, finds the folder and goes on.
