# vm-core

What [`vmd`](../vmd/README.md), the service that holds a computer's virtual
machines for sandboxes, decides, on Linux and on a Mac. Pure functions, given
what was found and the time:

- `next` says the one step that brings a machine closer to awake or asleep,
  from its files and its process. There is no record of steps under way: a
  service that was killed halfway looks again and carries on from what is
  there.
- `limits` says whether another machine may start (`admit`), what to do when
  memory or the disk gets tight (`relief`, `disk_relief`), who goes on first of
  those that were stopped for that (`next_to_go_on`), and how large the file
  machines are in has to be (`pool`). All of it goes by what machines really
  hold: what they hold together, and the most any single one could still grow,
  must fit.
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
Those of the limits run a computer for a while from a seed: machines that idle,
build and link at 3 GB/s, a slow disk, and its person's own programs growing. No
limit is reached while one grows, there is always room to save all, the last one
awake and one that is looked at are never stopped, whoever was stopped goes on,
and nothing changes twice in a minute.
