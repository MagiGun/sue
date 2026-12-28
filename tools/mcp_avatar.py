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
    parser.add_argument("--inochi-texture", type=int,
                        help="Cap the largest side of each .inp part, from 64 to 8192")
    parser.add_argument("--inochi-poses-only", action="store_true",
                        help="Skip additional live expression clips in Inochi Session")
    parser.add_argument("--vrm-still", action="store_true", help="Disable VRM hair and accessory sway")
    parser.add_argument("--vrm-user", choices=("OnlyAuthor", "ExplicitlyLicensedPerson", "Everyone"),
                        help="VRM permission for performing with the portrait")
    parser.add_argument("--vrm-author", help="Public artist credit in a VRM portrait")
    parser.add_argument("--vrm-commercial", action="store_true",
                        help="Allow commercial use by the permitted performers")
    args = parser.parse_args()
    if not args.drawing.is_file() or args.drawing.suffix.lower() != ".sue":
        parser.error("Choose a saved .sue picture.")
    if args.inochi_texture is not None and not 64 <= args.inochi_texture <= 8192:
        parser.error("Use an Inochi texture edge between 64 and 8192 pixels.")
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
    if (args.vrm_author is not None or args.vrm_user or args.vrm_commercial or args.vrm_still) and not any(
            item["extension"] == "vrm" for item in choices):
        raise ValueError("Include vrm in --only when setting an artist credit or commercial use.")
    if (args.inochi_poses_only or args.inochi_texture is not None) and not any(
            item["extension"] == "inp" for item in choices):
        raise ValueError("Include inp in --only when selecting Inochi options.")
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
        if ext == "inp":
            if args.inochi_texture is not None:
                options["inochi_texture"] = args.inochi_texture
            if args.inochi_poses_only:
                options["inochi_live"] = False
        if ext == "vrm":
            if args.vrm_author is not None:
                options["vrm_author"] = args.vrm_author
            if args.vrm_user:
                options["vrm_user"] = args.vrm_user
            if args.vrm_still:
                options["vrm_springs"] = False
            if args.vrm_commercial:
                options["vrm_commercial"] = True
        if ext == "veado" and args.mini_poses:
            options["include_expressions"] = True
        name = f"Avatar.{ext}"
        report = studio.call("avatar", action="export", name=name,
                             picture=rig["picture"], if_revision=rig["revision"], **options)
        if report["file"] != name or report["bytes"] != (out / name).stat().st_size:
            raise IOError("Output verification failed for " + name)
        if missing := report.get("vrm", {}).get("missing_tracking"):
            print("VRM tracking unavailable:", ", ".join(missing))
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
