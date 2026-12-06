"""The listing's pictures go up whole and in order, or not at all."""

import importlib.util
import json
from pathlib import Path
import struct
import sys
import tempfile
import unittest

TOOLS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(TOOLS))
from googleplay import PlayPublisher, Refusal  # noqa: E402

spec = importlib.util.spec_from_file_location("android_screenshots", TOOLS / "android-screenshots.py")
shots = importlib.util.module_from_spec(spec)
spec.loader.exec_module(shots)


def png(size: tuple[int, int], mark: str) -> bytes:
    return b"\x89PNG\r\n\x1a\n" + struct.pack(">I4sII", 13, b"IHDR", *size) + mark.encode()


class Play:
    """Google Play, as far as one edit of the listing goes."""

    def __init__(self, fail_on: str = "") -> None:
        self.calls: list[str] = []
        self.uploaded: list[tuple[str, bytes]] = []
        self.fail_on = fail_on

    def send(self, request, timeout: int) -> dict:
        path = request.full_url.split("/sh.amux.android", 1)[1]
        call = f"{request.get_method()} {path}"
        self.calls.append(call)
        if self.fail_on and self.fail_on in call:
            raise Refusal("refused")
        if path.endswith("?uploadType=media"):
            self.uploaded.append((path.split("/")[-1].split("?")[0], request.data))
        if call == "POST /edits":
            return {"id": "e1"}
        if request.get_method() == "GET":
            return json.loads('{"images": [{"id": "1"}, {"id": "2"}]}')
        return {}


class AndroidScreenshotsTest(unittest.TestCase):
    def setUp(self) -> None:
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.folder = Path(temporary.name)
        for names, size in shots.KINDS.values():
            for name in names:
                (self.folder / name).write_bytes(png(size, name))

    def put(self, play: Play, dry_run: bool = False) -> list[str]:
        said: list[str] = []
        publisher = PlayPublisher(token="t", send=play.send)
        shots.put(publisher, shots.pictures(self.folder), dry_run=dry_run, say=said.append)
        return said

    def test_the_frames_replace_the_listings_in_order_in_one_edit(self) -> None:
        play = Play()
        self.put(play)
        frames = [data for kind, data in play.uploaded if kind == "phoneScreenshots"]
        self.assertEqual(frames, [(self.folder / f"{i}.png").read_bytes() for i in range(1, 8)])
        self.assertEqual([kind for kind, _ in play.uploaded][7:], ["featureGraphic"])
        self.assertLess(play.calls.index("DELETE /edits/e1/listings/en-US/phoneScreenshots"),
                        play.calls.index("POST /edits/e1/listings/en-US/phoneScreenshots?uploadType=media"))
        self.assertEqual(play.calls[-2:], ["POST /edits/e1:validate", "POST /edits/e1:commit"])

    def test_a_dry_run_changes_nothing(self) -> None:
        play = Play()
        said = self.put(play, dry_run=True)
        self.assertIn("would replace the en-US listing's 2 phoneScreenshots with 7", said)
        self.assertEqual(play.uploaded, [])
        # The edit itself is thrown away.
        self.assertEqual([c for c in play.calls if not c.startswith("GET")], ["POST /edits", "DELETE /edits/e1"])

    def test_a_failed_upload_throws_the_edit_away(self) -> None:
        play = Play(fail_on="featureGraphic?uploadType")
        with self.assertRaises(Refusal):
            self.put(play)
        self.assertEqual(play.calls[-1], "DELETE /edits/e1")

    def test_a_missing_or_wrongly_sized_picture_is_refused(self) -> None:
        (self.folder / "3.png").write_bytes(png((1320, 2868), "iphone"))
        with self.assertRaisesRegex(Refusal, "1320x2868, not 1260x2240"):
            shots.pictures(self.folder)
        (self.folder / "3.png").unlink()
        with self.assertRaisesRegex(Refusal, "just play-store"):
            shots.pictures(self.folder)


if __name__ == "__main__":
    unittest.main()
