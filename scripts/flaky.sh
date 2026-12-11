#!/bin/sh

# Usage: scripts/flaky.sh [--load] [--ignored] [--probe] TARGET TEST [COUNT]
#
# Runs the tests of the Buck2 test target TARGET whose names contain TEST
# COUNT times (default 50), one round after another, and stops at the round
# a test fails in, with its output (build/test-runner.py): how a
# test that fails now and then is made to fail on demand. --load runs
# background-priority busy loops on half the host's cores (override with
# AMUX_FLAKY_LOAD_CORES) to create CPU contention without locking up the
# machine. --ignored also selects `#[ignore]` tests (such as quarantined
# tests). --probe runs every round instead of stopping on the first failure,
# to measure flake rate.

set -eu

load=
ignored=
probe=
while [ $# -gt 0 ]; do
    case "$1" in
        --load) load=yes; shift ;;
        --ignored) ignored=all; shift ;;
        --ignored-only) ignored=only; shift ;;
        --probe) probe=1; shift ;;
        *) break ;;
    esac
done
if [ $# -lt 2 ] || [ $# -gt 3 ]; then
    echo "usage: just flaky [--load] [--ignored] [--probe] TARGET TEST [COUNT], as in just flaky //crates/node:integration reconnects" >&2
    exit 2
fi
target=$1
test=$2
count=${3:-50}
buck2="$(dirname "$0")/buck2"

if [ -n "$load" ]; then
    # Built before the load starts: the busy loops would otherwise starve
    # the build and the materializing of its binaries, which once sat for
    # twenty minutes beside other builds before a single round ran.
    "$buck2" build "$target"
    cores=$(getconf _NPROCESSORS_ONLN 2>/dev/null || echo 4)
    load_cores=${AMUX_FLAKY_LOAD_CORES:-$((cores / 2))}
    if [ "$load_cores" -lt 1 ]; then
        load_cores=1
    fi
    burners=
    i=0
    while [ "$i" -lt "$load_cores" ]; do
        # A burner ends by itself once this script is gone: killed outright,
        # the script runs no trap, and loops left behind keep cores busy until
        # someone finds them. Run at background/lowest priority so the laptop's
        # UI and other worktrees stay responsive, and hold none of the script's
        # output open.
        if [ "$(uname -s)" = Darwin ] && [ -x /usr/sbin/taskpolicy ]; then
            /usr/sbin/taskpolicy -b sh -c 'n=0; while :; do n=$((n + 1)); if [ "$n" -ge 200000 ]; then n=0; kill -0 "$1" 2>/dev/null || exit 0; fi; done' burner $$ >/dev/null 2>&1 &
        else
            nice -n 19 sh -c 'n=0; while :; do n=$((n + 1)); if [ "$n" -ge 200000 ]; then n=0; kill -0 "$1" 2>/dev/null || exit 0; fi; done' burner $$ >/dev/null 2>&1 &
        fi
        burners="$burners $!"
        i=$((i + 1))
    done
    # shellcheck disable=SC2086 # one word per burner's pid
    trap 'kill $burners 2>/dev/null' EXIT INT TERM
    echo "flaky: $load_cores background-priority busy loops running beside the test (host has $cores cores)" >&2
fi

# Run here rather than in the build's sandbox, so nothing is cached and
# every round runs. Not with exec, which would drop the trap that stops the
# burners.
AMUX_TEST_REPEAT=$count AMUX_TEST_IGNORED=$ignored AMUX_TEST_PROBE=$probe AMUX_TEST_NO_RETRY=1 "$buck2" run "$target" -- "$test"
