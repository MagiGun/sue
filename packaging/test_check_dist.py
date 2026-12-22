"""Offline fixtures for check_dist.py. Run with python3 -B test_check_dist.py."""

import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
import zipfile

from check_dist import check_dist


class ReleaseTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.dist = Path(temp.name)
        self.sums = self.dist / "SHA256SUMS.txt"
        self.scoop = self.dist / "sue.json"
        self.apk = self.dist / "Sue-0.0.9-android.apk"
        self.libs = ["lib/arm64-v8a/libsue_android.so", "lib/armeabi-v7a/libsue_android.so",
                     "lib/x86_64/libsue_android.so"]
        self.archive(self.apk, self.libs)
        self.manifest = {
            "version": "0.0.90", "bin": [["sue-cli.exe", "sue"]],
            "shortcuts": [["Sue.exe", "Sue"]], "architecture": {},
        }
        for key, arch in (("32bit", "x86"), ("64bit", "x64"), ("arm64", "arm64")):
            stem = f"Sue-0.0.9-windows-{arch}"
            for suffix in (".msi", "-setup.exe"):
                (self.dist / (stem + suffix)).write_bytes(b"setup")
            portable = self.dist / (stem + "-portable.zip")
            self.archive(portable, ["Sue.exe", "sue-cli.exe"], arch.encode())
            self.manifest["architecture"][key] = {
                "url": f"https://github.com/MagiGun/sue/releases/download/v0.0.9/{portable.name}",
                "hash": self.digest(portable),
            }
        self.scoop.write_text(json.dumps(self.manifest))
        for name in ("PKGBUILD", "Sue-cli-0.0.9-macos-universal.zip", "Sue-0.0.9-macos-universal.dmg",
                     "Sue-0.0.9-ios-simulator.zip", "Sue-0.0.9-ios-unsigned.ipa",
                     "Sue-0.0.9-freebsd-x86_64.tar.gz"):
            (self.dist / name).write_bytes(b"fixture")
        for arch in ("amd64", "arm64", "riscv64"):
            (self.dist / f"Sue-0.0.9-linux-{arch}.deb").write_bytes(b"deb")
        for arch in ("x86_64", "aarch64", "riscv64"):
            extensions = ["rpm", "tar.gz"]
            if arch != "riscv64":
                extensions += ["flatpak", "pkg.tar.zst", "AppImage", "AppImage.zsync"]
            for ext in extensions:
                (self.dist / f"Sue-0.0.9-linux-{arch}.{ext}").write_bytes(b"linux")
        self.resum()

    def archive(self, path, names, content=b"stub"):
        with zipfile.ZipFile(path, "w") as archive:
            for name in names:
                archive.writestr(name, content)

    def digest(self, path):
        return hashlib.sha256(path.read_bytes()).hexdigest()

    def resum(self):
        lines = [f"{self.digest(p)}  {p.name}\n" for p in self.dist.iterdir() if p != self.sums]
        self.sums.write_text("".join(lines))

    def problems(self, version="0.0.9"):
        return "\n".join(check_dist(self.dist, version))

    def test_complete(self):
        self.assertEqual(len(list(self.dist.iterdir())), 35)
        self.assertEqual(self.problems(), "")
        self.assertEqual(self.problems("v0.0.9"), "")

    def test_real_scoop_writer(self):
        subprocess.run([sys.executable, "-B", str(Path(__file__).parent / "scoop" / "manifest.py"),
                        "--tag", "v0.0.9", "--dist", str(self.dist)], check=True, capture_output=True)
        self.resum()
        self.assertEqual(self.problems(), "")

    def test_public_label_in_scoop_version_reverses_the_upgrade(self):
        self.manifest["version"] = "0.0.9"
        self.scoop.write_text(json.dumps(self.manifest))
        self.resum()
        self.assertIn("expected Scoop version 0.0.90", self.problems())

    def test_wrong_version(self):
        self.assertIn("missing file: Sue-0.0.8-android.apk", self.problems("0.0.8"))
        self.assertIn("expected a version", self.problems("../0.0.9"))

    def test_partial_release_even_with_matching_sums(self):
        for suffix in ("freebsd-x86_64.tar.gz", "linux-riscv64.rpm", "ios-unsigned.ipa",
                       "linux-aarch64.flatpak", "linux-x86_64.pkg.tar.zst", "windows-x86.msi"):
            (self.dist / f"Sue-0.0.9-{suffix}").unlink()
        self.resum()
        self.assertEqual(self.problems().count("missing file:"), 6)

    def test_empty_and_unexpected(self):
        (self.dist / "PKGBUILD").write_bytes(b"")
        (self.dist / "Sue-0.0.8-android.apk").write_bytes(b"old")
        self.resum()
        self.assertIn("PKGBUILD: empty file", self.problems())
        self.assertIn("unexpected entry", self.problems())

    def test_directory_instead_of_file(self):
        self.sums.unlink()
        self.sums.mkdir()
        self.assertIn("regular file", self.problems())

    def test_missing_manifest(self):
        self.sums.unlink()
        self.assertIn("missing file: SHA256SUMS.txt", self.problems())

    def test_bad_checksum(self):
        (self.dist / "PKGBUILD").write_bytes(b"modified")
        self.assertIn("checksum mismatch for PKGBUILD", self.problems())

    def test_duplicate_and_missing_checksum(self):
        lines = self.sums.read_text().splitlines()
        self.sums.write_text("\n".join(lines[1:] + [lines[1]]))
        self.assertIn("duplicate checksum", self.problems())
        self.assertIn("missing checksum", self.problems())

    def test_invalid_paths_and_syntax(self):
        lines = self.sums.read_text()
        for name in ("../file", r"..\file", "/file", "SHA256SUMS.txt", "./PKGBUILD"):
            self.sums.write_text(lines + "0" * 64 + "  " + name + "\n")
            self.assertIn("unexpected path", self.problems())
        self.sums.write_text(lines + "bad  PKGBUILD\n")
        self.assertIn("malformed checksum", self.problems())

    def test_missing_or_empty_abi(self):
        for lib in self.libs:
            self.archive(self.apk, [name for name in self.libs if name != lib])
            self.resum()
            self.assertIn(lib, self.problems())
        self.archive(self.apk, self.libs, b"")
        self.resum()
        self.assertEqual(self.problems().count("libsue_android.so"), 3)

    def test_broken_archive(self):
        self.apk.write_bytes(b"broken")
        self.resum()
        self.assertIn(self.apk.name, self.problems())

    def test_wrong_windows_paths(self):
        self.archive(self.dist / "Sue-0.0.9-windows-x64-portable.zip", ["Sue/Sue.exe"])
        self.assertIn("nonempty Sue.exe", self.problems())
        self.assertIn("nonempty sue-cli.exe", self.problems())

    def test_wrong_scoop_targets(self):
        entries = self.manifest["architecture"]
        entries["arm64"]["url"] = entries["64bit"]["url"]
        entries["32bit"]["hash"] = entries["64bit"]["hash"]
        self.scoop.write_text(json.dumps(self.manifest))
        self.resum()
        self.assertIn("invalid arm64 URL", self.problems())
        self.assertIn("invalid 32bit hash", self.problems())

    def test_bad_scoop_json(self):
        for value in ("{", "null", '{"version":"0.0.9","architecture":[]}'):
            self.scoop.write_text(value)
            self.resum()
            self.assertIn("sue.json:", self.problems())


if __name__ == "__main__":
    unittest.main()
