#!/usr/bin/env python3
"""Write this worktree's .buckconfig.local: where this machine's toolchains are.

An action's cache key covers its command line and declared inputs, not the
contents of a compiler it calls by path. So every toolchain is named here by
a path that changes with its version (rustup's toolchain directories carry
the version), and Xcode, whose path doesn't, is named by its version and
build in a platform property every Mac action carries. A toolchain upgrade
therefore changes every key it should.

scripts/buck2 runs this before every command. It rewrites the file when
rust-toolchain.toml, the Nix pins, build/tools.json, forge's settings or
worker core count are newer than it, or when the selected Xcode isn't the
one it names, so the file follows the pins and an Xcode update without anyone
remembering to.

Every host talks to its local `forge` daemon on loopback (`127.0.0.1:50051`
in `.buckconfig`, or `FORGE_ENDPOINT` for an ephemeral port such as
`windows-test`). On macOS with an upstream configured (`scripts/forge.py
install --upstream http://nova:50051`), `forge proxy` forwards Linux actions
outbound to `nova` with zero inbound ports and without ever restarting or
killing Buck2 when offline. Set `FORGE_OFFLINE=1` to skip `linux-only`
tests on macOS without attempting Linux actions.

On a Mac with Watchman installed, it also has Buck2 learn of edits through
Watchman rather than its own watcher (file_watcher says why).
"""

from __future__ import annotations

import json
import os
import platform
import plistlib
import re
import shutil
import subprocess
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
# The repository's Python (scripts/py picks one), for its other scripts;
# Windows can't start a shell script, and there this is that one already.
PY = [sys.executable] if os.name == "nt" else [str(ROOT / "scripts/py")]
OUT = ROOT / ".buckconfig.local"
# scripts/forge.py's CACHE.
RE_CACHE = (
    Path(os.environ.get("SystemDrive", "C:") + "\\") / "amux/forge" if os.name == "nt"
    else Path.home() / "Library/Caches/amux/forge"
)
WORKER_CORES = RE_CACHE / "cores"
SETTINGS = RE_CACHE / "settings.json"
# How Watchman watches this checkout, which it reads only as it begins to.
WATCHMAN_CONFIG = ROOT / ".watchmanconfig"
INPUTS = [
    WATCHMAN_CONFIG,
    ROOT / "rust-toolchain.toml",
    ROOT / "build/tools.json",
    ROOT / "flake.lock",
    ROOT / "nix/toolchain.nix",
    Path(__file__),
    WORKER_CORES,
    SETTINGS,
]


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


def upstream() -> str | None:
    try:
        return json.loads(SETTINGS.read_text()).get("upstream")
    except (OSError, ValueError):
        return None


def re_endpoint() -> str | None:
    """Explicit REAPI endpoint override (e.g. `grpc://127.0.0.1:<port>` on
    Windows CI), when it is not `.buckconfig`'s default loopback 50051."""
    return os.environ.get("FORGE_ENDPOINT") or None


def mode() -> str:
    """Where actions go:
      - `linux` (non-Darwin hosts): every build/Linux action runs on Linux
        (locally on `nova` or forwarded via `forge` on Windows).
      - `remote` (macOS with an upstream configured or `FORGE_LINUX=1`):
        host actions run on this Mac's `forge` worker; Linux actions forward
        outbound to upstream.
      - `local` (macOS without an upstream, on CI, or with `FORGE_OFFLINE=1`):
        host actions only; `linux-only` tests are skipped.
    An optional ` <endpoint>` suffix carries `FORGE_ENDPOINT` so changing
    endpoints rewrites `.buckconfig.local` and restarts the Buck2 daemon.
    """
    pinned = os.environ.get("AMUX_BUCK_MODE")
    if pinned:
        return pinned
    endpoint = re_endpoint()
    if platform.system() != "Darwin":
        base = "linux"
    elif os.environ.get("FORGE_OFFLINE") == "1":
        base = "local"
    elif os.environ.get("FORGE_LINUX") == "1":
        base = "remote"
    elif os.environ.get("CI"):
        base = "local"
    else:
        base = "remote" if upstream() else "local"
    return f"{base} {endpoint}" if endpoint else base


def file_watcher() -> str | None:
    """How a Mac's Buck2 daemon learns which files changed: through
    Watchman when it is installed, else (and on Linux and Windows) through
    Buck2's own watcher."""
    if platform.system() != "Darwin":
        return None
    return "watchman" if shutil.which("watchman") else None


def watch_outdated() -> bool:
    """Whether Watchman already watches this checkout with settings other
    than .watchmanconfig's."""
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
    if xcode is not None and xcode != written_xcode():
        return True
    text = OUT.read_text()
    if "[rust]" in text:
        has_local_prelude = (ROOT / "prelude").is_dir()
        wrote_bundled_prelude = "prelude = bundled" in text
        if has_local_prelude == wrote_bundled_prelude:
            return True
    return False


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


