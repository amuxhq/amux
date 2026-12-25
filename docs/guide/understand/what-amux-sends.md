---
title: What amux sends
description: The usage counts amux sends to amux.sh, every event and every field, what it never sends, and how to turn it off.
sidebar:
  order: 3
---

amux sends a small number of usage events, so we can tell whether people
install it, get it working across their devices, come back to it, and run
into the limits of the free plan. They are counts and choices, never content.
What you type, what your agents say, and the names of your devices, folders
and files stay on your devices.

This page lists everything that's sent, field by field.

## Turning it off

Usage counts are on by default, with nothing to accept first. Setting up a
device says so in one line, on its first screen. To turn them
off:

- **On a Mac, Linux or Windows machine:** turn off **Send usage counts** in the terminal
  app's Settings, or run `amux config set telemetry false`. amux
  stops sending at once, and nothing it records while off is sent later.
  `amux status` says whether it's on. A machine on nightly builds keeps
  usage counts on: switch it back to stable first (below).
- **On the iPhone:** turn off **Share Usage** in **Settings**. The app's App
  Store privacy label lists what it collects.
- **On Android:** turn off **Share Usage** under **This Phone** in
  **Settings**.
- **With `DO_NOT_TRACK`:** amux started with `DO_NOT_TRACK` set to anything
  but empty or `0` sends nothing, whatever the setting says. It has to be set
  where amux starts, though. amux started at login, or by a service manager,
  doesn't see a variable set in your shell profile, so on a desktop the
  setting above is the switch that always works.

Copies of amux built for working on amux itself, and amux's own tests, never
send usage counts. Every copy you install, and any you build the way it is
released, follows your **Send usage counts** or **Share Usage** setting and
`DO_NOT_TRACK`.

## Where it goes

Each device posts batches of events to `https://amux.sh/api/events` (or to
the amux.sh a profile is signed in to). amux.sh checks every event against
the list on this page, drops anything else, works out the country from the
request's address, and passes the events to [PostHog](https://posthog.com)
in the EU, where we read them. amux.sh never passes on or stores the full
address; PostHog receives at most the first three parts of an IPv4 address
or the first three groups of an IPv6 one, uses it to find the country and
then discards it.

A profile that is signed in to an amux.sh account sends the account's token
with its events, so its events are joined to that account. A profile that
never signed in sends no token and is known only by its random device id.

Events wait in memory and go once a minute, or sooner once 50 have
gathered. A batch that cannot be sent is tried twice more and then dropped.
Nothing is written to disk to be sent later.

## The ids

| Id | What it is |
|---|---|
| `installation_id` | A random id made the first time amux starts on a device (or the app on a phone) and kept with amux's data there. It counts installs. |
| `host_id` | The random id of one profile on that device, the same one its paired devices know it by. Every event is filed under it. |
| `remote_host` | The device id of *another* device: the one a prompt, an answer or a new agent came from, or the one this device just paired with. |

A prompt, an answer or a new agent is counted once, by the device the
agent runs on, under that device's setting for usage counts. When you use
your laptop or your phone to send a prompt to an agent on your desktop, the
desktop counts it and the laptop or phone does not, and its `surface` says
which app you sent it from.

`remote_host` is how we tell that two devices belong to the same person
without an account: in that case the desktop's event names the laptop's or
the phone's id. That is a map of which of your devices talk to each other,
by random ids only. It never includes a device's name or address.

A reinstall makes new ids. Deleting amux's data on a device, or removing the
app, forgets them.

## On every request

| Field | What it is |
|---|---|
| `installation_id`, `host_id` | As above. |
| `platform` | `macOS`, `Linux`, `Windows`, `ios` or `android`. |
| `os_version` | The operating system's version: the product version on macOS and iOS, the Android release, the kernel release on Linux, and on Windows its version and build, such as `10.0.26100.2605`. |
| `arch` | The processor architecture, such as `aarch64`. |
| `version` | amux's version. |
| `channel` | The release channel the device follows: `stable` or `nightly`. |

## The events

Every value below is one of the listed words, a number, `true` or `false`,
a version, a device id, or the name of one of amux's own checks. No event has
a field for free text.

