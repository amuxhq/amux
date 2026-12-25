# Performance

*For developers measuring amux, changing a budget, or recording a baseline.*

Performance is a test of a specified workload on a reference machine. Each metric has an absolute budget and, for
some, a drift limit against a reviewed baseline. Because the numbers depend on the machine, performance runs in
the qualification lane on enrolled machines, never in an ordinary push. Claims that do not depend on the machine
(rows and bytes retained, message counts, cache misses) belong in ordinary tests; elapsed time and memory belong
here. How this lane sits beside the others is on [Testing](TESTING.md).

The desktop harness is the `qualification` crate (`crates/qualification/src/perf`); the phone has a suite of
its own, `just ios perf`, which drives the optimised app on the enrolled Mac's simulator (see
[The phone](#the-phone)). How a chat feels to read, opened, switched to, streamed into and paged back through, is
compared before and after a change by the chat benchmarks ([The chat benchmarks](#the-chat-benchmarks)), which
have no budgets.

## Working a budget

A budget is the requirement, and meeting it ends the work: a number that passes is not improved further, and a
number that misses is not argued down. Every change starts from a measurement that names the cause, from the
suite's own marks, the links' logs or a profile, never from a guess at where the time goes; a change made without
one is reverted if the number does not move. The first question of each fix is what work to remove, not what
machinery to add: a round trip, a handshake, a view built before anyone looks at it. A fix states its design in a
sentence, lands with a test or with the suite's number before and after, and is measured as what somebody holding
the phone sees, a frame or a reconciled fleet, not as a function's cost. When a profile points at nothing of ours
to remove, and the next change would only add machinery to work around the platform, the work stops there and the
budget is set again from the profile, with the reasoning recorded beside its number.

## Running it

```sh
just perf                        # every workload
just perf -- --only flood        # the flood alone
just perf --baseline             # record this machine's baseline after every budget passes
just perf -- --only flood --baseline
```

`just perf` builds the `perf` binary in release with the `perf` feature and runs it; the binary refuses to
run from a debug build. The binary accepts nothing but `--baseline` and `--only flood`.

`just perf-profile 'System Trace' 15s` records the flood under Instruments on this Mac and stops it 15 s in, for
reading what the daemon's core thread does and waits on; `just perf-profile 'Time Profiler'` samples a whole run.
The trace and the run's report land in `target/perf-profile/`, and `xctrace export --xpath` turns a trace's
`context-switch`, `syscall` and `time-profile` tables into XML. Two things about Instruments shape the recipe: a
System Trace attributes to the process only the threads still alive when the recording stops, so a recording of
the flood phase must end inside it, and the record of the capacity phase (which ends the run) comes from a whole
run; and only the process `xctrace` launched itself is symbolicated, so the recipe launches `perf` directly rather
than through a shell. A run killed by the time limit leaves its agent processes behind; the recipe kills them.

For the whole run a child process keeps one core busy. An otherwise idle Apple Silicon machine lets its cores drop
into a low-power state between bursts and measures several times slower with wider spread; one busy core is the
repeatable reference state baselines are recorded in (`one busy core (cluster warmer)` in the report and the
baseline). It changes no workload, statistic or budget.

Wait for unrelated builds, simulator runs and other harnesses to finish before a qualifying run: the machine's load
is part of what is measured.

## The flood

The flood is the desktop workload (`crates/qualification/src/perf/flood.rs`). Twenty agents on one host (`desk`)
stream at full rate, and a second runtime (`phone`), linked to it and holding nothing yet, opens the fleet and one
chat. Full rate is the fastest a real provider streams, not the fastest a fake can write: every recording in the
Claude and Codex corpora peaks at 47 provider frames in one second, so each agent sends a message every 20 ms,
about a thousand frames a second on the host. The hosts run with a replica tail and catch-up cap K of 200, and
every agent's history is well past K before the viewer connects.

One run measures, in order:

| Metric | Statistic | Budget | Gate |
| --- | --- | --- | --- |
| `flood fleet caught up`: the viewer's fleet reaching CaughtUp | worst | 1,000 ms | budget |
| `flood chat caught up`: one chat's tail of K entries and snapshot while the rest catch up beside it | worst | 2,000 ms | budget |
| `flood ingest lag`: a journal write to its commit in the store | p99 | 250 ms | budget |
| `flood agent process memory`: each agent process's footprint | peak | 48 MiB | budget and drift |
| `flood host process memory`: the in-process host+viewer daemon footprint during the flood | peak | 256 MiB | budget |
| `flood catch-up under K`: the viewer cut off for K/2 records, then restored, to CaughtUp | worst | 2,000 ms | budget |
| `flood catch-up over K`: the same for 5K records, answered with a reset and a tail | worst | 2,000 ms | budget |
| `flood backlog growth with the daemon killed`: journal growth while the host's daemon is dead | worst | 1,200 MiB/min | budget |
| `flood backlog drain after restart`: every journal read to its end after the restart | worst | 5,000 ms | budget |
| `flood ingest cost per frame`: ingest draining a held backlog alone, per committed frame | median | 100 µs | budget and drift |

The last metric comes from a second phase: the agents write unthrottled while the host's store is held, so ingest
commits nothing until the journals hold a fixed backlog; then the writers pause and ingest drains the backlog alone,
priced over seven equal shares of the frames it commits. That isolates ingest's own cost from how busy writers share
the cores with it.

Memory is the platform's own measure: physical footprint on macOS, resident set size on Linux, private bytes on
Windows (the working set, which Windows trims under pressure and from an idle process, would drift with the
machine rather than with the process). They are not interchangeable and the report names which it used.

### The smoke

The same workload with three agents, a small K and short phases runs in the ordinary test lane so it keeps
working between qualifying runs. It checks that every metric is measured, not the budgets, which hold only for
release builds on an enrolled machine.

```sh
scripts/buck2 run //crates/qualification:integration -- ^flood::
cargo nextest run -p qualification --features perf flood
```

To hand a real client the flood the lane measures, write its topology and serve it (see [TestNet](TESTNET.md)):
`target/debug/perf-topology flood target/flood.json`, then `testnet serve target/flood.json`.

## Budgets and baselines

Budgets are constants beside the workload, in the `budgets` module of `crates/qualification/src/perf/flood.rs`,
each with the reasoning behind its number. The values they rest on (K, the tail N, the facts ring and journal
segment sizes) are on [Parameters](PARAMETERS.md). Changing a budget is a code change reviewed like any other.

A metric either is held to its budget alone ("ceiling only") or also to drift from the recorded baseline median.
Most flood timings are one observation, or sub-millisecond medians that vary several-fold between runs on the same
machine, so drift on them would fail runs for noise; their budget is what they must meet. Agent memory and ingest
cost per frame are stable enough to drift-check. Drift limits come from the unit: 15% for times and percentages,
10% for bytes, MiB and ratios.

Baselines are committed per enrolled machine:

```text
perf/baselines/
  desktop/<hw.model>.json      e.g. desktop/Mac14,6.json
```

A desktop baseline records its schema version, machine model, profile (`release`), features (`perf`),
reference state, and the median of every metric, `null` for ceiling-only ones. The enrolled machines are listed in
`crates/qualification/src/perf/report.rs`: at present one, `pinned-mac`, model `Mac14,6`. A run on a machine not in
the list is refused, and so is a baseline recorded on another model, profile, feature set or reference state, or
one whose metrics differ from the run's. With no baseline on disk, drift is reported as unavailable and the run is
judged on budgets alone.

`--baseline` records the whole workload it ran. It still enforces every absolute budget, and a run outside a budget
cannot become a baseline: a miss is a defect to explain, never a new value to adopt. Review the complete report
before committing the file.

A baseline is only comparable with a run that measures the same way. Whenever a metric's measurement changes,
re-record that metric's baseline in the same commit as the change. `--baseline` rewrites every median, so when only
one measurement changed, keep the other metrics' committed values and commit only the changed one. The ingest cost
per frame moved from 21.0 to 23.8 µs when its measurement changed to a fixed backlog priced over shares (b972f117),
and the new figure was adopted without building the old commit under the new measurement to tell the two apart: the
difference is under 3 ms of daemon time per thousand frames, which no one feels, and the drift check guards the
figure from here. A regression hiding inside that move would have to be found by profiling, not by the baseline.

A baseline, or a run that qualifies a change, counts only when the machine is shown to be in the reference state,
never assumed. Show it in the same session, with the machine state (`uptime`, `ps -Ao pcpu,comm -r | head`,
`df -h`) recorded beside every run:

- **Control.** Build the commit that recorded the current baseline (`git archive <sha>` into a scratch tree with its
  own target directory) and run its `perf --only flood` three times before and three times after the runs that
  count. Both medians must reproduce its recorded value within 5%. One reading is not a control: runs of one build
  differ by several percent.
- **Quiet.** Before each run, no process holds more than a fifth of a core for a minute. After every flood run the
  file-events daemon works through the run's writes for minutes; wait it out.
- **Free space.** Ample free space on the volume the run writes to (the temporary directory's). Ingest cost is file
  writes, and a nearly full APFS volume inflates it: with 5 GiB free on a 926 GiB disk the baseline commit read 8
  to 25% above its own recorded value; with 176 GiB free it reproduced it.
- **Agreement.** Run the build being judged at least three times; the recorded run must fall within 5% of the
  median of that session's runs of the same build. A reading outside that is noise, not a baseline.

## Reading a report

The report names the machine and OS, profile and features and the reference state, then one line per metric:

```text
metric | median | measured | budget | baseline | drift | verdict
flood ingest cost per frame | 21.002 µs | median 21.002 µs | 100.000 µs | 21.002 µs | +0.0% | PASS
  workload=… · seed=0 · identities=… · samples=7 · warm-up=… · start=… · end=…
```

`measured` is the metric's named statistic over its samples; `baseline` and `drift` read `ceiling only` for metrics
without a drift gate. The run fails if any verdict is `FAIL`.

## The relay curve

`just relay-curve` measures how the production relay scales with the hosts holding links to it
(`crates/qualification/src/perf/relay.rs`). At 10, 100 and 1,000 concurrent connections it starts a fresh relay on
loopback, links that many hosts to it in pairs, one pair to an account, then links each pair end to end through the
relay, one host dialling the other through its own link to the relay as a daemon does, and measures three things:
link admissions per second, the level's hosts over the time from the first dial to the last link the relay accepted,
sixty-four hosts dialling at once; stream-open latency, every host opening twenty streams to its partner on their
link one after another, all hosts at once, each timed from the open to the partner's one-byte answer; and aggregate
throughput, every host writing into one stream on that link as fast as the link takes the bytes, read over a
three-second window after a second's warm-up. Each level runs five rounds, each waiting a quarter second after the relay has let the last round's links go,
since their teardown otherwise delays the next round's dials: admissions and throughput are the median round's, and
the latency percentiles are taken over every round's opens together, so the 99th percentile at ten connections rests
on a thousand opens.

```sh
just relay-curve              # measure and print
just relay-curve --baseline   # record perf/relay/<hw.model>/baseline.json
just relay-curve --compare    # judge against it; non-zero outside the noise bands
just relay-curve --udp        # the same over QUIC on UDP; its baseline is perf/relay/<hw.model>/udp/baseline.json
```

By default the hosts link over the relay's TLS-over-TCP listener, the one a deployment runs for hosts whose UDP does
not get through. With `--udp` they link over QUIC on UDP, as a deployment's hosts normally do: each host has a socket
and relay tickets of its own and answers the relay's Retry, and the relay's limit of ten new QUIC handshakes a minute
from one address is lifted for the benchmark alone, since every host here dials from the same loopback address. The
links between partners are QUIC whose packets the relay forwards over those legs. The hosts are bare: a link to the
relay, a link to the partner and raw streams on it, serving no calls, so the work measured is the relay's forwarding,
the partners' QUIC and the carrier's, in the same process with the relay on a runtime of its own. The run records the machine model, OS, cores,
reference state (the flood's busy core) and the load average before and after; the binary refuses a debug build
and a machine that is not enrolled.

The comparison is one-sided: a run passes unless a figure is worse than its baseline by more than its band, and a
faster run is reported as such. The bands are constants beside the workload, set from three consecutive runs of one
build on the enrolled Mac: throughput moved by up to 4% and the median open by up to 2%, so their bands are 15% and
25%; the 99th percentile moved by up to 76% and at a thousand connections falls in one of two modes, so it fails only
past double. Admissions moved by up to 10% at every level over three runs with the Mac busy elsewhere, so their band
is 25%, like the median open's; more admissions per second is better. A baseline from another model, profile, carrier
or reference state, or one recorded before admissions were measured, is refused.

Before the relay forwarded links' packets it carried the hosts' streams itself, and the baseline on the enrolled Mac
was recorded then: about 190 MiB/s from 10 connections to 100 and 160 at a thousand, with the median open at 3, 29
and 294 ms. Forwarded, an open is one round trip between the partners rather than a stream the relay sets up, so the
median open fell to 0.8, 7 and 69 ms. Throughput first fell to 46, 77 and 39 MiB/s, because every 1,200-byte packet
was its own write, a TLS record and a system call on each TCP leg, and the queues behind those writes overflowed on
QUIC's bursts; with each byte-stream path gathering its frames into 64 KiB writes it rose to about 450, 270 and
275 MiB/s, above the carried baseline at every level, with admissions and opens unchanged. A change to the relay shows
when it adds round trips, packets or system calls to a link, or serialises work across links.

Over QUIC on UDP the same benchmark, applied to the starting commit as well, read 32, 29 and 21 MiB/s at 10, 100 and
1,000 connections with the relay carrying streams, admitting 1,491, 1,934 and 2,001 links a second, the median open
at 2.6, 26 and 280 ms and the 99th percentile at a thousand 1.1 s. Forwarded, it carries 42, 41 and 39 MiB/s, admits
1,854, 2,643 and 3,207 links a second, and the median open falls to 1.6, 11 and 111 ms, the 99th percentile at a
thousand to 139 ms. Throughput over UDP stays well under TCP's at every level: each forwarded 1,200-byte datagram
crosses the relay's one UDP socket in and out with a system call of its own, and macOS offers no segmentation
offload, where each TCP leg is a stream of its own written in 64 KiB batches. On Linux, which
offers both, the relay sends and receives runs of packets in one call, and UDP carries more than TCP does.

## The relay under load

`just relay-load CASE...` answers what the curve cannot: what the relay itself costs, how many hosts it holds, and what
the people on it feel when it or their own line is full. It runs on Linux only. The relay and the hosts are processes of
their own on processors of their own (`crates/qualification/src/perf/relay_load.rs`, `scripts/relay_load.py`), and with
`--line` in network namespaces of their own, joined by a link of the delay, speed, queue and loss given. Each case is one
quoted argument:

```sh
just relay-load "--hosts 10000 --idle"                                # what a held link costs
just relay-load "--hosts 1000 --rate 100000 --message 1000"           # how late messages come; each host 100 KB a second
just relay-load "--hosts 1000 --bulk"                                 # every pair as fast as it goes
just relay-load --line delay=50 "--hosts 10000 --within 5"            # all of them dialling in 5 s, as after a restart
just relay-load --line delay=15,rate=20mbit,limit=850 "--hosts 2 --heavy 1 --rate 10000 --message 500"
                                                                      # a chat beside an upload on a home's line
```

A message is timed from when it was due, not from when it was written, so a sender held up counts the wait. `--rival`
adds a TCP upload by the system's own TCP on the same line.

Measured on 2026-12-25 on a 14-core i5-13500 with Linux 6.12, the relay on 8 hardware threads and the hosts on 12:

| Case | Relay | Hosts |
| --- | --- | --- |
| 10,000 hosts idle | 0.17 cores, 816 MiB (83 KiB a link) | linked in 3.4 s, 64 dialling at once |
| 10,000 hosts dialling within 5 s, 100 ms away | 7.3 processor seconds | all linked, half within 0.33 s, 99% within 0.6 s |
| 1,000 hosts, 100 KB/s each, 95 MiB/s in all | 0.7 cores, nothing dropped | median 1.7 ms late, 99th percentile 15 to 27 ms |
| 100 hosts as fast as they go | 1.3 cores | 1,500 to 1,750 MiB/s, run to run |
| 1,000 hosts as fast as they go | 1.3 cores | 1,090 MiB/s |

A server's gigabit card carries about 110 MiB/s of this, so there the card is full long before the relay is busy. What
runs out next is packets: the relay receives and forwards on one thread, which 10,000 hosts sending a small packet each
ten times a second fill at about 80 MiB/s, each packet then a receive and a send of its own. A machine with a faster
card needs that split over several sockets first.

## The phone

`just ios perf` measures the iPhone app itself, on this Mac's pinned simulator, against a served network built for
it: three machines on the phone's local network, signed in to one account at a served relay, forty agents dealt
across them, and one conversation a thousand rows long that streams on cue (`crates/qualification/src/perf/phone.rs`
generates the topology; `testnet journey perf` runs the suite). The app is the `Measured` build: compiled the way
the shipped build is, with the driving door kept in, because an unoptimised Swift build measures the compiler
rather than the app. Every packet between the phone and a machine crosses a gate the run can delay (the served
net's `LanGate` and `LanFaults` verbs), so reaching the fleet is measured over a household network's latency as
well as over none; and once more with the phone away from home, signed in to the relay with every direct dial lost,
which is the path mobile data takes. Away from home every way to the relay is gated: the phone dials a gate in front
of the relay's QUIC carrier (`RelayGate`), each machine already reaches the relay through a gate of its own, and the
net's `NetFaults` verb aimed at `relay` delays them all at once, so a relayed round trip pays the latency on both
legs. The account service is not gated, since a launch reuses the phone's relay token rather than fetching one.

Every number is taken by the app: the launch marks (`Signposts` in `AmuxCore`, emitted in every build) and the
door's `measure` verb, which watches the display, the main thread and the footprint for a stretch while the run
streams into the chat on screen. The script only arranges the workload and judges. Five samples per metric, the
median against the budget; the run stops and says so if a mark it needs never appears or any of a stream's rows
never reach the phone, rather than reporting a number about an idle screen or a lossy one.

| Metric | Group | What is measured | Budget | Worst | Tolerance |
| --- | --- | --- | --- | --- | --- |
| `cold first frame` | cold | Kernel process start to the first presented frame carrying the remembered fleet's rows, the app terminated between the five launches, the machines up | 2050 ms | 2100 ms | 15% |
| `cold store read` | cold | Inside each of those launches, the store's own share: the embedded node's start (opening every profile's store, the listener, the identity) plus the profile on screen opening its fleet from the store and catching up with it, before any host is reached; the main thread's wait between the two is not counted | 160 ms | | 15% |
| `cold fleet render` | cold | From the fleet on screen having caught up with its store to the first presented frame carrying its rows: building the home from what the store held, and the rest of the shell's first frame around it | 130 ms | | ceiling only |
| `reconciliation at 0 ms` | reconciliation | From that point to the first presented frame after every trusted machine's agents were current with the machine, over loopback | 130 ms | | ceiling only |
| `reconciliation at 100 ms` | reconciliation | The same, with every gate holding each packet 100 ms | 250 ms | | ceiling only |
| `reconciliation through the relay at 100 ms` | reconciliation | The same, the phone away from home: signed in to the machines' account at the served relay, every direct dial lost, and every way to the relay, the phone's and each machine's, holding each packet 100 ms | 400 ms | | ceiling only |
| `opening hitch time` | opening | Missed frame time per second from just before a tap on the working agent's row on home until 2.5 s later: the chat's push, its transcript's first build and its activity line starting. The push is the render server's; what this counts is the main thread's stall building the page, during which nothing it animates moves | 70 ms/s | | ceiling only |
| `opening main-thread CPU` | opening | The main thread's share of one core over the same 2.5 s | 10 % | | 15% |
| `opening slowest frame` | opening | What the most expensive frame drawn over the same 2.5 s cost the main thread, waits left out | 16 ms | | ceiling only |
| `returning hitch time` | opening | Missed frame time per second over the 1.5 s in which the chat is left for home again. Home gave up its drawing while it was covered, so it is drawn anew | 70 ms/s | | ceiling only |
| `returning slowest frame` | opening | What the most expensive frame of the same 1.5 s cost the main thread, waits left out | 4 ms | | ceiling only |
| `streaming hitch time` | streaming | Missed frame time per second while fifty rows a second arrive for twenty seconds into the conversation on screen, resting at its tail | 5 ms/s | | ceiling only |
| `streaming main-thread CPU` | streaming | The main thread's share of one core over the same stream | 20 % | | 15% |
| `streaming footprint` | streaming | The process's footprint at the end of the stream | 70 MB | | 10% |
| `streaming frame work` | streaming | What a drawn frame cost the main thread over the same stream, the slowest in twenty | 3 ms | | ceiling only |
| `streaming power` | streaming | What the system reckons the process's CPU drew over the same stream; the display and the GPU are not in it, and a simulator says nothing | 250 mW | | ceiling only |
| `scrolling chat hitch time` | scrolling | Missed frame time per second while a thumb flicks back through the long conversation and forth again for ten seconds | 5 ms/s | | ceiling only |
| `scrolling chat frame work` | scrolling | What a drawn frame cost the main thread meanwhile, the slowest in twenty | 4 ms | | ceiling only |
| `scrolling home hitch time` | scrolling | The same on home, over the forty agents | 5 ms/s | | ceiling only |
| `scrolling home frame work` | scrolling | The same on home | 4 ms | | ceiling only |
| `scrolling power` | scrolling | What the process's CPU drew while the conversation was flicked | 120 mW | | ceiling only |
| `idle transcript commits` | idle | Rows the chat on screen took over five seconds with nothing arriving, after a two-second settle | 0 count | 0 | 0% |
| `idle frames drawn` | idle | Frames a second the app's toolkit drew over the same five seconds, the agent on screen working: its mark moves | 1 /s | | ceiling only |
| `idle power` | idle | What the process's CPU drew over the same five seconds | 5 mW | | ceiling only |
| `idle main-thread CPU` | idle | The main thread's share of one core over the same five seconds, the agent on screen working with nothing arriving: what a never-ending animation costs, which neither count sees | 3 % | | ceiling only |
| `idle home main-thread CPU` | idle | The same on home, after the launch has reconciled and before the conversation opens, the fleet's agents working | 3 % | | ceiling only |

The pages are drawn by our own toolkit on the main thread, so three things are asked of it directly in the builds a
driver can drive (`crates/gui-ios/src/meter.rs`): how many frames it drew, what each cost the main thread in work, and
how long each took with its waits. A frame has 8.3 ms at 120 Hz. The scrolling group moves a page by a finger's own
path, `DoorBench.swift`'s `Thumb` flicking it as somebody skimming does. That thumb is felt by the page alone and not by UIKit's scroll view, so the work UIKit does for a drag of its own is not in the numbers, and the search field over home stays behind when the list is pulled past its top, as it does under no real finger. The driver reads the screen as VoiceOver
would, which has the toolkit describe every page again as it moves; that is paused while anything is measured, since
hardly anyone's phone does it. Power is the system's own reckoning of what the process's CPU drew
(`TASK_POWER_INFO_V2`), without the display or the GPU; the notes carry the GPU's share of the time and every thread's
CPU beside it.

Every budget is a measured median with room over it: a third to a half more for times and shares, and more where a
figure is so small that one run doubles it. The simulator's cold-start budgets are mostly its own loader: about 1.5 s
of the 1.8 s pass before `main` is reached, which a phone does in 12 ms. The simulator reports 60 Hz and composites
through the Mac's display, so hitch time is display-link missed-frame accounting, a proxy for a device's hitch metric.
The 400 ms a phone is asked for stays on the physical-phone checklist in [the iPhone app](IOS.md).

The run prints the marks of every launch. The core starts beside the main thread, about 70 ms on a phone, and the
page's first frame is drawn while the agents are still being read, so they come with the frame after it. Holding the
first page back until they are known was tried and shows them no sooner (298 against 297 ms from the app's start on
the simulator). Whether they make one frame or the next moves the fleet render and the reconciliations by a whole
step from launch to launch, so those are held to their budgets and not to drift.

The driver turns the system's accessibility on to read the screen, and loading it takes the simulator longer than the
app's own start. It waits until the screen is first read, which is after a launch was measured.

Where reconciliation goes, over a gate that holds each packet 100 ms (a 200 ms round trip): one round trip. A
launch resumes each host's link with the TLS ticket and address-validation token its last process kept, so no Retry
and no full handshake intervene, and its first flight carries the link's Hello, the inventory subscription and every
live agent's subscription as early data, on every remembered path and through the relay at once; the host
answers with the catch-up beside its handshake. The phone's link log times each host's catch-up 213 to 219 ms after
the link's first packet, and the reconciliation mark reads a 162 ms median, since the first flight leaves while the
store is still being read. Before, a launch took four round trips, about 760 ms (797 ms in the run this work started
from): two for the QUIC handshake, since a listener answers an address it has not seen with a Retry; one for the
link's Hello and HelloAck; and one for the inventory. A stream to a paired host is plain, with no handshake inside and
no wait to be accepted, and one Session channel per host carries every agent's subscription.

A launch with nothing new carries about 9 KB for a host, both ways together, most of it the resumed handshake; about
30 bytes for each agent in the host's listing; and about 200 for each live agent's subscription. An exited agent held
whole costs its line in the listing alone. A full handshake adds some 20 KB of keys and signatures. Counted on a link
between two hosts in one process, with none, 15 and 45 agents (2026-12-25).

The test gate itself
passes datagrams in the order they came: held each on its own timer, two sent in the same millisecond could swap
places, and a packet overtaking the handshake it followed was dropped and counted lost, costing a round trip a
household network never does.

Through the relay, with the gate holding both the phone's leg and each machine's (a relayed round trip, 400 ms,
crosses both), the pinned Mac measured a 355 ms median against 1,608 ms before, each machine's catch-up logged 420
to 427 ms after the first packet. Both launch budgets are the ungated reconciliation (91.8 ms) plus one gated round
trip, with 15% over that: 336 ms at home and 566 ms through the relay.

A launch leaves its successor new tickets only once the host sends them, when the phone's handshake finishes: two
round trips into a resumed link, one after the catch-up. A launch quit sooner leaves the spare the one before it was
given. The run keeps each launch open until the next is due, ten seconds apart, as a person looking at their fleet
does. A dial with no ticket pays a full handshake: 839 ms through the relay.

`--only cold|reconciliation|opening|streaming|scrolling|idle` takes one group, for working on it; `--baseline` needs a whole run, and
judges it on the budgets alone, since the baseline it replaces is no reference for its own successor.
`--trace <path>.trace` records an Instruments trace through the first sample of one group (`--during`, streaming
unless named; `--template`, Time Profiler unless named), for finding where the main thread's time goes. On the
simulator it is a recording of the whole Mac (xctrace cannot attach to a simulator process here), with the app's pid
in the run's notes to filter by; every table the trace lists is exported beside it as XML, so read the app's process
alone.
`--describe` says which enrolled machine this is and whether its baseline exists without building or launching
anything. Baselines live beside the desktop's:

```text
perf/baselines/phone/<machine>.json      e.g. phone/pinned-mac.json
```

with the same drift rules: the median may grow past the recorded one by the tolerance in the table and no more;
a metric with no baseline is judged on its budget alone and the report says so. The machines:

| Machine | Model |
| --- | --- |
| `pinned-mac` | `Mac14,6` |

A Mac not in the table is refused, not skipped: the suite's own tests hold this page's tables to
`crates/testnet/src/journey/perf.rs`, so enrolling a machine or changing a budget is a change here and there in one commit. The report lands in
`target/ios/perf/report.md` with `verdict.json` and `samples.json` beside it; the served net's own record is under
`target/ios/perf/journey/`. `just ios verify` runs the suite last, as `just ios measured`; the hosted runners are not
enrolled, so it is not in `just ios captures`.

The flood's viewer (above) still reads the fleet and one chat through the same subscriptions the app reads, from a
runtime holding nothing, so its budgets say what the phone waits for on the host's side, without a simulator in the
number; the phone suite says what the app does with it.

### On a plugged-in phone

`just ios perf --device` runs the same suite on an iPhone plugged in over USB: one phone, paired with this Mac, in
Developer Mode, unlocked, with Auto-Lock off for the run, and the signing file `apps/apple/Signing.local.xcconfig`
naming the team the build is signed under. The recipe builds the bridge's phone slice and the `Measured` app for it;
`devicectl` installs, launches and stops the app. The phone and the Mac meet over the phone's USB link, a
point-to-point IPv6 network CoreDevice brings up for a paired phone: the app's door and its LAN socket bind the
phone's address there, and the served net takes `--client-ip` for the Mac's, where the hosts' gates, the relay's gate
and a second listener for the account service listen (a Mac cannot reach its own address on that link, so the
hosts keep loopback). Nothing listens on Wi-Fi. A run installs over the app already there and launches it with
`-amux-fresh-start`, which forgets the app's files, caches and settings as an uninstall would but keeps the local
network permission, so the system never asks for it with nobody there to answer. That is the person's own app if
they use the phone: with `AMUX_IOS_BUNDLE_ID=sh.amux.app.perf` set, the build is an app of its own, Amux Perf, and
theirs is not touched. It asks for the local network once, on its first launch. Before measuring, the door's
`condition` verb reports the thermal state and Low Power Mode; a phone that is seriously hot or saving power is
refused, and a fair thermal state is noted in the report.

The numbers are the app's own, as on the simulator, but the display runs at the phone's rate: the suite's frame
counter asks for 120 Hz, as the app does, so hitch time counts ProMotion frames. The report sets the cold first frame
against the 400 ms a phone is asked for at launch, as a target rather than a budget. A phone's baseline is kept per
model and iOS major version, since an update changes the loader and the frameworks under the app:

```text
perf/baselines/phone/<phone>-ios<major>.json      e.g. phone/iphone-14-pro-ios27.json
```

`just ios profile GROUP [TEMPLATE]` records one group's first sample on the phone under Instruments (Time Profiler
unless named; Power Profiler, Hitches and System Trace are as useful) into `target/ios/traces/`. On a phone
xctrace attaches to the app, so the recording carries its symbols; a launch is recorded by having Instruments launch
the app itself, the one way a launch's trace is symbolicated, which moves the launch's own marks by about a second.

| Phone | Model |
| --- | --- |
| `iphone-14-pro` | `iPhone15,2` |

Each phone's budgets are its own measurements with the same room over them. Units, groups and tolerances are the
simulator's.

| Metric | Phone | Budget | Worst |
| --- | --- | --- | --- |
| `cold first frame` | `iphone-14-pro` | 260 ms | 310 ms |
| `cold store read` | `iphone-14-pro` | 160 ms | |
| `cold fleet render` | `iphone-14-pro` | 90 ms | |
| `reconciliation at 0 ms` | `iphone-14-pro` | 90 ms | |
| `reconciliation at 100 ms` | `iphone-14-pro` | 300 ms | |
| `reconciliation through the relay at 100 ms` | `iphone-14-pro` | 530 ms | |
| `opening hitch time` | `iphone-14-pro` | 75 ms/s | |
| `opening main-thread CPU` | `iphone-14-pro` | 12 % | |
| `opening slowest frame` | `iphone-14-pro` | 14 ms | |
| `returning hitch time` | `iphone-14-pro` | 90 ms/s | |
| `returning slowest frame` | `iphone-14-pro` | 4 ms | |
| `streaming hitch time` | `iphone-14-pro` | 5 ms/s | |
| `streaming main-thread CPU` | `iphone-14-pro` | 30 % | |
| `streaming footprint` | `iphone-14-pro` | 110 MB | |
| `streaming frame work` | `iphone-14-pro` | 3 ms | |
| `streaming power` | `iphone-14-pro` | 60 mW | |
| `scrolling chat hitch time` | `iphone-14-pro` | 5 ms/s | |
| `scrolling chat frame work` | `iphone-14-pro` | 4 ms | |
| `scrolling home hitch time` | `iphone-14-pro` | 8 ms/s | |
| `scrolling home frame work` | `iphone-14-pro` | 4 ms | |
| `scrolling power` | `iphone-14-pro` | 40 mW | |
| `idle transcript commits` | `iphone-14-pro` | 0 count | 0 |
| `idle frames drawn` | `iphone-14-pro` | 1 /s | |
| `idle power` | `iphone-14-pro` | 3 mW | |
| `idle main-thread CPU` | `iphone-14-pro` | 3 % | |
| `idle home main-thread CPU` | `iphone-14-pro` | 3 % | |

On the iPhone 14 Pro (iOS 27.3) the first frame with the agents came 190 ms after the process started over fifteen
launches, where the app whose pages SwiftUI drew took 169 on the same phone the same day. While a chat streams, the
main thread is 19% busy against 31% and the process draws 28 mW against about 120, with no missed frames against 2.5 to
3.7 ms/s; it holds 90 MB against 58, most of the difference being the surfaces of the page in front. What moves on
its own, an agent's mark or a chat's activity line, is Core Animation's to run: with nothing arriving the app draws
no frame and the main thread is about 1% busy.

## The chat benchmarks

The chat benchmarks measure how a chat feels in each client: opening it, switching to another, scrolling back,
opening a folded row, and a long turn streaming in. They also measure the bytes the daemon sends to open a chat.
Unlike the flood and the phone suite they have no budgets and no baselines in the repository. Each run reports
numbers, and a change is judged by running the benchmarks before and after it on the same machine. They run by hand
only, never in premerge or CI.

```sh
just bench-tui               # the terminal client
just bench-wire              # the daemon's bytes, on this host and on a copy
just bench-core              # an app's core: what its main thread waits for
just bench-android           # the Android app on the pinned emulator
just bench-phone             # the iPhone app on the leased golden simulator, or a phone with --device
just bench                   # every one this machine can
just bench-tui --runs 5      # more runs; three by default
just bench-chats             # the benchmark chats as JSON, in target/bench/chats, to read
```

Each benchmark writes `target/bench/<client>.json` and prints a table. Every row of the JSON is one metric of one
case (`case`, `client`, `metric`, `value`, `unit`, `git_sha`, `date`): its median over the runs, with every run's
sample beside it. `notes` says what a run could not measure and why. `$(scripts/built //crates/chat-bench:chat-bench)
table <file>` prints a file's table again. The recipes build through Buck2 and start release builds of the served
daemon and fakes, alongside optimised client builds (`Measured` on Apple and Android, release on TUI).

### The chats

Every client plays the same chats, generated from one fixed seed by the `test-chats` crate. The short chat is five
turns. The long chat is eighty turns, about 7,400 items and 9.5 MB. Each turn has a prompt, 30 to 80 tool calls
(reads, commands, searches, edits) with outputs mostly near a kilobyte and up to 20 KB, thinking before most calls,
a few messages between calls, and an answer of half a kilobyte to four. About one turn in eight is steered mid-turn.
One turn fails with the provider's error and one is stopped by the person. These shapes follow the per-turn numbers
of real stores: tool output's 90th percentile is about 5 KB and its 99th about 20 KB, and answers have a median near
2 KB. The streaming turn runs for 30 seconds. It sends ten items a second, with a burst of fifty every fifth second
and a message that streams in pieces every third second. Three more heavy turns are what a copy has to catch up on.

The chats reach a client the way a real chat does. A served net (`testnet serve`) runs a host whose agent is the fake
Claude playing the chat's script. The door's `PlayChat` verb sends each turn's prompt, steers at a fixed
point in the turn, and interrupts the stopped turn. It waits on what the session stream carries, so it plays the
same chat on any build. The last thing each turn shows carries some fixed words, such as `Answer 80 ends here.`. A
benchmark knows a turn has been drawn when those words are on screen, so it needs to know nothing about how a client
builds its rows.

The terminal and Android benchmarks start a fresh net for each run and stream into the long chat itself. The iPhone
benchmark builds its host once per invocation and measures each run in a fresh client, so its host holds a
second copy of the long chat for the stream. Each run sends one more streaming turn into that copy, and the long chat
that the opens measure stays the same from run to run.

### The cases

| Case | What it measures |
| --- | --- |
| `open cold <chat>` | A client that has opened no chat yet opens one. Measures the time to the first frame that shows the newest turn's words, the longest stretch the client's main thread is busy until then, and the bytes the client receives by that frame and over the next second of quiet |
| `open warm <chat>` | The same, for a chat this client opened before and left. The iPhone opens it from home, five times a run |
| `switch short to long`, `switch long to short` | Going from one open chat to the other. The terminal client and the Mac go there directly; the phones go back through the fleet. The Apple clients switch five times each way a run |
| `scroll back long` | Pages back from the newest turn, each timed from the key or scroll to the first frame that moved: thirty pages, or twenty on the Mac. The iPhone's scrolling is measured by its own suite. Measures the median page, the slowest page, the longest main-thread stretch and the bytes the older rows cost |
| `open folded long` | The newest folded row on screen, opened by a click or tap. Measures the time until the frame changes. A folded row is a folded run of steps today, and a turn's line once finished turns fold; the benchmark finds it by its fold mark (`▸` or `›`) in the terminal and by its tag on Android. The Mac opens up to five folded turns (among the rows it opened with) and the iPhone up to five runs, and both count how many they opened |
| `stream into long` | The streaming turn arriving while the reader follows the newest row. Measures main-thread busy time per second, frames whose work took more than the 8.3 ms of a 120 Hz frame, the longest stretch, and memory growth. The Apple clients watch for 30 s from the moment the turn is sent |
| `stream into long, marks still` | Android only: the same stream again with every mark at work held still, so the breath's cost and the stream's are told apart |
| `type into a stream` | A key pressed about every 80 ms while the streaming turn arrives in the long chat. The terminal client measures each key from when it was due to the end of the frame that shows it. The apps' core measures what an app's main thread waits for the core, how long each key and each taking of changes keeps it, and how long the core is held at a time |
| `reset long` | The terminal client and the apps' core: the daemon is killed and started again under a new generation, so the open chat is sent anew in place of all the client held. Measures the longest stretch or step until the chat is current again |
| `copy up to date with <chat>` | Bytes on the link between two paired hosts while a copy catches up with a chat it last saw empty. A copy keeps itself up to date with its peer's agents before anyone opens a chat, so this is the main cost of a chat to a copy |
| `open on this node <chat>`, `open on a copy <chat>` | Bytes a client receives opening the chat on the chat's own host and on a copy, and the bytes the copy's link carries for the open |
| `copy catch-up after 3 heavy turns` | The long chat is open on a copy, the link is cut, three heavy turns play, and the link comes back. Measures the link's bytes and the client's bytes until the copy shows the third turn's answer |

`bench-wire` also writes `curve`: the bytes to open a chat on each host, and the copy's link bytes, against the
chat's size at 5, 20, 40, 80 and 160 turns. A copy that last saw the chat empty takes a tail of 48 entries, so its
link bytes stop growing past 48 turns.

### How each client is measured

**The terminal client** (`crates/chat-bench`) runs in the benchmark's own process, so the measurements include only
the client. The served net runs in a process of its own. The client draws to a 120×40 terminal in memory and runs
the same loop as `tui::run`: it wakes for a key, something that came back or a tick, works through it and draws once.
Each pass is timed whole, by the clock and by the processor time it ran for: on a busy machine the clock's longest is
mostly the scheduler's, so compare the second. `process CPU` is all of the client's threads. The longest pass is the longest the thread was busy at one stretch. A pass over 8.3 ms counts
as a frame over budget. The client dials its profile's socket through a counting proxy, so "bytes received" means
bytes on the socket, HTTP/2 framing included. Memory is the process's footprint. With `CHAT_BENCH_SCREENS=<dir>` the
benchmark saves what the screen showed at each measured point, to check that a run measured what it says.

**The apps' core** (`chat-bench core`) is the desktop app without its window: its core (`app-desk`), run by `app-driver`
over the host's socket in the benchmark's own process. The longest step and the longest building of the screen are
measured while the long chat opens, is read back and is reset, as well as while typing. One thread stands for the app's main thread, pressing keys and
taking changes, and another steps the core with what the daemon says. The long chat is read back to its first turn, then
followed. The main thread is to wait at most 1 ms for the core, and its frames leave 8.3 ms for everything it does at
120 Hz. The longest times are wall time, and on a busy machine mostly the scheduler's: a key that kept the main thread
for 6.9 ms had run for 0.8 ms of them. Compare the 99th percentiles, or run it on a quiet machine.

**The wire** (`chat-bench wire`) uses two hosts linked in process over the QUIC link they use in production. Link bytes
are what that link carried, encrypted and compressed: what a network between the two machines would carry. Each size
of chat runs on a net of its own.

**Android** (`testnet journey android-bench`) installs the debug APK on the pinned emulator and pairs it with the
served host by comparing the number, as a person does. The app's door has `bench` verbs, which the app measures itself:

- the main thread, from its looper (each message it dispatches is timed). Busy is every message's time; work leaves
  out the time a frame's message waits for the render thread to take it, which on the emulator is its host standing
  in for the GPU and swings from run to run with the host. The busiest message targets and the frames' stages are
  written as notes;
- frames, from the window's frame metrics, counted over budget when the app's own work on the main and render
  threads took more than 8.3 ms (the count over budget in total also counts the emulator's host standing in for the
  GPU);
- memory, as proportional set size, and at a cold open its parts as `dumpsys meminfo` sums them;
- bytes, as what the app's uid received.

The debug APK is the only build with the door, so its numbers are for an unoptimised build on an emulator. Compare
them only with each other. The phone's runtime keeps its chats up to date before they are opened, so opening one
receives almost nothing over the network. Opening a chat is timed to its first frame of rows and, separately, to its
first frame showing the newest turn. A chat that opens away from its newest turn shows only the first and says so in
a note.

**The iPhone** (`testnet journey bench-phone`) measures inside the app. It installs the optimised `Measured` app on
the leased simulator and pairs it with the host over its LAN listener; the driving door's `bench` verb
(`apps/apple/Amux/Debug/DoorBench.swift`) times each step. Each run is a fresh install, so its
first opens are cold.

The main thread is watched from its run loop. A stretch is one pass from waking to waiting again; under 4 ms it is
the loop's own housekeeping and not counted. The time to a drawn frame runs from the act to the end of the run loop
pass whose Core Animation commit first carried the change: an observer runs after the commit in the same pass and
asks whether the chat's list holds rows (opening and switching, rather than the newest turn's words), the page's
rows have landed (scrolling) or the opened part's rows are in the chat (unfolding). `settled` is the end of the last
stretch before the main thread went a third of a second without one. Bytes received is what the app read from the
hosts over the same time (`bytes_received` in the bridge), off its
links. The stream adds `revisions` (the chat's changes taken), `hitch time` (the display link's
missed frames, a proxy on the simulator; see [The phone](#the-phone)) and `following` (1 if the reader was still at
the bottom).

The served host's daemon is built in release, so cold opens reflect production daemon latency.
Warm opens and switches are medians of five within a run before the median over runs; cold opens and the stream are
one sample a run.

## The desktop app

`just bench-desk` measures what the desktop app costs, on the Mac and on Windows: starting, memory, idling, a chat of
ten thousand rows, streaming, scrolling while it streams, a file of 100,000 lines and a review of 300 files with
20,000 changed lines. Like the chat benchmarks it has no budgets, runs by hand only, and says something about a change
when it is run before and after it on the same machine.

```sh
just bench-desk                      # three runs of every case
just bench-desk --runs 10 --case start
just bench-desk --hold               # makes the same host and leaves it up
```

It makes one served host, which takes a few minutes, and then runs `desk-unseen` once for each case: the app itself,
built as it ships, with its windows past the edge of every display. A case is a script of that app's own steps
(`crates/testnet/src/journey/desk_bench.rs`), and its `time` and `took` steps do the measuring, so any script given
to `just desk unseen` can measure too. `took` counts since the last `time`, in milliseconds and MiB:

| Metric | What it says |
|---|---|
| `since it was started` | from the process's start until this was said |
| `seen` | until the first words waited for were on screen |
| `settled` | until the app last did more than a millisecond's work at once |
| `thread`, `process` | processor time of the thread that does everything seen, and of the whole process |
| `half`, `most`, `longest` | processor time of one stretch of that thread's work: the middle one, the 95th in a hundred, the longest |
| `longest_wall` | the longest stretch by the clock, which counts what other programs took |
| `over` | stretches that took more processor time than a frame has at 120 a second, 8.3 ms |
| `memory` | what the system says the process holds: its footprint on the Mac, its private bytes on Windows |

A stretch runs from the thread waking to it waiting again, with everything Core Animation does before the wait. Look
at processor time before the clock's: a busy machine moves the clock's a lot and the processor's little. What the
window server and the GPU do is in none of them. No display refreshes these windows: a timer does, once for each
frame they want, so an app that wants none costs nothing.
