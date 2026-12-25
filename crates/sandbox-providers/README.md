# sandbox-providers

The accounts and servers sandboxes run on, each behind `SandboxProvider`: one
plain request for each call, with nothing retried, waited for or remembered.
It knows nothing of chats or repositories. What to call and when is
[`sandbox-core`](../sandbox-core/README.md)'s.
