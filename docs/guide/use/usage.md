---
title: Usage
description: See how much of your Claude, Codex and Antigravity limits is left on every device, what your sandboxes cost, and what your agents used.
sidebar:
  order: 4
---

Every amux app shows how much of your subscriptions is left, what your
sandboxes cost and what your agents used, across all your devices at once. An
account you're signed in to on several devices is shown once.

## Open Usage

- **Mac**: rest the pointer on the bar chart above Settings, at the foot of the
  bar on the left, to see what's left of every account. Click it, or press ⌘3,
  to open Usage.
- **iPhone and Android**: tap your picture at the top of the agent list, then
  **Usage**. It's there once a device is paired.
- **Terminal**: the top line of home names the account that's closest to its
  limit, out of the ones you used in the last week, such as `Codex 9% left`.
  Press `u` to open Usage.

If you pay by use, with an API key or through a cloud platform, there's no
limit to show, and Usage still shows what your agents used.

## Subscriptions

Each account shows its tightest limit: how much is left, when it resets, and a
mark for how much would be left if you'd used it evenly so far. A bar that
stops short of the mark is being used faster than it lasts. When a limit would
run out before it resets at the rate you're going, Usage says around when.

Open an account to see all its limits, including ones for a single model.
They're read again whenever you open Usage, and about every half hour
otherwise.

## Sandboxes

[Sandboxes](sandboxes.md) on your own computers cost nothing: a line says which
computers run them. If a provider runs some for you in the cloud, Usage shows
what each one charged **Today** and in the last **7 days**. The terminal shows the last
30 days too, where the window is wide enough.

- **boat** sells hours by the month: a bar shows how many are left of the ones
  in your plan, and when they reset. It turns to a warning only when they would
  run out before then, or are used up. boat may let you continue after that from
  what you've paid in, which amux can't see.
- **Fly Sprites and E2B** charge by use, and say how much you used but not what
  it costs. amux works that out from their price lists, so it says **About,
  before credits**: credits and discounts on your account aren't taken off.
  E2B keeps a week of it, so there's nothing there for 30 days.

Only amux's sandboxes are counted in what was charged. boat's hours are your
whole plan's. A provider that doesn't answer shows no figure. Click or tap one
to open its billing page, where your real bill is.

The figures are read when you open Usage, and every few minutes while it's
open.

## Redeem a Codex reset

Codex sometimes grants you a reset, which starts your limits again before
their time. The ones you have are on the Codex account's page, with when they
expire. Choose **Redeem…**, and amux asks you to confirm first, because a
reset can't be given back. It's redeemed by one of your devices that's signed
in to that account, so one of them has to be in reach.

## Activity

Below those is what your agents used **Today**, in the last **7 days** or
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

A sandbox isn't one of your devices, but what its agents used counts, as in
**3 devices and their sandboxes**. It tells your devices as it works, so it
still counts once it's asleep or deleted.

Only work done through amux is counted here. The limits are the provider's
own, so they include everything you use that account for.
