# Sandboxes on a Mac

*For anyone changing how a Mac holds its person's own sandboxes: the engine,
the service in the daemon, and what differs from a Linux computer.*

A Mac holds sandboxes as [a Linux computer](SANDBOX_COMPUTERS.md) does, by the same
rules and behind the same calls, so every device sees one more computer of its
person's.

It needs Apple silicon and macOS 15.

## The parts

- `vm-core` decides each machine's next step and whether another fits, as on a
  computer.
- `vmd` does the steps. What it asks of the computer it is on is its `Host`:
  `host.rs` is a Linux computer with Firecracker, `mac.rs` a Mac with amux's own engine.
- `mac-vm` is that engine, `amux internal machine <folder>`: one process is one
  machine. Its devices are in `vm-devices`.
- `vm-net` runs in each machine and is its network, with the Mac opening the
  connections.

## What differs from a Linux computer

| | Linux | Mac |
| --- | --- | --- |
| Holds the machines | A root service of its own, `amux vmd` | The person's daemon. Nothing takes root |
| While amux restarts | Machines run on | Machines run on, each process being its own |
| As the computer shuts down | The service has 60 seconds to put them to sleep | The daemon has the few seconds macOS gives it |
| Turned on by | `sudo`, with a password | Whoever may ask the daemon |
| Kept in | `/var/lib/amuxvm` | `sandboxes/` in the installation's folder |
| Clones by | XFS or btrfs, else a pool | APFS |
| Network | A link and `nft` rules | The engine opens each connection itself |
| Address | One for each machine | The same for all, as no two meet |
| What a machine holds | The `anon` of its cgroup | The footprint of its process, less what macOS counts twice there |
| Held to the memory given | By the service, and by the kernel where it is too late for that | By the service alone, as a limit in the kernel takes root. Between two of its looks macOS may swap, and everything slows down |
| What was given of the disk | Can't be made less than the pool | Goes both ways |
| Memory that is free | Goes back when the machine sleeps | Goes back as Linux frees it |
| Processor and image | x86-64 | ARM |
| amux in new machines | The service's own | The release of the Mac's version for ARM Linux |

The daemon's amux needs `com.apple.security.hypervisor` in its signature.
`just build` and releases sign with it; a program built any other way starts no
machine.

## Sleeping and waking

As on a Linux computer, the memory file, the disk and the state are of one moment, and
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

