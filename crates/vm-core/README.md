# vm-core

What `vmd`, the service that turns a Linux computer into a place for
sandboxes, decides. Pure functions, given what was found and the time:

- `next` says the one step that brings a machine closer to awake or asleep,
  from its files and its process. There is no record of steps under way: a
  service that was killed halfway looks again and carries on from what is
  there.
- `admit` says whether another machine may start within the memory and disk
  the person allowed, and which old memory files to drop to make room.
- `Computer` says whether a computer can hold sandboxes at all, or the first
  thing in the way, and what to offer them of it, from what any account there
  may read. `State` is what root's part leaves for those accounts to read.

A sleeping machine is its disk and, as a bonus, its memory in a file. The
rules that keep both whole:

- **A memory file is loaded once.** After a load the disk moves on, and the
  same memory loaded again would ruin it. The file is marked used, on disk,
  before it is loaded.
- **The disk is cloned before a load,** and the clone is dropped only once
  the machine has answered. A clone beside a used memory file therefore
  means a wake that never finished: the clone goes back, and the machine
  starts from its disk.
- **The network is shut until the clone is gone,** so a wake that is undone
  has reached nobody.
- **Killing the service loses nothing.** The machine's own process lives on,
  and every step can be carried on from.

The tests walk every order of steps, crashes, power cuts and failed loads.
