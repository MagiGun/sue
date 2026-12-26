"""Local launch tests without a browser or any existing user profile."""
import tempfile
import unittest
from pathlib import Path

from open_trial import serve


class Opening(unittest.TestCase):
    def test_loopback_origin_survives_a_restart_and_a_second_instance(self):
        with tempfile.TemporaryDirectory() as tmp:
            site = Path(tmp) / "site"
            site.mkdir()
            with self.assertRaises(FileNotFoundError):
                serve(site)
            (site / "sue_bg.wasm").touch()
            with serve(site) as first:
                port = first.server_port
                self.assertEqual(first.server_address[0], "127.0.0.1")
                self.assertFalse((site / ".trial-port").exists())
                with serve(site) as other:
                    self.assertNotEqual(other.server_port, port)
            with serve(site) as again:
                self.assertEqual(again.server_port, port)


if __name__ == "__main__":
    unittest.main()
