"""Check a complete, flat Sue release folder offline without running any packages.

Usage: python3 check_dist.py dist v0.0.9
Checks file coverage, consistency and selected ZIP entries. This does not
authenticate a release or verify signatures, binary contents or installability.
"""

import argparse
import hashlib
import json
import re
import stat
import sys
import zipfile
from pathlib import Path

from package_version import package_version

SUMS = "SHA256SUMS.txt"
WINDOWS = {"x64": "64bit", "x86": "32bit", "arm64": "arm64"}
ABIS = ("arm64-v8a", "armeabi-v7a", "x86_64")
DOWNLOAD = "https://github.com/MagiGun/sue/releases/download"


def required(version):
    """All outputs of release.yml, including FreeBSD and RISC-V."""
    base = f"Sue-{version}"
    names = {
        "PKGBUILD", "sue.json", f"{base}-android.apk",
        f"{base}-freebsd-x86_64.tar.gz", f"{base}-ios-unsigned.ipa",
        f"{base}-ios-simulator.zip", f"{base}-macos-universal.dmg",
        f"Sue-cli-{version}-macos-universal.zip",
    }
    for arch in WINDOWS:
        for suffix in ("-portable.zip", "-setup.exe", ".msi"):
            names.add(f"{base}-windows-{arch}{suffix}")
    for arch, deb in (("x86_64", "amd64"), ("aarch64", "arm64"), ("riscv64", "riscv64")):
        names.add(f"{base}-linux-{deb}.deb")
        names.add(f"{base}-linux-{arch}.rpm")
        names.add(f"{base}-linux-{arch}.tar.gz")
        if arch != "riscv64":
            for suffix in ("AppImage", "AppImage.zsync", "flatpak", "pkg.tar.zst"):
                names.add(f"{base}-linux-{arch}.{suffix}")
    return names


def sha256(path):
    digest = hashlib.sha256()
    with path.open("rb") as file:
        for block in iter(lambda: file.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def read_metadata(path):
    if path.stat().st_size > 1 << 20:
        raise ValueError("metadata exceeds 1 MiB")
    return path.read_text(encoding="utf-8")


def check_sums(path, expected, hashes, errors):
    seen = set()
    for number, line in enumerate(read_metadata(path).splitlines(), 1):
        match = re.fullmatch(r"([a-fA-F0-9]{64}) [ *](.+)", line)
        if not match or match[2] not in expected:
            errors.append(f"{SUMS} line {number}: malformed checksum or unexpected path")
            continue
        name = match[2]
        if name in seen:
            errors.append(f"{SUMS}: duplicate checksum for {name}")
        seen.add(name)
        if name in hashes and hashes[name] != match[1].lower():
            errors.append(f"{SUMS}: checksum mismatch for {name}")
    for name in sorted(expected - seen):
        errors.append(f"{SUMS}: missing checksum for {name}")


def check_scoop(path, version, hashes, errors):
    expected = package_version(version)
    manifest = json.loads(read_metadata(path))
    if not isinstance(manifest, dict) or manifest.get("version") != expected:
        raise ValueError(f"expected Scoop version {expected}")
    if manifest.get("bin") != [["sue-cli.exe", "sue"]] or manifest.get("shortcuts") != [["Sue.exe", "Sue"]]:
        errors.append("sue.json: wrong Scoop executable paths")
    entries = manifest.get("architecture")
    if not isinstance(entries, dict) or set(entries) != set(WINDOWS.values()):
        raise ValueError("expected Scoop architectures 64bit, 32bit and arm64")
    for arch, key in WINDOWS.items():
        name = f"Sue-{version}-windows-{arch}-portable.zip"
        entry = entries[key]
        if not isinstance(entry, dict) or entry.get("url") != f"{DOWNLOAD}/v{version}/{name}":
            errors.append(f"sue.json: invalid {key} URL for {name}")
        elif name in hashes and entry.get("hash") != hashes[name]:
            errors.append(f"sue.json: invalid {key} hash for {name}")


def check_entries(path, members, errors):
    with zipfile.ZipFile(path) as archive:
        for name in members:
            found = [item for item in archive.infolist() if item.orig_filename == name]
            if len(found) != 1 or not found[0].file_size:
                errors.append(f"{path.name}: expected one nonempty {name}")


def check_dist(folder, version):
    """Return all problems. Never use a path supplied by a manifest to open a file."""
    if not re.fullmatch(r"v?[0-9]+\.[0-9]+\.[0-9]+", version):
        return ["expected a version such as 0.0.9 or v0.0.9"]
    version = version.removeprefix("v")
    expected = required(version)
    errors = []
    hashes = {}
    try:
        files = {p.name: p for p in Path(folder).iterdir()}
    except OSError as exc:
        return [f"cannot list release folder: {exc}"]
    for name in sorted(files.keys() - expected - {SUMS}):
        errors.append(f"unexpected entry: {name!r}")
    for name in sorted(expected | {SUMS}):
        if name not in files:
            errors.append(f"missing file: {name}")
            continue
        path = files[name]
        try:
            info = path.lstat()
            if not stat.S_ISREG(info.st_mode):
                raise ValueError("expected a regular file, no links")
            if not info.st_size:
                raise ValueError("empty file")
            if name != SUMS:
                hashes[name] = sha256(path)
            if name.endswith(".apk"):
                check_entries(path, [f"lib/{abi}/libsue_android.so" for abi in ABIS], errors)
            elif name.endswith("-portable.zip"):
                check_entries(path, ["Sue.exe", "sue-cli.exe"], errors)
        except (OSError, ValueError, zipfile.BadZipFile, NotImplementedError) as exc:
            errors.append(f"{name}: {exc}")
            files.pop(name)
    try:
        if SUMS in files:
            check_sums(files[SUMS], expected, hashes, errors)
    except (OSError, ValueError) as exc:
        errors.append(f"{SUMS}: {exc}")
    try:
        if "sue.json" in files:
            check_scoop(files["sue.json"], version, hashes, errors)
    except (OSError, ValueError, RecursionError) as exc:
        errors.append(f"sue.json: {exc}")
    return errors


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("version")
    args = parser.parse_args()
    errors = check_dist(args.folder, args.version)
    if errors:
        for error in errors:
            print(f"ERROR: {error}", file=sys.stderr)
        print(f"FAILED: {len(errors)} problem(s)", file=sys.stderr)
        return 1
    print(f"OK: Sue {args.version}, {len(required(args.version))} files verified against {SUMS}, "
          "3 Android ABIs and 3 Scoop architectures checked")
    return 0


if __name__ == "__main__":
    sys.exit(main())
