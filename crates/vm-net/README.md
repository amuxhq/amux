# vm-net

The network of a virtual machine on a Mac, from inside it. The machine has no
network card; this program has the Mac open every connection.

`set-up` gives the system an address and a route on an interface that goes
nowhere, and has the kernel hand each TCP connection and UDP datagram that
would leave to this program, whichever program or container it is from. For
each it dials the Mac, says where it was going, and passes on what comes. What
is said is in `crates/vm-devices/src/network.rs`.

- Names go to `10.213.0.1`, which the Mac answers as whoever it asks for names
  itself would.
- Connections inside the machine, and between its containers, never come
  here.
- After a sleep every connection that left is over, as if the network had gone
  for a moment.
- Nothing but TCP and UDP leaves, so `ping` hears nothing.
- A program finds out that nobody took its connection a moment after it seems
  to be made, as the kernel has to take it before the Mac can try.
