# sandbox-guest

What runs only inside a sandbox: what is done to the machine it is, with
nothing of the daemon there. What a sandbox decides and says, and its agents, are
`node::sandboxed`'s. It does not know which provider it is on.

`told` keeps what a device told the sandbox, for the daemon that starts there
next. `disk` says where things are on the machine. `clean` takes a person's
things off a disk that later sandboxes are to start from.

`checkout` clones the repository and checks it out for the task, and finds what
of the work on the machine no remote has. `instructions` is what every agent is
told of the machine, after its person's own instructions (`personal`).

`memory` ends the program Linux would end first before the machine runs out, so
that it goes on answering. `connections` closes what the machine's programs have open before
it sleeps, since the other end will have dropped it by the time it wakes.

`programs` has the agents there that the sandbox is for: a machine may come
without any, and each is installed by its maker's own installer.

`sign_ins` puts the sign-ins it was given where each agent, Git and `gh` look. A
file of an agent's that it has changed since, as it does when it gets its next
pass, stays until another sign-in is given. Variables go in one private file
(`agent_dir::given`) that every agent, terminal and script reads as it starts,
so a sandbox told of a new sign-in needs no restart, and no secret is in an
agent's spec. `prepare` is run once
for a disk and writes nothing secret; `apply` is run after every start of the
machine, and with nothing given leaves nothing behind.

`files` puts the files shared for the repository in its checkout when they
change, so an agent's own edit of one survives a wake.

`scripts` finds what sets a repository up, runs it, and says by a hash of its
lockfiles whether it has to run again. `secrets` says what is secret among what
the sandbox was given, which no script proposed for others may have in it.
