# vmd

The root service that holds a Linux server's virtual machines for sandboxes,
and turning it on and off. It decides nothing about a machine's next step
itself: that is [`vm-core`](../vm-core/README.md). How the whole works is in
[Sandboxes on a server](../../docs/SANDBOX_SERVERS.md).
