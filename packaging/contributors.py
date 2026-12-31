"""Writes CONTRIBUTORS.md, the list Sue shows under Help, About Sue.

It asks GitHub who wrote code for Sue (commits and pull requests) and who
reported problems or suggested things (issues), and Git who is named as a
co-author. Run it before each release, look at what changed and commit it:

    python3 packaging/contributors.py
    python3 packaging/contributors.py --check   # only says what is missing

The names are the public ones people use on GitHub. No email address is
read into the file, and programs (bots, AI assistants) are left out.
GitHub answers without an account; with GITHUB_TOKEN set it answers more
often.
"""

import argparse
import json
import os
import pathlib
import re
import subprocess
import sys
import urllib.request

ROOT = pathlib.Path(__file__).resolve().parent.parent
FILE = ROOT / "CONTRIBUTORS.md"
REPOSITORY = "MagiGun/sue"

# People who asked not to be listed, in lower case.
UNLISTED: set[str] = set()

# Programs that sign commits like people do.
PROGRAMS = ("claude", "codex", "copilot", "cursor", "gemini", "aider", "chatgpt")

HEAD = """# Contributors

Thank you to everyone who helps make Sue. This list is written by
`packaging/contributors.py` before each release, from the public
history of the project; Sue shows it under Help, About Sue.
"""

CODE = "Code"
IDEAS = "Reports and ideas"


def is_person(name: str, kind: str = "User") -> bool:
    """Whether `name` is a person to list, not a program."""
    low = name.strip().lower()
    return (
        bool(low)
        and kind != "Bot"
        and not low.endswith("[bot]")
        and low.split()[0] not in PROGRAMS
        and low not in UNLISTED
    )


def add(names: list[str], name: str) -> None:
    """Adds `name` once, however it is capitalized."""
    if name.lower() not in (known.lower() for known in names):
        names.append(name)


def co_author(trailer: str) -> str:
    """The name to list for a `Name <address>` trailer: the GitHub name
    when the address is GitHub's private one, else the name written."""
    match = re.match(r"\s*(.*?)\s*<([^>]*)>", trailer)
    if match is None:
        return trailer.strip()
    name, address = match.groups()
    hidden = re.fullmatch(r"(?:\d+\+)?([^@]+)@users\.noreply\.github\.com", address)
    return hidden.group(1) if hidden else name


def gather(
    contributors: list[dict], pulls: list[dict], issues: list[dict], trailers: list[str]
) -> dict[str, list[str]]:
    """The people by what they did, each in one group: who wrote code in
    the order of their commits, then the pull requests, then co-authors;
    who opened issues in the order they came."""
    code: list[str] = []
    ideas: list[str] = []
    for person in contributors:
        if is_person(person["login"], person["type"]):
            add(code, person["login"])
    for pull in sorted(pulls, key=lambda pull: pull["number"]):
        user = pull["user"]
        if user and is_person(user["login"], user["type"]):
            add(code, user["login"])
    for trailer in trailers:
        name = co_author(trailer)
        if is_person(name):
            add(code, name)
    written = {name.lower() for name in code}
    for issue in sorted(issues, key=lambda issue: issue["number"]):
        user = issue["user"]
        # GitHub lists pull requests among the issues.
        if "pull_request" in issue or not user or not is_person(user["login"], user["type"]):
            continue
        if user["login"].lower() not in written:
            add(ideas, user["login"])
    return {CODE: code, IDEAS: ideas}


def write(groups: dict[str, list[str]]) -> str:
    """The file's text."""
    out = [HEAD]
    for title, names in groups.items():
        if names:
            out.append(f"## {title}\n\n" + "".join(f"- {name}\n" for name in names))
    return "\n".join(out)


def ask(path: str) -> list[dict]:
    """Every page of a list GitHub keeps on the repository."""
    out: list[dict] = []
    page = 1
    while True:
        joint = "&" if "?" in path else "?"
        url = f"https://api.github.com/repos/{REPOSITORY}/{path}{joint}per_page=100&page={page}"
        headers = {"Accept": "application/vnd.github+json", "User-Agent": "sue-contributors"}
        if token := os.environ.get("GITHUB_TOKEN"):
            headers["Authorization"] = f"Bearer {token}"
        with urllib.request.urlopen(urllib.request.Request(url, headers=headers), timeout=30) as reply:
            items = json.load(reply)
        out.extend(items)
        if len(items) < 100:
            return out
        page += 1


def trailers() -> list[str]:
    """Every co-author named in the history, oldest first."""
    log = subprocess.run(
        ["git", "log", "--reverse", "--format=%(trailers:key=Co-authored-by,valueonly)"],
        cwd=ROOT,
        capture_output=True,
        encoding="utf-8",
        check=True,
    )
    return [line for line in log.stdout.splitlines() if line.strip()]


def main() -> int:
    parser = argparse.ArgumentParser(description=(__doc__ or "").splitlines()[0])
    parser.add_argument("--check", action="store_true", help="write nothing, say who is missing")
    options = parser.parse_args()
    groups = gather(
        ask("contributors"), ask("pulls?state=all"), ask("issues?state=all"), trailers()
    )
    text = write(groups)
    now = FILE.read_text(encoding="utf-8") if FILE.exists() else ""
    if text == now:
        print("CONTRIBUTORS.md is up to date")
        return 0
    listed = {line[2:].lower() for line in now.splitlines() if line.startswith("- ")}
    new = [name for names in groups.values() for name in names if name.lower() not in listed]
    print("new:", ", ".join(new) or "nobody, only the order or the text changed")
    if options.check:
        # A checkout without its history knows fewer names, never more.
        return 1 if new else 0
    FILE.write_text(text, encoding="utf-8", newline="\n")
    print("wrote CONTRIBUTORS.md")
    return 0


if __name__ == "__main__":
    sys.exit(main())
