"""Keep Android's tool type while winit owns the native input queue.

Only the APK build uses this Cargo paths override. Work from the checked
archive of the locked dependency, in the APK's disposable work directory.
Never edit the registry, Cargo.lock, the workspace manifest or winit's
manifest. The desktop and ordinary Cargo builds need no override.

Run python packaging/android/winit_input.py to exercise the adapter against
the local archive, offline and without building an APK.
"""

import hashlib
import io
import json
import os
from pathlib import Path, PurePosixPath
import re
import shutil
import tarfile
import tempfile


VERSION = "0.30.13"
PACKAGE = f"winit-{VERSION}"
BACKEND = "src/platform_impl/android/mod.rs"
ORIGINAL = "id: pointer.pointer_id() as u64,"

# The low word is the original Android pointer number. Sue's platform
# layer consumes the upper word before a Touch is visible to any UI.
# Tool codes are mirrored in sue-platform/src/desktop/android_input.rs.
ADAPTED = """id: {
                                    use android_activity::input::ToolType;
                                    let tool: u64 = match pointer.tool_type() {
                                        ToolType::Finger => 1,
                                        ToolType::Stylus => 2,
                                        ToolType::Eraser => 3,
                                        ToolType::Palm => 4,
                                        ToolType::Mouse => 5,
                                        _ => 0,
                                    };
                                    // MotionEvent.FLAG_CANCELED accompanies a
                                    // pointer-up when Android rejects a palm.
                                    let rejected = matches!(phase, event::TouchPhase::Ended)
                                        && motion_event.flags().0 & 0x20 != 0;
                                    0x5355_4500_0000_0000_u64
                                        | (u64::from(rejected) << 39)
                                        | (tool << 32)
                                        | u64::from(pointer.pointer_id() as u32)
                                },"""


class MissingArchive(FileNotFoundError):
    """A cold Cargo cache, distinct from a mismatched checksum or missing lock."""


def _locked_archive(root: Path) -> bytes:
    lock = (root / "Cargo.lock").read_text(encoding="utf-8")
    records = [p for p in lock.split("[[package]]") if '\nname = "winit"\n' in p]
    if len(records) != 1 or f'\nversion = "{VERSION}"\n' not in records[0]:
        raise ValueError(f"Review the Android pointer adapter for the new winit version (expected {VERSION})")
    checksum = re.search(r'^checksum = "([a-f0-9]{64})"$', records[0], re.MULTILINE)
    if not checksum:
        raise ValueError(f"No registry checksum for {PACKAGE} in Cargo.lock")
    home = Path(os.environ.get("CARGO_HOME", str(Path.home() / ".cargo")))
    archives = sorted((home / "registry" / "cache").glob(f"*/{PACKAGE}.crate"))
    for source in archives:
        data = source.read_bytes()
        if hashlib.sha256(data).hexdigest() == checksum.group(1):
            return data
    if archives:
        raise ValueError(f"{PACKAGE} archive checksum does not match Cargo.lock")
    raise MissingArchive(f"Missing cached {PACKAGE}.crate. Fetch the locked Android dependencies before packaging.")


def _adapt(source: str) -> str:
    if source.count(ORIGINAL) != 1 or "pointer.pressure() as f64" not in source:
        raise ValueError("Unexpected Android touch dispatch in the locked winit source")
    return source.replace(ORIGINAL, ADAPTED)


def prepare_winit_input(root: Path, work: Path) -> str:
    """Return the inline value of --config for this APK build only."""
    data = _locked_archive(root)
    destination = work / PACKAGE
    destination.mkdir()
    with tarfile.open(fileobj=io.BytesIO(data), mode="r:gz") as archive:
        for member in archive:
            name = PurePosixPath(member.name)
            if (not name.parts or name.parts[0] != PACKAGE or ".." in name.parts
                    or "\\" in member.name or ":" in member.name):
                raise ValueError("Unexpected winit package path")
            if member.isdir():
                continue
            if not member.isfile():
                raise ValueError("Unexpected non-file in the winit package")
            path = destination.joinpath(*name.parts[1:])
            path.parent.mkdir(parents=True, exist_ok=True)
            with archive.extractfile(member) as source, path.open("xb") as output:
                shutil.copyfileobj(source, output)
    backend = destination / BACKEND
    code = _adapt(backend.read_text(encoding="utf-8"))
    backend.write_bytes(code.encode("utf-8"))
    path = json.dumps(destination.resolve().as_posix(), ensure_ascii=False)
    return f"paths=[{path}]"


def _check() -> None:
    root = Path(__file__).resolve().parents[2]
    data = _locked_archive(root)
    with tempfile.TemporaryDirectory(prefix="Sue input ") as scratch:
        directory = Path(scratch)
        config = prepare_winit_input(root, directory)
        (path,) = json.loads(config.removeprefix("paths="))
        staged = Path(path)
        assert staged == (directory / PACKAGE).resolve()
        with tarfile.open(fileobj=io.BytesIO(data), mode="r:gz") as archive:
            for member in archive:
                if not member.isfile():
                    continue
                relative = PurePosixPath(member.name).relative_to(PACKAGE)
                expected = archive.extractfile(member).read()
                current = (staged / relative).read_bytes()
                if str(relative) == BACKEND:
                    assert current.count(ADAPTED.encode()) == 1
                    current = current.replace(ADAPTED.encode(), ORIGINAL.encode())
                assert current == expected, relative
        for bad in ("", ORIGINAL * 2, ADAPTED):
            try:
                _adapt(bad)
            except ValueError:
                continue
            raise AssertionError("adapter accepted incompatible source")
    print(f"{PACKAGE} Android input adapter checked against the locked archive")


if __name__ == "__main__":
    _check()
