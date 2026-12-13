#!/usr/bin/env python3
"""Write this worktree's .buckconfig.local: where this machine's toolchains are.

An action's cache key covers its command line and declared inputs, not the
contents of a compiler it calls by path. So every toolchain is named here by
a path that changes with its version (rustup's toolchain directories carry
the version), and Xcode, whose path doesn't, is named by its version and
build in a platform property every Mac action carries. A toolchain upgrade
therefore changes every key it should.

scripts/buck2 runs this before every command. It rewrites the file when
rust-toolchain.toml, the Nix pins, build/tools.json or the worker's core
count is newer than it, or when the selected Xcode isn't the one it names,
so the file follows the pins and an Xcode update without anyone
remembering to.

It also says where actions go. A Mac whose NativeLink is set up with a
remote (`scripts/nativelink.py install --remote ...`, normally the build
host) sends Linux actions to the remote's worker through its own
NativeLink, whose cache is a local layer over the remote's. When the
remote doesn't answer, NativeLink is restarted without it and the tree
turns Linux off
(`amux.linux = false`: no Linux execution platform, and `linux_only` tests
skipped), and back when it answers again. Buck2's daemon remembers what it
uploaded to the cache it was talking to, so a switch also restarts this
tree's daemon. With AMUX_BUCK_MODE set (`just premerge`, which decides
once with `buck-config.py decide`), that is the mode and nothing is asked.

On a Mac with Watchman installed, it also has Buck2 learn of edits through
Watchman rather than its own watcher (file_watcher says why).

A Linux machine sends every action to its own NativeLink on loopback, or,
with AMUX_NATIVELINK naming another (`grpc://host:50051`), to that one: a
CI runner sends them to the build host's over the tailnet.
"""

import ctypes
import json
import os
import platform
import plistlib
import socket
import re
import shutil
import subprocess
import sys
import time
import tomllib
from pathlib import Path
from urllib.parse import urlparse

ROOT = Path(__file__).resolve().parents[1]
# The repository's Python (scripts/py picks one), for its other scripts;
# Windows can't start a shell script, and there this is that one already.
PY = [sys.executable] if os.name == "nt" else [str(ROOT / "scripts/py")]
OUT = ROOT / ".buckconfig.local"
# scripts/nativelink.py's CACHE.
NATIVELINK = (
    Path(os.environ.get("SystemDrive", "C:") + "\\") / "amux/nativelink" if os.name == "nt"
    else Path.home() / "Library/Caches/amux/nativelink"
)
WORKER_CORES = NATIVELINK / "cores"
# What scripts/nativelink.py was installed with (its remote), and the last
# answer from that remote, shared by every tree on the machine.
SETTINGS = NATIVELINK / "settings.json"
REACHABLE = NATIVELINK / "reachable"
REACHABLE_SECONDS = 30
# How long a remote that NativeLink runs in front of may go unanswering before
# it counts as out of reach.
PATIENCE_SECONDS = 30
# Whether NativeLink is running in front of the remote (`remote`) or without
# it (`local`); scripts/nativelink.py's start script writes it.
SERVING = NATIVELINK / "serving"
# How Watchman watches this checkout, which it reads only as it begins to.
WATCHMAN_CONFIG = ROOT / ".watchmanconfig"
INPUTS = [WATCHMAN_CONFIG, ROOT / "rust-toolchain.toml", ROOT / "build/tools.json", ROOT / "flake.lock", ROOT / "nix/toolchain.nix", Path(__file__), WORKER_CORES]


def main_checkout() -> Path | None:
    """The checkout every worktree of this one belongs to."""
    try:
        common = run("git", "-C", str(ROOT), "rev-parse", "--path-format=absolute", "--git-common-dir")
    except (OSError, subprocess.CalledProcessError):
        return None
    return Path(common).parent


