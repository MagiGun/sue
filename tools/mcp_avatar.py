"""Export a Sue avatar to several players with one CPU-only session.

python tools/mcp_avatar.py path/to/sue-cli new-folder path/to/Host.sue
python tools/mcp_avatar.py path/to/sue-cli new-folder Host.sue --only inp html
"""

import argparse
import json
from pathlib import Path
import runpy
import shutil
import sys


def options():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", help="Path to sue-cli")
    parser.add_argument("destination", help="New or empty output folder")
    parser.add_argument("drawing", type=Path, help="A layered .sue picture")
    parser.add_argument("--only", nargs="+", help="Extensions to write, e.g. inp html veado")
    parser.add_argument("--pose", help="Saved expression to use for still and PNGtuber drawings")
    parser.add_argument("--edge", type=int, help="Maximum edge for resizable player files")
    parser.add_argument("--mini-poses", action="store_true",
                        help="Add all saved poses to the veadotube mini avatar")
    args = parser.parse_args()
    if not args.drawing.is_file() or args.drawing.suffix.lower() != ".sue":
        parser.error("Choose a saved .sue picture.")
    if args.edge is not None and not 1 <= args.edge <= 8192:
        parser.error("Use an edge between 1 and 8192 pixels.")
    return args


def collect(studio, only):
    catalog = studio.call("avatar", action="list")
    choices = {f["extension"].lower(): f for f in catalog["formats"]}
    if not only:
        return list(choices.values())
    wanted = {value.lstrip(".").lower() for value in only}
    if not wanted <= choices.keys():
        raise ValueError("Choose extensions from " + ", ".join(choices))
    return [item for key, item in choices.items() if key in wanted]


def inspect(studio):
    rig = studio.call("avatar", action="inspect")
    while (offset := rig.get("next_offset")) is not None:
        more = studio.call("avatar", action="inspect", offset=offset,
                           picture=rig["picture"], if_revision=rig["revision"])
        rig["layers"].extend(more["layers"])
        rig["next_offset"] = more.get("next_offset")
    return rig


def write_new(path, value):
    with path.open("x", encoding="utf-8") as stream:
        json.dump(value, stream, ensure_ascii=False, indent=2)
        stream.write("\n")


def export(studio, out, args):
    choices = collect(studio, args.only)
    # Keep the source untouched, including suggestions on an unrigged page.
    copy = out / "Drawing.sue"
    with args.drawing.open("rb") as source, copy.open("xb") as target:
        shutil.copyfileobj(source, target)
    studio.call("file", action="open", name=copy.name)
    rig = inspect(studio)
    write_new(out / "Parts.json", rig)
    if problem := rig.get("capture_issue"):
        raise ValueError(problem)
    if args.pose and args.pose not in rig["expressions"]:
        raise ValueError("Choose an expression listed in Parts.json.")
    if not rig["saved"]:
        print("Using suggested assignments. Check Parts.json and the player previews.")
    results = []
    for item in choices:
        ext = item["extension"]
        options = {}
        if item["resizable"]:
            if args.edge is not None:
                options["edge"] = args.edge
            # Keyed items always follow the performance.
            if args.pose and not (ext in ("item.zip", "motion.veado") and rig["take"]["key_count"]):
                options["recall"] = args.pose
        if ext == "veado" and args.mini_poses:
            options["include_expressions"] = True
        name = f"Avatar.{ext}"
        report = studio.call("avatar", action="export", name=name,
                             picture=rig["picture"], if_revision=rig["revision"], **options)
        if report["file"] != name or report["bytes"] != (out / name).stat().st_size:
            raise IOError("Output verification failed for " + name)
        results.append(report)
        print(name, *report["size"], report["bytes"], "bytes", flush=True)
    write_new(out / "Exports.json", results)


def main():
    args = options()
    # The shared client takes the first two positional arguments and
    # rejects an occupied workspace before opening Sue.
    argv = sys.argv
    try:
        sys.argv = [argv[0], args.executable, args.destination]
        client = runpy.run_path(str(Path(__file__).with_name("mcp_postcard.py")))
    finally:
        sys.argv = argv
    out = client["out"]
    studio = client["Studio"]()
    try:
        export(studio, out, args)
    finally:
        studio.close()


if __name__ == "__main__":
    main()
