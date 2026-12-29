# vmd

The service that holds a computer's virtual machines for sandboxes, and turning
it on and off: on a Linux computer root's, with Firecracker (`host.rs`), and on a
Mac a part of the person's own daemon, with amux's own engine (`mac.rs`). It
decides nothing about a machine's next step itself: that is
[`vm-core`](../vm-core/README.md). How the whole works is in
[Sandboxes on your own computer](../../docs/SANDBOX_COMPUTERS.md) and
[Sandboxes on a Mac](../../docs/MAC_SANDBOXES.md).