| Event | Sent when | Properties |
|---|---|---|
| `installed` | amux starts on a device for the first time. | — |
| `checked_in` | Once a day for each profile while amux runs. | `agents_running`, `agents_created_24h` and `turns_24h`: counts of this device's agents running now, created in the last day and turns they finished since the last check-in, each by kind (`claude`, `codex`, `antigravity`, `opencode`, `grok`, or `custom` for an agent you added yourself, whose id is never sent). `paired_hosts`: how many devices are paired. `hosts_by_route`: how many are reachable now `direct`, through the `relay` or over `ssh`. `relay_carrier`: `quic` or `tcp`, while connected to the relay. `signed_in`: whether the profile is signed in. `tier`: `free` or `pro`, while connected to the relay. |
| `updated` | amux starts on a newer version than last time. | `from_version`, `to_version` |
| `update_rolled_back` | amux starts on an older version than last time, because the newer one was put back. | `from_version`, `to_version` |
| `daemon_crashed` | amux starts and finds that its last run stopped without shutting down, with the device still up. | `crashed_version`: the version that stopped. |
| `app_crashed` | The Mac or iPhone app opens after the system stopped it. | `surface`: the app, `mac` or `ios`; `version`: the version that stopped. Nothing about why: that is in a [crash report](#crash-reports), which is sent only if you say so. |
| `client_opened` | The terminal client starts, the Mac or Windows app opens, the iPhone or Android app comes to the front, or the browser extension connects; at most once an hour. | `surface`: the app, `terminal`, `mac`, `windows`, `ios` (the iPhone app, which sent `phone` before), `android` (the Android app), `browser`, or `other` for a client someone else built. |
| `agent_created` | A new agent is started on this device. | `kind`; `from`: `here` (asked for on this device) or `paired_host` (asked for from a paired device or phone), with `remote_host` for a paired one; `by`: `person` or `agent` (an agent starting another); `surface`: for a person, the app they asked from, one of the words `client_opened` lists, even when it runs on another device. One an agent started has no `surface`. |
| `prompt_sent` | A prompt you sent to one of this device's agents is accepted. | `kind`; `from` and `remote_host` as above; `surface`: the app you sent it from, as above; `queued`: whether it waits behind a turn already running. |
| `ask_answered` | Your answer to a question or request from one of this device's agents is accepted. | `kind`; `from`, `remote_host` and `surface` as above; `ask`: `question`, `permission`, `plan`, `form`, `link` or `grant`. |
| `pairing_started` | This device asks another to pair, is asked, or a code it showed is scanned. | `role`: `joiner` (asked, or scanned the code) or `offerer` (was asked, or showed it); `method`: `ask` (both showed a number), `invitation` (a QR code or link), `introduction` (another of your devices had it pair with this one) or `ssh`. |
| `pairing_succeeded` | A pairing finished and each device trusts the other. | `role`, `method`, and `remote_host`: the device paired with. |
| `pairing_failed` | A pairing did not finish. | `role`, `method`, and `reason`: `declined`, `busy`, `unreachable`, `timed_out`, `abandoned`, `bad_invitation` (a code used already or no longer shown), `already_paired`, `needs_pro`, `too_old`, `self_pairing` or `other`. |
| `signed_in` | A profile signs in to an amux.sh account. | `via`: `browser` (the account service's pages, from this device) or `paired_device` (it accepted a paired device's offer of its account). |
| `sign_in_failed` | Signing a profile in did not work. | `reason`: `rejected`, `unreachable`, `account_elsewhere`, `profile_conflict` or `other`. |
| `sign_in_offer` | A signed-in device offered a paired one its account, and the offer was shown, accepted or dismissed. | `role`: `offerer` (the signed-in side) or `receiver` (the side offered the account); `outcome`: `shown` (a client put it in front of its person), `accepted` or `dismissed`. |
| `signed_out` | A profile signs out. | — |
| `relay_refused` | The relay refused to carry traffic because the account is on the free tier; at most once an hour. | — |
| `paywall_viewed` | The iPhone app's subscription page opens. | `from`: the tab it was opened from, `agents`, `hosts` or `you`. |
| `purchase_started` | The iPhone app starts a purchase with the App Store. | `interval`: `monthly` or `yearly`. |
| `onboarding_step` | A step of the first-run setup is shown, confirmed or skipped. | `step`: `welcome`, `pair_phone`, `keep_reachable`, `sign_in`, `repositories` or `first_agent`. `outcome`: `shown`, `done` or `skipped`. `surface`: the app the step was on, one of the words `client_opened` lists. |
| `repositories_chosen` | The repositories step is confirmed. | `kept`: how many folders were kept; `suggested`: how many were suggested. Numbers only, never the folders. |
| `page_review_sent` | Comments on a web page, made in the browser extension, are sent to an agent. | `comments`: how many comments; `quotes`: how many were on selected text; `regions`: how many were on a dragged box. Numbers only, never the page, its address or the comments. |
| `check_failed` | amux caught one of its own bugs: something it checks as it works came out wrong in the background service (`daemon`), an agent, the relay, its choice of how to reach a device (`path`), or a chat's history in an app (`transcript`), or a piece of work took longer than it may. At most once per check every ten minutes. | `core`: `daemon`, `agent`, `relay`, `path` or `transcript`. `check`: which check, by its name in amux's source, such as `daemon.generation_fell`. `cause`: `invariant` (something came out wrong) or `over_budget` (it took too long). `held_back`: how many more times the same check broke since the last one was sent. |

A prompt or answer sent to another device's agent is counted once, by the
device that runs the agent, as its `from` and `remote_host` say; the
device or phone where you sent it does not count it too. SSH pairing is
counted once amux on this device trusts the other one; an SSH exchange that
fails before that is not counted.

## What is never sent

- What you type: prompts, answers, messages between agents, drafts.
- What agents produce: their output, tool calls, files, diffs and logs.
- Names: your name and email, device names, profile labels, agent names.
- Paths: folders, repositories and file names.
- Secrets: pairing codes and numbers, keys, tokens other than the account
  token described above.
- Your IP address beyond what is needed to find a country, as described
  above.

## Problem reports

Problem reports are separate from usage counts. A report goes to amux.sh only
when you send one yourself, from the terminal app, iPhone or Android, or
automatically when amux catches one of its own bugs or stops unexpectedly, if
you turned on automatic reports. Automatic reports are off unless you turn them on: setting
up asks, and you can change it later with **Send reports automatically** in
Settings, **Send Automatic Reports** on iPhone and Android, or `amux config set auto_reports true`.

A report you send yourself includes the screen you froze to report it, as
you saw it, with your marks and your note. On both iPhone and Android, taking a
screenshot inside amux offers to open **Report a Problem** (which you can
dismiss if you just wanted a regular screenshot). On Android, you can also tap
any box you dragged and choose **Hide** to black out sensitive text or details
in the image before it leaves your phone. Anything you leave visible on that
screen—including chat text—goes with the report, so look before you send.

Everything else in a report, and the whole of an automatic one, carries the
shape of what went wrong, not its content. Which steps ran, in what order,
how big things were and how long they took are kept. Every word of your
chats, your code, and the names of your devices, folders and files are
emptied out or masked before the report leaves your device. amux's own logs
go with it, with paths, email addresses and device and user names masked.

You don't need an account to send a report. Signed in, it is filed under your
account, and deleting your account deletes its reports. Signed out, it is filed
under no account.

Every part of a report is listed, for those who want the detail, in
[amux's notes on debugging](../../DEBUGGING.md#sending-reports).

## Crash reports

When the Mac or iPhone app quits unexpectedly, it asks the next time you open
it whether to send a report. **Send** sends that one, **Always Send** also
turns on automatic reports, so it doesn't ask again, and **Don't Send** keeps
it on your device. With automatic reports on, it is sent without asking.

When amux itself stops unexpectedly, in the background service, an agent's
process or the terminal app, nothing asks: the report is sent the next time
amux starts if automatic reports are on, and otherwise stays on your device.

A crash report says where amux stopped, and nothing it was working on:

- which app it was and its version, the system's version, the device's model
  and its processor;
- the calls it was in when it stopped, as positions in amux's own code and the
  system's;
- why the system stopped it, as the system's own codes;
- for amux itself, the line of our source that stopped it, and its message
  only when that is fixed text we wrote. A message put together as it ran can
  name a file or repeat what was typed, so it is left out.

It has no screen, no chats, no logs, and no file or device names. Android's own
crash reports go to Google if you share them with developers there; amux
doesn't send any.

## Nightly builds

A machine that follows nightly builds sends both usage counts and automatic
reports: nightly builds are amux's newest, and what they send is how a
problem in one is found before it reaches stable. So turning on **Nightly
builds** in Settings turns both on, after asking, and `amux config set
channel nightly` is refused until both are on. While the machine is on
nightly, both stay on: Settings shows them locked, and `amux config set
telemetry false` or `amux config set auto_reports false` is refused. Turn
**Nightly builds** off, or run `amux config set channel stable`, and both
stay on until you turn them off yourself. `DO_NOT_TRACK` still stops usage
counts on a nightly machine that amux starts with it set.

A test in amux's source checks that this page names every event and every
field a device can send, so the list above can't fall behind the code.
