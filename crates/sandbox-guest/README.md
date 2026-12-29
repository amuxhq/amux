# sandbox-guest

What runs only inside a sandbox: putting what a device gives it in place, and
getting the repository ready. It does not know which provider it is on.

`programs` has the agents there that the sandbox is for: a machine may come
without any, and each is installed by its maker's own installer.

`sign_ins` puts the sign-ins it was given where each agent, Git and `gh` look. A
file of an agent's that it has changed since, as it does when it gets its next
pass, stays until another sign-in is given. Variables go in one private file (`agent_dir::given`) that every agent,
terminal and script reads as it starts, so a sandbox told of a new sign-in
needs no restart, and no secret is in an agent's spec. `prepare` is run once
for a disk and writes nothing secret; `apply` is run after every start of the
machine, and with nothing given leaves nothing behind.

`files` puts the files shared for the repository in its checkout when they
change, so an agent's own edit of one survives a wake.

`scripts` finds what sets a repository up, runs it, and says by a hash of its
lockfiles whether it has to run again. `secrets` says what is secret among what
the sandbox was given, which no script proposed for others may have in it.
