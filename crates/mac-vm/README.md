# mac-vm

Runs one Linux virtual machine on a Mac with Apple silicon, and puts it to
sleep with its programs running. It is what a sandbox on a Mac is in; on a
Linux computer that is Firecracker (`crates/vmd`).

One process is one machine. It is started on a folder:

```text
machine.json     processors, memory, kernel, its arguments, and the drives
api              what to say to it: state, pause, resume, save, load
vsock            dial this and say `CONNECT <port>` to reach a program inside
vsock_<port>     where a program inside that dials the Mac on <port> comes out
console          what the system inside printed, the last of it
pid              which process it is
```

## How it is made

- **Hypervisor.framework** runs the processors, one thread each, and has the
  interrupt controller and the timers (macOS 15). Everything else is in
  `crates/vm-devices`.
- **Nothing runs while the machine is idle**: its processors wait in the
  kernel, and one thread waits for sockets.
- **A sleep writes what changed.** The machine's memory is a private mapping
  of the file it last slept in, and macOS keeps track of which pages of such a
  mapping are its own now. So a machine that woke reads its memory as it needs
  it, and nothing is watched while it runs to make the next sleep short. The
  first sleep writes every page that was ever touched and isn't zero.
- **Memory that Linux frees goes back to the Mac**, in blocks of 4 MB or so,
  as Linux reports them. Only taking the pages out of the machine and putting
  fresh ones there frees them.
- **There is no network card.** `crates/vm-net` runs inside, takes every
  connection and datagram that would leave, and asks for it on a socket. The
  process opens it as any program on the Mac does, so none of this takes root,
  a VPN on the Mac is used, and which addresses may be reached is decided out
  here: the internet, and not this Mac or the networks it is on.

## Trying it

A program has to be signed with the right to run machines before macOS lets
it. [Sandboxes on a Mac](../../docs/MAC_SANDBOXES.md#trying-it-on-a-mac) says where to
get a disk and a kernel.

```sh
scripts/buck2 build //crates/mac-vm:mac-vm-bin --out /tmp/mac-vm
codesign -s - --entitlements crates/mac-vm/hypervisor.plist /tmp/mac-vm
/tmp/mac-vm <folder>
```

macOS remembers a file's signature: copy a new build to a new name instead of
over the old one, or it is killed as it starts.
