# sandbox-fakes

A pretend provider, as awkward as the real ones: its machines are real daemons
in folders.

Its tests put each adapter through one set of checks (`src/checks.rs`) twice:
against a stand-in for its provider that has the provider's traps, and, by
hand, against the real one. What that answered is kept in `tapes/`, call by
call, and the tests hold the adapter to it.
