# Operating Rules

Work as if amux 0.11.0 were out, though it isn't tagged yet: people's devices
and profiles are in use, and a change reaches them without a reset.

- **A person's profile always opens.** Change the store with a new migration,
  never by editing one that is on main (`just store-check` holds this against
  the newest release), and give every new field in an agent's saved state a
  default.
- **Devices on the last release still connect,** pair, list agents and chat
  with one on this build. Be careful with anything that would stop that.
- **Any other breaking change has to be worth its weight.** Say in the commit
  message what breaks and why.
- **What no release has shipped owes nothing.** Change it freely, and leave no
  shim, `reserved` tag or second form behind for it.

`just proto-compat` runs `buf lint`; its breaking check stays off until 0.11.0
is tagged.

Profiles that are stored migrate already. From 0.11.0 on, five things are
promises (`proto/amux/v1/README.md`,
`docs/WIRE.md`, `docs/JOURNAL_AND_STORE.md`, `crates/node/tests/upgrade.rs`,
and `crates/amux/src/main.rs`'s command-line test): `amux.v1` wire schemas,
store migrations, on-disk profile files, config keys, and self-invoked CLI
commands (`amux supervise`, `amux daemon`, `amux relay`, `amux vmd`, `--config`,
`amux internal mcp`/`ssh-add`/`ssh-link`/`browser`, `amux internal sandbox
apply`/`whose`/`clean`, `amux setup sandboxes` with `--begin`/`--update`/`--off`
and the word `granted` it answers, and `amux-launch` with
`AMUX_LAUNCH_LINEAGE`/`AMUX_LAUNCH_RESTART`). Experiments (`amux.experimental`,
`exp_*` store tables, `[experiments.<name>]`, registry in
`crates/settings/src/experiments.rs`) stay exempt.

Nothing else is promised. Crate APIs, internals and test formats change
freely, and nothing gets a shim for a shape no release shipped.

- Build, test and lint through `just` (`just --list`); `wt` is for worktrees
  and this tree's daemon. Do not use Claude's built-in `isolation: "worktree"`
  (amux/`wt` owns worktrees). Recipes carry timeouts; a firing timeout is a
  hang to diagnose.
- While iterating, use the fast inner loop — do **not** run `just premerge` as
  an edit-compile-test loop:
  - `just typecheck [CRATE...]` type-checks crates and their test code; with no
    names, the changed ones.
  - `just fast` runs unit tests + Clippy only for changed Rust crates (and
    matching script tests for changed `scripts/`); pass `--integration` or
    crate names when needed.
  - For targeted suites or single tests, run `just test //crates/<crate>:` or
    `scripts/buck2 run //crates/<crate>:integration -- ^<suite>::` (`:unit --
    <test name>` for a unit test).
- Never run `cargo check`, `test`, `nextest`, `clippy`, `build` or `run`
  directly: each worktree then grows its own `target/`, tens of GB that Buck2's
  shared cache avoids. Use the recipes above. Recipes that run Cargo
  themselves are fine.
- Reserve `just premerge` for **once right before landing**: every check and
  every test, through Buck2's cache, so only what the change affects runs. A
  failing golden is re-recorded in the same change (`just goldens`), after
  reading what moved.
- Land a branch on main with `just land "What the branch does"`. It merges
  your HEAD with `--no-ff` onto a fresh main in a worktree of its own, runs
  the checks again on the merge, pushes, and prints `LANDED <sha>`; your
  tree is never touched. If it stops, fix the branch (`just merge-main`
  brings main in) and land again. Never
  force-push. Without push access, open a pull request instead.
- The why of a change and its test evidence go in the commit message; search
  past decisions with `git log --grep`. A rejected alternative that should
  constrain future work goes in that component's page in `docs/`.
- Committed documentation lives in `docs/` (start at `docs/README.md`);
  `notes/` is gitignored working material. Graduate notes into `docs/`
  deliberately; never force-add them.
- `docs/guide/` is the user guide, which amux.sh publishes from main at
  amux.sh/docs. A change people will notice updates its page there in the
  same commit; write those pages for users, not maintainers.
- Agent debugging starts at `docs/DEBUGGING.md`; captured reports live in `<root>/reports` under the installation root.
- This file holds rules about how agents operate. Documentation about the
  source belongs in `docs/` and component READMEs, not here.

## Failing and Flaky Tests

- **Assume a failing test is a real bug until proven otherwise.** Debug and fix
  it. Never blindly rerun `just land` to get past a failure, and never raise a
  timeout.
- **Suspect a flake only when** the test runner prints `FLAKY SIGNAL` (failed,
  then passed on its diagnostic retry), or when you have ruled out your
  branch's changes in an unrelated suite.
- **Do not immediately stress-test a one-off local `FLAKY SIGNAL`.** Local
  `FLAKY SIGNAL`s, and those of landings sent from this machine, are logged
  automatically (`just flakes`). If an unrelated test prints `FLAKY SIGNAL`
  under heavy local load:
  1. Check `just flakes --test <name>` to see whether it is a repeat offender.
  2. If it is a first-time occurrence, re-run that single target uncontended
     once (`just test <target>`). If it passes cleanly, move on — do not run
     `just flake-verify` or `just flaky --load` for a one-off load hiccup.
- **Prove and contain repeat flakes before unblocking:** when a test flakes
  more than once (repeats on the rerun, shows as `REPEAT` in `just flakes`, or
  repeats in CI), run `just flake-verify <target> <test>` against `origin/main`.
  - If it passes on `origin/main`, it is your branch's bug — fix it.
  - If it fails on `origin/main`, open a small standalone branch off
    `origin/main`, add the `// quarantine:` metadata block and quarantine
    marker (`docs/TESTING.md`, "Quarantining a flaky test"), land it, then
    `just merge-main` into your branch. **Never delete a test or mix a
    quarantine into a feature branch** (`just land` enforces the
    quarantine-only diff rule).
- **Resolving quarantined tests** happens in dedicated triage/fix passes
  (`just quarantine list`): either fix the root cause (proven with 50–100
  passes of `just flaky --load --ignored`), move coverage to a deterministic
  boundary (`DrivenClock`, `simnet` simulated mode, or `crates/models`), or
  delete the test with explicit justification of what covers its promise (or
  why it does not earn its keep).