def simulator_pool_tree() -> str:
    """Where an Apple test leases its simulator from (build/apple/xctest.py):
    the main checkout, whose .wt.toml defines wt's `iphone` pool, so every
    tree of this Mac names the same one and a test passed in one is a hit in
    the others. None without wt, as on CI."""
    main = main_checkout()
    if main is None or shutil.which("wt") is None and not (Path.home() / ".cargo/bin/wt").exists():
        return ""
    config = main / ".wt.toml"
    if not config.is_file() or "[pool.iphone]" not in config.read_text():
        return ""
    return str(main)


def signing_file() -> Path | None:
    """The untracked file holding the team this Mac signs as
    (docs/RELEASE.md): this tree's, else the main checkout's."""
    for root in (ROOT, main_checkout()):
        if root is not None and (root / "apps/apple/Signing.local.xcconfig").is_file():
            return root / "apps/apple/Signing.local.xcconfig"
    return None


def team() -> str:
    path = signing_file()
    if path is None:
        return ""
    for line in path.read_text().splitlines():
        name, _, value = line.partition("=")
        if name.strip() == "DEVELOPMENT_TEAM":
            return value.strip()
    return ""


def run(*args: str, env: dict | None = None) -> str:
    return subprocess.check_output(args, text=True, env=env).strip()


def sysroot(channel: str) -> str:
    """The pinned stable toolchain's directory: rustup's for the channel, or,
    inside `nix develop` where there is no rustup, the shell's own, which
    nix/toolchain.nix reads from the same rust-toolchain.toml."""
    if shutil.which("rustup") is None:
        try:
            release = re.search(r"^release: (.+)$", run("rustc", "-vV"), re.M)
            if release and release.group(1) == channel:
                return run("rustc", "--print", "sysroot")
        except (OSError, subprocess.CalledProcessError):
            pass
        sys.exit(f"buck-config: no rustup, and no rustc {channel} on PATH; run it inside `nix develop`")
    env = dict(os.environ, RUSTUP_TOOLCHAIN=channel)
    try:
        return run("rustc", "--print", "sysroot", env=env)
    except (OSError, subprocess.CalledProcessError):
        sys.exit(f"buck-config: no Rust toolchain {channel}; run `rustup toolchain install {channel}`")


def worker_cores() -> int:
    cores = WORKER_CORES.read_text().strip() if WORKER_CORES.exists() else ""
    return int(cores) if cores.isdigit() else max(1, (os.cpu_count() or 4) - 3)


def remote() -> str | None:
    try:
        return json.loads(SETTINGS.read_text()).get("remote")
    except (OSError, ValueError):
        return None


def connects(host: str, port: int) -> bool:
    try:
        with socket.create_connection((host, port), timeout=2):
            return True
    except OSError:
        return False


def sandboxed() -> bool:
    """Whether macOS runs this process in a sandbox, as some agents run
    their commands."""
    if platform.system() != "Darwin":
        return False
    return ctypes.CDLL("/usr/lib/system/libsystem_sandbox.dylib").sandbox_check(os.getpid(), None, 0) != 0


def answers(url: str) -> bool:
    """Whether the remote is in reach: the address its worker registers at
    is this machine's, and its NativeLink takes a connection. Remembered for
    a while so a recipe's many Buck2 commands don't each wait on a
    timeout."""
    if sandboxed():
        # A sandbox may refuse every connection off this machine, however
        # well the remote is, and going offline restarts NativeLink under
        # every tree's builds. NativeLink runs outside it and does the
        # reaching, so what it found as it started stands.
        return serving()[0] == "remote"
    try:
        when, was = REACHABLE.read_text().split()
        if time.time() - float(when) < REACHABLE_SECONDS:
            return was == "yes"
    except (OSError, ValueError):
        pass
    address = urlparse(url)
    # A remote that misses gets a second try a moment later. While NativeLink
    # runs in front of it, it gets PATIENCE_SECONDS of them: going offline
    # restarts NativeLink, and every tree's Buck2 daemon as it next runs a
    # command, under whatever they were building, so a tailnet that drops
    # out for some seconds mustn't do it. A remote that is really gone costs
    # that wait once; NativeLink then runs without it, and the commands after
    # find out from two tries.
    give_up = time.monotonic() + (PATIENCE_SECONDS if serving()[0] == "remote" else 0)
    tries = 0
    while True:
        up = workers_address_is_ours() and connects(address.hostname, address.port or 50051)
        tries += 1
        if up or (tries >= 2 and time.monotonic() >= give_up):
            break
        if tries == 2:
            print(f"buck-config: {url} doesn't answer; trying for {PATIENCE_SECONDS} s before building without it", file=sys.stderr)
        time.sleep(1)
    try:
        REACHABLE.write_text(f"{time.time()} {'yes' if up else 'no'}\n")
    except OSError:
        pass
    return up


