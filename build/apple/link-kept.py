"""Links a Mac program from what keep-link.py kept of its compile on Linux,
and gathers its symbols into a `.dSYM`. What ships carries none."""

import argparse
import json
import os
import subprocess
import tarfile
import tempfile
from pathlib import Path


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--kept", required=True)
    parser.add_argument("--out", required=True)
    parser.add_argument("--dsym", required=True)
    arguments = parser.parse_args()
    out, dsym = Path(arguments.out).resolve(), Path(arguments.dsym).resolve()
    with tempfile.TemporaryDirectory() as scratch:
        with tarfile.open(arguments.kept) as tar:
            tar.extractall(scratch, filter="data")
        link = json.loads((Path(scratch) / "arguments").read_text())

        def run(command: list[str], timeout: int) -> None:
            # The program's UUID is a digest of the link's output, its map of
            # the objects included: their names from here and no times, so
            # the same objects link to the same bytes wherever it runs.
            subprocess.run(command, check=True, cwd=scratch, timeout=timeout,
                           env=os.environ | {"ZERO_AR_DATE": "1"})

        run(["xcrun", "--sdk", "macosx", "clang", *link,
             "-Wl,-oso_prefix,.", "-o", str(out)], 1800)
        # While the objects are still here to read.
        run(["xcrun", "dsymutil", str(out), "-o", str(dsym)], 1800)
        run(["xcrun", "strip", str(out)], 300)


if __name__ == "__main__":
    main()
