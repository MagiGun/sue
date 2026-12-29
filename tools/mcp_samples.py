"""Find editable Sue samples, inspect layers and save a private copy."""

import argparse
from contextlib import closing
import json
from pathlib import Path
import runpy
import sys


def collect(session, tool, field, **args):
    items = []
    offset = 0
    while offset is not None:
        reply = session.call(tool, offset=offset, **args)
        items.extend(reply[field])
        following = reply.get("next_offset")
        if following is not None and following <= offset:
            raise RuntimeError("The catalog stopped advancing.")
        offset = following
    return items


def unique(items, key, kind):
    if not key:
        raise SystemExit(f"Enter a nonempty {kind} name or ID.")
    matches = [row for row in items if key == row["id"]]
    if not matches:
        matches = [
            row for row in items
            if row.get("label", row.get("name", "")).casefold() == key.casefold()
        ]
    if len(matches) != 1:
        raise SystemExit(f"Expected exactly one {kind} matching {key!r}. Check the JSON list.")
    return matches[0]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", help="Path to the local sue-cli executable")
    parser.add_argument("folder", type=Path, help="New or empty private workspace")
    parser.add_argument("--list", action="store_true", help="List samples without opening one")
    parser.add_argument("--sample", help="Sample ID or exact name. Defaults to the first.")
    parser.add_argument("--applet", help="Only search one applet")
    parser.add_argument("--hide", action="append", default=[], help="Layer ID or exact name")
    parser.add_argument("--no-preview", action="store_true", help="Skip PNG rendering")
    args = parser.parse_args()
    if args.list and (args.sample or args.hide):
        parser.error("Use --list separately from --sample and --hide.")
    # Share the standard-library client and empty workspace check.
    before = sys.argv
    try:
        sys.argv = [before[0], args.cli, str(args.folder)]
        helper = runpy.run_path(str(Path(__file__).with_name("mcp_postcard.py")))
    finally:
        sys.argv = before
    root = helper["out"]

    def write(name, rows):
        with (root / name).open("x", encoding="utf8") as stream:
            json.dump(rows, stream, ensure_ascii=False, indent=2)
            stream.write("\n")

    with closing(helper["Studio"]()) as session:
        options = {"applet": args.applet} if args.applet else {}
        entries = collect(session, "catalog", "items", kind="templates", **options)
        samples = [item for item in entries if item.get("sample")]
        write("Samples.json", samples)
        if args.list:
            print(json.dumps(samples, indent=2))
            return
        if not samples:
            raise SystemExit("This session offered no editable samples.")
        row = samples[0] if args.sample is None else unique(samples, args.sample, "sample")
        opened = session.call("action", kind="template", id=row["id"], applet=row["applet"])
        if not opened.get("picture"):
            raise SystemExit("Sue did not open an editable picture.")
        layers = collect(session, "layer", "layers", action="list")
        write("Layers.json", layers)
        targets = [unique(layers, name, "layer") for name in args.hide]
        for layer in targets:
            session.call("layer", action="update", layer=layer["id"], visible=False)
        if targets:
            write("Edited layers.json", collect(session, "layer", "layers", action="list"))
        session.call("file", action="save", name="Study.sue")
        if not args.no_preview:
            session.call("preview", source="canvas", name="Study.png", side=1600)
        print(root / "Study.sue")


if __name__ == "__main__":
    main()
