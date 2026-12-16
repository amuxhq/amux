# Continuous integration

*For developers who need to know what CI runs on a push, how to run the same checks locally, and how to check Windows from a Mac.*

CI is GitHub Actions. On Linux it runs the gate every landing passes, `just
premerge`, through Buck2 on the build host's cache, so what a landing or a
premerge already tested comes back as cache hits rather than running again.
On macOS four jobs build the iPhone app, build the Mac app, run the
workspace's tests and run the terminal journeys through Buck2, on the runner itself, with a cache of
their own kept between runs, and on Windows a job runs the workspace's tests.
A push or pull request runs the Linux gate alone; those five run in the full
run, every six hours on main and by hand, which also publishes the nightly
build ([The full run](#the-full-run)). Every job runs `just` recipes — the same recipes a
developer runs locally, so a job's log names the command to reproduce it.
[Build](BUILD.md) describes the recipes; [Testing](TESTING.md) describes
the suites they run.

## Workflows

| Workflow | File | When | What |
| --- | --- | --- | --- |
| CI | [`ci.yml`](../.github/workflows/ci.yml) | Pushes to `main` and pull requests into `main`: the Linux gate. Every six hours on `main`, and by hand: the full run | The Linux gate on the build host's cache; in the full run also the Apple apps, the macOS tests and the Windows tests, and then the nightly build ([The full run](#the-full-run)) |
| Nightly | [`nightly.yml`](../.github/workflows/nightly.yml) | Every night at 01:00 UTC; by hand | The protocol models, the C ABI's pointer checks, the sanitizers and a probe of the quarantined tests ([Nightlies](#nightlies)) |
| iOS captures | [`ios-captures.yml`](../.github/workflows/ios-captures.yml) | By hand | The phone's store suite on the simulator, journeys and the accessibility audit |
| Re-run jobs that never got a runner | [`rerun-unacquired.yml`](../.github/workflows/rerun-unacquired.yml) | A CI run ending | Asks once more for jobs GitHub never gave a runner (below) |
| rustls bump | [`rustls-bump.yml`](../.github/workflows/rustls-bump.yml) | Every day at 06:30 UTC; by hand | Moves the rustls patch to the newest release the fork carries it onto, on a branch with a pull request ([the rustls patch](ARCHITECTURE.md#the-rustls-patch)) |

Every workflow that builds Rust sets `CARGO_INCREMENTAL=0`, and every job
has a `timeout-minutes` bound.

Every action from outside this repository is pinned to a full commit, with
the version that commit carries in a comment beside it; moving to another
version changes both, from the upstream tag dereferenced to its commit. A
tag can be moved to other code, and a commit cannot. `dtolnay/rust-toolchain`
publishes branches rather than releases: the jobs on the repository's
toolchain pin the commit of its `1.98.0` branch, so a toolchain bump in
`rust-toolchain.toml` moves that pin too, and a job on the pinned nightly
pins a commit of `master` and names its toolchain.

Every workflow's token may only read the repository unless a job asks for
more: the rustls bump pushes a branch and opens a pull request.

### CI jobs

The Linux gate runs on every push, and needs nothing to tell it what a
change can reach: Buck2 reruns only the tests and checks whose inputs
changed, and takes the rest from the cache. The macOS and Windows jobs,
through Buck2 too, rerun only what changed, but each still costs minutes of a
runner the organisation has few of, and waiting on them held every push's
run for 15 to 34 minutes while the Linux gate took one. So they run in the
full run, every six hours, on main's newest commit ([The full run](#the-full-run)).

CI on `main` judges the newest commit, not every commit. Each job of a
push's run waits for the same job of the run before it, and a newer push
takes the place of one still waiting; a job that has started is never
stopped, so the macOS jobs always keep their store. The newer commit holds
every change of the ones it skipped, so a burst of landings is judged once,
at its end. The full run's jobs wait for each other the same way: the
organisation has five macOS runners and a run takes four. A newer push to a
pull request's branch stops the run of the push before it, which it
supersedes.

When GitHub is short of macOS runners, a job can wait about 15 minutes and
end cancelled with "not acquired by Runner" without running a step. If those
are the only jobs of a branch's newest run that didn't pass, the workflow in
`rerun-unacquired.yml` asks for them once more; a job that ran and failed,
or one a newer push replaced, is left alone.

An organisation on GitHub's free plan runs 20 jobs at once and the rest
wait, so the run has as few jobs as keep each under ten minutes: work that
takes seconds shares a job.

| Job | Runner | Runs |
| --- | --- | --- |
| What this full run does | `ubuntu-latest` | In the full run only, `scripts/ci_green.py plan`: which jobs run, whether a nightly is published and at which version, and why, in the run's summary ([The full run](#the-full-run)) |
| Linux gate | `ubuntu-latest`, its actions on the build host | `just premerge` through Buck2 on the build host's cache ([The Linux gate](#the-linux-gate)) |
| Windows | `windows-latest`, its builds on the build host | `just check-windows` on the build host, then `just test-windows` on a Windows worker of the runner's own ([The Windows job](#the-windows-job)) |
| iPhone app | `xcode-27`, building in Buck2 and testing on a worker of its own | `just ios simulator golden`, then through Buck2 every target under `apps/apple` but the Mac app's built, and the package suites and the hosted app suite run on the simulator ([The macOS jobs](#the-macos-jobs)) |
| Mac app | `xcode-27`, the same | The Mac app, its storybook and screens built, and the Mac app's tests run on the runner |
| macOS tests | `xcode-27`, the same | `just test //crates/... --exclude journey` through Buck2: every workspace test that isn't Linux-only, the system suites among them |
| macOS journeys | `xcode-27`, the same | `just test //crates/testnet:terminal-journeys`: the terminal journeys, which take the whole worker |
| Nightly build (Linux and Windows) | `ubuntu-latest`, its builds on the build host | In a full run that publishes, once the jobs a release needs passed: `xtask release build-nova`, the Linux and Windows release files ([Nightly builds](#nightly-builds)) |
| Nightly build (macOS) | `xcode-27`, in the `nightly` environment | The same: `xtask release build-macos`, the Mac's amux and the Mac app, signed with Developer ID |
| Publish the nightly | `ubuntu-latest`, in the `nightly` environment | `xtask release publish-nightly`: tag, prerelease and `nightly.json`, unless nothing changed |

Every suite runs on Windows. A test is compiled out there only when it tests
a feature Windows leaves out by choice (the wt backend, the browser's native host, SSH with a Windows machine at the far
end, Arm64 releases, the terminal client beyond its small fixes; see
[Windows, as a stated cost](ARCHITECTURE.md#windows-as-a-stated-cost)), and
its gate names that feature; one that fails there while its fix is made
stays compiled and is ignored with what fails, which `platform-check`
counts ([Holding a test back on
Windows](TESTING.md#holding-a-test-back-on-windows)). Every agent kind's
tests run there as everywhere. A test of something only
Windows has, such as the scripted install run (`windows_install.rs`), runs
only there.

The terminal journeys are every story
[`journeys/manifest.json`](../journeys/manifest.json) names the terminal
client for.

### The Linux gate

The Linux gate job runs `just premerge`, the same gate every landing
passes, with Buck2 sending its actions to the build host's NativeLink over
the tailnet, so a commit the landing queue or a premerge on the build host
already tested is cache hits. The runner joins the tailnet as `tag:ci`
with the repository's Tailscale OAuth client (`TS_OAUTH_CLIENT_ID`,
`TS_OAUTH_SECRET`), which the tailnet's rules let reach the build cache's
port and nothing else. The build host's name on the tailnet is the
repository's `BUILD_HOST` Actions variable (`gh variable set BUILD_HOST
--body <host>`), which `ci.yml` reads into its environment. The runner only
drives Buck2: every compile, test and check runs on the build host's
worker, the checks that run Cargo and rustfmt among them
([Checks that run Cargo](BUILD.md#checks-that-run-cargo)), and the
checks that stay scripts read what they need of Cargo from there. So its
tools are the Nix flake's small `ci` shell (`nix develop .#ci`: Python,
`just`, `git` and `zstd`), pinned by `flake.lock`, and the `buck2`
`build/tools.json` pins, which `scripts/buck2` fetches; the whole
toolchain, which took most of a minute to fetch on every run, stays on the
build host.

A pull request from a fork gets none of the repository's secrets, so it
has no tailnet and no build host, and its Linux gate fails at its first
steps saying so. CI has no second way to build without the build host: a
maintainer who has read the change pushes its branch to this repository,
and CI runs on it there, through a pull request from that branch or by hand
(`gh workflow run ci.yml --ref <branch>`).

The sanitizers run under Cargo, since they rebuild the standard library under
their checks, which Buck2's Rust rules can't, and in the nightly rather than
on a push ([Nightlies](#nightlies)).

### The full run

A push or pull request runs the Linux gate alone. Everything else runs in
the full run: every six hours on main's newest commit, and by hand
(`gh workflow run ci.yml --ref main`). Its first job, `plan`
([`scripts/ci_green.py`](../scripts/ci_green.py)), decides what it does,
and the other jobs' `if` reads the answer:

- A scheduled run whose commit already has a full run (scheduled or by
  hand) in which every one of the six jobs passed and the nightly was
  published, or found unchanged, runs nothing, so a quiet main is not
  judged again every six hours. Otherwise it runs all six,
  each on the run's own commit (`github.sha`), and publishes a nightly
  once they pass ([Nightly builds](#nightly-builds)).
- A run by hand runs the jobs its `jobs` input names (`all`, or some of
  `linux`, `windows`, `macos-tests`, `macos-journeys`, `mac-app`,
  `iphone`), and publishes a nightly only when `publish_nightly` is set
  and it runs on `main`, at `version` when that is given. `cold` starts the macOS jobs without
  their kept stores, to time them cold.

A timer on the build host starts the six-hourly run, as a run by hand with
the `scheduled` input, which makes it a scheduled run in everything above.
Scheduled runs go one at a time, so one started while another runs waits,
and then finds its commit passed. The workflow has no schedule of GitHub's:
GitHub promises no start time, and started this repository's schedules 7 to
17 hours late on most days of November and December 2026. One kept for when
the timer stops would add little, since the full run's Linux and Windows
jobs need the same build host.

Passed means `success`. A job that was skipped, cancelled, replaced by a
newer run or never given a runner passed nothing, so a full run with one
such job doesn't count, and the next scheduled run judges its commit again.

Releases ask for a full run that passed the commit they ship
(`scripts/ci_green.py covered HEAD JOB...`): `just amux release` one run in
which the Linux gate, Windows, the macOS tests, the macOS journeys and the
Mac app all passed, `just ios release` one in which the iPhone app did.
When there is none, the release says what the nearest run lacked;
`gh workflow run ci.yml --ref main` starts one, and once it passes the
release goes ahead. A rehearsal ships nothing and doesn't ask.

A change that stops Windows compiling is usually ordinary code calling a
Unix API defined elsewhere, so every Windows target is type-checked in the
landing gate (`just premerge` runs `just check-windows-types`, while the
Windows job links them with `just check-windows`), and every Swift module of
both Apple apps is compiled in a premerge on a Mac (`just apple-build`):
what only the full run tests is the tests themselves, not whether the code
builds.

Rejected: choosing the macOS and Windows jobs per push by the files a
change touched, which CI did until the full run replaced it. A table of
every tracked file's territory, checked against the Apple apps' build
graphs, skipped about half of those jobs, and still left a deep change
waiting half an hour for its macOS jobs on every push; the full run spends
those runners once per six hours and keeps the push's run at the Linux
gate's minute.

### Nightly builds

When a scheduled full run (or one by hand with `publish_nightly`) passes
the Linux gate, Windows, the macOS tests, the macOS journeys and the Mac
app, it publishes that commit as a nightly build; the iPhone app's job
doesn't hold it up, since a nightly ships nothing of the phone's. Two jobs
build it side by side: Linux and Windows on the build host, as the Linux
gate builds, and the Mac's amux and the Mac app on a macOS runner, whose
store is a cache of its own (`macos-release-store-*`), since the shipping
build's fat-LTO bridge shares nothing with the other macOS jobs'. A third
publishes it. The two that sign run in the repository's `nightly`
environment, which only `main` reaches and which holds the nightly key and
the Developer ID certificate; each secret is in the environment of the one
step that uses it. What a nightly is, how it is signed and how it reaches
machines is in [Release](RELEASE.md#nightly-builds).

### The Windows job

The Windows job tests the workspace on `windows-latest` without compiling
anything there, in the full run. It joins
the tailnet as the Linux gate does and runs `just check-windows` against the
build host, whose Linux worker compiles and links every Windows binary with
the Windows toolchain ([Windows builds](BUILD.md#windows-builds)); the
landing gate built the same commit that way, so the step is cache hits. Then it starts a NativeLink of its own
([`build/nativelink/windows.json5`](../build/nativelink/windows.json5),
`scripts/nativelink.py windows`) in front of the build host's cache, with a
worker that offers `OSFamily=windows`, and runs `just test-windows`: every
compile and link is a hit in the build host's cache, and each test binary
runs on that worker, which fetches it from the build host. A test runs
through a worker rather than Buck2 itself because only a result from a
worker is recorded, so a test whose inputs haven't changed since a run that
passed it is not run again.

The build host's action cache can't be written from CI, so the tests'
results go into the runner's own, which the job keeps in GitHub's cache
between runs (`windows-test-results-*`); what each test printed goes to the
build host's cache too, so a kept result still finds it. Each test binary
takes one of the worker's four slots on the runner's four cores, and CI
forwards `AMUX_TEST_THREADS=1` (outside Buck2's action keys) so at most
four test cases run concurrently on the VM instead of oversubscribing it. The job keeps Buck2's and NativeLink's logs
as its `buck2-logs-windows` artifact. Left out: the protocol models, which
the nightly runs, the terminal client and what is built on it alone (`tui`,
`shot`, `chat-bench` and the terminal journeys), which Windows is not
offered, and the `linux-only` tests; the simulated stories run, since the
simulated net is in process.

### Bounds

Three kinds of bound stop a run, and none is ever raised to hide a failing
or slow test.

- **A test's bound** is nextest's under Cargo (`slow-timeout` in
  [`.config/nextest.toml`](../.config/nextest.toml)) and the same under
  Buck2, whose test runner ([`build/test-runner.py`](../build/test-runner.py))
  holds each test to it: a test is reported slow
  after a minute and ended after three, a protocol model after two and
  sixteen minutes. The slowest ordinary test, a testnet link story, took
  47 s on the Mac with the whole suite running beside it. A hang ends the one
  test that hung, names it, and the run goes on.
- **A recipe bound** is a hang detector for one phase, sized above that
  phase's honest duration: every recipe runs its commands under
  `scripts/bounded`, and `just test`'s run of Buck2 is bounded at an hour.
- **The job guard** (`timeout-minutes`) bounds the honest total of a job:
  setup, cache restore, every step. The Windows job's is 60 minutes.

### Protocol models

The protocol models ([`crates/models`](../crates/models/README.md)) explore
every state of the real cores within their bounds. They look for faults
rarer than a change should wait on, and take minutes at their small CI
bounds and hours at their nightly ones, so no push, landing or premerge
runs them: their Buck2 test, `//crates/models:integration`, carries the
`nightly` label, which `just test` and `just test-windows` leave out
unless a target names it. The nightly workflow checks each model at both its
bounds ([Nightlies](#nightlies)); `just models-nightly` runs the same tests
anywhere, and model names narrow it.

### Simulated stories

The `simnet` crate's stories run twice: on
the real net in `//crates/simnet:integration`, then on the simulated net
in `//crates/simnet:simulated`, the same test binary under
`TESTNET_MODE=simulated`, every core
in one process, a few seeds per story. A failing seed is printed with the
`just sim --seed N <story>` that reruns it under Cargo, and `just sim
--seeds N` walks many seeds by hand. A story walks its seeds inside one
test, so a walk of many seeds runs under nextest's `seeds` profile, which
ends a story after half an hour rather than three minutes. On the Mac the
slowest story takes four and a half minutes at 2000 seeds, with the others
running beside it. Nothing walks thousands of seeds on a schedule
([Nightlies](#nightlies) says why).

### Nightlies

What no push or landing waits for runs every night on `main`, at 01:00 UTC,
in the Nightly workflow on GitHub's hosted runners, started by a timer on
the build host ([why not GitHub's schedule](#the-full-run)): the protocol
models, the sanitizers, fuzzing, and a probe of the
quarantined tests. They look for faults rarer than a change should wait on,
and the models alone run for hours. Each job runs
[`scripts/nightly.py`](../scripts/nightly.py) with its kind, inside the
repository's `nix develop`:

| Job | Kind | Runs |
| --- | --- | --- |
| Model (one per model) | `models <model>` | `just models-nightly <model>`: the model's tests at its CI bounds and at its nightly bounds, every core of a four-core runner |
| Address sanitizer, Thread sanitizer | `address`, `thread` | `just sanitize address` and `just sanitize thread`: the tests that reach unsafe code and C, built on the pinned nightly with the standard library under the sanitizer; `address` fails on an out-of-bounds access, a use after free or a double free, `thread` on a data race |
| Quarantine probe | `quarantine` | `scripts/quarantine.py probe --load --rounds 10 --fail-on-broken`: every quarantined test ten times under load, naming those that passed every round (candidates to take out of quarantine), those still flaking and those that failed every round, which fail the job ([Quarantining a flaky test](TESTING.md#quarantining-a-flaky-test)) |

The models run one job each, the list read from the modules of their
integration tests, because all of them one after another take longer than a
hosted job's six hours on four cores; the checker explores depth first,
which holds the path it is on rather than a whole frontier, so each fits the
runner's 16 GB. None keeps a Rust cache: GitHub keeps 25 GB for the whole
repository, which the full run's jobs need, and a night's compile is minutes
of jobs that run for hours.

The quarantine probe builds its tests through Buck2, so like the Linux gate
it joins the tailnet and sends every action to the build host; it needs the
same secrets and `BUILD_HOST` variable, and fails at its first step without
them. Each test then runs on the runner itself, in the full dev shell,
whose Nix C library the build host's Linux binaries are linked against,
through the Linux actions' toolchain (`nix build .#actions`), which the job
realizes on the runner first.

The sanitizer jobs reach the build host the same way, for one library:
Cargo builds and runs everything else on the runner, but the terminal
emulator's is Buck2's to build (`crates/ghostty-vt/build.rs`).

Every job runs to its end whatever the others do, and every step of a kind
runs whichever failed before it; the job's last line names the kind and
what failed. GitHub mails a run that fails to whoever's token started it.
Run one anywhere with `scripts/nightly.py KIND`, inside `nix develop` as the job
does, or start the workflow by hand (`gh workflow run nightly.yml`).

The release build is not this workflow's: the full run builds it for every
nightly build it publishes ([Nightly builds](#nightly-builds)), and `just
amux release` for every stable release ([Release](RELEASE.md)), so a broken
release build stops the release that would ship it. Two more nightly jobs
were dropped, the workspace's tests run offline and every simulated story
walked under 2000 seeds: a failing nightly reddens nothing anyone waits on,
and what those two find, premerge and the full run find as well.

### The macOS jobs

Four jobs run what only a Mac can, side by side, in the full run ([The
full run](#the-full-run)); they
share their steps through a YAML anchor and set what differs as `JOB_*`
variables: the iPhone app builds the
bridge for the simulator, the Mac app the bridge for the Mac, the tests the
workspace for this Mac, and the journeys the part of it the terminal
journeys start. The journeys take the whole worker and miss their waits
beside compiles, so in the tests job they ran last, after everything else
had built. Each selects Xcode 27.2, installs the pinned Rust toolchain with both
ARM iOS targets and tmux, restores its store and starts a NativeLink on
the runner (`scripts/nativelink.py macos`, `build/nativelink/macos.json5`).
Buck2 runs every build action itself (`AMUX_BUILD_HERE=1`,
`scripts/buck-config.py`), looking it up in the cache first and uploading
what it made, C and assembly included (`third_party_cxx_library` in
`build/third_party.bzl`); NativeLink's worker runs the tests, so their
results are cached too. What Buck2 builds itself is keyed apart from the
same action on a worker (`built_in` in `build/platforms/defs.bzl`): outside
a sandbox it sees all of `buck-out`, so its result must never answer for a
sandboxed one. The store, every output and every result, is on the runner's
disk, and the job keeps it in GitHub's cache between runs
(`macos-<job>-store-*`), restoring the newest any run of that job kept.
A push therefore rebuilds and reruns only what its change reaches. Each
job's CAS holds at most its `JOB_CAS_GIB`: 10 GiB for the iPhone app,
whose cold build writes 5.8, and for the Mac app, 12 for the tests and 8
for the journeys, and 8 for the nightly's Mac build (compressed, a store is
about a fifth of that), so the five stores and the other jobs' caches fit
in the 25 GB the repository's cache is set to keep; past
the cap the least recently used outputs go, and an action whose outputs
went runs again. After saving, a job deletes its older stores
(`scripts/ci_cache.py`): GitHub evicts the least recently used entry past
the cap, and an older store, just read by the run that restored it, could
otherwise outlive another job's newer cache. It deletes none when its own
store wasn't saved, as when the repository has spent its cache budget: the
older one is then what the next run restores. Only runs on main keep a store,
since no other branch can read a branch's. A run that added nothing to its store,
because every action and test came from it, keeps no new one: the job
digests the store as restored and again once NativeLink has stopped
(`scripts/ci_cache.py digest`), and when the two match the entry it came
from stays for the next run to restore. Archiving and uploading an
unchanged store had taken a warm run one to two minutes a job.

The macOS jobs don't use the build host. It can't run a Mac's actions,
and it is about 100 ms from GitHub's runners: when the runners' CAS was in
front of it, staging an action's inputs took about 4 s against a fraction
of a second of work, and uploading a 190 MB test binary to it took five
minutes, which the test waited for.

Both app jobs build in `dev`, the bridge unoptimised (`--target-platforms
…-shipping-dev`, which `bridge()` in `apps/apple/defs.bzl` follows),
where a developer's builds use `phone-dev`: the bridge's Rust then shares
the development workspace's third-party graph, and a cold build of it
takes about half as long. The debug tools are in both. Release builds are
unchanged.

The iPhone app job first builds every target under `apps/apple` but the
Mac app's, and only then makes and boots the golden simulator (`just ios
simulator golden`) and runs the phone's suites on it. A booted simulator
is some 240 processes holding about 3 GB of the runner's 7 GB, with a load
of 150 to 350 on its three cores: compiling beside it took the job to 21
minutes after a protocol change, and in its first minutes stalled every
process on the runner for 20 s at a time, long enough for NativeLink to
give up on reading a blob from its own store (a 30 s limit fixed in
NativeLink) and fail the build. With the device made, NativeLink starts
again so its worker hands every test that device's udid
(`AMUX_SIMULATOR_UDID`, `scripts/nativelink.py`), outside the action's key;
the tests take it in turns, under a lock ([the iPhone app](IOS.md#builds)).
A test that looked the device up itself asked CoreSimulator while the
runner compiled on all three cores, and `simctl list` took over three
minutes; xcodebuild, handed the udid, can still give up on finding the
device then, and is asked again when it does. The Mac app job builds the
Mac app, its storybook and screens and runs the Mac app's tests in one
`buck2 test --build-default-info` over its targets, so a suite starts as
soon as what it needs is built: the Mac app's bridge and the development
workspace its tests start are two chains of about a quarter of an hour
each on the
runner, and one after the other they were half an hour. The
Release app for a phone is not built here: its bridge is a fat-LTO link of
the whole Rust graph for one more target, and it reruns on every Rust
change; `just ios release` builds and audits it on the Mac. The run step is bounded
at 75 minutes inside a 100-minute job, so a cold run that runs out of time
still saves what it finished and the next run picks up from there, as a
cancelled one does: NativeLink is stopped before the store is archived,
since it may still be writing to it. A Buck2 command that failed only
because NativeLink gave up on reading or writing a blob in that time (the
burst of uploads as the tests job's eighty tests start has held a write
past it too) runs once more
(`scripts/rerun-on-cache-timeout.sh`), taking what the first finished from
the cache; any other failure stands. Spotlight is turned off on the
runners, which otherwise indexed every output Buck2 wrote. Buck2's event
logs, NativeLink's log and what the runner did every ten seconds (load,
memory, swap and the busiest processes, `scripts/ci-sample-system.sh`) are
kept as the run's `buck2-logs-*` artifacts for a week (`scripts/buck2 log
what-ran`, `log critical-path`). A run started by hand with `cold` set
starts the macOS jobs with no kept store, to time them from nothing.
The macOS tests job builds every test binary first, then runs `just test
//crates/...` but the journeys. Both its build and the iPhone app job's
leave their outputs in the store (`--materializations none`), where the
worker reads the tests' inputs: copied out into `buck-out`, the test
binaries had been 3.5 GiB and 292 s of a warm build's 296. The binaries
are built before any test runs because beside the compiles of a protocol change,
on three cores, the system suites crawled and failed on timing; during the test
step the job also forwards `AMUX_TEST_THREADS=1` (outside Buck2's action keys)
so the three-core runner runs at most three test cases at once across its three
worker slots instead of twelve. On macOS that is the
system lane as well, since the built `amux` binary's suites (`process`,
`supervise_cli`, `overlap`, `attach` and the rest), node's `supervisor`
suite and the `survive-daemon` system journey are ordinary Buck2 tests. The `linux-only` tests are the Linux gate's and are
skipped.

`just ios verify` is the whole sequence a developer runs before pushing a
phone change: the workspace's `fmt-check`, `lint` and `test` (which runs
the spec suites), then `just ios gate` (lint, script tests,
simulator, one build of the app and every suite, the unit suites), then
the captures (`test-store-ios`, `ios journey`, `ios accessibility`), then
the shipping stage (`ios scope-audit`). A failing `simulator golden` or
`test-build` ends it, since the stages after them run what they made; any
other stage failing lets the rest run, and the run fails at its end naming
every stage that did. It refuses to start if any stage names a recipe the
justfiles no longer declare. `just ios gate`, `just ios captures` and `just
ios shipping` run those parts alone. Nothing compares a picture
([the iPhone app](IOS.md#no-picture-is-compared) says why).

### Android

The Android app is in the Linux gate: `just premerge` runs `//apps/android/...`
(the unit suites, the writing lints, the scope audit and the build of the
debug APK, the bridge built for Android with them), whose actions run on the
build host. The Android gate workflow and the Android target check, which
ran Gradle and `cargo-ndk` on a runner, went with Gradle.

### iOS captures

Run by hand, the workflow boots the golden simulator on `xcode-27` and runs
`just ios captures`: the store suite on the simulator, journeys and the
accessibility sweep. Nothing it runs uses the small simulator, which took
seven minutes to boot. It starts the same NativeLink as the macOS jobs and
restores the iPhone app job's store read-only, so the app it already
built is a hit, and never saves its own. It uploads the journey
evidence and the audit's record.
[The iPhone app](IOS.md) explains what those compare.

### Waiting

A timing race in a test is a wait on a proxy for "done": a row visible, an
agent idle, text present, asserted on a neighbour that lands a moment
later. Tests wait instead on what the runtime reports in its own terms,
through one shared wait (the `patience` crate: `until`, a probe that
answers what it found or what it saw instead, and a missed deadline that
reports the last answer) and, across daemons, testnet's fences on a host's
cursors ([testnet](TESTNET.md), "Fences"). Fixtures that know more show it
under the wait's report: a terminal's screen, an agent's journal, a
supervisor's log. The exception is `holds_for`, a window of real time for
asserting that something does not happen when nothing the test controls
gates it; every window carries a comment saying why time is the only
witness, and a new one is a design question, not a default.

## Lanes

Each suite runs in one lane: when and where it runs. A test target's Buck2
labels (`live`, `nightly`, `journey`, `linux-only`) are what keep it out of
the lanes it does not belong to.

| Lane | What it holds | Where it runs |
| --- | --- | --- |
| `fast` | Offline, credential-free tests with no wall-time settling: unit tests, spec suites, adapter replays, store and effect integration, renderer goldens | `just test` in the Linux gate on every push; in the full run also the macOS tests job, `just test-windows` in the Windows job, and the Apple suites in the iPhone app and Mac app jobs |
| `system` | Real processes and transports with bounded deadlines: the built `amux` binary and its supervisor, the store on iOS | The desktop suites in the Linux gate on every push, and in the macOS tests job in the full run; `test-store-ios` in `just ios captures` |
| `tool` | The repository's own machinery: script contracts, source and dependency policy, the CI tooling, the shipping scope audit | The Rust side, the scripts' tests and the phone apps' lints, all Buck2 tests, in `just premerge` (`just script-tests`, `ios script-tests`, `ios lint`, `android script-tests` and `android lint` run each set alone), so in the Linux gate on every push; `ios scope-audit` on every app release's signed bundle |
| `journey` | Complete client stories through the shared manifest, and the phone's accessibility sweep | The terminal journeys and the system journey inside `just test` in the Linux gate on every push, and in the macOS journeys job in the full run; phone journeys and the accessibility sweep in iOS captures run by hand |
| `qualification` | Real providers, real cloud accounts and measured performance | Never on an ordinary push: `just live`, `just perf` and the `just ios qa-*` recipes by hand, on machines that have the credentials or hardware; `just ios perf` by hand on the enrolled Mac, last in `just ios verify` |
| `nightly` | Searches for faults rarer than a change should wait on: the protocol models | The Nightly workflow, every night on `main` ([Nightlies](#nightlies)); never on a push, a landing or `just premerge` |

[Testing](TESTING.md) defines the lanes and boundaries fully.

## `just premerge`

`just premerge` is what a change passes on the machine it was written on
before it reaches main, and what `just land` runs on the merge before
pushing it. It runs every check below, the iOS and Android writing lints
and script tests, every terminal journey, the browser extension's checks and
tests, and every workspace test.

Nearly all of it is one `just test` through Buck2 and its cache
([Building](BUILD.md#the-build-cache), [Repository
checks](BUILD.md#repository-checks)): the tests, the journeys, the browser
extension's checks and its npm audit, the repository's checks, deny among
them, the scripts' unit tests and the phone apps' lints. Each runs only when
something it reads changed since it last passed, in this tree or any other on
the machine. The few checks that stay scripts, because they read the whole
checkout or query the build graph itself (`parity` and
`shipping-check`), Clippy, the build of every Windows
binary (`check-windows`) and, on a Mac, the compile of the Apple apps'
Swift (`apple-build`), each a Buck2 build of its own, run at the same time
as the tests ([`build/checks/premerge.py`](../build/checks/premerge.py)); each
one's output is kept and printed at the end if it fails. With nothing
changed, premerge takes a few seconds; a change to a leaf crate or a document
reruns a handful of tests; a change to a crate most of the workspace depends
on, such as `wire`, reruns most of the suite, about a quarter of an hour on a
laptop.

On a Mac it compiles every Swift module of the Apple apps, and links and
runs none of them: the iPhone app's, the Mac app's, every package's and
every test bundle's, in the configurations CI's two Apple jobs build, with
no simulator booted. CI runs those jobs only for a change it judges theirs,
and a change to the Rust, the bridge or the protocol beneath them breaks
their Swift without touching a file of theirs; the build graph, not the
paths, is what catches that. The Swift reads only the bridge's generated
header and values, never its compiled library, so a change to `wire` costs
about half a minute here, where building the bridge for both apps and
linking them took three minutes on a quiet Mac and over ten on a busy one.
Linking, bundling, asset catalogues, strings and Info.plist are left to
CI's Apple jobs: they break from changes under `apps/apple`, which those
jobs already run for. The Apple graphs configure only on a Mac, so on the
landing host it is skipped and says so. The apps' tests, which need the
simulator, stay with `just ios verify` and `just mac test`, on the same
cache, and CI's iPhone app and Mac app jobs. It leaves out the
protocol models, the C ABI's pointer checks and the sanitizers too, which
run in the nightly ([Nightlies](#nightlies)), the release build, which a
release checks as it is cut, and Windows' tests, which run only in CI. It does build every Windows binary, on
the build host's Linux worker with nothing fetched back: CI runs Windows'
tests only for changes that reach what only Windows tests, so the landing
gate is where a change that stops Windows compiling is caught. With no Linux
worker in reach it skips that build and says so.

The checks, by the recipe that runs each alone:

| Recipe | Checks |
| --- | --- |
| `no-update-flags` | No environment variable starting with `UPDATE_` is set, so no fixture is rewritten during an asserted run; first, before anything else starts |
| `lint` | Clippy over every library, binary and test of the workspace, warnings denied, with the workspace's `clippy.toml` ([`build/checks/clippy.py`](../build/checks/clippy.py)) |
| `fmt-check` | Formatting, with the pinned nightly |
| `codegen-check` | The committed protobuf output matches the schemas (`//:codegen-check`) |
| `proto-compat` | The schemas pass buf's lint, and `amux.v1` still reads what the latest release from 0.11.0 wrote; with a ref, what that ref wrote ([`buf.yaml`](../buf.yaml)) |
| `store-check` | Every store migration the latest release from 0.11.0 shipped is unchanged, and the ones added since only add: no table or column is gone or changed type, and any new column is one an existing store can take; with a ref, against that ref ([`scripts/store-check.py`](../scripts/store-check.py)) |
| `dependency-policy` | Production and test-infrastructure dependency boundaries, and no state-machine core nor the `core-ring` they record inputs in linking tokio ([`scripts/check-dependency-policy.py`](../scripts/check-dependency-policy.py)) |
| `deny` | No dependency has an open security advisory or is a yanked release, every licence is one [`deny.toml`](../deny.toml) allows, and every crate comes from crates.io or the rustls patch; each advisory it sets aside says why it does not reach amux. A Buck2 test (`//:deny`) on the day's snapshots of the advisory database and crates.io's index, run on a Linux worker ([Repository checks](BUILD.md#repository-checks)) |
| `shear` | Every dependency a manifest lists is used by that crate's code; one only the code cannot show, such as a crate named only to pass on a feature, is listed in that crate's manifest as one to skip, with why |
| `cores-check` | No state-machine core (`daemon-core`, `relay-core`, `agent-core`, `terminal-core`, `supervisor-core` and the others the dependency policy lists) nor the `core-ring` they record inputs in holds a lock, spawns a task or awaits in its sources ([`scripts/cores-check.py`](../scripts/cores-check.py)) |
| `platform-check` | Desktop-platform conditionals (`cfg(unix)`, `cfg(windows)`, a desktop `target_os`, `std::os::unix`, `libc::`, ...) appear only in the homes named for platform code, and no test is ignored on Windows; a test compiled out on Windows names the feature Windows leaves out, or what only one OS has ([Holding a test back on Windows](TESTING.md#holding-a-test-back-on-windows), [`crates/xtask/src/platform_check.rs`](../crates/xtask/src/platform_check.rs)) |
| `quarantine-check` | Every quarantined test across Rust, journeys, Apple, Android and JS carries valid inline `// quarantine:` metadata and no test is silently ignored or skipped outside the quarantine format and explicit allowlist ([Quarantining a flaky test](TESTING.md#quarantining-a-flaky-test), [`scripts/quarantine.py`](../scripts/quarantine.py)) |
| `typed-provider-check` | The interpreters and the agent's provider handshake read and write provider messages only through the protocol crates: no `json!`, field looked up by name or untyped `Value` outside the listed tool payloads ([`scripts/typed-provider-check.py`](../scripts/typed-provider-check.py)) |
| `client-kind-check` | The client crates (`ui-state`, `ui-format`, `app-core`, `app-desk`, `app-phone`, `app-term`, `app-driver`, `tui`, plus the Apple apps' Swift) decide nothing by an agent's `Kind` or by a provider id written out (Claude's, Codex's or a built-in ACP agent's, read from `wire::agents::PROVIDERS`), outside the listed places, each with its reason; a listed place that matches nothing fails too ([`scripts/client-kind-check.py`](../scripts/client-kind-check.py)) |
| `docs-check` | Every link, image and heading anchor under `docs/` resolves, every figure is referenced and standalone, and `docs/README.md` lists every page once ([`scripts/docs-check.py`](../scripts/docs-check.py)) |
| `script-tests` | The unit tests of the repository's own scripts, one Buck2 test per test file |
| `browser audit` | No known vulnerability in the npm packages the browser extension ships, as the npm registry says that day (`//js:audit`) |
| `shipping-check` | No crate that exists for tests and no test feature is in the graph of the desktop binary, the browser extension or a phone's bridge as they ship; no phone's bridge links a provider, an agent host or the schema generator; and the Android bundle depends on no debug or test-support library ([`build/checks/shipping.py`](../build/checks/shipping.py)) |
| `parity` | `build/crates.bzl`, where Buck2 reads every crate's version and dependencies, is what the `Cargo.toml` files say, and every Cargo target has a Buck2 target ([`build/checks/parity.py`](../build/checks/parity.py)) |
| `check-windows-types` | Every workspace library, binary and test type-checks (`[check]` rmeta only, no codegen or linking) for Windows — skipping the terminal client and tools built on it alone — on a Linux worker concurrently with `just test`; CI's Windows job runs full linking (`just check-windows`). Skipped, and named, with no Linux worker in reach |
| `apple-build` | Every Swift module of the iPhone app, the Mac app, their packages and their test bundles compiles, in the configurations CI's Apple jobs build (generating UniFFI Swift bindings once from `macos-testing-dev`), with nothing linked or run (`--materializations none`: nothing comes back); runs right after the main test wave so its flags never stall `just test`; linking, bundling, assets, strings and Info.plist stay with CI's Apple jobs; on a Mac only, skipped and named elsewhere |
| `test` | Every workspace test, through Buck2: only the tests whose inputs changed since a passing run, in any tree on the machine, run again |

## Checking Windows from a Mac

`just check-windows` compiles and links every workspace target for
`x86_64-pc-windows-msvc` on the build host's Linux worker, with the Windows
toolchain the Windows job's binaries are built with ([Windows
builds](BUILD.md#windows-builds)): a Windows-only compile or link error
shows up there before CI. It finds build errors only; Windows runtime
behaviour still needs a Windows machine, which the Windows job's runner is.
