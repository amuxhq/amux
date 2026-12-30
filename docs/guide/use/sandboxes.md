---
title: Sandboxes
description: Give an agent a Linux machine of its own, on your computer or in the cloud. How to set your computer up or connect a provider, what each one costs, and what an agent there can and can't reach.
sidebar:
  order: 5
---

A sandbox is a Linux machine of its own for one piece of work. It has a clone
of your repository and one agent working in it. It runs on your Mac, on a Linux
computer of yours, or in the cloud.

That's useful when you want to:

- let an agent work without stopping to ask you, and without giving it your
  computer. See [what it can and can't reach](#what-a-sandbox-can-and-cant-reach)
- run several agents on one repository, each with its own ports and databases
- close your laptop, or start work from your phone, and have the agent keep working:
  for that, run it in the cloud or on a computer that stays on

You talk to an agent in a sandbox as you do to any other, from every device
you've paired.

## What you need

- **Somewhere to run it.** [Your own computer](#use-your-own-computer) costs
  nothing and needs no account. [The cloud](#use-the-cloud) keeps running with all
  your devices off, and a provider charges you for it.
- **A subscription or an API key for a coding agent**: Claude, Codex,
  Antigravity, Grok or OpenCode.
- **A repository with an address on the internet**, such as one on GitHub. A
  sandbox makes its own clone, so it can't use one that's only on your disk.

## Use your own computer

You can use a Mac or a Linux computer, and more than one. Every device you've
paired can then start sandboxes there, your phone too.

A Windows PC, a Mac with an Intel processor and a Linux computer with an ARM
processor can't run sandboxes yet. They can use the ones on your other computers
and in the cloud.

### On your Mac

You need a Mac with Apple silicon and macOS 15 or later, with 8 GB of memory and
40 GB of disk free.

1. Open **Sandboxes**. In the Mac app it's in the bar on the left. In the
   terminal app, press `w` on home. The Mac app offers it as you set amux up,
   too.
2. Choose **Set Up** beside **This Mac**.
3. Choose [how much memory and disk](#how-much-memory-and-disk) your sandboxes
   may have, or keep what amux suggests.

It asks for no password. It downloads about 1 GB, once, and the row says how far
it is. You can close the page and start an agent meanwhile: it begins when the
download is done.

Sandboxes work while your Mac is awake. amux keeps it awake while an agent works,
on battery too, unless you close the lid or put it to sleep yourself. What was
running then continues when you open it again.

### On a Linux computer

You need an x86-64 processor, systemd, 8 GB of memory and 40 GB of disk free, on
Ubuntu 22.04, Debian 11, Fedora 31 or anything as new. A rented server is often
a virtual machine itself, and then needs what its host calls nested
virtualization.

1. [Pair the computer](../get-started/add-another-computer.md) with one of your
   devices. If you add it over SSH, amux offers the next step at the end.
2. Open **Sandboxes** on any of them, and choose **Set Up** beside the
   computer's name. The computer's own page, under **Devices**, offers it too.
3. Choose [how much memory and disk](#how-much-memory-and-disk) your sandboxes
   may have.
4. Give your account's password on the computer if it's asked for: setting this
   up needs root. amux uses it once and doesn't keep it.

The computer downloads about 1 GB, once. If something fails, its row says what
and has **Try Again**. A computer that can't run sandboxes is listed with the
reason.

**If your account isn't an administrator there,** amux shows a command instead.
Copy it and send it to somebody who is. When they've run it, the computer is
ready for you, and only an administrator can change it or turn it off. Copying
the command tells amux that the computer is yours, so your sandboxes' sign-ins
and keys go to it, as they do to each of your own devices.

Your devices reach these sandboxes through the computer, on any plan and with no
account. They have to reach the computer itself: on the same network, over
Tailscale or over SSH. Away from it, a phone needs
[amux Pro](https://amux.sh/docs/account/plans-and-billing/), as it does for any
agent on that computer. The same goes for sandboxes on your Mac.

### From a shell

On the computer itself, a Mac or Linux:

```sh
amux setup sandboxes                          # asks how much memory and disk
amux setup sandboxes --memory 16 --disk 100   # in GB
amux setup sandboxes --off                    # turns them off
```

### How much memory and disk

You give your sandboxes an amount of each, to share. Both are ceilings: they
take only what they use. You can change them at any time, with **Change Memory
or Disk** in the menu on the computer's row, and sandboxes that are awake stay
awake.

amux suggests 3 GB of memory on a computer with 8, 6 GB on one with 16, and half
on one with 32 or more. For the disk it suggests 60, 100 or 200 GB, and never
more than half of what's free.

One sandbox may use 8 GB, or 4 on a computer with 16 GB or less. You can
[give a repository more](#give-a-repository-more-memory), up to all you gave
them. One with nothing to do takes about 1 GB, whatever its size, so far more are
awake at once than would fit at their full size.

You can't give them less disk than they have. On a Linux computer whose disk
can't copy files by reference (ext4, mostly), a part of the disk is set aside for
them, 40 GB at first. It grows as they fill it, and stays that large.

### When memory or disk gets short

You don't have to do anything. amux takes what costs you least first.

**Memory:**

1. Sandboxes with nothing to do go to sleep sooner than usual.
2. If all of them are at work and outgrow what you gave them, the one growing
   fastest is paused and saved. It continues from where it stopped once there's
   room. It's never the last one running, or one whose chat you have open on any
   of your devices.
3. A new one that doesn't fit waits, and its chat says for what. It can go
   [to the cloud](#when-something-goes-wrong) instead.

Your own programs keep the rest of the memory. On a Mac, sandboxes that all grow
at once can still slow it down for a moment, until amux has made room.

**Disk:**

1. Settled sandboxes [go sooner](#settled-ones-go-by-themselves), those you settled
   longest ago first, and again only once everything in them is pushed.
2. Sandboxes asleep longest start their programs again the next time they wake.
   Their files stay.
3. If that isn't enough, all of them sleep until there's room, and their chats
   say so.

### When the computer sleeps, restarts or updates

- **When amux updates,** sandboxes that are awake stay awake. New ones get the
  new version. If you switch amux on a Linux computer between stable and nightly,
  run `amux setup sandboxes` there once.
- **When you stop amux or restart the computer,** its sandboxes go to sleep
  first. They wake when you next write to them. A Mac gives them only a few
  seconds for that. One that doesn't manage keeps its files, and its programs
  start again.

### Turn it off

Open the menu on the computer's row and choose **Turn Off**. It deletes every
sandbox there and their chats, and frees the disk. amux first lists the ones with
work that isn't pushed.

`amux uninstall --delete-data` does the same, and lists them too. Unpairing a
computer doesn't: your sandboxes stay on it.

## Use the cloud

A provider is a company that runs the machines. You pay it for them, not amux,
and [Usage](usage.md#sandboxes) shows what it charges. You also need
[amux Pro](https://amux.sh/docs/account/plans-and-billing/), with your devices
signed in to that account: they reach a sandbox there through amux's relay, which
is encrypted from end to end.

They all do the job. You can connect more than one.

| | [Fly Sprites](https://sprites.dev) | [E2B](https://e2b.dev) | [boat](https://boat.dev) |
|---|---|---|---|
| Costs | What you use | What you use, with $100 of credit to start | From $20 a month. Cheapest for a lot of work |
| Size to begin with | 16 GB, 8 CPUs | 8 GB, 4 CPUs | 8 GB, 4 CPUs |
| Another size | For any sandbox | For new ones only. The free plan allows 8 GB at most | For any sandbox. 16 GB needs the $100 plan |
| Wakes | In 4 to 8 seconds | In about 7 seconds | In 2 seconds, or 12 to 21 after a long sleep |
| Programs left running, after a long sleep | Usually still running | Usually still running | Stopped after about 10 minutes |

- **Fly Sprites** run in Virginia. Fly's Free plan holds three sandboxes, asleep
  or awake, counting the one amux prepares for a repository. Its Developer plan
  has no monthly fee and holds more.
- **On E2B,** a sandbox can't put itself to sleep. One of your devices does it.
  With all of them off, it runs on after its agent finishes, and you pay for it,
  until an hour has passed. The free plan also stops a sandbox after an hour in
  the middle of work. It continues from where it stopped when one of your devices
  is on.
- **On boat,** the variables and sign-ins in your default environment there reach
  your sandboxes too, where agents can read them.

### Connect a provider

You do this once. Your other devices get it from the one you do it on.

1. Open **Sandboxes**. In the Mac and Windows apps it's in the bar on the left.
   On a phone, tap your picture at the top of the agent list. In the terminal
   app, press `w` on home.
2. Under **In the Cloud**, choose **Connect** beside the one you want. If you
   don't have amux Pro yet, that comes first, with a free trial if you haven't
   had one.
3. The page where you make a key opens in your browser, and amux says what to
   press there. Copy the key and come back. The Mac and Windows apps pick it up
   from the clipboard. Elsewhere, paste it and choose **Connect**.

From a shell, `amux sandbox connect boat` prints the page to open, then asks for
the key. The others are `sprites` and `e2b`.

The key stays on your devices. No sandbox and no agent gets it.

### Disconnect one

Choose **Disconnect…** in the menu on its row, or run
`amux sandbox disconnect boat`. Its sandboxes stay in your account there, and amux
can't reach them until you connect again. You may still be paying for them, so
**Delete Them First…** deletes them before you go.

### With only a phone

You don't need a computer to start. On the phone app's first screen, choose **Use
the Cloud Instead**. New Agent opens with everything your first sandbox needs on
one card:

1. **Somewhere to run it.** Choose a provider and connect it, as above.
2. **A sign-in for the agent.** Any agent sandboxes run can be picked before you've
   signed in to it.
3. **GitHub,** to list your repositories, clone and push.
4. **A repository.** Yours are listed once you're signed in to GitHub, those pushed
   to last first. Type `owner/name` for one that isn't, or the whole address of one
   that isn't on GitHub.

A phone has no checkout to take [a `.env`](#share-files-git-doesnt-have) from. While
the repository is being set up, its chat says that amux has none. If the project
needs one, tap **add it** and type or paste it.

No other device of yours is on to look after things. If the app was closed as the
repository's setup was being saved, that's done when you open it next. And nobody
can notify you of a sandbox that couldn't start, so look in the app.

You can pair a computer whenever you like. It then sees the same sandboxes.

## Sign in

Agents in a sandbox need sign-ins too. On the same page, sign in to:

- **Claude**, **Codex**, **Antigravity** or **Grok**, whichever you want to run
  there
- **GitHub**, to clone a private repository, to list its branches and pull
  requests, and to push. A public repository needs it only for pushing.

Every sandbox gets them. Sign in once, not once for each sandbox.

Claude, Antigravity and Grok ask you to sign in, and sandboxes get a sign-in of
their own. For Codex and GitHub, sandboxes get the one your computer has if it's
signed in there, and you're asked for nothing. To use another GitHub account in
sandboxes, choose **Sign In Again**. The sign-ins on your devices stay as they
are.

The computer that shared its Codex sign-in renews it every few days, so keep it
on now and then. A Codex sign-in made any other way can't be renewed. Its row
says when it ends.

A phone, or a computer without the program, signs in on a sandbox, so connect
somewhere to run them first.

An API key works too. If the device you're at has one in its environment, such
as `ANTHROPIC_API_KEY` or `XAI_API_KEY`, the row offers **Use the API Key
Here**, and sandboxes get that key instead of a sign-in. **OpenCode** needs
nothing to start with its own free models, and uses the API keys it finds the
same way.

A sandbox has Claude Code and Codex from the start. It installs Antigravity,
Grok or OpenCode when you start an agent with one.

Commits made in a sandbox have the name and email Git has on the computer you
start it from. From a phone, which has neither, they have your GitHub account's
name and its no-reply address. A sandbox's clock is in the time zone of the
device that starts or wakes it.

You can do this on your phone with every computer off. amux starts a sandbox to
sign in on, which takes a moment, and deletes it afterwards. Go to your browser
and back as you need to: you have half an hour.

## Start an agent in one

Start a [new agent](../get-started/first-agent.md) as usual, and change where it
runs from **This Folder**. Under **New Sandbox**, the same menu lists your
computers that run sandboxes or could, and the providers you've connected. Pick
one, or **Add a Provider…** to see the rest. In the terminal app, that's `ctrl+s`
and then `w`.

Next time, a new sandbox runs where the last one of that repository did, or the
last one of any. You can always pick another place.

Choose the repository beside it. The list has those your devices know and, once
sandboxes are signed in to GitHub, the others you can open there. Type to search
it, or type `owner/name` for one that isn't listed.

Then choose what it starts from: the repository's main branch, another branch,
or a pull request. The newest of each are listed, and you can type the name of
any other branch or the number of any other pull request. The sandbox clones
what's been pushed. Commits and changes that are only on your device don't come
along, so push them first. A branch you never pushed can't be chosen until you
do. If it can't start after all, for example because the branch isn't there, your
message is back in the box with the reason above it: choose another branch, or
send it again.

amux asks before it starts from a pull request written by someone who can't
push to the repository, or one it can't find.

Before your first one, the page shows everything a sandbox needs on one card:
somewhere to run, a sign-in for the agent you picked, one for GitHub, and, on a
computer, the [files Git doesn't have](#share-files-git-doesnt-have). Each has a
tick once it's there, and a button until then. While amux looks for those files,
and for your [instructions and skills](#give-agents-your-instructions-and-skills), it says
**Looking…**, and you can send once it's done. Your message stays in the box
meanwhile, with what you ticked. Later the page only tells you if something is missing.

You don't have to wait for a computer you've just set up. Send the message while
it downloads, and the chat starts by itself once the computer is ready.

From a shell, in a folder of the repository:

```sh
amux new claude --sandbox --prompt "Fix the flaky cart spec"
amux new claude --sandbox --on e2b --branch checkout --prompt "Finish the gift cards"
amux new codex --sandbox --pr 482 --prompt "Address the review comments"
```

`--on` takes `sprites`, `e2b`, `boat` or a computer's name. Until the repository
is set up, amux says so when it has [no `.env`](#share-files-git-doesnt-have) for
it.

Your agents can start them too: ask one to
[try something in a sandbox](agents-working-together.md#in-a-sandbox).

Nobody may be there to answer a question, so unless you choose a permission
yourself, the agent starts on one that doesn't stop to ask: **Auto** where the
agent has it, and otherwise one that never asks.

## The first sandbox of a repository

The first agent you start in a repository sets it up before it begins on your
task: it installs what the project needs, gets it running, and writes down how.
You can watch it in the chat. It takes a few minutes, once.

Then it asks whether your new sandboxes should start that way. You see the
whole script, and what won't work. The agent doesn't wait: it's already on your
task, and you can answer whenever you like, on any of your devices.

- **Use This Setup** keeps it. amux runs it once on a clean machine and keeps
  that machine's disk, and every later sandbox starts from it. If it doesn't
  work there, your agent hears why and can propose another.
- **Use and Open a Pull Request**, under the arrow, also asks the agent to add
  the script to the repository, so your whole team has it.
- **Don't Use** leaves things as they are. You aren't asked about the same
  script again.
- **Reply Instead** tells the agent what to change.

If you'd rather it went straight to your task, say so in your message.

Now and then an agent needs something that isn't in the setup, and asks to add
it. You see only what changes. New sandboxes use it from then on, and the ones
you have stay as they are. **Sandboxes** says which chat changed the setup, and
shows the script under **View Setup Script** in the repository's menu. There
too, **Build a Clean Copy** runs it again on a new machine for later sandboxes
to start from, and **Forget This Setup…** has the next agent work it out anew.

Once you accept a setup, one that another chat proposed before it is no longer
offered: accepting it would undo the newer one.

Read a setup before you accept it, above all when the chat works on somebody
else's pull request. Every later sandbox runs it, with your sign-ins there.

When your packages change, the next sandbox updates itself before its agent
starts. As your default branch moves on, amux brings the saved disk up to date
in the background, once a day at most and only while you use the repository. Now
and then it starts over on a clean machine, so that nothing old piles up. If that
fails, new sandboxes still start from the disk you had. With sandboxes at two
places, each has its own disk and all share one script.

To have the same setup everywhere, commit your own script as `.agents/setup`.
amux then uses that one and asks you nothing. It runs as a shell script in a
fresh clone, on Ubuntu, and may run more than once, so have it skip large data
that is already loaded, such as a database dump. Not every machine has the same
kind of processor, so have it ask `uname -m` where a download is for ARM or x86.
boat empties `~/.cache` now and then, so install nothing there. Put what has to
be started each time, such as a database, in `.agents/resume`. If the project
needs settings that your shared `.env` file hasn't got, add those there too:
every sandbox gets `.env` as you shared it. A key doesn't belong there: the file
may end up in Git. An agent that adds one to `.env` can
[ask you to share it](#a-key-an-agent-adds) instead.

Before amux keeps the disk, it takes off your sign-ins and the files you shared.
Each new sandbox gets them again. What your setup itself wrote stays, so have it
read a secret where it's needed instead of writing it into another file.

## While it works

The agent keeps working for as long as the machine it's on does. In the cloud you
can close your laptop. Your phone tells you when the agent is done or needs you,
as with any agent.

A sandbox goes to sleep when its agent has been done for a while: 2 minutes at
Fly Sprites and E2B, 10 at boat, 15 on your own computer. It wakes when you write
to it. You don't have to do either. Files are always kept, and usually what was
running continues too. At boat, a program the agent left running, such as a dev
server, needs starting again after a long sleep.

A message you send while it sleeps goes once it's awake. Keep amux open until
then. If you close it sooner, the message isn't sent, and its words are in the
box when you open the chat again. You can lock your phone or switch apps: amux
keeps running for up to 25 seconds, which is long enough for most sandboxes to wake.

Opening a terminal, the files, the changes or a page the sandbox serves wakes it
too. Until it's awake you see there what the chat says, with the same buttons,
unless amux still has what you last saw.

## Give a repository more memory

You don't choose a size when you start an agent. If a build needs more, open
**Sandboxes**, find the repository and pick another size. New sandboxes for it
get that one. On boat, only the sizes your plan has are offered. If your
account doesn't allow one all the same, the chat says that the sandbox won't
start, or that your plan doesn't have machines that big, with a button for the
next size down. Your other sandboxes start as before.

If a sandbox runs out of memory, the program using the most is stopped, usually
a build, so that the sandbox keeps running. The agent sees that it was stopped, and
the chat says so and offers **Use a Bigger Machine**. The sandbox restarts at
the next size up with its files kept, and so do new ones for that repository.
On E2B only new ones can be bigger.

## Share files Git doesn't have

A clone doesn't have the files Git ignores, such as `.env`, and many projects
don't run without them. On **Sandboxes**, find the repository and choose
**Add a File…** in its menu, tick the ones its sandboxes should have, and choose
**Share**. All its sandboxes get them. You're shown the same list before a
repository's first sandbox.

amux looks for the files Git ignores in your checkout that the project needs,
the same ones [a new worktree gets](agents-working-together.md#worktrees):

| File | Ticked for you |
|---|---|
| Those your `.worktreeinclude` lists, or without one `.env` and kinds of it such as `.env.local`, in any folder | Yes |
| `.env.production` and others that look like production | No |
| `config/master.key` (Rails) | No. It can open production credentials |

For any other file, choose
**Add a File…**, or type its path in the terminal. It has to be in the
checkout, at most 64 KB, and not in Git. amux refuses one in a submodule, which
sandboxes don't fetch. It also refuses one your `.gitignore` tells Git to take
(`!keys.json`), as an agent's next commit would publish it.

If a branch does have one of the files in Git, a sandbox on that branch works
with the branch's file and not yours. The **Sandboxes** page says so beside it.

Do this on a computer that has the repository checked out. amux knows the
folders your agents worked in and those you started a sandbox from; add
another in **Settings**, under **Repositories**. A phone has no checkout to take
the files from, but you can [type a `.env`](#with-only-a-phone) there. A repository with `//` in its address can't
have files shared for it. All that one repository shares may come to 1 MB.

### Change or remove a file

amux keeps its own copy of what you share. To change it, open **Sandboxes** on
any device, your phone too, and choose **Edit** beside the file. The values of
keys are dots until you select their line. **Save** gives it to new sandboxes,
and to the ones you have: at once if they're awake, or when they next wake. A
sandbox where the file was changed, by its agent or by you in a terminal, keeps
its own. **Remove…**, on the same sheet, takes the file away from all of them.

The file on your computer is never touched, and changes you make there don't
reach amux. Paste them in, or share the file again.

### A key an agent adds

If your agent needs a new key, let it write it in `.env` in its sandbox. When
later sandboxes need it too, the agent asks you, and the card says "Adds
`STRIPE_KEY`, as it is in this sandbox". amux shows you the name, never the
value. **Use This Setup** adds that line to amux's copy, so every later sandbox
has it. The list then says that the file was changed by an agent. If you choose
**Don't Use**, amux won't ask about that key in that file again.

## Give agents your instructions and skills

What you tell every agent, such as "keep answers short" or "never force-push",
can reach the ones in sandboxes too. On **Sandboxes**, choose **Edit** beside
**Your instructions and skills**.

- **Instructions** are one text for every agent, whichever kind it is. In the
  desktop app, click into the text and write; **Save** and **Cancel** appear
  under it. On your phone and in the terminal, choose **Edit** first.
- **Skills** come with their scripts, and any agent in a sandbox can use them.
  Edit what one says, or remove it.

On a Mac that has them already, choose **Import from This Mac…**. On a PC it
says **This PC**. amux finds your `CLAUDE.md`, your `AGENTS.md` and your
skills, and copies the ones you tick. If the two texts differ, pick one.
They're copied once: from then on you edit them in amux, and the files on your
computer stay as they are.

A file may have 64 KB, and all of them together 1 MB. amux says which are too
large. MCP servers, plugins and hooks aren't copied, because they hold sign-ins
and paths of one computer. If your `CLAUDE.md` pulls in other files with `@`,
paste what they say into the text itself.

## What a sandbox can and can't reach

An agent there works without stopping to ask you. What it installs and runs stays
in its own machine, on your computer as in the cloud.

| It can't reach | It can reach |
|---|---|
| Your files, except those you share with it | Its clone of the repository, and the files you share for it |
| Your browser, and whatever you're signed in to there | Its sign-ins: your Claude or other agent, and GitHub, which covers every repository you can open |
| Your other programs, and anything on your home or office network | The whole internet |
| Other sandboxes, and agents other than the one that started it | The agent that started it, by messages and its report |
| Secrets you haven't allowed, and the key to your provider | A [secret](secrets.md) you allow, for the one website or command you allow it for |

So you can let agents work unattended, without giving them your computer.

That doesn't make it safe to run anything. **An agent can read everything in its
sandbox**, and so can any code that runs there: a package it installs, or a test
in a pull request. A bad package could still send away what that sandbox has: the
sign-ins, the files you shared for that repository, and your instructions and
skills.

To keep the risk small:

- Share test keys, not production ones. amux leaves a file that looks like
  production, or can open it, unticked.
- Keep keys out of your instructions and skills.
- Read a pull request from someone you don't know before you start a sandbox
  from it. amux asks first when it was written by someone who can't push to
  the repository, or when it can't tell who wrote it.

This is how sandboxes are built: on your own computer each is a virtual machine,
and its network lets it out to the internet and nowhere else.

Your devices share your provider's key, the sign-ins, the shared files and your
instructions and skills with each other directly. amux's servers never have them.
In the cloud, what's in a sandbox is on the provider's disks.

A device that isn't on your account doesn't get any of this until you say it's
yours. **Sandboxes** asks you about each one.

## Clean up

Most sandboxes need nothing from you. One that's asleep costs little or nothing,
and it goes with its chat.

- **Settle** the chat when you're done with it. Its sandbox stays asleep, and
  writing to it later wakes it with everything where it was.
- **Delete** the chat to delete its sandbox. amux looks for work that exists
  nowhere else first, and lists it before you confirm: commits that aren't
  pushed, changed files, and files an agent left outside Git, such as a report in
  the home folder. What setting the repository up changed doesn't count until an
  agent changes it again. Once deleted, it can't be brought back.

From a shell, `amux sandbox list` shows them all:

```text
REPOSITORY  CHAT                         RUNS ON      STATE
shop        Fix the refund rounding      this Mac     awake
shop        Try the new checkout         Fly Sprites  awake, needs you
shop        Upgrade to Next 17           this Mac     asleep 3 weeks, 1 commit not pushed
website     Translate the pricing page   this Mac     asleep since yesterday
```

What isn't pushed is what the sandbox last said. A sandbox another of your devices
used may only say that it's asleep.

### Settled ones go by themselves

A sandbox goes 28 days after you settle its last chat, once everything in it is
pushed. amux wakes it and asks first. If commits, changed files or files outside
Git exist only there, or it can't be reached, it stays until you delete it. One
you started without a repository always stays. Writing to it starts the 28 days
over.

On your own computer, settled ones can go sooner. When the disk you gave
sandboxes is nearly full, those settled longest ago make room for the next, by
the same rule: only once everything in them is pushed.

### See what a repository has

On **Sandboxes**, choose a repository to see which of its sandboxes are awake,
asleep and settled, how much room they take on your computer, and when a settled
one goes. **Delete…** beside one deletes it. Under **Prepared** is the disk its
next sandbox starts from, and **Build a Clean One** starts that over.

### Sandboxes none of your devices recognise

If **Sandboxes** says that a provider has some, an amux you no longer have made
them. **Recover** takes one up again with its chat, and **Delete…** deletes it.

## If you lose a phone

[Unpair it](../understand/security-and-privacy.md#unpairing) from another
device. Sandboxes that are awake stop answering it at once.

The phone had your provider's key and sign-ins, and unpairing can't take those
back. amux lists what it held, with a link to where you replace each one.
Replace your provider's key first: until then the phone can still wake a sandbox
that's asleep and use it. Then work through the rest of the list.

## When something goes wrong

The chat says what happened, with a button that puts it right. Where this says
boat, yours names the provider you use.

If it needs something from you, such as a new key, your phone
[tells you](iphone.md#notifications) too, once. A key or a plan is one
notification for all your sandboxes with that provider. It comes from a device
that's on, where you or an agent wanted the sandbox.

The list of agents gives the same reason in a few words when it stops the
agent. "Can start from 14:53" or "Waiting for boat" needs nothing from you.
"Reconnect boat" does, and the agent counts among those that need you.

| It says | What to do |
|---|---|
| Sandboxes are signed out of GitHub or a coding agent | Choose **Sign In**. It's once for all of them. |
| Reconnect boat. Its key ended | The key was deleted or has ended. Choose **Reconnect** and give it a new one. |
| boat won't start another sandbox | Your boat plan or credit is used up. **Open Billing** goes to boat's page for it. Once you've changed something there, **Try Now** starts the sandbox without waiting for the next try. |
| boat's $20 plan doesn't have 16 GB machines | Choose the smaller size it offers, or **Open Billing** for a larger plan. Only this sandbox waits. |
| Fly's Free plan holds 3 sandboxes | Asleep or awake, and one of them is the one amux prepares for a repository. Delete one you no longer need, or choose **Open Billing** for a plan that holds more, then **Try Now**. |
| boat won't start this sandbox | boat's own words are under it, mostly that your account can't have a machine that big. Choose the smaller size it offers, or have boat raise your limit. |
| You've used all the starts your boat plan includes for now | Nothing. The sandbox starts by itself at the time it says. After you've changed your plan, choose **Try Now**. |
| Starts when another sandbox sleeps | You have as many awake as boat allows. Wait, or choose **Sleep**, which names the one that has had nothing to do for longest. |
| Your computer is short of memory | It has no room for another sandbox now. Wait, or choose **Sleep**, which names the one that has had nothing to do for longest. One that hasn't started yet can go elsewhere: **Run It in the Cloud** uses the provider you have, or has you connect one. |
| Paused: your computer is low on memory | Nothing. The sandbox continues from where it stopped once there's enough. |
| Your computer's disk is nearly full | Make room on it, or delete sandboxes you no longer need. They sleep until there is. |
| Sandboxes have used all the disk you allow | Delete one you no longer need, or choose **Raise the Limit**. |
| Starts when your computer is ready | You only just turned sandboxes on there, and it's still downloading. The sandbox starts by itself. |
| Your computer is offline | Turn it on. As with any agent there, nothing is sent until it's back, and what you wrote stays in the box. |
| This sandbox ran out of memory | Choose **Use a Bigger Machine**. |
| This sandbox ran out of memory and started again | It used more than its size, and your computer stopped it. Its files are there; what was running isn't. Choose **Use a Bigger Machine** if it needs more. |
| This sandbox is nearly out of room | Its disk is almost full. An agent at work is told so too. **Ask the Agent to Clear Space** writes that in the box for you to send. |
| Starting the sandbox, Getting or Setting up your repository | Nothing. It's on its way, and the clock counts from when you sent the message. |
| boat is taking longer than usual | Nothing. amux keeps trying. **Check Status** opens boat's page about problems there. |
| boat is slow to start sandboxes right now | Nothing. amux keeps trying. What boat itself says is under it. |
| This sandbox started but didn't answer, so amux stopped it | amux tried for 15 minutes. Choose **Try Again**. |
| The repository's setup failed | It failed in this sandbox, or its packages did not install. Your agent works all the same, and is told what failed. **Ask the Agent to Fix It** writes that in the box for you to send. |
| boat no longer has this sandbox | The machine is gone, with what wasn't pushed. You can still read the chat. **Start from Its Branch** begins a new agent where the last one pushed. |
| amux Pro has ended | Your sandboxes are still in your boat account, and work again once you have Pro. |
