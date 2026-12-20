#!/usr/bin/env python3
"""Manage `forge`: the lightweight REAPI v2 daemon Buck2 talks to.

    forge.py install [--cores N] [--background] [--cas-gib N] [--upstream URL] [--binary PATH]
        Install and start `forge proxy` as a launchd agent (macOS) or
        scheduled task (Windows). Zero inbound ports, zero dual configs.
    forge.py uninstall
        Stop and remove the launchd agent or scheduled task (keeps cache).
    forge.py status
        Exit 0 if `forge` answers on 127.0.0.1:50051.
    forge.py run [--cores N] [--background] [--cas-gib N] [--upstream URL] [--binary PATH]
        Run `forge proxy` in the foreground, for debugging.
    forge.py ci-macos DIR [--binary PATH] [--cores N] [--cas-gib N]
        Run `forge ci` in the foreground on a Blacksmith / macOS CI runner
        backed by Hetzner Object Storage (`FORGE_S3_*`).
    forge.py ci-windows DIR [--binary PATH] [--cores N] [--cas-gib N]
        Run `forge ci` in the foreground on a Windows CI runner backed by
        Hetzner Object Storage, writing its ephemeral listen port to DIR/port.
    forge.py set-env DIR KEY=VALUE [KEY=VALUE...]
        Atomically update DIR/runtime-env (read per action by `forge ci`
        without restarting the daemon, e.g. AMUX_SIMULATOR_UDID).
    forge.py systemd-unit [--binary PATH] [--data-dir DIR] [--cores N] [--cas-gib N] [--listen ADDR]
        Print a ready-to-install systemd service unit for `nova`.
"""

from __future__ import annotations

import argparse
import json
import os
import plistlib
import re
import shutil
import socket
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
PY = [sys.executable] if os.name == "nt" else [str(ROOT / "scripts/py")]
WINDOWS = os.name == "nt"
LABEL = "sh.amux.forge"
TASK = "amux Forge"
CACHE = (
    Path(os.environ.get("SystemDrive", "C:") + "\\") / "amux/forge"
    if WINDOWS
    else Path.home() / "Library/Caches/amux/forge"
)
INSTALLED_BIN = CACHE / "bin" / ("forge.exe" if WINDOWS else "forge")
SETTINGS = CACHE / "settings.json"
CORES_FILE = CACHE / "cores"
PLIST = Path.home() / f"Library/LaunchAgents/{LABEL}.plist"
LOG = CACHE / "forge.log" if WINDOWS else Path.home() / "Library/Logs/amux/forge.log"

# Windows system variables every child process needs to start and run tools/sockets.
WINDOWS_PASS_ENV = [
    "PATH", "PATHEXT", "SystemRoot", "SystemDrive", "windir", "ComSpec", "OS",
    "NUMBER_OF_PROCESSORS", "PROCESSOR_ARCHITECTURE", "ProgramData", "ProgramFiles",
    "ProgramFiles(x86)", "ProgramW6432", "CommonProgramFiles", "APPDATA", "LOCALAPPDATA",
    "USERPROFILE", "HOMEDRIVE", "HOMEPATH", "USERNAME", "COMPUTERNAME", "TEMP", "TMP",
    "AMUX_TEST_THREADS",
]
WINDOWS_WHOLE_WORKER = 4


def default_cas_gib() -> int:
    return 40 if WINDOWS else 80