def linux_endpoint() -> str | None:
    """The NativeLink a Linux machine sends its actions to, when it isn't
    the one on this machine's loopback that .buckconfig names."""
    return os.environ.get("AMUX_NATIVELINK") or None


def mode() -> str:
    """`linux`: a Linux machine, whose actions all run on Linux. On a Mac,
    `remote`: Linux actions go to the remote's worker; `local`: a remote is
    set up but doesn't answer, or the address its worker registers at isn't
    this machine's (the tailnet is down); `solo`: none is set up. Only
    `remote` and `linux` run Linux actions. `local-build`, whatever the
    machine (AMUX_LOCAL_BUILD=1, scripts/release-build.py): a release build,
    every action here with this machine's own toolchains.

    AMUX_BUCK_MODE, when set, is the mode `decide` printed: `just premerge`
    runs many recipes at once, each with Buck2 commands of its own, and
    one that asked again could find the remote gone and switch the mode,
    restarting the daemon, under the others. Should the remote go for good
    mid-run, its Linux actions fail, and the next run finds out."""
    pinned = os.environ.get("AMUX_BUCK_MODE")
    if pinned:
        return pinned
    if platform.system() != "Darwin":
        # The endpoint is part of the mode, so a change rewrites the file
        # and restarts the daemon, which reads endpoints only as it starts.
        endpoint = linux_endpoint()
        return f"linux {endpoint}" if endpoint else "linux"
    url = remote()
    if url is None:
        return "solo builds-here" if builds_here() else "solo"
    return "remote" if answers(url) else "local"


def builds_here() -> bool:
    """Whether the Mac's build actions run in Buck2 itself rather than on
    NativeLink's worker (AMUX_BUILD_HERE=1, CI's macOS runners; docs/CI.md,
    "The macOS jobs"). Their results are still read from and written to
    the cache; tests still run on the worker."""
    return os.environ.get("AMUX_BUILD_HERE") == "1"


def file_watcher() -> str | None:
    """How a Mac's Buck2 daemon learns which files changed: through
    Watchman when it is installed, else (and on Linux and Windows) through
    Buck2's own watcher.

    Buck2's own watcher on macOS takes whatever FSEvents has delivered when
    a command starts and waits for nothing more, so a command run just
    after an edit can miss it. Worse, fseventsd has been seen, on a Mac up
    for some days, to deliver minutes late and to drop events; the daemon
    then builds and tests files as they were, command after command, until
    it is restarted. Watchman answers Buck2 only once it has seen a file it
    wrote itself just before, so every earlier change is in, and
    .watchmanconfig has it watch with kqueue, which doesn't go through
    fseventsd at all."""
    if platform.system() != "Darwin":
        return None
    return "watchman" if shutil.which("watchman") else None


def watch_outdated() -> bool:
    """Whether Watchman already watches this checkout with settings other
    than .watchmanconfig's. Watchman reads that file only when a watch is
    established, so a watch made before the file was there, or before it
    changed, keeps watching through FSEvents, the very thing the file is
    there to avoid, until the watch is made again. False wherever that
    can't be said: no Watchman, none running (`--no-spawn` starts none),
    or no watch of this checkout, whose first watch reads the file."""
    try:
        wanted = json.loads(WATCHMAN_CONFIG.read_text())
        answer = subprocess.run(
            ["watchman", "--no-spawn", "get-config", str(ROOT)],
            capture_output=True, text=True, timeout=10,
        )
        effective = json.loads(answer.stdout)
    except (OSError, ValueError, subprocess.SubprocessError):
        return False
    return "error" not in effective and effective.get("config") != wanted


