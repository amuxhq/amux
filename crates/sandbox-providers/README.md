# sandbox-providers

The accounts and servers sandboxes run on, each behind `SandboxProvider`: one
plain request for each call, with nothing retried, waited for or remembered.
It knows nothing of chats or repositories. What to call and when is
[`sandbox-core`](../sandbox-core/README.md)'s.

## Checking one

`sandbox_fakes::checks::check` makes the same checks of every provider: the
pretend one, an adapter before a stub of its HTTP API, and the real one. It
makes two machines, starts them about six times between them, and deletes
what carries its mark whatever comes of it. `check_refused` is for an
adapter given a key the provider does not know. Print what they answer: it
names each check, and what was wrong.

On its owner's account a provider is checked with
`just live sandboxes <provider> <file>`, the key being on the file's line
`<provider>: <key>`. That starts machines about eight times, and what it
costs is the owner's.

## boat

A machine is found by its labels, `amux-name` above all, since one made from
another takes labels as it is made and a name only afterwards. Its own `boat`
command works in the shell of the machine's user alone, where boat keeps the
machine's key; the daemon is a service of root's, so it goes through
`runuser -l user`. Every stop is exact: any other leaves out what a database
wrote through memory. A copy is a stopped machine, because boat saves disks
by name only on its dearer plans, and such a copy is cleared if it is left
for more than fourteen days, as any stopped machine is.
