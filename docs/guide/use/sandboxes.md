---
title: Sandboxes
description: Give an agent a Linux machine of its own, on your computer or in the cloud. How to set your computer up or connect a provider, start one, and what its agent can read.
sidebar:
  order: 5
---

A sandbox is a Linux machine of its own for one piece of work. It has a clone
of your repository and one agent working in it. It runs on your Mac, on a Linux
computer of yours, or in the cloud.

That's useful when you want to:

- close your laptop, or start work from your phone, and have the agent carry on:
  for that, run it in the cloud or on a computer that stays on
- run several agents on one repository without them getting in each other's way
- let an agent install things and run commands without touching your own files

You talk to an agent in a sandbox as you do to any other, from every device
you've paired.

## What you need

- **Somewhere to run it.** [Your Mac](#on-your-mac) or
  [a Linux computer of yours](#use-your-own-computer) costs nothing more and needs no
  account. Or a provider, a company that runs the machines:
  [Fly Sprites](https://sprites.dev), [E2B](https://e2b.dev) or
  [boat](https://boat.dev). You pay them for the machines, not amux, and
  [Usage](usage.md#sandboxes) shows what they charge.
- **For a provider,
  [amux Pro](https://amux.sh/docs/account/plans-and-billing/)**, with your
  devices signed in to that account: they reach a sandbox there through amux's
  relay.
- **Claude Code or Codex**, on a subscription you already have. Other agents
  don't run in sandboxes.
- **A repository with an address on the internet**, such as one on GitHub. A
  sandbox makes its own clone, so it can't use one that's only on your disk.

## Choose a provider

They all do the job. These are the differences you may notice:

| | boat | Fly Sprites | E2B | Your computer |
|---|---|---|---|---|
| Size to begin with | 8 GB, 4 CPUs | 16 GB, 8 CPUs | 8 GB, 4 CPUs | 8 GB, 8 CPUs, or 4 GB on a computer with 16 |
| Programs still running after a long sleep | Not after about 10 minutes | Usually | Usually | Usually |
| A sandbox can be given another size | Yes | Yes | No, only new ones | Yes |

- **On E2B,** a sandbox can't put itself to sleep. One of your devices does it.
  With all of them off, it runs on after its agent finishes, and you pay for
  it, until an hour has passed. Without a paid E2B plan it also stops after an
  hour in the middle of work. One of your devices starts it again, and the
  agent goes on where it was. If they're all off, that waits until one is on.
- **On boat,** the variables and sign-ins in your default environment there
  reach your sandboxes too, where agents can read them.

You can connect more than one.

## Connect a provider

You do this once. Your other devices get it from the one you do it on.

1. Open **Sandboxes**. In the Mac and Windows apps it's in the bar on the left.
   On a phone, tap your picture at the top of the agent list. In the terminal
   app, press `w` on home.
2. Under **In the Cloud**, choose **Connect** beside the one you want. If you
   don't have amux Pro yet, that comes first, with a free trial if you haven't
   had one. Then the page where you make a key opens in your browser. amux says
   beside it what to press there, and what surprises people about that provider.
3. Copy the key and come back. The Mac and Windows apps pick it up from
   the clipboard. Elsewhere, paste it and choose **Connect**.

From a shell, `amux sandbox connect boat` prints the page to open, then asks
for the key. The others are `sprites` and `e2b`.

## On your Mac

A Mac with Apple silicon and macOS 15 or later can run sandboxes itself. They
work while it's awake.

1. Open **Sandboxes** and choose **Set Up** beside **This Mac**. amux offers it
   at the end of its own setup too.
2. Choose how much memory and disk your sandboxes may have between them. amux
   suggests both, and an idle sandbox takes little of either.

It asks for no password, and downloads about 1 GB, once. The row says how far it
is, and then how much is in use and how many are awake.

A sandbox can't reach your files, your other programs or your home network.

To give them more or less, open the menu on the row and choose **Change Memory
or Disk**. **Turn Off** deletes every sandbox on the Mac and their chats, after
showing you work in them that isn't pushed.

From a shell, `amux setup sandboxes` does the same, and `amux setup sandboxes
--off` turns them off. Your other devices see the Mac in the same list, and can
do all of this from there.

## Use your own computer

Any Linux computer can run sandboxes if it has an x86-64 processor that can run
virtual machines, systemd, and at least 40 GB of disk free. A rented one is
often a virtual machine itself, and then needs what its host calls nested
virtualization.

1. [Pair the computer](../get-started/add-another-computer.md) with one of your
   devices.
2. Open **Sandboxes** on any of them, the computer itself included, and choose
   **Set Up** beside the computer's name. If you add the computer over SSH, amux offers this at the end too.
3. Choose how much memory and disk your sandboxes may have between them. amux
   suggests both. They're ceilings: sandboxes take what they use, up to that.
4. Give your account's password on the computer if it's asked for: setting this up
   needs root. amux uses it once and doesn't keep it.

The computer then downloads what sandboxes start from, about 1.3 GB, and its row
says how far it is. You can close the page. If something fails, the row says what
and has **Try Again**.

A computer that can't run sandboxes is listed with the reason.

**If your account isn't an administrator there,** amux shows a command instead.
Copy it and send it to somebody who is. When they've run it, the computer is ready
for you, and only an administrator can change it or turn it off. Copying the
command tells amux that the computer is yours, so your sandboxes' sign-ins and keys
go to it, as they do to each of your own devices.

**From a shell,** run `amux setup sandboxes` on the computer. It asks for the same
things.

Each sandbox is a virtual machine. It reaches the internet, but not the
network the computer is on or another sandbox, and nothing on the computer but
amux.

Your devices reach these sandboxes through the computer, on any plan and with no
account. They have to reach the computer themselves: on the same network, or over
SSH. Away from it, a phone needs
[amux Pro](https://amux.sh/docs/account/plans-and-billing/), as it does to
reach any of your computers.

- **To change the memory or disk,** open the menu on the computer's row and choose
  **Change Memory or Disk**. Sandboxes that are awake stay awake.
- **When amux on the computer updates,** its sandboxes get the new version too, and
  those awake stay awake. If you switch that amux between stable and nightly, run
  `amux setup sandboxes` there once.
- **When you stop amux there, or shut the computer down,** its sandboxes go to
  sleep first. They wake when you next write to them.
- **To stop,** choose **Turn Off** in the same menu. It deletes every sandbox on
  the computer and their chats, after showing you work in them that isn't pushed. Unpairing the computer doesn't: your
  sandboxes stay on it.

A sandbox that has nothing to do takes about 1 GB, and one at work what it
uses, up to its size. So far more are awake at once than would fit at their full
size. One sandbox may be as large as all you gave them.

When memory gets short, those with nothing to do sleep sooner than usual. If all
of them are at work and together outgrow what you gave them, the one growing
fastest is paused and saved, and goes on by itself, where it was, once there's
room. It's never the last one running, or one whose chat you have open on any of
your devices.

When the disk gets short, sandboxes asleep longest start their programs again
the next time they wake. Their files stay. If that isn't enough, all of them
sleep until there's room. Only what sandboxes have on the disk counts towards
what you gave them.

You can give them more or less at any time, but not less disk than they have. On
a computer whose disk can't copy files by reference (ext4, mostly), a part of the
disk is set aside for them, 40 GB at first. It grows as they fill it, and stays
that large.

## Sign in

Agents in a sandbox need sign-ins too. On the same page, sign in to:

- **Claude**, **Codex**, **Antigravity** or **Grok**, whichever you want to run
  there
- **GitHub**, to clone a private repository, to list its branches and pull
  requests, and to push. A public repository needs it only for pushing.

These are sign-ins of their own, so the ones on your devices stay as they are.
Every sandbox gets them. Sign in once, not once for each sandbox.

An API key works too. If the device you're at has one in its environment, such as
`ANTHROPIC_API_KEY` or `XAI_API_KEY`, the row offers **Use the API Key Here**, and
sandboxes get that key instead of a sign-in. **OpenCode** needs nothing to
start with its own free models, and uses the API keys it finds the same way.

A sandbox has Claude Code and Codex from the start. It installs Antigravity,
Grok or OpenCode when you start an agent with one.

Commits made in a sandbox have the name and email Git has on the computer you
start it from. From a phone, which has neither, they have your GitHub account's
name and its no-reply address. A sandbox's clock is in the time zone of the
device that starts or wakes it.

You can do this on your phone with every computer off. amux starts a sandbox
to sign in on, which takes a moment, and deletes it afterwards. Go to your
browser and back as you need to: you have half an hour.

## Start an agent in one

Start a [new agent](../get-started/first-agent.md) as usual, and change where it
runs from **This Folder**. Under **New Sandbox**, the same menu lists your
computers that run sandboxes or could, and the providers you've connected. Pick
one, or **Add a Provider…** to see the rest. In the terminal app, that's `ctrl+s`
and then `w`.

Next time, a new sandbox runs where the last one of that repository did, or the
last one of any. You can always pick another place.

Then choose what it starts from: the repository's main branch, another branch,
or a pull request. The newest of each are listed, and you can type the name of
any other branch or the number of any other pull request. The sandbox clones
what's been pushed. Commits and changes that are only on your device don't come
along, so push them first. A branch you never pushed can't be chosen until you
do.

amux asks before it starts from a pull request written by someone who can't
push to the repository, or one it can't find.

Before your first one, the page shows everything a sandbox needs on one card:
somewhere to run, a sign-in for the agent you picked, one for GitHub, and the
[files Git doesn't have](#share-files-git-doesnt-have). Each has a tick once it's
there, and a button until then. Your message stays in the box meanwhile. Later the
page only tells you if something is missing.

You don't have to wait for a computer you've just set up. Send the message while
it downloads, and the chat starts by itself once the computer is ready.

From a shell, in a folder of the repository:

```sh
amux new claude --sandbox --prompt "Fix the flaky cart spec"
amux new claude --sandbox --branch checkout --prompt "Finish the gift cards"
amux new codex --sandbox --pr 482 --prompt "Address the review comments"
```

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
fails, new sandboxes go on starting from the disk you had. With sandboxes at two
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

Close your laptop if you like. The agent carries on, and your phone tells you
when it's done or needs you, as with any agent.

A sandbox goes to sleep a couple of minutes after its agent finishes, on boat
after ten, and wakes when you write to it. You don't have to do either. After a long sleep, the first
answer can take 10 seconds or more. Files are always kept. A program the agent
left running, such as a dev server, may need starting again.

A message you send while it sleeps goes once it's awake. Keep amux open until
then. If you close it sooner, the message isn't sent, and its words are in the
box when you open the chat again. You can lock your phone or switch apps: amux
goes on for up to 25 seconds, which is long enough for most sandboxes to wake.

Opening a terminal, the files, the changes or a page the sandbox serves wakes it
too. Until it's awake you see there what the chat says, with the same buttons,
unless amux still has what you last saw.

`amux sandbox list` shows how many each repository has, awake and asleep.

## Give a repository more memory

You don't choose a size when you start an agent. If a build needs more, open
**Sandboxes**, find the repository and pick another size. New sandboxes for it
get that one. On boat, only the sizes your plan has are offered. If your
account doesn't allow one all the same, the chat says that the sandbox won't
start, or that your plan doesn't have machines that big, with a button for the
next size down. Your other sandboxes start as before.

If a sandbox runs out of memory, the program using the most is stopped, usually
a build, so that the sandbox goes on. The agent sees that it was stopped, and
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
the files from. A repository with `//` in its address can't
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
and paths of one computer. If your `CLAUDE.md` pulls in other files with `@`, paste
what they say into the text itself.

## What an agent can read

**An agent can read everything in its sandbox.** That includes:

- the GitHub and coding agent sign-ins you gave sandboxes. The GitHub one
  reaches every repository you can reach, not just the one it's working on.
- the files you shared for that repository
- your instructions and skills, so keep keys out of them

So can any code that runs there: a package it installs, or a test in a pull
request. A sandbox keeps an agent away from your own devices. It doesn't keep
the agent, or that code, away from what's in the sandbox or off the internet.

To keep the risk small:

- Share test keys, not production ones. amux leaves a file that looks like
  production, or can open it, unticked.
- Read a pull request from someone you don't know before you start a sandbox
  from it. amux asks first when it was written by someone who can't push to
  the repository, or when it can't tell who wrote it.

Your provider's key never goes into a sandbox. It's kept on your own devices, which
share it with each other directly, and so are the sign-ins, shared files,
instructions and skills.
amux's servers never have them. The provider runs the machines, so what's in a
sandbox is on its disks.

A device that isn't on your account doesn't get any of this until you say it's
yours. **Sandboxes** asks you about each one.

## When you're finished

**Settle** the chat when you're done with it. Its sandbox stays asleep, and
writing to it later wakes it with everything where it was.

A sandbox goes by itself 28 days after you settle its last chat, once
everything in it is pushed. If commits or changed files exist only there, it
stays until you delete it. Writing to it starts the 28 days over. On a computer
of yours that is short of disk, the ones you settled longest ago go sooner, and
again only if everything in them is pushed.

**Delete** the chat to delete its sandbox. amux looks for work that exists
nowhere else first, such as commits that aren't pushed and changed files, and
lists it before you confirm. Once deleted, it can't be brought back.

**See them all.** On **Sandboxes**, choose a repository to see which of its
sandboxes are awake, asleep and settled, how much room they take on your
computer, and when a settled one goes. **Delete…** beside one deletes it. Under
**Prepared** is the disk its next sandbox starts from; **Build a Clean One**
starts that over.

**Disconnect a provider** from the menu in its row. The sandboxes there stay in
your account with it, and you may go on paying for them. **Delete Them First…**
deletes them before you go.

If **Sandboxes** says that a provider has sandboxes none of your devices knows,
an amux you no longer have made them. **Recover** takes one up again with its
chat, and **Delete…** deletes it.

## If you lose a phone

[Unpair it](../understand/security-and-privacy.md#unpairing) from another
device. Sandboxes that are awake stop answering it at once.

The phone had your provider's key and sign-ins, and unpairing can't take those back.
amux lists what it held, with a link to where you replace each one. Replace your
provider's key first: until then the phone can still wake a sandbox that's
asleep and use it. Then work through the rest of the list.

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
| Paused until your computer has memory | Nothing. The sandbox goes on by itself, where it was. |
| Your computer's disk is nearly full | Make room on it, or delete sandboxes you no longer need. They sleep until there is. |
| Sandboxes use all the disk they may | Delete one you no longer need, or choose **Raise the Limit**. |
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
