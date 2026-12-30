---
title: Secrets
description: Let an agent use a key or a password without ever giving it one. How to save secrets, what you allow when an agent asks, and which of your devices can open them.
sidebar:
  order: 5
---

Agents often need a key: to read graphs at your hosting company, look up a
failed payment, or restart a server. Paste one into the chat and it stays
there, in the agent's history and in every copy of it.

Save it as a secret instead. The agent says what it wants to do, you allow it,
and amux sends the request with the key in it. The agent gets the answer and
never sees the key.

## When an agent asks

You don't have to set anything up first. When an agent needs a key, its chat
shows a card, and your phone says that the agent needs you.

The card says which key it wants, why, the only site the key is sent to, and
the request itself.

- **It asks for one you saved.** The card names it, with your description. If you
  have two with that name, choose one. **Choose Another…** shows the rest.
- **It asks for a new one.** Paste it on the card. **Get one** opens the page
  where you can make it. The agent chose that link, so look at where it goes.
  The agent also suggests a name and a description: correct them, as your agents
  choose by them next time. **Save in Secrets** keeps the key. Turn it off and
  it's used only for this. If you have one that will do, press **Choose a Saved
  One…**.

amux never picks a key for you because it has a similar name or is for the same
site.

Then allow it, or press **Not Now**. **Reply Instead** refuses it too, and tells
the agent what to do in its place.

An agent doesn't wait with its work half done. It keeps working on what doesn't need
the key, and starts again when you've answered. You can answer hours later, from
any of your devices. If the agent is in a sandbox that's asleep, your answer
wakes it.

### What you allow

| The agent wants to | You allow |
|---|---|
| Read something | Reading from that site until the agent is done |
| Change something | That one request, which you see whole. The agent may then read from that site until it's done, to check that it worked |
| Send your key to a site it isn't saved for | The same, at the new site |

An agent is done when the turn in which it gets the answer has ended. After that
it has to ask again. While it can read a site, its chat says so above the
message, with **Stop** beside it. Stop also takes back whatever still waits for
you, and so does stopping the agent in its chat.

The chat keeps what came of it: "You allowed Hetzner", each request the agent
made with your key, and "Hetzner is locked again" once it's done. Open a request
to see what was sent and what came back. Your key is in neither.

When several requests for one site wait, they're one card. **Allow Only Reading**
does those that read, and keeps asking about the rest.

"Read" is what the request says it does. Nearly every service keeps to that, but
amux can't check it. GraphQL queries count as reading, and mutations as changes.
When a service lets you choose, make a key that can only read.

### A command

Some work takes a program with a key, such as a deploy. The card then shows the
exact command, the folder it runs in and why. Allow it and amux runs it once,
with your key. The agent gets what it printed, with `••••` where your key was.
Running it again asks you again.

While it runs, it's in the chat's list of what runs in the background, where you
can stop it: press **ctrl+o**, then **x**, in the terminal. **Stop** in the chat
leaves it running.

You allow what you see, so look at what the command is. When it names a file of
the project, amux compares that file with the main branch at GitHub, since an
agent can change it on its own branch:

| The card says | You can |
|---|---|
| **This script was changed on this branch.** | Press **See Changes** to read them in the review. For a command in a terminal, press **Read It** |
| **This script isn't in Git.** | Press **Read It** |
| **This script couldn't be compared with GitHub.** | Press **Read It**. GitHub couldn't be reached, or the project isn't there |
| **Agents can change any file in a sandbox, so read this script before you allow it.** | Press **Read It**. Every script a sandbox runs says this, unless it was changed or isn't in Git |
| Nothing | It's the script everybody has |

amux looks only at the file the command names, and not at what that file calls.
A program that runs the project's scripts, such as `npm` or `make`, names none
of them.

Hiding has limits. A program that prints only a part of your key, or encodes it
first, puts that in the chat.

### From a terminal

You can use a secret in a terminal of your own too, on a server you reached from
your phone or in a sandbox for example:

```
amux secret run --env FLY_API_TOKEN=Fly -- fly deploy
```

Your devices show a card, "A command on" and the device's name, with the exact
command and folder. Allow it and the program starts in that terminal, with the
key in the variable you named. You see what it prints and can type to it.

A Mac or PC tells you with a notification when amux is open there but its window
isn't in front, or shows another of your profiles: "A command on atlas needs
your Fly key", with the command. Click it to see the card.

