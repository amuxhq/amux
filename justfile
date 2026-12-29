set shell := ["sh", "-cu"]
set windows-shell := ["sh", "-cu"]
set positional-arguments

export AMUX_GIT_SHA := `git rev-parse HEAD`

# On Windows, Git's sh rewrites an argument that looks like a path as it
# starts a native program, and takes a leading `//` as an escaped `/`:
# `//js:` reached Buck2 as `/js:`. An argument starting `//` is left alone,
# while `/c/...` paths still become `C:/...`. The second variable keeps the
# first's `//` from being rewritten too, to `/`, on its way through a native
# program (Python) to a nested sh. Neither means anything elsewhere.
export MSYS2_ARG_CONV_EXCL := if os_family() == "windows" { "//" } else { env("MSYS2_ARG_CONV_EXCL", "") }
export MSYS2_ENV_CONV_EXCL := if os_family() == "windows" { "MSYS2_ARG_CONV_EXCL" } else { env("MSYS2_ENV_CONV_EXCL", "") }
# The repository's scripts read and write text as UTF-8, which Python on
# Windows takes only in its UTF-8 mode (elsewhere the locale's is UTF-8
# already); an empty value is Python's default.
export PYTHONUTF8 := if os_family() == "windows" { "1" } else { env("PYTHONUTF8", "") }

# Wall-clock bound for every recipe; portable where GNU timeout is absent.
bounded := "scripts/bounded"
# The pinned Buck2, which builds and tests through forge (docs/BUILD.md).
buck2 := "scripts/buck2"
# The pinned nightly's cargo, for formatting and sanitizers. rustup's `+toolchain`
# selects it; the Nix dev shell has no rustup and provides `cargo-nightly`
# instead (nix/toolchain.nix), at the same date.
nightly_cargo := `command -v cargo-nightly >/dev/null && echo cargo-nightly || echo cargo +nightly-2026-08-30`

# List the available repository tasks.
default:
    @just --list

# Export the editable logo and render its visual review sheet.
logo *ARGS:
    {{bounded}} 120 uv run --script scripts/logo.py "$@"

# The scene comes up in ~/.local/state/amux-marketing/<tree>/launch, its
# clones in /Users/Shared; `shots` starts it afresh, waits for the agents to
# come to rest and photographs the terminal client, and the phone when run
# under a simulator lease. Waits for agents, so only its steps are bounded.
# Start or photograph the README's launch scene (marketing/README.md).
scene *ARGS:
    scripts/py -B marketing/scene.py "$@"

# Compose the README's pictures from the scene's shots into images/readme/.
compose *ARGS:
    {{bounded}} 300 uv run --script marketing/compose.py "$@"

# Compose the App Store's screenshots from the scene's phone shots (marketing/README.md).
store *ARGS:
    {{bounded}} 300 uv run --script marketing/store.py "$@"

# Compose the Google Play Store's screenshots, feature graphic and icon from the scene's Android shots.
play-store *ARGS:
    {{bounded}} 300 uv run --script marketing/play_store.py "$@"

# The amux binary's release recipes: `just amux release`, `just amux deploy` (`just --list amux`).
mod amux 'crates/amux/justfile'

# The iPhone app's recipes: `just ios build`, `just ios verify`, ... (`just --list ios`).
mod ios 'apps/apple/justfile'

# The desktop app's recipes: `just desk run`, `just desk unseen` (`just --list desk`).
mod desk 'crates/desk-app/justfile'

# The Android app's recipes: `just android build`, `just android unit`, ... (`just --list android`).
mod android 'apps/android/justfile'

# The browser extension's recipes: `just browser build`, `just browser test`, ... (`just --list browser`).
mod browser 'js/extension/justfile'

# The tree's own amux, at .wt/build/amux, which wt's `amux` wrapper in
# .wt/bin runs (.wt.toml). It is the build the tests start, test features
# and all, so a tree that has run its tests has it already and a change
# compiles each crate once for both; what ships is built by `just release`.
# Build this tree's amux, as the tests build it.
build:
    mkdir -p .wt/build && {{bounded}} 900 {{buck2}} build //crates/amux:amux --target-platforms root//build/platforms:{{host_platform}}-testing-dev --out .wt/build/amux
    {{ if os() == "macos" { "codesign --force --sign - --entitlements " + entitlements + " .wt/build/amux" } else { "" } }}

# What amux on a Mac may do that macOS asks a program's signature about: run
# virtual machines, for sandboxes.
entitlements := "crates/mac-vm/hypervisor.plist"

# Check every workspace library and binary, and build every test.
check:
    {{bounded}} 3600 {{buck2}} build //crates/...

# Which Windows the two recipes below build for: x64, as releases ship and
# CI tests, except on a Windows on Arm machine, whose own tests run natively
# as Arm64 (docs/BUILD.md, "A Windows development machine").
# AMUX_WINDOWS_PLATFORM names either (`windows`, `windows-arm64`) instead.
windows_platform := env("AMUX_WINDOWS_PLATFORM", if os() == "windows" { `scripts/py -c "import platform; print('windows-arm64' if platform.machine().lower() in ('arm64', 'aarch64') else 'windows')"` } else { "windows" })
# This machine's target, as build/platforms names it.
host_platform := if os() == "windows" { windows_platform } else { os() }

# Compile and link every workspace library, binary and test for Windows,
# on a Linux worker with the Windows toolchain (nix/windows.nix), from any
# machine; nothing comes back but the result. The terminal client's targets
# and those of the tools built on it alone are incompatible with Windows,
# and skipped. CI's Windows job runs its
# tests from these builds.
check-windows:
    {{bounded}} 3600 {{buck2}} build //crates/... --target-platforms root//build/platforms:{{windows_platform}}-testing-dev --materializations none

