# Sandboxes

*For anyone changing how a person's devices make, wake, tell and delete
sandboxes, adding a provider, or trying either on real machines.*

A sandbox is a machine of its own for one piece of work: a chat, usually with
a repository, on a machine at a provider's or on the person's own computer. It
runs an ordinary amux daemon and is an ordinary host to the person's devices,
except that they look after it and it puts itself to sleep.

| Part | What it does |
| --- | --- |
| [`sandbox-core`](../crates/sandbox-core/README.md) | Decides: what a device does next (`device`), how a repository is set up (`setup`), when a sandbox sleeps (`rest`), what an account needs besides (`chores`) |
| [`sandbox-providers`](../crates/sandbox-providers/README.md) | Asks a provider, behind one trait |
| `node::sandboxes` | A device's side: does what `device`, `setup` and `chores` say |
| `node::sandboxed` | The sandbox's own side: takes what it is told, starts its agent, does what `rest` says |
| [`sandbox-guest`](../crates/sandbox-guest/README.md) | What that does to the machine it is on: its disk, repository, files, programs and memory |
| [`sandbox-fakes`](../crates/sandbox-fakes/README.md) | A pretend provider, and the checks every provider passes |

How the person's own computer says that it can hold machines, is set up from any
device, and holds them is in
[sandboxes on your own computer](SANDBOX_COMPUTERS.md) and
[on a Mac](MAC_SANDBOXES.md). The list the devices share, and what a sandbox is
given of it, is in [the network protocol](PROTOCOL.md#the-list-a-persons-devices-share).

## How a device looks after one

Every one of the person's devices looks after every sandbox, and none is in
charge. A phone must be able to wake a sandbox with every computer off, so
there is nowhere to put a leader.

They agree through two things. The shared list says which provider the sandbox
is at, its machine's name and size, whether the provider has had the
machine (`seen`), and whether the machine has been handed its work (`told`).
The provider's own listing has everything else. A device lists, makes one
call, and lists again. It keeps no progress, so one that restarts, or another
that takes over, reads the same things and does the same next thing.

The list keeps only the newest change to a name, so a sandbox has a name there
for each who may write about it at the same time (`shared::sandboxes::Sandbox`):

| | From |
| --- | --- |
| `sandbox/<id>`: what it is for, where it runs, what it starts from, its key | The device it was started on, once |
| `sandbox-machine/<id>`: its machine, `told`, its relay token | Whichever device starts it |
| `sandbox-filed/<id>`: how its person filed its chat while it could not hear, and since when all its chats are settled | The device they did it on |
| `sandbox-said/<id>`: its chat as a list shows it, and what is not pushed there | A device that hears it from the sandbox, where it is not what the list has |

**Making one.** The device that starts a task writes everything down before it
asks for anything: the key it made for the sandbox and the task, in a private
file; the chat, which opens at once with the message it was started with,
whoever started it; its names on the list, `sandbox/` last. What the sandbox
says of the chat, once it is there, replaces that. It then picks the machine's
name, keeps it in the list, and creates the machine by that name. An answer that
is lost costs nothing, since asking again by the same name finds the machine.
Until the sandbox has its work only that device creates or tells it: another
would make a second machine with nothing to put on it. So a phone locked
straight after goes on until the sandbox has it, for as long as the system lets
an app do so.

**Waiting for a place costs no starts.** boat counts a start it refuses, since
as many are awake as the plan allows, against those of the hour and the day. So
the sandboxes a device wants there wait in a line (`sandbox-core`'s `slots`).
The first looks at the listing every five seconds and asks again once fewer are
up, or after five minutes, which grows to an hour: a listing has amux's machines
only. That comes to 27 starts a day. One its person asks for is tried at once.
The other providers count no refused start, and there each sandbox asks again
within seconds.

**A refusal is told once waiting won't mend it.** A provider that is busy or
can't be reached is asked again, and its person hears of it after a minute.
Where it says that the plan's starts are used up and when the next one is to be
had, as boat does, they are told at once, with that time, unless it is less than
a minute away. The sandbox is then asked for at that time and not before, but
for once each time its person asks. While it is starting and nothing is known to
be in its way, its status says since when (`starting_since_ms`), so every client
counts from the same moment.

**A refused size is that sandbox's trouble, not the account's.** An account may
have no machine as large as its person chose. Asking again brings nothing, and
says nothing of the next sandbox, so only that chat says so
(`SANDBOX_TROUBLE_REFUSED`), with the provider's words and the next smaller
size. A sandbox with no machine yet takes the size its repository has now, and
so does one refused a restart at its size; either then starts at once. Until
there is a machine, deleting or settling the chat is answered by the device it
is asked on (`node/src/sandboxes/unmade.rs`), and a settled one is not started.
A plan that holds no more machines, as Fly's Free plan does with three, is told
the same way: those the account has still start.

**A sandbox with no machine can run elsewhere** (`RunElsewhere`): its entry on
the list names another provider from then on, and whichever device wants it
starts it there. One that has a machine stays with its files.

**A computer that is offline refuses, as for any other agent there.** Nothing
wakes a sandbox on it, so a message stays in the box, a tool waits for nothing
and no new sandbox can be started there: `app-core` says so of a sandbox by the
name of its computer, and the device refuses `StartTask`. What its agent asks,
a key among it, can't be answered there either. A setup it proposed can: that
answer is kept in the shared list.

**A chat is settled even when its sandbox can't be started.** The device it is
asked on wants the sandbox up, and where anything stands in the way files the
chat in the list itself (`sandbox-filed/<id>`). Every device shows it
so, none starts the sandbox for what its agent was at, and the first that links
to it tells it. A message to the chat before then opens it again.

**How a sandbox stands is decided with what is done next,** both by
`sandbox-core`'s `device`. The daemon's loop (`node/src/sandboxes/tend.rs`)
shows it what this device sees (`Seen`: who wants the sandbox, its link, whether
the account pays, whether its computer can be asked), does the one thing it
answers, and passes on how the sandbox stands. So every wait and every word has
one place and is under the same tests (`sandbox-fakes/src/deciding_tests.rs`).

**What a person sees of that** is decided once, in `app-core`'s
`sandboxes/chat.rs`, for whatever waits for a sandbox. A message that waits has
the line "Working" for ten seconds, then what the sandbox is at, with a clock
from when it was sent. What stands in the way takes the line's place. A start
with nothing to show for a minute, and nothing known against it, has both. The
provider's own words are quoted under amux's, and never a network error's.
A terminal, files, changes or a page on screen wants the sandbox as a message
does, and what the chat would say of one stands in its place
(`ChatPane::instead_of`), but not over what was read before. For the first ten
seconds the tool says that it opens, as it does anywhere. The device refuses it
at once where the sandbox can't start, so what was refused is asked for again
when the sandbox is up.
A list of agents gives the chat's reason in fewer words (`Known::stopped`), and
only what stops the agent. It waits, and is not counted at work; or it needs its
person; or its sandbox is gone. What is wrong with an account says nothing in
the list while nobody wants the sandbox: a key that ended would otherwise make
every agent that ever ran there ask for the person at once.
**Try Now** is one try: it doesn't change whose turn it is.

**What the phones are told of it** is decided in `sandbox-core`'s `tell`. Five
troubles need the person: a key or a plan the provider refuses, a sandbox it
won't have at its size, one that never answered, and a machine that is gone. A
device where it was wanted sends a [push](CLOUD.md#push-notifications) once one
has stood for as long as an agent's question does (`notify_delay_ms`), and
nothing if it is over by then or the chat was settled or deleted. Only what was
wanted as the trouble was met counts, a task with its first message too, but it
need not be wanted any longer: a message is refused at once where waiting gets
nowhere. A key or a plan stops every sandbox on the account and is told once for
all of them, naming the agent whose sandbox was wanted first. A device remembers
what it told, only in memory, until a start works, the account's entry changes,
or for the last three that sandbox is up. Two devices may each tell, and one may
again after a restart: the push's id is made of the account or the sandbox and
the trouble, so the later one takes the place of the first. A phone runs no
agents and sends none, and a device on no account has nothing to send with.

**Once `seen`, a machine is never made again.** If it is not in the listing
after that, and still isn't ten seconds later, it is lost and the chat says so.
A new one would have the same name on the screen and none of the work.

**Telling.** After every start the device runs `amux internal sandbox apply` on
the machine through the provider, with the sandbox's `SandboxConfig` on standard
input. The first time that hands it its key and its work; each time it says who
controls the sandbox, what it may sign in with, how it sleeps on this provider,
and the time zone its person is in, by the device's own. A server left in UTC
says none, or a laptop and a server that take turns would move the sandbox's
clock back and forth. `apply` starts the daemon if none runs. It refuses on a
disk that is not this sandbox's: some providers answer commands before the disk
is back, and setting up then would put an empty sandbox over the real one. The
device tries again until it takes it. After three minutes the person is told,
and after fifteen the machine is stopped and left until they ask again. So is
one that takes it, never links and goes to sleep, once it has been started three
times over fifteen minutes.

Once it took it, the device lists once more. The sandbox may have asked to be
stopped just before, and goes down all the same with its link still up; the
device then starts it again.

A config says the least form of itself that it takes to act on it
(`SandboxConfig.needs`). `apply` looks at that before anything else. An amux in
the sandbox that knows less does nothing and exits with a code of its own; the
device then installs the newest there and tells it again.

A change to what a sandbox is given is told to one that is up. One that sleeps
hears it at its next wake.

**Waking.** Whatever needs the sandbox holds a `Want`. While one is held the
machine is started, told and waited for. When the last is dropped the device
does nothing more: the sandbox decides when to sleep. A message sent to a
sleeping sandbox waits in the app it was written in, which holds a `Want`
meanwhile and hands it over once the sandbox is up ([client](CLIENT.md#inputs)).
Any other call, such as an answer or one from `amux send`, is held by the
device until then.

A device also wakes a sandbox nobody asked for if the last it heard of a chat
there was that it was at work, or if it never heard from it at all. When a
link is cut it looks whether the machine still runs, since a provider may stop
one at its limit in the middle of a turn. Otherwise
a turn that ended as the sandbox fell asleep would read as working for good.

**Sleeping.** The sandbox alone sees its agents, terminals and setup, and may
be the only thing of the person's that is on. It settles first (takes no more
messages, stops writing, records a clean end), closes its links, and then runs
the provider's command that stops it. Where a provider has no such command, a
device that sees it rest for half a minute stops it. From settling until it is
next told, it refuses calls as asleep, and whoever called wakes it and asks
again.

The last of settling is to close what the machine's programs have open to
anywhere outside it (`sandbox_guest::connections`). The other end drops a
connection after some minutes of silence, and a machine that stands still hears
nothing of that. The first message after a wake would go into a dead connection,
and Linux sends such bytes again for up to a quarter of an hour before it tells
the program. A program whose connection was closed makes a new one at once. A
machine that finds it stood still without having settled, because its provider
paused it in the middle of a turn, closes them as it notices. Connections inside
the machine and to its containers are left, since both ends slept; those of
programs in a container aren't reached.

An unanswered question keeps a sandbox up for an hour where sleep loses
memory, because the turn that asked would be lost with it. Where memory is
kept as long as the machine sleeps, a question doesn't hold it. A question whose
turn was lost is closed in the chat, and an answer to it is refused.

A command an agent left running keeps a sandbox up for an hour, counted from the
end of the turn or from when the command began, whichever is later: a person can
allow one that takes a key long after the turn that asked. Before the sandbox
settles, its agents drop every key and end what runs with one, so that no key is
in a memory a provider saves. The agent is told, and a request that waits goes on
waiting.

**What is installed there.** An agent starts with the `PATH` of a login shell in
its sandbox, asked at each start, and after it what the daemon's own has besides.
So it finds what a setup or an earlier agent installed, once its process starts
again.

**Out of memory.** A machine without swap that runs out can stand still for
minutes: Linux keeps throwing out and reading back the pages programs run from,
and ends nothing. So the sandbox's daemon (`sandbox_guest::memory`)
watches, with its own pages locked in memory. With under 400 MB left, in memory
and in swap, it ends the program Linux ranks first, but never amux, the program
of an agent, or what the system protects, such as Docker. The command that program
belonged to fails and says "Killed", so the agent can run it with less, and
the chat offers a bigger machine. It is an amount and not a share, since what
must stay in memory to go on is much the same on 4 GB as on 16.

**Started by an agent.** The entry says which agent started the sandbox, and
whether its chat is that agent's subagent, so every device lists it under its
parent. It is written by the device that agent is on. Of what the sandbox
itself says about another host's agent, a device believes only that one, and
takes messages and reports only for it. The sandbox owes its report as any host
does. While that device is off the report waits there and does not keep the
sandbox awake: the device last heard of a chat at work, so it wakes the sandbox
when it is back, and is handed the report as soon as they are linked. What an
agent may ask for, and how many it may have awake, is in
[agent tools](AGENT_TOOLS.md#in-a-sandbox).

**Deleting.** The entry is marked deleted, which every device hears, and
whichever is on deletes the machine, ends the sandbox's relay tokens, and
forgets the entry.

A sandbox also goes with its last chat, whoever deletes that: the person with
`amux rm`, or the agent that started it. The sandbox itself refuses while it
has work that is nowhere else, unless the delete says that may be lost. It
then says it is over, and the device that hears so marks the entry deleted. A
device never concludes this from an empty list of chats, which a new link or a
cleared disk also gives. Deleting a subagent, or one chat of several, leaves
the machine alone.

What is nowhere else is what Git has that no remote does, each commit counted
once, and what lies outside every repository in the home folder and in `/work`
(`sandbox_guest::checkout`). A folder with no repository in it counts as one
thing, by its name. Left out are hidden files, empty folders, links, what `npm`
and Go download, and whatever was there before the agent
(`sandbox_guest::checkout::Before`): the sandbox notes that once its repository
is set up, or could not be checked out. A file in the checkout that setup changed
or made counts once it is no longer as it was then; a change to one that lies
outside Git is not noticed.

And one goes by itself 28 days after its last chat was settled
(`sandbox_core::chores::may_go`), or before that on a person's own computer
whose disk is short, those settled longest first and no more than make the
room. Any of the person's devices does it in its hourly round. It first wakes
the sandbox and asks what is nowhere else, as it does for a person who deletes
one: what the list says of that is as old as the last link to it. One the list
says has any is not woken, since only somebody in it changes that. Nor does one
for no repository ever go: it works where Git sees nothing. One that can't be
reached stays, ends the round for whatever it is on, and is asked again a week
later, or in the next round and last where the disk is short. Writing to a chat opens it, and the 28 days
start over the next time all are settled; a sandbox that somebody went back to
while it was asked is not deleted.

An account's key is what deletes machines there, so disconnecting one first
deletes those of sandboxes already deleted.

**Programs.** Agents run as root there, where Claude refuses to skip its
permissions unless it is told that it is in a sandbox (`IS_SANDBOX`, which
`sandbox-guest` sets). A machine may come without the agent its person wants, so
`amux internal sandbox apply` installs what the sandbox is to have before it
starts the daemon: the agent it was started for, and every one its person signed
sandboxes in to. The disk a repository's copies are kept on gets those too, and
always Claude and Codex. Until the daemon links, every device shows the chat as
starting. It looks again after each wake, as a provider may put its own version
back, and a Codex of ours will not sign the person out. An install that failed
is tried once more behind the chat, which then says why.

**A new sign-in reaches a running agent.** A provider reads its sign-in as it
starts. When what a sandbox is given changes, the daemon there tells each
signed-out agent to rest: an idle one suspends at once, and its next message
starts the provider with the new sign-in. A person sends that message as soon
as they have signed in, so a device holds one for a signed-out agent until the
sandbox has heard what changed, unless telling it fails. An ACP agent opens no
conversation signed out, so its first message waits in it; that agent is told
to ask again, and a device that sees the new sign-in wakes the sandbox for it.

**Signing in from a phone.** A phone runs no programs, so it makes a sandbox
that has no chat, isn't listed and gets no sign-ins, has the
program sign in there, and deletes it. To answer, the person opens a page in
the browser, and a phone closes its links as they leave the app. So the
sign-in belongs to the sandbox and not to the call: it stays up for it, for
half an hour at most, and a device that asks again is given the card it is at.

## How a repository is set up

An agent on a bare clone spends its first ten minutes installing packages. So
a repository is set up once, on a machine whose disk is kept, and every later
sandbox of it is made from that copy.

**The first agent there works it out,** in the chat its person started and
before their task. It is told to in its standing instructions
(`sandbox_guest::instructions`), which never show in the chat. It writes
`.agents/setup` (run once on a disk) and `.agents/resume` (run at every start
of the machine), calls [`propose_setup`](AGENT_TOOLS.md#propose_setup) and goes
on without waiting. A plain setting it adds to a `.env` file belongs in
`.agents/resume`: a kept disk has none of the person's shared files, and each new
sandbox gets them as the person shared them, before that script runs and its
agent starts. A key is [offered by its name](#files-instructions-and-skills)
instead. Only the first is told so: once anybody has proposed, said
yes or said no, later agents are not, and a subagent is told to skip it. An
agent that finds it cannot be set up calls the tool with no script written, and
its reason is said beside the repository.

**Only the person saves it.** The newest proposal of each sandbox is in the
shared list (`set-up-proposal/<sandbox>`), so any of the person's devices can
show it, and take the answer, while the sandbox sleeps. What a yes saves is
exactly what the card showed (`set-up-script/<address>`). A no is remembered
for exactly that script, by its hash. A script that says what is already saved
asks nothing. The agent's own machine changes nothing for others, so an agent
misled by what it reads can only ask. Where the chat works on a pull request
of somebody who cannot push to the repository, the card says whose it is.

**Forgetting starts over** (`ForgetSetUp`). The saved script, every no, those to
keys among them, and the copies go, so the next sandbox's first agent is told to
work it out. What agents proposed before then counts as answered: one that had
proposed would otherwise keep every later one from trying, and a sandbox that
wakes would bring its old proposal back.

**A yes is tried before it is used.** It runs once, on a clean machine that no
agent was ever on, with a clone of the default branch. If it works that disk is
cleaned and kept, and the chat says that new sandboxes start ready. If it does
not, what was saved before is used again, with its copy, and the agent is sent
the end of the output as a message, and what kind of machine it was. What goes
wrong before the script starts, a clone that fails or a shared file that cannot
be written, says nothing of the script: that machine counts as lost, another is
tried, up to three, and what was accepted stays. The disk of the agent that
proposed it is never kept: what it did by hand is on it, and so are its
sign-ins. A task that starts between the yes and the copy runs the script on its
own machine.

**A repository's own script comes first.** With `.agents/setup` in Git on the
default branch no agent is told to set anything up or offered the tool. A
change to it is part of the agent's ordinary work, and counts once merged.
Otherwise Git leaves both files out in every sandbox's checkout, so they are in
nobody's change by accident.

**The agents at work are told what they can't see** (`sandbox-core`'s `news`):
that the setup of the sandbox they are in failed, with the end of what it
printed, and that its disk has less than 1 GB left. Each is a message from amux,
sent once, and the second again only after there was twice that much room. With
nobody at work it waits, since a message begins a turn.

**One copy at each provider.** The script is one for all, and what came of it is
each provider's own (`set-up/<address>//<provider>`): the disk to start from, and
how far the next one is. So a script that was accepted on ARM and does not work
on x86-64 stays in use where it works. Where it doesn't, the first agent there is
told of it and puts it right for both. Nobody is told twice of a copy that is
only being brought up to date.

**One device makes a copy at a time,** at first the one the person said yes on.
Its steps are long, and each decides the next, so two devices at it would do
everything twice. It keeps its progress in the shared list (`SharedSetUp.run`)
and writes down which machine it is about to make before making it, so it
carries on after a restart from any step. The machine finishes the script by
itself. When the device can't be reached for 20 seconds, any other of the
person's that is on takes the run over from the step it is at, a phone too as
its app is opened. No task waits for it.

**What amux put there is on no copy.** `amux internal sandbox clean` runs on
the clean machine once the script worked: it stops the daemon for good and takes
away everything amux put there (keys, sign-ins, shared files, the profile). It
marks the disk as cleaned, so that asking again costs nothing, and the mark goes
as the disk becomes a sandbox's. What the script itself wrote of a shared file
stays: no agent ran there, and every sandbox made from the copy is given the same
files.

A script that has a secret written in it is not proposed. An ordinary setting in
a `.env` file, such as `PORT=3000`, is not taken for a secret. A file of another
form is one whole, and so are the parts of it that a machine made: by its every
line, a script that says `adapter: postgresql` would be refused.

**A shared file never goes over one in Git.** The sandbox leaves a file its
branch has as the branch has it, since an ordinary commit would publish the
person's own values, and says so (`SandboxState.files_in_git`). So it does with
one whose folder is a link on that branch, which may lead to a file in Git.
Any other is named in `.git/info/exclude` before it is written, and is not
written if Git would take it all the same, as when a `.gitignore` asks for it:
the sandbox says which file and why. Sharing such a file is refused already
(`node::shared::files`), as is one in a submodule, which a sandbox does not
fetch; a branch may differ from the checkout it was shared from.

**Keeping up.** A sandbox made from a copy compares the packages it was set up
for (the script and every lockfile and version file) with its own checkout, and
runs setup again if they differ. It also compares the commit its copy was made
at with the default branch its own start fetched. Where that has moved on, the
sandbox says so (`SandboxState.copy_is_old_for`), and the next copy is made in
the background, once a day at most at each provider. Nothing is made by the
clock alone: a repository nobody works on costs nothing.

**A copy is made from the last one:** its disk, the default branch as it is now,
and the script once more, which skips what is there. That takes as long as what
changed, where the script skips what is there: `npm install` does, while `npm ci`
deletes it first and takes as long as on a new machine. But a disk that is only added to keeps what no script installs any more,
so `sandbox-core`'s `setup` has it begin again as a new machine does when:

- the script is another, or the last making failed;
- the provider's own image is newer, where the provider says which it is;
- the last copy that began so is 30 days old, or has been brought on as often as
  the provider allows;
- a shared file or GitHub's sign-in was taken away since that one, as the script
  may have written some of it to the disk;
- the person asks for it (`BuildCleanCopy`).

One that fails leaves the last copy in use. That one goes as soon as nothing
needs it, or with an hourly round where the provider keeps it for a machine that
began as it.

## Whether sandboxes may share a sign-in

`in_sandboxes` in [`wire::agents`](../crates/wire/src/agents.rs) says it of each
agent. Which it is shows only with real sign-ins: sign in once for sandboxes,
have two of them answer at the same moment, then both again after an hour and
after a day.

| What happens | Value | What else it takes |
| --- | --- | --- |
| Both go on answering | `Shared` | Nothing. Claude, and so far Antigravity and Grok |
| They answer at first; once one has renewed the sign-in, the other is signed out | `Renewed` | What gets the next pass, as [`pass`](../crates/sign-ins/src/pass.rs) and `start_renewing` do for Codex, and leaving the part that renews out of the file `inside` writes |
| The second is refused at once, or a sign-in without the part that renews is | `Each` | Nothing. The chat's Sign In then signs in inside that sandbox, and sandboxes are given nothing for it |
| It has no sign-in to share and reads API keys | `Keys` | Nothing. OpenCode |

## Files, instructions and skills

What a person gives every sandbox is a value of the shared list that amux owns
and a person edits in amux, from any device: a file of a repository
(`file/<address>//<path>`), the one text every agent is told (`instructions`),
and the files of each skill (`skill/<name>//<path>`). amux never writes the
files on a person's own computers. It doesn't follow them either: a change
there would reach every sandbox without anybody having said so, and two
computers with different ones would take turns.

**A sandbox keeps up, and keeps what is its own.** It puts these in place
before its first agent starts, and again each time it hears of them, awake or as
it wakes. It remembers a hash of what it was given and of what it wrote. A file
that is neither was changed there, by its agent or a person in a terminal, and
stays. What the repository's own scripts do to a file (`.agents/resume` adding
a setting) is not such a change: the file is put in place again and the script
runs again. What is no longer shared is taken away, changed or not: a key its
person took back should not live on in a sandbox. Worktrees in a sandbox keep the
copy they started with.

**A key an agent adds** is offered to later sandboxes by its name. The agent
leaves the line in the `.env` file where it works, in a worktree too, and calls
`propose_setup`. The sandbox compares every shared file and every `.env*` file
that Git does not have with what it was given, and sends its person's devices
the lines whose names amux's copy lacks (`SetUpProposal.adds`), but those that a
script of the repository sets. Of a file amux has no copy of it leaves out empty
lines and values that Git has too: most were begun as a copy of an example. A value that differs
from amux's copy is not offered: which of the two is right is for the person to
say. A client is told only the names (`SandboxStatus.proposal_adds`), and
nothing prints the lines. A device takes a line only as `NAME=value`, for a path
that is shared already or a `.env*` file. A yes adds them to amux's copy as it is
by then, and a name it already has is left alone, so two devices may both say
yes. The lines leave the shared list with the answer. The setup script need not
have changed; without one the proposal is of the lines alone, and says nothing
of whether the repository can be set up. A no is remembered by the file and the
name (`set-up-no/<address>//<path>//<name>`), whatever the value: an agent in a
later sandbox that adds the same key again is told that its person said no.
Such a no says nothing of how the repository is set up, so its next agent is
still told to work that out where nobody has.

**Instructions and skills go where each agent looks**
(`sandbox_guest::personal`):

| | Instructions | Skills |
|---|---|---|
| Claude Code | `~/.claude/CLAUDE.md` | `~/.claude/skills` |
| Codex | `~/.codex/AGENTS.md` | `~/.agents/skills` |
| Antigravity | `~/.gemini/AGENTS.md` | `~/.agents/skills` |
| Grok, OpenCode | Claude's | `~/.agents/skills` |

What amux says of the machine follows the person's text in the same files. A
skill comes with all its files, and those that may be run stay so. MCP servers,
plugins and hooks are not copied: they hold sign-ins and the paths of one
computer.

`FindPersonal` reads what the agents on a computer are told and their skills,
and `ImportPersonal` copies what the person picked of them, once. Of texts that
differ the person picks one, since each was written for its agent and amux can't
tell which holds.

**Limits:** 64 KB a file; 1 MB for the files a repository shares together, and
for the instructions and all skills together. All of it travels to each sandbox
with what else it is told, so more would hold up every start. What is over is
refused as it is saved, and an import names it.

## What an account needs besides

Half a minute after a device starts and every hour, it lists each connected
account and:

- deletes the sandboxes that go by themselves;
- deletes machines of sandboxes the person deleted. A create that arrives
  after the delete leaves one, and nobody would see it running;
- notes machines no sandbox accounts for, once they are a day old, or at once
  where the provider doesn't say when it made them. They are never deleted
  unasked: another device may have started one and not met this one since. The
  person deletes such a machine, or has it taken up as a sandbox again. amux writes the
  repository beside a machine at its provider as it makes it, and shows that and
  its age. What is on such a machine could say anything, so it is asked only for
  the key it answers under (`amux internal sandbox whose`);
- wakes for a moment the sandboxes whose disks the provider may soon clear,
  and uses for a moment the copies it may;
- deletes copies no repository starts from any more;
- deletes a sandbox made for a sign-in that nothing has changed for an hour.
  The device that made it went away before it was over, and no list shows it.

Machines are named `amux-<mark>-<sandbox>-<random>`. The mark is the person's
in that account. Anything without it is somebody else's and is left alone.

## The providers

A new sandbox runs where the last one of its repository did, else where the last
one of any did. The daemon decides it (`usual_provider` in
`node::shared::sandboxes`) and says so to every app, so that one started from a
shell or by an agent runs where one started in an app would.

What differs between them is data (`provider::Facts`), so the deciding has no
special cases and names no provider.

| | boat | Sprites | E2B | The person's computer |
| --- | --- | --- | --- | --- |
| Asked by | its HTTP API, with a key | its HTTP API, with a key | its HTTP API, with a key | `MachineService`, over the link to the computer |
| Reached through | the relay | the relay | the relay | the computer's own amux, on any plan ([the line](SANDBOX_COMPUTERS.md#the-line-to-the-computers-amux)); the relay too with Pro |
| Sleeps after nothing went on for | 10 minutes: it wakes slowly after a long sleep | 2 minutes | 2 minutes | 15 minutes |
| Puts itself to sleep | yes | yes | no: a device stops it, or its limit does | yes |
| Stopped whatever it is doing after | 2 hours, moved on while it works | 15 minutes, moved on while it works | 1 hour, moved on while it works where the plan lets it | never |
| Memory while it sleeps | counted on for 10 minutes; not promised | as long as it sleeps | as long as it sleeps | as long as it sleeps |
| A disk left alone | may go after 14 days; woken after 10 | stays | stays | stays |
| Sizes | 2/4, 4/8, 8/16 and 16/32 processors and GB | 2/4, 4/8 and 8/16 | 2/4, 4/8 and 8/16 | 8 processors; 2, 4, 8 GB and so on, up to all the memory they were given |
| Another size | at the next start, which loses memory | at the next start, which may lose memory | never | at the next start |
| A saved copy is | a stopped machine | a stopped machine | a snapshot of the disk | a saved disk |
| Brought up to date | as often as wanted | 6 times: Fly makes none that is more than 8 deep | as often as wanted | as often as wanted |

### boat

- **A machine has a network before it has its files.** Only `ready`, `idle`
  and `running` count as running. Commands go through the commands API, which
  answers that the machine is still starting until the files are there.
- **Machines are found by label.** One made from another takes labels as it is
  made and a name only afterwards.
- **It counts starts by the minute, the hour and the day.** One over that is
  refused with the window that is full and the seconds until the next, and
  doesn't count itself.
- **Asking again is safe for a day at boat's side, and only with the same
  body.** The adapter looks for the label first and doesn't rely on that.
- **`boat stop self` and `boat extend self` work only in the machine's own
  user's shell,** where boat keeps the machine's key. The daemon is root's, so
  it goes through `runuser -l user`.
- **Every stop is exact.** Any other leaves out what was written through
  memory, as SQLite writes.
- **A wake may be on a new machine,** as it always is at another size. boat
  puts its own tools, `claude` among them, back over whatever replaced them.
  Every other file stays, ours in `/usr/local/bin` included.
- **After more than about ten minutes asleep, every wake is on a new machine.**
  boat takes from 9 to 23 seconds to bring one up, before anything of ours
  runs, so no answer comes within a few seconds then. It counts as one of the
  day's starts, as another size does.
- **On a new machine boat swaps its folders under running programs.** It runs
  commands before the files are there and serves each folder from a mount of its
  own (`ascii-lazyfs` in `/proc/mounts`). Once a folder has all its files the
  real one is put in its place: after 2 to 5 seconds, and with 3 GB in `/root`
  after 20 to 90; `/work` and `/home` come last. Nobody waits for that. A
  program that runs meanwhile keeps the files and databases it has open: a
  repository, a database and a file watcher come through it. What is found by
  its path is another matter:
  - **A lock keeps out nobody who looks after the swap, and a socket answers
    nobody.** amux finds itself by both, and would run twice on one machine, each
    taking the link from the other. So a sandbox's locks and sockets are
    in `/run`, which is never swapped, with links to them at their usual paths
    (`node/src/sandboxed/links.rs`).
  - The person's own programs can meet it still. A build that began in the
    first minute or so after a long sleep doesn't keep out a second, and a
    server that listens on a socket in a folder has to be started again.
  - An agent whose process started within half a second before the swap can
    stand still at it, and end half a minute later without a word. What it had
    said is there, only late, and the next message starts it again. Nothing it
    writes to files it has open is lost.
  - A file renamed at the very moment of the swap is refused ("Invalid
    cross-device link"). Telling the machine again is what follows.
- **Files seem to come back when they are first used,** so a program is as slow
  to start as it is large: a test build of amux, 250 MB, took up to
  6 seconds at such a wake, and its own start half a second more. So nothing
  large may be fetched or read before the daemon runs.
- **It has 2 GB of swap and no program that watches memory.** Filled up, by a
  build among others, it went on answering while the kernel ended the largest
  program. Its command service can go quiet for a minute meanwhile.
- **The person's default environment at boat reaches the machine,** its
  variables and sign-ins with it. Asked for without one, a machine has no key
  of its own and can't put itself to sleep.

### Fly Sprites

This is their second API, which every request names in a header; without it the
first one answers. A Sprite goes by its name, and a name taken is one asked
for before.

- It sleeps by itself once nothing outside has used it for a while, whatever
  runs in it. That while is set longer than a sandbox waits with nothing to do,
  and the sandbox holds it awake while it works.
- Started by asking to hold it awake, one that may not start, because as many
  are awake as may be, is answered as if it had. So it is started by `start`.
- Asked to suspend while it sleeps, it drops the memory it kept. A new size does
  so too where it was suspended from outside, and not where it did that itself.
- One that put itself to sleep is said to be `cold`, and has its memory.
- A copy is a sleeping Sprite with one checkpoint, since a checkpoint goes with
  its Sprite. One made from it is given its labels too, so the label has the
  name of the Sprite it was put on.
- Operations that take a while answer 200 and then a line for each step. A
  failure is the last of those.

### E2B

- A new sandbox is missing from about half the listings of its first two
  seconds, and a listing is up to a second late to say one sleeps or runs.
- At its time limit a sandbox is deleted, unless it was made to pause.
- Without a paid plan it runs for an hour at most between two sleeps. To move
  its limit past that is answered as if it had worked.
- A create refused once is refused again to the same `Idempotency-Key`,
  whatever has changed since. So none is asked for before its template is
  built, and the key changes every ten minutes.
- A template has one size, and so has all that is made from it, copies too.
  One is named by its size and by what is in it. Older ones stay in the
  account.
- A snapshot can't be deleted while a sandbox made from it is there.
- Nothing inside can pause it, and an account's key never goes inside. With
  every device off it runs on after its work, and is paid for, until its hour
  is up.
- To move the limit of a paused sandbox is answered as if there were none.
- Ubuntu's own resolver finds no name server there, so the template names one.
- Files and commands go through a program in the sandbox, `envd`, at an address
  all sandboxes share and with a token of the sandbox's own.

### What a machine starts as

`sandbox/image.txt` names the image Sprites and E2B start from, made by
`sandbox/install.sh`. E2B makes a template from it, once for each
size.

### What they charge

The Usage page shows it ([the wire](WIRE.md#usage)). An adapter answers three
calls for it: `sizes`, `usage` and `billing_page`.

| | boat | Sprites | E2B |
| --- | --- | --- | --- |
| Asked | `/limits`, `/usage` by label | `/usage` by Sprite | `/events/sandboxes`, and those running now |
| Gives | hours left of the plan's, and dollars | seconds of processor and memory, bytes kept and written | each run's length, processors and memory |
| Money is | what it says, at its list prices | reckoned from its price list | reckoned from its price list |
| Goes back | 31 days at a time | 30 days | 7 days |

- **The prices are constants beside the adapter, each list with its date.**
  Neither Fly nor E2B has a call that says what was billed, so credits and
  discounts are missing from what we reckon, and the page says so.
- **Only amux's machines are counted,** by label or name. boat's hours are
  those of the whole account.
- **boat's `/limits` also says which sizes the plan has,** and only those are
  offered. The others are refused at a create, after a person has picked one.

### Adding one

1. Write the adapter in `sandbox-providers`: one plain request for each call,
   with nothing retried, waited for or remembered.
2. Test it before a stub of the provider's API with
   `sandbox_fakes::checks::check`, as `sandbox-fakes/src/boat_tests.rs` does.
3. Open it in `node::shared::providers` for its kind.
4. Run the same checks on a real account, below, before believing the
   provider's own pages.
5. Give the stories its machines in `net-harness/tests/support/ground.rs`, and
   run them there.

These decide whether an adapter is right:

- **An error is sorted by what there is to do about it.** Anything not
  understood is `Busy`, which is asked again. `Gone` is only for a proper
  answer that there is no such machine: a proxy's 404 read as that would tell
  the person their work is lost.
- **A listing is whole or an error.** One page of two reads as lost machines.
  Only a machine made in the last few seconds may be missing.
- **`Running` means it takes commands on its own disk.** If the provider can't
  tell those apart, say `Starting` for longer.
- **`stop` leaves the disk whole,** the last write of a database included.
- **`run` never shows its input,** in a command line, a log or a file others
  can read. The input holds the sandbox's key and sign-ins.

## Trying it for real

Both of these start machines, and the owner of the account pays. Neither runs
in CI or before a landing. Each needs a file with a line `<provider>: <key>`;
keep it out of the checkout.

### The checks

```sh
just live sandboxes boat <file of keys>
```

This asks the adapter for everything it must do, some fifty checks in about three
minutes, starting machines about eight times. It prints each check and
what was wrong, and deletes what it made whatever comes of it. Run it after
changing an adapter, and when a provider changes its API.

The key for Sprites is on a line `fly:`. A person's own computer has the path of
a socket instead ([how](SANDBOX_COMPUTERS.md#trying-it-on-a-computer)). A third
word names a file to keep what the provider answered in, with nothing in it of
whose account it was. `crates/sandbox-fakes/tapes` has one for each of the three,
and the tests hold each adapter to it, call by call. Record it again when an
adapter asks for something else. With `--usage` last, it asks only for the sizes
and what was charged since the day before, and starts nothing; the tapes
`…-usage.json` are of that.

### The stories

`spec_sandboxes` in `crates/net-harness` tells what a person sees: a sandbox
sleeps and wakes, a create's answer is lost, a machine is deleted behind
amux's back, and so on. The stories run on the pretend provider with every
other test; those about a person's own computer run on the service such a computer
has, whose machines are folders too (`spec_own_computer` has more of them). The
same stories run on a provider's machines when asked to. The
daemons there are real; Claude is a pretend one playing the story's script. Two
stories set up what can't be asked of a real provider (an older disk, a create
that arrives late) and stay on the pretend provider. The two about a sandbox
that forgets need machines that lose their memory at another size, which E2B's
don't. (At Sprites they are put to sleep cold instead.)

The stories that only a real machine can tell are built with the `live` feature
alone, into `sandbox_stories_live`, which `just live sandbox-stories` runs.

`spec_set_up` tells how a repository is set up, on the pretend provider. Its
last story is for real machines alone, and does nothing without: a real Claude
is given `tasks`, each in a sandbox of its own, one after the other, and what it
proposes is said yes to. Run it by its whole name,
`spec_set_up::a_real_claude_sets_a_repository_up`. It needs
`"real_agents": true`, a `repository` (`github.com/<owner>/<name>`), where that
is private a `repository_key` that opens it and nothing else, and
`"works_secs": 1500`. It spends minutes of a Claude plan.

`spec_ten_steps::the_ten_steps_of_a_persons_day` is a person's day from
connecting a provider to deleting everything, with a phone and a computer: the
phone locked straight after Start, ten sandboxes at once, a terminal, a preview
and a review, a machine deleted at the provider's, amux killed inside one with
every device off, both kinds of chat settled and written to the next day, the
phone removed. It asserts nothing and goes on after a step that fails. What a
person would have seen, and when, is left in the folder `record` names, as
`story.txt` and `steps.json`, with the chats and how long each machine was up.
It needs what the story of a real Claude does, with `"works_secs": 90000`,
`next_day_secs`, how long the settled chats are left, and `next_day`, a file it
also waits for. A machine whose amux is killed runs until its provider's limit,
up to two hours; `"limit_now": true` has the provider stop it at once. With
`AMUX_TEST_TEN_STEPS=<folder>` and nothing else set,
`scripts/buck2 run //crates/net-harness:sandbox_stories_live -- the_ten_steps`
tells it on the pretend provider within three minutes, but for the two steps
that need a real one.

The devices are on this computer and the machines are on the internet, so they
need an account service and a relay both can reach, with a paid account there.
Then:

1. Pack what each machine takes to run, with the relay's certificate:

   ```sh
   just live sandbox-stories pack relay-ca.pem pack.tgz
   ```

   Pack again after any change to amux: the machines run what is in the pack.
2. Serve `pack.tgz` over HTTPS where the machines reach it. Nothing in it is
   secret.
3. Write a file only you can read, naming all of it:

   ```json
   {
     "cloud_url": "https://...",
     "session_token": "...",
     "relay_ca": "/path/to/relay-ca.pem",
     "pack": "https://.../pack.tgz",
     "provider": "boat",
     "keys": "/path/to/keys"
   }
   ```
   `provider` is `boat`, `sprites`, `e2b` or `device`. `asleep_secs`, as
   `[120, 900]`, has the first story leave its machine asleep for so long, one
   sleep after another, and `works_secs` says how long the turn takes in the
   one about a long turn. `times` is a file a story adds to: how long it was
   from asking to an answer, new and after each sleep, and how long the
   provider took over each call on the way.
   With `"real_agents": true` the machines get amux and nothing else, and it
   installs the real programs. That is for two stories only:
   `a_real_claude_answers` asks a short question, and another after each
   sleep, with the token on the line `claude:` of the keys, which spends that
   plan. It prints which programs the machine runs. The other,
   `a_phone_is_shown_the_real`, begins the three sign-ins and finishes none.

   `spec_set_up::a_real_copy_is_brought_up_to_date` prints how long a copy takes
   on a new machine, and from the last one once a lockfile changed. It needs
   `"real_agents": true`, `"works_secs": 1500` and a pack of its own: the third
   word of `pack` is a repository whose `.agents/setup` installs from its
   lockfile, with another lockfile on a branch `later`.
   `a_size_a_real_plan_lacks` is for an account whose plan has no machine of
   16 GB.

   `spec_real_agents` is about words: whether a real Claude and a real Codex
   understand what amux tells them of a worktree, of what their person shares
   and of a message from an agent they do not know. Its stories need
   `"real_agents": true`, a `repository` and `"works_secs": 1500`, and all but
   the longest `"real_devices": true`, which runs this computer's own Claude and
   Codex under its owner's sign-ins. A Codex in a sandbox is not among them: it
   needs a person to sign it in.
4. Run one story at a time:

   ```sh
   just live sandbox-stories run ground.json a_sandbox_that_forgets
   ```

A story takes from 20 seconds to over two minutes, and one or more starts. A
plan may allow only so many starts an hour and machines awake at once, and the
machine with the relay may be one of them. boat counts a new machine it refuses
because as many are awake as the plan allows against those starts, but as far as
is known not a wake it refuses. When a story fails, the end of each machine's
logs is printed before the machines are deleted. One stopped by force deletes
nothing: look for machines named `amux-test-` in the provider's console.
