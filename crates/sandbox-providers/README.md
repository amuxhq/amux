# sandbox-providers

The accounts and computers sandboxes run on, each behind `SandboxProvider`: one
plain request for each call, with nothing retried, waited for or remembered.
It knows nothing of chats or repositories. What to call and when is
[`sandbox-core`](../sandbox-core/README.md)'s.

What boat, Sprites, E2B and a person's own computer each do, how to check an
adapter on a real account and how to add one are in
[sandboxes](../../docs/SANDBOXES.md).

`sandbox_fakes::checks::check` makes the same checks of every provider: the
pretend one, an adapter before a stub of its HTTP API, and the real one. It
deletes what carries its mark whatever comes of it. `check_refused` is for an
adapter given a key the provider does not know. Print what they answer: it
names each check, and what was wrong.
