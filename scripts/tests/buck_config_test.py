"""Tests for scripts/buck-config.py: mode selection from forge settings and
env overrides, Watchman watcher config, and Xcode version staleness."""

import importlib.util
import json
import os
import tempfile
import unittest
from pathlib import Path
from unittest import mock

SCRIPTS = Path(__file__).resolve().parent.parent


def load(name: str):
    spec = importlib.util.spec_from_file_location(name.replace("-", "_"), SCRIPTS / f"{name}.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


buck_config = load("buck-config")


class ModeTest(unittest.TestCase):
    def setUp(self):
        cache = tempfile.TemporaryDirectory(prefix="buck-config-")
        self.addCleanup(cache.cleanup)
        self.settings = Path(cache.name) / "settings.json"
        patch = mock.patch.object(buck_config, "SETTINGS", self.settings)
        patch.start()
        self.addCleanup(patch.stop)

    def test_pinned_mode_is_used_without_reading_settings(self):
        with (
            mock.patch.dict(os.environ, {"AMUX_BUCK_MODE": "remote"}, clear=True),
            mock.patch.object(buck_config, "upstream", side_effect=AssertionError("read settings")),
        ):
            self.assertEqual(buck_config.mode(), "remote")
            self.assertTrue(buck_config.linux(buck_config.mode()))

    def test_macos_mode_follows_upstream_and_overrides(self):
        with mock.patch.object(buck_config.platform, "system", lambda: "Darwin"):
            with mock.patch.dict(os.environ, {}, clear=True):
                self.assertEqual(buck_config.mode(), "local")
                self.assertFalse(buck_config.linux(buck_config.mode()))

            self.settings.write_text(json.dumps({"upstream": "http://nova:50051"}))
            with mock.patch.dict(os.environ, {}, clear=True):
                self.assertEqual(buck_config.mode(), "remote")
                self.assertTrue(buck_config.linux(buck_config.mode()))

            with mock.patch.dict(os.environ, {"FORGE_OFFLINE": "1"}, clear=True):
                self.assertEqual(buck_config.mode(), "local")
                self.assertFalse(buck_config.linux(buck_config.mode()))

            with mock.patch.dict(os.environ, {"CI": "true"}, clear=True):
                self.assertEqual(buck_config.mode(), "local")

            with mock.patch.dict(os.environ, {"FORGE_LINUX": "1"}, clear=True):
                self.assertEqual(buck_config.mode(), "remote")

    def test_endpoint_override_appends_to_mode(self):
        with (
            mock.patch.object(buck_config.platform, "system", lambda: "Windows"),
            mock.patch.dict(os.environ, {"FORGE_ENDPOINT": "grpc://127.0.0.1:41234"}, clear=True),
        ):
            self.assertEqual(buck_config.mode(), "linux grpc://127.0.0.1:41234")
            self.assertTrue(buck_config.linux(buck_config.mode()))


class FileWatcherTest(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory(prefix="buck-config-")
        self.addCleanup(directory.cleanup)
        self.out = Path(directory.name) / ".buckconfig.local"
        for name, value in {
            "OUT": self.out,
            "mode": lambda: "local",
            "stale": lambda: False,
            "write": self.write,
            "kill_daemon": lambda: self.kills.append("kill"),
            "watch_outdated": lambda: self.outdated,
            "rewatch": lambda: self.kills.append("rewatch"),
        }.items():
            patch = mock.patch.object(buck_config, name, value)
            patch.start()
            self.addCleanup(patch.stop)
        self.kills = []
        self.writes = 0
        self.outdated = False

    def write(self, mode):
        self.writes += 1
        lines = [f"# mode: {mode}"]
        if buck_config.file_watcher():
            lines += ["[buck2]", f"  file_watcher = {buck_config.file_watcher()}"]
        self.out.write_text("\n".join(lines) + "\n")

    def on(self, system, watchman):
        return (
            mock.patch.object(buck_config.platform, "system", lambda: system),
            mock.patch.object(buck_config.shutil, "which", lambda name: "/bin/watchman" if watchman and name == "watchman" else None),
        )

    def test_a_mac_with_watchman_uses_it(self):
        system, which = self.on("Darwin", watchman=True)
        with system, which:
            self.assertEqual(buck_config.file_watcher(), "watchman")

    def test_a_mac_without_watchman_and_other_systems_keep_buck2s_own(self):
        for host, watchman in (("Darwin", False), ("Linux", True), ("Windows", True)):
            system, which = self.on(host, watchman)
            with system, which:
                self.assertIsNone(buck_config.file_watcher(), host)

    def test_a_tree_that_starts_using_watchman_restarts_its_daemon_once(self):
        self.out.write_text("# mode: local\n")
        system, which = self.on("Darwin", watchman=True)
        with system, which, mock.patch("sys.stderr"):
            buck_config.configure()
            self.assertEqual(buck_config.written_file_watcher(), "watchman")
            self.assertEqual((self.writes, len(self.kills)), (1, 1))
            buck_config.configure()
            self.assertEqual((self.writes, len(self.kills)), (1, 1))

    def test_a_first_configuration_restarts_nothing(self):
        system, which = self.on("Darwin", watchman=True)
        with system, which, mock.patch("sys.stderr"):
            buck_config.configure()
        self.assertEqual((self.writes, len(self.kills)), (1, 0))

    def test_an_outdated_watch_is_made_again_before_the_daemon_restarts_once(self):
        self.outdated = True
        self.out.write_text("# mode: local\n")
        system, which = self.on("Darwin", watchman=True)
        with system, which, mock.patch("sys.stderr"):
            buck_config.configure()
        self.assertEqual((self.writes, self.kills), (1, ["rewatch", "kill"]))

    def test_a_first_configuration_over_an_outdated_watch_makes_it_again(self):
        self.outdated = True
        system, which = self.on("Darwin", watchman=True)
        with system, which, mock.patch("sys.stderr"):
            buck_config.configure()
        self.assertEqual((self.writes, self.kills), (1, ["rewatch", "kill"]))

    def test_without_watchman_its_watch_is_not_asked_about(self):
        self.outdated = True
        system, which = self.on("Darwin", watchman=False)
        with system, which, mock.patch("sys.stderr"):
            buck_config.configure()
        self.assertEqual(self.kills, [])


class WatchOutdatedTest(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory(prefix="buck-config-")
        self.addCleanup(directory.cleanup)
        config = Path(directory.name) / ".watchmanconfig"
        config.write_text('{"watcher": "kqueue", "ignore_dirs": ["target"]}')
        patch = mock.patch.object(buck_config, "WATCHMAN_CONFIG", config)
        patch.start()
        self.addCleanup(patch.stop)

    def answering(self, stdout=None, error=None):
        def run(*args, **kwargs):
            if error:
                raise error
            return mock.Mock(stdout=stdout, returncode=0)
        return mock.patch.object(buck_config.subprocess, "run", run)

    def test_a_watch_with_other_settings_is_outdated(self):
        with self.answering('{"version": "1", "config": {}}'):
            self.assertTrue(buck_config.watch_outdated())

    def test_a_watch_with_the_files_settings_is_not(self):
        with self.answering('{"version": "1", "config": {"watcher": "kqueue", "ignore_dirs": ["target"]}}'):
            self.assertFalse(buck_config.watch_outdated())

    def test_no_watch_no_server_and_no_watchman_say_nothing(self):
        for answer in (
            self.answering('{"version": "1", "error": "directory is not watched"}'),
            self.answering("unable to talk to your watchman"),
            self.answering(error=FileNotFoundError("watchman")),
        ):
            with answer:
                self.assertFalse(buck_config.watch_outdated())


class XcodeTest(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory(prefix="buck-config-xcode-")
        self.addCleanup(scratch.cleanup)
        self.root = Path(scratch.name)
        self.out = self.root / ".buckconfig.local"
        for name, value in [("OUT", self.out), ("INPUTS", []),
                            ("XCODE_SELECT_LINK", self.root / "xcode_select_link")]:
            patch = mock.patch.object(buck_config, name, value)
            patch.start()
            self.addCleanup(patch.stop)
        for target, name, value in [(buck_config, "signing_file", lambda: None),
                                    (buck_config.platform, "system", lambda: "Darwin")]:
            patch = mock.patch.object(target, name, value)
            patch.start()
            self.addCleanup(patch.stop)

    def xcode(self, version: str, build: str) -> Path:
        contents = self.root / f"Xcode-{version}.app/Contents"
        (contents / "Developer").mkdir(parents=True)
        (contents / "version.plist").write_bytes(buck_config.plistlib.dumps(
            {"CFBundleShortVersionString": version, "ProductBuildVersion": build}))
        return contents / "Developer"

    def test_a_different_selected_xcode_makes_the_file_stale(self):
        self.out.write_text("[apple]\n  xcode = Xcode 26.6 Build version 17F113\n")
        self.xcode_select_link_to(self.xcode("27.2", "27B52"))
        self.assertEqual(buck_config.selected_xcode(), "Xcode 27.2 Build version 27B52")
        self.assertTrue(buck_config.stale())

    def test_the_xcode_it_names_keeps_it(self):
        self.out.write_text("[apple]\n  xcode = Xcode 27.2 Build version 27B52\n")
        self.xcode_select_link_to(self.xcode("27.2", "27B52"))
        self.assertFalse(buck_config.stale())

    def test_developer_dir_overrides_the_selection_and_may_name_the_app(self):
        self.xcode_select_link_to(self.xcode("26.6", "17F113"))
        developer = self.xcode("27.2", "27B52")
        for value in [str(developer), str(developer.parent.parent)]:
            with mock.patch.dict(os.environ, {"DEVELOPER_DIR": value}):
                self.assertEqual(buck_config.selected_xcode(), "Xcode 27.2 Build version 27B52")

    def test_the_command_line_tools_say_nothing(self):
        self.out.write_text("[apple]\n  xcode = Xcode 26.6 Build version 17F113\n")
        tools = self.root / "CommandLineTools"
        tools.mkdir()
        self.xcode_select_link_to(tools)
        self.assertIsNone(buck_config.selected_xcode())
        self.assertFalse(buck_config.stale())

    def test_a_new_xcode_restarts_the_daemon_once(self):
        kills = []
        written = lambda mode: self.out.write_text(
            f"# mode: {mode}\n[apple]\n  xcode = {buck_config.selected_xcode()}\n")
        for name, value in [("mode", lambda: "local"),
                            ("file_watcher", lambda: None), ("write", written),
                            ("kill_daemon", lambda: kills.append("kill"))]:
            patch = mock.patch.object(buck_config, name, value)
            patch.start()
            self.addCleanup(patch.stop)
        self.out.write_text("# mode: local\n[apple]\n  xcode = Xcode 26.6 Build version 17F113\n")
        self.xcode_select_link_to(self.xcode("27.2", "27B52"))
        with mock.patch("sys.stderr"):
            buck_config.configure()
            self.assertEqual(buck_config.written_xcode(), "Xcode 27.2 Build version 27B52")
            self.assertEqual(kills, ["kill"])
            buck_config.configure()
        self.assertEqual(kills, ["kill"])

    def xcode_select_link_to(self, developer: Path) -> None:
        patch = mock.patch.dict(os.environ)
        patch.start()
        self.addCleanup(patch.stop)
        os.environ.pop("DEVELOPER_DIR", None)
        buck_config.XCODE_SELECT_LINK.symlink_to(developer)


if __name__ == "__main__":
    unittest.main()