When amux is stopped, its sandboxes are put to sleep first, and they run on
through an update or a crash
([the rules](SANDBOX_COMPUTERS.md#when-amux-or-the-computer-stops)). A Mac that
shuts down asks every program to end before it ends them. A machine doesn't
listen to that (`SIGTERM`), or it would be gone before the daemon had saved it.
One that isn't saved in time starts from its disk, as after a power cut.

While an agent in one of them works, the Mac is kept awake as for an agent on
the Mac itself.

## Beside what the person does

Machines take processors a class below what a person starts themselves
(`QOS_CLASS_UTILITY`), so an agent's build gives way to theirs.

## Memory and disk

The rules are [a Linux computer's](SANDBOX_COMPUTERS.md#limits), by the same
service: those doing nothing sleep, then the one growing fastest is stopped and
saved, and goes on by itself. No kernel stands behind it here, so macOS's own word
is listened to besides: while it says that memory is short, those doing nothing
are asked to sleep; once it says that it is critical, no machine starts, and one
that somebody isn't looking at is stopped and saved. It says that it is short as
soon as half of all memory is in use, which a person's own programs do for days on
end, so that alone keeps none from starting. What the Mac could give is what macOS
itself goes by when it
asks programs for memory back (`kern.memorystatus_level`).

macOS counts a page of a machine's memory once for the machine and once more
where the engine touched it for a device, which came to 300 MB of the 890 that a
new machine of 8 GB had. So the service looks now and then at every page of the
process (`os::system::written_memory`), and takes off what is there once and
counted twice. Activity Monitor doesn't.

A clone shares its blocks with what it was made from, so a file's size says
little. What counts is what APFS says no other file has of it.

## Turning it off

`state.json` goes first, so that nobody takes sandboxes for being on; then every
machine and the folder. A daemon that ends in between finds a `config.json`
without a `state.json` as it starts, and goes on deleting.

## The image

A Mac can't make a Linux filesystem. So
[`sandbox-image.yml`](../.github/workflows/sandbox-image.yml), which builds the
image for Linux computers and providers, also builds it for ARM and makes the
disk and the kernel of it that a Linux computer makes for itself
(`sandbox/disk.sh`). Both are published, compressed, as one version of
`ghcr.io/amuxhq/sandbox`, and `sandbox/mac-image.txt` names it by digest.

A Mac downloads the two once. It goes on where it was after a cut, checks both,
and writes the disk without its empty parts: of 100 GB it takes about 4. Each
machine has a clone, so when a newer amux names another image, the one before is
deleted as soon as the new one is here. Until then new machines start from the
old one.

What the image needs as a machine and nowhere else is in `sandbox/machine/`. A
computer adds the same as it unpacks the image.

## amux in new machines

Machines run Linux, so a Mac's own amux is no use in them. They get the release for
ARM Linux of the same version. The manifest an update was installed by is kept
beside the program and names that one too; a Mac that hasn't updated since it was
installed reads its channel's. It is checked as an update is
([the manifest](RELEASE.md#the-manifest)), and one is kept.

The disk of amux and the agents is made on the Mac whenever one of them has a
newer version: a machine started from the image, with a shell in place of
systemd, unpacks them. As on a Linux computer, a sandbox gets it when it next starts from
its disk.

## Trying it on a Mac

Two variables, read as the daemon starts, take the place of what is published:

| Variable | What it is |
| --- | --- |
| `AMUX_SANDBOX_IMAGE` | A folder, by its whole path, with a `disk` and a `kernel`. Or a published version, `ghcr.io/amuxhq/sandbox@sha256:…` |
| `AMUX_SANDBOX_AMUX` | The file that is amux inside, an ARM Linux program. A build that is no release needs it, since no manifest names one for it |

The image is what a run of the workflow leaves, whether it published or not. amux
for ARM Linux is built on the build host, from any computer that reaches it:

```sh
gh run download <run> --name sandbox-mac --dir /tmp/image
zstd -d --rm /tmp/image/*.zst
scripts/buck2 build '//crates/amux:linux-release[binary]' \
  --target-platforms root//build/platforms:linux-arm64-shipping-release \
  --out /tmp/amux-linux-arm64

just build
amux server stop
AMUX_SANDBOX_IMAGE=/tmp/image AMUX_SANDBOX_AMUX=/tmp/amux-linux-arm64 amux server start
amux setup sandboxes
```

Unpacked so, the disk takes about 14 GB, as `zstd` fills the smaller gaps; a Mac
that fetches it leaves them out. A nightly's build job leaves `amux-linux-arm64`
among its files too. On ARM Linux with Docker, `sandbox/build.sh` and then
`sandbox/disk.sh <folder>` make the same image, and a sandbox is such a
computer.

`vmd-proof` holds sandboxes without a daemon. `$VMD_SOCKET` is `service.sock` in
the folder they are in, for every other command of it
([the list](SANDBOX_COMPUTERS.md#trying-it-on-a-computer)):

```sh
vmd-proof mac-on /tmp/sandboxes /tmp/image 16 60
vmd-proof mac /tmp/sandboxes /tmp/image .wt/build/amux /tmp/amux-linux-arm64   # until it is stopped
```

`just live sandboxes device <keys file>` makes the checks every provider passes,
with a line `device: /tmp/sandboxes/service.sock` in the file.
`AMUX_TEST_MAC_SANDBOXES=/tmp/sandboxes` lets the ignored test that uses a
computer's machines as a paired device does
(`sandbox_computers::a_computers_machines_are_used_over_the_link_to_it`) use a Mac's.

Two stories are told with whole sandboxes on this Mac, from a chat's first
message on: how long ten take to start and to wake, and what becomes of eight
that build at once in 16 GB. They need pretend agents on the image, and nobody
signed in anywhere:

```sh
just live sandbox-stories pack --arm any-certificate.pem /tmp/pack.tgz
echo "device: /tmp/sandboxes/service.sock" > /tmp/keys
echo '{"pack": "/tmp/pack.tgz", "provider": "device", "keys": "/tmp/keys",
  "times": "/tmp/times.txt"}' > /tmp/ground.json
just live sandbox-stories run /tmp/ground.json \
  spec_this_computer::an_image_with_pretend_agents_is_made
cp -Rc /tmp/sandboxes/store/copies/stocked /tmp/image   # turn on again with this one
just live sandbox-stories run /tmp/ground.json \
  spec_this_computer::ten_start_from_the_copy_and_wake_from_sleep
```

The one of eight wants `"by_hand": true` in that file, so that sandboxes sleep
when a person's would. What each held, how it stood and what macOS said of its
memory is in the file `times` names, once a second.

`vmd-proof cycles` and `cuts` have databases sleep and wake while the service, or
everything, is killed; `$VMD_KILL` is a script that does it, given the name of
the unit it is on a Linux computer. `vmd-proof sleep-all` is what amux does as it is
stopped.

### Soaking the engine

What only shows after hours, or when the Mac is busy, is looked for by hand:

```sh
just soak-mac 120          # for two hours
just soak-mac 120 1798     # everything each machine did with that seed, again
```

Four sandboxes start from the published image, each with a database at work, a
counter that runs and 100 MB of noise in memory. Each then does the next thing
at random: write a file with every processor busy, fill up to half of its memory
while it goes on, sleep and wake, keep a copy of itself, be deleted and made
anew, from the copy or from the image. After a wake it must be the same boot,
the counter must run on, the database and the noise must be whole, and every
file must be what was written, first by what is in memory and then by the disk.

It prints the seed first, then every step. Something wrong ends it, with the
machine, the step, the seed and the last lines of each machine's console and
engine. The seed gives each machine the same steps in the same order; when they
meet those of the others is up to the Mac.

The sandboxes are in `.wt/soak/machines`, apart from amux's own, may take 10 GB
of memory and 80 GB of disk, and are deleted with the image as it ends, also
after Ctrl-C. If it was killed, the next run deletes them first. The two variables
above count here too: `AMUX_SANDBOX_IMAGE` saves the download. Run `just soak-mac`
after a change to `mac-vm`, `vm-devices` or how `vmd` sleeps and wakes a machine.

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
