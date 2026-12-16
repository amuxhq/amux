# Testing

*For developers adding a test, running one, or deciding where a new one belongs.*

This page is an index. The tests themselves are each crate's Buck2 test targets (`unit`, and `integration`, whose
modules are its suites); `just --list` is the command surface. The multi-host harness has its own page,
[TestNet](TESTNET.md), measured performance has [Performance](PERFORMANCE.md), the phones'
journeys and audits are described in [the iPhone app](IOS.md) and [the Android app](ANDROID.md), the Mac's storybook in [the Mac app](MAC.md), and adversarial testing by agents has
[QA](QA.md).

## The rule

Test at the smallest boundary that contains the code whose promise can fail. Most cases use explicit inputs and
a driven policy clock; a smaller set uses real sockets, files and processes; a few complete stories drive each
client through its real UI. Every suite says what is real, what is replaced, and which observation would reject
the failure it exists to catch.

![The chain explains and maps fixtures; boundaries decide placement. Qualification runs real providers and real hardware and feeds recordings and baselines back. Journeys cross every stage at once, so there are few and each is judged three ways.](figures/data-chain.svg)

The data chain is how a provider's output becomes something a person sees: a provider fact becomes an
interpreter step, the step becomes journal records and store rows, rows become session state in a client, the
state becomes views, and views become terminal cells or phone pixels. The chain names the suites and says where
fixtures come from. It is not the whole product: provider IO, SQLite, the Swift bridge, process ownership and
native interaction sit beside it and can each fail on their own, so they have suites too. A test goes at the
lowest boundary that can catch its failure: a view test of an ask card does not replace the Swift test that
proves the button sends the answer, and neither needs a relay and a simulator.

## Boundaries

Each suite proves things at one boundary.

