"""Package versions for Android and Scoop. See package-version.md."""

from pathlib import Path
import re


def package_version(version: str) -> str:
    """Preserve the public label elsewhere, including in every download URL."""
    match = re.fullmatch(r"((?:0|[1-9][0-9]*)(?:\.(?:0|[1-9][0-9]*)){2})([-+][a-zA-Z0-9.+-]+)?", version)
    if not match:
        raise ValueError(f"Invalid Sue version: {version}")
    base, suffix = match.groups()
    public, package = Path(__file__).with_name("package-version.txt").read_text(encoding="ascii").split()
    if base == package:
        raise ValueError(f"{package} is reserved for Sue {public}")
    return package + (suffix or "") if base == public else version


def android_code(version: str) -> int:
    """Keep the existing two decimal places each for minor and patch."""
    numeric = re.split(r"[-+]", package_version(version), maxsplit=1)[0]
    major, minor, patch = map(int, numeric.split("."))
    code = major * 10000 + minor * 100 + patch
    if minor >= 100 or patch >= 100 or code > 2_100_000_000:
        raise ValueError(f"Outside Sue's Android versionCode range: {version}")
    return max(code, 1)
