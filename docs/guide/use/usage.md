---
title: Usage
description: See how much of your Claude, Codex and Antigravity limits is left on every device, and what your agents used.
sidebar:
  order: 4
---

Every amux app shows how much of your subscriptions is left and what your
agents used, across all your devices at once. An account you're signed in to
on several devices is shown once.

## At a glance

On the Mac and the phones, a small ring shows the account that's closest to
its limit, out of the ones you used in the last week. The solid arc is what's
left of its tightest limit, and the faint one behind it is the next tightest.
The ring empties clockwise. It turns yellow when a tenth or less is left. When
the provider has stopped your agents until the limit resets, only a red tip is
left.

- **Mac**: the ring is above Settings, at the foot of the bar on the left.
  Rest the pointer on it to see every account. Click it, or press ⌘3, to open
  Usage.
- **iPhone and Android**: the ring is at the top of the agent list. Tap it to
  open Usage.
- **Terminal**: the top line of home says the same in words, such as
  `Codex 9% left`. Press `u` to open Usage.

If you pay by use, with an API key or through a cloud platform, there's no
limit to show. You see a bar chart instead of a ring, and Usage still shows what
your agents used.

## Limits

Each account shows its tightest limit: how much is left, when it resets, and a
mark for how much would be left if you'd used it evenly so far. A bar that
stops short of the mark is being used faster than it lasts. When a limit would
run out before it resets at the rate you're going, Usage says around when.

Open an account to see all its limits, including ones for a single model.
They're read again whenever you open Usage, and about every half hour
otherwise.

## Redeem a Codex reset

Codex sometimes grants you a reset, which starts your limits again before
their time. The ones you have are on the Codex account's page, with when they
expire. Choose **Redeem…**, and amux asks you to confirm first, because a
reset can't be given back. It's redeemed by one of your devices that's signed
in to that account, so one of them has to be in reach.

## Activity

Below the limits is what your agents used **Today**, in the last **7 days** or
in the last **30 days**:

- **Tokens**, and how many of them were read from the provider's cache, which
  costs far less than reading them anew.
- **Time working**, added up over your agents.
- **Value at API prices**: what the same work would cost bought by the token.
  It isn't what you pay on a subscription. A model amux has no price for says
  **Not priced**.

The chart stacks each day, or each hour of today, by provider. Point at a bar,
or tap it on a phone, to see what it holds. Below it are the models and the
repositories that used the most. An account's page lists the agents too,
including ones you've deleted.

Each device keeps what its own agents used, for 90 days, and answers when you
open Usage. If one is off or out of reach, Usage says so, for example
**2 of 3 devices, not build-box**, and its part is missing until it's back.

Only work done through amux is counted here. The limits are the provider's
own, so they include everything you use that account for.
