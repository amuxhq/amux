# Sandboxes on a Mac

*For anyone changing how a Mac holds its person's own sandboxes: the engine,
the service in the daemon, and what differs from a server.*

A Mac holds sandboxes as [a Linux server](SANDBOX_SERVERS.md) does, by the same
rules and behind the same calls, so every device sees one more server of its
person's. It is an experiment (`macsandboxes`), off until somebody switches it on:

```toml
[experiments]
enabled = ["macsandboxes"]

[experiments.macsandboxes]
image = "/path/to/an/image"   # as sandbox/mac/build-image.py makes one
```

It needs Apple silicon and macOS 15.

## The parts

- `vm-core` decides each machine's next step and whether another fits, as on a
  server.
- `vmd` does the steps. What it asks of the computer it is on is its `Host`:
  `host.rs` is a server with Firecracker, `mac.rs` a Mac with amux's own engine.
- `mac-vm` is that engine, `amux internal machine <folder>`: one process is one
  machine. Its devices are in `vm-devices`.
- `vm-net` runs in each machine and is its network, with the Mac opening the
  connections.

## What differs from a server

| | Server | Mac |
| --- | --- | --- |
| Holds the machines | A root service of its own, `amux vmd` | The person's daemon. Nothing takes root |
| While amux restarts | Machines run on | Machines run on, each process being its own |
| Turned on by | `sudo`, with a password | Whoever may ask the daemon |
| Kept in | `/var/lib/amuxvm` | `sandboxes/` in the installation's folder |
| Clones by | XFS or btrfs, else a pool | APFS |
| Network | A link and `nft` rules | The engine opens each connection itself |
| Address | One for each machine | The same for all, as no two meet |
| What a machine holds | The `anon` of its cgroup | The footprint of its process |
| When memory is short | The kernel holds all machines to what was given | Nothing does without root: macOS swaps and slows down |
| What was given of the disk | Can't be made less than the pool | Goes both ways |
| Memory that is free | Goes back when the machine sleeps | Goes back as Linux frees it |
| Processor and image | x86-64 | ARM |
| Newer amux in new machines | The service's own | The image's, for now |

The daemon's amux needs `com.apple.security.hypervisor` in its signature.
`just build` and releases sign with it; a program built any other way starts no
machine.

## Sleeping and waking

As on a server, the memory file, the disk and the state are of one moment, and
the disk is cloned before a wake so that one that fails can be undone. What is
different is how the pages to write are found. A machine's memory is a private
mapping of the file it last slept in, so the pages that macOS made its own are
those that changed. A save asks for those. Nothing is watched while the machine
runs, so there is nothing to pay for in a build.

A memory file is good on the macOS, processor and engine it was written with:
macOS writes the interrupt controller in a form of its own. After an update of
macOS a machine starts from its disk.

A Mac that sleeps stops its machines' clocks. The service notices that the time
moved further than it waited, and sets them.

## Memory and disk

The rules are [a server's](SANDBOX_SERVERS.md#limits). No kernel holds the
machines to a limit here, so macOS's own word is listened to besides: while it
says that memory is short no machine starts, and those doing nothing are asked to
sleep; once it says that it is critical, one that somebody isn't looking at is
stopped and saved. What the Mac could give is what macOS itself goes by when it
asks programs for memory back (`kern.memorystatus_level`).

A clone shares its blocks with what it was made from, so a file's size says
little. What counts is what APFS says no other file has of it.

## Turning it off

`state.json` goes first, so that nobody takes sandboxes for being on; then every
machine and the folder. A daemon that ends in between finds a `config.json`
without a `state.json` as it starts, and goes on deleting.

## The image

A Mac can't make a Linux filesystem, so machines do. `sandbox/mac/build-image.py`
starts one that is all in memory, from Ubuntu's own base system and kernel, and
has it run `sandbox/install.sh` on an empty disk. The disk of amux and the agents
is made the same way, on the Mac, whenever one of them has a newer version: a
machine started from the image, with a shell in place of systemd, unpacks them.

No image is published yet. When one is, `vm_core::image` has to name it for
ARM too, and `mac.rs` has to fetch it.

## Trying it on a Mac

`vmd-proof` holds sandboxes without a daemon. `$VMD_SOCKET` is `service.sock` in
the folder they are in, for every other command of it
([the list](SANDBOX_SERVERS.md)):

```sh
sandbox/mac/build-amux.py /tmp/amux-arm
sandbox/mac/build-image.py /tmp/image --engine /tmp/mac-vm --amux /tmp/amux-arm
vmd-proof mac-on /tmp/sandboxes /tmp/image 16 60
vmd-proof mac /tmp/sandboxes .wt/build/amux    # goes on until it is stopped
```

`just live sandboxes server <keys file>` makes the checks every provider passes,
with a line `server: /tmp/sandboxes/service.sock` in the file.
`AMUX_TEST_MAC_SANDBOXES=/tmp/sandboxes` lets the ignored test that uses a
server's machines as a paired device does
(`sandbox_servers::a_servers_machines_are_used_over_the_link_to_it`) use a Mac's.
`vmd-proof cycles` and `cuts` have databases sleep and wake while the service, or
everything, is killed; `$VMD_KILL` is a script that does it, given the name of
the unit it is on a server.

## Rejected

- **A fork of libkrun or microsandbox's.** Microsandbox's sleeps and wakes with
  several processors, and showed that all of this could work. Most of what
  either has is not used here, the two move apart from each other, and a fork
  would have to follow one of them.
- **Virtualization.framework**, Apple's own whole machine. It saves in about a
  second and wakes in half of one, but a machine that woke holds all the
  memory it may have from then on: 4.2 GB measured where this holds what it
  touched.
- **Watching writes to find changed pages**, by taking away the right to
  write. Each page costs an exit after each sleep, in the middle of a build.
- **A network card with a network behind it on the Mac.** It takes root or
  Apple's leave (`vmnet`), or a TCP/IP implementation in the engine.
- **Sharing the Mac's own folders.** Reading many small files over a share
  took 2.3 s where the machine's own disk took 0.06 s, programs inside don't
  hear of files edited outside, and an agent could change what the Mac later
  runs.
