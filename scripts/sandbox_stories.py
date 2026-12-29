"""The sandbox stories on a real provider's machines (docs/SANDBOXES.md).

    just live sandbox-stories pack [--arm] <relay's certificate> <pack.tgz> [<shop>]
    just live sandbox-stories run <file> <story>

`pack` makes what each machine takes to run, to be served over HTTPS where
the machines reach it. Nothing in it is secret. <shop> is a repository for the
stories' agents to work in, where it is not the usual one. `run` runs one story by what
<file> names (`Real` in crates/net-harness/tests/support/ground.rs).
"""

import argparse
import json
import os
import re
import shlex
import shutil
import subprocess
import sys
import tarfile
import tempfile
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
BUCK2 = REPO / "scripts/buck2"
# Buck2's Linux programs name a loader only a machine with Nix has.
NIX_LOADER = re.compile(rb"/nix/store/[^\0]*/ld-linux-x86-64\.so\.2\0")
LOADER = b"/lib64/ld-linux-x86-64.so.2"
# How long one story may take: each machine takes minutes to start, sleep and
# wake, and a story stopped by force leaves its machines behind.
STORY_SECS = 480
CONFIG = """host_name = "sandbox"
updates = "manual"
keep_awake = false
telemetry = false
[agent]
grace_secs = 20
drain_secs = 5
"""


def linux_program(target: str, to: Path, built_as: str) -> None:
    subprocess.run(
        [BUCK2, "build", target, "--out", to]
        + ["--target-platforms", f"root//build/platforms:{built_as}"],
        cwd=REPO,
        check=True,
    )
    program = to.read_bytes()
    named = NIX_LOADER.search(program)
    if named:
        loader = LOADER.ljust(len(named.group(0)), b"\0")
        program = program.replace(named.group(0), loader)
    to.unlink()
    to.write_bytes(program)
    to.chmod(0o755)


def shop(folder: Path) -> None:
    """The repository the stories' agents work in."""
    (folder / ".agents").mkdir(parents=True)
    (folder / ".agents/setup").write_text("echo ready > node_modules\n")
    (folder / ".gitignore").write_text("node_modules\n")
    ada = ["-c", "user.name=Ada", "-c", "user.email=ada@example.com"]
    for git in (
        ["init", "--quiet", "--initial-branch=main"],
        ["add", "."],
        [*ada, "commit", "--quiet", "--no-gpg-sign", "-m", "A shop"],
    ):
        subprocess.run(["git", *git], cwd=folder, check=True)


def pack(certificate: Path, to: Path, repository: Path | None, arm: bool) -> None:
    with tempfile.TemporaryDirectory() as made:
        folder = Path(made)
        fake = "//crates/provider-fakes:fake-provider"
        if arm:
            # Only what is released is linked for ARM Linux.
            released = "//crates/amux:linux-release[binary]"
            linux_program(released, folder / "amux", "linux-arm64-shipping-release")
            linux_program(fake, folder / "fake-provider", "linux-arm64-testing-release")
        else:
            linux_program("//crates/amux:amux", folder / "amux", "linux-testing-dev")
            linux_program(fake, folder / "fake-provider", "linux-testing-dev")
        shutil.copy(certificate, folder / "relay-ca.pem")
        (folder / "config.toml").write_text(CONFIG)
        if repository:
            shutil.copytree(repository, folder / "origins/acme/shop.git")
        else:
            shop(folder / "origins/acme/shop.git")
        with tarfile.open(to, "w:gz", compresslevel=3) as tar:
            for part in sorted(folder.iterdir()):
                tar.add(part, part.name)
    print(f"packed {to} ({to.stat().st_size >> 20} MB)")


def with_probes(words: list[str], folder: Path) -> list[str]:
    """`words` with the programs that this computer's own agents are run
    through beside those every story starts, all in `folder`."""
    names = ("claude-probe", "codex-probe", "acp-probe")
    targets = [f"//crates/qualification:{name}" for name in names]
    built = subprocess.run(
        [BUCK2, "build", *targets, "--show-full-output"]
        + ["--target-platforms", "root//build/platforms:macos-testing-dev"],
        cwd=REPO,
        check=True,
        stdout=subprocess.PIPE,
        text=True,
    ).stdout
    for line in built.splitlines():
        target, program = line.split(maxsplit=1)
        name = re.search(r":([a-z-]+)", target)
        (folder / name.group(1)).symlink_to(program)
    at = next(n for n, word in enumerate(words) if word.startswith("TESTNET_BINARIES="))
    for program in Path(words[at].split("=", 1)[1]).iterdir():
        (folder / program.name).symlink_to(program)
    return [*words[:at], f"TESTNET_BINARIES={folder}", *words[at + 1 :]]


def run(real: Path, story: str) -> int:
    named = json.loads(real.read_text())
    certificate = named.get("relay_ca")
    waits = sum(named.get("asleep_secs", [])) + named.get("works_secs", 0)
    command = subprocess.run(
        [BUCK2, "run", "//crates/net-harness:sandbox_stories_live", "--emit-shell"]
        + ["--", story if "::" in story else f"spec_sandboxes::{story}"],
        cwd=REPO,
        check=True,
        stdout=subprocess.PIPE,
        text=True,
    ).stdout
    # Past the runner, whose limits are for machines that are folders, and
    # which shows what a story says only where it failed.
    words = shlex.split(command)
    words = words[: words.index("python3")] + words[words.index("--") + 1 :]
    env = os.environ | {
        "AMUX_TEST_SANDBOXES": str(real.resolve()),
        # Whoever runs this has a name in theirs, which would go along.
        "GIT_CONFIG_GLOBAL": os.devnull,
    }
    if certificate:
        env["AMUX_CLOUD_TLS_CA"] = certificate
    within = STORY_SECS + waits
    with tempfile.TemporaryDirectory() as made:
        if named.get("real_devices"):
            words = with_probes(words, Path(made))
        words.append("--nocapture")
        return subprocess.run(words, cwd=REPO, env=env, timeout=within, check=False).returncode


def main() -> int:
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawTextHelpFormatter
    )
    does = parser.add_subparsers(dest="does", required=True)
    packing = does.add_parser("pack")
    packing.add_argument("--arm", action="store_true", help="for the machines of a Mac")
    packing.add_argument("certificate", type=Path)
    packing.add_argument("to", type=Path)
    packing.add_argument("shop", type=Path, nargs="?")
    running = does.add_parser("run")
    running.add_argument("file", type=Path)
    running.add_argument("story")
    asked = parser.parse_args()
    if asked.does == "pack":
        pack(asked.certificate, asked.to.resolve(), asked.shop, asked.arm)
        return 0
    return run(asked.file, asked.story)


if __name__ == "__main__":
    sys.exit(main())