def rewatch() -> None:
    """Make Watchman's watch of this checkout again, so it reads
    .watchmanconfig. A daemon subscribed to the old watch loses it, so the
    caller restarts the tree's daemon."""
    for command in (["watch-del", str(ROOT)], ["watch-project", str(ROOT)]):
        try:
            subprocess.run(["watchman", "--no-spawn", *command], capture_output=True, timeout=30)
        except (OSError, subprocess.SubprocessError):
            return


def written_file_watcher() -> str | None:
    try:
        for line in OUT.read_text().splitlines():
            if line.strip().startswith("file_watcher = "):
                return line.split("=", 1)[1].strip()
    except OSError:
        pass
    return None


def serving() -> tuple[str | None, float]:
    try:
        return SERVING.read_text().strip(), SERVING.stat().st_mtime
    except OSError:
        return None, 0.0


def restart_nativelink(now: str) -> None:
    """Start NativeLink again so its start script picks the rendering that
    fits (with the remote or without), and wait until it answers."""
    subprocess.run(["launchctl", "kickstart", "-k", f"gui/{os.getuid()}/sh.amux.nativelink"], capture_output=True)
    deadline = time.time() + 20
    while time.time() < deadline:
        try:
            with socket.create_connection(("127.0.0.1", 50051), timeout=1):
                break
        except OSError:
            time.sleep(0.2)
    print(
        "buck-config: restarted NativeLink "
        + ("in front of the remote; Linux actions wait until its worker registers (up to a minute)" if now == "remote" else "without the remote"),
        file=sys.stderr,
    )


def workers_address_is_ours() -> bool:
    try:
        host = json.loads(SETTINGS.read_text())["workers"].rsplit(":", 1)[0]
    except (OSError, ValueError, KeyError):
        return False
    return f"inet {host} " in subprocess.run(["/sbin/ifconfig"], capture_output=True, text=True).stdout


def current_mode() -> str | None:
    try:
        for line in OUT.read_text().splitlines():
            if line.startswith("# mode: "):
                return line.removeprefix("# mode: ")
    except OSError:
        pass
    return None


def stale() -> bool:
    if not OUT.exists():
        return True
    written = OUT.stat().st_mtime
    inputs = INPUTS + [path for path in [signing_file()] if path]
    if any(path.exists() and path.stat().st_mtime > written for path in inputs):
        return True
    # Not by time: an update keeps the times the files had in Apple's
    # archive, older than the file written before it.
    xcode = selected_xcode()
    return xcode is not None and xcode != written_xcode()


# xcode-select's choice, when DEVELOPER_DIR doesn't override it.
XCODE_SELECT_LINK = Path("/var/db/xcode_select_link")


def selected_xcode() -> str | None:
    """The selected Xcode as `xcodebuild -version` names it, read from the
    app's version.plist: asking xcodebuild takes a quarter of a second, and
    this runs before every Buck2 command. None off a Mac, or when the
    selection is the Command Line Tools, which carry no such file."""
    if platform.system() != "Darwin":
        return None
    developer = os.environ.get("DEVELOPER_DIR") or (
        os.readlink(XCODE_SELECT_LINK) if XCODE_SELECT_LINK.is_symlink()
        else "/Applications/Xcode.app/Contents/Developer"
    )
    contents = Path(developer) / "Contents" if developer.endswith(".app") else Path(developer).parent
    try:
        info = plistlib.loads((contents / "version.plist").read_bytes())
        return f"Xcode {info['CFBundleShortVersionString']} Build version {info['ProductBuildVersion']}"
    except (OSError, KeyError, plistlib.InvalidFileException):
        return None


def written_xcode() -> str | None:
    try:
        for line in OUT.read_text().splitlines():
            if line.strip().startswith("xcode = "):
                return line.split("=", 1)[1].strip()
    except OSError:
        pass
    return None