| Boundary | What it proves | Main homes |
| --- | --- | --- |
| Interpreter | Each provider event yields one step: keyed items, appends and a snapshot, with no hidden IO or clock; checkpoints resume from any prefix. | `crates/interpret/tests`, `crates/attachments` |
| Provider adapter | Real provider bytes reach the interpreter, commands produce the right provider writes, and captures join the corpus sanitized and inventoried. | `crates/agent/tests`, `crates/qualification` (the probes and their recordings), `crates/provider-fakes` |
| Single daemon | Ingest commits a step's items, snapshot and cursor together, assigns revisions, pages and subscribes without loss, and reclaims only what was ingested. | `crates/journal`, `crates/store`, `crates/node/tests` |
| Many daemons | Discovery, trust, routing, relay, replication, inventory, families and blobs hold across production runtimes under faults. | `crates/net-harness/tests`, `crates/simnet/tests` |
| Client model | `update(state, msg)` gives the same state under any arrival order; inputs reach a settled, rejected or uncertain state. | `crates/ui-state/tests/spec` |
| Store, effects, bridge | Drivers and the embedded owner reach the right service; Swift and Kotlin mirror and apply the Rust core's screen and effect contract. | `crates/app-driver`, `crates/app-embedded`, `crates/app-bridge`, `crates/client`, Swift and Kotlin unit suites |
| App cores and views | Each app core (`DeskCore`, `PhoneCore`, `TermCore`) and view is a pure function of state and inputs; row ids are item keys and never move. | `crates/app-core/tests`, `crates/app-desk/tests`, `crates/app-phone/tests`, `crates/app-term/tests` |
| Native presentation | The terminal and the phones draw a view correctly and interaction sends the right command. No picture of either phone is compared in CI ([the iPhone app](IOS.md#no-picture-is-compared), [the Android app](ANDROID.md#headless-storybook)). | `crates/tui/tests`, `apps/apple` unit suites, `apps/android` unit and Robolectric suites |
| System composition | Built binaries launch, survive, stop and clean up as promised: agents outlive a killed daemon, the supervisor updates and rolls back. | `crates/amux/tests`, `crates/agent/tests/lifecycle.rs`, `crates/node/tests/supervisor.rs` |
| Journeys | A person completes a declared task through a real client and the production path. | `journeys/`, `crates/testnet/src/journey`, `crates/amux/tests/system_journeys.rs` |
| Model | A protocol promise, written as a sentence, holds in every state a checker reaches by exploring the real code on small instances. | `crates/models` |

Choose cases by distinct transitions, authorities and failure cuts, not by product words: "allow this ask" rightly
appears in interpreter semantics, in Swift command dispatch and in one journey, because each catches a different
failure. Pair every replay or golden with explicit expected outcomes at the transitions that matter; a replay can
reproduce its own mistake.

## The Model boundary

A promise the protocol makes is a property: a sentence a person would argue over, and a predicate over a core's
state that says whether it holds. The properties live in [`crates/models`](../crates/models/README.md), one
machine per slice of the protocol (the single daemon under crashes and power loss, replication between an origin
and a replica, presence and routing, families and deliveries, an agent's lifecycle, the supervisor's update, the
client model, and the composed net of several daemons and their agents; a lamp and its switch test the checker
itself). A machine holds real state, calls the real cores, store and session model on small instances, and lists
the faults its environment may inject. A checker explores every state the machine reaches within its bounds and judges every
property in each: an always must hold everywhere, a sometimes must be reached, an eventually must hold on every
path that ends. A failure prints a path to the state that broke it.

```sh
just test-crate models                     # every machine at its CI bounds
scripts/buck2 run //crates/models:integration -- ^family::   # one machine
just models-nightly [machine..]            # both bounds, as the nightly runs them, one machine after another
```

A checker's search finds faults rarer than a change should wait on, so the machines are the `nightly` lane: no push,
landing or `just premerge` runs them, and the Nightly workflow checks each machine at both its bounds in a job of its
own on a four-core runner ([CI](CI.md#nightlies)). The CI bounds are the small ones, for checking a change to a machine
or the code under it by hand; the nightly bounds explore more keys, faults and steps, and must finish well inside a
hosted job's six hours. The Model boundary owns rules; the other boundaries own what the cores do not
decide: a driver's sockets and deadlines, a real process, a provider's bytes, what a screen draws. A test that
restates a rule a property holds is a second copy of the rule, so it goes.

Properties over pure functions that are not protocol state (the client model taking items in any arrival order,
its run index, the views' row ids) generate their cases rather than looping over seeds: each case is a value
built from what can happen, and a failure is shrunk to the smallest case that still fails before it is reported.
A fixed seed keeps a run repeatable.

## One rule, one implementation

No protocol rule is written twice. The rules live only in the cores' code; there is no abstract model of the
protocol to keep in step with it and no conformance copy. A property states what must be true and the checker
runs the real code to find out. The Mac, iPhone and Android apps write none of them again: their native mirrors
(`AmuxMirror` / `:core:mirror`) apply the `DeskChanges` and `PhoneChanges` the Rust cores compute, and
`app-core`'s, `app-desk`'s and `app-phone`'s tests walk deterministic schedules against `app-world`.

## A plant round before deletion

A suite's examples go only when a property is shown to catch what they caught. Before a machine's stories and
example tests are deleted, bugs are planted in the code they guard (a broadcast before its commit, a segment
reclaimed above the checkpoint's cursor, a stale listing deleting a child), each chosen to break a promise those
tests were there for. The machine's checker must fail on every plant at its CI bounds, naming the property and
the path; then the plants are reverted, and one commit deletes the tests the properties cover and names the
plants and the counterexamples that caught them. A plant the checker misses means a property is weak or a model
action hides an interleaving, and nothing is deleted until it is fixed. Tests that reach what no model holds (a
real process, a real carrier, a file cut at a byte) stay.

## Lanes

A lane says when and where a suite runs.

| Lane | What it holds | Where it runs |
| --- | --- | --- |
| fast | Offline, credential-free, deterministic suites: most of the table above. | `just test` on every push, on Linux, macOS and Windows; `just ios gate` when a push touches its paths; the Android tests in `just test` on the build host |
| system | Real processes, PTYs, sockets and the supervisor, with bounded deadlines. | Also `just test`, since they are ordinary Cargo targets; the store on the simulator in `just ios captures` |
| journey | Clients driving complete stories against a served network. | Terminal journeys on every push (Linux and macOS); iPhone journeys and accessibility audit in `just ios captures`, and Android emulator journeys and Robolectric Compose semantics, bounds, touch-target, heading and contrast accessibility audit via `just android journey` and `just android accessibility` |
| tool | The repository's own machinery: scripts, source policy, CI command surface, the iOS and Android release scope audits. | Beside the fast lane (`just ios scope-audit`, `just android scope-audit`) |
| qualification | Live providers, measured performance, production cloud and purchases. | Only on request, on enrolled machines; results are `pass`, `fail`, `unavailable` or `not_run` |
| nightly | Searches for faults rarer than a change should wait on: the protocol models. | The Nightly workflow every night on `main`, never on a push; `just test` leaves out their targets (the `nightly` label) unless named |

Nothing in an ordinary push inherits credentials, spending or hardware. The live lane is the `live` feature of the
qualification crate, and its targets carry the `live` label; `just test` never selects them. `just premerge` refuses to
start when an `UPDATE_*` variable is set, so no asserted run can rewrite a golden.

## Two modes of the many-daemons harness

A [TestNet](TESTNET.md) story is written once against the harness's verbs and runs on either net:

| Mode | What runs | What decides the order | A failure is |
| --- | --- | --- | --- |
| real | Production daemon runtimes in one process, real agent processes on the fake providers, real links over loopback | The operating system's scheduler and real time, bounded by deadlines | the story's assertion and the net's trace |
| simulated | Every host's daemon core over an in-memory store and every agent's core over the test kind's interpreter, with links, jobs, clock and processes in memory | A seed: each delivery is the one the seed picks among those waiting | the seed that reproduces it, with the trace of deliveries |

The simulated net is the composed-net machine walked by seed, so the checker and the simulator explore one
definition; a story is decided entirely by its seed, runs in milliseconds, and checks the cores' invariants after
every step. Its links come up only on the cores' own dials, as on a real net, and while a story waits with nothing
left to deliver, link time runs on to the cores' next redial, within the wait's patience, as it does in real time on
the real net. What it does not have (the relay, the LAN, process hosts, real providers) it refuses at start. The stories
that run in both modes are the `simnet` crate's tests: its integration binary runs once on each net.

```sh
just sim                         # every simulated story, a few seeds each
just sim --seeds 300 <name>      # 300 seeds of each story whose test name contains <name>
just sim --seed 17 <name>        # exactly the failing seed, as a failure prints it
just sim --seeds 2000            # thousands of seeds per story
```

Under `cargo nextest run` the same switch is the environment: `TESTNET_MODE=simulated`, with `TESTNET_SEEDS=N` or
`TESTNET_SEED=N`.

## Holding a test back on Windows

A test runs on every desktop platform. Windows leaves out a short list of features by choice: the wt workspace
backend, the browser extension's native host, SSH with a Windows machine at the far end, Arm64 release artifacts, and the terminal client (`tui`, whose targets Windows doesn't build at all). A test of one of
those may be compiled out on Windows, and its gate says which:

```rust
#[cfg(not(windows))] // out of scope on Windows: wt
mod wt;
```

The comment goes on the gate's line or in the comment lines directly above it, and must name one of those
features; a whole file is gated the same way with `#![cfg(not(windows))]`.

A test of something only one OS has, which no test on the other could hold, is gated to that OS with a reason:

```rust
#[cfg(windows)] // Windows only by nature: Windows' installer
mod windows_install;
```

The side is one of four: `Windows only by nature`, `Unix only by nature` (`cfg(unix)` or `cfg(not(windows))`, for
a mechanism Windows has no counterpart of, such as `install.sh` or a terminal's hangup signal), `macOS only by
nature` (`target_os = "macos"`, such as dns-sd beside Bonjour) and `Linux only by nature` (`target_os = "linux"`).
The marker holds only on a gate of test code, with a reason, whose predicate leaves out every desktop OS the side
isn't (`cfg(unix)` marked macOS only fails, since Linux builds it). It is not for a behaviour every OS has and
tests differently, which is one test written against the harness below, and code outside tests has no such
marker: it goes in a home. The reason is the reviewer's to judge.

Nothing else compiles a test out on Windows, and nothing holds one back there: `platform-check` is strict, so an
`ignore = "windows: …"` fails the check. A test that fails on Windows is fixed in the change that finds it, or, if
what it tests is something Windows leaves out, gated as above with that feature named. (During the Windows
programme such a test was ignored with what failed, `#[cfg_attr(windows, ignore = "windows: <symptom>")]`, until
its fix landed; none is left, and strict mode keeps it so.)

A runtime skip, with its reason, is only for a missing privilege, such as the right to make symbolic links.

So that a test needs no gate, the harness does each platform-shaped thing one way on every OS:

| A test that | Uses |
| --- | --- |
| checks, kills, freezes or thaws a process | `os::process::ProcessRef` (`open`, `alive`, `kill`, `suspend`, `resume`), never `kill -0`, `pkill`, `libc::kill` or `taskkill`; an agent's process is the one serving its `private/agent.sock` (`Net::agent_process`, node's `support::agent_process`) |
| kills an agent the way the daemon does, with everything it started, or asks whether any process naming a directory still runs | amux's `support::kill_group` (`ProcessRef::kill_group`: SIGKILL to the agent's process group and the agent, pinned; what the agent started ends with it, as its family), `ProcessRef::kill_tree` for a process with nothing set up at its start (its group and what runs below it now), and `os::testing::processes`, re-exported as `running_mentioning` and `kill_mentioning` (`pgrep -f` and `pkill -f` where there are, else the process table read directly) for what a failed test leaves where no pid leads: the one place a test asks the OS's own tools, since what they answer is command lines, which `ProcessRef` does not see |
| hands a child the activation pipe, as a supervisor does | `os::testing::pipe::pipe`, whose ends are files for `os::process::set_inheritable` and `raw_for_child` |
| asks whether a lock is held | `os::lock::FileLock::held` |
| holds Windows to showing no window | `os::testing::desktop`: `visible_windows` lists the top-level windows on the test's desktop whose own style shows them (`IsWindowVisible` is false for every window on the desktop of Buck's non-interactive task), each with its owner's pid and program; `job_members` the processes of the job Buck's runner put the test in, which nothing it starts can leave; `show_a_window` a window of the test's own, to see that a watch sees one; `Unsupported` on Unix. `amux/tests/windows_install.rs` samples them throughout its run and fails on any new window of its job's, or of Windows Terminal, which hosts a new console outside any job |
| asks whether a file or folder is owner-only | `os::testing::is_private`: no group or other bits on Unix, a protected DACL for this user, SYSTEM and Administrators alone on Windows; what is private only by sitting in a private folder is not |
| dials or serves a local socket | `agent_dir::local_socket`, never a Unix socket type, since the socket is a named pipe on Windows |
| asks whether only its user may open a file or folder, or needs one other users may read, such as a folder a root is made in | `os::testing::is_private` reads it back; `os::testing::private::open_to_others` opens one up (read for group and other on Unix; a grant to Users on Windows, which a folder passes on) |
| needs a write refused or a file unreadable, a file held open by another program, or a link to a directory | `os::testing::faults` (the `os` crate's `testing` feature; `provider_fakes::faults` re-exports it): `deny` (a mode on Unix, a deny entry in the DACL on Windows), `read_only`, `hold_exclusively` (a share mode, Windows only), `link_dir` (a junction on Windows) and `symlink`, which says why it skipped where the user may not make one; a permission fault checks `faults::unenforced()` first, which is `Some` for a process running as root; a test whose refusal is a Windows DACL calls `faults::hold_to_acls()` first, which disables the privileges that pass any DACL (SeBackup, SeRestore, SeTakeOwnership, SeDebug) where the token has them enabled, as on GitHub's Windows runner, where such refusals never happened |

A test that needs a program where a command is expected (a provider on the PATH, an SSH login, a wrapper, a
stand-in agent, a build that cannot run) writes no `#!/bin/sh` script, which Windows cannot run, and makes no file
executable or symlinked: it links a fake provider (`fake-claude`, `fake-codex`, `fake-acp`) under the command's
name, or installs `fake-provider` with a plan beside it (`provider_fakes::dispatch::install`), which runs another
program, answers and exits, runs the next program of its name on the PATH, or is a testnet host's provider command.
`dispatch::link` links the file a built binary resolves to: Buck hands a Unix test its binaries as relative symbolic
links, and a hard link to one of those names nothing from another folder.
Names carry the platform's suffix (`dispatch::program`, `os::paths::exe_name`) and a PATH is built with
`std::env::join_paths`.

The same rule holds the code: desktop-platform conditionals (`cfg(unix)`, `cfg(windows)`, a desktop `target_os`,
`target_family`, `std::os::unix`, `std::os::windows`, `libc::`, `windows_sys::`) live in the homes named for
platform code: `crates/os`, agent-dir's `local_socket`, node's `platform` and the supervisor's
`login` and `keep_awake`, the terminal client's `platform`, the phone bridge (`app-bridge`), the
launcher, and qualification's own `src/platform/` (its performance readers). A home's tests are held like any other test, since they test the API callers use without `cfg`; only a home's file for one OS (`process/unix.rs`) may gate the tests of its own code. So a home's shared `tests.rs` holds what is true on every OS, with no gate, and a test of one OS's mechanism (a Job Object, a reused pid) sits in that OS's own module beside its code, declared there with `#[cfg(test)] mod tests;` (`process/windows/tests.rs`, or `signal/windows_tests.rs` named by `#[path]` from `signal/windows.rs`), with the roles and helpers only that OS has, which the shared tests reach through `imp::tests`. Elsewhere, a module gated whole for a feature Windows leaves out carries the same comment, on a gate that leaves it out of a Windows build (`cfg(not(windows))`, never `cfg(windows)`). The mobile
axis (`target_os = "ios"`, `target_os = "android"`) is a product choice and may appear anywhere, and so may
`cfg!(windows)` read as a value, such as a default editor or a path separator, rather than as the condition of a
statement.

`just platform-check` holds both rules ([`crates/xtask/src/platform_check.rs`](../crates/xtask/src/platform_check.rs) says
exactly what it counts, and what it takes for test code and for `cfg!` read as data): no file outside the homes holds
a conditional, and no test is ignored on Windows. `just premerge` runs it through its Buck2 test
`//:platform-check`. Every gate out of scope on Windows or only one OS has by nature is counted, and `--list` prints
them.

```sh
just platform-check                    # the check, through Buck2
just platform-check --list             # every conditional it counts, and each gate out of scope or only one OS has
```

## Where a suite lives

A crate's tests are two Buck2 test targets: `unit`, the tests in its library, and `integration`, one test binary
whose modules are the crate's suites (`tests/integration.rs` declares one per suite, so the crate links its tests
once rather than once a suite). `just test //crates/<crate>:` runs both, and a name filter runs one suite of the
binary: `scripts/buck2 run //crates/node:integration -- ^store::`. A suite that must be the only one in its process
under every runner, not only Buck2's and nextest (the iOS store run uses one process per binary),
keeps a test target of its own: app-embedded's `runtime_log`, whose log is the process's one trace subscriber, and
the live lane's harnessless targets. Nothing lists the suites a second time: a test target Buck2 knows is one
`just test` runs.

## Running tests

Every Rust test runs through Buck2, each in a process of its own under
[`build/test-runner.py`](../build/test-runner.py), and a passing result is kept in the build cache, so a test runs
again only when something it reads changes ([Building](BUILD.md#the-build-cache)). A process per test means no test
shares a global, an environment variable or a once-built fixture with another, whatever runs beside it; each gets a
`HOME` and `TMPDIR` of its own, made empty for it, so none reads the machine's. No test builds a binary: a test that
starts `amux`, a fake provider, `fake-amux` or the agent's install-path stand-in is given the directory Buck2 built
them into as `TESTNET_BINARIES`. A test is reported slow after a minute and ended after three; a test that ends while
a process it started still holds its output fails, since that process would outlive it. Whatever a test started ends
with it: on Unix its process group is killed, and on Windows the test runs in a Job Object of its own (kill on close,
no breakaway), joined before it runs, so even an orphan, which no walk of the process tree finds, is ended with the
test; a test its job can't take (an enclosing job that forbids nesting) is killed before it runs and fails with the
reason, never run uncontained. Within a test, the test net ends its agents itself, at `shutdown`, `remove_host` and `rewind_host`, by the
process each agent's lock names (`agent_dir::lock_holder`), whether or not their daemon still runs. It looks only in
its hosts' agents folders (`profiles/*/agents/*` of each host's data directory) and follows no symbolic link or
junction there, so a link in a workspace to another installation never leads it to that installation's agents.
`testnet ctl down`, ending the agents of a net whose process has crashed, looks in the same folders of each host in
the net's root, so another installation kept in a workspace is never taken for the net's.

The runner sets `AMUX_TEST_RUNNER=1` for every test. On Windows, test support that starts amux processes (the
`amux` suites' `support::amux_binary`, and `net_harness::Net::start`, the tests' net) calls
`os::testing::require_test_runner` and refuses to run without it: run by hand on a desktop, those processes would
open windows there, where Buck runs tests in a non-interactive task. The test net's shared start
(`Net::start_with`) and its process hosts do not, since `testnet serve` and `testnet ctl up` start them for a person
driving a net by hand. Run them with `just test-windows`.

CI runs them through Buck2 too: the Linux gate on the build host, the macOS jobs on the runner, the Windows job on a
Windows worker of its own ([CI](CI.md)). What still tests under Cargo (the models' nightly run, the sanitizers, `just
sim`, `just coverage`) runs under [cargo-nextest](https://nexte.st), configured in
[`.config/nextest.toml`](../.config/nextest.toml) to the same bounds (`brew install cargo-nextest`; the Nix dev shell
has it), whose setup script ([`scripts/test-binaries.sh`](../scripts/test-binaries.sh)) builds the binaries the tests
start before any test runs.

Nothing runs documentation tests. The Buck2 prelude runs them only with its nightly features on, which puts every Rust
compile of the build in that mode, changing every compile's cache key, for what were five examples. So a code block in
a doc comment is marked `text` (or with the language it is in), and what an example should prove is a unit test.

```sh
just typecheck store                       # type-check one crate and its tests; no names: the changed crates
just fast                                  # inner loop: unit tests + clippy on changed crates (and changed scripts/)
just fast --integration                    # the same, including integration targets of changed crates
just test                                  # every workspace test whose inputs changed
just test //crates/node:integration        # one test target
just checks                                # the repository's and the browser extension's checks
scripts/buck2 run //crates/node:integration -- ^link_stories::relaunch   # some of a target's tests, by name
just test-crate interpret                  # one crate
just test //crates/store:                  # the store's reader and writer suite, retention and SQLite file
just test //crates/ui-state:               # the client model spec
just test-tui                              # terminal presentation and goldens
just journey terminal reach-host           # one terminal journey
just journey terminal all                  # every terminal story, one line each, keeps going after a failure
just test //crates/testnet:terminal-journeys   # the same as a cached test, as `just premerge` runs them
just journey system survive-daemon         # the built binaries' system journey
just ios unit                              # phone package and app-hosted unit suites
just ios journey                           # the shared stories on the phone; `-- <story>` for one
just android unit                          # Android host-JNI, JVM and Robolectric unit suites
just android storybook                     # Android headless PNG gallery for visual review
just android accessibility                 # Android Robolectric Compose semantics, bounds, touch-target, heading and WCAG contrast audit
just android scope-audit                   # Android Release APK debug-surface and SQLite linkage audit
just android journey                       # Android stories on amux-android-1; `<story>` for one
just live claude all                   # live compatibility for one kind (qualification)
just perf                                  # performance qualification (see Performance)
just coverage                              # every workspace test with line coverage per crate
just flaky <target> <test> 200             # one test 200 times in a row, stopping at its first failure
just flaky --load <target> <test>          # the same with background-priority load on half the host's cores
just flaky --load --ignored <target> <test> 100  # stress-test a quarantined test before un-quarantining
just flakes                                # summarize local FLAKY SIGNAL history across worktrees (last 14d)
just flake-verify <target> <test>          # prove whether a repeat flake reproduces on origin/main
just quarantine list                       # every quarantined test sorted by age, with repro commands
just quarantine run [filter]               # run quarantined tests compatible with this host once
just quarantine probe --load --rounds 10   # probe every quarantined test under load to spot passing/flaking/broken ones
just quarantine-check                      # validate quarantine metadata and ban unclassified skips/ignores
just fuzz-smoke                            # each fuzz target for 30 s; fails on a crash
just sanitize address                      # the unsafe code's tests under the address sanitizer
just sanitize thread                       # the same under the thread sanitizer (Linux only)
```

`just flaky` is how a test that fails now and then is made to fail on demand: it runs the tests of one test target
(`//crates/node:integration`) whose names contain its argument, one round after another (50 by default), and stops
at the round one fails in, with its output.
`--load` runs background-priority busy loops (`taskpolicy -b` on macOS, `nice -n 19` on Linux) on half the host's
cores (override with `AMUX_FLAKY_LOAD_CORES`), which creates CPU contention without freezing the laptop or starving
other worktrees; a failure that `--load` cannot bring back but a full run can is contention with other tests
rather than with the CPU. To see what the net's in-process hosts did in a failing test, set `RUST_LOG`
(`RUST_LOG=warn,daemon_core=debug,node=info`): their tracing goes to the test's standard error, which the runner shows
for a test that failed. Hosts the net runs as processes do not inherit it; their daemon logs are theirs.

`just coverage` writes `target/coverage/coverage.md`: line coverage per crate and the commit it measured. Each crate's lines
count whichever tests ran them, so a core's figure includes what the models and the testnet reach. It is a reading
aid for judging which tests earn their keep, not a gate. The recipe's comment names the coverage tool and the
toolchain component it needs.

`just fuzz-smoke` fuzzes the code that reads bytes amux did not write: the tolerant Claude, Codex and ACP decoders,
the journal's frame decoder and its reader over segments cut anywhere, and redaction of JSON values and free text. The
targets live in `fuzz/`, a workspace of their own built on the pinned nightly with debug assertions on. Each starts
from seeds cut from the recorded provider captures and a real agent's journal and runs for 30 seconds (`--seconds N`;
target names narrow the run); its corpus and any crashing input stay under `target/fuzz/`, and a crash prints the
command that replays it. The recipe's comment names the tool it needs installed.

`just sanitize address` and `just sanitize thread` run the tests that reach amux's unsafe code and C: the phone's
bridge and runtime, the store over SQLite, the journal, the agent socket, and the library tests of the node
and the terminal client. Each builds on the pinned nightly with the standard library under the sanitizer, in
`target/sanitize/<kind>`, along with the `amux` and fake providers the tests' nets start, so their agents run under it
too. The address sanitizer fails on an access outside an allocation, a use after free or a double free, the thread
sanitizer on a data race. The C itself is not instrumented, so a race inside SQLite goes unseen, but a bad free in
it does not. The thread sanitizer runs
on Linux only; [`scripts/sanitize.py`](../scripts/sanitize.py) says what it got wrong on macOS, and
[`scripts/sanitize-thread.supp`](../scripts/sanitize-thread.supp) lists the reports it makes that are not races.
They run every night in the Nightly workflow, and not on a push or a landing
([CI](CI.md#nightlies)).

Recipes carry outer timeouts; a timeout that fires is a
hang to diagnose, not a limit to raise. On macOS a freshly built test binary can stall before its first
instruction while the system assesses it; rerun before diagnosing a first-launch timeout.

## Quarantining a flaky test

A failing test is assumed to be a real bug until proven otherwise. When a single-round Rust test fails in under a
minute (up to three tests per binary), [`build/test-runner.py`](../build/test-runner.py) reruns that test once to
classify it: a second failure prints `CONFIRMED FAIL`, while a passing retry prints `FLAKY SIGNAL` and **still exits
non-zero** so NativeLink never caches a flaky pass. Local `just premerge` and non-interactive `just test` runs append
any `FLAKY SIGNAL` / `CONFIRMED FAIL` under a failing target (with host load average and git context) to a per-machine
ledger (`~/Library/Logs/amux/flakes.jsonl` on macOS; inspect with `just flakes`) so repeat offenders stand out from
one-off local load hiccups. A landing the queue stops ran its tests on the landing host, so `just land` copies its events
into the ledger of the machine that sent it. `just flakes` counts a test once however its suite is sharded.

To prove a repeat flake reproduces on `main` rather than on a branch, run `just flake-verify <target> <test>`, which runs
`just flaky --load` in a clean detached worktree at `origin/main`. If it reproduces on `origin/main`, it prints a
ready-to-paste `// quarantine:` block.

Quarantined tests stay compiled and checked in place, excluded uniformly from `just test`, `just premerge`,
`just land` and push CI (so local, landing and CI share the same Buck2 cache keys). Each carries inline structured
metadata beside its quarantine marker, with no central manifest file so parallel branches never conflict:

- **Rust (`crates/`):**
  ```rust
  // quarantine:
  //   since: 2026-12-01
  //   main: a1b2c3d4
  //   platforms: linux, macos
  //   rate: 3/50 under --load
  //   repro: just flaky --load --ignored //crates/node:integration link_stories::reconnects 50
  //   symptom: timed out waiting for peer inventory after relaunch
  #[ignore = "quarantine: timed out waiting for peer inventory after relaunch"]
  #[test]
  fn reconnects() { ... }
  ```
- **Journeys (`journeys/manifest.json`):** add a `"quarantine": { "since", "main", "platforms", "rate", "repro", "symptom" }`
  object on the story entry. Bulk runs (`terminal all`, `phone`, `android`) skip quarantined stories unless
  `AMUX_RUN_QUARANTINED=1` is set; naming one story explicitly always runs it.
- **Apple (`apps/apple/`):**
  ```swift
  // quarantine:
  //   since: ...
  if ProcessInfo.processInfo.environment["AMUX_RUN_QUARANTINED"] != "1" {
      throw XCTSkip("quarantine: <symptom>")
  }
  ```
- **Android (`apps/android/`):**
  ```kotlin
  // quarantine:
  //   since: ...
  org.junit.Assume.assumeTrue("quarantine: <symptom>", System.getenv("AMUX_RUN_QUARANTINED") == "1")
  ```
- **JavaScript (`js/`):**
  ```ts
  // quarantine:
  //   since: ...
  test.skip(!process.env.AMUX_RUN_QUARANTINED, "quarantine: <symptom>");
  ```

Two checks enforce the rules ([`scripts/quarantine.py`](../scripts/quarantine.py)):
1. **`just quarantine-check` (`//:quarantine-check`, in `just premerge`)** validates every `// quarantine:` metadata
   block and rejects unclassified `#[ignore]`, `XCTSkip`, `@Ignore`, Swift Testing `.disabled`, and JS `.skip` calls
   outside the explicit allowlist of nightly/manual/fixture ignores. Quarantines are always global (never
   `cfg_attr(windows, ignore = ...)`, keeping `platform-check` strict) with `platforms:` recording where the flake was
   observed.
2. **Quarantine-only diff guard (`just quarantine diff-check`, run by `just land`)** forbids mixing a new quarantine
   with unrelated code changes or test deletions. Containment lands as a standalone commit off `origin/main`; feature
   branches then run `just merge-main`.

The Nightly workflow probes every quarantined test ten times under load (`scripts/nightly.py quarantine`) to report
passing (`10/10`, candidate for 50–100 round verification), flaking, and hard-broken (`0/10`) tests alongside the soft
budget (`<= 5` tests, `<= 14` days); a hard-broken test fails the job. The probe builds through Buck2 like any test run,
so it needs the build host: the job joins the tailnet as CI's Linux gate does, with the same repository secrets and
`BUILD_HOST` variable, and runs each test on the runner in the full dev shell ([CI](CI.md#nightlies)).
Dedicated triage/fix passes inspect `just quarantine list` and resolve each entry by fixing the root cause (proven with
50–100 passes of `just flaky --load --ignored`), moving coverage to a deterministic boundary (`DrivenClock`, simulated
`simnet`, or `crates/models`), or deleting it with boundary-coverage justification.

## Time

Three clocks are kept apart. Policy time (retention, outbox retries and notification delays, credential
refresh, reply and start deadlines) is injected: each timer takes its clock as a parameter, the interpreter has no
clock at all and receives quiet periods as tick events, and the harness advances a `DrivenClock` to just before,
at and after a real boundary.
Transport time (QUIC timers, sockets, processes) runs normally, and so does the daemon core's link time, which its
dial deadlines and pauses and how long a link lived are reckoned in. Harness deadlines are real and bounded, still
fire when policy time is stopped, and are never the oracle.

Waits subscribe before they read, return what they saw, and fail on a deadline or a closed stream; a wait never
passes by timing out. An absence is shown by draining to a declared boundary or watching a whole declared window,
never by one empty poll.

A daemon core reports a step that runs past its budget with a dump. Test installations (node's test support and
testnet's real hosts) run their daemon and agent cores under `StepBudget::UNLIMITED`
(`Launch.step_budget` and `Launch.agent_step_budget_micros`): debug builds on a loaded four-core CI runner take
118 to 143 ms for steps the daemon allows 100 ms, and a dump for that overrun would land in `reports/` while a
test may be reading it; a step genuinely stuck shows as the test's own timeout. Tests see the tripwire only where
they set a budget themselves (node's dump tests set 0 µs; a testnet `NetOptions.launch` hook may set any), and
`just perf` judges the real daemon at its own budget. A test installation's teardown prints any over-budget dump
and fails only on a broken invariant's. The supervisor tests' stand-in binary gives its supervisor one second;
the models and the simulated net run every core under `StepBudget::UNLIMITED`, so a verdict is a function of
its inputs alone.

## Fixtures and goldens

Three kinds of fixture, kept distinguishable: recordings of a real provider, reviewed derivations produced by the
production code, and small authored scenarios. Ordinary runs compare and never regenerate; `just goldens` with no
targets re-records every Rust golden in the table.

| Fixture | Where | Updated by |
| --- | --- | --- |
| Live-run captures: sessions amux's own agent drove on the installed provider; each kind's folder is its whole corpus | `crates/interpret/fixtures/{claude,codex}/live` | `just live <kind>`, then `claude-probe join` or `codex-probe join` from `target/live/recordings/<kind>/<scenario>`; see each README |
| Agent-process replays cut from those recordings | `crates/agent/tests/replay` | by hand; see its README |
| Interpreter emission goldens (`*.json` input, `*.golden` output) per kind | `crates/interpret/fixtures` | `just goldens //crates/interpret:unit //crates/interpret:integration` |
| View data goldens | `crates/app-core/tests/goldens` | `just goldens //crates/app-core:integration` |
| Terminal component goldens (text plus style map) | `crates/tui/tests/golden` | `just goldens //crates/tui:unit //crates/tui:integration` |
| Fake-provider scripts and served topologies | `journeys/scripts`, `journeys/topologies` | by hand |
| Journey screen goldens: terminal frames and styles, phone element geometry | `journeys/goldens/terminal/<story>`, `journeys/goldens/phone/<story>`, `journeys/goldens/android/<story>` | `UPDATE_JOURNEY_GOLDENS=1`; every terminal story with `just goldens //crates/testnet:terminal-journeys`, one with `UPDATE_JOURNEY_GOLDENS=1 just journey terminal <story>` |
| Performance baselines | `perf/baselines` | `just perf --baseline` and `just ios perf --baseline`; see [Performance](PERFORMANCE.md) |

The recordings and live captures are read by the protocol crates' strict decode tests (every message decodes to a
known type), the fakes' conformance run and the interpreters' `recorded_*` goldens, so a capture from a newer
provider shows at once what changed. Every update is reviewed as a diff before it is committed.

## Journeys

A journey starts at a real user entry point, crosses the production path and observes the outcome.
`journeys/manifest.json` declares each story once: its id, the clients that enact it (`terminal`, `phone` or
`system`), the topology it is served on (and `phone_topology` where the phone's differs), and its claim. The
terminal and the phone enact the same story each in their own way. The terminal driver starts every host as an
installation set up long ago (setting up dismissed), so its client opens on home;
a story marked `first_run` keeps them new.

The shared stories are `reach-host`, `conversation-decision-claude`, `leave-and-recover`, `manage-agent`, `attachment-or-review` and `keep-authority`.
The terminal has `first-run` of its own: a first `amux` walked through setting up, another machine pairing
with it by the number both show, a browser sign-in at the net's account service, quitting half way and resuming. The
phone has its own besides (`account-sign-in`, `one-tap-sign-in`, `purchase-restore`, `report`, `accessibility`,
`local-network`, `push-wake`, `resume`, `crash`; `just ios journey -- --native` runs them), and `survive-daemon` is the
system journey on the built binaries. `one-tap-sign-in` pairs a signed-out phone with a signed-in machine,
which the door's `OfferSignIn` has offer the phone its account; one tap on Sign In signs the phone in. `resume` launches one installation three times (the first launch ever, a
relaunch, and a launch after a machine restarted) and keeps each launch's link log in
`target/ios/journey/resume/<launch>.log`. `crash` leaves the app a crash as MetricKit writes one, since a
simulator is never told of its own, and answers the question the next launch asks.

```sh
just journey terminal <story>   # builds amux, the fakes and testnet, then runs the story in tmux
just journey terminal all       # every terminal story in the manifest; summary in target/journeys/summary.txt
just ios journey -- <story>     # the iPhone app on the leased simulator, driven through its door
just android journey <story>    # the Android debug APK on amux-android-1 (`testnet journey android`)
```

Both drivers serve the topology with `testnet serve` and drive the real client. A pass needs three judgements
together: the action really happened through the UI; the hosts independently record the exact outcome (with a
deliberately wrong expectation shown to fail the same check); and the screens reached compare with reviewed
goldens.

A phone runs a shared story only where its own screens differ by it. `conversation-decision-codex` is the
terminal's alone: on a phone it draws the same screens as `conversation-decision-claude`, and Codex's asks,
plans and answers are walked through there by `decide-plan-codex` and `tool-server-asks`.

## QA

QA sits outside the lanes. Agents playing people (testers) explore the product on their own test networks, with
real providers, the real terminal client and the phone, and report what would make a person unhappy, with
evidence. It is not a suite: it asserts nothing, no test depends on it, and it never runs in CI.
It runs by hand, with `just qa`, on a machine with the operator's Claude and Codex logins and, for phone testers,
simulators. What it produces is findings; each becomes a failing test at the boundary that owns it, in the suites
above. [QA](QA.md) describes running it and turning findings into tests.

## Where results land

| Run | Output |
| --- | --- |
| Terminal journey | `target/journeys/<story>`: frames, `observations.json`, `result.txt`, `testnet.log` |
| Phone journey | `target/journeys/phone/<story>`: each compared screen's picture and element geometry under `actual/`, `observations.json`, `result.txt`, `testnet.log` |
| Phone accessibility audit | `target/ios/accessibility` |
| Android journey | `target/journeys/android/<story>`: each compared screen's picture and element geometry under `actual/`, `observations.json`, `result.txt`, `testnet.log` |
| Android storybook | `target/android/storybook/index.html` and `target/android/storybook/png/` |
| Android accessibility audit | `target/android/accessibility` |
| Desktop performance | printed report; `--baseline` writes `perf/baselines/desktop/<model>.json` |
| Phone performance | `target/ios/perf/report.md`; `--baseline` writes `perf/baselines/phone/<machine>.json` |
| QA run | `~/.local/state/amux-qa/<run>/`: the ledger, the summary, and each tester's transcript, session log, shots and findings |
