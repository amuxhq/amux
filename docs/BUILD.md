# Building amux

*For developers building amux from source: the toolchain, the build system and its cache, the build profiles, the task recipes and the generated code that is committed.*

## Toolchains

[`rust-toolchain.toml`](../rust-toolchain.toml) pins Rust 1.98.0 with the
`minimal` profile, the components repository tasks use (`clippy`,
`llvm-tools`, `rust-src`, `rustfmt`) and the cross-compilation targets:

| Target | Used for |
| --- | --- |
| `aarch64-apple-ios`, `aarch64-apple-ios-sim`, `x86_64-apple-ios` | The iPhone app's Rust bridge and `just mobile-check` |
| `aarch64-linux-android`, `x86_64-linux-android` | The Android app's Rust bridge and `just android check` |
| `x86_64-pc-windows-msvc` | The Windows release build and the Windows builds on a Linux worker ([Windows builds](#windows-builds)) |
| `x86_64-unknown-linux-gnu` | The Linux release build |

Formatting uses `nightly-2026-08-30` explicitly (`just fmt`, `just
fmt-check`), so a stable-toolchain update cannot rewrite the tree
unexpectedly. Install that nightly with `rustfmt` once, or use the Nix dev
shell below, which has it.

Other tools a full checkout uses:

- [`just`](https://github.com/casey/just) runs every task.
- Python 3.11 or newer runs the repository scripts. `scripts/py` finds one
  even when `python3` on the PATH is the macOS system 3.9.
- On a Mac, [Watchman](https://facebook.github.io/watchman/) tells Buck2's
  daemon which files changed (`brew install watchman`; [How Buck2 sees
  edits](#how-buck2-sees-edits)).
- Buck2 builds the Apple apps with Xcode's compilers and SDKs (see [the iPhone app](IOS.md#builds)).
- Buck2 builds the Android app on a Linux worker with its own SDK, NDK and JDK (see [the Android app](ANDROID.md), `just --list android`); a Mac needs the Android SDK's emulator and platform tools only to run what the build host built.
- `tmux` drives the terminal journeys.
- Node 24 or newer, with npm, builds the browser extension under `js/`
  (`just browser build`). Biome formats and lints it (`just browser fmt`),
  and `js/.npmrc` stops packages' install scripts from running. Its checks
  and tests (`just browser test`) bring their own Node, and their Chromium
  comes with the Linux toolchain.
- [`gitleaks`](https://github.com/gitleaks/gitleaks) scans what a push
  would publish for credentials. `just hooks` installs that scan as the
  pre-push hook, for every worktree at once; it reads `.gitleaks.toml`, and
  `.gitleaksignore` lists the test keys committed on purpose. The repository
  is public, so the scan runs before a push rather than in CI, which would
  only see a leak after it was published.

### The Nix dev shell

On a machine with [Nix](https://nixos.org/download/) and flakes enabled,
`nix develop` at the root opens a shell with everything above except Xcode and
the Android SDK:
the toolchain `rust-toolchain.toml` pins, the formatting nightly, `just`,
`tmux`, Python, `git`, `gitleaks`, JDK 21 and `cargo-ndk`, the dependency checkers `just deny` and
`just shear` run, the pinned `buck2`, `reindeer` and `nativelink`
(`build/tools.json`) and, on Linux, a C compiler. `nix develop -c just test`
runs one recipe in it; on Linux, where there is no rustup, that is how
Buck2 finds the pinned Rust. [`nix/toolchain.nix`](../nix/toolchain.nix) is the
list, and `flake.lock` pins every tool in it, so two machines on the same
revision get the same tools. `nix profile install .#toolchain` installs the
same list onto the PATH of every shell, for a machine that should always have
it. `nix develop .#ci` is a far smaller shell, Python, `just`, `git` and
`zstd`, for a machine that only drives Buck2 while a Linux worker runs its
actions, as CI's Linux gate does: `scripts/buck2` fetches the pinned
`buck2` there.

The shell has no rustup, so it provides the nightly's cargo as
`cargo-nightly`, which `just fmt` and `just sanitize` use
whenever it is on the PATH, and `//:fmt-check` runs on the Linux worker. Its date in `nix/toolchain.nix` has to move with the justfile's.

The workspace has one lockfile. Build and verification recipes pass
`--locked`, and protobuf output is committed, so the same revision selects
the same Rust dependencies and wire code on every machine. Protobuf
generation uses a vendored `protoc`, so none needs installing.

`just proto-compat` needs [buf](https://buf.build/docs/cli/installation/),
which `nix/toolchain.nix` provides; outside Nix, `brew install
bufbuild/buf/buf`. Its Buck2 test, `//:proto-compat`, brings its own.

## Buck2 and Cargo

[Buck2](https://buck2.build) builds and tests the workspace for nearly
every `just` recipe a person or agent types. Cargo still builds the same
crates from the same `Cargo.toml` files for rust-analyzer and for the
recipes listed below, each kept on Cargo on purpose. The Apple apps build
with Buck2 ([the iPhone app](IOS.md#builds)), and so do the command-line
release binaries ([Release](RELEASE.md)). CI's Linux gate and Windows job
run through Buck2 on the build host ([CI](CI.md#the-linux-gate)).

| Recipe | Why it builds with Cargo |
| --- | --- |
| `just sanitize`, `just fuzz-smoke` | Each rebuilds the standard library under its sanitizer or the fuzzer's instrumentation on the pinned nightly; Buck2's Rust rules link the toolchain's prebuilt one |
| `just models-nightly` | The models' nightly bounds run for hours on a hosted runner with no build host, under nextest's `nightly` profile; under Buck2 they would need the build host and outlast its test runner's bound |
| `just sim` | A walk of many seeds runs each story for minutes inside one test, under nextest's `seeds` profile; Buck2's test runner ends a test after three |
| `just coverage` | Cargo's coverage tool instruments every crate and gathers the profiles every test process writes, which needs one build tree on this machine |
| `just upgrade-fixture` | Runs one ignored test once, at a release's tag, to write its fixture into the checkout, where no Buck2 test's sandbox reaches |
| `just full-debug` | A debugger reads the binary's debug information from Cargo's `target/` (a dSYM on Apple targets); a Buck2 build made on a worker leaves its objects in the cache, not on this machine |
| `just perf`, `just perf-profile`, `just relay-curve` | The desktop baselines in `perf/baselines` were measured on Cargo's release build, and Instruments reads its symbols from `target/release`; building them another way moves the numbers, so it waits for a new baseline |
| `just ios tools`, `just test-store-ios`, `just env`, `just qa` | testnet and the binaries its nets start are built into `target/debug`, where testnet's phone driver and the scripts behind `env` and `qa` look for them; `test-store-ios` cross-compiles the store's test binaries for the simulator and runs them on the leased device, which no NativeLink worker has |
| `just amux release`, `just amux deploy`, `just amux release-key`, `just amux pull-nightly` | They run xtask, the release tool, with `cargo run`. A Buck2 build of a tool is a testing build by default, with the test features on, and xtask links the `release` crate, whose `test-key` feature makes a binary trust a test key a release tool must never carry; Cargo builds it with none |

`just fmt` runs rustfmt over the checkout in place, which builds nothing.

A crate's version and dependencies are written once, in its `Cargo.toml`,
and Buck2 reads them from there:

- `just buckify` writes them to
  [`build/crates.bzl`](../build/crates.bzl), and a crate's `BUCK` file,
  beside its `Cargo.toml`, declares its library, binaries and tests with
  the macros in [`build/rust.bzl`](../build/rust.bzl), whose `cargo_deps()`
  is the manifest's `[dependencies]`: a platform-specific one for the
  platforms that meet its condition, an optional one for the features that
  turn it on. So a new dependency is a line in the `Cargo.toml` and `just
  buckify`; `just parity`, which `just premerge` runs, fails when the
  generated file is behind a manifest or a Cargo target has no Buck2
  target, and when `third-party/rust/BUCK`, which `just buckify` writes
  from the lockfile with reindeer, fetches a crate version, a checksum or
  a git revision `Cargo.lock` does not pin
  ([`scripts/third_party_lock.py`](../scripts/third_party_lock.py)): Cargo
  builds from the lockfile, so without it a dependency moved there alone
  would leave every Buck2-built binary on the old one. Two things a `BUCK` file says more finely than Cargo
  can, because a test's declared inputs decide when it is built and run
  again. Each test binary lists only the `[dev-dependencies]` it uses, so
  a crate only the integration tests take doesn't rebuild the unit tests
  (a `BUCK` file that names a crate its manifest lacks fails to load). And a test
  that starts built binaries names the smallest directory of them it
  needs: all of them (`binaries = True`), the fake providers alone
  (`"fakes"`), or those and the agent's stand-in for amux (`"agent"`), so
  a test that starts no amux isn't run again when amux changes.
- [`third-party/rust/BUCK`](../third-party/rust/BUCK) is generated from
  `Cargo.toml` and `Cargo.lock` by reindeer: run `just buckify` after a
  dependency changes. reindeer reads no `[dev-dependencies]`, so a crate
  only tests use is also listed in `third-party/rust/dev-only`, a workspace
  member with no code. A crate whose build script reindeer can't run gets a
  fixup under `third-party/rust/fixups/`. Each library there is built
  through [`build/third_party.bzl`](../build/third_party.bzl), which keeps
  a crate's sources out of every dependent's compile: the prelude would
  otherwise stage the sources of all of a crate's dependencies on the
  worker for each compile, 11,000 files for a crate near the top.
- [`third-party/ghostty`](../third-party/ghostty) builds libghostty-vt,
  the terminal emulator a terminal's process runs, as a static library
  from its release tarballs with the Zig 0.17 release it names, both
  pinned by checksum in `pins.bzl`. It builds where the target's other
  actions run: on the Mac for macOS, on a Linux worker for Linux and
  both Windows targets. [`crates/ghostty-vt`](../crates/ghostty-vt) wraps
  it; under Cargo its build script asks Buck2 for the same archive, so a
  Cargo build needs `scripts/buck2` to work. To move to a new release,
  update `pins.bzl` (the Zig version libghostty-vt's `build.zig.zon`
  asks for, too) and regenerate the bindings with
  `crates/ghostty-vt/bindgen.sh`.
- A test finds its crate's files and binaries through the
  [`source-tree`](../crates/source-tree) crate (`crate_dir!()`, `bin!()`)
  rather than `env!("CARGO_MANIFEST_DIR")` and `env!("CARGO_BIN_EXE_…")`,
  which Buck2 sets to paths inside the build's sandbox. Under Cargo both
  macros give what those variables give.

### The prelude

Buck2's rules come from its prelude, the one bundled with the pinned buck2
(`prelude = bundled` in `.buckconfig`), so bumping buck2 moves it too.

The Android toolchain builds Buck's Java tools from source against about 120
jars from Maven Central, Google's Maven and buck2's GitHub releases. Buck2
takes a download from the build cache instead of its origin only when the
download declares a digest the cache uses and the file's size, and outside
Meta that digest is SHA-256 (Meta's own cache uses SHA-1). Until buck2
2026-12-01 the prelude declared these jars by SHA-1 alone, so every new
daemon fetched every one from its origin, even when everything built from
it was a cache hit: about 680 MiB on each fresh CI runner, and Maven
Central's rate limit on GitHub's shared runner addresses failed the Linux
gate. The prelude now gives each a SHA-256 and size
([meta/buck2#1654](https://github.com/meta/buck2/pull/1654)). A jar a later
prelude adds without them is fetched from its origin by every new daemon
again, which shows as `download_file` actions run locally rather than
taken from the cache; the fix belongs upstream.

A download whose blob the cache has lost is fetched from its origin again,
and goes on being fetched until an action that misses the cache uploads it.

Rejected, and why:

- Vendoring a patched prelude into the repository: about 390,000 lines,
  2,450 files, to carry a change to one `.bzl` file and five `BUCK` files.
  (Until the upstream fix shipped, a fork named as a git external cell
  carried it instead.)
- Pointing the prelude's `mvn:` downloads at a caching mirror
  (`http.maven_repo`): one line, but it covers Maven Central only, and every
  runner still downloads every jar, now from the mirror.
- Keeping `buck-out` between CI runs: Buck2 recognises a download already
  on disk only by a declared SHA-256 and size, so with a SHA-1 alone it
  fetches the file again regardless.
- SHA-256 targets of our own for the jars: the prelude's Java libraries name
  its own third-party targets, so nothing outside the prelude can stand in
  for them.

### Configurations

A target is built for a target platform named
`<target>-<purpose>-<mode>` ([`build/platforms`](../build/platforms)):
`macos-shipping-dev` is a development build, as it ships, for this Mac. The
purpose is what keeps test code out of what ships:

- **shipping** builds a crate with only the features it ships with.
- **testing** turns on the test features (`release/test-key`,
  `store/explore`, `tui/fixtures` and the rest). Every test builds this
  way, and so do the crates that only tests and tools use (`net-harness`,
  `simnet`, `testnet`, `provider-fakes`, `provider-script`, `models`,
  `qualification`, `shot`, `replay-support`): nothing shipping can depend
  on them.

A crate with a test feature, and every crate above it, compiles once per
purpose, so development builds one purpose: the tree's own amux (`just
build`) and the bridge under the Mac app's tests are **testing** builds,
the ones the tests start, and a change compiles each crate once for the
tests and for them. The test features only add items, so that amux
behaves as the one that ships. Shipping builds are the releases, the
phones' bridges and the extension, and `just lint` checks every library
as a shipping build, so code that compiles only with a test feature on
fails before a release finds it.

Nothing in a platform says which product a build is for. The command line
and the client apps link different crates, not different builds of one, so
a crate they share is configured once and compiled once for both. Keep it
so: what one product alone needs of a shared crate (an argument parser's
derive on a setting) belongs in that product's crate, not behind a feature
of the shared one, which would need a configuration of its own and compile
every crate under it twice.

The purpose decides only the workspace's own crates' features, so a
third-party crate is always built as `<target>-shipping-<mode>`,
whichever configuration reaches it, build tools included
([`build/third_party.bzl`](../build/third_party.bzl)): each is compiled
once per target and mode. A fixup can't make a third-party crate differ by
purpose.

The mode is the profile: `dev`, `release`, `full-debug`, `phone-dev` and
`models`, with the flags the profiles below give Cargo, set in
[`build/toolchains`](../build/toolchains). `--target-platforms` picks another
configuration.

### The build cache

Buck2 sends every compile, link and test to
[NativeLink](https://github.com/TraceMachina/nativelink), which keeps each
result keyed by its inputs, so a result is computed once and every
worktree on the machine reuses it. On a Mac it runs as a login agent on
`127.0.0.1:50051` with a worker that leaves three cores to the rest of the
machine:

```sh
scripts/nativelink.py install      # once, and after its version changes
scripts/nativelink.py status
```

Its cache holds at most 80 GiB on a Mac. On a disk with less room to spare,
give it less with `scripts/nativelink.py install --cas-gib 40`: once the disk
is full NativeLink fails its writes, and builds with them, before it evicts
anything. The size is remembered, so a later `install` keeps it until it is
given again.

Two macOS settings make it usable, both once per machine and again after an
upgrade to NativeLink changes its binary:

- **Developer Tools.** Gatekeeper scans every newly linked binary before it
  first runs, which turns each test binary's first start into seconds and,
  under a full build, makes NativeLink's own uploads time out. Add the
  `nativelink` binary (`~/.cache/amux/tools/nativelink/<version>/`) under
  System Settings → Privacy & Security → Developer Tools, then run
  `scripts/nativelink.py install` again so the running process gets the
  exemption. What it starts inherits it.
- **Local Network.** The first test that opens a local socket other than
  loopback makes macOS ask whether `nativelink` may find devices on the
  local network, since the tests run as its children. Allow it: the
  discovery and pairing tests need it.

A test result is cached too: a passing test is not run again until
something it reads changes. Each test runs in a process of its own under
[`build/test-runner.py`](../build/test-runner.py), with a `HOME` and
`TMPDIR` of its own, made empty for it but for git's configuration,
which is the same wherever a test runs, and the bounds
`.config/nextest.toml` gives nextest: reported slow after a minute and
ended after three. A test that leaves a process running behind it fails.
Tests labelled `live` (the live provider lanes) are never cached and never
run by `just test`.

A compile that fails is never kept. The prelude builds a library's
`[check]` output and its `[diag.*]` and `[clippy.*]` subtargets in a mode
where rustc's failure still exits 0, its errors recorded for a later step
that fails the build; a worker stores anything that exits 0, so a compile
that failed because the machine did (a full disk) was replayed from the
cache until its crate changed. Every prelude tool written in Python runs
through [`build/toolchains/bootstrap-guard.py`](../build/toolchains/bootstrap-guard.py),
which fails such a compile where it ran instead, with rustc's errors in its
output, so it runs again next time.

A golden test writes its file into the sandbox, where nothing reaches the
checkout, so `just goldens` re-records them instead: it runs the golden
tests here, with every update switch on. The next `just test` reruns only
the tests that read what changed.

Build output is under `buck-out/`, which holds only what was asked for:
everything else stays in the cache until something needs it. `scripts/buck2
clean` empties it without losing the cache. Buck2 never removes an output
from `buck-out/` by itself, so it grows with every build; `scripts/buck2
clean --stale 1d` removes what no build used in the last day, through the
running daemon, which stays warm. The landing queue trims its tree that way
every six hours.

### How Buck2 sees edits

Buck2's daemon keeps what it last read of each source file in memory and
reads a file again only when its file watcher reports a change. On a Mac
with [Watchman](https://facebook.github.io/watchman/) installed
(`brew install watchman`), `scripts/buck-config.py` has the daemon use
Watchman (`[buck2] file_watcher = watchman` in `.buckconfig.local`), and
[`.watchmanconfig`](../.watchmanconfig) has Watchman watch with kqueue. A
Mac without Watchman keeps Buck2's own watcher, and every Buck2 command
there says so; Linux and Windows keep Buck2's own watcher, which reads
inotify and `ReadDirectoryChangesW`. Watchman reads `.watchmanconfig` only
as it begins to watch a checkout, so when it already watched one with other
settings (from before the file, or before the file changed),
`scripts/buck-config.py` drops that watch, watches the checkout again and
restarts the tree's daemon.

Buck2's own watcher on macOS reads FSEvents, and before each command it
takes whatever fseventsd has delivered so far, without waiting for more. On
a Mac up for some days fseventsd has been seen delivering edits minutes late
and dropping them, and the daemon then compiled, linted and tested files as
they were before an edit, command after command, until it was restarted. A
rerun didn't help: the edit was simply not in. Watchman answers Buck2 only
after it has seen a file it wrote just before, so every earlier edit is in,
and kqueue tells it of each change directly, not through fseventsd.

kqueue holds a file open for every file it watches, and one Watchman serves
every checkout on the Mac. A checkout's own files are about 5,000; folders
git ignores can hold many times that, and once Watchman has no more files to
open, every Buck2 command in a checkout it isn't watching yet fails with "Too many
open files". So `.watchmanconfig` leaves out the ones that grow: `buck-out`,
`target`, `.wt`, `notes`, `.claude`, `.handoff`, `.scaffolding`,
`js/node_modules` and `fuzz/target`. Nothing Buck2 reads may live in them:
edits there never reach the daemon.

It also has Watchman drop a checkout no command has used for six hours
(`idle_reap_age_seconds`; Watchman's own default is days), so worktrees left
idle don't use up the files a new one needs. The next Buck2 command in a
dropped checkout has it watched again, which takes a few seconds.

`scripts/buck2 debug file-status PATH...` compares what the daemon holds
for each file with the disk. A result that contradicts the files is worth
checking with it before anything else.

Rejected, measured on this repository:

- **Buck2's `fs_hash_crawler` watcher**, which reads and hashes every file
  in the tree before each command. It can't miss an edit, but it reads
  everything outside `buck-out`, ignored or not: 0.3 s a command in a fresh
  worktree, 15 s with a 2 GB file in `target/`, 45–60 s with 20,000 small
  ones, and Cargo's `target/` holds gigabytes.
- **Watchman with its default watcher**, FSEvents: it waits for the same
  fseventsd, so while fseventsd was behind every command timed out after
  57 s instead of answering.
- **`[project] ignore`** for `target`, `.git` and the like: it changes
  which events Buck2 acts on, not when fseventsd delivers them, and every
  edit to a source file still went unseen.

### Linux builds and the build host

Linux targets build and run on a Linux worker: a build host's NativeLink,
or the one on a Linux machine itself. Their toolchain is
`packages.actions` in [`flake.nix`](../flake.nix), the same list as the dev
shell less the build tools, and an action on the Linux worker realizes it
(`//:nix-linux`, [`build/toolchains/nix.bzl`](../build/toolchains/nix.bzl)):
every Linux compile, link and test calls its tools by that store path, so a
change to the flake changes every Linux key, and a branch that changes the
toolchain gets it built on the worker from whichever machine sent it. A Mac
needs no Nix for this.

A Mac sends its Linux actions to the build host through its own
NativeLink, once set up with the host's address and the Mac's address on
the tailnet, where the host's worker registers:

```sh
scripts/nativelink.py install --remote grpc://<host>:50051 --workers <this Mac's tailnet address>:50062
```

The build host's own setup names both. The Mac's cache then sits in front
of the host's: what Buck2 uploads reaches the host too, and a result the
host already has is a hit on the Mac, so a branch tested on the host is
cache hits for the same configuration on the Mac and the other way round.
macOS results stay on the Mac.

An output built on the host stays there until the Mac needs it, so a Linux
test sent from the Mac brings back only its result. `buck2 build` is
different: it fetches every output it was asked for into `buck-out`. A
Linux test binary is 150–240 MB, and the tailnet carries about 10 MB/s, so
building the Linux test binaries above `daemon-core` from the Mac fetched
2.5–2.7 GiB and took 365–414 s, where the build itself took 124–186 s;
while the download ran, every other call to the host queued behind it.
With `--materializations none`, which `just check-windows` passes for the
same reason, the same build took 128 s and fetched 2 MiB. The host builds it
in 85 s. Pass it whenever the Mac won't run what it builds.

Asked whether it holds a blob, the Mac's cache asks the host, then its own
layer for what the host lacks. Buck2 asks before it uploads an action's
inputs, and again as an output it refers to nears the end of the three
hours it assumes one lives; answered by the host alone, the outputs the
Mac's own worker built were called gone, and a daemon up for hours failed
the next action that needed one ("an artifact that has expired in the RE
CAS"). Counting the Mac's layer means Buck2 never uploads a blob only the
Mac holds: an output built on the Mac, one the host has evicted while the
Mac kept it, one uploaded while the host was out of reach. So the host's
worker reads such a blob from the Mac when an action of the Mac's needs
it, over the port it registers at, and writes it into the host's cache as
it passes (the build host's worker configuration does this, one store per
Mac it serves). A Linux target can take an output built on the Mac.

NativeLink has no store that copies a blob to the host when it is asked
whether it holds one, so the copy happens when the host's worker reads it
instead. Uploading everything the Mac builds to the host as well would
also close the gap for the Mac's own outputs, but not for what the host
evicts, and at the price of sending every Mac build over the tailnet.

When the host hasn't answered for 30 seconds (or the tailnet has been down
that long), `scripts/buck2` says so, restarts NativeLink without it and
turns Linux off for the tree:
Linux actions fail at once rather than wait, and tests marked `linux_only`
(the model checks' integration target, which takes every core for ten
minutes) are skipped, which `just test` names at the end. When the host
answers again it switches back. Each switch restarts NativeLink, which
interrupts any build another tree has running at that moment, which is why
it waits that long. A build rides out a shorter drop by itself: what needs
the host waits, and a Linux action the host was running starts again. A
command an agent runs in a macOS sandbox, which may refuse every connection
off the Mac, doesn't ask the host: it goes by what NativeLink found as it
started. `just premerge` asks once, before it starts its recipes side by
side, and tells them the answer (`AMUX_BUCK_MODE`), so none of them switches
under the others. What the Mac's layer gained in between never reached the host; the
host's worker reads it from the Mac when a Linux action needs it.

A Linux machine sends its actions to the NativeLink on its own loopback,
as the build host's trees do, or to the one `AMUX_NATIVELINK` names
(`grpc://<host>:50051`): that is how CI's Linux gate reaches the build
host over the tailnet.

### Windows builds

Everything built for Windows compiles and links on a Linux worker, from
any machine, for x64 (`x86_64-pc-windows-msvc`, what releases ship and CI
tests; the `windows` target platforms) or for Arm64
(`aarch64-pc-windows-msvc`, Windows on Arm; `windows-arm64`): Rust's own Windows target, LLVM's
MSVC-compatible C compiler and linker (`clang-cl`, `lld-link`,
`llvm-lib`), and Microsoft's C runtime and Windows SDK, which nixpkgs
fetches with `xwin` from the Visual Studio release it pins, under
Microsoft's licence. They are `packages.x86_64-linux.windows` in
[`flake.nix`](../flake.nix) ([`nix/windows.nix`](../nix/windows.nix)),
realized on the worker like the Linux toolchain (`//:nix-windows`), and
apart from it, so an SDK update changes only Windows keys. Each
architecture has its own compiler and linker wrappers over its own CRT and
SDK (Arm64's under `arm64/bin`), beside one Rust that carries both. A Windows
machine only runs what it is given: the binaries a Windows test starts are
built for Windows (`amux_binaries` in [`build/rust.bzl`](../build/rust.bzl)),
and the test runs on a Windows worker (`exec-windows`), which CI's
Windows job has, and so does a Windows development machine (below).

```sh
just check-windows    # every library, binary and test, for Windows (but the terminal client's)
AMUX_WINDOWS_PLATFORM=windows-arm64 just check-windows    # for Windows on Arm
```

builds the whole workspace for `windows-testing-dev` (on a Windows on
Arm machine, `windows-arm64-testing-dev`) and downloads nothing. It needs a Linux worker in reach. A crate's C, which reindeer's
fixups compile for Windows, is compiled against the C runtime as a DLL
(`/MD`), as Rust's own Windows code and the `cc` crate's builds link it;
`windows-targets` links the Windows API with `raw-dylib`
(`third-party/rust/fixups/windows-targets`), since the import library its
companion crate carries is found through a search path a build script
gives Cargo, which reaches no dependent's link under Buck2.

Each Windows program amux ships (`amux.exe`, `amux-launch.exe`) is linked
with its application manifest and VERSIONINFO. A workspace crate's build
script runs under Cargo only, so the two builds share the writer instead:
[`crates/exe-resource`](../crates/exe-resource/src/lib.rs) writes a `.res`
file, which the program's `build.rs` links under Cargo, and which Buck2's
`<name>-resource` genrule writes with the crate's binary for a binary
marked `windows_resource = True` (`amux_rust_binary` in
[`build/rust.bzl`](../build/rust.bzl)), passing it to the linker.
`lld-link` and MSVC's `link.exe` both take a `.res` file as an input, so no
resource compiler runs.

### A Windows development machine

A Windows machine you develop on is set up like a Mac in front of a build
host: its own checkout, and its own NativeLink, whose cache fronts the build
host's and whose worker runs the Windows tests. The build host's worker
registers with it too and runs the Linux actions, which on Windows means
every compile and link, so nothing builds on the Windows machine itself.
It needs:

- Git for Windows, with its `bin` directory on `PATH`: the recipes run under
  its `sh` (the justfile's `windows-shell`).
- `just`, and Python 3.12 or newer, also named `python3`. Python's installer
  makes only `python.exe`, and the `python3.exe` that answers first is a
  stub that opens the Microsoft Store; a copy of `python.exe` named
  `python3.exe` beside it does.
- Developer Mode (symbolic links without elevation), long paths, and
  `git config core.autocrlf false`, so a checkout's goldens and fixtures
  keep main's bytes.
- The build host's NativeLink in reach, and this machine reachable from the
  build host's worker on the port it registers at.

```sh
python scripts/nativelink.py install --remote grpc://<host>:50051 --workers <this machine's address>:50062
just test-windows
```

`install` runs NativeLink as a scheduled task of yours that starts at boot,
signed in or not, and starts it again a minute after it stops; at boot the
address the build host's worker registers at may not be up yet, and
NativeLink exits until it is. Its cache and log are under
`C:\amux\nativelink`, near the drive's root because an action's directory
is under it, and from the profile's `AppData` a test's git objects passed
the 260 characters git on Windows allows a path. The worker offers every core, and never
fewer than the six a Windows test that takes the whole worker asks for
(`build/toolchains/BUCK`). Unlike a Mac's, it doesn't fall back to building
alone when the build host is out of reach: a Windows machine can't compile
anything itself, so Linux actions wait for it instead.

What needs an elevated shell is the task's, because it runs as you without
your signing in (an S4U task), which Windows lets only an administrator set
up, and its `nativelink.exe` belongs to it:

- `python scripts/nativelink.py install`, which registers the task, stops
  the NativeLink it ran before and starts it again;
- `python scripts/nativelink.py uninstall`, which stops it and removes the
  task;
- stopping a running NativeLink by hand: `Stop-Process -Name nativelink
  -Force` in an elevated PowerShell (`Stop-ScheduledTask` alone ends the
  `cmd.exe` the task started and leaves NativeLink serving).

Everything else, the recipes and `status` included, runs unelevated.

When a build goes wrong on a Windows machine:

- **"CAS blob(s) … missing"** (or "not found in either fast or slow
  store") after the build host's cache was wiped is a stale Buck2 daemon:
  it remembers the blobs it uploaded before the wipe as already there, and
  so never uploads them again. `scripts/buck2 kill` ends it, and the next
  build starts a daemon that knows nothing and uploads what's missing.
- **Buck2 commands that time out together**, when several start at once
  with no daemon running (`just premerge` starts its scripts beside its
  tests): each finds no daemon, kills the one another has just started and
  starts its own, so the rest wait until their bounds fire. Start the
  daemon first, `scripts/buck2 server`, and they all find it.

Windows can't start a sh script itself, so a Python script that runs
`scripts/buck2` or `scripts/bounded` runs it with `sh`, and one that runs
another Python script runs it with its own Python rather than `scripts/py`.
On Windows the justfile sets, for every recipe, `MSYS2_ARG_CONV_EXCL=//`
(and `MSYS2_ENV_CONV_EXCL`, which keeps that value whole through a Python
script to the next `sh`): Git's `sh` rewrites an argument that looks like a
path as it starts a native program, and took `//js:` for an escaped `/js:`;
an argument starting `//`, a Buck2 pattern, is now left alone. It sets
`PYTHONUTF8=1` too, so the scripts read and write UTF-8 there as they do
elsewhere. Running `scripts/buck2` by hand from Git Bash with a `//` pattern
needs `export MSYS2_ARG_CONV_EXCL=//` first.

On Windows on Arm (a Windows VM on an Apple Silicon Mac), `just
check-windows` and `just test-windows` build and run Arm64 binaries, natively;
`AMUX_WINDOWS_PLATFORM=windows` runs the x64 ones instead, under Windows'
emulation, which matches what CI tests but is slower. The worker says it is
Arm (its `cpu` property), and an Arm64 test asks for that
(`exec-windows-arm64`), so it never reaches CI's x64 runner; an x64 test asks
for no `cpu` and may run on either. Buck2 and NativeLink themselves are their
x64 builds, under emulation: the pins name no Arm build for Windows. So
Buck2's own `host_info()` says x64 there, and the machine's platform comes
from `scripts/buck-config.py` instead, which writes it as `amux.host`; every
target that defaults to this machine's platform (the Rust tests, so `just
test`, `just premerge` and `just goldens`) is built for Arm64 there.

### Repository checks

The repository's own checks are Buck2 tests too, so `just premerge` gets a
check from the cache until a file it reads changes: a docs-only edit reruns
the docs check and the tests that read that page, and nothing else. Each is a
script run over exactly the files its target declares
([`build/checks.bzl`](../build/checks.bzl)):

- in the root [`BUCK`](../BUCK) file: `docs-check`, `store-check`,
  `proto-compat`, `cores-check`, `platform-check`,
  `typed-provider-check`, `client-kind-check`, `codegen-check`, the checks
  that run Cargo
  (`fmt-check`, `dependency-policy`, `shear` and
  `deny`, below), and the unit tests of the repository's scripts, one test
  per file (`//:script-tests-land_queue`);
- beside the apps' scripts: the Apple apps' writing lints and their recipe
  scripts' tests ([`apps/apple/Tools/BUCK`](../apps/apple/Tools/BUCK)), and
  the Android app's ([`apps/android/BUCK`](../apps/android/BUCK),
  [`apps/android/tools/BUCK`](../apps/android/tools/BUCK)); the Swift and
  Kotlin mirrors of the bridge's values are held to their Rust by
  `//crates/ios-tools:unit`;
- in [`js/BUCK`](../js/BUCK): the browser extension's Biome, type checks,
  unit tests, end-to-end test and npm audit ([Browser extension](BROWSER.md#building-and-testing));
- the terminal journeys, `//crates/testnet:terminal-journeys`, which a
  Windows build skips: the terminal client is out of scope there.

```sh
just checks                    # the repository's and the JavaScript's checks
just test //:docs-check        # one of them
just docs-check                # the same: the recipes of the checks' names run their tests
just script-tests              # a set of them, by label (`just test //: --include script-tests`)
```

A check is sent to the Linux worker when one is in reach, so a Mac and the
build host run the same action and share its result; with none in reach
it runs on the Mac's own worker, except the checks that run Cargo, whose
tools are the Linux toolchain's: they are skipped then, and `just test`
names them. On a Mac,
Node for the JavaScript's checks is the release `//build:node` pins, the
version the Linux toolchain's is. A check finds nothing it didn't declare:
a test that reads a file outside its inputs fails, rather than passing on
whatever the checkout holds.

A check starts a script through its interpreter (`sh script.sh`,
`python3 script.py`), and so does a script that runs another of the
checkout's (`sh scripts/py`): Windows has no executable bit, so a file Buck2
uploads from a Windows checkout reaches the Linux worker without one, and a
script started by its path alone is refused there.

A check that needs more than the checkout's files gets it from
[`build/checks/inputs.py`](../build/checks/inputs.py), which `just test`
runs first and which writes `build/checks/inputs/` (not committed):

- the list of files the checkout tracks, which the docs check resolves
  links against, so it reruns when a file is added or removed rather than
  whenever one changes. A docs page that shows a source file word for word
  (`<!-- source: ... -->`) needs that file among the docs check's inputs.
- the newest release's store schema and protobuf schemas, which the store
  and protocol checks compare with in place of git's history. A clone
  without the release tags therefore fails those two checks.
- a snapshot of the RustSec advisory database, which `deny` reads,
  refreshed at most once a day.
- today's date (UTC), for the npm audit and the fetch of Cargo's registry.
  npm's advisories are a question to its registry that no file can stand
  in for, so `//js:audit` asks it inside the action and declares the date:
  its answer is kept for the rest of the day and asked again on the next,
  or when the lockfile changes. The fetch of Cargo's registry is kept the
  same way ([Checks that run Cargo](#checks-that-run-cargo)).

`just premerge` is `just test` over the whole graph and, at the same time,
the checks that stay scripts ([`build/checks/premerge.py`](../build/checks/premerge.py)),
each run in the checkout with its output kept and printed when it fails:

| Check | Why it isn't a Buck2 test |
| --- | --- |
| `parity`, `shipping-check` | Queries of Buck2's own graph (`uquery`, `cquery`), which no action of that graph can make; `parity` reads Cargo's side from `//:cargo-metadata` |
| `lint` | Clippy is Buck2 actions, cached like the tests, but a build of each target's clippy output, which `buck2 test` doesn't build, so it is a `buck2 build` beside the test run |
| `lint-linux` | On Windows only: `just lint` for Linux's build, on a Linux worker. Windows' own lint leaves out every `cfg(unix)` item, so a warning only Linux's build has would otherwise reach the land; with no Linux worker in reach it is skipped and named |
| `check-windows-types` | Every Windows library, binary and test target's `[check]` (`.rmeta`) action on a Linux worker, cached like the tests and using Buck2's default `deferred` mode so it runs beside `just test` without a daemon state-sync barrier; full Windows linking runs in CI (`just check-windows`). With no Linux worker in reach it is skipped and named |
| `apple-build` | Every Swift module of the iPhone app, the Mac app, their packages and their test bundles, compiled in the configurations CI's Apple jobs build (reusing `macos-testing-dev` for platform-independent UniFFI Swift bindings), with nothing linked or run and no simulator booted. Runs immediately after the main test wave so its `--materializations none` and `-c` flags never serialize Buck2's daemon against `just test`. The Apple graphs configure only on a Mac, so anywhere else, as on the landing host, it is skipped and named |

`no-update-flags`, which refuses fixture-regeneration variables in the
environment, runs first, before anything starts, and then
`build/checks/inputs.py`: Buck2's daemon runs the test run and clippy's
build at once only while both see the same files, so what the check
targets read is written before either starts.

At the end, [`build/checks/timing.py`](../build/checks/timing.py) says
where the test run's time went: how many compiles, metadata (`.rmeta`)
builds, links, clippy runs and tests ran rather than came from the cache,
each counted apart by whether it ran on a NativeLink worker (`remote`) or
in Buck2 itself (`local`, as build actions do on CI's macOS runners), the
time each took and the longest of each, how many ran at once in each
place, and the critical path. A landing's log carries the same lines from the build host.
`scripts/py build/checks/timing.py <event log>` says it for any Buck2
command's log in `buck-out/v2/log`.

#### Checks that run Cargo

Cargo reads a workspace as a whole: every member's manifest, which files
its targets are, and for anything past `--no-deps` every dependency's own
manifest from its registry. The checks that run it are Buck2 tests on the
Linux worker with the Linux toolchain's Cargo, rustfmt and unused-dependency
checker, so the machine running `just premerge` needs no Rust of its own
(CI's Linux gate has none), and each reruns only when what it reads changes
([`build/cargo.bzl`](../build/cargo.bzl)):

- each crate's `:cargo-package` is its manifest, Rust files and README,
  and `//:cargo-sources` is every member's together, for `fmt-check`
  (rustfmt on the dated nightly) and `shear`, which read the code;
- `//:cargo-layout` is the members' manifests with only the paths of their
  Rust files: the check gets an empty file for each, enough for Cargo to
  tell the targets apart, so a check of the graph alone reruns when a
  manifest or the lockfile changes or a file comes or goes, not on every
  edit ([`build/checks/cargo.sh`](../build/checks/cargo.sh));
- `//:cargo-registry` is every dependency the lockfile names, for every
  platform, fetched as a Cargo home (`cargo fetch`): the one action that
  reaches the network, again when the lockfile, a manifest or the day
  changes, since crates.io's index also says which releases were yanked.
  `shear` and `deny` read it offline;
- `//:cargo-metadata` is `cargo metadata --no-deps` over the layout, with
  `@ROOT@` for the checkout's root. `dependency-policy` reads it, with
  the lockfile, as a test, and `parity`, which stays a script, builds it and
  reads it ([`scripts/cargo_metadata.py`](../scripts/cargo_metadata.py);
  with no Linux worker in reach they ask this machine's Cargo instead).

The members these checks hand Cargo are the crates of `build/crates.bzl`,
which the root `BUCK` file loads, as do the checks that read every crate's
Rust files (`platform-check`, `cores-check`, `quarantine-check`): a new
member is a line in `Cargo.toml`'s `members` and `just buckify`, with no
list of crates to edit beside it.

## Profiles

Five profiles are defined in the workspace [`Cargo.toml`](../Cargo.toml),
and Buck2's modes give the same flags:

| Profile | Purpose |
| --- | --- |
| `dev` | Routine builds and tests: incremental, no debug information, and unwinding panics |
| `release` | What ships, for the desktop binary and the mobile apps alike, and what `just perf` measures: thin LTO, 16 codegen units, line tables on workspace crates (no debug info on third-party crates), aborting panics, and no incremental compilation |
| `full-debug` | A `dev` build with complete debug information for debugger sessions |
| `phone-dev` | The bridge every development build of the iPhone and Android apps links: `release` without LTO or debug information |

`release` builds are slow, since whole-program optimisation runs over the
whole binary at once; nothing on the routine edit-and-test path uses it.
`phone-dev` exists for the same reason: LTO would make every Rust edit's
rebuild of the app's development bridge three to four times slower, and keep
a copy of each crate's LLVM bitcode beside its code, about five times the
library's size on disk. There is no separate `test` or CI
profile, so one development configuration of each workspace crate serves
product builds, focused tests, and the full test build. CI disables
incremental compilation through its environment (`CARGO_INCREMENTAL=0`).

`dev` builds carry no debug information: line tables gave every test and
tool binary a dSYM bundle, about a third of a tree's `target/`. Panic and
assert messages still name their file and line. Use `just full-debug` when a
debugger needs file and line information. On Apple targets,
[`.cargo/config.toml`](../.cargo/config.toml) sets `split-debuginfo=packed`,
so a profile that does carry debug information keeps it in one dSYM per
binary instead of leaving every incremental object beside its Cargo unit.

The store always compiles SQLite into the binary (rusqlite's `bundled`
feature). The same config file's `LIBSQLITE3_FLAGS` compiles that SQLite
without the extensions the store never uses (full-text search, R-trees, JSON, statistics
tables, loadable extensions).

## Recipes

The root [`justfile`](../justfile) is the task contract, and `just --list`
shows every recipe. The iPhone and Android apps' recipes are modules:
`just --list ios` (`just ios build`, `just ios verify`) and
`just --list android` (`just android lint`, `just android unit`,
`just android build`, `just android verify`). Every recipe runs its
command under `scripts/bounded`, a wall-clock bound that uses GNU `timeout`
where present and a small fallback elsewhere; a firing bound is a hang to
diagnose, not a slow machine. `AMUX_GIT_SHA` is exported from the current
commit for product builds.

The recipes a build or change usually needs:

| Recipe | What it runs |
| --- | --- |
| `just build` | This tree's amux, built as the tests build it, at `.wt/build/amux` |
| `just check` | Builds every workspace library, binary and test |
| `just typecheck [crate...]` | Type-checks the named crates and their test code, or those changed against origin/main, without linking or running them |
| `just full-debug` | The desktop binary under the `full-debug` profile |
| `just test` | Every workspace test whose inputs changed; target patterns narrow it (`just test //crates/node:`) |
| `just test-crate <crate>` | One crate's tests |
| `just goldens` | Re-records the goldens in the checkout |
| `just lint` | Clippy on every target, warnings denied |
| `just parity` | Fails when `build/crates.bzl` is behind a crate's `Cargo.toml`, a Cargo target has no Buck2 target, or `third-party/rust/BUCK` fetches what `Cargo.lock` does not pin |
| `just shipping-check` | Fails when a test-only crate or test feature reaches the desktop binary, the extension's WebAssembly or a phone's bridge as they ship, when a provider or agent host reaches a phone's bridge, or when the Android bundle depends on a debug or test-support library |
| `just buckify` | Regenerates `third-party/rust/BUCK` and `build/crates.bzl` after a dependency or a crate's version changes |
| `just fmt`, `just fmt-check` | Format, or check formatting, with the pinned nightly |
| `just protobuf` | Regenerates the committed protobuf output |
| `just codegen-check` | Fails if the committed protobuf output is stale |
| `just checks` | The repository's and the browser extension's checks, as Buck2 tests ([Repository checks](#repository-checks)) |
| `just mobile-check` | Check the provider-free client graph for iOS |
| `just android check` | Build the JNI bridge for Android, as it ships and as a driving build carries it |
| `just android lint` | Check Android writing rules and the string inventory |
| `just android unit` | Build the host JNI library and run all Android JVM and Robolectric unit suites |
| `just android build` | Build the Android JNI library and debug APK |
| `just android storybook` | Render the headless Robolectric/Roborazzi PNG gallery into `target/android/storybook/index.html` |
| `just android journey` | Drive the Android debug APK on `amux-android-1` against real daemons and relay (`testnet journey android`) |
| `just android accessibility` | Run the Android Robolectric Compose semantics, bounds, 48 dp touch-target, heading and WCAG contrast-token audit (`AccessibilityAuditTest`) |
| `just android scope-audit` | Build the Release APK and verify, from R8's mapping and the library's symbols, that no debug surfaces or `debug-tools` symbols ship and SQLite is bundled |
| `just android release-smoke` | Run the launch smoke test on the minified Release APK on an emulator or phone |
| `just android verify` | Run the full ordered Android verification sequence (lint, graph check, script tests, unit with the accessibility audit, storybook, scope audit, release launch, journeys) |
| `just premerge` | Every check and test before a change reaches main; see [CI](CI.md) |
| `just land "<message>"` | Merges this tree's HEAD onto main, runs `just premerge` on the merge and pushes it |

[Testing](TESTING.md) covers the test recipes (`test-tui`,
`spec`, `journey`, `live`, `perf`) in detail.

## Generated code

Generated code is committed, and a check fails when it is stale.

**Protobuf.** The schemas live under
[`proto/amux/v1`](../proto/amux/v1). The generated
Rust (`amux.v1.rs`) and descriptor set (`amux.v1.bin`) are committed under
[`crates/wire/src/generated`](../crates/wire/src/generated). After changing a
schema:

```sh
just protobuf
just codegen-check
```

Both build `//crates/wire:protobuf`, which runs `xtask codegen` into
Buck2's output with protoc 31.1 from protobuf's releases, so it runs again
only when a schema changes. `just protobuf` copies the result into
`crates/wire/src/generated`; `just codegen-check` fails if the committed
files differ from it. Under Cargo, `cargo run -p xtask -- codegen` writes the
same files with the protoc the `protoc-bin-vendored` crate carries.
`just proto-compat`
lints the schemas with buf, and fails when they no longer read what the latest
release wrote: a field removed without reserving its number, a number reused
or retyped, a name changed; [the wire](WIRE.md#compatibility) has the rules.

**Swift and Kotlin bindings.** Every value and bridge handle shared with the
Apple and Android apps is generated at build time by `crates/uniffi-bindgen`
from the Rust UniFFI definitions and `build/uniffi.toml`
(`//apps/apple/Packages/AmuxCore:uniffi-swift` and
`//apps/android/core/values:uniffi-kotlin`) and is never committed. The small
standalone push payload decoders
(`apps/apple/Packages/AmuxPush/Sources/AmuxPush/Said.swift` and
`apps/android/push/src/main/kotlin/sh/amux/push/Said.kt`) are verified against
the daemon's sealed-push fixtures in `AmuxPushTests` and Android `:push` tests.

## Worktrees

Development happens in git worktrees managed by `wt`, which owns each tree's
environment, its daemon and the simulator pools; `just` owns every build and
test task. [`.wt.toml`](../.wt.toml) holds the tree's side:

- A new tree runs `just build` in the background, logging to
  `.wt/create.log`; `wt ls` shows whether it is still running or failed.
  It copies no build output: what another tree built is already in the
  cache. A tree that uses Cargo (sanitizers, coverage, nightly models) builds its
  own `target/`.
- `amux` inside a tree is a wrapper, `.wt/bin/amux`, that runs that tree's
  `.wt/build/amux`.
  Until the tree's first build has succeeded it refuses and says why.
- Each tree gets its own amux installation under `.wt/amux/`:
  `AMUX_CONFIG` names its installation file and `AMUX_LOG` its daemon log.
  The installation sets its own discovery scope, so a tree's daemon never
  meets real machines or other trees. It has no supervisor, so it never
  installs a release, and it turns `keep_awake` off. Its daemon starts the
  first time an `amux` command runs in the tree, and `wt stop` (or removing
  the tree) stops it, and the tree's Buck2 daemon with it.
- The pinned iPhone simulators are machine-wide resources that the iOS
  recipes lease through `scripts/with`.
- `just land` never touches the tree it is run from
  ([AGENTS.md](../AGENTS.md)). With `git config --global amux.landInbox
  <inbox>` set to your landing host's inbox (an SSH URL such as
  `host:/path/to/inbox.git`, or a path on the landing host itself), it
  pushes the branch to that host's landing queue and waits for the verdict:
  the queue lands one request at a time, from every machine, oldest first,
  and writes each landing's whole log beside its result. `just land
  --local`, or no inbox set, lands from a worktree of this machine's own
  under `~/.cache/amux/land`, one landing at a time per machine; that is
  the way to land while the landing host is down. Either
  way the landing runs `just premerge` and nothing else: the protocol
  models, the C ABI's pointer checks and the sanitizers run in the nightly
  ([CI](CI.md#nightlies)).
- A landing host runs the queue from a checkout of main, as an account that
  may push to the repository: `python3 scripts/land_queue.py serve --inbox
  <inbox> --tree <tree> --nix --self-update`, where the inbox is a bare
  repository everyone who lands can write and the tree is a clone of its
  own that landings reset and clean. `--nix` runs each check in the merge's
  own `nix develop`; `--self-update` moves the queue to main's copy of its
  code when a landing changes it. Where those live, and the service that
  runs it, are the host's configuration, not this repository's.
