#!/usr/bin/env python3
"""Put the store frames and the feature graphic on the Google Play listing.

`just play-store` composes seven 1260x2240 frames and a 1024x500 feature
graphic; this replaces the en-US listing's phone screenshots and feature
graphic with them, in order, through the Play Developer API. A listing belongs
to the app and not to a version, so this needs no release: the pictures show
once Google has reviewed them. The listing's words and icon are left alone.

  --dry-run   check the pictures, say what the listing holds, and change
              nothing.

Everything is one edit, which Play applies whole: a run that fails partway
leaves the listing as it was.
"""

from __future__ import annotations

import argparse
from pathlib import Path
import struct
import sys

sys.path.insert(0, str(Path(__file__).parent))
from googleplay import PlayPublisher, Refusal  # noqa: E402

REPO_ROOT = Path(__file__).resolve().parents[3]
PICTURES = Path.home() / ".local/state/amux-marketing" / REPO_ROOT.name / "play-store"
LOCALE = "en-US"
# What `just play-store` writes: each kind of picture the listing holds, its
# files in order, and their size.
KINDS = {
    "phoneScreenshots": ([f"{i}.png" for i in range(1, 8)], (1260, 2240)),
    "featureGraphic": (["feature-graphic.png"], (1024, 500)),
}


def png_size(path: Path) -> tuple[int, int]:
    if not path.is_file():
        raise Refusal(f"no picture at {path}; `just play-store` composes them")
    head = path.read_bytes()[:24]
    if head[:8] != b"\x89PNG\r\n\x1a\n" or len(head) < 24:
        raise Refusal(f"{path} is not a PNG")
    return struct.unpack(">II", head[16:24])


def pictures(folder: Path) -> dict[str, list[Path]]:
    """The folder's pictures by kind, each of the size its kind has."""
    found = {}
    for kind, (names, size) in KINDS.items():
        found[kind] = [folder / name for name in names]
        for path in found[kind]:
            if (actual := png_size(path)) != size:
                raise Refusal(f"{path} is {actual[0]}x{actual[1]}, not {size[0]}x{size[1]}")
    return found


def put(publisher: PlayPublisher, found: dict[str, list[Path]], *, dry_run: bool, say=print) -> None:
    with publisher.edit(commit=not dry_run) as edit_id:
        for kind, paths in found.items():
            held = len(publisher.list_images(edit_id, LOCALE, kind))
            if dry_run:
                say(f"would replace the {LOCALE} listing's {held} {kind} with {len(paths)}")
                continue
            publisher.replace_images(edit_id, LOCALE, kind, paths)
            say(f"replaced the {LOCALE} listing's {held} {kind} with {len(paths)}")
        if not dry_run:
            publisher.validate_edit(edit_id)
    if not dry_run:
        say("sent to Google Play, which shows them once it has reviewed them")


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("folder", nargs="?", type=Path, default=PICTURES)
    parser.add_argument("--dry-run", action="store_true")
    args = parser.parse_args(argv)
    try:
        found = pictures(args.folder)
        put(PlayPublisher(), found, dry_run=args.dry_run)
    except Refusal as refusal:
        print(f"android screenshots: {refusal}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
