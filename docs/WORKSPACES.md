# Workspaces

*For developers changing where agents run: the folders agents work in, and the git worktrees amux makes and removes for them.*

A **workspace** is where an agent runs. Every agent is a member of one, and a
workspace amux made lasts while any member does.

## Kinds

A workspace is named on its host by its kind and its root, a canonical path on
that host. Among every device's workspaces it is named by its [id](#its-id).

| Kind | What it is |
| --- | --- |
| `folder` | A plain folder, a repository's own working tree, or a worktree somebody else made: a person, another program, or another profile. Never made or removed |
| `git` | A git worktree this host made |
| `checkout` | On a sandbox, the checkout the machine is for. Made once, and gone only with the machine |

An agent's workspace is a function of its folder, which is fixed when the
agent is made, so nothing about it is stored for the host's own agents. The
daemon resolves the folder from what is on disk, in this order: one inside a
git worktree this host made is in that worktree; one inside a repository is in
a `folder` workspace at the working tree's root, so `~/src/app` and
`~/src/app/lib` share one; anything else is a `folder` workspace of its own. A
folder that no longer exists is a `folder` workspace at its path as written.
Workspaces do not nest: a worktree inside a repository is a workspace of its
own. Families are independent of workspaces: a child started in its parent's
folder shares its parent's workspace, and one started in a new worktree is a
member of that. A provider subagent (one Claude's Agent tool or a Codex child
thread starts inside its parent's process) is the exception to "every agent":
it is in its parent's folder but no member, since it has no process to launch
and goes with its parent, so it never keeps or removes a workspace.

`CreateAgentRequest.new_worktree` (`amux new --worktree`, **New Worktree** in
the apps) asks for a new one. It is a plain git worktree everywhere.

## Its id

Clients and previews derive a workspace's `id` from `(host_id, folder)`: a
UUID v5 whose namespace is the host's id and whose name is the agent's folder
(`wire::workspace_id` in [`crates/wire/src/lib.rs`](../crates/wire/src/lib.rs)).
Nothing is stored or sent on `Agent` for it. Previews key a workspace's web
data and name by it ([tunnels](TUNNELS.md#naming)), and terminals address
shells by `(host_id, folder)` directly ([terminals](TERMINALS.md)), so agents
in the same folder share one preview and terminal set while distinct
subdirectories of a monorepo stay separate.
  restarts and store resets, with nowhere to keep it for folders amux never
  made and no race to mint it. The kind adds nothing, a root being one kind
  at a time. Agents in a repository's own checkout share one `folder`
  workspace, so they share its id.
- **Opaque, and owned by its device.** Only the owning host computes it, in
  that one function nothing outside the module calls; every other device
  and client reads it from the row and never derives it, as the proto
  comment says. How a host comes by it may change without notice: a later
  move to stored, random ids is a plain migration, seeding the table with
  the current hashes so that no id changes.
- **A row without one gets no preview:** a workspace still
  `creating` offers none until it is made. A provider subagent, which is no
  member, previews in its parent's workspace, by its parent's row.

The entry's path field is `root` (field 2), which was called `id` before the
UUID existed; inside `workspace-core` and daemon-core the root is still the
`id` of a workspace's `Key`, which never leaves its host.

## Who made it

Which host made a worktree is recorded with it, on disk, so it survives a
store reset and a downgrade: `amux-owner` in the worktree's private git
directory (`<repository>/.git/worktrees/<name>/amux-owner`) holds the host's
id. git removes it with the worktree, and it is never part of the working
tree. It names the host because one installation runs several profiles, each a
host with its own store, and they share one worktrees folder.

Only a worktree this host made is ever removed by it. One without a marker, or
with another host's, is hand-made to this host: it runs agents there and
nothing more.

A worktree whose marker cannot be written is undone at once, with the branch
its make created: unmarked, nothing would ever remove it, and its branch would
block the name.

## Creating

A create in a new workspace writes the agent's row first, so every client
lists the agent at once, however long a fetch and a checkout take:

1. **Plan, before any row.** The worktree is planned without the network: its
   path is `<installation>/worktrees/<repository>/<name>` on a branch
   named `<name>`. The name is the agent's. One whose branch or folder is
   taken gets the next free suffix, as a name another agent holds does, up
   to sixteen tries. A folder outside a repository, or one with no branch
   checked out to start from, fails the call with no agent made.
2. **Write the row** at the workspace's final folder, its entry saying
   `creating`, and answer the call with it.
3. **Make the worktree** in the background.
4. **Launch the process.**

`NewWorktree.start_from` says where the new branch starts: the repository's
default branch, another branch, or a pull request, each fetched from
`origin` as the workspace is made. How long that is waited for is one rule
for worktrees and sandboxes
([`start.rs`](../crates/node/src/workspaces/start.rs)):

- **The default branch, for three seconds.** Then the work starts from what is
  there while the fetch finishes behind. None is made while the last one is
  under ten minutes old, which `amux-fetched` in the repository's git
  directory says. Most work starts here, and the last few commits rarely
  matter to it as much as beginning at once.
- **A branch or pull request that was named, until it is there,** for up to a
  minute: it is what the work is about.

A fetch moves only refs of `origin`'s and of amux's own, so one that ends
late changes no file under a running agent. A branch that cannot be fetched
starts from what was fetched last or the repository's own, and one that was
named and has commits not pushed yet starts from those. A pull request is kept at
`refs/amux/pull/<number>`, so its commits do not count as the new branch's
own when the workspace is removed.

`HostService.ListStartPoints` answers what there is to start from
([`node/src/start_points`](../crates/node/src/start_points/mod.rs)). A checkout
answers first with what git knows there, asking nobody: branches by the date of
their newest commit, which of them are checked out, and the commits `origin`
has not got as of the last fetch. GitHub's answer follows, joined to it: branches
pushed since, which of the checkout's are gone from `origin`, and the open
pull requests. GitHub cannot sort branches by date, so its newest come from
the repository's recent pushes, and a branch it says nothing of comes last, by
name. The list stops at the newest 300 branches and thirty pull requests;
anything else is typed.

GitHub is asked with the sign-in sandboxes have, or with none, which reads a
public repository up to a small number of times an hour. It is never asked with
the sign-in of the host's own `gh`. Failing checks are known only with a
sign-in, because the API that tells of them answers nobody else.

A pull request is from outside when its branch is in another repository than
the one it is for. Its code runs as soon as a worktree or a sandbox is set up,
so the apps and the command line ask a person before starting from one, and
from one the list does not hold.

Without `start_from`, a new worktree branches from what the creating
folder has checked out. A child spawned from its parent's
branch therefore shares its parent's history, and the parent merges the
child's branch straight back. Uncommitted changes in the creating folder are
never carried over.

While the workspace is made, messages wait in the agent's lane (without the
five seconds a live row's process otherwise has to connect), and so does a
stop or a delete. The agent's chat is caught up from the moment its row is
written, rather than at its process's Hello as for an agent launched at once:
nothing is in its journal yet, so a client takes a message straight away
instead of saying it is catching up for the seconds a fetch and a checkout
take. A workspace that cannot be made ends the agent as
`EXIT_CAUSE_COULD_NOT_START` with the reason, and a restarted daemon that
finds a row still `creating` ends it the same way. So the restart the daemon
makes to apply an experiment switch waits for every workspace job under way
for up to five minutes ([experiments](WIRE.md#experiments)),
while an update or `amux server stop` does not wait.

**A daemon that restarts** resolves each own agent's folder again, one job per
folder, and a launch asked for meanwhile waits for it. Then it lists the
worktrees it made on disk and deletes each one without a member, without
consent to discard (so a dirty one is kept and disowned), which covers a crash
between deleting a row and removing its worktree.

## Ready to work in

Git gives a worktree only what is in Git, and most projects do not run on that
alone. So as part of making a worktree, before its agent starts, the host
copies in the ignored files the project needs, from the repository's main
checkout on that machine. On a sandbox that is the sandbox's own checkout,
which already has the files its person shares.

**Which files** is one rule,
[`workspace-core`'s `needs`](../crates/workspace-core/src/needs.rs), and
the same one names the files a person may share with their sandboxes
(`FindFiles`):

- What `.worktreeinclude` at the checkout's root lists, in the form of a
  `.gitignore`. Folders may be listed. Claude Code, Codex and Conductor read
  the same file.
- Without one, `.env*` at any depth.
- Only what Git ignores counts. An ignored folder is looked into only for a
  line that names something in it by its path, so the `.env` files of packages
  in `node_modules` never count.

**How they are copied** ([`needs.rs`](../crates/node/src/workspaces/needs.rs)):
blocks are shared where the disk can, so a listed `node_modules` costs little.
What is in the worktree already stays. A link is not followed and not copied,
since writing through one would change the checkout. What the new branch does
not ignore is taken back, as the agent's next commit would publish it.

What was copied, and what could not be and why, is on the agent's row
(`Agent.worktree`), so every device says the same: `amux new --worktree`
prints it, and a chat begins with what is missing. A file that cannot be
copied never stops the agent from starting.

## Clearing build folders

A worktree stays, with everything in it, until its last chat is deleted. An
hour after everyone in a worktree this host made is settled, the host clears
its heavy build folders and nothing else. They are most of what a worktree
takes on disk, and the next install or build makes them again. Nobody is
asked or told, and nothing is stored: a restarted daemon looks again.

- **What goes** is a folder git lists as ignored (`git ls-files --others
  --ignored --exclude-standard --directory`), so nothing tracked is in it,
  whose name is on the short list in
  [`clear.rs`](../crates/node/src/workspaces/clear.rs): `target`,
  `node_modules`, `.venv` and the like. One inside another folder git lists
  as ignored stays (`notes/build` is notes), and so do links, and
  names people also give to results, such as `out`.
- **What stops it:** a member not settled, and an open terminal in the
  worktree. The terminal is looked at again an hour later, and so is `buck-out` while the project's Buck2 daemon runs: were it
  cleared, every build would fail until the daemon was killed. A sandbox's own checkout is never cleared: it goes with its machine.
- **No build finds half a folder.** Each leaves the worktree in one rename,
  into `amux-cleared` in its private git directory, and is deleted there. One
  that cannot be renamed stays whole. What a daemon that ended left in
  `amux-cleared` goes the next time.
- **An agent that wakes meanwhile** waits for the renames, not for the
  deleting. Settled again, its worktree is cleared again.

## Deleting

When the last member of a workspace this host made is deleted, the host
removes it if it is clean or a delete agreed to lose its changes. Otherwise
it leaves it on disk and clears its owner, so it is nobody's, in amux and on
disk.

- **The host decides what is clean** when it removes the workspace, never
  the totals on a row, which can be stale. It runs `git status
  --porcelain --untracked-files=normal --ignore-submodules=none`, so a
  repository's `status.showUntrackedFiles=no`
  cannot hide untracked files. Ignored files are not changes: build output
  goes with the worktree.
- **A branch goes with its workspace when it has no commits of its own,**
  meaning its tip is reachable from another ref (not counting its upstream
  or the stash). git records no start point and the base moves, so
  reachability is the only test that works. A kept workspace keeps its
  branch.
- **A file held for a moment does not keep a worktree** on Windows, which
  removes no file some process has open (a process just killed, or a git
  still reading there). Held in the worktree's git directory, `git worktree
  remove` removes nothing, and is asked again while the checkout and the
  git directory are both there, for up to the three seconds a removal
  waits. Without consent to discard, each try first checks the worktree is
  still clean: a change saved while the removal waits keeps it, disowned,
  as a change saved before would have. Held in the checkout, git removes the rest, and what is left is
  removed patiently. Still held after that, the worktree is kept with a
  warning.

Consent is `DeleteAgentRequest.discard_changes`; without it, changes are kept.
`amux rm --discard-changes` sends it. A delete's consent covers its own agent
and the members that follow it by [the family rule](PROTOCOL.md#the-family-rule),
so it counts only when every other member left in the workspace descends
from the deleted agent; daemon-core finds them by walking the rows' parent
links. It then holds until the workspace goes or gains a member, so a parent
deleted with consent still discards when its child, sharing the folder,
follows without it. Retention and the family rule never discard.

Retention, which deletes old settled chats when their history outgrows its
budget, takes a worktree with its last chat as any delete does, and nobody is
warned. Ignored files go with it. One with changed or untracked files stays
on disk, disowned.

Clients warn before they consent, with what the agent's host answers to
`AgentService.PreviewDelete`: whether this delete removes the workspace (its
host made it and no member outside the deleted agent's family is left in it),
the branch checked out there, how many commits only that branch holds (no
other branch, tag or remote-tracking ref, its own upstream aside), counted by
the same function the removal reads so zero is exactly when the branch goes,
the uncommitted totals against `HEAD`, and which of the files copied into it
are no longer the same as the main checkout's (Git ignores them, so it counts
no change). The host decides because it is the
host that removes: a row's totals cannot say what the branch holds (a line
committed and changed again uncommitted gives equal totals over a commit of
its own), and a merge made anywhere else takes the commits away without the
agent's row changing. Every client shows that one answer,
`ui_state::DeleteWarning` ([`fleet.rs`](../crates/ui-state/src/fleet.rs)):
checking while the host is asked, what goes once it answers, and unknown when
it could not be asked, in which case the delete carries no consent and a
workspace with changes stays. A confirmation captures what it showed when it
opened and sends consent only when that warning named changes, so a fleet
that changed meanwhile, or a check that failed, never discards work the
person was not shown.

## Where it lives

| Concern | Where |
| --- | --- |
| The lifecycle rules, as one pure step | [`workspace-core`](../crates/workspace-core/README.md) |
| Feeding it what happens to agents, holding launches until it allows them, resolving members at start | [`crates/daemon-core/src/workspaces.rs`](../crates/daemon-core/src/workspaces.rs) |
| The row-first create and its name suffixing | `begin_create` and `workspace_planned` in [`families.rs`](../crates/daemon-core/src/families.rs) |
| Which ignored files a project needs, and which of them no one hands over unasked | [`crates/workspace-core/src/needs.rs`](../crates/workspace-core/src/needs.rs) |
| What a worktree got and lacks, in words | [`crates/app-core/src/fleet/worktree.rs`](../crates/app-core/src/fleet/worktree.rs) |
| Planning, making, resolving and deleting worktrees | [`crates/node/src/workspaces/`](../crates/node/src/workspaces/mod.rs) |
| When a worktree's build folders are due, and which they are | `clear_due` in [`crates/daemon-core/src/workspaces.rs`](../crates/daemon-core/src/workspaces.rs), and [`clear.rs`](../crates/node/src/workspaces/clear.rs) |
| The model, over the real core | `WorkspaceLifecycle` in [`crates/models/src/workspaces.rs`](../crates/models/src/workspaces.rs) |
| Local creation state | `agents.creating` in the local SQLite store (`store::Sqlite::is_creating`) — set while a new worktree is being made so restart recovery marks unfinished creates `COULD_NOT_START` |
| The workspace id | `wire::workspace_id` in [`crates/wire/src/lib.rs`](../crates/wire/src/lib.rs) |
| Worktrees on disk | `<installation>/worktrees/<repository>/<name>` |

Workspace roots are paths that name the
person's folders, so a report's redaction aliases them, and a plan's
repository, as paths ([debugging](DEBUGGING.md)).

## Rejected alternatives

**Recording who made a workspace in amux's own data,** a field in the
agent's spec or a store column. It duplicates what the disk already says, a
copy can disagree with the disk, and it is lost with a store reset, after
which amux would either leak workspaces
or remove ones it never made. A spec field would also be a promised on-disk
format from its first release.

**A workspace only for agents amux made a worktree for.** Every rule would
need a branch for agents in no workspace, and two agents in a main checkout
could not be grouped.

**Making the workspace before the row.** Only the creating client would know an agent was coming, a fetch and
a checkout can take tens of seconds, and a create carried from another host could
outrun the carrying host's patience for an answer.

**A worktree tool of its own beside git,** with hooks, shared holds and an
environment for each worktree. A person had to know two kinds of worktree and
which one a repository got, every rule here had a second form, and what a
project needs to run in a new worktree is mostly its ignored files.

**Links to the checkout's files instead of copies.** An agent that edits its
`.env` would edit everyone's.

**Removing a settled worktree and making it again** when a chat in it is
written to. Git cannot say which ignored files are somebody's notes or keys,
so each had to be judged; a daemon that ended half way left half a worktree;
and the chat could be left with nowhere to run, its branch checked out
elsewhere. The build folders are nearly all of the space.

**Consent that sticks to the workspace for any later delete.** `amux rm
--discard-changes A` while an unrelated `B` still worked in the tree, then a
plain delete of `B` by a person, retention or the family rule, would have
discarded `B`'s work, which nobody agreed to. Consent covers only the
members its delete takes with it.

**A stored, random workspace id.** It needs somewhere to write the id for
folders amux never made, a race to mint it when two agents start in one
folder, and a store reset would change it, and with it every preview's name
and sign-ins. It becomes right when workspaces get rows of their own, for
state that is no one agent's (terminals, a file explorer); the hash seeds
that table.

**Keeping the rows' workspace entries in an experiment table** of the
store's (`exp_workspaces_1_members`). A host with the experiment off dropped
them from the replicas it stored, so the phone, whose node runs no
experiment, never warned that a delete takes the worktree. The entry is
what a row says to everyone, so it rides on the row
([experiment tables](JOURNAL_AND_STORE.md#experiment-tables)).