The terminal says which of your devices can allow it in the amux app, and then
which did. It works on a computer you haven't said is yours: the names go to
your devices, and the one where you allow it finds the key. If no secret has
that name, the card in the app has a field to paste the key in.

amux can't tell who typed a command, so allow it only if you just ran it. It
waits for as long as the terminal does: **⌃C** takes the card back. Nothing hides
the key in what the program prints. An agent can't use this. It has to ask with
its own tool, which does.

### A new site

An agent can ask to send a key you saved to a site you didn't save it for. The
card shows both. It may be right, as when a service has a second address. But
the agent chose the site, and may have read about it somewhere it shouldn't
trust. Send the key only if you know who the site belongs to. **Save This Site
Too** adds it to the secret.

## Save a secret

Open **Secrets**, the keyhole beside Usage in the Mac or Windows app (⌘5, or
**Ctrl+5** on Windows), or from your picture on a phone. In the terminal app
press `v`. In a shell, `amux secret add <name>` saves one, and with a name you
have it replaces that key and keeps the rest.

| | |
|---|---|
| **Name** | What you call it, such as `Hetzner` |
| **Key** | The key or the password. Nothing shows it again, so keep your own copy if you need one |
| **Description** | What the key is and can do: `Read-only key for the shop's servers`, with an account number that goes with it. Agents choose a secret by this |
| **Websites** | Where it may be sent, such as `api.hetzner.cloud` |

Your agents, in sandboxes too, can see the name, the description and the
websites of every secret, so that they can ask for the right one. They never see
a key. Only you can change what a secret says.

To change one, choose **Change…** in its menu. You can change the description on
any device. The name and the websites say where the key may go, so they're
locked with it: a device that can't open the secret asks for the key again to
change those.

### Secret, sign-in or shared file

| | Who uses it | You're asked each time | Where it is |
|---|---|---|---|
| **A secret**, such as a Hetzner key | An agent, on any device | Yes | **Secrets** |
| **A sign-in**, such as Claude or GitHub | The agent itself | No | **Sandboxes**, for all of them. **Devices**, for one device |
| **A shared file**, such as `.env` | The project, in a sandbox | No | **Sandboxes**, beside the repository |
| **A provider's key**, such as boat's | amux, to start [sandboxes](sandboxes.md#use-the-cloud) | No. No agent has it | **Sandboxes**, beside the provider |

If an agent may have a key without asking, such as a test key the project needs
to run, put it in the project's `.env` and not here.

## Which devices can open them

Your secrets are on all your devices, locked. Only some can open them:

| | |
|---|---|
| **Mac, iPhone** | After Face ID, Touch ID or your passcode, each time |
| **Android** | After your fingerprint, face or screen lock, each time |
| **Windows, Linux and the terminal app** | Can't open any. They can save new ones once another device can open them |

On a device that can't, the card says which of yours can. You can also paste the
key there, for that once. A key you paste where it can't be saved is gone after
that: the card says so, and the agent knows to ask you for it again.

The first device you save a secret on can open them. Let in another from the
Secrets page there, which shows a tick beside each that can. With two, you don't lose your secrets when you lose one.

When you unpair a device, the page says which secrets it could open, until each
has a new key or is deleted. The keys are still locked there.

If none of your devices can open a secret any more, nobody can. Delete it, and
make a new key where the old one came from.

## What amux does with the key

- It goes from the device where you allow it to the device the agent runs on,
  over the [encrypted link](../understand/security-and-privacy.md) between them.
  The agent's own amux process sends the request from there, and keeps the key
  only in memory, until the agent is done.
- It's sent only over HTTPS and only to the site on the card. If the site sends
  amux on to another address, the key doesn't follow.
- Each request is sent once. If the connection drops half way, the agent is told
  that it may have gone through, and has to ask before it tries again.
- If the site's answer repeats the key, the agent sees `••••` in its place.
- The key is never in the chat, in amux's history or in a problem report.

Two things to know when you choose what to allow:

- **Some keys can read other keys.** A few hosting services answer a read with
  other secrets of yours, and those are then in the chat. Give agents a narrower
  key there.
- **E2B can pause a sandbox by itself.** amux forgets your keys before it lets a
  sandbox sleep. E2B also pauses one after an hour or more, in the middle of its
  work, and then keeps the machine's memory in your own account there.

This keeps a key out of an agent's way. It isn't a wall against an agent that
sets out to steal one: agents run commands as you, so one could try to read
what other programs on that device hold.
