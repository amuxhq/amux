# sandbox-fakes

A pretend provider, as awkward as the real ones: its machines are real daemons
in folders.

A person's own computer or Mac needs no second pretence of its service: the real
one ([`vmd`](../vmd/README.md)) runs on a pretend computer, whose machines are
such folders (`src/pretend_host.rs`). `src/pretend_computer.rs` adds what is
root's there, a `sudo` and the facts found on it, and starts the service. So
sleep, waking, copies and limits are the real ones in every story told on it.
What a real one adds is Firecracker, or a Mac's engine, and a kernel.

Its tests put each adapter through one set of checks (`src/checks.rs`) twice:
against a stand-in for its provider that has the provider's traps, and, by
hand, against the real one. What that answered is kept in `tapes/`, call by
call, and the tests hold the adapter to it.