# Type-check every workspace library, binary and test for Windows (`[check]`
# rmeta only, no codegen or linking), on a Linux worker. Runs in `just premerge`
# concurrently with `just test` and `just lint` without a `--materializations
# none` daemon barrier; full Windows linking runs in CI's Windows job
# (`just check-windows`).
check-windows-types *ARGS:
    {{bounded}} 1800 scripts/py build/checks/check_windows.py "$@"

# Compile every Swift module of the iPhone app, its packages' and its test
# bundles', in the configuration CI's iPhone job builds: nothing is linked or
# run, so no simulator boots, and nothing comes back but the result. A change to the Rust, the bridge's header, its
# generated Swift or the protocol that breaks the Swift fails here, on a
# Mac, before it lands. `amux.uniffi_swift_host=true` generates the
# platform-independent UniFFI Swift bindings from `macos-testing-dev` (already
# compiled by `just test`) so iOS simulator Swift compilation doesn't rebuild
# the entire Rust graph a second time for `ios-sim`. Linking, bundling,
# assets, strings and Info.plist are left to CI's iPhone job: they break from
# changes under apps/apple, which that job already runs for. Off a Mac the
# Apple targets don't configure. `just premerge` runs it on a Mac.
apple-build:
    modules=$({{buck2}} uquery "kind(_swift_library, //apps/apple/...)") && {{bounded}} 3600 {{buck2}} build --materializations none -c amux.uniffi_swift_host=true --target-platforms root//build/platforms:ios-sim-shipping-dev $modules

# The workspace's tests for Windows, as CI's Windows job runs them after
# `just check-windows` (docs/CI.md, "The Windows job"): only a Windows
# worker runs them, which CI's Windows job has, and so does a Windows
# development machine. Left out, as before Buck2: the protocol models (the
# nightly's), the simulated stories, the linux-only tests and the live lanes.
# Run the workspace's tests for Windows on a Windows worker.
test-windows *ARGS:
    if [ "${1-}" = -- ]; then shift; fi; prev=""; has_target=0; unsharded="--exclude unsharded"; for a in "$@"; do case "$prev" in --target-platforms|--exclude|--include|-c|--config|--config-file|--flagfile|--isolation-dir) prev=""; continue ;; esac; prev="$a"; case "$a" in -*) ;; *:*) has_target=1; case "$a" in *:?*) unsharded="" ;; esac ;; //*) has_target=1 ;; esac; done; if [ "$has_target" -eq 0 ]; then set -- //crates/... "$@"; fi; {{bounded}} 3600 {{buck2}} test "$@" --target-platforms root//build/platforms:{{windows_platform}}-testing-dev --exclude live --exclude nightly --exclude linux-only --exclude journey $unsharded --skip-incompatible-targets -- --timeout 3600

# Every test runs in a process of its own (build/test-runner.py), and a
# passing result is cached in forge, so only tests whose inputs changed
# run. Target patterns narrow the run (`just test //crates/node:`, `just test
# //: //js:` for the repository's and the JavaScript's checks, which read
# what build/checks/inputs.py writes first); the live provider lanes are left
# out (`just live`), and so are the `nightly` tests, the protocol models,
# which the nightly workflow runs (`just models-nightly`), and the `release`
# tests, which read a built release (`just android scope-audit`), unless a
# target names them. With no Linux worker in reach, the `linux-only` tests are
# skipped, and the run ends by naming them. The Android app's tests are among
# them (every Android target is linux-only). A target this machine can't run
# is skipped even when named (the terminal journeys on Windows).
# Run the workspace's and the Android app's tests through Buck2.
test *ARGS:
    if [ "${1-}" = -- ]; then shift; fi; prev=""; has_target=0; unsharded="--exclude unsharded"; for a in "$@"; do case "$prev" in --target-platforms|--exclude|--include|-c|--config|--config-file|--flagfile|--isolation-dir) prev=""; continue ;; esac; prev="$a"; case "$a" in -*) ;; *:*) has_target=1; case "$a" in *:?*) unsharded="" ;; esac ;; //*) has_target=1 ;; esac; done; if [ "$has_target" -eq 0 ]; then set -- //crates/... //apps/android/... "$@"; fi; scripts/py build/checks/inputs.py "$@"; status=0; scripts/py -B scripts/flake_log.py run --source test -- {{bounded}} 3600 {{buck2}} test "$@" --exclude live --exclude nightly --exclude release $unsharded --skip-incompatible-targets -- --timeout 3600 || status=$?; scripts/py scripts/buck-config.py skipped "$@"; exit $status

# The repository's checks (the root BUCK file, and the apps' script tests and
# lints beside their scripts) and the JavaScript's (js/BUCK) as Buck2 tests,
# each over exactly the files it reads, so only those whose files changed
# run; `just premerge` runs them with every other test. The recipes of the
# same names (`just docs-check`, `just deny`) run each one's test.
# Run the repository's and the JavaScript's checks through Buck2.
checks:
    "{{just_executable()}}" test //: //js: //apps/apple/Tools: //apps/android/tools:

# Fast inner-loop verification: Buck2 unit tests + Clippy only for changed crates (and script tests for changed `scripts/`; pass `--integration` for integration suites).
fast *ARGS:
    {{bounded}} 1200 scripts/py -B scripts/fast.py "$@"

# Type-check crates and their test code without linking or running them: the crates named, or those changed against origin/main.
typecheck *CRATES:
    {{bounded}} 1200 scripts/py -B scripts/fast.py --typecheck root//build/platforms:{{host_platform}}-testing-dev "$@"

# Run tests for one named workspace crate.
test-crate CRATE:
    {{bounded}} 3600 {{buck2}} test //crates/{{CRATE}}: --exclude live -- --timeout 3600

