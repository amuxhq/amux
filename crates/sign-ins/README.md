# sign-ins

A sandbox works with its person's Claude, Codex and GitHub sign-ins, and
never holds what could sign the person out elsewhere. This crate is the part
of that which only reads and decides:

- `pass`: how long Codex's pass lasts, and when the computer that owns the
  sign-in gets the next one.
- `screen`: the page, code and token in what `claude setup-token` and
  `gh auth login` print. Neither has an output for programs. The fixtures are
  real screens, their codes and links replaced.
- `inside`: the files and variables a sandbox gets for the sign-ins it has.
- `keys`: the API keys an agent's environment holds.

`agent::sign_in` runs the programs, `sandbox-guest` writes what `inside` says,
and `node` keeps the results in the list a person's devices share.

Not seen working with a real sign-in: Codex's server says its pass and not the
`id_token` beside it in its file, so `inside` writes the pass there too. Codex
reads the account and plan from that token, and its source reads the same
claims from the pass.

| Program | What a sandbox gets | Why not more |
|---|---|---|
| Claude | The year-long token `claude setup-token` makes, or an API key | |
| Codex | The pass, good for about ten days, or an API key | Codex's sign-in also holds what gets the next pass. That changes at every use, so a second machine using it would sign the first out |
| GitHub | The token | It reaches every repository its person can |
| Other agents | The API keys they are started with | Their own sign-ins may break when copied |
