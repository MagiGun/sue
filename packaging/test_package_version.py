"""Run with python -B packaging/test_package_version.py. No builds or downloads."""

from pathlib import Path
import shutil
import subprocess
import sys
import unittest
from unittest.mock import patch

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
sys.path.insert(0, str(HERE / "android"))
import build_apk
import winit_input
from package_version import android_code, package_version


CASES = [
    ("0.0.83", "0.0.83", 83),
    ("0.0.9", "0.0.90", 90),
    ("0.0.91", "0.0.91", 91),
    ("0.0.99", "0.0.99", 99),
    ("0.1.0", "0.1.0", 100),
]
INVALID = ("0.0.90", "0.0.90+dev.2", "0.0.090", "0.0.9.1")


class PackageOrder(unittest.TestCase):
    def test_versions(self):
        previous = (0, 0, 0)
        for public, package, code in CASES:
            self.assertEqual(package_version(public), package)
            self.assertEqual(android_code(public), code)
            current = tuple(map(int, package.split(".")))
            self.assertGreater(current, previous)
            previous = current
        for invalid in INVALID:
            with self.assertRaises(ValueError):
                package_version(invalid)
        for invalid in ("0.0.100", "0.100.0"):
            with self.assertRaises(ValueError):
                android_code(invalid)
        self.assertEqual(android_code("0.0.9+dev.7"), 90)
        self.assertEqual(package_version("0.0.9+dev.7"), "0.0.90+dev.7")

    def check_reader(self, command, dev):
        for public, expected in [(v, p) for v, p, _ in CASES] + [("0.0.9+dev.7", dev)]:
            result = subprocess.run(command + [public], check=True, text=True, capture_output=True)
            self.assertEqual(result.stdout.strip(), expected)
        for invalid in INVALID:
            result = subprocess.run(command + [invalid], capture_output=True)
            self.assertNotEqual(result.returncode, 0, invalid)

    def test_bash(self):
        if sys.platform == "win32":
            git = shutil.which("git")
            bash = Path(git).parents[1] / "bin/bash.exe" if git else None
            if not bash or not bash.is_file():
                self.skipTest("Git Bash unavailable")
        else:
            bash = shutil.which("bash")
            if not bash:
                self.skipTest("Bash unavailable")
        self.check_reader([bash, "--noprofile", "--norc", str(HERE / "package-version.sh")], "0.0.90+dev.7")

    def test_powershell(self):
        shell = shutil.which("pwsh") or shutil.which("powershell")
        if not shell:
            self.skipTest("PowerShell unavailable")
        self.check_reader([shell, "-NoProfile", "-File", str(HERE / "package-version.ps1")], "0.0.90")

    @patch.object(build_apk, "run")
    @patch.object(winit_input, "prepare_winit_input")
    def test_android_cache(self, prepare, run):
        work = Path("unused")
        abis = ["arm64-v8a", "x86_64"]
        prepare.side_effect = ["cached", ValueError("bad checksum"), winit_input.MissingArchive(), "fetched"]
        self.assertEqual(build_apk.winit_config(work, abis, {}), "cached")
        with self.assertRaisesRegex(ValueError, "checksum"):
            build_apk.winit_config(work, abis, {})
        run.assert_not_called()
        self.assertEqual(build_apk.winit_config(work, abis, {}), "fetched")
        run.assert_called_once_with(
            ["cargo", "fetch", "--locked", "--target", "aarch64-linux-android", "--target", "x86_64-linux-android"],
            cwd=build_apk.ROOT, env={},
        )


if __name__ == "__main__":
    unittest.main()
