---
title: Keys agents never see
description: Let an agent use a key, such as your hosting provider's, without the key ever being in the chat. What you allow, what the agent gets, and what this doesn't protect you from.
sidebar:
  order: 6
---

Agents often need a key: to read a graph at your hosting provider, or to look at
a payment that failed. If you paste it into the chat, it's in the chat for good,
on every device that shows it and at the company that runs the model.

With amux an agent can use a key without seeing it. It says what it wants to
send, and where the key goes. You allow it on any of your devices, amux sends the
request with the key in it, and the agent gets the answer.

This is for keys an agent shouldn't have. A key it may use without asking belongs
in your project's `.env`, which agents can read.

## What you allow

| The agent wants to | Allowing it covers |
| --- | --- |
| Read from a website | Reading from that website until the agent is done |
| Change something | That one request, exactly as you see it. Then the agent can read there, to check that it worked |

"Until it's done" is the end of the turn in which it reads the answer. After
that it has to ask again.

- **You can take your time.** The agent goes on with what doesn't need the key and
  then stops. When you answer, amux sends the request and the agent goes on with
  the result. If it's in a sandbox that's asleep, your answer wakes it.
- **You can stop it.** Stop ends the reading at once, and takes back whatever is
  still waiting for you.
- **Each request is sent once.** If the connection drops half way, the agent is
  told that it may have gone through, and it has to ask before it tries again.

amux decides whether a request reads by its kind, not by what the website does
with it. Nearly every service keeps to that, but a few change things when they're
only read from. GraphQL queries count as reading and mutations as changes.

## What the agent gets

The website's answer. If your key comes back in it, amux shows `••••` in its
place, also in the file it makes of a long answer.

amux sends a key over HTTPS only, to exactly the address you allowed. If the
website sends the request on to somewhere else, amux doesn't follow it.

## What this doesn't protect you from

- **A key that can read other keys.** Some hosting services answer a read with
  other secrets of yours, and those are then in the chat. Give agents a narrower
  key there.
- **An agent that sets out to steal a key.** While amux uses it, it's in amux's
  memory on the computer the agent runs on.
- **A sandbox its provider pauses.** amux forgets your keys before it lets a
  sandbox sleep. E2B also pauses one by itself after an hour or more, and then keeps
  the machine's memory in your own account there.
