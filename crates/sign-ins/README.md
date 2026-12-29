# sign-ins

A computer's coding tools are signed in from any of its person's devices, and a
sandbox works with sign-ins its person made for sandboxes and never holds what
could sign them out elsewhere. This crate is the part of both which only reads
and decides:

- `pass`: how long Codex's pass lasts, and when the computer that owns the
  sign-in gets the next one.
- `screen`: the page, code, token and last words in what a program's sign-in
  prints, whichever program it is. None but Codex's has an output for programs.
  Where a fixture is a real screen, its codes and links are replaced.
- `inside`: the files and variables a sandbox gets for the sign-ins it has.
- `keys`: the API keys an agent's environment holds.
- `version`: the version in what a program prints, and which of two is newer.

`agent::sign_in` runs the programs, `sandbox-guest` writes what `inside` says,
and `node` keeps the results in the list a person's devices share.

Codex's server says its pass and not the `id_token` beside it in its file, so
`pass` writes it there too. Codex reads the account and plan from that
token, and the pass has the same claims.

| Program | What a sandbox gets | Why not more |
|---|---|---|
| Claude | The year-long token `claude setup-token` makes, or an API key | |
| Codex | The pass, good for about ten days, or an API key | Codex's sign-in also holds what gets the next pass. That changes at every use, so a second machine using it would sign the first out |
| GitHub | The token | It reaches every repository its person can |
| Antigravity | The file `agy login` wrote for sandboxes, or a Gemini key | Google's sign-ins don't change as they are used, so all may share one |
| Grok | The file `grok login` wrote for sandboxes, or an xAI key | It holds what gets the next pass, which may change at every use: see below |
| OpenCode | The API keys it reads | It has no sign-in of its own to make |

## Whether sandboxes may share one sign-in

`wire::agents::Provider::in_sandboxes` says it of each agent: `Shared` by all,
`Renewed` by one device that hands out passes, or made in `Each` sandbox.
Antigravity's and Grok's are `Shared`, which holds for as long as a second
machine's use doesn't end the first's.

To change one to `Each` is that value alone: the chat's Sign In then signs in
inside the sandbox, and sandboxes are given nothing for it. To change one to
`Renewed` also takes what gets its next pass, as `pass` does for Codex, and
leaving the renewing part out of the file `inside` writes.