# `just goldens` re-records the goldens of the interpreters, the terminal
# client and the views; target names narrow it (`just goldens
# //crates/app-core:integration`). The tests run here, in the checkout, so what
# they write lands in it; review the diff before committing it.
# Re-record the goldens.
goldens *ARGS:
    {{bounded}} 1800 scripts/py build/goldens.py "$@"

# `just flaky [--load] [--ignored] [--probe] TARGET TEST [COUNT]` runs the
# tests of TARGET (`//crates/node:integration`) whose names contain TEST COUNT
# times (default 50), one round after another, and stops at the first failure
# (unless `--probe` is set); `--load` runs background-priority busy loops on
# half the host's cores (override with `AMUX_FLAKY_LOAD_CORES`) and `--ignored`
# also selects `#[ignore]` tests (such as quarantined tests).
# Make a test that fails now and then fail on demand.
flaky *ARGS:
    {{bounded}} 7200 scripts/flaky.sh "$@"

# Summarize locally recorded FLAKY SIGNAL events across worktrees on this
# machine (`~/Library/Logs/amux/flakes.jsonl` on macOS).
flakes *ARGS:
    scripts/py -B scripts/flake_log.py report "$@"

# Verify whether a failing test reproduces on `origin/main` in a clean detached
# worktree (reusing the build cache). Exits 0 and prints a ready-to-paste
# `// quarantine:` stub if it fails on `origin/main`, or exits 1 if it passes
# every round (meaning it is a regression on the current branch).
# Verify whether a test flakes on origin/main.
flake-verify *ARGS:
    {{bounded}} 7200 scripts/py -B scripts/quarantine.py verify "$@"

# Manage quarantined flaky tests across Rust, journeys, Apple, Android and JS:
# `list`, `run [FILTER]`, `probe [--rounds N]`, `check`, `diff-check`.
# Inspect, run or probe quarantined flaky tests.
quarantine *ARGS:
    {{bounded}} 7200 scripts/py -B scripts/quarantine.py "$@"

# Validate every quarantine metadata block and ban unclassified ignores/skips.
quarantine-check:
    "{{just_executable()}}" test //:quarantine-check

# Refuse to start a test recipe without the pinned cargo-nextest.
[private]
nextest:
    @cargo nextest --version >/dev/null 2>&1 || { echo "cargo-nextest is not installed: brew install cargo-nextest, or cargo install --locked cargo-nextest@0.9.150 (.config/nextest.toml requires it)" >&2; exit 1; }

# Cross-compile every store test target and run it on the leased, booted iOS
# simulator, after proving the store's integration binary carries SQLite itself.
test-store-ios:
    scripts/with iphone -- {{bounded}} 2300 scripts/py -B apps/apple/Tools/ios-store-test.py

# Exercise TUI behavior.
test-tui:
    {{bounded}} 1200 {{buck2}} test //crates/tui: -- --timeout 1200

# Lint every workspace target with warnings denied: clippy over each of the
# workspace's own libraries, binaries and tests (build/checks/clippy.py),
# the live tests and perf binaries among them. Arguments go to `buck2 build`:
# `just lint --target-platforms root//build/platforms:linux-testing-dev`
# lints Linux's build from Windows, as `just premerge` does there.
lint *ARGS:
    {{bounded}} 3600 scripts/py build/checks/clippy.py "$@"

# Fail when build/crates.bzl, where Buck2 reads each crate's version and
# dependencies, is not what the Cargo.toml files say, or a Cargo target
# has no Buck2 target (build/checks/parity.py).
parity:
    {{bounded}} 300 scripts/py build/checks/parity.py

# Fail when a test-only crate or a test feature reaches the desktop binary
# or a phone bridge as they ship (build/checks/shipping.py).
shipping-check:
    {{bounded}} 600 scripts/py build/checks/shipping.py

# Type-check the desktop shipping binaries in the non-testing configuration
# (`<host>-shipping-dev`, rmeta only — no codegen or linking), so shipping-only
# `#[cfg(not(feature = "testing"))]` compile errors are caught in premerge
# without compiling the full workspace twice. The desktop app is skipped where
# it is not offered.
shipping-build:
    {{bounded}} 1200 {{buck2}} build --skip-incompatible-targets --target-platforms root//build/platforms:{{host_platform}}-shipping-dev '//crates/amux:amux[check]' '//crates/launch:amux-launch[check]' '//crates/desk-app:desk-app-bin[check]'

# Type-check the Windows desktop shipping binaries on a Linux worker (rmeta
# only), so Windows-only `#[cfg(not(feature = "testing"))]` compile errors are
# caught in premerge before landing.
shipping-build-windows:
    {{bounded}} 1200 {{buck2}} build --target-platforms root//build/platforms:{{windows_platform}}-shipping-dev '//crates/amux:amux[check]' '//crates/launch:amux-launch[check]' '//crates/desk-app:desk-app-bin[check]'

# After a dependency or a crate's version changes in a Cargo.toml:
# regenerate third-party/rust/BUCK from the manifests and Cargo.lock with
# reindeer, and build/crates.bzl, the workspace's own crates' versions and
# dependencies, from the manifests; then check both.
buckify:
    {{bounded}} 600 sh -c '"$(scripts/py scripts/buck-tools.py path reindeer)" buckify'
    {{bounded}} 300 scripts/py build/checks/parity.py --write
    "{{just_executable()}}" parity

# Format all Rust sources with the pinned nightly toolchain.
fmt:
    {{bounded}} 600 {{nightly_cargo}} fmt --all

# A Buck2 check (`//:fmt-check`), on a Linux worker with the Linux
# toolchain's dated nightly, over every member's Rust files.
# Check Rust formatting with the pinned nightly toolchain.
fmt-check:
    "{{just_executable()}}" test //:fmt-check

# The apps' icons (docs/ICONS.md): `just icons` writes the Swift, Kotlin and Rust
# they draw from, `just icons sheet --png` draws every one to
# target/icons/ to look at, `just icons borrow NAME` copies a Lucide icon in.
icons *ARGS:
    {{bounded}} 300 python3 apps/icons/icons.py "$@"

