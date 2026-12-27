# sandbox-guest

What runs only inside a sandbox: taking what a device says it should be,
getting the repository ready, whether it is busy, and going to sleep. It does
not know which provider it is on.

`sign_ins` puts the sign-ins it was given where Claude, Codex, Git and `gh`
look. Variables go in one private file (`agent_dir::given`) that every agent,
terminal and script reads as it starts, so a sandbox told of a new sign-in
needs no restart, and no secret is in an agent's spec. `prepare` is run once
for a disk and writes nothing secret; `apply` is run after every start of the
machine, and with nothing given leaves nothing behind.

`files` puts the files shared for the repository in its checkout when they
change, so an agent's own edit of one survives a wake.

`scripts` finds what sets a repository up, runs it, and says by a hash of its
lockfiles whether it has to run again. `disk` looks through a whole disk for
the secrets the sandbox was given, before that disk is kept for others.
