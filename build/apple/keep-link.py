"""Stands in for the linker where a Mac program is compiled on Linux: keeps
what rustc would have linked, for `link-kept` in apple.py to link on a Mac.

rustc calls it as it calls clang. It writes one tar at `-o`: every file the
link reads, numbered in the order given, and `arguments`, the link's own
arguments with those files at their names in the tar. Times and owners are
left out, so the same inputs make the same bytes.
"""

import io
import json
import sys
import tarfile
from pathlib import Path


def expanded(arguments: list[str]) -> list[str]:
    out = []
    for argument in arguments:
        if argument.startswith("@"):
            lines = Path(argument[1:]).read_text().splitlines()
            out += expanded([line.strip().strip('"') for line in lines if line.strip()])
        else:
            out.append(argument)
    return out


def main() -> None:
    given = iter(expanded(sys.argv[1:]))
    kept: list[tuple[str, Path]] = []
    arguments = []
    output = None
    for argument in given:
        if argument == "-o":
            output = next(given)
        elif argument in ("-isysroot", "-L"):
            # The Mac has its own SDK, and rustc names every library that
            # isn't the system's by its path.
            next(given)
        elif argument.startswith("-L"):
            continue
        elif not argument.startswith("-") and Path(argument).is_file():
            name = f"{len(kept):04}-{Path(argument).name}"
            kept.append((name, Path(argument)))
            arguments.append(name)
        else:
            arguments.append(argument)
    assert output, "the link names no output"
    with tarfile.open(output, "w") as tar:
        def add(name: str, data: bytes) -> None:
            entry = tarfile.TarInfo(name)
            entry.size = len(data)
            tar.addfile(entry, io.BytesIO(data))
        add("arguments", json.dumps(arguments).encode())
        for name, path in kept:
            add(name, path.read_bytes())


if __name__ == "__main__":
    main()