def write(current: str) -> None:
    channel = tomllib.loads((ROOT / "rust-toolchain.toml").read_text())["toolchain"]["channel"]
    # Windows and Linux build through the Nix Linux/Windows toolchains, so no
    # action names a local rustup sysroot.
    builds_nothing = platform.system() in ("Windows", "Linux")
    toolchain_dir = "" if builds_nothing else sysroot(channel)
    lines = [
        "# Written by scripts/buck-config.py; not committed. It is rewritten",
        "# when the pinned toolchains or forge settings change.",
        f"# mode: {current}",
        "[rust]",
        f"  toolchain_dir = {toolchain_dir}",
    ]
    host = {"Darwin": "macos", "Linux": "linux", "Windows": "windows"}[platform.system()]
    if host == "windows" and platform.machine().lower() in ("arm64", "aarch64"):
        host = "windows-arm64"
    lines += [
        # The cores this machine's forge worker offers (scripts/forge.py),
        # all of which a whole-worker test reserves; and whether a Linux
        # execution platform is enabled.
        "[amux]",
        f"  worker_cores = {worker_cores()}",
        f"  linux = {'true' if linux(current) else 'false'}",
        # The platform this machine's own builds and tests are for
        # (build/platforms/defs.bzl's host_target).
        f"  host = {host}",
    ]
    parts = current.split(" ", 1)
    if len(parts) == 2:
        endpoint = parts[1]
        lines += ["[buck2_re_client]"] + [
            f"  {key} = {endpoint}" for key in ("engine_address", "action_cache_address", "cas_address")
        ]
    if not (ROOT / "prelude").is_dir():
        # Use buck2's bundled prelude everywhere except when a local LF
        # `prelude/` tree was unpacked (Windows CI, where buck2.exe embeds
        # CRLF prelude files that would otherwise diverge from Linux/macOS).
        lines += ["[external_cells]", "  prelude = bundled"]
    if file_watcher():
        lines += ["[buck2]", f"  file_watcher = {file_watcher()}"]
    lines += [
        "[parser]",
        "  target_platform_detector_spec = "
        f"target:root//...->root//build/platforms:{host}-shipping-dev "
        "target:prelude//...->prelude//platforms:default "
        "target:toolchains//...->prelude//platforms:default",
    ]
    if platform.system() == "Darwin":
        version = selected_xcode() or run("xcodebuild", "-version").replace("\n", " ")
        lines += [
            "[apple]",
            f"  xcode = {version}",
            f"  team = {team()}",
            f"  iphoneos_sdk = {run('xcrun', '--sdk', 'iphoneos', '--show-sdk-path')}",
            f"  iphonesimulator_sdk = {run('xcrun', '--sdk', 'iphonesimulator', '--show-sdk-path')}",
            f"  simulator_pool_tree = {simulator_pool_tree()}",
        ]
    OUT.write_text("\n".join(lines) + "\n")


def linux(current: str) -> bool:
    """Whether actions in this mode can run on Linux."""
    return current.split(" ", 1)[0] in ("linux", "remote")


def skipped(patterns: list[str]) -> None:
    """With Linux execution off, name the `linux-only` targets among `patterns`
    that a run therefore skipped."""
    if linux(mode()):
        return
    buck2 = run(*PY, str(ROOT / "scripts/buck-tools.py"), "path", "buck2")
    query = subprocess.run(
        [buck2, "uquery", f"attrfilter(labels, linux-only, set({' '.join(patterns)}))"],
        cwd=ROOT, capture_output=True, text=True,
    )
    targets = query.stdout.split()
    if targets:
        why = (
            "FORGE_OFFLINE=1"
            if os.environ.get("FORGE_OFFLINE") == "1"
            else "no Linux upstream is configured (scripts/forge.py install --upstream http://nova:50051)"
        )
        print(f"skipped, since {why}: {' '.join(targets)} (linux-only: they run only on a Linux worker)", file=sys.stderr)


def main() -> None:
    if sys.argv[1:2] == ["skipped"]:
        skipped(sys.argv[2:])
        return
    if sys.argv[1:2] == ["linux"]:
        sys.exit(0 if linux(mode()) else 1)
    if sys.argv[1:2] == ["decide"]:
        print(configure())
        return
    configure()


def configure() -> str:
    """Ensure `.buckconfig.local` matches the host toolchains and `forge`
    mode, restarting only this tree's Buck2 daemon when a startup-only setting
    (mode/endpoint, file_watcher, Watchman config, or Xcode version) changed."""
    was = current_mode()
    now = mode()
    watcher_was, watcher = written_file_watcher(), file_watcher()
    xcode_was = written_xcode()
    rewatched = False
    if now != was or stale() or watcher != watcher_was:
        write(now)
        rewatched = watcher == "watchman" and watch_outdated()
        if rewatched:
            rewatch()
    if was is not None and now != was:
        kill_daemon()
        print(f"buck-config: actions now go {DESCRIBE[now.split(' ', 1)[0]]}; restarted this tree's Buck2 daemon", file=sys.stderr)
    elif was is not None and watcher != watcher_was:
        kill_daemon()
        print(f"buck-config: Buck2 now learns of edits through {watcher or 'its own watcher'}; restarted this tree's Buck2 daemon", file=sys.stderr)
    elif rewatched:
        kill_daemon()
        print("buck-config: Watchman watched this tree with old settings; watched it again and restarted this tree's Buck2 daemon", file=sys.stderr)
    elif xcode_was is not None and written_xcode() != xcode_was:
        kill_daemon()
        print(f"buck-config: Xcode is now {written_xcode()}; restarted this tree's Buck2 daemon", file=sys.stderr)
    if watcher is None and platform.system() == "Darwin" and not os.environ.get("CI"):
        print(
            "buck-config: Watchman isn't installed, so Buck2 can build a file as it was before an edit"
            ' (docs/BUILD.md, "How Buck2 sees edits"); install it with `brew install watchman`',
            file=sys.stderr,
        )
    return now


def kill_daemon() -> None:
    buck2 = run(*PY, str(ROOT / "scripts/buck-tools.py"), "path", "buck2")
    subprocess.run([buck2, "kill"], cwd=ROOT, capture_output=True)


DESCRIBE = {
    "linux": "to forge (Linux/Windows worker)",
    "remote": "to this Mac's forge proxy (forwarding Linux actions upstream)",
    "local": "to this Mac's forge worker only (Linux actions off)",
}


if __name__ == "__main__":
    main()
