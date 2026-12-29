# workspace-core

The workspace lifecycle as one function of its state and an input. A
workspace is where an agent runs: a plain folder, a git worktree this host
made, or the checkout a sandbox is for. `Workspaces::step` takes what happened
to a workspace's members (one was created in a new workspace or added to an
existing one, is about to launch, was deleted with or without consent to
discard its changes) and what each job it asked for came back with. It says
which jobs to run: make the workspace or delete it. It also says when a member
may launch. Running the jobs, and resolving a folder to its workspace, belong
to the driver.

Per workspace it holds only what amux decides: the kind and id, whether this
host made it, its members and which wait to launch, whether a delete gave
consent to discard, and whether it is being made or deleted.

The rules it enforces:

- a member launches only in a workspace that exists and is not being deleted;
- only workspaces this host made are deleted;
- a workspace is deleted once, after its last member is, and with its changes
  discarded only once a member's delete gave consent while every other member
  was its descendant, following it by the family rule: a delete agrees to lose
  no one else's work. A delete the backend refuses means the workspace is kept
  and is no longer this host's.

A restarted daemon starts a fresh core. It adds each member as it resolves
the member's folder, and then sweeps the workspaces this host owns on disk:
each one without a member is deleted, keeping its changes.

`needs` is a rule beside the lifecycle: which of the files Git ignores a
project needs to run, by the list it keeps or else its `.env` files, and which
of them are not to be handed over unasked because they open production. A new
worktree is given the first, and a person sharing files with their sandboxes is
offered them.

`latest` says how long a start from the default branch waits for a fetch.

The core does no IO and reads no clock, and it has no step budget of its
own: the daemon core composes it, runs it inside its own step and checks
`Workspaces::check_invariants` at the end of that step. The model
`WorkspaceLifecycle` in `crates/models` explores it over a world of agents,
edits, failures and restarts.
