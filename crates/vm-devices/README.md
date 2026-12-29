# vm-devices

What a Linux virtual machine on a Mac finds in place of hardware: its disks,
its sockets to the Mac, a console, random numbers, a way to give memory back,
the call that starts and stops processors, and the description of it all that
the kernel reads as it starts. `crates/mac-vm` runs it.

Nothing here knows about macOS or has a thread, a clock or a file. Each device
takes what Linux wrote to it and answers what it wants done, so all of it runs
in a test, and there is no unsafe code.

## Rules

- **Linux is not trusted.** Whatever it writes to a ring or a register ends in
  an answer or in the device saying that it is broken, never in a panic, a
  read outside its memory, or work without an end.
- **Every table has a fixed size**: 1,024 connections, 128 KB held for each,
  256 places in a ring. There is no queue that grows with what Linux does.
- **Nothing under way is saved.** Disks finish first, and connections are
  gone after a sleep: Linux is told so, and everything on the sockets waits
  until it has heard. So what is saved is small and has no half-done work in
  it.
- **What is saved is checked**: a version and a checksum over all of it.
  Whatever changes what is saved, or what is said between a machine and the
  Mac (`network`), changes `VERSION`. A machine saved by another version starts
  from its disk.

## The simulator

`tests/` plays Linux against the devices from a seed: a disk whose reads and
writes finish in any order and sometimes fail, a machine and a Mac that dial,
send, stall and hang up at once, sleeps in between, and rings with anything
in them. A run is the same every time for the same seed.

```sh
just test //crates/vm-devices:                       # what every change runs
FIRST=5000 SEEDS=1000 scripts/buck2 run //crates/vm-devices:integration
SEED=8123 scripts/buck2 run //crates/vm-devices:integration   # one again
```

Every night runs 10,000, others each night ([Deep checks](../../docs/CI.md#deep-checks)).
