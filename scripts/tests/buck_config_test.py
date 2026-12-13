"""When a Mac's tree calls the build host out of reach (scripts/buck-config.py):
only after it misses twice in a row, or for half a minute while NativeLink
runs in front of it, and never while `just premerge` has decided for it. A
listener stands in for the build host's NativeLink, and a directory of the
test's own for the answer the trees share."""

import importlib.util
import os
import socket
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


class AnswersTest(unittest.TestCase):
    def setUp(self):
        cache = tempfile.TemporaryDirectory(prefix="buck-config-")
        self.addCleanup(cache.cleanup)
        self.serving = Path(cache.name) / "serving"
        # The pauses between tries are not waited for: they move a clock of
        # the test's own.
        self.sleeps = []
        for target, name, value in [
            (buck_config, "REACHABLE", Path(cache.name) / "reachable"),
            (buck_config, "SERVING", self.serving),
            (buck_config, "workers_address_is_ours", lambda: True),
            (buck_config, "sandboxed", lambda: False),
            (buck_config.time, "sleep", self.sleeps.append),
            (buck_config.time, "monotonic", lambda: sum(self.sleeps)),
        ]:
            patch = mock.patch.object(target, name, value)
            patch.start()
            self.addCleanup(patch.stop)

    def listener(self) -> str:
        remote = socket.socket()
        remote.bind(("127.0.0.1", 0))
        remote.listen()
        self.addCleanup(remote.close)
        return f"grpc://127.0.0.1:{remote.getsockname()[1]}"

    def closed_port(self) -> str:
        probe = socket.socket()
        probe.bind(("127.0.0.1", 0))
        port = probe.getsockname()[1]
        probe.close()
        return f"grpc://127.0.0.1:{port}"

    def test_a_remote_that_takes_the_connection_answers(self):
        self.assertTrue(buck_config.answers(self.listener()))
        self.assertEqual(self.sleeps, [])
        self.assertEqual(buck_config.REACHABLE.read_text().split()[1], "yes")

    def test_one_lost_connection_is_not_out_of_reach(self):
        real = socket.create_connection
        tries = []

        def drops_the_first(address, timeout):
            tries.append(address)
            if len(tries) == 1:
                raise TimeoutError("timed out")
            return real(address, timeout=timeout)

        with mock.patch.object(buck_config.socket, "create_connection", drops_the_first):
            self.assertTrue(buck_config.answers(self.listener()))
        self.assertEqual(len(tries), 2)
        self.assertEqual(self.sleeps, [1])
        self.assertEqual(buck_config.REACHABLE.read_text().split()[1], "yes")

    def test_two_misses_in_a_row_are(self):
        self.assertFalse(buck_config.answers(self.closed_port()))
        self.assertEqual(self.sleeps, [1])
        self.assertEqual(buck_config.REACHABLE.read_text().split()[1], "no")

    def test_a_remote_in_use_may_drop_out_for_some_seconds(self):
        self.serving.write_text("remote\n")
        url = self.listener()
        real = buck_config.connects
        back = lambda *address: sum(self.sleeps) >= 20 and real(*address)
        with mock.patch.object(buck_config, "connects", back):
            self.assertTrue(buck_config.answers(url))
        self.assertEqual(sum(self.sleeps), 20)
        self.assertEqual(buck_config.REACHABLE.read_text().split()[1], "yes")

    def test_so_may_the_tailnet(self):
        self.serving.write_text("remote\n")
        with mock.patch.object(buck_config, "workers_address_is_ours", lambda: sum(self.sleeps) >= 20):
            self.assertTrue(buck_config.answers(self.listener()))
        self.assertEqual(sum(self.sleeps), 20)

    def test_a_remote_in_use_is_given_up_on_after_half_a_minute(self):
        self.serving.write_text("remote\n")
        self.assertFalse(buck_config.answers(self.closed_port()))
        self.assertEqual(sum(self.sleeps), 30)
        self.assertEqual(buck_config.REACHABLE.read_text().split()[1], "no")

    def test_a_remote_already_given_up_on_is_not_waited_for(self):
        self.serving.write_text("local\n")
        self.assertFalse(buck_config.answers(self.closed_port()))
        self.assertEqual(self.sleeps, [1])

    def test_the_answer_is_remembered_rather_than_asked_again(self):
        url = self.closed_port()
        self.assertFalse(buck_config.answers(url))
        with mock.patch.object(buck_config, "connects", side_effect=AssertionError("asked again")):
            self.assertFalse(buck_config.answers(url))

    def test_a_sandboxed_command_takes_nativelinks_word(self):
        with (
            mock.patch.object(buck_config, "sandboxed", lambda: True),
            mock.patch.object(buck_config, "connects", side_effect=AssertionError("asked the remote")),
        ):
            for serving, up in [("remote", True), ("local", False)]:
                self.serving.write_text(f"{serving}\n")
                self.assertEqual(buck_config.answers(self.closed_port()), up)
        self.assertFalse(buck_config.REACHABLE.exists())


class PinnedModeTest(unittest.TestCase):
    def test_a_decided_mode_is_used_without_asking(self):
        with (
            mock.patch.dict(os.environ, {"AMUX_BUCK_MODE": "remote"}),
            mock.patch.object(buck_config, "answers", side_effect=AssertionError("asked the remote")),
            mock.patch.object(buck_config, "remote", side_effect=AssertionError("read the settings")),
        ):
            self.assertEqual(buck_config.mode(), "remote")
            self.assertTrue(buck_config.linux(buck_config.mode()))

    def test_an_offline_decision_holds_too(self):
        with mock.patch.dict(os.environ, {"AMUX_BUCK_MODE": "local"}):
            self.assertEqual(buck_config.mode(), "local")
            self.assertFalse(buck_config.linux(buck_config.mode()))


class FileWatcherTest(unittest.TestCase):
    """Which watcher a tree's daemon learns of edits through, and that a
    change of it restarts the daemon, which makes its watcher only as it
    starts."""

    def setUp(self):
        directory = tempfile.TemporaryDirectory(prefix="buck-config-")
        self.addCleanup(directory.cleanup)
        self.out = Path(directory.name) / ".buckconfig.local"
        for name, value in {
            "OUT": self.out,
            "mode": lambda: "solo",
            "serving": lambda: (None, 0.0),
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
        self.out.write_text("# mode: solo\n")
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
        self.out.write_text("# mode: solo\n")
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
    """Whether Watchman's watch of the checkout holds .watchmanconfig's
    settings, from what `watchman get-config` answers."""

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


if __name__ == "__main__":
    unittest.main()


class XcodeTest(unittest.TestCase):
    """An Xcode update rewrites the configuration, whose Xcode line is in
    every Mac action's key: the update keeps the archive's file times, so
    only the version itself can say it changed."""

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
        for name, value in [("mode", lambda: "solo"), ("serving", lambda: (None, 0.0)),
                            ("file_watcher", lambda: None), ("write", written),
                            ("kill_daemon", lambda: kills.append("kill"))]:
            patch = mock.patch.object(buck_config, name, value)
            patch.start()
            self.addCleanup(patch.stop)
        self.out.write_text("# mode: solo\n[apple]\n  xcode = Xcode 26.6 Build version 17F113\n")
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