def write(mode: str) -> None:
    channel = tomllib.loads((ROOT / "rust-toolchain.toml").read_text())["toolchain"]["channel"]
    # A Windows machine builds nothing itself: Windows targets compile on a
    # Linux worker with the Windows toolchain (nix/windows.nix), so no
    # action names a compiler of its own. Nor does a Linux machine's: its
    # actions all name the Nix toolchain's (build/toolchains/nix.bzl), as a
    # Mac's Linux actions do, which share their keys with the build host's,
    # so CI's Linux gate needs no Rust of its own.
    builds_nothing = platform.system() in ("Windows", "Linux")
    toolchain_dir = "" if builds_nothing else sysroot(channel)
    lines = [
        "# Written by scripts/buck-config.py; not committed. It is rewritten",
        "# when the pinned toolchains change, or where actions go does.",
        f"# mode: {mode}",
        "[rust]",
        f"  toolchain_dir = {toolchain_dir}",
    ]
    host = {"Darwin": "macos", "Linux": "linux", "Windows": "windows"}[platform.system()]
    if host == "windows" and platform.machine().lower() in ("arm64", "aarch64"):
        # An Arm64 Windows machine's worker runs Arm64 actions only, so an x64
        # default would leave every test it runs queued with no worker to take it.
        host = "windows-arm64"
    lines += [
        # The cores this machine's NativeLink worker offers
        # (scripts/nativelink.py), all of which a test that uses every core
        # reserves; and whether a Linux worker is in reach.
        "[amux]",
        f"  worker_cores = {worker_cores()}",
        f"  linux = {'true' if linux(mode) else 'false'}",
        f"  build_here = {'true' if mode.endswith(' builds-here') else 'false'}",
        # The platform this machine's own builds and tests are for
        # (build/platforms/defs.bzl's host_target): Buck2 runs as x64 on an
        # Arm64 Windows machine, so its own idea of the host says x64.
        f"  host = {host}",
    ]
    if mode.startswith("linux "):
        endpoint = mode.removeprefix("linux ")
        lines += ["[buck2_re_client]"] + [
            f"  {key} = {endpoint}" for key in ("engine_address", "action_cache_address", "cas_address")
        ]
    buck2 = []
    if mode.endswith(" builds-here"):
        # The prelude leaves most actions' cache upload to this default, and
        # an action Buck2 runs itself is otherwise never kept.
        buck2.append("  default_allow_cache_upload = true")
    if file_watcher():
        buck2.append(f"  file_watcher = {file_watcher()}")
    if buck2:
        lines += ["[buck2]", *buck2]
    lines += [
        # A target that doesn't name its own platform is a development
        # build, as it ships, for this machine.
        "[parser]",
        "  target_platform_detector_spec = "
        f"target:root//...->root//build/platforms:{host}-shipping-dev "
        "target:prelude//...->prelude//platforms:default "
        "target:toolchains//...->prelude//platforms:default",
    ]
    if platform.system() == "Darwin":
        # The same reading stale() compares, so the two can't disagree.
        version = selected_xcode() or run("xcodebuild", "-version").replace("\n", " ")
        lines += [
            "[apple]",
            f"  xcode = {version}",
            # The team an Apple build names in its entitlements, and the
            # simulator pool its tests lease from (build/apple.bzl).
            f"  team = {team()}",
            # Where the selected Xcode keeps the phone's SDKs, for C built
            # for them (build/toolchains/BUCK).
            f"  iphoneos_sdk = {run('xcrun', '--sdk', 'iphoneos', '--show-sdk-path')}",
            f"  iphonesimulator_sdk = {run('xcrun', '--sdk', 'iphonesimulator', '--show-sdk-path')}",
            f"  simulator_pool_tree = {simulator_pool_tree()}",
        ]
    OUT.write_text("\n".join(lines) + "\n")


def linux(mode: str) -> bool:
    """Whether actions in this mode can run on Linux."""
    return mode == "remote" or mode.split(" ")[0] == "linux"