# Regenerate the committed protobuf bindings.
protobuf:
    out=$({{bounded}} 600 scripts/built //crates/wire:protobuf) && rm -rf crates/wire/src/generated && cp -R "$out" crates/wire/src/generated && chmod -R u+w crates/wire/src/generated

# Check that committed protobuf bindings match their sources.
codegen-check:
    "{{just_executable()}}" test //:codegen-check

# Lint amux.v1, and check it still reads what the latest release wrote; with
# a ref, check against that ref instead. Needs buf (docs/BUILD.md).
proto-compat *ARGS:
    {{bounded}} 120 scripts/proto-compat.sh "$@"

# Check the store only grew since the latest release; with a ref, since that
# ref instead.
store-check *ARGS:
    {{bounded}} 60 scripts/py scripts/store-check.py "$@"

# Write the profile the upgrade test opens, as this commit's build leaves it,
# under crates/node/tests/fixtures/upgrade/<VERSION>/. Run once at the tag of
# a release that changed what a profile holds on disk, and commit the result.
upgrade-fixture VERSION: nextest
    AMUX_UPGRADE_VERSION="{{VERSION}}" {{bounded}} 600 cargo nextest run --locked -p node --run-ignored only -E 'test(write_this_releases_profile)'

# Install the pre-push credential scan (scripts/hooks/pre-push) for every worktree.
hooks:
    scripts/hooks/install

# The bridge's Rust (app-bridge and every crate it is built from: node,
# client, ui-state, ui-format, app-core, app-phone, app-driver, app-values,
# app-embedded), type-checked for an iPhone and for the simulator through Buck2: a `[check]` of a crate
# checks each crate beneath it as it goes. Nothing is fetched back. `just
# ios verify` runs it.
# Check the provider-free graph for iOS.
mobile-check:
    {{bounded}} 1200 {{buck2}} build --materializations none --target-platforms root//build/platforms:ios-shipping-dev '//crates/app-bridge:app-bridge[check]'
    {{bounded}} 1200 {{buck2}} build --materializations none --target-platforms root//build/platforms:ios-sim-shipping-dev '//crates/app-bridge:app-bridge[check]'

# Build the product with the full-debug profile.
full-debug:
    {{bounded}} 900 cargo build --locked -p amux --bins --profile full-debug

# Render or inspect deterministic TUI evidence.
shot *ARGS:
    if [ "${1-}" = -- ]; then shift; fi; {{bounded}} 600 {{buck2}} run //crates/shot:amux-shot -- "$@"

# Draw a screen of the desktop app to target/look/ without a window, and say
# what is on it (docs/DESKTOP_UI.md): `just look chat.conversation --dark`,
# `--at 400,20` for what is there and the line that made it, `--play
# "press Show tools; wait 300"` for every frame, `--list` for the stories.
look *ARGS:
    {{bounded}} 900 {{buck2}} run //crates/look:look -- "$@"

# Replay a report (its id, its prefix in the reports bucket, its file or its
# folder), an installation folder, or a relay's or the supervisor's report
# through every stage it carries, keeping it under target/repro/ (docs/DEBUGGING.md).
repro WHAT *ARGS:
    repro=$(scripts/built //crates/replay-support:repro) && cd "{{invocation_directory()}}" && "{{justfile_directory()}}/{{bounded}}" 900 "$repro" "$@"

# Print a crash report (its id, its prefix in the reports bucket or its
# folder) by function and line, with the symbols its release published
# (docs/DEBUGGING.md).
crash WHAT *ARGS:
    crash=$(scripts/built //crates/replay-support:crash) && cd "{{invocation_directory()}}" && "{{justfile_directory()}}/{{bounded}}" 900 "$crash" "$@"

# Interactive, so only the build and a capture are bounded; `just storybook
# capture --out DIR` draws every story to text and PNG (docs/TERMINAL.md).
# Step through the terminal client's named screens, rebuilding on save.
storybook *ARGS:
    #!/usr/bin/env sh
    set -eu
    storybook=$({{bounded}} 900 scripts/built //crates/shot:amux-storybook)
    case "${1-}" in
    capture) exec {{bounded}} 600 "$storybook" "$@" ;;
    *) exec "$storybook" --watch "$@" ;;
    esac

# Run one declared journey through its real client. System journeys are the
# built binaries on the fakes, printing their transcripts. `just journey
# terminal all` runs every terminal story, keeps going after a failure,
# prints one line per story to target/journeys/summary.txt and fails if any
# story did.
journey CLIENT NAME *ARGS:
    #!/usr/bin/env sh
    set -eu
    if [ "${3-}" = -- ]; then shift 3; else shift 2; fi
    case "{{CLIENT}}" in
    terminal)
        TESTNET_BINARIES=$({{bounded}} 900 scripts/built //crates/provider-fakes:binaries)
        testnet=$({{bounded}} 900 scripts/built //crates/testnet:testnet-bin)
        export TESTNET_BINARIES
        if [ "{{NAME}}" = all ]; then
            {{bounded}} 3000 "$testnet" journey terminal all
        else
            {{bounded}} 600 "$testnet" journey terminal "{{NAME}}"
        fi
        ;;
    system)
        # --keep leaves the install running for other clients to open.
        if [ "${1-}" = --keep ]; then export AMUX_JOURNEY_KEEP=1; fi
        AMUX_TEST_LOCAL=1 {{bounded}} 1500 {{buck2}} run //crates/amux:integration -- --exact "system_journeys::$(echo "{{NAME}}" | tr - _)"
        ;;
    *)
        echo "no {{CLIENT}} journeys: terminal or system" >&2
        exit 2
        ;;
    esac

# The world comes up in ~/.local/state/amux-env/<tree>/NAME with the
# clients its file declares and is held, with the simulator when it has a
# phone, until Ctrl-C; drive it from that folder with `testnet ctl`.
# Interactive, so only its steps are bounded.
# Start a named world of real agents from environments/NAME.json (docs/TESTNET.md).
env NAME:
    scripts/py -B scripts/env.py {{NAME}}

# Fuzz the code that reads bytes amux did not write (the Claude and Codex
# decoders, the journal's frames and reader, redaction) for 30 seconds a
# target on the pinned nightly, seeded from the recorded fixtures; fails on a
# crash and prints the command that replays it. `--seconds N` and target
# names (`just fuzz-smoke journal_reader`) change the run. Needs cargo-fuzz.
fuzz-smoke *ARGS:
    {{bounded}} 1500 scripts/py scripts/fuzz-smoke.py --cargo "{{nightly_cargo}}" "$@"

# Run the tests that reach unsafe code and C under the pinned nightly's
# AddressSanitizer (`just sanitize address`) or ThreadSanitizer (`just
# sanitize thread`, Linux only), with the standard library rebuilt under it;
# crate names after the kind narrow the run. scripts/sanitize.py says which
# suites run and what goes unchecked. Needs the nightly's rust-src component.
# The nightly workflow runs both.
sanitize KIND *CRATES: nextest
    {{bounded}} 2400 scripts/py scripts/sanitize.py --cargo "{{nightly_cargo}}" "$@"

# That no core links tokio is the dependency policy's (`just dependency-policy`).
# Fail when any state-machine core's source contains a lock, a spawned task, an async fn or an await.
cores-check:
    "{{just_executable()}}" test //:cores-check

# A desktop-platform conditional (`cfg(unix)`, `cfg(windows)`, a desktop
# `target_os`, `std::os::unix`, `libc::`, ...) belongs in the homes named for
# platform code and nowhere else, no test is ignored on Windows, and a test
# gated off Windows names a feature Windows leaves out or what only one OS
# has (docs/TESTING.md, "Holding a test back on Windows"). With no options
# it is the Buck2 check `//:platform-check`; with any it runs the script
# here: `--list` prints every conditional counted.
# Fail on desktop-platform code outside its homes.
platform-check *ARGS:
    if [ $# -eq 0 ]; then "{{just_executable()}}" test //:platform-check; else {{bounded}} 120 {{buck2}} run //crates/xtask:xtask -- platform-check "$@"; fi

# Enforce production and test-infrastructure dependency boundaries.
dependency-policy:
    "{{just_executable()}}" test //:dependency-policy

# Check every dependency against deny.toml with cargo-deny: no open security
# advisory or yanked release, only the licences it lists, and only crates.io
# and the rustls patch as sources. A Buck2 check (`//:deny`) on a
# Linux worker, with the Linux toolchain's cargo-deny, over Cargo's graph
# and crates.io's index as the day's fetch of the registry has them
# (//:cargo-registry) and the snapshot of the advisory database that
# build/checks/inputs.py takes at most once a day.
deny:
    "{{just_executable()}}" test //:deny

# Fail on any dependency no crate's code uses, so unused ones do not pile up
# again. A crate lists what the code cannot show it needs under
# `[package.metadata.cargo-shear]`. A Buck2 check (`//:shear`), with the
# Linux toolchain's cargo-shear over the fetched registry.
shear:
    "{{just_executable()}}" test //:shear

# The unit tests of the repository's own scripts, as Buck2 checks, one per
# test file (the root BUCK). The phone's scripts have theirs in `just ios
# script-tests` and `just android script-tests`.
script-tests:
    "{{just_executable()}}" test //: --include script-tests

# Check the protocol models: each model's tests at its CI bounds and at its
# nightly bounds (the ignored ones), one after another, every core each.
# Model names, the modules of the models' integration tests (`just
# models-nightly family`), narrow it to those models. The bound leaves the
# nightly job, one model each on a four-core runner, a quarter of an hour of
# its six for the build.
models-nightly *MODELS: nextest
    if [ "${1-}" = -- ]; then shift; fi; models='[a-z_]+'; [ $# -eq 0 ] || models=$(echo "$*" | tr ' ' '|'); {{bounded}} 20700 cargo nextest run --locked --cargo-profile models -p models --profile nightly --run-ignored all --no-capture -E "binary_id(models::integration) & test(/^($models)::/)"

# Walk the testnet's simulated stories by seed: the simnet crate's tests,
# under TESTNET_MODE=simulated, a few seeds per story. `--seed N` reruns one seed (a failure prints its command), `--seeds N`
# walks N, and names after them narrow the run to matching stories.
sim *ARGS: nextest
    if [ "${1-}" = -- ]; then shift; fi; {{bounded}} 1200 scripts/py scripts/sim.py "$@"

# Run every workspace test under cargo-llvm-cov and write line coverage per
# crate, with the commit it measured, to target/coverage/coverage.md. Needs
# `cargo install --locked cargo-llvm-cov@0.9.0` and the llvm-tools-preview
# rustup component.
coverage: nextest
    {{bounded}} 3600 scripts/py scripts/coverage.py

# Fail when a docs link or image does not resolve, a figure is unreferenced
# or not standalone, or docs/README.md does not list every page once.
docs-check:
    "{{just_executable()}}" test //:docs-check

# Fail if an interpreter or the agent's provider handshake builds or reads
# provider JSON by hand instead of through the protocol crates.
typed-provider-check:
    "{{just_executable()}}" test //:typed-provider-check

# Fail if a client crate decides something by an agent's kind or a
# provider's name outside the places its list allows.
client-kind-check:
    "{{just_executable()}}" test //:client-kind-check

# Refuse fixture-regeneration flags before any asserted CI check runs.
[private]
no-update-flags:
    scripts/no-update-flags.sh

# The Buck2 tests `just premerge` runs: every crate's tests and the terminal
# journeys, the repository's checks (the scripts' tests and deny among them),
# the browser extension's, the Apple apps' lints and script tests, and the
# Android app's tests, lints and script tests.
premerge_tests := "//crates/... //: //js: //apps/apple/Tools:"
premerge_android := "//apps/android/..."

# The checks a change passes before it reaches main: through Buck2 every
# test and check in `premerge_tests` and `premerge_android` (only those whose
# inputs changed run; the rest come from forge's cache, in this tree or
# any other), and beside them the checks that stay scripts, because they read
# the whole workspace or query the build graph itself (build/checks/premerge.py
# names them and says why), among them the build of every Windows binary on
# a Linux worker (`check-windows`), on Windows clippy over Linux's build too
# (`lint-linux`), and, on a Mac, the compile of every Swift module of the
# Apple apps and their tests (`apple-build`). A failing
# one fails the run and its output is printed at the end. Linking the Apple
# apps, their tests and the tests on macOS and Windows stay with `just ios
# verify` and CI (docs/CI.md, "`just premerge`").
# Run the checks a change passes before it reaches main.
premerge: no-update-flags
    JUST="{{just_executable()}}" scripts/py -B build/checks/premerge.py {{premerge_tests}} {{premerge_android}}

# `just land "What the branch does"` merges this tree's HEAD onto a fresh
# origin/main, runs `just premerge` on the merge and pushes it. With `git
# config amux.landInbox` set it goes through the landing host's queue, one
# landing at a time from every machine; `--local`, or no inbox, lands from
# a worktree of this machine's own. Nothing in this tree is touched
# (scripts/land.py).
# Land this branch on main.
land *ARGS:
    scripts/py -B scripts/land.py "$@"

# Print the whole log of a landing the queue ran, by the id `just land` named.
land-log ID:
    scripts/py -B scripts/land.py --log "{{ID}}"

# Merge a fresh origin/main into this branch; when only the generated
# protobuf bindings conflict, regenerate them (scripts/merge-main.sh).
merge-main:
    scripts/merge-main.sh

# Run the live provider compatibility lane for one kind (claude or
# codex) and scenario (initialize, respond, decide, interrupt,
# resume, plan, questions, usage, catalogue, host_catalogue, permission, mode,
# a corpus scenario for claude, or all), under the
# operator's existing login. The acp kind takes an agent and a scenario
# instead (`just live acp grok cancel`, `just live acp all all`; lists may
# be comma-separated), drives the agent with a scripted ACP client through
# acp-probe, and joins each run to crates/interpret/fixtures/acp/live.
# With no arguments it reports not_run for every kind and starts nothing.
# `just live sandboxes <provider> <file>` checks a provider of sandboxes on
# its owner's account, with the key on the file's line `<provider>: <key>`
# (`fly:` for Sprites); that costs what about eight starts of its machines
# cost. A third word names a file to keep what the provider answered in, and
# `--usage` last asks only what it charged, which starts nothing.
# `just live sandbox-stories` runs a story of sandboxes on real machines
# (docs/SANDBOXES.md).
# Its tests are programs of their own, not libtest's, so each runs here as
# it is, with the operator's HOME, after Buck2 builds it and the binaries
# it starts. On Windows each runs as a Buck2 test instead (never cached),
# in forge's own session, which has the operator's profile and PATH:
# run on the desktop, the daemon and agents it starts would open windows
# there. Either way it is told this checkout (`--checkout`), where it
# keeps its recordings (target/live) and joins ACP's corpus: nothing it
# writes in forge's work folder, on this same machine, comes back,
# and a binary run from buck-out would otherwise keep them beside itself
# there. Its report shows when it ends, or when the test is stopped at its bound
# (inside the recipe's, so what it printed is kept).
live *ARGS:
    set -e; if [ "${1-}" = -- ]; then shift; fi; if [ $# -eq 0 ]; then for kind in claude codex acp sandboxes; do echo "live $kind: not_run (no scenario selected)"; done; exit 0; fi; kind=$1; shift; case "$kind" in claude|codex|acp) ;; sandboxes) exec {{bounded}} 3600 {{buck2}} run //crates/sandbox-fakes:sandboxes_live -- "$@" ;; sandbox-stories) exec {{bounded}} 7200 scripts/py -B scripts/sandbox_stories.py "$@" ;; *) echo "live: unknown kind $kind; known: claude, codex, acp, sandboxes, sandbox-stories" >&2; exit 2 ;; esac; if [ "{{os()}}" = windows ]; then passed=; for arg in "$@"; do passed="$passed --test-arg $arg"; done; {{bounded}} 3600 {{buck2}} test "//crates/qualification:${kind}_live" --target-platforms root//build/platforms:{{windows_platform}}-testing-dev -- --timeout 3300 "--test-arg=--checkout=$(pwd -W)" $passed; else {{bounded}} 3600 {{buck2}} run "//crates/qualification:${kind}_live" -- "--checkout=$(pwd)" "$@"; fi

# Four sandboxes on this Mac, from the published image, each doing at random
# what a person's do for MINUTES: write, fill memory, sleep and wake, be
# copied and deleted. After each wake its files, its database and a running
# counter are checked. It prints its seed, which as SEED has every machine do
# the same again, and leaves nothing behind (docs/MAC_SANDBOXES.md). The
# amux inside is built on the build host, unless `$AMUX_SANDBOX_AMUX` is one.
# Soak the engine that runs sandboxes on a Mac.
[macos]
soak-mac MINUTES="60" SEED="": build
    #!/bin/sh
    set -eu
    mkdir -p .wt/soak
    # The tree may be built again meanwhile, and a machine has to wake in the engine it slept in.
    cp -f .wt/build/amux .wt/soak/amux
    {{bounded}} 900 {{buck2}} build //crates/vmd:vmd-proof --target-platforms root//build/platforms:macos-testing-dev --out .wt/soak/vmd-proof
    inside="${AMUX_SANDBOX_AMUX:-$PWD/.wt/soak/amux-linux-arm64}"
    if [ -z "${AMUX_SANDBOX_AMUX:-}" ]; then
        {{bounded}} 1800 {{buck2}} build '//crates/amux:linux-release[binary]' --target-platforms root//build/platforms:linux-arm64-shipping-release --out "$inside"
    fi
    image="${AMUX_SANDBOX_IMAGE:-$(cat sandbox/mac-image.txt)}"
    machines="$PWD/.wt/soak/machines"
    # An hour more than it soaks for, to download the image in.
    VMD_SOCKET="$machines/service.sock" {{bounded}} $(($1 * 60 + 3600)) caffeinate -i .wt/soak/vmd-proof mac-soak "$machines" "$image" "$PWD/.wt/soak/amux" "$inside" "$1" ${2:+"$2"}

# Waves of Sonnet testers, each on a test network of its own with real
# Claude and Codex agents, keeping evidence of what they find (docs/QA.md).
# By hand only, never in CI: `just qa --testers 2 --phone 1 --waves 1`.
# Run adversarial QA by hand: waves of testers on real agents (docs/QA.md).
qa *ARGS:
    if [ "${1-}" = -- ]; then shift; fi; {{bounded}} 86400 scripts/py -B scripts/qa.py "$@"

# Qualify desktop performance on an enrolled machine. Pass --baseline to
# record the current release medians after every absolute budget passes.
perf *ARGS:
    set -e; if [ "${1-}" = -- ]; then shift; fi; {{bounded}} 2400 cargo build --locked --release -p qualification --bin perf --features perf; {{bounded}} 2400 cargo build --locked --release -p amux -p provider-fakes --bins --features node/testing; {{bounded}} 1800 target/release/perf "$@"

# Records the release flood under an Instruments template on this Mac, for
# reading what the daemon's core thread spends its time on and waits for
# (docs/PERFORMANCE.md): `just perf-profile 'System Trace' 15s` stops the run
# 15 s in (the agents it leaves ignore SIGTERM and are killed), `just perf-profile 'Time
# Profiler'` records it whole. Trace and report land in target/perf-profile/.
perf-profile TEMPLATE LIMIT="300s":
    set -e; {{bounded}} 2400 cargo build --locked --release -p qualification --bin perf --features perf; {{bounded}} 2400 cargo build --locked --release -p amux -p provider-fakes --bins --features node/testing; mkdir -p target/perf-profile; out="target/perf-profile/$(date +%Y%m%d-%H%M%S)"; window=; case "{{TEMPLATE}}" in "System Trace") window="--window 300s" ;; esac; {{bounded}} 1800 xcrun xctrace record --template "{{TEMPLATE}}" $window --no-prompt --time-limit "{{LIMIT}}" --env TESTNET_BINARIES="$PWD/target/release" --target-stdout "$out.log" --output "$out.trace" --launch -- "$PWD/target/release/perf" --only flood || echo "xctrace exited $? (a time limit ends the run this way)"; pkill -9 -f "$PWD/target/release/amux agent" || true; pkill -9 -f "$PWD/target/release/fake-" || true; pkill -9 -f "$PWD/target/release/perf --cluster-warmer" || true; test -d "$out.trace"; echo "$out.trace"

# What the desktop app costs (docs/PERFORMANCE.md, "The desktop app"), its
# windows off every display; writes target/bench/desk.json. `--case NAME` for
# one case, `--hold` to start the app by hand on the same host.
# Measure the desktop app: starting, memory, idling, long chats, large files.
bench-desk *ARGS:
    #!/usr/bin/env sh
    set -eu
    if [ "${1-}" = -- ]; then shift; fi
    release=--target-platforms=root//build/platforms:{{host_platform}}-testing-release
    TESTNET_BINARIES=$({{bounded}} 1800 scripts/built //crates/provider-fakes:binaries "$release")
    testnet=$({{bounded}} 1800 scripts/built //crates/testnet:testnet-bin "$release")
    app=$({{bounded}} 1800 scripts/built //crates/desk-app:desk-unseen "$release")
    export TESTNET_BINARIES
    exec {{bounded}} 7200 "$testnet" journey bench-desk "$app" "$@"

# The same benchmarks on the iPhone app, the optimised Measured build on the
# leased golden simulator, or with `--device` on the iPhone plugged into this
# Mac, signed as `just ios perf --device` is; writes target/bench/phone.json.
# Measure how chats feel in the iPhone app.
bench-phone *ARGS:
    #!/usr/bin/env sh
    set -eu
    if [ "${1-}" = -- ]; then shift; fi
    release=--target-platforms=root//build/platforms:{{host_platform}}-testing-release
    TESTNET_BINARIES=$({{bounded}} 1800 scripts/built //crates/provider-fakes:binaries "$release")
    testnet=$({{bounded}} 1800 scripts/built //crates/testnet:testnet-bin "$release")
    export TESTNET_BINARIES
    device=; for argument in "$@"; do [ "$argument" = --device ] && device=--device; done
    {{bounded}} 3600 scripts/py -B apps/apple/Tools/ios-build.py --configuration measured $device
    if [ -n "$device" ]; then exec {{bounded}} 7200 "$testnet" journey bench-phone "$@"; fi
    exec scripts/with iphone -- {{bounded}} 7200 "$testnet" journey bench-phone "$@"

# Records the loopback scaling curve of the production relay at 10, 100 and
# 1,000 connections (aggregate throughput, stream-open latency p50 and p99);
# --baseline records, --compare judges within noise (docs/PERFORMANCE.md).
relay-curve *ARGS:
    set -e; if [ "${1-}" = -- ]; then shift; fi; {{bounded}} 2400 cargo build --locked --release -p qualification --bin relay-curve --features perf; {{bounded}} 1200 target/release/relay-curve "$@"

# Loads a relay in a process of its own on this Linux machine, over loopback or
# an emulated line, and says what it cost (docs/PERFORMANCE.md, "The relay
# under load"); arguments are scripts/relay_load.py's without the binary.
relay-load *ARGS:
    #!/usr/bin/env sh
    set -eu
    if [ "${1-}" = -- ]; then shift; fi
    load=$({{bounded}} 3600 scripts/built //crates/qualification:relay-load --target-platforms=root//build/platforms:{{host_platform}}-testing-release)
    exec {{bounded}} 1200 scripts/py -B scripts/relay_load.py --binary "$load" "$@"

# The chat benchmarks (docs/PERFORMANCE.md, "The chat benchmarks"): the same
# seeded chats played into each client and measured through it, three runs
# by default, medians to target/bench/<client>.json with a table. By hand
# only, never in premerge or CI: the numbers are this machine's.
# Benchmark the terminal client's chat: open, switch, scroll, unfold, stream.
bench-tui *ARGS:
    #!/usr/bin/env sh
    set -eu
    if [ "${1-}" = -- ]; then shift; fi
    release=--target-platforms=root//build/platforms:{{host_platform}}-testing-release
    TESTNET_BINARIES=$({{bounded}} 3600 scripts/built //crates/provider-fakes:binaries "$release")
    CHAT_BENCH_TESTNET=$({{bounded}} 3600 scripts/built //crates/testnet:testnet-bin "$release")
    bench=$({{bounded}} 3600 scripts/built //crates/chat-bench:chat-bench "$release")
    export TESTNET_BINARIES CHAT_BENCH_TESTNET
    exec {{bounded}} 3600 "$bench" tui "$@"

# Benchmark the terminal client's review: a large diff at full size, drawn, walked, scrolled and moused over.
bench-review *ARGS:
    #!/usr/bin/env sh
    set -eu
    if [ "${1-}" = -- ]; then shift; fi
    release=--target-platforms=root//build/platforms:{{host_platform}}-testing-release
    shot=$({{bounded}} 3600 scripts/built //crates/shot:amux-shot "$release")
    exec {{bounded}} 1200 "$shot" bench-review "$@"

# Benchmark the daemon's wire: bytes to open a chat here and on a copy, and a copy's catch-up.
bench-wire *ARGS:
    #!/usr/bin/env sh
    set -eu
    if [ "${1-}" = -- ]; then shift; fi
    release=--target-platforms=root//build/platforms:{{host_platform}}-testing-release
    TESTNET_BINARIES=$({{bounded}} 3600 scripts/built //crates/provider-fakes:binaries "$release")
    CHAT_BENCH_TESTNET=$({{bounded}} 3600 scripts/built //crates/testnet:testnet-bin "$release")
    bench=$({{bounded}} 3600 scripts/built //crates/chat-bench:chat-bench "$release")
    export TESTNET_BINARIES CHAT_BENCH_TESTNET
    exec {{bounded}} 3600 "$bench" wire "$@"

# Benchmark the apps' core: what the main thread waits for it, typing while a long chat streams.
bench-core *ARGS:
    #!/usr/bin/env sh
    set -eu
    if [ "${1-}" = -- ]; then shift; fi
    release=--target-platforms=root//build/platforms:{{host_platform}}-testing-release
    TESTNET_BINARIES=$({{bounded}} 3600 scripts/built //crates/provider-fakes:binaries "$release")
    CHAT_BENCH_TESTNET=$({{bounded}} 3600 scripts/built //crates/testnet:testnet-bin "$release")
    bench=$({{bounded}} 3600 scripts/built //crates/chat-bench:chat-bench "$release")
    export TESTNET_BINARIES CHAT_BENCH_TESTNET
    exec {{bounded}} 3600 "$bench" core "$@"

# Benchmark the Android app's chat on the pinned emulator, as `bench-tui` does the terminal's.
bench-android *ARGS:
    #!/usr/bin/env sh
    set -eu
    if [ "${1-}" = -- ]; then shift; fi
    release=--target-platforms=root//build/platforms:{{host_platform}}-testing-release
    AMUX_ANDROID_APK=$({{bounded}} 3000 scripts/built //apps/android/app:measured)
    TESTNET_BINARIES=$({{bounded}} 3600 scripts/built //crates/provider-fakes:binaries "$release")
    testnet=$({{bounded}} 3600 scripts/built //crates/testnet:testnet-bin "$release")
    export AMUX_ANDROID_APK TESTNET_BINARIES
    exec {{bounded}} 3600 "$testnet" journey android-bench "$@"

# Write the benchmark chats as JSON, to read what the benchmarks play.
bench-chats OUT="target/bench/chats":
    bench=$({{bounded}} 1800 scripts/built //crates/chat-bench:chat-bench) && {{bounded}} 600 "$bench" fixture --out "{{OUT}}"

# Run every chat benchmark this machine can: the terminal's and the wire's,
# Android's where its emulator is set up, and on a Mac the desktop app's
# and the iPhone app's.
# Run every chat benchmark this machine can.
bench:
    #!/usr/bin/env sh
    set -eu
    just bench-tui
    just bench-wire
    if command -v emulator >/dev/null 2>&1 && emulator -list-avds 2>/dev/null | grep -qx amux-android-1; then
        just bench-android
    else
        echo "bench-android: skipped, no amux-android-1 emulator here (just android emulator makes it)"
    fi
    if [ "$(uname)" = Darwin ]; then
        just bench-desk
        just bench-phone
    else
        echo "bench-desk, bench-phone: skipped, they run on a Mac"
    fi