def local_test_threads(cores: int, total_cores: int | None = None) -> int:
    """Per-binary test-runner.py thread cap so concurrent test binaries do not
    oversubscribe the host CPU while compiles stay free to use all slots."""
    cpus = total_cores if total_cores is not None else (os.cpu_count() or cores)
    return max(1, min(4, cpus // max(1, cores)))


def settings() -> dict:
    try:
        return json.loads(SETTINGS.read_text())
    except (OSError, ValueError):
        return {}


def remember(upstream: str | None, cas_gib: int | None) -> tuple[str | None, int]:
    saved = settings()
    if upstream == "none":
        saved.pop("upstream", None)
    elif upstream is not None:
        saved["upstream"] = upstream
    if cas_gib is not None:
        saved["cas_gib"] = cas_gib
    CACHE.mkdir(parents=True, exist_ok=True)
    SETTINGS.write_text(json.dumps(saved, indent=2) + "\n")
    return saved.get("upstream"), int(saved.get("cas_gib", default_cas_gib()))


def tool_bin(base: Path = CACHE) -> Path:
    """Directory holding only modern python3 (scripts/py) and tmux beyond OS tools."""
    bin_dir = base / "tools"
    bin_dir.mkdir(parents=True, exist_ok=True)
    python = subprocess.check_output(
        [str(ROOT / "scripts/py"), "-c", "import sys, os; print(os.path.realpath(sys.executable))"],
        text=True,
    ).strip()
    tools = {"python3": python}
    if tmux := shutil.which("tmux"):
        tools["tmux"] = os.path.realpath(tmux)
    for name, target in tools.items():
        link = bin_dir / name
        if not link.is_symlink() or os.readlink(link) != target:
            link.unlink(missing_ok=True)
            link.symlink_to(target)
    return bin_dir


def background_entrypoint() -> Path:
    script = CACHE / "tools" / "background"
    script.parent.mkdir(parents=True, exist_ok=True)
    script.write_text('#!/bin/sh\nexec /usr/sbin/taskpolicy -b "$@"\n')
    script.chmod(0o755)
    return script


def resolve_binary(explicit: Path | None, install_copy: bool = False) -> Path:
    """Locates `forge`: explicit path, installed copy, PATH, or builds via Buck2."""
    if explicit is not None:
        src = explicit.resolve()
        if not src.is_file():
            sys.exit(f"forge: binary not found: {src}")
    elif INSTALLED_BIN.is_file() and not install_copy:
        return INSTALLED_BIN
    elif found := shutil.which("forge"):
        src = Path(found).resolve()
    else:
        built = subprocess.check_output(
            [str(ROOT / "scripts/built"), "//crates/forge:forge-bin"],
            cwd=ROOT,
            text=True,
        ).strip()
        src = Path(built).resolve()

    if install_copy and src != INSTALLED_BIN:
        INSTALLED_BIN.parent.mkdir(parents=True, exist_ok=True)
        tmp = INSTALLED_BIN.with_suffix(".tmp")
        shutil.copy2(src, tmp)
        if not WINDOWS:
            tmp.chmod(0o755)
        tmp.replace(INSTALLED_BIN)
        return INSTALLED_BIN
    return src


def proxy_command(
    binary: Path,
    data_dir: Path,
    cores: int,
    cas_gib: int,
    upstream: str | None,
    background: bool,
    path_env: str,
) -> list[str]:
    args = [
        str(binary),
        "proxy",
        "--listen", "127.0.0.1:50051",
        "--data-dir", str(data_dir),
        "--cas-gib", str(cas_gib),
        "--cores", str(cores),
    ]
    if upstream:
        args += ["--upstream", upstream]
    if background and not WINDOWS:
        args += ["--entrypoint", str(background_entrypoint())]
    if WINDOWS:
        for key in WINDOWS_PASS_ENV:
            if key != "AMUX_TEST_THREADS":
                args += ["--pass-env", key]
    else:
        args += ["--env", f"PATH={path_env}"]
    args += ["--env", f"AMUX_TEST_THREADS={local_test_threads(cores)}"]
    return args


def answering(port: int = 50051) -> bool:
    try:
        with socket.create_connection(("127.0.0.1", port), timeout=1):
            return True
    except OSError:
        return False


def launchctl(*args: str, check: bool = True) -> None:
    subprocess.run(["launchctl", *args], check=check, capture_output=not check)


def stop_launchd(domain: str) -> None:
    launchctl("bootout", f"{domain}/{LABEL}", check=False)
    for _ in range(100):
        loaded = subprocess.run(
            ["launchctl", "print", f"{domain}/{LABEL}"], capture_output=True
        ).returncode == 0
        if not loaded:
            return
        time.sleep(0.1)
    sys.exit(f"forge: launchd still holds {LABEL} after 10 s")


def install(cores: int, background: bool, upstream: str | None, cas_gib: int, binary_arg: Path | None) -> None:
    CACHE.mkdir(parents=True, exist_ok=True)
    CORES_FILE.write_text(f"{cores}\n")
    bin_path = resolve_binary(binary_arg, install_copy=True)
    if WINDOWS:
        cmd = proxy_command(bin_path, CACHE, cores, cas_gib, upstream, False, "")
        start_cmd = CACHE / "start.cmd"
        quoted = subprocess.list2cmdline(cmd)
        start_cmd.write_text(
            "@echo off\r\nrem Written by scripts/forge.py.\r\n"
            f'{quoted} >> "{LOG}" 2>&1\r\n'
        )
        powershell(f"""
$ErrorActionPreference = 'Stop'
$action = New-ScheduledTaskAction -Execute 'cmd.exe' -Argument '/c "{start_cmd}"'
$trigger = New-ScheduledTaskTrigger -AtStartup
$user = [Security.Principal.WindowsIdentity]::GetCurrent().Name
$principal = New-ScheduledTaskPrincipal -UserId $user -LogonType S4U -RunLevel Limited
$settings = New-ScheduledTaskSettingsSet -ExecutionTimeLimit ([TimeSpan]::Zero) `
    -RestartCount 9999 -RestartInterval (New-TimeSpan -Minutes 1) `
    -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -MultipleInstances IgnoreNew
Register-ScheduledTask -TaskName '{TASK}' -Action $action -Trigger $trigger -Principal $principal `
    -Settings $settings -Force | Out-Null
Stop-ScheduledTask -TaskName '{TASK}' -ErrorAction SilentlyContinue
Get-Process forge -ErrorAction SilentlyContinue | Stop-Process -Force
Start-ScheduledTask -TaskName '{TASK}'
""")
        print(f"forge: running as scheduled task '{TASK}', {cores} cores, log {LOG}")
        return

    path_env = f"{tool_bin()}:/usr/bin:/bin:/usr/sbin:/sbin"
    cmd = proxy_command(bin_path, CACHE, cores, cas_gib, upstream, background, path_env)
    LOG.parent.mkdir(parents=True, exist_ok=True)
    PLIST.parent.mkdir(parents=True, exist_ok=True)
    plist = {
        "Label": LABEL,
        "ProgramArguments": cmd,
        "RunAtLoad": True,
        "KeepAlive": True,
        "StandardOutPath": str(LOG),
        "StandardErrorPath": str(LOG),
        "ExitTimeOut": 5,
        # macOS launchd defaults to 256 open files; concurrent Buck2 streams,
        # CAS I/O, and parallel build workers need the same headroom as nova.
        "SoftResourceLimits": {"NumberOfFiles": 65536},
        "HardResourceLimits": {"NumberOfFiles": 65536},
    }
    PLIST.write_bytes(plistlib.dumps(plist))
    domain = f"gui/{os.getuid()}"
    stop_launchd(domain)
    launchctl("bootstrap", domain, str(PLIST))
    print(f"forge: running under launchd as {LABEL}, {cores} cores, log {LOG}")
    if upstream:
        print(f"forge: forwarding Linux actions outbound to {upstream}")
    exempted = CACHE / "exempted-binary"
    if not exempted.exists() or exempted.read_text().strip() != str(bin_path):
        print(
            "forge: if Gatekeeper slows first runs, grant Developer Tools exemption to "
            f"{bin_path} under System Settings > Privacy & Security > Developer Tools."
        )
        exempted.write_text(f"{bin_path}\n")


def uninstall() -> None:
    if WINDOWS:
        powershell(f"""
Stop-ScheduledTask -TaskName '{TASK}' -ErrorAction SilentlyContinue
Get-Process forge -ErrorAction SilentlyContinue | Stop-Process -Force
Unregister-ScheduledTask -TaskName '{TASK}' -Confirm:$false -ErrorAction SilentlyContinue
""")
        print(f"forge: stopped; cache under {CACHE} kept")
        return
    stop_launchd(f"gui/{os.getuid()}")
    PLIST.unlink(missing_ok=True)
    print(f"forge: stopped; cache under {CACHE} kept")


def powershell(script: str) -> None:
    subprocess.run(["powershell.exe", "-NoProfile", "-NonInteractive", "-Command", script], check=True)


def set_env(data_dir: Path, pairs: list[str]) -> None:
    """Atomically merges KEY=VALUE pairs into DIR/runtime-env (JSON)."""
    data_dir.mkdir(parents=True, exist_ok=True)
    env_path = data_dir / "runtime-env"
    current: dict[str, str] = {}
    if env_path.is_file():
        try:
            loaded = json.loads(env_path.read_text())
            if isinstance(loaded, dict):
                current = {str(k): str(v) for k, v in loaded.items()}
        except ValueError:
            pass
    for pair in pairs:
        if "=" not in pair:
            sys.exit(f"forge set-env: expected KEY=VALUE, got {pair!r}")
        key, val = pair.split("=", 1)
        current[key] = val
    fd, tmp_name = tempfile.mkstemp(dir=data_dir, prefix=".runtime-env.")
    try:
        with os.fdopen(fd, "w") as handle:
            json.dump(current, handle, sort_keys=True)
            handle.write("\n")
        os.replace(tmp_name, env_path)
    except BaseException:
        Path(tmp_name).unlink(missing_ok=True)
        raise


def ci_macos(data_dir: Path, binary_arg: Path | None, cas_gib: int, cores: int) -> None:
    if sys.platform != "darwin":
        sys.exit("forge: `ci-macos` is for macOS CI runners")
    data_dir.mkdir(parents=True, exist_ok=True)
    CACHE.mkdir(parents=True, exist_ok=True)
    CORES_FILE.write_text(f"{cores}\n")
    bin_path = resolve_binary(binary_arg)
    path_env = f"{tool_bin(data_dir)}:/usr/bin:/bin:/usr/sbin:/sbin"
    cmd = [
        str(bin_path),
        "ci",
        "--listen", "127.0.0.1:50051",
        "--data-dir", str(data_dir),
        "--cas-gib", str(cas_gib),
        "--cores", str(cores),
        "--env", f"PATH={path_env}",
        "--env-file", str(data_dir / "runtime-env"),
    ]
    if threads := os.environ.get("AMUX_TEST_THREADS"):
        cmd += ["--env", f"AMUX_TEST_THREADS={threads}"]
    sys.exit(subprocess.call(cmd))


def ci_windows(data_dir: Path, binary_arg: Path | None, cas_gib: int, cores: int) -> None:
    if sys.platform != "win32":
        sys.exit("forge: `ci-windows` is for Windows CI runners")
    data_dir.mkdir(parents=True, exist_ok=True)
    bin_path = resolve_binary(binary_arg)
    cmd = [
        str(bin_path),
        "ci",
        "--listen", "127.0.0.1:0",
        "--port-file", str(data_dir / "port"),
        "--data-dir", str(data_dir),
        "--cas-gib", str(cas_gib),
        "--cores", str(max(cores, WINDOWS_WHOLE_WORKER)),
        "--env-file", str(data_dir / "runtime-env"),
    ]
    for key in WINDOWS_PASS_ENV:
        if key in ("TEMP", "TMP") and (val := os.environ.get(key)):
            # Expand 8.3 short paths (e.g. `RUNNER~1` -> `runneradmin`) so
            # test tempdirs match canonicalized Windows paths.
            try:
                val = str(Path(val).resolve())
            except OSError:
                pass
            cmd += ["--env", f"{key}={val}"]
        else:
            cmd += ["--pass-env", key]
    sys.exit(subprocess.call(cmd))


def render_systemd_unit(
    binary: str,
    data_dir: str,
    listen: str,
    cores: int,
    cas_gib: int,
    path_env: str,
) -> str:
    return f"""[Unit]
Description=forge REAPI v2 cache and Linux worker
After=network-online.target tailscaled.service
Wants=network-online.target

[Service]
Type=simple
User=build
Group=build
ExecStart={binary} server \\
    --listen {listen} \\
    --data-dir {data_dir} \\
    --cas-gib {cas_gib} \\
    --cores {cores} \\
    --env PATH={path_env}
Restart=always
RestartSec=2
LimitNOFILE=65536

[Install]
WantedBy=multi-user.target
"""


def platform_runtime_deps() -> list[str]:
    """Lists every binary target referenced in `env` by `platform`-labelled tests,
    expanding `amux_binaries` groups to their underlying cross-compilable binaries."""
    buck2 = str(ROOT / "scripts/buck2")
    raw = subprocess.check_output(
        [buck2, "uquery", "--output-attribute=^env$", "attrfilter(labels, platform, //crates/...)"],
        text=True,
    )
    locs = sorted(set(re.findall(r"\$\(location ([^)]+)\)", raw)))
    if not locs:
        return []
    expr = "set(" + " ".join(locs) + ")"
    bins_map = json.loads(
        subprocess.check_output(
            [buck2, "uquery", "--output-attribute=^binaries$", expr],
            text=True,
        )
    )
    out: list[str] = []
    for target in locs:
        entry = bins_map.get(target, {})
        if "binaries" in entry:
            out.extend(entry["binaries"].values())
        else:
            out.append(target)
    return sorted(set(out))


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "command",
        choices=[
            "install",
            "uninstall",
            "status",
            "run",
            "ci-macos",
            "ci-windows",
            "set-env",
            "systemd-unit",
            "platform-runtime-deps",
        ],
    )
    parser.add_argument("args", nargs="*", help="Command-specific positional arguments (DIR, KEY=VALUE...)")
    parser.add_argument("--binary", type=Path, default=None, help="Path to the forge binary")
    parser.add_argument("--cores", type=int, default=None)
    parser.add_argument("--background", action="store_true")
    parser.add_argument("--upstream", default=None, help="Upstream forge URI (http://nova:50051) or `none`")
    parser.add_argument("--cas-gib", type=int, default=None)
    parser.add_argument("--data-dir", default="/var/lib/forge", help="systemd-unit: data directory")
    parser.add_argument("--listen", default="0.0.0.0:50051", help="systemd-unit: listen address")
    parser.add_argument(
        "--path-env",
        default="/nix/var/nix/profiles/default/bin:/usr/local/bin:/usr/bin:/bin",
        help="systemd-unit: PATH injected into Linux actions",
    )
    ns = parser.parse_args()

    if ns.command == "platform-runtime-deps":
        for target in platform_runtime_deps():
            print(target)
        return

    if ns.command == "systemd-unit":
        print(
            render_systemd_unit(
                binary=str(ns.binary or "/usr/local/bin/forge"),
                data_dir=ns.data_dir,
                listen=ns.listen,
                cores=ns.cores or 16,
                cas_gib=ns.cas_gib or 200,
                path_env=ns.path_env,
            ),
            end="",
        )
        return

    if ns.command == "set-env":
        if len(ns.args) < 2:
            parser.error("set-env requires DIR and at least one KEY=VALUE pair")
        set_env(Path(ns.args[0]), ns.args[1:])
        return

    if ns.command == "ci-macos":
        if len(ns.args) != 1:
            parser.error("ci-macos requires DIR")
        ci_macos(Path(ns.args[0]), ns.binary, ns.cas_gib or 40, ns.cores or os.cpu_count() or 6)
        return

    if ns.command == "ci-windows":
        if len(ns.args) != 1:
            parser.error("ci-windows requires DIR")
        ci_windows(Path(ns.args[0]), ns.binary, ns.cas_gib or 40, ns.cores or os.cpu_count() or 4)
        return

    if ns.command == "uninstall":
        uninstall()
        return

    if ns.command == "status":
        if answering():
            print("forge: answering on 127.0.0.1:50051")
        else:
            sys.exit("forge: nothing answers on 127.0.0.1:50051; run `scripts/py scripts/forge.py install`")
        return

    cores = (
        max(ns.cores or os.cpu_count() or 1, WINDOWS_WHOLE_WORKER)
        if WINDOWS
        else (ns.cores or max(1, (os.cpu_count() or 4) - 3))
    )
    if ns.cas_gib is not None and ns.cas_gib < 1:
        parser.error("--cas-gib must be at least 1")
    upstream, cas_gib = remember(ns.upstream, ns.cas_gib)
    if ns.command == "install":
        install(cores, ns.background, upstream, cas_gib, ns.binary)
    else:
        bin_path = resolve_binary(ns.binary)
        path_env = "" if WINDOWS else f"{tool_bin()}:/usr/bin:/bin:/usr/sbin:/sbin"
        cmd = proxy_command(bin_path, CACHE, cores, cas_gib, upstream, ns.background, path_env)
        os.execv(cmd[0], cmd)


if __name__ == "__main__":
    main()
