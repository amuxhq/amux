# Sandboxes on a server

*For anyone changing how a person's own Linux server holds sandboxes: the
root service, its machines, and what survives what.*

Each sandbox on a server is a virtual machine run by Firecracker. An agent has
the run of its machine and starts Docker in it, so a container would be too
thin a wall. Three parts share the work:

- `vm-core` decides, from what is seen of one machine, the next step for it,
  and whether another machine fits. It does nothing itself.
- `vmd` is the root service, `amux vmd`. It does the steps, and answers
  `MachineService` on `/run/amux-vmd.sock`, which only the server's own amux
  may open.
- The server's ordinary daemon passes `MachineService` calls from paired
  devices to that socket unread, and says beside each where the profile takes
  links. It runs agents, so it never has root.

`sandbox-providers`' `Server` is the other end: `MachineService` as one more
sandbox provider.

## Turning it on

`amux setup sandboxes` asks for root, checks the server (x86-64, KVM, systemd, cgroup
version 2), asks for the memory and disk sandboxes may take, and installs:

| Where | What |
| --- | --- |
| `/usr/local/libexec/amux` | A copy of amux that only root can change, and Firecracker |
| `/var/lib/amuxvm` | The settings, the image and every machine |
| `amux-vmd.service` | Runs `amux vmd` |
| user `amux-vm` | What Firecracker runs as |

Running it again changes the limits and takes up the amux it is run from;
updating amux does not change the copy root runs. `--off` stops everything and
removes all of the above, sandboxes included.

Disks are cloned whole, which takes a filesystem with reflinks. Where the
server's has none, one file of the chosen size is formatted as XFS and mounted
at `/var/lib/amuxvm/store`. It is allocated in full, so that nothing else on
the server can fill the room machines count on.

## The image

`sandbox/` makes an ordinary container image, the same one for every provider
that takes an image. `vmd` downloads the one named in `sandbox/image.txt` by
digest, unpacks it into a disk, and takes Ubuntu's kernel out to start
machines with. amux, Claude Code and Codex come on a second, read-only disk
the server makes, so a newer amux needs no new image; a machine takes the
newest one when it starts from disk.

## One machine's steps

A machine's folder is all that is known of it: `disk`, `memory/` when it has
been saved, `disk.before` while it wakes. Every operation and every recovery is
the same loop: look at the folder and the process, ask `vm-core` for the next
step, take it. There is no journal of steps, so a service killed anywhere goes
on from what it finds.

**Sleeping:** stop writes to the disk, pause, write memory to a new folder,
swap it with the old one, end the process. Firecracker writes only the pages
in use, over a clone of the last memory file.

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
| The server restarts while a machine is asleep | Kept, if the kernel, Firecracker and processor are the same | Kept |
| The server loses power while a machine is awake | Start again | As after a power cut on any computer: what was synced |
| Memory can't be saved or loaded | Start again | Kept |

## Limits

Each awake machine counts for its full memory. When the next one doesn't fit,
the caller is told that another must sleep first. It also has to fit in what
the server has left beside its other programs at that moment, with half a GB
to spare. Programs that grow later can still use the memory up; the kernel then
kills something, and a machine it kills starts from its disk when next woken. Memory files of machines
asleep for over a day are dropped, oldest first, when disk is short; those
machines then start from disk.

A tenth of the disk is kept free besides, for running machines to go on
writing to. When half of that is gone, every awake machine is put to sleep,
while there is still room to save them: a full disk would fail under all of
them at once, whichever filled it. None wakes until something is deleted.

## Network

Each machine has a link of its own to the server and a private address. It
reaches the internet and nothing else: not the network the server is on, not
another machine, and of the server only what the next section says. Names are resolved by the server's own
resolver, through an address on the machine's link.

## The line to the server's amux

A sandbox here links to the amux on its server, and the person's devices reach
it through that link, which a paired host forwards on any plan. Nothing listens
on a network for it: the sandbox runs `socat` to port 1026 of its server over
vsock, the socket Firecracker puts between the two. The connection comes out
as a file in that machine's folder, so which machine calls follows from where
it calls, and `vmd` copies its bytes to the `link.sock` of the profile that
made or last started the machine. What is on it proves itself there, as any
paired host does ([The link socket](PROTOCOL.md)).

- `vmd` runs as root and is told by the server's amux where that socket is. It
  passes nothing to a socket another user listens on.
- A machine has four connections open at most; it needs one.
- A sleeping machine's connections end. The sandbox closes its links before
  it sleeps, and dials again when it wakes.
- When `vmd` or the server's amux restarts, the link ends and the sandbox
  dials again, after a second at first and then more slowly.

With Pro a sandbox is on the relay too, with a token as on any provider.
Without, none is asked for, and it is told one as soon as the account pays.

## Trying it on a server

`vmd-proof` (`crates/vmd/src/bin`) is not shipped. On a server with sandboxes
on, `vmd-proof cycles` puts machines to sleep and wakes them while it kills
the service at random; `cuts` kills everything at once; `many` keeps many
asleep; `fills` has one machine fill the disk beside a busy one. In
`crates/node`, `sandbox_accounts::a_servers_machines_are_used_over_the_link_to_it`
is ignored elsewhere and goes the whole way a device does.

The checks and stories every provider is held to run against a server too
([Trying it for real](SANDBOXES.md#trying-it-for-real)). They ask `vmd`
directly, so bring its socket to this computer, as the account that ran
`amux setup sandboxes`, which is the only one that may open it:

```sh
ssh -N -L /tmp/vmd.sock:/run/amux-vmd.sock <server>
```

Give that path as the provider's key, on a line `server: /tmp/vmd.sock` in the
file of keys. Then:

```sh
just live sandboxes server <file of keys>
```

For the stories, `"provider"` is `server` in the file that names what they
need. Allow sandboxes at least 5 GB of memory. Run
`amux setup sandboxes` again with the amux being tried first: `vmd` is part of
what is tested, and the pack only changes what runs inside the machines.

A build that isn't a release has no image in `sandbox/image.txt`. Build one
with `sandbox/build.sh`, push it to a registry the server reaches, and name it
with `amux setup sandboxes --image`.