def skipped(patterns: list[str]) -> None:
    """With no Linux worker in reach, name the `linux-only` targets among
    `patterns` that a run therefore skipped."""
    if linux(mode()):
        return
    buck2 = run(*PY, str(ROOT / "scripts/buck-tools.py"), "path", "buck2")
    query = subprocess.run(
        [buck2, "uquery", f"attrfilter(labels, linux-only, set({' '.join(patterns)}))"],
        cwd=ROOT, capture_output=True, text=True,
    )
    targets = query.stdout.split()
    if targets:
        why = f"{remote()} is out of reach" if remote() else "no Linux worker is set up (scripts/nativelink.py install --remote)"
        print(f"skipped, since {why}: {' '.join(targets)} (linux-only: they run only on a Linux worker)", file=sys.stderr)


def main() -> None:
    if sys.argv[1:2] == ["skipped"]:
        skipped(sys.argv[2:])
        return
    if sys.argv[1:2] == ["linux"]:
        # Exit 0 when Linux actions have a worker in reach (`just premerge`
        # builds the Windows binaries on one).
        sys.exit(0 if linux(mode()) else 1)
    if sys.argv[1:2] == ["decide"]:
        # Settle the mode now and print it, for AMUX_BUCK_MODE.
        print(configure())
        return
    configure()


def configure() -> str:
    """Make this tree's configuration, NativeLink and daemon fit the mode,
    and return it."""
    was = current_mode()
    now = mode()
    # NativeLink serves every tree on the machine, so whichever tree sees
    # the change first restarts it; not again within a minute of a start,
    # in case its start script and this disagree about the remote.
    running, since = serving()
    if now in ("remote", "local") and running is not None and running != now and time.time() - since > 60:
        restart_nativelink(now)
    watcher_was, watcher = written_file_watcher(), file_watcher()
    xcode_was = written_xcode()
    rewatched = False
    if now != was or stale() or watcher != watcher_was:
        write(now)
        # Asked only as the configuration is written (the watcher switched,
        # or .watchmanconfig changed), as asking Watchman takes a tenth of a
        # second.
        rewatched = watcher == "watchman" and watch_outdated()
        if rewatched:
            rewatch()
    if was is not None and now != was:
        # The running daemon still holds the old endpoints.
        kill_daemon()
        print(f"buck-config: actions now go {DESCRIBE[now.split(' ')[0]]}; restarted this tree's Buck2 daemon", file=sys.stderr)
    elif was is not None and watcher != watcher_was:
        # A daemon makes its watcher as it starts and keeps it.
        kill_daemon()
        print(f"buck-config: Buck2 now learns of edits through {watcher or 'its own watcher'}; restarted this tree's Buck2 daemon", file=sys.stderr)
    elif rewatched:
        # Its subscription went with the old watch.
        kill_daemon()
        print("buck-config: Watchman watched this tree with old settings; watched it again and restarted this tree's Buck2 daemon", file=sys.stderr)
    elif xcode_was is not None and written_xcode() != xcode_was:
        # A running daemon keeps the execution platforms it resolved, the
        # Xcode property among them, and would key actions by the old Xcode.
        kill_daemon()
        print(f"buck-config: Xcode is now {written_xcode()}; restarted this tree's Buck2 daemon", file=sys.stderr)
    if watcher is None and platform.system() == "Darwin" and not os.environ.get("CI"):
        print(
            "buck-config: Watchman isn't installed, so Buck2 can build a file as it was before an edit"
            ' (docs/BUILD.md, "How Buck2 sees edits"); install it with `brew install watchman`',
            file=sys.stderr,
        )
    if now == "local":
        print(f"buck-config: {remote()} is out of reach: Linux actions are off and linux-only tests are skipped", file=sys.stderr)
    return now


def kill_daemon() -> None:
    buck2 = run(*PY, str(ROOT / "scripts/buck-tools.py"), "path", "buck2")
    subprocess.run([buck2, "kill"], cwd=ROOT, capture_output=True)


DESCRIBE = {
    "linux": "to this machine's NativeLink, or the one AMUX_NATIVELINK names",
    "remote": "to this Mac's worker, and Linux ones to the remote's",
    "local": "to this Mac's worker only (the remote doesn't answer)",
    "solo": "to this Mac's worker only (build actions in Buck2 itself with AMUX_BUILD_HERE=1)",
}


if __name__ == "__main__":
    main()
