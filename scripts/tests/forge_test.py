"""Unit tests for scripts/forge.py."""

import importlib.util
import json
import tempfile
import unittest
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parent.parent


def load_module():
    spec = importlib.util.spec_from_file_location("forge_script", SCRIPTS / "forge.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


forge = load_module()


class AmuxReScriptTests(unittest.TestCase):
    def test_set_env_merges_atomically_without_clobbering_other_keys(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            forge.set_env(root, ["AMUX_TEST_THREADS=2"])
            forge.set_env(root, ["AMUX_SIMULATOR_UDID=SIM-1234"])
            data = json.loads((root / "runtime-env").read_text())
            self.assertEqual(
                data,
                {
                    "AMUX_SIMULATOR_UDID": "SIM-1234",
                    "AMUX_TEST_THREADS": "2",
                },
            )

    def test_proxy_command_includes_upstream_and_no_inbound_worker_port(self):
        cmd = forge.proxy_command(
            binary=Path("/tmp/forge"),
            data_dir=Path("/tmp/re-data"),
            cores=6,
            cas_gib=80,
            upstream="http://nova:50051",
            background=False,
            path_env="/usr/bin:/bin",
        )
        self.assertEqual(cmd[0], "/tmp/forge")
        self.assertEqual(cmd[1], "proxy")
        self.assertIn("--upstream", cmd)
        self.assertIn("http://nova:50051", cmd)
        self.assertNotIn("50062", " ".join(cmd))

    def test_systemd_unit_contains_server_flags(self):
        unit = forge.render_systemd_unit(
            binary="/usr/local/bin/forge",
            data_dir="/var/lib/forge",
            listen="0.0.0.0:50051",
            cores=16,
            cas_gib=200,
            path_env="/nix/var/nix/profiles/default/bin:/usr/bin:/bin",
        )
        self.assertIn("ExecStart=/usr/local/bin/forge server", unit)
        self.assertIn("--listen 0.0.0.0:50051", unit)
        self.assertIn("--cas-gib 200", unit)
        self.assertIn("--cores 16", unit)


if __name__ == "__main__":
    unittest.main()
