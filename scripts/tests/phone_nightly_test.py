"""Which phone apps a nightly builds (scripts/phone_nightly.py)."""

import contextlib
import importlib.util
import io
import os
from pathlib import Path
import tempfile
import unittest
from unittest import mock

SCRIPTS = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("phone_nightly", SCRIPTS / "phone_nightly.py")
phone_nightly = importlib.util.module_from_spec(spec)
spec.loader.exec_module(phone_nightly)


class Plan(unittest.TestCase):
    def planned(self, scheduled: str, uploaded: dict[str, str]) -> list[str]:
        """What a run plans when both apps are made from `new`."""
        with tempfile.TemporaryDirectory() as folder:
            output = Path(folder) / "output"
            with (
                mock.patch.dict(os.environ, {"GITHUB_OUTPUT": str(output), "INPUT_SCHEDULED": scheduled}),
                mock.patch.object(phone_nightly, "load_android"),
                mock.patch.object(phone_nightly, "made_from", return_value="new"),
                mock.patch.object(phone_nightly, "last_uploaded", side_effect=uploaded.get),
                contextlib.redirect_stdout(io.StringIO()),
            ):
                phone_nightly.plan()
            return output.read_text().splitlines()

    def test_a_scheduled_run_leaves_out_the_app_the_testers_have(self):
        self.assertEqual(
            self.planned("true", {"iphone": "new", "android": "old"}),
            ["iphone=false", "iphone-source=new", "android=true", "android-source=new"],
        )

    def test_with_nothing_on_record_both_are_built(self):
        self.assertIn("iphone=true", self.planned("true", {"iphone": "", "android": ""}))

    def test_a_run_started_by_hand_builds_both(self):
        planned = self.planned("false", {"iphone": "new", "android": "new"})
        self.assertIn("iphone=true", planned)
        self.assertIn("android=true", planned)


if __name__ == "__main__":
    unittest.main()
