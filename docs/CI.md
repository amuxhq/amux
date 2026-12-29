# Continuous integration

*For developers who need to know what CI runs on a push, how nightly and stable releases are gated, how platform verification works, and how to reproduce any job locally.*

CI is GitHub Actions across four single-purpose workflows, backed by [`forge`](../crates/forge) (our lightweight REAPI v2 cache and execution daemon), a self-hosted `nova` Linux runner, GitHub's own macOS runners (`xcode-27`) and `windows-latest` backed by Hetzner Object Storage. Every job runs `just` recipes — the same recipes a developer runs locally, so a job's log names the command to reproduce it. [Build](BUILD.md) describes the recipes and `forge`; [Testing](TESTING.md) describes the suites they run.

## Workflows

| Workflow | File | When | What |
| --- | --- | --- | --- |
| CI | [`ci.yml`](../.github/workflows/ci.yml) | Pushes to `main` and repo-branch pull requests | Single `Linux gate` job running `just premerge` directly on `nova` ([The Linux gate](#the-linux-gate)) |
| Nightly release | [`nightly-release.yml`](../.github/workflows/nightly-release.yml) | Every four hours on `main` (from 00:00 UTC); by hand | Linux-gated nightly builds (`nightly-nova` on `nova`, `nightly-macos` on `xcode-27` + Hetzner S3) and prerelease publishing ([Nightly builds](#nightly-builds)) |
| Platform verify | [`verify.yml`](../.github/workflows/verify.yml) | Daily at 02:00 UTC on `main`; by hand before stable releases | Slim OS-seam `platform` tests + Apple apps + iPhone smoke journeys + Windows tests ([Platform verify](#platform-verify)) |
| Deep checks | [`deep.yml`](../.github/workflows/deep.yml) | Every night at 01:00 UTC; by hand | Protocol models, ASan, TSan, fuzz smoke, and quarantine probe on `nova` at low priority ([Deep checks](#deep-checks)) |
| iOS captures | [`ios-captures.yml`](../.github/workflows/ios-captures.yml) | By hand | Full 28-story iPhone interaction journeys, simulator store suite, and accessibility audit on `xcode-27` + Hetzner S3 ([iOS captures](#ios-captures)) |
| rustls bump | [`rustls-bump.yml`](../.github/workflows/rustls-bump.yml) | Every day at 06:30 UTC; by hand | Moves the rustls patch to the newest release the fork carries it onto, on a branch with a pull request ([the rustls patch](ARCHITECTURE.md#the-rustls-patch)) |

Every workflow that builds Rust sets `CARGO_INCREMENTAL=0`, and every job has a `timeout-minutes` bound. Every action from outside this repository is pinned to a full commit SHA with its version in a comment beside it. Every workflow's token may only read the repository unless a job explicitly requests more (`publish-nightly` needs `contents: write`; `rustls-bump` opens a pull request). Scheduled runs (`nightly-release.yml`, `verify.yml`, `deep.yml`, and `rustls-bump.yml`) are dispatched on exact UTC schedules by systemd timers on `nova` via `workflow_dispatch` rather than GitHub's `on: schedule:` cron (which can drift by hours).

No GitHub Actions workflow uses Tailscale or stores multi-gigabyte cache tarballs in GitHub's Actions cache.

### The Linux gate

Every push to `main` and every pull request from a branch in this repository runs a single job (`Linux gate`) on the `nova` self-hosted Linux runner (`[self-hosted, linux, nova]`). `nova` already holds Nix, the pinned tools, and `forge server`'s warm loopback cache (`127.0.0.1:50051`), so a commit that `just land` or a local premerge already tested completes in under a minute on cache hits.

Fork pull requests are excluded at the job `if:` guard (`github.event_name == 'push' || github.event.pull_request.head.repo.full_name == github.repository`): untrusted fork code never runs on `nova` and never receives S3 credentials. To test a fork's branch, a maintainer reviews the diff and pushes the branch to this repository.

The Linux gate runs `just premerge` — every shared Rust core suite (`app-core`, `app-desk`, `app-phone`, `daemon-core`, `relay-core`, `supervisor-core`, `terminal-core`, `interpret`, `ui-state`, `simnet`, `testnet`, etc.), all terminal journeys, the browser extension checks and npm audit, the Android app build and unit tests, Clippy, formatting, dependency policy, `deny`, `shear`, `check-windows-types`, and all script tests.

### Nightly builds

[`nightly-release.yml`](../.github/workflows/nightly-release.yml) cuts `nightly-v<version>` every four hours on `main` (and on demand via `workflow_dispatch`):

1. **`plan` (`scripts/ci_green.py plan-nightly`)** on `nova` checks whether a scheduled run's commit already carries a `v*` or `nightly-v*` tag or a completed `Publish the nightly` job; if so, it exits cleanly without spinning up macOS runners. Otherwise it chooses the next patch version above the highest tag (or the manually requested `version`). `scripts/phone_nightly.py plan` then leaves out a phone app whose sources are those of the last one uploaded.
2. **`linux`** runs `just premerge` on `nova`. Nightlies are gated by the Linux gate plus macOS compilation/signing/smoke check — daily macOS/Windows/iPhone test suites run in `verify.yml` and gate what becomes stable rather than holding up nightlies.
3. **`apple-nova`** compiles all the Rust and C in the Mac's and the iPhone's programs on `nova` ([Apple builds](BUILD.md#apple-builds)) and pushes it one way to Hetzner S3 with `forge push-s3`, as the Windows tests get theirs. No Mac in CI can reach `nova`.
4. **`nightly-nova`** builds and packages Linux and Windows release artifacts (`xtask release build-nova`) on `nova`, beside the Mac's job.
5. **`nightly-macos`** runs on GitHub's own macOS runner (`xcode-27`). It takes `nova`'s results from S3 through `forge ci`, with `FORGE_LINUX=1` since they are there though it has no Linux worker, and links the Mac app and `amux` *before* importing the Developer ID certificate from the `nightly` environment. Then it signs them, has Apple notarize the app's disk image, and runs a `codesign --verify` + `--help` smoke check.
6. **`publish-nightly`** (`environment: nightly`) runs `xtask release publish-nightly`, which compares `unstamped.txt` against the latest release and skips publishing if no shipped binary changed; otherwise it tags `nightly-v<version>`, creates a prerelease, and signs `nightly.json`.
7. **`nightly-iphone`** and **`nightly-android`** with **`upload-android`** give the phone apps to TestFlight's and Google Play's internal testers ([Phone nightlies](RELEASE.md#phone-nightlies)). They hold up nothing else in the run.

`-f rehearse=true` runs all of it on any branch, signs and publishes nothing.

See [Release](RELEASE.md#nightly-builds) for manifest signing and distribution.

### Platform verify

[`verify.yml`](../.github/workflows/verify.yml) runs once daily on `main` (02:00 UTC) and on demand (`gh workflow run verify.yml --ref main -f jobs=mac,iphone,windows`) before cutting a stable release. Because the shared Rust cores are thoroughly tested on Linux in `ci.yml`, macOS and Windows run only OS-seam Rust targets tagged `labels = ["platform"]` alongside the iPhone's own suites:

| Job | Runner | Runs |
| --- | --- | --- |
| `macOS` (`mac`) | `xcode-27` + Hetzner S3 | `just test //crates/... --include platform`, then a build of the Mac app (`//crates/desk-app:mac-app`) |
| `Compile for the iPhone (nova)` (`iphone-nova`) | `nova` self-hosted runner | Compile the simulator app's Rust and C ([Apple builds](BUILD.md#apple-builds)) and push it one way to Hetzner S3 |
| `iPhone` (`iphone`) | `xcode-27` + Hetzner S3 | Build `ios-sim` targets & smoke tools, boot golden simulator, set `AMUX_SIMULATOR_UDID` dynamically via `forge.py set-env`, run Swift package suites + `AmuxAppTests` + `just ios smoke` (fast 5-story smoke journeys) |
| `Windows (build)` (`windows-build`) | `nova` self-hosted runner | `just check-windows`, refresh `platform` target AC mtimes after `buck2 kill`, push the `platform` closure one-way to Hetzner S3 via `forge push-s3 --since`, and upload cross-compiled `forge.exe` |
| `Windows` (`windows-test`) | `windows-latest` + Hetzner S3 | Download `forge.exe`, start `forge.py ci-windows`, and run `FORGE_ENDPOINT=grpc://127.0.0.1:$port just test-windows --include platform` with zero local compiles and zero Tailscale |

Stable releases check coverage via `scripts/ci_green.py covered REV JOB...`: `just amux release`, and `just amux deploy` when it makes a nightly stable, require passing `linux` (`ci.yml`), `mac` (`verify.yml`), and `windows` (`verify.yml`); `just ios release` requires passing `iphone` (`verify.yml`). Targeted reruns of individual lanes (`gh workflow run verify.yml --ref main -f jobs=windows`) combine on the same commit SHA; `--ref nightly-v<version>` runs them at a nightly's.

### The macOS jobs

The macOS jobs (`mac`, `iphone`, `nightly-macos`, and `ios-captures`) share a single Hetzner Object Storage bucket (`vars.S3_CACHE_ENDPOINT`, `vars.S3_CACHE_BUCKET`, `vars.S3_CACHE_REGION`, and `secrets.S3_CACHE_ACCESS_KEY` / `secrets.S3_CACHE_SECRET_KEY`) through `forge ci`.

- `.github/actions/setup-forge` restores the ~12 MB `forge` binary from `actions/cache` (building it with Cargo only when `crates/forge`, `crates/os`, `crates/tls`, or `Cargo.lock` changes).
- `forge ci` runs an ephemeral local disk CAS/AC backed by zstd-compressed `cas/<sha256>` and `ac/<sha256>` objects in Hetzner Object Storage, with generous HTTP timeouts and APFS `clonefile` staging.
- All macOS jobs share cached third-party and workspace crates automatically in the same bucket — no per-job store tarballs, no 25 GB GitHub cache eviction thrash, and no `AMUX_BUILD_HERE` / `built_in: buck2` split.
- In `iphone`, `apps/apple` targets and smoke-journey tools are built before booting the golden simulator (`just ios simulator golden`) so compilation does not contend with CoreSimulator. Once booted, `scripts/forge.py set-env` atomically writes `AMUX_SIMULATOR_UDID` into `forge`'s `--env-file`, which `forge` re-reads per action without restarting `forge` or Buck2.
- `mac` forwards `AMUX_TEST_THREADS=1` outside Buck2 action keys to prevent test-runner thread oversubscription. Spotlight is disabled on runners, and Buck2 + `forge` logs are uploaded as `buck2-logs-*` artifacts.

### The Windows job

Windows verification splits cleanly across two jobs in `verify.yml` with zero Tailscale and zero Rust installation on `windows-latest`:

1. **`windows-build` (on `nova`)** cross-compiles all Windows targets (`just check-windows`), kills Buck2's in-memory cache, touches the `platform`-labelled Windows targets so their AC mtimes are >= `T0`, pushes the closure one-way to Hetzner Object Storage (`forge push-s3 --since "$T0"` using `secrets.S3_PUSH_ACCESS_KEY` / `S3_PUSH_SECRET_KEY`), and uploads a cross-compiled `forge.exe`.
2. **`windows-test` (on `windows-latest`)** downloads `forge.exe`, starts `forge.py ci-windows` on an ephemeral localhost port backed by Hetzner S3, and runs `just test-windows --include platform`. Every compile and link is a 100% cache hit from S3; only the Windows OS-seam tests run on the runner (`AMUX_TEST_THREADS=1`).

The trust boundary is strictly one-way (`nova -> Hetzner S3`): neither `nova` nor the release Mac ever reads from the CI S3 bucket.

Every OS-seam test target labelled `platform` runs on Windows unless gated by a feature Windows explicitly omits (see [Windows, as a stated cost](ARCHITECTURE.md#windows-as-a-stated-cost) and [Holding a test back on Windows](TESTING.md#holding-a-test-back-on-windows)).

### Deep checks

Long-running verification runs every night at 01:00 UTC in [`deep.yml`](../.github/workflows/deep.yml) on `nova`, on a runner of their own (`[self-hosted, linux, nova-deep]`), since a runner takes one job at a time and a nightly build should not wait hours for them. They run under `nice -n 15 ionice -c 3` so interactive builds and `land_queue` always preempt it, with no 6-hour hosted job limit and zero Tailscale setup. Each job runs [`scripts/nightly.py`](../scripts/nightly.py) inside `nix develop`:

| Job | Kind | Runs |
| --- | --- | --- |
| `Model (<model>)` | `models <model>` | `just models-nightly <model>`: each protocol model's tests at both CI and nightly bounds |
| `Address sanitizer`, `Thread sanitizer` | `address`, `thread` | `just sanitize address` and `just sanitize thread` on the pinned nightly |
| `Mac engine devices` | `devices` | The [simulated devices](../crates/vm-devices/README.md) of the Mac engine from 10,000 seeds, others each night, where a change runs 200 |
| `Fuzz smoke` | `fuzz` | `just fuzz-smoke`: bounded fuzz run over every fuzz target (uploading crash artifacts on failure) |
| `Quarantine probe` | `quarantine` | `scripts/quarantine.py probe --load --rounds 10 --fail-on-broken`: probes every quarantined test ten times under load ([Quarantining a flaky test](TESTING.md#quarantining-a-flaky-test)) |

Reproduce any job locally with `scripts/py scripts/nightly.py KIND` inside `nix develop`, or dispatch the workflow by hand (`gh workflow run deep.yml`).

### Android

The Android app is verified in the Linux gate (`ci.yml`): `just premerge` runs `//apps/android/...` (unit suites, writing lints, scope audit, and debug APK + JNI bridge build). Android AVD journeys (`just android journey`) remain an on-demand / pre-mobile-release sweep rather than a daily CI gate.

### iOS captures

[`ios-captures.yml`](../.github/workflows/ios-captures.yml) is dispatched by hand before mobile releases. It runs on `xcode-27` backed by Hetzner S3 (`forge ci`), boots the golden simulator, writes `AMUX_SIMULATOR_UDID` via `scripts/forge.py set-env`, runs `just ios captures` (the simulator store suite, all 28 phone interaction journeys, and the accessibility sweep), and uploads the journey evidence and audit results. [The iPhone app](IOS.md) explains what those verify.

### Bounds

Three kinds of bound stop a run, and none is ever raised to hide a failing or slow test:

- **A test's bound** is nextest's under Cargo (`slow-timeout` in [`.config/nextest.toml`](../.config/nextest.toml)) and the same under Buck2, whose test runner ([`build/test-runner.py`](../build/test-runner.py)) reports a test slow after a minute and ends it after three (a protocol model after two and sixteen minutes).
- **A recipe bound** is a hang detector for one phase under `scripts/bounded` (`just test`'s Buck2 invocation is bounded at an hour).
- **The job guard** (`timeout-minutes`) bounds the honest total of each workflow job.

### Protocol models

The protocol models ([`crates/models`](../crates/models/README.md)) exhaustively explore state spaces of the real cores. Their Buck2 test (`//crates/models:integration`) carries the `nightly` label so `just test` and `just premerge` skip it; [`deep.yml`](../.github/workflows/deep.yml) runs every model nightly (`just models-nightly [model...]`).

### Simulated stories

The `simnet` crate's stories run twice in the Linux gate: on real networking in `//crates/simnet:integration`, then on the in-process simulated network in `//crates/simnet:simulated` (`TESTNET_MODE=simulated`). A failing seed prints the `just sim --seed N <story>` command that reproduces it.

### Waiting

Tests wait on explicit runtime state through the shared `patience` crate (`until`) and testnet cursor fences ([testnet](TESTNET.md), "Fences") rather than sleep loops. Any `holds_for` window carries a comment justifying why real time is the only witness.

## Lanes

Each suite runs in one lane, selected by Buck2 labels (`platform`, `live`, `nightly`, `journey`, `linux-only`):

| Lane | What it holds | Where it runs |
| --- | --- | --- |
| `fast` | Offline, credential-free tests with no wall-time settling: unit tests, spec suites, adapter replays, store/effect integration, renderer goldens | `just test` in the Linux gate (`ci.yml`) on every push and landing |
| `platform` | OS-seam Rust suites (`crates/{os,amux,node,terminal,installer,xtask,agent,link-layer,launch}`) | Linux gate on every push, plus daily `mac` and `windows-test` in `verify.yml` (`--include platform`) |
| `system` | Real processes and transports with bounded deadlines (`amux` CLI/supervisor, `survive-daemon`, iOS store) | Linux gate + `platform` lane (`mac`, `windows-test`); `test-store-ios` in `just ios captures` |
| `tool` | Script contracts, source/dependency policy, CI tooling, shipping scope audit | `just premerge` (`just script-tests`, `ios script-tests`, `ios lint`, `android script-tests`, `android lint`) |
| `journey` | Complete client stories through `journeys/manifest.json` and the phone accessibility sweep | Terminal journeys in Linux gate (`just test`); fast 5-story iPhone `--smoke` subset in `verify.yml` (`iphone`); full 28-story `ios-captures.yml` and `just android journey` by hand |
| `qualification` | Real providers, cloud accounts, and measured performance | By hand only (`just live`, `just perf`, `just qa`, `just ios perf`) |
| `nightly` | Exhaustive protocol models, sanitizers, fuzz smoke, quarantine probe | [`deep.yml`](../.github/workflows/deep.yml) every night on `nova` ([Deep checks](#deep-checks)) |

[Testing](TESTING.md) defines the lanes and boundaries in full.

## `just premerge`

`just premerge` is what a change passes before it reaches `main`, what `just land` runs on the merge before pushing, and what `ci.yml` runs on `nova`.

Nearly all of it is one `just test` through Buck2 and `forge` ([Building](BUILD.md#the-build-cache), [Repository checks](BUILD.md#repository-checks)): every workspace test, terminal journey, repository check, browser extension check/audit, script test, and mobile lint/test. Each runs only when an input it reads changed since it last passed. The checks that query the build graph or run a separate Buck2 build (`parity`, `shipping-check`, `lint`, `check-windows-types`, `shipping-build-windows`, and `apple-build` on macOS) run alongside it ([`build/checks/premerge.py`](../build/checks/premerge.py)).

The checks, by the recipe that runs each alone:

| Recipe | Checks |
| --- | --- |
| `no-update-flags` | Refuses any `UPDATE_*` environment variable before checks start |
| `lint` | Clippy over every library, binary and test, warnings denied ([`build/checks/clippy.py`](../build/checks/clippy.py)) |
| `fmt-check` | Formatting with the pinned nightly |
| `codegen-check` | Committed protobuf output matches the schemas (`//:codegen-check`) |
| `proto-compat` | Schemas pass `buf lint` and compatibility rules from 0.11.0+ ([`buf.yaml`](../buf.yaml)) |
| `store-check` | Append-only store migrations, against the newest release ([`scripts/store-check.py`](../scripts/store-check.py)) |
| `dependency-policy` | Crate boundary rules and no tokio in state-machine cores ([`scripts/check-dependency-policy.py`](../scripts/check-dependency-policy.py)) |
| `deny` | Security advisories, yanked crates, licences, and allowed sources (`//:deny`) |
| `shear` | No unused dependencies in any `Cargo.toml` (`//:shear`) |
| `cores-check` | No locks, spawns, or async/await in state-machine cores ([`scripts/cores-check.py`](../scripts/cores-check.py)) |
| `platform-check` | Desktop-platform conditionals confined to platform homes ([`crates/xtask/src/platform_check.rs`](../crates/xtask/src/platform_check.rs)) |
| `quarantine-check` | Valid `// quarantine:` metadata and no unclassified skips/ignores ([`scripts/quarantine.py`](../scripts/quarantine.py)) |
| `typed-provider-check` | Provider messages go through typed protocol crates ([`scripts/typed-provider-check.py`](../scripts/typed-provider-check.py)) |
| `client-kind-check` | Client crates do not branch on provider/agent kind outside allowlisted seams ([`scripts/client-kind-check.py`](../scripts/client-kind-check.py)) |
| `docs-check` | Every docs link, image, anchor, figure, and `docs/README.md` entry resolves ([`scripts/docs-check.py`](../scripts/docs-check.py)) |
| `script-tests` | Unit tests for repository scripts |
| `browser audit` | No known npm vulnerabilities in the browser extension (`//js:audit`) |
| `shipping-check` | No test crates/features reach shipping desktop, browser, or mobile graphs ([`build/checks/shipping.py`](../build/checks/shipping.py)) |
| `parity` | `build/crates.bzl` and `third-party/rust/BUCK` match `Cargo.toml` and `Cargo.lock` ([`build/checks/parity.py`](../build/checks/parity.py)) |
| `check-windows-types` | Type-checks (`[check]` rmeta) every Windows target on Linux concurrently with `just test` |
| `apple-build` | Compiles every Swift module of the iPhone app on macOS (`--materializations none`) |
| `test` | Every workspace test whose inputs changed |

## Checking Windows from a Mac

`just check-windows` compiles and links every workspace target for `x86_64-pc-windows-msvc` on `nova`'s Linux worker through `forge proxy` ([Windows builds](BUILD.md#windows-builds)), catching Windows compile and link errors locally. Windows runtime behaviour is verified daily by `verify.yml`'s `windows-test` job (and on Windows development machines via `just test-windows`).
